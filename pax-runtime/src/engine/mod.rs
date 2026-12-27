use crate::constants::{PRE_RENDER_HANDLERS, TICK_HANDLERS};
use crate::{
    api::LocalProperty, ExpandedNodeIdentifier, RouteLocation, RuntimePropertiesStackFrame,
    TransformAndBounds, INTERNAL_ROUTE_LOCATION_SYMBOL,
};
use_RefCell!();
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use pax_message::NativeMessage;
use pax_runtime_api::{
    borrow, pax_value::PaxAny, use_RefCell, Accel, Event, Focus, Gyro, SelectStart, TargetInfo,
    Variable, Viewport, Window, OS,
};

use crate::api::{KeyDown, KeyPress, KeyUp, NodeContext, RenderContext};

use crate::{ComponentInstance, RuntimeContext};
use pax_runtime_api::Platform;

pub(crate) mod deferred;
pub mod layer_surface;
pub mod layer_tiling;
pub mod node_interface;
pub mod occlusion;
mod preparation_diagnostics;
mod render_work;
#[doc(hidden)]
pub mod selection_policy;
pub mod startup;
pub mod surface_metrics;
pub mod surface_preparation;
pub mod surface_scheduling;
pub mod surface_visibility;
pub mod surface_work;
// TODO move these to not be in engine - make separate crates?
pub mod pax_gpu_render_context;
mod recorded_drawing;
#[cfg(test)]
mod render_lifecycle_tests;
pub mod vello_render_context;

/// The atomic unit of rendering; also the container for each unique tuple of computed properties.
/// Represents an expanded node, that is "expanded" in the context of computed properties and repeat expansion.
/// For example, a Rectangle inside `for i in 0..3` and a `for j in 0..4` would have 12 expanded nodes representing the 12 virtual Rectangles in the
/// rendered scene graph.
/// `ExpandedNode`s are architecturally "type-blind" — while they store typed data e.g. inside `computed_properties` and `computed_common_properties`,
/// they require coordinating with their "type-aware" [`InstanceNode`] to perform operations on those properties.
mod expanded_node;
pub use expanded_node::{
    ExpandedNode, RuntimePropertyDefinition, RuntimeResolvedPropertyColumns,
    RuntimeResolvedPropertyEntry, RuntimeSettingsCondition, RuntimeSettingsLayer,
    RuntimeSettingsSignatureEntry, RuntimeSettingsSource,
};

use self::node_interface::NodeLocal;

fn saturating_u128_to_u64(value: u128) -> u64 {
    value.min(u64::MAX as u128) as u64
}

const MAX_COMPOSITING_PASSES: usize = 16;

// Startup spans report work performed, not the live cache gauges or last-rebuild
// attribution carried by the full OcclusionStats snapshot.
#[cfg(target_os = "windows")]
#[derive(Clone, Copy, Debug)]
struct StartupOcclusionDelta {
    rebuilds: u64,
    records_updated: u64,
    masks_evaluated: u64,
    mask_candidates: u64,
}

#[cfg(target_os = "windows")]
#[derive(Clone, Copy)]
struct StartupReconciliationRecord {
    iteration: usize,
    effect_drain_ms: f64,
    geometry_prepare_ms: f64,
    occlusion_ms: Option<f64>,
    iteration_ms: f64,
    unattributed_ms: f64,
    outcome: &'static str,
    geometry_delta: crate::scene_geometry::SceneGeometryStats,
    occlusion_delta: StartupOcclusionDelta,
}

#[cfg(target_os = "windows")]
impl std::fmt::Debug for StartupReconciliationRecord {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Iteration")
            .field("iteration", &self.iteration)
            .field("effect_drain_ms", &self.effect_drain_ms)
            .field("geometry_prepare_ms", &self.geometry_prepare_ms)
            .field("occlusion_ms", &self.occlusion_ms)
            .field("iteration_ms", &self.iteration_ms)
            .field("unattributed_ms", &self.unattributed_ms)
            .field("outcome", &self.outcome)
            .field("geometry_delta", &self.geometry_delta)
            .field("occlusion_delta", &self.occlusion_delta)
            .finish()
    }
}

#[cfg(target_os = "windows")]
struct StartupReconciliationTiming {
    started: std::time::Instant,
    last: std::time::Instant,
    effect_drain_ms: f64,
    geometry_prepare_ms: f64,
    occlusion_ms: Option<f64>,
    geometry_before: crate::scene_geometry::SceneGeometryStats,
    occlusion_before: occlusion::OcclusionStats,
}

#[cfg(target_os = "windows")]
impl StartupReconciliationTiming {
    fn new(ctx: &RuntimeContext) -> Self {
        // These accessors only copy stored counters; they do not prepare geometry
        // or evaluate properties. Their observation cost remains in the group span.
        let geometry_before = ctx.scene_geometry_stats();
        let occlusion_before = ctx.occlusion_stats();
        let started = std::time::Instant::now();
        Self {
            started,
            last: started,
            effect_drain_ms: 0.0,
            geometry_prepare_ms: 0.0,
            occlusion_ms: None,
            geometry_before,
            occlusion_before,
        }
    }

    fn finish_effect_drain(&mut self) {
        let now = std::time::Instant::now();
        self.effect_drain_ms = now.duration_since(self.last).as_secs_f64() * 1000.0;
        self.last = now;
    }

    fn finish_geometry_prepare(&mut self) {
        let now = std::time::Instant::now();
        self.geometry_prepare_ms = now.duration_since(self.last).as_secs_f64() * 1000.0;
    }

    fn start_occlusion(&mut self) {
        self.last = std::time::Instant::now();
    }

    fn finish_occlusion(&mut self) {
        self.occlusion_ms = Some(self.last.elapsed().as_secs_f64() * 1000.0);
    }

    fn finish(
        self,
        iteration: usize,
        outcome: &'static str,
        ctx: &RuntimeContext,
    ) -> StartupReconciliationRecord {
        let geometry_after = ctx.scene_geometry_stats();
        let occlusion_after = ctx.occlusion_stats();
        let iteration_ms = self.started.elapsed().as_secs_f64() * 1000.0;
        StartupReconciliationRecord {
            iteration,
            effect_drain_ms: self.effect_drain_ms,
            geometry_prepare_ms: self.geometry_prepare_ms,
            occlusion_ms: self.occlusion_ms,
            iteration_ms,
            // Keep the dirty check, control flow, and observation remainder visible.
            // The enclosing group also includes record insertion and initial counters.
            unattributed_ms: (iteration_ms
                - self.effect_drain_ms
                - self.geometry_prepare_ms
                - self.occlusion_ms.unwrap_or(0.0))
            .max(0.0),
            outcome,
            geometry_delta: crate::scene_geometry::SceneGeometryStats {
                preparations: geometry_after
                    .preparations
                    .saturating_sub(self.geometry_before.preparations),
                local_preparations: geometry_after
                    .local_preparations
                    .saturating_sub(self.geometry_before.local_preparations),
                surface_coverage_reuses: geometry_after
                    .surface_coverage_reuses
                    .saturating_sub(self.geometry_before.surface_coverage_reuses),
                index_updates: geometry_after
                    .index_updates
                    .saturating_sub(self.geometry_before.index_updates),
                queries: geometry_after
                    .queries
                    .saturating_sub(self.geometry_before.queries),
                candidate_tests: geometry_after
                    .candidate_tests
                    .saturating_sub(self.geometry_before.candidate_tests),
            },
            occlusion_delta: StartupOcclusionDelta {
                rebuilds: occlusion_after
                    .rebuilds
                    .saturating_sub(self.occlusion_before.rebuilds),
                records_updated: occlusion_after
                    .records_updated
                    .saturating_sub(self.occlusion_before.records_updated),
                masks_evaluated: occlusion_after
                    .masks_evaluated
                    .saturating_sub(self.occlusion_before.masks_evaluated),
                mask_candidates: occlusion_after
                    .mask_candidates
                    .saturating_sub(self.occlusion_before.mask_candidates),
            },
        }
    }
}

#[cfg(target_os = "windows")]
struct StartupReconciliationRecords {
    // The final clean check (or failed pass-limit check) is an iteration too.
    records: [Option<StartupReconciliationRecord>; MAX_COMPOSITING_PASSES + 1],
    len: usize,
    dropped: usize,
}

#[cfg(target_os = "windows")]
impl StartupReconciliationRecords {
    fn new() -> Self {
        Self {
            records: [None; MAX_COMPOSITING_PASSES + 1],
            len: 0,
            dropped: 0,
        }
    }

    fn push(&mut self, record: StartupReconciliationRecord) {
        if let Some(slot) = self.records.get_mut(self.len) {
            *slot = Some(record);
            self.len += 1;
        } else {
            self.dropped += 1;
        }
    }

    fn settled(&self) -> bool {
        self.len > 0
            && self.dropped == 0
            && self.records[self.len - 1].is_some_and(|record| record.outcome == "clean")
    }
}

#[cfg(target_os = "windows")]
struct StartupTickTiming {
    id: usize,
    started: std::time::Instant,
    last: std::time::Instant,
    stages: Vec<(&'static str, f64)>,
    compositing_passes: usize,
    reconciliation: StartupReconciliationRecords,
}

#[cfg(target_os = "windows")]
impl StartupTickTiming {
    fn new() -> Option<Self> {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if !*ENABLED.get_or_init(|| std::env::var("PAX_WINDOWS_TIMINGS").as_deref() == Ok("1")) {
            return None;
        }
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if id >= 3 {
            return None;
        }
        let started = std::time::Instant::now();
        Some(Self {
            id,
            started,
            last: started,
            stages: Vec::with_capacity(10),
            compositing_passes: 0,
            reconciliation: StartupReconciliationRecords::new(),
        })
    }

    fn mark(&mut self, stage: &'static str) {
        let now = std::time::Instant::now();
        self.stages
            .push((stage, now.duration_since(self.last).as_secs_f64() * 1000.0));
        self.last = now;
    }
}

#[cfg(target_os = "windows")]
impl Drop for StartupTickTiming {
    fn drop(&mut self) {
        // The bounded startup sample never changes update order or flushes effects.
        eprintln!(
            "windows_startup_tick id={} total_ms={:.3} compositing_passes={} stages={:?}",
            self.id,
            self.started.elapsed().as_secs_f64() * 1000.0,
            self.compositing_passes,
            self.stages
        );
        eprintln!(
            "windows_startup_reconciliation id={} settled={} panicking={} iterations={} dropped={} records={:?}",
            self.id,
            self.reconciliation.settled(),
            std::thread::panicking(),
            self.reconciliation.len,
            self.reconciliation.dropped,
            &self.reconciliation.records[..self.reconciliation.len]
        );
    }
}

struct FilteredRenderPlan {
    dirty_nodes: HashSet<ExpandedNodeIdentifier>,
    render_path_nodes: HashSet<ExpandedNodeIdentifier>,
}

fn viewport_info_property(
    viewport_bounds: &LocalProperty<TransformAndBounds<NodeLocal, Window>>,
) -> LocalProperty<Viewport> {
    let cloned_viewport = viewport_bounds.clone();
    let deps = [cloned_viewport.untyped()];
    LocalProperty::computed(
        move || {
            let viewport = cloned_viewport.get();
            Viewport::new(viewport.bounds.0, viewport.bounds.1)
        },
        &deps,
    )
}

fn viewport_number_property(
    viewport: &LocalProperty<Viewport>,
    name: &str,
    accessor: fn(Viewport) -> f64,
) -> LocalProperty<f64> {
    let cloned_viewport = viewport.clone();
    let deps = [cloned_viewport.untyped()];
    LocalProperty::computed_with_name(move || accessor(cloned_viewport.get()), &deps, name)
}

fn viewport_bool_property(
    viewport: &LocalProperty<Viewport>,
    name: &str,
    accessor: fn(Viewport) -> bool,
) -> LocalProperty<bool> {
    let cloned_viewport = viewport.clone();
    let deps = [cloned_viewport.untyped()];
    LocalProperty::computed_with_name(move || accessor(cloned_viewport.get()), &deps, name)
}

#[cfg(feature = "designtime")]
use {crate::InstanceNode, pax_designtime::DesigntimeManager, pax_runtime_api::borrow_mut};

#[derive(Clone)]
/// Engine-wide reactive globals exposed to every component frame.
pub struct Globals {
    pub elapsed_frames: LocalProperty<u64>,
    pub elapsed_millis: LocalProperty<u64>,
    pub viewport: LocalProperty<TransformAndBounds<NodeLocal, Window>>,
    pub gyro: LocalProperty<Gyro>,
    pub accel: LocalProperty<Accel>,
    pub route_location: LocalProperty<RouteLocation>,
    pub browser_allows_scroller_vector_layers: LocalProperty<bool>,
    pub browser_allows_nested_scroller_vector_layers: LocalProperty<bool>,
    pub platform: Platform,
    pub os: OS,
    pub target: TargetInfo,
    /// Selected renderer, fixed before mounting the root component.
    pub renderer_is_gpu: bool,
    #[cfg(feature = "designtime")]
    pub designtime: Rc<RefCell<DesigntimeManager>>,
    pub get_elapsed_millis: Rc<dyn Fn() -> u128>,
}

impl Globals {
    /// Build the root stack frame containing built-in globals plus internal engine state.
    pub fn stack_frame(&self) -> Rc<RuntimePropertiesStackFrame> {
        let target = self.target;
        let viewport = viewport_info_property(&self.viewport);

        let target_var = Variable::new_from_typed_property(LocalProperty::new(target));
        let viewport_var = Variable::new_from_typed_property(viewport.clone());
        let gyro_var = Variable::new_from_typed_property(self.gyro.clone());
        let accel_var = Variable::new_from_typed_property(self.accel.clone());
        let elapsed_frames_var = Variable::new_from_typed_property(self.elapsed_frames.clone());
        let elapsed_millis_var = Variable::new_from_typed_property(self.elapsed_millis.clone());
        let route_location_var = Variable::new_from_typed_property(self.route_location.clone());

        let global_scope = vec![
            (
                "@gpu".to_string(),
                Variable::new_from_typed_property(LocalProperty::new(self.renderer_is_gpu)),
            ),
            (
                "@cpu".to_string(),
                Variable::new_from_typed_property(LocalProperty::new(!self.renderer_is_gpu)),
            ),
            ("@target".to_string(), target_var),
            ("@viewport".to_string(), viewport_var),
            (
                "@web".to_string(),
                Variable::new_from_typed_property(LocalProperty::new(target.web)),
            ),
            (
                "@native".to_string(),
                Variable::new_from_typed_property(LocalProperty::new(target.native)),
            ),
            (
                "@ios".to_string(),
                Variable::new_from_typed_property(LocalProperty::new(target.ios)),
            ),
            (
                "@iphone".to_string(),
                Variable::new_from_typed_property(LocalProperty::new(target.iphone)),
            ),
            (
                "@ipad".to_string(),
                Variable::new_from_typed_property(LocalProperty::new(target.ipad)),
            ),
            (
                "@macos".to_string(),
                Variable::new_from_typed_property(LocalProperty::new(target.macos)),
            ),
            (
                "@android".to_string(),
                Variable::new_from_typed_property(LocalProperty::new(target.android)),
            ),
            (
                "@windows".to_string(),
                Variable::new_from_typed_property(LocalProperty::new(target.windows)),
            ),
            (
                "@linux".to_string(),
                Variable::new_from_typed_property(LocalProperty::new(target.linux)),
            ),
            (
                "@mobile".to_string(),
                Variable::new_from_typed_property(LocalProperty::new(target.mobile)),
            ),
            (
                "@desktop".to_string(),
                Variable::new_from_typed_property(LocalProperty::new(target.desktop)),
            ),
            (
                "@major".to_string(),
                Variable::new_from_typed_property(viewport_number_property(
                    &viewport,
                    "@major",
                    |viewport| viewport.major,
                )),
            ),
            (
                "@minor".to_string(),
                Variable::new_from_typed_property(viewport_number_property(
                    &viewport,
                    "@minor",
                    |viewport| viewport.minor,
                )),
            ),
            (
                "@aspect".to_string(),
                Variable::new_from_typed_property(viewport_number_property(
                    &viewport,
                    "@aspect",
                    |viewport| viewport.aspect,
                )),
            ),
            (
                "@landscape".to_string(),
                Variable::new_from_typed_property(viewport_bool_property(
                    &viewport,
                    "@landscape",
                    |viewport| viewport.landscape,
                )),
            ),
            (
                "@portrait".to_string(),
                Variable::new_from_typed_property(viewport_bool_property(
                    &viewport,
                    "@portrait",
                    |viewport| viewport.portrait,
                )),
            ),
            (
                "@square".to_string(),
                Variable::new_from_typed_property(viewport_bool_property(
                    &viewport,
                    "@square",
                    |viewport| viewport.square,
                )),
            ),
            ("@gyro".to_string(), gyro_var),
            ("@accel".to_string(), accel_var),
            ("@frames".to_string(), elapsed_frames_var),
            ("@millis".to_string(), elapsed_millis_var),
            (
                INTERNAL_ROUTE_LOCATION_SYMBOL.to_string(),
                route_location_var,
            ),
        ]
        .into_iter()
        .collect();

        let root_env = RuntimePropertiesStackFrame::new(global_scope);
        root_env
    }
}

impl std::fmt::Debug for Globals {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Globals")
            .field("elapsed_frames", &self.elapsed_frames)
            .field("elapsed_millis", &self.elapsed_millis)
            .field("viewport", &self.viewport)
            .field("gyro", &self.gyro)
            .field("accel", &self.accel)
            .field("route_location", &self.route_location)
            .field("target", &self.target)
            .finish_non_exhaustive()
    }
}

/// One application scene and its reactive/runtime state. Rendering services are supplied by the host.
pub struct PaxEngine {
    pub runtime_context: Rc<RuntimeContext>,
    pub root_expanded_node: Option<Rc<ExpandedNode>>,
    pub scroller_tiling_policy: layer_tiling::ScrollerTilingPolicy,
    #[cfg(test)]
    filtered_render_plan_inputs: RefCell<Vec<Vec<ExpandedNodeIdentifier>>>,
}

/// Selects the Rust state owner independently of the handler's target `NodeContext`.
pub enum HandlerLocation {
    /// A binding on a template element: use the component that authored the element.
    Inline,
    /// A component's own settings or conventional method: use the target component.
    Component,
}

/// Runtime event handler thunk generated from template bindings.
pub struct Handler {
    pub function: fn(Rc<RefCell<PaxAny>>, &NodeContext, Option<PaxAny>),
    pub location: HandlerLocation,
}

impl Handler {
    /// Build a handler whose `self` is the component that authored the inline binding.
    /// The context still describes the primitive or child component receiving the call.
    pub fn new_inline_handler(
        function: fn(Rc<RefCell<PaxAny>>, &NodeContext, Option<PaxAny>),
    ) -> Self {
        Handler {
            function,
            location: HandlerLocation::Inline,
        }
    }

    /// Build a handler whose `self` and context both belong to the target component.
    pub fn new_component_handler(
        function: fn(Rc<RefCell<PaxAny>>, &NodeContext, Option<PaxAny>),
    ) -> Self {
        Handler {
            function,
            location: HandlerLocation::Component,
        }
    }
}

/// Map from event key to one or more handlers registered on an instance node.
pub struct HandlerRegistry {
    pub handlers: HashMap<String, Vec<Handler>>,
}

impl Default for HandlerRegistry {
    fn default() -> Self {
        HandlerRegistry {
            handlers: HashMap::new(),
        }
    }
}

/// Central instance of the PaxEngine and runtime, intended to be created by a particular chassis.
/// Contains all rendering and runtime logic.
///
impl PaxEngine {
    /// Activates the mounted application exactly once. Candidate hosts defer this
    /// until their revision is committed.
    pub fn activate_application(&self) {
        self.runtime_context.application.activate();
    }

    /// Stops new application work, unmounts, then begins retained resource cleanup.
    pub fn shutdown(&mut self, reason: pax_runtime_api::StopReason) {
        let closing = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.runtime_context.application.begin_close()
        }));
        if matches!(closing, Ok(false)) {
            return;
        }
        let unmounted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.unmount()));
        let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.runtime_context.application.finish_close(reason);
        }));
        // Teardown can run from Drop and native C entrypoints. Finish the
        // remaining cleanup even if an application hook unwinds.
        if closing.is_err() || unmounted.is_err() || stopped.is_err() {
            log::error!("application teardown panicked; remaining cleanup was attempted");
        }
    }

    #[cfg(not(feature = "designtime"))]
    fn build_globals(
        viewport_size: (f64, f64),
        platform: Platform,
        os: OS,
        get_elapsed_millis: Box<dyn Fn() -> u128>,
    ) -> Globals {
        use crate::api::math::Transform2;
        use pax_runtime_api::{properties, Functions};
        Functions::register_all_functions();

        let elapsed_frames = LocalProperty::new(0);
        let elapsed_millis = LocalProperty::new(saturating_u128_to_u64(get_elapsed_millis()));
        properties::register_time(&elapsed_frames);
        properties::register_millis(&elapsed_millis);
        Globals {
            elapsed_frames,
            elapsed_millis,
            viewport: LocalProperty::new(TransformAndBounds {
                transform: Transform2::identity(),
                bounds: viewport_size,
            }),
            gyro: LocalProperty::new(Gyro::default()),
            accel: LocalProperty::new(Accel::default()),
            route_location: LocalProperty::new(RouteLocation::root()),
            browser_allows_scroller_vector_layers: LocalProperty::new(true),
            browser_allows_nested_scroller_vector_layers: LocalProperty::new(true),
            platform,
            os,
            renderer_is_gpu: true,
            target: TargetInfo::new(platform, os),
            get_elapsed_millis: Rc::from(get_elapsed_millis),
        }
    }

    #[cfg(feature = "designtime")]
    fn build_globals(
        viewport_size: (f64, f64),
        designtime: Rc<RefCell<DesigntimeManager>>,
        platform: Platform,
        os: OS,
        get_elapsed_millis: Box<dyn Fn() -> u128>,
    ) -> Globals {
        use pax_runtime_api::{math::Transform2, properties, Functions};
        Functions::register_all_functions();

        let elapsed_frames = LocalProperty::new(0);
        let elapsed_millis = LocalProperty::new(saturating_u128_to_u64(get_elapsed_millis()));
        properties::register_time(&elapsed_frames);
        properties::register_millis(&elapsed_millis);
        Globals {
            elapsed_frames,
            elapsed_millis,
            viewport: LocalProperty::new(TransformAndBounds {
                transform: Transform2::identity(),
                bounds: viewport_size,
            }),
            gyro: LocalProperty::new(Gyro::default()),
            accel: LocalProperty::new(Accel::default()),
            route_location: LocalProperty::new(RouteLocation::root()),
            browser_allows_scroller_vector_layers: LocalProperty::new(true),
            browser_allows_nested_scroller_vector_layers: LocalProperty::new(true),
            platform,
            os,
            renderer_is_gpu: true,
            target: TargetInfo::new(platform, os),
            designtime: designtime.clone(),
            get_elapsed_millis: Rc::from(get_elapsed_millis),
        }
    }

    #[cfg(feature = "designtime")]
    pub fn new_empty_with_designtime(
        viewport_size: (f64, f64),
        designtime: Rc<RefCell<DesigntimeManager>>,
        platform: Platform,
        os: OS,
        get_elapsed_millis: Box<dyn Fn() -> u128>,
        scroller_tiling_policy: layer_tiling::ScrollerTilingPolicy,
    ) -> Self {
        let globals =
            Self::build_globals(viewport_size, designtime, platform, os, get_elapsed_millis);
        let runtime_context = Rc::new(RuntimeContext::new_empty(globals));
        PaxEngine {
            runtime_context,
            root_expanded_node: None,
            scroller_tiling_policy,
            #[cfg(test)]
            filtered_render_plan_inputs: RefCell::default(),
        }
    }

    #[cfg(not(feature = "designtime"))]
    pub fn new_empty(
        viewport_size: (f64, f64),
        platform: Platform,
        os: OS,
        get_elapsed_millis: Box<dyn Fn() -> u128>,
        scroller_tiling_policy: layer_tiling::ScrollerTilingPolicy,
    ) -> Self {
        let globals = Self::build_globals(viewport_size, platform, os, get_elapsed_millis);
        let runtime_context = Rc::new(RuntimeContext::new(globals));
        PaxEngine {
            runtime_context,
            root_expanded_node: None,
            scroller_tiling_policy,
            #[cfg(test)]
            filtered_render_plan_inputs: RefCell::default(),
        }
    }

    /// Mount a root component tree into an existing runtime kernel.
    pub fn mount_root_component(
        &mut self,
        main_component_instance: Rc<ComponentInstance>,
    ) -> Rc<ExpandedNode> {
        let _graph = self.runtime_context.property_graph.enter();
        self.unmount();
        let root_node = ExpandedNode::initialize_root(
            Rc::clone(&main_component_instance),
            &self.runtime_context,
        );
        self.runtime_context.register_root_expanded_node(&root_node);
        self.root_expanded_node = Some(Rc::clone(&root_node));
        root_node
    }

    /// Mount a loading component with its own contextual expression scope.
    /// This only installs the loader; staged application preparation is separate.
    #[doc(hidden)]
    pub fn mount_loading_component(
        &mut self,
        component: Rc<ComponentInstance>,
        loading: pax_runtime_api::LoaderContext,
    ) -> Rc<ExpandedNode> {
        let _graph = self.runtime_context.property_graph.enter();
        self.unmount();
        let scope = self
            .runtime_context
            .globals()
            .stack_frame()
            .push_loader(loading);
        let root = ExpandedNode::initialize_root_in_scope(component, &self.runtime_context, scope);
        self.runtime_context.register_root_expanded_node(&root);
        self.root_expanded_node = Some(root.clone());
        root
    }

    /// Keep entry animations at their initial state while this application prepares.
    /// Hosts must separately gate its canvas/native presentation and user input;
    /// a revealed viewport may accept input while the animation clock stays held.
    pub fn hold_presentation(&mut self) {
        assert!(self.root_expanded_node.is_none(), "hold before mounting");
        self.runtime_context.presentation_held.set(true);
    }

    /// Start this application's entry transitions at its publication boundary.
    /// The host's clock must remain paused until this call.
    pub fn publish_presentation(&mut self) {
        if !self.runtime_context.presentation_held.get() {
            return;
        }
        self.prepare_presentation_entry();
        self.runtime_context.presentation_held.set(false);
        self.runtime_context.deferred.live.set(true);
    }

    // Stage the first @in keyframe while clocks and input remain held. Its
    // native patches and canvas capture must pass the same publication gate,
    // otherwise revealing can flash the pre-transition scene for one frame.
    fn prepare_presentation_entry(&self) {
        let ctx = &self.runtime_context;
        if !ctx.presentation_held.get() || ctx.presentation_entry_prepared.replace(true) {
            return;
        }
        let _graph = ctx.property_graph.enter();
        ctx.presentation_held.set(false);
        if let Some(root) = &self.root_expanded_node {
            root.start_enter_transition_tree(ctx);
        }
        ctx.presentation_held.set(true);
    }

    /// Start the root's authored exit transitions at the current presentation
    /// time without advancing a frame or destroying the root's lifetime.
    pub fn begin_presentation_exit(&mut self) {
        let _graph = self.runtime_context.property_graph.enter();
        if let Some(root) = &self.root_expanded_node {
            // A host may request exit between ticks after a long startup task.
            // Give the entire tree one origin, excluding that pre-exit work.
            let globals = self.runtime_context.shared_globals();
            globals
                .elapsed_millis
                .set_if_neq(saturating_u128_to_u64((globals.get_elapsed_millis)()));
            root.start_exit_transition_tree(&self.runtime_context);
        }
    }

    /// Whether every authored exit in the mounted root has completed.
    pub fn presentation_exit_complete(&self) -> bool {
        let _graph = self.runtime_context.property_graph.enter();
        self.root_expanded_node
            .as_ref()
            .is_none_or(|root| root.exit_transition_tree_complete(&self.runtime_context))
    }

    /// Detach the mounted root component tree, leaving the runtime kernel empty.
    pub fn unmount(&mut self) {
        let _graph = self.runtime_context.property_graph.enter();
        let Some(root_expanded_node) = self.root_expanded_node.take() else {
            return;
        };
        self.runtime_context
            .property_graph
            .set_diagnostic_names_enabled(self.runtime_context.work_profiling_enabled());
        if let Some(profile) = self.runtime_context.work_profile.borrow_mut().as_mut() {
            *profile = Default::default();
        }

        #[cfg(feature = "designtime")]
        let root_id = root_expanded_node.id;
        *self.runtime_context.startup.borrow_mut() = Default::default();
        *self.runtime_context.admission_changes.borrow_mut() = Default::default();
        root_expanded_node.recurse_unmount(&self.runtime_context);
        self.runtime_context.deferred.finish_retirements();
        self.runtime_context.deferred.reset();
        self.runtime_context.clear_root_expanded_node();
        self.runtime_context.layer_count.set(0);
        self.runtime_context.clear_layer_scroller_owners();
        self.runtime_context.set_root_scroller_id(None);
        self.runtime_context.clear_visual_viewport_state();

        #[cfg(feature = "designtime")]
        if self
            .runtime_context
            .get_userland_root_expanded_node()
            .as_ref()
            .is_some_and(|node| node.id == root_id)
        {
            self.runtime_context.set_userland_root_expanded_node(None);
        }
    }

    #[cfg(not(feature = "designtime"))]
    pub fn new(
        main_component_instance: Rc<ComponentInstance>,
        viewport_size: (f64, f64),
        platform: Platform,
        os: OS,
        get_elapsed_millis: Box<dyn Fn() -> u128>,
        scroller_tiling_policy: layer_tiling::ScrollerTilingPolicy,
    ) -> Self {
        let mut engine = Self::new_empty(
            viewport_size,
            platform,
            os,
            get_elapsed_millis,
            scroller_tiling_policy,
        );
        engine.mount_root_component(main_component_instance);
        engine
    }

    #[cfg(feature = "designtime")]
    pub fn new_with_designtime(
        userland_main_component_instance: Rc<ComponentInstance>,
        viewport_size: (f64, f64),
        designtime: Rc<RefCell<DesigntimeManager>>,
        platform: Platform,
        os: OS,
        get_elapsed_millis: Box<dyn Fn() -> u128>,
        scroller_tiling_policy: layer_tiling::ScrollerTilingPolicy,
    ) -> Self {
        let mut engine = Self::new_empty_with_designtime(
            viewport_size,
            designtime,
            platform,
            os,
            get_elapsed_millis,
            scroller_tiling_policy,
        );
        engine
            .runtime_context
            .set_userland_root_instance_node(Some(userland_main_component_instance.clone()));
        let root_expanded_node = engine.mount_root_component(userland_main_component_instance);
        engine
            .runtime_context
            .set_userland_root_expanded_node(Some(root_expanded_node));
        engine
    }

    #[cfg(feature = "designtime")]
    pub fn partial_update_expanded_node(&mut self, new_instance: Rc<dyn InstanceNode>) {
        // update the expanded nodes that just got a new instance node
        let unique_id = new_instance
            .base()
            .template_node_identifier
            .clone()
            .expect("new instance node has unique identifier");

        let nodes = self
            .runtime_context
            .get_expanded_nodes_by_global_ids(&unique_id);
        for node in nodes {
            node.recreate_with_new_data(new_instance.clone(), &self.runtime_context);
        }
    }

    #[cfg(feature = "designtime")]
    pub fn full_reload_userland(&mut self, new_userland_instance: Rc<dyn InstanceNode>) {
        let node = borrow!(self.runtime_context.userland_root_expanded_node)
            .as_ref()
            .map(Rc::clone)
            .unwrap();
        *borrow_mut!(self.runtime_context.userland_frame_instance_node) =
            Some(Rc::clone(&new_userland_instance));
        let scroll =
            crate::properties::reload_scroll::ScrollBookmarks::capture(&self.runtime_context);
        node.fully_recreate_with_new_data(new_userland_instance.clone(), &self.runtime_context);
        scroll.restore(&self.runtime_context);
    }

    // NOTES: this is the order of different things being computed in recurse-expand-nodes
    // - expanded_node instantiated from instance_node.

    /// Advances the scene once and returns its pending native updates.
    ///
    /// Runs lifecycle handlers, advances the clock, and dispatches viewport
    /// observations once. Before publishing updates, settles reactive effects,
    /// geometry, and compositing assignments, including nodes mounted by effects
    /// of those assignments. Reconciliation repeats only while compositing is
    /// dirty; it does not repeat handlers, time, or viewport observations.
    /// Drawing is performed separately by the render path.
    ///
    /// # Panics
    ///
    /// Panics if compositing remains dirty after 16 reconciliation passes. This
    /// can indicate a reactive cycle or a deeper chain of mounts triggered by
    /// compositing; no partially settled update batch is returned in that case.
    pub fn tick(&mut self) -> Vec<NativeMessage> {
        self.tick_with_phase_observer(|_| {})
    }

    /// Run the ordinary tick, reporting completed phase boundaries for opt-in
    /// host timing. Observation does not change lifecycle or clock advancement.
    /// The observer must not mutate the application or re-enter the engine.
    pub fn tick_with_phase_observer(
        &mut self,
        mut completed: impl FnMut(&'static str),
    ) -> Vec<NativeMessage> {
        if self
            .runtime_context
            .startup
            .borrow()
            .holds_foreground_tick()
        {
            return self.runtime_context.take_native_messages();
        }
        if matches!(
            self.runtime_context.application.context().phase(),
            pax_runtime_api::AppPhase::Closing | pax_runtime_api::AppPhase::Closed
        ) {
            return Vec::new();
        }
        #[cfg(target_os = "windows")]
        let mut startup_timing = StartupTickTiming::new();
        let _graph = self.runtime_context.property_graph.enter();
        self.runtime_context
            .property_graph
            .import_batch_with_observer(1024, &mut completed);
        #[cfg(target_os = "windows")]
        if let Some(timing) = &mut startup_timing {
            timing.mark("property_import");
        }
        // Reactive settlement surrounds the remaining imperative update branches.
        if let Some(root_expanded_node) = &self.root_expanded_node {
            root_expanded_node.recurse_update_with_observer(&self.runtime_context, &mut completed);
        }

        let ctx = &self.runtime_context;
        #[cfg(target_os = "windows")]
        if let Some(timing) = &mut startup_timing {
            timing.mark("node_update_and_settings");
        }
        ctx.drain_node_effects_with_observer(&mut completed);
        let deliveries = ctx.application.dispatcher().drain(|| {
            completed("async_deliveries");
            ctx.drain_node_effects_with_observer(&mut completed);
        });
        if let Err(error) = deliveries {
            log::error!("UI completion panicked: {error}");
            self.shutdown(pax_runtime_api::StopReason::HostClosed);
            return Vec::new();
        }
        #[cfg(target_os = "windows")]
        if let Some(timing) = &mut startup_timing {
            timing.mark("effects_and_dispatcher");
        }
        completed("async_deliveries");
        self.run_lifecycle_handlers(TICK_HANDLERS, ctx.tick_handler_nodes());
        completed("tick_handlers");
        ctx.drain_node_effects_with_observer(&mut completed);
        #[cfg(target_os = "windows")]
        if let Some(timing) = &mut startup_timing {
            timing.mark("tick_handlers_and_effects");
        }
        self.run_lifecycle_handlers(PRE_RENDER_HANDLERS, ctx.pre_render_handler_nodes());
        completed("pre_render_handlers");
        ctx.drain_node_effects_with_observer(&mut completed);
        #[cfg(target_os = "windows")]
        if let Some(timing) = &mut startup_timing {
            timing.mark("pre_render_handlers_and_effects");
        }

        let globals = ctx.globals();
        let time = &globals.elapsed_frames;
        if !ctx.presentation_held.get() {
            time.set(time.get() + 1);
        }
        globals
            .elapsed_millis
            .set(saturating_u128_to_u64((globals.get_elapsed_millis)()));

        ctx.flush_custom_events().unwrap();

        // Advancing the clock or dispatching queued events can switch branches.
        // Settle those effects before final layout and the retained render plan;
        // otherwise a replay can clear the old subtree but omit its replacement.
        completed("clock_events");
        ctx.drain_node_effects_with_observer(&mut completed);
        ctx.finish_move_flights();
        ctx.drain_node_effects_with_observer(&mut completed);
        if self.advance_deferred_mounts() {
            completed("deferred");
        }
        ctx.prepare_scene_geometry();
        #[cfg(target_os = "windows")]
        if let Some(timing) = &mut startup_timing {
            timing.mark("clock_events_effects_and_geometry");
        }
        completed("geometry_before_proximity");
        ctx.dispatch_viewport_proximity();
        completed("proximity");
        #[cfg(target_os = "windows")]
        if let Some(timing) = &mut startup_timing {
            timing.mark("proximity_delivery");
        }
        // Handler mutations settle for drawing, but observation samples at most once
        // per tick. Their invalidations remain pending for the next display tick.
        // Observation uses layout/scroll geometry, not compositing assignments.
        // Finalize occlusion only after handlers settle, so animation plus a
        // proximity callback does not traverse the whole scene twice in one tick.
        // Compositing assignments can trigger effects that mount more nodes.
        // Keep their geometry and classifications in the same committed scene;
        // publishing between passes would expose stale layer ownership to hosts.
        // This does not repeat lifecycle handlers, time, or proximity delivery.
        self.finish_scene_settlement(
            completed,
            #[cfg(target_os = "windows")]
            startup_timing,
        )
    }

    /// Reconcile effects raised during drawing or input on a held frame. This
    /// preserves the scene clock and does not dispatch tick or proximity handlers.
    #[doc(hidden)]
    pub fn settle_render_feedback(&self) -> Vec<NativeMessage> {
        if self
            .runtime_context
            .startup
            .borrow()
            .holds_foreground_tick()
            || matches!(
            self.runtime_context.application.context().phase(),
            pax_runtime_api::AppPhase::Closing | pax_runtime_api::AppPhase::Closed
        ) {
            return Vec::new();
        }
        let _graph = self.runtime_context.property_graph.enter();
        self.finish_scene_settlement(
            |_| {},
            #[cfg(target_os = "windows")]
            None,
        )
    }

    fn finish_scene_settlement(
        &self,
        mut completed: impl FnMut(&'static str),
        #[cfg(target_os = "windows")] mut startup_timing: Option<StartupTickTiming>,
    ) -> Vec<NativeMessage> {
        let ctx = &self.runtime_context;
        let mut passes = 0;
        loop {
            #[cfg(target_os = "windows")]
            let mut reconciliation_timing = startup_timing
                .as_ref()
                .map(|_| StartupReconciliationTiming::new(ctx));
            ctx.drain_node_effects_with_observer(&mut completed);
            #[cfg(target_os = "windows")]
            if let Some(timing) = &mut reconciliation_timing {
                timing.finish_effect_drain();
            }
            ctx.prepare_scene_geometry();
            #[cfg(target_os = "windows")]
            if let Some(timing) = &mut reconciliation_timing {
                timing.finish_geometry_prepare();
            }
            if !ctx.take_occlusion_dirty() {
                #[cfg(target_os = "windows")]
                if let (Some(timing), Some(iteration)) =
                    (&mut startup_timing, reconciliation_timing.take())
                {
                    timing
                        .reconciliation
                        .push(iteration.finish(passes, "clean", ctx));
                }
                break;
            }
            #[cfg(target_os = "windows")]
            if let Some(timing) = &mut startup_timing {
                if passes >= MAX_COMPOSITING_PASSES {
                    if let Some(iteration) = reconciliation_timing.take() {
                        // Preserve the failed check before the unchanged assertion
                        // unwinds. No occlusion call occurred in this iteration.
                        timing
                            .reconciliation
                            .push(iteration.finish(passes, "pass_limit", ctx));
                    }
                }
            }
            assert!(
                passes < MAX_COMPOSITING_PASSES,
                "Scene did not settle after 16 compositing passes; a reactive cycle or a deeper post-compositing mount chain prevented safe scene publication"
            );
            if let Some(root) = &self.root_expanded_node {
                #[cfg(target_os = "windows")]
                if let Some(timing) = &mut reconciliation_timing {
                    timing.start_occlusion();
                }
                occlusion::update_node_occlusion_observed(root, ctx, &mut completed);
                completed("occlusion");
                #[cfg(target_os = "windows")]
                if let Some(timing) = &mut reconciliation_timing {
                    timing.finish_occlusion();
                }
            }
            #[cfg(target_os = "windows")]
            if let (Some(timing), Some(iteration)) =
                (&mut startup_timing, reconciliation_timing.take())
            {
                let outcome = if iteration.occlusion_ms.is_some() {
                    "reconciled"
                } else {
                    "no_root"
                };
                timing
                    .reconciliation
                    .push(iteration.finish(passes, outcome, ctx));
            }
            passes += 1;
        }
        #[cfg(target_os = "windows")]
        if let Some(timing) = &mut startup_timing {
            timing.compositing_passes = passes;
            timing.mark("post_proximity_effects_geometry_and_occlusion");
        }
        completed("occlusion_tail");
        completed("geometry_after_occlusion");
        occlusion::update_native_culling(ctx, self.scroller_tiling_policy);
        completed("native_culling");
        ctx.update_wheel_regions();
        ctx.settled_admission();
        let native_messages = ctx.take_native_messages();
        #[cfg(target_os = "windows")]
        if let Some(timing) = &mut startup_timing {
            timing.mark("native_culling_and_messages");
        }
        native_messages
    }

    fn run_lifecycle_handlers(&self, handler_key: &str, nodes: Vec<ExpandedNodeIdentifier>) {
        for node_id in nodes {
            if let Some(node) = self.runtime_context.get_expanded_node_by_eid(node_id) {
                if !node.is_preparing() {
                    node.run_lifecycle_handlers(handler_key, &self.runtime_context);
                }
            }
        }
    }

    fn build_filtered_render_plan(
        &self,
        root: &Rc<ExpandedNode>,
        dirty_node_ids: &[ExpandedNodeIdentifier],
    ) -> Result<FilteredRenderPlan, &'static str> {
        #[cfg(test)]
        self.filtered_render_plan_inputs
            .borrow_mut()
            .push(dirty_node_ids.to_vec());
        let dirty_nodes: HashSet<_> = dirty_node_ids.iter().copied().collect();
        let mut render_path_nodes = HashSet::new();
        let mut local_path = HashSet::new();

        for dirty_node_id in &dirty_nodes {
            let mut node = self
                .runtime_context
                .get_expanded_node_by_eid(*dirty_node_id)
                .ok_or("missing_dirty_node")?;
            loop {
                // Every node here already has a validated path to this root.
                // Siblings can share that suffix within this plan.
                if render_path_nodes.contains(&node.id) {
                    break;
                }
                if !local_path.insert(node.id) {
                    return Err("render_parent_cycle");
                }
                if node.is_unclippable() {
                    return Err("unclippable_path");
                }
                if node.id == root.id {
                    break;
                }
                node = node
                    .presentation_parent_node()
                    .or_else(|| {
                        (node.move_in_flight.get() || node.instance_node.borrow().is_overlay())
                            .then(|| self.runtime_context.get_root_expanded_node())
                            .flatten()
                    })
                    .ok_or("missing_render_parent")?;
            }
            render_path_nodes.extend(local_path.drain());
        }

        Ok(FilteredRenderPlan {
            dirty_nodes,
            render_path_nodes,
        })
    }

    fn dirty_layer_can_use_targeted_replay_nodes(
        &self,
        layer: usize,
        dirty_node_ids: &[ExpandedNodeIdentifier],
        targeted_node_ids: &HashSet<u32>,
    ) -> bool {
        for dirty_node_id in dirty_node_ids {
            let Some(node) = self
                .runtime_context
                .get_expanded_node_by_eid(*dirty_node_id)
            else {
                return false;
            };
            if node.occlusion.get().render_layer_id != layer
                || borrow!(node.instance_node).base().flags().layer != crate::api::Layer::Canvas
            {
                continue;
            }
            if !targeted_node_ids.contains(&dirty_node_id.to_u32()) {
                return false;
            }
        }
        true
    }

    /// Prepare surfaces from settled scene state without advancing a tick or
    /// invoking lifecycle handlers. Supporting backends capture missing primitive
    /// drawings in bounded units before atomically submitting a complete tile.
    /// Capture reads current properties and inherited rendering hooks; cached
    /// replay needs no component callbacks. Reselect after each submission while
    /// the allowance permits. Blocked layers wait until the next pass without
    /// preventing eligible siblings from using the remaining allowance.
    pub fn present_settled_surfaces(
        &self,
        rcs: &mut dyn RenderContext,
        budget: &mut surface_work::SurfaceWorkBudget,
        now_ms: impl Fn() -> f64,
    ) -> surface_work::SurfaceWorkReport {
        let turn = match render_work::RenderTurn::begin(rcs, &self.runtime_context) {
            Ok(turn) => turn,
            Err(blocker) => {
                return surface_work::SurfaceWorkReport {
                    blocked: true,
                    blocker: Some(blocker),
                    ..Default::default()
                }
            }
        };
        let rcs = &mut *turn.context;
        self.present_surfaces(rcs, budget, now_ms, i32::MAX, &Default::default(), false)
    }

    fn present_surfaces(
        &self,
        rcs: &mut dyn RenderContext,
        budget: &mut surface_work::SurfaceWorkBudget,
        now_ms: impl Fn() -> f64,
        priority_before: i32,
        previous: &surface_work::SurfaceWorkReport,
        one_unit: bool,
    ) -> surface_work::SurfaceWorkReport {
        let mut report = surface_work::SurfaceWorkReport::default();
        if matches!(
            self.runtime_context.application.context().phase(),
            pax_runtime_api::AppPhase::Closing | pax_runtime_api::AppPhase::Closed
        ) {
            report.blocked = true;
            report.blocker = Some("app_closing");
            return report;
        }
        let _graph = self.runtime_context.property_graph.enter();
        if let Some(blocker) = self.runtime_context.settled_surface_blocker() {
            report.blocked = true;
            report.blocker = Some(blocker);
            return report;
        }
        let start = now_ms();
        let diagnostics = preparation_diagnostics::Capture::new(
            self.runtime_context.occlusion_state.borrow().diagnostics,
        );
        let mut completed_units = previous.initializations + previous.recorded + previous.submitted;
        let mut deferred = Vec::new();
        loop {
            let selection =
                preparation_diagnostics::Span::new(preparation_diagnostics::Stage::Selection);
            let mut updates = rcs
                .take_settled_surface_replays()
                .into_iter()
                .filter(|job| !deferred.contains(&job.layer));
            let next = updates.next();
            // Cooperative visible work obeys the caller's host slice, just like
            // visible ordinary drawing. A separate preparation cap must not stop
            // it while the caller goes on to draw unrelated warm layers. This
            // call returns after one unit; initialization does not spend the
            // subsequent submission's opportunity. A selected incoming first
            // draw can use one optional host turn under the same atomic rule.
            let host_sliced_first_draw = one_unit
                && (priority_before == 1
                    || priority_before == surface_work::INCOMING_FIRST_DRAW_RANK + 1);
            if !host_sliced_first_draw
                && !budget.admits(completed_units, previous.elapsed_ms + now_ms() - start)
            {
                let pending: Vec<_> = next
                    .into_iter()
                    .chain(updates)
                    .map(|job| job.layer)
                    .collect();
                deferred.extend(pending);
                break;
            }
            let before = next
                .as_ref()
                .map_or(priority_before, |job| {
                    rcs.surface_replay_priority(job.layer).max(0)
                })
                .min(priority_before);
            if rcs.start_surface_initialization(before) {
                for job in next.into_iter().chain(updates) {
                    rcs.defer_surface_replay(job.layer);
                }
                report.initializations += 1;
                completed_units += 1;
                report.urgent_units += usize::from(before <= 1);
                if one_unit {
                    break;
                }
                continue;
            }
            let Some(update) = next else {
                break;
            };
            if rcs.surface_replay_priority(update.layer).max(0) >= priority_before {
                // Candidates are priority ordered. Return the remaining warm
                // tail together instead of repeatedly selecting and excluding
                // each of its layers during a visible-only pass.
                let pending: Vec<_> = updates.map(|job| job.layer).collect();
                deferred.push(update.layer);
                deferred.extend(pending);
                break;
            }
            // Submission can expose a higher-priority batch on the same layer.
            // Return the other candidates before selecting again, rather than
            // draining a stale layer snapshot or imposing a one-batch/frame cap.
            for pending in updates {
                rcs.defer_surface_replay(pending.layer);
            }
            if let Some(blocker) = self.runtime_context.settled_surface_blocker() {
                deferred.push(update.layer);
                report.blocked = true;
                report.blocker = Some(blocker);
                break;
            }
            let urgent = rcs.surface_replay_priority(update.layer) <= 0;
            let recorded_before = report.recorded;
            let result = self.prepare_surface_job(
                rcs,
                &update,
                one_unit,
                host_sliced_first_draw,
                |recorded| {
                    budget.admits(
                        completed_units + recorded,
                        previous.elapsed_ms + now_ms() - start,
                    )
                },
                &mut report,
                selection,
            );
            completed_units += report.recorded - recorded_before;
            if let Err(wait) = result {
                if urgent {
                    report.visible_wait.get_or_insert((update.layer, wait));
                }
                deferred.push(update.layer);
                continue;
            }
            rcs.flush(
                update.layer,
                Rc::clone(&self.runtime_context.dirty_canvases),
            );
            report.submitted += 1;
            report.urgent_units += usize::from(urgent);
            completed_units += 1;
            if one_unit {
                break;
            }
        }
        deferred.sort_unstable();
        deferred.dedup();
        report.deferred = deferred.len();
        for layer in deferred {
            rcs.defer_surface_replay(layer);
        }
        report.elapsed_ms = now_ms() - start;
        report.diagnostics = diagnostics.finish();
        report
    }

    // The scheduler owns the job until this returns. A successful preparation
    // proceeds to flush. A failed one retains its physical scope for retry.
    fn prepare_surface_job(
        &self,
        rcs: &mut dyn RenderContext,
        job: &pax_runtime_api::ReplayCanvasLayerUpdate,
        one_unit: bool,
        repair_visible: bool,
        admits: impl Fn(usize) -> bool,
        report: &mut surface_work::SurfaceWorkReport,
        selection: preparation_diagnostics::Span,
    ) -> Result<(), surface_work::SurfaceWait> {
        use surface_work::SurfaceWait;
        let layer = job.layer;
        let Some(regions) = job.regions.as_deref() else {
            report.cache_misses += 1;
            return Err(SurfaceWait::Region);
        };
        let ids = self
            .runtime_context
            .settled_canvas_nodes_intersecting(layer, regions);
        drop(selection);
        let cold = rcs.prepares_surface_content();
        let can_prepare = || {
            if cold {
                self.runtime_context.can_prepare_settled_layer(layer)
            } else {
                self.runtime_context.can_replay_settled_layer(layer, &ids)
            }
        };
        // Keep a visible tile's prerequisite redraw and submission in one unit.
        if !can_prepare()
            && !(cold
                && repair_visible
                && self.repair_visible_surface_layer(rcs, layer)
                && self.runtime_context.settled_surface_blocker().is_none())
        {
            report.dirty_layers += 1;
            return Err(SurfaceWait::DirtyLayer);
        }
        let mut direct = false;
        if let Some(missing) = rcs.missing_surface_drawings(layer, &ids) {
            if !missing.is_empty() {
                report.cache_misses += 1;
                // Only a recording or direct fallback traverses the scene. A retained
                // replay, including a transparent tile with no drawings, needs no path.
                if cold {
                    self.check_surface_capture(&ids).map_err(|reason| {
                        report.unfiltered_layers += 1;
                        SurfaceWait::RenderPath(reason)
                    })?;
                }
            }
            let batch_size = if one_unit { missing.len().max(1) } else { 1 };
            let mut recorded = 0;
            for batch in missing.chunks(batch_size) {
                if !one_unit && !admits(recorded) {
                    return Err(SurfaceWait::Allowance);
                }
                if !self.record_surface_nodes(rcs, layer, batch) {
                    direct = true;
                    break;
                }
                recorded += batch.len();
                report.recorded += batch.len();
            }
            if !can_prepare() {
                return Err(SurfaceWait::DirtyLayer);
            }
            if let Some(reason) = self.runtime_context.settled_surface_blocker() {
                return Err(SurfaceWait::Settlement(reason));
            }
            if !one_unit && !direct && !admits(recorded) {
                return Err(SurfaceWait::Allowance);
            }
        }
        if direct {
            if !rcs.begin_surface_fallback(layer) {
                return Err(SurfaceWait::FallbackTarget);
            }
            self.render_surface_nodes(rcs, layer, &ids);
            report.fallbacks += 1;
        } else if !rcs.prepare_settled_surface_replay(layer, &ids) {
            report.cache_misses += 1;
            return Err(SurfaceWait::ReplayTarget);
        }
        Ok(())
    }

    fn record_surface_nodes(&self, rcs: &mut dyn RenderContext, layer: usize, ids: &[u32]) -> bool {
        // A missing shader owner requires the complete subtree on this tile.
        // Recording its leaves first cannot produce the owner's drawing.
        #[cfg(feature = "shaders")]
        if !rcs.can_record_surface_shader_effects()
            && ids.iter().any(|&id| {
                self.runtime_context
                    .get_expanded_node_by_eid(ExpandedNodeIdentifier(id))
                    .is_some_and(|node| node.shader_effect_bound.get())
            })
        {
            return false;
        }
        let _capture = preparation_diagnostics::Span::new(preparation_diagnostics::Stage::Capture);
        if !rcs.begin_surface_recording(layer) {
            return false;
        }
        self.render_surface_nodes(rcs, layer, ids);
        let retained = rcs.end_surface_recording(layer);
        retained
            && rcs
                .missing_surface_drawings(layer, ids)
                .is_some_and(|missing| missing.is_empty())
    }

    fn check_surface_capture(&self, ids: &[u32]) -> Result<(), &'static str> {
        if !self.runtime_context.has_dirty_canvas_layers() {
            return Ok(());
        }
        let Some(root) = &self.root_expanded_node else {
            return Ok(());
        };
        let ids: Vec<_> = ids.iter().map(|id| ExpandedNodeIdentifier(*id)).collect();
        // The unclippable fallback traverses the whole tree. During an early
        // recording-only pass it could consume another layer's dirty flags
        // without updating that layer's GPU content. Ordinary render owns it.
        self.build_filtered_render_plan(root, &ids).map(|_| ())
    }

    fn render_surface_nodes(&self, rcs: &mut dyn RenderContext, layer: usize, ids: &[u32]) {
        let Some(root) = &self.root_expanded_node else {
            return;
        };
        // These are render-only flags, not an application invalidation: geometry
        // and reactive state are already settled. Ancestor clips use the layer bit.
        self.runtime_context
            .mark_canvas_nodes_on_layer_dirty_by_id(layer, ids);
        self.runtime_context.set_canvas_dirty(layer);
        let node_ids: Vec<_> = ids.iter().map(|id| ExpandedNodeIdentifier(*id)).collect();
        match self.build_filtered_render_plan(root, &node_ids) {
            Ok(plan) => root.recurse_render_filtered(
                &self.runtime_context,
                rcs,
                &plan.render_path_nodes,
                &plan.dirty_nodes,
                &mut expanded_node::FilteredRenderStats::default(),
            ),
            // Preserve the ordinary unclippable/render-parent semantics. Only
            // requested nodes were dirtied; other layers cannot be drawn here.
            Err(_) => root.recurse_render_queue(&self.runtime_context, rcs),
        }
        self.runtime_context.recurse_flush_queued_renders(rcs);
        self.runtime_context.dirty_canvases.borrow_mut()[layer] = false;
    }

    pub fn render(&mut self, rcs: &mut dyn RenderContext) {
        self.render_with_callbacks(rcs, false, &mut |_| {}, &mut |_, _, _| {});
    }

    /// Service newly visible surfaces after current scene setup, before ordinary
    /// drawing. Supporting backends also finish visible dirty layers before
    /// unrelated drawing, preserving filtered ancestor hooks. Unclippable or
    /// unresolved paths retain the full-tree fallback. Preparation uses the same
    /// settled-scene guards and cooperative allowance as completion-driven work;
    /// a dirty layer is never replayed before its whole ordinary draw completes.
    /// The observer marks successive CPU phase boundaries, not GPU presentation.
    /// Chassis opting in should replace their automatic preparation pass with this
    /// opportunity, not add another per-frame allowance. Unused preparation time
    /// services remaining work after ordinary drawing; both phases share one
    /// allowance. Returns the visible and remaining phase reports separately.
    pub fn render_with_surface_preparation(
        &mut self,
        rcs: &mut dyn RenderContext,
        budget: &mut surface_work::SurfaceWorkBudget,
        now_ms: impl Fn() -> f64,
        observe: &mut dyn FnMut(&'static str),
    ) -> (
        surface_work::SurfaceWorkReport,
        surface_work::SurfaceWorkReport,
    ) {
        let mut visible = surface_work::SurfaceWorkReport::default();
        let mut remaining = surface_work::SurfaceWorkReport::default();
        let turn = match render_work::RenderTurn::begin(rcs, &self.runtime_context) {
            Ok(turn) => turn,
            Err(blocker) => {
                visible.blocked = true;
                visible.blocker = Some(blocker);
                remaining = visible.clone();
                return (visible, remaining);
            }
        };
        let rcs = &mut *turn.context;
        self.render_with_callbacks(rcs, true, observe, &mut |engine, rcs, early| {
            // Rank zero includes every visible candidate; positive ranks stay
            // behind ordinary application drawing at this opportunity.
            if early {
                let next = engine.present_surfaces(rcs, budget, &now_ms, 1, &visible, false);
                visible.accumulate(next);
            } else {
                remaining =
                    engine.present_surfaces(rcs, budget, &now_ms, i32::MAX, &visible, false);
            }
        });
        (visible, remaining)
    }

    fn render_with_callbacks(
        &mut self,
        rcs: &mut dyn RenderContext,
        prioritize_visible: bool,
        observe: &mut dyn FnMut(&'static str),
        prepare: &mut dyn FnMut(&Self, &mut dyn RenderContext, bool),
    ) {
        if self.runtime_context.startup.borrow().blocks_presentation() {
            return;
        }
        if matches!(
            self.runtime_context.application.context().phase(),
            pax_runtime_api::AppPhase::Closing | pax_runtime_api::AppPhase::Closed
        ) {
            return;
        }
        let Ok(turn) = render_work::RenderTurn::begin(rcs, &self.runtime_context) else {
            return;
        };
        let rcs = &mut *turn.context;
        let _graph = self.runtime_context.property_graph.enter();
        use crate::render_instrumentation::{Phase, Span};
        let _render_timing = Span::new(Phase::Render);
        let (mut dirty_layers, failed_removal_layers, mut flush_layers) =
            self.reconcile_render_work(rcs, observe, true);
        if flush_layers.is_empty() && !self.runtime_context.has_canvas_render_work() {
            prepare(self, rcs, true);
            observe("visible_preparation");
            prepare(self, rcs, false);
            observe("remaining_preparation");
            return;
        }
        let retains_canvas_nodes = rcs.retains_canvas_nodes();
        let prepare_timing = Span::new(Phase::Prepare);

        // Layout installation can introduce visible surfaces after tick. Give
        // clean, settled layers their first pixels before unrelated draw work;
        // never clear a dirty-layer bit to bypass the preparation guard.
        prepare(self, rcs, true);
        observe("visible_preparation");
        // Cold recording can consume node flags on clean layers. Re-read rather
        // than rendering a captured node again from the earlier dirty snapshot.
        let mut dirty_node_ids = self.runtime_context.dirty_canvas_node_ids();

        if prioritize_visible && retains_canvas_nodes {
            let partition = self.partition_visible_render_work(
                rcs,
                &flush_layers,
                &dirty_node_ids,
                &failed_removal_layers,
            );
            if let Err(reason) = &partition {
                observe(reason);
            }
            if let Ok(Some((visible_layers, visible_nodes, remaining_nodes))) = partition {
                self.draw_canvas_nodes(rcs, &visible_nodes);
                observe("visible_draw");
                // Only completed layers become clean. In particular, preserve
                // unrelated dirty bits and pending removals across this boundary.
                for layer in &visible_layers {
                    self.runtime_context.dirty_canvases.borrow_mut()[*layer] = false;
                    rcs.flush(*layer, Rc::clone(&self.runtime_context.dirty_canvases));
                }
                observe("visible_flush");
                prepare(self, rcs, true);
                observe("visible_dirty_preparation");
                dirty_layers.retain(|layer| !visible_layers.contains(layer));
                flush_layers.retain(|layer| !visible_layers.contains(layer));
                dirty_node_ids = remaining_nodes;
            }
        }

        self.draw_canvas_nodes(rcs, &dirty_node_ids);
        observe("draw");

        // A failed early flush can re-dirty a completed layer. Do not erase it
        // while finishing the remaining layers.
        for layer in &dirty_layers {
            self.runtime_context.dirty_canvases.borrow_mut()[*layer] = false;
        }
        for layer in failed_removal_layers {
            self.runtime_context.set_canvas_dirty(layer);
        }

        drop(prepare_timing);
        let _flush_timing = Span::new(Phase::Flush);
        for layer in flush_layers {
            rcs.flush(layer, Rc::clone(&self.runtime_context.dirty_canvases));
        }
        observe("flush");
        prepare(self, rcs, false);
        observe("remaining_preparation");
    }

    fn reconcile_render_work(
        &mut self,
        rcs: &mut dyn RenderContext,
        observe: &mut dyn FnMut(&'static str),
        synchronous: bool,
    ) -> (Vec<usize>, Vec<usize>, Vec<usize>) {
        use crate::render_instrumentation::{Phase, Span};
        self.update_layer_count(rcs);
        self.runtime_context.prepare_scene_geometry();
        #[cfg(feature = "3d")]
        self.runtime_context.resolve_solid_tile_damage(rcs, None);
        observe("geometry");

        if !self.runtime_context.has_canvas_render_work() {
            return (Vec::new(), Vec::new(), Vec::new());
        }

        // Legacy/unsplit rendering retries pending drawings through its traversal;
        // every visited layer must participate in ancestor clips and final flush.
        // Cooperative cold preparation instead owns first drawing when a surface
        // is available. Promoting still-pending offscreen nodes here turns an
        // unrelated animation into whole-app retry work and blocks settled replay.
        // Real content changes and resource completions dirty their layers at
        // the source; preserve those bits and all pending node flags.
        if synchronous || !rcs.prepares_surface_content() {
            for id in self.runtime_context.dirty_canvas_node_ids() {
                if let Some(node) = self.runtime_context.get_expanded_node_by_eid(id) {
                    self.runtime_context
                        .set_canvas_dirty(node.occlusion.get().render_layer_id);
                }
            }
        }

        let mut order_layers = Vec::new();
        for (layer, orders) in self.runtime_context.take_canvas_node_orders() {
            if layer >= self.runtime_context.layer_count.get() {
                continue;
            }
            let orders: Vec<_> = orders.into_iter().collect();
            if rcs.update_node_orders(layer, &orders) {
                order_layers.push(layer);
            } else {
                self.runtime_context.mark_canvas_nodes_on_layer_dirty_by_id(
                    layer,
                    &orders.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
                );
                self.runtime_context.set_canvas_dirty(layer);
            }
        }
        observe("order");

        let mut removals = self.runtime_context.take_canvas_node_removals();
        // Resizing drops truncated layers and their retained nodes together.
        // Retrying their old removals would keep nonexistent layers dirty forever.
        removals.retain(|(layer, _)| *layer < self.runtime_context.layer_count.get());
        let mut dirty_layers = self.runtime_context.dirty_canvas_layers();
        dirty_layers.extend(removals.iter().map(|(layer, _)| *layer));
        dirty_layers.sort_unstable();
        dirty_layers.dedup();
        let mut lighting_layers = dirty_layers.clone();
        if self.runtime_context.take_scene_lighting_dirty() {
            lighting_layers.extend(0..self.runtime_context.layer_count.get());
            lighting_layers.sort_unstable();
            lighting_layers.dedup();
        }
        lighting_layers.retain(|&layer| {
            let collect_timing = Span::new(Phase::Lighting);
            let lighting = self
                .runtime_context
                .collect_scene_lighting_for_layer(layer);
            drop(collect_timing);
            let _upload_timing = Span::new(Phase::LightingUpload);
            rcs.update_scene_lighting(
                layer,
                &lighting,
                self.runtime_context.canvas_surface_to_world(layer),
                self.runtime_context.lighting_view_for_layer(layer),
                !synchronous,
            )
        });
        // Slot/scope changes can invalidate node masks during lighting resolution.
        // Value-only changes must not enter the full-canvas clear/replay path.
        dirty_layers.extend(self.runtime_context.dirty_canvas_layers());
        dirty_layers.sort_unstable();
        dirty_layers.dedup();
        observe("lighting");
        let _prepare_timing = Span::new(Phase::Prepare);
        let removal_layers: HashSet<_> = removals.iter().map(|(layer, _)| *layer).collect();
        let targeted_replay_node_ids = self.runtime_context.take_targeted_canvas_replay_node_ids();
        for (layer, ids) in &targeted_replay_node_ids {
            let ids: Vec<_> = ids.iter().copied().collect();
            let missing = rcs.prepare_canvas_replay(*layer, &ids);
            self.runtime_context
                .mark_canvas_nodes_on_layer_dirty_by_id(*layer, &missing);
        }
        let retains_canvas_nodes = rcs.retains_canvas_nodes();
        let mut retained_full_replay_layers = Vec::new();
        if retains_canvas_nodes && !rcs.separates_surface_replay() {
            let dirty_node_ids_before_expansion = self.runtime_context.dirty_canvas_node_ids();
            for layer in &dirty_layers {
                let has_retained_removal = removal_layers.contains(layer);
                let has_targeted_conflict =
                    targeted_replay_node_ids
                        .get(layer)
                        .is_some_and(|targeted_node_ids| {
                            !self.dirty_layer_can_use_targeted_replay_nodes(
                                *layer,
                                &dirty_node_ids_before_expansion,
                                targeted_node_ids,
                            )
                        });
                if has_retained_removal || has_targeted_conflict {
                    rcs.clear_targeted_replay(*layer);
                    self.runtime_context
                        .mark_canvas_nodes_on_layer_dirty(*layer);
                    retained_full_replay_layers.push(*layer);
                }
            }
        }
        if !retains_canvas_nodes && (!dirty_layers.is_empty() || !removals.is_empty()) {
            let dirty_node_ids_before_expansion = self.runtime_context.dirty_canvas_node_ids();
            for layer in &dirty_layers {
                let can_use_targeted_replay_nodes = targeted_replay_node_ids
                    .get(layer)
                    .is_some_and(|targeted_node_ids| {
                        !removal_layers.contains(layer)
                            && self.dirty_layer_can_use_targeted_replay_nodes(
                                *layer,
                                &dirty_node_ids_before_expansion,
                                targeted_node_ids,
                            )
                    });
                if !can_use_targeted_replay_nodes {
                    rcs.clear_targeted_replay(*layer);
                    self.runtime_context
                        .mark_canvas_nodes_on_layer_dirty(*layer);
                }
            }
        }
        let has_dirty_nodes = self.runtime_context.has_dirty_canvas_nodes();
        let has_node_removals = !removals.is_empty();
        if !has_dirty_nodes && !has_node_removals {
            for layer in &dirty_layers {
                rcs.clear(*layer);
            }
        } else if !retains_canvas_nodes {
            for layer in &dirty_layers {
                rcs.clear(*layer);
            }
        } else {
            for layer in retained_full_replay_layers {
                rcs.clear(layer);
            }
        }

        let mut failed_removal_layers = Vec::new();
        for (layer, node_id) in removals {
            if !rcs.remove_node(layer, node_id) {
                self.runtime_context
                    .enqueue_canvas_node_removal(layer, node_id);
                failed_removal_layers.push(layer);
            }
        }
        observe("reconcile");
        lighting_layers.extend(dirty_layers.iter().copied());
        lighting_layers.extend(order_layers);
        lighting_layers.sort_unstable();
        lighting_layers.dedup();
        (dirty_layers, failed_removal_layers, lighting_layers)
    }

    fn partition_visible_render_work(
        &self,
        rcs: &dyn RenderContext,
        layers: &[usize],
        nodes: &[ExpandedNodeIdentifier],
        failed_removals: &[usize],
    ) -> Result<
        Option<(
            Vec<usize>,
            Vec<ExpandedNodeIdentifier>,
            Vec<ExpandedNodeIdentifier>,
        )>,
        &'static str,
    > {
        let mut ranked = Vec::with_capacity(layers.len());
        for layer in layers {
            let Some(rank) = rcs.ordinary_layer_priority(*layer) else {
                return Ok(None);
            };
            if rank <= 0 && !failed_removals.contains(layer) {
                ranked.push((rank, *layer));
            }
        }
        if ranked.is_empty() {
            return Ok(None);
        }
        ranked.sort_unstable();
        let visible_layers: Vec<_> = ranked.into_iter().map(|(_, layer)| layer).collect();
        // Validate the entire traversal before consuming any flags. A queued
        // unclippable fallback is not separable into independent layer groups.
        if !nodes.is_empty() {
            self.build_filtered_render_plan(
                self.root_expanded_node
                    .as_ref()
                    .ok_or("partition_missing_root")?,
                nodes,
            )
            .map_err(|reason| match reason {
                "unclippable_path" => "partition_unclippable_path",
                "missing_dirty_node" => "partition_missing_node",
                _ => "partition_unresolved_path",
            })?;
        }
        let mut visible_nodes = Vec::new();
        let mut remaining_nodes = Vec::new();
        for id in nodes {
            let node = self
                .runtime_context
                .get_expanded_node_by_eid(*id)
                .ok_or("partition_missing_node")?;
            let layer = node.occlusion.get().render_layer_id;
            // Nodes awaiting a cold target or decoded image can remain dirty
            // after their layer's previous ordinary pass. They belong to the
            // remainder, not to a reason for disabling visible-first drawing.
            if visible_layers.contains(&layer) {
                visible_nodes.push(*id);
            } else {
                remaining_nodes.push(*id);
            }
        }
        Ok(Some((visible_layers, visible_nodes, remaining_nodes)))
    }

    fn draw_canvas_nodes(
        &self,
        rcs: &mut dyn RenderContext,
        dirty_node_ids: &[ExpandedNodeIdentifier],
    ) {
        // This is pretty useful during debugging - left it here since I use it often. /Sam
        // crate::api::log(&format!("tree: {:#?}", self.root_node));
        if !dirty_node_ids.is_empty() {
            if let Some(root_expanded_node) = &self.root_expanded_node {
                match self.build_filtered_render_plan(root_expanded_node, dirty_node_ids) {
                    Ok(plan) => self.draw_filtered_render_plan(rcs, root_expanded_node, &plan),
                    Err(_reason) => {
                        #[cfg(debug_assertions)]
                        log::trace!(
                            "[pax-render-filter] fallback={} dirty_nodes={}",
                            _reason,
                            dirty_node_ids.len(),
                        );
                        root_expanded_node.recurse_render_queue(&self.runtime_context, rcs);
                    }
                }
            }
        }
        self.runtime_context.recurse_flush_queued_renders(rcs);
    }

    // The caller must build and consume this plan within one settled rendering
    // unit. It is not a scene snapshot that can survive a tick or host yield.
    fn draw_filtered_render_plan(
        &self,
        rcs: &mut dyn RenderContext,
        root: &Rc<ExpandedNode>,
        plan: &FilteredRenderPlan,
    ) {
        let mut stats = expanded_node::FilteredRenderStats::default();
        root.recurse_render_filtered(
            &self.runtime_context,
            rcs,
            &plan.render_path_nodes,
            &plan.dirty_nodes,
            &mut stats,
        );
        #[cfg(debug_assertions)]
        log::trace!(
            "[pax-render-filter] dirty_nodes={} path_nodes={} visited_path_nodes={} dirty_nodes_rendered={} skipped_subtrees={}",
            plan.dirty_nodes.len(),
            plan.render_path_nodes.len(),
            stats.path_nodes_visited,
            stats.dirty_nodes_rendered,
            stats.skipped_subtrees,
        );
    }

    pub fn get_expanded_node(&self, id: ExpandedNodeIdentifier) -> Option<Rc<ExpandedNode>> {
        let val = self.runtime_context.get_expanded_node_by_eid(id).clone();
        val.map(|v| v.clone())
    }

    /// Called by chassis when viewport size changes, e.g. with native window resizes
    pub fn set_viewport_size(&mut self, new_viewport_size: (f64, f64)) {
        const VIEWPORT_SIZE_EPSILON: f64 = 0.001;
        let current_viewport_size = self.runtime_context.globals().viewport.get().bounds;
        if (current_viewport_size.0 - new_viewport_size.0).abs() <= VIEWPORT_SIZE_EPSILON
            && (current_viewport_size.1 - new_viewport_size.1).abs() <= VIEWPORT_SIZE_EPSILON
        {
            return;
        }

        self.runtime_context.edit_globals(|globals| {
            globals
                .viewport
                .update(|t_and_b| t_and_b.bounds = new_viewport_size);
        });
        self.runtime_context.invalidate_viewport_presentation();
        self.runtime_context.mark_layer_canvas_plans_dirty();
        self.runtime_context.mark_viewport_occlusion_dirty();
    }

    pub fn update_layer_count(&self, rcs: &mut dyn RenderContext) {
        let curr_layer_count = self.runtime_context.layer_count.get();
        // A renderer can be replaced or shared across successive app revisions.
        // Its actual layer set, not process-global history, determines the resize.
        if rcs.layers() != curr_layer_count {
            rcs.resize_layers_to(
                curr_layer_count,
                Rc::clone(&self.runtime_context.dirty_canvases),
            );
        }
        self.runtime_context
            .resize_canvas_layers_to(curr_layer_count);
    }

    pub fn global_dispatch_focus(&self, args: Focus) -> bool {
        let Some(root_expanded_node) = &self.root_expanded_node else {
            return false;
        };
        let mut prevent_default = false;
        root_expanded_node.recurse_visit_postorder(&mut |expanded_node| {
            prevent_default |= expanded_node.dispatch_focus(
                Event::new(args.clone()),
                &self.runtime_context.globals(),
                &self.runtime_context,
            );
        });
        prevent_default
    }

    pub fn global_dispatch_select_start(&self, args: SelectStart) -> bool {
        let Some(root_expanded_node) = &self.root_expanded_node else {
            return false;
        };
        let mut prevent_default = false;
        root_expanded_node.recurse_visit_postorder(&mut |expanded_node| {
            prevent_default |= expanded_node.dispatch_select_start(
                Event::new(args.clone()),
                &self.runtime_context.globals(),
                &self.runtime_context,
            );
        });
        prevent_default
    }

    pub fn global_dispatch_key_down(&self, args: KeyDown) -> bool {
        let Some(root_expanded_node) = &self.root_expanded_node else {
            return false;
        };
        let mut prevent_default = false;
        root_expanded_node.recurse_visit_postorder(&mut |expanded_node| {
            prevent_default |= expanded_node.dispatch_key_down(
                Event::new(args.clone()),
                &self.runtime_context.globals(),
                &self.runtime_context,
            );
        });
        prevent_default
    }

    pub fn global_dispatch_key_up(&self, args: KeyUp) -> bool {
        let Some(root_expanded_node) = &self.root_expanded_node else {
            return false;
        };
        let mut prevent_default = false;
        root_expanded_node.recurse_visit_postorder(&mut |expanded_node| {
            prevent_default |= expanded_node.dispatch_key_up(
                Event::new(args.clone()),
                &self.runtime_context.globals(),
                &self.runtime_context,
            );
        });
        prevent_default
    }

    pub fn global_dispatch_key_press(&self, args: KeyPress) -> bool {
        let Some(root_expanded_node) = &self.root_expanded_node else {
            return false;
        };
        let mut prevent_default = false;
        root_expanded_node.recurse_visit_postorder(&mut |expanded_node| {
            prevent_default |= expanded_node.dispatch_key_press(
                Event::new(args.clone()),
                &self.runtime_context.globals(),
                &self.runtime_context,
            );
        });
        prevent_default
    }

    pub fn global_dispatch_gyro(&self, args: Gyro) -> bool {
        let mut prevent_default = false;
        for node_id in self.runtime_context.gyro_handler_nodes() {
            let Some(expanded_node) = self.runtime_context.get_expanded_node_by_eid(node_id) else {
                continue;
            };
            if expanded_node.is_preparing() {
                continue;
            }
            prevent_default |= expanded_node.dispatch_gyro(
                Event::new(args.clone()),
                &self.runtime_context.globals(),
                &self.runtime_context,
            );
        }
        prevent_default
    }

    pub fn global_dispatch_accel(&self, args: Accel) -> bool {
        let mut prevent_default = false;
        for node_id in self.runtime_context.accel_handler_nodes() {
            let Some(expanded_node) = self.runtime_context.get_expanded_node_by_eid(node_id) else {
                continue;
            };
            if expanded_node.is_preparing() {
                continue;
            }
            prevent_default |= expanded_node.dispatch_accel(
                Event::new(args.clone()),
                &self.runtime_context.globals(),
                &self.runtime_context,
            );
        }
        prevent_default
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::{ACCEL_HANDLERS, GYRO_HANDLERS, PRE_RENDER_HANDLERS, TICK_HANDLERS};
    use crate::{InstanceNode, InstantiationArgs};
    use pax_runtime_api::pax_value::{PaxAny, PaxValue};
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[cfg(target_os = "windows")]
    fn reconciliation_record(
        iteration: usize,
        outcome: &'static str,
    ) -> StartupReconciliationRecord {
        StartupReconciliationRecord {
            iteration,
            effect_drain_ms: 1.0,
            geometry_prepare_ms: 2.0,
            occlusion_ms: (outcome == "reconciled").then_some(3.0),
            iteration_ms: 7.0,
            unattributed_ms: if outcome == "reconciled" { 1.0 } else { 4.0 },
            outcome,
            geometry_delta: Default::default(),
            occlusion_delta: Default::default(),
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn startup_reconciliation_keeps_final_clean_check_within_fixed_bound() {
        let mut records = StartupReconciliationRecords::new();
        for iteration in 0..MAX_COMPOSITING_PASSES {
            records.push(reconciliation_record(iteration, "reconciled"));
        }
        assert!(!records.settled());
        records.push(reconciliation_record(MAX_COMPOSITING_PASSES, "clean"));
        assert_eq!(records.len, 17);
        assert_eq!(records.dropped, 0);
        assert!(records.settled());
        assert!(records.records[16].unwrap().occlusion_ms.is_none());

        records.push(reconciliation_record(17, "clean"));
        assert_eq!(records.len, 17);
        assert_eq!(records.dropped, 1);
        assert!(
            !records.settled(),
            "A truncated observation cannot claim settlement"
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn startup_reconciliation_pass_limit_does_not_report_an_occlusion_call() {
        let mut records = StartupReconciliationRecords::new();
        for iteration in 0..MAX_COMPOSITING_PASSES {
            records.push(reconciliation_record(iteration, "reconciled"));
        }
        records.push(reconciliation_record(MAX_COMPOSITING_PASSES, "pass_limit"));
        assert_eq!(records.len, 17);
        assert_eq!(records.dropped, 0);
        assert!(!records.settled());
        let final_record = records.records[16].unwrap();
        assert_eq!(final_record.effect_drain_ms, 1.0);
        assert_eq!(final_record.geometry_prepare_ms, 2.0);
        assert!(final_record.occlusion_ms.is_none());
        let diagnostic = format!("{final_record:?}");
        assert!(diagnostic.contains("outcome: \"pass_limit\""));
        assert!(diagnostic.contains("occlusion_ms: None"));
    }

    static TICK_CALLS: AtomicUsize = AtomicUsize::new(0);
    static PRE_RENDER_CALLS: AtomicUsize = AtomicUsize::new(0);
    static GYRO_CALLS: AtomicUsize = AtomicUsize::new(0);
    static ACCEL_CALLS: AtomicUsize = AtomicUsize::new(0);

    fn count_tick_handler(
        _properties: Rc<RefCell<PaxAny>>,
        _ctx: &NodeContext,
        _event: Option<PaxAny>,
    ) {
        TICK_CALLS.fetch_add(1, Ordering::SeqCst);
    }

    fn count_pre_render_handler(
        _properties: Rc<RefCell<PaxAny>>,
        _ctx: &NodeContext,
        _event: Option<PaxAny>,
    ) {
        PRE_RENDER_CALLS.fetch_add(1, Ordering::SeqCst);
    }

    fn count_gyro_handler(
        _properties: Rc<RefCell<PaxAny>>,
        _ctx: &NodeContext,
        _event: Option<PaxAny>,
    ) {
        GYRO_CALLS.fetch_add(1, Ordering::SeqCst);
    }

    fn count_accel_handler(
        _properties: Rc<RefCell<PaxAny>>,
        _ctx: &NodeContext,
        _event: Option<PaxAny>,
    ) {
        ACCEL_CALLS.fetch_add(1, Ordering::SeqCst);
    }

    fn empty_component() -> Rc<ComponentInstance> {
        component_with_transition_config(Default::default())
    }

    fn component_with_transition_config(
        transition_config: pax_manifest::cartridge_generation::ComponentTransitionConfig,
    ) -> Rc<ComponentInstance> {
        <ComponentInstance as InstanceNode>::instantiate(InstantiationArgs {
            prototypical_common_properties: crate::CommonPropertiesInit::Default,
            prototypical_properties: crate::PropertiesInit::Factory(Box::new(|_, _| {
                Some(Rc::new(RefCell::new(PaxAny::Builtin(PaxValue::default()))))
            })),
            handler_registry: None,
            children: None,
            component_template: None,
            component_settings: None,
            component_camera: None,
            template_node_identifier: None,
            template_node_type_id: None,
            template_node_selector_info: None,
            transition_config,
            properties_scope: crate::PropertiesScopeInit::None,
        })
    }

    fn component_with_lifecycle_handlers() -> Rc<ComponentInstance> {
        let mut registry = HandlerRegistry::default();
        registry.handlers.insert(
            TICK_HANDLERS.to_string(),
            vec![Handler::new_inline_handler(count_tick_handler)],
        );
        registry.handlers.insert(
            PRE_RENDER_HANDLERS.to_string(),
            vec![Handler::new_inline_handler(count_pre_render_handler)],
        );

        <ComponentInstance as InstanceNode>::instantiate(InstantiationArgs {
            prototypical_common_properties: crate::CommonPropertiesInit::Default,
            prototypical_properties: crate::PropertiesInit::Factory(Box::new(|_, _| {
                Some(Rc::new(RefCell::new(PaxAny::Builtin(PaxValue::default()))))
            })),
            handler_registry: Some(Rc::new(RefCell::new(registry))),
            children: None,
            component_template: None,
            component_settings: None,
            component_camera: None,
            template_node_identifier: None,
            template_node_type_id: None,
            template_node_selector_info: None,
            transition_config: Default::default(),
            properties_scope: crate::PropertiesScopeInit::None,
        })
    }

    fn component_with_sensor_handlers() -> Rc<ComponentInstance> {
        let mut registry = HandlerRegistry::default();
        registry.handlers.insert(
            GYRO_HANDLERS.to_string(),
            vec![Handler::new_inline_handler(count_gyro_handler)],
        );
        registry.handlers.insert(
            ACCEL_HANDLERS.to_string(),
            vec![Handler::new_inline_handler(count_accel_handler)],
        );

        <ComponentInstance as InstanceNode>::instantiate(InstantiationArgs {
            prototypical_common_properties: crate::CommonPropertiesInit::Default,
            prototypical_properties: crate::PropertiesInit::Factory(Box::new(|_, _| {
                Some(Rc::new(RefCell::new(PaxAny::Builtin(PaxValue::default()))))
            })),
            handler_registry: Some(Rc::new(RefCell::new(registry))),
            children: None,
            component_template: None,
            component_settings: None,
            component_camera: None,
            template_node_identifier: None,
            template_node_type_id: None,
            template_node_selector_info: None,
            transition_config: Default::default(),
            properties_scope: crate::PropertiesScopeInit::None,
        })
    }

    fn object_field(value: PaxValue, field: &str) -> PaxValue {
        let PaxValue::Object(fields) = value else {
            panic!("expected object value");
        };
        fields
            .into_iter()
            .find_map(|(name, value)| (name == field).then_some(value))
            .unwrap_or_else(|| panic!("expected object field {field}"))
    }

    #[test]
    fn empty_engine_can_tick_and_mount_later() {
        let mut engine = crate::test_support::empty_engine(
            (320.0, 240.0),
            Platform::Web,
            OS::Mac,
            Box::new(|| 0),
            layer_tiling::ScrollerTilingPolicy::default(),
        );

        assert!(engine.root_expanded_node.is_none());
        assert!(engine.runtime_context.get_root_expanded_node().is_none());
        assert!(engine.tick().is_empty());

        let root = engine.mount_root_component(empty_component());
        assert_eq!(
            engine.root_expanded_node.as_ref().map(|node| node.id),
            Some(root.id)
        );
        assert_eq!(
            engine
                .runtime_context
                .get_root_expanded_node()
                .map(|node| node.id),
            Some(root.id)
        );
        let _ = engine.tick();
    }

    #[test]
    fn loading_context_is_scoped_to_loader_and_expires_on_unmount() {
        use pax_runtime_api::loading::LoadingController;
        use pax_runtime_api::{LoaderDownload, LoaderState};
        let mut engine = crate::test_support::empty_engine(
            (320.0, 240.0),
            Platform::Web,
            OS::Mac,
            Box::new(|| 0),
            layer_tiling::ScrollerTilingPolicy::default(),
        );
        let _graph = engine.runtime_context.property_graph.enter();
        let controller = LoadingController::new();
        let attempt = controller.begin(LoaderState::default()).unwrap();
        let root = engine.mount_loading_component(empty_component(), controller.context());
        let context = root.get_node_context(&engine.runtime_context);
        assert!(context.loader().is_some());
        let descendant_scope = root.stack.push(Default::default());
        let expression = descendant_scope.resolve_symbol("@loader").unwrap();
        let state = LoaderState {
            download: LoaderDownload {
                received_bytes: 42,
                total_bytes: Some(100),
            },
            ..Default::default()
        };
        controller.publish(&attempt, state.clone());
        assert_eq!(
            expression.get_as_pax_value(),
            pax_runtime_api::ToPaxValue::to_pax_value(
                context.loader().unwrap().snapshot().unwrap()
            )
        );
        let application_root = engine.mount_root_component(empty_component());
        assert!(application_root
            .get_node_context(&engine.runtime_context)
            .loader()
            .is_none());
        assert!(application_root.stack.resolve_symbol("@loader").is_none());
        assert!(context.loader().is_none());
    }

    #[test]
    fn concurrent_applications_keep_lifetime_clock_and_entry_independent() {
        use pax_runtime_api::application::ApplicationInstance;
        use pax_runtime_api::{AppOptions, AppPhase, StopReason, TargetInfo};
        fn make(held: bool) -> PaxEngine {
            let owner = ApplicationInstance::prepare(
                TargetInfo::new(Platform::Web, OS::Mac),
                AppOptions::default(),
            )
            .unwrap();
            let entered = owner.enter();
            owner.initialize(|_| Ok(())).unwrap();
            let mut engine = crate::test_support::empty_engine(
                (320.0, 240.0),
                Platform::Web,
                OS::Mac,
                Box::new(|| 0),
                layer_tiling::ScrollerTilingPolicy::default(),
            );
            if held {
                engine.hold_presentation();
                engine.enable_resumable_startup();
            }
            engine.mount_root_component(component_with_transition_config(
                pax_manifest::cartridge_generation::ComponentTransitionConfig {
                    has_enter: true,
                    enter_frame_count: 10,
                    has_exit: true,
                    exit_frame_count: 3,
                    timeout_ms: 5000,
                    ..Default::default()
                },
            ));
            drop(entered);
            engine.activate_application();
            engine
        }
        let mut loader = make(false);
        let mut main = make(true);
        assert_ne!(
            loader.runtime_context.property_graph.id(),
            main.runtime_context.property_graph.id()
        );
        assert_ne!(
            loader.root_expanded_node.as_ref().unwrap().id,
            main.root_expanded_node.as_ref().unwrap().id
        );
        for _ in 0..5 {
            loader.tick();
            main.service_startup(4.0, || 0.0);
        }
        assert_eq!(loader.runtime_context.globals().elapsed_frames.get(), 5);
        assert_eq!(main.runtime_context.globals().elapsed_frames.get(), 0);
        let root = main.root_expanded_node.as_ref().unwrap().clone();
        assert_ne!(
            root.transition_phase.get(),
            pax_manifest::cartridge_generation::TRANSITION_PHASE_ENTER
        );
        for _ in 0..8 {
            if main.prepare_startup_presentation() {
                break;
            }
            main.service_startup(4.0, || 0.0);
        }
        assert_eq!(
            root.transition_phase.get(),
            pax_manifest::cartridge_generation::TRANSITION_PHASE_ENTER
        );
        assert_eq!(root.transition_playhead.get(), 0.0);
        assert_eq!(main.runtime_context.globals().elapsed_frames.get(), 0);
        main.publish_presentation();
        assert_eq!(
            root.transition_phase.get(),
            pax_manifest::cartridge_generation::TRANSITION_PHASE_ENTER
        );
        assert_eq!(root.transition_playhead.get(), 0.0);
        main.tick();
        assert_eq!(root.transition_playhead.get(), 1.0);
        loader.begin_presentation_exit();
        assert!(!loader.presentation_exit_complete());
        for _ in 0..3 {
            loader.tick();
        }
        assert!(loader.presentation_exit_complete());
        loader.shutdown(StopReason::HostClosed);
        assert_eq!(
            main.runtime_context.application.context().phase(),
            AppPhase::Active
        );
        main.tick();
        assert_eq!(root.transition_playhead.get(), 2.0);
    }

    #[test]
    fn unmount_clears_registered_root() {
        let mut engine = crate::test_support::empty_engine(
            (320.0, 240.0),
            Platform::Web,
            OS::Mac,
            Box::new(|| 0),
            layer_tiling::ScrollerTilingPolicy::default(),
        );

        engine.mount_root_component(empty_component());
        engine.unmount();

        assert!(engine.root_expanded_node.is_none());
        assert!(engine.runtime_context.get_root_expanded_node().is_none());
    }

    #[test]
    fn globals_expose_sensor_values_to_stack_frame() {
        let engine = crate::test_support::empty_engine(
            (320.0, 240.0),
            Platform::Web,
            OS::Mac,
            Box::new(|| 0),
            layer_tiling::ScrollerTilingPolicy::default(),
        );
        let globals = engine.runtime_context.globals();
        globals.gyro.set(Gyro {
            x: 1.0,
            y: 2.0,
            z: 3.0,
        });
        globals.accel.set(Accel {
            x: 4.0,
            y: 5.0,
            z: 6.0,
        });

        assert_eq!(
            globals
                .stack_frame()
                .resolve_symbol("@gyro")
                .unwrap()
                .get_as_pax_value(),
            PaxValue::Object(
                vec![
                    ("x".to_string(), PaxValue::Numeric(1.0.into())),
                    ("y".to_string(), PaxValue::Numeric(2.0.into())),
                    ("z".to_string(), PaxValue::Numeric(3.0.into())),
                ]
                .into_iter()
                .collect(),
            )
        );
        assert_eq!(
            globals
                .stack_frame()
                .resolve_symbol("@accel")
                .unwrap()
                .get_as_pax_value(),
            PaxValue::Object(
                vec![
                    ("x".to_string(), PaxValue::Numeric(4.0.into())),
                    ("y".to_string(), PaxValue::Numeric(5.0.into())),
                    ("z".to_string(), PaxValue::Numeric(6.0.into())),
                ]
                .into_iter()
                .collect(),
            )
        );
    }

    #[test]
    fn lifecycle_handlers_run_once_per_tick() {
        let mut previous_phases = None;
        for profiled in [false, true] {
            TICK_CALLS.store(0, Ordering::SeqCst);
            PRE_RENDER_CALLS.store(0, Ordering::SeqCst);
            let mut engine = crate::test_support::empty_engine(
                (320.0, 240.0),
                Platform::Web,
                OS::Mac,
                Box::new(|| 0),
                layer_tiling::ScrollerTilingPolicy::default(),
            );

            assert!(!engine.runtime_context.begin_work_profile());
            if profiled {
                engine.runtime_context.enable_work_profiling();
            }
            engine.mount_root_component(component_with_lifecycle_handlers());
            assert_eq!(engine.runtime_context.begin_work_profile(), profiled);
            let _ = engine.tick();

            assert_eq!(TICK_CALLS.load(Ordering::SeqCst), 1);
            assert_eq!(PRE_RENDER_CALLS.load(Ordering::SeqCst), 1);
            let mut phases = Vec::new();
            let _ = engine.tick_with_phase_observer(|phase| phases.push(phase));
            assert_eq!(TICK_CALLS.load(Ordering::SeqCst), 2);
            assert_eq!(PRE_RENDER_CALLS.load(Ordering::SeqCst), 2);
            assert_eq!(phases.first(), Some(&"property_import"));
            assert!(phases.windows(3).any(
                |window| window == ["property_import", "property_cleanup", "property_effects"]
            ));
            assert!(phases.contains(&"imperative_update"));
            assert!(phases
                .windows(2)
                .any(|window| window == ["tick_handlers", "property_import"]));
            assert!(phases
                .windows(2)
                .any(|window| window == ["pre_render_handlers", "property_import"]));
            assert_eq!(phases.last(), Some(&"native_culling"));

            if let Some(previous) = &previous_phases {
                assert_eq!(&phases, previous, "profiling preserves phase execution");
            }
            previous_phases = Some(phases);
            let scope = engine.runtime_context.profile_node_work(0, "test operation");
            assert_eq!(scope.is_some(), profiled);
            drop(scope);
            let report = engine.runtime_context.take_work_profile();
            assert_eq!(report.is_some(), profiled);
            assert!(engine.runtime_context.take_work_profile().is_none());
            if let Some(report) = report {
                assert_eq!(report.lifecycle.len(), 2);
                assert!(report
                    .lifecycle
                    .iter()
                    .all(|row| row.work.calls == 2 && row.identity.is_some()));
                assert!(report.reactive_totals.evaluations() > 0);
                let scope = report.scopes.iter().find(|row| row.1 == "test operation").unwrap();
                assert_eq!(scope.2.calls, 1);
                assert!(report.scopes.iter().all(|row| {
                    matches!(row.1, "test operation" | "retained motion propagation")
                }));
                assert!(engine.runtime_context.begin_work_profile());
                let empty = engine.runtime_context.take_work_profile().unwrap();
                assert!(empty.lifecycle.is_empty());
                assert!(empty.scopes.is_empty());
                assert_eq!(empty.reactive_totals.evaluations(), 0);
                engine.runtime_context.begin_work_profile();
                engine.unmount();
                assert!(engine.runtime_context.take_work_profile().is_none());
            }
        }
    }

    #[test]
    fn sensor_handlers_dispatch_through_registered_nodes() {
        GYRO_CALLS.store(0, Ordering::SeqCst);
        ACCEL_CALLS.store(0, Ordering::SeqCst);
        let mut engine = crate::test_support::empty_engine(
            (320.0, 240.0),
            Platform::Web,
            OS::Mac,
            Box::new(|| 0),
            layer_tiling::ScrollerTilingPolicy::default(),
        );

        assert!(!engine.global_dispatch_gyro(Gyro::default()));
        assert!(!engine.global_dispatch_accel(Accel::default()));
        engine.mount_root_component(component_with_sensor_handlers());
        assert!(!engine.global_dispatch_gyro(Gyro::default()));
        assert!(!engine.global_dispatch_accel(Accel::default()));

        assert_eq!(GYRO_CALLS.load(Ordering::SeqCst), 1);
        assert_eq!(ACCEL_CALLS.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn globals_expose_clock_aliases_to_stack_frame() {
        let engine = crate::test_support::empty_engine(
            (320.0, 240.0),
            Platform::Web,
            OS::Mac,
            Box::new(|| 123),
            layer_tiling::ScrollerTilingPolicy::default(),
        );
        let globals = engine.runtime_context.globals();
        let stack = globals.stack_frame();

        assert_eq!(
            stack.resolve_symbol("@frames").unwrap().get_as_pax_value(),
            PaxValue::Numeric(0.into())
        );
        assert_eq!(
            stack.resolve_symbol("@millis").unwrap().get_as_pax_value(),
            PaxValue::Numeric(123.into())
        );
        let old_frames_symbol = format!("{}{}", "@frames", "_elapsed");
        let old_millis_symbol = format!("{}{}", "@elapsed", "_millis");
        assert!(stack.resolve_symbol(&old_frames_symbol).is_none());
        assert!(stack.resolve_symbol(&old_millis_symbol).is_none());
    }

    #[test]
    fn globals_expose_target_aliases_to_stack_frame() {
        let engine = crate::test_support::empty_engine(
            (320.0, 240.0),
            Platform::Native,
            OS::IPad,
            Box::new(|| 0),
            layer_tiling::ScrollerTilingPolicy::default(),
        );
        let globals = engine.runtime_context.globals();
        let stack = globals.stack_frame();

        assert_eq!(
            stack.resolve_symbol("@ios").unwrap().get_as_pax_value(),
            PaxValue::Bool(true)
        );
        assert_eq!(
            stack.resolve_symbol("@ipad").unwrap().get_as_pax_value(),
            PaxValue::Bool(true)
        );
        assert_eq!(
            stack.resolve_symbol("@iphone").unwrap().get_as_pax_value(),
            PaxValue::Bool(false)
        );
        assert_eq!(
            stack.resolve_symbol("@native").unwrap().get_as_pax_value(),
            PaxValue::Bool(true)
        );
        assert_eq!(
            object_field(
                stack.resolve_symbol("@target").unwrap().get_as_pax_value(),
                "ipad"
            ),
            PaxValue::Bool(true)
        );
    }

    #[test]
    fn renderer_globals_are_complementary_and_independent_of_target() {
        let engine = crate::test_support::empty_engine(
            (320.0, 240.0),
            Platform::Web,
            OS::Mac,
            Box::new(|| 0),
            layer_tiling::ScrollerTilingPolicy::default(),
        );
        for gpu in [true, false] {
            engine
                .runtime_context
                .edit_globals(|globals| globals.renderer_is_gpu = gpu);
            let stack = engine.runtime_context.globals().stack_frame();
            assert_eq!(
                stack.resolve_symbol("@gpu").unwrap().get_as_pax_value(),
                PaxValue::Bool(gpu)
            );
            assert_eq!(
                stack.resolve_symbol("@cpu").unwrap().get_as_pax_value(),
                PaxValue::Bool(!gpu)
            );
            assert_eq!(
                stack.resolve_symbol("@web").unwrap().get_as_pax_value(),
                PaxValue::Bool(true)
            );
        }
    }

    #[test]
    fn globals_expose_viewport_orientation_aliases_to_stack_frame() {
        let engine = crate::test_support::empty_engine(
            (320.0, 240.0),
            Platform::Web,
            OS::Mac,
            Box::new(|| 0),
            layer_tiling::ScrollerTilingPolicy::default(),
        );
        let globals = engine.runtime_context.globals();
        let stack = globals.stack_frame();

        assert_eq!(
            stack
                .resolve_symbol("@landscape")
                .unwrap()
                .get_as_pax_value(),
            PaxValue::Bool(true)
        );
        assert_eq!(
            stack.resolve_symbol("@major").unwrap().get_as_pax_value(),
            PaxValue::Numeric(320.0.into())
        );
        assert_eq!(
            object_field(
                stack
                    .resolve_symbol("@viewport")
                    .unwrap()
                    .get_as_pax_value(),
                "minor"
            ),
            PaxValue::Numeric(240.0.into())
        );

        globals.viewport.update(|viewport| {
            viewport.bounds = (240.0, 320.0);
        });

        assert_eq!(
            stack
                .resolve_symbol("@portrait")
                .unwrap()
                .get_as_pax_value(),
            PaxValue::Bool(true)
        );
        assert_eq!(
            stack.resolve_symbol("@minor").unwrap().get_as_pax_value(),
            PaxValue::Numeric(240.0.into())
        );
    }
}

impl Drop for PaxEngine {
    fn drop(&mut self) {
        self.shutdown(pax_runtime_api::StopReason::HostClosed);
    }
}
