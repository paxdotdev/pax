//! One Cargo-selected graph. Split before wasm-bindgen rewrites imports.
#[path = "shared_wasm.rs"]
mod shared_wasm;
use super::*;
use crate::web_modules::{self, Modules};
use pax_codegen::project_layout::ProjectLayout;
use pax_codegen::web_delivery::WebDelivery;
use std::time::SystemTime;

const MANIFEST: &str = "manifest-wasm32-unknown-unknown.json";
const DELIVERY: &str = "manifest-wasm32-unknown-unknown.web.json";
const SCREEN: &str = "manifest-loader-web.json";

fn executable_in(directory: &Path, name: &str, suffix: &str) -> Option<PathBuf> {
    let path = directory.join(format!("{name}{suffix}"));
    path.is_file().then_some(path)
}

fn tool(variable: &str, name: &str) -> eyre::Result<PathBuf> {
    if let Some(path) = std::env::var_os(variable) {
        return explicit_tool(variable, path.into());
    }
    if let Some(path) = std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .find_map(|path| executable_in(&path, name, std::env::consts::EXE_SUFFIX))
    }) {
        return Ok(path);
    }
    if name == "wasm-bindgen" {
        if let Some(path) = cached_wasm_pack_tool(
            &wasm_pack_cache_roots(),
            "wasm-bindgen-",
            Path::new(&format!("{name}{}", std::env::consts::EXE_SUFFIX)),
            variable,
        )? {
            return Ok(path);
        }
    }
    Err(eyre!("Split Web builds require {name}. Install the qualified tool or set {variable} to its executable. See the Web splitter tools guide."))
}

fn run(cmd: &mut Command, children: &Arc<Mutex<Vec<u64>>>) -> eyre::Result<()> {
    cmd.stdout(std::process::Stdio::inherit())
        .stderr(std::process::Stdio::inherit());
    #[cfg(unix)]
    unsafe {
        cmd.pre_exec(crate::pre_exec_hook);
    }
    let child = cmd
        .spawn()
        .map_err(|e| eyre!("failed to start {cmd:?}: {e}"))?;
    if !wait_with_output(children, child).status.success() {
        return Err(eyre!("loading cartridge build step failed: {cmd:?}"));
    }
    Ok(())
}

pub(crate) fn split_tool_paths() -> eyre::Result<[PathBuf; 2]> {
    Ok([
        tool("PAX_WASM_SPLIT", "wasm-split-cli")?,
        tool("PAX_WASM_BINDGEN", "wasm-bindgen")?,
    ])
}

pub(crate) fn delivery(pax_dir: &Path) -> eyre::Result<WebDelivery> {
    let path = pax_dir.join(DELIVERY);
    let bytes = fs::read(&path).map_err(|e| {
        eyre!(
            "Cannot read compiler-selected Web delivery {}: {e}",
            path.display()
        )
    })?;
    Ok(serde_json::from_slice(&bytes)?)
}

pub(super) fn configure(cmd: &mut Command, ctx: &RunContext) {
    // Preserve linkage until Cargo's configured template analysis chooses
    // packaging. The splitter needs relocations and names, not full DWARF.
    if ctx.profile_wasm_size || ctx.is_release {
        apply_release_size_profile(cmd, ctx.profile_wasm_size);
    }
    cmd.env("CARGO_PROFILE_RELEASE_STRIP", "none")
        .env("CARGO_PROFILE_DEV_STRIP", "none")
        .env(
            "PAX_WEB_RELEASE",
            if ctx.profile_wasm_size || ctx.is_release {
                "1"
            } else {
                "0"
            },
        );
    // These overrides take precedence over Cargo's merged build.rustflags.
    // Append to the active channel, preserving embedded spaces and cfg values.
    for (key, separator) in [
        ("CARGO_ENCODED_RUSTFLAGS", "\x1f"),
        ("RUSTFLAGS", " "),
        ("CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS", " "),
    ] {
        if let Some(flags) = std::env::var_os(key) {
            cmd.env(key, with_relocations(flags, separator));
            break;
        }
    }
}

fn with_relocations(mut flags: std::ffi::OsString, separator: &str) -> std::ffi::OsString {
    if !flags.is_empty() {
        flags.push(separator);
    }
    flags.push("-C");
    flags.push(separator);
    flags.push("link-arg=--emit-relocs");
    flags
}

fn has_relocations(wasm: &[u8]) -> eyre::Result<bool> {
    for payload in wasmparser::Parser::new(0).parse_all(wasm) {
        if let wasmparser::Payload::CustomSection(section) = payload? {
            if section.name() == "reloc.CODE" {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn cartridge_command(
    command: &str,
    ctx: &RunContext,
    pax_dir: &Path,
    layout: &ProjectLayout,
) -> Command {
    let mut cmd = Command::new("cargo");
    cmd.current_dir(&layout.cartridge_dir)
        .args([command, "--lib", "--target", "wasm32-unknown-unknown"])
        .env("PAX_DIR", pax_dir)
        .env("PAX_MANIFEST_OUTPUT", pax_dir.join(MANIFEST));
    crate::configure_dev_optimization(&mut cmd, ctx.optimized_dev, ctx.template_inputs.as_deref());
    layout.configure_cartridge(&mut cmd);
    if ctx.is_release || ctx.profile_wasm_size {
        cmd.arg("--release");
    }
    configure(&mut cmd, ctx);
    cmd.arg(format!("--features={}", web_cargo_features(ctx)));
    configure_web_rasterization(&mut cmd);
    configure_pax_build_env(&mut cmd, "web", ctx.should_run_designtime);
    cmd
}

// The macro includes its generated manifests so Cargo can regenerate a
// missing file. Cargo dates its dependency record at the start of the job.
// Date newly generated outputs at that same input snapshot, or wasm-pack's
// Cargo invocation recompiles the whole application a second time. Never
// change source files or advance an existing output's modification time.
fn date_generated_manifests(dir: &Path, application: bool, start: SystemTime) -> eyre::Result<()> {
    for name in [MANIFEST, DELIVERY]
        .into_iter()
        .chain(application.then_some(SCREEN))
    {
        let path = dir.join(name);
        let metadata = path.symlink_metadata()?;
        if metadata.is_file() && metadata.modified()? > start {
            // A filesystem without timestamp support can still build. In
            // that case Cargo will conservatively repeat the compilation.
            if let Err(error) = fs::File::options()
                .write(true)
                .open(&path)
                .and_then(|file| file.set_modified(start))
            {
                log::debug!(
                    "Could not date {} at the start of the build: {error}",
                    path.display()
                );
            }
        }
    }
    Ok(())
}

pub(super) fn compile(
    ctx: &RunContext,
    pax_dir: &Path,
    layout: &ProjectLayout,
    output: &Path,
    children: &Arc<Mutex<Vec<u64>>>,
    timings: &mut BuildTimings,
) -> eyre::Result<bool> {
    let mut cmd = cartridge_command("build", ctx, pax_dir, layout);
    let started = SystemTime::now();
    timings.record("cargo/web", || run(&mut cmd, children))?;
    let plan = delivery(pax_dir)?;
    date_generated_manifests(pax_dir, plan.application, started)?;
    // A cached interface can span a change in module count. Only remove
    // outputs in the compiler-owned namespace, never user assets.
    if output.is_dir() {
        let generated =
            regex::Regex::new(r"^(?:chunk_[0-9]+|split_pax_[0-9]+|split_application)\.wasm$")?;
        for file in fs::read_dir(output)? {
            let file = file?;
            let name = file.file_name();
            let name = name.to_string_lossy();
            if generated.is_match(&name)
                || matches!(
                    &*name,
                    "pax-modules.json" | "__wasm_split.js" | "pax-split-loader.js"
                )
            {
                fs::remove_file(file.path())?;
            }
        }
    }
    if !plan.is_split() {
        return Ok(false);
    }
    let [splitter, bindgen] = split_tool_paths()?;
    let version = Command::new(&bindgen)
        .arg("--version")
        .output()
        .map_err(|err| {
            eyre!(
                "Failed to run selected wasm-bindgen at {}: {err}; check PAX_WASM_BINDGEN or PATH",
                bindgen.display()
            )
        })?;
    if !version.status.success() {
        return Err(eyre!(
            "Selected wasm-bindgen at {} failed --version: {}",
            bindgen.display(),
            String::from_utf8_lossy(&version.stderr)
        ));
    }
    println!("{} 🛠️  Using {} ({}) with splitter {}. wasm-bindgen-cli must match the application's resolved wasm-bindgen dependency", *PAX_BADGE, bindgen.display(), String::from_utf8_lossy(&version.stdout).trim(), splitter.display());
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .map(|path| {
            if path.is_absolute() {
                path
            } else {
                layout.cartridge_dir.join(path)
            }
        })
        .unwrap_or_else(|| layout.target_dir.clone());
    let input = target
        .join("wasm32-unknown-unknown")
        .join(if ctx.is_release || ctx.profile_wasm_size {
            "release"
        } else {
            "debug"
        })
        .join(format!("{}.wasm", layout.library_name.replace('-', "_")));
    // A target-specific .cargo/config can replace build.rustflags entirely.
    // Re-link only that application's library with the extra argument. This
    // preserves the toolchain's target options without reconfiguring every
    // dependency or paying for a second compile on the ordinary path.
    if !has_relocations(&fs::read(&input)?)? {
        let mut relink = cartridge_command("rustc", ctx, pax_dir, layout);
        relink.args(["--", "-C", "link-arg=--emit-relocs"]);
        timings.record("cargo/web-relink", || run(&mut relink, children))?;
    }
    fs::create_dir_all(output)?;
    timings.record("wasm-split", || {
        run(
            Command::new(splitter)
                .arg(&input)
                .arg(output)
                .args(["--out-name", "pax-cartridge"]),
            children,
        )
    })?;
    timings.record("wasm-bindgen", || {
        run(
            Command::new(bindgen)
                .arg(output.join("pax-cartridge.wasm"))
                .arg("--out-dir")
                .arg(output)
                .args([
                    "--out-name",
                    "pax-cartridge",
                    "--target",
                    "web",
                    "--keep-debug",
                    "--no-demangle",
                    "--keep-lld-exports",
                ]),
            children,
        )
    })?;
    let original = fs::read_to_string(output.join("__wasm_split.js"))?;
    let mut modules = module_graph(output, &original, &plan)?;
    strip_link_metadata(&output.join(web_modules::BOOTSTRAP))?;
    for (file, size, _) in modules.values_mut() {
        *size = strip_link_metadata(&output.join(file))?;
    }
    if ctx.is_release {
        // Batch tiny providers before launching an optimizer per file. A
        // second pass can absorb providers that shrink below the threshold.
        let mut grouped = None;
        if !ctx.profile_wasm_size {
            grouped = shared_wasm::group_small_providers(
                output,
                &mut modules,
                &mut timings.web_wasm,
                None,
            )?;
        }
        for name in
            std::iter::once(web_modules::BOOTSTRAP).chain(modules.values().map(|v| v.0.as_str()))
        {
            let path = output.join(name);
            if let Some(size) = timings.record("wasm-opt", || {
                optimize_web_wasm(&path, children, ctx.profile_wasm_size)
            })? {
                timings.web_wasm.insert(name.to_string(), size);
            }
        }
        for (file, size, _) in modules.values_mut() {
            *size = fs::metadata(output.join(file))?.len();
        }
        if !ctx.profile_wasm_size {
            shared_wasm::group_small_providers(
                output,
                &mut modules,
                &mut timings.web_wasm,
                grouped.as_deref(),
            )?;
        }
    }
    web_modules::validate(&modules)?;
    install_graph(output, &original, &modules, &plan)?;
    if plan.application {
        for extension in ["js", "d.ts"] {
            let path = output.join(format!("pax-cartridge.{extension}"));
            let mut glue = fs::read_to_string(&path)?;
            glue.push_str(&format!(
                "\nexport {{ {}_has_loader as paxHasLoadingScreen }};\n",
                layout.web_entrypoint
            ));
            fs::write(path, glue)?;
        }
    }
    expose_selected_web_entrypoint(output, &layout.web_entrypoint)?;
    if plan.application {
        for extension in ["js", "d.ts"] {
            let path = output.join(format!("pax-cartridge.{extension}"));
            let mut contents = fs::read_to_string(&path)?;
            contents.push_str(&format!(
                "\nexport {{ {}_loader as init_loading_screen }};\n",
                layout.web_entrypoint
            ));
            fs::write(path, contents)?;
        }
    }
    // Only the linked modules belong in the published output.
    fs::remove_file(output.join("pax-cartridge.wasm"))?;
    Ok(true)
}

// wasm_split_cli_support 0.2.4 exposes dependency data in generated loader
// declarations. Consume only those declarations, validate the complete output
// set, and reject unexpected formats before emitting the runtime adapter.
fn module_graph(output: &Path, source: &str, plan: &WebDelivery) -> eyre::Result<Modules> {
    let pattern = regex::Regex::new(
        r#"(?m)^(?:export )?const (__chunk_[0-9]+|__wasm_split_load_(?:application|pax_[0-9]+)) = (?:wrapAsyncCb\()?makeLoad\(\(\) => \{\s+const src = fetch\(new URL\("\./([a-z0-9_]+\.wasm)", import.meta.url\)\);(?:[^\n]*\n){3}\}\s*, \[([^\]]*)\]\)\)?;"#,
    )?;
    let mut modules = Modules::new();
    for captures in pattern.captures_iter(source) {
        let key = &captures[1];
        let name = key.strip_prefix("__wasm_split_load_").unwrap_or(key);
        let file = &captures[2];
        let dependencies = captures[3]
            .split(", ")
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        if modules
            .insert(name.to_owned(), (file.to_owned(), 0, dependencies))
            .is_some()
        {
            return Err(eyre!("Duplicate Wasm module {name}"));
        }
    }
    let mut expected: std::collections::BTreeSet<_> =
        (0..plan.sites).map(|i| format!("pax_{i}")).collect();
    if plan.application {
        expected.insert("application".into());
    }
    web_modules::validate(&modules)?;
    for name in modules.keys() {
        if !name.starts_with("__chunk_") && !expected.remove(name) {
            return Err(eyre!("Unrecognized Wasm split point {name}"));
        }
    }
    let emitted = fs::read_dir(output)?
        .collect::<std::io::Result<Vec<_>>>()?
        .into_iter()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|f| {
            f.ends_with(".wasm") && f != "pax-cartridge.wasm" && f != "pax-cartridge_bg.wasm"
        })
        .collect::<std::collections::BTreeSet<_>>();
    if modules.len() != source.matches("makeLoad(() =>").count()
        || !expected.is_empty()
        || emitted != modules.values().map(|p| p.0.clone()).collect()
    {
        return Err(eyre!(
            "Wasm module graph does not match the cartridge. Use wasm_split_cli_support 0.2.4."
        ));
    }
    Ok(modules)
}

pub(super) fn route_hints(plan: &WebDelivery) -> Vec<(&str, String)> {
    plan.entries
        .iter()
        .filter_map(|(path, entry)| entry.site.map(|id| (path.as_str(), format!("pax_{id}"))))
        .collect()
}

fn install_graph(
    output: &Path,
    original: &str,
    modules: &Modules,
    plan: &WebDelivery,
) -> eyre::Result<()> {
    let prefix = original
        .split_once("function wrapAsyncCb(")
        .map(|(prefix, _)| prefix)
        .filter(|prefix| prefix.contains("function getSharedImports()"))
        .ok_or_else(|| eyre!("Unexpected splitter glue. Use wasm_split_cli_support 0.2.4"))?;
    let mut source = format!(
        r#"{prefix}
import {{createSplitGraph}} from './pax-split-loader.js';
const graph = createSplitGraph({}, getSharedImports);
export const paxRetain = graph.acquire, paxRelease = graph.release;
export const paxTotal = name => graph.status(name).total;
export const paxReceived = name => graph.status(name).received;
export const paxError = name => graph.status(name).error?.error;
export const paxRetryable = name => graph.status(name).error?.retryable !== false;
"#,
        serde_json::to_string(modules)?
    );
    for name in modules.keys().filter(|key| !key.starts_with("__chunk_")) {
        source.push_str(&format!(
            "export const __wasm_split_load_{name} = graph.callback('{name}');\n"
        ));
    }
    if modules.contains_key("application") {
        source.push_str(
            r#"
export const loader = graph.adapter('application');
export function acquire() {
    graph.acquire('application');
    let released = false;
    return () => { if (!released) { released = true; graph.release('application'); } };
}
"#,
        );
    }
    let hints = route_hints(plan);
    if !hints.is_empty() {
        source.push_str(&format!(
            r#"
const hints = new Map({});
export function paxPrimeRoute(path) {{ graph.prime(hints.get(path)); }}
export const paxFinishPrime = graph.finishPrime;
"#,
            serde_json::to_string(&hints)?
        ));
        let path = output.join("pax-cartridge.js");
        let mut glue = fs::read_to_string(&path)?;
        glue.push_str("\nexport { paxPrimeRoute, paxFinishPrime } from './__wasm_split.js';\n");
        fs::write(path, glue)?;
    }
    fs::write(
        output.join("pax-split-loader.js"),
        include_str!("../../files/interfaces/web/src/utils/split-loader.js"),
    )?;
    fs::write(output.join("__wasm_split.js"), source)?;
    fs::write(
        output.join(web_modules::GRAPH),
        serde_json::to_vec(modules)?,
    )?;
    Ok(())
}

pub(super) fn strip_link_metadata(path: &Path) -> eyre::Result<u64> {
    fn leb(bytes: &[u8], cursor: &mut usize) -> eyre::Result<usize> {
        let mut value = 0usize;
        for shift in (0..35).step_by(7) {
            let byte = *bytes
                .get(*cursor)
                .ok_or_else(|| eyre!("truncated Wasm section"))?;
            *cursor += 1;
            value |= usize::from(byte & 127) << shift;
            if byte < 128 {
                return Ok(value);
            }
        }
        Err(eyre!("invalid Wasm section length"))
    }
    let bytes = fs::read(path)?;
    if !bytes.starts_with(b"\0asm\x01\0\0\0") {
        return Err(eyre!("invalid Wasm module"));
    }
    let mut output = bytes[..8].to_vec();
    let mut cursor = 8;
    while cursor < bytes.len() {
        let start = cursor;
        let kind = bytes[cursor];
        cursor += 1;
        let size = leb(&bytes, &mut cursor)?;
        let end = cursor
            .checked_add(size)
            .filter(|end| *end <= bytes.len())
            .ok_or_else(|| eyre!("invalid Wasm section"))?;
        let drop = if kind == 0 {
            let len = leb(&bytes, &mut cursor)?;
            let name = bytes
                .get(cursor..cursor + len)
                .filter(|_| cursor + len <= end)
                .ok_or_else(|| eyre!("invalid custom section"))?;
            name == b"linking" || name.starts_with(b"reloc.") || name == b"__wasm_split_unstable"
        } else {
            false
        };
        if !drop {
            output.extend_from_slice(&bytes[start..end]);
        }
        cursor = end;
    }
    fs::write(path, &output)?;
    Ok(output.len() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_newly_generated_manifests_share_the_cargo_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        for file in [MANIFEST, DELIVERY, SCREEN, "app.pax"] {
            fs::write(dir.join(file), b"current").unwrap();
        }
        let modified = |name: &str| fs::metadata(dir.join(name)).unwrap().modified().unwrap();
        let source_time = modified("app.pax");
        let issued = source_time - std::time::Duration::from_secs(60);
        let prior = issued - std::time::Duration::from_secs(90);
        fs::File::options()
            .write(true)
            .open(dir.join(MANIFEST))
            .unwrap()
            .set_modified(prior)
            .unwrap();
        let original = modified(MANIFEST);
        let screen = modified(SCREEN);
        date_generated_manifests(dir, false, issued).unwrap();
        assert_eq!(modified(MANIFEST), original);
        assert_eq!(modified(SCREEN), screen);
        assert!(modified(DELIVERY) <= issued);
        date_generated_manifests(dir, true, issued).unwrap();
        assert_eq!(modified(SCREEN), modified(DELIVERY));
        assert_eq!(modified("app.pax"), source_time);
        fs::remove_file(dir.join(DELIVERY)).unwrap();
        assert!(date_generated_manifests(dir, false, issued).is_err());
    }

    #[test]
    fn tool_discovery_uses_the_platform_executable_suffix() {
        let directory = tempfile::tempdir().unwrap();
        for name in ["wasm-split-cli", "wasm-bindgen"] {
            let windows = directory.path().join(format!("{name}.exe"));
            fs::write(&windows, []).unwrap();
            assert_eq!(executable_in(directory.path(), name, ".exe"), Some(windows));
            assert_eq!(executable_in(directory.path(), name, ""), None);
            let unix = directory.path().join(name);
            fs::write(&unix, []).unwrap();
            assert_eq!(executable_in(directory.path(), name, ""), Some(unix));
        }
    }

    #[test]
    fn explicit_flags_keep_their_encoding_and_link_metadata_is_detected() {
        assert_eq!(
            with_relocations("".into(), "\x1f"),
            "-C\x1flink-arg=--emit-relocs"
        );
        let custom = "--cfg\x1fpax_name=\"two words\"";
        assert_eq!(
            with_relocations(custom.into(), "\x1f"),
            format!("{custom}\x1f-C\x1flink-arg=--emit-relocs").as_str()
        );
        assert_eq!(
            with_relocations("-Ctarget-feature=-simd128".into(), " "),
            "-Ctarget-feature=-simd128 -C link-arg=--emit-relocs"
        );
        let mut module = wasm_encoder::Module::new();
        assert!(!has_relocations(module.as_slice()).unwrap());
        module.section(&wasm_encoder::CustomSection {
            name: "reloc.CODE".into(),
            data: vec![0, 0].into(),
        });
        assert!(has_relocations(module.as_slice()).unwrap());
    }

    #[test]
    fn strips_relocations_without_changing_executable_or_other_custom_sections() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("module.wasm");
        let header = b"\0asm\x01\0\0\0";
        fn custom(name: &str) -> Vec<u8> {
            let mut bytes = vec![0, (name.len() + 1) as u8, name.len() as u8];
            bytes.extend_from_slice(name.as_bytes());
            bytes
        }
        let code = [1, 4, 1, 0x60, 0, 0];
        let mut input = header.to_vec();
        for name in ["linking", "reloc.CODE", "__wasm_split_unstable", "name"] {
            input.extend(custom(name));
        }
        input.extend(code);
        fs::write(&path, input).unwrap();
        strip_link_metadata(&path).unwrap();
        let mut expected = header.to_vec();
        expected.extend(custom("name"));
        expected.extend(code);
        assert_eq!(fs::read(&path).unwrap(), expected);
        fs::write(&path, [header.as_slice(), &[0, 3, 100]].concat()).unwrap();
        assert!(strip_link_metadata(&path).is_err());
    }
}
