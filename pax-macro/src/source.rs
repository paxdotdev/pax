//! Compiler-selected source discovery shared by components and runnable roots.
extern crate proc_macro;
use color_eyre::eyre::{eyre, Result};
use pax_codegen::configured_source::{
    self as source, Facts, NeedsDependency, NeedsPredicate, SourceCache, SourcePackage, Sources,
};
use quote::ToTokens;
use sailfish::TemplateOnce;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    path::{Path, PathBuf},
};
use syn::spanned::Spanned;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Site {
    file: PathBuf,
    line: usize,
    column: usize,
}
#[derive(Clone, Serialize, Deserialize)]
struct Snapshot {
    package: SourcePackage,
    facts: Facts,
}
#[derive(Clone, Serialize, Deserialize)]
struct Request {
    site: Site,
    runnable: bool,
    attributes: Vec<String>,
    engine: String,
    snapshot: Snapshot,
    dependencies: Vec<Snapshot>,
    pending: Option<String>,
}
#[derive(Default)]
struct Session {
    source: SourceCache,
    facts: Facts,
    package_metadata: Option<cargo_metadata::Metadata>,
    programs: BTreeMap<String, String>,
    discoveries: BTreeMap<String, Sources>,
}
thread_local! { static SESSION: RefCell<Session> = RefCell::new(Session::default()); }

fn compiler_site(span: proc_macro::Span) -> Site {
    Site {
        file: span.local_file().unwrap().canonicalize().unwrap(),
        line: span.line(),
        column: span.column() - 1,
    }
}

fn with_source(
    anchor: proc_macro::Span,
    f: impl FnOnce(&mut Session) -> Result<String>,
) -> proc_macro::TokenStream {
    // Never retain compiler tokens across the source-parser backend switch.
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            proc_macro2::fallback::unforce();
        }
    }
    let result = {
        proc_macro2::fallback::force();
        let _restore = Restore;
        SESSION.with(|s| f(&mut s.borrow_mut()))
    };
    match result {
        Ok(source) => anchor_tokens(source.parse().unwrap(), anchor),
        Err(e) => format!("compile_error!({:?});", format!("{e:?}"))
            .parse()
            .unwrap(),
    }
}

fn package_metadata(session: &mut Session) -> Result<&cargo_metadata::Metadata> {
    if session.package_metadata.is_none() {
        session.package_metadata = Some(
            cargo_metadata::MetadataCommand::new()
                .manifest_path(
                    PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap())
                        .join("Cargo.toml"),
                )
                .no_deps()
                .other_options(vec!["--offline".into()])
                .exec()?,
        );
    }
    Ok(session.package_metadata.as_ref().unwrap())
}

fn package(session: &mut Session) -> Result<cargo_metadata::Package> {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap())
        .join("Cargo.toml")
        .canonicalize()?;
    package_metadata(session)?
        .packages
        .iter()
        .find(|p| {
            p.manifest_path.as_std_path().canonicalize().ok().as_deref() == Some(manifest.as_path())
        })
        .cloned()
        .ok_or_else(|| eyre!("Current Cargo package is missing from metadata"))
}

fn begin(
    anchor: proc_macro::Span,
    runnable: bool,
    engine: String,
    attributes: Vec<String>,
) -> proc_macro::TokenStream {
    let site = compiler_site(anchor);
    with_source(anchor, |session| {
        let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap())
            .join("Cargo.toml")
            .canonicalize()?;
        let package = package_metadata(session)?
            .packages
            .iter()
            .find(|p| {
                p.manifest_path.as_std_path().canonicalize().ok().as_deref()
                    == Some(manifest.as_path())
            })
            .unwrap();
        let target_name = std::env::var("CARGO_CRATE_NAME")?;
        let target = package
            .targets
            .iter()
            .find(|t| t.name.replace('-', "_") == target_name)
            .ok_or_else(|| eyre!("No target {target_name}"))?;
        drive(
            Request {
                site,
                runnable,
                attributes,
                engine,
                snapshot: Snapshot {
                    package: SourcePackage {
                        entry: target.src_path.clone().into(),
                        manifest_dir: manifest.parent().unwrap().to_owned(),
                        name: package.name.clone(),
                        crate_name: target_name,
                        dependencies: package
                            .dependencies
                            .iter()
                            .filter(|d| d.kind != cargo_metadata::DependencyKind::Build)
                            .map(|d| {
                                (
                                    d.rename.as_ref().unwrap_or(&d.name).replace('-', "_"),
                                    d.name.clone(),
                                )
                            })
                            .collect(),
                        links: BTreeMap::new(),
                    },
                    facts: Facts::new(),
                },
                dependencies: Vec::new(),
                pending: None,
            },
            session,
        )
    })
}

pub fn pax(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let input: syn::DeriveInput = syn::parse(input).unwrap();
    let anchor = input.ident.span().unwrap();
    let engine = input
        .attrs
        .iter()
        .find(|a| a.path.is_ident("engine_import_path"))
        .and_then(|a| a.parse_args::<syn::LitStr>().ok())
        .map(|s| s.value())
        .unwrap_or_else(|| "pax_kit::pax_engine".into());
    let attributes = input
        .attrs
        .iter()
        .map(|a| a.path.to_token_stream().to_string())
        .collect();
    begin(anchor, false, engine, attributes)
}
pub fn runnable(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let anchor = input.clone().into_iter().next().unwrap().span();
    let declaration: pax_manifest::runnable::RunnableDeclaration = syn::parse(input).unwrap();
    let engine = declaration
        .engine_import_path
        .map(|p| p.to_token_stream().to_string())
        .unwrap_or_else(|| "pax_kit::pax_engine".into());
    begin(anchor, true, engine, Vec::new())
}

pub fn resume(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let input: syn::ExprTuple = syn::parse(input).unwrap();
    fn literal(e: &syn::Expr) -> String {
        match e {
            syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(s),
                ..
            }) => s.value(),
            syn::Expr::Group(g) => literal(&g.expr),
            _ => panic!("literal protocol"),
        }
    }
    let anchor = input.elems.first().unwrap().span().unwrap();
    let strings: Vec<String> = input.elems.iter().skip(1).map(literal).collect();
    let mut request: Request = serde_json::from_str(&strings[0]).unwrap();
    match strings[1].as_str() {
        "predicate" => {
            request
                .snapshot
                .facts
                .insert(strings[2].clone(), strings[3] == "true");
        }
        "dependency" => {
            let snapshots: Vec<Snapshot> = serde_json::from_str(&strings[2]).unwrap();
            let name = request
                .pending
                .take()
                .expect("dependency request without an import");
            request
                .snapshot
                .package
                .links
                .insert(name, snapshots[0].package.entry.clone());
            for snapshot in snapshots {
                if let Some(existing) = request
                    .dependencies
                    .iter()
                    .find(|s| s.package.entry == snapshot.package.entry)
                {
                    assert_eq!(
                        existing.facts, snapshot.facts,
                        "conflicting configuration for a dependency source"
                    );
                    assert_eq!(
                        existing.package, snapshot.package,
                        "conflicting dependency source graph"
                    );
                } else {
                    request.dependencies.push(snapshot);
                }
            }
        }
        _ => panic!("unknown message"),
    }
    with_source(anchor, |session| drive(request, session))
}

fn sites(sources: &Sources, runnable: bool) -> BTreeMap<Site, syn::Item> {
    fn visit(
        items: &[syn::Item],
        file: &Path,
        runnable: bool,
        result: &mut BTreeMap<Site, syn::Item>,
    ) {
        for item in items {
            let span = match item {
                syn::Item::Struct(x)
                    if !runnable
                        && x.attrs.iter().any(|a| {
                            a.path
                                .segments
                                .last()
                                .is_some_and(|segment| segment.ident == "pax")
                        }) =>
                {
                    Some(x.ident.span())
                }
                syn::Item::Enum(x)
                    if !runnable
                        && x.attrs.iter().any(|a| {
                            a.path
                                .segments
                                .last()
                                .is_some_and(|segment| segment.ident == "pax")
                        }) =>
                {
                    Some(x.ident.span())
                }
                syn::Item::Struct(x)
                    if runnable && x.attrs.iter().any(|a| a.path.is_ident("main")) =>
                {
                    Some(x.ident.span())
                }
                syn::Item::Enum(x)
                    if runnable && x.attrs.iter().any(|a| a.path.is_ident("main")) =>
                {
                    Some(x.ident.span())
                }
                syn::Item::Macro(x)
                    if runnable && x.mac.path.segments.last().unwrap().ident == "runnable" =>
                {
                    Some(x.mac.tokens.span())
                }
                _ => None,
            };
            if let Some(span) = span {
                let pos = span.start();
                result.insert(
                    Site {
                        file: file.to_owned(),
                        line: pos.line,
                        column: pos.column,
                    },
                    item.clone(),
                );
            }
            if let syn::Item::Mod(x) = item {
                if let Some((_, items)) = &x.content {
                    visit(items, file, runnable, result);
                }
            }
        }
    }
    let mut result = BTreeMap::new();
    for (file, parsed) in sources {
        visit(&parsed.items, file, runnable, &mut result);
    }
    result
}

fn discover(snapshot: &Snapshot, session: &mut Session) -> Result<Sources> {
    let key = serde_json::to_string(&(&snapshot.package.entry, &snapshot.facts))?;
    if let Some(sources) = session.discoveries.get(&key) {
        return Ok(sources.clone());
    }
    let sources = source::discover(
        &snapshot.package.entry,
        &snapshot.facts,
        &mut session.source,
    )?;
    session.discoveries.insert(key, sources.clone());
    Ok(sources)
}

fn drive(mut request: Request, session: &mut Session) -> Result<String> {
    for (predicate, enabled) in &request.snapshot.facts {
        session.facts.insert(predicate.clone(), *enabled);
    }
    request.snapshot.facts.extend(session.facts.clone());
    let callback = format!("{}::pax_macro::__pax_resume", request.engine);
    let expand = format!("{}::pax_macro::__pax_expand", request.engine);
    let mut predicates = package(session)?
        .features
        .keys()
        .map(|name| format!("feature = {name:?}"))
        .collect::<Vec<_>>();
    predicates.extend(
        [
            "target_arch = \"wasm32\"",
            "target_os = \"macos\"",
            "target_os = \"ios\"",
            "target_os = \"windows\"",
            "target_os = \"linux\"",
            "target_os = \"android\"",
            "debug_assertions",
            "test",
        ]
        .into_iter()
        .map(str::to_owned),
    );
    for predicate in &predicates {
        if !request.snapshot.facts.contains_key(predicate) {
            let json = serde_json::to_string(&request)?;
            return Ok(format!(
                r#"
                #[cfg({predicate})] {callback}!((__pax_anchor, {json:?}, "predicate", {predicate:?}, "true"));
                #[cfg(not({predicate}))] {callback}!((__pax_anchor, {json:?}, "predicate", {predicate:?}, "false"));
            "#
            ));
        }
    }
    let sources = match discover(&request.snapshot, session) {
        Ok(sources) => sources,
        Err(e) => {
            if let Some(NeedsPredicate(predicate)) = e.downcast_ref::<NeedsPredicate>() {
                let json = serde_json::to_string(&request)?;
                return Ok(format!(
                    r#"
                    #[cfg({predicate})] {callback}!((__pax_anchor, {json:?}, "predicate", {predicate:?}, "true"));
                    #[cfg(not({predicate}))] {callback}!((__pax_anchor, {json:?}, "predicate", {predicate:?}, "false"));
                "#
                ));
            }
            return Err(e);
        }
    };
    let mut output = String::new();
    let components = sites(&sources, false);
    let runnables = sites(&sources, true);
    let legacy = runnables
        .get(&request.site)
        .is_some_and(|item| !matches!(item, syn::Item::Macro(_)));
    // The source-driven path emits its own cartridge instead of going through
    // render_generated_cartridge; preserve the same release feature boundary.
    if (request.runnable || legacy)
        && crate::is_root_crate()
        && cfg!(feature = "designtime")
        && crate::env_flag_explicitly_disabled("PAX_BUILD_DESIGNTIME")
    {
        return Err(eyre!(
            "Pax release builds cannot include the `pax-engine/designtime` feature. Remove the transitive designtime feature activation or build this app in debug mode."
        ));
    }
    if runnables.len() > 1
        && runnables
            .values()
            .any(|item| !matches!(item, syn::Item::Macro(_)))
    {
        return Err(eyre!(
            "Use runnable! for multiple roots; do not mix it with legacy #[main]"
        ));
    }
    let emitter = components
        .keys()
        .next()
        .or_else(|| runnables.keys().next())
        .unwrap();
    if &request.site == emitter {
        let mut library_sources = sources.clone();
        for dependency in &request.dependencies {
            library_sources.extend(discover(dependency, session)?);
        }
        let packages = source_packages(&request);
        if let Err(error) =
            pax_codegen::static_analysis::resolve_library_sources(&packages, library_sources)
        {
            return request_dependency(&request, error);
        }
    }
    if !request.runnable {
        let mut item = components
            .get(&request.site)
            .ok_or_else(|| {
                eyre!(
                    "Missing component site {:?}; candidates {:?}",
                    request.site,
                    components.keys()
                )
            })?
            .clone();
        let attrs = match &mut item {
            syn::Item::Struct(x) => &mut x.attrs,
            syn::Item::Enum(x) => &mut x.attrs,
            _ => unreachable!(),
        };
        // Attributes before #[pax] may already have expanded (notably derive).
        // Replaying them from disk would produce duplicate implementations.
        attrs.retain(|a| {
            !a.path
                .segments
                .last()
                .is_some_and(|segment| segment.ident == "pax")
                && !a.path.is_ident("main")
                && !(legacy && a.path.is_ident("init"))
                && request
                    .attributes
                    .contains(&a.path.to_token_stream().to_string())
        });
        output.push_str(&format!("#[{expand}] {}", item.to_token_stream()));
    }
    if request.runnable || legacy {
        let item = runnables
            .get(&request.site)
            .ok_or_else(|| eyre!("Runnable is not in the selected source graph"))?;
        let declaration = runnable_declaration(item)?;
        let root = declaration.root.to_token_stream().to_string();
        let initializer = declaration
            .init
            .map(|p| p.to_token_stream().to_string())
            .unwrap_or_else(|| format!("|_| Ok(<{root}>::default())"));
        let name = initializer_name(&request.site);
        let engine = &request.engine;
        output.push_str(&format!(r#"
            #[doc(hidden)] pub(crate) fn {name}(ctx: &{engine}::api::InitContext) -> {engine}::api::AppResult<{engine}::api::pax_value::PaxAny> {{
                let result: {engine}::api::AppResult<{root}> = ({initializer})(ctx);
                let root = result?;
                Ok({engine}::api::pax_value::ToFromPaxAny::to_pax_any(root))
            }}
        "#));
    }
    if &request.site == emitter {
        // Helpers contain absolute source paths and package declarations. Cargo
        // may reuse artifacts across relocated checkouts, so track both the
        // manifest directory environment and the manifest file explicitly.
        output.push_str(r#"const _: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"));"#);
        let mut snapshots = vec![request.snapshot.clone()];
        snapshots.extend(request.dependencies.clone());
        let json = serde_json::to_string(&snapshots)?;
        // A package-qualified name avoids glob-reexport collisions with other
        // component libraries while remaining discoverable without their paths.
        let helper = handoff_helper_name(&request.snapshot.package.name, "source_config");
        output.push_str(&format!(r#"
            #[doc(hidden)] #[macro_export]
            macro_rules! {helper} {{
                ($callback:path, $anchor:ident, $state:literal) => {{ $callback!(($anchor, $state, "dependency", {json:?})); }};
            }}
        "#));
        if request.snapshot.package.crate_name != request.snapshot.package.name.replace('-', "_") {
            let alternate =
                handoff_helper_name(&request.snapshot.package.crate_name, "source_config");
            output.push_str(&format!(r#"
                #[doc(hidden)] #[macro_export]
                macro_rules! {alternate} {{
                    ($callback:path, $anchor:ident, $state:literal) => {{ $callback!(($anchor, $state, "dependency", {json:?})); }};
                }}
            "#));
        }
        output.push_str(&format!(
            "const _: Option<&str> = option_env!({:?});",
            pax_codegen::TEMPLATE_INPUT_DIR
        ));
        for path in sources.keys() {
            let path = crate::template_tracking_path(path);
            output.push_str(&format!("const _: &[u8] = include_bytes!({path:?});"));
        }
    }
    if (!request.runnable && !legacy) || Some(&request.site) != runnables.keys().next() {
        return Ok(output);
    }
    let key = serde_json::to_string(&(request.snapshot.clone(), request.dependencies.clone()))?;
    if let Some(program) = session.programs.get(&key) {
        output.push_str(program);
        return Ok(output);
    }
    let mut all_sources = sources;
    // The legacy attribute is a single default-initialized runnable. Normalize
    // only this crate's selected AST, preserving its original source spans.
    for file in all_sources.values_mut() {
        normalize_legacy(&mut file.items)?;
    }
    for dependency in &request.dependencies {
        all_sources.extend(discover(dependency, session)?);
    }
    let project = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let packages = source_packages(&request);
    let owner_package = package(session)?;
    // A wasm-bindgen export is a reachability root before wasm-split runs.
    // Keep the dependency's catalog and typed initializers available to Rust,
    // but only the selected library can start a Web app or its loader.
    let web_adapter = request.snapshot.facts["target_arch = \"wasm32\""] && crate::is_root_crate();
    let split_web = web_adapter
        && !crate::designtime_enabled()
        && std::env::var("PAX_WEB_RELEASE").as_deref() == Ok("1");
    let catalog = match pax_codegen::static_analysis::build_program_catalog_from_sources(
        &project,
        &packages,
        pax_codegen::static_analysis::BuildManifestOptions {
            is_designtime: crate::designtime_enabled(),
            split_web,
        },
        all_sources,
    ) {
        Ok(catalog) => catalog,
        Err(e) => {
            return request_dependency(&request, e);
        }
    };
    let mut manifest = catalog.manifest_for(Some(&catalog.entries()[0].root))?;
    let entry_types: Vec<_> = catalog.entries().iter().map(|e| e.root.clone()).collect();
    // A raw template replay would reinsert the removed declaration as
    // ordinary content. A direct dependency keeps it off the hot-reload list.
    if std::env::var_os(pax_codegen::TEMPLATE_INPUT_DIR).is_some() {
        for root in &entry_types {
            let Some(template) = &manifest.components[root].template else {
                continue;
            };
            if pax_codegen::web_delivery::declarations(template).is_empty() {
                continue;
            }
            if let Some(path) = template.get_file_path() {
                let path = project.join(path);
                if path.extension().is_some_and(|ext| ext == "pax") {
                    let path = path.canonicalize()?;
                    output.push_str(&format!("const _: &[u8] = include_bytes!({path:?});"));
                }
            }
        }
    }
    let loader_manifest =
        pax_codegen::web_delivery::lower(&mut manifest, &entry_types)?.filter(|_| web_adapter);
    let loader = loader_manifest
        .as_ref()
        .map(|screens| screens.by_entry.clone());
    let loader_snippet = loader_manifest
        .as_ref()
        .map(|m| pax_codegen::generate(&m.manifest, crate::designtime_enabled()))
        .unwrap_or_default();
    let plan = split_web.then(|| pax_codegen::split::SplitPlan::analyze(&manifest, &entry_types));

    crate::font_assets::append_native_defaults(
        &mut manifest.assets_dirs,
        &packages,
        request.snapshot.facts["target_os = \"windows\""]
            || request.snapshot.facts["target_os = \"linux\""]
            || request.snapshot.facts["target_os = \"android\""],
    )?;
    let mut font_rows = Vec::new();
    let native_desktop = request.snapshot.facts["target_os = \"windows\""]
        || request.snapshot.facts["target_os = \"linux\""];
    if native_desktop || std::env::var_os("PAX_DISCOVER_NATIVE_FONTS").is_some() {
        use pax_codegen::native_fonts;
        let sources = native_fonts::sources(
            &manifest,
            catalog.entries().iter().map(|e| e.root.clone()),
            &owner_package.metadata["pax"],
        )?;
        let discovery = std::env::var_os("PAX_DISCOVER_NATIVE_FONTS").is_some();
        let mut prepared = true;
        if native_desktop && !sources.is_empty() {
            match native_fonts::prepare(&project, &sources) {
                Ok((lock, root)) => {
                    let lock_path = project.join(native_fonts::LOCK);
                    output.push_str(&format!("const _: &[u8] = include_bytes!({lock_path:?});"));
                    manifest
                        .assets_dirs
                        .push(root.to_string_lossy().into_owned());
                    pax_codegen::static_analysis::validate_asset_paths(&manifest.assets_dirs)?;
                    let mut inputs = std::collections::BTreeSet::new();
                    for locked in lock.sources {
                        if let Some(license) = &locked.source.license {
                            if !license.starts_with("https://") {
                                inputs.insert(project.join(license));
                            }
                        }
                        for face in locked.faces {
                            for name in [face.file(), face.notice()] {
                                inputs.insert(project.join(native_fonts::CACHE).join(&name));
                                inputs.insert(root.join(native_fonts::CACHE).join(&name));
                            }
                            let asset = format!("{}/{}", native_fonts::CACHE, face.file());
                            font_rows.push((
                                locked.source.family.clone(),
                                locked.source.url.clone(),
                                face.style,
                                face.weight,
                                asset,
                            ));
                        }
                    }
                    for path in inputs {
                        output.push_str(&format!("const _: &[u8] = include_bytes!({path:?});"));
                    }
                }
                // A CLI discovery pass exposes the manifest so the packager can resolve new sources.
                Err(_) if discovery && crate::is_root_crate() => {
                    prepared = false;
                }
                Err(error) => return Err(error),
            }
        }
        if crate::is_root_crate() {
            if let Some(path) = std::env::var_os("PAX_MANIFEST_OUTPUT") {
                let path = PathBuf::from(path).with_extension("fonts.json");
                let bytes = serde_json::to_vec(&native_fonts::Discovery { sources, prepared })?;
                if std::fs::read(&path).ok().as_deref() != Some(&bytes) {
                    std::fs::write(&path, bytes)?;
                }
                output.push_str(&format!("const _: &[u8] = include_bytes!({path:?});"));
            }
        }
    }
    for name in [
        pax_codegen::TEMPLATE_INPUT_DIR,
        "PAX_DIR",
        "PAX_MANIFEST_OUTPUT",
        "PAX_NATIVE_FONT_LOCK",
        "PAX_DISCOVER_NATIVE_FONTS",
        "PAX_CARTRIDGE_MANIFEST_DIR",
        "PAX_BUILD_CARTRIDGE",
        "CARGO_PRIMARY_PACKAGE",
        "PAX_BUILD_TARGET",
        "PAX_BUILD_DESIGNTIME",
        "PAX_WEB_RELEASE",
    ] {
        output.push_str(&format!("const _: Option<&str> = option_env!({name:?});"));
    }
    if crate::is_root_crate() {
        if let Some(path) = std::env::var_os("PAX_MANIFEST_OUTPUT") {
            let path = PathBuf::from(path);
            if web_adapter {
                let delivery = pax_codegen::web_delivery::WebDelivery::from_program(
                    &manifest,
                    &entry_types,
                    loader_manifest.as_ref(),
                    plan.as_ref(),
                );
                let output_path = path.with_extension("web.json");
                let bytes = serde_json::to_vec(&delivery)?;
                if std::fs::read(&output_path).ok().as_deref() != Some(&bytes) {
                    std::fs::write(&output_path, bytes)?;
                }
                output.push_str(&format!(
                    "const _: &[u8] = include_bytes!({output_path:?});"
                ));
            }
            // Packaging metadata stays separate from both runtime definition graphs.
            if let Some(loader_manifest) = &loader_manifest {
                let loader_path = path.with_file_name("manifest-loader-web.json");
                let bytes = manifest_bytes(&loader_manifest.manifest)?;
                if std::fs::read(&loader_path).ok().as_deref() != Some(bytes.as_slice()) {
                    std::fs::write(&loader_path, bytes)?;
                }
                output.push_str(&format!(
                    "const _: &[u8] = include_bytes!({loader_path:?});"
                ));
            }
            let bytes = manifest_bytes(&manifest)?;
            if std::fs::read(&path).ok().as_deref() != Some(bytes.as_slice()) {
                std::fs::write(&path, bytes)?;
            }
            // Removing the sidecar invalidates Cargo's dependency fingerprint,
            // so a warm packaging build recreates it before include_bytes runs.
            output.push_str(&format!("const _: &[u8] = include_bytes!({path:?});"));
        }
    }
    let mut roots = Vec::new();
    let mut arms = String::new();
    for entry in catalog.entries() {
        let name = entry.root.to_string();
        roots.push(name.clone());
        let declaration = &entry.declarations[0];
        if !entry.declarations.iter().all(|other| {
            other.initializer == declaration.initializer
                && (other.initializer.is_none() || other.module == declaration.module)
        }) {
            return Err(eyre!(
                "Runnable root {name} has ambiguous initializers; use one initializer per root"
            ));
        }
        let site = Site {
            file: declaration.file.clone(),
            line: declaration.line,
            column: declaration.column,
        };
        let function = initializer_name(&site);
        arms.push_str(&format!(
            "{name:?} => {}::{function}(ctx),",
            declaration.module
        ));
    }
    let engine = &request.engine;
    let package = package(session)?;
    let library = package
        .targets
        .iter()
        .find(|t| t.src_path.as_std_path() == request.snapshot.package.entry)
        .unwrap();
    let native_exports =
        pax_codegen::project_layout::NativeExports::new(&package.id.repr, &library.name);
    let program_id_export = &native_exports.program_id;
    let designtime = crate::designtime_enabled();
    let mut generated = if let Some(plan) = plan.as_ref().filter(|plan| !plan.sites.is_empty()) {
        let mut runtime = manifest.clone();
        pax_codegen::add_runtime_root(&mut runtime);
        pax_codegen::cartridge_generation::render_program(
            &manifest,
            &runtime,
            designtime,
            Some(plan),
        )
    } else {
        pax_codegen::generate(&manifest, designtime)
    };
    let mut hasher = Sha256::new();
    if native_desktop {
        let ty = format!("{engine}::pax_chassis_common::desktop::BundledFontFace");
        let rows: Vec<_> = font_rows.iter().map(|(family, source, style, weight, asset)| {
            format!("{ty} {{family:{family:?},source:{source:?},style:{style:?},weight:{weight:?},asset:{asset:?}}}")
        }).collect();
        generated.push_str(&format!(
            "const __PAX_NATIVE_FONT_FACES: &[{ty}] = &[{}];",
            rows.join(",")
        ));
        hasher.update(serde_json::to_vec(&font_rows)?);
    }
    hasher.update(pax_manifest::binary::to_vec(&manifest)?);
    hasher.update([u8::from(designtime)]);
    hasher.update(serde_json::to_vec(&(
        request.snapshot.clone(),
        request.dependencies.clone(),
    ))?);
    for path in session.source_paths() {
        hasher.update(std::fs::read(&path)?);
        let path = crate::template_tracking_path(&path);
        generated.push_str(&format!("const _: &[u8] = include_bytes!({path:?});"));
    }
    let id = format!("{:x}", hasher.finalize());
    generated.push_str(&format!(r#"
        fn __pax_select_entry(entry: &str) -> Result<&'static str, String> {{
            const ROOTS: &[&str] = &{roots:?};
            if entry.is_empty() && ROOTS.len() == 1 {{ return Ok(ROOTS[0]); }}
            ROOTS.iter().copied().find(|root| *root == entry)
                .ok_or_else(|| format!("Select a declared runnable root: {{:?}}", ROOTS))
        }}
        fn __pax_initialize(entry: &str, ctx: &{engine}::api::InitContext) -> {engine}::api::AppResult<{engine}::api::pax_value::PaxAny> {{
            match entry {{ {arms} _ => Err("unknown runnable root".into()) }}
        }}
        // A component library can retain the catalog without a platform adapter.
        #[allow(dead_code)]
        pub(crate) fn init_manifest_for(entry: &str) -> pax_manifest::PaxManifest {{
            __pax_root_manifest(init_manifest(),entry)
        }}
        fn __pax_root_manifest(mut manifest:pax_manifest::PaxManifest, entry:&str) -> pax_manifest::PaxManifest {{
            let root = manifest.components.keys().find(|id|id.to_string() == entry).unwrap().clone();
            manifest.main_component_type_id = root.clone();
            for component in manifest.components.values_mut() {{ component.is_main_component = component.type_id == root; }}
            let wrapper = pax_manifest::TypeId::build_singleton("ROOT_COMPONENT", Some("RootComponent"));
            let mut template = pax_manifest::ComponentTemplate::new(wrapper.clone(), None);
            let mut node = pax_manifest::TemplateNodeDefinition::default(); node.type_id = root; template.add(node);
            manifest.components.get_mut(&wrapper).unwrap().template = Some(template);
            manifest
        }}
        #[cfg(any(target_os = "macos", target_os = "ios", target_os = "windows", target_os = "linux", target_os = "android"))]
        #[unsafe(export_name = {program_id_export:?})]
        pub unsafe extern "C" fn pax_cartridge_program_id(buffer: *mut u8, capacity: usize) -> usize {{
            let bytes = {id:?}.as_bytes();
            if !buffer.is_null() && capacity >= bytes.len() {{ std::ptr::copy_nonoverlapping(bytes.as_ptr(), buffer, bytes.len()); }}
            bytes.len()
        }}
    "#));
    let build_config = crate::TemplateBuildConfig {
        web: request.snapshot.facts["target_arch = \"wasm32\""],
        macos: request.snapshot.facts["target_os = \"macos\""],
        ios: request.snapshot.facts["target_os = \"ios\""],
        ipados: std::env::var("PAX_BUILD_TARGET").as_deref() == Ok("ipados"),
        windows: request.snapshot.facts["target_os = \"windows\""],
        linux: request.snapshot.facts["target_os = \"linux\""],
        android: request.snapshot.facts["target_os = \"android\""],
        designtime,
    };
    let adapter = crate::TemplateArgsCartridge {
        catalog: true,
        loader,
        loader_snippet,
        native_exports: native_exports.clone(),
        web_entrypoint: web_adapter
            .then(|| pax_codegen::project_layout::web_entrypoint(&package.id.repr, &library.name)),
        root_path: format!("{engine}::api::pax_value::PaxAny"),
        initializer: "|ctx| __pax_initialize(entry, ctx)".into(),
        cartridge_snippet: generated,
        engine_import_path: engine.clone(),
        build_config,
    }
    .render_once()?;
    let recipe = serde_json::to_string(&serde_json::json!({
        "library": library.name, "programId": id, "nativeExports": native_exports, "assets":manifest.assets_dirs,
        "title": package.metadata.get("pax").and_then(|p|p.get("title")).and_then(|s|s.as_str()).unwrap_or(&package.name),
        "roots": roots,
    }))?;
    let mut helpers = vec![handoff_helper_name(&package.name, "program")];
    if library.name.replace('-', "_") != package.name.replace('-', "_") {
        helpers.push(handoff_helper_name(&library.name, "program"));
    }
    let fonts = if request.snapshot.facts["target_os = \"windows\""] {
        crate::font_assets::inventory(&manifest.assets_dirs)?
    } else {
        "&[]".to_owned()
    };
    let callback = if library.crate_types.iter().any(|kind| kind == "cdylib") {
        format!("$($callback)::+!(({recipe:?}, $options, {fonts}))")
    } else {
        r#"compile_error!("The selected UI library needs crate-type = [\"rlib\", \"cdylib\"]")"#
            .into()
    };
    let program_helpers = helpers
        .into_iter()
        .map(|helper| {
            format!(
                r#"
        #[doc(hidden)] #[macro_export]
        macro_rules! {helper} {{ ($($callback:ident)::+, $options:expr) => {{ {callback} }}; }}
    "#
            )
        })
        .collect::<String>();
    let standard_library = if engine.replace(' ', "") == "pax_kit::pax_engine" {
        "use pax_kit::pax_std;"
    } else {
        ""
    };
    let program = format!(
        r#"
        #[allow(unused_imports)] mod __pax_cartridge {{
            use super::*;
            use {engine} as pax_engine;
            use {engine}::*;
            use {engine}::api::*;
            {standard_library}
            {adapter}
        }}
        pub use __pax_cartridge::*;
        #[cfg(target_os = "windows")]
        const _: &[(usize, &str, &str, &[u8])] = {fonts};
        {program_helpers}
    "#
    );
    session.programs.insert(key, program.clone());
    output.push_str(&program);
    Ok(output)
}

fn manifest_bytes(manifest: &impl Serialize) -> Result<Vec<u8>> {
    // Cargo tracks this sidecar through include_bytes!. Hash-map iteration
    // order must not rewrite it and invalidate an otherwise unchanged build.
    let mut value = serde_json::to_value(manifest)?;
    value.sort_all_objects();
    Ok(serde_json::to_vec(&value)?)
}

#[cfg(test)]
mod manifest_output_tests {
    use super::*;

    #[test]
    fn sidecar_order_is_stable_without_changing_array_order_or_values() {
        #[derive(Serialize)]
        struct Forward {
            a: u8,
            z: u8,
        }
        #[derive(Serialize)]
        struct Reverse {
            z: u8,
            a: u8,
        }
        #[derive(Serialize)]
        struct Nested<T> {
            items: Vec<T>,
        }

        let forward = Nested {
            items: vec![Forward { a: 1, z: 2 }, Forward { a: 3, z: 4 }],
        };
        let reverse = Nested {
            items: vec![Reverse { z: 2, a: 1 }, Reverse { z: 4, a: 3 }],
        };
        assert_ne!(
            serde_json::to_vec(&forward).unwrap(),
            serde_json::to_vec(&reverse).unwrap()
        );
        let bytes = manifest_bytes(&forward).unwrap();
        assert_eq!(bytes, manifest_bytes(&reverse).unwrap());
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
            serde_json::to_value(&forward).unwrap()
        );
        let changed = Nested {
            items: vec![Forward { a: 3, z: 4 }, Forward { a: 1, z: 2 }],
        };
        assert_ne!(bytes, manifest_bytes(&changed).unwrap());
    }
}

fn initializer_name(site: &Site) -> String {
    let digest = Sha256::digest(serde_json::to_vec(site).unwrap());
    format!("__pax_initialize_{digest:x}")
}

impl Session {
    fn source_paths(&self) -> Vec<PathBuf> {
        let mut paths: Vec<_> = self
            .discoveries
            .values()
            .flat_map(|s| s.keys().cloned())
            .collect();
        paths.sort();
        paths.dedup();
        paths
    }
}

fn runnable_declaration(item: &syn::Item) -> Result<pax_manifest::runnable::RunnableDeclaration> {
    let tokens = match item {
        syn::Item::Macro(item) => item.mac.tokens.clone(),
        syn::Item::Struct(item) => legacy_tokens(&item.ident, &item.attrs)?,
        syn::Item::Enum(item) => legacy_tokens(&item.ident, &item.attrs)?,
        _ => return Err(eyre!("Unsupported runnable declaration")),
    };
    Ok(syn::parse2(tokens)?)
}

fn normalize_legacy(items: &mut Vec<syn::Item>) -> Result<()> {
    let mut declarations = Vec::new();
    for item in items.iter_mut() {
        let declaration = match item {
            syn::Item::Struct(item) => legacy_tokens(&item.ident, &item.attrs)?,
            syn::Item::Enum(item) => legacy_tokens(&item.ident, &item.attrs)?,
            _ => proc_macro2::TokenStream::new(),
        };
        let ident = match item {
            syn::Item::Struct(item) if item.attrs.iter().any(|a| a.path.is_ident("main")) => {
                item.attrs.retain(|a| !a.path.is_ident("main"));
                Some(item.ident.clone())
            }
            syn::Item::Enum(item) if item.attrs.iter().any(|a| a.path.is_ident("main")) => {
                item.attrs.retain(|a| !a.path.is_ident("main"));
                Some(item.ident.clone())
            }
            syn::Item::Mod(item) => {
                if let Some((_, items)) = &mut item.content {
                    normalize_legacy(items)?;
                }
                None
            }
            _ => None,
        };
        if let Some(ident) = ident {
            // An interpolated #[init] path keeps the attribute's earlier span.
            // Catalog lookup must use the component site where its initializer
            // helper was emitted, not a span joined with that attribute.
            let declaration: proc_macro2::TokenStream = declaration
                .into_iter()
                .map(|mut token| {
                    token.set_span(ident.span());
                    token
                })
                .collect();
            declarations.push(syn::parse2(
                quote::quote_spanned!(ident.span()=> pax_kit::runnable! { #declaration }),
            )?);
        }
    }
    items.extend(declarations);
    Ok(())
}

#[cfg(test)]
mod legacy_site_tests {
    use super::*;

    #[test]
    fn custom_initializers_preserve_the_component_site_when_normalized() {
        for declaration in [
            "#[pax]\n#[main]\n#[init(crate::initialize)]\npub struct Root {}",
            "mod nested {\n#[pax]\n#[init(super::initialize)]\n#[main]\npub enum Root { First }\n}",
        ] {
            let path = PathBuf::from("fixture.rs");
            let mut sources =
                Sources::from([(path.clone(), syn::parse_file(declaration).unwrap())]);
            let original = sites(&sources, true);
            assert_eq!(original.len(), 1);
            normalize_legacy(&mut sources.get_mut(&path).unwrap().items).unwrap();
            let normalized = sites(&sources, true);
            assert_eq!(
                original.keys().collect::<Vec<_>>(),
                normalized.keys().collect::<Vec<_>>()
            );
            assert_eq!(
                runnable_declaration(original.values().next().unwrap())
                    .unwrap()
                    .init
                    .unwrap()
                    .to_token_stream()
                    .to_string(),
                runnable_declaration(normalized.values().next().unwrap())
                    .unwrap()
                    .init
                    .unwrap()
                    .to_token_stream()
                    .to_string(),
            );
        }
    }
}

pub(crate) fn handoff_helper_name(name: &str, kind: &str) -> String {
    format!("__pax_{kind}_v1_{}", name.replace('-', "_"))
}

fn source_packages(request: &Request) -> Vec<SourcePackage> {
    std::iter::once(&request.snapshot)
        .chain(&request.dependencies)
        .map(|snapshot| {
            let mut package = snapshot.package.clone();
            if !package.dependencies.values().any(|name| name == "pax-std") {
                if let Some((alias, _)) = package
                    .dependencies
                    .iter()
                    .find(|(_, name)| *name == "pax-kit")
                {
                    package
                        .dependencies
                        .insert(format!("{alias}::pax_std"), "pax-std".into());
                }
            }
            package
        })
        .collect()
}

fn request_dependency(request: &Request, error: color_eyre::Report) -> Result<String> {
    let Some(dependency) = error.downcast_ref::<NeedsDependency>() else {
        return Err(error);
    };
    if dependency.owner != request.snapshot.package.entry {
        return Err(eyre!(
            "Dependency helper for {} did not supply its {} source graph",
            dependency.owner.display(),
            dependency.name
        ));
    }
    let mut request = request.clone();
    request.pending = Some(dependency.name.clone());
    let callback = format!("{}::pax_macro::__pax_resume", request.engine);
    let json = serde_json::to_string(&request)?;
    let packages = source_packages(&request);
    let package_name = packages[0]
        .dependencies
        .get(&dependency.name)
        .unwrap_or(&dependency.name);
    let helper = handoff_helper_name(package_name, "source_config");
    Ok(format!(
        "::{}::{helper}!({callback}, __pax_anchor, {json:?});",
        dependency.name
    ))
}

fn legacy_tokens(
    ident: &syn::Ident,
    attributes: &[syn::Attribute],
) -> Result<proc_macro2::TokenStream> {
    let initializer = attributes
        .iter()
        .find(|a| a.path.is_ident("init"))
        .map(|a| a.parse_args::<syn::Path>())
        .transpose()?;
    Ok(if let Some(initializer) = initializer {
        quote::quote_spanned!(ident.span()=> root: #ident, init: #initializer)
    } else {
        quote::quote_spanned!(ident.span()=> root: #ident)
    })
}

// Dependency macro_rules helpers must forward the requesting crate's syntax
// context. A fresh call_site after a helper expansion belongs to the helper's
// crate and cannot resolve the caller's other dependency aliases.
fn anchor_tokens(
    tokens: proc_macro::TokenStream,
    anchor: proc_macro::Span,
) -> proc_macro::TokenStream {
    tokens
        .into_iter()
        .map(|mut token| {
            if let proc_macro::TokenTree::Group(group) = token {
                let mut rebuilt = proc_macro::Group::new(
                    group.delimiter(),
                    anchor_tokens(group.stream(), anchor),
                );
                rebuilt.set_span(anchor);
                token = proc_macro::TokenTree::Group(rebuilt);
            }
            token.set_span(anchor);
            token
        })
        .collect()
}
