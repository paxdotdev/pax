#![cfg(target_os = "macos")]

use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

const CLI: &str = env!("CARGO_BIN_EXE_pax-cli");

fn opener_bundle(root: &Path) -> PathBuf {
    let bundle = root.join("Local Portal.app");
    let contents = bundle.join("Contents");
    fs::create_dir_all(contents.join("MacOS")).unwrap();
    fs::write(
        contents.join("Info.plist"),
        r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleIdentifier</key><string>dev.pax.portal</string>
    <key>CFBundleExecutable</key><string>Open Project</string>
</dict></plist>"#,
    )
    .unwrap();
    let executable = contents.join("MacOS/Open Project");
    fs::write(
        &executable,
        "#!/bin/sh\nprintf '%s\\n' \"$@\" \"$PAX_CLI\"\nexit \"${PORTAL_TEST_STATUS:-0}\"\n",
    )
    .unwrap();
    fs::set_permissions(executable, fs::Permissions::from_mode(0o755)).unwrap();
    bundle.canonicalize().unwrap()
}

#[test]
fn opens_current_and_relative_project_through_the_bundle_executable() {
    let dir = tempfile::tempdir().unwrap();
    let bundle = opener_bundle(dir.path());
    let project = dir.path().join("Démo & tests");
    fs::create_dir(&project).unwrap();
    fs::write(project.join("Cargo.toml"), "[package]\nname = 'demo'\n").unwrap();
    let project = project.canonicalize().unwrap();
    symlink(&project, dir.path().join("project alias")).unwrap();

    for (cwd, path) in [
        (project.as_path(), None),
        (dir.path(), Some("project alias")),
    ] {
        let output = Command::new(CLI)
            .arg("portal")
            .args(path)
            .current_dir(cwd)
            .env("PAX_PORTAL_APP", &bundle)
            .env_remove("PAX_CLI")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8(output.stdout).unwrap();
        let mut lines = stdout.lines();
        assert_eq!(lines.next(), Some("--open-project"));
        assert_eq!(lines.next().map(Path::new), Some(project.as_path()));
        assert_eq!(lines.next().map(Path::new), Some(bundle.as_path()));
        assert_eq!(lines.next().map(Path::new), Some(Path::new(CLI)));
        assert_eq!(lines.next(), None);
    }

    let output = Command::new(CLI)
        .args(["portal", "."])
        .current_dir(&project)
        .env("PAX_PORTAL_APP", &bundle)
        .env("PAX_CLI", "/toolchain/pax-cli")
        .env("PORTAL_TEST_STATUS", "17")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(17));
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().lines().last(),
        Some("/toolchain/pax-cli")
    );
}

#[test]
fn reports_project_and_app_errors_before_launch() {
    let dir = tempfile::tempdir().unwrap();
    let other_app = dir.path().join("Other.app");
    fs::create_dir(&other_app).unwrap();
    let mut open = Command::new(CLI);
    open.arg("portal")
        .current_dir(dir.path())
        .env("PAX_PORTAL_APP", &other_app);

    let output = open.output().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Cargo.toml"));

    fs::write(dir.path().join("Cargo.toml"), "[package]\nname = 'demo'\n").unwrap();
    let output = open.output().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Expected the Pax Portal app"));
}
