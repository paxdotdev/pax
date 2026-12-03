//! Local development session protocol and workstation process supervision for Pax.
pub mod api;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
mod bll;
#[cfg(target_os = "macos")]
mod bundle;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
mod cli;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
pub mod client;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
mod daemon;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
mod platform;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
mod transport;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
mod workstation;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use platform::directory;

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use anyhow::{Context, Result};
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use std::path::PathBuf;

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
fn home_dir() -> Result<PathBuf> {
    std::env::home_dir().context("Missing user home directory")
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
fn run_daemon() -> Result<()> {
    daemon::serve(&directory()?)
}

/// Dispatch the internal host and worker entry points before CLI hooks initialize.
/// Managed runs provision a per-user background executable from the invoking CLI.
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
pub fn dispatch(args: &[std::ffi::OsString]) -> Result<bool> {
    #[cfg(unix)]
    use std::os::unix::process::CommandExt;
    use std::path::Path;
    let Some(command) = args.first().and_then(|s| s.to_str()) else {
        return Ok(false);
    };
    match (command, &args[1..]) {
        ("--pax-process-host-ensure", []) => client::Client::local()?.ensure_host()?,
        ("--pax-process-host-update", []) => client::Client::local()?.update_host()?,
        ("--pax-cli-protocol", []) => println!("1"),
        ("--pax-process-host-version", []) => println!("{}", api::HOST_VERSION),
        ("--pax-cli-run-v1", [request]) => {
            cli::run(request.to_str().context("Invalid CLI request")?)?
        }
        ("--pax-cli-stop-v1", [root]) => cli::stop(Path::new(root))?,
        ("--pax-process-host-daemon" | "--portal-daemon", []) => run_daemon()?,
        #[cfg(target_os = "linux")]
        ("--pax-process-host-systemd-worker", [label]) => {
            platform::run_systemd_worker(label.to_str().context("Invalid process host unit")?)?
        }
        #[cfg(windows)]
        ("--pax-process-host-service", [home]) => {
            let home = Path::new(home);
            platform::redirect_service_output(home)?;
            daemon::serve(home)?;
        }
        #[cfg(windows)]
        ("--run-worker", [program, rest @ ..]) => platform::run_worker(program, rest)?,
        #[cfg(unix)]
        ("--run-worker", [program, rest @ ..]) => {
            return Err(workstation::worker_command(program, rest)?.exec().into());
        }
        _ => return Ok(false),
    }
    Ok(true)
}
