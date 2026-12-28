//! The splitter can produce dozens of providers smaller than an HTTP
//! request. Combine a bounded set into a single valid Wasm module. Large
//! shared dependencies remain independently cacheable. Each import refers to
//! one of the *same* memory, table and global in the bootstrap instance.
use super::{gzip_size, Modules, WasmSize};
use color_eyre::eyre;
use std::collections::BTreeMap;
use std::convert::Infallible;
use std::{fs, path::Path};
use wasm_encoder::{
    self as enc,
    reencode::{Error, Reencode},
};
use wasmparser::{Parser, Payload, TypeRef};

// Bound extra bytes for any route, even one needing just a single provider.
// Choosing the smallest first removes the most requests within that limit.
const MAX_PROVIDER: u64 = 32 * 1024;
const MAX_COMBINED: u64 = 128 * 1024;

fn candidates(modules: &Modules, previous: Option<&str>) -> Vec<String> {
    let mut available: Vec<_> = modules
        .iter()
        .filter(|(key, (_, size, _))| {
            key.starts_with("__chunk_") && *size < MAX_PROVIDER && Some(key.as_str()) != previous
        })
        .map(|(key, (_, size, _))| (*size, key))
        .collect();
    available.sort_unstable();
    let mut budget = MAX_COMBINED;
    let mut selected = Vec::new();
    // A second pass may add newly small providers to the existing group.
    // Charge it first, so both passes share one overfetch limit.
    if let Some(key) = previous {
        budget = budget.saturating_sub(modules[key].1);
        selected.push(key.to_owned());
    }
    for (size, key) in available {
        if size > budget {
            break;
        }
        budget -= size;
        selected.push(key.clone());
    }
    selected
}

pub(super) fn group_small_providers(
    output: &Path,
    modules: &mut Modules,
    stats: &mut BTreeMap<String, WasmSize>,
    previous: Option<&str>,
) -> eyre::Result<Option<String>> {
    let keys = candidates(modules, previous);
    if keys.len() < 3 {
        return Ok(None);
    }
    let data = keys
        .iter()
        .map(|key| fs::read(output.join(&modules[key].0)))
        .collect::<std::io::Result<Vec<_>>>()?;
    let bytes = match combine(&data) {
        Ok(bytes) if bytes.len() as u64 <= MAX_COMBINED => bytes,
        Ok(_) => return Ok(None),
        // Unsupported shapes are still valid independent modules. This is
        // an optional transport optimization, never a reason to guess indices.
        Err(error) => {
            log::debug!("Leaving shared Web modules separate: {error}");
            return Ok(None);
        }
    };
    let file = modules[&keys[0]].0.clone();
    fs::write(output.join(&file), &bytes)?;
    stats.insert(
        file,
        WasmSize {
            raw_size: bytes.len() as u64,
            gzip_size: gzip_size(&bytes)?,
        },
    );
    for key in &keys[1..] {
        let (file, _, _) = modules.remove(key).unwrap();
        fs::remove_file(output.join(&file))?;
        stats.remove(&file);
    }
    modules.get_mut(&keys[0]).unwrap().1 = bytes.len() as u64;
    for (_, _, deps) in modules.values_mut() {
        let count = deps.len();
        deps.retain(|dep| !keys.contains(dep));
        if deps.len() != count {
            deps.push(keys[0].clone());
        }
    }
    Ok(Some(keys[0].clone()))
}

// The qualified splitter only uses direct, first-level providers. No provider
// imports a function. Each child writes disjoint ranges of the shared table
// and memory, so moving its local indices leaves those ranges unchanged.

struct Relocate {
    types: u32,
    functions: u32,
    data: u32,
    elements: u32,
}
impl Reencode for Relocate {
    type Error = Infallible;
    fn type_index(&mut self, index: u32) -> std::result::Result<u32, Error<Self::Error>> {
        Ok(self.types + index)
    }
    fn function_index(&mut self, index: u32) -> std::result::Result<u32, Error<Self::Error>> {
        Ok(self.functions + index)
    }
    fn data_index(&mut self, index: u32) -> std::result::Result<u32, Error<Self::Error>> {
        Ok(self.data + index)
    }
    fn element_index(&mut self, index: u32) -> std::result::Result<u32, Error<Self::Error>> {
        Ok(self.elements + index)
    }
}

fn combine(chunks: &[Vec<u8>]) -> eyre::Result<Vec<u8>> {
    let mut types = enc::TypeSection::new();
    let mut imports = enc::ImportSection::new();
    let mut known = BTreeMap::new();
    let mut functions = enc::FunctionSection::new();
    let mut elements = enc::ElementSection::new();
    let mut code = enc::CodeSection::new();
    let mut data = enc::DataSection::new();
    let mut count = false;
    for bytes in chunks {
        let mut r = Relocate {
            types: types.len(),
            functions: functions.len(),
            data: data.len(),
            elements: elements.len(),
        };
        let mut imported = std::collections::BTreeSet::new();
        for payload in Parser::new(0).parse_all(bytes) {
            match payload? {
                Payload::Version { .. }
                | Payload::CodeSectionStart { .. }
                | Payload::CustomSection(_)
                | Payload::End(_) => (),
                // The splitter emits an empty export section. Binaryen
                // normally removes it. An actual export cannot be dropped.
                Payload::ExportSection(reader) if reader.count() == 0 => (),
                Payload::TypeSection(reader) => r.parse_type_section(&mut types, reader)?,
                Payload::ImportSection(reader) => {
                    for imp in reader.into_imports() {
                        let imp = imp?;
                        if !imported.insert(imp.name)
                            || imp.module != "__wasm_split"
                            || !matches!(
                                (imp.name, imp.ty),
                                ("memory", TypeRef::Memory(_))
                                    | ("__indirect_function_table", TypeRef::Table(_))
                                    | ("__wasm_split_shared0", TypeRef::Global(_))
                            )
                        {
                            return Err(eyre::eyre!("unsupported import {imp:?}"));
                        }
                        if let Some(original) = known.insert(imp.name, imp.ty) {
                            if original != imp.ty {
                                return Err(eyre::eyre!("conflicting import {imp:?}"));
                            }
                        } else {
                            imports.import(imp.module, imp.name, r.entity_type(imp.ty)?);
                        }
                    }
                }
                Payload::FunctionSection(reader) => {
                    r.parse_function_section(&mut functions, reader)?
                }
                Payload::ElementSection(reader) => {
                    r.parse_element_section(&mut elements, reader)?
                }
                Payload::DataSection(reader) => r.parse_data_section(&mut data, reader)?,
                Payload::DataCountSection { .. } => count = true,
                Payload::CodeSectionEntry(body) => r.parse_function_body(&mut code, body)?,
                unknown => return Err(eyre::eyre!("unsupported provider section {unknown:?}")),
            }
        }
    }
    let mut m = enc::Module::new();
    m.section(&types)
        .section(&imports)
        .section(&functions)
        .section(&elements);
    if count {
        m.section(&enc::DataCountSection { count: data.len() });
    }
    m.section(&code).section(&data);
    let output = m.finish();
    wasmparser::Validator::new().validate_all(&output)?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn provider(module: &str, min: u64) -> Vec<u8> {
        let mut m = enc::Module::new();
        let mut imports = enc::ImportSection::new();
        imports.import(
            module,
            "memory",
            enc::MemoryType {
                minimum: min,
                maximum: None,
                memory64: false,
                shared: false,
                page_size_log2: None,
            },
        );
        let mut types = enc::TypeSection::new();
        types.ty().function([], []);
        let mut funcs = enc::FunctionSection::new();
        funcs.function(0);
        let mut code = enc::CodeSection::new();
        let mut f = enc::Function::new([]);
        f.instruction(&enc::Instruction::Call(0))
            .instruction(&enc::Instruction::End);
        code.function(&f);
        m.section(&types)
            .section(&imports)
            .section(&funcs)
            .section(&enc::ExportSection::new())
            .section(&code);
        m.finish()
    }

    #[test]
    fn relocated_functions_call_their_own_group_and_share_one_memory() {
        let part = provider("__wasm_split", 1);
        let combined = combine(&[part.clone(), part]).unwrap();
        let mut calls = vec![];
        let mut memories = 0;
        for p in Parser::new(0).parse_all(&combined) {
            match p.unwrap() {
                Payload::ImportSection(r) => memories += r.count(),
                Payload::CodeSectionEntry(body) => {
                    if let wasmparser::Operator::Call { function_index } =
                        body.get_operators_reader().unwrap().read().unwrap()
                    {
                        calls.push(function_index)
                    }
                }
                _ => {}
            }
        }
        assert_eq!(memories, 1);
        assert_eq!(calls, [0, 1]);
        assert!(combine(&[provider("__wasm_split", 1), provider("__wasm_split", 2)]).is_err());
        assert!(combine(&[provider("other", 1)]).is_err());
    }

    #[test]
    fn grouped_providers_bound_overfetch_and_preserve_distinct_route_modules() {
        let dir = tempfile::tempdir().unwrap();
        let mut modules = Modules::new();
        let mut deps = Vec::new();
        for i in 0..12 {
            let key = format!("__chunk_{i}");
            let path = format!("chunk_{i}.wasm");
            fs::write(dir.path().join(&path), provider("__wasm_split", 1)).unwrap();
            modules.insert(
                key.clone(),
                (
                    path,
                    if i == 11 {
                        MAX_PROVIDER
                    } else {
                        MAX_PROVIDER - 1
                    },
                    vec![],
                ),
            );
            deps.push(key);
        }
        modules.insert("pax_0".into(), ("split_pax_0.wasm".into(), 24, deps));
        modules.insert(
            "pax_1".into(),
            ("split_pax_1.wasm".into(), 24, vec!["__chunk_11".into()]),
        );
        assert_eq!(candidates(&modules, None).len(), 4);
        let mut stats = BTreeMap::new();
        let merged = group_small_providers(dir.path(), &mut modules, &mut stats, None)
            .unwrap()
            .unwrap();
        assert_eq!(modules["pax_0"].2.len(), 9);
        assert_eq!(modules["pax_1"].2, ["__chunk_11"]);
        assert!(modules["pax_0"]
            .2
            .iter()
            .all(|key| modules.contains_key(key)));
        assert_eq!(modules["pax_0"].1, 24);

        // A previously grouped file larger than the individual cutoff must
        // still count against the budget after the other modules shrink.
        modules.get_mut(&merged).unwrap().1 = MAX_COMBINED - 2 * MAX_PROVIDER;
        let keys = candidates(&modules, Some(&merged));
        assert_eq!(keys[0], merged);
        assert_eq!(keys.len(), 3);
        group_small_providers(dir.path(), &mut modules, &mut stats, Some(&merged)).unwrap();
        assert_eq!(modules["pax_0"].2.len(), 7);
        assert_eq!(modules["pax_1"].2, ["__chunk_11"]);
        assert_eq!(stats.len(), 1);
    }
}
