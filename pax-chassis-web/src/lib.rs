//! Basic example of rendering in the browser
#![allow(non_snake_case)]

use js_sys::{Array, Object, Reflect, Uint32Array, Uint8Array};
use pax_message::{
    AccelInterruptArgs, AddedLayerArgs, BrowserConfigInterruptArgs, ChassisResizeRequestArgs,
    ClickInterruptArgs, ContextMenuInterruptArgs, DoubleClickInterruptArgs, DropFileArgs,
    FocusInterruptArgs, FormButtonClickArgs, FormCheckboxToggleArgs, FormDropdownChangeArgs,
    FormRadioListChangeArgs, FormSliderChangeArgs, FormTextboxChangeArgs, FormTextboxInputArgs,
    FormTextboxSubmitArgs, GyroInterruptArgs, ImageDataArgs, ImageLoadInterruptArgs,
    ImagePointerArgs, KeyDownInterruptArgs, KeyPressInterruptArgs, KeyUpInterruptArgs,
    ModifierKeyMessage, MouseButtonMessage, MouseDownInterruptArgs, MouseMoveInterruptArgs,
    MouseUpInterruptArgs, NativeInterrupt, PhotoPickerAssetArgs, PhotoPickerInterruptArgs,
    RenderSurfaceUpdateArgs, RouteChangeInterruptArgs, ScreenshotData, ScrollInterruptArgs,
    ScrollerPositionInterruptArgs, SelectStartArgs, TapInterruptArgs, TextInputArgs,
    TouchCancelInterruptArgs, TouchEndInterruptArgs, TouchMessage, TouchMoveInterruptArgs,
    TouchStartInterruptArgs, ViewportResizeArgs, VisualViewportUpdateArgs, WheelInterruptArgs,
};
use pax_runtime::api::borrow;
use pax_runtime::api::borrow_mut;
use pax_runtime::api::math::Point2;
use pax_runtime::api::use_RefCell;
use pax_runtime::api::ButtonClick;
use pax_runtime::api::CheckboxChange;
use pax_runtime::api::Event;
use pax_runtime::api::Focus;
use pax_runtime::api::Platform;
use pax_runtime::api::RenderContext;
use pax_runtime::api::SelectStart;
use pax_runtime::api::OS;
use pax_runtime::api::{Accel, Gyro};
use pax_runtime::api::{
    PhotoPickerChange, SliderChange, SubmitTrigger, TextboxChange, TextboxInput,
};
use pax_runtime::engine::layer_tiling::{scroller_canvas_plan_with_policy, LayerCanvasPlan};
use pax_runtime::properties::input_capture::{
    CapturedInputScope, CapturedInputView, InputCaptureError, InputPublisher,
};
use pax_runtime::DefinitionToInstanceTraverser;
use web_time::Instant;
use_RefCell!();

mod browser_surface_policy;
mod clipboard;
mod image_loading;
mod installed_surfaces;
mod loading;
mod surface_metrics;
mod surface_scheduling;
pub mod web_render_contexts;
#[doc(hidden)]
pub use loading::web_check_open;

use crate::browser_surface_policy::WebSurfacePolicy;
use crate::image_loading::ImageUpdate;
use pax_runtime::PaxEngine;
use std::collections::HashMap;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use web_sys::window;

pub use {console_error_panic_hook, console_log};

use pax_runtime::api::{
    Click, ContextMenu, DoubleClick, Drop, KeyDown, KeyPress, KeyUp, KeyboardEventArgs,
    ModifierKey, MouseButton, MouseCancel, MouseDown, MouseEventArgs, MouseMove, MouseUp, Scroll,
    Touch, TouchCancel, TouchEnd, TouchMove, TouchStart, Wheel,
};

#[cfg(feature = "designtime")]
use pax_designtime::{AppRevisionActivationStatus, DesigntimeManager};

/// Target facts available to application configuration before root construction.
pub fn application_target() -> pax_runtime::api::TargetInfo {
    let os = window()
        .map(|window| browser_os(&window))
        .unwrap_or_default();
    pax_runtime::api::TargetInfo::new(Platform::Web, os)
}

const USERLAND_COMPONENT_ROOT: &str = "USERLAND_COMPONENT_ROOT";

thread_local! {
    // JS callbacks remain on the browser thread; transferable signals carry
    // only the graph identity. Browser Web Workers are not an engine host.
    static PROPERTY_WAKERS: std::cell::RefCell<HashMap<u64, js_sys::Function>> = Default::default();
}

#[cfg(feature = "designtime")]
mod dev;

#[derive(Clone, Copy)]
struct SyntheticScrollGesture {
    touch_identifier: i64,
    target_id: pax_runtime::ExpandedNodeIdentifier,
}

fn node_is_in_scroller_subtree(node: &Rc<pax_runtime::ExpandedNode>) -> bool {
    let mut current = Some(Rc::clone(node));
    while let Some(candidate) = current {
        if borrow!(candidate.instance_node).scrolls_content(&candidate) {
            return true;
        }
        current = candidate.template_parent.upgrade();
    }
    false
}

#[wasm_bindgen(inline_js = r#"
const PAX_DEV_CONSOLE_TAP_KEY = "__paxDevConsoleTap";

function paxDevStringifyArg(value) {
    try {
        if (typeof value === "string") {
            return value;
        }
        if (value instanceof Error) {
            return value.stack || `${value.name}: ${value.message}`;
        }
        if (value === undefined || value === null) {
            return String(value);
        }
        if (typeof value === "object") {
            return JSON.stringify(value);
        }
        return String(value);
    } catch (_err) {
        return String(value);
    }
}

export function install_dev_console_tap(maxEntries) {
    const global = globalThis;
    const existing = global[PAX_DEV_CONSOLE_TAP_KEY];
    if (existing) {
        if (typeof maxEntries === "number" && maxEntries > 0) {
            existing.maxEntries = Math.max(existing.maxEntries, maxEntries);
        }
        return;
    }

    const methods = ["debug", "info", "log", "warn", "error"];
    const originals = {};
    const state = {
        entries: [],
        nextSeq: 1,
        maxEntries: typeof maxEntries === "number" && maxEntries > 0 ? maxEntries : 2000,
    };

    const pushEntry = (level, args) => {
        const message = args.map(paxDevStringifyArg).join(" ");
        state.entries.push({
            seq: state.nextSeq,
            level,
            message,
            timestamp_ms: Date.now(),
        });
        state.nextSeq += 1;
        if (state.entries.length > state.maxEntries) {
            state.entries.splice(0, state.entries.length - state.maxEntries);
        }
    };

    for (const level of methods) {
        const original = typeof console[level] === "function"
            ? console[level].bind(console)
            : console.log.bind(console);
        originals[level] = original;
        console[level] = (...args) => {
            pushEntry(level, args);
            original(...args);
        };
    }

    state.getEntries = (sinceSeq, limit) => {
        const filtered = typeof sinceSeq === "number" && Number.isFinite(sinceSeq) && sinceSeq >= 0
            ? state.entries.filter((entry) => entry.seq > sinceSeq)
            : state.entries.slice();
        const entries = typeof limit === "number" && limit > 0
            ? filtered.slice(-limit)
            : filtered;
        return {
            entries,
            next_seq: state.nextSeq,
            oldest_seq: state.entries.length > 0 ? state.entries[0].seq : null,
        };
    };

    global[PAX_DEV_CONSOLE_TAP_KEY] = state;
}

export function get_dev_console_entries_json(sinceSeq, limit) {
    const state = globalThis[PAX_DEV_CONSOLE_TAP_KEY];
    if (!state || typeof state.getEntries !== "function") {
        return JSON.stringify({
            entries: [],
            next_seq: 1,
            oldest_seq: null,
        });
    }
    return JSON.stringify(state.getEntries(sinceSeq, limit));
}
"#)]
extern "C" {
    fn install_dev_console_tap(max_entries: u32);
    fn get_dev_console_entries_json(since_seq: f64, limit: u32) -> String;
}

#[wasm_bindgen]
pub fn wasm_memory() -> JsValue {
    wasm_bindgen::memory()
}

fn window_location_search() -> String {
    window()
        .and_then(|window| window.location().search().ok())
        .unwrap_or_default()
}

fn query_param_value(search: &str, name: &str) -> Option<String> {
    search.trim_start_matches('?').split('&').find_map(|entry| {
        let (key, value) = entry.split_once('=')?;
        (key == name).then(|| value.to_ascii_lowercase())
    })
}

#[wasm_bindgen]
pub fn init_console_logging() {
    install_dev_console_tap(2_000);
    let search = window_location_search();
    let level = match query_param_value(&search, "pax_log").as_deref() {
        Some("trace") => log::Level::Trace,
        Some("debug") => log::Level::Debug,
        Some("info") => log::Level::Info,
        Some("warn") => log::Level::Warn,
        Some("error") => log::Level::Error,
        _ if cfg!(debug_assertions) => log::Level::Warn,
        _ => log::Level::Error,
    };
    let _ = console_log::init_with_level(level);
}

#[cfg(feature = "designtime")]
pub(crate) fn read_dev_console_entries_json(since_seq: Option<u64>, limit: usize) -> String {
    let since_seq = since_seq.map(|value| value as f64).unwrap_or(-1.0);
    get_dev_console_entries_json(since_seq, limit as u32)
}

const DEFAULT_LOADER_GRANT_MS: f64 = 15.;
// One full-width row on a 2x tablet, including the shorter edge tile.
const TABLET_PREPARATION_PIXELS: u64 = 3 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
enum LoaderBinding {
    AwaitingDraw,
    Draining,
    Ready,
}

struct LoaderRepaintWindow {
    began: Instant,
    duration_ms: f64,
    max_pixels: u64,
    binding: LoaderBinding,
    exiting: bool,
}

impl LoaderRepaintWindow {
    fn allows_exit_clear_repair(&self) -> bool {
        self.exiting && self.binding == LoaderBinding::Ready
    }

    // A decoded image can bind in one slice and finish visible submission
    // in another. A later decode starts the wait again.
    fn observe_draw(&mut self, report: &pax_runtime::engine::surface_work::RenderWorkReport) {
        if self.binding == LoaderBinding::AwaitingDraw
            && (report.ordinary_drawn_layers > 0 || report.atomic_fallbacks > 0)
        {
            self.binding = LoaderBinding::Draining;
        }
        if self.binding == LoaderBinding::Draining && !report.visible_pending {
            self.binding = LoaderBinding::Ready;
        }
    }

    fn latest_start_ms(&self, now: Instant, early: bool) -> Option<u32> {
        if self.exiting || self.binding != LoaderBinding::Ready {
            return None;
        }
        let elapsed = now.duration_since(self.began).as_secs_f64() * 1000.;
        let remaining = self.duration_ms - elapsed - DEFAULT_LOADER_GRANT_MS;
        // Leave room for later decodes on browsers that can prepare several rows.
        let earliest = if early { 1. } else { 2. };
        (elapsed >= self.duration_ms * earliest / 3. && remaining > 0.).then_some(remaining as u32)
    }

    fn grant(
        &self,
        now: Instant,
        chrome: bool,
    ) -> Option<pax_runtime::engine::surface_work::LoaderRepaint> {
        let latest_start_ms = self.latest_start_ms(now, chrome)?;
        Some(
            pax_runtime::engine::surface_work::LoaderRepaint::InitialRow {
                max_pixels: self.max_pixels,
                latest_start_ms,
                fallback_to_any: chrome,
            },
        )
    }
}

#[wasm_bindgen]
pub struct PaxChassisWeb {
    render_context: Box<dyn RenderContext>,
    _renderer_host: Rc<web_render_contexts::WebRendererFamily>,
    presentation_clock: Rc<loading::PresentationClock>,
    loading: Option<loading::LoadingOwner>,
    surface_policy: WebSurfacePolicy,
    installed_surfaces: installed_surfaces::InstalledSurfaces,
    surface_activity: RefCell<pax_runtime::engine::surface_scheduling::ScrollActivityTracker>,
    surface_density: RefCell<surface_metrics::RasterDensityTracker>,
    surface_preparation: RefCell<Option<surface_scheduling::PreparedTransaction>>,
    surface_preparation_latency:
        RefCell<pax_runtime::engine::surface_preparation::PreparationLatency>,
    engine: Rc<RefCell<PaxEngine>>,
    surface_work_budget: pax_runtime::engine::surface_work::SurfaceWorkBudget,
    render_work: pax_runtime::engine::surface_work::RenderWorkState,
    input_publisher: InputPublisher,
    displayed_input: Option<Rc<CapturedInputView>>,
    prepared_input: Option<Rc<CapturedInputView>>,
    #[cfg(target_arch = "wasm32")]
    submission_wake: Option<futures_util::future::AbortHandle>,
    displayed_scrolls: Option<js_sys::Function>,
    native_scroller_positions: HashMap<u32, (f64, f64)>,
    synthetic_scroll_gesture: Option<SyntheticScrollGesture>,
    startup_hold_input: bool,
    loader_repaint_window: Option<LoaderRepaintWindow>,
    startup_input:
        std::collections::VecDeque<(StartupEvent, pax_runtime::engine::startup::StartupInput)>,
    #[cfg(feature = "designtime")]
    userland_definition_to_instance_traverser:
        Box<dyn pax_runtime::cartridge::DefinitionToInstanceTraverser>,
    #[cfg(feature = "designtime")]
    designtime_manager: Rc<RefCell<DesigntimeManager>>,
    #[cfg(feature = "designtime")]
    pending_dev_look_requests: HashMap<String, dev::PendingWebDevLookRequest>,
    #[cfg(feature = "designtime")]
    next_dev_capture_id: u32,
}

impl std::ops::Drop for PaxChassisWeb {
    fn drop(&mut self) {
        #[cfg(target_arch = "wasm32")]
        if let Some(wake) = self.submission_wake.take() {
            wake.abort();
        }
        let graph = self.engine.borrow().runtime_context.property_graph.clone();
        PROPERTY_WAKERS.with(|wakers| {
            wakers.borrow_mut().remove(&graph.id());
        });
        let reason = if self
            .engine
            .borrow()
            .runtime_context
            .application
            .context()
            .phase()
            == pax_runtime::api::AppPhase::Preparing
        {
            pax_runtime::api::StopReason::PreparationDiscarded
        } else {
            pax_runtime::api::StopReason::HostClosed
        };
        self.engine.borrow_mut().shutdown(reason);
    }
}

#[wasm_bindgen]
pub struct InterruptResult {
    pub prevent_default: bool,
    pub wheel_cancellable: bool,
    #[wasm_bindgen(readonly, getter_with_clone)]
    pub navigation: JsValue,
}

#[derive(pax_message::serde::Serialize)]
#[serde(crate = "pax_message::serde", rename_all = "camelCase")]
struct WebLayerCanvasPlan {
    layer_id: usize,
    active: bool,
    density_pending: bool,
    surfaces: Vec<WebSurfaceDescriptor>,
}

#[derive(pax_message::serde::Serialize)]
#[serde(crate = "pax_message::serde", rename_all = "camelCase")]
struct WebSurfaceDescriptor {
    #[serde(flatten)]
    geometry: pax_runtime::engine::layer_tiling::SurfaceCanvasDescriptor,
    backing_width: u32,
    backing_height: u32,
    density_clamped: bool,
}

impl WebLayerCanvasPlan {
    fn new(
        plan: LayerCanvasPlan,
        density: [f64; 2],
        density_pending: bool,
        policy: &WebSurfacePolicy,
    ) -> Self {
        let layer_id = plan.layer_id;
        let surfaces = plan
            .surfaces
            .into_iter()
            .map(|mut geometry| {
                let metrics = surface_metrics::projected_surface_metrics(
                    geometry.width,
                    geometry.height,
                    density,
                    policy.max_surface_dimension(layer_id),
                );
                geometry.surface_signature.push_str(&format!(
                    ":backing={}x{}",
                    metrics.surface_width, metrics.surface_height
                ));
                WebSurfaceDescriptor {
                    geometry,
                    backing_width: metrics.surface_width,
                    backing_height: metrics.surface_height,
                    density_clamped: metrics.density_clamped,
                }
            })
            .collect();
        Self {
            layer_id,
            active: plan.active,
            density_pending,
            surfaces,
        }
    }
}

// Two impl blocks: one for "private" functions,
//                  the second for FFI-exposed functions

impl PaxChassisWeb {
    fn drain_render_surface_updates(&mut self) {
        // Bounded preparation owns cold/replay jobs. Converting them into scene
        // dirtiness would let ordinary rendering drain speculative work wholesale.
        if self.render_context.prepares_surface_content() {
            return;
        }
        for layer_id in self.render_context.take_ready_canvas_layers() {
            let engine = borrow!(self.engine);
            engine
                .runtime_context
                .mark_canvas_nodes_on_layer_dirty(layer_id);
            engine.runtime_context.set_canvas_dirty(layer_id);
        }
        for update in self.render_context.take_replay_canvas_layer_updates() {
            // A retained surface was reused for a different tile origin or resized host; force the
            // runtime to replay affected canvas nodes before the frame renders.
            let engine = borrow!(self.engine);
            engine.runtime_context.request_canvas_replay(update);
        }
    }

    fn refresh_render_surface(&mut self, layer_id: Option<u32>) {
        let engine = borrow!(self.engine);
        if let Some(layer_id) = layer_id.map(|layer| layer as usize) {
            // The renderer queues replay for new/invalidated tiles. Dirtying the whole layer
            // here would erase the benefit of preserving its clean surviving surfaces.
            self.render_context.refresh_layers(&[layer_id]);
        } else {
            let (width, height) = engine.runtime_context.globals().viewport.get().bounds;
            self.render_context.resize(width as usize, height as usize);
            engine.runtime_context.set_all_canvases_dirty();
            engine.runtime_context.mark_all_canvas_nodes_dirty();
        }
        drop(engine);
        self.drain_render_surface_updates();
    }

    #[cfg(feature = "designtime")]
    pub fn new_designtime(
        userland_definition_to_instance_traverser: Box<dyn DefinitionToInstanceTraverser>,
        root: Rc<RefCell<pax_runtime::api::pax_value::PaxAny>>,
        yield_mount: bool,
        mut prepared: web_render_contexts::PreparedWebRenderer,
    ) -> Self {
        let renderer_host = prepared.family.clone();
        let hold = prepared.hold;
        let loading = prepared.loading.take().map(loading::LoadingOwner::new);
        let (width, height, os_info, surface_policy, installed_surfaces, get_time, renderer) =
            Self::init_common(prepared);
        let presentation_clock = Rc::new(loading::PresentationClock::new(get_time, hold));
        let clock = presentation_clock.clone();
        let get_time: Box<dyn Fn() -> u128> = Box::new(move || clock.now());
        let query_string = window()
            .unwrap()
            .location()
            .search()
            .expect("no search exists");

        let userland_main_component_instance = userland_definition_to_instance_traverser
            .get_main_component_with_properties(USERLAND_COMPONENT_ROOT, root);
        let designtime_manager = userland_definition_to_instance_traverser
            .get_designtime_manager(query_string)
            .unwrap();
        let mut engine = pax_runtime::PaxEngine::new_empty_with_designtime(
            (width, height),
            designtime_manager.clone(),
            Platform::Web,
            os_info,
            get_time,
            surface_policy.browser.scroller_tiling_policy(),
        );

        engine
            .runtime_context
            .edit_globals(|globals| globals.renderer_is_gpu = renderer.is_gpu());
        if surface_policy.browser.local_scroller_layers() {
            engine.runtime_context.enable_dom_scroller_measurements();
        }
        *engine.runtime_context.clipboard.borrow_mut() = clipboard::adapter();
        if hold {
            engine.hold_presentation();
        }
        if query_param_value(&window_location_search(), "pax_work_profile").as_deref() == Some("1")
        {
            engine.runtime_context.enable_work_profiling();
        }
        if yield_mount {
            engine.enable_resumable_startup();
            if hold && loading.is_none() && surface_policy.browser.prepare_loader_shaders() {
                engine.runtime_context.collect_loader_pipelines(true);
            }
            if surface_policy.browser.retain_startup_layers() {
                engine.retain_startup_scroller_layers();
            }
            if query_param_value(&window_location_search(), "pax_startup_profile").as_deref()
                == Some("1")
            {
                engine.enable_startup_profiling();
            }
        }
        engine
            .runtime_context
            .set_userland_root_instance_node(Some(userland_main_component_instance.clone()));
        let root = if let Some(loading) = &loading {
            engine.mount_loading_component(
                userland_main_component_instance,
                loading.controller.context(),
            )
        } else {
            engine.mount_root_component(userland_main_component_instance)
        };
        engine
            .runtime_context
            .set_userland_root_expanded_node(Some(root));

        let engine_container: Rc<RefCell<PaxEngine>> = Rc::new(RefCell::new(engine));

        Self {
            engine: engine_container,
            surface_work_budget: pax_runtime::engine::surface_work::SurfaceWorkBudget::new(4.0),
            render_work: Default::default(),
            render_context: renderer,
            _renderer_host: renderer_host,
            presentation_clock,
            loading,
            input_publisher: InputPublisher::for_page_publication(
                surface_policy.browser.iphone_safari_webgpu(),
            ),
            surface_policy,
            installed_surfaces,
            surface_activity: RefCell::new(Default::default()),
            surface_density: RefCell::new(Default::default()),
            surface_preparation: RefCell::new(None),
            surface_preparation_latency: RefCell::new(Default::default()),
            displayed_input: None,
            prepared_input: None,
            #[cfg(target_arch = "wasm32")]
            submission_wake: None,
            displayed_scrolls: None,
            native_scroller_positions: HashMap::new(),
            synthetic_scroll_gesture: None,
            startup_hold_input: yield_mount,
            loader_repaint_window: None,
            startup_input: Default::default(),
            userland_definition_to_instance_traverser,
            designtime_manager,
            pending_dev_look_requests: HashMap::new(),
            next_dev_capture_id: 1_000_000,
        }
    }

    #[cfg(not(feature = "designtime"))]
    pub fn new(
        definition_to_instance_traverser: Box<dyn DefinitionToInstanceTraverser>,
        root: Rc<RefCell<pax_runtime::api::pax_value::PaxAny>>,
        yield_mount: bool,
        mut prepared: web_render_contexts::PreparedWebRenderer,
    ) -> Self {
        let renderer_host = prepared.family.clone();
        let hold = prepared.hold;
        let loading = prepared.loading.take().map(loading::LoadingOwner::new);
        let (width, height, os_info, surface_policy, installed_surfaces, get_time, renderer) =
            Self::init_common(prepared);
        let presentation_clock = Rc::new(loading::PresentationClock::new(get_time, hold));
        let clock = presentation_clock.clone();
        let get_time: Box<dyn Fn() -> u128> = Box::new(move || clock.now());

        let main_component_instance = definition_to_instance_traverser
            .get_main_component_with_properties(USERLAND_COMPONENT_ROOT, root);
        let mut engine = pax_runtime::PaxEngine::new_empty(
            (width, height),
            Platform::Web,
            os_info,
            get_time,
            surface_policy.browser.scroller_tiling_policy(),
        );

        engine
            .runtime_context
            .edit_globals(|globals| globals.renderer_is_gpu = renderer.is_gpu());
        if surface_policy.browser.local_scroller_layers() {
            engine.runtime_context.enable_dom_scroller_measurements();
        }
        *engine.runtime_context.clipboard.borrow_mut() = clipboard::adapter();
        if hold {
            engine.hold_presentation();
        }
        if query_param_value(&window_location_search(), "pax_work_profile").as_deref() == Some("1")
        {
            engine.runtime_context.enable_work_profiling();
        }
        if yield_mount {
            engine.enable_resumable_startup();
            if hold && loading.is_none() && surface_policy.browser.prepare_loader_shaders() {
                engine.runtime_context.collect_loader_pipelines(true);
            }
            if surface_policy.browser.retain_startup_layers() {
                engine.retain_startup_scroller_layers();
            }
            if query_param_value(&window_location_search(), "pax_startup_profile").as_deref()
                == Some("1")
            {
                engine.enable_startup_profiling();
            }
        }
        if let Some(loading) = &loading {
            engine.mount_loading_component(main_component_instance, loading.controller.context());
        } else {
            engine.mount_root_component(main_component_instance);
        }

        let engine_container: Rc<RefCell<PaxEngine>> = Rc::new(RefCell::new(engine));

        Self {
            engine: engine_container,
            surface_work_budget: pax_runtime::engine::surface_work::SurfaceWorkBudget::new(4.0),
            render_work: Default::default(),
            render_context: renderer,
            _renderer_host: renderer_host,
            presentation_clock,
            loading,
            input_publisher: InputPublisher::for_page_publication(
                surface_policy.browser.iphone_safari_webgpu(),
            ),
            surface_policy,
            installed_surfaces,
            surface_activity: RefCell::new(Default::default()),
            surface_density: RefCell::new(Default::default()),
            surface_preparation: RefCell::new(None),
            surface_preparation_latency: RefCell::new(Default::default()),
            displayed_input: None,
            prepared_input: None,
            #[cfg(target_arch = "wasm32")]
            submission_wake: None,
            displayed_scrolls: None,
            native_scroller_positions: HashMap::new(),
            synthetic_scroll_gesture: None,
            startup_hold_input: yield_mount,
            loader_repaint_window: None,
            startup_input: Default::default(),
        }
    }

    fn init_common(
        prepared: web_render_contexts::PreparedWebRenderer,
    ) -> (
        f64,
        f64,
        OS,
        WebSurfacePolicy,
        installed_surfaces::InstalledSurfaces,
        Box<dyn Fn() -> u128>,
        Box<dyn RenderContext>,
    ) {
        #[cfg(feature = "console_error_panic_hook")]
        console_error_panic_hook::set_once();
        let window = window().unwrap();
        let os_info = browser_os(&window);

        let width = window.inner_width().unwrap().as_f64().unwrap();
        let height = window.inner_height().unwrap().as_f64().unwrap();
        let web_render_contexts::PreparedWebRenderer {
            policy: surface_policy,
            installed: installed_surfaces,
            renderer,
            ..
        } = prepared;
        let start = Instant::now();
        let get_time = Box::new(move || start.elapsed().as_millis());
        (
            width,
            height,
            os_info,
            surface_policy,
            installed_surfaces,
            get_time,
            renderer,
        )
    }

    #[cfg(feature = "designtime")]
    #[doc(hidden)]
    pub fn with_mounted_template_revision(self, host: &JsValue) -> Result<Self, JsValue> {
        let value = Reflect::get(host, &JsValue::from_str("paxPreviewRevision"))?;
        if let Some(json) = value.as_string() {
            let revision =
                serde_json::from_str(&json).map_err(|e| JsValue::from_str(&e.to_string()))?;
            self.designtime_manager
                .borrow_mut()
                .set_mounted_template_revision(revision);
        }
        Ok(self)
    }

    #[cfg(feature = "designtime")]
    pub fn handle_recv_designtime(&mut self) {
        self.designtime_manager
            .borrow_mut()
            .handle_recv(self.engine.borrow().runtime_context.get_screenshot_map())
            .unwrap_or_else(|err| log::warn!("designtime receive failed: {err:?}"));
    }

    #[cfg(feature = "designtime")]
    pub fn designtime_tick(&mut self) {
        self.handle_recv_designtime();
        self.collect_completed_dev_look_captures();
        self.update_userland_component();
        self.process_pending_dev_client_requests();
        self.schedule_due_dev_look_captures();
    }
}

thread_local! {
    static SHUTDOWN_WAKE: std::cell::RefCell<Option<js_sys::Function>> = const { std::cell::RefCell::new(None) };
}

/// Select the managed development snapshot before constructing the first component.
#[doc(hidden)]
#[cfg(feature = "designtime")]
pub fn web_preview_manifest(
    host: &JsValue,
    embedded: pax_manifest::PaxManifest,
) -> Result<pax_manifest::PaxManifest, JsValue> {
    let value = Reflect::get(host, &JsValue::from_str("paxPreviewManifest"))?;
    if value.is_undefined() {
        return Ok(embedded);
    }
    let source = value
        .as_string()
        .ok_or_else(|| JsValue::from_str("Invalid development manifest"))?;
    let snapshot: pax_manifest::PaxManifest =
        serde_json::from_str(&source).map_err(|e| JsValue::from_str(&e.to_string()))?;
    let identity = |m| {
        pax_designtime::orm::runtime_abi_identity(m).map_err(|e| JsValue::from_str(&e.to_string()))
    };
    if snapshot.main_component_type_id != embedded.main_component_type_id
        || identity(&snapshot)? != identity(&embedded)?
    {
        return Err(JsValue::from_str(
            "Development snapshot needs a different Web cartridge",
        ));
    }
    Ok(snapshot)
}

/// Validate the host capability before invoking user initialization.
#[doc(hidden)]
pub fn web_mount_callback(host: &JsValue) -> Result<js_sys::Function, JsValue> {
    use wasm_bindgen::JsCast;
    js_sys::Reflect::get(host, &JsValue::from_str("mount"))?
        .dyn_into()
        .map_err(|_| JsValue::from_str("init_web requires a prepared web host"))
}

/// Both web cartridge entry points use incremental mounting by default.
#[doc(hidden)]
pub fn web_yield_mount(host: &JsValue) -> Result<bool, JsValue> {
    let value = js_sys::Reflect::get(host, &JsValue::from_str("yieldMount"))?;
    if value.is_undefined() {
        Ok(true)
    } else {
        value
            .as_bool()
            .ok_or_else(|| JsValue::from_str("yieldMount must be a boolean"))
    }
}

/// Select a declared runnable root; omission uses the sole declared root.
#[doc(hidden)]
pub fn web_runnable_entry(host: &JsValue) -> Result<String, JsValue> {
    let value = js_sys::Reflect::get(host, &JsValue::from_str("entry"))?;
    if value.is_undefined() || value.is_null() {
        Ok(String::new())
    } else {
        value
            .as_string()
            .ok_or_else(|| JsValue::from_str("Pax host.entry must be a string"))
    }
}

/// Copy the host's encoded inputs before running any user initialization.
#[doc(hidden)]
pub fn web_init_options(host: &JsValue) -> Result<pax_runtime::api::AppOptions, JsValue> {
    use wasm_bindgen::JsCast;
    let value = js_sys::Reflect::get(host, &JsValue::from_str("startupData"))?;
    let startup_data = if value.is_undefined() {
        Vec::new()
    } else {
        let bytes = value
            .dyn_into::<js_sys::Uint8Array>()
            .map_err(|_| JsValue::from_str("startupData must be Uint8Array"))?;
        if bytes.length() as usize > pax_runtime::api::HOST_MESSAGE_LIMIT {
            return Err(JsValue::from_str("startup data exceeds 64 KiB"));
        }
        bytes.to_vec()
    };
    Ok(pax_runtime::api::AppOptions {
        startup_data,
        ..Default::default()
    })
}

/// Transfer chassis ownership to the prepared host, including failure cleanup.
#[doc(hidden)]
pub async fn mount_web_chassis(
    chassis: PaxChassisWeb,
    mount: js_sys::Function,
) -> Result<JsValue, JsValue> {
    let result = mount.call1(&JsValue::NULL, &JsValue::from(chassis))?;
    wasm_bindgen_futures::JsFuture::from(js_sys::Promise::resolve(&result)).await
}

/// Register before init_web. Retired cleanup remains wakeable after chassis.free.
#[wasm_bindgen]
pub fn pax_set_shutdown_waker(callback: js_sys::Function) {
    SHUTDOWN_WAKE.with(|wake| *wake.borrow_mut() = Some(callback));
    pax_runtime::api::application_shutdown::set_shutdown_waker(|| {
        let wake = SHUTDOWN_WAKE.with(|wake| wake.borrow().clone());
        if let Some(wake) = wake {
            let _ = wake.call0(&JsValue::NULL);
        }
    });
}

#[wasm_bindgen]
pub fn pax_pump_shutdowns() -> usize {
    pax_runtime::api::application_shutdown::pump_shutdowns()
}

#[wasm_bindgen]
impl PaxChassisWeb {
    /// Deliver one bounded application-defined request. Promise settlement is
    /// asynchronous and queued requests reject when the application closes.
    pub fn request(&self, bytes: Vec<u8>) -> js_sys::Promise {
        let context = self.engine.borrow().runtime_context.application.context();
        let mut bytes = Some(bytes);
        js_sys::Promise::new(&mut move |resolve, reject| {
            context.request(bytes.take().unwrap(), move |result| match result {
                Ok(bytes) => {
                    let _ =
                        resolve.call1(&JsValue::NULL, &js_sys::Uint8Array::from(bytes.as_slice()));
                }
                Err(error) => {
                    let _ = reject.call1(&JsValue::NULL, &js_sys::Error::new(&error));
                }
            });
        })
    }
    /// Installs a host callback that queues a guarded UI turn. The callback
    /// must not synchronously call back into this chassis.
    pub fn set_property_waker(&self, callback: js_sys::Function) {
        let graph = self.engine.borrow().runtime_context.property_graph.clone();
        let id = graph.id();
        PROPERTY_WAKERS.with(|wakers| {
            wakers.borrow_mut().insert(id, callback);
        });
        self.engine
            .borrow()
            .runtime_context
            .application
            .set_waker(move || {
                let callback = PROPERTY_WAKERS.with(|wakers| wakers.borrow().get(&id).cloned());
                if let Some(callback) = callback {
                    if let Err(error) = callback.call0(&JsValue::NULL) {
                        log::error!("property wake scheduling failed: {error:?}");
                    }
                }
            });
    }

    pub fn shutdown_for_replacement(&self) {
        self.engine
            .borrow_mut()
            .shutdown(pax_runtime::api::StopReason::Replaced);
    }

    pub fn activate_application(&self) {
        self.engine.borrow().activate_application();
    }

    pub fn has_pending_properties(&self) -> bool {
        // The Web frame loop already grants deferred work on each tick.
        // Calling that work pending input would block visible render slices
        // and scroll-tile publication until the entire offscreen tree drained.
        self.engine
            .borrow()
            .runtime_context
            .application
            .has_pending_work()
    }

    pub fn enable_native_staging(&self) {
        self.engine.borrow().runtime_context.enable_native_staging();
    }

    pub fn document_route_stage(&self) -> Option<String> {
        self.engine
            .borrow()
            .document_route_stage()
            .map(str::to_owned)
    }

    pub fn deferred_mount_counts(&self) -> JsValue {
        js_value_serde::to_value(&self.engine.borrow().deferred_mount_counts())
    }

    pub fn deferred_mount_elapsed_ms(&self) -> f64 {
        self.engine.borrow().deferred_mount_elapsed_ms()
    }

    pub fn send_viewport_update(&mut self, width: f64, height: f64) {
        self.engine
            .borrow()
            .runtime_context
            .set_all_canvases_dirty();
        self.render_context.resize(width as usize, height as usize);
        borrow_mut!(self.engine).set_viewport_size((width, height));
    }

    pub fn refresh_render_surfaces(&mut self) {
        let (width, height) = {
            let engine = self.engine.borrow();
            engine.runtime_context.set_all_canvases_dirty();
            engine.runtime_context.mark_all_canvas_nodes_dirty();
            engine.runtime_context.globals().viewport.get().bounds
        };
        self.render_context.resize(width as usize, height as usize);
    }

    pub fn refresh_render_surfaces_for_layers(&mut self, layer_ids: Uint32Array) {
        let mut layers = vec![0u32; layer_ids.length() as usize];
        layer_ids.copy_to(&mut layers);
        let layers: Vec<usize> = layers.into_iter().map(|layer| layer as usize).collect();
        self.render_context.refresh_layers(&layers);
    }

    /// CSS masks do not change browser hit regions. Gate native pointer starts
    /// with the same scene query used for engine events; keyboard focus and ongoing
    /// platform-owned drags remain independent of this visibility check.
    pub fn native_pointer_hit_test(&self, id: u32, x: f64, y: f64) -> bool {
        let engine = borrow!(self.engine);
        let _scope = match self.displayed_input_scope() {
            Ok(scope) => scope,
            Err(()) => return false,
        };
        let id = pax_runtime::ExpandedNodeIdentifier(id);
        engine
            .runtime_context
            .get_elements_beneath_ray(None, Point2::new(x, y), true, vec![], false)
            .into_iter()
            .next()
            .is_some_and(|hit| {
                engine
                    .runtime_context
                    .captured_input_descendant(&hit, id)
                    .unwrap_or_else(|| hit.id == id || hit.is_descendant_of(&id))
            })
    }

    pub fn interrupt(
        &mut self,
        native_interrupt: JsValue,
        additional_payload: &JsValue,
        browser_activation: Option<bool>,
    ) -> InterruptResult {
        let x = native_interrupt_from_js(native_interrupt);
        let _scope = if !startup_feedback(&x) || matches!(x, NativeInterrupt::ScrollerPosition(_)) {
            match self.displayed_input_scope() {
                Ok(scope) => scope,
                Err(()) => {
                    return InterruptResult {
                        prevent_default: false,
                        wheel_cancellable: false,
                        navigation: JsValue::UNDEFINED,
                    }
                }
            }
        } else {
            None
        };
        if (self.startup_hold_input || !self.startup_input.is_empty()) && !startup_feedback(&x) {
            let snapshot = self.engine.borrow().runtime_context.capture_startup_input(
                if self.startup_hold_input {
                    None
                } else {
                    interrupt_ray(&x)
                },
            );
            if matches!(x, NativeInterrupt::MouseMove(_))
                && self.startup_input.back().is_some_and(|(event, _)| {
                    matches!(
                        event,
                        StartupEvent::Interrupt(NativeInterrupt::MouseMove(_), _)
                    )
                })
            {
                self.startup_input.pop_back();
            }
            self.startup_input.push_back((
                StartupEvent::Interrupt(x, additional_payload.clone()),
                snapshot,
            ));
            // Browser default decisions cannot wait for replay. Application input
            // is held during the opt-in bootstrap; native scroll feedback still flows.
            return InterruptResult {
                prevent_default: true,
                wheel_cancellable: false,
                navigation: JsValue::UNDEFINED,
            };
        }
        let settles_viewport = startup_layout_feedback(&x);
        let result = if browser_activation == Some(true)
            && matches!(x, NativeInterrupt::Tap(_) | NativeInterrupt::Click(_))
        {
            let context = Rc::clone(&self.engine.borrow().runtime_context);
            let (mut result, navigation) = context
                .capture_activation_navigation(|| self.dispatch_interrupt(x, additional_payload));
            if !navigation.is_empty() {
                result.navigation = js_value_serde::to_value(&navigation);
            }
            result
        } else {
            self.dispatch_interrupt(x, additional_payload)
        };
        if settles_viewport {
            self.engine.borrow_mut().request_startup_settlement();
        }
        result
    }

    fn dispatch_interrupt(
        &mut self,
        x: NativeInterrupt,
        additional_payload: &JsValue,
    ) -> InterruptResult {
        let mut engine = borrow_mut!(self.engine);
        let ctx = &engine.runtime_context;
        let globals = ctx.globals();
        let input_node = |id| {
            engine
                .get_expanded_node(id)
                .filter(|node| ctx.accepts_startup_input(node) && ctx.accepts_displayed_input(node))
        };
        let mut wheel_cancellable = false;
        let prevent_default = match &x {
            NativeInterrupt::Focus(_args) => engine.global_dispatch_focus(Focus {}),
            NativeInterrupt::DropFile(args) => {
                let data = Uint8Array::new(additional_payload).to_vec();
                if let Some(topmost_node) = engine
                    .runtime_context
                    .get_topmost_element_beneath_ray(Point2::new(args.x, args.y))
                {
                    let args_drop = Drop {
                        x: args.x,
                        y: args.y,
                        name: args.name.clone(),
                        mime_type: args.mime_type.clone(),
                        data,
                    };
                    topmost_node.dispatch_drop(
                        Event::new(args_drop),
                        &globals,
                        &engine.runtime_context,
                    )
                } else {
                    false
                }
            }
            NativeInterrupt::FormRadioListChange(args) => {
                let node = input_node(pax_runtime::ExpandedNodeIdentifier(args.id));
                if let Some(node) = node {
                    borrow!(node.instance_node).handle_native_interrupt(&node, &x);
                }
                false
            }
            NativeInterrupt::FormSliderChange(args) => {
                let node = input_node(pax_runtime::ExpandedNodeIdentifier(args.id));
                if let Some(node) = node {
                    borrow!(node.instance_node).handle_native_interrupt(&node, &x);
                    node.dispatch_slider_change(
                        Event::new(SliderChange { value: args.value }),
                        &globals,
                        &engine.runtime_context,
                    )
                } else {
                    log::warn!(
                        "tried to dispatch event for slider change after node already removed"
                    );
                    false
                }
            }
            NativeInterrupt::FormDropdownChange(args) => {
                let node = input_node(pax_runtime::ExpandedNodeIdentifier(args.id));
                if let Some(node) = node {
                    borrow!(node.instance_node).handle_native_interrupt(&node, &x);
                }
                false
            }
            NativeInterrupt::ChassisResizeRequestCollection(collection) => {
                for args in collection {
                    let node =
                        engine.get_expanded_node(pax_runtime::ExpandedNodeIdentifier(args.id));
                    if let Some(node) = node {
                        node.chassis_resize_request(args.width, args.height);
                    }
                }
                false
            }
            NativeInterrupt::TextMeasurementResponse(args) => {
                let node = engine.get_expanded_node(pax_runtime::ExpandedNodeIdentifier(args.id));
                if let Some(node) = node {
                    borrow!(node.instance_node).handle_native_interrupt(&node, &x);
                }
                false
            }
            NativeInterrupt::TextMeasurementInvalidated(args) => {
                let node = engine.get_expanded_node(pax_runtime::ExpandedNodeIdentifier(args.id));
                if let Some(node) = node {
                    borrow!(node.instance_node).handle_native_interrupt(&node, &x);
                }
                false
            }
            NativeInterrupt::MeshLoaded { request, error, .. } => {
                use wasm_bindgen::JsCast;
                let bytes = additional_payload
                    .dyn_ref::<Uint8Array>()
                    .map(Uint8Array::to_vec)
                    .unwrap_or_default();
                ctx.finish_mesh_load(*request, &bytes, error.as_deref());
                false
            }
            NativeInterrupt::Image(args) => match args {
                ImageLoadInterruptArgs::Reference(_ref_args) => false,
                ImageLoadInterruptArgs::Data(data_args) => {
                    let data = Uint8Array::new(additional_payload).to_vec();
                    image_loading::complete_image_load(
                        &engine,
                        self.render_context.as_mut(),
                        &data_args,
                        &data,
                    );
                    false
                }
            },
            NativeInterrupt::FormButtonClick(args) => {
                if let Some(node) = input_node(pax_runtime::ExpandedNodeIdentifier(args.id)) {
                    node.dispatch_button_click(
                        Event::new(ButtonClick {}),
                        &globals,
                        &engine.runtime_context,
                    )
                } else {
                    log::warn!(
                        "tried to dispatch event for button click after node already removed"
                    );
                    false
                }
            }
            NativeInterrupt::PhotoPicker(args) => {
                let mut args = args.clone();
                fill_photo_picker_bytes_from_js(&mut args, additional_payload);
                if let Some(node) = input_node(pax_runtime::ExpandedNodeIdentifier(args.id)) {
                    node.dispatch_photo_picker_change(
                        Event::new(PhotoPickerChange::from(&args)),
                        &globals,
                        &engine.runtime_context,
                    )
                } else {
                    log::warn!(
                        "tried to dispatch event for photo picker after node already removed"
                    );
                    false
                }
            }
            NativeInterrupt::FormTextboxInput(args) => {
                if let Some(node) = input_node(pax_runtime::ExpandedNodeIdentifier(args.id)) {
                    borrow!(node.instance_node).handle_native_interrupt(&node, &x);
                    node.dispatch_textbox_input(
                        Event::new(TextboxInput {
                            text: args.text.clone(),
                        }),
                        &globals,
                        &engine.runtime_context,
                    )
                } else {
                    log::warn!(
                        "tried to dispatch event for textbox input after node already removed"
                    );
                    false
                }
            }
            NativeInterrupt::TextInput(args) => {
                if let Some(node) = input_node(pax_runtime::ExpandedNodeIdentifier(args.id)) {
                    borrow!(node.instance_node).handle_native_interrupt(&node, &x);
                } else {
                    log::warn!("tried to dispatch event for text input after node already removed");
                }
                false
            }
            NativeInterrupt::FormTextboxSubmit(args) => {
                if let Some(node) = input_node(pax_runtime::ExpandedNodeIdentifier(args.id)) {
                    borrow!(node.instance_node).handle_native_interrupt(&node, &x);
                    node.emit_submit(SubmitTrigger::Return, &engine.runtime_context)
                } else {
                    false
                }
            }
            NativeInterrupt::FormTextboxChange(args) => {
                if let Some(node) = input_node(pax_runtime::ExpandedNodeIdentifier(args.id)) {
                    node.dispatch_textbox_change(
                        Event::new(TextboxChange {
                            text: args.text.clone(),
                        }),
                        &globals,
                        &engine.runtime_context,
                    )
                } else {
                    log::warn!(
                        "tried to dispatch event for textbox change after node already removed"
                    );
                    false
                }
            }
            NativeInterrupt::FormCheckboxToggle(args) => {
                if let Some(node) = input_node(pax_runtime::ExpandedNodeIdentifier(args.id)) {
                    borrow!(node.instance_node).handle_native_interrupt(&node, &x);
                    node.dispatch_checkbox_change(
                        Event::new(CheckboxChange {
                            checked: args.state,
                        }),
                        &globals,
                        &engine.runtime_context,
                    )
                } else {
                    log::warn!(
                        "tried to dispatch event for checkbox toggle after node already removed"
                    );
                    false
                }
            }

            NativeInterrupt::AddedLayer(args) => {
                drop(engine);
                self.refresh_render_surface(args.layer_id);
                false
            }
            NativeInterrupt::RenderSurfaceUpdate(args) => {
                drop(engine);
                self.refresh_render_surface(args.layer_id);
                false
            }
            NativeInterrupt::Click(args) => {
                if let Some(topmost_node) = engine.runtime_context.mouse_click_target(
                    MouseButton::from(args.button.clone()),
                    Point2::new(args.x, args.y),
                ) {
                    let args_click = Click {
                        mouse: MouseEventArgs {
                            x: args.x,
                            y: args.y,
                            button: MouseButton::from(args.button.clone()),
                            modifiers: args
                                .modifiers
                                .iter()
                                .map(|x| ModifierKey::from(x))
                                .collect(),
                        },
                    };
                    topmost_node.dispatch_click(
                        Event::new(args_click),
                        &globals,
                        &engine.runtime_context,
                    )
                } else {
                    false
                }
            }
            NativeInterrupt::ScrollerPosition(args) => {
                let node = input_node(pax_runtime::ExpandedNodeIdentifier(args.id));
                if let Some(node) = node {
                    let presentation_scroll_x = args.presentation_scroll_x.unwrap_or(args.scroll_x);
                    let presentation_scroll_y = args.presentation_scroll_y.unwrap_or(args.scroll_y);
                    engine.runtime_context.update_scroller_surface_scroll(
                        args.id,
                        args.scroll_x,
                        args.scroll_y,
                        presentation_scroll_x,
                        presentation_scroll_y,
                    );
                    let previous = self
                        .native_scroller_positions
                        .insert(args.id, (presentation_scroll_x, presentation_scroll_y));
                    borrow!(node.instance_node).handle_native_interrupt(&node, &x);
                    if let Some((previous_x, previous_y)) = previous {
                        let delta_x = presentation_scroll_x - previous_x;
                        let delta_y = presentation_scroll_y - previous_y;
                        if delta_x.abs() > f64::EPSILON || delta_y.abs() > f64::EPSILON {
                            engine.refresh_background_viewport();
                            if self.startup_hold_input || !self.startup_input.is_empty() {
                                self.startup_input.push_back((
                                    StartupEvent::Scroll {
                                        id: node.id,
                                        delta_x,
                                        delta_y,
                                    },
                                    ctx.capture_startup_input(None),
                                ));
                                false
                            } else {
                                node.dispatch_scroll(
                                    Event::new(Scroll { delta_x, delta_y }),
                                    &globals,
                                    &engine.runtime_context,
                                )
                            }
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                } else {
                    self.native_scroller_positions.remove(&args.id);
                    false
                }
            }
            NativeInterrupt::BrowserConfig(args) => {
                globals
                    .browser_allows_scroller_vector_layers
                    .set(args.allow_scroller_vector_layers);
                globals
                    .browser_allows_nested_scroller_vector_layers
                    .set(args.allow_nested_scroller_vector_layers);
                engine.runtime_context.mark_occlusion_dirty();
                false
            }
            NativeInterrupt::ViewportResize(args) => {
                engine.runtime_context.set_all_canvases_dirty();
                self.render_context
                    .resize(args.width as usize, args.height as usize);
                engine.set_viewport_size((args.width, args.height));
                false
            }
            // Safe-area spacers currently opt into UIKit's native layout contract only.
            NativeInterrupt::SafeAreaInsets(_) => false,
            NativeInterrupt::RouteChange(args) => {
                globals.route_location.set(args.into());
                false
            }
            NativeInterrupt::VisualViewportUpdate(args) => {
                engine.runtime_context.set_visual_viewport_state(
                    pax_runtime::VisualViewportState {
                        width: args.width,
                        height: args.height,
                        offset_x: args.offset_x,
                        offset_y: args.offset_y,
                        page_scroll_x: args.page_scroll_x,
                        page_scroll_y: args.page_scroll_y,
                    },
                );
                false
            }
            NativeInterrupt::VisualViewportDetached => {
                engine.runtime_context.clear_visual_viewport_state();
                false
            }
            NativeInterrupt::Gyro(args) => {
                let gyro = Gyro {
                    x: args.x,
                    y: args.y,
                    z: args.z,
                };
                globals.gyro.set_if_neq(gyro);
                engine.global_dispatch_gyro(gyro)
            }
            NativeInterrupt::Accel(args) => {
                let accel = Accel {
                    x: args.x,
                    y: args.y,
                    z: args.z,
                };
                globals.accel.set_if_neq(accel);
                engine.global_dispatch_accel(accel)
            }
            NativeInterrupt::Scroll(args) => {
                if let Some(topmost_node) = engine
                    .runtime_context
                    .get_topmost_element_beneath_ray(Point2::new(args.x, args.y))
                {
                    topmost_node.dispatch_scroll(
                        Event::new(Scroll {
                            delta_x: args.delta_x,
                            delta_y: args.delta_y,
                        }),
                        &globals,
                        &engine.runtime_context,
                    )
                } else {
                    false
                }
            }
            NativeInterrupt::Tap(args) => {
                if let Some(topmost_node) = engine
                    .runtime_context
                    .tap_target(Point2::new(args.x, args.y))
                {
                    let args_tap = Click {
                        mouse: MouseEventArgs {
                            x: args.x,
                            y: args.y,
                            button: MouseButton::Left,
                            modifiers: vec![],
                        },
                    };
                    topmost_node.dispatch_tap(
                        Event::new(args_tap),
                        &globals,
                        &engine.runtime_context,
                    )
                } else {
                    false
                }
            }
            NativeInterrupt::TouchStart(args) => {
                self.synthetic_scroll_gesture = None;
                if let Some(first_touch) = args.touches.first() {
                    if let Some(topmost_node) = engine
                        .runtime_context
                        .get_topmost_element_beneath_ray(Point2::new(first_touch.x, first_touch.y))
                    {
                        engine
                            .runtime_context
                            .capture_touch_target(first_touch.identifier, topmost_node.id);
                        if args.touches.len() == 1
                            && !ctx
                                .captured_scroller_ancestor(&topmost_node)
                                .unwrap_or_else(|| node_is_in_scroller_subtree(&topmost_node))
                        {
                            self.synthetic_scroll_gesture = Some(SyntheticScrollGesture {
                                touch_identifier: first_touch.identifier,
                                target_id: topmost_node.id,
                            });
                        }
                        let touches = args.touches.iter().map(|x| Touch::from(x)).collect();
                        let args_touch_start = TouchStart { touches };
                        topmost_node.dispatch_touch_start(
                            Event::new(args_touch_start),
                            &globals,
                            &engine.runtime_context,
                        )
                    } else {
                        false
                    }
                } else {
                    false
                }
            }
            NativeInterrupt::TouchMove(args) => {
                if let Some(first_touch) = args.touches.first() {
                    let target_node = engine
                        .runtime_context
                        .captured_touch_target(first_touch.identifier);
                    let mut prevented = if let Some(target_node) = target_node {
                        let touches = args.touches.iter().map(|x| Touch::from(x)).collect();
                        let args_touch_move = TouchMove { touches };
                        target_node.dispatch_touch_move(
                            Event::new(args_touch_move),
                            &globals,
                            &engine.runtime_context,
                        )
                    } else {
                        false
                    };
                    if args.touches.len() == 1 {
                        if let Some(gesture) = self.synthetic_scroll_gesture {
                            if let Some(active_touch) = args
                                .touches
                                .iter()
                                .find(|touch| touch.identifier == gesture.touch_identifier)
                            {
                                if let Some(target_node) = engine
                                    .runtime_context
                                    .captured_touch_target(active_touch.identifier)
                                    .filter(|target| target.id == gesture.target_id)
                                {
                                    prevented |= target_node.dispatch_scroll(
                                        Event::new(Scroll {
                                            delta_x: active_touch.delta_x,
                                            delta_y: active_touch.delta_y,
                                        }),
                                        &globals,
                                        &engine.runtime_context,
                                    );
                                } else {
                                    self.synthetic_scroll_gesture = None;
                                }
                            } else {
                                self.synthetic_scroll_gesture = None;
                            }
                        }
                    } else {
                        self.synthetic_scroll_gesture = None;
                    }
                    prevented
                } else {
                    self.synthetic_scroll_gesture = None;
                    false
                }
            }
            NativeInterrupt::TouchEnd(args) => {
                if let Some(gesture) = self.synthetic_scroll_gesture {
                    if args
                        .touches
                        .iter()
                        .any(|touch| touch.identifier == gesture.touch_identifier)
                    {
                        self.synthetic_scroll_gesture = None;
                    }
                }
                if let Some(first_touch) = args.touches.first() {
                    let target_node = engine.runtime_context.touch_end_target(
                        first_touch.identifier,
                        Point2::new(first_touch.x, first_touch.y),
                    );
                    if let Some(target_node) = target_node {
                        let touches = args.touches.iter().map(|x| Touch::from(x)).collect();
                        let args_touch_end = TouchEnd { touches };
                        target_node.dispatch_touch_end(
                            Event::new(args_touch_end),
                            &globals,
                            &engine.runtime_context,
                        )
                    } else {
                        false
                    }
                } else {
                    false
                }
            }
            NativeInterrupt::TouchCancel(args) => {
                if let Some(gesture) = self.synthetic_scroll_gesture {
                    if args
                        .touches
                        .iter()
                        .any(|touch| touch.identifier == gesture.touch_identifier)
                    {
                        self.synthetic_scroll_gesture = None;
                    }
                }
                if let Some(first_touch) = args.touches.first() {
                    let target_node = engine
                        .runtime_context
                        .release_touch_target(first_touch.identifier);
                    if let Some(target_node) = target_node {
                        let touches = args.touches.iter().map(Touch::from).collect();
                        target_node.dispatch_touch_cancel(
                            Event::new(TouchCancel { touches }),
                            &globals,
                            &engine.runtime_context,
                        )
                    } else {
                        false
                    }
                } else {
                    false
                }
            }
            NativeInterrupt::KeyDown(args) => {
                let modifiers = args
                    .modifiers
                    .iter()
                    .map(|x| ModifierKey::from(x))
                    .collect();
                let args_key_down = KeyDown {
                    keyboard: KeyboardEventArgs {
                        key: args.key.clone(),
                        modifiers,
                        is_repeat: args.is_repeat,
                    },
                };
                engine.global_dispatch_key_down(args_key_down)
            }
            NativeInterrupt::KeyUp(args) => {
                let modifiers = args
                    .modifiers
                    .iter()
                    .map(|x| ModifierKey::from(x))
                    .collect();
                let args_key_up = KeyUp {
                    keyboard: KeyboardEventArgs {
                        key: args.key.clone(),
                        modifiers,
                        is_repeat: args.is_repeat,
                    },
                };
                engine.global_dispatch_key_up(args_key_up)
            }
            NativeInterrupt::KeyPress(args) => {
                let modifiers = args
                    .modifiers
                    .iter()
                    .map(|x| ModifierKey::from(x))
                    .collect();
                let args_key_press = KeyPress {
                    keyboard: KeyboardEventArgs {
                        key: args.key.clone(),
                        modifiers,
                        is_repeat: args.is_repeat,
                    },
                };
                engine.global_dispatch_key_press(args_key_press)
            }
            NativeInterrupt::DoubleClick(args) => {
                if let Some(topmost_node) = engine
                    .runtime_context
                    .get_topmost_element_beneath_ray(Point2::new(args.x, args.y))
                {
                    let args_double_click = DoubleClick {
                        mouse: MouseEventArgs {
                            x: args.x,
                            y: args.y,
                            button: MouseButton::from(args.button.clone()),
                            modifiers: args
                                .modifiers
                                .iter()
                                .map(|x| ModifierKey::from(x))
                                .collect(),
                        },
                    };
                    topmost_node.dispatch_double_click(
                        Event::new(args_double_click),
                        &globals,
                        &engine.runtime_context,
                    )
                } else {
                    false
                }
            }
            NativeInterrupt::SelectStart(_args) => {
                engine.global_dispatch_select_start(SelectStart {})
            }
            NativeInterrupt::MouseMove(args) => {
                if let Some(topmost_node) = engine.runtime_context.mouse_move_target(
                    MouseButton::from(args.button.clone()),
                    Point2::new(args.x, args.y),
                ) {
                    let args_mouse_move = MouseMove {
                        mouse: MouseEventArgs {
                            x: args.x,
                            y: args.y,
                            button: MouseButton::from(args.button.clone()),
                            modifiers: args
                                .modifiers
                                .iter()
                                .map(|x| ModifierKey::from(x))
                                .collect(),
                        },
                    };
                    topmost_node.dispatch_mouse_move(
                        Event::new(args_mouse_move),
                        &globals,
                        &engine.runtime_context,
                    )
                } else {
                    false
                }
            }
            NativeInterrupt::Wheel(args) => {
                if let Some(topmost_node) = engine
                    .runtime_context
                    .get_topmost_element_beneath_ray(Point2::new(args.x, args.y))
                {
                    let modifiers = args
                        .modifiers
                        .iter()
                        .map(|x| ModifierKey::from(x))
                        .collect();
                    let args_wheel = Wheel {
                        x: args.x,
                        y: args.y,
                        delta_x: args.delta_x,
                        delta_y: args.delta_y,
                        modifiers,
                    };
                    wheel_cancellable = ctx
                        .captured_wheel_cancellation(&topmost_node)
                        .unwrap_or_else(|| topmost_node.allows_wheel_cancellation());
                    let mut prevented = topmost_node.dispatch_wheel(
                        Event::new(args_wheel),
                        &globals,
                        &engine.runtime_context,
                    );
                    if !ctx
                        .captured_scroller_ancestor(&topmost_node)
                        .unwrap_or_else(|| node_is_in_scroller_subtree(&topmost_node))
                    {
                        prevented |= topmost_node.dispatch_scroll(
                            Event::new(Scroll {
                                delta_x: args.delta_x,
                                delta_y: args.delta_y,
                            }),
                            &globals,
                            &engine.runtime_context,
                        );
                    }
                    prevented
                } else {
                    false
                }
            }
            NativeInterrupt::MouseDown(args) => {
                if let Some(topmost_node) = engine.runtime_context.mouse_down_target(
                    MouseButton::from(args.button.clone()),
                    Point2::new(args.x, args.y),
                ) {
                    let args_mouse_down = MouseDown {
                        mouse: MouseEventArgs {
                            x: args.x,
                            y: args.y,
                            button: MouseButton::from(args.button.clone()),
                            modifiers: args
                                .modifiers
                                .iter()
                                .map(|x| ModifierKey::from(x))
                                .collect(),
                        },
                    };
                    topmost_node.dispatch_mouse_down(
                        Event::new(args_mouse_down),
                        &globals,
                        &engine.runtime_context,
                    )
                } else {
                    false
                }
            }
            NativeInterrupt::MouseUp(args) => {
                if let Some(topmost_node) = engine.runtime_context.mouse_up_target(
                    MouseButton::from(args.button.clone()),
                    Point2::new(args.x, args.y),
                    false,
                ) {
                    let args_mouse_up = MouseUp {
                        mouse: MouseEventArgs {
                            x: args.x,
                            y: args.y,
                            button: MouseButton::from(args.button.clone()),
                            modifiers: args
                                .modifiers
                                .iter()
                                .map(|x| ModifierKey::from(x))
                                .collect(),
                        },
                    };
                    topmost_node.dispatch_mouse_up(
                        Event::new(args_mouse_up),
                        &globals,
                        &engine.runtime_context,
                    )
                } else {
                    false
                }
            }
            NativeInterrupt::MouseCancel(args) => {
                if let Some(topmost_node) = engine.runtime_context.mouse_up_target(
                    MouseButton::from(args.button.clone()),
                    Point2::new(args.x, args.y),
                    true,
                ) {
                    let args_mouse_cancel = MouseCancel {
                        mouse: MouseEventArgs {
                            x: args.x,
                            y: args.y,
                            button: MouseButton::from(args.button.clone()),
                            modifiers: args
                                .modifiers
                                .iter()
                                .map(|x| ModifierKey::from(x))
                                .collect(),
                        },
                    };
                    topmost_node.dispatch_mouse_cancel(
                        Event::new(args_mouse_cancel),
                        &globals,
                        &engine.runtime_context,
                    )
                } else {
                    false
                }
            }
            NativeInterrupt::ContextMenu(args) => {
                if let Some(topmost_node) = engine
                    .runtime_context
                    .get_topmost_element_beneath_ray(Point2::new(args.x, args.y))
                {
                    let args_context_menu = ContextMenu {
                        mouse: MouseEventArgs {
                            x: args.x,
                            y: args.y,
                            button: MouseButton::from(args.button.clone()),
                            modifiers: args
                                .modifiers
                                .iter()
                                .map(|x| ModifierKey::from(x))
                                .collect(),
                        },
                    };
                    topmost_node.dispatch_context_menu(
                        Event::new(args_context_menu),
                        &globals,
                        &engine.runtime_context,
                    )
                } else {
                    false
                }
            }
            NativeInterrupt::Screenshot(args) => {
                let data = Uint8Array::new(additional_payload).to_vec();
                if let ImageLoadInterruptArgs::Data(args) = args {
                    let screenshot_data: ScreenshotData = ScreenshotData {
                        id: args.id,
                        data,
                        width: args.width,
                        height: args.height,
                    };
                    engine
                        .runtime_context
                        .load_screenshot(args.id, screenshot_data)
                } else {
                    false
                }
            }
        };

        InterruptResult {
            prevent_default,
            wheel_cancellable,
            navigation: JsValue::UNDEFINED,
        }
    }

    pub fn tick(&mut self, mount_budget_ms: Option<f64>) -> JsValue {
        #[cfg(feature = "designtime")]
        self.designtime_tick();

        self.drain_render_surface_updates();

        if let Some(ms) = mount_budget_ms {
            self.engine.borrow().set_deferred_mount_budget(ms);
        }
        let message_queue = borrow_mut!(self.engine).tick();
        js_value_serde::to_value(&message_queue)
    }

    pub fn render(&mut self) {
        let start = Instant::now();
        borrow_mut!(self.engine).render_with_surface_preparation(
            self.render_context.as_mut(),
            &mut self.surface_work_budget,
            || start.elapsed().as_secs_f64() * 1000.0,
            &mut |_| {},
        );
    }

    /// Establish a newly settled scene without replenishing the preparation
    /// allowance if another tick already ran in this display-frame epoch.
    pub fn begin_render_work(&mut self, epoch: u32) {
        self.render_work.begin(epoch);
    }

    #[doc(hidden)]
    pub fn retain_visible_frame(&mut self) -> Result<bool, JsValue> {
        if !self.engine.borrow_mut().retain_visible_frame(
            self.render_context.as_mut(),
            &mut self.render_work,
        ) {
            return Ok(false);
        }
        // Retaining a visible frame records the same scene as an ordinary
        // draw. Each visible submission still has to finish before publication.
        if let Some(window) = &mut self.loader_repaint_window {
            window.binding = LoaderBinding::Ready;
        }
        self.prepare_displayed_input()
    }

    #[doc(hidden)]
    pub fn submit_retained_frame(&mut self, slice_ms: f64) -> bool {
        let start = Instant::now();
        self.engine.borrow().submit_retained_frame(
            self.render_context.as_mut(),
            slice_ms,
            || start.elapsed().as_secs_f64() * 1000.0,
        )
    }

    #[doc(hidden)]
    pub fn supports_return_repaint(&self) -> bool {
        let browser = self.surface_policy.browser;
        browser.ipad_safari_webgpu()
            || browser.desktop_chrome_webgpu()
            || browser.mac_safari_webgpu()
    }

    #[doc(hidden)]
    pub fn supports_stationary_hover_repaint(&self) -> bool {
        self.surface_policy.browser.mac_safari_webgpu()
    }

    #[doc(hidden)]
    pub fn submit_return_repaint(&mut self) -> bool {
        self.supports_return_repaint()
            && !self.startup_hold_input
            && !self.installed_surfaces.borrow().updating
            && self
                .engine
                .borrow()
                .submit_return_repaint(self.render_context.as_mut())
    }

    // A publication during the hold can precede a long mounting tick. Use
    // only a spare grant with the already drawn scene and the same row cap.
    #[doc(hidden)]
    pub fn submit_loader_repaint(&mut self, epoch: u32) -> bool {
        if !self.startup_hold_input || self.installed_surfaces.borrow().updating {
            return false;
        }
        let Some(window) = self.loader_repaint_window.as_ref() else {
            return false;
        };
        let tablet = self.surface_policy.browser.ipad_safari_webgpu();
        if window.exiting {
            let engine = self.engine.borrow();
            let submitted = if tablet {
                engine.submit_loader_exit_row(
                    self.render_context.as_mut(),
                    &mut self.render_work,
                    window.max_pixels,
                    window.allows_exit_clear_repair(),
                )
            } else {
                engine.submit_loader_image_repaint(
                    self.render_context.as_mut(),
                    &mut self.render_work,
                    window.max_pixels,
                )
            };
            if submitted {
                self.loader_repaint_window = None;
            }
            return submitted;
        }
        // An iPad row can take longer than the remaining hold. Leave it
        // to the ordinary draw or the exit opportunity.
        let firefox = self.surface_policy.browser.desktop_firefox_webgpu();
        if tablet
            || self.surface_policy.browser.desktop_chrome_webgpu()
            || window.latest_start_ms(Instant::now(), firefox).is_none()
        {
            return false;
        }
        if firefox {
            self.render_work.advance_loader_epoch(epoch);
        }
        self.engine.borrow().submit_loader_repaint(
            self.render_context.as_mut(),
            &mut self.render_work,
            window.max_pixels,
        )
    }

    #[doc(hidden)]
    pub fn set_displayed_scroll_reader(&mut self, reader: js_sys::Function) {
        self.displayed_scrolls = Some(reader);
    }

    #[doc(hidden)]
    pub fn prepare_displayed_input(&mut self) -> Result<bool, JsValue> {
        let Some(view) = self.capture_displayed_input()? else {
            return Ok(false);
        };
        self.prepared_input = Some(view);
        Ok(true)
    }

    fn capture_displayed_input(&mut self) -> Result<Option<Rc<CapturedInputView>>, JsValue> {
        let context = self.engine.borrow().runtime_context.clone();
        match self.input_publisher.capture(&context) {
            Ok(view) => Ok(Some(view)),
            Err(InputCaptureError::Unsettled(_)) => Ok(None),
            Err(error) => Err(JsValue::from_str(&format!(
                "capture displayed input: {error:?}"
            ))),
        }
    }

    #[doc(hidden)]
    pub fn publish_displayed_input(&mut self) {
        self.displayed_input = Some(
            self.prepared_input
                .take()
                .expect("preflight displayed input"),
        );
    }

    fn displayed_scroll_offsets(&self) -> Result<HashMap<u32, (f64, f64)>, ()> {
        let values = self
            .displayed_scrolls
            .as_ref()
            .ok_or(())?
            .call0(&JsValue::NULL)
            .map_err(|_| ())?;
        let rows: Vec<(u32, f64, f64)> = serde_wasm_bindgen::from_value(values).map_err(|_| ())?;
        Ok(rows.into_iter().map(|(id, x, y)| (id, (x, y))).collect())
    }

    fn displayed_input_scope(&self) -> Result<Option<CapturedInputScope>, ()> {
        let Some(view) = &self.displayed_input else {
            return Ok(None);
        };
        let offsets = self.displayed_scroll_offsets()?;
        view.enter(&self.engine.borrow().runtime_context, &offsets)
            .map(Some)
            .map_err(|_| ())
    }

    // A first page bitmap can fill an empty cell without advancing the input
    // view. A prepared view can belong to a batch reopened for repair. Only
    // compare against the displayed view, with dispatch's live scroll offsets.
    #[doc(hidden)]
    pub fn can_publish_page_tile(&mut self, page: u32, key: &str) -> Result<bool, JsValue> {
        if self.page_tile_paint_blocker(page, key).is_some() {
            return Ok(false);
        }
        let Some(candidate) = self.capture_displayed_input()? else {
            return Ok(false);
        };
        Ok(self.matches_displayed_page(&candidate, page))
    }

    // Only for a still-sealed revision, before repair reopens it. Taking a
    // fresh capture here would consume changes from the input publisher.
    #[doc(hidden)]
    pub fn review_sealed_page_tile(&self, page: u32, key: &str) -> String {
        if let Some(reason) = self.page_tile_paint_blocker(page, key) {
            return reason.into();
        }
        match &self.prepared_input {
            Some(view) if self.matches_displayed_page(view, page) => "eligible",
            _ => "input",
        }
        .into()
    }

    fn page_tile_paint_blocker(&self, page: u32, key: &str) -> Option<&'static str> {
        if !self.surface_policy.browser.iphone_safari_webgpu()
            || self.has_pending_properties()
            || !self.render_work_is_settled()
            || self.installed_surfaces.borrow().updating
        {
            return Some("unsettled");
        }
        if !self.engine.borrow().first_scroll_surface_ready(
            &self.render_work,
            self.render_context.as_ref(),
            page,
            key,
        ) {
            return Some("paint");
        }
        None
    }

    fn matches_displayed_page(&self, candidate: &CapturedInputView, page: u32) -> bool {
        let Some(displayed) = &self.displayed_input else {
            return false;
        };
        let Ok(offsets) = self.displayed_scroll_offsets() else {
            return false;
        };
        candidate.matches_displayed_scroll(
            displayed,
            &self.engine.borrow().runtime_context,
            page,
            &offsets,
        )
    }

    #[doc(hidden)]
    pub fn web_submission_fence(&self) -> Option<u64> {
        self._renderer_host.fenced_submission()
    }

    #[doc(hidden)]
    pub fn web_submission_complete(&self, serial: u64) -> bool {
        self._renderer_host.completed_through(serial)
    }

    // Each host can have only one sealed submission awaiting publication.
    #[cfg(target_arch = "wasm32")]
    #[doc(hidden)]
    pub fn wake_on_web_submission(&mut self, serial: u64, callback: js_sys::Function) -> bool {
        if let Some(wake) = self.submission_wake.take() {
            wake.abort();
        }
        self.submission_wake = self._renderer_host.submission_wake(serial, callback);
        self.submission_wake.is_some()
    }

    #[doc(hidden)]
    pub fn supports_scroll_work_extension(&self) -> bool {
        self.surface_policy.browser.desktop_scroll_webgpu()
    }

    #[doc(hidden)]
    pub fn supports_first_bitmap_publication(&self) -> bool {
        let browser = self.surface_policy.browser;
        browser.prefer_canvas_snapshots() && browser.allow_publication_boundary(false, true)
    }

    #[doc(hidden)]
    pub fn supports_early_first_publication(&self) -> bool {
        self.surface_policy.browser.iphone_safari_webgpu()
    }

    #[doc(hidden)]
    pub fn supports_early_scroll_mounts(&self) -> bool {
        self.surface_policy.browser.mac_safari_webgpu()
    }

    #[doc(hidden)]
    pub fn supports_idle_mount_extension(&self) -> bool {
        self.surface_policy.browser.ipad_safari_webgpu()
    }

    #[doc(hidden)]
    pub fn prefer_canvas_snapshots(&self) -> bool {
        self.surface_policy.browser.prefer_canvas_snapshots()
    }

    #[doc(hidden)]
    pub fn batch_canvas_repaints(&self) -> bool {
        self.surface_policy.browser.batch_canvas_repaints()
    }

    #[doc(hidden)]
    pub fn reuse_canvas_sources(&self) -> bool {
        self.surface_policy.browser.reuse_canvas_sources()
    }

    #[doc(hidden)]
    pub fn retire_bitmap_sources(&self) -> bool {
        self.surface_policy.browser.desktop_chrome_webgpu()
    }

    #[doc(hidden)]
    pub fn request_publication_boundary(&mut self, gpu_copy: bool, first_bitmap: bool) -> bool {
        let allowed = self
            .surface_policy
            .browser
            .allow_publication_boundary(gpu_copy, first_bitmap);
        if allowed {
            self.render_work.request_publication_boundary();
        }
        allowed
    }

    // The host can use spare time on an admitted first draw. The installed
    // plan, rather than a lease saved by a previous callback, owns demand.
    #[doc(hidden)]
    pub fn can_prepare_incoming_surface(&self) -> bool {
        let plan = self.installed_surfaces.borrow();
        self.surface_policy.browser.desktop_chrome_webgpu()
            && !plan.updating
            && plan.has_incoming_first_draw
    }

    // A retained frame submits only visible surfaces. On a moving shelf,
    // avoid chaining those frames past the selected column's first draw.
    // Recheck the installed lease after the tick, including changes of axis.
    #[doc(hidden)]
    pub fn resume_shelf_drawing(&self) -> bool {
        use pax_runtime::engine::surface_work::INCOMING_FIRST_DRAW_RANK;

        if !self.surface_policy.browser.iphone_safari_webgpu() {
            return false;
        }
        let plan = self.installed_surfaces.borrow();
        if plan.updating || !plan.has_incoming_first_draw {
            return false;
        }
        let prepared = self.surface_preparation.borrow();
        let Some(view) = prepared.as_ref() else {
            return false;
        };
        plan.surfaces.iter().any(|s| {
            s.active
                && s.replay_priority == INCOMING_FIRST_DRAW_RANK
                && s.host_signature
                    .strip_prefix("scroller:")
                    .and_then(|id| id.parse().ok())
                    .is_some_and(|owner| {
                        view.moving_shelf_lead(
                            owner,
                            [s.left, s.top, s.left + s.width, s.top + s.height],
                            &self.surface_activity.borrow(),
                        )
                    })
        })
    }

    /// Replenish a display allowance without restarting a held startup scene.
    pub fn continue_render_work(&mut self, epoch: u32) {
        self.render_work.continue_epoch(epoch);
    }

    /// Check whether drawing can continue after native input or render feedback.
    /// Pending effects or geometry require scene settlement before another slice.
    pub fn render_work_is_settled(&self) -> bool {
        let engine = borrow!(self.engine);
        if matches!(
            engine.runtime_context.application.context().phase(),
            pax_runtime::api::AppPhase::Closing | pax_runtime::api::AppPhase::Closed
        ) {
            return false;
        }
        let _graph = engine.runtime_context.property_graph.enter();
        engine.runtime_context.can_present_settled_surfaces()
    }

    #[doc(hidden)]
    pub fn settle_render_feedback(&self) -> JsValue {
        js_value_serde::to_value(&self.engine.borrow().settle_render_feedback())
    }

    /// A normal draw during a scroll may include one recently exposed edge.
    /// A first draw anywhere on the page takes priority over that extension.
    #[doc(hidden)]
    pub fn service_scroll_render_work(&mut self, slice_ms: f64) -> JsValue {
        let allow = self.surface_policy.browser.desktop_chrome_webgpu()
            && !self.startup_hold_input
            && !self.startup_input_pending()
            && slice_ms >= 2.0
            && {
                let plan = self.installed_surfaces.borrow();
                !plan.updating && !plan.has_incoming_first_draw && plan.pending.is_empty()
            };
        self.render_context.allow_scroll_edge(allow);
        let report = self.service_render_work(slice_ms);
        self.render_context.allow_scroll_edge(false);
        report
    }

    /// Opt-in synchronous rendering slice. Returning releases engine/graph
    /// borrows; the host owns any asynchronous continuation and lifetime checks.
    pub fn service_render_work(&mut self, slice_ms: f64) -> JsValue {
        let start = Instant::now();
        // Visible service retains its minimum slice. Optional first draws use
        // the actual grant from the shared host budget, before rounding.
        let plan = self.installed_surfaces.borrow();
        self.render_work.set_incoming_surface_selected(
            slice_ms >= 1.0 && !plan.updating && plan.has_incoming_first_draw,
        );
        self.render_work
            .set_yield_after_visible_replay(self.surface_policy.browser.iphone_safari_webgpu());
        self.render_work.set_finish_incoming(
            self.surface_policy.browser.iphone_safari_webgpu()
                || self.surface_policy.browser.desktop_chrome_webgpu(),
        );
        self.render_work.set_loader_repaint(
            if self.startup_hold_input && !plan.updating && slice_ms >= 1.0 {
                // Chrome spends its ordinary loader turn on cleared rows first.
                // Firefox can also use the post-publication turn earlier in the hold.
                let browser = self.surface_policy.browser;
                self.loader_repaint_window
                    .as_ref()
                    .and_then(|window| window.grant(start, browser.desktop_chrome_webgpu()))
                    .unwrap_or_else(|| browser.loader_repaint())
            } else {
                Default::default()
            },
        );
        drop(plan);
        // A continuation, even in the same refresh, must read the DOM again.
        let layouts = (!self.surface_policy.browser.use_cpu_fallback())
            .then(|| installed_surfaces::LayoutReads::begin(&self.installed_surfaces));
        let report = borrow_mut!(self.engine).service_render_work(
            self.render_context.as_mut(),
            &mut self.render_work,
            &mut self.surface_work_budget,
            slice_ms.clamp(1.0, 8.0),
            || start.elapsed().as_secs_f64() * 1000.0,
        );
        drop(layouts);
        if let Some(window) = &mut self.loader_repaint_window {
            window.observe_draw(&report);
        }
        js_value_serde::to_value(&report)
    }

    /// Ordinary rendering with opt-in CPU phase timing and the early visible
    /// preparation report. No additional rendering or preparation opportunity.
    pub fn render_profiled(&mut self) -> JsValue {
        let start = Instant::now();
        let mut previous = start;
        let mut phases = Vec::new();
        let report = borrow_mut!(self.engine).render_with_surface_preparation(
            self.render_context.as_mut(),
            &mut self.surface_work_budget,
            || start.elapsed().as_secs_f64() * 1000.0,
            &mut |phase| {
                let now = Instant::now();
                phases.push((phase, (now - previous).as_secs_f64() * 1000.0));
                previous = now;
            },
        );
        js_value_serde::to_value(&(phases, report))
    }

    /// Prepare and submit tiles from settled scene state with a cooperative CPU
    /// allowance. Drawing hooks may capture cold content, but this never advances
    /// the application clock or runs component lifecycle handlers.
    pub fn present_ready_surfaces(&mut self) -> JsValue {
        let start = Instant::now();
        let report = borrow!(self.engine).present_settled_surfaces(
            self.render_context.as_mut(),
            &mut self.surface_work_budget,
            || start.elapsed().as_secs_f64() * 1000.0,
        );
        js_value_serde::to_value(&report)
    }

    pub fn set_surface_ready_callback(&mut self, callback: Option<js_sys::Function>) {
        self.render_context
            .set_surface_ready_callback(callback.map(|callback| {
                Rc::new(move || {
                    let _ = callback.call0(&JsValue::NULL);
                }) as Rc<dyn Fn()>
            }));
    }

    pub fn startup_input_pending(&self) -> bool {
        !self.startup_input.is_empty()
    }

    /// Replay one frozen application event per host frame after input is released,
    /// including during background mounting. Feedback continues to bypass this queue.
    pub fn replay_startup_input(&mut self) {
        if self.startup_hold_input {
            return;
        }
        let Some((event, snapshot)) = self.startup_input.pop_front() else {
            return;
        };
        let context = self.engine.borrow().runtime_context.clone();
        let _guard = context.replay_startup_input(snapshot);
        match event {
            StartupEvent::Interrupt(interrupt, payload) => {
                self.dispatch_interrupt(interrupt, &payload);
            }
            StartupEvent::Scroll {
                id,
                delta_x,
                delta_y,
            } => {
                if let Some(node) = context
                    .get_expanded_node_by_eid(id)
                    .filter(|n| context.accepts_startup_input(n))
                {
                    node.dispatch_scroll(
                        Event::new(Scroll { delta_x, delta_y }),
                        &context.globals(),
                        &context,
                    );
                }
            }
        }
    }

    pub fn startup_pending(&self) -> bool {
        self.engine.borrow().startup_pending()
    }

    /// Release queued and live application input after the loader exits.
    /// With WebGPU first-viewport startup, `publish_application` can already
    /// have started the animation clock while mounting continues.
    pub fn finish_startup_presentation(&mut self) {
        if self.startup_hold_input && self.surface_policy.browser.prepare_loader_shaders() {
            self.engine
                .borrow()
                .runtime_context
                .collect_loader_pipelines(false);
        }
        self.loader_repaint_window = None;
        self.startup_hold_input = false;
    }

    pub fn prepare_startup_presentation(&mut self) -> bool {
        self.drain_render_surface_updates();
        self.engine.borrow_mut().prepare_startup_presentation()
    }

    pub fn accept_startup_measurements(&mut self) -> bool {
        self.engine.borrow_mut().accept_startup_measurements()
    }

    pub fn admission_display_hit(&self, x: f64, y: f64) -> JsValue {
        let e = self.engine.borrow();
        let Ok(_scope) = self.displayed_input_scope() else {
            return JsValue::NULL;
        };
        let ids: Vec<_> = e
            .runtime_context
            .get_elements_beneath_ray(None, Point2::new(x, y), true, vec![], false)
            .into_iter()
            .map(|n| n.id.to_u32())
            .collect();
        js_value_serde::to_value(&ids)
    }
    pub fn prepare_background_mounting(&self, at: f64) {
        let engine = self.engine.borrow();
        // Groups share spatial priority while each output can appear as soon as it is ready.
        engine.runtime_context.configure_visible_groups(false);
        engine.enable_indexed_mounts(at);
        engine.share_viewport_demand();
    }

    pub fn begin_background_mounting(&mut self) -> bool {
        let mut engine = self.engine.borrow_mut();
        if !engine.begin_background_mounting() {
            return false;
        }
        engine.prioritize_background_owners();
        true
    }

    pub fn service_background_mounts(&mut self, budget_ms: f64) -> bool {
        let start = Instant::now();
        self.engine
            .borrow_mut()
            .service_background_mounts(budget_ms, || start.elapsed().as_secs_f64() * 1000.0)
    }

    // Called on the first eligible grant of an explicit before-exit hold.
    // Return the per-grant limit in milliseconds. The host owns the deadline.
    #[doc(hidden)]
    pub fn begin_loader_preparation(&mut self, remaining_ms: f64) -> f64 {
        let browser = self.surface_policy.browser;
        if remaining_ms.is_finite() && remaining_ms > 0. {
            self.render_work
                .set_initial_row_repaint_limit(browser.initial_row_repaint_limit());
            self.loader_repaint_window =
                browser
                    .initial_row_repaint_pixels()
                    .map(|max_pixels| LoaderRepaintWindow {
                        began: Instant::now(),
                        duration_ms: remaining_ms,
                        max_pixels,
                        binding: LoaderBinding::Ready,
                        exiting: false,
                    });
        }
        if browser.desktop_chrome_webgpu() {
            self.engine.borrow().extend_loader_mount_lead();
        }
        browser.loader_mount_grant_ms()
    }

    // Ordinary draws during the fade no longer own the row allowance.
    // A publication before input can still finish an unused tablet row or
    // an image that bound after the browser had already spent its row.
    #[doc(hidden)]
    pub fn end_loader_preparation(&mut self) -> bool {
        let browser = self.surface_policy.browser;
        if browser.iphone_safari_webgpu() || browser.ipad_safari_webgpu() {
            if let Some(window) = &mut self.loader_repaint_window {
                window.exiting = true;
                return true;
            }
        }
        self.loader_repaint_window = None;
        false
    }

    pub fn service_loader_mounts(
        &mut self,
        budget_ms: f64,
        nearby_only: bool,
        before_exit: bool,
    ) -> bool {
        let start = Instant::now();
        let engine = &mut *self.engine.borrow_mut();
        let mut remaining = budget_ms;
        // WebKit can wait on the first mapped buffer after a pipeline request.
        // Validation is indivisible. Keep its 15 ms minimum even on browsers
        // with larger mounting grants, and leave the exit animation to mounts.
        if before_exit
            && !nearby_only
            && self.startup_hold_input
            && budget_ms >= DEFAULT_LOADER_GRANT_MS
            && self.surface_policy.browser.prepare_loader_shaders()
        {
            self._renderer_host.prepare_loader_pipeline(engine);
            remaining -= start.elapsed().as_secs_f64() * 1000.;
            if remaining <= 0. {
                return true;
            }
        }
        engine.service_loader_mounts(remaining, nearby_only, || {
            start.elapsed().as_secs_f64() * 1000.
        })
    }

    pub fn admission_can_continue(&self) -> bool {
        self.engine.borrow().admission_can_continue()
    }

    pub fn resume_startup_after_presentation(&mut self) {
        self.engine.borrow_mut().resume_startup_after_presentation();
    }

    /// Advance initial mount/settlement in CPU-budgeted units. Native patches
    /// are available before presentation so the browser can measure text.
    pub fn service_startup(&mut self, budget_ms: f64) -> JsValue {
        self.drain_render_surface_updates();
        let start = Instant::now();
        // The normal tick doesn't run while the loader owns presentation. Give
        // the initial template handshake those existing turns, without making
        // reveal wait for a server or applying a tree reload mid-mount.
        #[cfg(feature = "designtime")]
        let budget_ms = if self.startup_hold_input
            && !self
                .designtime_manager
                .borrow()
                .get_orm()
                .manifest_loaded_from_server
                .get()
        {
            self.handle_recv_designtime();
            (budget_ms - start.elapsed().as_secs_f64() * 1000.0).max(0.0)
        } else {
            budget_ms
        };
        let mut engine = self.engine.borrow_mut();
        let report = engine.service_startup(budget_ms, || start.elapsed().as_secs_f64() * 1000.0);
        let messages = engine.runtime_context.take_native_messages();
        js_value_serde::to_value(&(messages, report))
    }

    /// Consume opt-in CPU startup attribution after mounting completes.
    /// Returns null when disabled, still pending, or already consumed.
    pub fn take_startup_profile(&mut self) -> JsValue {
        js_value_serde::to_value(&self.engine.borrow_mut().take_startup_profile())
    }

    /// Start or reset CPU and retained-render work capture; requires `?pax_work_profile=1`.
    pub fn begin_work_profile(&mut self) -> bool {
        let engine = self.engine.borrow();
        let begun = engine.runtime_context.begin_work_profile();
        self.render_context
            .set_render_work_observer(begun.then(|| engine.runtime_context.render_work_observer()));
        begun
    }

    /// Stop and consume CPU attribution and backend work counts with node identities.
    pub fn take_work_profile(&mut self) -> JsValue {
        self.render_context.set_render_work_observer(None);
        js_value_serde::to_value(&self.engine.borrow().runtime_context.take_work_profile())
    }

    /// Resolve a live expanded-node ID to template coordinates and lifecycle
    /// metadata. Available in release builds; performs no geometry preparation.
    pub fn inspect_node(&self, id: u32) -> JsValue {
        js_value_serde::to_value(&self.engine.borrow().runtime_context.inspect_node(id))
    }

    /// The same tick with opt-in, CPU-side phase timings in milliseconds.
    /// Returns [native messages, [phase, duration] samples, compositing counters, input counters];
    /// these are never GPU timestamps.
    pub fn tick_profiled(&mut self, mount_budget_ms: Option<f64>) -> JsValue {
        if let Some(ms) = mount_budget_ms {
            self.engine.borrow().set_deferred_mount_budget(ms);
        }
        borrow!(self.engine)
            .runtime_context
            .set_occlusion_diagnostics(true);
        let mut previous = Instant::now();
        let mut timings = Vec::new();
        #[cfg(feature = "designtime")]
        self.designtime_tick();
        self.drain_render_surface_updates();
        let mut observe = |phase| {
            let now = Instant::now();
            timings.push((phase, (now - previous).as_secs_f64() * 1000.0));
            previous = now;
        };
        observe("surface_updates");
        let messages = borrow_mut!(self.engine).tick_with_phase_observer(&mut observe);
        let compositing = borrow!(self.engine).runtime_context.occlusion_stats();
        let input = borrow!(self.engine).runtime_context.input_query_stats();
        js_value_serde::to_value(&(messages, timings, compositing, input))
    }

    pub fn observe_device_pixel_ratio(&self, ratio: f64) -> f64 {
        self.engine
            .borrow()
            .runtime_context
            .observe_web_backing_density(ratio)
    }

    pub fn layer_canvas_plan_generation(&self) -> u32 {
        self.engine
            .borrow()
            .runtime_context
            .layer_canvas_plan_generation()
    }

    // Layer indices can be reused before the native batch that moves their
    // overlays is published. Export the destination for the entire plan at once.
    pub fn layer_canvas_owners(&self) -> JsValue {
        let engine = self.engine.borrow();
        let ctx = &engine.runtime_context;
        let owners: Vec<_> = (0..ctx.layer_count.get())
            .map(|layer| ctx.get_layer_scroller_owner(layer).map(|id| id.to_u32()))
            .collect();
        js_value_serde::to_value(&owners)
    }

    pub fn surface_policy_revision(&self) -> u32 {
        self.surface_policy.revision()
    }

    pub fn install_surface_plan(&mut self, value: JsValue) -> Result<(), JsValue> {
        let mut next: installed_surfaces::InstalledSurfacePlan = serde_wasm_bindgen::from_value(value)
            .map_err(|error| JsValue::from_str(&error.to_string()))?;
        let mut installed = self.installed_surfaces.borrow_mut();
        if !installed.accepts(&next) {
            return Err(JsValue::from_str("invalid or stale installed surface plan"));
        }
        next.prepare_residency();
        *installed = next;
        Ok(())
    }

    pub fn begin_surface_plan(&self) {
        self.installed_surfaces.borrow_mut().updating = true;
    }

    pub fn schedule_surfaces(&self, value: JsValue) -> Result<JsValue, JsValue> {
        let mut snapshot: surface_scheduling::Snapshot = serde_wasm_bindgen::from_value(value)
            .map_err(|e| JsValue::from_str(&format!("invalid surface snapshot: {e}")))?;
        if let Some(limit) = self
            .engine
            .borrow()
            .scroller_tiling_policy
            .max_surfaces_per_layer
        {
            // Preserve the lower fallback budget when the global scheduler,
            // rather than independent per-layer windows, selects the work.
            let unavailable = snapshot
                .resources
                .as_ref()
                .map_or(0, |r| r.unavailable_surfaces);
            snapshot.capacity = snapshot.capacity.min(limit.saturating_sub(unavailable));
        }
        if self.surface_policy.browser.ipad_safari_webgpu() {
            if let Some(resources) = &mut snapshot.resources {
                resources.optional_pixel_limit = Some(TABLET_PREPARATION_PIXELS);
            }
        }
        let mut decision = surface_scheduling::schedule(
            snapshot,
            &mut self.surface_activity.borrow_mut(),
            self.surface_preparation.borrow().as_ref(),
            self.surface_policy.browser.limit_speculation(),
            self.surface_policy.browser.iphone_safari_webgpu(),
        )
        .map_err(JsValue::from_str)?;
        // A parked canvas can be absent from the current candidate list.
        if self.surface_policy.browser.iphone_safari_webgpu() {
            let plan = self.installed_surfaces.borrow();
            decision
                .density_layers
                .extend(plan.surfaces.iter().map(|s| s.layer_id));
        }
        self.surface_density
            .borrow_mut()
            .retain(&decision.density_layers);
        // Near-plane magnification can be orders of magnitude larger than the
        // next pose. Keeping that density for the usual shrink delay must not
        // evict currently visible tiles. Replan before installing any surfaces.
        decision.density_replan =
            decision.overloaded && self.surface_density.borrow_mut().release_excess_density();
        Ok(js_value_serde::to_value(&decision))
    }

    pub fn admission_rank_stats(&self) -> JsValue {
        js_value_serde::to_value(&self.engine.borrow().admission_rank_stats())
    }
    pub fn ready_visible_groups(&self) -> JsValue {
        js_value_serde::to_value(&self.engine.borrow().ordered_visible_groups())
    }
    pub fn open_visible_group(&self, id: u32, epoch: f64) -> bool {
        self.engine
            .borrow()
            .runtime_context
            .open_visible_group(id, epoch as u64)
    }
    pub fn has_inert_content(&self) -> bool {
        self.engine.borrow().runtime_context.has_inert_content()
    }
    pub fn inert_native_group_members(&self, ids: &[u32]) -> Vec<u32> {
        self.engine
            .borrow()
            .runtime_context
            .inert_native_group_members(ids)
    }
    pub fn hidden_native_group_members(&self, ids: &[u32]) -> Vec<u32> {
        self.engine
            .borrow()
            .runtime_context
            .hidden_native_group_members(ids)
    }
    pub fn admission_group_diagnostics(&self) -> JsValue {
        js_value_serde::to_value(
            &self
                .engine
                .borrow()
                .runtime_context
                .admission_group_diagnostics(),
        )
    }
    pub fn visible_group_progress(&self) -> Vec<u32> {
        self.engine
            .borrow()
            .runtime_context
            .visible_group_progress()
            .to_vec()
    }
    #[cfg(feature = "profiling")]
    pub fn has_runnable_background_mount(&self) -> bool {
        self.engine.borrow().has_runnable_background_mount()
    }

    #[doc(hidden)]
    pub fn set_synchronous_frame_masks(&self, enabled: bool) {
        self.engine
            .borrow()
            .runtime_context
            .set_synchronous_frame_masks(enabled);
    }

    #[cfg(feature = "profiling")]
    pub fn configure_projected_heights(&self, enabled: bool) {
        self.engine.borrow().configure_projected_heights(enabled);
    }
    #[cfg(feature = "profiling")]
    pub fn inspect_projected_heights(&self) -> JsValue {
        js_value_serde::to_value(&self.engine.borrow().runtime_context.inspect_projected_heights())
    }
    #[cfg(feature = "profiling")]
    pub fn check_mount_selection(&self, limit: u32, stride: u32) {
        self.engine.borrow().check_mount_selection(limit, stride);
    }
    pub fn mount_scroll_intent(&self, host: Option<u32>, dx: f64, dy: f64) {
        self.engine.borrow().mount_scroll_intent(host, dx, dy);
    }
    pub fn live_mount_counts(&self) -> JsValue {
        js_value_serde::to_value(&self.engine.borrow().live_mount_counts())
    }
    #[cfg(feature = "profiling")]
    pub fn start_selection_capture(&self, base: f64, maximum: usize) {
        pax_runtime::engine::startup::selection_capture::start(
            &self.engine.borrow().runtime_context,
            base,
            maximum,
        );
    }
    #[cfg(feature = "profiling")]
    pub fn selection_observation(&self, serial: u32) {
        pax_runtime::engine::startup::selection_capture::observation(&self.engine.borrow().runtime_context, serial);
    }
    #[cfg(feature = "profiling")]
    pub fn finish_selection_capture(&self) -> JsValue {
        let report = pax_runtime::engine::startup::selection_capture::finish(
            &self.engine.borrow().runtime_context,
        );
        js_value_serde::to_value(&report)
    }
    pub fn background_counts(&self) -> JsValue {
        js_value_serde::to_value(&self.engine.borrow().background_counts())
    }

    pub fn prepare_surface_hosts(&self, value: JsValue) -> Result<JsValue, JsValue> {
        let rows = Reflect::get(&value, &JsValue::from_str("rows"))?
            .dyn_into::<js_sys::Float64Array>()
            .map_err(|_| JsValue::from_str("expected Float64Array preparation host rows"))?;
        let snapshot: surface_scheduling::PreparationSnapshot<String> =
            serde_wasm_bindgen::from_value(value)
                .map_err(|e| JsValue::from_str(&format!("invalid preparation snapshot: {e}")))?;
        let snapshot = snapshot
            .with_rows(&rows.to_vec())
            .map_err(JsValue::from_str)?;
        let mount_inputs = self
            .engine
            .borrow()
            .has_indexed_mounts()
            .then(|| snapshot.mount_inputs());
        let allow_reserve = !self.engine.borrow().startup_pending();
        let mut prepared = surface_scheduling::prepare(
            snapshot,
            &mut self.surface_activity.borrow_mut(),
            &mut self.surface_preparation_latency.borrow_mut(),
            self.surface_preparation.borrow().as_ref(),
            self.surface_policy.browser.desktop_chrome_webgpu(),
        )
        .map_err(JsValue::from_str)?;
        if let Some((viewport, observed)) = mount_inputs {
            prepared.demand = self.engine.borrow().observe_mount_hosts_with_policy(
                prepared.now,
                viewport,
                &prepared.hosts,
                &observed,
                prepared.policy,
            );
        }
        if allow_reserve {
            prepared.extend_nested_reserve(&self.surface_activity.borrow());
        } else if self.surface_policy.browser.defer_sideways_startup() {
            prepared.defer_sideways_startup = true;
        }
        prepared.prime_page_rows = self.startup_hold_input
            && self.surface_policy.browser.iphone_safari_webgpu()
            && self.loader_repaint_window.as_ref().is_some_and(|window| {
                !window.exiting && window.began.elapsed().as_secs_f64() * 1000. < window.duration_ms
            });
        let result = js_value_serde::to_value(&prepared.summaries());
        *self.surface_preparation.borrow_mut() = Some(prepared);
        Ok(result)
    }

    pub fn get_layer_canvas_plan(&self, layer: usize) -> JsValue {
        self.get_layer_canvas_plan_for_transform(layer, 1.0, 0.0, 0.0, 1.0, 0.0)
    }

    pub fn get_layer_canvas_plan_for_transform(
        &self,
        layer: usize,
        a: f64,
        b: f64,
        c: f64,
        d: f64,
        now: f64,
    ) -> JsValue {
        let engine = self.engine.borrow();
        let ctx = &engine.runtime_context;
        let base_density = ctx.web_backing_density();
        let owner = ctx
            .get_layer_scroller_owner(layer)
            .and_then(|id| ctx.get_expanded_node_by_eid(id));
        let projected_density = if let Some(owner) =
            owner.filter(|node| node.has_perspective_camera())
        {
            let bounds = owner.transform_and_bounds.get().bounds;
            let viewport = ctx.globals().viewport.get().bounds;
            ctx.presented_projection_for_node(&owner)
                .and_then(|plane| {
                    plane.magnification_bound(
                        kurbo::Rect::new(0., 0., bounds.0, bounds.1),
                        Some(kurbo::Rect::new(0., 0., viewport.0, viewport.1)),
                    )
                })
                .map(|scale| [scale * base_density; 2])
        } else {
            pax_runtime::engine::surface_scheduling::projected_density([a, b, c, d], base_density)
        };
        let Some(density) = projected_density else {
            return js_value_serde::to_value(&WebLayerCanvasPlan {
                layer_id: layer,
                active: false,
                density_pending: false,
                surfaces: Vec::new(),
            });
        };
        let owner_id = ctx
            .get_layer_scroller_owner(layer)
            .map(|owner| owner.to_u32());
        let defer_shrink = self.surface_policy.browser.desktop_chrome_webgpu()
            && owner_id.is_some_and(|id| {
                self.surface_preparation.borrow().as_ref().is_some_and(|p| {
                    p.now == now && p.defer_nested_shrink(id, &self.surface_activity.borrow())
                })
            });
        let (density, density_pending) = self.surface_density.borrow_mut().observe_during_scroll(
            layer,
            owner_id,
            density,
            now,
            defer_shrink,
        );
        // The legacy square tile grid uses the conservative axis; actual
        // backings retain independent X/Y density under orthogonal transforms.
        let dpr = density[0].max(density[1]);

        let plan = if let Some(owner) = ctx.get_layer_scroller_owner(layer) {
            let scroller_id = owner.to_u32();
            let Some(state) = ctx.get_scroller_surface_state(scroller_id) else {
                return JsValue::NULL;
            };
            let host_signature = format!("scroller:{scroller_id}");
            let mut viewport_width = state.viewport_width;
            let mut viewport_height = state.viewport_height;
            let mut scroll_x = if state.presentation_scroll_x.is_finite() {
                state.presentation_scroll_x
            } else {
                state.scroll_x
            };
            let mut scroll_y = if state.presentation_scroll_y.is_finite() {
                state.presentation_scroll_y
            } else {
                state.scroll_y
            };
            if ctx.get_root_scroller_id() == Some(scroller_id) {
                if let Some(visual) = ctx.get_visual_viewport_state() {
                    viewport_width = visual.width;
                    viewport_height = visual.height;
                    scroll_x = visual.page_scroll_x;
                    scroll_y = visual.page_scroll_y;
                }
            }
            if ctx.layer_has_canvas_drawables(layer) {
                let preparation = self.surface_preparation.borrow();
                if let Some(prepared) = preparation.as_ref().filter(|p| p.now == now) {
                    let Some(host) = prepared.hosts.get(&scroller_id) else {
                        return JsValue::NULL;
                    };
                    let prepared_plan = &prepared.plans[&scroller_id];
                    if prepared_plan.unavailable_reason.is_some() {
                        return js_value_serde::to_value(&WebLayerCanvasPlan {
                            layer_id: layer,
                            active: false,
                            density_pending: false,
                            surfaces: Vec::new(),
                        });
                    }
                    use pax_runtime::engine::{
                        layer_tiling::scroller_canvas_plan_for_coverage_at_origin,
                        surface_scheduling::CoverageRect,
                    };
                    let policy = self
                        .surface_policy
                        .prepared_tiling_policy(layer, engine.scroller_tiling_policy);
                    let plan_for = |coverage, signature| {
                        scroller_canvas_plan_for_coverage_at_origin(
                            layer,
                            signature,
                            host.content,
                            host.content_origin,
                            host.geometry.viewport,
                            coverage,
                            dpr,
                            policy,
                        )
                    };
                    let returning = prepared
                        .return_region(scroller_id)
                        .map(|region| plan_for(region, host_signature.clone()));
                    let mut plan = plan_for(prepared_plan.prepared, host_signature);
                    if let Some(returning) = returning {
                        // Enumerate two small rectangles. A long jump must never
                        // allocate descriptors for the intervening scroll range.
                        plan.surfaces
                            .extend(returning.surfaces.into_iter().filter(|s| {
                                !prepared_plan.prepared.intersects(CoverageRect {
                                    left: s.left,
                                    top: s.top,
                                    right: s.left + s.width,
                                    bottom: s.top + s.height,
                                })
                            }));
                    }
                    plan
                } else {
                    // A translated pane needs the matching preparation transaction;
                    // the legacy modulo-slot fallback uses a different tile identity.
                    if state.content_origin != [0.0; 2] {
                        return JsValue::NULL;
                    }
                    scroller_canvas_plan_with_policy(
                        layer,
                        host_signature,
                        state.content_width,
                        state.content_height,
                        viewport_width,
                        viewport_height,
                        scroll_x,
                        scroll_y,
                        dpr,
                        engine.scroller_tiling_policy,
                    )
                }
            } else {
                LayerCanvasPlan {
                    layer_id: layer,
                    active: false,
                    surfaces: Vec::new(),
                }
            }
        } else if layer == 0 {
            let viewport = ctx.globals().viewport.get();
            let host_signature = "root".to_string();
            let width = viewport.bounds.0;
            let height = viewport.bounds.1;
            let mut policy = engine.scroller_tiling_policy;
            if self.surface_policy.browser.limit_speculation() {
                // The fixed root has no offscreen runway. Splitting it into
                // scroll-sized tiles duplicates renderers and their attachments
                // without saving backing pixels. Respect the actual device limit.
                let limit = f64::from(self.surface_policy.max_surface_dimension(0));
                policy.max_tile_backing_width = Some(limit);
                policy.max_tile_backing_height = Some(limit);
                policy.max_tile_backing_area = Some(limit * limit);
            }
            scroller_canvas_plan_with_policy(
                layer,
                host_signature,
                width,
                height,
                width,
                height,
                0.0,
                0.0,
                dpr,
                policy,
            )
        } else {
            return JsValue::NULL;
        };

        let mut plan = plan;
        for surface in &mut plan.surfaces {
            surface.id = format!("pax-{}-{}", ctx.property_graph.id(), surface.id);
        }
        js_value_serde::to_value(&WebLayerCanvasPlan::new(
            plan,
            density,
            density_pending,
            &self.surface_policy,
        ))
    }

    pub fn request_layer_screenshot(&mut self, layer: usize, request_id: u32) {
        self.render_context
            .request_layer_screenshot(layer, request_id);
    }

    pub fn take_layer_screenshot(&mut self, layer: usize, request_id: u32) -> JsValue {
        self.render_context
            .take_layer_screenshot(layer, request_id)
            .map(|capture| js_value_serde::to_value(&capture))
            .unwrap_or(JsValue::NULL)
    }

    pub fn take_layer_surface_screenshots(&mut self, layer: usize, request_id: u32) -> JsValue {
        serde_wasm_bindgen::to_value(
            &self
                .render_context
                .take_layer_surface_screenshots(layer, request_id),
        )
        .unwrap_or(JsValue::NULL)
    }

    pub fn take_prepare_app_revisions(&mut self) -> JsValue {
        #[cfg(feature = "designtime")]
        {
            return js_value_serde::to_value(
                &self
                    .designtime_manager
                    .borrow_mut()
                    .take_prepare_app_revisions(),
            );
        }

        #[cfg(not(feature = "designtime"))]
        {
            JsValue::NULL
        }
    }

    /// Starts candidate validation without ticking or rendering the candidate.
    pub fn request_app_revision_activation(&mut self, logic_revision_id: &str) -> bool {
        #[cfg(feature = "designtime")]
        {
            if !self
                .designtime_manager
                .borrow_mut()
                .prime_app_revision(logic_revision_id)
            {
                return false;
            }
            self.handle_recv_designtime();
            return self
                .designtime_manager
                .borrow_mut()
                .request_app_revision_activation(logic_revision_id)
                .unwrap_or_else(|err| {
                    log::warn!("failed to request application revision {logic_revision_id}: {err}");
                    false
                });
        }

        #[cfg(not(feature = "designtime"))]
        {
            let _ = logic_revision_id;
            false
        }
    }

    /// Polls only the designtime transport. Runtime ticks stay suspended until
    /// the host has observed the server's final commit and installs this chassis.
    pub fn poll_app_revision_activation(&mut self, logic_revision_id: &str) -> String {
        #[cfg(feature = "designtime")]
        {
            self.handle_recv_designtime();
            return match self
                .designtime_manager
                .borrow()
                .app_revision_activation_status(logic_revision_id)
            {
                AppRevisionActivationStatus::Unknown => "unknown",
                AppRevisionActivationStatus::Preparing => "preparing",
                AppRevisionActivationStatus::Prepared => "prepared",
                AppRevisionActivationStatus::Committing => "committing",
                AppRevisionActivationStatus::Committed => "committed",
                AppRevisionActivationStatus::Rejected => "rejected",
            }
            .to_string();
        }

        #[cfg(not(feature = "designtime"))]
        {
            let _ = logic_revision_id;
            "unknown".to_string()
        }
    }

    /// Cancels only a preflight activation. Once final commit begins the
    /// designtime gate rejects cancellation and keeps replaying the commit.
    pub fn cancel_app_revision_activation(&mut self, logic_revision_id: &str) -> bool {
        #[cfg(feature = "designtime")]
        {
            return self
                .designtime_manager
                .borrow_mut()
                .cancel_app_revision_activation(logic_revision_id);
        }

        #[cfg(not(feature = "designtime"))]
        {
            let _ = logic_revision_id;
            false
        }
    }

    /// Starts the irreversible final commit for a preflighted revision.
    pub fn activate_app_revision(&mut self, logic_revision_id: &str) -> bool {
        #[cfg(feature = "designtime")]
        {
            return self
                .designtime_manager
                .borrow_mut()
                .activate_app_revision(logic_revision_id)
                .unwrap_or_else(|err| {
                    log::warn!(
                        "failed to activate application revision {logic_revision_id}: {err}"
                    );
                    false
                });
        }

        #[cfg(not(feature = "designtime"))]
        {
            let _ = logic_revision_id;
            false
        }
    }

    pub fn image_loaded(&mut self, path: &str) -> bool {
        self.render_context.image_loaded(path)
    }

    /// Publish one decoded URL image and wake all live consumers of that request.
    /// The browser coalesces in-flight requests; pixel transfer and version change
    /// happen once, not once per mounted Image. Retired nodes are ignored.
    pub fn image_load_complete(
        &mut self,
        path: &str,
        width: usize,
        height: usize,
        rgba: &[u8],
        ids: &[u32],
    ) {
        self.render_context.load_image(path, rgba, width, height);
        let window = self.loader_repaint_window.as_mut();
        image_loading::wake_decoded_images(&borrow!(self.engine), ids, window);
    }

    /// Wake pending consumers of an already-decoded URL without replacing its pixels.
    pub fn image_ready(&mut self, ids: &[u32]) {
        let update = if self.surface_policy.browser.reuse_cached_image_drawings() {
            ImageUpdate::CacheHit(&mut *self.render_context)
        } else {
            ImageUpdate::Refresh
        };
        image_loading::wake_image_nodes(&borrow!(self.engine), ids, update);
    }
}

fn js_field(value: &JsValue, field: &str) -> JsValue {
    Reflect::get(value, &JsValue::from_str(field)).unwrap()
}

fn js_variant(value: &JsValue, variant: &str) -> Option<JsValue> {
    let payload = js_field(value, variant);
    if payload.is_undefined() {
        None
    } else {
        Some(payload)
    }
}

fn js_f64(value: &JsValue, field: &str) -> f64 {
    js_field(value, field).as_f64().unwrap()
}

fn js_u32(value: &JsValue, field: &str) -> u32 {
    js_f64(value, field) as u32
}

fn js_u64(value: &JsValue, field: &str) -> u64 {
    js_f64(value, field) as u64
}

fn js_usize(value: &JsValue, field: &str) -> usize {
    js_f64(value, field) as usize
}

fn js_i64(value: &JsValue, field: &str) -> i64 {
    js_f64(value, field) as i64
}

fn js_bool(value: &JsValue, field: &str) -> bool {
    js_field(value, field).as_bool().unwrap()
}

fn js_string(value: &JsValue, field: &str) -> String {
    js_field(value, field).as_string().unwrap()
}

fn js_optional_string(value: &JsValue, field: &str) -> Option<String> {
    let field = js_field(value, field);
    if field.is_undefined() || field.is_null() {
        None
    } else {
        field.as_string()
    }
}

fn js_optional_f64(value: &JsValue, field: &str) -> Option<f64> {
    let field = js_field(value, field);
    if field.is_undefined() || field.is_null() {
        None
    } else {
        field.as_f64()
    }
}

fn js_optional_u32(value: &JsValue, field: &str) -> Option<u32> {
    js_optional_f64(value, field).map(|value| value as u32)
}

fn js_array(value: &JsValue, field: &str) -> Array {
    Array::from(&js_field(value, field))
}

fn js_string_vec(value: &JsValue, field: &str) -> Vec<String> {
    let values = js_array(value, field);
    let mut out = Vec::with_capacity(values.length() as usize);
    for index in 0..values.length() {
        out.push(values.get(index).as_string().unwrap());
    }
    out
}

fn js_string_multimap(
    value: &JsValue,
    field: &str,
) -> std::collections::HashMap<String, Vec<String>> {
    let query = js_field(value, field);
    let keys = Object::keys(&Object::from(query.clone()));
    let mut out = std::collections::HashMap::new();

    for index in 0..keys.length() {
        let key = keys.get(index).as_string().unwrap();
        let raw_values = Reflect::get(&query, &JsValue::from_str(&key)).unwrap();
        let values = Array::from(&raw_values);
        let mut parsed_values = Vec::with_capacity(values.length() as usize);
        for value_index in 0..values.length() {
            parsed_values.push(values.get(value_index).as_string().unwrap());
        }
        out.insert(key, parsed_values);
    }

    out
}

fn parse_mouse_button(value: &JsValue) -> MouseButtonMessage {
    match value.as_string().unwrap().as_str() {
        "Left" => MouseButtonMessage::Left,
        "Right" => MouseButtonMessage::Right,
        "Middle" => MouseButtonMessage::Middle,
        "Unknown" => MouseButtonMessage::Unknown,
        _ => panic!("unknown mouse button"),
    }
}

fn parse_modifier(value: &JsValue) -> ModifierKeyMessage {
    match value.as_string().unwrap().as_str() {
        "Shift" => ModifierKeyMessage::Shift,
        "Control" => ModifierKeyMessage::Control,
        "Alt" => ModifierKeyMessage::Alt,
        "Command" => ModifierKeyMessage::Command,
        _ => panic!("unknown modifier"),
    }
}

fn parse_modifiers(payload: &JsValue) -> Vec<ModifierKeyMessage> {
    let modifiers = js_array(payload, "modifiers");
    let mut out = Vec::with_capacity(modifiers.length() as usize);
    for index in 0..modifiers.length() {
        out.push(parse_modifier(&modifiers.get(index)));
    }
    out
}

fn parse_touch(value: JsValue) -> TouchMessage {
    TouchMessage {
        x: js_f64(&value, "x"),
        y: js_f64(&value, "y"),
        identifier: js_i64(&value, "identifier"),
        delta_x: js_f64(&value, "delta_x"),
        delta_y: js_f64(&value, "delta_y"),
    }
}

fn parse_touches(payload: &JsValue) -> Vec<TouchMessage> {
    let touches = js_array(payload, "touches");
    let mut out = Vec::with_capacity(touches.length() as usize);
    for index in 0..touches.length() {
        out.push(parse_touch(touches.get(index)));
    }
    out
}

fn parse_mouse_event(payload: &JsValue) -> (f64, f64, MouseButtonMessage, Vec<ModifierKeyMessage>) {
    (
        js_f64(payload, "x"),
        js_f64(payload, "y"),
        parse_mouse_button(&js_field(payload, "button")),
        parse_modifiers(payload),
    )
}

fn parse_image_load_interrupt(payload: &JsValue) -> ImageLoadInterruptArgs {
    if let Some(data) = js_variant(payload, "Data") {
        ImageLoadInterruptArgs::Data(ImageDataArgs {
            id: js_u32(&data, "id"),
            path: js_string(&data, "path"),
            width: js_usize(&data, "width"),
            height: js_usize(&data, "height"),
        })
    } else if let Some(reference) = js_variant(payload, "Reference") {
        ImageLoadInterruptArgs::Reference(ImagePointerArgs {
            id: js_u32(&reference, "id"),
            path: js_string(&reference, "path"),
            image_data: js_u64(&reference, "image_data"),
            image_data_length: js_usize(&reference, "image_data_length"),
            width: js_usize(&reference, "width"),
            height: js_usize(&reference, "height"),
        })
    } else {
        panic!("unknown image interrupt payload")
    }
}

fn parse_photo_picker_asset(value: JsValue) -> PhotoPickerAssetArgs {
    PhotoPickerAssetArgs {
        temp_id: js_string(&value, "temp_id"),
        file_name: js_optional_string(&value, "file_name"),
        mime_type: js_string(&value, "mime_type"),
        byte_size: js_u64(&value, "byte_size"),
        width: js_optional_u32(&value, "width"),
        height: js_optional_u32(&value, "height"),
        source_kind: js_string(&value, "source_kind"),
        handle: js_optional_string(&value, "handle"),
        data: Vec::new(),
    }
}

fn parse_photo_picker_interrupt(payload: &JsValue) -> PhotoPickerInterruptArgs {
    let photos = js_array(payload, "photos");
    let mut out = Vec::with_capacity(photos.length() as usize);
    for index in 0..photos.length() {
        out.push(parse_photo_picker_asset(photos.get(index)));
    }
    PhotoPickerInterruptArgs {
        id: js_u32(payload, "id"),
        request_id: js_u64(payload, "request_id"),
        status: js_string(payload, "status"),
        message: js_optional_string(payload, "message"),
        photos: out,
    }
}

fn fill_photo_picker_bytes_from_js(args: &mut PhotoPickerInterruptArgs, payload: &JsValue) {
    if payload.is_undefined() || payload.is_null() {
        return;
    }
    let byte_arrays = Array::from(payload);
    for index in 0..byte_arrays.length() {
        if let Some(photo) = args.photos.get_mut(index as usize) {
            let bytes = byte_arrays.get(index);
            if !bytes.is_undefined() && !bytes.is_null() {
                photo.data = Uint8Array::new(&bytes).to_vec();
            }
        }
    }
}

fn native_interrupt_from_js(value: JsValue) -> NativeInterrupt {
    if let Some(payload) = js_variant(&value, "ChassisResizeRequestCollection") {
        let collection = Array::from(&payload);
        let mut out = Vec::with_capacity(collection.length() as usize);
        for index in 0..collection.length() {
            let item = collection.get(index);
            out.push(ChassisResizeRequestArgs {
                id: js_u32(&item, "id"),
                width: js_f64(&item, "width"),
                height: js_f64(&item, "height"),
            });
        }
        NativeInterrupt::ChassisResizeRequestCollection(out)
    } else if let Some(payload) = js_variant(&value, "TextMeasurementResponse") {
        NativeInterrupt::TextMeasurementResponse(pax_message::TextMeasurementResponseArgs {
            id: js_u32(&payload, "id"),
            generation: js_u64(&payload, "generation"),
            width: js_f64(&payload, "width"),
            height: js_f64(&payload, "height"),
        })
    } else if js_variant(&value, "SelectStart").is_some() {
        NativeInterrupt::SelectStart(SelectStartArgs {})
    } else if js_variant(&value, "Focus").is_some() {
        NativeInterrupt::Focus(FocusInterruptArgs {})
    } else if let Some(payload) = js_variant(&value, "Tap") {
        NativeInterrupt::Tap(TapInterruptArgs {
            x: js_f64(&payload, "x"),
            y: js_f64(&payload, "y"),
        })
    } else if let Some(payload) = js_variant(&value, "Scroll") {
        NativeInterrupt::Scroll(ScrollInterruptArgs {
            x: js_f64(&payload, "x"),
            y: js_f64(&payload, "y"),
            delta_x: js_f64(&payload, "delta_x"),
            delta_y: js_f64(&payload, "delta_y"),
        })
    } else if let Some(payload) = js_variant(&value, "TouchStart") {
        NativeInterrupt::TouchStart(TouchStartInterruptArgs {
            touches: parse_touches(&payload),
        })
    } else if let Some(payload) = js_variant(&value, "TouchMove") {
        NativeInterrupt::TouchMove(TouchMoveInterruptArgs {
            touches: parse_touches(&payload),
        })
    } else if let Some(payload) = js_variant(&value, "TouchEnd") {
        NativeInterrupt::TouchEnd(TouchEndInterruptArgs {
            touches: parse_touches(&payload),
        })
    } else if let Some(payload) = js_variant(&value, "TouchCancel") {
        NativeInterrupt::TouchCancel(TouchCancelInterruptArgs {
            touches: parse_touches(&payload),
        })
    } else if let Some(payload) = js_variant(&value, "KeyDown") {
        NativeInterrupt::KeyDown(KeyDownInterruptArgs {
            key: js_string(&payload, "key"),
            modifiers: parse_modifiers(&payload),
            is_repeat: js_bool(&payload, "is_repeat"),
        })
    } else if let Some(payload) = js_variant(&value, "KeyUp") {
        NativeInterrupt::KeyUp(KeyUpInterruptArgs {
            key: js_string(&payload, "key"),
            modifiers: parse_modifiers(&payload),
            is_repeat: js_bool(&payload, "is_repeat"),
        })
    } else if let Some(payload) = js_variant(&value, "KeyPress") {
        NativeInterrupt::KeyPress(KeyPressInterruptArgs {
            key: js_string(&payload, "key"),
            modifiers: parse_modifiers(&payload),
            is_repeat: js_bool(&payload, "is_repeat"),
        })
    } else if let Some(payload) = js_variant(&value, "Click") {
        let (x, y, button, modifiers) = parse_mouse_event(&payload);
        NativeInterrupt::Click(ClickInterruptArgs {
            x,
            y,
            button,
            modifiers,
        })
    } else if let Some(payload) = js_variant(&value, "DoubleClick") {
        let (x, y, button, modifiers) = parse_mouse_event(&payload);
        NativeInterrupt::DoubleClick(DoubleClickInterruptArgs {
            x,
            y,
            button,
            modifiers,
        })
    } else if let Some(payload) = js_variant(&value, "MouseMove") {
        let (x, y, button, modifiers) = parse_mouse_event(&payload);
        NativeInterrupt::MouseMove(MouseMoveInterruptArgs {
            x,
            y,
            button,
            modifiers,
        })
    } else if let Some(payload) = js_variant(&value, "Wheel") {
        NativeInterrupt::Wheel(WheelInterruptArgs {
            x: js_f64(&payload, "x"),
            y: js_f64(&payload, "y"),
            delta_x: js_f64(&payload, "delta_x"),
            delta_y: js_f64(&payload, "delta_y"),
            modifiers: parse_modifiers(&payload),
        })
    } else if let Some(payload) = js_variant(&value, "MouseDown") {
        let (x, y, button, modifiers) = parse_mouse_event(&payload);
        NativeInterrupt::MouseDown(MouseDownInterruptArgs {
            x,
            y,
            button,
            modifiers,
        })
    } else if let Some(payload) = js_variant(&value, "MouseUp") {
        let (x, y, button, modifiers) = parse_mouse_event(&payload);
        NativeInterrupt::MouseUp(MouseUpInterruptArgs {
            x,
            y,
            button,
            modifiers,
        })
    } else if let Some(payload) = js_variant(&value, "MouseCancel") {
        let (x, y, button, modifiers) = parse_mouse_event(&payload);
        NativeInterrupt::MouseCancel(MouseUpInterruptArgs {
            x,
            y,
            button,
            modifiers,
        })
    } else if let Some(payload) = js_variant(&value, "ContextMenu") {
        let (x, y, button, modifiers) = parse_mouse_event(&payload);
        NativeInterrupt::ContextMenu(ContextMenuInterruptArgs {
            x,
            y,
            button,
            modifiers,
        })
    } else if let Some(payload) = js_variant(&value, "MeshLoaded") {
        NativeInterrupt::MeshLoaded {
            request: js_u32(&payload, "request"),
            data: Vec::new(),
            error: js_optional_string(&payload, "error"),
        }
    } else if let Some(payload) = js_variant(&value, "Image") {
        NativeInterrupt::Image(parse_image_load_interrupt(&payload))
    } else if let Some(payload) = js_variant(&value, "AddedLayer") {
        NativeInterrupt::AddedLayer(AddedLayerArgs {
            num_layers_added: js_u32(&payload, "num_layers_added"),
            layer_id: js_optional_u32(&payload, "layer_id"),
        })
    } else if let Some(payload) = js_variant(&value, "TextInput") {
        NativeInterrupt::TextInput(TextInputArgs {
            text: js_string(&payload, "text"),
            id: js_u32(&payload, "id"),
        })
    } else if let Some(payload) = js_variant(&value, "FormCheckboxToggle") {
        NativeInterrupt::FormCheckboxToggle(FormCheckboxToggleArgs {
            state: js_bool(&payload, "state"),
            id: js_u32(&payload, "id"),
        })
    } else if let Some(payload) = js_variant(&value, "FormDropdownChange") {
        NativeInterrupt::FormDropdownChange(FormDropdownChangeArgs {
            id: js_u32(&payload, "id"),
            selected_id: js_u32(&payload, "selected_id"),
        })
    } else if let Some(payload) = js_variant(&value, "FormSliderChange") {
        NativeInterrupt::FormSliderChange(FormSliderChangeArgs {
            id: js_u32(&payload, "id"),
            value: js_f64(&payload, "value"),
        })
    } else if let Some(payload) = js_variant(&value, "FormRadioListChange") {
        NativeInterrupt::FormRadioListChange(FormRadioListChangeArgs {
            id: js_u32(&payload, "id"),
            selected_id: js_u32(&payload, "selected_id"),
        })
    } else if let Some(payload) = js_variant(&value, "FormTextboxChange") {
        NativeInterrupt::FormTextboxChange(FormTextboxChangeArgs {
            text: js_string(&payload, "text"),
            id: js_u32(&payload, "id"),
        })
    } else if let Some(payload) = js_variant(&value, "FormTextboxSubmit") {
        NativeInterrupt::FormTextboxSubmit(FormTextboxSubmitArgs {
            text: js_string(&payload, "text"),
            id: js_u32(&payload, "id"),
        })
    } else if let Some(payload) = js_variant(&value, "FormTextboxInput") {
        NativeInterrupt::FormTextboxInput(FormTextboxInputArgs {
            edit_revision: js_optional_u32(&payload, "edit_revision"),
            text: js_string(&payload, "text"),
            id: js_u32(&payload, "id"),
        })
    } else if let Some(payload) = js_variant(&value, "FormButtonClick") {
        NativeInterrupt::FormButtonClick(FormButtonClickArgs {
            id: js_u32(&payload, "id"),
        })
    } else if let Some(payload) = js_variant(&value, "PhotoPicker") {
        NativeInterrupt::PhotoPicker(parse_photo_picker_interrupt(&payload))
    } else if let Some(payload) =
        js_variant(&value, "ScrollerPosition").or_else(|| js_variant(&value, "Scrollbar"))
    {
        NativeInterrupt::ScrollerPosition(ScrollerPositionInterruptArgs {
            id: js_u32(&payload, "id"),
            scroll_x: js_f64(&payload, "scroll_x"),
            scroll_y: js_f64(&payload, "scroll_y"),
            presentation_scroll_x: js_optional_f64(&payload, "presentation_scroll_x"),
            presentation_scroll_y: js_optional_f64(&payload, "presentation_scroll_y"),
            scroll_revision_x: js_optional_u32(&payload, "scroll_revision_x"),
            scroll_revision_y: js_optional_u32(&payload, "scroll_revision_y"),
            user_scrolling_x: js_field(&payload, "user_scrolling_x").as_bool(),
        })
    } else if let Some(payload) = js_variant(&value, "BrowserConfig") {
        NativeInterrupt::BrowserConfig(BrowserConfigInterruptArgs {
            allow_scroller_vector_layers: js_bool(&payload, "allow_scroller_vector_layers"),
            allow_nested_scroller_vector_layers: js_bool(
                &payload,
                "allow_nested_scroller_vector_layers",
            ),
        })
    } else if let Some(payload) = js_variant(&value, "RenderSurfaceUpdate") {
        NativeInterrupt::RenderSurfaceUpdate(RenderSurfaceUpdateArgs {
            layer_id: js_optional_u32(&payload, "layer_id"),
        })
    } else if let Some(payload) = js_variant(&value, "ViewportResize") {
        NativeInterrupt::ViewportResize(ViewportResizeArgs {
            width: js_f64(&payload, "width"),
            height: js_f64(&payload, "height"),
        })
    } else if let Some(payload) = js_variant(&value, "RouteChange") {
        NativeInterrupt::RouteChange(RouteChangeInterruptArgs {
            path_segments: js_string_vec(&payload, "path_segments"),
            query: js_string_multimap(&payload, "query"),
            fragment: js_optional_string(&payload, "fragment"),
        })
    } else if js_variant(&value, "VisualViewportDetached").is_some() {
        NativeInterrupt::VisualViewportDetached
    } else if let Some(payload) = js_variant(&value, "VisualViewportUpdate") {
        NativeInterrupt::VisualViewportUpdate(VisualViewportUpdateArgs {
            width: js_f64(&payload, "width"),
            height: js_f64(&payload, "height"),
            offset_x: js_f64(&payload, "offset_x"),
            offset_y: js_f64(&payload, "offset_y"),
            page_scroll_x: js_f64(&payload, "page_scroll_x"),
            page_scroll_y: js_f64(&payload, "page_scroll_y"),
        })
    } else if let Some(payload) = js_variant(&value, "Gyro") {
        NativeInterrupt::Gyro(GyroInterruptArgs {
            x: js_f64(&payload, "x"),
            y: js_f64(&payload, "y"),
            z: js_f64(&payload, "z"),
        })
    } else if let Some(payload) = js_variant(&value, "Accel") {
        NativeInterrupt::Accel(AccelInterruptArgs {
            x: js_f64(&payload, "x"),
            y: js_f64(&payload, "y"),
            z: js_f64(&payload, "z"),
        })
    } else if let Some(payload) = js_variant(&value, "DropFile") {
        NativeInterrupt::DropFile(DropFileArgs {
            x: js_f64(&payload, "x"),
            y: js_f64(&payload, "y"),
            name: js_string(&payload, "name"),
            mime_type: js_string(&payload, "mime_type"),
            size: js_u64(&payload, "size"),
        })
    } else if let Some(payload) = js_variant(&value, "Screenshot") {
        NativeInterrupt::Screenshot(parse_image_load_interrupt(&payload))
    } else {
        panic!("unknown native interrupt")
    }
}

mod js_value_serde {
    use super::*;
    use pax_message::serde::ser::{
        self, SerializeMap, SerializeSeq, SerializeStruct, SerializeStructVariant, SerializeTuple,
        SerializeTupleStruct, SerializeTupleVariant,
    };
    use pax_message::serde::Serialize;
    use std::fmt;

    #[derive(Debug)]
    pub struct JsSerializeError;

    impl ser::Error for JsSerializeError {
        fn custom<T: fmt::Display>(_msg: T) -> Self {
            JsSerializeError
        }
    }

    impl fmt::Display for JsSerializeError {
        fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("failed to serialize value to JsValue")
        }
    }

    impl std::error::Error for JsSerializeError {}

    type Result<T> = std::result::Result<T, JsSerializeError>;

    pub fn to_value<T: Serialize + ?Sized>(value: &T) -> JsValue {
        value.serialize(&JsSerializer).unwrap_or(JsValue::NULL)
    }

    struct JsSerializer;

    fn set_field(target: &Object, key: &str, value: JsValue) -> Result<()> {
        Reflect::set(target.as_ref(), &JsValue::from_str(key), &value)
            .map(|_| ())
            .map_err(|_| JsSerializeError)
    }

    // Per-frame host plans repeat the same field names for every tile.
    // Decode each static key once. Keep dynamic map keys and values out of the cache.
    fn set_static_field(target: &Object, key: &'static str, value: JsValue) -> Result<()> {
        thread_local! {
            static KEYS: std::cell::RefCell<HashMap<&'static str, JsValue>> = Default::default();
        }
        let name = KEYS.with(|keys| {
            keys.borrow_mut()
                .entry(key)
                .or_insert_with(|| JsValue::from_str(key))
                .clone()
        });
        Reflect::set(target.as_ref(), &name, &value)
            .map(|_| ())
            .map_err(|_| JsSerializeError)
    }

    fn variant_object(variant: &'static str, value: JsValue) -> Result<JsValue> {
        let object = Object::new();
        set_static_field(&object, variant, value)?;
        Ok(object.into())
    }

    pub struct JsArraySerializer {
        array: Array,
    }

    impl JsArraySerializer {
        fn new() -> Self {
            Self {
                array: Array::new(),
            }
        }

        fn push<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<()> {
            self.array.push(&value.serialize(&JsSerializer)?);
            Ok(())
        }

        fn into_js(self) -> JsValue {
            self.array.into()
        }
    }

    impl SerializeSeq for JsArraySerializer {
        type Ok = JsValue;
        type Error = JsSerializeError;

        fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<()> {
            self.push(value)
        }

        fn end(self) -> Result<JsValue> {
            Ok(self.into_js())
        }
    }

    impl SerializeTuple for JsArraySerializer {
        type Ok = JsValue;
        type Error = JsSerializeError;

        fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<()> {
            self.push(value)
        }

        fn end(self) -> Result<JsValue> {
            Ok(self.into_js())
        }
    }

    impl SerializeTupleStruct for JsArraySerializer {
        type Ok = JsValue;
        type Error = JsSerializeError;

        fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<()> {
            self.push(value)
        }

        fn end(self) -> Result<JsValue> {
            Ok(self.into_js())
        }
    }

    pub struct JsTupleVariantSerializer {
        variant: &'static str,
        inner: JsArraySerializer,
    }

    impl SerializeTupleVariant for JsTupleVariantSerializer {
        type Ok = JsValue;
        type Error = JsSerializeError;

        fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<()> {
            self.inner.push(value)
        }

        fn end(self) -> Result<JsValue> {
            variant_object(self.variant, self.inner.into_js())
        }
    }

    pub struct JsObjectSerializer {
        object: Object,
    }

    impl JsObjectSerializer {
        fn new() -> Self {
            Self {
                object: Object::new(),
            }
        }
    }

    impl SerializeStruct for JsObjectSerializer {
        type Ok = JsValue;
        type Error = JsSerializeError;

        fn serialize_field<T: ?Sized + Serialize>(
            &mut self,
            key: &'static str,
            value: &T,
        ) -> Result<()> {
            set_static_field(&self.object, key, value.serialize(&JsSerializer)?)
        }

        fn end(self) -> Result<JsValue> {
            Ok(self.object.into())
        }
    }

    pub struct JsStructVariantSerializer {
        variant: &'static str,
        inner: JsObjectSerializer,
    }

    impl SerializeStructVariant for JsStructVariantSerializer {
        type Ok = JsValue;
        type Error = JsSerializeError;

        fn serialize_field<T: ?Sized + Serialize>(
            &mut self,
            key: &'static str,
            value: &T,
        ) -> Result<()> {
            self.inner.serialize_field(key, value)
        }

        fn end(self) -> Result<JsValue> {
            variant_object(self.variant, self.inner.end()?)
        }
    }

    pub struct JsMapSerializer {
        object: Object,
        next_key: Option<String>,
    }

    impl JsMapSerializer {
        fn new() -> Self {
            Self {
                object: Object::new(),
                next_key: None,
            }
        }
    }

    impl SerializeMap for JsMapSerializer {
        type Ok = JsValue;
        type Error = JsSerializeError;

        fn serialize_key<T: ?Sized + Serialize>(&mut self, key: &T) -> Result<()> {
            self.next_key = key.serialize(&JsSerializer)?.as_string();
            if self.next_key.is_some() {
                Ok(())
            } else {
                Err(JsSerializeError)
            }
        }

        fn serialize_value<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<()> {
            let key = self.next_key.take().ok_or(JsSerializeError)?;
            set_field(&self.object, &key, value.serialize(&JsSerializer)?)
        }

        fn end(self) -> Result<JsValue> {
            Ok(self.object.into())
        }
    }

    macro_rules! serialize_number {
        ($($name:ident($ty:ty);)*) => {
            $(
                fn $name(self, value: $ty) -> Result<JsValue> {
                    Ok(JsValue::from_f64(value as f64))
                }
            )*
        };
    }

    impl ser::Serializer for &JsSerializer {
        type Ok = JsValue;
        type Error = JsSerializeError;
        type SerializeSeq = JsArraySerializer;
        type SerializeTuple = JsArraySerializer;
        type SerializeTupleStruct = JsArraySerializer;
        type SerializeTupleVariant = JsTupleVariantSerializer;
        type SerializeMap = JsMapSerializer;
        type SerializeStruct = JsObjectSerializer;
        type SerializeStructVariant = JsStructVariantSerializer;

        fn serialize_bool(self, value: bool) -> Result<JsValue> {
            Ok(JsValue::from_bool(value))
        }

        serialize_number! {
            serialize_i8(i8);
            serialize_i16(i16);
            serialize_i32(i32);
            serialize_i64(i64);
            serialize_i128(i128);
            serialize_u8(u8);
            serialize_u16(u16);
            serialize_u32(u32);
            serialize_u64(u64);
            serialize_u128(u128);
            serialize_f32(f32);
            serialize_f64(f64);
        }

        fn serialize_char(self, value: char) -> Result<JsValue> {
            Ok(JsValue::from_str(&value.to_string()))
        }

        fn serialize_str(self, value: &str) -> Result<JsValue> {
            Ok(JsValue::from_str(value))
        }

        fn serialize_bytes(self, value: &[u8]) -> Result<JsValue> {
            // Copy packed payloads once. Borrowing a view of Wasm memory would
            // leave queued patches pointing at reused storage after this tick.
            Ok(Uint8Array::from(value).into())
        }

        fn serialize_none(self) -> Result<JsValue> {
            Ok(JsValue::NULL)
        }

        fn serialize_some<T: ?Sized + Serialize>(self, value: &T) -> Result<JsValue> {
            value.serialize(self)
        }

        fn serialize_unit(self) -> Result<JsValue> {
            Ok(JsValue::NULL)
        }

        fn serialize_unit_struct(self, _name: &'static str) -> Result<JsValue> {
            Ok(JsValue::NULL)
        }

        fn serialize_unit_variant(
            self,
            _name: &'static str,
            _variant_index: u32,
            variant: &'static str,
        ) -> Result<JsValue> {
            Ok(JsValue::from_str(variant))
        }

        fn serialize_newtype_struct<T: ?Sized + Serialize>(
            self,
            _name: &'static str,
            value: &T,
        ) -> Result<JsValue> {
            value.serialize(self)
        }

        fn serialize_newtype_variant<T: ?Sized + Serialize>(
            self,
            _name: &'static str,
            _variant_index: u32,
            variant: &'static str,
            value: &T,
        ) -> Result<JsValue> {
            variant_object(variant, value.serialize(self)?)
        }

        fn serialize_seq(self, _len: Option<usize>) -> Result<JsArraySerializer> {
            Ok(JsArraySerializer::new())
        }

        fn serialize_tuple(self, _len: usize) -> Result<JsArraySerializer> {
            Ok(JsArraySerializer::new())
        }

        fn serialize_tuple_struct(
            self,
            _name: &'static str,
            _len: usize,
        ) -> Result<JsArraySerializer> {
            Ok(JsArraySerializer::new())
        }

        fn serialize_tuple_variant(
            self,
            _name: &'static str,
            _variant_index: u32,
            variant: &'static str,
            _len: usize,
        ) -> Result<JsTupleVariantSerializer> {
            Ok(JsTupleVariantSerializer {
                variant,
                inner: JsArraySerializer::new(),
            })
        }

        fn serialize_map(self, _len: Option<usize>) -> Result<JsMapSerializer> {
            Ok(JsMapSerializer::new())
        }

        fn serialize_struct(self, _name: &'static str, _len: usize) -> Result<JsObjectSerializer> {
            Ok(JsObjectSerializer::new())
        }

        fn serialize_struct_variant(
            self,
            _name: &'static str,
            _variant_index: u32,
            variant: &'static str,
            _len: usize,
        ) -> Result<JsStructVariantSerializer> {
            Ok(JsStructVariantSerializer {
                variant,
                inner: JsObjectSerializer::new(),
            })
        }
    }
}

fn browser_os(window: &web_sys::Window) -> OS {
    let nav = window.navigator();
    let ua = nav.user_agent().unwrap_or_default();
    if browser_surface_policy::desktop_mode_ipad(&ua, nav.max_touch_points()) {
        OS::IPad
    } else {
        parse_user_agent_str(&ua).unwrap_or_default()
    }
}

// parsing of user_agent strings could most likely be done more robustly, possibly copy some of the logic
// used in https://crates.io/crates/woothee (used server side normally, to large dep?)
// list of common user agent strings: https://deviceatlas.com/blog/list-of-user-agent-strings
fn parse_user_agent_str(user_agent: &str) -> Option<OS> {
    // example:
    //              /-----------we are cutting out this part------------\
    // Mozilla/5.0 (Linux; Android 12; SM-X906C Build/QP1A.190711.020; wv) AppleWebKit/537.36 (KHTML, like Gecko)
    // Version/4.0 Chrome/80.0.3987.119 Mobile Safari/537.36
    let platform_start = user_agent.find('(')?;
    let platform_end = platform_start + user_agent[platform_start..].find(')')?;
    let platform_str = user_agent.get(platform_start + 1..platform_end - 1)?;

    // NOTE: the ordering here is important: Android/iOS can contain Linux/MacOS strings
    const STR_PLATFORM_PAIRS: &[(&str, OS)] = &[
        ("Android", OS::Android),
        ("iPad", OS::IPad),
        ("iPhone", OS::IPhone),
        ("Windows", OS::Windows),
        ("Mac", OS::Mac),
        ("Linux", OS::Linux),
    ];
    for (needle, plat) in STR_PLATFORM_PAIRS {
        if platform_str.contains(needle) {
            return Some(*plat);
        }
    }
    None
}

// Feedback is protocol-specific. In particular text responses carry a request
// generation checked by Text; arbitrary addressed user input is not feedback.
fn startup_feedback(interrupt: &NativeInterrupt) -> bool {
    matches!(
        interrupt,
        NativeInterrupt::TextMeasurementResponse(_)
            | NativeInterrupt::ChassisResizeRequestCollection(_)
            | NativeInterrupt::Image(_)
            | NativeInterrupt::MeshLoaded { .. }
            | NativeInterrupt::AddedLayer(_)
            | NativeInterrupt::RenderSurfaceUpdate(_)
            | NativeInterrupt::BrowserConfig(_)
            | NativeInterrupt::ViewportResize(_)
            | NativeInterrupt::SafeAreaInsets(_)
            | NativeInterrupt::RouteChange(_)
            | NativeInterrupt::VisualViewportUpdate(_)
            | NativeInterrupt::VisualViewportDetached
            | NativeInterrupt::ScrollerPosition(_)
            | NativeInterrupt::Screenshot(_)
    )
}

// Surface allocation acknowledgements also flow during startup, but they must
// not interrupt background mounting every time the host synchronizes its tiles.
fn startup_layout_feedback(interrupt: &NativeInterrupt) -> bool {
    startup_feedback(interrupt)
        && !matches!(
            interrupt,
            NativeInterrupt::AddedLayer(_)
                | NativeInterrupt::RenderSurfaceUpdate(_)
                | NativeInterrupt::Screenshot(_)
        )
}

fn interrupt_ray(interrupt: &NativeInterrupt) -> Option<Point2<pax_runtime::api::Window>> {
    match interrupt {
        NativeInterrupt::Click(a) => Some(Point2::new(a.x, a.y)),
        NativeInterrupt::Tap(a) => Some(Point2::new(a.x, a.y)),
        NativeInterrupt::DoubleClick(a) => Some(Point2::new(a.x, a.y)),
        NativeInterrupt::MouseMove(a) => Some(Point2::new(a.x, a.y)),
        NativeInterrupt::MouseDown(a) => Some(Point2::new(a.x, a.y)),
        NativeInterrupt::MouseUp(a) => Some(Point2::new(a.x, a.y)),
        NativeInterrupt::Wheel(a) => Some(Point2::new(a.x, a.y)),
        NativeInterrupt::Scroll(a) => Some(Point2::new(a.x, a.y)),
        NativeInterrupt::ContextMenu(a) => Some(Point2::new(a.x, a.y)),
        NativeInterrupt::DropFile(a) => Some(Point2::new(a.x, a.y)),
        NativeInterrupt::TouchStart(a) => a.touches.first().map(|t| Point2::new(t.x, t.y)),
        NativeInterrupt::TouchMove(a) => a.touches.first().map(|t| Point2::new(t.x, t.y)),
        NativeInterrupt::TouchEnd(a) => a.touches.first().map(|t| Point2::new(t.x, t.y)),
        NativeInterrupt::TouchCancel(a) => a.touches.first().map(|t| Point2::new(t.x, t.y)),
        _ => None,
    }
}

enum StartupEvent {
    Interrupt(NativeInterrupt, JsValue),
    Scroll {
        id: pax_runtime::ExpandedNodeIdentifier,
        delta_x: f64,
        delta_y: f64,
    },
}
