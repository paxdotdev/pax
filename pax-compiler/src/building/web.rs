#[path = "web_loading.rs"]
mod loading;
pub(crate) use loading::{delivery, split_tool_paths};
use crate::building::web_public::{
    existing_project_public_dir, materialize_public_dir, project_public_dir, validate_public_dir,
};
use crate::dev_session::{
    self, now_ms, project_designtime_manifest_file, project_dev_dir, remove_project_active_session,
    write_project_active_session, DevSession,
};
use crate::helpers::{
    configure_pax_build_env, pax_project_feature_args, wait_with_output, ASSETS_DIR_NAME,
    BUILD_DIR_NAME, DIR_IGNORE_LIST_WEB, INTERFACE_DIR_NAME, PAX_BADGE,
};
use crate::web_modules;
use crate::{
    copy_dir_recursively, prepare_cartridge_sources, BuildTimings, RunContext,
    RunLifecycleNotifier, RunTarget,
};

use color_eyre::eyre;
use flate2::{write::GzEncoder, Compression};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};

use dotenv::dotenv;
use eyre::eyre;
use pax_manifest::PaxManifest;
#[cfg(unix)]
use std::os::unix::process::CommandExt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WasmSize {
    raw_size: u64,
    gzip_size: u64,
}

struct BundleStat {
    filename: String,
    raw_size: u64,
    gzip_size: Option<u64>,
}

fn gzip_size(bytes: &[u8]) -> Result<u64, eyre::Report> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(bytes)?;
    Ok(encoder.finish()?.len() as u64)
}

fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{} {}", bytes, UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

fn collect_bundle_stat(
    build_dest: &Path,
    filename: &str,
    measured: Option<WasmSize>,
    profiling: bool,
) -> eyre::Result<Option<BundleStat>> {
    let file = build_dest.join(filename);
    let raw_size = match fs::metadata(&file) {
        Ok(metadata) => metadata.len(),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    // Public files cannot replace generated modules. Only reuse the chosen
    // candidate of this compilation, and fail closed on a size mismatch.
    let gzip_size = match measured.filter(|s| s.raw_size == raw_size) {
        Some(size) => Some(size.gzip_size),
        None if profiling => Some(gzip_size(&fs::read(file)?)?),
        None => None,
    };
    Ok(Some(BundleStat {
        filename: filename.to_string(),
        raw_size,
        gzip_size,
    }))
}

fn web_bundle_report_label(build_mode_name: &str) -> Option<&'static str> {
    match build_mode_name {
        "release" => Some("RELEASE MODE"),
        "profiling" => Some("PROFILING MODE"),
        _ => None,
    }
}

// The optimizer is optional. Use the emitted graph for membership and
// reuse optimizer measurements only for the gzip column.
fn bundle_files(dir: &Path) -> eyre::Result<(Vec<String>, web_modules::Modules)> {
    let mut files = vec![web_modules::BOOTSTRAP.to_owned()];
    let modules = if dir.join(web_modules::GRAPH).try_exists()? {
        let modules = web_modules::read(dir)?;
        files.extend(modules.values().map(|(file, _, _)| file.clone()));
        modules
    } else {
        files.push(web_modules::APPLICATION.to_owned());
        Default::default()
    };
    files.extend(
        [
            "pax-cartridge.js",
            "pax-interface-web.js",
            web_modules::ADAPTER,
            "pax-split-loader.js",
        ]
        .map(str::to_owned),
    );
    Ok((files, modules))
}

fn entry_wasm<'a>(modules: &'a web_modules::Modules, site: &str) -> Option<Vec<&'a str>> {
    let (entry, _, deps) = modules.get(site)?;
    let mut files = vec![web_modules::BOOTSTRAP, entry.as_str()];
    for dep in deps {
        files.push(modules.get(dep)?.0.as_str());
    }
    Some(files)
}

fn print_web_bundle_stats(
    pax_dir: &Path,
    build_dest: &Path,
    label: &str,
    profiling: bool,
    measured: &std::collections::BTreeMap<String, WasmSize>,
) {
    let (files, modules) = match bundle_files(build_dest) {
        Ok(files) => files,
        Err(err) => {
            eprintln!("{} 📦 Failed to list web bundle files: {}", *PAX_BADGE, err);
            return;
        }
    };
    let stats_result = files
        .iter()
        .map(String::as_str)
        .filter_map(|filename| {
            collect_bundle_stat(
                build_dest,
                filename,
                measured.get(filename).copied(),
                profiling,
            )
            .transpose()
        })
        .collect::<Result<Vec<_>, _>>();

    let stats = match stats_result {
        Ok(stats) => stats,
        Err(err) => {
            eprintln!(
                "{} 📦 Failed to calculate web bundle stats: {}",
                *PAX_BADGE, err
            );
            return;
        }
    };

    if stats.is_empty() {
        return;
    }

    println!("{} 📦 Web bundle stats ({label})", *PAX_BADGE);
    let row = |name: &str, raw, gzip: Option<u64>| {
        let estimate = gzip
            .map(|bytes| format!("  {:>10} gzip estimate", format_bytes(bytes)))
            .unwrap_or_default();
        println!(
            "{}    {name:<24} {:>10} emitted{estimate}",
            *PAX_BADGE,
            format_bytes(raw)
        );
    };
    for stat in &stats {
        row(&stat.filename, stat.raw_size, stat.gzip_size);
    }
    let sum = |files: Vec<&BundleStat>, name: &str| {
        row(
            name,
            files.iter().map(|s| s.raw_size).sum(),
            files.iter().map(|s| s.gzip_size).sum(),
        );
    };
    let wasm = stats
        .iter()
        .filter(|s| s.filename.ends_with(".wasm"))
        .collect::<Vec<_>>();
    if wasm.len() > 1 {
        sum(wasm, "Wasm total");
    }
    sum(stats.iter().collect(), "listed files");

    // Each row is an alternative cold visit. Count shared providers once
    // and exclude independent requests initiated later by page content.
    if !modules.is_empty() {
        if let Ok(plan) = delivery(pax_dir) {
            for (path, site) in loading::route_hints(&plan) {
                if let Some(files) = entry_wasm(&modules, &site) {
                    let subset = stats
                        .iter()
                        .filter(|stat| files.contains(&stat.filename.as_str()))
                        .collect();
                    sum(subset, &format!("Entry Wasm {path}"));
                }
            }
        }
    }
}

fn web_cargo_features(ctx: &RunContext) -> String {
    let mut features = vec!["web"];
    if ctx.should_run_designtime {
        features.push("designtime");
    }
    pax_project_feature_args(&ctx.project_path, &features).join(",")
}

fn apply_release_size_profile(cmd: &mut Command, preserve_wasm_names: bool) {
    cmd.env("CARGO_PROFILE_RELEASE_OPT_LEVEL", "z")
        .env("CARGO_PROFILE_RELEASE_LTO", "true")
        .env("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "1")
        .env("CARGO_PROFILE_RELEASE_PANIC", "abort");

    if preserve_wasm_names {
        cmd.env("CARGO_PROFILE_RELEASE_DEBUG", "true")
            .env("CARGO_PROFILE_RELEASE_SPLIT_DEBUGINFO", "off");
    } else if std::env::var_os("PAX_RELEASE_KEEP_SYMBOLS").is_none() {
        cmd.env("CARGO_PROFILE_RELEASE_STRIP", "symbols");
    }
}

fn configure_web_rasterization(cmd: &mut Command) {
    // Both commands target Wasm. Merge with the project's build.rustflags.
    // More specific target flags still have their normal Cargo precedence.
    cmd.arg("--config")
        .arg(r#"build.rustflags=["-C","target-feature=+simd128","-C","link-arg=--emit-relocs"]"#);
    // Software rasterization needs vectorization and loop optimization even in
    // development. Keep the rest of the release cartridge optimized for size.
    for profile in ["dev", "release"] {
        for package in ["pax-runtime", "vello_cpu", "vello_common", "fearless_simd"] {
            cmd.arg("--config")
                .arg(format!("profile.{profile}.package.{package}.opt-level=3"));
        }
    }
}

fn wasm_opt_binary_name() -> &'static str {
    if cfg!(windows) {
        "wasm-opt.exe"
    } else {
        "wasm-opt"
    }
}

fn find_executable_on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|entry| entry.join(name))
        .find(|candidate| candidate.is_file())
}

fn wasm_pack_cache_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        roots.push(home.join("Library/Caches/.wasm-pack"));
        roots.push(home.join(".cache/.wasm-pack"));
        roots.push(home.join(".wasm-pack"));
    }
    if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        roots.push(local_app_data.join(".wasm-pack"));
    }
    roots
}

fn explicit_tool(variable: &str, path: PathBuf) -> eyre::Result<PathBuf> {
    if !path.is_file() {
        return Err(eyre!(
            "{variable} selects {}, which is not a file; set it to the tool executable or unset it to use PATH/cache discovery",
            path.display()
        ));
    }
    // A bare filename passed to Command would search PATH instead of running
    // the local file that we just checked.
    path.canonicalize().map_err(|err| {
        eyre!(
            "Cannot resolve {variable} executable {}: {err}",
            path.display()
        )
    })
}

// Cache directory names are not a compatibility policy. In particular,
// lexicographic order does not identify the matching wasm-bindgen schema.
fn cached_wasm_pack_tool(
    roots: &[PathBuf],
    prefix: &str,
    relative_executable: &Path,
    variable: &str,
) -> eyre::Result<Option<PathBuf>> {
    let mut candidates = Vec::new();
    for root in roots {
        let Ok(entries) = fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if !file_name.starts_with(prefix) {
                continue;
            }
            let candidate = path.join(relative_executable);
            if candidate.is_file() {
                candidates.push(candidate);
            }
        }
    }
    candidates.sort();
    candidates.dedup();
    if candidates.len() > 1 {
        return Err(eyre!(
            "Multiple cached tool executables found: {}. Select the compatible executable with {variable}, or install it on PATH",
            candidates.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ")
        ));
    }
    Ok(candidates.pop())
}

fn find_wasm_opt() -> eyre::Result<Option<PathBuf>> {
    let name = wasm_opt_binary_name();
    for variable in ["PAX_WASM_OPT", "WASM_OPT"] {
        if let Some(path) = std::env::var_os(variable) {
            return explicit_tool(variable, path.into()).map(Some);
        }
    }
    if let Some(path) = find_executable_on_path(name) {
        return Ok(Some(path));
    }
    cached_wasm_pack_tool(
        &wasm_pack_cache_roots(),
        "wasm-opt-",
        &Path::new("bin").join(name),
        "PAX_WASM_OPT",
    )
}

fn optimize_web_wasm(
    wasm_path: &Path,
    process_child_ids: &Arc<Mutex<Vec<u64>>>,
    preserve_wasm_names: bool,
) -> Result<Option<WasmSize>, eyre::Report> {
    let Some(wasm_opt) = find_wasm_opt()? else {
        println!(
            "{} 🗜️  Skipping wasm-opt transfer-size candidate; install Binaryen or set PAX_WASM_OPT=/path/to/wasm-opt to enable it",
            *PAX_BADGE
        );
        return Ok(None);
    };

    let original_bytes = fs::read(wasm_path)?;
    let original_raw_size = original_bytes.len() as u64;
    let original_gzip_size = gzip_size(&original_bytes)?;

    let optimized_path = wasm_path.with_extension("wasm-opt.wasm");
    let mut cmd = Command::new(&wasm_opt);
    cmd.arg(wasm_path)
        .arg("-o")
        .arg(&optimized_path)
        .arg("-Oz")
        .arg("--enable-simd")
        .arg("--enable-bulk-memory")
        .arg("--enable-nontrapping-float-to-int")
        .stdout(std::process::Stdio::inherit())
        .stderr(std::process::Stdio::inherit());
    if preserve_wasm_names {
        cmd.arg("-g").arg("--strip-dwarf");
    }

    #[cfg(unix)]
    unsafe {
        cmd.pre_exec(crate::pre_exec_hook);
    }

    println!(
        "{} 🗜️  Optimizing wasm with `{}`",
        *PAX_BADGE,
        wasm_opt.display()
    );
    let child = cmd
        .spawn()
        .map_err(|err| eyre!("failed to run wasm-opt at {}: {}", wasm_opt.display(), err))?;
    let output = wait_with_output(process_child_ids, child);
    if !output.status.success() {
        let _ = fs::remove_file(&optimized_path);
        return Err(eyre!(
            "wasm-opt at {} failed with {}; see its output above. Select a compatible Binaryen executable with PAX_WASM_OPT",
            wasm_opt.display(), output.status
        ));
    }

    let optimized_bytes = fs::read(&optimized_path)?;
    let optimized_raw_size = optimized_bytes.len() as u64;
    let optimized_gzip_size = gzip_size(&optimized_bytes)?;
    let keep_optimized = optimized_gzip_size < original_gzip_size
        || (optimized_gzip_size == original_gzip_size && optimized_raw_size < original_raw_size);

    if keep_optimized {
        fs::copy(&optimized_path, wasm_path)?;
        println!(
            "{} 🗜️  Keeping wasm-opt output: gzip {} -> {}, raw {} -> {}",
            *PAX_BADGE,
            format_bytes(original_gzip_size),
            format_bytes(optimized_gzip_size),
            format_bytes(original_raw_size),
            format_bytes(optimized_raw_size),
        );
    } else {
        println!(
            "{} 🗜️  Keeping pre-wasm-opt wasm for transfer size: gzip {} -> {}, raw {} -> {}",
            *PAX_BADGE,
            format_bytes(original_gzip_size),
            format_bytes(optimized_gzip_size),
            format_bytes(original_raw_size),
            format_bytes(optimized_raw_size),
        );
    }
    fs::remove_file(&optimized_path)?;
    Ok(Some(if keep_optimized {
        WasmSize {
            raw_size: optimized_raw_size,
            gzip_size: optimized_gzip_size,
        }
    } else {
        WasmSize {
            raw_size: original_raw_size,
            gzip_size: original_gzip_size,
        }
    }))
}

pub struct WebLogicReloadBuild {
    pub manifest: PaxManifest,
    pub build_id: String,
    pub extensionless_url: String,
}

/// Bind a reconciled snapshot to the selected entry in this private staged generation.
pub(crate) fn stage_preview_manifest(
    site: &Path,
    project: &Path,
    manifest: &PaxManifest,
) -> eyre::Result<()> {
    let entry = crate::project_layout::ProjectLayout::resolve(project)?.web_entrypoint;
    let path = site.join("pax-cartridge.js");
    let glue = fs::read_to_string(&path)?;
    fs::write(
        &path,
        bind_preview_manifest(
            &glue,
            &entry,
            &manifest.main_component_type_id.to_string(),
            &serde_json::to_string(manifest)?,
        )?,
    )?;
    Ok(())
}

pub(crate) fn bind_preview_manifest(
    glue: &str,
    entry: &str,
    root: &str,
    manifest_json: &str,
) -> eyre::Result<String> {
    bind_preview_entry(glue, entry, root, Some(manifest_json), None)
}

pub(crate) fn bind_preview_entry(
    glue: &str,
    entry: &str,
    root: &str,
    manifest_json: Option<&str>,
    revision: Option<&pax_designtime::messages::RevisionStamp>,
) -> eyre::Result<String> {
    let marker = format!("export function {entry}_preview_manifest_v1(");
    if !glue.lines().any(|line| line.starts_with(&marker)) {
        return Err(eyre!(
            "Selected Web cartridge lacks development manifest startup support"
        ));
    }
    let alias = web_entry_alias(entry);
    let loader_alias = format!("\nexport {{ {entry}_loader as init_loading_screen }};\n");
    let (main, tail) = glue
        .strip_suffix(&loader_alias)
        .map_or((glue, ""), |main| (main, loader_alias.as_str()));
    // A warm artifact may already have its startup snapshot bound. Replace
    // that one generated entry while preserving the original cartridge exports.
    let bound_entry = format!("\n// Pax managed preview entry {entry}\n");
    let prefix = main
        .strip_suffix(&alias)
        .or_else(|| main.rsplit_once(&bound_entry).map(|(prefix, _)| prefix))
        .ok_or_else(|| eyre!("Unrecognized Web cartridge entry"))?;
    let mut properties = Vec::new();
    if let Some(snapshot) = manifest_json {
        let json = serde_json::to_string(snapshot)?;
        properties.push(format!("paxPreviewManifest: {{value: {json}}}"));
    }
    if let Some(revision) = revision {
        let json = serde_json::to_string(&serde_json::to_string(revision)?)?;
        properties.push(format!("paxPreviewRevision: {{value: {json}}}"));
    }
    let properties = properties.join(", ");
    let root = serde_json::to_string(root)?;
    Ok(format!("{prefix}{bound_entry}export function init_web(host) {{\n    if (host.entry && host.entry !== {root}) return {entry}(host);\n    const preview = Object.create(host, {{{properties}}});\n    return {entry}(preview);\n}}\n{tail}"))
}

fn web_entry_alias(entrypoint: &str) -> String {
    format!("\nexport {{ {entrypoint} as init_web }};\n")
}

fn expose_selected_web_entrypoint(interface_path: &Path, entrypoint: &str) -> eyre::Result<()> {
    // The macro chooses the adapter before linking. Still validate the exact
    // package/target identity here, including when reusing older glue.
    let alias = web_entry_alias(entrypoint);
    let declaration = format!("function {entrypoint}(");
    let mut updates = Vec::new();
    for extension in ["js", "d.ts"] {
        let path = interface_path.join(format!("pax-cartridge.{extension}"));
        let mut contents = fs::read_to_string(&path)?;
        let declared = contents.lines().any(|line| {
            let line = line.trim_start();
            let line = line.strip_prefix("export ").unwrap_or(line);
            line.strip_prefix("async ")
                .unwrap_or(line)
                .starts_with(&declaration)
        });
        if !declared {
            return Err(eyre!(
                "{} is missing the selected Pax application entry point {entrypoint}. Check that this workspace has its own Cargo target and build directories.",
                path.display()
            ));
        }
        if !contents.ends_with(&alias) {
            contents.push_str(&alias);
            updates.push((path, contents));
        }
    }
    for (path, contents) in updates {
        fs::write(path, contents)?;
    }
    Ok(())
}

fn web_build_mode(ctx: &RunContext) -> &'static str {
    if ctx.profile_wasm_size {
        "profiling"
    } else if ctx.optimized_dev {
        "optimized-dev"
    } else if ctx.is_release {
        "release"
    } else {
        "debug"
    }
}

pub(crate) fn compile_web_cartridge(
    ctx: &RunContext,
    pax_dir: &PathBuf,
    process_child_ids: Arc<Mutex<Vec<u64>>>,
    timings: &mut BuildTimings,
) -> Result<(PathBuf, &'static str), eyre::Report> {
    let layout = crate::project_layout::ProjectLayout::resolve(&ctx.project_path)?;
    let mut cartridge_ctx = ctx.clone();
    cartridge_ctx.project_path = layout.cartridge_dir.clone();
    let is_release: bool = ctx.is_release;
    let is_profiling = ctx.profile_wasm_size;

    crate::validate_release_cargo_feature_boundary(&cartridge_ctx, &["wasm32-unknown-unknown"])?;

    timings.web_wasm.clear();
    let build_mode_name = web_build_mode(ctx);

    let interface_path = pax_dir.join(INTERFACE_DIR_NAME).join("web");

    if loading::compile(
        &cartridge_ctx,
        pax_dir,
        &layout,
        &interface_path,
        &process_child_ids,
        timings,
    )? {
        return Ok((interface_path, build_mode_name));
    }

    // Use wasm-pack's version selection and normal output for an ordinary
    // cartridge. Its cargo command must reuse exactly the same build units.
    let mut cmd = Command::new("wasm-pack");
    cmd.current_dir(&layout.cartridge_dir)
        .arg("build")
        .arg("--target")
        .arg("web")
        .arg("--out-name")
        .arg("pax-cartridge")
        .arg("--out-dir")
        .arg(
            pax_dir
                .join(INTERFACE_DIR_NAME)
                .join("web")
                .to_str()
                .unwrap(),
        )
        .env("PAX_DIR", &pax_dir)
        .env(
            "PAX_MANIFEST_OUTPUT",
            pax_dir.join("manifest-wasm32-unknown-unknown.json"),
        )
        .stdout(std::process::Stdio::inherit())
        .stderr(std::process::Stdio::inherit());
    crate::configure_dev_optimization(&mut cmd, ctx.optimized_dev, ctx.template_inputs.as_deref());
    layout.configure_cartridge(&mut cmd);

    if is_profiling {
        cmd.arg("--profiling");
        cmd.arg("--no-opt");
    } else if is_release {
        cmd.arg("--release");
        cmd.arg("--no-opt");
    } else {
        cmd.arg("--dev");
    }
    loading::configure(&mut cmd, &cartridge_ctx);
    // wasm-pack forwards trailing Cargo switches verbatim. Put its own profile
    // flags first so --dev/--profiling never reach `cargo build` as Cargo flags.
    cmd.arg(format!("--features={}", web_cargo_features(&cartridge_ctx)));
    configure_web_rasterization(&mut cmd);
    configure_pax_build_env(&mut cmd, "web", ctx.should_run_designtime);
    #[cfg(unix)]
    unsafe {
        cmd.pre_exec(crate::pre_exec_hook);
    }

    // Execute wasm-pack build
    let output = timings.record("cargo/wasm-pack", || {
        let child = cmd.spawn().expect(
            r#"failed to run wasm-pack, is it:
- installed?
- present in PATH?"#,
        );
        wait_with_output(&process_child_ids, child)
    });
    if !output.status.success() {
        return Err(eyre!("failed to compile project with wasm-pack"));
    }
    loading::strip_link_metadata(&interface_path.join("pax-cartridge_bg.wasm"))?;
    expose_selected_web_entrypoint(&interface_path, &layout.web_entrypoint)?;

    if is_release {
        let name = "pax-cartridge_bg.wasm";
        if let Some(size) = timings.record("wasm-opt", || {
            optimize_web_wasm(&interface_path.join(name), &process_child_ids, is_profiling)
        })? {
            timings.web_wasm.insert(name.into(), size);
        }
    }

    Ok((interface_path, build_mode_name))
}

fn copy_web_assets(
    interface_path: &Path,
    assets_dirs: Vec<String>,
    timings: &mut BuildTimings,
) -> eyre::Result<()> {
    timings.record("copy assets", || {
        // Copy assets
        let asset_dest = interface_path.join(ASSETS_DIR_NAME);

        // Create target assets directory
        if let Err(e) = fs::create_dir_all(&asset_dest) {
            return Err(eyre!("Error creating directory {:?}: {}", asset_dest, e));
        }

        // Static discovery includes assets of the selected UI and its component packages.
        for asset_src in assets_dirs {
            let asset_src = PathBuf::from(asset_src);
            // Check if the asset_src directory exists before attempting the copy
            if asset_src.exists() {
                // Perform recursive copy from userland `assets/` to built `assets/`
                if let Err(e) = copy_dir_recursively(&asset_src, &asset_dest, &vec![]) {
                    return Err(eyre!("Error copying assets: {}", e));
                }
            }
        }
        Ok(())
    })
}

fn materialize_web_build_dir(
    pax_dir: &Path,
    interface_path: &Path,
    build_mode_name: &str,
    target_str_lower: &str,
    timings: &mut BuildTimings,
) -> Result<PathBuf, eyre::Report> {
    let build_src = interface_path.to_path_buf();
    let build_dest = pax_dir
        .join(BUILD_DIR_NAME)
        .join(build_mode_name)
        .join(target_str_lower);

    timings.record("copy build output", || -> eyre::Result<()> {
        if build_dest.exists() {
            fs::remove_dir_all(&build_dest)?;
        }
        copy_dir_recursively(&build_src, &build_dest, &DIR_IGNORE_LIST_WEB).map_err(|e| {
            eyre!(
                "Could not package Web build at {}: {e}",
                build_dest.display()
            )
        })
    })?;

    if let Some(label) = web_bundle_report_label(build_mode_name) {
        let measured = std::mem::take(&mut timings.web_wasm);
        timings.record("bundle stats", || {
            print_web_bundle_stats(
                pax_dir,
                &build_dest,
                label,
                build_mode_name == "profiling",
                &measured,
            )
        });
    }
    Ok(build_dest)
}

fn copy_web_reload_artifacts(interface_path: &Path, staged_dir: &Path) -> Result<(), eyre::Report> {
    const REQUIRED_FILES: [&str; 2] = ["pax-cartridge.js", "pax-cartridge_bg.wasm"];
    const OPTIONAL_FILES: [&str; 3] = [
        "pax-cartridge.d.ts",
        "pax-cartridge_bg.wasm.d.ts",
        "package.json",
    ];

    let parent = staged_dir
        .parent()
        .ok_or_else(|| eyre!("web reload staging path has no parent"))?;
    let staged_name = staged_dir
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| eyre!("web reload staging path has no file name"))?;
    let pending_dir = parent.join(format!(".{staged_name}.pending"));
    let _ = fs::remove_dir_all(&pending_dir);
    fs::create_dir_all(&pending_dir)?;

    let copy_result = (|| -> Result<(), eyre::Report> {
        for file_name in REQUIRED_FILES {
            let src = interface_path.join(file_name);
            let metadata = fs::metadata(&src)
                .map_err(|err| eyre!("missing required web reload artifact {file_name}: {err}"))?;
            if !metadata.is_file() || metadata.len() == 0 {
                return Err(eyre!(
                    "required web reload artifact {file_name} is empty or not a file"
                ));
            }
            fs::copy(&src, pending_dir.join(file_name))?;
        }
        for file_name in OPTIONAL_FILES {
            let src = interface_path.join(file_name);
            if src.is_file() {
                fs::copy(&src, pending_dir.join(file_name))?;
            }
        }
        let snippets_src = interface_path.join("snippets");
        if !snippets_src.is_dir() {
            return Err(eyre!(
                "missing required web reload artifact directory snippets"
            ));
        }
        copy_dir_recursively(&snippets_src, &pending_dir.join("snippets"), &[])
            .map_err(|err| eyre!("failed to copy web reload snippets: {err}"))?;
        Ok(())
    })();

    if let Err(err) = copy_result {
        let _ = fs::remove_dir_all(&pending_dir);
        return Err(err);
    }
    if staged_dir.exists() {
        let _ = fs::remove_dir_all(&pending_dir);
        return Err(eyre!(
            "web reload staging destination already exists: {}",
            staged_dir.display()
        ));
    }
    fs::rename(&pending_dir, staged_dir)?;
    Ok(())
}

pub fn rebuild_staged_web_cartridge(
    project_root: &PathBuf,
    serve_dir: &Path,
) -> Result<WebLogicReloadBuild, eyre::Report> {
    let process_child_ids = Arc::new(Mutex::new(vec![]));
    let ctx = RunContext {
        template_inputs: None,
        host_app: None,
        host_session: None,
        port: None,
        target: RunTarget::Web,
        project_path: project_root.clone(),
        verbose: false,
        should_also_run: false,
        is_libdev_mode: false,
        process_child_ids: process_child_ids.clone(),
        should_run_designtime: true,
        hot_reload: None,
        optimized_dev: false,
        is_release: false,
        profile_wasm_size: false,
        ios_device: None,
        ios_development_team: None,
        lifecycle_observer: None,
    };

    let prepared = prepare_cartridge_sources(&ctx)?;
    let mut timings = BuildTimings::start();
    let interface_path = prepared.pax_dir.join(INTERFACE_DIR_NAME).join("web");
    copy_web_assets(&interface_path, prepared.assets_dirs, &mut timings)?;

    let build_id = now_ms().to_string();
    let staged_dir = serve_dir.join("__reloads__").join(&build_id);
    // Each reload gets a unique served path so browser module caches cannot
    // alias an older cartridge image. PAX-889 tracks bounded cleanup of prior
    // staged bundles for long-running designtime sessions.
    copy_web_reload_artifacts(&interface_path, &staged_dir)?;

    Ok(WebLogicReloadBuild {
        manifest: prepared.userland_manifest,
        build_id: build_id.clone(),
        extensionless_url: format!("/__reloads__/{build_id}/pax-cartridge"),
    })
}

pub fn build_web_project_with_cartridge(
    ctx: &RunContext,
    pax_dir: &PathBuf,
    process_child_ids: Arc<Mutex<Vec<u64>>>,
    assets_dirs: Vec<String>,
    manifest: PaxManifest, //used by designtime
    project_root: &Path,
    timings: &mut BuildTimings,
) -> Result<PathBuf, eyre::Report> {
    compile_web_cartridge(ctx, pax_dir, process_child_ids, timings)?;
    finish_web_project_with_cartridge(ctx, pax_dir, assets_dirs, manifest, project_root, timings)
}

pub(crate) fn finish_web_project_with_cartridge(
    ctx: &RunContext,
    pax_dir: &PathBuf,
    assets_dirs: Vec<String>,
    manifest: PaxManifest,
    project_root: &Path,
    timings: &mut BuildTimings,
) -> Result<PathBuf, eyre::Report> {
    let lifecycle_notifier = RunLifecycleNotifier::new(ctx);
    let target: &RunTarget = &ctx.target;
    let target_str: &str = target.into();
    let target_str_lower = &target_str.to_lowercase();

    let interface_path = pax_dir.join(INTERFACE_DIR_NAME).join("web");
    let build_mode_name = web_build_mode(ctx);
    copy_web_assets(&interface_path, assets_dirs, timings)?;
    let public_dir = project_public_dir(project_root);
    timings.record("public files", || {
        if ctx.should_also_run {
            validate_public_dir(&public_dir, &interface_path)
        } else {
            materialize_public_dir(&public_dir, &interface_path)
        }
    })?;
    let build_dest = materialize_web_build_dir(
        pax_dir,
        &interface_path,
        build_mode_name,
        target_str_lower,
        timings,
    )?;

    timings.print_summary();

    // Start local server if this is a `run` rather than a `build`
    if ctx.should_also_run {
        if ctx.should_run_designtime {
            println!("{} 🐇 Running Pax Web with designtime...", *PAX_BADGE);
            dotenv().ok();
            let dev_session = prepare_web_dev_session(project_root, pax_dir)?;
            write_project_active_session(pax_dir, &dev_session)?;
            let server_result = crate::design_server::start_server_with_ready_callback(
                build_dest.to_str().unwrap(),
                project_root.to_str().unwrap(),
                manifest,
                ctx.port,
                None,
                true,
                Some(dev_session.clone()),
                Some(crate::design_server::LogicReloadConfig::Web(
                    crate::design_server::WebLogicReloadConfig {
                        serve_dir: build_dest.clone(),
                    },
                )),
                ctx.hot_reload.unwrap_or_default(),
                None,
                Some(project_designtime_manifest_file(pax_dir)),
                lifecycle_notifier.clone().into_callback(),
            );
            let cleanup_result = cleanup_web_dev_session(pax_dir, &dev_session);
            server_result?;
            cleanup_result?;
        } else {
            println!("{} 🐇 Running Pax Web...", *PAX_BADGE);
            crate::design_server::static_server::start_server_with_ready_callback(
                build_dest.clone(),
                existing_project_public_dir(project_root),
                ctx.port,
                lifecycle_notifier.into_callback(),
            )?;
        }
    } else {
        println!(
            "{} 🗂️ Built {} Web files at {}",
            *PAX_BADGE,
            build_mode_name,
            build_dest.to_str().unwrap()
        );
    }
    Ok(build_dest)
}

pub(crate) fn prepare_web_dev_session(
    project_root: &Path,
    pax_dir: &PathBuf,
) -> Result<DevSession, eyre::Report> {
    let started_at_ms = now_ms();
    let session_id = format!("web-{started_at_ms}-{}", std::process::id());
    let session_dir = project_dev_dir(pax_dir).join("sessions").join(&session_id);
    fs::create_dir_all(session_dir.join("requests"))?;
    fs::create_dir_all(session_dir.join("responses"))?;
    fs::create_dir_all(session_dir.join("captures"))?;

    Ok(DevSession {
        session_id,
        platform: "web".to_string(),
        designtime: true,
        project_root: Some(
            fs::canonicalize(project_root).unwrap_or_else(|_| project_root.to_path_buf()),
        ),
        session_dir: Some(session_dir),
        app_pid: None,
        design_server_addr: None,
        control_kind: "filesystem".to_string(),
        location: None,
        started_at_ms,
        last_seen_ms: started_at_ms,
    })
}

fn cleanup_web_dev_session(
    pax_dir: &PathBuf,
    dev_session: &DevSession,
) -> Result<(), eyre::Report> {
    remove_project_active_session(pax_dir, &dev_session.session_id)?;
    dev_session::remove_registered_session(&dev_session.session_id)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::copy_web_reload_artifacts;
    use std::fs;

    #[test]
    fn preview_snapshot_is_bound_only_to_its_selected_compatible_entry() {
        let marker = "export function app_preview_manifest_v1() {}\n";
        let glue = format!("{marker}{}", super::web_entry_alias("app"));
        let snapshot = r#"{"text":"a\"b"}"#;
        let bound = super::bind_preview_manifest(&glue, "app", "App", snapshot).unwrap();
        assert!(bound.contains(&serde_json::to_string(snapshot).unwrap()));
        assert!(bound.contains("return app(preview)"));
        let loader = "\nexport { app_loader as init_loading_screen };\n";
        let split =
            super::bind_preview_manifest(&format!("{glue}{loader}"), "app", "App", snapshot)
                .unwrap();
        let rebound = super::bind_preview_manifest(&split, "app", "App", "{}").unwrap();
        assert_eq!(rebound.matches("export function init_web(host)").count(), 1);
        assert!(rebound.ends_with(loader));
        let other_entry = format!("export function other_preview_manifest_v1() {{}}\n{rebound}");
        assert!(super::bind_preview_manifest(&other_entry, "other", "Other", "{}").is_err());
        assert!(!rebound.contains(&serde_json::to_string(snapshot).unwrap()));
        assert!(split.ends_with(loader));
        assert!(split.contains("return app(preview)"));
        assert!(super::bind_preview_manifest(&glue, "other", "Other", snapshot).is_err());
        assert!(super::bind_preview_manifest(marker, "app", "App", snapshot).is_err());
        assert!(super::bind_preview_manifest(
            &super::web_entry_alias("app"),
            "app",
            "App",
            snapshot
        )
        .is_err());
    }

    #[test]
    fn release_rebuild_discards_previous_compression_and_split_files() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("interface/web");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("pax-cartridge_bg.wasm"), "first").unwrap();
        fs::write(source.join("split_application.wasm"), "app").unwrap();
        fs::write(source.join("__wasm_split.js"), "adapter").unwrap();
        let build = || {
            super::materialize_web_build_dir(
                dir.path(),
                &source,
                "release",
                "web",
                &mut super::BuildTimings::start(),
            )
            .unwrap()
        };
        let dest = build();
        for name in ["pax-cartridge_bg.wasm", "split_application.wasm"] {
            for ext in ["gz", "br"] {
                fs::write(dest.join(format!("{name}.{ext}")), "previous").unwrap();
            }
        }
        assert_eq!(fs::read_dir(build()).unwrap().count(), 3);
        fs::remove_file(source.join("split_application.wasm")).unwrap();
        fs::remove_file(source.join("__wasm_split.js")).unwrap();
        fs::write(source.join("pax-cartridge_bg.wasm"), "second").unwrap();
        assert_eq!(fs::read_dir(build()).unwrap().count(), 1);
        assert_eq!(
            fs::read_to_string(dest.join("pax-cartridge_bg.wasm")).unwrap(),
            "second"
        );
    }

    #[test]
    fn route_stats_use_the_emitted_graph_even_without_optimizer_measurements() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let graph = serde_json::json!({
            "__chunk_2": ["chunk_2.wasm", 8, []],
            "pax_0": ["split_pax_0.wasm", 8, ["__chunk_2"]],
            "pax_1": ["split_pax_1.wasm", 8, ["__chunk_2"]],
        });
        fs::write(root.join(crate::web_modules::GRAPH), graph.to_string()).unwrap();
        for file in ["chunk_2.wasm", "split_pax_0.wasm", "split_pax_1.wasm"] {
            fs::write(root.join(file), [0; 8]).unwrap();
        }
        let (files, modules) = super::bundle_files(root).unwrap();
        assert_eq!(files.iter().filter(|f| f.ends_with(".wasm")).count(), 4);
        assert_eq!(
            super::entry_wasm(&modules, "pax_1").unwrap(),
            ["pax-cartridge_bg.wasm", "split_pax_1.wasm", "chunk_2.wasm"]
        );
    }

    #[test]
    fn web_bundle_stats_only_report_for_shipping_and_profiling() {
        use super::web_bundle_report_label;
        assert_eq!(web_bundle_report_label("debug"), None);
        assert_eq!(web_bundle_report_label("optimized-dev"), None);
        assert_eq!(web_bundle_report_label("release"), Some("RELEASE MODE"));
        assert_eq!(web_bundle_report_label("profiling"), Some("PROFILING MODE"));

        let dir = tempfile::tempdir().unwrap();
        let bytes = &[0; 1024];
        fs::write(dir.path().join("bundle"), bytes).unwrap();
        let read = |sample, profile| {
            super::collect_bundle_stat(dir.path(), "bundle", sample, profile)
                .unwrap()
                .unwrap()
        };
        let raw = read(None, false);
        assert_eq!(raw.raw_size, bytes.len() as u64);
        assert_eq!(raw.gzip_size, None);
        let sample = super::WasmSize {
            raw_size: raw.raw_size,
            gzip_size: 111,
        };
        for profile in [true, false] {
            assert_eq!(read(Some(sample), profile).gzip_size, Some(111));
        }
        let mismatch = super::WasmSize {
            raw_size: 1,
            ..sample
        };
        assert_eq!(read(Some(mismatch), false).gzip_size, None);
        assert_eq!(
            read(None, true).gzip_size,
            Some(super::gzip_size(bytes).unwrap())
        );
        assert_eq!(super::format_bytes(1024), "1.0 KiB");
    }

    #[cfg(unix)]
    #[test]
    fn explicit_web_tool_filename_runs_the_selected_file() {
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;

        let mut executable = tempfile::Builder::new()
            .prefix(".pax-tool-")
            .tempfile_in(std::env::current_dir().unwrap())
            .unwrap();
        executable
            .write_all(b"#!/bin/sh\nprintf selected-local-tool")
            .unwrap();
        fs::set_permissions(executable.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let executable = executable.into_temp_path();
        let selected =
            super::explicit_tool("PAX_WASM_BINDGEN", executable.file_name().unwrap().into())
                .unwrap();
        let empty_path = tempfile::tempdir().unwrap();
        let output = std::process::Command::new(selected)
            .env("PATH", empty_path.path())
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"selected-local-tool");
    }

    #[test]
    fn web_tool_selection_rejects_invalid_overrides_and_ambiguous_caches() {
        use super::{cached_wasm_pack_tool, explicit_tool};
        use std::path::Path;
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let error = explicit_tool("PAX_WASM_OPT", root.join("missing tool"))
            .unwrap_err()
            .to_string();
        assert!(error.contains("PAX_WASM_OPT") && error.contains("not a file"));
        assert!(explicit_tool("PAX_WASM_BINDGEN", root.to_path_buf()).is_err());
        for (prefix, relative) in [
            ("wasm-bindgen-", "wasm-bindgen.exe"),
            ("wasm-opt-", "bin/wasm-opt.exe"),
        ] {
            let cache = root.join(prefix);
            fs::create_dir_all(&cache).unwrap();
            let roots = [cache.clone()];
            assert_eq!(
                cached_wasm_pack_tool(&roots, prefix, Path::new(relative), "SELECT_TOOL").unwrap(),
                None
            );
            let first = cache.join(format!("{prefix}0.2.99")).join(relative);
            fs::create_dir_all(first.parent().unwrap()).unwrap();
            fs::write(&first, []).unwrap();
            assert_eq!(
                explicit_tool("SELECT_TOOL", first.clone()).unwrap(),
                first.canonicalize().unwrap()
            );
            assert_eq!(
                cached_wasm_pack_tool(&roots, prefix, Path::new(relative), "SELECT_TOOL").unwrap(),
                Some(first)
            );
            let second = cache.join(format!("{prefix}0.2.100")).join(relative);
            fs::create_dir_all(second.parent().unwrap()).unwrap();
            fs::write(&second, []).unwrap();
            let error = cached_wasm_pack_tool(&roots, prefix, Path::new(relative), "SELECT_TOOL")
                .unwrap_err()
                .to_string();
            assert!(
                error.contains("SELECT_TOOL")
                    && error.contains("0.2.99")
                    && error.contains("0.2.100")
            );
        }
    }

    #[test]
    fn selects_one_web_entrypoint_without_removing_dependency_exports() {
        let interface = tempfile::tempdir().unwrap();
        for extension in ["js", "d.ts"] {
            fs::write(
                interface.path().join(format!("pax-cartridge.{extension}")),
                "export function dependency() {}\nexport function selected() {}\n",
            )
            .unwrap();
        }
        for _ in 0..2 {
            super::expose_selected_web_entrypoint(interface.path(), "selected").unwrap();
        }
        for extension in ["js", "d.ts"] {
            let contents =
                fs::read_to_string(interface.path().join(format!("pax-cartridge.{extension}")))
                    .unwrap();
            assert!(contents.contains("export function dependency()"));
            assert_eq!(contents.matches("as init_web").count(), 1);
            assert!(contents.ends_with("export { selected as init_web };\n"));
        }
    }

    #[test]
    fn refuses_web_bindings_from_another_worktree_before_publishing_an_alias() {
        let interface = tempfile::tempdir().unwrap();
        let script = interface.path().join("pax-cartridge.js");
        let declarations = interface.path().join("pax-cartridge.d.ts");
        let correct = "export function selected() {}\n";
        let other = "export function selected_other() {}\n";
        for (js, types) in [(other, correct), (correct, other)] {
            fs::write(&script, js).unwrap();
            fs::write(&declarations, types).unwrap();
            assert!(super::expose_selected_web_entrypoint(interface.path(), "selected").is_err());
            assert_eq!(fs::read_to_string(&script).unwrap(), js);
            assert_eq!(fs::read_to_string(&declarations).unwrap(), types);
        }
    }
    use tempfile::tempdir;

    #[test]
    fn web_reload_artifacts_publish_only_after_required_files_exist() {
        let dir = tempdir().unwrap();
        let interface_dir = dir.path().join("interface");
        let staged_dir = dir.path().join("served/__reloads__/build-1");
        fs::create_dir_all(&interface_dir).unwrap();
        fs::write(interface_dir.join("pax-cartridge.js"), b"javascript").unwrap();
        fs::write(interface_dir.join("pax-cartridge_bg.wasm"), b"wasm").unwrap();
        fs::create_dir_all(interface_dir.join("snippets/chassis")).unwrap();
        fs::write(
            interface_dir.join("snippets/chassis/inline0.js"),
            b"snippet",
        )
        .unwrap();

        copy_web_reload_artifacts(&interface_dir, &staged_dir).unwrap();

        assert_eq!(
            fs::read(staged_dir.join("pax-cartridge.js")).unwrap(),
            b"javascript"
        );
        assert_eq!(
            fs::read(staged_dir.join("pax-cartridge_bg.wasm")).unwrap(),
            b"wasm"
        );
        assert_eq!(
            fs::read(staged_dir.join("snippets/chassis/inline0.js")).unwrap(),
            b"snippet"
        );
        assert!(!staged_dir
            .parent()
            .unwrap()
            .join(".build-1.pending")
            .exists());
    }

    #[test]
    fn missing_required_web_reload_artifact_is_never_published() {
        let dir = tempdir().unwrap();
        let interface_dir = dir.path().join("interface");
        let staged_dir = dir.path().join("served/__reloads__/build-1");
        fs::create_dir_all(&interface_dir).unwrap();
        fs::write(interface_dir.join("pax-cartridge.js"), b"javascript").unwrap();

        let err = copy_web_reload_artifacts(&interface_dir, &staged_dir).unwrap_err();

        assert!(err
            .to_string()
            .contains("missing required web reload artifact pax-cartridge_bg.wasm"));
        assert!(!staged_dir.exists());
        assert!(!staged_dir
            .parent()
            .unwrap()
            .join(".build-1.pending")
            .exists());
    }

    #[test]
    fn missing_web_reload_snippets_are_never_published() {
        let dir = tempdir().unwrap();
        let interface_dir = dir.path().join("interface");
        let staged_dir = dir.path().join("served/__reloads__/build-1");
        fs::create_dir_all(&interface_dir).unwrap();
        fs::write(interface_dir.join("pax-cartridge.js"), b"javascript").unwrap();
        fs::write(interface_dir.join("pax-cartridge_bg.wasm"), b"wasm").unwrap();

        let err = copy_web_reload_artifacts(&interface_dir, &staged_dir).unwrap_err();

        assert!(err
            .to_string()
            .contains("missing required web reload artifact directory snippets"));
        assert!(!staged_dir.exists());
        assert!(!staged_dir
            .parent()
            .unwrap()
            .join(".build-1.pending")
            .exists());
    }
}
