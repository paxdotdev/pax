//! Online resolution is owned by the packager. Cargo consumes the resulting lock offline.
use color_eyre::eyre::{bail, ensure, eyre, Result, WrapErr};
use pax_codegen::native_fonts::{
    self as model, Face, FontLock, LockedSource, Source, CACHE, LOCK, MAX_FILE, MAX_TOTAL,
};
use reqwest::{blocking::Client, Url};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

struct Fetch {
    client: Client,
    total: usize,
    requests: usize,
}

fn public_url(url: &Url) -> Result<()> {
    ensure!(
        url.scheme() == "https"
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none(),
        "Expected an HTTPS font or license URL without credentials"
    );
    Ok(())
}

impl Fetch {
    fn new() -> Result<Self> {
        let client = Client::builder()
            .user_agent("Pax native font packager")
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            client,
            total: 0,
            requests: 0,
        })
    }

    fn get(&mut self, url: &Url, limit: usize) -> Result<Vec<u8>> {
        public_url(url)?;
        self.requests += 1;
        ensure!(
            self.requests <= 256,
            "Native font build exceeds 256 downloads"
        );
        let response = self.client.get(url.clone()).send()?.error_for_status()?;
        ensure!(
            response.status().is_success(),
            "Expected a direct HTTPS response from {url}, got {}",
            response.status()
        );
        let limit = limit.min(MAX_TOTAL.saturating_sub(self.total));
        let mut bytes = Vec::new();
        response.take(limit as u64 + 1).read_to_end(&mut bytes)?;
        ensure!(
            !bytes.is_empty() && bytes.len() <= limit,
            "Empty or oversized font response from {url}"
        );
        self.total += bytes.len();
        Ok(bytes)
    }
}

fn save(path: &Path, bytes: &[u8]) -> Result<()> {
    if fs::read(path).is_ok_and(|prior| prior == bytes) {
        return Ok(());
    }
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    tmp.write_all(bytes)?;
    tmp.persist(path)?;
    Ok(())
}

fn coverage(face: &ttf_parser::Face<'_>) -> Result<Vec<[u32; 2]>> {
    let mut points = BTreeSet::new();
    let cmap = face
        .tables()
        .cmap
        .ok_or_else(|| eyre!("Font has no character map"))?;
    for sub in cmap.subtables.into_iter().filter(|s| s.is_unicode()) {
        sub.codepoints(|n| {
            if char::from_u32(n).is_some() && sub.glyph_index(n).is_some() {
                points.insert(n);
            }
        });
    }
    let mut ranges: Vec<[u32; 2]> = Vec::new();
    for cp in points {
        match ranges.last_mut() {
            Some(last) if last[1] + 1 == cp => last[1] = cp,
            _ => ranges.push([cp, cp]),
        }
    }
    ensure!(!ranges.is_empty(), "Font has no Unicode glyph coverage");
    Ok(ranges)
}

struct Descriptor {
    url: Url,
    weight: [u16; 2],
    style: String,
}

fn css_faces(base: &Url, text: &str, family: &str) -> Result<Vec<Descriptor>> {
    let comments = regex::Regex::new(r"(?s)/\*.*?\*/")?;
    let cleaned = comments.replace_all(text, "");
    let mut text = cleaned.trim();
    let mut result = Vec::new();
    while !text.is_empty() {
        let rest = text
            .strip_prefix("@font-face")
            .and_then(|s| s.trim_start().strip_prefix('{'))
            .ok_or_else(|| eyre!("Expected simple @font-face CSS in {base}"))?;
        let (block, next) = rest
            .split_once('}')
            .ok_or_else(|| eyre!("Unclosed @font-face in {base}"))?;
        text = next.trim();
        let mut fields = BTreeMap::new();
        for field in block.split(';').map(str::trim).filter(|s| !s.is_empty()) {
            let (k, v) = field
                .split_once(':')
                .ok_or_else(|| eyre!("Invalid @font-face descriptor in {base}"))?;
            ensure!(
                fields.insert(k.trim(), v.trim()).is_none(),
                "Duplicate {k} in {base}"
            );
        }
        let name = fields
            .get("font-family")
            .ok_or_else(|| eyre!("Missing font-family in {base}"))?
            .trim_matches(['\'', '"']);
        if name != family {
            continue;
        }
        ensure!(
            !fields.contains_key("unicode-range"),
            "CSS Unicode subsets are unsupported for {family}; supply a complete TTF/OTF source"
        );
        ensure!(
            matches!(
                fields.get("font-stretch").copied(),
                None | Some("normal" | "100%")
            ),
            "Unsupported CSS stretch for {family}"
        );
        let style = fields.get("font-style").copied().unwrap_or("normal");
        ensure!(
            matches!(style, "normal" | "italic" | "oblique"),
            "Unsupported CSS font-style {style}"
        );
        let weights = fields
            .get("font-weight")
            .copied()
            .unwrap_or("400")
            .split_whitespace()
            .map(|s| match s {
                "normal" => Ok(400),
                "bold" => Ok(700),
                _ => s.parse::<u16>(),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let weight = match weights.as_slice() {
            [w] => [*w, *w],
            [lo, hi] => [*lo, *hi],
            _ => bail!("Invalid CSS weight for {family}"),
        };
        ensure!(
            weight[0] >= 1 && weight[1] <= 1000 && weight[0] <= weight[1],
            "Invalid CSS weight range for {family}"
        );
        let src = fields
            .get("src")
            .ok_or_else(|| eyre!("Missing src for {family}"))?;
        let pattern = regex::Regex::new(
            r#"^url\(\s*['"]?([^\s'")]+)['"]?\s*\)(?:\s*format\(\s*['"]?(?:truetype|opentype)['"]?\s*\))?$"#,
        )?;
        let url = pattern.captures(src).ok_or_else(|| {
            eyre!(
                "Supply one complete TTF/OTF URL per face for {family}; unsupported CSS src {src}"
            )
        })?;
        result.push(Descriptor {
            url: base.join(&url[1])?,
            style: style.into(),
            weight,
        });
        ensure!(result.len() <= 64, "Too many CSS faces in {base}");
    }
    ensure!(
        !result.is_empty(),
        "Stylesheet {base} has no face for {family}"
    );
    Ok(result)
}

fn license(
    source: &Source,
    base: &Url,
    project: &Path,
    fetch: &mut Fetch,
) -> Result<(String, Vec<u8>)> {
    let reference = match &source.license {
        Some(s) => s.clone(),
        None if base.host_str() == Some("fonts.googleapis.com") => {
            let family = source.family.to_ascii_lowercase().replace(' ', "");
            ensure!(
                !family.is_empty() && family.bytes().all(|c| c.is_ascii_alphanumeric()),
                "Declare the license for {}",
                source.family
            );
            format!("https://raw.githubusercontent.com/google/fonts/main/ofl/{family}/OFL.txt")
        }
        None => bail!(
            "Supply license in [[package.metadata.pax.fonts]] for {}",
            source.url
        ),
    };
    let bytes = if reference.starts_with("https://") {
        fetch.get(&Url::parse(&reference)?, 1024 * 1024)?
    } else {
        let path = project.join(&reference).canonicalize()?;
        ensure!(
            path.starts_with(project.canonicalize()?) && path.metadata()?.len() <= 1024 * 1024,
            "Invalid project font license {}",
            reference
        );
        fs::read(path)?
    };
    ensure!(
        !std::str::from_utf8(&bytes)?.trim().is_empty(),
        "Empty font license {reference}"
    );
    Ok((reference, bytes))
}

fn resolve_one(project: &Path, source: &Source, fetch: &mut Fetch) -> Result<LockedSource> {
    let base = Url::parse(&source.url)?;
    let (license_source, notice) = license(source, &base, project, fetch)?;
    let license_sha256 = model::hash(&notice);
    let response = fetch.get(&base, MAX_FILE)?;
    let is_font = response.starts_with(&[0, 1, 0, 0]) || response.starts_with(b"OTTO");
    let mut assets = Vec::new();
    if is_font {
        assets.push((base, response, None));
    } else {
        ensure!(
            response.len() <= 1024 * 1024,
            "Expected a TTF, OTF or small CSS stylesheet at {base}"
        );
        let css = std::str::from_utf8(&response)
            .wrap_err("Unsupported native font format; use a complete TTF or OTF")?;
        for css in css_faces(&base, css, &source.family)? {
            let bytes = fetch.get(&css.url, MAX_FILE)?;
            assets.push((css.url.clone(), bytes, Some(css)));
        }
    }
    let cache = project.join(CACHE);
    fs::create_dir_all(&cache)?;
    let mut faces = Vec::<Face>::new();
    for (url, bytes, css) in assets {
        let format = match bytes.get(..4) {
            Some(b"OTTO") => "otf",
            Some(&[0, 1, 0, 0]) => "ttf",
            _ => bail!("Unsupported font bytes at {url}; use TTF or OTF"),
        };
        let font = ttf_parser::Face::parse(&bytes, 0)
            .map_err(|e| eyre!("Invalid font at {url}: {e:?}"))?;
        ensure!(
            font.names()
                .into_iter()
                .any(|n| matches!(n.name_id, 1 | 16)
                    && n.to_string().as_deref() == Some(&source.family)),
            "Font at {url} does not name the authored family {}",
            source.family
        );
        let style = if font.is_oblique() {
            "oblique"
        } else if font.is_italic() {
            "italic"
        } else {
            "normal"
        };
        let weight = font.weight().to_number();
        let mut allowed = [weight, weight];
        for a in font.variation_axes() {
            if a.tag == ttf_parser::Tag::from_bytes(b"wght") {
                allowed = [a.min_value.ceil() as u16, a.max_value.floor() as u16];
            }
        }
        let weight = if let Some(d) = css {
            ensure!(
                d.style == style && d.weight[0] >= allowed[0] && d.weight[1] <= allowed[1],
                "CSS style or weight disagrees with font tables at {url}"
            );
            d.weight
        } else {
            allowed
        };
        ensure!(
            !faces
                .iter()
                .any(|f| f.style == style && weight[0] <= f.weight[1] && f.weight[0] <= weight[1]),
            "Overlapping faces for {} ({style})",
            source.family
        );
        let face = Face {
            asset_url: url.to_string(),
            sha256: model::hash(&bytes),
            format: format.into(),
            style: style.into(),
            weight,
            coverage: coverage(&font)?,
            license_source: license_source.clone(),
            license_sha256: license_sha256.clone(),
        };
        save(&cache.join(face.file()), &bytes)?;
        save(&cache.join(face.notice()), &notice)?;
        faces.push(face);
    }
    faces.sort_by(|a, b| (&a.style, a.weight, &a.sha256).cmp(&(&b.style, b.weight, &b.sha256)));
    Ok(LockedSource {
        source: source.clone(),
        faces,
    })
}

/// Returns true when the cartridge must be rebuilt with a new lock.
pub(crate) fn resolve(project: &Path, sources: &[Source], refresh: bool) -> Result<bool> {
    use fs2::FileExt;
    let build = project.join(".pax");
    fs::create_dir_all(&build)?;
    let guard = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(build.join("native-fonts.lck"))?;
    guard.lock_exclusive()?;
    let prior = if project.join(LOCK).exists() {
        Some(model::read_lock(project)?)
    } else {
        None
    };
    if sources.is_empty() && prior.is_none() {
        return Ok(false);
    }
    if !refresh
        && prior
            .as_ref()
            .is_some_and(|l| l.sources.iter().map(|s| &s.source).eq(sources.iter()))
    {
        model::prepare(project, sources)?;
        return Ok(false);
    }
    ensure!(
        std::env::var("CARGO_NET_OFFLINE").as_deref() != Ok("true")
            || sources.iter().all(|s| prior
                .as_ref()
                .is_some_and(|l| l.sources.iter().any(|p| &p.source == s)))
                && !refresh,
        "Missing offline font lock or explicit refresh requested in offline mode"
    );
    let mut fetch = Fetch::new()?;
    let mut locked = Vec::new();
    for src in sources {
        if let Some(old) = prior
            .as_ref()
            .filter(|_| !refresh)
            .and_then(|l| l.sources.iter().find(|p| &p.source == src))
        {
            locked.push(old.clone());
        } else {
            locked.push(
                resolve_one(project, src, &mut fetch)
                    .wrap_err_with(|| format!("Resolving {} ({})", src.family, src.url))?,
            );
        }
    }
    let lock = FontLock {
        version: 1,
        sources: locked,
    };
    let mut bytes = serde_json::to_vec_pretty(&lock)?;
    bytes.push(b'\n');
    let changed = fs::read(project.join(LOCK)).ok().as_deref() != Some(&bytes);
    model::prepare_lock(project, sources, &lock)?;
    save(&project.join(LOCK), &bytes)?;
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stylesheet_preserves_faces_and_rejects_split_character_sets() {
        let base = Url::parse("https://example.org/font/style.css").unwrap();
        let css="@font-face { font-family: Test; font-style: normal; font-weight: 100 900; src: url(../Test.ttf) format('truetype'); }";
        let faces = css_faces(&base, css, "Test").unwrap();
        assert_eq!(faces[0].url.as_str(), "https://example.org/Test.ttf");
        assert_eq!(faces[0].weight, [100, 900]);
        assert!(css_faces(
            &base,
            &css.replace("src:", "unicode-range: U+0000-00FF; src:"),
            "Test"
        )
        .is_err());
        assert!(css_faces(&base, &css.replace("truetype", "woff2"), "Test").is_err());
        assert!(css_faces(&base, css, "Other").is_err());
    }

    #[test]
    fn verifies_offline_face_bytes_license_and_cache_identity() {
        let temp = tempfile::tempdir().unwrap();
        let project = temp.path();
        let src = Source {
            family: "Roboto".into(),
            url: "https://example.org/roboto.ttf".into(),
            license: Some("COPYING".into()),
        };
        let font = include_bytes!("../../pax-std/native-assets/pax-default-fonts/Roboto.ttf");
        let notice = include_bytes!("../../pax-std/native-assets/pax-default-fonts/OFL-Roboto.txt");
        let parsed = ttf_parser::Face::parse(font, 0).unwrap();
        let ranges = coverage(&parsed).unwrap();
        assert!(ranges.iter().any(|r| r[0] <= 65 && r[1] >= 65));
        let face = Face {
            asset_url: src.url.clone(),
            sha256: model::hash(font),
            format: "ttf".into(),
            style: "normal".into(),
            weight: [100, 900],
            coverage: ranges,
            license_source: "COPYING".into(),
            license_sha256: model::hash(notice),
        };
        let cache = project.join(CACHE);
        fs::create_dir(&cache).unwrap();
        fs::write(project.join("COPYING"), notice).unwrap();
        fs::write(cache.join(face.file()), font).unwrap();
        fs::write(cache.join(face.notice()), notice).unwrap();
        let locked = FontLock {
            version: 1,
            sources: vec![LockedSource {
                source: src.clone(),
                faces: vec![face.clone()],
            }],
        };
        fs::write(project.join(LOCK), serde_json::to_vec(&locked).unwrap()).unwrap();
        assert!(!resolve(project, std::slice::from_ref(&src), false).unwrap());
        let (_, root) = model::prepare(project, std::slice::from_ref(&src)).unwrap();
        assert_eq!(fs::read(root.join(CACHE).join(face.file())).unwrap(), font);
        fs::write(cache.join(face.file()), b"corrupt").unwrap();
        assert!(resolve(project, &[src], false)
            .unwrap_err()
            .to_string()
            .contains("checksum"));
    }
}
