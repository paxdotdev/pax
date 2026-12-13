use actix::Addr;
use actix_files::Files;
use actix_web::middleware::Logger;

use actix_web::dev::{fn_service, ServiceRequest, ServiceResponse};
use actix_web::http::{header, Method};
use actix_web::web::Data;
use actix_web::{get, web, App, HttpRequest, HttpServer, Responder};
use actix_web::{HttpResponse, Result};
use actix_web_actors::ws;
use colored::Colorize;
use std::fs::{self, OpenOptions};
use std::net::{IpAddr, TcpListener, UdpSocket};

use env_logger;
use std::io::Write;

use crate::building::apple::rebuild_staged_macos_logic_dylib;
use crate::building::web::rebuild_staged_web_cartridge;
use crate::building::web_public::{existing_project_public_dir, is_servable_public_path};
use crate::dev_session::{
    self, write_session_request_json, DevReloadLogicRequest, DevReloadLogicResponse, DevSession,
};
use crate::helpers::PAX_BADGE;
use crate::HotReloadMode;
use notify::{Error, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use pax_designtime::messages::{
    AgentMessage, DebugArtifact, DebugLogicExecutionMode, PrepareAppRevision, RevisionStamp,
    UpdateTemplateRequest,
};
use pax_manifest::PaxManifest;

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use websocket::PrivilegedAgentWebSocket;

mod build_cache;
mod dependencies;
mod defaults;
#[allow(unused)]
mod llm;
mod authoring;
mod project;
mod revision;
pub use project::serve_project;
pub mod static_server;
pub mod websocket;

pub use revision::{ActivationChannel, DebugRestartSnapshot};
use revision::{ActivationOutcome, DebugRevisionCoordinator};

pub(crate) const DEFAULT_BIND_HOST: &str = "0.0.0.0";
const LOOPBACK_HOST: &str = "127.0.0.1";

pub(crate) fn app_ready_marker_path(server_ready_file: &Path) -> PathBuf {
    server_ready_file.with_extension("app-ready")
}

pub(crate) fn prepare_app_ready_marker(server_ready_file: &Path) -> Option<PathBuf> {
    let marker = app_ready_marker_path(server_ready_file);
    match fs::remove_file(&marker) {
        Ok(()) => Some(marker),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(marker),
        Err(error) => {
            log::warn!(
                "app readiness will not be observed because {} could not be reset: {error}",
                marker.display()
            );
            None
        }
    }
}

pub(crate) fn display_address_links(port: u16) -> String {
    format!("http://{LOOPBACK_HOST}:{port}")
        .blue()
        .to_string()
}

pub(crate) fn local_network_ip() -> Option<IpAddr> {
    let socket = UdpSocket::bind((DEFAULT_BIND_HOST, 0)).ok()?;
    socket.connect(("8.8.8.8", 80)).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_loopback()).then_some(ip)
}

fn static_files_service(
    fs_path: PathBuf,
    public_dir: Option<PathBuf>,
    server_owned_prefixes: Vec<String>,
) -> Files {
    let index_path = fs_path.join("index.html");
    let generated_files = Files::new("/*", fs_path)
        .index_file("index.html")
        .use_hidden_files()
        .prefer_utf8(true);

    if let Some(public_dir) = public_dir {
        let filter_root = public_dir.clone();
        generated_files.default_handler(
            Files::new("/*", public_dir)
                .index_file("index.html")
                .redirect_to_slash_directory()
                .use_hidden_files()
                .prefer_utf8(true)
                .path_filter(move |relative, _| is_servable_public_path(&filter_root, relative))
                .default_handler(fn_service(move |req: ServiceRequest| {
                    let index_path = index_path.clone();
                    let prefixes = server_owned_prefixes.clone();
                    async move { history_api_fallback(req, index_path, &prefixes).await }
                })),
        )
    } else {
        generated_files.default_handler(fn_service(move |req: ServiceRequest| {
            let index_path = index_path.clone();
            let prefixes = server_owned_prefixes.clone();
            async move { history_api_fallback(req, index_path, &prefixes).await }
        }))
    }
}

async fn history_api_fallback(
    req: ServiceRequest,
    index_path: PathBuf,
    server_owned_prefixes: &[String],
) -> Result<ServiceResponse, actix_web::Error> {
    if should_serve_history_api_fallback(&req)
        && !crate::project_metadata::is_server_owned_path(req.path(), server_owned_prefixes)
    {
        let (req, _) = req.into_parts();
        let html = tokio::fs::read_to_string(index_path).await?;
        let response = HttpResponse::Ok()
            .content_type("text/html; charset=utf-8")
            .body(inject_base_href(&html, "/"));
        Ok(ServiceResponse::new(req, response))
    } else {
        Ok(req.into_response(HttpResponse::NotFound().finish()))
    }
}

fn should_serve_history_api_fallback(req: &ServiceRequest) -> bool {
    matches!(req.method(), &Method::GET | &Method::HEAD)
        && request_accepts_html(req)
        && !request_targets_static_asset(req.path())
}

fn request_accepts_html(req: &ServiceRequest) -> bool {
    req.headers()
        .get(header::ACCEPT)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.contains("text/html") || value.contains("application/xhtml+xml"))
        .unwrap_or(false)
}

fn request_targets_static_asset(path: &str) -> bool {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .map(|segment| segment.contains('.'))
        .unwrap_or(false)
}

fn inject_base_href(index_html: &str, href: &str) -> String {
    if index_html.contains("<base ") {
        return index_html.to_string();
    }

    let base_tag = format!(r#"<base href="{href}">"#);
    if let Some(head_end) = index_html.find("</head>") {
        let mut output = String::with_capacity(index_html.len() + base_tag.len() + 9);
        output.push_str(&index_html[..head_end]);
        output.push_str("        ");
        output.push_str(&base_tag);
        output.push('\n');
        output.push_str(&index_html[head_end..]);
        output
    } else {
        format!("{base_tag}\n{index_html}")
    }
}

#[derive(Clone)]
pub struct ActiveWebsocketClient {
    pub connection_id: usize,
    pub addr: Addr<PrivilegedAgentWebSocket>,
}

// A runtime can stay connected across a rebuild that makes it ineligible
// for template updates. Its socket must still receive the Web reload.
struct ProjectPeer {
    instance: dev_session::RuntimeInstance,
    addr: Addr<PrivilegedAgentWebSocket>,
}

#[derive(Clone)]
pub struct NativeLogicReloadConfig {
    pub session_dir: PathBuf,
    pub manifest_path: PathBuf,
}

#[derive(Clone)]
pub struct WebLogicReloadConfig {
    pub serve_dir: PathBuf,
}

#[derive(Clone)]
pub enum LogicReloadConfig {
    Native(NativeLogicReloadConfig),
    Web(WebLogicReloadConfig),
}

struct LogicReloadState {
    config: LogicReloadConfig,
    build_in_progress: bool,
    build_started: bool,
    rebuild_pending: bool,
}

#[derive(Default)]
struct WatcherState {
    expected_writes: HashMap<PathBuf, String>,
    observed_contents: HashMap<PathBuf, String>,
}

pub struct AppState {
    activity_ms: AtomicU64,
    default_authoring: Mutex<defaults::Authoring>,
    authoring: Mutex<authoring::Authoring>,
    managed: Option<project::Managed>,
    serve_dir: Mutex<PathBuf>,
    userland_project_root: Mutex<PathBuf>,
    active_websocket_client: Mutex<Option<ActiveWebsocketClient>>,
    template_previews: Mutex<HashMap<usize, Addr<PrivilegedAgentWebSocket>>>,
    websocket_client_counter: Mutex<usize>,
    request_id_counter: Mutex<usize>,
    peers: Mutex<HashMap<usize, ProjectPeer>>,
    revisions: Mutex<DebugRevisionCoordinator>,
    watcher_state: Mutex<WatcherState>,
    dev_session: Mutex<Option<DevSession>>,
    hot_reload: HotReloadMode,
    logic_reload: Mutex<Option<LogicReloadState>>,
    pax_restart_notice_emitted: Mutex<bool>,
    logic_restart_notice_emitted: Mutex<bool>,
    source_update_lock: Mutex<()>,
    restart_manifest_path: Option<PathBuf>,
    startup_recovery_rebuild: Mutex<bool>,
    app_ready_marker: Mutex<Option<PathBuf>>,
}

impl AppState {
    pub fn new_empty() -> Self {
        Self {
            activity_ms: AtomicU64::new(dev_session::now_ms() as u64),
            default_authoring: Mutex::default(),
            authoring: Mutex::default(),
            managed: None,
            serve_dir: Mutex::new(PathBuf::new()),
            userland_project_root: Mutex::new(PathBuf::new()),
            active_websocket_client: Mutex::new(None),
            template_previews: Mutex::new(HashMap::new()),
            websocket_client_counter: Mutex::new(0),
            request_id_counter: Mutex::new(0),
            peers: Mutex::new(HashMap::new()),
            revisions: Mutex::new(DebugRevisionCoordinator::empty()),
            watcher_state: Mutex::new(WatcherState::default()),
            dev_session: Mutex::new(None),
            hot_reload: HotReloadMode::All,
            logic_reload: Mutex::new(None),
            pax_restart_notice_emitted: Mutex::new(false),
            logic_restart_notice_emitted: Mutex::new(false),
            source_update_lock: Mutex::new(()),
            restart_manifest_path: None,
            startup_recovery_rebuild: Mutex::new(false),
            app_ready_marker: Mutex::new(None),
        }
    }
    pub fn new(
        serve_dir: PathBuf,
        project_root: PathBuf,
        manifest: PaxManifest,
        dev_session: Option<DevSession>,
        logic_reload: Option<LogicReloadConfig>,
        hot_reload: HotReloadMode,
        restart_snapshot: Option<DebugRestartSnapshot>,
        restart_manifest_path: Option<PathBuf>,
    ) -> Result<Self, String> {
        let restored_snapshot = restart_snapshot.is_some();
        let restored_web_artifact = restart_snapshot.as_ref().is_some_and(|snapshot| {
            snapshot
                .active_artifact
                .as_ref()
                .is_some_and(|artifact| artifact.channel == ActivationChannel::WebSocket)
        });
        let logic_reload = logic_reload.or_else(|| {
            restored_web_artifact.then(|| {
                LogicReloadConfig::Web(WebLogicReloadConfig {
                    serve_dir: serve_dir.clone(),
                })
            })
        });
        let revisions = if let Some(snapshot) = restart_snapshot {
            DebugRevisionCoordinator::from_restart_snapshot(snapshot)
        } else {
            DebugRevisionCoordinator::new(
                format!("server-start-{}", dev_session::now_ms()),
                manifest,
            )
        };
        let startup_recovery_rebuild =
            restored_snapshot && hot_reload.reloads_logic() && logic_reload.is_some();
        let state = AppState {
            activity_ms: AtomicU64::new(dev_session::now_ms() as u64),
            default_authoring: Mutex::default(),
            authoring: Mutex::default(),
            managed: None,
            serve_dir: Mutex::new(serve_dir),
            userland_project_root: Mutex::new(project_root),
            active_websocket_client: Mutex::new(None),
            template_previews: Mutex::new(HashMap::new()),
            websocket_client_counter: Mutex::new(0),
            request_id_counter: Mutex::new(0),
            peers: Mutex::new(HashMap::new()),
            revisions: Mutex::new(revisions),
            watcher_state: Mutex::new(WatcherState::default()),
            dev_session: Mutex::new(dev_session),
            hot_reload,
            logic_reload: Mutex::new(logic_reload.map(|config| LogicReloadState {
                config,
                build_in_progress: false,
                build_started: false,
                rebuild_pending: false,
            })),
            pax_restart_notice_emitted: Mutex::new(false),
            logic_restart_notice_emitted: Mutex::new(false),
            source_update_lock: Mutex::new(()),
            restart_manifest_path,
            startup_recovery_rebuild: Mutex::new(startup_recovery_rebuild),
            app_ready_marker: Mutex::new(None),
        };
        if restored_snapshot && hot_reload.reloads_pax() {
            state.reconcile_restored_pax_sources();
        } else {
            let revisions = state.revisions.lock().unwrap();
            state.persist_active_restart_snapshot_locked(&revisions, "server startup")?;
        }
        Ok(state)
    }

    pub(crate) fn set_app_ready_marker(&self, marker: Option<PathBuf>) {
        *self.app_ready_marker.lock().unwrap() = marker;
    }

    pub(crate) fn mark_app_ready(&self) {
        let marker = self.app_ready_marker.lock().unwrap().clone();
        let Some(marker) = marker else {
            return;
        };
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&marker)
        {
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => log::warn!(
                "failed to publish app readiness marker {}: {error}",
                marker.display()
            ),
        }
    }

    fn generate_request_id(&self) -> usize {
        let mut counter = self.request_id_counter.lock().unwrap();
        *counter += 1;
        *counter
    }

    fn generate_websocket_client_id(&self) -> usize {
        let mut counter = self.websocket_client_counter.lock().unwrap();
        *counter += 1;
        *counter
    }

    pub(crate) fn expect_watcher_write(&self, path: &Path, contents: &str) {
        self.watcher_state
            .lock()
            .unwrap()
            .expected_writes
            .insert(normalized_watcher_path(path), contents.to_string());
    }

    pub(crate) fn cancel_expected_watcher_write(&self, path: &Path) {
        self.watcher_state
            .lock()
            .unwrap()
            .expected_writes
            .remove(&normalized_watcher_path(path));
    }

    fn should_process_watcher_contents(&self, path: &Path, contents: &str) -> bool {
        let path = normalized_watcher_path(path);
        let mut watcher = self.watcher_state.lock().unwrap();

        if watcher
            .expected_writes
            .get(&path)
            .is_some_and(|expected| expected == contents)
        {
            // The editor already broadcast this change. A compiled consumer
            // (for example a source viewer) still needs a new artifact.
            if let Some(managed) = &self.managed {
                if managed.template_requires_build(&path) {
                    managed.invalidate();
                }
            }
            watcher.expected_writes.remove(&path);
            watcher.observed_contents.insert(path, contents.to_string());
            return false;
        }
        watcher.expected_writes.remove(&path);

        if watcher
            .observed_contents
            .get(&path)
            .is_some_and(|observed| observed == contents)
        {
            return false;
        }
        watcher.observed_contents.insert(path, contents.to_string());
        true
    }

    fn take_startup_recovery_rebuild(&self) -> bool {
        std::mem::take(&mut *self.startup_recovery_rebuild.lock().unwrap())
    }

    fn pax_hot_reload_enabled(&self) -> bool {
        self.hot_reload.reloads_pax()
    }

    fn logic_hot_reload_available(&self) -> bool {
        self.hot_reload.reloads_logic() && self.logic_reload.lock().unwrap().is_some()
    }

    fn note_pax_restart_required(&self) {
        let mut emitted = self.pax_restart_notice_emitted.lock().unwrap();
        if std::mem::replace(&mut *emitted, true) {
            return;
        }
        let next_activation = if self.hot_reload.reloads_logic() {
            "the next logic reload or app restart"
        } else {
            "the next app restart"
        };
        eprintln!(
            "Pax hot reload is disabled; saved `.pax` changes will apply on {next_activation}."
        );
    }

    fn note_logic_restart_required(&self) {
        let mut emitted = self.logic_restart_notice_emitted.lock().unwrap();
        if std::mem::replace(&mut *emitted, true) {
            return;
        }
        if self.hot_reload.reloads_logic() {
            eprintln!(
                "Logic hot reload is unavailable for this target; saved logic changes require rebuilding and restarting the app."
            );
        } else {
            eprintln!(
                "Logic hot reload is disabled; saved logic changes will apply after rebuilding and restarting the app."
            );
        }
    }

    fn websocket_client_is_active(&self, connection_id: usize) -> bool {
        if self
            .peers
            .lock()
            .unwrap()
            .get(&connection_id)
            .is_some_and(|p| matches!(p.instance.target.as_str(), "web" | "linux" | "windows"))
        {
            return true;
        }
        self.active_websocket_client
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|active| active.connection_id == connection_id)
    }

    fn source_update_guard_for_client(
        &self,
        connection_id: usize,
    ) -> Option<std::sync::MutexGuard<'_, ()>> {
        self.source_update_guard_for_client_after(connection_id, || {})
    }

    fn source_update_guard_for_client_after<F>(
        &self,
        connection_id: usize,
        after_initial_check: F,
    ) -> Option<std::sync::MutexGuard<'_, ()>>
    where
        F: FnOnce(),
    {
        if !self.websocket_client_is_active(connection_id) {
            return None;
        }
        after_initial_check();
        let source_update = self.source_update_lock.lock().unwrap();
        if !self.websocket_client_is_active(connection_id) {
            return None;
        }
        if self.peers.lock().unwrap().contains_key(&connection_id)
            && !self
                .template_previews
                .lock()
                .unwrap()
                .contains_key(&connection_id)
        {
            return None;
        }
        Some(source_update)
    }

    fn reconcile_and_promote_websocket_client(
        &self,
        connection_id: usize,
        addr: Addr<PrivilegedAgentWebSocket>,
        client_stamp: Option<&RevisionStamp>,
    ) -> (bool, Option<ActiveWebsocketClient>) {
        // Canonical mutation/route order: source barrier -> revisions -> active
        // websocket. A superseding runtime therefore cannot slip between a
        // mutation handler's post-barrier ownership check and its disk commit.
        let _source_update = self.source_update_lock.lock().unwrap();
        let mut revisions = self.revisions.lock().unwrap();
        let mut active_client = self.active_websocket_client.lock().unwrap();
        let adoption_was_allowed = revisions.survivor_adoption_allowed();
        let mut next_revisions = revisions.clone();
        let client_revision = client_stamp.map(|revision| revision.logic_revision_id.as_str());
        let adopted_surviving_revision = active_client.is_none()
            && client_stamp
                .is_some_and(|stamp| next_revisions.adopt_surviving_client_revision(stamp));
        let eligible = next_revisions.client_matches_active(client_revision)
            || adopted_surviving_revision
            || (client_stamp.is_none()
                && !next_revisions.has_candidate()
                && next_revisions
                    .prepare_for_web_client(client_revision)
                    .is_none());
        if !eligible || !next_revisions.claim_active_connection(connection_id) {
            return (false, None);
        }
        if adoption_was_allowed {
            if let Err(err) = self.persist_active_restart_snapshot_locked(
                &next_revisions,
                "surviving runtime adoption",
            ) {
                *revisions = next_revisions;
                self.invalidate_restart_snapshot_after_live_install(
                    "surviving runtime adoption",
                    &err,
                );
            } else {
                *revisions = next_revisions;
            }
        } else {
            *revisions = next_revisions;
        }
        if active_client
            .as_ref()
            .is_some_and(|active| active.connection_id == connection_id)
        {
            return (true, None);
        }
        (
            true,
            active_client.replace(ActiveWebsocketClient {
                connection_id,
                addr,
            }),
        )
    }

    fn prepare_for_web_client(
        &self,
        client_logic_revision_id: Option<&str>,
    ) -> Option<PrepareAppRevision> {
        self.revisions
            .lock()
            .unwrap()
            .prepare_for_web_client(client_logic_revision_id)
    }

    fn active_manifest_response(
        &self,
    ) -> Result<Option<pax_designtime::messages::LoadManifestResponse>, String> {
        self.revisions.lock().unwrap().active_snapshot()
    }

    fn subscribe_preview(
        &self,
        id: usize,
        addr: Addr<PrivilegedAgentWebSocket>,
    ) -> Result<Option<pax_designtime::messages::LoadManifestResponse>, String> {
        // Install the subscriber under the same lock as template commits. A
        // late joiner gets a snapshot followed by every subsequent update.
        let revisions = self.revisions.lock().unwrap();
        let snapshot = revisions.active_snapshot()?;
        if snapshot.is_some() {
            self.template_previews.lock().unwrap().insert(id, addr);
        }
        Ok(snapshot)
    }

    /// Persist the proposed coordinator state while the caller owns the live
    /// revision lock. Logic activation treats this snapshot as its commit
    /// record; authoring mutations remain live on failure and invalidate the
    /// stale record instead.
    fn persist_active_restart_snapshot_locked(
        &self,
        revisions: &DebugRevisionCoordinator,
        action: &str,
    ) -> Result<(), String> {
        let Some(manifest_path) = &self.restart_manifest_path else {
            return Ok(());
        };
        let Some(snapshot) = revisions.restart_snapshot() else {
            return Ok(());
        };
        if let Err(err) = publish_restart_manifest_with_retry(manifest_path, &snapshot) {
            return Err(format!(
                "{action} restart snapshot could not be published: {err}"
            ));
        }
        Ok(())
    }

    fn invalidate_restart_snapshot_after_live_install(&self, action: &str, error: &str) {
        let Some(manifest_path) = &self.restart_manifest_path else {
            eprintln!("{action} was installed without a restart snapshot: {error}");
            return;
        };
        let removal = match fs::remove_file(manifest_path) {
            Ok(()) => "the stale restart snapshot was removed".to_string(),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                "no stale restart snapshot remained".to_string()
            }
            Err(remove_err) => match fs::OpenOptions::new()
                .write(true)
                .truncate(true)
                .open(manifest_path)
            {
                Ok(file) => {
                    let _ = file.sync_all();
                    "the stale restart snapshot was truncated".to_string()
                }
                Err(truncate_err) => format!(
                    "the stale restart snapshot could not be removed ({remove_err}) or truncated ({truncate_err})"
                ),
            },
        };
        eprintln!(
            "{action} was installed for live coherence even though persistence failed: {error}; {removal}"
        );
    }

    fn reconcile_restored_pax_sources(&self) {
        let _source_update = self.source_update_lock.lock().unwrap();
        let project_root = self.userland_project_root.lock().unwrap().clone();
        let mut revisions = self.revisions.lock().unwrap();
        let mut next_revisions = revisions.clone();
        let source_paths: BTreeSet<String> = next_revisions
            .active_manifest_clone()
            .into_iter()
            .flat_map(|manifest| manifest.components.into_values())
            .filter_map(|component| component.template)
            .filter_map(|template| template.get_file_path())
            .filter(|path| Path::new(path).extension().and_then(|ext| ext.to_str()) == Some("pax"))
            .map(|path| resolve_restored_pax_source_path(&project_root, &path))
            .map(|path| {
                websocket::normalized_pax_mutation_path(&path.to_string_lossy(), &project_root)
            })
            .collect();
        let mut manifest_changed = false;

        for normalized_path in source_paths {
            let disk_path = PathBuf::from(&normalized_path);
            let content = match fs::read_to_string(&disk_path) {
                Ok(content) => content,
                Err(err) => {
                    eprintln!(
                        "could not reconcile restored Pax source {}: {err}",
                        disk_path.display()
                    );
                    continue;
                }
            };
            let mutation_generation =
                next_revisions.record_pax_source(normalized_path.clone(), content.clone());
            let Some((expected_revision, active_manifest)) =
                next_revisions.active_manifest_snapshot()
            else {
                break;
            };
            let update = match websocket::parse_pax_source_update(
                &active_manifest,
                &disk_path.to_string_lossy(),
                &content,
                &project_root,
            ) {
                Ok(update) => update,
                Err(err) => {
                    eprintln!(
                        "could not parse restored Pax source {}: {err}",
                        disk_path.display()
                    );
                    continue;
                }
            };
            match next_revisions.commit_template_update(
                &expected_revision,
                Some((&normalized_path, mutation_generation)),
                update,
            ) {
                Ok(committed) => {
                    manifest_changed |= committed.revision != expected_revision;
                }
                Err(err) => eprintln!(
                    "restored Pax source {} needs the recovery logic rebuild: {err}",
                    disk_path.display()
                ),
            }
        }

        if manifest_changed {
            let persistence = self.persist_active_restart_snapshot_locked(
                &next_revisions,
                "restored Pax source reconciliation",
            );
            *revisions = next_revisions;
            if let Err(err) = persistence {
                self.invalidate_restart_snapshot_after_live_install(
                    "restored Pax source reconciliation",
                    &err,
                );
            }
        } else {
            // The source journal is still useful to the unconditional recovery
            // build even when the persisted active manifest needed no changes.
            *revisions = next_revisions;
        }
    }

    fn record_activity(&self) {
        self.activity_ms
            .fetch_max(dev_session::now_ms() as u64, Ordering::Relaxed);
    }

    fn install_live_revision_mutation<F>(&self, action: &str, mutation: F) -> Result<(), String>
    where
        F: FnOnce(&mut DebugRevisionCoordinator) -> Result<(), String>,
    {
        let mut revisions = self.revisions.lock().unwrap();
        let mut next_revisions = revisions.clone();
        mutation(&mut next_revisions)?;
        let previews = self.template_previews.lock().unwrap();
        let snapshot = if previews.is_empty() {
            None
        } else {
            next_revisions.active_snapshot()?
        };
        let persistence = self.persist_active_restart_snapshot_locked(&next_revisions, action);
        if next_revisions.active_stamp() != revisions.active_stamp() {
            self.record_activity();
        }
        *revisions = next_revisions;
        if let Some(response) = snapshot {
            for addr in previews.values() {
                addr.do_send(websocket::SendAgentMessage {
                    message: AgentMessage::LoadManifestResponse(response.clone()),
                });
            }
        }
        if let Err(err) = persistence {
            self.invalidate_restart_snapshot_after_live_install(action, &err);
        }
        Ok(())
    }

    fn apply_pax_source_mutation<F>(&self, action: &str, mutation: F) -> Result<(), String>
    where
        F: FnOnce(&mut DebugRevisionCoordinator) -> Result<(), String>,
    {
        if self.pax_hot_reload_enabled() {
            self.install_live_revision_mutation(action, mutation)
        } else {
            let mut scratch = self.revisions.lock().unwrap().clone();
            mutation(&mut scratch)?;
            self.note_pax_restart_required();
            Ok(())
        }
    }

    fn commit_template_update_and_route(
        &self,
        expected_revision: &RevisionStamp,
        source_mutation: Option<(&str, u64)>,
        update: UpdateTemplateRequest,
    ) -> Result<UpdateTemplateRequest, String> {
        self.commit_template_transaction(|revisions| {
            revisions.commit_template_update(expected_revision, source_mutation, update)
        })
    }

    // Source writers can persist an already-validated edit under the same revision lock.
    // Installing the new revision and broadcasting it then have a single ordering for every client.
    fn commit_template_transaction(
        &self,
        prepare: impl FnOnce(&mut DebugRevisionCoordinator) -> Result<UpdateTemplateRequest, String>,
    ) -> Result<UpdateTemplateRequest, String> {
        if !self.pax_hot_reload_enabled() {
            return Err("Pax hot reload is disabled for this session".to_string());
        }
        let mut revisions = self.revisions.lock().unwrap();
        let mut next_revisions = revisions.clone();
        let committed = prepare(&mut next_revisions)?;
        let persistence =
            self.persist_active_restart_snapshot_locked(&next_revisions, "Pax template update");
        if next_revisions.active_stamp() != revisions.active_stamp() {
            self.record_activity();
        }
        *revisions = next_revisions;
        if let Err(err) = persistence {
            self.invalidate_restart_snapshot_after_live_install("Pax template update", &err);
        }
        for preview in self.template_previews.lock().unwrap().values() {
            preview.do_send(websocket::SendAgentMessage {
                message: AgentMessage::UpdateTemplateRequest(Box::new(committed.clone())),
            });
        }
        let active_addr = self
            .active_websocket_client
            .lock()
            .unwrap()
            .as_ref()
            .map(|active| active.addr.clone());
        drop(revisions);

        if let Some(addr) = active_addr {
            addr.do_send(websocket::SendAgentMessage {
                message: AgentMessage::UpdateTemplateRequest(Box::new(committed.clone())),
            });
        }
        Ok(committed)
    }

    #[cfg(test)]
    fn activate_logic_revision(
        &self,
        logic_revision_id: &str,
        activation_owner: usize,
    ) -> Result<ActivationOutcome, String> {
        let mut revisions = self.revisions.lock().unwrap();
        let mut next_revisions = revisions.clone();
        let outcome =
            next_revisions.activate_logic_revision(logic_revision_id, activation_owner)?;
        if let Err(err) =
            self.persist_active_restart_snapshot_locked(&next_revisions, "logic activation")
        {
            if !outcome.already_active {
                return Err(format!("logic activation was not committed: {err}"));
            }
            eprintln!(
                "duplicate logic activation remains committed despite republish failure: {err}"
            );
        }
        *revisions = next_revisions;
        Ok(outcome)
    }

    fn activate_logic_revision_and_promote(
        &self,
        logic_revision_id: &str,
        connection_id: usize,
        addr: Addr<PrivilegedAgentWebSocket>,
    ) -> Result<(ActivationOutcome, bool, Option<ActiveWebsocketClient>), String> {
        let _source_update = self.source_update_lock.lock().unwrap();
        let mut revisions = self.revisions.lock().unwrap();
        let mut next_revisions = revisions.clone();
        let outcome = next_revisions.activate_logic_revision(logic_revision_id, connection_id)?;
        if let Err(err) =
            self.persist_active_restart_snapshot_locked(&next_revisions, "logic activation")
        {
            if !outcome.already_active {
                return Err(format!("logic activation was not committed: {err}"));
            }
            eprintln!(
                "duplicate logic activation remains committed despite republish failure: {err}"
            );
        }
        *revisions = next_revisions;
        let should_promote = outcome.promote_connection
            && revisions.active_connection_matches(logic_revision_id, connection_id);
        if !should_promote {
            return Ok((outcome, false, None));
        }

        let mut active_client = self.active_websocket_client.lock().unwrap();
        if active_client
            .as_ref()
            .is_some_and(|active| active.connection_id == connection_id)
        {
            return Ok((outcome, true, None));
        }
        let previous = active_client.replace(ActiveWebsocketClient {
            connection_id,
            addr,
        });
        Ok((outcome, true, previous))
    }

    fn prepare_logic_activation(
        &self,
        logic_revision_id: &str,
        activation_owner: usize,
    ) -> Result<pax_designtime::messages::LoadManifestResponse, String> {
        let project_root = self.userland_project_root.lock().unwrap().clone();
        self.revisions.lock().unwrap().prepare_logic_activation(
            logic_revision_id,
            activation_owner,
            |manifest, path, contents| {
                websocket::parse_pax_source_update(manifest, path, contents, &project_root)
            },
        )
    }
}

fn publish_restart_manifest_with_retry(
    manifest_path: &Path,
    snapshot: &DebugRestartSnapshot,
) -> Result<(), String> {
    const ATTEMPTS: usize = 3;
    let mut last_error = None;
    for attempt in 1..=ATTEMPTS {
        match publish_restart_manifest(manifest_path, snapshot) {
            Ok(()) => return Ok(()),
            Err(err) => last_error = Some(err),
        }
        if attempt < ATTEMPTS {
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    Err(last_error.unwrap_or_else(|| "restart manifest publication failed".to_string()))
}

fn publish_restart_manifest(
    manifest_path: &Path,
    snapshot: &DebugRestartSnapshot,
) -> Result<(), String> {
    let bytes = serde_json::to_vec(snapshot)
        .map_err(|err| format!("failed to serialize restart manifest: {err}"))?;
    let parent = manifest_path.parent().unwrap_or_else(|| Path::new("."));
    let mut pending = tempfile::NamedTempFile::new_in(parent)
        .map_err(|err| format!("failed to stage restart manifest: {err}"))?;
    pending
        .write_all(&bytes)
        .map_err(|err| format!("failed to write staged restart manifest: {err}"))?;
    pending
        .as_file()
        .sync_all()
        .map_err(|err| format!("failed to flush staged restart manifest: {err}"))?;
    pending
        .persist(manifest_path)
        .map_err(|err| format!("failed to publish restart manifest: {}", err.error))?;
    Ok(())
}

fn resolve_restored_pax_source_path(project_root: &Path, source_path: &str) -> PathBuf {
    let source_path = Path::new(source_path);
    if source_path.is_absolute() {
        return source_path.to_path_buf();
    }
    let project_candidate = project_root.join(source_path);
    if project_candidate.exists() {
        return project_candidate;
    }
    let cwd_candidate = std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::new())
        .join(source_path);
    if cwd_candidate.exists() {
        cwd_candidate
    } else {
        project_candidate
    }
}

fn normalized_watcher_path(path: &Path) -> PathBuf {
    if let Ok(canonical) = fs::canonicalize(path) {
        return canonical;
    }

    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::new())
            .join(path)
    };
    let Some(parent) = absolute.parent() else {
        return absolute;
    };
    let Some(file_name) = absolute.file_name() else {
        return absolute;
    };
    fs::canonicalize(parent)
        .map(|parent| parent.join(file_name))
        .unwrap_or(absolute)
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RestartManifestFile {
    Snapshot(DebugRestartSnapshot),
    Legacy(PaxManifest),
}

pub fn decode_restart_manifest(
    bytes: &[u8],
) -> Result<(PaxManifest, Option<DebugRestartSnapshot>), serde_json::Error> {
    match serde_json::from_slice(bytes)? {
        RestartManifestFile::Snapshot(snapshot) => Ok((snapshot.manifest.clone(), Some(snapshot))),
        RestartManifestFile::Legacy(manifest) => Ok((manifest, None)),
    }
}

pub fn schedule_logic_reload(state: Data<AppState>) {
    if request_logic_reload(&state) {
        std::thread::spawn(move || run_logic_reload_loop(state));
    }
}

fn request_logic_reload(state: &Data<AppState>) -> bool {
    if !state.logic_hot_reload_available() {
        state.note_logic_restart_required();
        return false;
    }
    let candidate_reserved = state.revisions.lock().unwrap().has_reserved_candidate();
    let mut logic_reload = state.logic_reload.lock().unwrap();
    let Some(reload_state) = logic_reload.as_mut() else {
        return false;
    };

    if candidate_reserved {
        reload_state.rebuild_pending = true;
        return false;
    }

    if reload_state.build_in_progress {
        if reload_state.build_started {
            reload_state.rebuild_pending = true;
        }
        return false;
    }

    reload_state.build_in_progress = true;
    reload_state.build_started = false;
    reload_state.rebuild_pending = false;
    true
}

pub(crate) fn resume_deferred_logic_reload(state: Data<AppState>) {
    if !state.logic_hot_reload_available() {
        return;
    }
    if state.revisions.lock().unwrap().has_reserved_candidate() {
        return;
    }
    let mut logic_reload = state.logic_reload.lock().unwrap();
    let Some(reload_state) = logic_reload.as_mut() else {
        return;
    };
    if !reload_state.rebuild_pending || reload_state.build_in_progress {
        return;
    }
    reload_state.rebuild_pending = false;
    reload_state.build_in_progress = true;
    reload_state.build_started = false;
    drop(logic_reload);
    std::thread::spawn(move || run_logic_reload_loop(state));
}

pub fn run_logic_reload_loop(state: Data<AppState>) {
    run_logic_reload_loop_with(state, Duration::from_millis(150), perform_logic_reload);
}

fn run_logic_reload_loop_with<F>(state: Data<AppState>, debounce: Duration, mut perform_reload: F)
where
    F: FnMut(&Data<AppState>, &PathBuf, &LogicReloadConfig) -> Result<(), color_eyre::eyre::Report>,
{
    loop {
        std::thread::sleep(debounce);

        let config = {
            let mut logic_reload = state.logic_reload.lock().unwrap();
            logic_reload.as_mut().map(|reload| {
                reload.build_started = true;
                reload.config.clone()
            })
        };
        let Some(config) = config else {
            return;
        };
        let project_root = state.userland_project_root.lock().unwrap().clone();

        match perform_reload(&state, &project_root, &config) {
            Ok(()) => {}
            Err(err) => {
                eprintln!("failed to reload logic for hot reload: {err}");
            }
        }

        let should_repeat = {
            let candidate_reserved = state.revisions.lock().unwrap().has_reserved_candidate();
            let mut logic_reload = state.logic_reload.lock().unwrap();
            let Some(reload_state) = logic_reload.as_mut() else {
                return;
            };
            if reload_state.rebuild_pending && !candidate_reserved {
                reload_state.rebuild_pending = false;
                reload_state.build_started = false;
                true
            } else {
                reload_state.build_in_progress = false;
                reload_state.build_started = false;
                false
            }
        };

        if !should_repeat {
            break;
        }
    }
}

pub(crate) fn perform_logic_reload(
    state: &Data<AppState>,
    project_root: &PathBuf,
    config: &LogicReloadConfig,
) -> Result<(), color_eyre::eyre::Report> {
    match config {
        LogicReloadConfig::Native(config) => {
            let build_start_mutation_generation =
                state.revisions.lock().unwrap().mutation_generation();
            let build = rebuild_staged_macos_logic_dylib(project_root, &config.session_dir)?;
            let prepare = PrepareAppRevision {
                logic_revision_id: build.build_id,
                execution_mode: DebugLogicExecutionMode::CompiledArtifact,
                artifact: DebugArtifact {
                    kind: "macos-dylib".to_string(),
                    location: build.dylib_path.to_string_lossy().into_owned(),
                },
            };
            stage_logic_candidate_or_defer(
                state,
                build.manifest,
                prepare.clone(),
                ActivationChannel::NativeSession,
                build_start_mutation_generation,
            )?;
            let request_id =
                match enqueue_native_logic_reload_request(state, config, prepare.clone()) {
                    Ok(request_id) => request_id,
                    Err(err) => {
                        state
                            .revisions
                            .lock()
                            .unwrap()
                            .discard_logic_candidate(&prepare.logic_revision_id);
                        return Err(err);
                    }
                };
            if let Err(failure) =
                wait_for_native_logic_reload(state, config, &request_id, &prepare.logic_revision_id)
            {
                if failure.safe_to_discard_candidate {
                    state
                        .revisions
                        .lock()
                        .unwrap()
                        .discard_logic_candidate(&prepare.logic_revision_id);
                }
                return Err(failure.report);
            }
        }
        LogicReloadConfig::Web(config) => {
            let build_start_mutation_generation =
                state.revisions.lock().unwrap().mutation_generation();
            let build = rebuild_staged_web_cartridge(project_root, &config.serve_dir)?;
            let request = PrepareAppRevision {
                logic_revision_id: build.build_id,
                execution_mode: DebugLogicExecutionMode::CompiledArtifact,
                artifact: DebugArtifact {
                    kind: "web-cartridge".to_string(),
                    location: build.extensionless_url,
                },
            };
            stage_logic_candidate_or_defer(
                state,
                build.manifest,
                request.clone(),
                ActivationChannel::WebSocket,
                build_start_mutation_generation,
            )?;
            send_agent_message_to_active_client(state, AgentMessage::PrepareAppRevision(request));
        }
    }
    Ok(())
}

fn stage_logic_candidate_or_defer(
    state: &Data<AppState>,
    manifest: PaxManifest,
    prepare: PrepareAppRevision,
    channel: ActivationChannel,
    build_start_mutation_generation: u64,
) -> Result<(), color_eyre::eyre::Report> {
    let result = state
        .revisions
        .lock()
        .unwrap()
        .stage_logic_candidate_built_after_generation(
            manifest,
            prepare,
            channel,
            build_start_mutation_generation,
        );
    if let Err(err) = result {
        if state.revisions.lock().unwrap().has_reserved_candidate() {
            if let Some(reload) = state.logic_reload.lock().unwrap().as_mut() {
                reload.rebuild_pending = true;
            }
        }
        return Err(color_eyre::eyre::eyre!(err));
    }
    Ok(())
}

pub(crate) fn send_agent_message_to_active_client(state: &Data<AppState>, message: AgentMessage) {
    let active_client = state.active_websocket_client.lock().unwrap().clone();
    if let Some(active_client) = active_client {
        active_client
            .addr
            .do_send(websocket::SendAgentMessage { message });
    }
}

fn enqueue_native_logic_reload_request(
    state: &AppState,
    config: &NativeLogicReloadConfig,
    revision: PrepareAppRevision,
) -> Result<String, color_eyre::eyre::Report> {
    let request_id = format!("reload-logic-{}", state.generate_request_id());
    let request_file_id = request_id.clone();
    write_session_request_json(
        &config.session_dir,
        &request_file_id,
        &DevReloadLogicRequest {
            request_id,
            kind: "reload-logic".to_string(),
            revision,
        },
    )?;
    Ok(request_file_id)
}

struct NativeLogicReloadFailure {
    report: color_eyre::eyre::Report,
    safe_to_discard_candidate: bool,
}

fn wait_for_native_logic_reload(
    state: &AppState,
    config: &NativeLogicReloadConfig,
    request_id: &str,
    logic_revision_id: &str,
) -> Result<(), NativeLogicReloadFailure> {
    const HOST_RESPONSE_TIMEOUT: Duration = Duration::from_secs(30);
    const ACTIVATION_TIMEOUT: Duration = Duration::from_secs(15);
    const POLL_INTERVAL: Duration = Duration::from_millis(50);

    let response_path = config
        .session_dir
        .join("responses")
        .join(format!("{request_id}.json"));
    let request_path = config
        .session_dir
        .join("requests")
        .join(format!("{request_id}.json"));
    let response_deadline = Instant::now() + HOST_RESPONSE_TIMEOUT;
    let response = loop {
        if response_path.exists() {
            let bytes = fs::read(&response_path).map_err(|err| NativeLogicReloadFailure {
                report: err.into(),
                safe_to_discard_candidate: false,
            })?;
            let response: DevReloadLogicResponse =
                serde_json::from_slice(&bytes).map_err(|err| NativeLogicReloadFailure {
                    report: err.into(),
                    safe_to_discard_candidate: false,
                })?;
            let _ = fs::remove_file(&response_path);
            break response;
        }
        if Instant::now() >= response_deadline && request_path.exists() {
            // Only an unclaimed inbox request has a safe timeout. Once Swift
            // removes the request it may enter irreversible final commit, so
            // keep waiting for its post-swap response without a deadline.
            let safe_to_discard_candidate = true;
            if request_path.exists() {
                let _ = fs::remove_file(&request_path);
            }
            return Err(NativeLogicReloadFailure {
                report: color_eyre::eyre::eyre!(
                    "timed out waiting for the native host to load logic revision {logic_revision_id}"
                ),
                safe_to_discard_candidate,
            });
        }
        std::thread::sleep(POLL_INTERVAL);
    };

    if response.request_id != request_id {
        return Err(NativeLogicReloadFailure {
            report: color_eyre::eyre::eyre!(
                "native host replied to {request_id} with mismatched request id {}",
                response.request_id
            ),
            safe_to_discard_candidate: false,
        });
    }
    if response.logic_revision_id.as_deref() != Some(logic_revision_id) {
        return Err(NativeLogicReloadFailure {
            report: color_eyre::eyre::eyre!(
                "native host replied to {request_id} with mismatched logic revision {:?}",
                response.logic_revision_id
            ),
            safe_to_discard_candidate: false,
        });
    }
    if response.status != "ok" {
        return Err(NativeLogicReloadFailure {
            report: color_eyre::eyre::eyre!(
                "native host rejected logic revision {logic_revision_id}: {}",
                response.error.as_deref().unwrap_or("unknown error")
            ),
            // Swift reports an error only after abandoning the candidate and
            // resuming the previous engine.
            safe_to_discard_candidate: true,
        });
    }

    // The host writes its success response after asking the new engine to
    // activate. Wait for the websocket acknowledgement before permitting a
    // later build to supersede the sole coordinator candidate.
    let activation_deadline = Instant::now() + ACTIVATION_TIMEOUT;
    loop {
        if state
            .revisions
            .lock()
            .unwrap()
            .is_active_logic_revision(logic_revision_id)
        {
            return Ok(());
        }
        if Instant::now() >= activation_deadline {
            return Err(NativeLogicReloadFailure {
                report: color_eyre::eyre::eyre!(
                    "native host loaded logic revision {logic_revision_id}, but its activation acknowledgement did not arrive"
                ),
                safe_to_discard_candidate: false,
            });
        }
        std::thread::sleep(POLL_INTERVAL);
    }
}

#[get("/_pax/instances")]
async fn project_instances(state: Data<AppState>) -> HttpResponse {
    let peers = state.peers.lock().unwrap();
    HttpResponse::Ok().json(peers.values().map(|peer| &peer.instance).collect::<Vec<_>>())
}

#[get("/_pax/server-id")]
async fn project_server_id(state: web::Data<AppState>) -> HttpResponse {
    match state.dev_session.lock().unwrap().as_ref() {
        Some(session) => HttpResponse::Ok()
            .insert_header((
                dev_session::ACTIVITY_HEADER,
                state.activity_ms.load(Ordering::Relaxed).to_string(),
            ))
            .body(session.session_id.clone()),
        None => HttpResponse::NotFound().finish(),
    }
}

#[get("/ws")]
pub async fn web_socket(
    req: HttpRequest,
    stream: web::Payload,
    state: web::Data<AppState>,
) -> impl Responder {
    let mut socket = PrivilegedAgentWebSocket::new(state.clone());
    let params = web::Query::<HashMap<String, String>>::from_query(req.query_string())
        .unwrap_or_else(|_| web::Query(HashMap::new()));
    let local = req.peer_addr().is_some_and(|addr| addr.ip().is_loopback());
    let managed_remote = state.managed.is_some() && !local;
    let target = params.get("target").map(String::as_str);
    let mobile = target
        .filter(|target| matches!(*target, "ios" | "ipados"));
    let desktop = target.filter(|target| matches!(*target, "linux" | "windows"));
    let instance = params.get("instance").filter(|id| {
        if desktop.is_some() {
            return id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit());
        }
        !id.is_empty() && id.len() <= 100
            && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
    });
    if managed_remote || mobile.is_some() {
        let authorized = state.managed.as_ref()
            .is_some_and(|server| server.accepts_mobile_key(params.get("key")));
        if mobile.is_none() || instance.is_none() || !authorized || !params.contains_key("preview") {
            return Ok(HttpResponse::Forbidden().finish());
        }
    }
    if desktop.is_some() && (!local || instance.is_none() || !params.contains_key("preview")) {
        return Ok(HttpResponse::Forbidden().finish());
    }
    if let Some(id) = params.get("preview") {
        let current = state.dev_session.lock().unwrap();
        if !current.as_ref().is_some_and(|session| &session.session_id == id) {
            return Ok(HttpResponse::Conflict().body("The requested project server has ended"));
        }
        // Local desktop chassis handle inspection and capture on this same
        // socket. Other native previews use a separate mailbox or only subscribe.
        if desktop.is_none() {
            socket.subscribe_only();
        }
        socket.native_session = instance.cloned();
        socket.preview_target = mobile.or(desktop).map(str::to_owned);
    }
    ws::WsResponseBuilder::new(socket, &req, stream)
        .frame_size(2_000_000)
        .start()
}

#[allow(unused_assignments)]
/// Starts a debug design server with independently selectable Pax and logic
/// hot-reload lanes.
///
/// [`HotReloadMode::Off`] keeps websocket-backed inspection available while
/// preventing source changes from updating the mounted app.
pub fn start_server(
    static_file_path: &str,
    src_folder_to_watch: &str,
    manifest: PaxManifest,
    requested_port: Option<u16>,
    ready_file: Option<PathBuf>,
    show_address_log: bool,
    dev_session: Option<DevSession>,
    logic_reload: Option<LogicReloadConfig>,
    hot_reload: HotReloadMode,
    restart_snapshot: Option<DebugRestartSnapshot>,
    restart_manifest_path: Option<PathBuf>,
) -> std::io::Result<()> {
    start_server_with_ready_callback(
        static_file_path,
        src_folder_to_watch,
        manifest,
        requested_port,
        ready_file,
        show_address_log,
        dev_session,
        logic_reload,
        hot_reload,
        restart_snapshot,
        restart_manifest_path,
        None,
    )
}

pub(crate) fn start_server_with_ready_callback(
    static_file_path: &str,
    src_folder_to_watch: &str,
    manifest: PaxManifest,
    requested_port: Option<u16>,
    ready_file: Option<PathBuf>,
    show_address_log: bool,
    dev_session: Option<DevSession>,
    logic_reload: Option<LogicReloadConfig>,
    hot_reload: HotReloadMode,
    restart_snapshot: Option<DebugRestartSnapshot>,
    restart_manifest_path: Option<PathBuf>,
    ready_callback: Option<Box<dyn FnOnce() + Send>>,
) -> std::io::Result<()> {
    serve(
        static_file_path,
        src_folder_to_watch,
        manifest,
        requested_port,
        ready_file,
        show_address_log,
        dev_session,
        logic_reload,
        hot_reload,
        restart_snapshot,
        restart_manifest_path,
        ready_callback,
        None,
    )
}

fn serve(
    static_file_path: &str,
    src_folder_to_watch: &str,
    manifest: PaxManifest,
    requested_port: Option<u16>,
    ready_file: Option<PathBuf>,
    show_address_log: bool,
    dev_session: Option<DevSession>,
    logic_reload: Option<LogicReloadConfig>,
    hot_reload: HotReloadMode,
    restart_snapshot: Option<DebugRestartSnapshot>,
    restart_manifest_path: Option<PathBuf>,
    ready_callback: Option<Box<dyn FnOnce() + Send>>,
    managed: Option<project::Managed>,
) -> std::io::Result<()> {
    // Initialize logging
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("actix_web=info"))
        .format(|buf, record| writeln!(buf, "{} 🍱 Served {}", *PAX_BADGE, record.args()))
        .try_init()
        .ok();

    let app_ready_marker = ready_file.as_deref().and_then(prepare_app_ready_marker);
    let mut initial_state = AppState::new(
        PathBuf::from(static_file_path),
        PathBuf::from_str(src_folder_to_watch).unwrap(),
        manifest,
        dev_session,
        logic_reload,
        hot_reload,
        restart_snapshot,
        restart_manifest_path,
    )
    .map_err(std::io::Error::other)?;
    initial_state.managed = managed;
    initial_state.set_app_ready_marker(app_ready_marker);
    let fs_path = initial_state.serve_dir.lock().unwrap().clone();
    let public_dir = existing_project_public_dir(Path::new(src_folder_to_watch));
    let server_owned_prefixes = crate::project_metadata::load_web_server_owned_prefixes(&fs_path)?;
    let state = Data::new(initial_state);
    let _watcher =
        setup_file_watcher(state.clone(), src_folder_to_watch).map_err(std::io::Error::other)?;
    if state.take_startup_recovery_rebuild() {
        // Source reconciliation above preserves ABI-compatible edits made while
        // the server was down. One unconditional rebuild recovers Rust edits,
        // incompatible Pax changes, and a crash after a frozen preflight.
        schedule_logic_reload(state.clone());
    }

    // Create a Runtime
    let mut ready_callback = ready_callback;
    let runtime = actix_web::rt::System::new().block_on(async {
        // Only a workstation that launches physical devices needs its managed
        // project server on the LAN. Direct foreground servers keep their
        // existing bind policy.
        let mobile_previews =
            state.managed.is_some() && crate::RunTarget::iOS.supports_managed_preview();
        let bind_host = if state.managed.is_some() && !mobile_previews {
            LOOPBACK_HOST
        } else {
            DEFAULT_BIND_HOST
        };
        let listener = TcpListener::bind((bind_host, requested_port.unwrap_or(0)))?;
        let port = listener.local_addr()?.port();
        let _authoring_grant = dev_session::global_dev_dir()
            .map_err(std::io::Error::other)
            .and_then(|registry| state.authoring.lock().unwrap().publish(
                &registry, &state.userland_project_root.lock().unwrap(), port,
            ))
            .inspect_err(|err| log::warn!("property editing unavailable: {err}"))
            .ok();
        let mut project_registration = None;
        if let Some(session) = state.dev_session.lock().unwrap().as_mut() {
            session.design_server_addr = Some(format!("ws://{LOOPBACK_HOST}:{port}"));
            session.location = Some(format!("http://{LOOPBACK_HOST}:{port}"));
            session.last_seen_ms = dev_session::now_ms();
            if let (Some(root), Some(manifest)) = (
                &session.project_root,
                state.revisions.lock().unwrap().active_manifest_clone(),
            ) {
                let descriptor = dev_session::ProjectServer {
                    activity_ms: None,
                    id: session.session_id.clone(),
                    project_root: root.canonicalize()?,
                    port,
                    cartridge_abi: dev_session::cartridge_abi(&manifest)
                        .map_err(std::io::Error::other)?,
                    template_reload: hot_reload.reloads_pax(),
                    provides_instances: true,
                    mobile_previews,
                    builds: state
                        .managed
                        .as_ref()
                        .map(|m| m.builds())
                        .unwrap_or_default(),
                    instances: Vec::new(),
                    launch_id: std::env::var("PAX_DEV_SERVER_LAUNCH_ID").ok(),
                };
                project_registration = Some(
                    dev_session::ProjectServerRegistration::publish(&descriptor)
                        .map_err(std::io::Error::other)?,
                );
                if let Some(managed) = &state.managed {
                    managed.start(state.clone(), descriptor);
                }
            }
        }

        println!(
            "{} 🗂️  Serving static files from {}",
            *PAX_BADGE,
            &fs_path.to_str().unwrap()
        );
        if show_address_log {
            let address_msg = display_address_links(port);
            let server_running_at_msg = format!("Server running at {}", address_msg).bold();
            println!("{} 📠 {}", *PAX_BADGE, server_running_at_msg);
        }

        if let Some(ready_file) = ready_file {
            if let Some(parent) = ready_file.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&ready_file, format!("ws://{LOOPBACK_HOST}:{port}"))?;
        }

        let server = HttpServer::new(move || {
            let managed = state.managed.is_some();
            App::new()
                .wrap_fn(move |req, service| {
                    use actix_web::dev::Service;
                    use futures_util::future::Either;
                    let local = req.peer_addr().is_some_and(|addr| addr.ip().is_loopback());
                    if managed && !local && req.path() != "/ws" {
                        let response = req.into_response(HttpResponse::Forbidden().finish());
                        Either::Left(std::future::ready(Ok(response)))
                    } else {
                        Either::Right(service.call(req))
                    }
                })
                .wrap(
                    Logger::new("| %s | %U")
                        .exclude("/_pax/server-id")
                        .exclude("/_pax/instances"),
                )
                .app_data(state.clone())
                .route(
                    pax_message::default_authoring::ENDPOINT,
                    web::post().to(defaults::handle),
                )
                .route(pax_message::authoring::ENDPOINT, web::post().to(authoring::handle))
                .route(
                    pax_message::authoring::CHECK_PREVIEW_ENDPOINT,
                    web::post().to(project::check_preview),
                )
                .service(project_instances)
                .service(project_server_id)
                .service(web_socket)
                .configure(|cfg| {
                    if let Some(managed) = state.managed.clone() {
                        project::files(cfg, managed, public_dir.clone());
                    } else {
                        cfg.service(static_files_service(
                            fs_path.clone(),
                            public_dir.clone(),
                            server_owned_prefixes.clone(),
                        ));
                    }
                })
        })
        .listen(listener)?
        .workers(2);

        let server = server.run();
        if let Some(ready_callback) = ready_callback.take() {
            ready_callback();
        }
        let result = server.await;
        drop(project_registration);
        result
    });

    runtime
}

pub enum FileContent {
    Pax(String),
    Rust(String),
}

struct WatcherFileChanged {
    pub contents: FileContent,
    pub path: String,
}

pub fn setup_file_watcher(state: Data<AppState>, path: &str) -> Result<RecommendedWatcher, Error> {
    let mut roots = vec![PathBuf::from(path).canonicalize().map_err(Error::io)?];
    if Path::new(path).join("Cargo.toml").exists() {
        let layout = crate::project_layout::ProjectLayout::resolve(Path::new(path))
            .map_err(|error| Error::generic(&error.to_string()))?;
        roots.push(layout.cartridge_dir);
    }
    // Templates keep their real source paths in the rich manifest, including
    // components reused from another package. Watch those directories too.
    if let Some(manifest) = state.revisions.lock().unwrap().active_manifest_clone() {
        roots.extend(manifest.components.values().filter_map(|component| {
            component
                .template
                .as_ref()?
                .get_file_path()
                .map(PathBuf::from)?
                .parent()
                .map(Path::to_path_buf)
        }));
        roots.extend(manifest.assets_dirs.iter().map(PathBuf::from));
    }
    let roots = minimal_watch_roots(roots);
    let mut watcher = RecommendedWatcher::new(
        move |res: Result<Event, Error>| match res {
            Ok(e) => {
                if matches!(e.kind, EventKind::Remove(_)) {
                    if let Some(managed) = &state.managed {
                        if e.paths.iter().any(|path| {
                            !should_ignore_watcher_path(path) && managed.watches_markdown(path)
                        }) {
                            managed.invalidate();
                        }
                    }
                    return;
                }
                if !matches!(e.kind, EventKind::Modify(_) | EventKind::Create(_)) {
                    return;
                }
                for path in e.paths {
                    if should_ignore_watcher_path(&path) {
                        continue;
                    }
                    let Some(is_pax) = watcher_source_kind(&path) else {
                        if let Some(managed) = &state.managed {
                            if managed.watches_markdown(&path) {
                                managed.invalidate();
                            }
                        }
                        send_project_file_changed_notification(&state);
                        continue;
                    };
                    let change = {
                        // Server-authored writes own this barrier until their exact
                        // path/content echo has been registered. External writes use
                        // the same barrier as parsing and revision commit.
                        let _source_update = state.source_update_lock.lock().unwrap();
                        let contents = match fs::read_to_string(&path) {
                            Ok(contents) => contents,
                            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                            Err(err) => {
                                eprintln!("failed to read changed file {}: {err}", path.display());
                                continue;
                            }
                        };
                        if !state.should_process_watcher_contents(&path, &contents) {
                            continue;
                        }
                        WatcherFileChanged {
                            contents: if is_pax {
                                FileContent::Pax(contents)
                            } else {
                                FileContent::Rust(contents)
                            },
                            path: path.to_string_lossy().into_owned(),
                        }
                    };
                    handle_watcher_file_changed(state.clone(), change);
                }
            }
            Err(e) => {
                println!("File system watch error: {:?}", e);
            }
        },
        Default::default(),
    )?;
    for root in roots {
        watcher.watch(&root, RecursiveMode::Recursive)?;
    }
    Ok(watcher)
}

fn minimal_watch_roots(roots: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut roots = roots
        .into_iter()
        .filter_map(|root| root.canonicalize().ok())
        .collect::<Vec<_>>();
    roots.sort_by_key(|root| root.components().count());
    let mut selected: Vec<PathBuf> = Vec::new();
    for root in roots {
        if !selected.iter().any(|parent| root.starts_with(parent)) {
            selected.push(root);
        }
    }
    selected
}

#[test]
fn sibling_ui_watch_roots_are_preserved_without_duplicate_recursive_watches() {
    let workspace = tempfile::tempdir().unwrap();
    let host = workspace.path().join("host");
    let ui = workspace.path().join("ui");
    let templates = ui.join("src");
    fs::create_dir_all(&host).unwrap();
    fs::create_dir_all(&templates).unwrap();
    let roots = minimal_watch_roots(vec![host.clone(), ui.clone(), templates, host.clone()]);
    assert_eq!(roots.len(), 2);
    assert!(roots.contains(&host.canonicalize().unwrap()));
    assert!(roots.contains(&ui.canonicalize().unwrap()));
}

fn handle_watcher_file_changed(state: Data<AppState>, change: WatcherFileChanged) {
    let WatcherFileChanged { contents, path } = change;
    println!("File changed: {path:?}");

    match contents {
        FileContent::Pax(content) => {
            if !state.pax_hot_reload_enabled() {
                state.note_pax_restart_required();
                send_project_file_changed_notification(&state);
                return;
            }
            if let Some(managed) = &state.managed {
                if managed.template_requires_build(Path::new(&path)) {
                    managed.invalidate();
                    send_project_file_changed_notification(&state);
                    return;
                }
            }
            match websocket::apply_pax_source_update(&state, &path, &content) {
                Ok(()) => {}
                Err(err) => {
                    if let Some(managed) = &state.managed {
                        managed.reject_template(&state, &err);
                        if websocket::update_requires_logic_reload(&err) {
                            managed.invalidate();
                        }
                    } else if websocket::update_requires_logic_reload(&err) {
                        schedule_logic_reload(state.clone());
                    }
                    eprintln!("ignoring invalid Pax watcher update for {path}: {err}");
                }
            }
        }
        FileContent::Rust(_) => {
            if let Some(managed) = &state.managed {
                managed.invalidate();
            } else {
                schedule_logic_reload(state.clone());
            }
        }
    }

    send_project_file_changed_notification(&state);
}

fn send_project_file_changed_notification(state: &Data<AppState>) {
    send_agent_message_to_active_client(
        state,
        AgentMessage::ProjectFileChangedNotification(
            pax_designtime::messages::FileChangedNotification {},
        ),
    );
}

fn should_ignore_watcher_path(path: &Path) -> bool {
    let ignored_directory = path.components().any(|component| {
        let component = component.as_os_str();
        component == ".pax" || component == "target"
    });
    let transient_file = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.ends_with('~') || name.starts_with(".#"));
    ignored_directory || transient_file
}

fn watcher_source_kind(path: &Path) -> Option<bool> {
    if should_ignore_watcher_path(path) {
        return None;
    }
    match path.extension().and_then(|extension| extension.to_str()) {
        Some("pax") => Some(true),
        Some("rs") => Some(false),
        _ => None,
    }
}

#[get("/ai")]
async fn ai_page() -> Result<HttpResponse> {
    let html_content = fs::read_to_string("static/ai_chat.html")?;
    Ok(HttpResponse::Ok()
        .content_type("text/html")
        .body(html_content))
}

#[derive(Deserialize)]
#[allow(dead_code)]
struct AiMessage {
    message: String,
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;
    use super::revision::DebugRevisionCoordinator;
    use super::{
        decode_restart_manifest, handle_watcher_file_changed, request_logic_reload,
        run_logic_reload_loop_with, static_files_service, watcher_source_kind, ActivationChannel,
        AppState, FileContent, HotReloadMode, LogicReloadConfig, NativeLogicReloadConfig,
        WatcherFileChanged, WebLogicReloadConfig,
    };
    use actix_web::http::{header, StatusCode};
    use actix_web::{test as actix_test, web::Data, App};
    use pax_designtime::messages::{
        DebugArtifact, DebugLogicExecutionMode, PrepareAppRevision, RevisionStamp,
    };
    use pax_manifest::{
        ComponentDefinition, ComponentTemplate, PaxManifest, SettingsBlockElement, TypeId,
    };
    use std::collections::{BTreeMap, HashMap};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::Duration;
    use tempfile::tempdir;

    #[actix_web::test]
    async fn local_desktop_previews_publish_revision_and_route_inspection_by_receipt() {
        use crate::dev_session::{
            DevInspectTreeRequest, DevInspectTreeResponse, DevLookRequest, DevLookResponse,
            DevSession,
        };
        use awc::ws::{Frame, Message};
        use futures_util::{SinkExt, StreamExt};
        use pax_designtime::messages::{
            AgentMessage, DevClientInspectTreeResponse, DevClientRequest, DevClientResponse,
            LoadManifestRequest,
        };

        async fn response<T: serde::de::DeserializeOwned>(path: PathBuf) -> T {
            actix_web::rt::time::timeout(Duration::from_secs(3), async {
                loop {
                    if let Ok(bytes) = fs::read(&path) {
                        break serde_json::from_slice(&bytes).unwrap();
                    }
                    actix_web::rt::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .unwrap()
        }

        let project = tempdir().unwrap();
        let session = crate::building::web::prepare_web_dev_session(
            project.path(),
            &project.path().join(".pax"),
        )
        .unwrap();
        let id = session.session_id.clone();
        let manifest = watcher_manifest();
        let abi = crate::dev_session::cartridge_abi(&manifest).unwrap();
        let state = Data::new(
            AppState::new(
                project.path().to_owned(),
                project.path().to_owned(),
                manifest,
                Some(session),
                None,
                HotReloadMode::Pax,
                None,
                None,
            )
            .unwrap(),
        );
        let mut server = ::actix_test::start(move || {
            App::new()
                .app_data(state.clone())
                .service(super::web_socket)
                .service(super::project_instances)
        });
        for target in ["linux", "windows"] {
            let instance = format!("{:032x}", rand::random::<u128>());
            let mut socket = server
                .ws_at(&format!(
                    "/ws?preview={id}&instance={instance}&target={target}"
                ))
                .await
                .unwrap();
            for message in [
                AgentMessage::RuntimeHello {
                    runtime: "a".repeat(32),
                    cartridge_abi: abi.clone(),
                    capabilities: vec![
                        "inspect".into(),
                        // Pre-port native runtimes advertised unimplemented screenshot support.
                        "capture".into(),
                        "template_reload".into(),
                    ],
                },
                AgentMessage::LoadManifestRequest(LoadManifestRequest {
                    active_revision: None,
                }),
            ] {
                socket
                    .send(Message::Binary(rmp_serde::to_vec(&message).unwrap().into()))
                    .await
                    .unwrap();
            }
            let frame = actix_web::rt::time::timeout(Duration::from_secs(3), socket.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            let Frame::Binary(bytes) = frame else {
                panic!("expected revision snapshot")
            };
            let AgentMessage::LoadManifestResponse(snapshot) =
                rmp_serde::from_slice(&bytes).unwrap()
            else {
                panic!("expected revision snapshot")
            };
            let applied = AgentMessage::TemplateResult {
                revision: snapshot.revision.clone(),
                error: None,
            };
            socket
                .send(Message::Binary(rmp_serde::to_vec(&applied).unwrap().into()))
                .await
                .unwrap();
            actix_web::rt::time::timeout(Duration::from_secs(3), async {
                loop {
                    let peers: Vec<crate::dev_session::RuntimeInstance> = server
                        .get("/_pax/instances")
                        .send()
                        .await
                        .unwrap()
                        .json()
                        .await
                        .unwrap();
                    if let Some(peer) = peers
                        .iter()
                        .find(|peer| peer.id == instance && peer.applied.is_some())
                    {
                        assert_eq!(peer.target, target);
                        assert_eq!(peer.applied.as_ref(), Some(&snapshot.revision));
                        assert_eq!(peer.capabilities, ["inspect", "template_reload"]);
                        break;
                    }
                    actix_web::rt::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .unwrap();
            let registry = crate::dev_session::global_session_registry_file(&instance).unwrap();
            let mounted: DevSession =
                serde_json::from_slice(&fs::read(&registry).unwrap()).unwrap();
            assert_eq!(mounted.platform, target);
            assert_eq!(mounted.session_id, instance);
            let mailbox = mounted.session_dir.unwrap();
            let request = DevInspectTreeRequest {
                request_id: "inspect".into(),
                kind: "inspect-tree".into(),
                max_depth: Some(2),
            };
            fs::write(
                mailbox.join("requests/inspect.json"),
                serde_json::to_vec(&request).unwrap(),
            )
            .unwrap();
            let frame = actix_web::rt::time::timeout(Duration::from_secs(3), socket.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            let Frame::Binary(bytes) = frame else {
                panic!("expected inspect request")
            };
            let AgentMessage::DevClientRequest(DevClientRequest::InspectTree(request)) =
                rmp_serde::from_slice(&bytes).unwrap()
            else {
                panic!("expected inspect request")
            };
            assert_eq!(request.max_depth, Some(2));
            let reply = AgentMessage::DevClientResponse(DevClientResponse::InspectTree(
                DevClientInspectTreeResponse {
                    request_id: request.request_id,
                    status: "ok".into(),
                    node_count: Some(1),
                    tree_json: Some(target.into()),
                    error: None,
                },
            ));
            socket
                .send(Message::Binary(
                    rmp_serde::to_vec(&reply).unwrap().into(),
                ))
                .await
                .unwrap();
            let delivered: DevInspectTreeResponse =
                response(mailbox.join("responses/inspect.json")).await;
            assert_eq!(delivered.tree_json.as_deref(), Some(target));
            for (kind, feature) in [
                ("look", "screenshot capture"),
                ("thumbnail", "project thumbnails"),
            ] {
                let request = DevLookRequest {
                    request_id: kind.into(),
                    kind: kind.into(),
                    output_dir: mailbox.join("captures"),
                    scale: 1.0,
                    period_ms: 0,
                    duration_ms: 0,
                    format: "png".into(),
                    quality: None,
                    thumbnail_expires_at_ms: None,
                };
                fs::write(
                    mailbox.join(format!("requests/{kind}.json")),
                    serde_json::to_vec(&request).unwrap(),
                )
                .unwrap();
                let rejected: DevLookResponse =
                    response(mailbox.join(format!("responses/{kind}.json"))).await;
                assert_eq!(rejected.status, "error");
                assert_eq!(
                    rejected.error.unwrap(),
                    format!("The {target} preview does not support {feature}.")
                );
                assert!(rejected.captures.is_empty());
            }
            socket.send(Message::Close(None)).await.unwrap();
            actix_web::rt::time::timeout(Duration::from_secs(3), async {
                while registry.exists() {
                    actix_web::rt::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .unwrap();
        }
        for query in [
            "target=linux",
            "target=windows&instance=invalid",
            "target=ios&instance=unpaired",
        ] {
            let response = server
                .get(format!("/ws?preview={id}&{query}"))
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::FORBIDDEN);
        }
        server.stop().await;
    }

    pub(super) fn watcher_manifest() -> PaxManifest {
        let example_type_id = TypeId::build_singleton("crate::Example", Some("Example"));
        let group_type_id = TypeId::build_singleton("Group", Some("Group"));
        let mut components = BTreeMap::new();
        components.insert(
            example_type_id.clone(),
            ComponentDefinition {
                has_root_initializer: false,
                defaults: Vec::new(),
                default_source: None,
                document: None,
                type_id: example_type_id.clone(),
                is_main_component: true,
                is_primitive: false,
                is_struct_only_component: false,
                module_path: "crate".to_string(),
                primitive_instance_import_path: None,
                template: Some(ComponentTemplate::new(
                    example_type_id.clone(),
                    Some("src/lib.pax".to_string()),
                )),
                settings: Some(vec![]),
                timelines: vec![],
                camera: None,
                route_branch: None,
            },
        );
        components.insert(
            group_type_id.clone(),
            ComponentDefinition {
                has_root_initializer: false,
                defaults: Vec::new(),
                default_source: None,
                document: None,
                type_id: group_type_id,
                is_main_component: false,
                is_primitive: true,
                is_struct_only_component: false,
                module_path: "pax_kit".to_string(),
                primitive_instance_import_path: None,
                template: None,
                settings: None,
                timelines: vec![],
                camera: None,
                route_branch: None,
            },
        );
        PaxManifest {
            components,
            main_component_type_id: example_type_id,
            type_table: HashMap::new(),
            assets_dirs: vec![],
            engine_import_path: "pax_kit".to_string(),
        }
    }

    #[test]
    fn app_ready_marker_is_created_once_without_truncating() {
        let dir = tempdir().unwrap();
        let marker = dir.path().join("app-ready");
        let state = AppState::new_empty();
        state.set_app_ready_marker(Some(marker.clone()));

        state.mark_app_ready();
        assert!(marker.exists());

        fs::write(&marker, b"already-ready").unwrap();
        state.mark_app_ready();
        assert_eq!(fs::read(&marker).unwrap(), b"already-ready");
    }

    #[test]
    fn pax_watcher_commits_revision_without_an_active_websocket() {
        let dir = tempdir().unwrap();
        let source_path = dir.path().join("src/lib.pax");
        fs::create_dir_all(source_path.parent().unwrap()).unwrap();
        fs::write(&source_path, "<Group />").unwrap();
        let state = Data::new(
            AppState::new(
                PathBuf::new(),
                dir.path().to_path_buf(),
                watcher_manifest(),
                None,
                None,
                HotReloadMode::All,
                None,
                None,
            )
            .unwrap(),
        );
        assert!(state.active_websocket_client.lock().unwrap().is_none());
        let initial_stamp = state.revisions.lock().unwrap().active_stamp().unwrap();

        state.activity_ms.store(0, Ordering::Relaxed);
        handle_watcher_file_changed(
            state.clone(),
            WatcherFileChanged {
                contents: FileContent::Pax("<Group />".to_string()),
                path: source_path.to_string_lossy().into_owned(),
            },
        );

        let revisions = state.revisions.lock().unwrap();
        assert!(state.activity_ms.load(Ordering::Relaxed) > 0);
        let updated_stamp = revisions.active_stamp().unwrap();
        assert_eq!(
            updated_stamp.logic_revision_id,
            initial_stamp.logic_revision_id
        );
        assert_eq!(updated_stamp.template_version, 1);
        let manifest = revisions.active_manifest().unwrap();
        assert_eq!(
            manifest
                .components
                .get(&manifest.main_component_type_id)
                .unwrap()
                .template
                .as_ref()
                .unwrap()
                .get_nodes()
                .len(),
            1
        );
    }

    #[test]
    fn rust_watcher_queues_logic_rebuild_without_an_active_websocket() {
        let state = Data::new(
            AppState::new(
                PathBuf::new(),
                PathBuf::new(),
                watcher_manifest(),
                None,
                Some(LogicReloadConfig::Web(WebLogicReloadConfig {
                    serve_dir: PathBuf::new(),
                })),
                HotReloadMode::All,
                None,
                None,
            )
            .unwrap(),
        );
        assert!(state.active_websocket_client.lock().unwrap().is_none());
        {
            let mut logic_reload = state.logic_reload.lock().unwrap();
            let logic_reload = logic_reload.as_mut().unwrap();
            logic_reload.build_in_progress = true;
            logic_reload.build_started = true;
        }

        handle_watcher_file_changed(
            state.clone(),
            WatcherFileChanged {
                contents: FileContent::Rust("pub struct Changed;".to_string()),
                path: "src/lib.rs".to_string(),
            },
        );

        let logic_reload = state.logic_reload.lock().unwrap();
        let logic_reload = logic_reload.as_ref().unwrap();
        assert!(logic_reload.build_in_progress);
        assert!(logic_reload.rebuild_pending);
    }

    #[test]
    fn logic_events_during_debounce_do_not_queue_a_duplicate_build() {
        let state = Data::new(
            AppState::new(
                PathBuf::new(),
                PathBuf::new(),
                watcher_manifest(),
                None,
                Some(LogicReloadConfig::Web(WebLogicReloadConfig {
                    serve_dir: PathBuf::new(),
                })),
                HotReloadMode::All,
                None,
                None,
            )
            .unwrap(),
        );
        {
            let mut logic_reload = state.logic_reload.lock().unwrap();
            let logic_reload = logic_reload.as_mut().unwrap();
            logic_reload.build_in_progress = true;
            logic_reload.build_started = false;
        }

        handle_watcher_file_changed(
            state.clone(),
            WatcherFileChanged {
                contents: FileContent::Rust("pub struct Latest;".to_string()),
                path: "src/lib.rs".to_string(),
            },
        );

        let logic_reload = state.logic_reload.lock().unwrap();
        let logic_reload = logic_reload.as_ref().unwrap();
        assert!(logic_reload.build_in_progress);
        assert!(!logic_reload.build_started);
        assert!(!logic_reload.rebuild_pending);
    }

    #[test]
    fn watcher_filters_transient_files_and_duplicate_contents() {
        assert_eq!(watcher_source_kind(Path::new("src/lib.pax")), Some(true));
        assert_eq!(watcher_source_kind(Path::new("src/lib.rs")), Some(false));
        assert_eq!(watcher_source_kind(Path::new("src/lib.pax~")), None);
        assert_eq!(watcher_source_kind(Path::new("src/.#lib.pax")), None);
        assert_eq!(watcher_source_kind(Path::new("src/lib.pax.swp")), None);
        assert_eq!(watcher_source_kind(Path::new("target/lib.rs")), None);

        let dir = tempdir().unwrap();
        let source_path = dir.path().join("src/lib.pax");
        fs::create_dir_all(source_path.parent().unwrap()).unwrap();
        let state = AppState::new_empty();

        state.expect_watcher_write(&source_path, "server-authored");
        assert!(!state.should_process_watcher_contents(&source_path, "server-authored"));
        assert!(!state.should_process_watcher_contents(&source_path, "server-authored"));
        assert!(state.should_process_watcher_contents(&source_path, "external edit"));
        assert!(!state.should_process_watcher_contents(&source_path, "external edit"));
        assert!(state.should_process_watcher_contents(&source_path, "next external edit"));
    }

    #[test]
    fn failed_logic_build_preserves_active_revision_and_next_success_can_activate() {
        let state = Data::new(
            AppState::new(
                PathBuf::new(),
                PathBuf::new(),
                watcher_manifest(),
                None,
                Some(LogicReloadConfig::Web(WebLogicReloadConfig {
                    serve_dir: PathBuf::new(),
                })),
                HotReloadMode::All,
                None,
                None,
            )
            .unwrap(),
        );
        let initial_stamp = state.revisions.lock().unwrap().active_stamp().unwrap();

        assert!(request_logic_reload(&state));
        run_logic_reload_loop_with(state.clone(), Duration::ZERO, |_, _, _| {
            Err(color_eyre::eyre::eyre!(
                "simulated Rust compilation failure"
            ))
        });

        {
            let revisions = state.revisions.lock().unwrap();
            assert_eq!(revisions.active_stamp().unwrap(), initial_stamp);
            assert!(!revisions.has_candidate());
        }
        {
            let logic_reload = state.logic_reload.lock().unwrap();
            let logic_reload = logic_reload.as_ref().unwrap();
            assert!(!logic_reload.build_in_progress);
            assert!(!logic_reload.build_started);
            assert!(!logic_reload.rebuild_pending);
        }

        assert!(request_logic_reload(&state));
        run_logic_reload_loop_with(state.clone(), Duration::ZERO, |state, _, _| {
            state
                .revisions
                .lock()
                .unwrap()
                .stage_logic_candidate(
                    watcher_manifest(),
                    PrepareAppRevision {
                        logic_revision_id: "fixed-logic".to_string(),
                        execution_mode: DebugLogicExecutionMode::CompiledArtifact,
                        artifact: DebugArtifact {
                            kind: "web-cartridge".to_string(),
                            location: "/__reloads__/fixed/pax-cartridge".to_string(),
                        },
                    },
                    ActivationChannel::WebSocket,
                )
                .map_err(color_eyre::eyre::Report::msg)
        });

        assert_eq!(
            state.revisions.lock().unwrap().active_stamp().unwrap(),
            initial_stamp
        );
        state
            .prepare_logic_activation("fixed-logic", 1)
            .expect("successful rebuild should prepare");
        state
            .activate_logic_revision("fixed-logic", 1)
            .expect("successful rebuild should activate");
        assert_eq!(
            state
                .revisions
                .lock()
                .unwrap()
                .active_stamp()
                .unwrap()
                .logic_revision_id,
            "fixed-logic"
        );
    }

    #[test]
    fn logic_only_mode_leaves_pax_changes_on_disk_without_mutating_the_live_revision() {
        let dir = tempdir().unwrap();
        let source_path = dir.path().join("src/lib.pax");
        fs::create_dir_all(source_path.parent().unwrap()).unwrap();
        fs::write(&source_path, "<Group />").unwrap();
        let state = Data::new(
            AppState::new(
                PathBuf::new(),
                dir.path().to_path_buf(),
                watcher_manifest(),
                None,
                Some(LogicReloadConfig::Web(WebLogicReloadConfig {
                    serve_dir: PathBuf::new(),
                })),
                HotReloadMode::Logic,
                None,
                None,
            )
            .unwrap(),
        );
        let initial_stamp = state.revisions.lock().unwrap().active_stamp().unwrap();

        handle_watcher_file_changed(
            state.clone(),
            WatcherFileChanged {
                contents: FileContent::Pax("<Group />".to_string()),
                path: source_path.to_string_lossy().into_owned(),
            },
        );

        assert_eq!(
            state.revisions.lock().unwrap().active_stamp().unwrap(),
            initial_stamp
        );
        assert!(*state.pax_restart_notice_emitted.lock().unwrap());
        assert_eq!(fs::read_to_string(source_path).unwrap(), "<Group />");
    }

    #[test]
    fn pax_only_mode_does_not_queue_logic_builds() {
        let state = Data::new(
            AppState::new(
                PathBuf::new(),
                PathBuf::new(),
                watcher_manifest(),
                None,
                Some(LogicReloadConfig::Web(WebLogicReloadConfig {
                    serve_dir: PathBuf::new(),
                })),
                HotReloadMode::Pax,
                None,
                None,
            )
            .unwrap(),
        );

        for _ in 0..2 {
            handle_watcher_file_changed(
                state.clone(),
                WatcherFileChanged {
                    contents: FileContent::Rust("pub struct Changed;".to_string()),
                    path: "src/lib.rs".to_string(),
                },
            );
        }

        let logic_reload = state.logic_reload.lock().unwrap();
        let logic_reload = logic_reload.as_ref().unwrap();
        assert!(!logic_reload.build_in_progress);
        assert!(!logic_reload.rebuild_pending);
        assert!(*state.logic_restart_notice_emitted.lock().unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn failed_restart_snapshot_publication_rejects_activation_before_commit() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempdir().unwrap();
        let manifest_path = dir.path().join("active-manifest.json");
        let state = AppState::new(
            PathBuf::new(),
            dir.path().to_path_buf(),
            watcher_manifest(),
            None,
            Some(LogicReloadConfig::Native(NativeLogicReloadConfig {
                session_dir: dir.path().join("session"),
                manifest_path: manifest_path.clone(),
            })),
            HotReloadMode::All,
            None,
            Some(manifest_path.clone()),
        )
        .unwrap();
        state
            .revisions
            .lock()
            .unwrap()
            .stage_logic_candidate(
                watcher_manifest(),
                PrepareAppRevision {
                    logic_revision_id: "candidate-native".to_string(),
                    execution_mode: DebugLogicExecutionMode::CompiledArtifact,
                    artifact: DebugArtifact {
                        kind: "macos-dylib".to_string(),
                        location: "/tmp/candidate.dylib".to_string(),
                    },
                },
                ActivationChannel::NativeSession,
            )
            .unwrap();

        state
            .prepare_logic_activation("candidate-native", 1)
            .expect("candidate preflight should succeed");
        let committed_snapshot = fs::read(&manifest_path).unwrap();
        let mut read_only = fs::metadata(dir.path()).unwrap().permissions();
        read_only.set_mode(0o555);
        fs::set_permissions(dir.path(), read_only).unwrap();
        let activation = state.activate_logic_revision("candidate-native", 1);
        let mut writable = fs::metadata(dir.path()).unwrap().permissions();
        writable.set_mode(0o755);
        fs::set_permissions(dir.path(), writable).unwrap();

        let error = match activation {
            Ok(_) => panic!("durability failure must reject activation before commit"),
            Err(error) => error,
        };
        assert!(error.contains("was not committed"));
        let revisions = state.revisions.lock().unwrap();
        assert_ne!(
            revisions.active_stamp().unwrap().logic_revision_id,
            "candidate-native"
        );
        assert!(revisions.has_candidate());
        assert_eq!(fs::read(&manifest_path).unwrap(), committed_snapshot);
    }

    #[cfg(unix)]
    #[test]
    fn authoring_mutation_stays_live_and_invalidates_snapshot_on_publish_failure() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempdir().unwrap();
        let manifest_path = dir.path().join("active-manifest.json");
        let state = AppState::new(
            PathBuf::new(),
            dir.path().to_path_buf(),
            watcher_manifest(),
            None,
            None,
            HotReloadMode::All,
            None,
            Some(manifest_path.clone()),
        )
        .unwrap();
        let initial_stamp = state.revisions.lock().unwrap().active_stamp().unwrap();
        let mut component = state
            .revisions
            .lock()
            .unwrap()
            .active_manifest_clone()
            .unwrap()
            .components
            .get(&TypeId::build_singleton("crate::Example", Some("Example")))
            .unwrap()
            .clone();
        component.settings = Some(vec![SettingsBlockElement::Comment(
            "authoring edit".to_string(),
        )]);

        let mut read_only = fs::metadata(dir.path()).unwrap().permissions();
        read_only.set_mode(0o555);
        fs::set_permissions(dir.path(), read_only).unwrap();
        let mutation = state
            .install_live_revision_mutation("component serialization", |revisions| {
                revisions.replace_active_component(component)
            });
        let mut writable = fs::metadata(dir.path()).unwrap().permissions();
        writable.set_mode(0o755);
        fs::set_permissions(dir.path(), writable).unwrap();

        mutation.expect("authoring mutation should remain live after persistence failure");
        let revisions = state.revisions.lock().unwrap();
        assert_eq!(
            revisions.active_stamp().unwrap().template_version,
            initial_stamp.template_version + 1
        );
        let active = revisions.active_manifest_clone().unwrap();
        let settings = active.components[&active.main_component_type_id]
            .settings
            .as_ref()
            .unwrap();
        assert!(settings.iter().any(
            |setting| matches!(setting, SettingsBlockElement::Comment(comment) if comment == "authoring edit")
        ));
        assert_eq!(fs::metadata(&manifest_path).unwrap().len(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn duplicate_active_activation_acks_when_snapshot_republish_fails() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempdir().unwrap();
        let manifest_path = dir.path().join("active-manifest.json");
        let state = AppState::new(
            PathBuf::new(),
            dir.path().to_path_buf(),
            watcher_manifest(),
            None,
            None,
            HotReloadMode::All,
            None,
            Some(manifest_path.clone()),
        )
        .unwrap();
        state
            .revisions
            .lock()
            .unwrap()
            .stage_logic_candidate(
                watcher_manifest(),
                PrepareAppRevision {
                    logic_revision_id: "active-b".to_string(),
                    execution_mode: DebugLogicExecutionMode::CompiledArtifact,
                    artifact: DebugArtifact {
                        kind: "web-cartridge".to_string(),
                        location: "/active-b/pax-cartridge".to_string(),
                    },
                },
                ActivationChannel::WebSocket,
            )
            .unwrap();
        state
            .prepare_logic_activation("active-b", 1)
            .expect("candidate preflight should succeed");
        state
            .activate_logic_revision("active-b", 1)
            .expect("first activation should persist");
        let committed_snapshot = fs::read(&manifest_path).unwrap();
        let (_, persisted) = decode_restart_manifest(&committed_snapshot).unwrap();
        let persisted = persisted.expect("activation should replace the startup envelope");
        assert_eq!(persisted.stamp.logic_revision_id, "active-b");
        assert_eq!(
            persisted.active_artifact.unwrap().prepare.logic_revision_id,
            "active-b"
        );

        let mut read_only = fs::metadata(dir.path()).unwrap().permissions();
        read_only.set_mode(0o555);
        fs::set_permissions(dir.path(), read_only).unwrap();
        let duplicate = state.activate_logic_revision("active-b", 2);
        let mut writable = fs::metadata(dir.path()).unwrap().permissions();
        writable.set_mode(0o755);
        fs::set_permissions(dir.path(), writable).unwrap();

        let duplicate = duplicate.expect("duplicate final must remain idempotent");
        assert!(duplicate.already_active);
        assert!(duplicate.promote_connection);
        assert_eq!(fs::read(&manifest_path).unwrap(), committed_snapshot);
    }

    #[test]
    fn restored_snapshot_reconciles_source_and_queues_one_web_recovery_build() {
        let dir = tempdir().unwrap();
        let source_path = dir.path().join("src/lib.pax");
        fs::create_dir_all(source_path.parent().unwrap()).unwrap();
        fs::write(&source_path, "<Group />").unwrap();

        let mut coordinator = DebugRevisionCoordinator::new("a".to_string(), watcher_manifest());
        coordinator
            .stage_logic_candidate(
                watcher_manifest(),
                PrepareAppRevision {
                    logic_revision_id: "active-b".to_string(),
                    execution_mode: DebugLogicExecutionMode::CompiledArtifact,
                    artifact: DebugArtifact {
                        kind: "web-cartridge".to_string(),
                        location: "/active-b/pax-cartridge".to_string(),
                    },
                },
                ActivationChannel::WebSocket,
            )
            .unwrap();
        coordinator
            .prepare_logic_activation("active-b", 1, |_, _, _| unreachable!())
            .unwrap();
        coordinator.activate_logic_revision("active-b", 1).unwrap();
        let snapshot = coordinator.restart_snapshot().unwrap();

        let state = AppState::new(
            PathBuf::from("served-web"),
            dir.path().to_path_buf(),
            watcher_manifest(),
            None,
            None,
            HotReloadMode::All,
            Some(snapshot.clone()),
            None,
        )
        .unwrap();

        assert_eq!(
            state.revisions.lock().unwrap().active_stamp().unwrap(),
            RevisionStamp {
                logic_revision_id: "active-b".to_string(),
                template_version: 1,
            }
        );
        assert!(matches!(
            state
                .logic_reload
                .lock()
                .unwrap()
                .as_ref()
                .map(|reload| &reload.config),
            Some(LogicReloadConfig::Web(_))
        ));
        assert!(state.take_startup_recovery_rebuild());
        assert!(!state.take_startup_recovery_rebuild());
        assert_eq!(
            state
                .prepare_for_web_client(Some("a"))
                .unwrap()
                .logic_revision_id,
            "active-b"
        );

        let pax_only = AppState::new(
            PathBuf::from("served-web"),
            dir.path().to_path_buf(),
            watcher_manifest(),
            None,
            None,
            HotReloadMode::Pax,
            Some(snapshot.clone()),
            None,
        )
        .unwrap();
        assert_eq!(
            pax_only
                .revisions
                .lock()
                .unwrap()
                .active_stamp()
                .unwrap()
                .template_version,
            1
        );
        assert!(!pax_only.take_startup_recovery_rebuild());

        let logic_only = AppState::new(
            PathBuf::from("served-web"),
            dir.path().to_path_buf(),
            watcher_manifest(),
            None,
            None,
            HotReloadMode::Logic,
            Some(snapshot.clone()),
            None,
        )
        .unwrap();
        assert_eq!(
            logic_only
                .revisions
                .lock()
                .unwrap()
                .active_stamp()
                .unwrap()
                .template_version,
            0
        );
        assert!(logic_only.take_startup_recovery_rebuild());

        let off = AppState::new(
            PathBuf::from("served-web"),
            dir.path().to_path_buf(),
            watcher_manifest(),
            None,
            None,
            HotReloadMode::Off,
            Some(snapshot),
            None,
        )
        .unwrap();
        assert_eq!(
            off.revisions
                .lock()
                .unwrap()
                .active_stamp()
                .unwrap()
                .template_version,
            0
        );
        assert!(!off.take_startup_recovery_rebuild());
    }

    #[actix_web::test]
    async fn deep_html_routes_fall_back_to_index_html() {
        let dir = tempdir().expect("failed to create temp dir");
        fs::write(
            dir.path().join("index.html"),
            "<html><head></head><body>router playground</body></html>",
        )
        .expect("failed to write index");

        let app = actix_test::init_service(App::new().service(static_files_service(
            dir.path().to_path_buf(),
            None,
            vec![],
        )))
        .await;

        let req = actix_test::TestRequest::get()
            .uri("/guide/topic/router")
            .insert_header((header::ACCEPT, "text/html"))
            .to_request();
        let resp = actix_test::call_service(&app, req).await;

        assert_eq!(resp.status(), StatusCode::OK);
        let body = actix_test::read_body(resp).await;
        let body = String::from_utf8(body.to_vec()).expect("body should be utf-8");
        assert!(body.contains(r#"<base href="/">"#));
        assert!(body.contains("router playground"));
    }

    #[actix_web::test]
    async fn missing_assets_still_return_404() {
        let dir = tempdir().expect("failed to create temp dir");
        fs::write(
            dir.path().join("index.html"),
            "<html>router playground</html>",
        )
        .expect("failed to write index");

        let app = actix_test::init_service(App::new().service(static_files_service(
            dir.path().to_path_buf(),
            None,
            vec![],
        )))
        .await;

        let req = actix_test::TestRequest::get()
            .uri("/missing.js")
            .insert_header((header::ACCEPT, "*/*"))
            .to_request();
        let resp = actix_test::call_service(&app, req).await;

        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    }

    #[actix_web::test]
    async fn public_files_are_served_directly_from_the_source_directory() {
        let dir = tempdir().expect("failed to create temp dir");
        let generated_dir = dir.path().join("generated");
        let public_dir = dir.path().join("public");
        fs::create_dir_all(&generated_dir).unwrap();
        fs::create_dir_all(&public_dir).unwrap();
        fs::write(generated_dir.join("index.html"), "<html>pax app</html>").unwrap();
        fs::write(public_dir.join("ai.md"), "first").unwrap();

        let app = actix_test::init_service(App::new().service(static_files_service(
            generated_dir,
            Some(public_dir.clone()),
            vec![],
        )))
        .await;

        let first = actix_test::TestRequest::get()
            .uri("/ai.md")
            .insert_header((header::ACCEPT, "*/*"))
            .to_request();
        let first = actix_test::call_service(&app, first).await;
        assert_eq!(first.status(), StatusCode::OK);
        assert_eq!(actix_test::read_body(first).await.as_ref(), b"first");

        fs::write(public_dir.join("ai.md"), "second").unwrap();
        let second = actix_test::TestRequest::get()
            .uri("/ai.md")
            .insert_header((header::ACCEPT, "*/*"))
            .to_request();
        let second = actix_test::call_service(&app, second).await;
        assert_eq!(second.status(), StatusCode::OK);
        assert_eq!(actix_test::read_body(second).await.as_ref(), b"second");

        fs::remove_file(public_dir.join("ai.md")).unwrap();
        let removed = actix_test::TestRequest::get()
            .uri("/ai.md")
            .insert_header((header::ACCEPT, "*/*"))
            .to_request();
        let removed = actix_test::call_service(&app, removed).await;
        assert_eq!(removed.status(), StatusCode::NOT_FOUND);
    }

    #[actix_web::test]
    async fn public_files_beat_history_fallback_but_not_generated_files() {
        let dir = tempdir().expect("failed to create temp dir");
        let generated_dir = dir.path().join("generated");
        let public_dir = dir.path().join("public");
        fs::create_dir_all(&generated_dir).unwrap();
        fs::create_dir_all(&public_dir).unwrap();
        fs::write(generated_dir.join("index.html"), "<html>pax app</html>").unwrap();
        fs::write(generated_dir.join("runtime.js"), "generated").unwrap();
        fs::write(public_dir.join("guide.html"), "<html>guide</html>").unwrap();
        fs::write(public_dir.join("runtime.js"), "public").unwrap();

        let app = actix_test::init_service(App::new().service(static_files_service(
            generated_dir,
            Some(public_dir),
            vec![],
        )))
        .await;

        let public = actix_test::TestRequest::get()
            .uri("/guide.html")
            .insert_header((header::ACCEPT, "text/html"))
            .to_request();
        let public = actix_test::call_service(&app, public).await;
        assert_eq!(public.status(), StatusCode::OK);
        assert_eq!(
            actix_test::read_body(public).await.as_ref(),
            b"<html>guide</html>"
        );

        let generated = actix_test::TestRequest::get()
            .uri("/runtime.js")
            .insert_header((header::ACCEPT, "*/*"))
            .to_request();
        let generated = actix_test::call_service(&app, generated).await;
        assert_eq!(generated.status(), StatusCode::OK);
        assert_eq!(
            actix_test::read_body(generated).await.as_ref(),
            b"generated"
        );
    }

    #[actix_web::test]
    async fn public_directory_indexes_and_hidden_paths_are_served() {
        let dir = tempdir().expect("failed to create temp dir");
        let generated_dir = dir.path().join("generated");
        let public_dir = dir.path().join("public");
        fs::create_dir_all(&generated_dir).unwrap();
        fs::create_dir_all(public_dir.join("ai")).unwrap();
        fs::create_dir_all(public_dir.join(".well-known")).unwrap();
        fs::write(generated_dir.join("index.html"), "<html>pax app</html>").unwrap();
        fs::write(public_dir.join("ai/index.html"), "<html>primer</html>").unwrap();
        fs::write(public_dir.join(".well-known/pax.txt"), "pax").unwrap();

        let app = actix_test::init_service(App::new().service(static_files_service(
            generated_dir,
            Some(public_dir),
            vec![],
        )))
        .await;

        let directory = actix_test::TestRequest::get()
            .uri("/ai")
            .insert_header((header::ACCEPT, "text/html"))
            .to_request();
        let directory = actix_test::call_service(&app, directory).await;
        assert_eq!(directory.status(), StatusCode::TEMPORARY_REDIRECT);
        assert_eq!(directory.headers().get(header::LOCATION).unwrap(), "/ai/");

        let index = actix_test::TestRequest::get()
            .uri("/ai/")
            .insert_header((header::ACCEPT, "text/html"))
            .to_request();
        let index = actix_test::call_service(&app, index).await;
        assert_eq!(index.status(), StatusCode::OK);
        assert_eq!(
            actix_test::read_body(index).await.as_ref(),
            b"<html>primer</html>"
        );

        let hidden = actix_test::TestRequest::get()
            .uri("/.well-known/pax.txt")
            .insert_header((header::ACCEPT, "*/*"))
            .to_request();
        let hidden = actix_test::call_service(&app, hidden).await;
        assert_eq!(hidden.status(), StatusCode::OK);
        assert_eq!(actix_test::read_body(hidden).await.as_ref(), b"pax");
    }

    #[actix_web::test]
    async fn server_owned_paths_serve_files_and_never_use_app_fallback() {
        let dir = tempdir().unwrap();
        let generated = dir.path().join("generated");
        let public = dir.path().join("public");
        fs::create_dir_all(&generated).unwrap();
        fs::create_dir_all(public.join("blog/post")).unwrap();
        fs::write(generated.join("index.html"), "<html>pax app</html>").unwrap();
        fs::write(
            public.join("blog/post/index.html"),
            "<html>static article</html>",
        )
        .unwrap();
        for public_dir in [Some(public.clone()), None] {
            let has_public = public_dir.is_some();
            let app = actix_test::init_service(App::new().service(static_files_service(
                generated.clone(),
                public_dir,
                vec!["/blog".into()],
            )))
            .await;
            for (path, status) in [
                ("/blog", 404),
                ("/blog/missing", 404),
                ("/%62log/missing", 404),
                ("/blog/post/", if has_public { 200 } else { 404 }),
                ("/blogger", 200),
                ("/settings", 200),
            ] {
                let request = actix_test::TestRequest::get()
                    .uri(path)
                    .insert_header((header::ACCEPT, "text/html"))
                    .to_request();
                let response = actix_test::call_service(&app, request).await;
                assert_eq!(response.status().as_u16(), status, "{path}");
                let body = actix_test::read_body(response).await;
                if path == "/blog/post/" && has_public {
                    assert_eq!(body.as_ref(), b"<html>static article</html>");
                }
            }
        }
    }

    #[actix_web::test]
    async fn public_directories_without_indexes_use_history_fallback() {
        let dir = tempdir().expect("failed to create temp dir");
        let generated_dir = dir.path().join("generated");
        let public_dir = dir.path().join("public");
        fs::create_dir_all(&generated_dir).unwrap();
        fs::create_dir_all(public_dir.join("app-route")).unwrap();
        fs::write(generated_dir.join("index.html"), "<html>pax app</html>").unwrap();

        let app = actix_test::init_service(App::new().service(static_files_service(
            generated_dir,
            Some(public_dir),
            vec![],
        )))
        .await;

        let route = actix_test::TestRequest::get()
            .uri("/app-route")
            .insert_header((header::ACCEPT, "text/html"))
            .to_request();
        let route = actix_test::call_service(&app, route).await;
        assert_eq!(route.status(), StatusCode::OK);
        assert_eq!(
            actix_test::read_body(route).await.as_ref(),
            b"<base href=\"/\">\n<html>pax app</html>"
        );
    }
}
