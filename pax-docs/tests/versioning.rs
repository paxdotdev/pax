use serde_json::{json, Value};
use std::io::Write;
use std::process::{Command, Output, Stdio};

fn preprocess(version: Option<&str>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mdbook-pax-version"));
    command.env_remove("PAX_DOCS_VERSION");
    if let Some(version) = version {
        command.env("PAX_DOCS_VERSION", version);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let input = json!([
        {"renderer": "html", "config": {"book": {"title": "Docs"}}},
        {"sections": ["Separator", {"Chapter": {
            "content": "Historical 0.39.1.\n```toml\npax-kit = \"{{pax-version}}\"\n```",
            "path": "article.md",
            "sub_items": [{"Chapter": {
                "content": "pax-tokio = \"{{pax-version}}\"",
                "sub_items": []
            }}]
        }}]}
    ]);
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.to_string().as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn web_snippets_follow_the_build_version_without_rewriting_history() {
    for version in ["0.39.0", "0.39.2", "0.40.0-rc.1+build.7"] {
        let output = preprocess(Some(version));
        assert!(output.status.success(), "{:?}", output);
        let book: Value = serde_json::from_slice(&output.stdout).unwrap();
        let chapter = &book["sections"][1]["Chapter"];
        assert!(chapter["content"]
            .as_str()
            .unwrap()
            .contains("Historical 0.39.1."));
        assert!(chapter["content"]
            .as_str()
            .unwrap()
            .contains(&format!("pax-kit = \"{version}\"")));
        assert_eq!(chapter["path"], "article.md");
        assert_eq!(
            chapter["sub_items"][0]["Chapter"]["content"],
            format!("pax-tokio = \"{version}\"")
        );
        assert!(!String::from_utf8(output.stdout)
            .unwrap()
            .contains("{{pax-version}}"));
    }
}

#[test]
fn local_web_builds_use_the_package_version_and_reject_invalid_overrides() {
    let output = preprocess(None);
    assert!(output.status.success());
    let book: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(book["sections"][1]["Chapter"]["content"]
        .as_str()
        .unwrap()
        .contains(&format!("pax-kit = \"{}\"", env!("CARGO_PKG_VERSION"))));
    for version in ["", "latest", "v0.39.2", "0.39.2\"", "0.39.2-01"] {
        let output = preprocess(Some(version));
        assert!(!output.status.success(), "accepted {version:?}");
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8(output.stderr)
            .unwrap()
            .contains("invalid Pax docs version"));
    }
}

#[test]
fn packaged_cli_articles_resolve_versions_before_indexing() {
    let version = option_env!("PAX_DOCS_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"));
    let entries = pax_docs::entries().unwrap();
    for entry in entries {
        assert!(
            !entry.body_markdown.contains("{{pax-version}}"),
            "{}",
            entry.slug
        );
    }
    let article = pax_docs::find_entry("application-lifecycle-async")
        .unwrap()
        .unwrap();
    for dependency in ["pax-tokio", "pax-web-async"] {
        assert!(article
            .body_markdown
            .contains(&format!("{dependency} = \"{version}\"")));
    }
    assert!(!pax_docs::search(version, 10).unwrap().is_empty());
}
