//! Project-owned native font locks and offline asset preparation for Cargo and the CLI.
use crate::font_sources::{collect_native_font_sources, WebFontSource};
use color_eyre::eyre::{bail, ensure, eyre, Result, WrapErr};
use pax_manifest::PaxManifest;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

pub const LOCK: &str = "pax-fonts.lock";
pub const CACHE: &str = "pax-fonts";
pub const MAX_FILE: usize = 16 * 1024 * 1024;
pub const MAX_TOTAL: usize = 64 * 1024 * 1024;
const BUILTIN: &str = "https://fonts.googleapis.com/css2?family=Roboto:ital,wght@0,100;0,300;0,400;0,500;0,700;0,900;1,100;1,300;1,400;1,500;1,700;1,900&display=swap";

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub family: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
}

/// Font inputs discovered while compiling the selected library. The CLI must
/// rebuild a provisional cartridge once it has resolved its missing assets.
#[derive(Serialize, Deserialize)]
pub struct Discovery {
    pub sources: Vec<Source>,
    pub prepared: bool,
}

/// One complete native face, with its source and redistribution notice.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Face {
    pub asset_url: String,
    pub sha256: String,
    pub format: String,
    pub style: String,
    pub weight: [u16; 2],
    pub coverage: Vec<[u32; 2]>,
    pub license_source: String,
    pub license_sha256: String,
}

impl Face {
    pub fn file(&self) -> String {
        format!("{}.{}", self.sha256, self.format)
    }
    pub fn notice(&self) -> String {
        format!("LICENSE-{}.txt", self.license_sha256)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockedSource {
    pub source: Source,
    pub faces: Vec<Face>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FontLock {
    pub version: u8,
    pub sources: Vec<LockedSource>,
}

pub fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub fn sources(
    manifest: &PaxManifest,
    roots: impl IntoIterator<Item = pax_manifest::TypeId>,
    pax_metadata: &serde_json::Value,
) -> Result<Vec<Source>> {
    let mut found = BTreeMap::new();
    for WebFontSource { family, url } in collect_native_font_sources(manifest, roots) {
        if (url.starts_with("https://") || url.starts_with("http://"))
            && !(family == "Roboto" && url == BUILTIN)
        {
            found.insert(
                (family.clone(), url.clone()),
                Source {
                    family,
                    url,
                    license: None,
                },
            );
        }
    }
    if let Some(value) = pax_metadata.get("fonts") {
        let declared: Vec<Source> = serde_json::from_value(value.clone()).wrap_err(
            "Expected [[package.metadata.pax.fonts]] entries with family, url and optional license",
        )?;
        let mut keys = BTreeSet::new();
        for src in declared {
            let key = (src.family.clone(), src.url.clone());
            ensure!(
                keys.insert(key.clone()),
                "Duplicate native font declaration for {}",
                src.url
            );
            found.insert(key, src);
        }
    }
    for src in found.values() {
        ensure!(
            !src.family.trim().is_empty() && src.url.starts_with("https://"),
            "Native font sources require a family and HTTPS URL: {}",
            src.url
        );
        if let Some(s) = &src.license {
            ensure!(
                s.starts_with("https://")
                    || (!s.is_empty()
                        && Path::new(s)
                            .components()
                            .all(|c| matches!(c, Component::Normal(_)))),
                "Use an HTTPS license URL or a project-relative license file for {}",
                src.url
            );
        }
    }
    ensure!(
        found.len() <= 64,
        "Native font package exceeds 64 source declarations"
    );
    Ok(found.into_values().collect())
}

pub fn read_lock(project: &Path) -> Result<FontLock> {
    let path = project.join(LOCK);
    let size = fs::metadata(&path).wrap_err_with(|| {
        format!(
            "Missing {}. Run pax-cli fonts to resolve native font inputs.",
            path.display()
        )
    })?;
    ensure!(
        size.is_file() && size.len() <= 4 * 1024 * 1024,
        "Invalid or oversized font lock"
    );
    let bytes = fs::read(&path)?;
    let lock: FontLock = serde_json::from_slice(&bytes).wrap_err("Invalid pax-fonts.lock")?;
    ensure!(
        lock.version == 1,
        "Unsupported pax-fonts.lock version {}",
        lock.version
    );
    Ok(lock)
}

fn digest_ok(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// Verify all selected bytes and expose only those assets to the native package.
pub fn prepare(project: &Path, expected: &[Source]) -> Result<(FontLock, PathBuf)> {
    let lock = read_lock(project)?;
    let root = prepare_lock(project, expected, &lock)?;
    Ok((lock, root))
}

/// Verify a proposed lock before publishing it so failed refreshes keep the prior lock usable.
pub fn prepare_lock(project: &Path, expected: &[Source], lock: &FontLock) -> Result<PathBuf> {
    ensure!(
        lock.sources.iter().map(|s| &s.source).eq(expected.iter()),
        "Font declarations differ from pax-fonts.lock. Run pax-cli fonts to resolve them."
    );
    let mut files = BTreeMap::new();
    let mut faces = 0;
    for src in &lock.sources {
        ensure!(
            !src.faces.is_empty(),
            "Missing locked faces for {}",
            src.source.url
        );
        let local_license = src
            .source
            .license
            .as_deref()
            .filter(|s| !s.starts_with("https://"));
        let local_digest = if let Some(name) = local_license {
            let path = project.join(name).canonicalize()?;
            ensure!(
                path.starts_with(project.canonicalize()?) && path.metadata()?.len() <= 1024 * 1024,
                "Invalid local license {name}"
            );
            Some(hash(&fs::read(path)?))
        } else {
            None
        };
        for f in &src.faces {
            if let Some(digest) = &local_digest {
                ensure!(
                    digest == &f.license_sha256,
                    "The project license has changed. Run pax-cli fonts --refresh."
                );
            }
            faces += 1;
            ensure!(
                faces <= 128
                    && digest_ok(&f.sha256)
                    && digest_ok(&f.license_sha256)
                    && matches!(f.format.as_str(), "ttf" | "otf")
                    && matches!(f.style.as_str(), "normal" | "italic" | "oblique")
                    && (1..=1000).contains(&f.weight[0])
                    && (f.weight[0]..=1000).contains(&f.weight[1])
                    && !f.coverage.is_empty(),
                "Invalid locked font face for {}",
                src.source.url
            );
            files.insert(f.file(), f.sha256.clone());
            files.insert(f.notice(), f.license_sha256.clone());
        }
    }
    let prepared = project.join(".pax/native-fonts");
    fs::create_dir_all(&prepared)?;
    let root = prepared.join(hash(&serde_json::to_vec(lock)?));
    let staging = tempfile::tempdir_in(&prepared)?;
    let directory = staging.path().join(CACHE);
    fs::create_dir(&directory)?;
    if root.is_dir() {
        ensure!(fs::read_dir(&root)?.count() == 1 && fs::symlink_metadata(root.join(CACHE))?.is_dir(),
            "Prepared font root has changed. Remove the generated native-fonts directory and rebuild.");
        let actual: BTreeSet<_> = fs::read_dir(root.join(CACHE))?
            .map(|entry| entry.map(|e| e.file_name()))
            .collect::<std::io::Result<_>>()?;
        let expected = files.keys().map(std::ffi::OsString::from).collect();
        ensure!(actual == expected, "Prepared font inventory has changed. Remove the generated native-fonts directory and rebuild.");
    }
    let mut total = 0;
    for (name, sha) in files {
        let source = project.join(CACHE).join(&name);
        let metadata = fs::symlink_metadata(&source).wrap_err_with(|| {
            format!(
                "Missing cached font input {}. Restore {CACHE}/ or explicitly refresh fonts.",
                source.display()
            )
        })?;
        ensure!(
            metadata.is_file(),
            "Expected a regular cached font input {name}"
        );
        let size = metadata.len();
        total += size;
        ensure!(
            size <= MAX_FILE as u64 && total <= MAX_TOTAL as u64,
            "Native font package exceeds its byte limit"
        );
        let bytes = fs::read(&source)?;
        ensure!(
            hash(&bytes) == sha,
            "Cached font checksum differs for {name}"
        );
        if root.exists() {
            let file = root.join(CACHE).join(&name);
            let meta = fs::symlink_metadata(&file)?;
            ensure!(meta.is_file() && meta.len() == size && hash(&fs::read(file)?) == sha,
                "Prepared font checksum differs for {name}. Remove the generated native-fonts directory and rebuild.");
        } else {
            fs::write(directory.join(&name), bytes)?;
        }
    }
    if !root.exists() {
        if let Err(e) = fs::rename(staging.path(), &root) {
            if !root.is_dir() {
                return Err(e.into());
            }
        }
    }
    if !root.is_dir() {
        bail!("Cannot create native font asset root");
    }
    root.canonicalize().map_err(|e| eyre!(e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn combines_reachable_templates_and_cargo_metadata_without_duplicates() {
        let project = Path::new("../examples/fixtures/increment");
        let manifest = crate::static_analysis::build_manifest(project).unwrap();
        let roots = [manifest.main_component_type_id.clone()];
        let metadata = json!({"fonts": [
            {"family":"Roboto","url":"https://fonts.googleapis.com/css2?family=Roboto:wght@300&display=swap","license":"licenses/roboto.txt"},
            {"family":"Dynamic","url":"https://example.org/dynamic.otf","license":"licenses/dynamic.txt"}
        ]});
        let selected = sources(&manifest, roots.clone(), &metadata).unwrap();
        assert_eq!(selected.len(), 2);
        assert!(selected
            .iter()
            .any(|s| s.family == "Roboto" && s.license.as_deref() == Some("licenses/roboto.txt")));
        assert!(selected.iter().any(|s| s.family == "Dynamic"));

        let mut repeated = metadata.clone();
        let declarations = repeated["fonts"].as_array_mut().unwrap();
        declarations.push(declarations[0].clone());
        assert!(sources(&manifest, roots, &repeated)
            .unwrap_err()
            .to_string()
            .contains("Duplicate"));
        assert!(sources(&manifest, [], &json!({})).unwrap().is_empty());
    }
}
