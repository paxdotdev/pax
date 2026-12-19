use super::{
    dependencies::DependencyWatch, websocket::SendAgentMessage, AppState, DebugRevisionCoordinator,
};
use crate::dev_session::{self, ProjectServer, ProjectServerRegistration, TargetBuild};
use crate::{perform_build, RunContext, RunTarget};
use actix_web::web::Data;
use color_eyre::eyre::{eyre, Result};
use pax_designtime::messages::{AgentMessage, RevisionStamp};
use pax_manifest::PaxManifest;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Builds {
    context: RunContext,
    targets_file: Option<PathBuf>,
    directory: tempfile::TempDir,
    preview_key: String,
    first: String,
    // Serialize invalidation with the final revision/artifact swap, never with a build.
    source_generation: Mutex<u64>,
    check_dependencies: Arc<AtomicBool>,
    targets: Mutex<BTreeMap<String, TargetBuild>>,
    compiled_templates: Mutex<BTreeMap<String, BTreeSet<PathBuf>>>,
    // Keep the current and previous artifacts through a handover. Web requests
    // also hold their own artifact lease until the response has been opened.
    artifacts: Mutex<BTreeMap<String, Vec<Arc<Generation>>>>,
}

enum Generation {
    Session(tempfile::TempDir),
    Web(tempfile::TempDir, WebStartup),
    Desktop(crate::building::desktop::PreviewGeneration),
}

impl Generation {
    fn path(&self) -> &std::path::Path {
        match self {
            Self::Session(directory) | Self::Web(directory, _) => directory.path(),
            Self::Desktop(directory) => directory.path(),
        }
    }
}

// A page request holds its generation lease. Cache the selected entry for
// that lease and revision so repeated navigations share the serialized module.
struct WebStartup {
    entry: String,
    abi: String,
    main: pax_manifest::TypeId,
    baseline: String,
    cached: Mutex<Option<(RevisionStamp, Option<actix_web::web::Bytes>)>>,
}

fn startup_digest(manifest: &PaxManifest) -> Result<String> {
    let mut value = serde_json::to_value(manifest)?;
    value.sort_all_objects();
    Ok(super::build_cache::manifest_digest(&serde_json::to_vec(
        &value,
    )?))
}

impl WebStartup {
    fn module(
        &self,
        directory: &std::path::Path,
        state: &AppState,
    ) -> Result<Option<actix_web::web::Bytes>> {
        let mut cached = self.cached.lock().unwrap();
        let revisions = state.revisions.lock().unwrap();
        let Some(stamp) = revisions.active_stamp() else {
            return Ok(None);
        };
        if let Some((previous, module)) = cached.as_ref() {
            if previous == &stamp {
                return Ok(module.clone());
            }
        }
        let Some(manifest) = revisions.active_manifest_clone() else {
            return Ok(None);
        };
        drop(revisions);
        let module = if manifest.main_component_type_id == self.main
            && dev_session::cartridge_abi(&manifest)? == self.abi
        {
            let glue = fs::read_to_string(directory.join("web/pax-cartridge.js"))?;
            // A reconciled warm artifact already overrides its embedded manifest.
            // Preserve that override when adding the join revision to its entry.
            let staged_override =
                glue.contains(&format!("\n// Pax managed preview entry {}\n", self.entry));
            let snapshot = if staged_override || startup_digest(&manifest)? != self.baseline {
                Some(serde_json::to_string(&manifest)?)
            } else {
                None
            };
            let bound = crate::building::web::bind_preview_entry(
                &glue,
                &self.entry,
                &self.main.to_string(),
                snapshot.as_deref(),
                Some(&stamp),
            );
            // Worktrees predating the startup hook still join over the WebSocket.
            match bound {
                Ok(module) => Some(actix_web::web::Bytes::from(module)),
                Err(error) => {
                    log::warn!("Using staged Web entry for template startup: {error}");
                    None
                }
            }
        } else {
            None
        };
        *cached = Some((stamp, module.clone()));
        Ok(module)
    }
}

#[derive(Clone)]
pub(super) struct Managed(Arc<Builds>);

// Recheck bytes on the project coordinator, never on the render or HTTP thread.
// An editor with newer capabilities cannot force a rebuild of unchanged code.
pub(super) async fn check_preview(
    req: actix_web::HttpRequest,
    state: Data<AppState>,
) -> actix_web::HttpResponse {
    if !super::authoring::authorized(&req, &state) {
        return actix_web::HttpResponse::Forbidden().finish();
    }
    let Some(managed) = &state.managed else {
        return actix_web::HttpResponse::NotFound().finish();
    };
    managed.0.check_dependencies.store(true, Ordering::Release);
    actix_web::HttpResponse::Accepted().json(())
}

struct Product {
    manifest: PaxManifest,
    artifact: PathBuf,
    staging: Arc<Generation>,
    compiled_templates: BTreeSet<PathBuf>,
}

struct Staged {
    target: String,
    product: Product,
    abi: String,
}

impl Managed {
    pub fn builds(&self) -> BTreeMap<String, TargetBuild> {
        self.0.targets.lock().unwrap().clone()
    }

    pub fn invalidate(&self) {
        *self.0.source_generation.lock().unwrap() += 1;
    }

    pub fn watches_markdown(&self, path: &std::path::Path) -> bool {
        path.extension().is_some_and(|ext| ext == "md")
            && path.starts_with(
                self.0
                    .context
                    .project_path
                    .join(crate::helpers::PUBLIC_DIR_NAME),
            )
            && self.0.targets.lock().unwrap().contains_key("web")
    }

    pub fn template_requires_build(&self, path: &std::path::Path) -> bool {
        self.0
            .compiled_templates
            .lock()
            .unwrap()
            .values()
            .any(|paths| paths.contains(path))
    }

    pub fn reject_template(&self, state: &AppState, error: &str) {
        for peer in state.peers.lock().unwrap().values_mut() {
            peer.instance.rejection = Some(error.to_owned());
        }
    }

    pub(super) fn accepts_mobile_key(&self, key: Option<&String>) -> bool {
        RunTarget::iOS.supports_managed_preview() && key.is_some_and(|k| k == &self.0.preview_key)
    }

    fn requested(&self) -> Result<Vec<String>> {
        let mut targets = vec![self.0.first.clone()];
        if let Some(path) = &self.0.targets_file {
            let more: Vec<String> = serde_json::from_slice(&fs::read(path)?)?;
            for name in more {
                if !supported_variant(&name) {
                    return Err(eyre!("Unsupported project target {name}"));
                }
                if !targets.contains(&name) {
                    targets.push(name);
                }
            }
        }
        Ok(targets)
    }

    fn build(&self, name: &str, generation: u64) -> Result<Product> {
        let mut ctx = self.0.context.clone();
        let (platform, sdk) = name
            .split_once('-')
            .map_or((name, None), |(p, s)| (p, Some(s)));
        ctx.target = RunTarget::parse(platform).map_err(|e| eyre!(e))?;
        ctx.ios_device = sdk.map(str::to_owned);
        ctx.should_also_run = false;
        if matches!(ctx.target, RunTarget::Linux | RunTarget::Windows) {
            // Cargo and the desktop SDK own the native dependency graph. Always
            // recheck them; an artifact receipt does not fingerprint SDK overrides.
            let (manifest, package) = perform_build(&ctx)?;
            let package = package.ok_or_else(|| eyre!("Missing {name} package"))?;
            return self.stage(name, generation, &package, manifest);
        }
        // Provisioning profiles and device registrations are checked by Xcode
        // on each new server. Active servers still share a signed build.
        let cacheable = !name.ends_with("-device");
        let key = cacheable
            .then(|| super::build_cache::inputs(&ctx, name))
            .and_then(|result| match result {
                Ok(inputs) => Some(inputs),
                Err(err) => {
                    println!("Building {name} with Cargo: {err:#}");
                    None
                }
            });
        let cache = ctx.project_path.join(".pax/dev/build-cache").join(name);
        let source = if name == "web" {
            ctx.project_path.join(".pax/build/optimized-dev/web")
        } else {
            let directory = crate::building::apple::product_directory(
                &ctx.project_path.join(".pax"),
                "optimized-dev",
                platform,
                sdk,
            );
            directory.join("app").join(format!(
                "{}.app",
                if name == "macos" {
                    crate::building::apple::XCODE_MACOS_TARGET_DEBUG
                } else {
                    crate::building::apple::XCODE_IOS_TARGET
                }
            ))
        };
        if let Some(key) = &key {
            let cached = (|| -> Result<Product> {
                let stamp: super::build_cache::Receipt =
                    serde_json::from_slice(&fs::read(cache.join("receipt.json"))?)?;
                stamp.validate_inputs(key)?;
                let manifest = fs::read(cache.join("manifest.json"))?;
                if stamp.manifest != super::build_cache::manifest_digest(&manifest) {
                    return Err(eyre!("Manifest changed"));
                }
                let manifest: PaxManifest = serde_json::from_slice(&manifest)?;
                if stamp.resources
                    != super::build_cache::resources(&ctx.project_path, &manifest, &key.templates)?
                {
                    return Err(eyre!("Template or asset inputs changed"));
                }
                let (manifest, reconciled) = stamp.reconcile(manifest, key, &ctx.project_path)?;
                let mut staged = self.stage(name, generation, &source, manifest)?;
                if stamp.artifact != super::build_cache::artifact(&staged.artifact)? {
                    return Err(eyre!("Build product changed"));
                }
                if name == "web" && stamp.templates != key.templates {
                    let public = ctx.project_path.join(crate::helpers::PUBLIC_DIR_NAME);
                    for (path, digest) in &key.templates {
                        if path.extension().is_some_and(|ext| ext == "md")
                            && stamp.templates.get(path) != Some(digest)
                        {
                            let bytes = fs::read(path)?;
                            if super::build_cache::manifest_digest(&bytes) != *digest {
                                return Err(eyre!("Markdown changed during startup"));
                            }
                            fs::write(staged.artifact.join(path.strip_prefix(&public)?), bytes)?;
                        }
                    }
                    let metadata =
                        crate::project_metadata::load_project_metadata(&ctx.project_path)?;
                    crate::route_metadata::refresh_preview_documents(
                        &staged.artifact,
                        &staged.manifest,
                        &metadata,
                    )?;
                }
                if reconciled {
                    if name == "web" {
                        crate::building::web::stage_preview_manifest(
                            &staged.artifact,
                            &ctx.project_path,
                            &staged.manifest,
                        )?;
                    } else {
                        super::build_cache::check_preview_manifest_support(
                            &staged.artifact,
                            &ctx.project_path,
                        )?;
                        let sidecar = staged.artifact.with_extension("pax-preview.json");
                        fs::copy(staged.staging.path().join("manifest.json"), sidecar)?;
                    }
                    println!("Reconciled cached {name} preview templates before mount");
                }
                staged.compiled_templates =
                    super::build_cache::compiled_templates(&stamp.templates, &stamp.reloadable);
                Ok(staged)
            })();
            match cached {
                Ok(product) => {
                    println!("Reused validated {name} development artifact");
                    return Ok(product);
                }
                Err(error) if cache.join("receipt.json").exists() => {
                    println!("Rebuilding {name} development artifact: {error}");
                }
                Err(_) => {}
            }
        }
        if let Some(inputs) = &key {
            ctx.template_inputs = inputs.prepare_stamps(&cache).unwrap_or_else(|err| {
                eprintln!("Using ordinary Cargo template tracking: {err:#}");
                None
            });
        }
        let build_started = std::time::SystemTime::now();
        let (manifest, web_dir) = perform_build(&ctx)?;
        let source = web_dir
            .as_deref()
            .filter(|_| name == "web")
            .unwrap_or(&source);
        let mut product = self.stage(name, generation, source, manifest)?;
        if let Some(inputs) = key {
            let save = (|| -> Result<()> {
                if super::build_cache::inputs(&ctx, name)? != inputs {
                    self.invalidate();
                    return Ok(());
                }
                fs::create_dir_all(&cache)?;
                let manifest = serde_json::to_vec(&product.manifest)?;
                let dependencies = super::build_cache::cargo_dependencies(&ctx);
                let reloadable = match &dependencies {
                    Ok(deps) => super::build_cache::reloadable_templates(
                        &ctx,
                        &product.manifest,
                        &inputs,
                        deps,
                    )
                    .unwrap_or_else(|err| {
                        eprintln!("Using full builds for changed templates: {err:#}");
                        Default::default()
                    }),
                    Err(_) => BTreeSet::new(),
                };
                product.compiled_templates =
                    super::build_cache::compiled_templates(&inputs.templates, &reloadable);
                let receipt = super::build_cache::Receipt {
                    external_inputs: super::build_cache::external_inputs(
                        &dependencies?,
                        &inputs.roots,
                        build_started,
                    )?,
                    resources: super::build_cache::resources(
                        &ctx.project_path,
                        &product.manifest,
                        &inputs.templates,
                    )?,
                    reloadable,
                    inputs: inputs.compiled,
                    templates: inputs.templates,
                    artifact: super::build_cache::artifact(&product.artifact)?,
                    manifest: super::build_cache::manifest_digest(&manifest),
                };
                for (file, data) in [
                    ("manifest.json", manifest),
                    ("receipt.json", serde_json::to_vec(&receipt)?),
                ] {
                    let mut stage = tempfile::NamedTempFile::new_in(&cache)?;
                    std::io::Write::write_all(&mut stage, &data)?;
                    stage.persist(cache.join(file))?;
                }
                Ok(())
            })();
            if let Err(e) = save {
                eprintln!("Development build cache: {e:#}")
            }
        }
        Ok(product)
    }

    fn stage(
        &self,
        name: &str,
        generation: u64,
        source: &std::path::Path,
        manifest: PaxManifest,
    ) -> Result<Product> {
        let desktop = matches!(name, "linux" | "windows");
        let staging = if desktop {
            Generation::Desktop(crate::building::desktop::PreviewGeneration::create(
                &self.0.context.project_path,
                name,
                generation,
            )?)
        } else {
            let directory = tempfile::Builder::new()
                .prefix(&format!("{name}-{generation}-"))
                .tempdir_in(self.0.directory.path())?;
            if name == "web"
                && self
                    .0
                    .context
                    .hot_reload
                    .is_some_and(|mode| mode.reloads_pax())
            {
                let entry =
                    crate::project_layout::ProjectLayout::resolve(&self.0.context.project_path)?
                        .web_entrypoint;
                Generation::Web(
                    directory,
                    WebStartup {
                        entry,
                        abi: dev_session::cartridge_abi(&manifest)?,
                        main: manifest.main_component_type_id.clone(),
                        baseline: startup_digest(&manifest)?,
                        cached: Mutex::new(None),
                    },
                )
            } else {
                Generation::Session(directory)
            }
        };
        let dest = if name == "web" || desktop {
            staging.path().join(name)
        } else {
            staging.path().join(
                source
                    .file_name()
                    .ok_or_else(|| eyre!("Invalid Apple bundle"))?,
            )
        };
        if name == "web" || desktop {
            crate::copy_dir_recursively(source, &dest, &[]).map_err(|e| eyre!("{e}"))?;
            if desktop {
                crate::building::desktop::package_launcher(&dest)?;
            } else if !dest.join("index.html").is_file() {
                return Err(eyre!("Missing Web entry point"));
            }
        } else {
            let result = std::process::Command::new("/usr/bin/ditto")
                .arg(source)
                .arg(&dest)
                .status()?;
            if !result.success() {
                return Err(eyre!("Could not stage the Apple bundle ({result})"));
            }
        }
        if name != "web" {
            fs::write(
                staging.path().join("manifest.json"),
                serde_json::to_vec(&manifest)?,
            )?;
        }
        Ok(Product {
            manifest,
            artifact: dest,
            staging: Arc::new(staging),
            compiled_templates: BTreeSet::new(),
        })
    }

    fn install(&self, target: String, product: Product, generation: u64) {
        self.0
            .compiled_templates
            .lock()
            .unwrap()
            .insert(target.clone(), product.compiled_templates);
        let mut paths = self.0.artifacts.lock().unwrap();
        let versions = paths.entry(target.clone()).or_default();
        versions.push(product.staging);
        if versions.len() > 2 {
            versions.remove(0);
        }
        self.0.targets.lock().unwrap().insert(
            target,
            TargetBuild {
                generation,
                artifact: Some(product.artifact),
                building: false,
                error: None,
            },
        );
    }

    fn mark_pending(&self, pending: &[String], building: bool) {
        let mut targets = self.0.targets.lock().unwrap();
        for target in pending {
            let status = targets.entry(target.clone()).or_default();
            status.building = building;
            status.error = None;
        }
    }

    pub fn start(&self, state: Data<AppState>, mut descriptor: ProjectServer) {
        let managed = self.clone();
        let mut dependencies = DependencyWatch::start(
            &self.0.context.project_path,
            self.0.check_dependencies.clone(),
        );
        let mut attempted: BTreeMap<_, _> = self
            .builds()
            .into_keys()
            .map(|t| (t, (1u64, 0u64)))
            .collect();
        let state = Arc::downgrade(&state.into_inner());
        std::thread::spawn(move || {
            while let Some(server) = state.upgrade() {
                std::thread::sleep(Duration::from_millis(250));
                let result = managed.tick(
                    &Data::from(server),
                    &mut descriptor,
                    &mut attempted,
                    || dependencies.changed(),
                    |target, generation| managed.build(target, generation),
                    |descriptor| ProjectServerRegistration::update(descriptor).map(|_| ()),
                );
                if let Err(err) = result {
                    eprintln!("Project build coordinator: {err:#}");
                }
            }
        });
    }

    fn tick(
        &self,
        state: &Data<AppState>,
        descriptor: &mut ProjectServer,
        attempted: &mut BTreeMap<String, (u64, u64)>,
        mut dependencies_changed: impl FnMut() -> bool,
        mut build: impl FnMut(&str, u64) -> Result<Product>,
        mut register: impl FnMut(&ProjectServer) -> Result<()>,
    ) -> Result<()> {
        let mut current_generation = || {
            if dependencies_changed() {
                println!("Local Cargo inputs changed. Updating development previews.");
                self.invalidate();
            }
            *self.0.source_generation.lock().unwrap()
        };
        let generation = current_generation();
        let retries: BTreeMap<String, u64> = match self
            .0
            .targets_file
            .as_deref()
            .map(|f| fs::read(f.with_extension("retry.json")))
        {
            Some(Ok(bytes)) => serde_json::from_slice(&bytes)?,
            Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => BTreeMap::new(),
        };
        let attempt = |target: &str| (generation, retries.get(target).copied().unwrap_or(0));
        let mut pending: Vec<_> = self
            .requested()?
            .into_iter()
            .filter(|t| attempted.get(t) != Some(&attempt(t)))
            .collect();
        // Additional selections can launch as soon as their SDK build is ready.
        // A sibling catching up must use the ABI already published for this generation.
        if descriptor
            .builds
            .values()
            .any(|b| b.generation == generation)
        {
            pending.truncate(1);
        }
        if pending.is_empty() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(150));
        if generation != current_generation() {
            return Ok(());
        }
        let mut publish = |descriptor: &mut ProjectServer| -> Result<()> {
            let previous = std::mem::replace(&mut descriptor.builds, self.builds());
            register(descriptor)?;
            // A sibling or retry can join a generation after the shared revision changed.
            // Notify only clients whose own replacement is now available.
            for (target, status) in &descriptor.builds {
                let last = previous.get(target).map_or(0, |b| b.generation);
                if status.generation > last {
                    println!(
                        "Published {target} preview, generation {}",
                        status.generation
                    );
                    if last > 0 {
                        state.notify_target_replaced(target);
                    }
                }
            }
            Ok(())
        };
        self.mark_pending(&pending, true);
        publish(descriptor)?;
        let mut products = Vec::new();
        for (index, target) in pending.iter().enumerate() {
            if current_generation() != generation {
                break;
            }
            attempted.insert(target.clone(), attempt(target));
            println!("Building {target} development preview, generation {generation}");
            let result = build(target, generation).and_then(|product| {
                let abi = dev_session::cartridge_abi(&product.manifest)?;
                Ok(Staged {
                    target: target.clone(),
                    product,
                    abi,
                })
            });
            if current_generation() != generation {
                break;
            }
            match result {
                Ok(staged) => {
                    println!("Staged {target} preview, generation {generation}");
                    products.push(staged);
                }
                Err(err) => {
                    let diagnostic =
                        format!("{target} build failed: {err:#}. See the operation log.");
                    eprintln!("{diagnostic}");
                    let mut targets = self.0.targets.lock().unwrap();
                    let build = targets.get_mut(target).unwrap();
                    build.building = false;
                    build.error = Some(diagnostic);
                }
            }
            let last = index + 1 == pending.len();
            if !last {
                // The primary determines the new ABI. Keep a coordinated handover
                // when a previously published native target could be incompatible.
                if target != "web" || self.0.first != "web" || products.is_empty() {
                    continue;
                }
                if products[0].abi != descriptor.cartridge_abi
                    && state.has_native_preview(descriptor)
                {
                    println!("Web generation {generation} waiting for native builds after a cartridge ABI change. {}", serving_web(descriptor));
                    continue;
                }
            }
            if !self.install_ready(state, descriptor, generation, std::mem::take(&mut products)) {
                break;
            }
            publish(descriptor)?;
            if last {
                return Ok(());
            }
        }
        println!("Remaining builds for generation {generation} superseded. {} Rebuilding the latest sources.", serving_web(descriptor));
        self.mark_pending(&pending, false);
        publish(descriptor)
    }

    // False means a save won the race while we waited for a source transaction.
    fn install_ready(
        &self,
        state: &AppState,
        descriptor: &mut ProjectServer,
        generation: u64,
        products: Vec<Staged>,
    ) -> bool {
        let source = state.source_update_lock.lock().unwrap();
        let current = self.0.source_generation.lock().unwrap();
        if *current != generation {
            return false;
        }
        let Some(first) = products.first() else {
            return true;
        };
        let rebuild = generation
            > descriptor
                .builds
                .values()
                .map(|b| b.generation)
                .max()
                .unwrap_or(0);
        if rebuild {
            // requested() puts the primary first. If it failed, use the
            // first successful target, including on a later retry.
            state.replace_project_revision_locked(
                DebugRevisionCoordinator::new(
                    format!("{}-{generation}", descriptor.id),
                    first.product.manifest.clone(),
                ),
                (descriptor.cartridge_abi != first.abi).then_some(first.abi.as_str()),
            );
            descriptor.cartridge_abi.clone_from(&first.abi);
        }
        for Staged {
            target,
            product,
            abi,
        } in products
        {
            if abi == descriptor.cartridge_abi {
                self.install(target, product, generation);
                state.record_activity();
            } else if let Some(b) = self.0.targets.lock().unwrap().get_mut(&target) {
                b.building = false;
                b.error = Some("Build has incompatible compiled components or handlers.".into());
                eprintln!("{target} preview generation {generation} rejected: incompatible cartridge ABI.");
            }
        }
        drop(current);
        drop(source);
        if rebuild {
            state.reconcile_restored_pax_sources();
        }
        true
    }
}

fn serving_web(descriptor: &ProjectServer) -> String {
    descriptor
        .builds
        .get("web")
        .filter(|b| b.generation > 0)
        .map(|b| format!("Still serving Web generation {}.", b.generation))
        .unwrap_or_default()
}

impl AppState {
    fn has_native_preview(&self, descriptor: &ProjectServer) -> bool {
        descriptor
            .builds
            .iter()
            .any(|(t, b)| t != "web" && b.generation > 0)
            || self
                .peers
                .lock()
                .unwrap()
                .values()
                .any(|p| p.instance.target != "web")
    }

    fn notify_target_replaced(&self, target: &str) {
        if target == "web" {
            self.reload_web_clients();
            return;
        }
        // Mobile peers advertise their platform without the SDK suffix.
        let platform = target.split('-').next().unwrap();
        for peer in self.peers.lock().unwrap().values_mut() {
            if peer.instance.target == platform {
                peer.instance.rejection =
                    Some("New build available. Relaunch this preview.".into());
            }
        }
    }

    // Caller holds source_update_lock through the corresponding artifact swap.
    pub(super) fn replace_project_revision_locked(
        &self,
        revision: DebugRevisionCoordinator,
        changed_abi: Option<&str>,
    ) {
        let mut revisions = self.revisions.lock().unwrap();
        *revisions = revision;
        if let Some(abi) = changed_abi {
            let peers = self.peers.lock().unwrap();
            self.template_previews.lock().unwrap().retain(|id, _| {
                peers
                    .get(id)
                    .is_some_and(|p| p.instance.cartridge_abi == abi)
            });
        }
    }

    pub(super) fn reload_web_clients(&self) {
        for peer in self.peers.lock().unwrap().values() {
            if peer.instance.target == "web" {
                peer.addr.do_send(SendAgentMessage {
                    message: AgentMessage::ReloadPage,
                });
            }
        }
    }
}

fn supported_variant(name: &str) -> bool {
    match name {
        "web" => true,
        "linux" => cfg!(target_os = "linux"),
        "windows" => cfg!(windows),
        "macos" | "ios-simulator" | "ipados-simulator" | "ios-device" | "ipados-device" => {
            cfg!(target_os = "macos")
        }
        _ => false,
    }
}

/// Serve one project's active Web and supported native builds. The optional local JSON file
/// selects additional targets. A source rebuild only publishes complete products.
pub fn serve_project(mut ctx: RunContext, targets_file: Option<PathBuf>) -> Result<()> {
    if !ctx.target.supports_managed_preview() {
        return Err(eyre!(
            "This workstation cannot build the requested project preview"
        ));
    }
    ctx.project_path = ctx.project_path.canonicalize()?;
    ctx.optimized_dev = true;
    let hot_reload = crate::development_reload_mode(&ctx)?;
    ctx.hot_reload = Some(hot_reload);
    let root = ctx.project_path.clone();
    let pax_dir = root.join(".pax");
    let session = crate::building::web::prepare_web_dev_session(&root, &pax_dir)?;
    let staged = session.session_dir.as_ref().unwrap().join("builds");
    fs::create_dir_all(&staged)?;
    let name: &str = (&ctx.target).into();
    let first = if matches!(ctx.target, RunTarget::iOS | RunTarget::iPadOS) {
        let sdk = crate::building::apple::project_mobile_sdk(&ctx)?;
        format!("{}-{sdk}", name.to_lowercase())
    } else {
        name.to_lowercase()
    };
    let key = format!(
        "{:032x}{:032x}",
        rand::random::<u128>(),
        rand::random::<u128>()
    );
    let mut secret = tempfile::NamedTempFile::new_in(session.session_dir.as_ref().unwrap())?;
    std::io::Write::write_all(&mut secret, key.as_bytes())?;
    secret.persist(
        session
            .session_dir
            .as_ref()
            .unwrap()
            .join("mobile-preview.key"),
    )?;
    let port = ctx.port;
    let managed = Managed(Arc::new(Builds {
        context: ctx,
        first: first.clone(),
        preview_key: key,
        targets_file,
        directory: tempfile::tempdir_in(staged)?,
        source_generation: Mutex::new(1),
        check_dependencies: Arc::default(),
        targets: Mutex::new(BTreeMap::new()),
        compiled_templates: Mutex::default(),
        artifacts: Mutex::new(BTreeMap::new()),
    }));
    let mut attempted = std::collections::BTreeSet::new();
    let manifest = loop {
        let target = managed
            .requested()?
            .into_iter()
            .find(|target| !attempted.contains(target))
            .ok_or_else(|| {
                eyre!("Initial project build failed. See target diagnostics in the operation log.")
            })?;
        attempted.insert(target.clone());
        match managed.build(&target, 1) {
            Ok(product) => {
                let manifest = product.manifest.clone();
                managed.install(target, product, 1);
                break manifest;
            }
            Err(e) => {
                eprintln!("Initial {target} build failed: {e:#}");
                managed.0.targets.lock().unwrap().insert(
                    target,
                    TargetBuild {
                        error: Some(format!("{e:#}")),
                        ..Default::default()
                    },
                );
            }
        }
    };
    let dir = session.session_dir.as_ref().unwrap().join("site");
    fs::create_dir_all(&dir)?;
    super::serve(
        dir.to_str().unwrap(),
        root.to_str().unwrap(),
        manifest,
        port,
        None,
        true,
        Some(session),
        None,
        hot_reload,
        None,
        None,
        None,
        Some(managed),
    )?;
    Ok(())
}

pub(super) fn files(
    cfg: &mut actix_web::web::ServiceConfig,
    managed: Managed,
    public: Option<PathBuf>,
) {
    use actix_web::dev::{fn_service, Service, ServiceFactory, ServiceRequest};
    use actix_web::{http::header, HttpResponse};
    cfg.default_service(fn_service(move |req: ServiceRequest| {
        let lease = managed
            .0
            .artifacts
            .lock()
            .unwrap()
            .get("web")
            .and_then(|v| v.last().cloned());
        let public = public.clone();
        async move {
            let Some(lease) = lease else {
                return Ok(req.into_response(
                    HttpResponse::ServiceUnavailable()
                        .body("Run this project on Web to open a browser preview."),
                ));
            };
            if req.path() == "/pax-cartridge.js"
                && (req.method() == actix_web::http::Method::GET
                    || req.method() == actix_web::http::Method::HEAD)
            {
                let state = req
                    .app_data::<Data<AppState>>()
                    .expect("project server state")
                    .clone();
                let generation = lease.clone();
                let module = actix_web::web::block(move || match generation.as_ref() {
                    Generation::Web(directory, startup) => startup.module(directory.path(), &state),
                    _ => Ok(None),
                })
                .await
                .map_err(actix_web::error::ErrorInternalServerError)?
                .map_err(actix_web::error::ErrorInternalServerError)?;
                if let Some(module) = module {
                    return Ok(req.into_response(
                        HttpResponse::Ok()
                            .insert_header((header::CACHE_CONTROL, "no-store"))
                            .content_type("text/javascript; charset=utf-8")
                            .body(module),
                    ));
                }
            }
            let path = lease.path().join("web");
            let prefixes = crate::project_metadata::load_web_server_owned_prefixes(&path)
                .map_err(actix_web::error::ErrorInternalServerError)?;
            let files = super::static_files_service(path, public, prefixes);
            let service = files.new_service(()).await.map_err(|_| {
                actix_web::error::ErrorInternalServerError("Cannot serve Web build")
            })?;
            let mut response = service.call(req).await?;
            response.headers_mut().insert(
                header::CACHE_CONTROL,
                header::HeaderValue::from_static("no-cache"),
            );
            Ok::<_, actix_web::Error>(response)
        }
    }));
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux", windows)))]
mod publication_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_startup_selects_only_the_latest_compatible_templates() -> Result<()> {
        let baseline = super::super::tests::watcher_manifest();
        let startup = WebStartup {
            entry: "example".into(),
            abi: dev_session::cartridge_abi(&baseline)?,
            main: baseline.main_component_type_id.clone(),
            baseline: startup_digest(&baseline)?,
            cached: Mutex::default(),
        };
        let dir = tempfile::tempdir()?;
        fs::create_dir(dir.path().join("web"))?;
        fs::write(
            dir.path().join("web/pax-cartridge.js"),
            "export function example_preview_manifest_v1() {}\n\nexport { example as init_web };\n",
        )?;
        let state = AppState::new_empty();
        let set = |revision: &str, manifest| {
            *state.revisions.lock().unwrap() =
                DebugRevisionCoordinator::new(revision.into(), manifest);
        };
        set("built", baseline.clone());
        let module = startup.module(dir.path(), &state)?.unwrap();
        let initial = std::str::from_utf8(&module)?;
        assert!(initial.contains("paxPreviewRevision"));
        assert!(!initial.contains("paxPreviewManifest"));
        let mut edited = baseline.clone();
        let root = edited.components.get_mut(&startup.main).unwrap();
        root.template = None;
        set("edited", edited.clone());
        let module = startup
            .module(dir.path(), &state)?
            .expect("bound startup module");
        let (_, payload) = std::str::from_utf8(&module)?
            .split_once("paxPreviewManifest: {value: ")
            .unwrap();
        let json = serde_json::Deserializer::from_str(payload)
            .into_iter::<String>()
            .next()
            .unwrap()?;
        let selected: PaxManifest = serde_json::from_str(&json)?;
        assert_eq!(startup_digest(&selected)?, startup_digest(&edited)?);
        edited.components.retain(|id, _| id == &startup.main);
        set("incompatible", edited);
        assert!(startup.module(dir.path(), &state)?.is_none());
        set("reverted", baseline);
        let module = startup.module(dir.path(), &state)?.unwrap();
        let reverted = std::str::from_utf8(&module)?;
        assert!(reverted.contains("reverted") && !reverted.contains("paxPreviewManifest"));
        Ok(())
    }
}
