use std::error::Error;

pub const VERSION_TOKEN: &str = "{{pax-version}}";

pub fn current_version() -> Result<String, Box<dyn Error>> {
    let version = match std::env::var("PAX_DOCS_VERSION") {
        Ok(version) => version,
        Err(std::env::VarError::NotPresent) => env!("CARGO_PKG_VERSION").to_owned(),
        Err(error) => return Err(error.into()),
    };
    semver::Version::parse(&version)
        .map_err(|error| format!("invalid Pax docs version {version:?}: {error}"))?;
    Ok(version)
}

pub fn expand(markdown: &str, version: &str) -> String {
    markdown.replace(VERSION_TOKEN, version)
}
