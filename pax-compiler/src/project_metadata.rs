use crate::helpers::INTERFACE_DIR_NAME;
use crate::{RunContext, RunTarget};
use color_eyre::eyre;
use eyre::{eyre, WrapErr};
use image::imageops::FilterType;
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use toml_edit::{Document, Item, Table};

mod apple_plist;
use apple_plist::{apply_apple_plists, plist_overlay};

#[derive(Debug, Clone, Default)]
pub struct PaxProjectMetadata {
    manifest_dir: PathBuf,
    package_name: Option<String>,
    package_version: Option<String>,
    common: CommonMetadata,
    dev: DevMetadata,
    web: WebMetadata,
    ios: AppleMetadata,
    ipados: AppleMetadata,
    macos: AppleMetadata,
}

#[derive(Debug, Clone, Default)]
struct DevMetadata {
    hot_reload: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct CommonMetadata {
    title: Option<String>,
    icon: Option<String>,
    bundle_identifier: Option<String>,
    marketing_version: Option<String>,
    build_number: Option<String>,
    development_team: Option<String>,
    info_plist: plist::Dictionary,
}

#[derive(Debug, Clone, Default)]
struct WebMetadata {
    yield_mount: Option<bool>,
    loader_exit: Option<String>,
    loader_prep_headroom_ms: Option<u32>,
    loader_prep_by_route: BTreeMap<String, LoaderPrep>,
    wheel_events: Option<String>,
    background_color: Option<String>,
    title: Option<String>,
    icon: Option<String>,
    favicon: Option<String>,
    site_name: Option<String>,
    site_url: Option<String>,
    social_image: Option<String>,
    social_image_alt: Option<String>,
    server_owned_prefixes: Vec<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
struct LoaderPrep {
    before_exit_ms: u32,
    after_exit_ms: u32,
}

#[derive(Debug, Clone, Default)]
struct AppleMetadata {
    title: Option<String>,
    icon: Option<String>,
    bundle_identifier: Option<String>,
    marketing_version: Option<String>,
    build_number: Option<String>,
    development_team: Option<String>,
    info_plist: plist::Dictionary,
    entitlements: plist::Dictionary,
}

/// Load project metadata and authored Apple plist overlays. Relative source-file
/// paths resolve against Cargo.toml; managed identity/signing conflicts are errors.
pub fn load_project_metadata(project_path: &Path) -> Result<PaxProjectMetadata, eyre::Report> {
    let manifest_path = canonical_manifest_path(project_path)?;
    let manifest_dir = manifest_path
        .parent()
        .ok_or_else(|| eyre!("Project manifest has no parent directory"))?
        .to_path_buf();
    let contents = fs::read_to_string(&manifest_path)
        .wrap_err_with(|| format!("Failed to read `{}`", manifest_path.display()))?;
    load_project_metadata_from_toml(&manifest_dir, &contents).wrap_err_with(|| {
        format!(
            "Failed to parse Pax project metadata in `{}`",
            manifest_path.display()
        )
    })
}

/// Apply metadata to a freshly copied host, preserving native plist value types.
/// Recopy the authored interface before each build so removed overrides disappear.
pub fn apply_copied_interface_metadata(
    ctx: &RunContext,
    pax_dir: &Path,
    metadata: &PaxProjectMetadata,
) -> Result<(), eyre::Report> {
    match ctx.target {
        RunTarget::Web => apply_web_metadata(pax_dir, metadata),
        RunTarget::Windows | RunTarget::Linux | RunTarget::Android => Ok(()),
        RunTarget::macOS | RunTarget::iOS | RunTarget::iPadOS => {
            apply_apple_plists(&ctx.target, pax_dir, metadata)?;
            apply_apple_icon_metadata(&ctx.target, pax_dir, metadata)
        }
    }
}

impl PaxProjectMetadata {
    pub(crate) fn web_server_owned_prefixes(&self) -> &[String] {
        &self.web.server_owned_prefixes
    }

    pub(crate) fn manifest_dir(&self) -> &Path {
        &self.manifest_dir
    }

    pub(crate) fn configured_hot_reload(&self) -> Option<&str> {
        self.dev.hot_reload.as_deref()
    }

    /// Resolve host identity/version build settings. Arbitrary Info.plist values
    /// and entitlements are written into the copied host's property list files.
    pub fn apple_xcode_build_settings(&self, target: &RunTarget) -> Vec<(String, String)> {
        let mut settings = Vec::new();
        if let Some(title) = self.apple_title(target) {
            settings.push((
                "INFOPLIST_KEY_CFBundleDisplayName".to_string(),
                title.clone(),
            ));
            settings.push(("INFOPLIST_KEY_CFBundleName".to_string(), title));
        }
        if let Some(bundle_identifier) = self.apple_bundle_identifier(target) {
            settings.push(("PRODUCT_BUNDLE_IDENTIFIER".to_string(), bundle_identifier));
        }
        if let Some(marketing_version) = self.apple_marketing_version(target) {
            settings.push(("MARKETING_VERSION".to_string(), marketing_version));
        }
        if let Some(build_number) = self.apple_build_number(target) {
            settings.push(("CURRENT_PROJECT_VERSION".to_string(), build_number));
        }
        settings
    }

    pub fn apple_development_team(&self, target: &RunTarget) -> Option<String> {
        self.apple_target_metadata(target)
            .and_then(|metadata| metadata.development_team.clone())
            .or_else(|| {
                if matches!(target, RunTarget::iPadOS) {
                    self.ios.development_team.clone()
                } else {
                    None
                }
            })
            .or_else(|| self.common.development_team.clone())
    }

    pub(crate) fn web_title(&self) -> Option<String> {
        self.web
            .title
            .clone()
            .or_else(|| self.common.title.clone())
            .or_else(|| self.package_name.clone())
    }

    pub(crate) fn web_site_name(&self) -> Option<String> {
        self.web.site_name.clone().or_else(|| self.web_title())
    }

    pub(crate) fn web_site_url(&self) -> Option<&str> {
        self.web.site_url.as_deref()
    }

    pub(crate) fn web_social_image(&self) -> Option<&str> {
        self.web.social_image.as_deref()
    }

    pub(crate) fn web_social_image_alt(&self) -> Option<&str> {
        self.web.social_image_alt.as_deref()
    }

    fn web_favicon_source(&self) -> Option<&str> {
        self.web.favicon.as_deref()
    }

    fn web_icon_source(&self) -> Option<&str> {
        self.web.icon.as_deref().or(self.common.icon.as_deref())
    }

    fn apple_title(&self, target: &RunTarget) -> Option<String> {
        self.apple_target_metadata(target)
            .and_then(|metadata| metadata.title.clone())
            .or_else(|| {
                if matches!(target, RunTarget::iPadOS) {
                    self.ios.title.clone()
                } else {
                    None
                }
            })
            .or_else(|| self.common.title.clone())
            .or_else(|| self.package_name.clone())
    }

    fn apple_icon_source(&self, target: &RunTarget) -> Option<&str> {
        self.apple_target_metadata(target)
            .and_then(|metadata| metadata.icon.as_deref())
            .or_else(|| {
                if matches!(target, RunTarget::iPadOS) {
                    self.ios.icon.as_deref()
                } else {
                    None
                }
            })
            .or(self.common.icon.as_deref())
    }

    pub(crate) fn apple_bundle_identifier(&self, target: &RunTarget) -> Option<String> {
        self.apple_target_metadata(target)
            .and_then(|metadata| metadata.bundle_identifier.clone())
            .or_else(|| {
                if matches!(target, RunTarget::iPadOS) {
                    self.ios.bundle_identifier.clone()
                } else {
                    None
                }
            })
            .or_else(|| self.common.bundle_identifier.clone())
    }

    fn apple_marketing_version(&self, target: &RunTarget) -> Option<String> {
        self.apple_target_metadata(target)
            .and_then(|metadata| metadata.marketing_version.clone())
            .or_else(|| {
                if matches!(target, RunTarget::iPadOS) {
                    self.ios.marketing_version.clone()
                } else {
                    None
                }
            })
            .or_else(|| self.common.marketing_version.clone())
            .or_else(|| self.package_version.clone())
    }

    fn apple_build_number(&self, target: &RunTarget) -> Option<String> {
        self.apple_target_metadata(target)
            .and_then(|metadata| metadata.build_number.clone())
            .or_else(|| {
                if matches!(target, RunTarget::iPadOS) {
                    self.ios.build_number.clone()
                } else {
                    None
                }
            })
            .or_else(|| self.common.build_number.clone())
    }

    fn apple_info_plist(&self, target: &RunTarget) -> plist::Dictionary {
        let mut entries = self.common.info_plist.clone();
        if matches!(target, RunTarget::iPadOS) {
            entries.extend(self.ios.info_plist.clone());
        }
        if let Some(metadata) = self.apple_target_metadata(target) {
            entries.extend(metadata.info_plist.clone());
        }
        entries
    }

    fn apple_entitlements(&self, target: &RunTarget) -> plist::Dictionary {
        let mut entries = plist::Dictionary::new();
        if matches!(target, RunTarget::iPadOS) {
            entries.extend(self.ios.entitlements.clone());
        }
        if let Some(metadata) = self.apple_target_metadata(target) {
            entries.extend(metadata.entitlements.clone());
        }
        entries
    }

    fn apple_target_metadata(&self, target: &RunTarget) -> Option<&AppleMetadata> {
        match target {
            RunTarget::macOS => Some(&self.macos),
            RunTarget::iOS => Some(&self.ios),
            RunTarget::iPadOS => Some(&self.ipados),
            RunTarget::Web | RunTarget::Windows | RunTarget::Linux | RunTarget::Android => None,
        }
    }

    fn resolve_project_path(&self, path: &str) -> PathBuf {
        let path = PathBuf::from(path);
        if path.is_absolute() {
            path
        } else {
            self.manifest_dir.join(path)
        }
    }
}

fn canonical_manifest_path(project_path: &Path) -> Result<PathBuf, eyre::Report> {
    let manifest_path = if project_path.is_dir() {
        project_path.join("Cargo.toml")
    } else {
        project_path.to_path_buf()
    };
    manifest_path.canonicalize().map_err(|err| {
        eyre!(
            "Failed to canonicalize `{}`: {err}",
            manifest_path.display()
        )
    })
}

fn load_project_metadata_from_toml(
    manifest_dir: &Path,
    contents: &str,
) -> Result<PaxProjectMetadata, eyre::Report> {
    let document = contents.parse::<Document>()?;
    let package = document
        .get("package")
        .and_then(Item::as_table)
        .ok_or_else(|| eyre!("Cargo.toml is missing a `[package]` table"))?;

    let package_name = string_field(package, "name", "package.name")?;
    let package_version = string_field(package, "version", "package.version")?;

    let mut metadata = PaxProjectMetadata {
        manifest_dir: manifest_dir.to_path_buf(),
        package_name,
        package_version,
        ..Default::default()
    };

    let Some(pax) = package
        .get("metadata")
        .and_then(Item::as_table)
        .and_then(|metadata| metadata.get("pax"))
        .and_then(Item::as_table)
    else {
        return Ok(metadata);
    };

    if pax.contains_key("loader") {
        return Err(eyre!("package.metadata.pax.loader has been removed. Declare <LoaderPax/>, <LoaderBasic/> or <Loader> in the runnable template."));
    }
    metadata.common = parse_common_metadata(pax, "package.metadata.pax", manifest_dir)?;
    if let Some(dev) = child_table(pax, "dev", "package.metadata.pax.dev")? {
        metadata.dev = parse_dev_metadata(dev, "package.metadata.pax.dev")?;
    }
    if let Some(web) = child_table(pax, "web", "package.metadata.pax.web")? {
        metadata.web = parse_web_metadata(web, "package.metadata.pax.web")?;
    }
    if let Some(ios) = child_table(pax, "ios", "package.metadata.pax.ios")? {
        metadata.ios = parse_apple_metadata(ios, "package.metadata.pax.ios", manifest_dir)?;
    }
    if let Some(ipados) = child_table(pax, "ipados", "package.metadata.pax.ipados")? {
        metadata.ipados =
            parse_apple_metadata(ipados, "package.metadata.pax.ipados", manifest_dir)?;
    }
    if let Some(macos) = child_table(pax, "macos", "package.metadata.pax.macos")? {
        metadata.macos = parse_apple_metadata(macos, "package.metadata.pax.macos", manifest_dir)?;
    }

    Ok(metadata)
}

fn parse_dev_metadata(table: &Table, path: &str) -> Result<DevMetadata, eyre::Report> {
    Ok(DevMetadata {
        hot_reload: string_field(table, "hot_reload", &format!("{path}.hot_reload"))?,
    })
}

fn child_table<'a>(
    table: &'a Table,
    key: &str,
    path: &str,
) -> Result<Option<&'a Table>, eyre::Report> {
    let Some(item) = table.get(key) else {
        return Ok(None);
    };
    item.as_table()
        .map(Some)
        .ok_or_else(|| eyre!("`{path}` must be a TOML table"))
}

fn parse_common_metadata(
    table: &Table,
    path: &str,
    manifest_dir: &Path,
) -> Result<CommonMetadata, eyre::Report> {
    if table.contains_key("entitlements") || table.contains_key("entitlements_file") {
        return Err(eyre!("Entitlements must be configured under `{path}.macos`, `{path}.ios`, or `{path}.ipados`"));
    }
    Ok(CommonMetadata {
        title: string_field(table, "title", &format!("{path}.title"))?,
        icon: string_field(table, "icon", &format!("{path}.icon"))?,
        bundle_identifier: string_field(
            table,
            "bundle_identifier",
            &format!("{path}.bundle_identifier"),
        )?,
        marketing_version: string_field(
            table,
            "marketing_version",
            &format!("{path}.marketing_version"),
        )?,
        build_number: string_field(table, "build_number", &format!("{path}.build_number"))?,
        development_team: string_field(
            table,
            "development_team",
            &format!("{path}.development_team"),
        )?,
        info_plist: plist_overlay(table, "info_plist", path, manifest_dir)?,
    })
}

fn parse_web_metadata(table: &Table, path: &str) -> Result<WebMetadata, eyre::Report> {
    let loader_exit = string_field(table, "loader_exit", &format!("{path}.loader_exit"))?;
    if let Some(mode) = loader_exit.as_deref() {
        if !matches!(mode, "full_mount" | "first_viewport") {
            return Err(eyre!(
                "`{path}.loader_exit` must be `full_mount` or `first_viewport`"
            ));
        }
    }
    let wheel_events = string_field(table, "wheel_events", &format!("{path}.wheel_events"))?;
    if let Some(mode) = wheel_events.as_deref() {
        if !matches!(mode, "passive" | "cancellable") {
            return Err(eyre!(
                "`{path}.wheel_events` must be `passive` or `cancellable`"
            ));
        }
    }
    let metadata = WebMetadata {
        wheel_events,
        loader_exit,
        loader_prep_headroom_ms: table
            .get("loader_prep_headroom_ms")
            .map(|value| loader_ms(value, &format!("{path}.loader_prep_headroom_ms")))
            .transpose()?,
        loader_prep_by_route: parse_loader_prep_by_route(table, path)?,
        yield_mount: table
            .get("yield_mount")
            .map(|value| {
                value
                    .as_bool()
                    .ok_or_else(|| eyre!("`{path}.yield_mount` must be a boolean"))
            })
            .transpose()?,
        background_color: parse_web_background_color(table, path)?,
        server_owned_prefixes: parse_server_owned_prefixes(table, path)?,
        title: string_field(table, "title", &format!("{path}.title"))?,
        icon: string_field(table, "icon", &format!("{path}.icon"))?,
        favicon: string_field(table, "favicon", &format!("{path}.favicon"))?,
        site_name: string_field(table, "site_name", &format!("{path}.site_name"))?,
        site_url: string_field(table, "site_url", &format!("{path}.site_url"))?,
        social_image: string_field(table, "social_image", &format!("{path}.social_image"))?,
        social_image_alt: string_field(
            table,
            "social_image_alt",
            &format!("{path}.social_image_alt"),
        )?,
    };
    if metadata.social_image.is_some() && metadata.social_image_alt.is_none() {
        return Err(eyre!(
            "`{path}.social_image` requires `{path}.social_image_alt`"
        ));
    }
    if metadata.social_image.is_none() && metadata.social_image_alt.is_some() {
        return Err(eyre!(
            "`{path}.social_image_alt` requires `{path}.social_image`"
        ));
    }
    Ok(metadata)
}

fn loader_ms(value: &Item, path: &str) -> eyre::Result<u32> {
    value
        .as_integer()
        .and_then(|ms| u32::try_from(ms).ok())
        .ok_or_else(|| eyre!("`{path}` must be a nonnegative 32-bit integer in milliseconds"))
}

fn parse_loader_prep_by_route(
    table: &Table,
    path: &str,
) -> eyre::Result<BTreeMap<String, LoaderPrep>> {
    let mut routes = BTreeMap::new();
    let Some(item) = table.get("loader_prep_by_route") else {
        return Ok(routes);
    };
    let field = format!("{path}.loader_prep_by_route");
    let entries = item
        .as_table_like()
        .ok_or_else(|| eyre!("`{field}` must be a TOML table"))?;
    for (route, item) in entries.iter() {
        let key = parse_document_path(route, &field)?;
        if key.split('/').any(|segment| segment.starts_with(':')) {
            return Err(eyre!(
                "`{field}` requires exact paths without route parameters: `{route}`"
            ));
        }
        let entry = format!("{field}.{route:?}");
        let settings = item
            .as_table_like()
            .ok_or_else(|| eyre!("`{entry}` must be a TOML table"))?;
        for (name, _) in settings.iter() {
            if !matches!(name, "before_exit_ms" | "after_exit_ms") {
                return Err(eyre!("Unknown field `{entry}.{name}`"));
            }
        }
        let duration = |name: &str| {
            let value = settings
                .get(name)
                .ok_or_else(|| eyre!("Missing `{entry}.{name}`"))?;
            loader_ms(value, &format!("{entry}.{name}"))
        };
        let prep = LoaderPrep {
            before_exit_ms: duration("before_exit_ms")?,
            after_exit_ms: duration("after_exit_ms")?,
        };
        if routes.insert(key, prep).is_some() {
            return Err(eyre!("Duplicate normalized path `{route}` in `{field}`"));
        }
    }
    Ok(routes)
}

fn parse_web_background_color(table: &Table, path: &str) -> Result<Option<String>, eyre::Report> {
    let Some(color) = string_field(
        table,
        "background_color",
        &format!("{path}.background_color"),
    )?
    else {
        return Ok(None);
    };
    let hex = color.strip_prefix('#').unwrap_or("");
    if !matches!(hex.len(), 3 | 6) || !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(eyre!(
            "`{path}.background_color` must be an opaque hex color (#RGB or #RRGGBB)"
        ));
    }
    Ok(Some(color.to_ascii_lowercase()))
}

fn parse_server_owned_prefixes(table: &Table, path: &str) -> Result<Vec<String>, eyre::Report> {
    let Some(item) = table.get("server_owned_prefixes") else {
        return Ok(Vec::new());
    };
    let field = format!("{path}.server_owned_prefixes");
    let values = item
        .as_array()
        .ok_or_else(|| eyre!("`{field}` must be an array of paths"))?;
    let mut prefixes = Vec::new();
    for value in values {
        let value = value
            .as_str()
            .ok_or_else(|| eyre!("`{field}` entries must be strings"))?;
        let prefix = parse_document_path(value, &field)?;
        if !prefixes.contains(&prefix) {
            prefixes.push(prefix);
        }
    }
    Ok(prefixes)
}

fn parse_document_path(value: &str, field: &str) -> eyre::Result<String> {
    let invalid = || {
        eyre!("Invalid `{field}` entry `{value}`: expected a root-relative path without wildcards, query, fragment, backslashes, whitespace, empty segments, or dot segments")
    };
    if !value.starts_with('/')
        || value.contains("//")
        || value
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '?' | '#' | '\\' | '*'))
    {
        return Err(invalid());
    }
    let normalized = normalize_url_path(value);
    if normalized
        .split('/')
        .any(|segment| matches!(segment, "." | ".."))
    {
        return Err(invalid());
    }
    // Require well-formed escapes; keep reserved characters encoded so an
    // encoded slash does not become a path-segment boundary.
    let bytes = value.as_bytes();
    for (i, byte) in bytes.iter().enumerate() {
        if *byte == b'%'
            && (i + 2 >= bytes.len()
                || !bytes[i + 1].is_ascii_hexdigit()
                || !bytes[i + 2].is_ascii_hexdigit())
        {
            return Err(invalid());
        }
    }
    let url = reqwest::Url::parse(&format!("https://pax.invalid{normalized}"))?;
    let mut path = normalize_url_path(url.path());
    if path.len() > 1 && path.ends_with('/') {
        path.pop();
    }
    Ok(path)
}

// Match URL spellings consistently with the web chassis: decode unreserved
// ASCII escapes, but preserve encoded separators and other reserved bytes.
pub(crate) fn normalize_url_path(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut output = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(a), Some(b)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            ) {
                let decoded = (a * 16 + b) as u8;
                if decoded.is_ascii_alphanumeric() || b"-._~".contains(&decoded) {
                    output.push(decoded);
                } else {
                    output.extend_from_slice(format!("%{decoded:02X}").as_bytes());
                }
                i += 3;
                continue;
            }
        }
        output.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(output).expect("normalizing ASCII escapes preserves UTF-8")
}

pub(crate) fn is_server_owned_path(path: &str, prefixes: &[String]) -> bool {
    let path = normalize_url_path(path);
    prefixes.iter().any(|prefix| {
        prefix == "/"
            || path == *prefix
            || path
                .strip_prefix(prefix)
                .is_some_and(|tail| tail.starts_with('/'))
    })
}

fn parse_apple_metadata(
    table: &Table,
    path: &str,
    manifest_dir: &Path,
) -> Result<AppleMetadata, eyre::Report> {
    Ok(AppleMetadata {
        title: string_field(table, "title", &format!("{path}.title"))?,
        icon: string_field(table, "icon", &format!("{path}.icon"))?,
        bundle_identifier: string_field(
            table,
            "bundle_identifier",
            &format!("{path}.bundle_identifier"),
        )?,
        marketing_version: string_field(
            table,
            "marketing_version",
            &format!("{path}.marketing_version"),
        )?,
        build_number: string_field(table, "build_number", &format!("{path}.build_number"))?,
        development_team: string_field(
            table,
            "development_team",
            &format!("{path}.development_team"),
        )?,
        info_plist: plist_overlay(table, "info_plist", path, manifest_dir)?,
        entitlements: plist_overlay(table, "entitlements", path, manifest_dir)?,
    })
}

fn string_field(table: &Table, key: &str, path: &str) -> Result<Option<String>, eyre::Report> {
    let Some(item) = table.get(key) else {
        return Ok(None);
    };
    item.as_str()
        .map(|value| Some(value.to_string()))
        .ok_or_else(|| eyre!("`{path}` must be a string"))
}

fn apply_web_metadata(pax_dir: &Path, metadata: &PaxProjectMetadata) -> Result<(), eyre::Report> {
    let interface_path = pax_dir.join(INTERFACE_DIR_NAME).join("web");
    let index_path = interface_path.join("index.html");
    if !index_path.exists() {
        return Ok(());
    }

    let mut html = fs::read_to_string(&index_path)?;
    if let Some(title) = metadata.web_title() {
        html = set_or_insert_html_title(&html, &title);
    }
    if let Some(favicon_href) = materialize_web_favicon(&interface_path, metadata)? {
        html = set_or_insert_favicon_link(&html, &favicon_href);
    }
    html = set_web_background_color(&html, metadata.web.background_color.as_deref())?;
    html = set_default_loader_preview(&html, false)?;
    let wheel_events = metadata.web.wheel_events.as_deref().unwrap_or("passive");
    let loader_exit = metadata.web.loader_exit.as_deref().unwrap_or("full_mount");
    let yield_mount = metadata.web.yield_mount.unwrap_or(true);
    let mut config = json!({
        "server_owned_prefixes": metadata.web_server_owned_prefixes(),
        "yield_mount": yield_mount,
        "loader_exit": loader_exit,
        "wheel_events": wheel_events,
    });
    if let Some(ms) = metadata.web.loader_prep_headroom_ms {
        config["loader_prep_headroom_ms"] = json!(ms);
    }
    if !metadata.web.loader_prep_by_route.is_empty() {
        config["loader_prep_by_route"] = json!(metadata.web.loader_prep_by_route);
    }
    html = set_web_config(&html, &config)?;
    fs::write(
        interface_path.join("pax-web-config.json"),
        serde_json::to_vec(&config)?,
    )?;
    fs::write(index_path, html)?;
    Ok(())
}

pub(crate) fn load_web_server_owned_prefixes(output: &Path) -> std::io::Result<Vec<String>> {
    let bytes = match fs::read(output.join("pax-web-config.json")) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    #[derive(serde::Deserialize)]
    struct NavigationConfig {
        server_owned_prefixes: Vec<String>,
    }
    let config: NavigationConfig = serde_json::from_slice(&bytes).map_err(std::io::Error::other)?;
    Ok(config.server_owned_prefixes)
}

fn set_web_background_color(html: &str, color: Option<&str>) -> Result<String, eyre::Report> {
    const START: &str = "<!-- pax-background:start -->";
    const END: &str = "<!-- pax-background:end -->";
    let mut html = html.to_owned();
    if let Some(start) = html.find(START) {
        let end = html[start..]
            .find(END)
            .ok_or_else(|| eyre!("Unclosed Pax web background block"))?
            + start
            + END.len();
        html.replace_range(start..end, "");
    }
    let Some(color) = color else {
        return Ok(html);
    };
    // Install before scripts/stylesheets so the host paints correctly even while
    // the interface bundle or cartridge is still loading. The parser validates
    // the color as hex before it can reach this CSS context.
    let lower = html.to_ascii_lowercase();
    let position = lower
        .find("<head")
        .and_then(|start| lower[start..].find('>').map(|end| start + end + 1))
        .unwrap_or(0);
    let block = format!("{START}<style>html,body,#mount{{background-color:{color}}}</style>{END}");
    html.insert_str(position, &block);
    Ok(html)
}

const MOUNT: &str = r#"<div id="mount">"#;
const PREVIEW_START: &str = "<!-- pax-default-loader:start -->";
const PREVIEW_END: &str = "<!-- pax-default-loader:end -->";

// The reader must remain a sibling of the mount, including for print. Only
// skip the stock mount when it contains exactly the generated preview.
pub(crate) fn after_preview_mount(body: &str) -> Option<&str> {
    let preview = body
        .trim_start()
        .strip_prefix(MOUNT)?
        .strip_prefix(PREVIEW_START)?;
    let (_, rest) = preview.split_once(PREVIEW_END)?;
    rest.trim_start().strip_prefix("</div>")
}

// Only the stock entry page has this mount point. Keep project-supplied hosts
// in control of their own markup and remove stale previews on a cached rebuild.
pub(crate) fn apply_web_delivery(
    pax_dir: &Path,
    delivery: &pax_codegen::web_delivery::WebDelivery,
) -> eyre::Result<()> {
    let path = pax_dir.join(INTERFACE_DIR_NAME).join("web/index.html");
    if !path.is_file() {
        return Ok(());
    }
    let input = fs::read_to_string(&path)?;
    let paths: Vec<_> = delivery
        .entries
        .iter()
        .filter(|(_, e)| e.preview)
        .map(|(p, _)| p)
        .collect();
    let mut html = set_default_loader_preview(&input, delivery.preview || !paths.is_empty())?;
    if !delivery.preview && !paths.is_empty() {
        // The fallback document can answer several paths. Keep the SVG
        // inert until selection, even if the network stops mid-document.
        let encoded = serde_json::to_string(&paths)?.replace('<', "\\u003c");
        let script =
            include_str!("../files/route-loader-preview.js").replace("PAX_PREVIEW_PATHS", &encoded);
        let end = format!("</template><script>{script}</script>{PREVIEW_END}");
        html = html
            .replacen(PREVIEW_START, &format!("{PREVIEW_START}<template>"), 1)
            .replacen(PREVIEW_END, &end, 1);
    }
    if html != input {
        fs::write(path, html)?;
    }
    Ok(())
}

fn set_default_loader_preview(html: &str, enabled: bool) -> Result<String, eyre::Report> {
    let mut html = html.to_owned();
    if let Some(start) = html.find(PREVIEW_START) {
        let end = html[start..]
            .find(PREVIEW_END)
            .ok_or_else(|| eyre!("Unclosed Pax default loader block"))?
            + start
            + PREVIEW_END.len();
        html.replace_range(start..end, "");
    }
    if enabled {
        if let Some(start) = html.find(MOUNT) {
            // Match LoaderPax's 200×160 group and StaticPaxLogo's
            // dark banner/post paint order. Keep the fractional SVG origin
            // and clip the 15% fill at 27.6px for high-DPI handoff.
            let preview = include_str!("../files/default-loader.html");
            html.insert_str(
                start + MOUNT.len(),
                &format!("{PREVIEW_START}{preview}{PREVIEW_END}"),
            );
        }
    }
    Ok(html)
}

fn set_web_config(html: &str, config: &serde_json::Value) -> Result<String, eyre::Report> {
    const START: &str = "<!-- pax-web-config:start -->";
    const END: &str = "<!-- pax-web-config:end -->";
    // JSON is data, not executable bootstrap code. Escape '<' so a configured
    // path cannot terminate the script element, including in custom interfaces.
    let json = serde_json::to_string(config)?.replace('<', "\\u003c");
    let block = format!(
        "{START}\n<script type=\"application/json\" id=\"pax-web-config\">{json}</script>\n{END}\n"
    );
    if let Some(start) = html.find(START) {
        let end = html[start..]
            .find(END)
            .ok_or_else(|| eyre!("Unclosed Pax web configuration block"))?
            + start
            + END.len();
        return Ok(format!(
            "{}{}{}",
            &html[..start],
            block.trim_end(),
            &html[end..]
        ));
    }
    let position = html.to_ascii_lowercase().find("</head>").unwrap_or(0);
    Ok(format!(
        "{}{}{}",
        &html[..position],
        block,
        &html[position..]
    ))
}

fn materialize_web_favicon(
    interface_path: &Path,
    metadata: &PaxProjectMetadata,
) -> Result<Option<String>, eyre::Report> {
    if let Some(favicon_source) = metadata.web_favicon_source() {
        let source = metadata.resolve_project_path(favicon_source);
        ensure_asset_exists(&source)?;
        let extension = source
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("ico");
        let file_name = format!("pax-favicon.{extension}");
        fs::copy(&source, interface_path.join(&file_name))?;
        return Ok(Some(file_name));
    }

    let Some(icon_source) = metadata.web_icon_source() else {
        return Ok(None);
    };
    let source = metadata.resolve_project_path(icon_source);
    ensure_asset_exists(&source)?;
    write_resized_square_png(&source, &interface_path.join("pax-favicon.png"), 64, false)?;
    Ok(Some("pax-favicon.png".to_string()))
}

fn set_or_insert_html_title(html: &str, title: &str) -> String {
    let escaped_title = escape_html_text(title);
    let lower = html.to_lowercase();
    if let Some(start) = lower.find("<title>") {
        if let Some(relative_end) = lower[start..].find("</title>") {
            let content_start = start + "<title>".len();
            let end = start + relative_end;
            let mut output = String::new();
            output.push_str(&html[..content_start]);
            output.push_str(&escaped_title);
            output.push_str(&html[end..]);
            return output;
        }
    }

    if let Some(head_end) = lower.find("</head>") {
        let mut output = String::new();
        output.push_str(&html[..head_end]);
        output.push_str("        <title>");
        output.push_str(&escaped_title);
        output.push_str("</title>\n");
        output.push_str(&html[head_end..]);
        return output;
    }

    format!("<title>{escaped_title}</title>\n{html}")
}

fn set_or_insert_favicon_link(html: &str, href: &str) -> String {
    let without_existing_icon_links = html
        .lines()
        .filter(|line| {
            let lower = line.to_lowercase();
            !(lower.contains("rel=\"icon\"")
                || lower.contains("rel='icon'")
                || lower.contains("rel=icon"))
        })
        .collect::<Vec<_>>()
        .join("\n");
    let lower = without_existing_icon_links.to_lowercase();
    let link = format!(
        "        <link rel=\"icon\" href=\"{}\">\n",
        escape_html_attr(href)
    );

    if let Some(head_end) = lower.find("</head>") {
        let mut output = String::new();
        output.push_str(&without_existing_icon_links[..head_end]);
        output.push_str(&link);
        output.push_str(&without_existing_icon_links[head_end..]);
        return output;
    }

    format!("{link}{without_existing_icon_links}")
}

fn escape_html_text(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn escape_html_attr(value: &str) -> String {
    escape_html_text(value).replace('"', "&quot;")
}

fn apply_apple_icon_metadata(
    target: &RunTarget,
    pax_dir: &Path,
    metadata: &PaxProjectMetadata,
) -> Result<(), eyre::Report> {
    let Some(icon_source) = metadata.apple_icon_source(target) else {
        return Ok(());
    };
    let source = metadata.resolve_project_path(icon_source);
    ensure_asset_exists(&source)?;

    match target {
        RunTarget::macOS => {
            let app_iconset_path = pax_dir
                .join(INTERFACE_DIR_NAME)
                .join("macos")
                .join("pax-app-macos")
                .join("pax-app-macos")
                .join("Assets.xcassets")
                .join("AppIcon.appiconset");
            write_macos_app_icon_set(&source, &app_iconset_path)
        }
        RunTarget::iOS | RunTarget::iPadOS => {
            let app_iconset_path = pax_dir
                .join(INTERFACE_DIR_NAME)
                .join("ios")
                .join("pax-app-ios")
                .join("pax-app-ios")
                .join("Assets.xcassets")
                .join("AppIcon.appiconset");
            write_ios_app_icon_set(&source, &app_iconset_path)
        }
        RunTarget::Web | RunTarget::Windows | RunTarget::Linux | RunTarget::Android => Ok(()),
    }
}

fn ensure_asset_exists(path: &Path) -> Result<(), eyre::Report> {
    if path.is_file() {
        Ok(())
    } else {
        Err(eyre!(
            "Pax project metadata asset `{}` does not exist",
            path.display()
        ))
    }
}

fn write_ios_app_icon_set(source: &Path, app_iconset_path: &Path) -> Result<(), eyre::Report> {
    fs::create_dir_all(app_iconset_path)?;
    remove_pngs(app_iconset_path)?;
    let file_name = "pax-icon-ios-1024.png";
    write_resized_square_png(source, &app_iconset_path.join(file_name), 1024, true)?;
    let contents = json!({
        "images": [
            {
                "filename": file_name,
                "idiom": "universal",
                "platform": "ios",
                "size": "1024x1024"
            }
        ],
        "info": {
            "author": "xcode",
            "version": 1
        }
    });
    fs::write(
        app_iconset_path.join("Contents.json"),
        serde_json::to_string_pretty(&contents)?,
    )?;
    Ok(())
}

fn write_macos_app_icon_set(source: &Path, app_iconset_path: &Path) -> Result<(), eyre::Report> {
    fs::create_dir_all(app_iconset_path)?;
    remove_pngs(app_iconset_path)?;

    let variants = [
        ("pax-icon-macos-16.png", "16x16", "1x", 16u32),
        ("pax-icon-macos-16@2x.png", "16x16", "2x", 32u32),
        ("pax-icon-macos-32.png", "32x32", "1x", 32u32),
        ("pax-icon-macos-32@2x.png", "32x32", "2x", 64u32),
        ("pax-icon-macos-128.png", "128x128", "1x", 128u32),
        ("pax-icon-macos-128@2x.png", "128x128", "2x", 256u32),
        ("pax-icon-macos-256.png", "256x256", "1x", 256u32),
        ("pax-icon-macos-256@2x.png", "256x256", "2x", 512u32),
        ("pax-icon-macos-512.png", "512x512", "1x", 512u32),
        ("pax-icon-macos-512@2x.png", "512x512", "2x", 1024u32),
    ];

    for (file_name, _, _, size) in variants {
        write_resized_square_png(source, &app_iconset_path.join(file_name), size, false)?;
    }

    let images = variants
        .iter()
        .map(|(file_name, size, scale, _)| {
            json!({
                "filename": file_name,
                "idiom": "mac",
                "scale": scale,
                "size": size
            })
        })
        .collect::<Vec<_>>();
    let contents = json!({
        "images": images,
        "info": {
            "author": "xcode",
            "version": 1
        }
    });
    fs::write(
        app_iconset_path.join("Contents.json"),
        serde_json::to_string_pretty(&contents)?,
    )?;
    Ok(())
}

fn remove_pngs(dir: &Path) -> Result<(), eyre::Report> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path
            .extension()
            .and_then(|extension| extension.to_str())
            .map(|extension| extension.eq_ignore_ascii_case("png"))
            .unwrap_or(false)
        {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

fn write_resized_square_png(
    source: &Path,
    dest: &Path,
    size: u32,
    require_opaque: bool,
) -> Result<(), eyre::Report> {
    let image = image::open(source)
        .wrap_err_with(|| format!("Failed to read icon image `{}`", source.display()))?;
    if image.width() != image.height() {
        return Err(eyre!(
            "Pax project icon `{}` must be square, got {}x{}",
            source.display(),
            image.width(),
            image.height()
        ));
    }
    if require_opaque && image_has_transparency(&image) {
        return Err(eyre!(
            "Pax iOS app icon `{}` must be opaque; transparent pixels are not valid for App Store icons",
            source.display()
        ));
    }

    let resized = image.resize_exact(size, size, FilterType::Lanczos3);
    if require_opaque {
        resized.to_rgb8().save(dest)?;
    } else {
        resized.save(dest)?;
    }
    Ok(())
}

fn image_has_transparency(image: &image::DynamicImage) -> bool {
    image.to_rgba8().pixels().any(|pixel| pixel.0[3] < 255)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loading_is_defined_by_templates() {
        for value in ["false", "true", "0", "\"crate::BootScreen\""] {
            let error = load_project_metadata_from_toml(
                Path::new("."),
                &format!("[package.metadata.pax]\nloader = {value}"),
            )
            .unwrap_err();
            assert!(error.to_string().contains("runnable template"));
        }
    }

    #[test]
    fn server_owned_prefixes_are_validated_and_normalized() {
        let metadata = load(
            r#"[package.metadata.pax.web]
            server_owned_prefixes = ["/blog/", "/%62log", "/café", "/downloads/a%2fb"]"#,
        );
        assert_eq!(
            metadata.web_server_owned_prefixes(),
            &["/blog", "/caf%C3%A9", "/downloads/a%2Fb"]
        );
        for path in [
            "/blog",
            "/blog/",
            "/blog/post",
            "/%62log/post",
            "/caf%c3%a9/post",
        ] {
            assert!(
                is_server_owned_path(path, metadata.web_server_owned_prefixes()),
                "{path}"
            );
        }
        for path in ["/blogger", "/Blog", "/blog%2fpost", "/downloads/a/b"] {
            assert!(
                !is_server_owned_path(path, metadata.web_server_owned_prefixes()),
                "{path}"
            );
        }
        assert!(load("[package]\nname = \"app\"")
            .web_server_owned_prefixes()
            .is_empty());
        for value in [
            "false",
            "[42]",
            r#"["blog"]"#,
            r#"["//other.example/blog"]"#,
            r#"["/blog?x=1"]"#,
            r#"["/blog#part"]"#,
            r#"["/blog/*"]"#,
            r#"["/blog/../other"]"#,
            r#"["/blog/%2e%2e"]"#,
            r#"["/blog//post"]"#,
            r#"["/blog with spaces"]"#,
            r#"["/blog/%xx"]"#,
            r#"["/blog\\post"]"#,
        ] {
            let source = format!("[package.metadata.pax.web]\nserver_owned_prefixes = {value}");
            assert!(
                load_project_metadata_from_toml(Path::new("/tmp"), &source).is_err(),
                "{source}"
            );
        }
        let root = load(
            r#"[package.metadata.pax.web]
            server_owned_prefixes = ["/"]"#,
        );
        assert!(is_server_owned_path(
            "/anything",
            root.web_server_owned_prefixes()
        ));
    }

    #[test]
    fn navigation_config_is_safe_json_and_replaced_on_rebuild() {
        let html = "<html><head></head><body>app</body></html>";
        let updated = set_web_config(
            html,
            &json!({"server_owned_prefixes": ["/</script><script>alert(1)</script>"]}),
        )
        .unwrap();
        let config = json!({"loader_exit":"full_mount","server_owned_prefixes":["/blog"],"wheel_events":"passive","yield_mount":false});
        assert_eq!(updated.matches("</script>").count(), 1);
        assert!(updated.contains("\\u003c/script>"));
        let updated = set_web_config(&updated, &config).unwrap();
        assert_eq!(updated.matches("id=\"pax-web-config\"").count(), 1);
        assert!(updated.contains(
            r#"{"loader_exit":"full_mount","server_owned_prefixes":["/blog"],"wheel_events":"passive","yield_mount":false}"#
        ));
        assert!(!updated.contains("alert"));
        assert_eq!(updated, set_web_config(&updated, &config).unwrap());
    }

    #[test]
    fn web_mounting_yields_by_default_and_explicit_overrides_are_replaced_on_rebuild() {
        let dir = tempfile::tempdir().unwrap();
        let interface = dir.path().join(INTERFACE_DIR_NAME).join("web");
        fs::create_dir_all(&interface).unwrap();
        fs::write(
            interface.join("index.html"),
            "<html><head></head><body></body></html>",
        )
        .unwrap();
        for (source, expected) in [
            ("[package.metadata.pax.web]\nyield_mount = false", false),
            ("[package]\nname = \"app\"", true),
            ("[package.metadata.pax.web]", true),
            ("[package.metadata.pax.web]\nyield_mount = true", true),
        ] {
            apply_web_metadata(dir.path(), &load(source)).unwrap();
            let config: serde_json::Value =
                serde_json::from_slice(&fs::read(interface.join("pax-web-config.json")).unwrap())
                    .unwrap();
            assert_eq!(config["yield_mount"], expected);
            let html = fs::read_to_string(interface.join("index.html")).unwrap();
            assert_eq!(html.matches("\"yield_mount\"").count(), 1);
            assert!(html.contains(&format!("\"yield_mount\":{expected}")));
        }
        for invalid in ["\"true\"", "1", "[]"] {
            let source = format!("[package.metadata.pax.web]\nyield_mount = {invalid}");
            assert!(load_project_metadata_from_toml(dir.path(), &source).is_err());
        }
    }

    #[test]
    fn loader_exit_policy_is_validated_exported_and_reset_on_rebuild() {
        let dir = tempfile::tempdir().unwrap();
        let interface = dir.path().join(INTERFACE_DIR_NAME).join("web");
        fs::create_dir_all(&interface).unwrap();
        fs::write(interface.join("index.html"), "<html><head></head></html>").unwrap();
        for mode in ["full_mount", "first_viewport"] {
            let metadata = load(&format!(
                "[package.metadata.pax.web]\nloader_exit = \"{mode}\""
            ));
            apply_web_metadata(dir.path(), &metadata).unwrap();
            let config: serde_json::Value =
                serde_json::from_slice(&fs::read(interface.join("pax-web-config.json")).unwrap())
                    .unwrap();
            assert_eq!(config["loader_exit"], mode);
            assert!(fs::read_to_string(interface.join("index.html"))
                .unwrap()
                .contains(&format!("\"loader_exit\":\"{mode}\"")));
        }
        apply_web_metadata(dir.path(), &load("[package]\nname = \"app\"")).unwrap();
        let config: serde_json::Value =
            serde_json::from_slice(&fs::read(interface.join("pax-web-config.json")).unwrap())
                .unwrap();
        assert_eq!(config["loader_exit"], "full_mount");
        assert!(fs::read_to_string(interface.join("index.html"))
            .unwrap()
            .contains("\"loader_exit\":\"full_mount\""));
        for invalid in ["true", "1", "[]", "\"viewport\"", "\"\""] {
            let source = format!("[package.metadata.pax.web]\nloader_exit = {invalid}");
            assert!(load_project_metadata_from_toml(dir.path(), &source).is_err());
        }
    }

    #[test]
    fn loader_headroom_accepts_whole_milliseconds_and_clears_an_old_override() {
        let dir = tempfile::tempdir().unwrap();
        let interface = dir.path().join(INTERFACE_DIR_NAME).join("web");
        fs::create_dir_all(&interface).unwrap();
        fs::write(interface.join("index.html"), "<html><head></head></html>").unwrap();
        for ms in [Some(0_u32), Some(350), Some(u32::MAX), None] {
            let field = ms.map_or(String::new(), |n| format!("loader_prep_headroom_ms = {n}"));
            apply_web_metadata(
                dir.path(),
                &load(&format!("[package.metadata.pax.web]\n{field}")),
            )
            .unwrap();
            let config = fs::read_to_string(interface.join("pax-web-config.json")).unwrap();
            let html = fs::read_to_string(interface.join("index.html")).unwrap();
            assert!(html.contains(&config));
            let parsed: serde_json::Value = serde_json::from_str(&config).unwrap();
            assert_eq!(
                parsed.get("loader_prep_headroom_ms").cloned(),
                ms.map(|n| json!(n))
            );
        }
        for invalid in ["-1", "1.5", "4294967296", "\"200\"", "true"] {
            let source = format!("[package.metadata.pax.web]\nloader_prep_headroom_ms = {invalid}");
            assert!(load_project_metadata_from_toml(dir.path(), &source).is_err());
        }
    }

    #[test]
    fn loader_prep_by_route_normalizes_exact_paths_and_clears_on_rebuild() {
        let dir = tempfile::tempdir().unwrap();
        let interface = dir.path().join(INTERFACE_DIR_NAME).join("web");
        fs::create_dir_all(&interface).unwrap();
        fs::write(interface.join("index.html"), "<html><head></head></html>").unwrap();
        let source = r#"[package.metadata.pax.web.loader_prep_by_route]
            "/%63atalog/" = { before_exit_ms = 600, after_exit_ms = 0 }
            "/" = { before_exit_ms = 0, after_exit_ms = 4294967295 }
            "/a%2fb" = { before_exit_ms = 1, after_exit_ms = 2 }"#;
        let expected = json!({
            "/catalog": {"before_exit_ms": 600, "after_exit_ms": 0},
            "/": {"before_exit_ms": 0, "after_exit_ms": u32::MAX},
            "/a%2Fb": {"before_exit_ms": 1, "after_exit_ms": 2},
        });
        for (input, routes) in [
            (source, Some(&expected)),
            ("[package.metadata.pax.web.loader_prep_by_route]", None),
            ("[package]", None),
        ] {
            apply_web_metadata(dir.path(), &load(input)).unwrap();
            let config = fs::read_to_string(interface.join("pax-web-config.json")).unwrap();
            let html = fs::read_to_string(interface.join("index.html")).unwrap();
            assert!(html.contains(&config));
            let parsed: serde_json::Value = serde_json::from_str(&config).unwrap();
            assert_eq!(parsed.get("loader_prep_by_route"), routes);
        }
    }

    #[test]
    fn loader_prep_by_route_rejects_ambiguous_paths_and_invalid_durations() {
        let reject = |input: &str| {
            let source = format!("[package.metadata.pax.web]\n{input}");
            let error = load_project_metadata_from_toml(Path::new("."), &source).unwrap_err();
            assert!(
                error.to_string().contains("loader_prep_by_route"),
                "{error}"
            );
        };
        reject("loader_prep_by_route = false");
        let field = "[package.metadata.pax.web.loader_prep_by_route]";
        let valid = "{ before_exit_ms = 600, after_exit_ms = 0 }";
        for path in [
            "a", "//a", "/a/b?c", "/a#b", "/a/*", "/:id", "/a/%2e", "/a%xx",
        ] {
            reject(&format!("{field}\n{path:?} = {valid}"));
        }
        reject(&format!("{field}\n\"/a/\" = {valid}\n\"/%61\" = {valid}"));
        for settings in [
            "600",
            "{ before_exit_ms = 100 }",
            "{ before_exit_ms = -1, after_exit_ms = 0 }",
            "{ before_exit_ms = 0, after_exit_ms = 4294967296 }",
            "{ before_exit_ms = 1.5, after_exit_ms = 0 }",
            "{ before_exit_ms = 1, after_exit_ms = true }",
            "{ before_exit_ms = 1, after_exit_ms = 2, extra = 3 }",
        ] {
            reject(&format!("{field}\n\"/a\" = {settings}"));
        }
    }

    #[test]
    fn wheel_policy_is_validated_exported_and_reset_on_rebuild() {
        let dir = tempfile::tempdir().unwrap();
        let interface = dir.path().join(INTERFACE_DIR_NAME).join("web");
        fs::create_dir_all(&interface).unwrap();
        fs::write(interface.join("index.html"), "<html><head></head></html>").unwrap();
        for mode in ["cancellable", "passive"] {
            let metadata = load(&format!(
                "[package.metadata.pax.web]\nwheel_events = \"{mode}\""
            ));
            apply_web_metadata(dir.path(), &metadata).unwrap();
            let config: serde_json::Value =
                serde_json::from_slice(&fs::read(interface.join("pax-web-config.json")).unwrap())
                    .unwrap();
            assert_eq!(config["wheel_events"], mode);
            assert!(fs::read_to_string(interface.join("index.html"))
                .unwrap()
                .contains(&format!("\"wheel_events\":\"{mode}\"")));
        }
        apply_web_metadata(dir.path(), &load("[package]\nname = \"app\"")).unwrap();
        assert!(fs::read_to_string(interface.join("index.html"))
            .unwrap()
            .contains("\"wheel_events\":\"passive\""));
        for invalid in ["true", "1", "[]", "\"cancelable\"", "\"\""] {
            let source = format!("[package.metadata.pax.web]\nwheel_events = {invalid}");
            assert!(load_project_metadata_from_toml(dir.path(), &source).is_err());
        }
    }

    #[test]
    fn web_interface_and_local_server_receive_the_same_navigation_policy() {
        let dir = tempfile::tempdir().unwrap();
        let interface = dir.path().join(INTERFACE_DIR_NAME).join("web");
        fs::create_dir_all(&interface).unwrap();
        fs::write(
            interface.join("index.html"),
            "<html><head></head><body>app</body></html>",
        )
        .unwrap();
        assert!(load_web_server_owned_prefixes(&interface)
            .unwrap()
            .is_empty());
        let metadata = load(
            r#"[package.metadata.pax.web]
            server_owned_prefixes = ["/blog/"]"#,
        );
        apply_web_metadata(dir.path(), &metadata).unwrap();
        assert_eq!(
            load_web_server_owned_prefixes(&interface).unwrap(),
            vec!["/blog"]
        );
        let html = fs::read_to_string(interface.join("index.html")).unwrap();
        assert!(html.contains(
            r#"{"loader_exit":"full_mount","server_owned_prefixes":["/blog"],"wheel_events":"passive","yield_mount":true}"#
        ));
        apply_web_metadata(dir.path(), &load("[package]\nname = \"app\"")).unwrap();
        assert!(load_web_server_owned_prefixes(&interface)
            .unwrap()
            .is_empty());
        assert!(!fs::read_to_string(interface.join("index.html"))
            .unwrap()
            .contains("/blog"));
    }

    #[test]
    fn only_the_default_loader_gets_an_inline_preview_before_the_interface() {
        let dir = tempfile::tempdir().unwrap();
        let interface = dir.path().join(INTERFACE_DIR_NAME).join("web");
        fs::create_dir_all(&interface).unwrap();
        let path = interface.join("index.html");
        fs::write(
            &path,
            include_str!("../files/interfaces/web/public/index.html"),
        )
        .unwrap();
        for loader in [true, true, false, true, false] {
            apply_web_metadata(dir.path(), &load("[package]")).unwrap();
            let shell =
                set_default_loader_preview(&fs::read_to_string(&path).unwrap(), loader).unwrap();
            let html = crate::static_document::package(&shell, "<p>Reader text</p>", "/");
            fs::write(&path, &html).unwrap();
            assert_eq!(html.matches("Reader text").count(), 1);
            let article = html.find("<article").unwrap();
            assert!(article < html.find("pax-interface-web.js").unwrap());
            let previews = html.matches("<!-- pax-default-loader:start -->").count();
            assert_eq!(previews, usize::from(loader));
            if loader {
                let (_, rest) = html.split_once(PREVIEW_END).unwrap();
                assert!(rest
                    .trim_start()
                    .starts_with("</div><!-- pax-static-document:start -->"));
                assert!(html.find(r#"class="pax-track""#).unwrap() < article);
            } else {
                assert!(article < html.find(MOUNT).unwrap());
            }
        }
    }

    #[test]
    fn routed_preview_is_inert_until_matching_and_is_removed_on_rebuild() {
        use pax_codegen::web_delivery::{Entry, WebDelivery};
        let dir = tempfile::tempdir().unwrap();
        let interface = dir.path().join(INTERFACE_DIR_NAME).join("web");
        fs::create_dir_all(&interface).unwrap();
        let path = interface.join("index.html");
        fs::write(
            &path,
            include_str!("../files/interfaces/web/public/index.html"),
        )
        .unwrap();
        let mut plan = WebDelivery::default();
        for (name, preview) in [("/a", true), ("/b", false), ("/unsafe</script>", true)] {
            plan.entries.insert(
                name.into(),
                Entry {
                    site: None,
                    preview,
                },
            );
        }
        for _ in 0..2 {
            apply_web_delivery(dir.path(), &plan).unwrap();
            let page = fs::read_to_string(&path).unwrap();
            let block = page
                .split_once(PREVIEW_START)
                .unwrap()
                .1
                .split_once(PREVIEW_END)
                .unwrap()
                .0;
            assert_eq!(page.matches(PREVIEW_START).count(), 1);
            assert!(block.starts_with("<template>"));
            assert!(block.contains(r#""/a""#));
            assert!(!block.contains(r#""/b""#));
            assert!(!block.contains("PAX_PREVIEW_PATHS"));
            assert!(!block.contains("/unsafe</script>"));
        }
        apply_web_delivery(dir.path(), &WebDelivery::default()).unwrap();
        assert!(!fs::read_to_string(path).unwrap().contains(PREVIEW_START));
    }

    #[test]
    fn web_background_is_early_replaceable_and_validated() {
        let html = "<html><head><script src=\"slow.js\"></script></head><body></body></html>";
        let dark = set_web_background_color(html, Some("#11110f")).unwrap();
        assert!(dark.find("background-color:#11110f").unwrap() < dark.find("slow.js").unwrap());
        assert_eq!(
            dark,
            set_web_background_color(&dark, Some("#11110f")).unwrap()
        );
        let updated = set_web_background_color(&dark, Some("#fff")).unwrap();
        assert!(!updated.contains("#11110f"));
        assert_eq!(html, set_web_background_color(&updated, None).unwrap());
        assert_eq!(
            load("[package.metadata.pax.web]\nbackground_color = \"#ABC\"")
                .web
                .background_color
                .as_deref(),
            Some("#abc")
        );
        for color in [
            "red",
            "#0000",
            "#gggggg",
            "#000;display:none",
            "</style><script>",
        ] {
            let input = format!("[package.metadata.pax.web]\nbackground_color = {color:?}");
            assert!(load_project_metadata_from_toml(Path::new("/tmp/example"), &input).is_err());
        }
    }

    fn load(contents: &str) -> PaxProjectMetadata {
        load_project_metadata_from_toml(Path::new("/tmp/example"), contents)
            .expect("metadata should parse")
    }

    #[test]
    fn uses_package_name_and_version_as_defaults() {
        let metadata = load(
            r#"
            [package]
            name = "example-app"
            version = "1.2.3"
            "#,
        );

        assert_eq!(metadata.web_title().as_deref(), Some("example-app"));
        assert_eq!(
            metadata.apple_xcode_build_settings(&RunTarget::iOS),
            vec![
                (
                    "INFOPLIST_KEY_CFBundleDisplayName".to_string(),
                    "example-app".to_string()
                ),
                (
                    "INFOPLIST_KEY_CFBundleName".to_string(),
                    "example-app".to_string()
                ),
                ("MARKETING_VERSION".to_string(), "1.2.3".to_string())
            ]
        );
    }

    #[test]
    fn reads_dev_hot_reload_without_conflating_it_with_target_metadata() {
        let metadata = load(
            r#"
            [package]
            name = "example-app"
            version = "1.2.3"

            [package.metadata.pax.dev]
            hot_reload = "pax"
            "#,
        );

        assert_eq!(metadata.configured_hot_reload(), Some("pax"));
    }

    #[test]
    fn dev_hot_reload_must_be_a_string() {
        let error = load_project_metadata_from_toml(
            Path::new("/tmp/example"),
            r#"
            [package]
            name = "example-app"

            [package.metadata.pax.dev]
            hot_reload = false
            "#,
        )
        .expect_err("non-string hot-reload metadata should fail");

        assert!(error
            .to_string()
            .contains("`package.metadata.pax.dev.hot_reload` must be a string"));
    }

    #[test]
    fn reads_web_site_and_social_metadata() {
        let metadata = load(
            r#"
            [package]
            name = "example-app"

            [package.metadata.pax.web]
            title = "Example title"
            site_name = "Example"
            site_url = "https://example.com"
            social_image = "assets/social.png"
            social_image_alt = "Example preview"
            "#,
        );

        assert_eq!(metadata.web_title().as_deref(), Some("Example title"));
        assert_eq!(metadata.web_site_name().as_deref(), Some("Example"));
        assert_eq!(metadata.web_site_url(), Some("https://example.com"));
        assert_eq!(metadata.web_social_image(), Some("assets/social.png"));
        assert_eq!(metadata.web_social_image_alt(), Some("Example preview"));
    }

    #[test]
    fn web_social_image_requires_alt_text() {
        let error = load_project_metadata_from_toml(
            Path::new("/tmp/example"),
            r#"
            [package]
            name = "example-app"

            [package.metadata.pax.web]
            social_image = "assets/social.png"
            "#,
        )
        .expect_err("social image without alt text should fail");

        assert!(error
            .to_string()
            .contains("social_image` requires `package.metadata.pax.web.social_image_alt"));
    }

    #[test]
    fn target_metadata_overrides_common_metadata() {
        let metadata = load(
            r#"
            [package]
            name = "example-app"
            version = "1.2.3"

            [package.metadata.pax]
            title = "Common"
            icon = "assets/common.png"
            bundle_identifier = "dev.pax.common"
            development_team = "COMMONTEAM"

            [package.metadata.pax.ios]
            title = "iOS Title"
            bundle_identifier = "dev.pax.ios"
            development_team = "IOSTEAM"
            "#,
        );

        assert_eq!(metadata.web_title().as_deref(), Some("Common"));
        assert_eq!(
            metadata.apple_development_team(&RunTarget::iOS).as_deref(),
            Some("IOSTEAM")
        );
        assert_eq!(
            metadata
                .apple_development_team(&RunTarget::macOS)
                .as_deref(),
            Some("COMMONTEAM")
        );
        assert_eq!(
            metadata.apple_bundle_identifier(&RunTarget::iOS).as_deref(),
            Some("dev.pax.ios")
        );
        assert_eq!(
            metadata
                .apple_bundle_identifier(&RunTarget::macOS)
                .as_deref(),
            Some("dev.pax.common")
        );
    }

    #[test]
    fn ipados_falls_back_to_ios_before_common() {
        let metadata = load(
            r#"
            [package]
            name = "example-app"
            version = "1.2.3"

            [package.metadata.pax]
            title = "Common"

            [package.metadata.pax.ios]
            title = "iOS"
            development_team = "TEAM"
            "#,
        );

        assert_eq!(
            metadata.apple_title(&RunTarget::iPadOS).as_deref(),
            Some("iOS")
        );
        assert_eq!(
            metadata
                .apple_development_team(&RunTarget::iPadOS)
                .as_deref(),
            Some("TEAM")
        );
    }

    #[test]
    fn apple_info_plist_metadata_preserves_target_inheritance() {
        let metadata = load(
            r#"
            [package]
            name = "example-app"
            version = "1.2.3"

            [package.metadata.pax.info_plist]
            NSPhotoLibraryUsageDescription = "Common photo library access."

            [package.metadata.pax.ios.info_plist]
            NSCameraUsageDescription = "iOS camera access."
            NSPhotoLibraryUsageDescription = "iOS photo library access."

            [package.metadata.pax.ipados.info_plist]
            NSCameraUsageDescription = "iPadOS camera access."
            "#,
        );

        let ios = metadata.apple_info_plist(&RunTarget::iOS);
        assert_eq!(
            ios["NSCameraUsageDescription"].as_string(),
            Some("iOS camera access.")
        );
        assert_eq!(
            ios["NSPhotoLibraryUsageDescription"].as_string(),
            Some("iOS photo library access.")
        );
        let ipados = metadata.apple_info_plist(&RunTarget::iPadOS);
        assert_eq!(
            ipados["NSCameraUsageDescription"].as_string(),
            Some("iPadOS camera access.")
        );
        assert_eq!(
            ipados["NSPhotoLibraryUsageDescription"].as_string(),
            Some("iOS photo library access.")
        );
        let macos = metadata.apple_info_plist(&RunTarget::macOS);
        assert_eq!(
            macos["NSPhotoLibraryUsageDescription"].as_string(),
            Some("Common photo library access.")
        );
        assert!(!macos.contains_key("NSCameraUsageDescription"));
        assert!(!metadata
            .apple_xcode_build_settings(&RunTarget::iOS)
            .iter()
            .any(|(key, _)| key == "INFOPLIST_KEY_NSCameraUsageDescription"));
    }

    #[test]
    fn ios_icon_writer_generates_single_opaque_1024_asset() {
        let dir = tempfile::tempdir().expect("tempdir should be created");
        let source = dir.path().join("source.png");
        let app_iconset = dir.path().join("AppIcon.appiconset");
        let image = image::RgbaImage::from_pixel(16, 16, image::Rgba([24, 48, 96, 255]));
        image.save(&source).expect("source image should be saved");

        write_ios_app_icon_set(&source, &app_iconset).expect("ios icon set should be written");

        let generated = app_iconset.join("pax-icon-ios-1024.png");
        assert!(generated.exists());
        let generated_image = image::open(&generated).expect("generated icon should be readable");
        assert_eq!(
            (generated_image.width(), generated_image.height()),
            (1024, 1024)
        );
        let contents =
            fs::read_to_string(app_iconset.join("Contents.json")).expect("contents should exist");
        assert!(contents.contains("\"platform\": \"ios\""));
        assert!(contents.contains("\"size\": \"1024x1024\""));
    }

    #[test]
    fn bundled_mobile_icon_is_present_opaque_and_can_be_overridden() {
        for target in [RunTarget::iOS, RunTarget::iPadOS] {
            let dir = tempfile::tempdir().unwrap();
            let interface = dir.path().join(INTERFACE_DIR_NAME).join("ios");
            fs::create_dir_all(&interface).unwrap();
            crate::helpers::PAX_IOS_INTERFACE_TEMPLATE
                .extract(&interface)
                .unwrap();
            let iconset =
                interface.join("pax-app-ios/pax-app-ios/Assets.xcassets/AppIcon.appiconset");
            let contents: serde_json::Value =
                serde_json::from_str(&fs::read_to_string(iconset.join("Contents.json")).unwrap())
                    .unwrap();
            let icon = iconset.join(contents["images"][0]["filename"].as_str().unwrap());
            let default_bytes = fs::read(&icon).unwrap();
            let image = image::load_from_memory(&default_bytes).unwrap();
            assert_eq!((image.width(), image.height()), (1024, 1024));
            assert!(image.to_rgba8().pixels().all(|pixel| pixel[3] == 255));
            assert!(image.to_rgb8().pixels().any(|pixel| pixel[0] < 32));
            apply_apple_icon_metadata(&target, dir.path(), &PaxProjectMetadata::default()).unwrap();
            assert_eq!(fs::read(&icon).unwrap(), default_bytes);

            image::RgbImage::from_pixel(32, 32, image::Rgb([24, 48, 96]))
                .save(dir.path().join("custom.png"))
                .unwrap();
            let metadata = load_project_metadata_from_toml(
                dir.path(),
                "[package.metadata.pax]\nicon = 'custom.png'\n",
            )
            .unwrap();
            apply_apple_icon_metadata(&target, dir.path(), &metadata).unwrap();
            let overridden = image::open(&icon).unwrap().to_rgb8();
            assert_eq!(overridden.dimensions(), (1024, 1024));
            assert!(overridden.pixels().all(|pixel| pixel.0 == [24, 48, 96]));
        }
    }

    #[test]
    fn macos_icon_writer_generates_full_size_set() {
        let dir = tempfile::tempdir().expect("tempdir should be created");
        let source = dir.path().join("source.png");
        let app_iconset = dir.path().join("AppIcon.appiconset");
        let image = image::RgbaImage::from_pixel(16, 16, image::Rgba([24, 48, 96, 255]));
        image.save(&source).expect("source image should be saved");

        write_macos_app_icon_set(&source, &app_iconset).expect("macos icon set should be written");

        for (file_name, expected_size) in [
            ("pax-icon-macos-16.png", 16),
            ("pax-icon-macos-16@2x.png", 32),
            ("pax-icon-macos-32.png", 32),
            ("pax-icon-macos-32@2x.png", 64),
            ("pax-icon-macos-128.png", 128),
            ("pax-icon-macos-128@2x.png", 256),
            ("pax-icon-macos-256.png", 256),
            ("pax-icon-macos-256@2x.png", 512),
            ("pax-icon-macos-512.png", 512),
            ("pax-icon-macos-512@2x.png", 1024),
        ] {
            let generated = app_iconset.join(file_name);
            assert!(generated.exists(), "{file_name} should exist");
            let generated_image =
                image::open(generated).expect("generated macos icon should be readable");
            assert_eq!(
                (generated_image.width(), generated_image.height()),
                (expected_size, expected_size)
            );
        }
    }
}
