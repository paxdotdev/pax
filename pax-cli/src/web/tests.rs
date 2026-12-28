use super::*;
use tempfile::tempdir;

const MODULE: &[u8] = b"\0asm\x01\0\0\0";
const OTHER: &[u8] = b"\0asm\x01\0\0\0\0\x02\x01a";

#[test]
fn builds_only_the_runtime_pair_and_preserves_originals() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join(BOOTSTRAP), MODULE).unwrap();
    fs::write(root.join("custom.wasm"), OTHER).unwrap();
    precompress(root, false).unwrap();
    assert_eq!(fs::read_dir(root).unwrap().count(), 4);
    let gzip = fs::read(root.join(format!("{BOOTSTRAP}.gz"))).unwrap();
    let br = fs::read(root.join(format!("{BOOTSTRAP}.br"))).unwrap();
    assert_eq!(&gzip[3..8], &[0; 5]); // No optional fields or timestamps.
    for ext in ["gz", "br"] {
        fs::remove_file(root.join(format!("{BOOTSTRAP}.{ext}"))).unwrap();
    }

    fs::write(root.join(ADAPTER), "adapter").unwrap();
    fs::write(root.join(APPLICATION), OTHER).unwrap();
    // An unsplit build must never package a lookalike pair supplied by public/.
    assert!(precompress(root, false).is_err());
    assert_eq!(fs::read_dir(root).unwrap().count(), 4);
    precompress(root, true).unwrap();
    assert_eq!(fs::read_dir(root).unwrap().count(), 8);
    assert_eq!(
        gzip,
        fs::read(root.join(format!("{BOOTSTRAP}.gz"))).unwrap()
    );
    assert_eq!(br, fs::read(root.join(format!("{BOOTSTRAP}.br"))).unwrap());
    for (name, bytes) in [(BOOTSTRAP, MODULE), (APPLICATION, OTHER)] {
        assert_eq!(fs::read(root.join(name)).unwrap(), bytes);
        for (ext, coding) in [("gz", "gzip"), ("br", "br")] {
            let file = fs::File::open(root.join(format!("{name}.{ext}"))).unwrap();
            check_bytes(file, coding, bytes).unwrap();
        }
    }
}

#[test]
fn incomplete_releases_and_late_collisions_leave_no_new_files() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    assert!(modules(root, false)
        .unwrap_err()
        .to_string()
        .contains(BOOTSTRAP));
    fs::write(root.join(BOOTSTRAP), MODULE).unwrap();
    assert!(precompress(root, true)
        .unwrap_err()
        .to_string()
        .contains(ADAPTER));
    for (one, missing) in [(ADAPTER, APPLICATION), (APPLICATION, ADAPTER)] {
        fs::write(root.join(one), MODULE).unwrap();
        assert!(precompress(root, true)
            .unwrap_err()
            .to_string()
            .contains(missing));
        fs::remove_file(root.join(one)).unwrap();
    }
    fs::write(root.join(ADAPTER), "adapter").unwrap();
    fs::write(root.join(APPLICATION), "bad module").unwrap();
    assert!(precompress(root, true).is_err());
    assert_eq!(fs::read_dir(root).unwrap().count(), 3);
    fs::write(root.join(APPLICATION), OTHER).unwrap();
    let conflict = root.join(format!("{APPLICATION}.br"));
    fs::write(&conflict, "custom content").unwrap();
    assert!(precompress(root, true)
        .unwrap_err()
        .to_string()
        .contains("split_application.wasm.br"));
    assert_eq!(fs::read_to_string(conflict).unwrap(), "custom content");
    assert_eq!(fs::read_dir(root).unwrap().count(), 4);
}

#[test]
fn failed_install_rolls_back_only_its_own_files() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let existing = root.join("existing");
    let new = root.join("new");
    let staged = [new.clone(), existing.clone()]
        .into_iter()
        .map(|path| (path, NamedTempFile::new_in(root).unwrap()))
        .collect();
    fs::write(&existing, "concurrent creation").unwrap();
    assert!(install(staged).is_err());
    assert_eq!(fs::read_to_string(existing).unwrap(), "concurrent creation");
    assert!(!new.exists());
    assert_eq!(fs::read_dir(root).unwrap().count(), 1);
}

#[test]
fn decoding_rejects_damage_and_overflow_even_after_a_matching_prefix() {
    let dir = tempdir().unwrap();
    let bytes = MODULE.repeat(5000);
    for coding in ["gzip", "br"] {
        let file = encode(dir.path(), coding, &bytes).unwrap();
        let encoded = fs::read(file.path()).unwrap();
        assert!(check_bytes(&encoded[..encoded.len() - 1], coding, &bytes).is_err());
        assert!(check_bytes(&encoded[..], coding, MODULE).is_err());
        let mut extra = encoded;
        extra.push(1);
        assert!(check_bytes(&extra[..], coding, &bytes).is_err());
    }
}

#[test]
fn rejects_nonstandard_brotli_large_window_streams() {
    let params = brotli::enc::BrotliEncoderParams {
        large_window: true,
        lgwin: 25,
        quality: 5,
        ..Default::default()
    };
    let mut encoded = Vec::new();
    brotli::BrotliCompress(&mut &MODULE[..], &mut encoded, &params).unwrap();
    assert!(check_bytes(&encoded[..], "br", MODULE).is_err());
}

#[test]
fn cli_requires_web_release_and_preserves_existing_commands() {
    let parse = |args: &[&str]| crate::cli().get_matches_from_safe(args);
    assert!(parse(&["pax-cli", "build", "--release", "--precompress"]).is_ok());
    assert!(parse(&["pax-cli", "run", "--precompress"]).is_err());
    assert!(parse(&["pax-cli", "build", "--precompress"]).is_err());
    assert!(parse(&["pax-cli", "build", "--optimized-dev", "--precompress"]).is_err());
    assert!(parse(&[
        "pax-cli",
        "build",
        "--release",
        "--precompress",
        "--profiling"
    ])
    .is_err());
    assert!(parse(&["pax-cli", "build", "--release", "--target", "macos"]).is_ok());
    assert!(parse(&["pax-cli", "build", "--optimized-dev"]).is_ok());
}

#[test]
fn graph_precompresses_shared_code_once_and_never_follows_a_manifest_path() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    for file in [
        BOOTSTRAP,
        "chunk_0.wasm",
        "split_pax_0.wasm",
        "split_pax_1.wasm",
    ] {
        fs::write(root.join(file), MODULE).unwrap();
    }
    fs::write(root.join(ADAPTER), "adapter").unwrap();
    let graph = serde_json::json!({
        "__chunk_0":["chunk_0.wasm", 8, []],
        "pax_0":["split_pax_0.wasm", 8, ["__chunk_0"]],
        "pax_1":["split_pax_1.wasm", 8, ["__chunk_0"]],
    });
    for invalid in [
        "../outside.wasm",
        "/outside.wasm",
        "chunk_0.wasm",
        "split_pax_2.wasm",
    ] {
        let mut copy = graph.clone();
        copy["pax_1"][0] = invalid.into();
        fs::write(root.join(GRAPH), copy.to_string()).unwrap();
        assert!(modules(root, true).is_err());
    }
    for invalid in [
        serde_json::json!(["__chunk_0", "__chunk_0"]),
        serde_json::json!(["__chunk_1"]),
        serde_json::json!(["pax_0"]),
    ] {
        let mut copy = graph.clone();
        copy["pax_1"][2] = invalid;
        fs::write(root.join(GRAPH), copy.to_string()).unwrap();
        assert!(modules(root, true).is_err());
    }
    fs::write(root.join(GRAPH), graph.to_string()).unwrap();
    assert_eq!(modules(root, true).unwrap().len(), 4);
    precompress(root, true).unwrap();
    for file in modules(root, true).unwrap() {
        for extension in ["gz", "br"] {
            assert!(root.join(format!("{file}.{extension}")).is_file());
        }
    }
    fs::remove_file(root.join("chunk_0.wasm")).unwrap();
    assert!(modules(root, true).is_err());
}
