use color_eyre::eyre::{ensure, eyre, Result, WrapErr};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSBundle, NSString, NSURL};
use std::{env, os::unix::process::CommandExt, path::Path, process::Command};

pub(super) fn open(project: &Path) -> Result<()> {
    let project = project
        .canonicalize()
        .wrap_err_with(|| format!("Could not open project directory {}", project.display()))?;
    ensure!(
        project.join("Cargo.toml").is_file(),
        "Expected a Pax project directory containing Cargo.toml at {}",
        project.display()
    );

    let identifier = NSString::from_str("dev.pax.portal");
    let url = match env::var_os("PAX_PORTAL_APP") {
        Some(path) => {
            let path = Path::new(&path);
            let absolute = path
                .canonicalize()
                .wrap_err_with(|| format!("Could not find PAX_PORTAL_APP at {}", path.display()))?;
            NSURL::from_directory_path(&absolute)
                .ok_or_else(|| eyre!("Invalid Portal bundle path: {}", absolute.display()))?
        }
        None => NSWorkspace::sharedWorkspace()
            .URLForApplicationWithBundleIdentifier(&identifier)
            .ok_or_else(|| eyre!("Could not find Pax Portal. Install the macOS app or set PAX_PORTAL_APP to your Pax Portal .app bundle."))?,
    };
    let path = url
        .to_file_path()
        .ok_or_else(|| eyre!("Pax Portal has no local bundle path"))?;
    let bundle = NSBundle::bundleWithURL(&url)
        .filter(|bundle| bundle.bundleIdentifier().as_deref() == Some(&*identifier))
        .ok_or_else(|| {
            eyre!(
                "Expected the Pax Portal app (dev.pax.portal) at {}",
                path.display()
            )
        })?;
    let executable = bundle
        .executableURL()
        .and_then(|url| url.to_file_path())
        .ok_or_else(|| eyre!("Missing Pax Portal executable in {}", path.display()))?;

    // The app owns launch serialization, window focus, and tab reuse. Its opener
    // exits with the session ID on stdout as soon as the guest is ready.
    let mut open = Command::new(executable);
    if env::var_os("PAX_CLI").is_none() {
        open.env("PAX_CLI", env::current_exe()?);
    }
    Err(open.arg("--open-project").arg(&project).arg(&path).exec())
        .wrap_err_with(|| format!("Could not run Pax Portal at {}", path.display()))
}
