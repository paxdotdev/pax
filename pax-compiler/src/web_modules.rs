//! The generated module graph is shared by the linker, size reporting,
//! precompression and HTTP verification. Only compiler-owned filenames are
//! accepted, even when checking an exported directory from another machine.
use color_eyre::eyre::{ensure, Result, WrapErr};
use std::collections::{BTreeMap, BTreeSet};
use std::{fs, path::Path};

pub const BOOTSTRAP: &str = "pax-cartridge_bg.wasm";
pub const APPLICATION: &str = "split_application.wasm";
pub const ADAPTER: &str = "__wasm_split.js";
pub const GRAPH: &str = "pax-modules.json";

// Each entry is [filename, decoded byte length, shared module keys] in
// both pax-modules.json and the generated JavaScript import.
pub(crate) type Modules = BTreeMap<String, (String, u64, Vec<String>)>;

fn numbered(name: &str, prefix: &str) -> bool {
    name.strip_prefix(prefix)
        .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
}

pub(crate) fn validate(graph: &Modules) -> Result<()> {
    ensure!(!graph.is_empty(), "Empty Wasm graph");
    let mut providers = BTreeSet::new();
    for (key, (file, _, deps)) in graph {
        let expected = if key == "application" || numbered(key, "pax_") {
            format!("split_{key}.wasm")
        } else {
            ensure!(
                numbered(key, "__chunk_") && deps.is_empty(),
                "Invalid shared module {key}"
            );
            format!("{}.wasm", &key[2..])
        };
        ensure!(*file == expected, "Unexpected file {file} for {key}");
        let mut seen = BTreeSet::new();
        for dep in deps {
            ensure!(
                numbered(dep, "__chunk_") && graph.contains_key(dep) && seen.insert(dep),
                "Invalid shared module {dep} for {key}"
            );
            providers.insert(dep);
        }
    }
    ensure!(
        graph
            .keys()
            .all(|n| !n.starts_with("__chunk_") || providers.contains(n)),
        "Unused shared Wasm module"
    );
    Ok(())
}

fn regular(dir: &Path, name: &str) -> Result<u64> {
    let path = dir.join(name);
    let meta = path
        .symlink_metadata()
        .wrap_err_with(|| format!("Missing release file {}", path.display()))?;
    ensure!(
        meta.is_file(),
        "Expected a regular file at {}",
        path.display()
    );
    Ok(meta.len())
}

pub(crate) fn read(dir: &Path) -> Result<Modules> {
    regular(dir, GRAPH)?;
    let graph: Modules = serde_json::from_slice(&fs::read(dir.join(GRAPH))?)?;
    validate(&graph)?;
    for (file, size, _) in graph.values() {
        ensure!(
            *size > 0 && regular(dir, file)? == *size,
            "Wrong decoded size for {file}"
        );
    }
    Ok(graph)
}

pub fn files(dir: &Path, split: bool) -> Result<Vec<String>> {
    regular(dir, BOOTSTRAP)?;
    let mut names = vec![BOOTSTRAP.to_owned()];
    if !split {
        for file in [ADAPTER, APPLICATION, GRAPH] {
            ensure!(
                !dir.join(file).try_exists()?,
                "Unexpected split loader file in a single-module build: {file}"
            );
        }
        return Ok(names);
    }
    regular(dir, ADAPTER)?;
    if dir.join(GRAPH).try_exists()? {
        names.extend(read(dir)?.into_values().map(|(name, _, _)| name));
    } else {
        // Previously exported two-module applications have no graph file.
        regular(dir, APPLICATION)?;
        names.push(APPLICATION.into());
    }
    Ok(names)
}
