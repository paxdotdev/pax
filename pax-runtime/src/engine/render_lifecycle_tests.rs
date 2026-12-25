use super::*;
use kurbo::{Affine, BezPath, Rect, Shape};
use pax_runtime_api::{
    LocalProperty as Property, Paint, ResolvedMaterial, ResolvedStroke, SceneLighting,
};
use std::rc::Weak;

#[derive(Default)]
struct RecordingRenderer {
    gpu: bool,
    gpu_busy: bool,
    render_turn_depth: usize,
    completed_render_turns: usize,
    layer_count: usize,
    pending: bool,
    removals: Vec<(usize, u32)>,
    clears: Vec<usize>,
    lighting_updates: Vec<usize>,
    flushes: Vec<usize>,
    jobs: Vec<pax_runtime_api::ReplayCanvasLayerUpdate>,
    deferred: Vec<usize>,
    retained_submissions: Vec<usize>,
    repair_siblings: Vec<usize>,
    presented: Vec<usize>,
    prepared_tiles: Vec<usize>,
    cached: bool,
    blocked_layers: HashSet<usize>,
    followups: HashMap<usize, usize>,
    priorities: HashMap<usize, i32>,
    initializations: Vec<usize>,
    async_initialization: bool,
    after_initialization: Option<fn(&mut Self)>,
    in_flight: Vec<usize>,
    events: Vec<(&'static str, usize)>,
    ordinary_priorities: HashMap<usize, i32>,
    ordinary_rank_reads: RefCell<Vec<usize>>,
    clip_depths: HashMap<usize, usize>,
    failed_flushes: HashSet<usize>,
    accepts_order_updates: bool,
    unmodified_layers: HashSet<usize>,
    order_updates: Vec<(usize, Vec<(u32, i32)>)>,
    cold_preparation: bool,
    cold_records: Option<HashSet<u32>>,
    recording: bool,
    fail_recording: bool,
    recording_sessions: usize,
    capture_ids: Vec<u32>,
    #[cfg(feature = "shaders")]
    shader_children: Vec<Vec<u32>>,
    #[cfg(feature = "3d")]
    depth_updates: Vec<(u32, Option<pax_runtime_api::DepthPlane>)>,
    submission_clock: Option<Rc<std::cell::Cell<f64>>>,
}

impl RenderContext for RecordingRenderer {
    fn is_gpu(&self) -> bool {
        self.gpu
    }
    fn begin_render_turn(&mut self, _: u64, _: u64) -> bool {
        if self.render_turn_depth == 0 && self.gpu_busy {
            return false;
        }
        self.render_turn_depth += 1;
        true
    }
    fn end_render_turn(&mut self) {
        assert!(self.render_turn_depth > 0);
        self.render_turn_depth -= 1;
        if self.render_turn_depth == 0 {
            self.completed_render_turns += 1;
        }
    }
    #[cfg(feature = "shaders")]
    fn begin_shader_effect(
        &mut self,
        _: usize,
        _: u32,
        _: i32,
        _: &pax_runtime_api::ShaderEffect,
        _: Affine,
        _: (f64, f64),
        _: &[pax_runtime_api::OpacityScope],
        children: &[u32],
    ) -> bool {
        self.shader_children.push(children.to_vec());
        true
    }
    #[cfg(feature = "3d")]
    fn set_node_depth_plane(
        &mut self,
        _: usize,
        id: u32,
        plane: Option<pax_runtime_api::DepthPlane>,
    ) {
        self.depth_updates.push((id, plane));
    }
    fn prepares_surface_content(&self) -> bool {
        self.cold_preparation
    }
    fn separates_surface_replay(&self) -> bool {
        self.cold_preparation
    }
    fn update_node_orders(&mut self, layer: usize, orders: &[(u32, i32)]) -> bool {
        self.order_updates.push((layer, orders.to_vec()));
        self.accepts_order_updates
    }
    fn layers(&self) -> usize {
        self.layer_count
    }
    fn resize_layers_to(&mut self, count: usize, _: Rc<RefCell<Vec<bool>>>) {
        self.layer_count = count;
    }
    fn clear(&mut self, layer: usize) {
        assert!(layer < self.layer_count);
        self.clears.push(layer);
    }
    fn flush(&mut self, layer: usize, dirty: Rc<RefCell<Vec<bool>>>) {
        if self.unmodified_layers.contains(&layer) {
            self.events.push(("empty", layer));
            return;
        }
        if let Some(clock) = &self.submission_clock {
            clock.set(clock.get() + 5.0);
        }
        assert!(layer < self.layer_count);
        self.flushes.push(layer);
        assert_eq!(self.clip_depths.get(&layer).copied().unwrap_or(0), 0);
        if self.failed_flushes.contains(&layer) {
            dirty.borrow_mut()[layer] = true;
        }
        self.presented.push(layer);
        self.events.push(("submit", layer));
        if let Some(remaining) = self.followups.get_mut(&layer) {
            if *remaining > 0 {
                *remaining -= 1;
                self.jobs.push(replay_job(layer));
            }
        }
    }
    fn take_settled_surface_replays(&mut self) -> Vec<pax_runtime_api::ReplayCanvasLayerUpdate> {
        self.jobs.sort_by_key(|job| {
            (
                self.priorities.get(&job.layer).copied().unwrap_or(0),
                job.layer,
            )
        });
        std::mem::take(&mut self.jobs)
    }
    fn flush_visible_first(&mut self, layer: usize, dirty: Rc<RefCell<Vec<bool>>>) {
        if self.repair_siblings.is_empty() {
            self.flush(layer, dirty);
        } else {
            self.retained_submissions.append(&mut self.repair_siblings);
        }
    }
    fn surface_replay_priority(&self, layer: usize) -> i32 {
        self.priorities.get(&layer).copied().unwrap_or(0)
    }
    fn ordinary_layer_priority(&self, layer: usize) -> Option<i32> {
        self.ordinary_rank_reads.borrow_mut().push(layer);
        self.ordinary_priorities.get(&layer).copied()
    }
    fn can_retain_visible_frame(&self) -> bool {
        self.cold_preparation && self.in_flight.is_empty()
    }
    fn retain_layer_submission(&mut self, layer: usize, _: Rc<RefCell<Vec<bool>>>) {
        self.events.push(("retain", layer));
        self.retained_submissions.push(layer);
    }
    fn layer_flush_is_empty(&self, layer: usize) -> bool {
        self.unmodified_layers.contains(&layer)
    }
    fn ordinary_surface_work_drained(&self) -> bool {
        self.cold_preparation
            && self
                .jobs
                .iter()
                .all(|job| self.surface_replay_priority(job.layer) > 0)
            && self.in_flight.is_empty()
            && self.initializations.is_empty()
            && self.visible_submissions_drained()
    }
    fn first_surface_ready(&self, layer: usize, key: &str) -> bool {
        layer == 1 && key == "complete"
    }
    fn visible_submissions_drained(&self) -> bool {
        self.retained_submissions
            .iter()
            .all(|layer| self.surface_replay_priority(*layer) > 0)
    }
    fn submit_initial_row_repaint(&mut self, max_pixels: u64) -> bool {
        max_pixels >= 100 && self.submit_deferred_surface(false)
    }
    fn submit_loader_image_repaint(&mut self, max_pixels: u64) -> bool {
        if max_pixels < 100 || self.retained_submissions.is_empty() {
            return false;
        }
        let layer = self.retained_submissions.remove(0);
        self.events.push(("image", layer));
        true
    }
    fn submit_deferred_surface(&mut self, visible_only: bool) -> bool {
        let next = self
            .retained_submissions
            .iter()
            .position(|layer| !visible_only || self.surface_replay_priority(*layer) <= 0);
        let Some(index) = next else { return false };
        let layer = self.retained_submissions.remove(index);
        self.events.push(("submit", layer));
        if let Some(clock) = &self.submission_clock {
            clock.set(clock.get() + 5.0);
        }
        true
    }
    fn begin_node(&mut self, layer: usize, id: u32, _: i32, _: u32) -> bool {
        assert_eq!(self.clip_depths[&layer], 1, "ancestor clip missing");
        self.events.push(("draw", layer));
        if self.recording {
            self.capture_ids.push(id);
            self.cold_records.as_mut().unwrap().insert(id);
        }
        true
    }
    fn missing_surface_drawings(&mut self, _: usize, ids: &[u32]) -> Option<Vec<u32>> {
        self.cold_records.as_ref().map(|records| {
            ids.iter()
                .copied()
                .filter(|id| !records.contains(id))
                .collect()
        })
    }
    #[cfg(feature = "shaders")]
    fn can_record_surface_shader_effects(&self) -> bool {
        false
    }
    fn begin_surface_recording(&mut self, _: usize) -> bool {
        assert!(!self.recording);
        self.recording = true;
        self.recording_sessions += 1;
        true
    }
    fn end_surface_recording(&mut self, _: usize) -> bool {
        self.recording = false;
        !self.fail_recording
    }
    fn begin_surface_fallback(&mut self, layer: usize) -> bool {
        self.events.push(("fallback", layer));
        true
    }
    fn start_surface_initialization(&mut self, before: i32) -> bool {
        let selected = self
            .initializations
            .iter()
            .enumerate()
            .filter(|(_, layer)| self.surface_replay_priority(**layer).max(0) < before)
            .min_by_key(|(_, layer)| self.surface_replay_priority(**layer))
            .map(|(index, _)| index);
        let Some(index) = selected else {
            return false;
        };
        let layer = self.initializations.remove(index);
        self.events.push(("initialize", layer));
        if self.async_initialization {
            self.in_flight.push(layer);
        } else {
            self.jobs.push(replay_job(layer));
        }
        if let Some(complete) = self.after_initialization.take() {
            complete(self);
        }
        true
    }
    fn defer_surface_replay(&mut self, layer: usize) {
        self.deferred.push(layer);
        if !self.jobs.iter().any(|job| job.layer == layer) {
            self.jobs.push(replay_job(layer));
        }
    }
    fn prepare_settled_surface_replay(&mut self, layer: usize, _: &[u32]) -> bool {
        let ready = self.cached && !self.blocked_layers.contains(&layer);
        if ready {
            self.prepared_tiles.push(layer);
        }
        ready
    }
    fn set_scene_lighting(&mut self, layer: usize, _: &SceneLighting) {
        assert!(layer < self.layer_count);
        self.lighting_updates.push(layer);
    }
    fn remove_node(&mut self, layer: usize, node: u32) -> bool {
        assert!(layer < self.layer_count);
        self.removals.push((layer, node));
        !self.pending
    }
    fn fill_with_opacity(&mut self, _: usize, _: BezPath, _: &Paint, _: f64) {
        unreachable!()
    }
    fn stroke_with_opacity(&mut self, _: usize, _: BezPath, _: &ResolvedStroke, _: f64) {
        unreachable!()
    }
    fn stroke_with_draw_range_and_material_and_opacity(
        &mut self,
        _: usize,
        _: BezPath,
        _: &ResolvedStroke,
        _: &ResolvedMaterial,
        _: f64,
        _: f64,
        _: f64,
    ) {
        unreachable!()
    }
    fn save(&mut self, layer: usize) {
        *self.clip_depths.entry(layer).or_default() += 1;
    }
    fn restore(&mut self, layer: usize) {
        *self.clip_depths.get_mut(&layer).unwrap() -= 1;
    }
    fn clip(&mut self, layer: usize, _: BezPath) {
        assert!(self.clip_depths[&layer] > 0);
    }
    fn transform(&mut self, _: usize, _: Affine) {
        unreachable!()
    }
    fn load_image(&mut self, _: &str, _: &[u8], _: usize, _: usize) {
        unreachable!()
    }
    fn draw_image(&mut self, _: usize, _: &str, _: Rect) {
        unreachable!()
    }
    fn draw_image_with_opacity(&mut self, _: usize, _: &str, _: Rect, _: f64) {
        unreachable!()
    }
    fn get_image_size(&mut self, _: &str) -> Option<(usize, usize)> {
        unreachable!()
    }
    fn image_loaded(&self, _: &str) -> bool {
        unreachable!()
    }
    fn resize(&mut self, _: usize, _: usize) {
        unreachable!()
    }
    fn refresh_layers(&mut self, _: &[usize]) {
        unreachable!()
    }
}

fn engine() -> PaxEngine {
    crate::test_support::empty_engine(
        (320.0, 240.0),
        Platform::Web,
        OS::Mac,
        Box::new(|| 0),
        Default::default(),
    )
}

fn replay_job(layer: usize) -> pax_runtime_api::ReplayCanvasLayerUpdate {
    pax_runtime_api::ReplayCanvasLayerUpdate {
        layer,
        regions: Some(vec![Rect::new(0.0, 0.0, 32.0, 32.0)]),
    }
}

struct RenderProbe {
    base: crate::BaseInstance,
    clips: bool,
}

impl crate::InstanceNode for RenderProbe {
    fn instantiate(args: crate::InstantiationArgs) -> Rc<Self> {
        let clips = args.children.is_some();
        Rc::new(Self {
            base: crate::BaseInstance::new(
                args,
                crate::InstanceFlags {
                    invisible_to_slot: false,
                    invisible_to_raycasting: true,
                    layer: if clips {
                        crate::api::Layer::DontCare
                    } else {
                        crate::api::Layer::Canvas
                    },
                    is_component: false,
                    is_slot: false,
                },
            ),
            clips,
        })
    }
    fn base(&self) -> &crate::BaseInstance {
        &self.base
    }
    fn resolve_debug(
        &self,
        f: &mut std::fmt::Formatter,
        _: Option<&ExpandedNode>,
    ) -> std::fmt::Result {
        f.debug_struct("RenderProbe").finish()
    }
    fn handle_pre_render(
        &self,
        _: &ExpandedNode,
        ctx: &Rc<RuntimeContext>,
        rcs: &mut dyn RenderContext,
    ) {
        if self.clips {
            for layer in ctx.dirty_canvas_layers() {
                rcs.save(layer);
                rcs.clip(layer, Rect::new(0.0, 0.0, 32.0, 32.0).to_path(0.1));
            }
        }
    }
    fn handle_post_render(
        &self,
        _: &ExpandedNode,
        ctx: &Rc<RuntimeContext>,
        rcs: &mut dyn RenderContext,
    ) {
        if self.clips {
            for layer in ctx.dirty_canvas_layers() {
                rcs.restore(layer);
            }
        }
    }
    fn render(&self, node: &ExpandedNode, ctx: &Rc<RuntimeContext>, rcs: &mut dyn RenderContext) {
        if !self.clips && ctx.is_canvas_node_dirty(&node.id) {
            let layer = node.occlusion.get().render_layer_id;
            if rcs.begin_node(layer, node.id.to_u32(), node.occlusion.get().z_index, 0)
                && rcs.end_node(layer, node.id.to_u32())
            {
                ctx.clear_canvas_node_dirty(&node.id);
            }
        }
    }
}

fn render_probe_args() -> crate::InstantiationArgs {
    crate::InstantiationArgs {
        prototypical_common_properties: crate::CommonPropertiesInit::Default,
        prototypical_properties: crate::PropertiesInit::Factory(Box::new(|_, existing| {
            existing
                .is_none()
                .then(|| Rc::new(RefCell::new(PaxAny::Builtin(Default::default()))))
        })),
        handler_registry: None,
        children: None,
        component_template: None,
        component_settings: None,
        component_camera: None,
        template_node_identifier: None,
        template_node_type_id: None,
        template_node_selector_info: None,
        transition_config: Default::default(),
        properties_scope: crate::PropertiesScopeInit::None,
    }
}

#[test]
fn node_inspection_resolves_baked_identity_without_preparing_geometry() {
    use crate::InstanceNode;
    use pax_manifest::{
        LocationInfo, TemplateNodeId, TemplateNodeSelectorInfo, TypeId,
        UniqueTemplateNodeIdentifier,
    };
    let mut engine = engine();
    let ctx = engine.runtime_context.clone();
    let _graph = ctx.property_graph.enter();
    let mut args = render_probe_args();
    let component = TypeId::build_singleton("example::Main", Some("Main"));
    args.template_node_identifier = Some(UniqueTemplateNodeIdentifier::build(
        component,
        TemplateNodeId::build(7),
    ));
    args.template_node_type_id = Some(TypeId::build_singleton(
        "example::Rectangle",
        Some("Rectangle"),
    ));
    args.template_node_selector_info = Some(TemplateNodeSelectorInfo {
        source_location: Some(LocationInfo {
            start_line_col: (4, 2),
            end_line_col: (5, 9),
        }),
        ..Default::default()
    });
    let mut root_args = render_probe_args();
    root_args.component_template = Some(RefCell::new(vec![RenderProbe::instantiate(args)]));
    let root = ExpandedNode::initialize_root(ComponentInstance::instantiate(root_args), &ctx);
    engine.root_expanded_node = Some(root.clone());
    engine.tick();
    let child = root.children.get()[0].clone();
    let before = ctx.occlusion_stats();
    let node = ctx.inspect_node(child.id.to_u32()).unwrap();
    assert_eq!(node.component.as_deref(), Some("example::Main"));
    assert_eq!(node.node_type.as_deref(), Some("example::Rectangle"));
    assert_eq!(node.template_node_id, Some(7));
    assert_eq!(node.source_start, Some((5, 3)));
    assert_eq!(node.source_end, Some((6, 10)));
    assert_eq!(node.template_parent, Some(root.id.to_u32()));
    assert!(node.attached > 0);
    assert!(node.has_occlusion_record);
    assert_eq!(ctx.occlusion_stats().passes, before.passes);
    assert_eq!(
        ctx.occlusion_stats().clip_geometry_preparations,
        before.clip_geometry_preparations
    );
    assert!(ctx.inspect_node(u32::MAX).is_none());
}

fn dirty_render_probe() -> (PaxEngine, RecordingRenderer, Vec<Rc<ExpandedNode>>) {
    // Unprioritized traversal draws warm layer 0 first.
    dirty_render_probe_with_layers(&[1, 0])
}

fn dirty_render_probe_with_layers(
    layers: &[usize],
) -> (PaxEngine, RecordingRenderer, Vec<Rc<ExpandedNode>>) {
    use crate::InstanceNode;
    let mut engine = engine();
    let _graph = engine.runtime_context.property_graph.enter();
    let mut clip_args = render_probe_args();
    clip_args.children = Some(RefCell::new(
        layers
            .iter()
            .map(|_| RenderProbe::instantiate(render_probe_args()) as Rc<dyn InstanceNode>)
            .collect(),
    ));
    let mut root_args = render_probe_args();
    root_args.component_template = Some(RefCell::new(vec![RenderProbe::instantiate(clip_args)]));
    let root = ExpandedNode::initialize_root(
        ComponentInstance::instantiate(root_args),
        &engine.runtime_context,
    );
    engine.root_expanded_node = Some(root.clone());
    engine.tick();
    let nodes = root.children.get()[0].children.get();
    assert_eq!(nodes.len(), layers.len());
    engine.runtime_context.layer_count.set(2);
    engine.runtime_context.resize_canvas_layers_to(2);
    let mut renderer = RecordingRenderer::default();
    engine.render(&mut renderer);
    for (node, &layer) in nodes.iter().zip(layers) {
        let mut occlusion = node.occlusion.get();
        occlusion.render_layer_id = layer;
        node.occlusion.set(occlusion);
        engine.runtime_context.mark_canvas_node_dirty(node.id);
        engine.runtime_context.set_canvas_dirty(layer);
    }
    renderer.events.clear();
    renderer.ordinary_priorities = HashMap::from([(0, 5), (1, 0)]);
    renderer.priorities = renderer.ordinary_priorities.clone();
    renderer.cached = true;
    (engine, renderer, nodes)
}

#[test]
fn first_page_tile_requires_its_own_drawing_and_settled_page_paint() {
    let (engine, mut renderer, nodes) = dirty_render_probe();
    let ctx = &engine.runtime_context;
    let host = &nodes[0];
    let page = host.id.to_u32();
    let mut state = surface_work::RenderWorkState::default();
    host.browser_content_layer_id.set(Some(1));
    ctx.register_layer_scroller_owner(1, host.id);
    let ready = |state: &_, renderer: &RecordingRenderer| {
        engine.first_scroll_surface_ready(state, renderer, page, "complete")
    };
    assert!(!ready(&state, &renderer));
    ctx.dirty_canvases.borrow_mut()[1] = false;
    assert!(ctx.is_canvas_dirty(&0), "an unrelated cold layer can wait");
    assert!(ready(&state, &renderer));
    assert!(!engine.first_scroll_surface_ready(&state, &renderer, page, "replay"));
    renderer.retained_submissions.push(1);
    assert!(!ready(&state, &renderer));
    renderer.retained_submissions.clear();
    ctx.mark_scene_lighting_dirty();
    assert!(!ready(&state, &renderer));
    assert!(ctx.take_scene_lighting_dirty());
    state.pending_lighting_flushes.insert(1);
    assert!(!ready(&state, &renderer));
    state.pending_lighting_flushes.clear();
    assert!(ready(&state, &renderer));
    ctx.register_layer_scroller_owner(1, nodes[1].id);
    assert!(!ready(&state, &renderer));
}

#[test]
fn deferred_canvas_layer_hints_follow_reassignment_without_another_dirty_mark() {
    let (engine, _, nodes) = dirty_render_probe();
    let ctx = &engine.runtime_context;
    let _graph = ctx.property_graph.enter();
    let (moving, fixed) = (&nodes[0], &nodes[1]);
    let selected = |layer| {
        engine
            .build_layer_render_plan(layer)
            .unwrap()
            .map(|plan| plan.dirty_nodes)
            .unwrap_or_default()
    };
    assert_eq!(selected(0), HashSet::from([fixed.id]));
    assert_eq!(ctx.dirty_canvas_layer_candidates(0), vec![fixed.id]);
    ctx.mark_canvas_node_dirty(moving.id);
    assert_eq!(ctx.dirty_canvas_layer_candidates(0), vec![fixed.id]);

    // The final placement can be assigned after the damage was recorded.
    let mut order = moving.occlusion.get();
    order.render_layer_id = 2;
    moving.occlusion.set(order);
    order.render_layer_id = 0;
    moving.occlusion.set(order);
    assert_eq!(selected(0), HashSet::from([moving.id, fixed.id]));
    assert!(selected(1).is_empty());
    order.render_layer_id = 1;
    moving.occlusion.replace_with_literal(order, None);
    assert_eq!(selected(1), HashSet::from([moving.id]));
    assert_eq!(ctx.dirty_canvas_node_ids().len(), 2);
}

#[test]
fn deferred_canvas_watch_limit_keeps_unwatched_nodes_eligible() {
    let mut layers = [1; 130];
    layers[0] = 0;
    let (engine, _, nodes) = dirty_render_probe_with_layers(&layers);
    let ctx = &engine.runtime_context;
    let _graph = ctx.property_graph.enter();
    let selected = |layer| {
        engine
            .build_layer_render_plan(layer)
            .unwrap()
            .unwrap()
            .dirty_nodes
    };
    let (fixed, deferred) = nodes.split_first().unwrap();
    assert_eq!(selected(0), HashSet::from([fixed.id]));

    // The first plan can watch only 128 of 129 deferred drawings. Discover
    // which one stayed on the live path without relying on hash iteration order.
    let candidates = ctx.dirty_canvas_layer_candidates(0);
    assert_eq!(candidates.len(), 2);
    assert!(candidates.contains(&fixed.id));
    let live = deferred
        .iter()
        .find(|n| candidates.contains(&n.id))
        .unwrap();
    let watched = deferred
        .iter()
        .find(|n| !candidates.contains(&n.id))
        .unwrap();
    for node in [live, watched] {
        node.occlusion.update(|order| order.render_layer_id = 0);
    }
    let moved = HashSet::from([fixed.id, live.id, watched.id]);
    assert_eq!(selected(0), moved);
    let remaining = deferred
        .iter()
        .map(|n| n.id)
        .filter(|id| !moved.contains(id))
        .collect::<HashSet<_>>();
    assert_eq!(selected(1), remaining);
    assert_eq!(ctx.dirty_canvas_node_ids().len(), nodes.len());
}

#[test]
fn empty_layer_proof_bounds_live_candidates_and_respects_deferred_invalidations() {
    let (engine, _, nodes) = dirty_render_probe_with_layers(&[1; 384]);
    let ctx = &engine.runtime_context;
    let _graph = ctx.property_graph.enter();
    ctx.set_canvas_dirty(0);
    let plan = || assert!(engine.build_layer_render_plan(0).unwrap().is_none());
    let empty = || ctx.canvas_layer_has_no_drawings_pending(0);

    // Only ordinary plans install watches. At 256 live candidates the proof
    // must defer, even though every node currently belongs to the warm layer.
    plan();
    assert!(!empty());
    assert_eq!(ctx.dirty_canvas_layer_candidates(0).len(), 256);
    plan();
    assert!(empty());
    let live = ctx.dirty_canvas_layer_candidates(0);
    assert_eq!(live.len(), 128);
    let moving = nodes.iter().find(|n| n.id == live[0]).unwrap();
    moving.occlusion.update(|order| order.render_layer_id = 0);
    assert!(!empty());
    moving.occlusion.update(|order| order.render_layer_id = 1);
    assert!(empty());

    plan();
    assert!(ctx.dirty_canvas_layer_candidates(0).is_empty());
    assert!(empty());
    // Even a round trip to the same placement invalidates a watched hint.
    // Do not consume the notification or skip the next ordinary recheck.
    moving.occlusion.update(|order| order.render_layer_id = 0);
    assert!(!empty());
    moving.occlusion.update(|order| order.render_layer_id = 1);
    assert!(!empty());
    assert_eq!(ctx.dirty_canvas_layer_candidates(0), vec![moving.id]);
    plan();
    assert!(empty());
    assert_eq!(ctx.dirty_canvas_node_ids().len(), nodes.len());
    let warm = engine.build_layer_render_plan(1).unwrap().unwrap();
    assert_eq!(warm.dirty_nodes.len(), nodes.len());
}

#[test]
fn retired_layer_notification_neither_recreates_nor_consumes_dirty_work() {
    let (engine, _, nodes) = dirty_render_probe();
    let ctx = &engine.runtime_context;
    let _graph = ctx.property_graph.enter();
    let moving = &nodes[0];
    engine.build_layer_render_plan(0).unwrap();
    moving.occlusion.update(|order| order.render_layer_id = 0);
    ctx.clear_canvas_node_dirty(&moving.id);
    assert_eq!(ctx.dirty_canvas_layer_candidates(0), vec![nodes[1].id]);

    ctx.mark_canvas_node_dirty(moving.id);
    assert!(engine.build_layer_render_plan(1).unwrap().is_none());
    moving.occlusion.update(|order| order.render_layer_id = 1);
    ctx.remove_from_cache(moving);
    ctx.add_to_cache(moving);
    let plan = engine.build_layer_render_plan(1).unwrap().unwrap();
    assert_eq!(plan.dirty_nodes, HashSet::from([moving.id]));
    assert_eq!(ctx.dirty_canvas_node_ids().len(), 2);
}

#[test]
fn batched_cold_capture_shares_ancestor_traversal_and_preserves_pending_nodes() {
    let (engine, mut renderer, nodes) = dirty_render_probe();
    let _graph = engine.runtime_context.property_graph.enter();
    for node in &nodes {
        let mut occlusion = node.occlusion.get();
        occlusion.render_layer_id = 0;
        node.occlusion.set(occlusion);
    }
    renderer.cold_records = Some(HashSet::new());
    let ids: Vec<_> = nodes.iter().map(|node| node.id.to_u32()).collect();
    engine.filtered_render_plan_inputs.borrow_mut().clear();
    let frames = engine.runtime_context.globals().elapsed_frames.get();
    assert!(engine.record_surface_nodes(&mut renderer, 0, &ids));
    assert_eq!(renderer.recording_sessions, 1);
    assert_eq!(renderer.capture_ids.len(), 2);
    assert_eq!(engine.filtered_render_plan_inputs.borrow().len(), 1);
    assert_eq!(engine.filtered_render_plan_inputs.borrow()[0].len(), 2);
    assert!(renderer
        .missing_surface_drawings(0, &ids)
        .unwrap()
        .is_empty());
    assert_eq!(renderer.clip_depths[&0], 0);
    assert_eq!(
        engine.runtime_context.globals().elapsed_frames.get(),
        frames
    );
    renderer.fail_recording = true; // Cache pressure must select direct fallback.
    assert!(!engine.record_surface_nodes(&mut renderer, 0, &ids));
    assert!(!renderer.recording);
    assert_eq!(renderer.clip_depths[&0], 0);
}

#[cfg(feature = "shaders")]
struct ShaderProbe(crate::BaseInstance);
#[cfg(feature = "shaders")]
impl crate::InstanceNode for ShaderProbe {
    fn instantiate(args: crate::InstantiationArgs) -> Rc<Self> {
        Rc::new(Self(crate::BaseInstance::new(
            args,
            crate::InstanceFlags {
                layer: crate::api::Layer::Canvas,
                invisible_to_slot: false,
                invisible_to_raycasting: false,
                is_component: false,
                is_slot: false,
            },
        )))
    }
    fn base(&self) -> &crate::BaseInstance {
        &self.0
    }
    fn resolve_debug(
        &self,
        f: &mut std::fmt::Formatter,
        _: Option<&ExpandedNode>,
    ) -> std::fmt::Result {
        f.write_str("ShaderProbe")
    }
    fn shader_effect(&self, _: &ExpandedNode) -> Option<pax_runtime_api::ShaderEffect> {
        use pax_runtime_api::{ShaderEffect, ShaderInput, ShaderPass, ShaderProgram};
        static PROGRAM: ShaderProgram = ShaderProgram {
            label: "identity capture probe",
            passes: &[ShaderPass {
                label: "identity",
                source: "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p); }",
                parameters: &[],
                inputs: [ShaderInput::Subtree; 2],
                downsample: 1,
            }],
        };
        Some(ShaderEffect {
            lighting: None,
            program: &PROGRAM,
            parameters: vec![vec![]],
            outset: 0.0,
        })
    }
}

#[cfg(feature = "shaders")]
#[test]
fn shader_capture_uses_only_presented_startup_children() {
    use crate::InstanceNode;

    let mut engine = engine();
    engine.enable_resumable_startup();
    let ctx = Rc::clone(&engine.runtime_context);
    let _graph = ctx.property_graph.enter();
    let mut child = render_probe_args();
    child.prototypical_common_properties =
        crate::CommonPropertiesInit::Factory(Box::new(|_, _| {
            let properties = crate::api::CommonProperties::default();
            properties
                .x
                .set(Some(pax_runtime_api::Size::Pixels(500.into())));
            properties
                .width
                .set(Some(pax_runtime_api::Size::Pixels(30.into())));
            properties
                .height
                .set(Some(pax_runtime_api::Size::Pixels(30.into())));
            Some(Rc::new(RefCell::new(properties)))
        }));
    let mut effect = render_probe_args();
    effect.children = Some(RefCell::new(vec![RenderProbe::instantiate(child)]));
    let mut root = render_probe_args();
    root.component_template = Some(RefCell::new(vec![ShaderProbe::instantiate(effect)]));
    engine.mount_root_component(ComponentInstance::instantiate(root));
    for _ in 0..2000 {
        engine.service_startup(0.0, || 0.0);
        if engine.accept_startup_measurements() {
            break;
        }
    }
    assert!(engine.prepare_startup_presentation());
    let effect = engine.root_expanded_node.as_ref().unwrap().children.get()[0].clone();
    let child = effect.children.get()[0].clone();
    assert!(effect.attached.get() > 0);
    assert_eq!(
        child.attached.get(),
        0,
        "offscreen child remains a continuation"
    );
    assert!(effect.presentation_children(&ctx).is_empty());
    // A pending child has no assigned layer. Capturing it would incorrectly
    // reject a valid effect on a later canvas surface during early reveal.
    let assigned = effect.occlusion.get();
    let mut occlusion = assigned;
    occlusion.render_layer_id = 1;
    effect.occlusion.set(occlusion);
    let mut renderer = RecordingRenderer {
        gpu: true,
        ..Default::default()
    };
    assert!(effect.render_shader_effect(&ctx, &mut renderer));
    assert_eq!(renderer.shader_children, vec![Vec::<u32>::new()]);
    // The non-root layer above was synthesized for the pending-child check.
    // Resume this root-surface fixture on its actual published layer.
    effect.occlusion.set(assigned);

    for _ in 0..2000 {
        if !engine.startup_pending() {
            break;
        }
        if engine.accept_startup_measurements() {
            engine.resume_startup_after_presentation();
        }
        engine.service_startup(0.0, || 0.0);
    }
    assert!(!engine.startup_pending());
    assert!(child.attached.get() > 0);
    engine.tick();
    // This direct capture call stands in for a caller with an active clip.
    renderer
        .clip_depths
        .insert(child.occlusion.get().render_layer_id, 1);
    assert!(effect.render_shader_effect(&ctx, &mut renderer));
    assert_eq!(
        renderer.shader_children.last().unwrap(),
        &[child.id.to_u32()]
    );
}

#[cfg(feature = "shaders")]
#[test]
fn cold_shader_capture_preserves_settlement_and_submits_after_surface_completion() {
    use crate::conditional::{ConditionalInstance, ConditionalProperties};
    use crate::repeat::{RepeatInstance, RepeatProperties};
    use crate::InstanceNode;
    use pax_runtime_api::{pax_value::ToFromPaxAny, ToPaxValue};

    for nested in [false, true] {
        let mut engine = engine();
        let _graph = engine.runtime_context.property_graph.enter();
        // Control flow and components have no drawing to consume a geometry
        // invalidation. These mirror the website's stalled shader subtree.
        let mut repeat = render_probe_args();
        repeat.children = Some(RefCell::new(vec![RenderProbe::instantiate(
            render_probe_args(),
        )]));
        repeat.prototypical_properties = crate::PropertiesInit::Factory(Box::new(|_, existing| {
            existing.is_none().then(|| {
                Rc::new(RefCell::new(
                    RepeatProperties {
                        source_expression: Property::new(vec![1isize].to_pax_value()),
                        ..Default::default()
                    }
                    .to_pax_any(),
                ))
            })
        }));
        let mut conditional = render_probe_args();
        conditional.children = Some(RefCell::new(vec![RepeatInstance::instantiate(repeat)]));
        conditional.prototypical_properties =
            crate::PropertiesInit::Factory(Box::new(|_, existing| {
                existing.is_none().then(|| {
                    Rc::new(RefCell::new(
                        ConditionalProperties {
                            boolean_expression: Property::new(true),
                            conditional_branches: vec![],
                        }
                        .to_pax_any(),
                    ))
                })
            }));
        let mut group = render_probe_args();
        group.component_template = Some(RefCell::new(vec![ConditionalInstance::instantiate(
            conditional,
        )]));
        let mut child: Rc<dyn InstanceNode> = ComponentInstance::instantiate(group);
        if nested {
            let mut args = render_probe_args();
            args.children = Some(RefCell::new(vec![child]));
            child = ShaderProbe::instantiate(args);
        }
        let mut effect = render_probe_args();
        effect.children = Some(RefCell::new(vec![child]));
        let mut clip = render_probe_args();
        clip.children = Some(RefCell::new(vec![ShaderProbe::instantiate(effect)]));
        let mut root_args = render_probe_args();
        root_args.component_template = Some(RefCell::new(vec![RenderProbe::instantiate(clip)]));
        let root = ExpandedNode::initialize_root(
            ComponentInstance::instantiate(root_args),
            &engine.runtime_context,
        );
        engine.root_expanded_node = Some(root);
        engine.tick();
        let mut renderer = RecordingRenderer {
            gpu: true,
            ..Default::default()
        };
        engine.render(&mut renderer);
        engine.runtime_context.prepare_scene_geometry();
        engine.runtime_context.drain_node_effects();
        engine.runtime_context.take_occlusion_dirty();
        engine.runtime_context.prepare_scene_geometry();
        engine
            .runtime_context
            .dirty_canvases
            .borrow_mut()
            .fill(false);
        engine.runtime_context.take_canvas_node_orders();
        assert!(engine.runtime_context.can_present_settled_surfaces());
        let preparations = engine.runtime_context.scene_geometry_stats().preparations;

        renderer.cold_preparation = true;
        renderer.cold_records = Some(HashSet::new());
        renderer.cached = true;
        renderer.jobs = vec![replay_job(0)];
        renderer.presented.clear();
        renderer.events.clear();
        renderer.shader_children.clear();
        let report = engine.present_surfaces(
            &mut renderer,
            &mut surface_work::SurfaceWorkBudget::new(4.0),
            || 0.0,
            1,
            &Default::default(),
            true,
        );
        assert_eq!(
            report.submitted, 1,
            "nested={nested}, blocker={:?}, deferred={}",
            report.blocker, report.deferred,
        );
        assert_eq!(
            report.fallbacks, 1,
            "shader captures use the complete-tile fallback",
        );
        assert!(engine.runtime_context.can_present_settled_surfaces());
        assert_eq!(
            engine.runtime_context.scene_geometry_stats().preparations,
            preparations,
        );
        assert!(renderer.jobs.is_empty());
        assert_eq!(renderer.recording_sessions, 0);
        assert_eq!(renderer.shader_children.len(), if nested { 2 } else { 1 });
        assert_eq!(
            renderer.events,
            [("fallback", 0), ("draw", 0), ("submit", 0)]
        );
        assert_eq!(renderer.presented, [0]);
    }
}

#[test]
fn cooperative_cold_tile_batches_but_synchronous_capture_keeps_primitive_units() {
    for (one_unit, fail_recording) in [(true, false), (false, false), (true, true)] {
        let (engine, mut renderer, nodes) = dirty_render_probe();
        let _graph = engine.runtime_context.property_graph.enter();
        for node in &nodes {
            let mut occlusion = node.occlusion.get();
            occlusion.render_layer_id = 0;
            node.occlusion.set(occlusion);
            engine
                .runtime_context
                .invalidate_scene_geometry(node.id.to_u32());
        }
        engine.runtime_context.drain_node_effects();
        engine.runtime_context.take_occlusion_dirty();
        engine.runtime_context.prepare_scene_geometry();
        engine
            .runtime_context
            .dirty_canvases
            .borrow_mut()
            .fill(false);
        engine.runtime_context.take_canvas_node_orders();
        renderer.cold_preparation = true;
        renderer.cold_records = Some(HashSet::new());
        renderer.fail_recording = fail_recording;
        renderer.jobs = vec![replay_job(0)];
        let report = engine.present_surfaces(
            &mut renderer,
            &mut surface_work::SurfaceWorkBudget::new(4.0),
            || 0.0,
            i32::MAX,
            &Default::default(),
            one_unit,
        );
        assert_eq!(report.submitted, 1, "blocker: {:?}", report.blocker);
        assert_eq!(renderer.recording_sessions, if one_unit { 1 } else { 2 });
        assert_eq!(report.fallbacks, usize::from(fail_recording));
        assert_eq!(renderer.capture_ids.len(), 2);
        assert_eq!(renderer.clip_depths[&0], 0);
    }
}

#[test]
fn cooperative_layers_yield_without_lifecycle_or_stale_selection() {
    let (mut engine, mut renderer, nodes) = dirty_render_probe();
    let frames = engine.runtime_context.globals().elapsed_frames.get();
    let mut state = surface_work::RenderWorkState::default();
    state.begin(1);
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    let first = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert!(first.pending);
    assert_eq!(first.ordinary_layers, 1);
    assert_eq!(first.ordinary_drawn_layers, 1);
    assert_eq!(first.ordinary_flush_only_layers, 0);
    assert_eq!(renderer.events, [("draw", 1), ("submit", 1)]);
    // The chosen layer's rank already describes the physical lease for this selection.
    let queries = renderer.ordinary_rank_reads.borrow();
    assert_eq!(queries.iter().filter(|&&layer| layer == 1).count(), 1);
    drop(queries);
    assert!(engine.runtime_context.is_canvas_node_dirty(&nodes[1].id));
    assert!(engine.runtime_context.is_canvas_dirty(&0));
    // A reversal changes the next selection, not a copied queue from first call.
    renderer.ordinary_priorities.insert(0, -2);
    let next = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert_eq!(next.ordinary_layers, 1);
    assert_eq!(
        renderer.events,
        [("draw", 1), ("submit", 1), ("draw", 0), ("submit", 0)]
    );
    assert_eq!(
        engine.runtime_context.globals().elapsed_frames.get(),
        frames
    );
    assert!(!engine.runtime_context.has_dirty_canvas_layers());
    assert!(renderer.clip_depths.values().all(|depth| *depth == 0));
    let done = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert!(!done.pending);
    assert_eq!(done.units, 0);
}

#[test]
fn retained_visible_work_finishes_while_a_new_pose_is_dirty() {
    let (mut engine, mut renderer, nodes) = dirty_render_probe();
    renderer.cold_preparation = true;
    let mut state = surface_work::RenderWorkState::default();
    state.begin(1);
    renderer.in_flight.push(1);
    assert!(!engine.retain_visible_frame(&mut renderer, &mut state));
    assert!(renderer.events.is_empty());
    renderer.in_flight.clear();
    assert!(engine.retain_visible_frame(&mut renderer, &mut state));
    assert_eq!(renderer.events, [("draw", 1), ("retain", 1)]);
    assert!(engine.runtime_context.is_canvas_dirty(&0));

    let x = nodes[0].common_properties.borrow().borrow().x.clone();
    let next_x = Some(pax_runtime_api::Size::Pixels(12.into()));
    x.set(next_x.clone());
    assert_eq!(x.get(), next_x);
    engine.runtime_context.mark_canvas_node_dirty(nodes[0].id);
    engine.runtime_context.set_canvas_dirty(1);
    renderer.gpu_busy = true;
    assert!(!engine.submit_retained_frame(&mut renderer, 3., || 0.));
    renderer.gpu_busy = false;
    assert!(engine.submit_retained_frame(&mut renderer, 3., || 0.));
    assert_eq!(renderer.events, [("draw", 1), ("retain", 1), ("submit", 1)]);
    assert!(engine.runtime_context.is_canvas_node_dirty(&nodes[0].id));
    assert!(engine.runtime_context.is_canvas_dirty(&1));
    assert!(engine.runtime_context.is_canvas_dirty(&0));
}

#[test]
fn last_visible_submission_can_finish_at_the_deadline() {
    let (engine, mut renderer, _) = dirty_render_probe();
    renderer.retained_submissions = vec![1, 2, 3];
    renderer.priorities.insert(2, 1);
    assert!(!engine.submit_retained_frame(&mut renderer, 0., || 0.));
    assert_eq!(renderer.retained_submissions, [2, 3]);
    assert!(engine.submit_retained_frame(&mut renderer, 0., || 0.));
    assert_eq!(renderer.retained_submissions, [2]);
    renderer.priorities.insert(2, 0);
    assert!(engine.submit_retained_frame(&mut renderer, 0., || 0.));
    assert!(renderer.retained_submissions.is_empty());
}

#[test]
fn visible_completion_does_not_wait_for_a_failed_warm_flush() {
    let (mut engine, mut renderer, _) = dirty_render_probe();
    renderer.failed_flushes.insert(0); // Offscreen, but retained for later retry.
    let mut state = surface_work::RenderWorkState::default();
    state.begin(1);
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    let visible = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert!(
        visible.pending,
        "optional work remains after the urgent boundary"
    );
    assert!(!visible.visible_pending);
    let warm = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert!(warm.blocked);
    assert!(!warm.visible_pending);
    assert!(engine.runtime_context.is_canvas_dirty(&0));
    state.continue_epoch(2);
    let retry = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert!(
        !retry.visible_pending,
        "a warm retry cannot close the visible gate"
    );
}

#[test]
fn ordinary_slice_reports_the_last_visible_draw_and_waits_for_its_followup() {
    for (followup, failed) in [(false, false), (true, false), (false, true)] {
        let (mut engine, mut renderer, nodes) = dirty_render_probe();
        engine.render(&mut renderer);
        renderer.cold_preparation = true;
        renderer.ordinary_priorities.insert(1, 0);
        renderer.priorities.insert(0, 4);
        renderer.jobs.push(replay_job(0));
        if followup {
            renderer.followups.insert(1, 1);
        }
        if failed {
            renderer.failed_flushes.insert(1);
        }
        let clock = Rc::new(std::cell::Cell::new(0.0));
        renderer.submission_clock = Some(clock.clone());
        engine.runtime_context.mark_canvas_node_dirty(nodes[0].id);
        engine.runtime_context.set_canvas_dirty(1);
        let mut state = surface_work::RenderWorkState::default();
        state.begin(1);
        let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
        let report =
            engine.service_render_work(&mut renderer, &mut state, &mut budget, 2.0, || clock.get());
        assert_eq!(report.ordinary_layers, 1);
        assert!(report.pending, "optional work still yields to the host");
        assert_eq!(report.visible_pending, followup || failed);
        assert!(renderer.jobs.iter().any(|job| job.layer == 0));
    }
}

#[test]
fn last_replay_can_publish_at_the_slice_boundary_only_when_visible_work_is_drained() {
    for (enabled, followup, failed, other_visible) in [
        (false, false, false, false),
        (true, false, false, false),
        (true, true, false, false),
        (true, false, true, false),
        (true, false, false, true),
    ] {
        let (mut engine, mut renderer, _) = dirty_render_probe();
        engine.render(&mut renderer);
        renderer.cold_preparation = true;
        renderer.cached = true;
        renderer.priorities.insert(1, -1);
        renderer
            .priorities
            .insert(0, if other_visible { 0 } else { 4 });
        renderer.jobs = vec![replay_job(1), replay_job(0)];
        if followup {
            renderer.followups.insert(1, 1);
        }
        if failed {
            renderer.failed_flushes.insert(1);
        }
        let clock = Rc::new(std::cell::Cell::new(0.0));
        renderer.submission_clock = Some(clock.clone());
        let mut state = surface_work::RenderWorkState::default();
        state.set_yield_after_visible_replay(enabled);
        state.begin(1);
        let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
        let report =
            engine.service_render_work(&mut renderer, &mut state, &mut budget, 2.0, || clock.get());
        assert_eq!(report.preparation.submitted, 1);
        assert_eq!(report.ordinary_layers, 0);
        assert!(report.pending);
        assert!(renderer.jobs.iter().any(|job| job.layer == 0));
        assert_eq!(
            report.visible_pending,
            !enabled || followup || failed || other_visible
        );
    }
}

#[test]
fn incoming_replay_can_end_a_slice_only_after_all_visible_submissions() {
    for (enabled, visible_pending, dirty) in [
        (false, false, false),
        (true, false, false),
        (true, true, false),
        (true, false, true),
    ] {
        let (mut engine, mut renderer, _) = dirty_render_probe();
        engine.render(&mut renderer);
        renderer.cold_preparation = true;
        renderer.cached = true;
        renderer.priorities.insert(0, 0);
        renderer.priorities.insert(1, 1);
        renderer.jobs = vec![replay_job(1)];
        if visible_pending {
            renderer.retained_submissions.push(0);
        }
        if dirty {
            renderer.ordinary_priorities.insert(0, 0);
            engine.runtime_context.set_canvas_dirty(0);
        }
        let clock = Rc::new(std::cell::Cell::new(0.0));
        renderer.submission_clock = Some(clock.clone());
        let mut state = surface_work::RenderWorkState::default();
        state.set_yield_after_visible_replay(enabled);
        state.begin(1);
        state.prefer_preparation = true;
        state.set_incoming_surface_selected(true);
        let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
        let report =
            engine.service_render_work(&mut renderer, &mut state, &mut budget, 2.0, || clock.get());
        assert_eq!(report.preparation.submitted, 1);
        assert!(report.pending);
        assert_eq!(report.visible_pending, !enabled || visible_pending || dirty);
    }
}

#[test]
fn failed_visible_flush_still_blocks_publication_after_its_attempt() {
    let (mut engine, mut renderer, _) = dirty_render_probe();
    renderer.failed_flushes.insert(1);
    let mut state = surface_work::RenderWorkState::default();
    state.begin(1);
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    for _ in 0..3 {
        let report =
            engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
        assert!(report.visible_pending);
    }
    renderer.failed_flushes.clear();
    state.continue_epoch(2);
    let report = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert!(!report.visible_pending);
}

#[test]
fn cooperative_animation_cannot_starve_admitted_incoming_tiles_across_frames() {
    let mut engine = engine();
    engine.tick();
    engine.runtime_context.layer_count.set(2);
    let mut renderer = RecordingRenderer::default();
    engine.render(&mut renderer);
    renderer.events.clear();
    renderer.cached = true;
    renderer.ordinary_priorities.insert(1, 0);
    renderer.priorities.insert(0, 5);
    renderer.initializations.push(0);
    let clock = Rc::new(std::cell::Cell::new(0.0));
    renderer.submission_clock = Some(clock.clone());
    let mut state = surface_work::RenderWorkState::default();
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);

    // Every ordinary frame invalidates an already-painted animation. Its atomic
    // draw consumes a slice; assume no continuation runs before the next frame.
    for epoch in 0..4 {
        engine.runtime_context.set_canvas_dirty(1);
        state.begin(epoch);
        engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || clock.get());
    }
    assert!(renderer.events.contains(&("initialize", 0)));
    assert!(renderer.events.contains(&("submit", 0)));
    assert!(renderer.events.contains(&("submit", 1)));
}

#[test]
fn repairing_an_already_drawn_viewport_yields_before_new_offscreen_work() {
    for prefer_preparation in [false, true] {
        let mut engine = engine();
        let mut renderer = RecordingRenderer::default();
        engine.tick();
        engine.runtime_context.layer_count.set(3);
        engine.render(&mut renderer);
        renderer.cached = true;
        renderer.events.clear();
        renderer.priorities = HashMap::from([(0, 3), (1, 1), (2, 0)]);
        let mut state = surface_work::RenderWorkState::default();
        let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
        state.begin(1);
        let idle = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.);
        assert!(!idle.visible_pending);

        // A scroll changed the visible set after the last seal. The redraw is
        // already submitted, and the next lease is waiting for its first draw.
        renderer.jobs = vec![replay_job(1)];
        state.prefer_preparation = prefer_preparation;
        state.set_incoming_surface_selected(true);
        state.request_publication_boundary();
        let repair = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.);
        assert!(!repair.visible_pending && repair.pending);
        assert!(renderer.events.is_empty());
        assert_eq!(repair.units, 0);

        // New visible work must still be serviced, and the old optional grant
        // must be available once there is a publication opportunity.
        renderer.jobs.push(replay_job(2));
        state.request_publication_boundary();
        let changed =
            engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.);
        assert!(!changed.visible_pending);
        assert_eq!(renderer.events, [("submit", 2)]);
        engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.);
        assert_eq!(renderer.events, [("submit", 2), ("submit", 1)]);
    }
}

#[test]
fn a_selected_first_draw_gets_one_turn_ahead_of_deferred_offscreen_repaints() {
    for (selected, available, first) in [(true, true, 1), (false, true, 2), (true, false, 2)] {
        let mut engine = engine();
        engine.tick();
        engine.runtime_context.layer_count.set(3);
        let mut renderer = RecordingRenderer::default();
        engine.render(&mut renderer);
        renderer.events.clear();
        renderer.cached = true;
        renderer
            .priorities
            .insert(1, surface_work::INCOMING_FIRST_DRAW_RANK);
        renderer.priorities.insert(2, 4);
        if available {
            renderer.jobs.push(replay_job(1));
        }
        renderer.retained_submissions = vec![2, 0];
        let mut state = surface_work::RenderWorkState::default();
        state.begin(1);
        state.set_incoming_surface_selected(selected);
        let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
        let visible = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3., || 0.);
        assert!(!visible.visible_pending);
        assert_eq!(renderer.events, [("submit", 0)]);
        engine.service_render_work(&mut renderer, &mut state, &mut budget, 3., || 0.);
        assert_eq!(renderer.events[1], ("submit", first));
        assert!(renderer.events.contains(&("submit", 2)));
    }
}

#[test]
fn a_loader_publication_waits_for_visible_submissions_and_shares_the_row_limit() {
    let mut engine = engine();
    engine.tick();
    engine.runtime_context.layer_count.set(3);
    let mut renderer = RecordingRenderer::default();
    engine.render(&mut renderer);
    renderer.cached = true;
    renderer.priorities.insert(2, 4);
    renderer.retained_submissions = vec![2];
    let mut state = surface_work::RenderWorkState::default();
    state.begin(1);
    renderer.events.clear();
    renderer.retained_submissions.push(1);
    assert!(!engine.submit_loader_repaint(&mut renderer, &mut state, 100));
    assert!(renderer.submit_deferred_surface(true));
    renderer.gpu_busy = true;
    assert!(!engine.submit_loader_repaint(&mut renderer, &mut state, 100));
    renderer.gpu_busy = false;
    assert!(!engine.submit_loader_repaint(&mut renderer, &mut state, 99));
    assert!(engine.submit_loader_repaint(&mut renderer, &mut state, 100));
    renderer.retained_submissions.push(2);
    state.begin(2);
    assert!(!engine.submit_loader_repaint(&mut renderer, &mut state, 100));
    assert_eq!(renderer.events, [("submit", 1), ("submit", 2)]);
}

#[test]
fn loader_clear_repairs_share_three_rows_and_one_turn_per_epoch() {
    let mut engine = engine();
    engine.tick();
    engine.runtime_context.layer_count.set(3);
    let mut renderer = RecordingRenderer::default();
    engine.render(&mut renderer);
    renderer.cached = true;
    renderer.priorities.insert(2, 4);
    renderer.events.clear();
    renderer.retained_submissions = vec![2];
    let mut state = surface_work::RenderWorkState::default();
    state.set_initial_row_repaint_limit(3);
    state.begin(1);
    assert!(!engine.submit_loader_repaint(&mut renderer, &mut state, 99));
    assert!(engine.submit_loader_repaint(&mut renderer, &mut state, 100));

    renderer.retained_submissions.push(2);
    state.begin(1);
    assert!(!engine.submit_loader_repaint(&mut renderer, &mut state, 100));
    state.begin(2);
    state.set_loader_repaint(surface_work::LoaderRepaint::InitialRow {
        max_pixels: 100,
        latest_start_ms: 10,
        fallback_to_any: false,
    });
    let mut budget = surface_work::SurfaceWorkBudget::new(4.);
    engine.service_render_work(&mut renderer, &mut state, &mut budget, 3., || 0.);
    assert!(state.loader_repainted);
    renderer.retained_submissions.push(2);
    assert!(!engine.submit_loader_repaint(&mut renderer, &mut state, 100));

    state.begin(3);
    assert!(engine.submit_loader_repaint(&mut renderer, &mut state, 100));
    renderer.retained_submissions.push(2);
    state.set_initial_row_repaint_limit(3);
    state.begin(4);
    assert!(!engine.submit_loader_repaint(&mut renderer, &mut state, 100));
    assert_eq!(renderer.events, [("submit", 2); 3]);
}

#[test]
fn loader_repaints_prefer_new_images_after_clears_while_time_remains() {
    let mut engine = engine();
    engine.tick();
    engine.runtime_context.layer_count.set(3);
    let mut renderer = RecordingRenderer::default();
    engine.render(&mut renderer);
    renderer.cached = true;
    renderer.priorities.insert(2, 4);
    renderer.events.clear();
    let mut state = surface_work::RenderWorkState::default();
    state.set_initial_row_repaint_limit(2);
    let mut budget = surface_work::SurfaceWorkBudget::new(4.);
    for (epoch, latest_start_ms) in [(1, 10), (2, 10), (3, 10), (4, 0)] {
        state.begin(epoch);
        state.set_loader_repaint(surface_work::LoaderRepaint::InitialRow {
            max_pixels: 100,
            latest_start_ms,
            fallback_to_any: true,
        });
        renderer.retained_submissions.push(2);
        engine.service_render_work(&mut renderer, &mut state, &mut budget, 3., || 0.);
        assert!(state.loader_repainted);
        assert_eq!(state.initial_row_available(), epoch < 2);
    }
    assert_eq!(
        renderer.events,
        [("submit", 2), ("submit", 2), ("image", 2), ("submit", 2)]
    );
}

#[test]
fn loader_exit_row_spends_an_unused_row_or_repairs_an_image_after_visible_work() {
    let mut engine = engine();
    engine.tick();
    let mut renderer = RecordingRenderer::default();
    renderer.priorities.insert(2, 4);
    let mut state = surface_work::RenderWorkState::default();
    state.begin(1);
    renderer.retained_submissions = vec![2, 0];
    assert!(!engine.submit_loader_exit_row(&mut renderer, &mut state, 100, false));
    assert!(renderer.submit_deferred_surface(true));
    assert!(!engine.submit_loader_exit_row(&mut renderer, &mut state, 99, true));
    assert!(engine.submit_loader_exit_row(&mut renderer, &mut state, 100, true));
    renderer.retained_submissions.push(2);
    assert!(!engine.submit_loader_exit_row(&mut renderer, &mut state, 100, false));
    state.begin(2);
    assert!(!engine.submit_loader_repaint(&mut renderer, &mut state, 100));
    assert!(engine.submit_loader_exit_row(&mut renderer, &mut state, 100, true));
    assert_eq!(
        renderer.events,
        [("submit", 0), ("submit", 2), ("image", 2)]
    );
}

#[test]
fn loader_exit_during_another_decode_requires_a_local_image_binding() {
    let mut engine = engine();
    engine.tick();
    let mut renderer = RecordingRenderer::default();
    renderer.priorities.insert(2, 4);
    renderer.retained_submissions = vec![2];
    let mut state = surface_work::RenderWorkState::default();
    state.begin(1);
    assert!(!engine.submit_loader_exit_row(&mut renderer, &mut state, 99, false));
    assert!(engine.submit_loader_exit_row(&mut renderer, &mut state, 100, false));
    assert_eq!(renderer.events, [("image", 2)]);
    assert!(state.initial_row_available());
    renderer.retained_submissions.push(2);
    assert!(!engine.submit_loader_exit_row(&mut renderer, &mut state, 100, true));
}

#[test]
fn loader_image_repaint_shares_the_turn_but_can_follow_a_cleared_row() {
    let mut engine = engine();
    engine.tick();
    let mut renderer = RecordingRenderer::default();
    renderer.priorities.insert(2, 4);
    let mut state = surface_work::RenderWorkState::default();
    state.begin(1);
    renderer.retained_submissions = vec![2, 0];
    assert!(!engine.submit_loader_image_repaint(&mut renderer, &mut state, 100));
    assert!(renderer.submit_deferred_surface(true));
    assert!(engine.submit_loader_repaint(&mut renderer, &mut state, 100));
    renderer.retained_submissions.push(2);
    assert!(!engine.submit_loader_image_repaint(&mut renderer, &mut state, 100));
    state.begin(2);
    assert!(!engine.submit_loader_image_repaint(&mut renderer, &mut state, 99));
    assert!(engine.submit_loader_image_repaint(&mut renderer, &mut state, 100));
    assert_eq!(
        renderer.events,
        [("submit", 0), ("submit", 2), ("image", 2)]
    );
}

#[test]
fn loader_can_finish_one_repaint_without_consuming_the_incoming_turn() {
    let mut engine = engine();
    engine.tick();
    engine.runtime_context.layer_count.set(4);
    let mut renderer = RecordingRenderer::default();
    engine.render(&mut renderer);
    renderer.cached = true;
    renderer
        .priorities
        .insert(1, surface_work::INCOMING_FIRST_DRAW_RANK);
    renderer.priorities.insert(2, 4);
    renderer.priorities.insert(3, 5);
    let mut state = surface_work::RenderWorkState::default();
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    for (epoch, loading) in [(1, true), (2, true), (3, false)] {
        state.begin(epoch);
        state.set_incoming_surface_selected(true);
        state.set_loader_repaint_enabled(loading);
        renderer.events.clear();
        renderer.jobs.push(replay_job(1));
        renderer.retained_submissions = vec![2, 3];
        if epoch == 2 {
            // A dirty visible layer has the same precedence as a retained
            // visible submission. Its repaint earns a preparation turn.
            renderer.ordinary_priorities.insert(0, 0);
            engine.runtime_context.set_canvas_dirty(0);
        } else {
            renderer.retained_submissions.push(0);
        }
        engine.service_render_work(&mut renderer, &mut state, &mut budget, 3., || 0.);
        assert_eq!(renderer.events, [("submit", 0)]);
        let optional =
            engine.service_render_work(&mut renderer, &mut state, &mut budget, 3., || 0.);
        if epoch == 2 {
            // The repaint used the preparation turn after a visible draw.
            // Preserve its publication opportunity before extending the fence.
            assert!(optional.pending && !optional.visible_pending);
            assert_eq!(renderer.events, [("submit", 0), ("submit", 2)]);
            state.begin(epoch);
            engine.service_render_work(&mut renderer, &mut state, &mut budget, 3., || 0.);
        }
        let order = if loading { [0, 2, 1, 3] } else { [0, 1, 2, 3] };
        assert_eq!(renderer.events, order.map(|layer| ("submit", layer)));
    }
}

#[test]
fn preferred_optional_initialization_can_use_the_remaining_slice_for_first_draw() {
    let mut engine = engine();
    engine.tick();
    engine.runtime_context.layer_count.set(2);
    let mut renderer = RecordingRenderer::default();
    engine.render(&mut renderer);
    renderer.events.clear();
    renderer.cached = true;
    renderer
        .priorities
        .insert(1, surface_work::INCOMING_FIRST_DRAW_RANK);
    renderer.initializations.push(1);
    let mut state = surface_work::RenderWorkState::default();
    state.begin(1);
    state.prefer_preparation = true;
    state.set_incoming_surface_selected(true);
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    let report = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert_eq!(renderer.events, [("initialize", 1), ("submit", 1)]);
    assert_eq!(report.units, 2);
    assert!(!report.visible_pending);
}

#[test]
fn a_selected_initialization_can_finish_before_a_competing_redraw() {
    for (enabled, asynchronous, allowance, urgent, first) in [
        (true, false, 4.0, false, 1),
        (false, false, 4.0, false, 0),
        (true, true, 4.0, false, 0),
        (true, false, 0.0, false, 0),
        (true, false, 4.0, true, 2),
    ] {
        let mut engine = engine();
        engine.tick();
        engine.runtime_context.layer_count.set(3);
        let mut renderer = RecordingRenderer::default();
        engine.render(&mut renderer);
        renderer.events.clear();
        renderer.cached = true;
        renderer.ordinary_priorities.insert(0, 0);
        renderer
            .priorities
            .insert(1, surface_work::INCOMING_FIRST_DRAW_RANK);
        renderer.priorities.insert(2, if urgent { -1 } else { 2 });
        renderer.async_initialization = asynchronous;
        renderer.initializations.push(1);
        if urgent {
            renderer.jobs.push(replay_job(2));
        } else {
            renderer.initializations.push(2);
        }
        engine.runtime_context.set_canvas_dirty(0);
        let clock = Rc::new(std::cell::Cell::new(0.0));
        renderer.submission_clock = Some(clock.clone());
        let mut state = surface_work::RenderWorkState::default();
        state.begin(1);
        state.prefer_preparation = true;
        state.set_incoming_surface_selected(true);
        state.set_finish_incoming(enabled);
        let mut budget = surface_work::SurfaceWorkBudget::new(allowance);
        let report =
            engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || clock.get());
        if urgent {
            assert_eq!(renderer.events, [("submit", 2)]);
            assert_eq!(renderer.initializations, [1]);
        } else {
            assert_eq!(renderer.events, [("initialize", 1), ("submit", first)]);
            assert_eq!(renderer.initializations, [2]);
            assert_eq!(report.units, 2);
        }
        if first == 1 {
            assert!(report.visible_pending);
            assert!(engine.runtime_context.is_canvas_dirty(&0));
            engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || clock.get());
            assert_eq!(renderer.events.last(), Some(&("submit", 0)));
        }
    }
}

#[test]
fn tail_initialization_can_finish_before_unrelated_warm_repaints() {
    let ready = |_: &mut RecordingRenderer| {};
    let urgent = |r: &mut RecordingRenderer| r.jobs.push(replay_job(0));
    let late = |r: &mut RecordingRenderer| r.submission_clock.as_ref().unwrap().set(2.75);
    let overrun = |r: &mut RecordingRenderer| r.submission_clock.as_ref().unwrap().set(3.5);
    for (enabled, asynchronous, allowance, complete, first) in [
        (true, false, 4., ready as fn(&mut RecordingRenderer), 1),
        (false, false, 4., ready, 2),
        (true, true, 4., ready, 2),
        (true, false, 0., ready, 2),
        (true, false, 4., urgent, 0),
        (true, false, 4., late, 2),
        (true, false, 4., overrun, 2),
    ] {
        let mut engine = engine();
        engine.tick();
        engine.runtime_context.layer_count.set(3);
        let mut renderer = RecordingRenderer::default();
        engine.render(&mut renderer);
        renderer.events.clear();
        renderer.cached = true;
        renderer
            .priorities
            .insert(1, surface_work::INCOMING_FIRST_DRAW_RANK);
        renderer.priorities.insert(2, 34);
        renderer.initializations.push(1);
        renderer.async_initialization = asynchronous;
        renderer.after_initialization = Some(complete);
        renderer.retained_submissions.push(2);
        let clock = Rc::new(std::cell::Cell::new(0.));
        renderer.submission_clock = Some(clock.clone());
        let mut state = surface_work::RenderWorkState::default();
        state.begin(1);
        state.set_incoming_surface_selected(true);
        state.set_finish_incoming(enabled);
        let mut budget = surface_work::SurfaceWorkBudget::new(allowance);
        let report =
            engine.service_render_work(&mut renderer, &mut state, &mut budget, 3., || clock.get());
        assert_eq!(renderer.events[0], ("initialize", 1));
        if renderer.events.len() == 1 {
            // The turn is confined to this slice even when the initializer
            // used up the host deadline but left preparation time.
            assert!(report.pending && clock.get() >= 3.);
            engine.service_render_work(&mut renderer, &mut state, &mut budget, 3., || clock.get());
        }
        assert_eq!(renderer.events[1], ("submit", first));
        if first == 1 {
            assert_eq!(renderer.retained_submissions, [2]);
            engine.service_render_work(&mut renderer, &mut state, &mut budget, 3., || clock.get());
            assert_eq!(renderer.events.last(), Some(&("submit", 2)));
        }
    }
}

#[test]
fn a_selected_initialization_rechecks_visible_work_and_the_host_deadline() {
    let visible = |r: &mut RecordingRenderer| r.jobs.push(replay_job(2));
    let little_time = |r: &mut RecordingRenderer| r.submission_clock.as_ref().unwrap().set(2.75);
    let overrun = |r: &mut RecordingRenderer| r.submission_clock.as_ref().unwrap().set(3.5);
    for (complete, first, deferred) in [
        (visible as fn(&mut RecordingRenderer), 2, false),
        (little_time, 0, false),
        (overrun, 0, true),
    ] {
        let mut engine = engine();
        engine.tick();
        engine.runtime_context.layer_count.set(3);
        let mut renderer = RecordingRenderer::default();
        engine.render(&mut renderer);
        renderer.events.clear();
        renderer.cached = true;
        renderer.ordinary_priorities.insert(0, 0);
        renderer.priorities = HashMap::from([(1, surface_work::INCOMING_FIRST_DRAW_RANK), (2, -1)]);
        renderer.initializations.push(1);
        renderer.after_initialization = Some(complete);
        engine.runtime_context.set_canvas_dirty(0);
        let clock = Rc::new(std::cell::Cell::new(0.0));
        renderer.submission_clock = Some(clock.clone());
        let mut state = surface_work::RenderWorkState::default();
        state.begin(1);
        state.prefer_preparation = true;
        state.set_incoming_surface_selected(true);
        state.set_finish_incoming(true);
        let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
        let report =
            engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || clock.get());
        if deferred {
            // The host slice ended before the preparation allowance. A
            // reversal must not carry the first draw into the next slice.
            assert!(report.pending);
            assert_eq!(renderer.events, [("initialize", 1)]);
            renderer.priorities.insert(1, 4);
            renderer
                .priorities
                .insert(2, surface_work::INCOMING_FIRST_DRAW_RANK);
            renderer.jobs.push(replay_job(2));
            engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || clock.get());
        }
        assert_eq!(renderer.events, [("initialize", 1), ("submit", first)]);
    }
}

#[test]
fn cooperative_preparation_turn_preserves_visible_priority_and_frame_allowance() {
    let (mut engine, mut renderer, mut state) = exhausted_cooperative_probe();
    state.prefer_preparation = true;
    state.begin(1); // Another tick must not replenish the spent allowance.
    renderer.initializations = vec![0];
    renderer.jobs = vec![replay_job(1)];
    let report = engine.service_render_work(
        &mut renderer,
        &mut state,
        &mut surface_work::SurfaceWorkBudget::new(4.0),
        3.0,
        || 0.0,
    );
    assert!(report.pending);
    assert_eq!(renderer.events, [("submit", 1)]);
    assert_eq!(renderer.initializations, [0]);
    engine.service_render_work(
        &mut renderer,
        &mut state,
        &mut surface_work::SurfaceWorkBudget::new(4.0),
        3.0,
        || 0.0,
    );
    assert_eq!(renderer.events, [("submit", 1), ("submit", 0)]);
    assert_eq!(renderer.initializations, [0]);
}

#[test]
fn cooperative_preparation_turn_does_not_split_cheap_visible_layers() {
    let (mut engine, mut renderer, _) = dirty_render_probe();
    renderer.ordinary_priorities.insert(0, 0);
    let mut state = surface_work::RenderWorkState::default();
    state.begin(1);
    let report = engine.service_render_work(
        &mut renderer,
        &mut state,
        &mut surface_work::SurfaceWorkBudget::new(4.0),
        3.0,
        || 0.0,
    );
    assert_eq!(report.ordinary_layers, 2);
    assert!(report.pending); // One boundary after both urgent layers, as before.
}

#[test]
fn cooperative_preparation_turn_does_not_preempt_visible_replay_dependencies() {
    let mut engine = engine();
    engine.tick();
    engine.runtime_context.layer_count.set(2);
    let mut renderer = RecordingRenderer::default();
    engine.render(&mut renderer);
    renderer.events.clear();
    renderer.cached = true;
    renderer.priorities = HashMap::from([(0, 5), (1, 0)]);
    renderer.ordinary_priorities = renderer.priorities.clone();
    renderer.jobs = vec![replay_job(0), replay_job(1)];
    engine.runtime_context.set_canvas_dirty(1);
    let mut state = surface_work::RenderWorkState::default();
    state.prefer_preparation = true;
    state.begin(1);
    engine.service_render_work(
        &mut renderer,
        &mut state,
        &mut surface_work::SurfaceWorkBudget::new(4.0),
        3.0,
        || 0.0,
    );
    // The visible tile needs current content first; its prerequisite draw is
    // urgent too. An eligible warm tile must not consume the preparation turn.
    assert_eq!(renderer.events, [("submit", 1), ("submit", 1)]);
}

#[test]
fn cooperative_preparation_turn_reselects_after_reversal_and_skips_async_waits() {
    let (mut engine, mut renderer, mut state) = exhausted_cooperative_probe();
    state.prefer_preparation = true;
    state.begin(2);
    renderer.priorities = HashMap::from([(1, 10), (2, 2)]);
    renderer.initializations = vec![1, 2];
    renderer.async_initialization = true;
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    // Separate the setup from the unit so a zero slice exposes the next choice.
    engine.service_render_work(&mut renderer, &mut state, &mut budget, 0.0, || 0.0);
    engine.service_render_work(&mut renderer, &mut state, &mut budget, 0.0, || 0.0);
    assert_eq!(renderer.events, [("initialize", 2)]);
    engine.service_render_work(&mut renderer, &mut state, &mut budget, 0.0, || 0.0);
    assert_eq!(renderer.events, [("initialize", 2), ("submit", 0)]);
    assert_eq!(renderer.in_flight, [2]);
    // A late completion has no captured priority; current demand wins.
    renderer.priorities.insert(2, 20);
    renderer.jobs.push(replay_job(2));
    engine.service_render_work(&mut renderer, &mut state, &mut budget, 0.0, || 0.0);
    assert_eq!(renderer.events.last(), Some(&("initialize", 1)));
}

#[test]
fn cooperative_layer_attribution_is_opt_in_and_counts_unconsumed_nodes() {
    for diagnostics in [false, true] {
        let (mut engine, mut renderer, _) = dirty_render_probe();
        engine
            .runtime_context
            .set_occlusion_diagnostics(diagnostics);
        let mut state = surface_work::RenderWorkState::default();
        state.begin(1);
        let report = engine.service_render_work(
            &mut renderer,
            &mut state,
            &mut surface_work::SurfaceWorkBudget::new(4.0),
            3.0,
            || 0.0,
        );
        if diagnostics {
            assert_eq!(
                report.layer_reconciliation,
                vec![(0, true, 1), (1, true, 1)]
            );
            assert_eq!(report.layer_draws, vec![(1, Some(0), 1, 0)]);
        } else {
            assert!(report.layer_reconciliation.is_empty());
            assert!(report.layer_draws.is_empty());
        }
    }
}

#[test]
fn order_only_updates_flush_without_recording_and_fallback_redraws() {
    for accepted in [true, false] {
        let (mut engine, mut renderer, nodes) = dirty_render_probe();
        engine.render(&mut renderer);
        renderer.events.clear();
        renderer.order_updates.clear();
        renderer.accepts_order_updates = accepted;
        let node = &nodes[0];
        let layer = node.occlusion.get().render_layer_id;
        engine
            .runtime_context
            .queue_canvas_node_order(layer, node.id.to_u32(), 100);
        assert!(!engine.runtime_context.can_prepare_settled_layer(layer));
        engine.render(&mut renderer);
        assert_eq!(
            renderer.order_updates,
            vec![(layer, vec![(node.id.to_u32(), 100)])]
        );
        assert!(renderer.events.contains(&("submit", layer)));
        assert_eq!(renderer.events.contains(&("draw", layer)), !accepted);
        assert!(!engine.runtime_context.has_canvas_render_work());
    }
}

#[test]
fn a_spent_draw_can_finish_only_a_proven_empty_last_layer() {
    for (empty, dirty, lighting, expected) in [
        (true, false, false, true),
        (false, false, false, false),
        (true, true, false, false),
        (true, false, true, false),
    ] {
        let (mut engine, mut renderer, nodes) = dirty_render_probe();
        renderer.cold_preparation = true;
        renderer.ordinary_priorities = HashMap::from([(1, -2), (0, -1)]);
        if empty {
            renderer.unmodified_layers.insert(0);
        }
        if !dirty {
            // The node was assigned to a different layer after mounting.
            engine.runtime_context.clear_canvas_node_dirty(&nodes[1].id);
        }
        let clock = Rc::new(std::cell::Cell::new(0.0));
        renderer.submission_clock = Some(clock.clone());
        let mut state = surface_work::RenderWorkState::default();
        let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
        state.begin(1);
        if lighting {
            state.pending_lighting_flushes.insert(0);
        }
        let report =
            engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || clock.get());
        assert_eq!(clock.get(), 5.0);
        assert!(report.pending);
        assert_eq!(report.visible_pending, !expected);
        assert_eq!(engine.runtime_context.is_canvas_dirty(&0), !expected);
        assert_eq!(report.ordinary_drawn_layers, 1);
        assert_eq!(renderer.events.contains(&("empty", 0)), expected);
        assert!(!renderer.events.contains(&("draw", 0)));
        assert!(!renderer.events.contains(&("submit", 0)));
        assert_eq!(renderer.events[0..2], [("draw", 1), ("submit", 1)]);
    }
}

#[test]
fn empty_flush_preserves_removal_retries_across_a_reversal() {
    for (owner, rank, blocked, finish) in [
        (0, Some(5), false, true),
        (0, Some(0), false, false),
        (0, None, false, false),
        (2, Some(5), false, false),
        (0, Some(i32::MAX), true, false),
    ] {
        let (mut engine, mut renderer, _) = dirty_render_probe();
        engine.runtime_context.layer_count.set(3);
        engine.update_layer_count(&mut renderer);
        renderer.cold_preparation = true;
        renderer.ordinary_priorities = HashMap::from([(1, -2), (2, -1)]);
        if let Some(rank) = rank {
            renderer.ordinary_priorities.insert(0, rank);
        }
        if blocked {
            renderer.in_flight.push(0);
        }
        renderer.unmodified_layers.insert(2);
        renderer.pending = true;
        renderer.removals.clear();
        engine
            .runtime_context
            .enqueue_canvas_node_removal(owner, 42);
        let clock = Rc::new(std::cell::Cell::new(0.0));
        renderer.submission_clock = Some(clock.clone());
        let mut state = surface_work::RenderWorkState::default();
        let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
        state.begin(1);
        let first =
            engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || clock.get());
        assert_eq!(first.visible_pending, !finish);
        assert!(first.pending && state.retry_reconciliation);
        assert_eq!(renderer.removals, [(owner, 42)]);
        assert!(engine
            .runtime_context
            .has_canvas_node_removals_on_layer(owner));
        assert!(engine.runtime_context.is_canvas_dirty(&owner));
        if !finish {
            continue;
        }
        assert_eq!(renderer.events, [("draw", 1), ("submit", 1), ("empty", 2)]);
        renderer.ordinary_priorities.insert(0, -2);
        state.continue_epoch(2);
        let reversed =
            engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || clock.get());
        assert!(reversed.visible_pending);
        assert_eq!(renderer.removals, [(0, 42); 2]);
        assert!(engine.runtime_context.is_canvas_dirty(&0));
        renderer.pending = false;
        state.continue_epoch(3);
        engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || clock.get());
        assert_eq!(renderer.removals, [(0, 42); 3]);
        assert!(!engine.runtime_context.has_canvas_node_removals());
        assert!(!engine.runtime_context.is_canvas_dirty(&0));
    }
}

#[test]
fn empty_flush_checks_warm_siblings_only_once_after_drawing() {
    let (mut engine, mut renderer, _) = dirty_render_probe();
    engine.runtime_context.layer_count.set(3);
    engine.update_layer_count(&mut renderer);
    renderer.cold_preparation = true;
    renderer.ordinary_priorities = HashMap::from([(0, 5), (1, -2), (2, 4)]);
    renderer.ordinary_rank_reads.borrow_mut().clear();
    let clock = Rc::new(std::cell::Cell::new(0.0));
    renderer.submission_clock = Some(clock.clone());
    let mut state = surface_work::RenderWorkState::default();
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    state.begin(1);
    let report =
        engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || clock.get());
    assert!(!report.visible_pending);
    assert_eq!(renderer.events, [("draw", 1), ("submit", 1)]);
    assert_eq!(engine.runtime_context.dirty_canvas_layers(), [0, 2]);
    // One priority read for selection, one live read after drawing.
    let reads = renderer.ordinary_rank_reads.borrow();
    for warm in [0, 2] {
        assert_eq!(reads.iter().filter(|&&id| id == warm).count(), 2);
    }
}

#[test]
fn empty_flush_never_evaluates_a_move_of_an_unwatched_drawing() {
    let (engine, _, nodes) = dirty_render_probe_with_layers(&[1; 256]);
    let ctx = &engine.runtime_context;
    let _graph = ctx.property_graph.enter();
    ctx.set_canvas_dirty(0);
    assert!(engine.build_layer_render_plan(0).unwrap().is_none());
    let live = ctx.dirty_canvas_layer_candidates(0);
    assert_eq!(live.len(), 128);

    // Reading the final candidate would move the first after we inspected it.
    // Neither has a watch yet, so checking the queue again would miss the move.
    let node = |id| nodes.iter().find(|n| n.id == id).unwrap();
    let moving = node(live[0]);
    let trigger = node(*live.last().unwrap());
    let destination = moving.occlusion.clone();
    let order = trigger.occlusion.get();
    trigger.occlusion.replace_with(Property::computed(
        move || {
            destination.update(|value| value.render_layer_id = 0);
            order
        },
        &[],
    ));

    assert!(!ctx.canvas_layer_has_no_drawings_pending(0));
    assert_eq!(moving.occlusion.get().render_layer_id, 1);
    assert!(ctx.is_canvas_dirty(&0));
    assert!(ctx.is_canvas_node_dirty(&moving.id));
    assert_eq!(trigger.occlusion.get(), order);
    assert_eq!(moving.occlusion.get().render_layer_id, 0);
    assert!(!ctx.canvas_layer_has_no_drawings_pending(0));
    let plan = engine.build_layer_render_plan(0).unwrap().unwrap();
    assert_eq!(plan.dirty_nodes, HashSet::from([moving.id]));
}

#[test]
fn empty_flush_declines_a_deferred_move_during_placement_reads() {
    let (engine, _, nodes) = dirty_render_probe();
    let ctx = &engine.runtime_context;
    let _graph = ctx.property_graph.enter();
    let (moving, candidate) = (&nodes[0], &nodes[1]);
    engine.build_layer_render_plan(0).unwrap();
    assert_eq!(ctx.dirty_canvas_layer_candidates(0), [candidate.id]);

    let deferred = moving.occlusion.clone();
    let old_order = deferred.get();
    candidate.occlusion.replace_with(Property::computed(
        move || {
            deferred.update(|order| order.render_layer_id = 0);
            old_order
        },
        &[],
    ));
    assert_eq!(moving.occlusion.get().render_layer_id, 1);
    assert!(!ctx.canvas_layer_has_no_drawings_pending(0));
    assert_eq!(moving.occlusion.get().render_layer_id, 1);
    assert_eq!(candidate.occlusion.get(), old_order);
    assert_eq!(moving.occlusion.get().render_layer_id, 0);
    assert!(!ctx.canvas_layer_has_no_drawings_pending(0));
    let plan = engine.build_layer_render_plan(0).unwrap().unwrap();
    assert_eq!(plan.dirty_nodes, HashSet::from([moving.id]));
}

#[test]
fn empty_flush_leaves_a_dirty_warm_replay_for_reversal() {
    let (mut engine, mut renderer, nodes) = dirty_render_probe();
    engine.runtime_context.layer_count.set(3);
    engine.update_layer_count(&mut renderer);
    renderer.cold_preparation = true;
    renderer.ordinary_priorities = HashMap::from([(1, -2), (0, 5), (2, -1)]);
    renderer.priorities = renderer.ordinary_priorities.clone();
    renderer.unmodified_layers.insert(2);
    renderer.jobs.push(replay_job(0));
    let clock = Rc::new(std::cell::Cell::new(0.0));
    renderer.submission_clock = Some(clock.clone());
    let mut state = surface_work::RenderWorkState::default();
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    state.begin(1);
    state.prefer_preparation = true;

    // The warm replay is blocked by real drawing. Layer 1 spends the slice.
    let first =
        engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || clock.get());
    assert_eq!(first.preparation.dirty_layers, 1);
    assert_eq!(first.preparation.deferred, 1);
    assert_eq!(first.preparation.submitted, 0);
    assert!(first.pending);
    assert!(!first.visible_pending);
    assert_eq!(renderer.events, [("draw", 1), ("submit", 1), ("empty", 2)]);
    assert_eq!(clock.get(), 5.0);
    assert_eq!(first.ordinary_flush_only_layers, 1);
    assert_eq!(engine.runtime_context.dirty_canvas_layers(), [0]);
    assert!(engine.runtime_context.is_canvas_node_dirty(&nodes[1].id));
    assert!(!state.attempted_layers.contains(&0));
    assert_eq!(renderer.jobs.len(), 1);
    assert_eq!(renderer.jobs[0].layer, 0);

    // The same job needs a fresh prerequisite draw when the host reverses.
    renderer.ordinary_priorities.insert(0, -2);
    renderer.priorities.insert(0, -2);
    state.continue_epoch(2);
    let next =
        engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || clock.get());
    assert_eq!(renderer.events[3], ("draw", 0));
    assert_eq!(next.preparation.submitted, 1);
    assert!(renderer.jobs.is_empty());
    assert!(!engine.runtime_context.is_canvas_node_dirty(&nodes[1].id));
    assert!(!engine.runtime_context.has_dirty_canvas_layers());
}

#[test]
fn empty_flush_checks_every_dirty_sibling_even_after_an_attempt() {
    for (sibling_rank, attempted, retained, flush) in [
        (Some(i32::MAX), None, false, true),
        (Some(0), None, false, false),
        (Some(-1), Some(2), false, false),
        (None, None, false, false),
        (Some(3), Some(0), false, false),
        (Some(3), None, true, true),
    ] {
        let (mut engine, mut renderer, nodes) = dirty_render_probe();
        engine.runtime_context.layer_count.set(3);
        engine.update_layer_count(&mut renderer);
        // Move the second drawing off its provisional layer. This time the
        // candidate precedes the sibling in dirty-layer order.
        {
            let _graph = engine.runtime_context.property_graph.enter();
            let mut order = nodes[1].occlusion.get();
            order.render_layer_id = 2;
            nodes[1].occlusion.set(order);
        }
        renderer.cold_preparation = true;
        renderer.unmodified_layers.insert(0);
        renderer.ordinary_priorities = HashMap::from([(1, -2), (0, -1)]);
        if let Some(rank) = sibling_rank {
            renderer.ordinary_priorities.insert(2, rank);
        }
        if retained {
            renderer.retained_submissions.push(1);
        }
        let clock = Rc::new(std::cell::Cell::new(0.0));
        renderer.submission_clock = Some(clock.clone());
        let mut state = surface_work::RenderWorkState::default();
        let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
        state.begin(1);
        state.attempted_layers.extend(attempted);
        let report =
            engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || clock.get());
        assert_eq!(report.ordinary_drawn_layers, 1);
        assert_eq!(report.ordinary_flush_only_layers, usize::from(flush));
        assert_eq!(renderer.events.contains(&("empty", 0)), flush);
        assert_eq!(engine.runtime_context.is_canvas_dirty(&0), !flush);
        assert!(engine.runtime_context.is_canvas_dirty(&2));
        assert!(engine.runtime_context.is_canvas_node_dirty(&nodes[1].id));
        assert_eq!(report.visible_pending, !flush || retained);
        assert_eq!(renderer.retained_submissions.len(), usize::from(retained));
        assert_eq!(clock.get(), 5.0);
    }
}

#[test]
fn empty_flush_preserves_independent_lighting_and_submissions() {
    for (rank, retained) in [
        (Some(4), false),
        (Some(0), false),
        (None, false),
        (Some(4), true),
    ] {
        let (mut engine, mut renderer, nodes) = dirty_render_probe();
        engine.runtime_context.layer_count.set(3);
        engine.runtime_context.resize_canvas_layers_to(3);
        engine.runtime_context.dirty_canvases.borrow_mut()[2] = false;
        engine.runtime_context.clear_canvas_node_dirty(&nodes[1].id);
        renderer.cold_preparation = true;
        renderer.ordinary_priorities = HashMap::from([(1, -2), (0, -1)]);
        renderer.unmodified_layers.insert(0);
        if let Some(rank) = rank {
            renderer.ordinary_priorities.insert(2, rank);
        }
        if retained {
            renderer.priorities.insert(0, -1);
            renderer.retained_submissions.push(0);
        }
        let clock = Rc::new(std::cell::Cell::new(0.0));
        renderer.submission_clock = Some(clock.clone());
        let mut state = surface_work::RenderWorkState::default();
        let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
        state.begin(1);
        state.pending_lighting_flushes.insert(2);
        let report =
            engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || clock.get());
        assert_eq!(clock.get(), 5.0);
        assert!(state.pending_lighting_flushes.contains(&2));
        assert_eq!(renderer.events, [("draw", 1), ("submit", 1), ("empty", 0)]);
        assert_eq!(report.ordinary_flush_only_layers, 1);
        assert!(report.pending);
        assert_eq!(
            report.visible_pending,
            retained || rank.is_none_or(|r| r <= 0)
        );
        assert_eq!(renderer.retained_submissions.len(), usize::from(retained));
    }
}

#[test]
fn empty_layer_proof_rejects_reassignment_and_removals() {
    let (engine, _, nodes) = dirty_render_probe();
    let ctx = &engine.runtime_context;
    let _graph = ctx.property_graph.enter();
    ctx.dirty_canvases.borrow_mut()[1] = false;
    ctx.clear_canvas_node_dirty(&nodes[1].id);
    ctx.watch_deferred_canvas_layer(&nodes[0], 1);
    assert!(ctx.canvas_layer_has_no_drawings_pending(0));
    let mut occlusion = nodes[0].occlusion.get();
    occlusion.render_layer_id = 0;
    nodes[0].occlusion.set(occlusion);
    assert!(!ctx.canvas_layer_has_no_drawings_pending(0));
    assert_eq!(ctx.dirty_canvas_layer_candidates(0), vec![nodes[0].id]);
    assert!(!ctx.canvas_layer_has_no_drawings_pending(0));
    ctx.clear_canvas_node_dirty(&nodes[0].id);
    ctx.enqueue_canvas_node_removal(0, nodes[0].id.to_u32());
    assert!(!ctx.canvas_layer_has_no_drawings_pending(0));
    assert!(ctx.is_canvas_dirty(&0));
}

#[test]
fn cooperative_order_only_work_submits_without_a_scene_traversal() {
    let (mut engine, mut renderer, nodes) = dirty_render_probe();
    engine.render(&mut renderer);
    renderer.events.clear();
    renderer.order_updates.clear();
    renderer.accepts_order_updates = true;
    engine.filtered_render_plan_inputs.borrow_mut().clear();
    engine
        .runtime_context
        .queue_canvas_node_order(1, nodes[0].id.to_u32(), 100);
    let mut state = surface_work::RenderWorkState::default();
    state.begin(1);
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    let report = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert_eq!(report.ordinary_layers, 1);
    assert_eq!(renderer.events, [("submit", 1)]);
    assert!(engine.filtered_render_plan_inputs.borrow().is_empty());
    assert!(
        report.pending,
        "urgent submission yields before optional work"
    );
    let drained = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert!(!drained.pending);
    assert_eq!(renderer.events, [("submit", 1)]);
    assert!(!engine.runtime_context.has_canvas_render_work());
}

#[test]
fn cooperative_layer_builds_and_consumes_only_one_current_plan() {
    let (mut engine, mut renderer, nodes) = dirty_render_probe();
    engine.filtered_render_plan_inputs.borrow_mut().clear();
    let mut state = surface_work::RenderWorkState::default();
    state.begin(1);
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    let first = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert_eq!(first.ordinary_layers, 1);
    assert_eq!(first.atomic_fallbacks, 0);
    assert_eq!(
        *engine.filtered_render_plan_inputs.borrow(),
        [vec![nodes[0].id]]
    );
    assert_eq!(renderer.events, [("draw", 1), ("submit", 1)]);
    assert!(engine.runtime_context.is_canvas_node_dirty(&nodes[1].id));

    // The next host task must resolve today's ancestry, not a saved traversal.
    let parent = nodes[1].render_parent.replace(Weak::new());
    let next = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert_eq!(next.atomic_fallbacks, 1);
    assert_eq!(next.ordinary_layers, 0);
    assert!(!engine.runtime_context.is_canvas_node_dirty(&nodes[1].id));
    nodes[1].render_parent.replace(parent);
    assert!(renderer.clip_depths.values().all(|depth| *depth == 0));
}

#[test]
fn cooperative_unrelated_invalid_path_does_not_delay_visible_layer() {
    let (mut engine, mut renderer, nodes) = dirty_render_probe();
    // An invalid warm path cannot force visible, separable content into a
    // full-tree render. Its own later turn still uses the conservative fallback.
    let parent = nodes[1].render_parent.replace(Weak::new());
    engine.filtered_render_plan_inputs.borrow_mut().clear();
    let mut state = surface_work::RenderWorkState::default();
    state.begin(1);
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    let first = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert_eq!(first.atomic_fallbacks, 0);
    assert_eq!(first.ordinary_layers, 1);
    assert_eq!(
        *engine.filtered_render_plan_inputs.borrow(),
        [vec![nodes[0].id]]
    );
    assert_eq!(renderer.events, [("draw", 1), ("submit", 1)]);
    assert!(engine.runtime_context.is_canvas_node_dirty(&nodes[1].id));
    let next = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert_eq!(next.atomic_fallbacks, 1);
    assert_eq!(
        renderer.events,
        [("draw", 1), ("submit", 1), ("draw", 0), ("submit", 0)]
    );
    nodes[1].render_parent.replace(parent);
}

#[test]
fn cooperative_layer_plan_keeps_ancestor_scopes_and_rejects_unclippable_paths() {
    let (engine, _, nodes) = dirty_render_probe();
    let root = engine.root_expanded_node.as_ref().unwrap();
    let clip = root.children.get()[0].clone();
    let plan = engine.build_layer_render_plan(1).unwrap().unwrap();
    assert_eq!(plan.dirty_nodes, HashSet::from([nodes[0].id]));
    assert_eq!(
        plan.render_path_nodes,
        HashSet::from([root.id, clip.id, nodes[0].id])
    );
    let both = [nodes[0].id, nodes[1].id];
    let shared = engine.build_filtered_render_plan(root, &both).unwrap();
    assert_eq!(
        shared.render_path_nodes,
        HashSet::from([root.id, clip.id, nodes[0].id, nodes[1].id])
    );
    let old = clip.render_parent.replace(Rc::downgrade(&clip));
    assert!(matches!(
        engine.build_filtered_render_plan(root, &both),
        Err("render_parent_cycle")
    ));
    clip.render_parent.replace(old);
    clip.get_common_properties()
        .borrow()
        .unclippable
        .set(Some(true));
    assert!(matches!(
        engine.build_layer_render_plan(1),
        Err("unclippable_path")
    ));
    clip.get_common_properties()
        .borrow()
        .unclippable
        .set(Some(false));
    assert!(engine.build_layer_render_plan(1).is_ok());
}

#[test]
fn cooperative_removal_only_layer_submits_without_building_a_plan() {
    let mut engine = engine();
    engine.tick();
    engine.runtime_context.layer_count.set(2);
    let mut renderer = RecordingRenderer::default();
    renderer.ordinary_priorities.insert(1, 0);
    engine.render(&mut renderer);
    engine.filtered_render_plan_inputs.borrow_mut().clear();
    renderer.events.clear();
    engine.runtime_context.enqueue_canvas_node_removal(1, 999);
    let mut state = surface_work::RenderWorkState::default();
    state.begin(1);
    let report = engine.service_render_work(
        &mut renderer,
        &mut state,
        &mut surface_work::SurfaceWorkBudget::new(4.0),
        3.0,
        || 0.0,
    );
    assert_eq!(report.ordinary_layers, 1);
    assert!(engine.filtered_render_plan_inputs.borrow().is_empty());
    assert_eq!(renderer.events, [("submit", 1)]);
    assert!(!engine.runtime_context.has_canvas_node_removals());
}

#[test]
fn cooperative_failed_flush_and_removal_remain_pending_without_spinning() {
    let (mut engine, mut renderer, _) = dirty_render_probe();
    renderer.cold_preparation = true;
    renderer.failed_flushes.insert(1);
    renderer.pending = true;
    engine.runtime_context.enqueue_canvas_node_removal(1, 999);
    let mut state = surface_work::RenderWorkState::default();
    state.begin(1);
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    for _ in 0..3 {
        engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    }
    assert_eq!(renderer.presented.iter().filter(|&&l| l == 1).count(), 2); // probe + one attempt
    assert!(engine.runtime_context.is_canvas_dirty(&1));
    assert!(engine.runtime_context.has_canvas_node_removals());
    assert!(!engine.runtime_context.is_canvas_dirty(&0));
    renderer.failed_flushes.clear();
    renderer.pending = false;
    state.begin(2);
    for _ in 0..3 {
        engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    }
    assert!(!engine.runtime_context.has_canvas_node_removals());
    assert!(!engine.runtime_context.has_dirty_canvas_layers());
}

#[test]
fn cooperative_mutation_between_slices_requires_settlement_and_preserves_dirty_work() {
    let (mut engine, mut renderer, nodes) = dirty_render_probe();
    let mut state = surface_work::RenderWorkState::default();
    state.begin(1);
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    engine.runtime_context.mark_occlusion_dirty();
    let before = renderer.events.clone();
    let result = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert!(result.blocked);
    assert_eq!(result.blocker, Some("occlusion"));
    assert!(!result.pending);
    assert_eq!(renderer.events, before);
    assert!(engine.runtime_context.is_canvas_dirty(&0));
    assert!(engine.runtime_context.is_canvas_node_dirty(&nodes[1].id));
}

#[test]
fn cooperative_preparation_overrun_does_not_restart_at_the_next_host_task() {
    let mut engine = engine();
    let mut renderer = RecordingRenderer::default();
    engine.tick();
    engine.runtime_context.layer_count.set(3);
    engine.render(&mut renderer);
    renderer.presented.clear();
    renderer.cached = true;
    renderer.jobs = vec![replay_job(1), replay_job(2)];
    renderer.priorities = HashMap::from([(1, 2), (2, 3)]);
    let mut state = surface_work::RenderWorkState::default();
    state.begin(1);
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    let clock = std::cell::Cell::new(0.0);
    let now = || {
        let t = clock.get();
        clock.set(t + 3.0);
        t
    };
    // First call can spend its slice on setup; the next finishes one atomic tile.
    for _ in 0..4 {
        engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, &now);
    }
    assert_eq!(renderer.presented, [1]);
    assert!(renderer.jobs.iter().any(|j| j.layer == 2));
    state.begin(1); // A completion/property-driven extra tick is not a new frame.
    for _ in 0..4 {
        engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, &now);
    }
    assert_eq!(renderer.presented, [1]);
    state.begin(2);
    for _ in 0..4 {
        engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, &now);
    }
    assert_eq!(renderer.presented, [1, 2]);
}

#[test]
fn resumable_tile_submissions_recheck_required_siblings_at_each_deadline() {
    for rank in [0, surface_work::INCOMING_FIRST_DRAW_RANK] {
        let (mut engine, mut renderer, _) = dirty_render_probe_with_layers(&[1]);
        renderer.cold_preparation = true;
        renderer.cold_records = Some(HashSet::new());
        renderer.jobs = vec![replay_job(1)];
        renderer.priorities.insert(1, rank);
        // Distinct keys model three physical copies on the repaired layer.
        renderer.repair_siblings = vec![2, 3, 4];
        let clock = Rc::new(std::cell::Cell::new(0.0));
        renderer.submission_clock = Some(clock.clone());
        let mut state = surface_work::RenderWorkState::default();
        state.set_yield_after_visible_replay(true);
        state.set_incoming_surface_selected(true);
        state.prefer_preparation = true;
        state.begin(1);
        let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
        let mut run = |renderer: &mut RecordingRenderer, epoch| {
            state.continue_epoch(epoch);
            let report =
                engine.service_render_work(renderer, &mut state, &mut budget, 2., || clock.get());
            assert_eq!(report.units, 1);
            assert_eq!(report.max_unit_ms, 5.);
            assert!(report.pending);
            report.visible_pending
        };
        assert!(run(&mut renderer, 1));
        assert_eq!(renderer.retained_submissions, [2, 3, 4]);
        assert_eq!(renderer.prepared_tiles, [1]);
        let draws = renderer.events.len();
        assert!(run(&mut renderer, 2));
        // One sibling leaves before its turn. The remaining visible copy must
        // finish before publication, and no traversal needs to run again.
        renderer.priorities.insert(3, 7);
        assert!(!run(&mut renderer, 3));
        assert_eq!(&renderer.events[draws..], &[("submit", 2), ("submit", 4)]);
        assert_eq!(renderer.retained_submissions, [3]);
    }
}

#[test]
fn cooperative_visible_first_paint_finishes_despite_repeated_dirty_ticks() {
    let (mut engine, mut renderer, nodes) = dirty_render_probe();
    renderer.cold_preparation = true;
    renderer.cold_records = Some(HashSet::new());
    // An already-presented animation can outrank this tile in ordinary-layer
    // ordering. First paint must select its own prerequisite, not that layer.
    renderer.ordinary_priorities.insert(0, -10);
    let clock = Rc::new(std::cell::Cell::new(0.0));
    renderer.submission_clock = Some(clock.clone());
    let mut state = surface_work::RenderWorkState::default();
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    for epoch in 1..=3 {
        // Model a tick after fresh scroll/animation input: both layers change
        // before any queued continuation can finish the previous scene.
        for (node, layer) in nodes.iter().zip([1, 0]) {
            engine.runtime_context.mark_canvas_node_dirty(node.id);
            engine.runtime_context.set_canvas_dirty(layer);
        }
        engine.runtime_context.prepare_scene_geometry();
        renderer.jobs = vec![replay_job(1)];
        renderer.events.clear();
        renderer.prepared_tiles.clear();
        state.begin(epoch);
        let report =
            engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || clock.get());
        assert_eq!(renderer.prepared_tiles, [1], "epoch {epoch}");
        assert_eq!(report.preparation.submitted, 1);
        assert_eq!(report.units, 1, "repair plus first paint is one unit");
        assert!(report.max_unit_ms >= 10.0, "include prerequisite cost");
        assert!(report.pending, "yield after the completed unit overruns");
        assert!(renderer.events.iter().all(|(_, layer)| *layer == 1));
        assert!(engine.runtime_context.is_canvas_node_dirty(&nodes[1].id));
        assert!(engine.runtime_context.is_canvas_dirty(&0));
        assert!(renderer.clip_depths.values().all(|depth| *depth == 0));
    }
}

#[test]
fn empty_visible_tile_submits_while_another_layer_is_dirty() {
    let (engine, mut renderer, nodes) = dirty_render_probe();
    engine.runtime_context.prepare_scene_geometry();
    engine.runtime_context.layer_count.set(3);
    engine.runtime_context.resize_canvas_layers_to(3);
    renderer.resize_layers_to(3, Rc::clone(&engine.runtime_context.dirty_canvases));
    engine.runtime_context.dirty_canvases.borrow_mut()[2] = false;
    renderer.priorities.insert(2, -1);
    renderer.cold_preparation = true;
    renderer.cold_records = Some(HashSet::new());
    let outside = Rect::new(16000.0, 0.0, 17100.0, 600.0);
    assert!(engine
        .runtime_context
        .settled_canvas_nodes_intersecting(2, &[outside])
        .is_empty());
    renderer
        .jobs
        .push(pax_runtime_api::ReplayCanvasLayerUpdate {
            layer: 2,
            regions: Some(vec![outside]),
        });

    let report = engine.present_surfaces(
        &mut renderer,
        &mut surface_work::SurfaceWorkBudget::new(3.0),
        || 0.0,
        1,
        &Default::default(),
        true,
    );
    assert_eq!(
        report.submitted, 1,
        "an empty tile needs a transparent submission"
    );
    assert_eq!(renderer.prepared_tiles, [2]);
    assert_eq!(renderer.recording_sessions, 0);
    assert_eq!(report.deferred, 0);
    assert!(engine.runtime_context.is_canvas_node_dirty(&nodes[1].id));
    assert!(engine.runtime_context.is_canvas_dirty(&0));
}

#[test]
fn unsubmitted_visible_replay_releases_its_wait_when_demoted() {
    let (mut engine, mut renderer, _) = dirty_render_probe();
    engine.render(&mut renderer);
    renderer.cold_preparation = true;
    renderer.blocked_layers.insert(1);
    renderer.jobs.push(replay_job(1));
    let mut state = surface_work::RenderWorkState::default();
    state.begin(1);
    let mut budget = surface_work::SurfaceWorkBudget::new(3.0);
    let report = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert!(report.visible_pending);
    assert_eq!(
        report.preparation.visible_wait,
        Some((1, surface_work::SurfaceWait::ReplayTarget))
    );
    renderer.priorities.insert(1, 2);
    renderer.ordinary_priorities.insert(1, 2);
    let report = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert!(!report.visible_pending);
    assert_eq!(report.preparation.visible_wait, None);
    assert!(renderer.jobs.iter().any(|job| job.layer == 1));
}

#[test]
fn cooperative_first_paint_waits_for_failed_prerequisites() {
    for failed_removal in [false, true] {
        let (mut engine, mut renderer, _) = dirty_render_probe();
        renderer.cold_preparation = true;
        renderer.cold_records = Some(HashSet::new());
        renderer.jobs = vec![replay_job(1)];
        if failed_removal {
            renderer.pending = true;
            engine.runtime_context.enqueue_canvas_node_removal(1, 999);
        } else {
            renderer.failed_flushes.insert(1);
        }
        let mut state = surface_work::RenderWorkState::default();
        state.begin(1);
        let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
        let blocked =
            engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
        assert_eq!(blocked.preparation.submitted, 0);
        assert!(renderer.prepared_tiles.is_empty());
        assert!(engine.runtime_context.is_canvas_dirty(&1));
        assert!(renderer.jobs.iter().any(|job| job.layer == 1));

        renderer.pending = false;
        renderer.failed_flushes.clear();
        state.begin(2);
        let recovered =
            engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
        assert_eq!(recovered.preparation.submitted, 1);
        assert_eq!(renderer.prepared_tiles, [1]);
        assert!(!engine.runtime_context.has_canvas_node_removals());
    }
}

#[test]
fn first_paint_repair_does_not_bypass_order_or_inseparable_paths() {
    let (engine, mut renderer, nodes) = dirty_render_probe();
    engine
        .runtime_context
        .queue_canvas_node_order(1, nodes[0].id.to_u32(), 9);
    assert!(!engine.repair_visible_surface_layer(&mut renderer, 1));
    assert!(renderer.events.is_empty());
    assert!(!engine.runtime_context.take_canvas_node_orders().is_empty());

    let parent = nodes[0].render_parent.replace(Weak::new());
    assert!(!engine.repair_visible_surface_layer(&mut renderer, 1));
    assert!(renderer.events.is_empty());
    assert!(engine.runtime_context.is_canvas_node_dirty(&nodes[0].id));
    assert!(engine.runtime_context.is_canvas_dirty(&1));
    nodes[0].render_parent.replace(parent);
}

#[test]
fn optional_first_draw_can_use_the_clean_layer_before_the_next_animation_tick() {
    let (mut engine, mut renderer, nodes) = dirty_render_probe_with_layers(&[1]);
    renderer.cold_preparation = true;
    renderer.cold_records = Some(HashSet::new());
    // A visible animation and a configured reversal tile share one layer.
    renderer.priorities.insert(1, 7);
    renderer.jobs.push(replay_job(1));
    let mut state = surface_work::RenderWorkState::default();
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    state.begin(1);
    let first = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert!(first.pending && !first.visible_pending);
    assert_eq!(first.ordinary_drawn_layers, 1);
    assert!(renderer.prepared_tiles.is_empty());

    // A fresh tick beats the continuation. The preferred preparation turn
    // finds the layer dirty again and must leave the optional replay queued.
    engine.runtime_context.mark_canvas_node_dirty(nodes[0].id);
    engine.runtime_context.set_canvas_dirty(1);
    state.begin(2);
    let redraw = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert_eq!(redraw.preparation.dirty_layers, 1);
    assert_eq!(redraw.preparation.visible_wait, None);
    assert_eq!(redraw.ordinary_drawn_layers, 1);
    assert!(redraw.pending && !redraw.visible_pending);
    assert!(renderer.prepared_tiles.is_empty());

    // Resume that same scene before the animation invalidates it again.
    let resume = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert_eq!(resume.ordinary_layers, 0);
    assert_eq!(resume.preparation.submitted, 1);
    assert_eq!(renderer.prepared_tiles, [1]);
}

#[test]
fn promoting_a_first_draw_respects_an_unfinished_visible_pass() {
    let (mut engine, mut renderer, nodes) = dirty_render_probe();
    renderer.cold_preparation = true;
    renderer.cold_records = Some(HashSet::new());
    renderer.ordinary_priorities.insert(0, -1);
    renderer.priorities.insert(1, 7);
    renderer.jobs.push(replay_job(1));
    let clock = Rc::new(std::cell::Cell::new(0.0));
    renderer.submission_clock = Some(clock.clone());
    let mut state = surface_work::RenderWorkState::default();
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    state.begin(1);
    let first =
        engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || clock.get());
    assert!(first.visible_pending);
    assert_eq!(renderer.events, [("draw", 0), ("submit", 0)]);

    // Direction changes between slices. Finish the visible redraw on layer
    // one and give the host a publication boundary before the incoming tile.
    renderer
        .priorities
        .insert(1, surface_work::INCOMING_FIRST_DRAW_RANK);
    state.set_incoming_surface_selected(true);
    let finish =
        engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || clock.get());
    assert_eq!(finish.ordinary_drawn_layers, 1);
    assert!(finish.pending && !finish.visible_pending);
    assert!(renderer.prepared_tiles.is_empty());

    // The next tick dirties the sibling again. The incoming turn can now
    // repair its prerequisite and submit the tile as one unit.
    engine.runtime_context.mark_canvas_node_dirty(nodes[0].id);
    engine.runtime_context.set_canvas_dirty(1);
    state.begin(2);
    let incoming =
        engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || clock.get());
    assert_eq!(incoming.units, 1);
    assert_eq!(incoming.ordinary_layers, 0);
    assert_eq!(incoming.preparation.submitted, 1);
    assert_eq!(renderer.prepared_tiles, [1]);
    assert!(!engine.runtime_context.is_canvas_dirty(&1));
}

#[test]
fn incoming_first_draw_repairs_its_tile_without_requiring_it_for_publication() {
    let (mut engine, mut renderer, _) = dirty_render_probe();
    let rank = surface_work::INCOMING_FIRST_DRAW_RANK;
    renderer.cold_preparation = true;
    renderer.cold_records = Some(HashSet::new());
    renderer.priorities.insert(1, rank);
    renderer.ordinary_priorities.insert(1, rank);
    renderer.jobs.push(replay_job(1));
    let mut state = surface_work::RenderWorkState::default();
    state.begin(1);
    state.prefer_preparation = true;
    state.set_incoming_surface_selected(true);
    // Exhaust the ordinary preparation allowance. Only the bounded first draw
    // can submit this job until the display epoch advances.
    state.preparation.submitted = 1;
    state.preparation.elapsed_ms = 5.0;
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    let report = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert_eq!(report.preparation.submitted, 1);
    assert_eq!(renderer.prepared_tiles, [1]);
    assert!(!report.visible_pending);
    renderer.jobs.push(replay_job(1));
    let report = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert_eq!(report.preparation.submitted, 0);
    assert_eq!(report.preparation.visible_wait, None);
}

#[test]
fn first_paint_repair_does_not_change_warm_or_synchronous_admission() {
    for (one_unit, priority_before) in [(true, i32::MAX), (false, 1)] {
        let (engine, mut renderer, _) = dirty_render_probe();
        engine.runtime_context.prepare_scene_geometry();
        renderer.cold_preparation = true;
        renderer.jobs = vec![replay_job(1)];
        let report = engine.present_surfaces(
            &mut renderer,
            &mut surface_work::SurfaceWorkBudget::new(4.0),
            || 0.0,
            priority_before,
            &Default::default(),
            one_unit,
        );
        assert_eq!(report.submitted, 0);
        assert_eq!(report.dirty_layers, 1);
        assert!(renderer.events.is_empty());
        assert!(engine.runtime_context.is_canvas_dirty(&1));
    }
}

#[test]
fn cooperative_unsupported_layers_use_atomic_fallback_and_shutdown_cancels_work() {
    let (mut engine, mut renderer, _) = dirty_render_probe();
    renderer.ordinary_priorities.clear();
    let mut state = surface_work::RenderWorkState::default();
    state.begin(1);
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    // No artificial host boundary when there was no preceding urgent work.
    let result = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert_eq!(result.atomic_fallbacks, 1);
    assert_eq!(
        renderer.events,
        [("draw", 0), ("draw", 1), ("submit", 0), ("submit", 1)]
    );
    engine.shutdown(pax_runtime_api::StopReason::HostClosed);
    let before = renderer.events.clone();
    state.begin(2);
    let stopped = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert!(stopped.blocked);
    assert_eq!(stopped.blocker, Some("app_closing"));
    assert_eq!(renderer.events, before);
}

#[test]
fn cooperative_idle_frame_does_not_schedule_an_empty_continuation() {
    let mut engine = engine();
    let mut renderer = RecordingRenderer::default();
    engine.tick();
    engine.render(&mut renderer);
    let mut state = surface_work::RenderWorkState::default();
    state.begin(1);
    let report = engine.service_render_work(
        &mut renderer,
        &mut state,
        &mut surface_work::SurfaceWorkBudget::new(4.0),
        3.0,
        || 0.0,
    );
    assert_eq!(report.units, 0);
    assert!(!report.pending);
}

#[test]
fn cooperative_drain_matches_synchronous_draw_submission() {
    let (mut sync_engine, mut sync_renderer, _) = dirty_render_probe();
    sync_engine.render_with_surface_preparation(
        &mut sync_renderer,
        &mut surface_work::SurfaceWorkBudget::new(4.0),
        || 0.0,
        &mut |_| {},
    );
    let (mut engine, mut renderer, _) = dirty_render_probe();
    let mut state = surface_work::RenderWorkState::default();
    state.begin(1);
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    for _ in 0..8 {
        if !engine
            .service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0)
            .pending
        {
            break;
        }
    }
    assert_eq!(renderer.events, sync_renderer.events);
    assert!(!engine.runtime_context.has_canvas_render_work());
}

#[test]
fn visible_dirty_drawing_and_replay_finish_before_warm_drawing() {
    let (mut engine, mut renderer, nodes) = dirty_render_probe();
    renderer.jobs = vec![replay_job(1)];
    let (visible, _) = engine.render_with_surface_preparation(
        &mut renderer,
        &mut surface_work::SurfaceWorkBudget::new(4.0),
        || 0.0,
        &mut |_| {},
    );
    assert_eq!(visible.submitted, 1);
    assert_eq!(
        renderer.events,
        vec![
            ("draw", 1),
            ("submit", 1),
            ("submit", 1),
            ("draw", 0),
            ("submit", 0)
        ]
    );
    assert!(!engine.runtime_context.has_dirty_canvas_layers());
    for node in nodes {
        assert!(!engine.runtime_context.is_canvas_node_dirty(&node.id));
    }
}

#[test]
fn visible_flush_failure_survives_remaining_drawing_and_blocks_replay() {
    let (mut engine, mut renderer, _) = dirty_render_probe();
    renderer.failed_flushes.insert(1);
    renderer.jobs = vec![replay_job(1)];
    let (visible, remaining) = engine.render_with_surface_preparation(
        &mut renderer,
        &mut surface_work::SurfaceWorkBudget::new(4.0),
        || 0.0,
        &mut |_| {},
    );
    assert_eq!(visible.submitted + remaining.submitted, 0);
    assert!(engine.runtime_context.is_canvas_dirty(&1));
    assert!(!engine.runtime_context.is_canvas_dirty(&0));
    assert_eq!(
        renderer.events,
        vec![("draw", 1), ("submit", 1), ("draw", 0), ("submit", 0)]
    );
}

#[test]
fn dirty_visible_boundary_does_not_restart_preparation_allowance() {
    let (mut engine, mut renderer, _) = dirty_render_probe();
    engine.runtime_context.layer_count.set(3);
    engine.update_layer_count(&mut renderer);
    engine.runtime_context.dirty_canvases.borrow_mut()[2] = false;
    renderer.priorities.insert(2, -1);
    renderer.jobs = vec![replay_job(2), replay_job(1)];
    let now = std::cell::Cell::new(0.0);
    let (visible, remaining) = engine.render_with_surface_preparation(
        &mut renderer,
        &mut surface_work::SurfaceWorkBudget::new(4.0),
        || {
            let time = now.get();
            now.set(time + 3.0);
            time
        },
        &mut |_| {},
    );
    assert_eq!(visible.submitted, 1);
    assert_eq!(remaining.submitted, 0);
    assert!(renderer.jobs.iter().any(|job| job.layer == 1));
    assert_eq!(
        renderer.events,
        vec![
            ("submit", 2),
            ("draw", 1),
            ("submit", 1),
            ("draw", 0),
            ("submit", 0)
        ]
    );
}

#[test]
fn failed_removal_prevents_early_dirty_layer_completion() {
    let (mut engine, mut renderer, _) = dirty_render_probe();
    renderer.pending = true;
    engine.runtime_context.enqueue_canvas_node_removal(1, 999);
    engine.render_with_surface_preparation(
        &mut renderer,
        &mut surface_work::SurfaceWorkBudget::new(4.0),
        || 0.0,
        &mut |_| {},
    );
    assert_eq!(
        renderer.events,
        vec![("draw", 0), ("draw", 1), ("submit", 0), ("submit", 1)]
    );
    assert!(engine.runtime_context.is_canvas_dirty(&1));
    assert!(engine.runtime_context.has_canvas_node_removals());
}

#[test]
fn pending_nodes_on_clean_cold_layers_do_not_disable_visible_partition() {
    let (engine, renderer, nodes) = dirty_render_probe();
    engine.runtime_context.dirty_canvases.borrow_mut()[0] = false;
    let (layers, visible, remaining) = engine
        .partition_visible_render_work(
            &renderer,
            &[1],
            &nodes.iter().map(|n| n.id).collect::<Vec<_>>(),
            &[],
        )
        .unwrap()
        .unwrap();
    assert_eq!(layers, vec![1]);
    assert_eq!(visible, vec![nodes[0].id]);
    assert_eq!(remaining, vec![nodes[1].id]);
    assert!(engine.runtime_context.is_canvas_node_dirty(&nodes[1].id));
}

#[test]
fn cold_pending_nodes_are_not_promoted_back_to_ordinary_layer_work() {
    for cold_preparation in [false, true] {
        let (mut engine, mut renderer, nodes) = dirty_render_probe();
        renderer.cold_preparation = cold_preparation;
        // Layer zero's node still needs its first drawing, but there is no new
        // application invalidation on that layer. Layer one is an animation.
        engine.runtime_context.dirty_canvases.borrow_mut()[0] = false;
        engine.reconcile_render_work(&mut renderer, &mut |_| {}, false);
        assert_eq!(
            engine.runtime_context.is_canvas_dirty(&0),
            !cold_preparation
        );
        assert!(engine.runtime_context.is_canvas_node_dirty(&nodes[1].id));
        assert!(engine.runtime_context.is_canvas_dirty(&1));
    }
}

#[test]
fn cold_pending_layer_stays_idle_until_explicit_invalidation() {
    let (mut engine, mut renderer, nodes) = dirty_render_probe();
    renderer.cold_preparation = true;
    engine.runtime_context.dirty_canvases.borrow_mut()[0] = false;
    let mut state = surface_work::RenderWorkState::default();
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    state.begin(1);
    engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert!(!renderer.events.contains(&("draw", 0)));
    assert!(engine.runtime_context.is_canvas_node_dirty(&nodes[1].id));
    // A real update (including decoded-image completion) still schedules its
    // ordinary drawing, even while the node was already pending.
    engine.runtime_context.set_canvas_dirty(0);
    state.begin(2);
    engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert!(renderer.events.contains(&("draw", 0)));
    assert!(!engine.runtime_context.is_canvas_node_dirty(&nodes[1].id));
}

#[test]
fn unsplit_fallback_preserves_pending_layer_clips_and_submission() {
    let (mut engine, mut renderer, nodes) = dirty_render_probe();
    renderer.cold_preparation = true;
    engine.runtime_context.dirty_canvases.borrow_mut()[0] = false;
    engine.render(&mut renderer);
    assert_eq!(
        renderer.events,
        vec![("draw", 0), ("draw", 1), ("submit", 0), ("submit", 1)]
    );
    assert!(!engine.runtime_context.is_canvas_node_dirty(&nodes[1].id));
    assert!(!engine.runtime_context.is_canvas_dirty(&0));
}

#[test]
fn node_removal_retires_render_work_without_losing_gpu_removal_or_remount() {
    let (engine, renderer, nodes) = dirty_render_probe();
    let ctx = &engine.runtime_context;
    let removed = &nodes[1];
    ctx.clear_canvas_node_dirty(&removed.id);
    ctx.mark_targeted_canvas_replay_nodes(0, &[removed.id.to_u32()]);
    ctx.enqueue_canvas_node_removal(0, removed.id.to_u32());
    ctx.remove_from_cache(removed);
    assert!(ctx
        .take_targeted_canvas_replay_node_ids()
        .values()
        .all(|ids| ids.is_empty()));
    // Late invalidation during teardown must not resurrect an unresolved ID.
    ctx.mark_canvas_node_dirty(removed.id);
    assert!(!ctx.is_canvas_node_dirty(&removed.id));
    assert!(ctx.has_canvas_node_removals());
    assert!(engine
        .partition_visible_render_work(&renderer, &[0, 1], &ctx.dirty_canvas_node_ids(), &[])
        .unwrap()
        .is_some());

    ctx.add_to_cache(removed);
    assert!(ctx.is_canvas_node_dirty(&removed.id));
    ctx.remove_from_cache(removed);
    assert!(!ctx.is_canvas_node_dirty(&removed.id));
}

#[test]
fn unclippable_drawing_retains_unsplit_traversal() {
    let (mut engine, mut renderer, nodes) = dirty_render_probe();
    nodes[1]
        .get_common_properties()
        .borrow()
        .unclippable
        .set(Some(true));
    // Validate without drawing: a queued unclippable would intentionally leave
    // this fixture's ancestor clip, so its draw assertion should not apply.
    assert!(engine
        .partition_visible_render_work(
            &renderer,
            &[0, 1],
            &nodes.iter().map(|n| n.id).collect::<Vec<_>>(),
            &[]
        )
        .is_err());
    nodes[1]
        .get_common_properties()
        .borrow()
        .unclippable
        .set(Some(false));
    renderer.ordinary_priorities.clear();
    engine.render_with_surface_preparation(
        &mut renderer,
        &mut surface_work::SurfaceWorkBudget::new(4.0),
        || 0.0,
        &mut |_| {},
    );
    assert_eq!(
        renderer.events,
        vec![("draw", 0), ("draw", 1), ("submit", 0), ("submit", 1)]
    );
}

#[test]
fn ordinary_render_services_new_visible_work_before_unrelated_dirty_layers() {
    let mut engine = engine();
    let mut renderer = RecordingRenderer::default();
    engine.tick();
    engine.runtime_context.layer_count.set(4);
    engine.render(&mut renderer);
    renderer.events.clear();
    renderer.cached = true;
    renderer.priorities = HashMap::from([(1, -1), (2, 5), (3, 0)]);
    renderer.jobs = vec![replay_job(1)];
    renderer.initializations = vec![2, 3];
    engine.runtime_context.set_canvas_dirty(0);
    let (visible, remaining) = engine.render_with_surface_preparation(
        &mut renderer,
        &mut surface_work::SurfaceWorkBudget::new(4.0),
        || 0.0,
        &mut |_| {},
    );
    assert_eq!(visible.submitted, 2);
    assert_eq!(visible.initializations, 1);
    assert_eq!(remaining.initializations, 1);
    assert_eq!(
        renderer.events,
        vec![
            ("submit", 1),
            ("initialize", 3),
            ("submit", 3),
            ("submit", 0),
            ("initialize", 2),
            ("submit", 2),
        ]
    );
}

#[test]
fn early_preparation_does_not_bypass_dirty_layers_or_failed_removals() {
    let mut engine = engine();
    let mut renderer = RecordingRenderer::default();
    engine.tick();
    engine.runtime_context.layer_count.set(3);
    engine.render(&mut renderer);
    renderer.events.clear();
    renderer.cached = true;
    renderer.pending = true;
    engine.runtime_context.set_canvas_dirty(0);
    engine.runtime_context.enqueue_canvas_node_removal(1, 42);
    renderer.jobs = vec![replay_job(0), replay_job(1), replay_job(2)];
    let (visible, remaining) = engine.render_with_surface_preparation(
        &mut renderer,
        &mut surface_work::SurfaceWorkBudget::new(4.0),
        || 0.0,
        &mut |_| {},
    );
    assert_eq!(visible.submitted, 1);
    assert_eq!(visible.dirty_layers, 2);
    assert_eq!(renderer.events[0], ("submit", 2));
    assert_eq!(remaining.submitted, 1); // Layer 0 is now settled, layer 1 is not.
    assert!(engine.runtime_context.is_canvas_dirty(&1));
    assert!(engine.runtime_context.has_canvas_node_removals());
    assert_eq!(
        renderer
            .jobs
            .iter()
            .map(|job| job.layer)
            .collect::<Vec<_>>(),
        vec![1]
    );
}

#[test]
fn ordinary_preparation_phases_share_one_allowance_without_a_second_first_job() {
    let mut engine = engine();
    let mut renderer = RecordingRenderer::default();
    engine.tick();
    engine.runtime_context.layer_count.set(3);
    engine.render(&mut renderer);
    renderer.events.clear();
    renderer.cached = true;
    renderer.priorities = HashMap::from([(1, 0), (2, 5)]);
    renderer.jobs = vec![replay_job(1), replay_job(2)];
    engine.runtime_context.set_canvas_dirty(0);
    let now = std::cell::Cell::new(0.0);
    let (visible, remaining) = engine.render_with_surface_preparation(
        &mut renderer,
        &mut surface_work::SurfaceWorkBudget::new(4.0),
        || {
            let t = now.get();
            now.set(t + 3.0);
            t
        },
        &mut |_| {},
    );
    assert_eq!(visible.submitted, 1);
    assert_eq!(remaining.submitted, 0);
    assert_eq!(renderer.events, vec![("submit", 1), ("submit", 0)]);
    assert_eq!(renderer.jobs.len(), 1);
}

#[test]
fn idle_ordinary_render_still_prepares_warm_work() {
    let mut engine = engine();
    let mut renderer = RecordingRenderer::default();
    engine.tick();
    engine.runtime_context.layer_count.set(1);
    engine.render(&mut renderer);
    renderer.cached = true;
    renderer.priorities.insert(0, 5);
    renderer.initializations.push(0);
    let (visible, remaining) = engine.render_with_surface_preparation(
        &mut renderer,
        &mut surface_work::SurfaceWorkBudget::new(4.0),
        || 0.0,
        &mut |_| {},
    );
    assert_eq!(visible.initializations, 0);
    assert_eq!(remaining.initializations, 1);
    assert_eq!(remaining.submitted, 1);
}

#[test]
fn unfiltered_capture_waits_until_unrelated_dirty_work_has_finished() {
    use crate::{
        CommonPropertiesInit, ComponentInstance, InstanceNode, InstantiationArgs, PropertiesInit,
        PropertiesScopeInit,
    };
    let mut engine = engine();
    let _graph = engine.runtime_context.property_graph.enter();
    let root = ExpandedNode::initialize_root(
        ComponentInstance::instantiate(InstantiationArgs {
            prototypical_common_properties: CommonPropertiesInit::Default,
            prototypical_properties: PropertiesInit::Factory(Box::new(|_, existing| {
                existing
                    .is_none()
                    .then(|| Rc::new(RefCell::new(PaxAny::Builtin(Default::default()))))
            })),
            handler_registry: None,
            children: None,
            component_template: Some(RefCell::new(Vec::new())),
            component_settings: None,
            component_camera: None,
            template_node_identifier: None,
            template_node_type_id: None,
            template_node_selector_info: None,
            transition_config: Default::default(),
            properties_scope: PropertiesScopeInit::None,
        }),
        &engine.runtime_context,
    );
    engine.root_expanded_node = Some(root.clone());
    engine
        .runtime_context
        .dirty_canvases
        .borrow_mut()
        .resize(1, true);
    assert_eq!(engine.check_surface_capture(&[root.id.to_u32()]), Ok(()));
    root.get_common_properties()
        .borrow()
        .unclippable
        .set(Some(true));
    assert_eq!(
        engine.check_surface_capture(&[root.id.to_u32()]),
        Err("unclippable_path")
    );
    assert!(engine.runtime_context.is_canvas_dirty(&0));
    engine.runtime_context.clear_all_dirty_canvases();
    assert_eq!(engine.check_surface_capture(&[root.id.to_u32()]), Ok(()));
}

#[test]
fn held_render_feedback_delivers_native_work_without_advancing_time() {
    let mut engine = engine();
    engine.tick();
    let ctx = engine.runtime_context.clone();
    let _graph = ctx.property_graph.enter();
    let globals = ctx.globals();
    let frame = globals.elapsed_frames.get();
    let millis = globals.elapsed_millis.get();
    let target = ctx.clone();
    let effect = Property::computed(
        move || {
            target.enqueue_native_message(NativeMessage::ShrinkLayersTo(3));
        },
        &[],
    );
    pax_runtime_api::properties::register_effect_property(&effect);
    assert!(!ctx.can_present_settled_surfaces());
    let messages = engine.settle_render_feedback();
    assert!(messages
        .iter()
        .any(|m| matches!(m, NativeMessage::ShrinkLayersTo(3))));
    assert!(ctx.can_present_settled_surfaces());
    assert!(engine.settle_render_feedback().is_empty());
    assert_eq!(
        (globals.elapsed_frames.get(), globals.elapsed_millis.get()),
        (frame, millis)
    );
}

#[test]
fn settled_replay_enters_its_owner_graph_and_stops_after_shutdown() {
    let mut engine = engine();
    let mut renderer = RecordingRenderer::default();
    engine.tick();
    engine.runtime_context.layer_count.set(1);
    engine.render(&mut renderer);
    renderer.cached = true;
    renderer.jobs = vec![replay_job(0)];

    let foreign = pax_runtime_api::PropertyGraph::new(|| {});
    let _foreign = foreign.enter();
    let effect = Property::computed(|| (), &[]);
    pax_runtime_api::properties::register_effect_property(&effect);
    assert!(pax_runtime_api::properties::has_pending_effects());
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    let report = engine.present_settled_surfaces(&mut renderer, &mut budget, || 0.0);
    assert!(!report.blocked);
    assert_eq!(report.submitted, 1);
    assert!(pax_runtime_api::properties::has_pending_effects());

    engine.shutdown(pax_runtime_api::StopReason::HostClosed);
    renderer.jobs = vec![replay_job(0)];
    let report = engine.present_settled_surfaces(&mut renderer, &mut budget, || 0.0);
    assert_eq!(report.blocker, Some("app_closing"));
    assert_eq!(renderer.jobs.len(), 1);
    assert!(engine
        .tick_with_phase_observer(|_| panic!("closed app ticked"))
        .is_empty());
}

#[test]
fn settled_replay_preserves_clock_and_defers_atomic_overruns_and_misses() {
    let mut engine = engine();
    let mut renderer = RecordingRenderer::default();
    engine.tick();
    engine.runtime_context.layer_count.set(3);
    engine.render(&mut renderer);
    renderer.presented.clear();
    renderer.cached = true;
    renderer.jobs = vec![replay_job(1), replay_job(2)];
    let frames = engine
        .runtime_context
        .globals()
        .stack_frame()
        .resolve_symbol("@frames")
        .unwrap()
        .get_as_pax_value();
    let now = std::cell::Cell::new(0.0);
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    let report = engine.present_settled_surfaces(&mut renderer, &mut budget, || {
        let t = now.get();
        now.set(t + 3.0);
        t
    });
    assert!(!report.blocked);
    assert_eq!(report.submitted, 1);
    assert_eq!(report.deferred, 1);
    assert_eq!(renderer.presented, vec![1]);
    assert_eq!(
        renderer
            .jobs
            .iter()
            .map(|job| job.layer)
            .collect::<Vec<_>>(),
        vec![2]
    );
    assert_eq!(
        frames,
        engine
            .runtime_context
            .globals()
            .stack_frame()
            .resolve_symbol("@frames")
            .unwrap()
            .get_as_pax_value()
    );
    renderer.cached = false;
    renderer.jobs = vec![replay_job(2)];
    let report = engine.present_settled_surfaces(&mut renderer, &mut budget, || 0.0);
    assert_eq!(report.cache_misses, 1);
    assert_eq!(report.submitted, 0);
    assert_eq!(renderer.presented, vec![1]);

    // An old cold layer awaiting removal must not starve an unrelated surface.
    engine.runtime_context.enqueue_canvas_node_removal(0, 42);
    renderer.cached = true;
    renderer.jobs = vec![replay_job(2)];
    let report = engine.present_settled_surfaces(&mut renderer, &mut budget, || 0.0);
    assert_eq!(report.submitted, 1);
    assert_eq!(renderer.presented, vec![1, 2]);
}

#[test]
fn speculation_cannot_block_visible_submissions_or_replenish_optional_allowance() {
    let mut engine = engine();
    let mut renderer = RecordingRenderer::default();
    engine.tick();
    engine.runtime_context.layer_count.set(3);
    engine.render(&mut renderer);
    renderer.cached = true;
    renderer.presented.clear();
    renderer.priorities = HashMap::from([(0, 5), (1, 0), (2, 0)]);
    renderer.jobs = vec![replay_job(0)];
    let mut state = surface_work::RenderWorkState::default();
    state.begin(1);
    let mut budget = surface_work::SurfaceWorkBudget::new(0.0);
    engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert_eq!(renderer.presented, [0]);
    assert_eq!(state.preparation.urgent_units, 0);
    // Visible work uses host slices, not the spent speculative allowance.
    renderer.jobs = vec![replay_job(1), replay_job(2)];
    for _ in 0..3 {
        state.begin(1);
        engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    }
    assert_eq!(renderer.presented, [0, 1, 2]);
    assert_eq!(state.preparation.urgent_units, 2);
    renderer.jobs = vec![replay_job(0)];
    state.begin(1);
    engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert_eq!(renderer.presented, [0, 1, 2]);
    state.begin(2);
    engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert_eq!(renderer.presented, [0, 1, 2, 0]);
}

fn exhausted_cooperative_probe() -> (PaxEngine, RecordingRenderer, surface_work::RenderWorkState) {
    let mut engine = engine();
    engine.tick();
    engine.runtime_context.layer_count.set(3);
    let mut renderer = RecordingRenderer::default();
    engine.render(&mut renderer);
    renderer.events.clear();
    renderer.cached = true;
    renderer.priorities = HashMap::from([(0, 5), (1, -2), (2, -1)]);
    renderer.ordinary_priorities = renderer.priorities.clone();
    engine.runtime_context.set_canvas_dirty(0);
    let mut state = surface_work::RenderWorkState::default();
    state.begin(1);
    state.preparation.elapsed_ms = 4.0;
    state.preparation.submitted = 1;
    (engine, renderer, state)
}

#[test]
fn cooperative_visible_initialization_keeps_priority_through_submission() {
    let (mut engine, mut renderer, mut state) = exhausted_cooperative_probe();
    renderer.initializations = vec![1, 2];
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    // Zero slices separate setup and every atomic unit, including immediate init.
    for _ in 0..5 {
        let report =
            engine.service_render_work(&mut renderer, &mut state, &mut budget, 0.0, || 0.0);
        assert!(report.units <= 1);
    }
    assert_eq!(
        renderer.events,
        [
            ("initialize", 1),
            ("submit", 1),
            ("initialize", 2),
            ("submit", 2)
        ]
    );
    assert!(engine.runtime_context.is_canvas_dirty(&0));
}

#[test]
fn cooperative_visible_overrun_yields_without_losing_submission_priority() {
    let (mut engine, mut renderer, mut state) = exhausted_cooperative_probe();
    renderer.jobs = vec![replay_job(1), replay_job(2)];
    let frames = engine.runtime_context.globals().elapsed_frames.get();
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    let clock = std::cell::Cell::new(0.0);
    let now = || {
        let t = clock.get();
        clock.set(t + 3.0);
        t
    };
    let setup = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, &now);
    assert_eq!(setup.units, 0);
    for layer in [1, 2] {
        let report = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, &now);
        assert_eq!(report.units, 1);
        assert!(report.pending);
        assert_eq!(renderer.events.last(), Some(&("submit", layer)));
        assert!(engine.runtime_context.is_canvas_dirty(&0));
    }
    assert_eq!(
        engine.runtime_context.globals().elapsed_frames.get(),
        frames
    );
}

#[test]
fn cooperative_async_completion_preempts_remaining_ordinary_work() {
    let (mut engine, mut renderer, mut state) = exhausted_cooperative_probe();
    renderer.async_initialization = true;
    renderer.initializations = vec![1];
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    for _ in 0..2 {
        engine.service_render_work(&mut renderer, &mut state, &mut budget, 0.0, || 0.0);
    }
    assert_eq!(renderer.in_flight, [1]);
    renderer
        .jobs
        .push(replay_job(renderer.in_flight.pop().unwrap()));
    engine.service_render_work(&mut renderer, &mut state, &mut budget, 0.0, || 0.0);
    assert_eq!(renderer.events, [("initialize", 1), ("submit", 1)]);
    assert!(engine.runtime_context.is_canvas_dirty(&0));
}

#[test]
fn cooperative_visible_replay_waits_for_its_dirty_content_not_unrelated_layers() {
    let (mut engine, mut renderer, _) = dirty_render_probe();
    let mut state = surface_work::RenderWorkState::default();
    state.begin(1);
    state.preparation.elapsed_ms = 4.0;
    state.preparation.submitted = 1;
    renderer.jobs.push(replay_job(1));
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    for _ in 0..3 {
        engine.service_render_work(&mut renderer, &mut state, &mut budget, 0.0, || 0.0);
    }
    // Current application content is drawn before the ready replay consumes it.
    assert_eq!(renderer.events, [("draw", 1), ("submit", 1), ("submit", 1)]);
    assert!(!engine.runtime_context.is_canvas_dirty(&1));
    assert!(engine.runtime_context.is_canvas_dirty(&0));
}

#[test]
fn cooperative_reversal_reclassifies_completion_and_queued_initialization() {
    let (mut engine, mut renderer, mut state) = exhausted_cooperative_probe();
    renderer.async_initialization = true;
    renderer.initializations = vec![1, 2];
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    for _ in 0..2 {
        engine.service_render_work(&mut renderer, &mut state, &mut budget, 0.0, || 0.0);
    }
    renderer.priorities.insert(1, 10); // Old direction completes after reversal.
    renderer
        .jobs
        .push(replay_job(renderer.in_flight.pop().unwrap()));
    renderer.async_initialization = false;
    for _ in 0..2 {
        engine.service_render_work(&mut renderer, &mut state, &mut budget, 0.0, || 0.0);
    }
    assert_eq!(
        renderer.events,
        [("initialize", 1), ("initialize", 2), ("submit", 2)]
    );
    assert!(renderer.jobs.iter().any(|job| job.layer == 1));
}

#[test]
fn cooperative_pending_initialization_does_not_spin_or_block_ordinary_work() {
    let (mut engine, mut renderer, mut state) = exhausted_cooperative_probe();
    renderer.async_initialization = true;
    renderer.initializations = vec![1];
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    let first = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert!(first.pending);
    let next = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert!(!next.pending);
    assert_eq!(renderer.events, [("initialize", 1), ("submit", 0)]);
    assert_eq!(renderer.in_flight, [1]);
}

#[test]
fn settled_replay_drains_successive_batches_and_reselects_priority() {
    let mut engine = engine();
    let mut renderer = RecordingRenderer::default();
    engine.tick();
    engine.runtime_context.layer_count.set(3);
    engine.render(&mut renderer);
    renderer.presented.clear();
    renderer.cached = true;
    renderer.jobs = vec![replay_job(1), replay_job(2)];
    renderer.followups.insert(1, 2);
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    let report = engine.present_settled_surfaces(&mut renderer, &mut budget, || 0.0);
    assert_eq!(report.submitted, 4);
    assert_eq!(renderer.presented, vec![1, 1, 1, 2]);
    assert!(renderer.jobs.is_empty());
}

#[test]
fn settled_service_finishes_visible_before_initializing_speculative_work() {
    let mut engine = engine();
    let mut renderer = RecordingRenderer::default();
    engine.tick();
    engine.runtime_context.layer_count.set(4);
    engine.render(&mut renderer);
    renderer.events.clear();
    renderer.cached = true;
    renderer.priorities = HashMap::from([(0, 5), (1, -1), (2, -2), (3, 8)]);
    renderer.jobs = vec![replay_job(0), replay_job(1)];
    renderer.initializations = vec![3, 2];
    let report = engine.present_settled_surfaces(
        &mut renderer,
        &mut surface_work::SurfaceWorkBudget::new(4.0),
        || 0.0,
    );
    assert_eq!(report.initializations, 2);
    assert_eq!(
        renderer.events,
        vec![
            ("submit", 1),
            ("initialize", 2),
            ("submit", 2),
            ("submit", 0),
            ("initialize", 3),
            ("submit", 3),
        ]
    );
}

#[test]
fn initialization_is_budgeted_and_does_not_jump_a_visible_replay_on_resume() {
    let mut engine = engine();
    let mut renderer = RecordingRenderer::default();
    engine.tick();
    engine.runtime_context.layer_count.set(2);
    engine.render(&mut renderer);
    renderer.events.clear();
    renderer.cached = true;
    renderer.priorities = HashMap::from([(0, 0), (1, 5)]);
    renderer.initializations = vec![0, 1];
    let mut budget = surface_work::SurfaceWorkBudget::new(0.0);
    let now = std::cell::Cell::new(0.0);
    let clock = || {
        let t = now.get();
        now.set(t + 1.0);
        t
    };
    let first = engine.present_settled_surfaces(&mut renderer, &mut budget, clock);
    assert_eq!(first.initializations, 1);
    assert_eq!(first.submitted, 0);
    let second = engine.present_settled_surfaces(&mut renderer, &mut budget, clock);
    assert_eq!(second.initializations, 0);
    assert_eq!(second.submitted, 1);
    assert_eq!(renderer.events, vec![("initialize", 0), ("submit", 0)]);
    // Current visibility, not old enqueue urgency, selects the next pass.
    renderer.priorities.insert(1, -1);
    assert_eq!(
        engine
            .present_settled_surfaces(&mut renderer, &mut budget, clock)
            .initializations,
        1
    );
}

#[test]
fn blocked_visible_replay_does_not_prevent_another_surface_initializing() {
    let mut engine = engine();
    let mut renderer = RecordingRenderer::default();
    engine.tick();
    engine.runtime_context.layer_count.set(2);
    engine.render(&mut renderer);
    renderer.events.clear();
    renderer.cached = true;
    renderer.jobs = vec![replay_job(0)];
    renderer.blocked_layers.insert(0);
    renderer.initializations = vec![1];
    renderer.priorities.insert(1, 4);
    let report = engine.present_settled_surfaces(
        &mut renderer,
        &mut surface_work::SurfaceWorkBudget::new(4.0),
        || 0.0,
    );
    assert_eq!(report.initializations, 1);
    assert_eq!(report.deferred, 1);
    assert_eq!(renderer.events, vec![("initialize", 1), ("submit", 1)]);
}

#[test]
fn settled_replay_skips_a_blocked_head_without_retrying_or_starving_siblings() {
    let mut engine = engine();
    let mut renderer = RecordingRenderer::default();
    engine.tick();
    engine.runtime_context.layer_count.set(3);
    engine.render(&mut renderer);
    renderer.presented.clear();
    renderer.cached = true;
    // Distinct warm priorities exercise skipping a blocked speculative head,
    // not only skipping one of several equally urgent visible jobs.
    renderer.priorities = HashMap::from([(1, 2), (2, 4)]);
    renderer.blocked_layers.insert(1);
    renderer.jobs = vec![replay_job(1), replay_job(2)];
    renderer.followups.insert(2, 2);
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    let report = engine.present_settled_surfaces(&mut renderer, &mut budget, || 0.0);
    assert_eq!(report.submitted, 3);
    assert_eq!(report.cache_misses, 1);
    assert_eq!(report.deferred, 1);
    assert_eq!(renderer.presented, vec![2, 2, 2]);
    assert_eq!(renderer.jobs.len(), 1);
    assert_eq!(renderer.jobs[0].layer, 1);
    renderer.blocked_layers.clear();
    assert_eq!(
        engine
            .present_settled_surfaces(&mut renderer, &mut budget, || 0.0)
            .submitted,
        1
    );
}

#[test]
fn settled_replay_stops_between_successive_batches_at_the_same_time_budget() {
    let mut engine = engine();
    let mut renderer = RecordingRenderer::default();
    engine.tick();
    engine.runtime_context.layer_count.set(2);
    engine.render(&mut renderer);
    renderer.presented.clear();
    renderer.cached = true;
    renderer.jobs = vec![replay_job(1)];
    renderer.followups.insert(1, 10);
    let now = std::cell::Cell::new(0.0);
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    let report = engine.present_settled_surfaces(&mut renderer, &mut budget, || {
        let t = now.get();
        now.set(t + 0.5);
        t
    });
    assert!(report.submitted > 1 && report.submitted < 11);
    assert_eq!(report.deferred, 1);
    assert_eq!(renderer.jobs.len(), 1);
}

#[test]
fn unsettled_replay_does_not_consume_jobs_or_run_effects() {
    let mut engine = engine();
    let _graph = engine.runtime_context.property_graph.enter();
    let mut renderer = RecordingRenderer::default();
    engine.tick();
    engine.runtime_context.layer_count.set(1);
    engine.render(&mut renderer);
    renderer.jobs = vec![replay_job(0)];
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    let input = Property::new(0);
    let read = input.clone();
    let calls = Rc::new(std::cell::Cell::new(0));
    let observed = calls.clone();
    let effect = Property::computed(
        move || {
            let _ = read.get();
            observed.set(observed.get() + 1);
        },
        &[input.untyped()],
    );
    pax_runtime_api::properties::register_effect_property(&effect);
    assert!(
        engine
            .present_settled_surfaces(&mut renderer, &mut budget, || 0.0)
            .blocked
    );
    assert_eq!(calls.get(), 0);
    assert_eq!(renderer.jobs.len(), 1);
    engine.runtime_context.drain_node_effects();
    engine.runtime_context.set_all_canvases_dirty();
    assert_eq!(
        engine
            .present_settled_surfaces(&mut renderer, &mut budget, || 0.0)
            .deferred,
        1
    );
    engine.runtime_context.clear_all_dirty_canvases();
    renderer.jobs = vec![replay_job(0)];
    engine.runtime_context.enqueue_canvas_node_removal(0, 42);
    assert_eq!(
        engine
            .present_settled_surfaces(&mut renderer, &mut budget, || 0.0)
            .deferred,
        1
    );
    assert_eq!(renderer.deferred, vec![0, 0]);
    renderer.jobs = vec![replay_job(0)];
    engine.runtime_context.mark_occlusion_dirty();
    assert!(
        engine
            .present_settled_surfaces(&mut renderer, &mut budget, || 0.0)
            .blocked
    );
    assert_eq!(renderer.jobs.len(), 1);
}

#[test]
fn lighting_only_work_resolves_and_flushes_without_clearing_canvases() {
    let mut engine = engine();
    let mut renderer = RecordingRenderer::default();
    engine.runtime_context.layer_count.set(3);
    engine.render(&mut renderer);
    renderer.clears.clear();
    renderer.lighting_updates.clear();
    renderer.flushes.clear();
    engine.runtime_context.mark_scene_lighting_dirty();
    assert!(engine.runtime_context.has_canvas_render_work());
    assert!(!engine.runtime_context.has_dirty_canvas_layers());
    assert!(!engine.runtime_context.has_dirty_canvas_nodes());
    engine.render(&mut renderer);
    assert_eq!(renderer.lighting_updates, vec![0, 1, 2]);
    assert_eq!(renderer.flushes, vec![0, 1, 2]);
    assert!(renderer.clears.is_empty());
    assert!(!engine.runtime_context.has_canvas_render_work());

    engine.runtime_context.mark_scene_lighting_dirty();
    engine.runtime_context.set_canvas_dirty(1);
    engine.render(&mut renderer);
    assert_eq!(renderer.clears, vec![1], "independent redraw survives");
}

#[test]
fn cooperative_lighting_flushes_survive_yield_and_next_tick_without_canvas_clears() {
    for priorities in [HashMap::new(), HashMap::from([(0, 3), (1, 0), (2, 4)])] {
        let mut engine = engine();
        let mut renderer = RecordingRenderer::default();
        engine.tick();
        engine.runtime_context.layer_count.set(3);
        engine.render(&mut renderer);
        engine.filtered_render_plan_inputs.borrow_mut().clear();
        renderer.clears.clear();
        renderer.lighting_updates.clear();
        renderer.flushes.clear();
        renderer.ordinary_priorities = priorities;
        engine.runtime_context.mark_scene_lighting_dirty();
        let mut state = surface_work::RenderWorkState::default();
        let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
        state.begin(1);
        // Stop after setup, then start a new frame before those uniforms submit.
        let setup = engine.service_render_work(&mut renderer, &mut state, &mut budget, 0.0, || 0.0);
        assert!(setup.pending);
        assert_eq!(renderer.lighting_updates, [0, 1, 2]);
        assert!(renderer.flushes.is_empty());
        assert!(!engine.runtime_context.has_dirty_canvas_layers());
        state.begin(2);
        let mut flush_only_layers = 0;
        for _ in 0..4 {
            let report =
                engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
            assert_eq!(report.ordinary_drawn_layers, 0);
            flush_only_layers += report.ordinary_flush_only_layers;
            if !report.pending {
                break;
            }
        }
        assert_eq!(flush_only_layers, 3);
        if !renderer.ordinary_priorities.is_empty() {
            assert_eq!(
                renderer.flushes,
                [1, 0, 2],
                "visible lighting submits first"
            );
        }
        renderer.flushes.sort_unstable();
        assert_eq!(renderer.flushes, [0, 1, 2]);
        assert!(renderer.clears.is_empty());
        assert!(state.pending_lighting_flushes.is_empty());
        assert!(!engine.runtime_context.has_canvas_render_work());
        assert!(engine.filtered_render_plan_inputs.borrow().is_empty());
    }
}

#[test]
fn cooperative_lighting_only_layers_survive_atomic_content_fallback() {
    let (mut engine, mut renderer, _) = dirty_render_probe();
    engine.runtime_context.layer_count.set(3);
    engine.render(&mut renderer);
    renderer.clears.clear();
    renderer.lighting_updates.clear();
    renderer.flushes.clear();
    renderer.ordinary_priorities.clear();
    engine.runtime_context.mark_scene_lighting_dirty();
    engine.runtime_context.set_canvas_dirty(1);
    let mut state = surface_work::RenderWorkState::default();
    state.begin(1);
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    let report = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert_eq!(report.atomic_fallbacks, 1);
    renderer.flushes.sort_unstable();
    assert_eq!(renderer.flushes, [0, 1, 2]);
    assert_eq!(
        renderer.clears,
        [1, 1],
        "only the content-dirty layer is cleared"
    );
    assert!(state.pending_lighting_flushes.is_empty());
    assert!(!engine.runtime_context.has_canvas_render_work());
}

#[test]
fn removed_layers_discard_queued_node_removals() {
    let mut engine = engine();
    let mut renderer = RecordingRenderer::default();
    engine.runtime_context.layer_count.set(7);
    engine.render(&mut renderer);
    engine.runtime_context.enqueue_canvas_node_removal(6, 42);
    engine.runtime_context.enqueue_canvas_node_removal(0, 43);
    engine.runtime_context.layer_count.set(6);
    engine.render(&mut renderer);
    assert_eq!(renderer.removals, vec![(0, 43)]);
    assert!(!engine.runtime_context.has_canvas_render_work());
    engine.render(&mut renderer);
    assert_eq!(renderer.removals, vec![(0, 43)]);
}

#[test]
fn layer_synchronization_is_local_to_each_renderer_and_engine() {
    let mut first = engine();
    let mut second = engine();
    let mut first_renderer = RecordingRenderer::default();
    let mut second_renderer = RecordingRenderer::default();
    first.runtime_context.layer_count.set(2);
    second.runtime_context.layer_count.set(2);
    first.render(&mut first_renderer);
    second.render(&mut second_renderer);
    assert_eq!((first_renderer.layers(), second_renderer.layers()), (2, 2));
    assert_eq!(second.runtime_context.dirty_canvases.borrow().len(), 2);
    let mut replacement = RecordingRenderer::default();
    second.render(&mut replacement);
    assert_eq!(replacement.layers(), 2);
}

#[test]
fn pending_layer_removals_retry_until_the_backend_is_ready() {
    let mut engine = engine();
    let mut renderer = RecordingRenderer {
        pending: true,
        ..Default::default()
    };
    engine.runtime_context.layer_count.set(1);
    engine.runtime_context.enqueue_canvas_node_removal(0, 42);
    engine.render(&mut renderer);
    assert!(engine.runtime_context.has_canvas_node_removals());
    renderer.pending = false;
    engine.render(&mut renderer);
    assert_eq!(renderer.removals, vec![(0, 42), (0, 42)]);
    assert!(!engine.runtime_context.has_canvas_render_work());
}

#[test]
fn overlays_and_transfer_flights_keep_the_filtered_render_path() {
    use pax_runtime_api::{Duration, EasingCurve};
    let (mut engine, root, source, target, overlay) = crate::node_query::tests::flight_fixture();
    let node = source.resolve().unwrap().0;
    source.move_to_append_child(&target).unwrap();
    engine.tick();
    let plan = engine
        .build_filtered_render_plan(&root, &[node.id])
        .unwrap();
    assert!(plan.render_path_nodes.contains(&overlay.id));
    source
        .animated(Duration::Frames(4.into()), EasingCurve::Linear)
        .move_to_home()
        .unwrap();
    engine.tick();
    let plan = engine
        .build_filtered_render_plan(&root, &[node.id])
        .unwrap();
    assert!(plan.render_path_nodes.contains(&root.id));
    assert!(!plan.render_path_nodes.contains(&overlay.id));
    assert!(!plan
        .render_path_nodes
        .contains(&node.render_parent_node().unwrap().id));
}

#[test]
fn gpu_backpressure_preserves_dirty_work_and_does_not_stop_ticks() {
    let (mut engine, mut renderer, nodes) = dirty_render_probe();
    let graph = engine.runtime_context.property_graph.clone();
    let _graph = graph.enter();
    let frames = engine.runtime_context.globals().elapsed_frames.get();
    let completed = renderer.completed_render_turns;
    renderer.gpu_busy = true;
    for _ in 0..3 {
        engine.tick();
        engine.render(&mut renderer);
        assert!(renderer.events.is_empty());
        assert!(engine.runtime_context.has_canvas_render_work());
    }
    assert_eq!(
        engine.runtime_context.globals().elapsed_frames.get(),
        frames + 3
    );
    assert_eq!(renderer.completed_render_turns, completed);
    assert_eq!(renderer.render_turn_depth, 0);
    renderer.gpu_busy = false;
    engine.render(&mut renderer);
    assert!(renderer.events.iter().any(|(kind, _)| *kind == "draw"));
    for node in nodes {
        assert!(!engine.runtime_context.is_canvas_node_dirty(&node.id));
    }
    assert_eq!(renderer.completed_render_turns, completed + 1);
    assert_eq!(renderer.render_turn_depth, 0);
}

#[test]
fn gpu_backpressure_defers_cooperative_and_cold_surface_work_before_consumption() {
    let (mut engine, mut renderer, _) = dirty_render_probe();
    let mut state = surface_work::RenderWorkState::default();
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    renderer.jobs = vec![replay_job(0)];
    renderer.gpu_busy = true;
    let completed = renderer.completed_render_turns;
    state.begin(1);
    let report = engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    assert_eq!(report.blocker, Some("gpu_backpressure"));
    assert!(
        !report.pending,
        "completion waits must not spin host continuations"
    );
    assert!(!state.setup_complete);
    assert_eq!(renderer.jobs.len(), 1);
    assert!(renderer.events.is_empty());
    let report = engine.present_settled_surfaces(&mut renderer, &mut budget, || 0.0);
    assert_eq!(report.blocker, Some("gpu_backpressure"));
    assert_eq!(renderer.jobs.len(), 1);
    let (visible, remaining) =
        engine.render_with_surface_preparation(&mut renderer, &mut budget, || 0.0, &mut |_| {});
    assert_eq!(visible.blocker, Some("gpu_backpressure"));
    assert_eq!(remaining.blocker, Some("gpu_backpressure"));
    assert_eq!(renderer.completed_render_turns, completed);
    renderer.gpu_busy = false;
    engine.render_with_surface_preparation(&mut renderer, &mut budget, || 0.0, &mut |_| {});
    assert_eq!(
        renderer.completed_render_turns,
        completed + 1,
        "nested rendering shares one admission"
    );
    assert_eq!(renderer.render_turn_depth, 0);
    assert!(!renderer.events.is_empty());
}

#[cfg(all(feature = "shaders", feature = "3d"))]
#[test]
fn shader_composite_keeps_presentation_domain_through_overlay_flight_and_return() {
    use crate::InstanceNode;
    use pax_runtime_api::{Duration, EasingCurve};
    let mut clip = render_probe_args();
    clip.children = Some(RefCell::new(vec![RenderProbe::instantiate(
        render_probe_args(),
    )]));
    let mut args = render_probe_args();
    args.children = Some(RefCell::new(vec![RenderProbe::instantiate(clip)]));
    let (mut engine, _, source, target, overlay) =
        crate::node_query::tests::flight_fixture_with_content(ShaderProbe::instantiate(args));
    let node = source.resolve().unwrap().0;
    let effect = node.children.get()[0].clone();
    let mut renderer = RecordingRenderer {
        gpu: true,
        ..Default::default()
    };
    let check = |engine: &mut PaxEngine, renderer: &mut RecordingRenderer, expected: u32| {
        renderer.depth_updates.clear();
        engine.runtime_context.mark_canvas_node_dirty(effect.id);
        engine.render(renderer);
        let (_, plane) = renderer
            .depth_updates
            .iter()
            .find(|(id, _)| *id == effect.id.to_u32())
            .expect("the effect composite must publish its own depth metadata");
        assert_eq!(plane.map_or(0, |p| p.presentation_layer), expected);
        if expected == 0 {
            assert!(
                plane.is_none(),
                "returning home must clear stale Overlay metadata"
            );
        }
    };
    check(&mut engine, &mut renderer, 0);
    source
        .animated(Duration::Frames(4.into()), EasingCurve::Linear)
        .move_to_append_child(&target)
        .unwrap();
    engine.tick();
    assert!(node.move_in_flight.get());
    assert!(node.presentation_layer.get() > overlay.presentation_layer.get());
    check(&mut engine, &mut renderer, node.presentation_layer.get());
    for _ in 0..5 {
        engine.tick();
    }
    assert!(!node.move_in_flight.get());
    assert!(overlay.presentation_layer.get() > 0);
    check(&mut engine, &mut renderer, overlay.presentation_layer.get());
    source
        .animated(Duration::Frames(4.into()), EasingCurve::Linear)
        .move_to_home()
        .unwrap();
    engine.tick();
    check(&mut engine, &mut renderer, node.presentation_layer.get());
    for _ in 0..5 {
        engine.tick();
    }
    assert!(!node.move_in_flight.get());
    check(&mut engine, &mut renderer, 0);
}

#[test]
fn cooperative_pending_removals_retry_without_an_application_tick() {
    let (mut engine, mut renderer, _) = dirty_render_probe();
    renderer.pending = true;
    renderer.removals.clear();
    engine.runtime_context.enqueue_canvas_node_removal(0, 42);
    let frames = engine.runtime_context.globals().elapsed_frames.get();
    let mut state = surface_work::RenderWorkState::default();
    let mut budget = surface_work::SurfaceWorkBudget::new(4.0);
    state.begin(1);
    for _ in 0..3 {
        engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    }
    assert_eq!(
        renderer.removals,
        vec![(0, 42)],
        "one retry per display epoch"
    );
    assert!(engine.runtime_context.has_canvas_node_removals());

    renderer.pending = false;
    state.continue_epoch(2);
    for _ in 0..3 {
        engine.service_render_work(&mut renderer, &mut state, &mut budget, 3.0, || 0.0);
    }
    assert_eq!(renderer.removals, vec![(0, 42), (0, 42)]);
    assert!(!engine.runtime_context.has_canvas_render_work());
    assert_eq!(
        engine.runtime_context.globals().elapsed_frames.get(),
        frames
    );
}
