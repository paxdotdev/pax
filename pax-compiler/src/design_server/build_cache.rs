//! Validate an optimized development product before reusing it on a new server.
use crate::RunContext;
use cargo_metadata::{DependencyKind, MetadataCommand, Package};
use color_eyre::eyre::{eyre, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;
use walkdir::WalkDir;

#[derive(Serialize, Deserialize)]
pub(super) struct Receipt {
    pub inputs: String,
    pub external_inputs: BTreeMap<PathBuf, CargoInput>,
    #[serde(default)]
    pub templates: BTreeMap<PathBuf, String>,
    #[serde(default)]
    pub reloadable: BTreeSet<PathBuf>,
    pub artifact: String,
    pub resources: String,
    pub manifest: String,
}

#[derive(Serialize, Deserialize)]
pub(super) enum CargoInput {
    ExternalFile(String),
    // A symlink or another spelling of a path already covered by the package walk.
    TrackedPath(PathBuf),
}

impl Receipt {
    pub(super) fn validate_inputs(&self, inputs: &Inputs) -> Result<()> {
        if self.inputs != inputs.compiled || self.templates.keys().ne(inputs.templates.keys()) {
            return Err(eyre!("Build inputs changed"));
        }
        for (path, expected) in &self.external_inputs {
            let matches = match expected {
                CargoInput::ExternalFile(digest) => file_digest(path)? == *digest,
                CargoInput::TrackedPath(target) => path.canonicalize()? == *target,
            };
            if !matches {
                return Err(eyre!("Compiled input changed: {}", path.display()));
            }
        }
        Ok(())
    }

    // The receipt describes the embedded manifest for the lifetime of the compiled bundle.
    // Reconcile each launch against that baseline, including an edit undone while stopped.
    pub(super) fn reconcile(
        &self,
        manifest: pax_manifest::PaxManifest,
        inputs: &Inputs,
        project: &Path,
    ) -> Result<(pax_manifest::PaxManifest, bool)> {
        let changed = inputs
            .templates
            .iter()
            .filter(|(p, hash)| self.templates.get(*p) != Some(*hash));
        if self.templates == inputs.templates {
            return Ok((manifest, false));
        }
        let packaged_fonts = |m: &pax_manifest::PaxManifest| {
            use pax_codegen::font_sources::{
                collect_native_font_sources, collect_web_font_sources,
            };
            (
                BTreeSet::<_>::from_iter(collect_web_font_sources(m)),
                BTreeSet::<_>::from_iter(collect_native_font_sources(
                    m,
                    [m.main_component_type_id.clone()],
                )),
            )
        };
        let fonts = packaged_fonts(&manifest);
        let mut revisions = super::DebugRevisionCoordinator::new("cached".into(), manifest);
        let mut reconciled = false;
        for (path, hash) in changed {
            if !self.reloadable.contains(path) {
                return Err(eyre!(
                    "Changed compiled or unclassified input {}",
                    path.display()
                ));
            }
            let source = fs::read_to_string(path)?;
            if &manifest_digest(source.as_bytes()) != hash {
                return Err(eyre!("Template changed during startup"));
            }
            if path.extension().is_some_and(|ext| ext == "md") {
                continue;
            }
            reconciled = true;
            let update = super::websocket::parse_pax_source_update(
                revisions.active_manifest().unwrap(),
                path.to_str()
                    .ok_or_else(|| eyre!("Invalid template path"))?,
                &source,
                project,
            )
            .map_err(|e| eyre!(e))?;
            revisions
                .commit_template_update(&revisions.active_stamp().unwrap(), None, update)
                .map_err(|e| eyre!(e))?;
        }
        let manifest = revisions.active_manifest_clone().unwrap();
        if packaged_fonts(&manifest) != fonts {
            return Err(eyre!("Template edit changes packaged fonts"));
        }
        Ok((manifest, reconciled))
    }
}

pub(super) fn compiled_templates(
    templates: &BTreeMap<PathBuf, String>,
    reloadable: &BTreeSet<PathBuf>,
) -> BTreeSet<PathBuf> {
    templates
        .keys()
        .filter(|p| p.extension().is_some_and(|ext| ext == "pax") && !reloadable.contains(*p))
        .cloned()
        .collect()
}

pub(super) fn check_preview_manifest_support(bundle: &Path, project: &Path) -> Result<()> {
    // The project may pin an older cartridge even when the workstation CLI is current.
    let framework = bundle.join("Contents/Frameworks/PaxCartridge.framework/PaxCartridge");
    let symbols = Command::new("/usr/bin/nm")
        .arg("-gUj")
        .arg(framework)
        .output()?;
    let layout = crate::project_layout::ProjectLayout::resolve(project)?;
    let marker = format!(
        "_pax_preview_manifest_v1_{}",
        layout.native_exports.init_entry
    );
    if !symbols.status.success()
        || !String::from_utf8_lossy(&symbols.stdout)
            .lines()
            .any(|s| s == marker)
    {
        return Err(eyre!(
            "Cartridge lacks development manifest startup support"
        ));
    }
    Ok(())
}

/// Keep the spelling used by Cargo so that a later symlink retarget is visible.
pub(super) fn cargo_dependencies(ctx: &RunContext) -> Result<BTreeSet<PathBuf>> {
    let layout = crate::project_layout::ProjectLayout::resolve(&ctx.project_path)?;
    let triple = if ctx.target == crate::RunTarget::Web {
        "wasm32-unknown-unknown"
    } else {
        crate::building::apple::manifest_target(ctx)?
    };
    let target_dir = layout.target_dir.join(triple).join("debug");
    let lib = &layout.library_name;
    let mut depfiles = Vec::new();
    if ctx.target == crate::RunTarget::Web {
        depfiles.push(target_dir.join(format!("{lib}.d")));
    } else {
        depfiles.push(target_dir.join(format!("lib{lib}.d")));
        let cargo = ctx.project_path.join("Cargo.toml").canonicalize()?;
        let metadata = MetadataCommand::new()
            .manifest_path(&cargo)
            .no_deps()
            .exec()?;
        let host = metadata
            .packages
            .iter()
            .find(|p| p.manifest_path.as_std_path() == cargo)
            .ok_or_else(|| eyre!("Missing host package"))?;
        let launcher = crate::helpers::select_native_launcher(host)?;
        depfiles.push(target_dir.join(format!("{}.d", launcher.name)));
    }
    let mut dependencies = BTreeSet::new();
    for file in depfiles {
        dependencies.extend(read_depfile(&file)?);
    }
    Ok(dependencies)
}

fn read_depfile(file: &Path) -> Result<Vec<PathBuf>> {
    let data = fs::read_to_string(file)?;
    let (_, paths) = data
        .trim_end()
        .split_once(": ")
        .ok_or_else(|| eyre!("Invalid Cargo dep-info {}", file.display()))?;
    cargo_input_paths(paths)
}

fn file_digest(path: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    hash_file(&mut hash, path)
        .map_err(|err| eyre!("Reading compiled input {}: {err}", path.display()))?;
    Ok(format!("{:x}", hash.finalize()))
}

pub(super) fn external_inputs(
    dependencies: &BTreeSet<PathBuf>,
    roots: &BTreeSet<PathBuf>,
    build_started: SystemTime,
) -> Result<BTreeMap<PathBuf, CargoInput>> {
    let mut external = BTreeMap::new();
    for path in dependencies {
        let resolved = path.canonicalize()?;
        if roots.iter().any(|root| resolved.starts_with(root)) {
            if path != &resolved {
                external.insert(path.clone(), CargoInput::TrackedPath(resolved));
            }
            continue;
        }
        // Cargo can first reveal this file after compilation. A concurrent edit
        // could otherwise associate the new bytes with an older build.
        if !fs::metadata(path)?.is_file() {
            return Err(eyre!(
                "External Cargo input is not a regular file: {}",
                path.display()
            ));
        }
        let digest = file_digest(path)?;
        if path.canonicalize()? != resolved || fs::metadata(path)?.modified()? >= build_started {
            return Err(eyre!(
                "Could not validate external Cargo input {}",
                path.display()
            ));
        }
        external.insert(path.clone(), CargoInput::ExternalFile(digest));
    }
    Ok(external)
}

/// A template can replay only with positive evidence of Pax tracking it and no ordinary file read.
pub(super) fn reloadable_templates(
    ctx: &RunContext,
    manifest: &pax_manifest::PaxManifest,
    inputs: &Inputs,
    dependencies: &BTreeSet<PathBuf>,
) -> Result<BTreeSet<PathBuf>> {
    let Some(stamps) = &ctx.template_inputs else {
        return Ok(BTreeSet::new());
    };
    let dependencies = dependencies
        .iter()
        .map(|p| p.canonicalize())
        .collect::<io::Result<BTreeSet<_>>>()?;
    let mut eligible = BTreeSet::new();
    for component in manifest.components.values() {
        let Some(file) = component.template.as_ref().and_then(|t| t.get_file_path()) else {
            continue;
        };
        let candidate = ctx.project_path.join(file);
        if candidate.extension().is_none_or(|ext| ext != "pax") {
            continue;
        }
        let path = candidate.canonicalize()?;
        if !path.starts_with(ctx.project_path.join(crate::helpers::PUBLIC_DIR_NAME))
            && template_only_input(&dependencies, stamps, &path)
        {
            eligible.insert(path);
        }
    }
    if ctx.target == crate::RunTarget::Web {
        if crate::project_metadata::load_project_metadata(
            &crate::project_layout::ProjectLayout::resolve(&ctx.project_path)?.cartridge_dir,
        )?
        .loader()
        .is_some()
        {
            let loader: pax_manifest::PaxManifest = serde_json::from_slice(&fs::read(
                ctx.project_path.join(".pax/manifest-loader-web.json"),
            )?)?;
            for component in loader.components.values() {
                if let Some(file) = component.template.as_ref().and_then(|t| t.get_file_path()) {
                    let path = ctx.project_path.join(file);
                    if path.extension().is_some_and(|ext| ext == "pax") {
                        eligible.remove(&path.canonicalize()?);
                    }
                }
            }
        }
        let public = ctx.project_path.join(crate::helpers::PUBLIC_DIR_NAME);
        for path in inputs
            .templates
            .keys()
            .filter(|p| p.starts_with(&public) && p.extension().is_some_and(|ext| ext == "md"))
        {
            if !path
                .ancestors()
                .any(|ancestor| dependencies.contains(ancestor))
            {
                eligible.insert(path.clone());
            }
        }
    }
    Ok(eligible)
}

fn template_only_input(dependencies: &BTreeSet<PathBuf>, stamps: &Path, path: &Path) -> bool {
    dependencies.contains(&pax_codegen::template_stamp(stamps, path))
        && !path
            .ancestors()
            .any(|ancestor| dependencies.contains(ancestor))
}

fn cargo_input_paths(paths: &str) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut chars = paths.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            ' ' if !word.is_empty() => out.push(PathBuf::from(std::mem::take(&mut word))),
            ' ' => (),
            '\\' if chars.peek() == Some(&' ') => {
                chars.next();
                word.push(' ');
            }
            '\\' if cfg!(windows) => word.push('\\'),
            '\\' | '\n' | '\r' | '\t' => return Err(eyre!("Unsupported Cargo dep-info escaping")),
            _ => word.push(c),
        }
    }
    if !word.is_empty() {
        out.push(PathBuf::from(word));
    }
    if out.is_empty() || out.iter().any(|p| !p.is_absolute()) {
        return Err(eyre!("Incomplete Cargo dep-info"));
    }
    Ok(out)
}

impl Inputs {
    pub(super) fn prepare_stamps(&self, cache: &Path) -> Result<Option<PathBuf>> {
        if self.templates.is_empty() {
            return Ok(None);
        }
        let dir = cache.join("template-inputs");
        fs::create_dir_all(&dir)?;
        for (path, digest) in &self.templates {
            if path.extension().is_some_and(|ext| ext == "md") {
                continue;
            }
            let stamp = pax_codegen::template_stamp(&dir, path);
            if fs::read_to_string(&stamp).ok().as_ref() != Some(digest) {
                let mut temp = tempfile::NamedTempFile::new_in(&dir)?;
                std::io::Write::write_all(&mut temp, digest.as_bytes())?;
                temp.persist(stamp)?;
            }
        }
        Ok(Some(dir))
    }
}

fn field(hash: &mut Sha256, bytes: &[u8]) {
    hash.update(bytes.len().to_le_bytes());
    hash.update(bytes);
}

fn hash_file(hash: &mut Sha256, path: &Path) -> Result<()> {
    let mut source = io::BufReader::new(fs::File::open(path)?);
    hash.update(source.get_ref().metadata()?.len().to_le_bytes());
    io::copy(&mut source, hash)?;
    Ok(())
}

fn tree(
    hash: &mut Sha256,
    root: &Path,
    source: bool,
    mut templates: Option<&mut BTreeMap<PathBuf, String>>,
    markdown_dir: Option<&Path>,
) -> Result<()> {
    let entries = WalkDir::new(root)
        .sort_by_file_name()
        .follow_links(source)
        .into_iter()
        .filter_entry(|e| {
            !source
                || !matches!(
                    e.file_name().to_str(),
                    Some(
                        ".git"
                            | "target"
                            | ".pax"
                            | "node_modules"
                            | ".build"
                            | ".swiftpm"
                            | "DerivedData"
                    )
                )
        });
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                // A dangling source link has no bytes. Its location and destination
                // still distinguish removal, retargeting and creation of its target.
                if let Some(path) = error.path().filter(|p| {
                    p.is_symlink()
                        && error
                            .io_error()
                            .is_some_and(|e| e.kind() == io::ErrorKind::NotFound)
                }) {
                    field(
                        hash,
                        path.strip_prefix(root)?.as_os_str().as_encoded_bytes(),
                    );
                    field(hash, b"dangling link");
                    field(hash, fs::read_link(path)?.as_os_str().as_encoded_bytes());
                    continue;
                }
                return Err(error.into());
            }
        };
        let path = entry.path();
        field(
            hash,
            path.strip_prefix(root)?.as_os_str().as_encoded_bytes(),
        );
        if entry.file_type().is_symlink() {
            field(hash, b"link");
            field(hash, fs::read_link(path)?.as_os_str().as_encoded_bytes());
        } else if entry.file_type().is_file() {
            field(hash, b"file");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                hash.update((entry.metadata()?.permissions().mode() & 0o111).to_le_bytes());
            }
            if let Some(files) = templates.as_deref_mut() {
                if (path.extension().is_some_and(|ext| ext == "pax")
                    || (path.extension().is_some_and(|ext| ext == "md")
                        && markdown_dir.is_some_and(|d| path.starts_with(d))))
                    && path.canonicalize()? == path
                {
                    files.insert(path.to_owned(), manifest_digest(&fs::read(path)?));
                    continue;
                }
            }
            hash_file(hash, path)?;
        } else {
            field(hash, b"directory");
        }
    }
    Ok(())
}

pub(super) fn artifact(path: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    tree(&mut hash, path, false, None, None)?;
    Ok(format!("{:x}", hash.finalize()))
}

fn version(hash: &mut Sha256, program: &str, args: &[&str]) -> Result<()> {
    let out = Command::new(program).args(args).output()?;
    if !out.status.success() {
        return Err(eyre!("Could not identify {program}"));
    }
    field(hash, &out.stdout);
    Ok(())
}

#[derive(PartialEq)]
pub(super) struct Inputs {
    pub roots: BTreeSet<PathBuf>,
    pub compiled: String,
    pub templates: BTreeMap<PathBuf, String>,
}

pub(super) fn inputs(ctx: &RunContext, variant: &str) -> Result<Inputs> {
    let root = &ctx.project_path;
    let layout = crate::project_layout::ProjectLayout::resolve(root)?;
    let mut hash = Sha256::new();
    field(&mut hash, b"optimized-development-v1");
    field(&mut hash, variant.as_bytes());
    field(&mut hash, root.as_os_str().as_encoded_bytes());
    field(
        &mut hash,
        format!(
            "{}:{}:{:?}",
            ctx.is_libdev_mode, ctx.should_run_designtime, ctx.ios_development_team
        )
        .as_bytes(),
    );
    hash_file(&mut hash, &std::env::current_exe()?)?;
    version(&mut hash, "rustc", &["-vV"])?;
    version(&mut hash, "cargo", &["-V"])?;
    if variant == "web" {
        if crate::project_metadata::load_project_metadata(&layout.cartridge_dir)?
            .loader()
            .is_some()
        {
            for path in crate::building::web::split_tool_paths()? {
                field(&mut hash, path.as_os_str().as_encoded_bytes());
                hash_file(&mut hash, &path)?;
            }
        }
        version(&mut hash, "wasm-pack", &["--version"])?;
        version(&mut hash, "node", &["--version"])?;
    } else {
        version(&mut hash, "xcodebuild", &["-version"])?;
        version(
            &mut hash,
            "xcrun",
            &[
                "--sdk",
                if variant == "macos" {
                    "macosx"
                } else {
                    "iphonesimulator"
                },
                "--show-sdk-build-version",
            ],
        )?;
    }
    // Environment input to Cargo, build scripts, Xcode and wasm-pack. Invocation
    // identities and working-directory bookkeeping change on each service start.
    for (k, v) in std::env::vars_os().collect::<BTreeMap<_, _>>() {
        if matches!(
            k.to_str(),
            Some(
                "PAX_DEV_SERVER_LAUNCH_ID"
                    | "PAX_DEV_INSTANCE_FILE"
                    | "PWD"
                    | "OLDPWD"
                    | "SHLVL"
                    | "XPC_SERVICE_NAME"
                    | "_"
            )
        ) {
            continue;
        }
        field(&mut hash, k.as_encoded_bytes());
        field(&mut hash, v.as_encoded_bytes());
    }
    let mut templates = BTreeMap::new();
    let discover =
        matches!(variant, "macos" | "web") && crate::development_reload_mode(ctx)?.reloads_pax();
    let LocalPackages {
        mut roots,
        mut configs,
        cache_blocker,
    } = local_packages(root, &layout.cartridge_dir)?;
    if let Some(package) = cache_blocker {
        return Err(eyre!(
            "{package} has a local build script or procedural macro with additional possible inputs"
        ));
    }
    // The CLI's local Web interface and Apple host templates can be used even
    // when the project itself resolves its Pax crates through a package registry.
    let compiler = Path::new(env!("CARGO_MANIFEST_DIR"));
    for path in [compiler.join("files"), compiler.join("../pax-host/native")] {
        if path.is_dir() {
            roots.insert(path.canonicalize()?);
        }
    }
    let cargo_home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
            std::env::var_os(home).map(|v| PathBuf::from(v).join(".cargo"))
        });
    if let Some(ch) = cargo_home {
        configs.insert(ch.join("config.toml"));
        configs.insert(ch.join("config"));
    }
    for file in configs {
        if file.is_file() {
            field(&mut hash, file.as_os_str().as_encoded_bytes());
            hash_file(&mut hash, &file)?;
        }
    }
    for dir in &roots {
        if dir.ancestors().skip(1).any(|p| roots.contains(p)) {
            continue;
        }
        field(&mut hash, dir.as_os_str().as_encoded_bytes());
        tree(
            &mut hash,
            dir,
            true,
            discover.then_some(&mut templates),
            (variant == "web").then_some(root.join(crate::helpers::PUBLIC_DIR_NAME).as_path()),
        )?;
    }
    Ok(Inputs {
        roots,
        compiled: format!("{:x}", hash.finalize()),
        templates,
    })
}

pub(super) struct LocalPackages {
    pub roots: BTreeSet<PathBuf>,
    pub configs: BTreeSet<PathBuf>,
    cache_blocker: Option<String>,
}

// A build script can prevent reuse without preventing observation of the
// package's Rust sources. Both paths follow the same local dependency graph.
pub(super) fn local_packages(root: &Path, cartridge: &Path) -> Result<LocalPackages> {
    let mut pending = vec![root.canonicalize()?, cartridge.canonicalize()?];
    let mut packages: BTreeMap<PathBuf, Package> = BTreeMap::new();
    let mut roots = BTreeSet::new();
    let mut configs = BTreeSet::new();
    let mut cache_blocker = None;
    while let Some(dir) = pending.pop() {
        if !roots.insert(dir.clone()) {
            continue;
        }
        if !packages.contains_key(&dir) {
            let meta = MetadataCommand::new()
                .manifest_path(dir.join("Cargo.toml"))
                .no_deps()
                .exec()?;
            configs.insert(meta.workspace_root.as_std_path().join("Cargo.toml"));
            configs.insert(meta.workspace_root.as_std_path().join("Cargo.lock"));
            for pkg in meta.packages {
                let p = pkg
                    .manifest_path
                    .as_std_path()
                    .parent()
                    .unwrap()
                    .canonicalize()?;
                packages.insert(p, pkg);
            }
        }
        let pkg = packages
            .get(&dir)
            .ok_or_else(|| eyre!("Unresolved local package"))?;
        let framework = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        if pkg
            .targets
            .iter()
            .flat_map(|t| &t.kind)
            .any(|kind| match kind.as_str() {
                "custom-build" => dir != framework.join("pax-host"),
                "proc-macro" => dir != framework.join("pax-macro"),
                _ => false,
            })
        {
            cache_blocker.get_or_insert_with(|| pkg.name.clone());
        }
        for dep in &pkg.dependencies {
            if let Some(p) = dep
                .path
                .as_ref()
                .filter(|_| dep.kind != DependencyKind::Development)
            {
                pending.push(p.as_std_path().canonicalize()?);
            }
        }
        for a in dir.ancestors() {
            for name in [
                ".cargo/config.toml",
                ".cargo/config",
                "rust-toolchain",
                "rust-toolchain.toml",
            ] {
                configs.insert(a.join(name));
            }
        }
    }
    Ok(LocalPackages {
        roots,
        configs,
        cache_blocker,
    })
}

pub(super) fn resources(
    root: &Path,
    manifest: &pax_manifest::PaxManifest,
    templates: &BTreeMap<PathBuf, String>,
) -> Result<String> {
    let mut hash = Sha256::new();
    let paths: BTreeSet<_> = manifest
        .assets_dirs
        .iter()
        .map(PathBuf::from)
        .chain(
            manifest
                .components
                .values()
                .filter_map(|c| c.template.as_ref()?.get_file_path().map(PathBuf::from)),
        )
        .collect();
    for path in paths {
        let absolute = if path.is_absolute() {
            path
        } else {
            root.join(path)
        };
        field(&mut hash, absolute.as_os_str().as_encoded_bytes());
        if absolute.is_dir() {
            tree(&mut hash, &absolute, true, None, None)?
        } else if absolute.is_file() && !templates.contains_key(&absolute) {
            hash_file(&mut hash, &absolute)?
        }
    }
    Ok(format!("{:x}", hash.finalize()))
}

pub(super) fn manifest_digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cargo_dependencies_distinguish_template_reads_from_embedded_sources() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let template = root.join("local library/hero.pax");
        let stamps = root.join("stamps");
        let marker = pax_codegen::template_stamp(&stamps, &template);
        let mut deps = BTreeSet::new();
        assert!(!template_only_input(&deps, &stamps, &template));
        deps.insert(marker.clone());
        assert!(template_only_input(&deps, &stamps, &template));
        let escaped = template.to_str().unwrap().replace(' ', r"\ ");
        let both = format!("{} {}", marker.display(), escaped);
        let deps = cargo_input_paths(&both).unwrap().into_iter().collect();
        assert!(!template_only_input(&deps, &stamps, &template));
        let directory_read = BTreeSet::from([marker, template.parent().unwrap().to_owned()]);
        assert!(!template_only_input(&directory_read, &stamps, &template));
        assert!(cargo_input_paths("relative/path").is_err());
    }

    #[test]
    fn warm_restart_rechecks_files_embedded_from_outside_the_package() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let app = root.join("app");
        let shared = root.join("shared files");
        fs::create_dir_all(app.join("src")).unwrap();
        fs::create_dir(&shared).unwrap();
        let banner = shared.join("banner.txt");
        fs::write(&banner, "first").unwrap();
        let saved_time = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
        let set_banner_time = || {
            fs::File::options()
                .write(true)
                .open(&banner)
                .unwrap()
                .set_modified(saved_time)
                .unwrap();
        };
        set_banner_time();
        fs::write(
            app.join("Cargo.toml"),
            "[package]\nname='external_probe'\nversion='0.1.0'\nedition='2021'\n[workspace]\n",
        )
        .unwrap();
        fs::write(
            app.join("src/main.rs"),
            r#"fn main() { print!("{}", include_str!("../../shared files/banner.txt")); }"#,
        )
        .unwrap();

        let build_started = SystemTime::now();
        let target = root.join("target");
        let output = Command::new(env!("CARGO"))
            .current_dir(&app)
            .args(["build", "--quiet", "--offline", "--target-dir"])
            .arg(&target)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let paths = read_depfile(&target.join("debug/external_probe.d")).unwrap();
        let inputs = Inputs {
            compiled: artifact(&app).unwrap(),
            templates: BTreeMap::new(),
            roots: BTreeSet::from([app.clone()]),
        };
        let receipt = Receipt {
            external_inputs: external_inputs(
                &paths.into_iter().collect(),
                &inputs.roots,
                build_started,
            )
            .unwrap(),
            inputs: inputs.compiled.clone(),
            templates: BTreeMap::new(),
            reloadable: BTreeSet::new(),
            artifact: String::new(),
            manifest: String::new(),
            resources: String::new(),
        };
        receipt.validate_inputs(&inputs).unwrap();
        fs::write(&banner, "other").unwrap();
        set_banner_time();
        assert_eq!(artifact(&app).unwrap(), inputs.compiled);
        assert!(receipt
            .validate_inputs(&inputs)
            .unwrap_err()
            .to_string()
            .contains("banner.txt"));
        fs::write(&banner, "first").unwrap();
        receipt.validate_inputs(&inputs).unwrap();
        fs::remove_file(banner).unwrap();
        assert!(receipt.validate_inputs(&inputs).is_err());
    }

    #[test]
    fn staged_product_digest_covers_contents_names_and_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("index.html"), "first").unwrap();
        let original = artifact(root).unwrap();
        fs::write(root.join("index.html"), "other").unwrap();
        assert_ne!(original, artifact(root).unwrap());
        fs::write(root.join("index.html"), "first").unwrap();
        assert_eq!(original, artifact(root).unwrap());
        fs::rename(root.join("index.html"), root.join("other.html")).unwrap();
        assert_ne!(original, artifact(root).unwrap());
        #[cfg(unix)]
        {
            let renamed = artifact(root).unwrap();
            std::os::unix::fs::symlink("other.html", root.join("index.html")).unwrap();
            assert_ne!(renamed, artifact(root).unwrap());
        }
    }
}
