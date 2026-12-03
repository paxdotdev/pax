#![cfg(any(target_os = "macos", target_os = "linux", windows))]

use pax_process_host::{
    api::{Toolchain, HOST_VERSION},
    client::Client,
};
use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn probe_standalone_cli(cli: &Path) {
    let project = std::env::current_dir().unwrap().join("project");
    std::fs::create_dir(&project).unwrap();
    let tools = Toolchain::resolve(&project, None).unwrap();
    assert_eq!(
        Path::new(&tools.environment["PAX_HOST_SDK_DIR"]),
        std::env::current_dir().unwrap().join("native-sdk")
    );
    let client = Client::local().unwrap();
    assert!(client.running_version().is_err());
    let mut daemon = Daemon(
        Command::new(cli)
            .arg("--pax-process-host-daemon")
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(version) = client.running_version() {
            assert_eq!(version, HOST_VERSION);
            break;
        }
        assert!(
            daemon.0.try_wait().unwrap().is_none() && Instant::now() < deadline,
            "The standalone daemon did not answer the version request"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(Command::new(cli)
        .arg("--pax-process-host-ensure")
        .status()
        .unwrap()
        .success());
    assert!(daemon.0.try_wait().unwrap().is_none());
}

#[test]
fn standalone_cli_serves_the_session_protocol_without_portal() {
    // The test runner and daemon must resolve the same isolated per-user endpoint.
    const PROBE: &str = "PAX_TEST_STANDALONE_CLI";
    if let Some(cli) = std::env::var_os(PROBE) {
        probe_standalone_cli(Path::new(&cli));
        return;
    }
    let mut temp = tempfile::Builder::new();
    temp.prefix("pax-host-");
    #[cfg(unix)]
    let home = temp.tempdir_in("/tmp").unwrap(); // Short enough for macOS sun_path.
    #[cfg(windows)]
    let home = temp.tempdir().unwrap();
    let cli = home
        .path()
        .join(format!("pax-cli{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(env!("CARGO_BIN_EXE_pax-cli"), &cli).unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "standalone_cli_serves_the_session_protocol_without_portal",
            "--nocapture",
        ])
        .current_dir(home.path())
        .env(PROBE, &cli)
        .env("PAX_CLI", &cli)
        .env("PAX_HOST_SDK_DIR", "native-sdk")
        .env("HOME", home.path())
        .env("XDG_STATE_HOME", home.path())
        .env("LOCALAPPDATA", home.path())
        .status()
        .unwrap();
    assert!(
        status.success(),
        "The isolated process host check failed: {status}"
    );
}

#[test]
fn worker_builds_each_same_name_workspace_using_its_own_cargo_outputs() {
    let temp = tempfile::tempdir().unwrap();
    for label in ["first", "second"] {
        let root = temp.path().join(label);
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join("Cargo.toml"),
            "[workspace]\n[package]\nname='same-name'\nversion='0.1.0'\nedition='2021'\n",
        )
        .unwrap();
        std::fs::write(
            root.join("src/main.rs"),
            format!("fn main() {{ println!(\"{label}\"); }}"),
        )
        .unwrap();
    }
    for label in ["first", "second", "first"] {
        let result = Command::new(env!("CARGO_BIN_EXE_pax-cli"))
            .args(["--run-worker", env!("CARGO"), "run", "--quiet", "--offline"])
            .current_dir(temp.path().join(label))
            .env("CARGO_TARGET_DIR", temp.path().join("shared-target"))
            .env(
                "CARGO_BUILD_BUILD_DIR",
                temp.path().join("shared-intermediates"),
            )
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(String::from_utf8(result.stdout).unwrap().trim(), label);
    }
}
