use super::*;
use kurbo::{Affine, BezPath, Rect};
use pax_runtime::api::{
    pax_value::{PaxAny, ToFromPaxAny},
    Paint, Platform, ResolvedMaterial, ResolvedStroke, OS,
};
use pax_runtime::{
    CommonPropertiesInit, ComponentInstance, ExpandedNode, InstanceNode, InstantiationArgs,
    PropertiesInit, PropertiesScopeInit,
};
use pax_std::media::image::{Image, ImageInstance, ImageSource};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

// Model retained node recording while exercising the real Image primitive and
// engine render gate. GPU rasterization is covered separately by pixel tests.
#[derive(Default)]
struct RecordingRenderer {
    images: HashMap<String, (usize, usize)>,
    retained: HashMap<u32, String>,
    recorded_layer: Option<usize>,
    pending: Option<(u32, Option<String>)>,
    layer_count: usize,
    flushes: usize,
}

impl RenderContext for RecordingRenderer {
    fn fill_with_opacity(&mut self, _: usize, _: BezPath, _: &Paint, _: f64) {}
    fn stroke_with_opacity(&mut self, _: usize, _: BezPath, _: &ResolvedStroke, _: f64) {}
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
    }
    fn save(&mut self, _: usize) {}
    fn restore(&mut self, _: usize) {}
    fn clip(&mut self, _: usize, _: BezPath) {}
    fn transform(&mut self, _: usize, _: Affine) {}
    fn load_image(&mut self, path: &str, _: &[u8], width: usize, height: usize) {
        self.images.insert(path.into(), (width, height));
    }
    fn draw_image_with_opacity(&mut self, _: usize, path: &str, _: Rect, _: f64) {
        assert!(self.images.contains_key(path));
        self.pending.as_mut().unwrap().1 = Some(path.into());
    }
    fn get_image_size(&mut self, path: &str) -> Option<(usize, usize)> {
        self.images.get(path).copied()
    }
    fn image_loaded(&self, path: &str) -> bool {
        self.images.contains_key(path)
    }
    fn missing_surface_drawings(&mut self, layer: usize, ids: &[u32]) -> Option<Vec<u32>> {
        let recorded = self.recorded_layer?;
        Some(
            ids.iter()
                .copied()
                .filter(|id| layer != recorded || !self.retained.contains_key(id))
                .collect(),
        )
    }
    fn layers(&self) -> usize {
        self.layer_count
    }
    fn resize_layers_to(&mut self, count: usize, _: Rc<RefCell<Vec<bool>>>) {
        self.layer_count = count;
    }
    fn clear(&mut self, _: usize) {
        self.retained.clear();
    }
    fn flush(&mut self, _: usize, _: Rc<RefCell<Vec<bool>>>) {
        self.flushes += 1;
    }
    fn resize(&mut self, _: usize, _: usize) {}
    fn refresh_layers(&mut self, _: &[usize]) {}
    fn begin_node(&mut self, _: usize, id: u32, _: i32, _: u32) -> bool {
        assert!(self.pending.replace((id, None)).is_none());
        true
    }
    fn end_node(&mut self, layer: usize, id: u32) -> bool {
        let (pending_id, image) = self.pending.take().unwrap();
        assert_eq!(id, pending_id);
        if let Some(path) = image {
            self.recorded_layer = Some(layer);
            self.retained.insert(id, path);
        } else {
            self.retained.remove(&id);
        }
        true
    }
    fn remove_node(&mut self, _: usize, id: u32) -> bool {
        self.retained.remove(&id);
        true
    }
}

fn args(properties: PropertiesInit) -> InstantiationArgs {
    InstantiationArgs {
        prototypical_common_properties: CommonPropertiesInit::Default,
        prototypical_properties: properties,
        handler_registry: None,
        children: None,
        component_template: None,
        component_settings: None,
        component_camera: None,
        template_node_identifier: None,
        template_node_type_id: None,
        template_node_selector_info: None,
        transition_config: Default::default(),
        properties_scope: PropertiesScopeInit::None,
    }
}

fn fixture(paths: &[&'static str]) -> (PaxEngine, Vec<Rc<ExpandedNode>>, RecordingRenderer) {
    let children = paths
        .iter()
        .map(|&path| {
            ImageInstance::instantiate(args(PropertiesInit::Factory(Box::new(move |_, node| {
                node.is_none().then(|| {
                    let image = Image::default();
                    image.source.set(ImageSource::Url(path.into()));
                    Rc::new(RefCell::new(image.to_pax_any()))
                })
            })))) as Rc<dyn InstanceNode>
        })
        .collect();
    let mut root_args = args(PropertiesInit::Factory(Box::new(|_, node| {
        node.is_none()
            .then(|| Rc::new(RefCell::new(PaxAny::Builtin(Default::default()))))
    })));
    root_args.component_template = Some(RefCell::new(children));
    #[cfg(not(feature = "designtime"))]
    let mut engine = PaxEngine::new_empty(
        (320.0, 240.0),
        Platform::Web,
        OS::Mac,
        Box::new(|| 0),
        Default::default(),
    );
    #[cfg(feature = "designtime")]
    let mut engine = PaxEngine::new_empty_with_designtime(
        (320.0, 240.0),
        Rc::new(RefCell::new(
            pax_designtime::DesigntimeManager::new_offline(pax_manifest::PaxManifest {
                components: Default::default(),
                main_component_type_id: Default::default(),
                type_table: Default::default(),
                assets_dirs: Vec::new(),
                engine_import_path: "pax_engine".into(),
            }),
        )),
        Platform::Web,
        OS::Mac,
        Box::new(|| 0),
        Default::default(),
    );
    let root = engine.mount_root_component(ComponentInstance::instantiate(root_args));
    engine.tick();
    let nodes = root.mounted_children.borrow().clone();
    let mut renderer = RecordingRenderer::default();
    // Tests create several engines in one process. Initialize each backend
    // explicitly rather than relying on the engine's process-wide layer-count cache.
    let layers = engine.runtime_context.layer_count.get();
    engine.runtime_context.resize_canvas_layers_to(layers);
    renderer.resize_layers_to(layers, engine.runtime_context.dirty_canvases.clone());
    engine.render(&mut renderer);
    assert!(renderer.retained.is_empty());
    assert!(!engine.runtime_context.has_canvas_render_work());
    (engine, nodes, renderer)
}

fn complete(engine: &PaxEngine, renderer: &mut RecordingRenderer, id: u32, path: &str) {
    complete_image_load(
        engine,
        renderer,
        &ImageDataArgs {
            id,
            path: path.into(),
            width: 1,
            height: 1,
        },
        &[255, 0, 0, 255],
    );
}

#[test]
fn delayed_image_load_wakes_an_idle_canvas_without_remounting() {
    let (mut engine, nodes, mut renderer) = fixture(&["first.png"]);
    let id = nodes[0].id;
    assert!(engine.runtime_context.is_canvas_node_dirty(&id));
    let flushes = renderer.flushes;
    // Reproduce the old completion path: populating the cache alone leaves
    // the canvas asleep, even though this mounted Image is still node-dirty.
    renderer.load_image("first.png", &[255, 0, 0, 255], 1, 1);
    engine.render(&mut renderer);
    assert!(renderer.retained.is_empty());
    assert_eq!(renderer.flushes, flushes);
    complete(&engine, &mut renderer, id.to_u32(), "first.png");
    assert!(renderer.image_loaded("first.png"));
    assert!(
        engine.runtime_context.has_canvas_render_work(),
        "decode completion must wake the clean layer"
    );
    engine.render(&mut renderer);
    assert_eq!(
        renderer.retained.get(&id.to_u32()).map(String::as_str),
        Some("first.png")
    );
    assert!(renderer.flushes > flushes);
    assert!(!engine.runtime_context.is_canvas_node_dirty(&id));
    assert!(!engine.runtime_context.has_canvas_render_work());
    let flushes = renderer.flushes;
    engine.render(&mut renderer);
    assert_eq!(
        renderer.flushes, flushes,
        "loaded images must settle back to idle"
    );
}

#[test]
fn cache_hits_wake_pending_images_but_leave_current_drawings_alone() {
    let (mut engine, nodes, mut renderer) = fixture(&["first.png"]);
    let id = nodes[0].id;
    let ids = [id.to_u32()];
    renderer.load_image("first.png", &[255, 0, 0, 255], 1, 1);

    // A peer decoded our URL after the first attempted draw. The node is
    // pending even though the layer has no work scheduled. A GPU recording
    // can already exist for that empty draw.
    renderer.recorded_layer = Some(nodes[0].occlusion.get().render_layer_id);
    renderer.retained.insert(id.to_u32(), String::new());
    assert!(engine.runtime_context.is_canvas_node_dirty(&id));
    assert!(!engine.runtime_context.has_canvas_render_work());
    wake_image_nodes(&engine, &ids, ImageUpdate::CacheHit(&mut renderer));
    assert!(engine.runtime_context.has_canvas_render_work());
    engine.render(&mut renderer);
    assert_eq!(renderer.retained[&id.to_u32()], "first.png");
    let flushes = renderer.flushes;

    // Delivery of the browser's cache-hit callback can follow that draw.
    wake_image_nodes(&engine, &ids, ImageUpdate::CacheHit(&mut renderer));
    assert!(!engine.runtime_context.is_canvas_node_dirty(&id));
    assert!(!engine.runtime_context.has_canvas_render_work());
    engine.render(&mut renderer);
    assert_eq!(renderer.flushes, flushes);

    // A new decode may replace the pixels at the same URL.
    complete(&engine, &mut renderer, id.to_u32(), "first.png");
    assert!(engine.runtime_context.is_canvas_node_dirty(&id));
    assert!(engine.runtime_context.has_canvas_render_work());
}

#[test]
fn a_cache_hit_needs_positive_evidence_on_the_current_layer() {
    for moved in [false, true] {
        let (mut engine, nodes, mut renderer) = fixture(&["first.png"]);
        let id = nodes[0].id.to_u32();
        complete(&engine, &mut renderer, id, "first.png");
        engine.render(&mut renderer);
        let layer = renderer.recorded_layer.unwrap() + usize::from(moved);
        if moved {
            engine
                .runtime_context
                .dirty_canvases
                .borrow_mut()
                .resize(layer + 1, false);
            nodes[0].occlusion.update(|o| o.render_layer_id = layer);
        } else {
            // A backend that cannot answer the drawing query returns None.
            renderer.recorded_layer = None;
        }
        assert!(!engine.runtime_context.is_canvas_node_dirty(&nodes[0].id));
        assert!(!engine.runtime_context.has_canvas_render_work());
        wake_image_nodes(&engine, &[id], ImageUpdate::CacheHit(&mut renderer));
        assert!(engine.runtime_context.is_canvas_node_dirty(&nodes[0].id));
        assert_eq!(engine.runtime_context.dirty_canvas_layers(), vec![layer]);
    }
}

#[test]
fn a_late_cache_hit_does_not_hide_a_different_pending_url() {
    let (mut engine, nodes, mut renderer) = fixture(&["a.png"]);
    let id = nodes[0].id.to_u32();
    complete(&engine, &mut renderer, id, "a.png");
    engine.render(&mut renderer);
    nodes[0].with_properties_unwrapped(|image: &mut Image| {
        image.source.set(ImageSource::Url("b.png".into()));
    });
    engine.tick();
    engine.render(&mut renderer);
    assert!(engine.runtime_context.is_canvas_node_dirty(&nodes[0].id));
    assert!(!renderer.retained.contains_key(&id));

    // A late hit for A never supplies B's pixels.
    wake_image_nodes(&engine, &[id], ImageUpdate::CacheHit(&mut renderer));
    engine.render(&mut renderer);
    assert!(engine.runtime_context.is_canvas_node_dirty(&nodes[0].id));
    assert!(!renderer.retained.contains_key(&id));
    renderer.load_image("b.png", &[0, 255, 0, 255], 1, 1);
    wake_image_nodes(&engine, &[id], ImageUpdate::CacheHit(&mut renderer));
    engine.render(&mut renderer);
    assert_eq!(renderer.retained[&id], "b.png");
}

#[test]
fn cached_image_with_no_drawing_still_wakes_a_culled_consumer() {
    let (mut engine, nodes, mut renderer) = fixture(&["first.png"]);
    let id = nodes[0].id;
    // A clean skip outside the current surfaces leaves no drawing to replay.
    engine.runtime_context.clear_canvas_node_dirty(&id);
    renderer.load_image("first.png", &[255, 0, 0, 255], 1, 1);
    wake_image_nodes(
        &engine,
        &[id.to_u32()],
        ImageUpdate::CacheHit(&mut renderer),
    );
    assert!(engine.runtime_context.is_canvas_node_dirty(&id));
    engine.render(&mut renderer);
    assert_eq!(renderer.retained[&id.to_u32()], "first.png");
}

#[test]
fn completion_invalidates_only_its_live_requesting_node_and_current_layer() {
    let (engine, nodes, mut renderer) = fixture(&["shared.png", "other.png"]);
    for node in &nodes {
        engine.runtime_context.clear_canvas_node_dirty(&node.id);
    }
    engine
        .runtime_context
        .dirty_canvases
        .borrow_mut()
        .resize(3, false);
    nodes[0]
        .occlusion
        .update(|occlusion| occlusion.render_layer_id = 2);
    complete(&engine, &mut renderer, nodes[0].id.to_u32(), "shared.png");
    assert_eq!(
        engine.runtime_context.dirty_canvas_node_ids(),
        vec![nodes[0].id]
    );
    assert_eq!(engine.runtime_context.dirty_canvas_layers(), vec![2]);
}

#[test]
fn concurrent_requests_for_one_source_each_receive_completion() {
    let (mut engine, nodes, mut renderer) = fixture(&["shared.png", "shared.png"]);
    renderer.load_image("shared.png", &[255, 0, 0, 255], 1, 1);
    wake_image_nodes(
        &engine,
        &nodes
            .iter()
            .map(|node| node.id.to_u32())
            .collect::<Vec<_>>(),
        ImageUpdate::CacheHit(&mut renderer),
    );
    engine.render(&mut renderer);
    for node in &nodes {
        assert_eq!(
            renderer.retained.get(&node.id.to_u32()).map(String::as_str),
            Some("shared.png")
        );
    }
}

#[test]
fn late_completion_after_unmount_keeps_the_cache_without_scheduling_stale_nodes() {
    let (mut engine, nodes, mut renderer) = fixture(&["old.png"]);
    // Model the parent's control-flow removal, not an unmounted child left in
    // the render tree with its property scope already torn down.
    let root = engine.root_expanded_node.as_ref().unwrap();
    root.children.set(Vec::new());
    root.mounted_children.borrow_mut().clear();
    nodes[0].clone().recurse_unmount(&engine.runtime_context);
    engine.render(&mut renderer);
    assert!(engine.get_expanded_node(nodes[0].id).is_none());
    let dirty_nodes = engine.runtime_context.dirty_canvas_node_ids();
    complete(&engine, &mut renderer, nodes[0].id.to_u32(), "old.png");
    assert!(renderer.image_loaded("old.png"));
    assert!(!engine.runtime_context.has_canvas_render_work());
    assert_eq!(engine.runtime_context.dirty_canvas_node_ids(), dirty_nodes);
}

#[test]
fn a_decode_without_live_consumers_keeps_the_ready_row_grant() {
    use crate::{LoaderBinding, LoaderRepaintWindow};
    use std::time::Duration;
    let (engine, nodes, _) = fixture(&["old.png", "current.png"]);
    let gone = nodes[0].id.to_u32();
    nodes[0].clone().recurse_unmount(&engine.runtime_context);
    assert!(engine.get_expanded_node(nodes[0].id).is_none());

    let began = web_time::Instant::now();
    let mut window = LoaderRepaintWindow {
        began,
        duration_ms: 450.,
        max_pixels: 2048,
        binding: LoaderBinding::Ready,
        exiting: false,
    };
    let now = began + Duration::from_millis(310);
    // A changed URL can remove the last ID before the decode completes.
    wake_decoded_images(&engine, &[], Some(&mut window));
    assert!(window.grant(now, false).is_some());
    wake_decoded_images(&engine, &[gone], Some(&mut window));
    assert!(window.grant(now, false).is_some());
    wake_decoded_images(&engine, &[gone, nodes[1].id.to_u32()], Some(&mut window));
    assert!(window.grant(now, false).is_none());
    assert!(engine.runtime_context.has_canvas_render_work());
}

#[test]
fn out_of_order_completions_render_the_current_source() {
    let (mut engine, nodes, mut renderer) = fixture(&["old.png"]);
    nodes[0].with_properties_unwrapped(|image: &mut Image| {
        image.source.set(ImageSource::Url("new.png".into()));
    });
    engine.tick();
    engine.render(&mut renderer);
    complete(&engine, &mut renderer, nodes[0].id.to_u32(), "old.png");
    engine.render(&mut renderer);
    assert!(
        renderer.retained.is_empty(),
        "a stale response must not change the current source"
    );
    complete(&engine, &mut renderer, nodes[0].id.to_u32(), "new.png");
    engine.render(&mut renderer);
    assert_eq!(
        renderer
            .retained
            .get(&nodes[0].id.to_u32())
            .map(String::as_str),
        Some("new.png")
    );
}
