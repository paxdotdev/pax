use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn assert_release_feature_rejected(source: &str) {
    let fixture = tempfile::tempdir().unwrap();
    fs::create_dir(fixture.path().join("src")).unwrap();
    let macro_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let workspace_dir = macro_dir.parent().unwrap();
    fs::write(
        fixture.path().join("Cargo.toml"),
        format!(
            r#"[package]
name = "release-feature-boundary-fixture"
version = "0.1.0"
edition = "2021"

[dependencies]
pax-macro = {{ path = {:?}, features = ["designtime"] }}
pax-kit = {{ path = {:?}, default-features = false, features = ["designtime"] }}
"#,
            macro_dir,
            workspace_dir.join("pax-kit")
        ),
    )
    .unwrap();
    fs::write(fixture.path().join("src/lib.rs"), source).unwrap();

    let output = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .arg("check")
        .arg("--quiet")
        .arg("--offline")
        .current_dir(fixture.path())
        .env("CARGO_TARGET_DIR", workspace_dir.join("target"))
        .env("PAX_BUILD_TARGET", "web")
        .env("PAX_BUILD_DESIGNTIME", "0")
        .env("PAX_BUILD_CARTRIDGE", "true")
        .env("PAX_CARTRIDGE_MANIFEST_DIR", fixture.path())
        .env("PAX_DIR", fixture.path().join(".pax"))
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success(), "fixture unexpectedly compiled");
    assert!(
        stderr.contains("Pax release builds cannot include the `pax-engine/designtime` feature"),
        "expected release feature boundary error, got:\n{stderr}"
    );
}

#[test]
fn designtime_macro_feature_is_rejected_when_release_environment_disables_it() {
    assert_release_feature_rejected(
        r#"use pax_kit::*;
use pax_macro::pax;

#[pax]
#[main]
#[inlined(<Group />)]
pub struct App {}
"#,
    );
}

#[test]
fn designtime_runnable_is_rejected_when_release_environment_disables_it() {
    assert_release_feature_rejected(
        r#"use pax_kit::*;
use pax_macro::{pax, runnable};

#[pax]
#[inlined(<Group />)]
pub struct App {}

runnable! { root: App }
"#,
    );
}
