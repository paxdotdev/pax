//! Real Metal resource/replay regression. Run with `cargo test -p pax-runtime incremental_tiles -- --ignored`.
use super::*;
use crate::engine::layer_surface::LayerSurfaceSize;
use objc2::{
    msg_send,
    runtime::{AnyClass, AnyObject},
};
use pax_gpu::render_backend::{RenderBackend, RenderConfig};

#[link(name = "QuartzCore", kind = "framework")]
extern "C" {}
struct MetalLayer(*mut AnyObject);
impl MetalLayer {
    fn new() -> Self {
        Self(unsafe { msg_send![AnyClass::get(c"CAMetalLayer").unwrap(), new] })
    }
}
impl Drop for MetalLayer {
    fn drop(&mut self) {
        unsafe {
            let _: () = msg_send![self.0, release];
        }
    }
}

fn entry(key: &str, generation: &str, x: f32) -> LayerSurfaceEntry {
    LayerSurfaceEntry {
        key: key.into(),
        host_signature: generation.into(),
        origin_x: x,
        origin_y: 0.0,
        replay_priority: 0,
        surface: LayerSurfaceSize {
            logical_width: 32.0,
            logical_height: 32.0,
            surface_width: 32,
            surface_height: 32,
            dpr: [1.0, 1.0],
        },
    }
}

fn with_target<T>(renderer: &mut PaxGpuRenderer, f: impl FnOnce(&mut LayerTarget) -> T) -> T {
    let mut states = renderer.backends.borrow_mut();
    let RenderLayerState::Ready((target, _)) = &mut states[0] else {
        panic!("ready layer lost")
    };
    f(target)
}

struct ScratchTile {
    renderer: PaxGpuRenderer,
    layout: Rc<RefCell<LayerSurfaceLayout>>,
    borrowed: Rc<Cell<Option<bool>>>,
    // Drop the renderer before releasing the CAMetalLayer backing its surface.
    _native: MetalLayer,
}

fn scratch_tile(initially_borrowed: bool) -> ScratchTile {
    let native = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            native.0.cast(),
            RenderConfig::new(true, 32, 32, [1., 1.]),
        )
    })
    .expect("Metal backend");
    let tile = LayerRenderer::new(
        "a".into(),
        "lease1".into(),
        WgpuRenderer::new(backend),
        0.,
        0.,
        32.,
        32.,
        32,
        32,
        [1., 1.],
    );
    let layout = Rc::new(RefCell::new(LayerSurfaceLayout {
        surfaces: vec![entry("a", "lease1", 0.)],
        active: true,
    }));
    layout.borrow_mut().surfaces[0].replay_priority = 5;
    let borrowed = Rc::new(Cell::new(Some(initially_borrowed)));
    let policy = Rc::clone(&borrowed);
    let mut renderer = PaxGpuRenderer::new(|_, _| unreachable!("prebuilt target"))
        .with_borrowed_surface_scratch_policy(move |_, _| policy.get());
    let provider = Rc::clone(&layout);
    renderer
        .backends
        .borrow_mut()
        .push(RenderLayerState::Ready((
            LayerTarget::new(vec![tile], true),
            Box::pin(move || provider.borrow().clone()),
        )));
    renderer.refresh_layers(&[0]);
    ScratchTile {
        renderer,
        layout,
        borrowed,
        _native: native,
    }
}

fn record_scratch_tile(renderer: &mut PaxGpuRenderer, color: pax_runtime_api::Color) {
    if renderer.replay_region_bounds(0).is_some() {
        renderer.prepare_canvas_replay(0, &[1]);
    }
    let bounds = Rect::new(1., 1., 31., 31.);
    assert!(renderer.begin_node_with_bounds(0, 1, 0, bounds, 0));
    renderer.fill(
        0,
        bounds.to_path(0.1),
        &pax_runtime_api::Paint::Solid(color),
    );
    renderer.end_node(0, 1);
}

fn assert_scratch_pixel(tile: &mut LayerRenderer, id: u32, expected: [u8; 4], context: &str) {
    let mut pixels = tile.renderer.take_screenshot_capture(id);
    for _ in 0..100 {
        if pixels.is_some() {
            break;
        }
        // Empty submissions service Metal's asynchronous readback callback.
        std::thread::sleep(std::time::Duration::from_millis(2));
        tile.renderer.clear();
        tile.renderer.flush();
        pixels = tile.renderer.take_screenshot_capture(id);
    }
    let pixels = pixels.expect(context);
    let center = (16 * 32 + 16) * 4;
    assert_eq!(&pixels.rgba[center..center + 4], &expected, "{context}");
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn initial_scratch_release_preserves_the_first_frame_and_funds_redraws() {
    let mut fixture = scratch_tile(false);
    let renderer = &mut fixture.renderer;
    let dirty = Rc::new(RefCell::new(vec![true]));
    fixture.layout.borrow_mut().surfaces[0].replay_priority = 0;
    with_target(renderer, |t| t.renderers[0].release_initial_scratch(false));
    renderer.refresh_layers(&[0]);
    assert!(renderer.begin_render_turn(1, 0));
    renderer.clear(0);
    record_scratch_tile(renderer, pax_runtime_api::Color::WHITE);
    with_target(renderer, |t| {
        t.renderers[0].renderer.request_screenshot_capture(71)
    });
    renderer.flush(0, Rc::clone(&dirty));
    let first = with_target(renderer, |t| {
        let tile = &t.renderers[0];
        assert!(tile.renderer.surface_scratch_bytes() > 0);
        assert!(tile.publication_revision() > 0);
        tile.publication_revision()
    });
    renderer.end_render_turn();
    with_target(renderer, |t| {
        let tile = &mut t.renderers[0];
        assert_eq!(tile.renderer.surface_scratch_bytes(), 0);
        assert_eq!(tile.publication_revision(), first);
        assert_scratch_pixel(tile, 71, [255, 255, 255, 255], "initial release");
    });
    renderer.refresh_layers(&[0]);
    assert!(renderer.begin_render_turn(2, 0));
    record_scratch_tile(renderer, pax_runtime_api::Color::BLACK);
    with_target(renderer, |t| {
        t.renderers[0].renderer.request_screenshot_capture(72)
    });
    renderer.flush(0, dirty);
    renderer.end_render_turn();
    with_target(renderer, |t| {
        let tile = &mut t.renderers[0];
        assert!(tile.renderer.surface_scratch_bytes() > 0);
        assert!(tile.publication_revision() > first);
        assert_scratch_pixel(tile, 72, [0, 0, 0, 255], "funded redraw");
    });
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn warm_scratch_release_observes_promotion_after_a_clear() {
    for promote in [false, true] {
        let mut fixture = scratch_tile(false);
        let renderer = &mut fixture.renderer;
        let dirty = Rc::new(RefCell::new(vec![true]));
        with_target(renderer, |t| t.renderers[0].release_initial_scratch(true));
        renderer.clear(0);
        renderer.prepare_canvas_replay(0, &[]);
        renderer.flush(0, Rc::clone(&dirty));
        assert!(renderer.begin_render_turn(1, 0));
        renderer.end_render_turn();
        with_target(renderer, |t| {
            let tile = &t.renderers[0];
            assert!(tile.publication_ready);
            assert_eq!(tile.renderer.surface_scratch_bytes(), 0);
        });
        if promote {
            fixture.layout.borrow_mut().surfaces[0].replay_priority = 0;
        }
        renderer.refresh_layers(&[0]);
        for (frame, color) in [
            (2, pax_runtime_api::Color::WHITE),
            (3, pax_runtime_api::Color::BLACK),
        ] {
            assert!(renderer.begin_render_turn(frame, 0));
            record_scratch_tile(renderer, color);
            renderer.flush(0, Rc::clone(&dirty));
            renderer.end_render_turn();
            with_target(renderer, |t| {
                let tile = &t.renderers[0];
                assert_eq!(
                    tile.renderer.surface_scratch_bytes() > 0,
                    promote || frame == 3
                );
            });
        }
    }
}

fn cleared_scratch_pair(second: &MetalLayer) -> ScratchTile {
    let mut fixture = scratch_tile(false);
    let renderer = &mut fixture.renderer;
    let dirty = Rc::new(RefCell::new(vec![true]));
    let shared = with_target(renderer, |t| t.renderers[0].renderer.shared_gpu_context());
    let (backend, _) = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer_with_context(
            second.0.cast(),
            RenderConfig::new(true, 32, 32, [1., 1.]),
            Some(shared),
        )
    })
    .expect("Metal backend");
    let mut gpu = WgpuRenderer::new(backend);
    gpu.set_surface_transform(Transform2D::translation(-32., 0.));
    let mut right = entry("b", "lease2", 32.);
    right.replay_priority = 6;
    with_target(renderer, |t| {
        t.renderers.push(LayerRenderer::new(
            right.key.clone(),
            right.host_signature.clone(),
            gpu,
            32.,
            0.,
            32.,
            32.,
            32,
            32,
            [1., 1.],
        ));
    });
    fixture.layout.borrow_mut().surfaces.push(right);
    renderer.refresh_layers(&[0]);
    assert!(renderer.begin_render_turn(1, 1));
    // The two warm ranks have separate first-draw turns.
    for _ in 0..2 {
        renderer.clear(0);
        renderer.prepare_canvas_replay(0, &[]);
        renderer.flush(0, Rc::clone(&dirty));
        if renderer.replay_region_bounds(0).is_none() {
            break;
        }
    }
    with_target(renderer, |target| {
        for tile in &target.renderers {
            assert!(
                tile.publication_revision() > 0,
                "first draw for {}",
                tile.key
            );
        }
    });
    renderer.end_render_turn();
    fixture
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn initial_row_repaint_requires_a_settled_warm_tile_at_its_submitted_origin() {
    let second = MetalLayer::new();
    let mut fixture = cleared_scratch_pair(&second);
    let renderer = &mut fixture.renderer;
    assert!(renderer.begin_render_turn(1, 2));
    let one_tile = 32 * 32;
    fixture.layout.borrow_mut().surfaces[1].replay_priority = 0;
    assert!(!renderer.submit_initial_row_repaint(one_tile));
    record_scratch_tile(renderer, pax_runtime_api::Color::WHITE);
    renderer.retain_layer_submission(0, Rc::new(RefCell::new(vec![true])));
    fixture.layout.borrow_mut().surfaces[0].replay_priority = 1;
    assert!(!renderer.submit_initial_row_repaint(one_tile));
    fixture.layout.borrow_mut().surfaces[0].replay_priority = 5;
    fixture.layout.borrow_mut().surfaces[0].origin_x = 2.;
    assert!(!renderer.submit_initial_row_repaint(one_tile));
    fixture.layout.borrow_mut().surfaces[0].origin_x = 0.;
    assert!(!renderer.submit_initial_row_repaint(one_tile - 1));
    with_target(renderer, |t| {
        t.renderers[0].renderer.request_screenshot_capture(92);
    });
    assert!(renderer.submit_initial_row_repaint(one_tile));
    assert!(!renderer.submit_initial_row_repaint(one_tile));
    renderer.end_render_turn();
    with_target(renderer, |t| {
        let tile = &mut t.renderers[0];
        assert!(!tile.deferred_submission && !tile.renderer.pending_after_clear());
        assert_scratch_pixel(tile, 92, [255; 4], "warm tile after a clear");
    });
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn loader_image_repaint_requires_a_live_new_binding_on_a_settled_neighbor() {
    let second = MetalLayer::new();
    let mut fixture = cleared_scratch_pair(&second);
    let renderer = &mut fixture.renderer;
    let layout = &fixture.layout;
    let dirty = Rc::new(RefCell::new(vec![true]));
    let pixels = 32 * 32;
    let draw = |renderer: &mut PaxGpuRenderer, id, path: &str, opacity| {
        let bounds = Rect::new(1., 1., 31., 31.);
        assert!(renderer.begin_node_with_bounds(0, id, 0, bounds, 0));
        renderer.draw_image_with_opacity(0, path, bounds, opacity);
        renderer.end_node(0, id);
    };
    assert!(renderer.begin_render_turn(1, 2));
    layout.borrow_mut().surfaces[1].replay_priority = 0;
    renderer.load_image("poster", &[0, 0, 255, 255], 1, 1);
    draw(renderer, 1, "poster", 1.);
    renderer.flush(0, Rc::clone(&dirty));

    draw(renderer, 1, "poster", 0.5);
    renderer.retain_layer_submission(0, Rc::clone(&dirty));
    assert!(!renderer.submit_loader_image_repaint(pixels));
    renderer.load_image("badge", &[255; 4], 1, 1);
    draw(renderer, 2, "badge", 1.);
    assert!(renderer.remove_node(0, 2));
    renderer.retain_layer_submission(0, Rc::clone(&dirty));
    // The pending poster edit must not inherit the removed badge’s new binding.
    assert!(!renderer.submit_loader_image_repaint(pixels));

    renderer.load_image("poster", &[255, 0, 0, 255], 1, 1);
    draw(renderer, 1, "poster", 1.);
    renderer.retain_layer_submission(0, dirty);
    assert!(!renderer.submit_initial_row_repaint(pixels));
    layout.borrow_mut().surfaces[1].replay_priority = 6;
    assert!(!renderer.submit_loader_image_repaint(pixels));
    layout.borrow_mut().surfaces[1].replay_priority = 0;
    for rank in [0, 1, i32::MAX] {
        layout.borrow_mut().surfaces[0].replay_priority = rank;
        assert!(!renderer.submit_loader_image_repaint(pixels));
    }
    layout.borrow_mut().surfaces[0].replay_priority = 5;
    layout.borrow_mut().surfaces[0].host_signature = "other".into();
    assert!(!renderer.submit_loader_image_repaint(pixels));
    layout.borrow_mut().surfaces[0].host_signature = "lease1".into();
    layout.borrow_mut().surfaces[0].origin_x = 1.;
    assert!(!renderer.submit_loader_image_repaint(pixels));
    layout.borrow_mut().surfaces[0].origin_x = 0.;
    assert!(!renderer.submit_loader_image_repaint(pixels - 1));
    with_target(renderer, |t| {
        t.renderers[0].renderer.request_screenshot_capture(93);
    });
    assert!(renderer.submit_loader_image_repaint(pixels));
    assert!(!renderer.submit_loader_image_repaint(pixels));
    renderer.end_render_turn();
    with_target(renderer, |t| {
        let tile = &mut t.renderers[0];
        assert!(!tile.deferred_submission && !tile.renderer.pending_image_repaint());
        assert_scratch_pixel(tile, 93, [255, 0, 0, 255], "replacement poster");
    });
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn first_loader_row_shares_the_pixel_limit_and_reserves_later_turns_for_clears() {
    check_first_loader_row(true, 1);
    check_first_loader_row(false, 1);
    check_first_loader_row(false, 2);
}

fn check_first_loader_row(image_nearer: bool, tile_limit: u64) {
    let second = MetalLayer::new();
    let mut fixture = cleared_scratch_pair(&second);
    fixture.renderer = fixture.renderer.with_first_loader_row_images(true);
    let renderer = &mut fixture.renderer;
    let dirty = Rc::new(RefCell::new(vec![true]));
    let pixels = 32 * 32;
    let draw = |renderer: &mut PaxGpuRenderer, path: &str, color: &[u8]| {
        let left = Rect::new(1., 1., 31., 31.);
        renderer.load_image(path, color, 1, 1);
        assert!(renderer.begin_node_with_bounds(0, 1, 0, left, 0));
        renderer.draw_image_with_opacity(0, path, left, 1.);
        renderer.end_node(0, 1);
    };
    assert!(renderer.begin_render_turn(1, 2));
    draw(renderer, "placeholder", &[0, 0, 255, 255]);
    renderer.flush(0, Rc::clone(&dirty));

    // The left tile already has content. The other half is still clear.
    draw(renderer, "cover", &[255, 0, 0, 255]);
    let right = Rect::new(33., 1., 63., 31.);
    assert!(renderer.begin_node_with_bounds(0, 2, 0, right, 0));
    renderer.fill(
        0,
        right.to_path(0.1),
        &pax_runtime_api::Paint::Solid(pax_runtime_api::Color::WHITE),
    );
    renderer.end_node(0, 2);
    renderer.retain_layer_submission(0, Rc::clone(&dirty));
    assert!(
        !renderer.submit_initial_row_repaint(pixels),
        "no visible sibling"
    );
    fixture
        .layout
        .borrow_mut()
        .surfaces
        .push(entry("above", "lease3", 64.));
    assert!(!renderer.submit_initial_row_repaint(pixels - 1));
    with_target(renderer, |t| {
        assert!(t.renderers[0].renderer.pending_image_repaint());
        assert!(!t.renderers[0].renderer.pending_after_clear());
        assert!(t.renderers[1].renderer.pending_after_clear());
    });
    if !image_nearer {
        fixture.layout.borrow_mut().surfaces[0].replay_priority = 7;
        assert!(renderer.submit_initial_row_repaint(tile_limit * pixels));
        with_target(renderer, |t| {
            assert_eq!(t.renderers[0].deferred_submission, tile_limit == 1);
            assert!(!t.renderers[1].deferred_submission);
        });
        assert!(!renderer.submit_initial_row_repaint(pixels));
        assert_eq!(renderer.submit_deferred_surface(false), tile_limit == 1);
        renderer.end_render_turn();
        return;
    }
    assert!(renderer.submit_initial_row_repaint(pixels));
    with_target(renderer, |t| {
        assert!(!t.renderers[0].deferred_submission);
        assert!(t.renderers[1].deferred_submission);
    });
    renderer.end_render_turn();

    // A later image version stays dirty until its own ordinary submission.
    assert!(renderer.begin_render_turn(1, 3));
    draw(renderer, "cover", &[0, 255, 0, 255]);
    renderer.retain_layer_submission(0, dirty);
    assert!(renderer.submit_initial_row_repaint(pixels));
    assert!(!renderer.submit_initial_row_repaint(pixels));
    with_target(renderer, |t| {
        assert!(t.renderers[0].deferred_submission);
        assert!(t.renderers[0].renderer.pending_image_repaint());
        assert!(!t.renderers[1].deferred_submission);
        t.renderers[0].renderer.request_screenshot_capture(95);
    });
    assert!(renderer.submit_deferred_surface(false));
    renderer.end_render_turn();
    with_target(renderer, |t| {
        assert_scratch_pixel(&mut t.renderers[0], 95, [0, 255, 0, 255], "later cover");
    });
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn loader_image_row_rechecks_each_binding_and_the_combined_budget() {
    let second = MetalLayer::new();
    let mut fixture = cleared_scratch_pair(&second);
    let renderer = &mut fixture.renderer;
    let dirty = Rc::new(RefCell::new(vec![true]));
    let pair = 2 * 32 * 32;
    assert!(renderer.begin_render_turn(1, 2));
    let draw = |renderer: &mut PaxGpuRenderer, color: &[u8]| {
        let bounds = Rect::new(1., 1., 63., 31.);
        renderer.load_image("spread", color, 1, 1);
        assert!(renderer.begin_node_with_bounds(0, 1, 0, bounds, 0));
        renderer.draw_image_with_opacity(0, "spread", bounds, 1.);
        renderer.end_node(0, 1);
        renderer.retain_layer_submission(0, Rc::clone(&dirty));
    };
    draw(renderer, &[0, 0, 255, 255]);
    assert!(
        !renderer.submit_loader_image_row(pair),
        "no visible sibling"
    );
    fixture
        .layout
        .borrow_mut()
        .surfaces
        .push(entry("above", "lease3", 64.));
    assert!(renderer.submit_initial_row_repaint(pair));

    draw(renderer, &[255, 0, 0, 255]);
    assert!(!renderer.submit_initial_row_repaint(pair));
    assert!(renderer.submit_loader_image_row(pair - 1));
    assert!(
        renderer.submit_loader_image_repaint(pair),
        "one half remains"
    );
    assert!(!renderer.submit_loader_image_row(pair));

    draw(renderer, &[0, 255, 0, 255]);
    fixture.layout.borrow_mut().surfaces[1].origin_x += 1.;
    assert!(renderer.submit_loader_image_row(pair));
    assert!(!renderer.submit_loader_image_row(pair));
    fixture.layout.borrow_mut().surfaces[1].origin_x -= 1.;
    assert!(renderer.submit_loader_image_row(pair), "recheck placement");

    draw(renderer, &[255; 4]);
    with_target(renderer, |t| {
        for tile in &mut t.renderers {
            tile.renderer.request_screenshot_capture(94);
        }
    });
    assert!(renderer.submit_loader_image_row(pair));
    assert!(!renderer.submit_loader_image_row(pair));
    renderer.end_render_turn();
    with_target(renderer, |t| {
        for tile in &mut t.renderers {
            assert!(!tile.deferred_submission && !tile.renderer.pending_image_repaint());
            assert_scratch_pixel(tile, 94, [255; 4], "new bindings across a row");
        }
    });

    // A separate edit on the same row cannot borrow its neighbor's grant.
    assert!(renderer.begin_render_turn(1, 3));
    let left = Rect::new(1., 1., 31., 31.);
    let right = Rect::new(33., 1., 63., 31.);
    renderer.load_image("badge", &[255, 0, 0, 255], 1, 1);
    assert!(renderer.begin_node_with_bounds(0, 2, 1, left, 0));
    renderer.draw_image_with_opacity(0, "badge", left, 1.);
    renderer.end_node(0, 2);
    assert!(renderer.begin_node_with_bounds(0, 3, 1, right, 0));
    renderer.fill(
        0,
        right.to_path(0.1),
        &pax_runtime_api::Paint::Solid(pax_runtime_api::Color::BLACK),
    );
    renderer.end_node(0, 3);
    renderer.retain_layer_submission(0, dirty);
    assert!(renderer.submit_loader_image_row(pair));
    assert!(!renderer.submit_loader_image_row(pair));
    with_target(renderer, |t| {
        assert!(!t.renderers[0].deferred_submission);
        assert!(t.renderers[1].deferred_submission);
    });
    assert!(renderer.submit_deferred_surface(false));
    renderer.end_render_turn();
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn initial_row_repaint_preserves_the_pixel_limit_and_repairs_both_halves() {
    let second = MetalLayer::new();
    let mut fixture = cleared_scratch_pair(&second);
    let renderer = &mut fixture.renderer;
    let dirty = Rc::new(RefCell::new(vec![true]));
    assert!(renderer.begin_render_turn(1, 2));
    let bounds = Rect::new(1., 1., 63., 31.);
    assert!(renderer.begin_node_with_bounds(0, 1, 0, bounds, 0));
    renderer.fill(
        0,
        bounds.to_path(0.1),
        &pax_runtime_api::Paint::Solid(pax_runtime_api::Color::WHITE),
    );
    renderer.end_node(0, 1);
    renderer.retain_layer_submission(0, dirty);
    let pair = 2 * 32 * 32;
    assert!(
        !renderer.submit_initial_row_repaint(pair),
        "no visible sibling"
    );
    fixture
        .layout
        .borrow_mut()
        .surfaces
        .push(entry("above", "lease3", 64.));
    assert!(!renderer.submit_initial_row_repaint(1023));
    with_target(renderer, |t| {
        for tile in &mut t.renderers {
            assert!(tile.deferred_submission, "retained {}", tile.key);
            assert!(
                tile.renderer.pending_after_clear(),
                "ink after clear {}",
                tile.key
            );
            tile.renderer.request_screenshot_capture(91);
        }
    });
    assert!(renderer.submit_initial_row_repaint(pair));
    assert!(!renderer.submit_initial_row_repaint(pair));
    renderer.end_render_turn();
    with_target(renderer, |t| {
        for tile in &mut t.renderers {
            assert!(!tile.deferred_submission && !tile.renderer.pending_after_clear());
            assert_scratch_pixel(tile, 91, [255; 4], "complete initial row");
        }
    });
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn resumable_tile_submissions_keep_the_first_draw_separate_from_visible_repairs() {
    let second = MetalLayer::new();
    let mut fixture = cleared_scratch_pair(&second);
    fixture.renderer = fixture
        .renderer
        .with_surface_content_preparation()
        .with_resumable_tile_submissions(true);
    let renderer = &mut fixture.renderer;
    let dirty = Rc::new(RefCell::new(vec![true]));
    // The second tile needs a first draw at a new origin. The first is
    // already visible and needs an edit from the same logical layer.
    {
        let mut layout = fixture.layout.borrow_mut();
        layout.surfaces[0].replay_priority = 0;
        layout.surfaces[1].replay_priority = 1;
        layout.surfaces[1].origin_x = 64.;
    }
    renderer.refresh_layers(&[0]);
    assert!(renderer.begin_render_turn(1, 2));
    assert_eq!(renderer.take_settled_surface_replays().len(), 1);
    assert_eq!(renderer.targeted_replay_scope(0), Some(vec![1]));
    let bounds = Rect::new(1., 1., 95., 31.);
    assert!(renderer.begin_node_with_bounds(0, 1, 0, bounds, 0));
    renderer.fill(
        0,
        bounds.to_path(0.1),
        &pax_runtime_api::Paint::Solid(pax_runtime_api::Color::WHITE),
    );
    renderer.end_node(0, 1);
    renderer.flush_visible_first(0, Rc::clone(&dirty));
    assert!(renderer.flushed_surfaces.borrow().is_empty());
    assert!(!renderer.visible_submissions_drained());
    assert!(renderer.prepare_settled_surface_replay(0, &[1]));
    renderer.flush(0, dirty);
    assert_eq!(renderer.flushed_surfaces.borrow().len(), 1);
    assert_eq!(renderer.flushed_surfaces.borrow()[0].1, 1);
    assert!(!renderer.ordinary_surface_work_drained());
    renderer.end_render_turn();

    // Recheck the actual view on resumption. The first tile remains owed
    // across a demotion and promotion and needs no second traversal.
    fixture.layout.borrow_mut().surfaces[0].replay_priority = 3;
    assert!(renderer.begin_render_turn(1, 2));
    assert!(!renderer.submit_deferred_surface(true));
    fixture.layout.borrow_mut().surfaces[0].replay_priority = 0;
    with_target(renderer, |t| {
        t.renderers[0].renderer.request_screenshot_capture(80)
    });
    assert!(renderer.submit_deferred_surface(true));
    assert_eq!(renderer.flushed_surfaces.borrow()[0].1, 0);
    assert!(!renderer.submit_deferred_surface(false));
    assert!(renderer.ordinary_surface_work_drained());
    renderer.end_render_turn();
    with_target(renderer, |t| {
        assert_scratch_pixel(&mut t.renderers[0], 80, [255; 4], "resumed repair");
    });
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn moving_artwork_crosses_a_recent_tile_edge_without_changing_coverage() {
    let second = MetalLayer::new();
    let mut fixture = cleared_scratch_pair(&second);
    let renderer = &mut fixture.renderer;
    renderer.prepare_surface_content = true;
    for surface in &mut fixture.layout.borrow_mut().surfaces {
        surface.replay_priority = 0;
    }
    renderer.refresh_layers(&[0]);
    with_target(renderer, |t| {
        for tile in &mut t.renderers {
            tile.track_neighbor_repaints(true);
        }
    });
    let bounds = Rect::new(1., 1., 63., 31.);
    let draw = |renderer: &mut PaxGpuRenderer, frame, color| {
        let dirty = Rc::new(RefCell::new(vec![true]));
        assert!(renderer.begin_render_turn(1, frame));
        assert!(renderer.begin_node_with_bounds(0, 1, 0, bounds, 0));
        renderer.fill(
            0,
            bounds.to_path(0.1),
            &pax_runtime_api::Paint::Solid(color),
        );
        renderer.end_node(0, 1);
        renderer.flush_visible_first(0, dirty);
        renderer.end_render_turn();
        renderer.flushed_surfaces.borrow().len()
    };
    assert_eq!(draw(renderer, 2, pax_runtime_api::Color::WHITE), 2);
    fixture.layout.borrow_mut().surfaces[1].replay_priority = 5;
    renderer.refresh_layers(&[0]);
    renderer.allow_scroll_edge(true);
    assert_eq!(draw(renderer, 3, pax_runtime_api::Color::BLACK), 2);
    assert_eq!(
        draw(renderer, 3, pax_runtime_api::Color::WHITE),
        1,
        "one extra tile per sample"
    );
    renderer.allow_scroll_edge(false);
    assert_eq!(draw(renderer, 4, pax_runtime_api::Color::BLACK), 1);
    renderer.allow_scroll_edge(true);
    with_target(renderer, |t| {
        t.renderers[1].scratch_residency = ScratchResidency::Released;
    });
    assert_eq!(
        draw(renderer, 5, pax_runtime_api::Color::WHITE),
        1,
        "a demoted tile cannot reacquire scratch"
    );
    with_target(renderer, |t| {
        t.renderers[1].scratch_residency = ScratchResidency::Funded;
    });
    assert_eq!(
        draw(renderer, 40, pax_runtime_api::Color::BLACK),
        1,
        "no ongoing redraw grant"
    );
    assert_eq!(fixture.layout.borrow().surfaces[1].replay_priority, 5);
}

#[test]
fn neighbor_repaint_requires_growth_before_first_exposure() {
    let mut history = ReturnRepaint {
        policy: RepaintPolicy::NearbyChanges,
        ..Default::default()
    };
    history.submitted(1);
    history.last_edit = Some(3);
    assert!(!history.ready(4, 2), "still changing");
    assert!(!history.ready(5, 1), "no new content");
    assert!(history.ready(5, 2));
    history.on_layout(true, false);
    history.on_layout(false, false);
    assert!(
        history.ready(5, 1),
        "a moved drawing can keep the same node count"
    );
    history.submitted(2);
    history.last_edit = Some(6);
    assert!(history.ready(6, 1), "removal after an offscreen repaint");
    history.on_layout(false, true);
    assert!(!history.ready(8, 2), "different backing");
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn neighbor_repaint_finishes_the_first_image_before_another_animation_update() {
    let second = MetalLayer::new();
    let mut fixture = cleared_scratch_pair(&second);
    let renderer = &mut fixture.renderer;
    let dirty = Rc::new(RefCell::new(vec![true]));
    fixture.layout.borrow_mut().surfaces[0].replay_priority = 0;
    renderer.refresh_layers(&[0]);
    with_target(renderer, |t| {
        t.renderers[0].track_neighbor_repaints(true);
        t.renderers[1].track_neighbor_repaints(false);
    });
    assert!(renderer.begin_render_turn(1, 2));
    record_scratch_tile(renderer, pax_runtime_api::Color::WHITE);
    renderer.flush_visible_first(0, Rc::clone(&dirty));
    renderer.end_render_turn();

    fixture.layout.borrow_mut().surfaces[0].replay_priority = 5;
    renderer.refresh_layers(&[0]);
    assert!(renderer.begin_render_turn(1, 3));
    let bounds = Rect::new(4., 4., 61., 29.);
    assert!(renderer.begin_node_with_bounds(0, 2, 1, bounds, 0));
    renderer.fill(
        0,
        bounds.to_path(0.1),
        &pax_runtime_api::Paint::Solid(pax_runtime_api::Color::BLACK),
    );
    renderer.end_node(0, 2);
    renderer.retain_layer_submission(0, dirty);
    renderer.end_render_turn();

    let layout = &fixture.layout;
    layout
        .borrow_mut()
        .surfaces
        .push(entry("above", "lease3", 64.));
    assert!(renderer.begin_render_turn(1, 5));
    let choice = |renderer: &PaxGpuRenderer| {
        renderer.next_deferred_surface(&renderer.backends.borrow(), DeferredSelection::Return)
    };
    layout.borrow_mut().surfaces[1].origin_x += 1.;
    assert_eq!(choice(renderer), Some((0, 0)), "moved backing");
    layout.borrow_mut().surfaces[1].origin_x -= 1.;
    assert_eq!(choice(renderer), Some((0, 1)), "clear before animation");
    assert!(renderer.submit_return_repaint());
    assert_eq!(choice(renderer), Some((0, 0)), "nearer edit still pending");
    renderer.end_render_turn();
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn neighbor_repaint_removes_a_departed_overlay_after_visible_work() {
    let second = MetalLayer::new();
    let mut fixture = cleared_scratch_pair(&second);
    let renderer = &mut fixture.renderer;
    let dirty = Rc::new(RefCell::new(vec![true]));
    for surface in &mut fixture.layout.borrow_mut().surfaces {
        surface.replay_priority = 0;
    }
    renderer.refresh_layers(&[0]);
    with_target(renderer, |t| {
        for tile in &mut t.renderers {
            tile.track_neighbor_repaints(true);
        }
    });
    assert!(renderer.begin_render_turn(1, 2));
    record_scratch_tile(renderer, pax_runtime_api::Color::WHITE);
    let bounds = Rect::new(4., 4., 61., 29.);
    assert!(renderer.begin_node_with_bounds(0, 2, 1, bounds, 0));
    renderer.fill(
        0,
        bounds.to_path(0.1),
        &pax_runtime_api::Paint::Solid(pax_runtime_api::Color::BLACK),
    );
    renderer.end_node(0, 2);
    with_target(renderer, |t| {
        t.renderers[0].renderer.request_screenshot_capture(91)
    });
    renderer.flush(0, Rc::clone(&dirty));
    renderer.end_render_turn();
    with_target(renderer, |t| {
        assert_scratch_pixel(&mut t.renderers[0], 91, [0, 0, 0, 255], "visible overlay");
    });

    // The overlay spans both tiles. Only the left tile has left the viewport.
    fixture.layout.borrow_mut().surfaces[0].replay_priority = 5;
    renderer.refresh_layers(&[0]);
    assert!(renderer.begin_render_turn(1, 3));
    assert!(renderer.remove_node(0, 2));
    renderer.retain_layer_submission(0, dirty);
    renderer.end_render_turn();
    assert!(renderer.begin_render_turn(1, 4));
    assert!(
        !renderer.visible_submissions_drained(),
        "visible tile still owed"
    );
    assert!(renderer.submit_deferred_surface(true));
    assert!(renderer.visible_submissions_drained());
    {
        let mut layout = fixture.layout.borrow_mut();
        layout.surfaces.push(entry("visible", "lease3", 64.));
        layout.surfaces[1].replay_priority = 4;
        layout.surfaces[1].origin_x += 1.;
    }
    assert!(!renderer.submit_return_repaint(), "closer backing moved");
    fixture.layout.borrow_mut().surfaces[1].origin_x -= 1.;
    with_target(renderer, |t| {
        let tile = &mut t.renderers[0];
        assert!(tile.renderer.pending_repaint());
        tile.renderer.request_screenshot_capture(92);
    });
    assert!(
        renderer.submit_return_repaint(),
        "closer tile already ready"
    );
    assert!(!renderer.submit_return_repaint(), "already submitted");
    renderer.end_render_turn();
    with_target(renderer, |t| {
        assert_scratch_pixel(&mut t.renderers[0], 92, [255; 4], "overlay removed");
    });
}

#[test]
fn return_repaint_requires_exposure_growth_and_a_pause_in_local_edits() {
    let mut history = ReturnRepaint::default();
    history.submitted(1);
    history.last_edit = Some(3);
    assert!(!history.ready(5, 2), "never visible");
    history.on_layout(true, false);
    history.on_layout(false, false);
    assert!(!history.ready(4, 2), "still changing");
    assert!(!history.ready(5, 1), "only an animation update");
    assert!(history.ready(5, 2));
    history.on_layout(false, true);
    assert!(!history.ready(6, 2), "different backing");
    history.on_layout(true, false);
    assert!(
        !history.ready(7, 2),
        "old edit must not survive reassignment"
    );
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn return_repaint_observes_current_rank_and_lease_and_consumes_one_edit() {
    let mut fixture = scratch_tile(false);
    let renderer = &mut fixture.renderer;
    let dirty = Rc::new(RefCell::new(vec![true]));
    fixture.layout.borrow_mut().surfaces[0].replay_priority = 0;
    with_target(renderer, |t| t.renderers[0].track_return_repaints(true));
    renderer.refresh_layers(&[0]);
    assert!(renderer.begin_render_turn(1, 1));
    renderer.clear(0);
    record_scratch_tile(renderer, pax_runtime_api::Color::WHITE);
    renderer.flush(0, Rc::clone(&dirty));
    renderer.end_render_turn();
    let first = with_target(renderer, |t| t.renderers[0].publication_revision());
    fixture.layout.borrow_mut().surfaces[0].replay_priority = 5;
    renderer.refresh_layers(&[0]);
    assert!(renderer.begin_render_turn(1, 2));
    let bounds = Rect::new(4., 4., 29., 29.);
    assert!(renderer.begin_node_with_bounds(0, 2, 1, bounds, 0));
    renderer.fill(
        0,
        bounds.to_path(0.1),
        &pax_runtime_api::Paint::Solid(pax_runtime_api::Color::BLACK),
    );
    renderer.end_node(0, 2);
    renderer.retain_layer_submission(0, dirty);
    renderer.end_render_turn();
    // The host can change ranks between scene recording and deferred submission.
    let layout = &fixture.layout;
    layout
        .borrow_mut()
        .surfaces
        .push(entry("visible", "lease2", 32.));
    assert!(renderer.begin_render_turn(1, 3));
    assert!(
        !renderer.submit_return_repaint(),
        "local content still changing"
    );
    renderer.end_render_turn();
    assert!(renderer.begin_render_turn(1, 4));
    for rank in [0, 1, i32::MAX] {
        layout.borrow_mut().surfaces[0].replay_priority = rank;
        assert!(!renderer.submit_return_repaint());
    }
    layout.borrow_mut().surfaces[0].replay_priority = 5;
    layout.borrow_mut().surfaces[1].replay_priority = 4;
    assert!(
        !renderer.submit_return_repaint(),
        "layer entirely offscreen"
    );
    layout
        .borrow_mut()
        .surfaces
        .push(entry("visible2", "lease3", 64.));
    assert!(!renderer.submit_return_repaint(), "closer warm neighbor");
    layout.borrow_mut().surfaces[1].replay_priority = 6;
    layout.borrow_mut().surfaces[0].host_signature = "replaced".into();
    assert!(!renderer.submit_return_repaint(), "host reused");
    layout.borrow_mut().surfaces[0].host_signature = "lease1".into();
    with_target(renderer, |t| {
        assert_eq!(t.renderers[0].publication_revision(), first);
        t.renderers[0].renderer.request_screenshot_capture(83);
    });
    assert!(renderer.submit_return_repaint());
    assert!(!renderer.submit_return_repaint());
    renderer.end_render_turn();
    with_target(renderer, |t| {
        let tile = &mut t.renderers[0];
        assert!(tile.publication_revision() > first);
        assert_scratch_pixel(tile, 83, [0, 0, 0, 255], "return edit");
    });
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn borrowed_scratch_preserves_a_submitted_tile_and_its_deferred_edit() {
    use pax_gpu::render_backend::SurfaceScratchRelease::{AlreadyReleased, Released};
    let mut fixture = scratch_tile(true);
    let renderer = &mut fixture.renderer;
    let dirty = Rc::new(RefCell::new(vec![true]));
    // A tile born in borrowed coverage must first submit its complete image.
    // Finding no attachments before then cannot consume its one release.
    with_target(renderer, |t| {
        let tile = &mut t.renderers[0];
        assert!(!tile.presentation_ready);
        assert!(tile.scratch_residency == ScratchResidency::PendingRelease);
        assert_eq!(tile.renderer.try_release_surface_scratch(), AlreadyReleased);
    });
    renderer.clear(0);
    if renderer.replay_region_bounds(0).is_some() {
        renderer.prepare_canvas_replay(0, &[]);
    }
    renderer.flush(0, Rc::clone(&dirty));
    assert!(renderer.begin_render_turn(1, 0));
    renderer.end_render_turn();
    with_target(renderer, |t| {
        let tile = &mut t.renderers[0];
        assert!(tile.presentation_ready && tile.publication_ready);
        assert!(
            tile.scratch_residency == ScratchResidency::PendingRelease,
            "a transparent first result owning no scratch must retain its relief opportunity"
        );
        assert_eq!(tile.renderer.try_release_surface_scratch(), AlreadyReleased);
    });
    assert!(renderer.pending_scratch_layers.borrow().is_empty());
    renderer.clear(0);
    record_scratch_tile(renderer, pax_runtime_api::Color::WHITE);
    renderer.flush(0, Rc::clone(&dirty));
    assert!(renderer.begin_render_turn(1, 0));
    renderer.end_render_turn();
    let first = with_target(renderer, |t| {
        let tile = &mut t.renderers[0];
        assert!(tile.scratch_residency == ScratchResidency::Released);
        assert_eq!(tile.renderer.try_release_surface_scratch(), AlreadyReleased);
        tile.publication_revision()
    });
    fixture.borrowed.set(Some(false));
    fixture.layout.borrow_mut().surfaces[0].replay_priority = 0;
    renderer.refresh_layers(&[0]);
    with_target(renderer, |t| {
        let tile = &mut t.renderers[0];
        assert_eq!(tile.publication_revision(), first);
        assert_eq!(tile.renderer.try_release_surface_scratch(), AlreadyReleased);
    });
    record_scratch_tile(renderer, pax_runtime_api::Color::RED);
    renderer.flush(0, Rc::clone(&dirty));
    let before = with_target(renderer, |t| t.renderers[0].publication_revision());
    assert!(before > first);
    // A genuinely active recording makes release busy. Promoting it before
    // the boundary cancels the request without changing its published pose.
    with_target(renderer, |t| {
        t.renderers[0].renderer.begin_node(99, 0, 0);
    });
    fixture.layout.borrow_mut().surfaces[0].replay_priority = 5;
    fixture.borrowed.set(Some(true));
    renderer.refresh_layers(&[0]);
    assert!(renderer.pending_scratch_layers.borrow().contains(&0));
    fixture.borrowed.set(Some(false));
    fixture.layout.borrow_mut().surfaces[0].replay_priority = 0;
    renderer.refresh_layers(&[0]);
    with_target(renderer, |t| {
        let s = &mut t.renderers[0];
        assert!(s.scratch_residency == ScratchResidency::Funded);
        assert_eq!(s.publication_revision(), before);
        s.renderer.end_node(99);
    });
    // Record a changed color without submitting it. A second genuine
    // recording temporarily blocks trim, then the next completed turn retries.
    record_scratch_tile(renderer, pax_runtime_api::Color::BLACK);
    renderer.retain_layer_submission(0, Rc::clone(&dirty));
    with_target(renderer, |t| {
        assert!(t.renderers[0].deferred_submission);
        t.renderers[0].renderer.begin_node(99, 0, 0);
    });
    fixture.borrowed.set(Some(true));
    fixture.layout.borrow_mut().surfaces[0].replay_priority = 5;
    renderer.refresh_layers(&[0]);
    assert!(renderer.pending_scratch_layers.borrow().contains(&0));
    with_target(renderer, |t| {
        t.renderers[0].renderer.end_node(99);
    });
    assert!(renderer.begin_render_turn(1, 2));
    renderer.end_render_turn();
    with_target(renderer, |t| {
        let s = &mut t.renderers[0];
        assert!(s.scratch_residency == ScratchResidency::Released);
        assert!(s.deferred_submission && s.presentation_ready);
        assert_eq!(s.publication_revision(), before);
        assert_eq!(s.renderer.try_release_surface_scratch(), AlreadyReleased);
        s.renderer.request_screenshot_capture(7);
    });
    assert!(renderer.submit_deferred_surface(false));
    with_target(renderer, |t| {
        let s = &mut t.renderers[0];
        assert_scratch_pixel(s, 7, [0, 0, 0, 255], "deferred edit readback");
        assert!(!s.deferred_submission && s.publication_revision() > before);
    });
    // The real optional redraw reacquired scratch. Repeated plan notices
    // during the same borrowing spell must keep it warm.
    renderer.refresh_layers(&[0]);
    assert!(renderer.begin_render_turn(1, 3));
    renderer.end_render_turn();
    let after = with_target(renderer, |t| {
        let s = &mut t.renderers[0];
        assert!(s.scratch_residency == ScratchResidency::Released);
        assert_eq!(s.renderer.try_release_surface_scratch(), Released);
        s.publication_revision()
    });
    fixture.borrowed.set(Some(false));
    renderer.refresh_layers(&[0]);
    with_target(renderer, |t| {
        let s = &mut t.renderers[0];
        assert_eq!(s.publication_revision(), after);
        assert_eq!(s.renderer.try_release_surface_scratch(), AlreadyReleased);
    });

    // Pressure can reclaim a funded tile only after its last presentation.
    // An unsubmitted edit also protects the tile even after its idle interval.
    fixture.renderer = fixture.renderer.with_idle_surface_scratch_budget(Some(0));
    let renderer = &mut fixture.renderer;
    record_scratch_tile(renderer, pax_runtime_api::Color::BLUE);
    renderer.flush(0, Rc::clone(&dirty));
    let (last, revision) = with_target(renderer, |t| {
        let tile = &t.renderers[0];
        assert!(tile.renderer.surface_scratch_bytes() > 0);
        (tile.last_scratch_use.unwrap(), tile.publication_revision())
    });
    // A selected tile can reuse its output without issuing a new render pass.
    renderer.mark_render_surfaces_dirty(0, [0]);
    renderer.flush(0, Rc::clone(&dirty));
    with_target(renderer, |t| {
        let tile = &t.renderers[0];
        assert_eq!(tile.publication_revision(), revision);
        assert_eq!(tile.last_scratch_use, Some(last));
    });
    renderer.trim_idle_surface_scratch(0, last + std::time::Duration::from_secs(1));
    with_target(renderer, |t| {
        assert!(t.renderers[0].renderer.surface_scratch_bytes() > 0);
        t.renderers[0].deferred_submission = true;
    });
    renderer.trim_idle_surface_scratch(0, last + std::time::Duration::from_secs(3));
    with_target(renderer, |t| {
        assert!(t.renderers[0].renderer.surface_scratch_bytes() > 0);
        t.renderers[0].deferred_submission = false;
    });
    renderer.trim_idle_surface_scratch(0, last + std::time::Duration::from_secs(4));
    with_target(renderer, |t| {
        assert_eq!(t.renderers[0].renderer.surface_scratch_bytes(), 0);
        assert_eq!(t.renderers[0].publication_revision(), revision);
    });
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn slow_scroller_redraws_can_reacquire_working_textures_only_once_under_pressure() {
    use std::time::Duration;
    let mut fixture = scratch_tile(false);
    let dirty = Rc::new(RefCell::new(vec![true]));

    fixture.renderer = fixture
        .renderer
        .with_idle_surface_scratch_budget(Some(0))
        .with_early_scratch_release(|host| host == "lease1");
    let renderer = &mut fixture.renderer;
    renderer.clear(0);
    let start = web_time::Instant::now();
    for frame in 0..6u64 {
        let color = if frame % 2 == 0 {
            pax_runtime_api::Color::from_rgba_0_1([0., 0., 1., 1.])
        } else {
            pax_runtime_api::Color::WHITE
        };
        with_target(renderer, |t| {
            t.renderers[0].renderer.request_screenshot_capture(9)
        });
        record_scratch_tile(renderer, color);
        renderer.flush(0, Rc::clone(&dirty));
        let at = start + Duration::from_millis(100 * frame);
        let revision = with_target(renderer, |t| {
            let tile = &mut t.renderers[0];
            assert!(tile.renderer.surface_scratch_bytes() > 0);
            tile.last_scratch_use = Some(at);
            tile.publication_revision()
        });
        renderer.refresh_layers(&[0]);
        renderer.trim_idle_surface_scratch(0, at + Duration::from_millis(36));
        with_target(renderer, |t| {
            assert!(t.renderers[0].renderer.surface_scratch_bytes() > 0)
        });
        renderer.trim_idle_surface_scratch(0, at + Duration::from_millis(90));
        with_target(renderer, |t| {
            let tile = &mut t.renderers[0];
            assert_eq!(tile.renderer.surface_scratch_bytes() == 0, frame == 0);
            assert_eq!(tile.publication_revision(), revision);
            let expected = if frame % 2 == 0 {
                [0, 0, 255, 255]
            } else {
                [255; 4]
            };
            assert_scratch_pixel(tile, 9, expected, "animated tile readback");
        });
    }
    renderer.trim_idle_surface_scratch(0, start + Duration::from_secs(3));
    with_target(renderer, |t| {
        assert_eq!(t.renderers[0].renderer.surface_scratch_bytes(), 0)
    });
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn shader_capture_keeps_descendant_masks_on_the_owning_layer() {
    use pax_runtime_api::{ShaderEffect, ShaderInput, ShaderPass, ShaderProgram};
    static PROGRAM: ShaderProgram = ShaderProgram {
        label: "mask isolation",
        passes: &[ShaderPass {
            label: "identity.wgsl",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> {return sample_input0(p);}",
            parameters: &[],
            inputs: [ShaderInput::Subtree; 2],
            downsample: 1,
        }],
    };
    let native = [MetalLayer::new(), MetalLayer::new()];
    let mut renderer = PaxGpuRenderer::new(|_, _| unreachable!("prebuilt targets"));
    let mut context = None;
    for (layer, native) in native.iter().enumerate() {
        let surface = entry(&layer.to_string(), "g1", 0.0);
        let (backend, shared) = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer_with_context(
                native.0.cast(),
                RenderConfig::new(true, 32, 32, [1.0, 1.0]),
                context.clone(),
            )
        })
        .expect("Metal backend");
        context = Some(shared);
        let tile = LayerRenderer::new(
            surface.key.clone(),
            surface.host_signature.clone(),
            WgpuRenderer::new(backend),
            0.0,
            0.0,
            32.0,
            32.0,
            32,
            32,
            [1.0, 1.0],
        );
        let layout = LayerSurfaceLayout {
            surfaces: vec![surface],
            active: true,
        };
        renderer
            .backends
            .borrow_mut()
            .push(RenderLayerState::Ready((
                LayerTarget::new(vec![tile], true),
                Box::pin(move || layout.clone()),
            )));
    }

    // An unrelated layer already has an ancestor clip when a descendant Mask
    // broadcasts its pre/post-render hooks across the dirty layers.
    renderer.save(1);
    renderer.clip(1, Rect::new(0.0, 0.0, 16.0, 32.0).to_path(0.1));
    let effect = ShaderEffect {
        lighting: None,
        program: &PROGRAM,
        parameters: vec![vec![]],
        outset: 0.0,
    };
    assert!(renderer.begin_shader_effect(
        0,
        1,
        0,
        &effect,
        kurbo::Affine::IDENTITY,
        (32.0, 32.0),
        &[],
        &[2]
    ));
    for layer in 0..2 {
        let began = renderer.begin_node(layer, 2, 1, 0);
        assert_eq!(began, layer == 0);
        if began {
            renderer.save(layer);
            renderer.clip(layer, Rect::new(0.0, 0.0, 8.0, 32.0).to_path(0.1));
            renderer.end_node(layer, 2);
        }
    }
    for layer in 0..2 {
        renderer.restore(layer);
    }
    renderer.end_shader_effect(0, 1);

    // The foreign restore must not pop the unrelated layer's ancestor clip,
    // either from the live GPU context or its retained drawing program.
    assert!(renderer.begin_node_with_bounds(1, 3, 2, Rect::new(0.0, 0.0, 32.0, 32.0), 0));
    renderer.end_node(1, 3);
    let drawing = renderer.drawings.get(1, 3).expect("retained drawing");
    assert_eq!(
        drawing
            .commands
            .iter()
            .filter(|command| matches!(command.as_ref(), DrawingCommand::Clip(_)))
            .count(),
        1
    );
    renderer.restore(1);
}

fn paint(renderer: &mut PaxGpuRenderer, dirty: Rc<RefCell<Vec<bool>>>) {
    renderer.clear(0);
    let replay = renderer.replay_region_bounds(0).map(|regions| {
        let ids: Vec<_> = [(1, 0.0), (2, 32.0), (3, 64.0)]
            .into_iter()
            .filter(|(_, x)| {
                regions
                    .iter()
                    .any(|r| r.intersect(Rect::new(x + 1.0, 1.0, x + 31.0, 31.0)).area() > 0.0)
            })
            .map(|(id, _)| id)
            .collect();
        renderer.prepare_canvas_replay(0, &ids)
    });
    for (id, x) in [(1, 0.0), (2, 32.0), (3, 64.0)] {
        if replay
            .as_ref()
            .is_some_and(|missing| !missing.contains(&id))
        {
            continue;
        }
        let bounds = Rect::new(x + 1.0, 1.0, x + 31.0, 31.0);
        if renderer.begin_node_with_bounds(0, id, 0, bounds, 0) {
            renderer.draw_image(0, "red", bounds);
            renderer.end_node(0, id);
        }
    }
    renderer.flush(0, dirty);
}

#[cfg(feature = "shaders")]
fn identity_effect() -> pax_runtime_api::ShaderEffect {
    use pax_runtime_api::{ShaderEffect, ShaderInput, ShaderPass, ShaderProgram};
    static PROGRAM: ShaderProgram = ShaderProgram {
        label: "tile capture probe",
        passes: &[ShaderPass {
            label: "identity",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> {return sample_input0(p);}",
            parameters: &[],
            inputs: [ShaderInput::Subtree; 2],
            downsample: 1,
        }],
    };
    ShaderEffect {
        lighting: None,
        program: &PROGRAM,
        parameters: vec![vec![]],
        outset: 0.0,
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn neighbor_repaint_reaches_new_shader_ink_only_on_its_own_tile() {
    use kurbo::Affine;
    use pax_runtime_api::{Color, Paint};
    let second = MetalLayer::new();
    let mut fixture = cleared_scratch_pair(&second);
    let renderer = &mut fixture.renderer;
    renderer.prepare_surface_content = true;
    let dirty = Rc::new(RefCell::new(vec![true]));
    with_target(renderer, |target| {
        for tile in &mut target.renderers {
            tile.track_neighbor_repaints(false);
        }
    });

    // Both unseen tiles already have a nonempty submission. The only new
    // drawing before entry will be a path inside a shader on the right.
    assert!(renderer.begin_render_turn(1, 2));
    let strip = Rect::new(1., 1., 63., 3.);
    assert!(renderer.begin_node_with_bounds(0, 1, 0, strip, 0));
    renderer.fill(0, strip.to_path(0.1), &Paint::Solid(Color::BLACK));
    renderer.end_node(0, 1);
    renderer.flush(0, Rc::clone(&dirty));
    renderer.end_render_turn();

    assert!(renderer.begin_render_turn(1, 3));
    let face = Rect::new(38., 6., 58., 26.);
    assert!(renderer.begin_shader_effect(
        0,
        2,
        1,
        &identity_effect(),
        Affine::translate((face.x0, face.y0)),
        (face.width(), face.height()),
        &[],
        &[3],
    ));
    assert!(renderer.begin_node_with_bounds(0, 3, 2, face, 0));
    renderer.fill(0, face.to_path(0.1), &Paint::Solid(Color::WHITE));
    renderer.end_node(0, 3);
    renderer.end_shader_effect(0, 2);
    renderer.retain_layer_submission(0, dirty);
    renderer.end_render_turn();

    // A visible sibling permits a spare repaint. The nearer left tile can
    // retain the shader for sampling but its output does not cover that tile.
    fixture
        .layout
        .borrow_mut()
        .surfaces
        .push(entry("above", "lease3", 64.));
    with_target(renderer, |target| {
        let right = &target.renderers[1];
        assert!(right.deferred_submission && right.renderer.pending_repaint());
        assert!(!right.renderer.pending_after_clear());
    });
    assert!(renderer.begin_render_turn(1, 4));
    assert!(!renderer.submit_return_repaint(), "still settling");
    renderer.end_render_turn();
    assert!(renderer.begin_render_turn(1, 5));
    assert_eq!(
        renderer.next_deferred_surface(&renderer.backends.borrow(), DeferredSelection::Return),
        Some((0, 1)),
        "only the right tile gained ink"
    );
    with_target(renderer, |target| {
        target.renderers[1]
            .renderer
            .request_screenshot_capture(1054);
    });
    assert!(renderer.submit_return_repaint());
    assert!(
        !renderer.submit_return_repaint(),
        "left tile has no new ink"
    );
    renderer.end_render_turn();
    with_target(renderer, |target| {
        assert_scratch_pixel(&mut target.renderers[1], 1054, [255; 4], "warm shader");
    });
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn neighbor_repaint_ignores_hidden_captures_and_animation_of_existing_ink() {
    use kurbo::Affine;
    use pax_runtime_api::{Color, OpacityScope, Paint};
    let second = MetalLayer::new();
    let mut fixture = cleared_scratch_pair(&second);
    let renderer = &mut fixture.renderer;
    with_target(renderer, |target| {
        target.renderers[0].track_neighbor_repaints(false);
    });
    let last_edit = |renderer: &mut PaxGpuRenderer| {
        with_target(renderer, |target| {
            target.renderers[0]
                .return_repaint
                .as_ref()
                .unwrap()
                .last_edit
        })
    };
    let effect = identity_effect();
    let size = (32., 32.);
    let hidden = [OpacityScope {
        node_id: 100,
        opacity: 0.,
    }];
    let local = Rect::new(2., 2., 30., 30.);
    let path = |renderer: &mut PaxGpuRenderer, id, bounds: Rect| {
        assert!(renderer.begin_node_with_bounds(0, id, 2, bounds, 0));
        renderer.fill(0, bounds.to_path(0.1), &Paint::Solid(Color::WHITE));
        renderer.end_node(0, id);
    };
    assert!(renderer.begin_render_turn(1, 2));
    renderer.begin_shader_effect(0, 1, 0, &effect, Affine::IDENTITY, size, &hidden, &[2]);
    path(renderer, 2, local);
    renderer.end_shader_effect(0, 1);
    assert_eq!(last_edit(renderer), None, "transparent filter");

    // The inner filter has no local opacity of its own. Its ink is private
    // to the transparent outer capture.
    renderer.begin_shader_effect(0, 3, 0, &effect, Affine::IDENTITY, size, &hidden, &[4]);
    renderer.begin_shader_effect(0, 4, 1, &effect, Affine::IDENTITY, size, &hidden, &[5]);
    path(renderer, 5, local);
    renderer.end_shader_effect(0, 4);
    renderer.end_shader_effect(0, 3);
    assert_eq!(last_edit(renderer), None, "hidden nested source");

    // The solid's color is opaque, but the shader applies fill opacity
    // separately through the primitive's transform.
    renderer.begin_shader_effect(0, 12, 0, &effect, Affine::IDENTITY, size, &[], &[13]);
    assert!(renderer.begin_node_with_bounds(0, 13, 1, local, 0));
    renderer.fill_with_opacity(0, local.to_path(0.1), &Paint::Solid(Color::WHITE), 0.);
    renderer.end_node(0, 13);
    renderer.end_shader_effect(0, 12);
    assert_eq!(last_edit(renderer), None, "transparent fill");

    let mut stroke = pax_runtime_api::Stroke::default().snapshot();
    stroke.paint = Paint::Solid(Color::WHITE);
    stroke.width = pax_runtime_api::Size::Pixels(2.into());
    renderer.begin_shader_effect(0, 14, 0, &effect, Affine::IDENTITY, size, &[], &[15]);
    assert!(renderer.begin_node_with_bounds(0, 15, 1, local, 0));
    renderer.stroke_with_draw_range_and_material_and_opacity(
        0,
        local.to_path(0.1),
        &stroke,
        &stroke.material,
        1.,
        0.5,
        0.5,
    );
    renderer.end_node(0, 15);
    renderer.end_shader_effect(0, 14);
    assert_eq!(last_edit(renderer), None, "empty stroke range");

    // Only the transparent gradient overlaps this tile. The separate solid
    // lives outside it, even though the node's combined bounds intersect.
    {
        use pax_runtime_api::{GradientStop, LinearGradient, Size};
        let x = |n: i32| Size::Percent(n.into());
        let gradient = Paint::LinearGradient(LinearGradient {
            start: (x(0), x(0)),
            end: (x(100), x(0)),
            stops: vec![
                GradientStop::get(Color::TRANSPARENT, x(0)),
                GradientStop::get(Color::TRANSPARENT, x(100)),
            ],
        });
        renderer.begin_shader_effect(0, 18, 0, &effect, Affine::IDENTITY, (64., 32.), &[], &[19]);
        let remote = Rect::new(38., 6., 58., 26.);
        assert!(renderer.begin_node_with_bounds(0, 19, 1, local.union(remote), 0));
        renderer.fill(0, remote.to_path(0.1), &Paint::Solid(Color::WHITE));
        renderer.fill(0, local.to_path(0.1), &gradient);
        renderer.end_node(0, 19);
        renderer.end_shader_effect(0, 18);
        assert_eq!(last_edit(renderer), None, "mixed paint bounds");
    }

    renderer.begin_shader_effect(0, 6, 0, &effect, Affine::IDENTITY, size, &[], &[7]);
    path(renderer, 7, local);
    renderer.end_shader_effect(0, 6);
    assert_eq!(last_edit(renderer), Some(2));
    renderer.end_render_turn();

    assert!(renderer.begin_render_turn(1, 3));
    let fade = [OpacityScope {
        node_id: 101,
        opacity: 0.5,
    }];
    renderer.begin_shader_effect(0, 6, 0, &effect, Affine::IDENTITY, size, &fade, &[7]);
    path(renderer, 7, local);
    renderer.end_shader_effect(0, 6);
    assert_eq!(
        last_edit(renderer),
        Some(2),
        "animation should not restart the wait"
    );
    renderer.end_render_turn();

    // Both tiles see this filter before it gains children. The first and
    // last additions draw only on the other tile, even during full replay.
    let remote = Rect::new(38., 6., 58., 26.);
    let children = [9, 10, 11];
    for (frame, count, last) in [(4, 0, 2), (5, 1, 2), (6, 2, 6), (7, 3, 6)] {
        assert!(renderer.begin_render_turn(1, frame));
        let ids = &children[..count];
        renderer.begin_shader_effect(0, 8, 0, &effect, Affine::IDENTITY, (64., 32.), &[], ids);
        for &id in ids {
            path(renderer, id, if id == 10 { local } else { remote });
        }
        renderer.end_shader_effect(0, 8);
        assert_eq!(last_edit(renderer), Some(last), "frame {frame}");
        renderer.end_render_turn();
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn shader_palette_updates_reach_warm_tiles_during_cold_replay() {
    use kurbo::Affine;
    use pax_runtime_api::{Color, Paint};
    let native = [MetalLayer::new(), MetalLayer::new()];
    let mut renderer = PaxGpuRenderer::new(|_, _| unreachable!("prebuilt targets"));
    let mut context = None;
    let mut tiles = Vec::new();
    let mut surfaces = Vec::new();
    for (index, native) in native.iter().enumerate() {
        let x = index as f32 * 32.0;
        let surface = entry(&index.to_string(), "g1", x);
        let (backend, shared) = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer_with_context(
                native.0.cast(),
                RenderConfig::new(true, 32, 32, [1.0, 1.0]),
                context.clone(),
            )
        })
        .expect("Metal backend");
        context = Some(shared);
        let mut gpu = WgpuRenderer::new(backend);
        gpu.set_surface_transform(Transform2D::translation(-x, 0.0));
        tiles.push(LayerRenderer::new(
            surface.key.clone(),
            surface.host_signature.clone(),
            gpu,
            x,
            0.0,
            32.0,
            32.0,
            32,
            32,
            [1.0, 1.0],
        ));
        surfaces.push(surface);
    }
    let layout = LayerSurfaceLayout {
        surfaces,
        active: true,
    };
    renderer
        .backends
        .borrow_mut()
        .push(RenderLayerState::Ready((
            LayerTarget::new(tiles, true),
            Box::pin(move || layout.clone()),
        )));
    renderer.prepare_surface_content = true;
    with_target(&mut renderer, |target| {
        for tile in &mut target.renderers {
            tile.presentation_ready = true;
        }
    });
    let effect = identity_effect();
    let dirty = Rc::new(RefCell::new(vec![true]));
    let draw = |renderer: &mut PaxGpuRenderer, color| {
        renderer.begin_shader_effect(0, 1, 0, &effect, Affine::IDENTITY, (64.0, 32.0), &[], &[2]);
        // A nested boundary must inherit exactly the parent's selected surfaces.
        renderer.begin_shader_effect(0, 2, 1, &effect, Affine::IDENTITY, (64.0, 32.0), &[], &[3]);
        assert!(renderer.begin_node_with_bounds(0, 3, 2, Rect::new(0.0, 0.0, 64.0, 32.0), 0));
        renderer.fill_with_opacity(
            0,
            Rect::new(0.0, 0.0, 64.0, 32.0).to_path(0.1),
            &Paint::Solid(color),
            1.0,
        );
        renderer.end_node(0, 3);
        renderer.end_shader_effect(0, 2);
        renderer.end_shader_effect(0, 1);
    };
    draw(&mut renderer, Color::WHITE);
    renderer.flush(0, Rc::clone(&dirty));

    // Layout adds/replaces a cold tile while the stationary source changes paint.
    // The queued tile must not divert this application update from the warm tile.
    with_target(&mut renderer, |target| {
        target.renderers[1].presentation_ready = false;
        target.renderers[0]
            .renderer
            .request_screenshot_capture(1053);
    });
    renderer.set_targeted_replay_batches(0, vec![vec![1]], HashMap::new());
    draw(&mut renderer, Color::BLACK);
    renderer.flush(0, Rc::clone(&dirty));
    assert_eq!(
        renderer
            .flushed_surfaces
            .borrow()
            .iter()
            .map(|x| (x.0, x.1))
            .collect::<Vec<_>>(),
        [(0, 0)]
    );
    with_target(&mut renderer, |target| {
        let gpu = &mut target.renderers[0].renderer;
        let mut frame = gpu.take_screenshot_capture(1053);
        for _ in 0..100 {
            if frame.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
            // Empty follow-up submissions service the nonblocking readback;
            // an unchanged retained scene returns before polling the device.
            gpu.clear();
            gpu.flush();
            frame = gpu.take_screenshot_capture(1053);
        }
        let frame = frame.expect("warm tile palette update submitted");
        assert_eq!(
            &frame.rgba[(16 * 32 + 16) * 4..(16 * 32 + 16) * 4 + 4],
            &[0, 0, 0, 255]
        );
    });

    // A later cold fallback stays confined to its selected tile.
    assert!(renderer.begin_surface_fallback(0));
    draw(&mut renderer, Color::BLACK);
    renderer.flush(0, dirty);
    assert_eq!(
        renderer
            .flushed_surfaces
            .borrow()
            .iter()
            .map(|x| (x.0, x.1))
            .collect::<Vec<_>>(),
        [(0, 1)]
    );
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn lighting_invalidates_only_recipient_tiles_across_layers() {
    use pax_runtime_api::{SceneLight, SceneLighting};
    let native = [MetalLayer::new(), MetalLayer::new(), MetalLayer::new()];
    let mut renderer = PaxGpuRenderer::new(|_, _| unreachable!("prebuilt targets"));
    let mut context = None;
    let lit_tile_priority = Rc::new(Cell::new(0));
    for (layer, slots) in [(0, vec![0, 1]), (1, vec![2])] {
        let mut tiles = Vec::new();
        let mut surfaces = Vec::new();
        for slot in slots {
            let x = if slot == 1 { 32.0 } else { 0.0 };
            let surface = entry(&slot.to_string(), &slot.to_string(), x);
            let (backend, shared) = pollster::block_on(unsafe {
                RenderBackend::to_core_animation_layer_with_context(
                    native[slot].0.cast(),
                    RenderConfig::new(true, 32, 32, [1.0, 1.0]),
                    context.clone(),
                )
            })
            .expect("Metal backend");
            context = Some(shared);
            let mut gpu = WgpuRenderer::new(backend);
            gpu.set_surface_transform(Transform2D::translation(-x, 0.0));
            tiles.push(LayerRenderer::new(
                surface.key.clone(),
                surface.host_signature.clone(),
                gpu,
                x,
                0.0,
                32.0,
                32.0,
                32,
                32,
                [1.0, 1.0],
            ));
            surfaces.push(surface);
        }
        let layout = LayerSurfaceLayout {
            surfaces,
            active: true,
        };
        let priority = Rc::clone(&lit_tile_priority);
        renderer
            .backends
            .borrow_mut()
            .push(RenderLayerState::Ready((
                LayerTarget::new(tiles, true),
                Box::pin(move || {
                    let mut view = layout.clone();
                    if layer == 0 {
                        view.surfaces[1].replay_priority = priority.get();
                    }
                    view
                }),
            )));
        assert_eq!(renderer.backends.borrow().len(), layer + 1);
    }
    let dirty = Rc::new(RefCell::new(vec![true; 2]));
    for (layer, id, x, mask) in [(0, 1, 0.0, 1), (0, 2, 32.0, 0), (1, 3, 0.0, 0)] {
        let bounds = Rect::new(x + 1.0, 1.0, x + 31.0, 31.0);
        assert!(renderer.begin_node_with_bounds(layer, id, 0, bounds, mask));
        renderer.fill_with_material_and_opacity(
            layer,
            bounds.to_path(0.1),
            &pax_runtime_api::Paint::Solid(pax_runtime_api::Color::WHITE),
            &pax_runtime_api::Material::matte().snapshot(),
            1.0,
        );
        renderer.end_node(layer, id);
    }
    let mut lighting = SceneLighting::with_default_ambient(vec![SceneLight {
        position: pax_runtime_api::Vector3::new(48., 16., 4.),
        radius: 48.,
        enabled: true,
        ..Default::default()
    }]);
    for layer in 0..2 {
        renderer.set_scene_lighting(layer, &lighting);
        renderer.flush(layer, Rc::clone(&dirty));
    }
    lighting.lights[0].intensity += 0.5;
    for layer in 0..2 {
        renderer.set_scene_lighting(layer, &lighting);
        renderer.flush(layer, Rc::clone(&dirty));
    }
    let flushed = renderer.flushed_surfaces.borrow().clone();
    assert_eq!(flushed.len(), 1);
    assert_eq!((flushed[0].0, flushed[0].1), (0, 0));
    assert_eq!(flushed[0].2.vector_geometry_rebuilds, 0);
    assert_eq!(flushed[0].2.vector_resource_updates, 0);
    assert_eq!(flushed[0].2.texture_upload_bytes, 0);

    // Tile migration removes the previous recipient and updates the new tile's
    // dependency summary. Lighting still arrives before subsequent node recording.
    let bounds = Rect::new(33.0, 1.0, 63.0, 31.0);
    assert!(renderer.begin_node_with_bounds(0, 1, 0, bounds, 1));
    renderer.fill_with_material_and_opacity(
        0,
        bounds.to_path(0.1),
        &pax_runtime_api::Paint::Solid(pax_runtime_api::Color::WHITE),
        &pax_runtime_api::Material::matte().snapshot(),
        1.0,
    );
    renderer.end_node(0, 1);
    renderer.flush(0, Rc::clone(&dirty));
    lighting.lights[0].intensity += 0.5;
    renderer.set_scene_lighting(0, &lighting);
    renderer.flush(0, Rc::clone(&dirty));
    let flushed = renderer.flushed_surfaces.borrow().clone();
    assert_eq!(flushed.len(), 1);
    assert_eq!((flushed[0].0, flushed[0].1), (0, 1));
    // An unlit visible sibling must not promote a warm recipient. The existing
    // tile lease carries the update when the user scrolls back to it.
    renderer.prepare_surface_content = true;
    with_target(&mut renderer, |target| {
        for tile in &mut target.renderers {
            tile.presentation_ready = true;
        }
    });
    lit_tile_priority.set(1);
    // The light leaves the second tile (x=32..64) while it is warm. Further
    // motion over the first tile must preserve the one pending erasure.
    let before = with_target(&mut renderer, |t| t.renderers[1].publication_revision());
    let update = |renderer: &mut PaxGpuRenderer, lighting: &SceneLighting| {
        assert!(!renderer.update_scene_lighting(
            0,
            lighting,
            Affine::IDENTITY,
            [0., 0., 1., 0.],
            true,
        ));
    };
    for x in [-20., -24.] {
        lighting.lights[0].position.x = x;
        update(&mut renderer, &lighting);
    }
    assert!(renderer.visible_submissions_drained());
    lit_tile_priority.set(0);
    assert!(renderer.submit_deferred_surface(true));
    with_target(&mut renderer, |t| {
        assert_eq!(t.renderers[1].publication_revision(), before + 1);
    });
    lighting.lights[0].position.x = -28.;
    update(&mut renderer, &lighting);
    assert!(!renderer.submit_deferred_surface(false));

    lit_tile_priority.set(1);
    lighting.lights.clear();
    update(&mut renderer, &lighting);
    assert!(renderer.visible_submissions_drained());
    lit_tile_priority.set(0);
    assert!(renderer.submit_deferred_surface(true));
    assert!(renderer.visible_submissions_drained());
    let flushed = renderer.flushed_surfaces.borrow();
    assert_eq!(flushed.len(), 1);
    assert_eq!((flushed[0].0, flushed[0].1), (0, 1));
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn incremental_tiles_preserve_survivor_scene_and_uploads() {
    exercise_tile_lifecycle(false, false);
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn incremental_batches_preserve_survivor_scene_and_uploads() {
    exercise_tile_lifecycle(true, false);
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn prepared_tiles_publish_only_complete_current_jobs() {
    exercise_tile_lifecycle(false, true);
}

fn exercise_tile_lifecycle(incremental: bool, prepared: bool) {
    let a = entry("a", "a:1", 0.0);
    let b = entry("b", "b:1", 32.0);
    let c = entry("c", "c:1", 64.0);
    let native: Rc<HashMap<String, MetalLayer>> = Rc::new(
        ["a:1", "b:1", "c:1", "c:2"]
            .into_iter()
            .map(|key| (key.into(), MetalLayer::new()))
            .collect(),
    );
    let layout = Rc::new(RefCell::new(LayerSurfaceLayout {
        surfaces: vec![a.clone(), b.clone()],
        active: true,
    }));
    let creations = Rc::new(RefCell::new(Vec::new()));
    let fail = Rc::new(Cell::new(false));
    let after_creation = Rc::new(RefCell::new(None::<LayerSurfaceLayout>));
    let mut renderer = PaxGpuRenderer::new({
        let layout = Rc::clone(&layout);
        let native = Rc::clone(&native);
        let creations = Rc::clone(&creations);
        let fail = Rc::clone(&fail);
        let after_creation = Rc::clone(&after_creation);
        move |_, request| {
            let layout = Rc::clone(&layout);
            let native = Rc::clone(&native);
            let creations = Rc::clone(&creations);
            let fail = Rc::clone(&fail);
            let after_creation = Rc::clone(&after_creation);
            Box::pin(async move {
                if fail.get() {
                    return None;
                }
                let snapshot = layout.borrow().clone();
                let mut context = request.shared_context.clone();
                let mut tiles = Vec::new();
                for surface in &snapshot.surfaces {
                    if !request.needs_surface(&surface.key, &surface.host_signature) {
                        continue;
                    }
                    let (backend, shared) = unsafe {
                        RenderBackend::to_core_animation_layer_with_context(
                            native[&surface.host_signature].0.cast(),
                            RenderConfig::new(
                                true,
                                surface.surface.surface_width,
                                surface.surface.surface_height,
                                surface.surface.dpr,
                            ),
                            context.clone(),
                        )
                    }
                    .await
                    .expect("Metal backend");
                    context = Some(shared);
                    let mut gpu = WgpuRenderer::new(backend);
                    gpu.set_surface_transform(Transform2D::from_array([
                        1.0,
                        0.0,
                        0.0,
                        1.0,
                        -surface.origin_x,
                        0.0,
                    ]));
                    gpu.set_viewport(
                        surface.surface.logical_width,
                        surface.surface.logical_height,
                        surface.surface.dpr,
                    );
                    creations.borrow_mut().push(surface.key.clone());
                    tiles.push(LayerRenderer::new(
                        surface.key.clone(),
                        surface.host_signature.clone(),
                        gpu,
                        surface.origin_x,
                        surface.origin_y,
                        surface.surface.logical_width,
                        surface.surface.logical_height,
                        surface.surface.surface_width,
                        surface.surface.surface_height,
                        surface.surface.dpr,
                    ));
                    if incremental {
                        break;
                    }
                }
                if let Some(changed) = after_creation.borrow_mut().take() {
                    *layout.borrow_mut() = changed;
                }
                let target = LayerTarget::new(tiles, snapshot.active);
                Some((
                    if incremental {
                        target.with_incremental_initialization()
                    } else {
                        target
                    },
                    Box::pin(move || layout.borrow().clone())
                        as Pin<Box<dyn Fn() -> LayerSurfaceLayout>>,
                ))
            })
        }
    });
    if prepared {
        renderer = renderer.with_surface_content_preparation();
    }
    let dirty = Rc::new(RefCell::new(vec![true]));
    renderer.load_image("red", &[255, 0, 0, 255], 1, 1);
    renderer.resize_layers_to(1, Rc::clone(&dirty));
    if prepared {
        assert!(renderer.take_settled_surface_replays().is_empty());
        assert!(renderer.start_surface_initialization(i32::MAX));
        let jobs = renderer.take_settled_surface_replays();
        assert_eq!(jobs.len(), 1);
        assert_eq!(renderer.targeted_replay_scope(0), Some(vec![0]));
        // Reversal can change rank alone. Pending replay must follow the new
        // front without reallocating or resetting surviving physical tiles.
        layout.borrow_mut().surfaces[0].replay_priority = 10;
        layout.borrow_mut().surfaces[1].replay_priority = -1;
        renderer.refresh_layers(&[0]);
        assert_eq!(renderer.targeted_replay_scope(0), Some(vec![1]));
        assert_eq!(&*creations.borrow(), &["a", "b"]);
        layout.borrow_mut().surfaces[0].replay_priority = -2;
        layout.borrow_mut().surfaces[1].replay_priority = 10;
        renderer.refresh_layers(&[0]);
        assert_eq!(renderer.targeted_replay_scope(0), Some(vec![0]));
        let bounds = Rect::new(1.0, 1.0, 31.0, 31.0);
        assert!(renderer.begin_node_with_bounds(0, 1, 0, bounds, 0));
        renderer.draw_image(0, "red", bounds);
        assert!(renderer.end_node(0, 1));
        renderer.clear(0);
        renderer.flush(0, Rc::clone(&dirty));
        assert!(with_target(&mut renderer, |t| t
            .renderers
            .iter()
            .all(|r| !r.presentation_ready)));
        assert_eq!(renderer.missing_surface_drawings(0, &[1]), Some(vec![]));
        renderer.invalidate_drawing(0, 1);
        assert!(renderer.begin_surface_recording(0));
        assert!(renderer.begin_node_with_bounds(0, 1, 0, bounds, 0));
        renderer.draw_image(0, "red", bounds);
        renderer.end_node(0, 1);
        assert!(renderer.end_surface_recording(0));
        assert!(renderer.flushed_surfaces.borrow().is_empty());
        assert!(renderer.prepare_settled_surface_replay(0, &[1]));
        renderer.flush(0, Rc::clone(&dirty));
        assert_eq!(
            with_target(&mut renderer, |t| t
                .renderers
                .iter()
                .map(|r| r.presentation_ready)
                .collect::<Vec<_>>()),
            vec![true, false]
        );
        assert_eq!(renderer.flushed_surfaces.borrow().len(), 1);
        assert_eq!(renderer.flushed_surfaces.borrow()[0].1, 0);
        renderer.take_settled_surface_replays();
        assert_eq!(renderer.targeted_replay_scope(0), Some(vec![1]));
        assert!(renderer.begin_surface_fallback(0));
        assert!(!renderer.begin_node_with_bounds(0, 1, 0, bounds, 0));
        let second = Rect::new(33.0, 1.0, 63.0, 31.0);
        assert!(renderer.begin_node_with_bounds(0, 2, 0, second, 0));
        renderer.draw_image(0, "red", second);
        renderer.end_node(0, 2);
        renderer.flush(0, Rc::clone(&dirty));
        assert!(with_target(&mut renderer, |t| t
            .renderers
            .iter()
            .all(|r| r.presentation_ready)));
        assert_eq!(renderer.flushed_surfaces.borrow().len(), 1);
        assert_eq!(renderer.flushed_surfaces.borrow()[0].1, 1);

        // A wheel reversal can retire the only incoming lease after a layer
        // was returned by selection but before its next grant.
        assert!(renderer.take_settled_surface_replays().is_empty());
        layout.borrow_mut().surfaces.push(c.clone());
        renderer.refresh_layers(&[0]);
        assert!(renderer.start_surface_initialization(i32::MAX));
        assert_eq!(renderer.take_settled_surface_replays().len(), 1);
        assert_eq!(renderer.targeted_replay_scope(0), Some(vec![2]));
        renderer.defer_surface_replay(0);
        layout.borrow_mut().surfaces.pop();
        renderer.refresh_layers(&[0]);
        assert!(renderer.targeted_replay_scope(0).is_none());
        assert!(renderer.ordinary_surface_work_drained());
        assert!(
            renderer.take_settled_surface_replays().is_empty(),
            "retiring the last incoming tile must not replay all survivors"
        );
        layout.borrow_mut().surfaces.push(c.clone());
        renderer.refresh_layers(&[0]);
        assert!(renderer.start_surface_initialization(i32::MAX));
        assert_eq!(renderer.take_settled_surface_replays().len(), 1);
        renderer.defer_surface_replay(0);
        renderer.request_layer_screenshot(0, 202);
        layout.borrow_mut().surfaces.pop();
        renderer.refresh_layers(&[0]);
        assert!(renderer.targeted_replay_scope(0).is_none());
        assert!(!renderer.ordinary_surface_work_drained());
        let capture = renderer.take_settled_surface_replays();
        assert_eq!(
            capture.len(),
            1,
            "an explicit layer capture still requires submission"
        );
        assert_eq!(capture[0].regions.as_ref().unwrap().len(), 2);
        assert!(renderer.begin_surface_fallback(0));
        for (id, rect, image) in [(1, bounds, "red"), (2, second, "red")] {
            assert!(renderer.begin_node_with_bounds(0, id, 0, rect, 0));
            renderer.draw_image(0, image, rect);
            renderer.end_node(0, id);
        }
        renderer.flush(0, Rc::clone(&dirty));

        let mut captured = Vec::new();
        for _ in 0..100 {
            captured.extend(renderer.take_layer_surface_screenshots(0, 202));
            if captured.len() == 2 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
            with_target(&mut renderer, |target| {
                for tile in &mut target.renderers {
                    tile.renderer.clear();
                    tile.renderer.flush();
                }
            });
        }
        captured.sort_by(|a, b| a.key.cmp(&b.key));
        let pixels: Vec<_> = captured
            .iter()
            .map(|tile| {
                let center = 4 * (16 * tile.width + 16);
                (tile.key.as_str(), &tile.data[center..center + 4])
            })
            .collect();
        assert_eq!(
            pixels,
            [("a", &[255, 0, 0, 255][..]), ("b", &[255, 0, 0, 255][..])]
        );

        // Both tiles have current drawings. Queued work on b may cross the
        // ordinary draw deadline. A later batch on visible a still matters.
        renderer.replay_layers.borrow_mut().push(0);
        renderer.set_targeted_replay_batches(0, vec![vec![1]], HashMap::new());
        assert!(renderer.ordinary_surface_work_drained());
        layout.borrow_mut().surfaces[1].replay_priority = -1;
        assert!(!renderer.ordinary_surface_work_drained());
        layout.borrow_mut().surfaces[1].replay_priority = 10;
        renderer.set_targeted_replay_batches(0, vec![vec![1], vec![0]], HashMap::new());
        assert!(!renderer.ordinary_surface_work_drained());
        renderer.clear_targeted_replay_scope(0);
        assert!(!renderer.ordinary_surface_work_drained());
        renderer.replay_layers.borrow_mut().clear();
        let mut missing = c.clone();
        missing.replay_priority = 10;
        layout.borrow_mut().surfaces.push(missing);
        assert!(renderer.ordinary_surface_work_drained());
        layout.borrow_mut().surfaces[2].replay_priority = 0;
        assert!(!renderer.ordinary_surface_work_drained());
        layout.borrow_mut().surfaces.pop();
        renderer.changed_layers.borrow_mut().push(0);
        assert!(!renderer.ordinary_surface_work_drained());
        layout.borrow_mut().surfaces[0].replay_priority = 10;
        assert!(renderer.ordinary_surface_work_drained());
        layout.borrow_mut().surfaces[0].replay_priority = -2;
        renderer.changed_layers.borrow_mut().clear();

        #[cfg(feature = "3d")]
        {
            // The warm tile still owns node 2 even if several newer poses never
            // reached the GPU. Retiring a logical recording keeps its displayed backing.
            let moved = std::collections::HashSet::from([2, 999_999]);
            let (regions, previous) = renderer
                .invalidate_solid_tile_recordings(0, &moved)
                .unwrap();
            assert_eq!(
                regions,
                [Rect::new(0., 0., 32., 32.), Rect::new(32., 0., 64., 32.)]
            );
            assert_eq!(previous, std::collections::HashSet::from([2]));
            assert!(with_target(&mut renderer, |target| target
                .renderers
                .iter()
                .all(|tile| tile.presentation_ready)));
        }

        // Both retained scenes changed. The visible submission leaves b ready
        // to flush its latest drawing when demand crosses the tile boundary.
        renderer.mark_render_surfaces_dirty(0, [0, 1]);
        renderer.flush_visible_first(0, Rc::clone(&dirty));
        assert_eq!(renderer.flushed_surfaces.borrow().len(), 1);
        assert_eq!(renderer.flushed_surfaces.borrow()[0].1, 0);
        assert!(renderer.visible_submissions_drained());
        assert!(!renderer.submit_deferred_surface(true));
        layout.borrow_mut().surfaces[1].replay_priority = -1;
        assert!(!renderer.visible_submissions_drained());
        assert!(renderer.submit_deferred_surface(true));
        assert!(renderer.visible_submissions_drained());
        assert_eq!(renderer.flushed_surfaces.borrow()[0].1, 1);
        assert!(!renderer.submit_deferred_surface(false));
        layout.borrow_mut().surfaces[1].replay_priority = 10;
        renderer.mark_render_surfaces_dirty(0, [1]);
        renderer.flush_visible_first(0, Rc::clone(&dirty));
        assert!(renderer.submit_deferred_surface(false));
        assert!(!renderer.submit_deferred_surface(false));

        renderer.mark_render_surfaces_dirty(0, [1]);
        renderer.flush_visible_first(0, Rc::clone(&dirty));
        renderer.flush(0, Rc::clone(&dirty));
        assert_eq!(renderer.flushed_surfaces.borrow()[0].1, 1);
        assert!(!renderer.submit_deferred_surface(false));

        // A secondary cell can only take a loader repaint turn after a full
        // offscreen reclassification and a new, unique leading rank.
        renderer.mark_render_surfaces_dirty(0, [1]);
        renderer.flush_visible_first(0, Rc::clone(&dirty));
        let previous = std::mem::replace(&mut renderer.layer_outside_viewport, Box::new(|_| false));
        layout.borrow_mut().surfaces[0].replay_priority = 11;
        assert!(!renderer.submit_offscreen_lead_repaint());
        renderer.layer_outside_viewport = Box::new(|layer| layer == 0);
        layout.borrow_mut().surfaces[0].replay_priority = 7;
        assert!(!renderer.submit_offscreen_lead_repaint());
        layout.borrow_mut().surfaces[0].replay_priority = 11;
        assert!(renderer.submit_offscreen_lead_repaint());
        assert_eq!(renderer.flushed_surfaces.borrow()[0].1, 1);
        assert!(!renderer.submit_offscreen_lead_repaint());
        renderer.layer_outside_viewport = previous;
        layout.borrow_mut().surfaces[0].replay_priority = -2;

        // Layout may change repeatedly while preparation is budget-blocked.
        // Retain the submitted backing until a complete replay is admitted.
        for width in [48, 56, 64] {
            layout.borrow_mut().surfaces[0].surface.surface_width = width;
            layout.borrow_mut().surfaces[0].surface.logical_width = width as f32;
            renderer.refresh_layers(&[0]);
            with_target(&mut renderer, |target| {
                assert_eq!(target.renderers[0].renderer.surface_size(), (32, 32));
                assert!(target.renderers[0].pending_backing_resize);
            });
        }
        renderer.take_settled_surface_replays();
        assert!(!renderer.prepare_settled_surface_replay(0, &[999_999]));
        with_target(&mut renderer, |target| {
            assert_eq!(target.renderers[0].renderer.surface_size(), (32, 32));
        });
        assert!(renderer.begin_surface_recording(0));
        assert!(renderer.begin_node_with_bounds(0, 1, 0, bounds, 0));
        renderer.draw_image(0, "red", bounds);
        renderer.end_node(0, 1);
        assert!(renderer.end_surface_recording(0));
        assert!(renderer.prepare_settled_surface_replay(0, &[1]));
        renderer.flush(0, Rc::clone(&dirty));
        with_target(&mut renderer, |target| {
            assert_eq!(target.renderers[0].renderer.surface_size(), (64, 32));
            assert!(!target.renderers[0].pending_backing_resize);
            assert!(target.renderers[0].presentation_ready);
        });

        // The non-cacheable direct-tile path follows the same commit boundary.
        layout.borrow_mut().surfaces[0].surface.surface_width = 72;
        layout.borrow_mut().surfaces[0].surface.logical_width = 72.0;
        renderer.refresh_layers(&[0]);
        renderer.take_settled_surface_replays();
        with_target(&mut renderer, |target| {
            assert_eq!(target.renderers[0].renderer.surface_size(), (64, 32));
        });
        assert!(renderer.begin_surface_fallback(0));
        renderer.flush(0, Rc::clone(&dirty));
        with_target(&mut renderer, |target| {
            assert_eq!(target.renderers[0].renderer.surface_size(), (72, 32));
            assert!(!target.renderers[0].pending_backing_resize);
        });
        return;
    }
    assert_eq!(renderer.take_ready_canvas_layers(), vec![0]);
    renderer.take_replay_canvas_layer_updates();
    paint(&mut renderer, Rc::clone(&dirty));
    let publications = |renderer: &PaxGpuRenderer| {
        let mut revisions = HashMap::new();
        renderer.visit_ready_surfaces(|_, key, _, revision, _| {
            revisions.insert(key.to_string(), revision);
        });
        revisions
    };
    let before = publications(&renderer);
    assert!(before["a"] > 0 && before["b"] > 0);

    let repaint_image = |renderer: &mut PaxGpuRenderer, x| {
        let bounds = Rect::new(x + 1.0, 1.0, x + 31.0, 31.0);
        assert!(renderer.begin_node_with_bounds(0, 1, 0, bounds, 0));
        renderer.draw_image(0, "red", bounds);
        renderer.end_node(0, 1);
        renderer.flush(0, Rc::clone(&dirty));
    };
    // Visiting an empty node selects this tile but leaves its retained scene clean.
    assert!(renderer.begin_node_with_bounds(0, 100, 0, Rect::new(1.0, 1.0, 31.0, 31.0), 0));
    renderer.end_node(0, 100);
    renderer.flush(0, Rc::clone(&dirty));
    assert_eq!(
        publications(&renderer),
        before,
        "clean flush published an output"
    );
    repaint_image(&mut renderer, 32.0);
    let moved = publications(&renderer);
    assert!(moved["a"] > before["a"] && moved["b"] > before["b"]);
    repaint_image(&mut renderer, 0.0);
    let returned = publications(&renderer);
    assert!(returned["a"] > moved["a"] && returned["b"] > moved["b"]);
    renderer.clear(0);
    renderer.flush(0, Rc::clone(&dirty));
    let before = publications(&renderer);
    assert!(before["a"] > returned["a"] && before["b"] > returned["b"]);

    // A fast scroll can retarget both the visible tile and a warm neighbor.
    // The latter's previous output must not authorize a host geometry commit
    // while its new content is still queued behind the visible replay.
    layout.borrow_mut().surfaces[0].origin_x = 64.0;
    layout.borrow_mut().surfaces[1].origin_x = 0.0;
    layout.borrow_mut().surfaces[1].replay_priority = 1;
    renderer.refresh_layers(&[0]);
    let pending = publications(&renderer);
    assert_eq!(pending["a"], 0, "retarget published old visible pixels");
    assert_eq!(pending["b"], 0, "retarget published old warm pixels");
    assert_eq!(renderer.targeted_replay_scope(0), Some(vec![0]));
    renderer.take_replay_canvas_layer_updates();
    // An unrelated animation may encode the warm tile in this same flush;
    // it still does not supply the full content for its new origin.
    renderer.mark_render_surfaces_dirty(0, [1]);
    paint(&mut renderer, Rc::clone(&dirty));
    let visible = publications(&renderer);
    assert!(visible["a"] > before["a"]);
    assert_eq!(visible["b"], 0, "warm replay has not run yet");
    renderer.take_replay_canvas_layer_updates();
    paint(&mut renderer, Rc::clone(&dirty));
    assert!(publications(&renderer)["b"] > before["b"]);

    // Restore the original layout for the survivor/eviction checks below.
    layout.borrow_mut().surfaces = vec![a.clone(), b.clone()];
    renderer.refresh_layers(&[0]);
    renderer.take_replay_canvas_layer_updates();
    paint(&mut renderer, Rc::clone(&dirty));
    let context = with_target(&mut renderer, |target| {
        for tile in &mut target.renderers {
            tile.renderer.take_resource_churn_stats();
        }
        target.renderers[1].renderer.shared_gpu_context_id()
    });

    // B survives A's eviction and C's addition. Only C may be replayed or encoded.
    layout.borrow_mut().surfaces = vec![b.clone(), c.clone()];
    renderer.refresh_layers(&[0]);
    assert!(renderer.take_ready_canvas_layers().is_empty());
    assert_eq!(&*creations.borrow(), &["a", "b", "c"]);
    assert_eq!(renderer.targeted_replay_scope(0), Some(vec![1]));
    let updates = renderer.take_replay_canvas_layer_updates();
    assert_eq!(updates.len(), 1);
    assert_eq!(
        updates[0].regions,
        Some(vec![Rect::new(64.0, 0.0, 96.0, 32.0)])
    );
    with_target(&mut renderer, |target| {
        for tile in &target.renderers {
            assert_eq!(tile.renderer.shared_gpu_context_id(), context);
        }
        target.renderers[1].renderer.request_screenshot_capture(99);
    });
    paint(&mut renderer, Rc::clone(&dirty));
    with_target(&mut renderer, |target| {
        let survivor = target.renderers[0].renderer.take_resource_churn_stats();
        assert_eq!(survivor.flushes, 0);
        assert_eq!(survivor.retained_scene_resets, 0);
        assert_eq!(survivor.texture_creates, 0);
        assert_eq!(survivor.retained_nodes_considered, 0);
        // The public renderer API uses nonblocking polling. Submit small follow-up frames
        // to service the original readback callback without exposing a device solely for tests.
        let tile = &mut target.renderers[1].renderer;
        let mut frame = tile.take_screenshot_capture(99);
        for _ in 0..100 {
            if frame.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
            tile.clear();
            tile.flush();
            frame = tile.take_screenshot_capture(99);
        }
        let frame = frame.expect("new tile painted");
        assert_eq!(
            &frame.rgba[(16 * 32 + 16) * 4..(16 * 32 + 16) * 4 + 4],
            &[255, 0, 0, 255]
        );
    });

    let flushed = renderer.flushed_surfaces.borrow().clone();
    assert_eq!(flushed.len(), 1, "clean survivor was encoded");
    assert_eq!((flushed[0].0, flushed[0].1), (0, 1));
    assert_eq!(flushed[0].2.texture_creates, 0);
    assert_eq!(flushed[0].2.texture_cache_hits, 1);
    assert_eq!(flushed[0].2.retained_nodes_considered, 1);

    // Pure reordering does not reset or replay either tile.
    layout.borrow_mut().surfaces = vec![c.clone(), b.clone()];
    renderer.refresh_layers(&[0]);
    assert!(renderer.take_ready_canvas_layers().is_empty());
    assert!(renderer.take_replay_canvas_layer_updates().is_empty());
    assert_eq!(&*creations.borrow(), &["a", "b", "c"]);

    // Resize/DPR changes invalidate only the affected tile.
    let before_resize = publications(&renderer);
    layout.borrow_mut().surfaces[0].surface.dpr = [2.0, 2.0];
    layout.borrow_mut().surfaces[0].surface.surface_width = 64;
    layout.borrow_mut().surfaces[0].surface.surface_height = 64;
    renderer.refresh_layers(&[0]);
    assert_eq!(publications(&renderer)["c"], 0);
    assert_eq!(publications(&renderer)["b"], before_resize["b"]);
    assert_eq!(renderer.targeted_replay_scope(0), Some(vec![0]));
    renderer.take_replay_canvas_layer_updates();
    let hits_before = renderer.drawings.hits;
    paint(&mut renderer, Rc::clone(&dirty));
    assert!(publications(&renderer)["c"] > before_resize["c"]);
    assert!(
        renderer.drawings.hits > hits_before,
        "resized tile must reuse logical drawing"
    );
    let flushed = renderer.flushed_surfaces.borrow().clone();
    assert_eq!(flushed.len(), 1, "cached replay must leave B untouched");

    // Content work is independent of the replay scope: an update to B still lands while
    // C needs a replay, and C's cached command record survives B's unrelated update.
    layout.borrow_mut().surfaces[0].surface.dpr = [1.0, 1.0];
    layout.borrow_mut().surfaces[0].surface.surface_width = 32;
    layout.borrow_mut().surfaces[0].surface.surface_height = 32;
    renderer.refresh_layers(&[0]);
    renderer.take_replay_canvas_layer_updates();
    assert!(renderer.prepare_canvas_replay(0, &[3]).is_empty());
    let bounds = Rect::new(33.0, 1.0, 63.0, 31.0);
    assert!(renderer.begin_node_with_bounds(0, 2, 0, bounds, 0));
    renderer.draw_image_with_opacity(0, "red", bounds, 0.5);
    renderer.end_node(0, 2);
    renderer.flush(0, Rc::clone(&dirty));
    assert_eq!(renderer.flushed_surfaces.borrow().len(), 2);
    assert!(renderer.drawings.get(0, 3).is_some());

    // Retiring a node on a sleeping layer should complete in place.
    with_target(&mut renderer, LayerTarget::deactivate);
    assert!(renderer.remove_node(0, 2));
    assert!(renderer.remove_node(0, 2));
    assert!(renderer.drawings.get(0, 2).is_none());
    assert!(renderer.drawings.get(0, 3).is_some());
    with_target(&mut renderer, |target| {
        assert!(!target.active);
        for tile in &mut target.renderers {
            assert!(
                !tile.renderer.remove_node(2),
                "sleeping tile retained a deleted node"
            );
        }
        #[cfg(feature = "3d")]
        {
            let ids = HashSet::from([2, 3]);
            let mut retained = HashSet::new();
            for tile in &target.renderers {
                tile.renderer.collect_retained_nodes(&ids, &mut retained);
            }
            assert_eq!(retained, HashSet::from([3]));
        }
        target.activate();
    });
    assert!(renderer.remove_node(0, 3));

    // A cached leaf carries a complete detached alpha-source program and its clip
    // owner. Replaying it at another density must not rerun source components or
    // turn the masked image into an unmasked rectangle.
    assert!(renderer.begin_node(0, 10, 0, 0));
    renderer.save(0);
    renderer.begin_alpha_source(0, kurbo::Affine::IDENTITY, 0, 0.0);
    let source = Rect::new(40.0, 8.0, 88.0, 24.0);
    assert!(renderer.begin_node_with_bounds(0, 20, 0, source, 0));
    renderer.fill(
        0,
        source.to_path(0.1),
        &pax_runtime_api::Paint::Solid(pax_runtime_api::Color::WHITE),
    );
    renderer.end_node(0, 20);
    renderer.end_alpha_source(0);
    renderer.end_node(0, 10);
    let bounds = Rect::new(32.0, 0.0, 96.0, 32.0);
    assert!(renderer.begin_node_with_bounds(0, 50, 0, bounds, 0));
    renderer.set_node_opacity_scopes(
        0,
        50,
        &[pax_runtime_api::OpacityScope {
            node_id: 90,
            opacity: 0.5,
        }],
    );
    renderer.save(0);
    renderer.draw_image(0, "red", bounds);
    renderer.restore(0);
    renderer.end_node(0, 50);
    renderer.restore(0);
    renderer.flush(0, Rc::clone(&dirty));
    layout.borrow_mut().surfaces[0].surface.dpr = [2.0, 2.0];
    layout.borrow_mut().surfaces[0].surface.surface_width = 64;
    layout.borrow_mut().surfaces[0].surface.surface_height = 64;
    renderer.refresh_layers(&[0]);
    renderer.take_replay_canvas_layer_updates();
    assert!(!renderer.prepare_settled_surface_replay(0, &[50, 999_999]));
    assert!(
        renderer
            .pending_drawings
            .get(&0)
            .is_none_or(|p| p.is_empty()),
        "a cache miss must not queue a partial frame"
    );
    assert!(renderer.prepare_settled_surface_replay(0, &[50]));
    with_target(&mut renderer, |target| {
        target.renderers[0].renderer.request_screenshot_capture(101)
    });
    renderer.flush(0, Rc::clone(&dirty));
    with_target(&mut renderer, |target| {
        let gpu = &mut target.renderers[0].renderer;
        let mut frame = gpu.take_screenshot_capture(101);
        for _ in 0..100 {
            if frame.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
            gpu.clear();
            gpu.flush();
            frame = gpu.take_screenshot_capture(101);
        }
        let frame = frame.expect("cached mask replay readback");
        let pixel = &frame.rgba[(32 * 64 + 32) * 4..(32 * 64 + 32) * 4 + 4];
        assert!(
            (127..=128).contains(&pixel[0]) && (127..=128).contains(&pixel[3]),
            "cached opacity scope lost: {pixel:?}"
        );
        assert_eq!(&pixel[1..3], &[0, 0]);
        assert_eq!(
            frame.rgba[(4 * 64 + 4) * 4 + 3],
            0,
            "alpha clip lost during cached replay"
        );
    });

    // Replacement + failed addition keeps B live and does not repeatedly allocate.
    let replacement = entry("c", "c:2", 64.0);
    layout.borrow_mut().surfaces = vec![b.clone(), replacement];
    fail.set(true);
    renderer.refresh_layers(&[0]);
    with_target(&mut renderer, |target| {
        assert_eq!(target.renderers.len(), 1)
    });
    renderer.refresh_layers(&[0]);
    assert!(renderer.take_ready_canvas_layers().is_empty());
    assert_eq!(&*creations.borrow(), &["a", "b", "c"]);
    fail.set(false);
    layout.borrow_mut().surfaces[1].origin_y = 1.0; // a new layout permits retry
    renderer.refresh_layers(&[0]);
    renderer.take_ready_canvas_layers();
    assert_eq!(&*creations.borrow(), &["a", "b", "c", "c"]);
    assert_eq!(renderer.targeted_replay_scope(0), Some(vec![1]));

    // A canvas removed while creation awaits is never published. A replacement generation
    // with the same key is initialized in the bounded completion drain, leaving B untouched.
    layout.borrow_mut().surfaces = vec![b.clone()];
    renderer.refresh_layers(&[0]);
    renderer.take_replay_canvas_layer_updates();
    layout.borrow_mut().surfaces.push(c.clone());
    *after_creation.borrow_mut() = Some(LayerSurfaceLayout {
        surfaces: vec![b.clone(), entry("c", "c:2", 64.0)],
        active: true,
    });
    renderer.refresh_layers(&[0]);
    renderer.take_ready_canvas_layers();
    with_target(&mut renderer, |target| {
        assert_eq!(target.renderers.len(), 2);
        assert_eq!(target.renderers[1].host_signature, "c:2");
        assert_eq!(
            target.renderers[0].renderer.shared_gpu_context_id(),
            context
        );
    });
    assert_eq!(renderer.targeted_replay_scope(0), Some(vec![1]));
    assert_eq!(&*creations.borrow(), &["a", "b", "c", "c", "c", "c"]);

    let weak_context = with_target(&mut renderer, |target| {
        Rc::downgrade(&target.renderers[0].renderer.shared_gpu_context())
    });
    // Desktop residency makes an offscreen layer inactive and removes every
    // backing. Reentry must repaint even when no application node changed.
    layout.borrow_mut().active = false;
    layout.borrow_mut().surfaces.clear();
    renderer.refresh_layers(&[0]);
    with_target(&mut renderer, |target| assert!(target.renderers.is_empty()));
    assert!(
        weak_context.upgrade().is_none(),
        "empty layer retained its GPU context"
    );
    assert!(renderer.targeted_replay_scope(0).is_none());
    renderer.take_replay_canvas_layer_updates();
    dirty.borrow_mut()[0] = false;
    layout.borrow_mut().active = true;
    layout.borrow_mut().surfaces = vec![b];
    renderer.refresh_layers(&[0]);
    assert!(renderer.take_ready_canvas_layers().is_empty());
    assert_eq!(&*creations.borrow(), &["a", "b", "c", "c", "c", "c", "b"]);
    let updates = renderer.take_replay_canvas_layer_updates();
    assert_eq!(updates.len(), 1, "reactivated layer must request replay");
    assert_eq!(updates[0].layer, 0);
    assert_eq!(
        updates[0].regions, None,
        "reactivation requires full replay"
    );
    with_target(&mut renderer, |target| {
        assert!(target.active);
        target.renderers[0].renderer.request_screenshot_capture(100);
    });
    paint(&mut renderer, Rc::clone(&dirty));
    with_target(&mut renderer, |target| {
        let tile = &mut target.renderers[0].renderer;
        let mut frame = tile.take_screenshot_capture(100);
        for _ in 0..100 {
            if frame.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
            tile.clear();
            tile.flush();
            frame = tile.take_screenshot_capture(100);
        }
        let frame = frame.expect("reentered tile painted");
        assert_eq!(
            &frame.rgba[(16 * 32 + 16) * 4..(16 * 32 + 16) * 4 + 4],
            &[255, 0, 0, 255],
            "a clean application must recover its tile pixels after reentry",
        );
    });
}
