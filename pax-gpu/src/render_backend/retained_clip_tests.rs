//! Hardware regression coverage for retained image/vector clip ordering.
//! Run with `cargo test -p pax-gpu retained_clip_pixels -- --ignored` on macOS.

use super::*;
use crate::{point, Angle, Color, Fill, Path, Vector2D, WgpuRenderer};
use objc2::{
    msg_send,
    runtime::{AnyClass, AnyObject},
};

#[link(name = "QuartzCore", kind = "framework")]
extern "C" {}

struct MetalLayer(*mut AnyObject);

#[test]
#[ignore = "requires a macOS Metal device"]
fn first_vector_batch_draws_into_a_new_surface() {
    for mirror in [false, true] {
        let layer = MetalLayer::new();
        let mut backend = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer(
                layer.0.cast(),
                RenderConfig::new(true, 64, 64, [1., 1.]),
            )
        })
        .unwrap();
        if mirror {
            backend.surface_config.usage.remove(TextureUsages::COPY_SRC);
        }
        let device = backend.device.clone();
        let errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let mut renderer = WgpuRenderer::new(backend);
        for id in 0..64 {
            let x = (id % 8) as f32 * 8.;
            let y = (id / 8) as f32 * 8.;
            let red = (id % 2) as f32;
            renderer.begin_node(id, id as i32, 0);
            renderer.fill_path(
                rect(x, y, 5., 5.),
                Fill::Solid(Color::rgba(red, 0., 1. - red, 1.)),
            );
            renderer.end_node(id);
        }
        renderer.request_screenshot_capture(0);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        assert_eq!(renderer.take_resource_churn_stats().vector_batch_flushes, 1);
        let frame = renderer.take_screenshot_capture(0).unwrap();
        for id in 0..64 {
            let x = (id % 8) * 8;
            let y = (id / 8) * 8;
            let red = (id % 2) as u8 * 255;
            assert_pixel(&frame, x + 2, y + 2, [red, 0, 255 - red, 255]);
            assert_pixel(&frame, x + 6, y + 6, [0; 4]);
        }
        assert!(pollster::block_on(errors.pop()).is_none());
    }
}

fn triangle(x: f32, color: [f32; 4]) -> PrimitiveBatch<'static> {
    PrimitiveBatch {
        buffers: CpuBuffers {
            geometry: VertexBuffers {
                vertices: [[0., 4.], [8., 4.], [0., 12.]]
                    .map(|position| GpuVertex {
                        position,
                        ..Default::default()
                    })
                    .to_vec(),
                indices: vec![0, 1, 2],
            },
            primitives: vec![GpuPrimitive {
                transform_id: 1,
                ..Default::default()
            }],
            transforms: vec![
                GpuTransform::default(),
                Transform2D::translation(x, 0.).into(),
            ],
            colors: vec![GpuColor { color }],
            gradients: Vec::new(),
            mesh_paints: Vec::new(),
            materials: vec![GpuMaterial::default()],
        },
        segments: vec![PrimitiveBatchSegment {
            alpha_mask: None,
            stencil_depth: 0,
            clips: Vec::new(),
            scissor: None,
            index_start: 0,
            index_count: 3,
        }],
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn lazy_batch_buffers_keep_earlier_draws_across_growth() {
    let layer = MetalLayer::new();
    let config = || RenderConfig::new(true, 32, 32, [1., 1.]);
    let surface = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(layer.0.cast(), config())
    })
    .unwrap();
    let device = surface.device.clone();
    let errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
    for mirror in [false, true] {
        let mut tile = RenderBackend::to_texture(
            surface.shared_context(),
            TextureFormat::Rgba8Unorm,
            config().with_multisampling(mirror),
        )
        .unwrap();
        if mirror {
            // The first triangle must already fit its padded upload.
            tile.config.vertex_buffer_size = 2;
            tile.config.index_buffer_size = 2;
            tile.surface_config.usage.remove(TextureUsages::COPY_SRC);
            tile.staging_belt =
                OrderedUploads::queued(device.clone(), tile.queue.clone(), STAGING_BELT_CHUNK_SIZE);
        }
        assert!(tile.batch_buffers.is_none());
        tile.clear();
        tile.render_primitive_batches(&mut []);
        tile.present();
        assert!(tile.batch_buffers.is_none());
        tile.clear();
        draw_test_patch(&mut tile, 4., [255; 4]);
        tile.present();
        assert!(tile.batch_buffers.is_none());

        let draw = |tile: &mut RenderBackend, id, batches: &mut [PrimitiveBatch<'_>]| {
            tile.clear();
            tile.request_screenshot_capture(id);
            assert_eq!(tile.should_render_capture_target(), mirror);
            tile.render_primitive_batches(batches);
            tile.present();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let frame = tile.take_screenshot_capture(id).unwrap();
            assert_pixel(&frame, 5, 6, [255, 0, 0, 255]);
            if batches.len() == 2 {
                assert_pixel(&frame, 17, 6, [0, 255, 0, 255]);
            }
            assert_pixel(&frame, 29, 6, [0; 4]);
        };
        let red = || triangle(4., [1., 0., 0., 1.]);
        let green = || triangle(16., [0., 1., 0., 1.]);
        draw(&mut tile, 1, &mut [red()]);
        let initial = tile.batch_buffers.as_ref().unwrap();
        let vertices = initial.vertex_buffer.clone();
        let indices = initial.index_buffer.clone();
        let bindings = initial.bind_group.clone();
        let transforms = initial.transform_bind_group.clone();
        draw(&mut tile, 2, &mut [red()]);
        let reused = tile.batch_buffers.as_ref().unwrap();
        assert_eq!(reused.vertex_buffer, vertices);
        assert_eq!(reused.index_buffer, indices);
        assert_eq!(reused.bind_group, bindings);

        // The earlier draw is still encoded when the second outgrows its buffers.
        let mut wide = green();
        wide.buffers.geometry.vertices.resize(
            tile.config.vertex_buffer_size as usize + 1,
            GpuVertex::default(),
        );
        wide.buffers
            .geometry
            .indices
            .resize(tile.config.index_buffer_size as usize + 1, 0);
        draw(&mut tile, 3, &mut [red(), wide]);
        let grown = tile.batch_buffers.as_ref().unwrap();
        assert_eq!(grown.vertex_buffer.size(), vertices.size() * 2);
        assert_eq!(grown.index_buffer.size(), indices.size() * 2);
        assert_eq!(grown.bind_group, bindings);
        assert_eq!(grown.transform_bind_group, transforms);

        // Exercise the oversized-single-node fallback without exceeding a transform page.
        let mut many = green();
        many.buffers
            .primitives
            .resize(MAX_BATCH_PRIMITIVES + 1, GpuPrimitive::default());
        many.buffers
            .colors
            .resize(MAX_BATCH_COLORS + 1, GpuColor::default());
        many.buffers
            .gradients
            .resize(MAX_BATCH_GRADIENTS + 1, GpuGradient::default());
        many.buffers
            .materials
            .resize(MAX_BATCH_MATERIALS + 1, GpuMaterial::default());
        many.buffers
            .transforms
            .resize(TRANSFORMS_PER_PAGE, GpuTransform::default());
        // Read the final supported primitive and color through the new bindings.
        let last = MAX_BATCH_PRIMITIVES - 1;
        many.buffers.primitives.swap(0, last);
        many.buffers.colors.swap(0, MAX_BATCH_COLORS - 1);
        many.buffers.primitives[last].fill_id = (MAX_BATCH_COLORS - 1) as u16;
        many.buffers.primitives[last].material_id = (MAX_BATCH_MATERIALS - 1) as u32;
        for vertex in &mut many.buffers.geometry.vertices {
            vertex.prim_id = last as u32;
        }
        draw(&mut tile, 4, &mut [red(), many]);
        let rebound = tile.batch_buffers.as_ref().unwrap();
        assert_ne!(rebound.bind_group, bindings);
        assert_eq!(rebound.transform_bind_group, transforms);
    }
    assert!(pollster::block_on(errors.pop()).is_none());
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn retained_vector_uniform_tiers_preserve_pixels_and_updates() {
    let render = |full: bool, mirror: bool, pack: bool| {
        let layer = MetalLayer::new();
        let mut config = RenderConfig::new(true, 128, 128, [1., 1.]);
        config.force_full_vector_uniforms = full;
        config.pack_vector_buffers = pack;
        config.required_limits = Some(wgpu::Limits {
            max_storage_buffers_per_shader_stage: 1,
            max_storage_buffer_binding_size: 128 * 1024 * 1024,
            ..wgpu::Limits::downlevel_webgl2_defaults()
        });
        let mut backend = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer(layer.0.cast(), config)
        })
        .unwrap();
        backend.staging_belt = OrderedUploads::queued(
            backend.device.clone(),
            backend.queue.clone(),
            STAGING_BELT_CHUNK_SIZE,
        );
        if mirror {
            backend.surface_config.usage.remove(TextureUsages::COPY_SRC);
        }
        let context = Rc::clone(&backend.context);
        let device = backend.device.clone();
        let errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let mut renderer = WgpuRenderer::new(backend);
        let mut frames = Vec::new();
        let mut allocated = Vec::new();
        // Cross both bank boundaries and the capacity boundary, then mutate
        // fill data without growing. The final shrink reuses a full resource.
        for (step, count) in [1, 16, 17, 32, 33, 257, 512, 32].into_iter().enumerate() {
            let mut commands = CommandBatch::default();
            for update in 0..2 {
                let frame = (step * 2 + update) as u32;
                renderer.begin_node(1, 0, 0);
                renderer.save();
                renderer.transform(Transform2D::translation(0.25, 0.5));
                renderer.clip(rect(1.5, 1.5, 120., 120.));
                for i in 0..count {
                    renderer.fill_path_with_opacity(
                        rect((i % 32) as f32 * 3.5, (i / 32) as f32 * 6., 3., 5.),
                        Fill::Solid(Color::rgba(
                            i as f32 / 512.,
                            0.4 + update as f32 * 0.3,
                            0.8,
                            1.,
                        )),
                        0.7,
                    );
                }
                renderer.restore();
                renderer.end_node(1);
                // Mix both tiers in the same retained pass. An image also
                // prevents the all-vector immediate-batch shortcut.
                for (id, n, y) in [(2, 33, 105.), (3, 1, 112.)] {
                    renderer.begin_node(id, id as i32, 0);
                    for i in 0..n {
                        renderer.fill_path(
                            rect(i as f32 * 3., y, 2., 4.),
                            Fill::Solid(Color::rgba(1., 1., 1., 1.)),
                        );
                    }
                    renderer.end_node(id);
                }
                renderer.begin_node(4, 4, 0);
                renderer.draw_image(
                    "tier-pixel",
                    0,
                    &Image {
                        rgba: vec![0, 0, 255, 255],
                        pixel_width: 1,
                        pixel_height: 1,
                    },
                    Box2D::new(point(120., 120.), point(128., 128.)),
                );
                renderer.end_node(4);
                renderer.request_screenshot_capture(frame);
                renderer.flush_deferred();
                commands.append(&mut renderer.take_pending_command_buffers());
                let stats = renderer.take_resource_churn_stats();
                if update == 1 {
                    assert_eq!(stats.vector_resource_creates, 0);
                    assert!(stats.vector_resource_update_bytes > 0);
                }
                allocated.push(stats.vector_resource_create_bytes);
            }
            // Uploads for the second version must not alter the first capture.
            renderer.submit_command_buffers(commands);
            renderer.complete_submitted_work();
            renderer.present_deferred_frame();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            for frame in (step * 2)..(step * 2 + 2) {
                let pixels = renderer.take_screenshot_capture(frame as u32).unwrap();
                assert_pixel(&pixels, 124, 124, [0, 0, 255, 255]);
                assert!(pixels.rgba.iter().filter(|&&b| b != 0).count() > 300);
                frames.push(pixels.rgba);
            }
        }
        assert!(pollster::block_on(errors.pop()).is_none());
        assert_eq!(
            context.vector_pipelines.borrow().len(),
            if full { 1 } else { 2 }
        );
        (frames, allocated)
    };
    for mirror in [false, true] {
        let full = render(true, mirror, false);
        let compact = render(false, mirror, false);
        assert!(
            render(true, mirror, true) == full,
            "full packed, mirror={mirror}"
        );
        assert!(
            render(false, mirror, true) == compact,
            "compact packed, mirror={mirror}"
        );
        assert_eq!(full.0, compact.0, "mirror={mirror}");
        // First frame contains two small draws and one full-capacity draw.
        assert_eq!(
            full.1[0] - compact.1[0],
            (2 * (512 - 32)
                * (std::mem::size_of::<GpuPrimitive>()
                    + std::mem::size_of::<GpuColor>()
                    + std::mem::size_of::<GpuMaterial>())) as u64
        );
        assert_eq!(
            full.1[8..],
            compact.1[8..],
            "large draws retain full capacity"
        );
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn opaque_scope_batching_matches_split_pass_pixels() {
    use pax_runtime_api::OpacityScope;

    let render = |mirror: bool, split: bool, spatial: bool| {
        let layer = MetalLayer::new();
        let mut backend = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer(
                layer.0.cast(),
                RenderConfig::new(true, 96, 64, [1., 1.]),
            )
        })
        .unwrap();
        let device = backend.device.clone();
        let errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
        if mirror {
            backend.surface_config.usage.remove(TextureUsages::COPY_SRC);
        }
        let mut renderer = WgpuRenderer::new(backend);
        renderer.split_opaque_batches = split;
        let mut frames = Vec::new();
        let mut flushes = Vec::new();
        let mut captures = Vec::new();
        // An initially bypassed group later needs scratch, then remains resident at
        // alpha one. Its siblings must never move across that composition boundary.
        for (frame, alpha) in [1., 0.5, 1., 0.25].into_iter().enumerate() {
            renderer.opaque_batch_flushes = 0;
            for id in 0..12 {
                renderer.begin_node(id, id as i32, 0);
                let mut scopes = vec![OpacityScope {
                    node_id: 100,
                    opacity: 1.,
                }];
                if (3..9).contains(&id) {
                    scopes.push(OpacityScope {
                        node_id: 200,
                        opacity: alpha,
                    });
                    if (5..7).contains(&id) {
                        scopes.push(OpacityScope {
                            node_id: 201,
                            opacity: alpha,
                        });
                    }
                }
                scopes.push(OpacityScope {
                    node_id: 1000 + id,
                    opacity: 1.,
                });
                renderer.set_node_opacity_scopes(id, &scopes);
                #[cfg(feature = "3d")]
                if spatial {
                    // Coplanar fragment plans still carry occurrence-local clips.
                    renderer.set_node_depth_plane(id, Some(pax_runtime_api::DepthPlane::default()));
                }
                renderer.save();
                renderer.clip(rect(2. + (id % 3) as f32, 2., 88., 60.));
                if id % 2 == 0 {
                    let mut clip = Path::builder();
                    clip.begin(point(1., 1.));
                    clip.line_to(point(95., 12.));
                    clip.line_to(point(70., 64.));
                    clip.line_to(point(1., 58.));
                    clip.close();
                    renderer.clip(clip.build());
                }
                if id % 3 == 0 {
                    renderer.clip_alpha(
                        vec![crate::AlphaMaskPaint {
                            path: rect(5., 4., 80., 52.),
                            transform: Transform2D::identity(),
                            fill: Fill::Solid(Color::rgba(1., 1., 1., 1.)),
                            opacity: 0.75,
                            composition: None,
                        }],
                        0.,
                    );
                }
                let x = id as f32 * 5.;
                if id % 4 == 0 {
                    renderer.draw_image(
                        "batch-image",
                        0,
                        &Image {
                            rgba: vec![200, 100, 255, 180],
                            pixel_width: 1,
                            pixel_height: 1,
                        },
                        Box2D::new(point(x, 3.), point(x + 30., 61.)),
                    );
                } else {
                    renderer.fill_path(
                        rect(x, 6., 30., 50.),
                        Fill::Solid(Color::rgba((id % 3) as f32 / 2., 0.6, 0.2, 0.6)),
                    );
                }
                renderer.restore();
                renderer.end_node(id);
            }
            renderer.request_screenshot_capture(frame as u32);
            // Exercise ordered commands detached from the renderer before submission.
            renderer.flush_deferred();
            let commands = renderer.take_pending_command_buffers();
            renderer.submit_command_buffers(commands);
            renderer.complete_submitted_work();
            renderer.present_deferred_frame();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            frames.push(renderer.take_screenshot_capture(frame as u32).unwrap().rgba);
            flushes.push(renderer.opaque_batch_flushes);
            let stats = renderer.take_resource_churn_stats();
            captures.push((stats.opacity_group_renders, stats.opacity_group_cache_hits));
        }
        assert!(pollster::block_on(errors.pop()).is_none());
        assert!(frames[0].iter().any(|b| *b != 0));
        if !spatial {
            assert_eq!(flushes[0], if split { 12 } else { 1 });
        }
        assert_eq!(captures[0].0, 0);
        assert_eq!(captures[1].0, 2);
        if !spatial {
            assert!(
                captures[2].1 > 0,
                "resident fade-to-one must still use its cache"
            );
        }
        (frames, flushes, captures)
    };
    for mirror in [false, true] {
        for spatial in [false, true] {
            if spatial && !cfg!(feature = "3d") {
                continue;
            }
            let split = render(mirror, true, spatial);
            let batched = render(mirror, false, spatial);
            for (frame, (before, after)) in split.0.iter().zip(&batched.0).enumerate() {
                assert_eq!(
                    before, after,
                    "mirror={mirror}, spatial={spatial}, frame={frame}"
                );
            }
            assert_eq!(
                split.2, batched.2,
                "capture residency and reuse must be unchanged"
            );
            assert!(
                batched.1[1] < split.1[1],
                "nested children should batch too"
            );
        }
    }
}

fn draw_test_patch(tile: &mut RenderBackend, x: f32, rgba: [u8; 4]) {
    draw_test_patch_with_finish(tile, x, rgba, false);
}

fn draw_test_patch_with_finish(
    tile: &mut RenderBackend,
    x: f32,
    rgba: [u8; 4],
    finish_surface: bool,
) {
    let (texture, _) = tile.create_cached_texture("tile test", x as u64, &rgba, 1, 1);
    let draw = tile.create_image_draw(
        "tile test".into(),
        Transform2D::identity(),
        Box2D::new(point(x, 4.), point(x + 8., 12.)),
        1.0,
    );
    let stencil_index = tile.get_clip_depth();
    let run = RetainedBatchRun {
        alpha_mask: None,
        stencil_index,
        scissor: None,
        draws: vec![RetainedDraw::Image {
            texture: &texture,
            draw: &draw,
        }],
    };
    tile.draw_retained_segments(
        vec![RetainedBatchSegment {
            run,
            stencil_depth: stencil_index,
            clips: Vec::new(),
        }],
        finish_surface,
    );
}

fn push_test_clip(tile: &mut RenderBackend, left: f32, right: f32) {
    let points = [[left, 0.], [right, 0.], [right, 32.], [left, 32.]];
    let geometry = VertexBuffers {
        vertices: points.map(|position| stencil::Vertex { position }).to_vec(),
        indices: vec![0, 1, 2, 0, 2, 3],
    };
    tile.update_scene_clip_transforms(&[GpuTransform::default()]);
    tile.sync_stencil_stack(
        0,
        &[stencil::SceneClipDraw {
            draw: stencil::ClipDraw {
                clip_id: 0,
                geometry_signature: 17,
                geometry: &geometry,
            },
            raster_bounds: None,
        }],
    );
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn retained_tiles_share_color_samples_only_between_complete_frames() {
    let layer = MetalLayer::new();
    let config = || RenderConfig::new(true, 32, 32, [1., 1.]).with_reduced_attachment_memory(true);
    let surface = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(layer.0.cast(), config())
    })
    .unwrap();
    let device = surface.device.clone();
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let tile = || {
        let mut t = RenderBackend::to_texture(
            surface.shared_context(),
            TextureFormat::Rgba8Unorm,
            config(),
        )
        .unwrap();
        t.enable_shared_surface_samples();
        t
    };
    let capture = |tile: &mut RenderBackend, id| {
        tile.request_screenshot_capture(id);
        tile.present();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        tile.take_screenshot_capture(id).unwrap()
    };
    let samples = |t: &RenderBackend| t.multisampled_target.get().unwrap().texture().clone();
    let mut a = tile();
    let mut b = tile();
    a.clear();
    // Start the retained draw before the standalone clip sync. Both
    // attachments must stay exclusive through all subsequent partial work.
    draw_test_patch(&mut a, 20., [255; 4]);
    push_test_clip(&mut a, 7., 27.);
    draw_test_patch(&mut a, 4., [255, 0, 0, 255]);
    a.finish_frame();
    let shared = samples(&a);
    assert_eq!(shared.sample_count(), 4);
    assert_eq!(a.try_release_surface_scratch(), SurfaceScratchRelease::Busy);

    // Even after resolve and submission, the drawable can receive partial paint.
    a.submit_pending_commands();
    b.clear();
    draw_test_patch(&mut b, 1., [0, 255, 0, 255]);
    let private = samples(&b);
    assert_ne!(private, shared);
    let color = 32 * 32 * 4 * 4;
    let stencil = 32 * 32 * 4 * if cfg!(feature = "3d") { 4 } else { 1 };
    assert_eq!(b.exclusive_surface_scratch_bytes(), color + stencil);
    assert_pixel(&capture(&mut b, 1), 3, 6, [0, 255, 0, 255]);

    // A busy shared slot left b with private samples. Clearing those samples
    // must publish the same empty tile as a clear with no resident samples.
    b.clear();
    let cleared = capture(&mut b, 7);
    assert_eq!(samples(&b), private);
    assert!(cleared.rgba.iter().all(|&byte| byte == 0));
    assert!(b.last_output_clear);

    // A partial draw can still replace the clear before presentation.
    b.clear();
    b.finish_frame();
    assert!(b.active_frame.as_ref().unwrap().transparent_clear.get());
    draw_test_patch(&mut b, 11., [255, 255, 0, 255]);
    let repainted = capture(&mut b, 8);
    assert!(!b.last_output_clear);
    assert_pixel(&repainted, 3, 6, [0; 4]);
    assert_pixel(&repainted, 14, 6, [255, 255, 0, 255]);

    draw_test_patch(&mut a, 16., [0, 0, 255, 255]);
    let first = capture(&mut a, 2);
    assert_pixel(&first, 5, 6, [0; 4]);
    assert_pixel(&first, 8, 6, [255, 0, 0, 255]);
    assert_pixel(&first, 18, 6, [0, 0, 255, 255]);
    assert_eq!(samples(&b), private);
    assert_eq!(
        b.try_release_surface_scratch(),
        SurfaceScratchRelease::Released
    );

    b.clear();
    draw_test_patch(&mut b, 22., [255, 0, 255, 255]);
    assert_eq!(samples(&b), shared);
    let second = capture(&mut b, 3);
    assert_pixel(&second, 8, 6, [0; 4]);
    assert_pixel(&second, 18, 6, [0; 4]);
    assert_pixel(&second, 29, 6, [255, 0, 255, 255]);
    assert_eq!(
        a.surface_scratch_bytes() + b.surface_scratch_bytes(),
        color + stencil
    );
    assert_eq!(a.exclusive_surface_scratch_bytes(), 0);
    assert_eq!(b.exclusive_surface_scratch_bytes(), 0);

    // A transparent clear must not load a previous borrower's samples.
    a.clear();
    a.finish_frame();
    assert!(a.multisampled_target.get().is_none());
    draw_test_patch(&mut a, 2., [0, 255, 255, 255]);
    let partial = capture(&mut a, 4);
    assert_pixel(&partial, 5, 6, [0, 255, 255, 255]);
    assert_pixel(&partial, 29, 6, [0; 4]);
    assert_eq!(
        a.try_release_surface_scratch(),
        SurfaceScratchRelease::Released
    );

    assert_eq!(b.exclusive_surface_scratch_bytes(), color + stencil);

    // The first group after a promotion can draw into the borrowed samples,
    // then hand them back to the clearing parent for its composite.
    let bounds = ScissorRect {
        min_x: 0.,
        min_y: 0.,
        max_x: 32.,
        max_y: 32.,
    };
    let key = capture::CaptureKey::Opacity(1, 0);
    a.clear();
    assert!(a.begin_bounded_capture(bounds));
    draw_test_patch(&mut a, 12., [255, 0, 0, 255]);
    a.end_capture(key, 1, bounds);
    assert_eq!(samples(&a), shared);
    assert!(!a.capture_attachments_for_test().0);
    a.draw_capture(key, 0.5);
    let faded = capture(&mut a, 5);
    assert_pixel(&faded, 14, 6, [128, 0, 0, 128]);
    assert_pixel(&faded, 29, 6, [0; 4]);

    // The same full-size group can be the first draw on a single-sample
    // tile. Only the stencil is shareable in that case.
    let mut single = RenderBackend::to_texture(
        surface.shared_context(),
        TextureFormat::Rgba8Unorm,
        config().with_multisampling(false),
    )
    .unwrap();
    single.enable_shared_surface_samples();
    single.clear();
    assert!(single.begin_bounded_capture(bounds));
    draw_test_patch(&mut single, 12., [255, 0, 0, 255]);
    single.end_capture(key, 1, bounds);
    assert!(single.multisampled_target.get().is_none());
    assert!(!single.capture_attachments_for_test().0);
    single.draw_capture(key, 0.5);
    assert_pixel(&capture(&mut single, 8), 14, 6, [128, 0, 0, 128]);

    // Lose the lease before submitting. The queued draw must retain the
    // backing even after the final renderer has retired its slot.
    b.clear();
    draw_test_patch(&mut b, 10., [255, 255, 0, 255]);
    assert_eq!(samples(&b), shared);
    b.finish_frame();
    let detached = b.take_pending_command_buffers();
    assert!(!detached.is_empty());
    // Resize can abandon the current frame without changing its dimensions.
    b.resize_surface(32, 32);
    assert_eq!(b.surface_scratch_bytes(), 0);
    assert!(!b.stencil_renderer.has_attachment());
    b.resize(40, 32);
    drop(a);
    b.submit_command_buffers(detached);
    b.clear();
    draw_test_patch(&mut b, 14., [255, 255, 255, 255]);
    assert_eq!(samples(&b).width(), 40);
    assert_pixel(&capture(&mut b, 6), 16, 6, [255; 4]);
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn retained_vectors_defer_stencil_until_a_clip_in_the_surface_or_capture() {
    use pax_runtime_api::OpacityScope;

    let layer = MetalLayer::new();
    let config = || RenderConfig::new(true, 32, 32, [1., 1.]);
    let surface = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(layer.0.cast(), config())
    })
    .unwrap();
    let device = surface.device.clone();
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let render = |config: RenderConfig, mirror: bool| {
        let deferred = config.reduce_attachment_memory;
        let mut tile =
            RenderBackend::to_texture(surface.shared_context(), TextureFormat::Rgba8Unorm, config)
                .unwrap();
        assert_eq!(tile.sample_count, 4);
        if mirror {
            tile.surface_config.usage.remove(TextureUsages::COPY_SRC);
        }
        let mut renderer = WgpuRenderer::new(tile);
        let mut frames = Vec::new();
        for frame in 0..5 {
            let fading = (1..=3).contains(&frame);
            let clipped = frame >= 2;
            let sibling = frame >= 3;
            if frame == 3 {
                // This time the group must leave its painted sibling intact.
                // Move the red edge as well to force a fresh capture.
                renderer.begin_node(3, 0, 0);
                renderer.fill_path(
                    rect(20., 20., 12., 12.),
                    Fill::Solid(Color::rgba(0., 0., 1., 1.)),
                );
                renderer.end_node(3);
            }
            renderer.begin_node(1, 1, 0);
            let fade = [OpacityScope {
                node_id: 2,
                opacity: 0.5,
            }];
            renderer.set_node_opacity_scopes(1, if fading { &fade } else { &[] });
            renderer.save();
            if clipped {
                let mut clip = Path::builder();
                clip.begin(point(0., 0.));
                clip.line_to(point(32., 0.));
                clip.line_to(point(0., 32.));
                clip.close();
                renderer.clip(clip.build());
            }
            renderer.fill_path(
                rect(0., 0., if sibling { 28.5 } else { 29.5 }, 32.),
                Fill::Solid(Color::rgba(1., 0., 0., 1.)),
            );
            renderer.restore();
            renderer.end_node(1);
            renderer.request_screenshot_capture(frame);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let image = renderer.take_screenshot_capture(frame).unwrap();
            let a = if fading { 128 } else { 255 };
            let red = [a, 0, 0, a];
            assert_pixel(&image, 8, 8, red);
            let corner = match (sibling, clipped) {
                (true, _) => [0, 0, 255, 255],
                (_, true) => [0; 4],
                _ => red,
            };
            assert_pixel(&image, 25, 22, corner);
            if frame == 0 {
                let edge_alpha = image.rgba[(8 * 32 + 29) * 4 + 3];
                assert!(edge_alpha.abs_diff(128) <= 1);
            }
            // The mirror needs the original pipeline from the first draw.
            let color_bytes = 32 * 32 * 4 * 4;
            if !deferred || mirror || frame == 4 {
                assert!(renderer.surface_scratch_bytes() > color_bytes);
            } else {
                assert_eq!(renderer.surface_scratch_bytes(), color_bytes);
            }
            if fading {
                assert!(!renderer.capture_scratch_sizes_for_test().is_empty());
                let (color, stencil) = renderer.capture_attachments_for_test();
                assert_eq!(
                    color,
                    !deferred || sibling,
                    "frame {frame}, mirror {mirror}"
                );
                assert_eq!(stencil, !deferred || clipped);
            }
            frames.push(image.rgba);
        }
        frames
    };
    let reference = render(config(), false);
    assert!(surface
        .context
        .vector_pipelines
        .borrow()
        .keys()
        .all(|key| key.2 != VectorPass::ColorOnly));
    for mirror in [false, true] {
        let actual = render(config().with_reduced_attachment_memory(true), mirror);
        assert_eq!(actual, reference);
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn transform_pages_wait_for_a_draw_and_preserve_clip_updates() {
    let layer = MetalLayer::new();
    let surface = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 32, 32, [1., 1.]),
        )
    })
    .unwrap();
    let device = &surface.device;
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let geometry = VertexBuffers {
        vertices: [[0., 0.], [4., 0.], [4., 32.], [0., 32.]]
            .map(|position| stencil::Vertex { position })
            .to_vec(),
        indices: vec![0, 1, 2, 0, 2, 3],
    };
    for multisampling in [false, true] {
        let mut tile = RenderBackend::to_texture(
            surface.shared_context(),
            TextureFormat::Rgba8Unorm,
            RenderConfig::new(true, 32, 32, [1., 1.]).with_multisampling(multisampling),
        )
        .unwrap();
        tile.clear_color = wgpu::Color::TRANSPARENT;
        let draw = |tile: &mut RenderBackend, frame, clip_id, x: usize| {
            tile.clear();
            tile.sync_stencil_stack(
                0,
                &[stencil::SceneClipDraw {
                    draw: stencil::ClipDraw {
                        clip_id,
                        geometry_signature: 17,
                        geometry: &geometry,
                    },
                    raster_bounds: None,
                }],
            );
            draw_test_patch(tile, 0., [255; 4]);
            tile.request_screenshot_capture(frame);
            tile.present();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let image = tile.take_screenshot_capture(frame).unwrap();
            for i in 0..8 {
                assert_pixel(
                    &image,
                    i,
                    6,
                    if (x..x + 4).contains(&i) {
                        [255; 4]
                    } else {
                        [0; 4]
                    },
                );
            }
        };

        let second = TRANSFORMS_PER_PAGE;
        let mut transforms = vec![GpuTransform::default(); second + 1];
        tile.update_scene_transforms(&transforms);
        tile.update_scene_clip_transforms(&transforms);
        transforms[second].transform[2][0] = 4.;
        tile.update_scene_transforms(&transforms);
        tile.update_scene_clip_transforms(&transforms);
        tile.clear();
        tile.present();
        assert!(tile.stencil_renderer.resident_transform_pages().is_empty());
        assert!(tile.scene_transforms.resident_pages().is_empty());

        // A shorter update leaves the pending second page intact.
        transforms[0].transform[2][0] = 2.;
        tile.update_scene_transforms(&transforms[..1]);
        tile.update_scene_clip_transforms(&transforms[..1]);
        draw(&mut tile, 1, second as u32, 4);
        assert_eq!(tile.stencil_renderer.resident_transform_pages(), [1]);
        assert_eq!(
            tile.try_release_surface_scratch(),
            SurfaceScratchRelease::Released
        );
        transforms[second].transform[2][0] = 1.;
        tile.update_scene_clip_transforms(&transforms);
        draw(&mut tile, 2, second as u32, 1);
        // An untouched slot on the second page still has its identity.
        draw(&mut tile, 3, second as u32 + 1, 0);
        assert_eq!(tile.stencil_renderer.resident_transform_pages(), [1]);
        draw(&mut tile, 4, 0, 2);
        assert_eq!(tile.stencil_renderer.resident_transform_pages(), [0, 1]);
        assert!(tile.scene_transforms.resident_pages().is_empty());

        let make_stencil = |initial| {
            StencilRenderer::with_pipeline_resources(
                device,
                32,
                32,
                tile.sample_count,
                &tile.globals_buffer,
                initial,
                tile.context
                    .stencil_pipeline_resources(tile.surface_config.format, tile.sample_count),
                None,
            )
        };
        let identity = make_stencil(None);
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&transforms[..second]),
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        });
        let provided = make_stencil(Some(&buffer));
        tile.stencil_renderer = identity;
        draw(&mut tile, 5, 0, 0);
        tile.stencil_renderer = provided;
        draw(&mut tile, 6, 0, 2);
        tile.update_scene_clip_transforms(&[GpuTransform::default()]);
        draw(&mut tile, 7, 0, 0);

        // Image and clip draws above never bound the vector transforms.
        // The first vector uses the last pending translation on page one.
        let mut buffers = triangle(0., [1., 0., 0., 1.]).buffers;
        let mut primitive = buffers.primitives[0];
        primitive.transform_id = second as u32;
        let (shared, _) = tile.create_shared_vector_resource(&mut buffers, &[primitive]);
        let resource = tile.create_vector_resource_from_shared(shared);
        tile.clear();
        tile.request_screenshot_capture(8);
        tile.draw_vector_resource(&resource);
        tile.present();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let frame = tile.take_screenshot_capture(8).unwrap();
        assert_pixel(&frame, 1, 6, [0; 4]);
        assert_pixel(&frame, 5, 6, [255, 0, 0, 255]);
        assert_eq!(tile.scene_transforms.resident_pages(), [1]);
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn cold_transparent_clear_preserves_output_and_first_clipped_draws_without_scratch() {
    let layer = MetalLayer::new();
    let context = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 32, 32, [1., 1.]),
        )
    })
    .unwrap()
    .shared_context();
    for multisampling in [false, true] {
        for mirror in [false, true] {
            let mut tile = RenderBackend::to_texture(
                context.clone(),
                TextureFormat::Rgba8Unorm,
                RenderConfig::new(true, 32, 32, [1., 1.]).with_multisampling(multisampling),
            )
            .unwrap();
            let device = tile.device.clone();
            let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
            if mirror {
                tile.surface_config.usage.remove(TextureUsages::COPY_SRC);
            }
            tile.clear_color = wgpu::Color::TRANSPARENT;
            let front = tile.output_texture().unwrap();
            // The destination may contain an existing scene even when private
            // multisample and stencil textures do not exist.
            let view = front.create_view(&Default::default());
            let mut encoder = device.create_command_encoder(&Default::default());
            drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Prior ink"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::GREEN),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            }));
            tile.queue.submit([encoder.finish()]);

            tile.request_screenshot_capture(1);
            tile.clear();
            assert!(tile.take_pending_command_buffers().is_empty());
            tile.finish_frame();
            tile.finish_frame();
            assert!(tile.active_frame.as_ref().unwrap().transparent_clear.get());
            assert!(tile.multisampled_target.get().is_none());
            assert!(!tile.stencil_renderer.has_attachment());
            assert!(tile
                .capture_target
                .as_ref()
                .is_none_or(|t| t.multisampled_target.is_none()));
            tile.submit_pending_commands();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let clear = tile.take_screenshot_capture(1).unwrap();
            assert!(clear.rgba.iter().all(|&b| b == 0));
            let mut copy = device.create_command_encoder(&Default::default());
            let readback = color_resolve_tests::readback(&device, &mut copy, &front);
            tile.queue.submit([copy.finish()]);
            let front_bytes = color_resolve_tests::pixels(&device, readback);
            assert!(front_bytes
                .chunks_exact(256)
                .take(32)
                .all(|row| row[..128].iter().all(|&b| b == 0)));

            // Still in the very same frame. The first stencil pass loads zero,
            // then clips the first red patch. The second draw must load those samples.
            tile.request_screenshot_capture(2);
            push_test_clip(&mut tile, 7., 27.);
            draw_test_patch_with_finish(&mut tile, 4., [255, 0, 0, 255], true);
            if multisampling && !mirror {
                assert!(!tile.active_frame.as_ref().unwrap().color_resolve.needs_resolve());
            }
            assert!(!tile.active_frame.as_ref().unwrap().transparent_clear.get());
            assert_eq!(tile.multisampled_target.get().is_some(), multisampling);
            assert!(tile.stencil_renderer.has_attachment());
            draw_test_patch(&mut tile, 16., [0, 0, 255, 255]);
            if multisampling {
                assert!(tile.active_frame.as_ref().unwrap().color_resolve.needs_resolve());
            }
            tile.present();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let painted = tile.take_screenshot_capture(2).unwrap();
            assert_pixel(&painted, 5, 6, [0; 4]);
            assert_pixel(&painted, 8, 6, [255, 0, 0, 255]);
            assert_pixel(&painted, 18, 6, [0, 0, 255, 255]);
            assert_pixel(&painted, 29, 22, [0; 4]);

            // Once allocated, both color and stencil still require genuine clears.
            tile.clear();
            assert_eq!(tile.get_clip_depth(), 0);
            tile.request_screenshot_capture(3);
            tile.present();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            assert!(tile
                .take_screenshot_capture(3)
                .unwrap()
                .rgba
                .iter()
                .all(|&b| b == 0));
            tile.resize(40, 32);
            assert!(tile.multisampled_target.get().is_none());
            let expected_background = if mirror {
                tile.surface_config.alpha_mode = CompositeAlphaMode::Opaque;
                tile.clear_color = surface_clear_color(tile.surface_config.alpha_mode);
                [255; 4]
            } else {
                tile.clear_color = wgpu::Color::RED;
                [255, 0, 0, 255]
            };
            tile.clear();
            tile.finish_frame();
            assert_eq!(tile.multisampled_target.get().is_some(), multisampling);
            tile.request_screenshot_capture(4);
            draw_test_patch(&mut tile, 16., [0, 0, 255, 255]);
            tile.present();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let opaque = tile.take_screenshot_capture(4).unwrap();
            assert_pixel(&opaque, 2, 20, expected_background);
            assert_pixel(&opaque, 18, 6, [0, 0, 255, 255]);
            assert!(pollster::block_on(validation.pop()).is_none());
        }
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn prepared_tile_allocates_attachments_on_first_partial_paint_after_resize() {
    let layer = MetalLayer::new();
    let config = || RenderConfig::new(true, 32, 32, [1., 1.]);
    let surface = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(layer.0.cast(), config())
    })
    .unwrap();
    let mut tile =
        RenderBackend::to_texture(surface.shared_context(), TextureFormat::Rgba8Unorm, config())
            .unwrap();
    let device = tile.device.clone();
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    assert_eq!(tile.sample_count, 4);

    let assert_prepared = |tile: &mut RenderBackend| {
        assert_eq!(tile.get_clip_depth(), 0);
        assert!(tile.multisampled_target.get().is_none());
        assert!(!tile.stencil_renderer.has_attachment());
    };
    assert_prepared(&mut tile);
    tile.resize(48, 40);
    assert_prepared(&mut tile);
    assert!(tile.take_pending_command_buffers().is_empty());

    let capture = |tile: &mut RenderBackend, id| {
        tile.request_screenshot_capture(id);
        tile.present();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        tile.take_screenshot_capture(id).unwrap()
    };
    draw_test_patch(&mut tile, 4., [255, 0, 0, 255]);
    assert!(tile.stencil_renderer.has_attachment());
    let old = tile.multisampled_target.get().unwrap().texture().clone();
    assert_eq!((old.width(), old.height(), old.sample_count()), (48, 40, 4));
    let first = capture(&mut tile, 1);
    assert_pixel(&first, 6, 6, [255, 0, 0, 255]);
    assert_pixel(&first, 30, 20, [0; 4]);
    draw_test_patch(&mut tile, 16., [0, 0, 255, 255]);
    let second = capture(&mut tile, 2);
    assert_pixel(&second, 6, 6, [255, 0, 0, 255]);
    assert_pixel(&second, 18, 6, [0, 0, 255, 255]);

    // Both old attachments are still referenced by unsubmitted clear and resolve commands.
    tile.clear();
    tile.finish_frame();
    let detached = tile.take_pending_command_buffers();
    assert!(!detached.is_empty());
    tile.resize(40, 32);
    assert_prepared(&mut tile);
    tile.submit_command_buffers(detached);
    draw_test_patch(&mut tile, 24., [0, 255, 0, 255]);
    let new = tile.multisampled_target.get().unwrap().texture();
    assert_ne!(&old, new);
    assert_eq!((new.width(), new.height(), new.sample_count()), (40, 32, 4));
    let resized = capture(&mut tile, 3);
    assert_pixel(&resized, 6, 6, [0; 4]);
    assert_pixel(&resized, 26, 6, [0, 255, 0, 255]);

    // A logical resize can keep the same physical extent. Abandoning a
    // queued clear must not let the last submitted clip mask the new frame.
    tile.clear();
    push_test_clip(&mut tile, 7., 27.);
    draw_test_patch(&mut tile, 4., [255; 4]);
    let clipped = capture(&mut tile, 4);
    assert_pixel(&clipped, 5, 6, [0; 4]);
    assert_pixel(&clipped, 8, 6, [255; 4]);
    tile.clear();
    tile.resize_surface(40, 32);
    draw_test_patch(&mut tile, 4., [0, 0, 255, 255]);
    let unmasked = capture(&mut tile, 5);
    assert_pixel(&unmasked, 5, 6, [0, 0, 255, 255]);
    assert_pixel(&unmasked, 8, 6, [0, 0, 255, 255]);
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn idle_tile_scratch_preserves_front_and_replays_clipped_partial_updates() {
    use SurfaceScratchRelease::{AlreadyReleased, Busy, Released};

    // Cover retained and vector-only paths, fresh swapchain images, and the
    // separate screenshot mirror used when a surface cannot be copied.
    for (batched, offscreen, mirror) in [
        (false, true, false),
        (true, true, false),
        (false, false, true),
        (true, false, false),
    ] {
        let render = |release_scratch: bool| {
            let layer = MetalLayer::new();
            let config = || RenderConfig::new(true, 64, 64, [1., 1.]);
            let mut backend = pollster::block_on(unsafe {
                RenderBackend::to_core_animation_layer(layer.0.cast(), config())
            })
            .unwrap();
            if offscreen {
                backend = RenderBackend::to_texture(
                    backend.shared_context(),
                    TextureFormat::Rgba8Unorm,
                    config(),
                )
                .unwrap();
            }
            if mirror {
                backend.surface_config.usage.remove(TextureUsages::COPY_SRC);
            }
            assert_eq!(backend.sample_count, 4);
            let device = backend.device.clone();
            let queue = backend.queue.clone();
            let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let mut tile = WgpuRenderer::new(backend);
            assert_eq!(tile.try_release_surface_scratch(), AlreadyReleased);
            let front = tile.output_texture();
            let read_front = |texture: &Texture| {
                let mut encoder = device.create_command_encoder(&Default::default());
                let copy = color_resolve_tests::readback(&device, &mut encoder, texture);
                queue.submit([encoder.finish()]);
                color_resolve_tests::pixels(&device, copy)
            };

            let static_nodes = if batched { 63 } else { 1 };
            for id in 0..static_nodes {
                let x = (id % 16) as f32 * 4.;
                let y = (id / 16) as f32 * 3.;
                tile.begin_node(id, id as i32, 0);
                tile.fill_path(rect(x, y, 4., 3.), Fill::Solid(Color::rgba(0., 0., 1., 1.)));
                tile.end_node(id);
            }
            let change_one_node = |tile: &mut WgpuRenderer, center: f32| {
                tile.begin_node(100, 100, 0);
                assert_eq!(tile.try_release_surface_scratch(), Busy);
                tile.save();
                let mut clip = Path::builder();
                clip.begin(point(center, 20.25));
                clip.line_to(point(center + 10.25, 30.));
                clip.line_to(point(center, 40.25));
                clip.line_to(point(center - 10.25, 30.));
                clip.end(true);
                tile.clip(clip.build());
                tile.fill_path(
                    rect(0., 14., 64., 32.),
                    Fill::Solid(Color::rgba(1., 0., 0., 0.5)),
                );
                tile.restore();
                tile.end_node(100);
            };
            change_one_node(&mut tile, 19.);
            let mut frames = Vec::new();
            for frame in 0..4 {
                if frame == 2 {
                    change_one_node(&mut tile, 43.);
                    if release_scratch {
                        // This edit is fully recorded but not yet submitted. Releasing
                        // scratch must preserve both the published image and the edit.
                        assert_eq!(tile.try_release_surface_scratch(), Released);
                        assert_eq!(tile.try_release_surface_scratch(), AlreadyReleased);
                        if let Some(front) = &front {
                            assert_eq!(read_front(front), frames[1]);
                        }
                    }
                } else if frame == 3 {
                    tile.resize(72., 48.);
                }
                // Frame 1 asks for fresh output from wholly unchanged retained content.
                // Read frame 2's offscreen texture directly so the partial change
                // alone has to produce that frame without a screenshot forcing it.
                let request_capture = !offscreen || frame != 2;
                if request_capture {
                    tile.request_screenshot_capture(frame);
                    assert_eq!(tile.try_release_surface_scratch(), Busy);
                }
                tile.flush_deferred();
                let commands = tile.take_pending_command_buffers();
                assert!(!commands.is_empty());
                assert_eq!(tile.try_release_surface_scratch(), Busy);
                tile.submit_command_buffers(commands);
                tile.complete_submitted_work();
                assert_eq!(tile.try_release_surface_scratch(), Busy);
                tile.present_deferred_frame();
                if release_scratch && frame != 1 {
                    // Submitted command users can still be in flight.
                    assert_eq!(tile.try_release_surface_scratch(), Released);
                    assert_eq!(tile.try_release_surface_scratch(), AlreadyReleased);
                }
                device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                let image = if request_capture {
                    tile.take_screenshot_capture(frame).unwrap()
                } else {
                    CapturedFrame {
                        width: 64,
                        height: 64,
                        rgba: read_front(&tile.output_texture().unwrap()),
                    }
                };
                assert_pixel(&image, 1, 1, [0, 0, 255, 255]);
                let (inside, outside) = if frame < 2 { (19, 43) } else { (43, 19) };
                assert_pixel(&image, outside, 30, [0; 4]);
                let center = 4 * (30 * image.width as usize + inside);
                assert!(image.rgba[center + 3].abs_diff(128) <= 1);
                assert!(image.rgba.chunks_exact(4).any(|p| p[3] > 0 && p[3] < 120));
                if frame == 0 {
                    // A clean reversal keeps the existing front without acquiring,
                    // clearing, resolving or allocating fresh attachments.
                    tile.flush_deferred();
                    assert!(tile.take_pending_command_buffers().is_empty());
                    tile.present_deferred_frame();
                    if release_scratch {
                        assert_eq!(tile.try_release_surface_scratch(), AlreadyReleased);
                    }
                    if let Some(front) = &front {
                        assert_eq!(tile.output_texture().as_ref(), Some(front));
                        assert_eq!(read_front(front), image.rgba);
                    }
                }
                frames.push(image.rgba);
            }
            assert_eq!(frames[0], frames[1]);
            assert_ne!(frames[1], frames[2]);
            assert!(pollster::block_on(scope.pop()).is_none());
            frames
        };
        assert_eq!(
            render(false),
            render(true),
            "batched={batched}, offscreen={offscreen}, mirror={mirror}"
        );
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn color_resolve_presentation_mirror_reuse_and_resize() {
    for mirror in [false, true] {
        let layer = MetalLayer::new();
        let mut backend = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer(
                layer.0.cast(),
                RenderConfig::new(true, 32, 32, [1., 1.]),
            )
        })
        .unwrap();
        let device = backend.device.clone();
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        assert!(backend.sample_count > 1);
        if mirror {
            backend.surface_config.usage.remove(TextureUsages::COPY_SRC);
        }
        // Clear-only frame, screenshot, and repeated finish before submission.
        backend.clear_color = wgpu::Color::RED;
        backend.request_screenshot_capture(1);
        backend.finish_frame();
        backend.finish_frame();
        assert!(backend.multisampled_target.get().is_some());
        assert!(!backend.stencil_renderer.has_attachment());
        assert_eq!(
            backend
                .active_frame
                .as_ref()
                .unwrap()
                .color_resolve
                .encoded_resolves
                .get(),
            1
        );
        if mirror {
            assert_eq!(
                backend
                    .capture_target
                    .as_ref()
                    .unwrap()
                    .color_resolve
                    .encoded_resolves
                    .get(),
                1
            );
        }
        backend.submit_pending_commands();
        backend.present_queued_frame();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        assert_pixel(
            &backend.take_screenshot_capture(1).unwrap(),
            16,
            16,
            [255, 0, 0, 255],
        );

        // Presenting unchanged MSAA samples to a fresh surface image still
        // resolves, even though no new color write dirties the source.
        backend.ensure_active_frame();
        backend.request_screenshot_capture(2);
        backend.finish_frame();
        assert_eq!(
            backend
                .active_frame
                .as_ref()
                .unwrap()
                .color_resolve
                .encoded_resolves
                .get(),
            1
        );
        backend.submit_pending_commands();
        backend.present_queued_frame();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        assert_pixel(
            &backend.take_screenshot_capture(2).unwrap(),
            16,
            16,
            [255, 0, 0, 255],
        );

        // Abandon an already encoded resolve, then replace both attachments.
        backend.clear();
        backend.finish_frame();
        backend.resize_surface(48, 40);
        assert!(backend.take_pending_command_buffers().is_empty());
        backend.clear_color = wgpu::Color::BLUE;
        backend.request_screenshot_capture(3);
        backend.finish_frame();
        assert_eq!(
            backend
                .active_frame
                .as_ref()
                .unwrap()
                .color_resolve
                .encoded_resolves
                .get(),
            1
        );
        backend.submit_pending_commands();
        backend.present_queued_frame();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        assert_pixel(
            &backend.take_screenshot_capture(3).unwrap(),
            40,
            32,
            [0, 0, 255, 255],
        );
        assert!(pollster::block_on(scope.pop()).is_none());
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn color_resolve_finishes_only_the_active_capture_and_preserves_later_paint() {
    let layer = MetalLayer::new();
    let config = || RenderConfig::new(true, 32, 32, [1., 1.]).with_reduced_attachment_memory(true);
    let surface = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(layer.0.cast(), config())
    })
    .unwrap();
    let device = surface.device.clone();
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let bounds = ScissorRect {
        min_x: 0.,
        min_y: 0.,
        max_x: 32.,
        max_y: 32.,
    };
    let parent = capture::CaptureKey::Opacity(1, 0);
    let child = capture::CaptureKey::Opacity(2, 0);
    let empty = capture::CaptureKey::Opacity(3, 0);
    let unclipped = capture::CaptureKey::Opacity(4, 0);
    for multisampling in [false, true] {
        let mut tile = RenderBackend::to_texture(
            surface.shared_context(),
            TextureFormat::Rgba8Unorm,
            config().with_multisampling(multisampling),
        )
        .unwrap();
        assert_eq!(tile.sample_count, if multisampling { 4 } else { 1 });
        let resolves = usize::from(multisampling);
        tile.enable_shared_surface_samples();
        tile.clear();
        assert!(tile.begin_bounded_capture(bounds));
        draw_test_patch(&mut tile, 12., [0, 0, 255, 255]);

        // The child has its own samples and stencil. Its last clipped draw
        // resolves only the child, before the copy at pop.
        assert!(tile.begin_bounded_capture(bounds));
        push_test_clip(&mut tile, 6., 10.);
        draw_test_patch_with_finish(&mut tile, 4., [255, 0, 0, 255], true);
        let child_stencil = tile.stencil_renderer.stencil_view_clone();
        let stack = &tile.retained_surfaces.as_ref().unwrap().stack;
        assert_eq!(stack[0].color_resolve.encoded_resolves.get(), 0);
        assert_eq!(stack[1].color_resolve.encoded_resolves.get(), resolves);
        if multisampling {
            assert!(stack[0].color_resolve.needs_resolve());
            assert!(!stack[1].color_resolve.needs_resolve());
        }
        tile.end_capture(child, 1, bounds);
        tile.draw_capture(child, 1.);

        // Reuse the only free scratch. Pop must not have added a second
        // resolve, and this clear-only capture must erase the child's ink.
        assert!(tile.begin_bounded_capture(bounds));
        let stack = &tile.retained_surfaces.as_ref().unwrap().stack;
        assert_eq!(stack[1].color_resolve.encoded_resolves.get(), resolves);
        if multisampling {
            assert!(stack[1].color_resolve.needs_resolve());
        }
        tile.end_capture(empty, 1, bounds);

        // A clear-only capture cannot reveal stale stencil values. Paint
        // across both edges of the old clip using the same attachment.
        assert!(tile.begin_bounded_capture(bounds));
        assert_eq!(tile.get_clip_depth(), 0);
        assert_eq!(
            tile.stencil_renderer.stencil_view_clone().texture(),
            child_stencil.texture()
        );
        draw_test_patch_with_finish(&mut tile, 3., [255, 0, 255, 255], true);
        tile.end_capture(unclipped, 1, bounds);

        draw_test_patch_with_finish(&mut tile, 22., [0, 255, 0, 255], true);
        let stack = &tile.retained_surfaces.as_ref().unwrap().stack;
        assert_eq!(stack[0].color_resolve.encoded_resolves.get(), resolves);
        // A later partial draw must preserve earlier paint and invalidate
        // the parent's first resolve before the final copy.
        draw_test_patch(&mut tile, 16., [255; 4]);
        if multisampling {
            assert!(tile.retained_surfaces.as_ref().unwrap().stack[0]
                .color_resolve
                .needs_resolve());
        }
        tile.end_capture(parent, 1, bounds);
        tile.draw_capture(parent, 1.);
        tile.request_screenshot_capture(1);
        tile.present();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let pixels = tile.take_screenshot_capture(1).unwrap();
        assert_pixel(&pixels, 5, 8, [0; 4]);
        assert_pixel(&pixels, 8, 8, [255, 0, 0, 255]);
        assert_pixel(&pixels, 11, 8, [0; 4]);
        assert_pixel(&pixels, 14, 8, [0, 0, 255, 255]);
        assert_pixel(&pixels, 18, 8, [255; 4]);
        assert_pixel(&pixels, 27, 8, [0, 255, 0, 255]);

        tile.clear();
        tile.draw_capture(empty, 1.);
        tile.request_screenshot_capture(2);
        tile.present();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let pixels = tile.take_screenshot_capture(2).unwrap();
        assert!(pixels.rgba.iter().all(|channel| *channel == 0));

        tile.clear();
        tile.draw_capture(unclipped, 1.);
        tile.request_screenshot_capture(3);
        tile.present();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let pixels = tile.take_screenshot_capture(3).unwrap();
        for x in [4, 8, 10] {
            assert_pixel(&pixels, x, 8, [255, 0, 255, 255]);
        }
        assert_pixel(&pixels, 12, 8, [0; 4]);
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn color_resolve_nested_capture_copies_and_scratch_reuse() {
    let layer = MetalLayer::new();
    let mut backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 32, 32, [1., 1.]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let parent = capture::CaptureKey::Opacity(1, 0);
    let child = capture::CaptureKey::Opacity(2, 0);
    backend.capture_is_cached(parent, 0);
    backend.begin_capture();
    backend.begin_capture();
    // Clear the child white, then sample its resolved copy into the parent.
    let mut encoder = backend.take_retained_encoder();
    {
        let view = backend.current_color_write_view();
        let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
    }
    backend.retained_encoder = Some(encoder);
    backend.end_capture_rect(child, 0, (0, 0, 16, 32));
    let parent_target = backend
        .retained_surfaces
        .as_ref()
        .unwrap()
        .stack
        .last()
        .unwrap();
    assert_eq!(
        parent_target.color_resolve.encoded_resolves.get(),
        0,
        "child pop must not resolve parent"
    );
    backend.draw_capture(child, 0.5);
    backend.end_capture_rect(parent, 0, (0, 0, 32, 32));
    backend.draw_capture(parent, 1.0);
    backend.request_screenshot_capture(1);
    backend.finish_frame();
    backend.submit_pending_commands();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let first = backend.take_screenshot_capture(1).unwrap();
    assert_pixel(&first, 8, 16, [128, 128, 128, 128]);
    assert_pixel(&first, 24, 16, [0; 4]);
    // Pool reuses the child attachment. Its clear must invalidate the last resolve.
    backend.begin_capture();
    let reused = backend
        .retained_surfaces
        .as_ref()
        .unwrap()
        .stack
        .last()
        .unwrap();
    assert_eq!(reused.color_resolve.encoded_resolves.get(), 1);
    assert!(reused.color_resolve.needs_resolve());
    backend.end_capture_rect(child, 1, (0, 0, 32, 32));
    backend.clear();
    backend.draw_capture(child, 1.0);
    backend.request_screenshot_capture(2);
    backend.finish_frame();
    assert_eq!(
        backend
            .active_frame
            .as_ref()
            .unwrap()
            .color_resolve
            .encoded_resolves
            .get(),
        2
    );
    backend.submit_pending_commands();
    backend.present_queued_frame();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    assert_pixel(&backend.take_screenshot_capture(2).unwrap(), 8, 16, [0; 4]);
    assert!(pollster::block_on(scope.pop()).is_none());
}

fn retained_update_renderer(queued: bool) -> (MetalLayer, WgpuRenderer<'static>, Device) {
    let layer = MetalLayer::new();
    let mut backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 32, 32, [1., 1.]),
        )
    })
    .unwrap();
    if queued {
        // Exercise both WebGPU's allocation layout and its upload transport.
        backend.config.pack_vector_buffers = true;
        backend.staging_belt = OrderedUploads::queued(
            backend.device.clone(),
            backend.queue.clone(),
            STAGING_BELT_CHUNK_SIZE,
        );
    }
    let device = backend.device.clone();
    (layer, WgpuRenderer::new(backend), device)
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn retained_resource_updates_reuse_capacity_and_preserve_pixels() {
    for queued in [false, true] {
        let (_layer, mut renderer, device) = retained_update_renderer(queued);
        for frame in 0..7 {
            let color = match frame {
                0 => Color::rgba(1., 0., 0., 1.),
                6 => Color::rgba(0., 0., 1., 1.),
                _ => Color::rgba(0., 1., 0., 1.),
            };
            let mut material = crate::Material::default();
            material.unlit = true;
            if frame >= 2 {
                material.coefficients[3] = 0.25;
            }
            renderer.begin_node(1, 0, 0);
            renderer.save();
            renderer.transform(Transform2D::translation(
                if frame >= 4 { 3. } else { 1. },
                0.,
            ));
            renderer.fill_path_with_material_and_opacity(
                rect(4., 4., if frame >= 3 { 20. } else { 16. }, 16.),
                Fill::Solid(color),
                material,
                1.,
            );
            if frame >= 5 {
                // Exceed the original geometry/primitive capacity, then update
                // the grown resource on the following frame.
                renderer.fill_path(rect(4., 24., 8., 4.), Fill::Solid(color));
            }
            renderer.restore();
            renderer.end_node(1);
            renderer.request_screenshot_capture(frame);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let pixels = renderer.take_screenshot_capture(frame).unwrap();
            let expected = match frame {
                0 => [255, 0, 0, 255],
                6 => [0, 0, 255, 255],
                _ => [0, 255, 0, 255],
            };
            assert_pixel(&pixels, 12, 12, expected);
            let stats = renderer.take_resource_churn_stats();
            assert_eq!(
                stats.vector_resource_creates,
                u64::from(frame == 0 || frame == 5),
                "queued={queued}, frame={frame}"
            );
            if [1, 2, 3, 6].contains(&frame) {
                assert!(stats.vector_resource_update_bytes > 0);
                assert_eq!(stats.vector_resource_recreates, 0);
            }
            if frame == 4 {
                assert_eq!(
                    stats.vector_resource_update_bytes, 0,
                    "transform-only update"
                );
                assert_eq!(stats.vector_geometry_rebuilds, 0);
            }
        }
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn retained_resource_updates_preserve_deferred_versions() {
    for queued in [false, true] {
        let (_layer, mut renderer, device) = retained_update_renderer(queued);
        let mut commands = CommandBatch::default();
        let colors = [
            Color::rgba(1., 0., 0., 1.),
            Color::rgba(0., 1., 0., 1.),
            Color::rgba(0., 0., 1., 1.),
        ];
        for (frame, color) in colors.into_iter().enumerate() {
            renderer.begin_node(1, 0, 0);
            renderer.fill_path(
                rect(0., 0., 32. - frame as f32 * 8., 32.),
                Fill::Solid(color),
            );
            renderer.end_node(1);
            renderer.request_screenshot_capture(frame as u32);
            renderer.flush_deferred();
            commands.append(&mut renderer.take_pending_command_buffers());
            let stats = renderer.take_resource_churn_stats();
            assert_eq!(stats.vector_resource_creates, u64::from(frame == 0));
            if frame > 0 {
                assert!(stats.vector_resource_update_bytes > 0);
            }
        }
        // All versions are encoded before a single submission. Direct writes
        // to a reused destination would turn all three screenshots blue.
        renderer.submit_command_buffers(commands);
        renderer.complete_submitted_work();
        renderer.present_deferred_frame();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        for (frame, expected) in [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]]
            .into_iter()
            .enumerate()
        {
            let pixels = renderer.take_screenshot_capture(frame as u32).unwrap();
            assert_pixel(&pixels, 8, 8, expected);
            assert_pixel(&pixels, 30, 8, if frame == 0 { expected } else { [0; 4] });
            assert_pixel(&pixels, 20, 8, if frame < 2 { expected } else { [0; 4] });
        }
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn retained_resource_updates_copy_on_write_across_tiles() {
    for pack in [false, true] {
        check_retained_copy_on_write(pack);
    }
}

fn check_retained_copy_on_write(pack: bool) {
    let layers = [MetalLayer::new(), MetalLayer::new()];
    let mut context = None;
    let mut renderers: Vec<WgpuRenderer<'static>> = Vec::new();
    for layer in &layers {
        let mut config = RenderConfig::new(true, 32, 32, [1., 1.]);
        config.pack_vector_buffers = pack;
        let (backend, shared) = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer_with_context(
                layer.0.cast(),
                config,
                context.clone(),
            )
        })
        .unwrap();
        context = Some(shared);
        let mut renderer = WgpuRenderer::new(backend);
        if let Some(first) = renderers.first() {
            renderer.share_vector_caches_from(first);
        }
        renderers.push(renderer);
    }
    for (tile, renderer) in renderers.iter_mut().enumerate() {
        renderer.begin_node(1, 0, 0);
        renderer.fill_path(
            rect(0., 0., 32., 32.),
            Fill::Solid(Color::rgba(1., 0., 0., 1.)),
        );
        renderer.end_node(1);
        renderer.flush();
        let stats = renderer.take_resource_churn_stats();
        assert_eq!(stats.vector_resource_creates, u64::from(tile == 0));
        if tile == 1 {
            assert_eq!(stats.vector_resource_cache_hits, 1);
        }
    }
    // One tile changes while its sibling still owns and draws the old color.
    renderers[0].begin_node(1, 0, 0);
    renderers[0].fill_path(
        rect(0., 0., 32., 32.),
        Fill::Solid(Color::rgba(0., 1., 0., 1.)),
    );
    renderers[0].end_node(1);
    let mut commands = CommandBatch::default();
    for (tile, renderer) in renderers.iter_mut().enumerate() {
        renderer.request_screenshot_capture(tile as u32);
        renderer.flush_deferred();
        commands.append(&mut renderer.take_pending_command_buffers());
        let stats = renderer.take_resource_churn_stats();
        assert_eq!(stats.vector_resource_creates, u64::from(tile == 0));
        assert_eq!(stats.vector_resource_update_bytes, 0);
    }
    let context = context.unwrap();
    context.submit_command_buffers(commands);
    context
        .device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    for (tile, renderer) in renderers.iter_mut().enumerate() {
        renderer.complete_submitted_work();
        renderer.present_deferred_frame();
        assert_pixel(
            &renderer.take_screenshot_capture(tile as u32).unwrap(),
            8,
            8,
            if tile == 0 {
                [0, 255, 0, 255]
            } else {
                [255, 0, 0, 255]
            },
        );
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn bounded_alpha_domains_compose_after_translation() {
    for dpr in [1.0, 2.0] {
        let layer = MetalLayer::new();
        let mut backend = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer(
                layer.0.cast(),
                RenderConfig::new(true, (512.0 * dpr) as u32, (256.0 * dpr) as u32, [dpr; 2]),
            )
        })
        .unwrap();
        if dpr == 2.0 {
            // Exercise the browser's ordered upload transport as well as Metal's mapped belt.
            backend.staging_belt = ordered_uploads::OrderedUploads::queued(
                backend.device.clone(),
                backend.queue.clone(),
                4096,
            );
        }
        let device = backend.device.clone();
        let mut renderer = WgpuRenderer::new(backend);
        renderer.set_viewport(512.0, 256.0, [dpr; 2]);
        for (frame_id, (offset, feather)) in [(0.0, 0.0), (23.0, 0.0), (23.0, 0.0), (23.0, 2.0)]
            .into_iter()
            .enumerate()
        {
            renderer.begin_node(1, 0, 0);
            renderer.save();
            renderer.begin_alpha_source(Transform2D::identity(), 0.0);
            renderer.begin_node(2, 0, 0);
            renderer.fill_path(
                rect(200.0 + offset, 100.0, 32.0, 32.0),
                Fill::Solid(Color::rgba(0.0, 0.0, 0.0, 0.5)),
            );
            renderer.end_node(2);
            renderer.end_alpha_source();
            renderer.end_node(1);
            renderer.begin_node(10, 1, 0);
            renderer.save();
            renderer.begin_alpha_source(Transform2D::identity(), feather);
            renderer.begin_node(11, 0, 0);
            renderer.fill_path(
                rect(192.0 + offset, 92.0, 64.0, 48.0),
                Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 0.5)),
            );
            renderer.end_node(11);
            renderer.end_alpha_source();
            renderer.fill_path(
                rect(0.0, 0.0, 512.0, 256.0),
                Fill::Solid(Color::rgba(1.0, 0.0, 0.0, 1.0)),
            );
            renderer.restore();
            renderer.end_node(10);
            renderer.begin_node(1, 0, 0);
            renderer.restore();
            renderer.end_node(1);
            renderer.request_screenshot_capture(frame_id as u32);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let frame = renderer.take_screenshot_capture(frame_id as u32).unwrap();
            let alpha = |x: f32, y: f32| {
                frame.rgba[(((y * dpr) as u32 * frame.width + (x * dpr) as u32) * 4 + 3) as usize]
            };
            assert!(alpha(216.0 + offset, 116.0).abs_diff(64) <= 1);
            // The smaller parent's edge must not smear across the child's domain.
            for x in [196.0, 236.0, 260.0] {
                assert_eq!(alpha(x + offset, 116.0), 0);
            }
            let size = renderer.alpha_target_size_for_test(10);
            assert!(size[0] <= ((68.0 + 6.0 * feather) * dpr + 2.0) as u32);
            assert!(size[1] <= ((52.0 + 6.0 * feather) * dpr + 2.0) as u32);
            assert!(renderer
                .capture_scratch_sizes_for_test()
                .iter()
                .all(|size| size[0] <= 192 && size[1] <= 128));
            let stats = renderer.take_resource_churn_stats();
            if frame_id == 2 {
                assert_eq!(stats.alpha_source_renders, 0);
            }
        }
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn bounded_opacity_skips_transparent_draws_and_stale_opaque_captures() {
    use pax_runtime_api::OpacityScope;
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 512, 256, [1.0; 2]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    for (frame_id, (offset, opacity, captures)) in [
        (0.0, 0.0, 0),
        (0.0, 1.0, 0),
        (0.0, 0.5, 1),
        (0.0, 1.0, 0),
        (20.0, 1.0, 0),
        (20.0, 0.5, 1),
        (24.0, 0.0, 0), // Move while hidden, then reveal the new geometry.
        (24.0, 0.25, 1),
        (24.0, 0.0, 0),
        (24.0, 0.5, 0), // A hidden, unchanged capture survives the fade.
    ]
    .into_iter()
    .enumerate()
    {
        for (id, x) in [(1, 200.0), (2, 216.0)] {
            renderer.begin_node(id, id as i32, 0);
            renderer.set_node_opacity_scopes(
                id,
                &[OpacityScope {
                    node_id: 100,
                    opacity,
                }],
            );
            renderer.fill_path(
                rect(x + offset, 100.0, 32.0, 32.0),
                Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 1.0)),
            );
            renderer.end_node(id);
        }
        renderer.request_screenshot_capture(frame_id as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let frame = renderer.take_screenshot_capture(frame_id as u32).unwrap();
        for x in [204, 224, 244] {
            let alpha = frame.rgba[(116 * 512 + x + offset as usize) * 4 + 3];
            assert!(alpha.abs_diff((255.0 * opacity).round() as u8) <= 1);
        }
        assert_pixel(&frame, if offset > 0.0 { 204 } else { 252 }, 116, [0; 4]);
        assert_eq!(
            renderer.take_resource_churn_stats().opacity_group_renders,
            captures
        );
        if frame_id <= 1 {
            assert!(
                !renderer.has_capture_resources_for_test(),
                "transparent and fully opaque groups need no initial capture resources"
            );
        }
        assert!(renderer
            .capture_scratch_sizes_for_test()
            .iter()
            .all(|size| size[0] <= 64 && size[1] <= 64));
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn attachment_retirement_source_resize_capture_eviction_and_shutdown() {
    let layer = MetalLayer::new();
    let mut backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 32, 32, [1., 1.]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let context = backend.shared_context();
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let key = capture::CaptureKey::Alpha(1);
    // Changing the logical feather domain must not allocate a full-domain
    // stencil. Bounded capture attachments can retire before submission.
    for margin in [2., 12., 0., 8.] {
        assert!(backend.begin_source_domain(margin));
        assert!(!backend.stencil_renderer.has_attachment());
        backend.capture_is_cached(key, 0);
        let bounds = ScissorRect {
            min_x: 4.,
            min_y: 4.,
            max_x: 20.,
            max_y: 20.,
        };
        assert!(backend.begin_bounded_capture(bounds));
        assert!(!backend.stencil_renderer.has_attachment());
        push_test_clip(&mut backend, 2., 12.);
        assert!(backend.stencil_renderer.has_attachment());
        backend.end_capture(key, 0, bounds);
        backend.end_source_domain();
        assert!(!backend.stencil_renderer.has_attachment());
        assert!(backend.multisampled_target.get().is_none());
    }
    backend.retain_captures(&HashSet::new());
    let batch = backend.take_pending_command_buffers();
    assert!(!batch.is_empty());
    // Shutdown must not destroy the detached batch's retired attachments early.
    drop(backend);
    context.submit_command_buffers(batch);
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn capture_scratch_reuse_tracks_the_padded_domain_and_preserves_deferred_pixels() {
    let layer = MetalLayer::new();
    let config = || RenderConfig::new(true, 28, 28, [1., 1.]);
    let surface = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(layer.0.cast(), config())
    })
    .unwrap();
    let device = surface.device.clone();
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let key = capture::CaptureKey::Alpha(1);
    let bounds = ScissorRect {
        min_x: 0.,
        min_y: 0.,
        max_x: 28.,
        max_y: 28.,
    };
    for limited in [false, true] {
        let mut config = config();
        if limited {
            config = config.with_capture_scratch_reuse_threshold(Some(1024));
        }
        let mut tile =
            RenderBackend::to_texture(surface.shared_context(), TextureFormat::Rgba8Unorm, config)
                .unwrap();
        assert_eq!(tile.sample_count, 4);
        let mut second = None;
        for (frame, color) in [
            [255, 0, 0, 255],
            [0, 255, 0, 255],
            [0, 0, 255, 255],
            [255, 255, 0, 255],
        ]
        .into_iter()
        .enumerate()
        {
            // The cached crop stays 28×28. Source padding makes scratch
            // exactly 32×32, then 36×36 on the last pass.
            tile.clear();
            assert!(tile.begin_source_domain(if frame == 3 { 7. } else { 3. }));
            assert!(tile.begin_bounded_capture(bounds));
            push_test_clip(&mut tile, 6., 10.);
            draw_test_patch(&mut tile, 2. + frame as f32, color);
            let stack = &tile.retained_surfaces.as_ref().unwrap().stack;
            let target = stack.last().unwrap();
            let samples = target.multisampled_target.as_ref().unwrap();
            let attachments = (
                target.color.texture().clone(),
                samples.texture().clone(),
                tile.stencil_renderer.stencil_view_clone().texture().clone(),
            );
            if frame == 1 {
                second = Some(attachments);
            } else if frame == 2 {
                assert_eq!(attachments, second.take().unwrap());
            }
            tile.end_capture(key, frame as u64, bounds);
            tile.end_source_domain();
            tile.draw_capture(key, 1.);
            tile.retain_captures(&HashSet::from([key]));
            let keep = !limited || matches!(frame, 1 | 2);
            assert_eq!(tile.capture_attachments_for_test(), (keep, keep));
            assert_eq!(tile.alpha_source_has_working_storage(), keep);
            assert!(tile.capture_is_cached(key, frame as u64));

            // First-use scratch has left the pool before its commands submit.
            tile.request_screenshot_capture(frame as u32);
            tile.finish_frame();
            let batch = tile.take_pending_command_buffers();
            tile.submit_command_buffers(batch);
            tile.complete_submitted_work();
            tile.present_queued_frame();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let pixels = tile.take_screenshot_capture(frame as u32).unwrap();
            assert_pixel(&pixels, 5, 8, [0; 4]);
            assert_pixel(&pixels, 8, 8, color);
        }
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn direct_opacity_refreshes_preserve_order_and_retire_with_the_batch() {
    for queued in [false, true] {
        check_direct_opacity_refreshes(queued);
    }
}

fn check_direct_opacity_refreshes(queued: bool) {
    let layer = MetalLayer::new();
    let config = || {
        RenderConfig::new(true, 32, 32, [1., 1.])
            .with_reduced_attachment_memory(true)
            .with_multisampling(false)
    };
    let surface = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(layer.0.cast(), config())
    })
    .unwrap();
    let device = surface.device.clone();
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let make_tile = |config| {
        let mut tile =
            RenderBackend::to_texture(surface.shared_context(), TextureFormat::Rgba8Unorm, config)
                .unwrap();
        if queued {
            tile.staging_belt =
                OrderedUploads::queued(device.clone(), tile.queue.clone(), STAGING_BELT_CHUNK_SIZE);
        }
        tile
    };
    let active = |tile: &RenderBackend| {
        let stack = &tile.retained_surfaces.as_ref().unwrap().stack;
        stack.last().unwrap().color.texture().clone()
    };
    let key = capture::CaptureKey::Opacity(1, 0);
    let full = ScissorRect {
        min_x: 0.,
        min_y: 0.,
        max_x: 32.,
        max_y: 32.,
    };
    let mut tile = make_tile(config());
    tile.memory_diagnostics = Some(MemoryDiagnostics::default());
    tile.clear();
    assert!(tile.begin_opacity_capture(key, 1, full));
    let first = active(&tile);
    assert!(!tile.capture_is_cached(key, 1));
    draw_test_patch(&mut tile, 4., [255, 0, 0, 255]);
    tile.end_capture(key, 1, full);
    assert_eq!(tile.capture_texture_for_test(key), first);
    tile.draw_capture(key, 0.5);

    // The second clear must follow the first composite in the same submission.
    assert!(tile.begin_opacity_capture(key, 2, full));
    assert_eq!(active(&tile), first);
    assert!(!tile.capture_is_cached(key, 1));
    draw_test_patch_with_finish(&mut tile, 20., [0, 255, 0, 255], true);
    tile.end_capture(key, 2, full);
    assert!(tile.capture_is_cached(key, 2));
    tile.draw_capture(key, 1.);
    tile.request_screenshot_capture(1);
    tile.present();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let pixels = tile.take_screenshot_capture(1).unwrap();
    assert_pixel(&pixels, 6, 6, [128, 0, 0, 128]);
    assert_pixel(&pixels, 22, 6, [0, 255, 0, 255]);
    let stats = tile.memory_diagnostics.as_ref().unwrap();
    assert_eq!(
        (stats.capture_allocations, stats.scratch_allocations),
        (1, 0)
    );
    assert!(tile.capture_scratch_sizes_for_test().is_empty());

    // A later crop still needs COPY_DST on the original retained texture.
    tile.clear();
    let crop = ScissorRect { min_x: 1., ..full };
    assert!(tile.begin_opacity_capture(key, 3, crop));
    assert_ne!(active(&tile), first);
    draw_test_patch(&mut tile, 12., [255; 4]);
    tile.end_capture(key, 3, crop);
    assert_eq!(tile.capture_texture_for_test(key), first);
    tile.draw_capture(key, 1.);
    tile.request_screenshot_capture(2);
    tile.present();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let pixels = tile.take_screenshot_capture(2).unwrap();
    assert_pixel(&pixels, 14, 6, [255; 4]);
    assert_pixel(&pixels, 22, 6, [0; 4]);

    // Re-entering the same key must never sample the active parent. Its
    // return retires the child's backing before the batch can be submitted.
    tile.clear();
    assert!(tile.begin_opacity_capture(key, 4, full));
    assert_eq!(active(&tile), first);
    draw_test_patch(&mut tile, 4., [255, 0, 0, 255]);
    assert!(tile.begin_opacity_capture(key, 5, full));
    assert_ne!(active(&tile), first);
    draw_test_patch(&mut tile, 20., [0, 255, 0, 255]);
    tile.end_capture(key, 5, full);
    tile.draw_capture(key, 0.5);
    tile.end_capture(key, 4, full);
    assert_eq!(tile.capture_texture_for_test(key), first);
    assert_eq!(tile.capture_scratch_sizes_for_test(), vec![[31, 32]]);
    tile.draw_capture(key, 1.);
    tile.request_screenshot_capture(3);
    tile.finish_frame();
    let batch = tile.take_pending_command_buffers();
    tile.reset_captures();
    tile.submit_command_buffers(batch);
    tile.complete_submitted_work();
    tile.present_queued_frame();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let pixels = tile.take_screenshot_capture(3).unwrap();
    assert_pixel(&pixels, 6, 6, [255, 0, 0, 255]);
    assert_pixel(&pixels, 22, 6, [0, 128, 0, 128]);

    for fallback in [
        config().with_multisampling(true),
        config().with_reduced_attachment_memory(false),
    ] {
        let mut tile = make_tile(fallback);
        assert!(tile.begin_opacity_capture(key, 1, full));
        let scratch = active(&tile);
        tile.end_capture(key, 1, full);
        assert_ne!(tile.capture_texture_for_test(key), scratch);
        assert_eq!(tile.capture_scratch_sizes_for_test(), vec![[32, 32]]);
        tile.submit_pending_commands();
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn attachment_retirement_cached_opacity_survives_detached_draw_then_retires() {
    let layer = MetalLayer::new();
    let mut backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 32, 32, [1., 1.]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let key = capture::CaptureKey::Opacity(0, 2);
    backend.begin_capture();
    draw_test_patch(&mut backend, 4., [255; 4]);
    backend.end_capture_rect(key, 7, (0, 0, 32, 32));
    backend.submit_pending_commands();
    let texture = backend.capture_texture_for_test(key);

    // Only the cached bind group reads the texture in this second batch.
    backend.clear();
    backend.draw_capture(key, 1.);
    backend.request_screenshot_capture(1);
    backend.finish_frame();
    let batch = backend.take_pending_command_buffers();
    backend.reset_captures();
    backend.submit_command_buffers(batch);
    backend.complete_submitted_work();
    backend.present_queued_frame();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    assert_pixel(&backend.take_screenshot_capture(1).unwrap(), 8, 8, [255; 4]);
    assert!(pollster::block_on(scope.pop()).is_none());

    // A raw handle must not keep the retired COPY_DST texture usable.
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    backend.queue.write_texture(
        texture.as_image_copy(),
        &[0; 4],
        Default::default(),
        wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    assert!(pollster::block_on(scope.pop()).is_some());
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn attachment_retirement_resize_discards_unsubmitted_source_work() {
    let layer = MetalLayer::new();
    let mut backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 32, 32, [1., 1.]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    assert!(backend.begin_source_domain(4.));
    backend.end_source_domain();
    backend.resize_surface(64, 48);
    assert!(backend.take_pending_command_buffers().is_empty());
    assert!(backend.begin_source_domain(8.));
    backend.end_source_domain();
    backend.submit_pending_commands();
    drop(backend);
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn order_metadata_preserves_geometry_and_opacity_captures_but_reorders_pixels() {
    use pax_runtime_api::OpacityScope;
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 32, 32, [1., 1.]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    for (id, color) in [
        (1, Color::rgba(1., 0., 0., 1.)),
        (2, Color::rgba(0., 0., 1., 1.)),
    ] {
        renderer.begin_node(id, id as i32, 0);
        renderer.set_node_opacity_scopes(
            id,
            &[OpacityScope {
                node_id: 10,
                opacity: 0.5,
            }],
        );
        renderer.fill_path(rect(0., 0., 32., 32.), Fill::Solid(color));
        renderer.end_node(id);
    }
    renderer.request_screenshot_capture(0);
    renderer.flush();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    assert_pixel(
        &renderer.take_screenshot_capture(0).unwrap(),
        8,
        8,
        [0, 0, 128, 128],
    );
    renderer.take_resource_churn_stats();
    assert!(!renderer.update_node_orders(&[(1, 101), (2, 102)]));
    renderer.request_screenshot_capture(1);
    renderer.flush();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    assert_pixel(
        &renderer.take_screenshot_capture(1).unwrap(),
        8,
        8,
        [0, 0, 128, 128],
    );
    let stats = renderer.take_resource_churn_stats();
    assert_eq!(stats.opacity_group_renders, 0);
    assert_eq!(stats.vector_geometry_rebuilds, 0);
    assert_eq!(stats.vector_resource_creates, 0);
    assert!(stats.opacity_group_cache_hits > 0);
    assert!(renderer.update_node_orders(&[(1, 103)]));
    renderer.request_screenshot_capture(2);
    renderer.flush();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    assert_pixel(
        &renderer.take_screenshot_capture(2).unwrap(),
        8,
        8,
        [128, 0, 0, 128],
    );
    assert_eq!(
        renderer.take_resource_churn_stats().opacity_group_renders,
        1
    );
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn order_metadata_keeps_mask_sources_private_and_cached() {
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 32, 32, [1., 1.]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    renderer.begin_node(10, 10, 0);
    renderer.save();
    renderer.begin_alpha_source(Transform2D::identity(), 0.0);
    for id in [11, 12] {
        renderer.begin_node(id, 0, 0);
        renderer.fill_path(
            rect(0., 0., 16., 32.),
            Fill::Solid(Color::rgba(1., 1., 1., 1.)),
        );
        renderer.end_node(id);
    }
    renderer.end_alpha_source();
    renderer.fill_path(
        rect(0., 0., 32., 32.),
        Fill::Solid(Color::rgba(0., 1., 0., 1.)),
    );
    renderer.restore();
    renderer.end_node(10);
    renderer.flush();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    renderer.take_resource_churn_stats();
    assert!(!renderer.update_node_orders(&[(10, 20), (11, 500)]));
    renderer.request_screenshot_capture(1);
    renderer.flush();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let pixels = renderer.take_screenshot_capture(1).unwrap();
    assert_pixel(&pixels, 8, 8, [0, 255, 0, 255]);
    assert_pixel(&pixels, 24, 8, [0; 4]);
    let stats = renderer.take_resource_churn_stats();
    assert_eq!(stats.alpha_source_renders, 0);
    assert!(stats.alpha_source_cache_hits > 0);
    assert_eq!(stats.vector_geometry_rebuilds, 0);
}

impl MetalLayer {
    fn new() -> Self {
        // The owned layer outlives its wgpu surface; no AppKit window is needed.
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

fn rect(x: f32, y: f32, width: f32, height: f32) -> Path {
    let mut builder = Path::builder();
    builder.begin(point(x, y));
    builder.line_to(point(x + width, y));
    builder.line_to(point(x + width, y + height));
    builder.line_to(point(x, y + height));
    builder.end(true);
    builder.build()
}

fn assert_pixel(frame: &CapturedFrame, x: usize, y: usize, expected: [u8; 4]) {
    let offset = (y * frame.width as usize + x) * 4;
    assert_eq!(
        &frame.rgba[offset..offset + 4],
        &expected,
        "pixel ({x}, {y})"
    );
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn perspective_vectors_images_and_stencil_share_clipped_projection() {
    use pax_runtime_api::{
        camera::{Camera, CameraProjection, CameraSpace},
        math::{Generic, Point3, Transform3, Vector3},
    };
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 128, 96, [1., 1.]),
        )
    })
    .expect("Metal backend");
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    let camera: Camera = Camera::new(
        Transform3::<Generic, CameraSpace>::identity(),
        CameraProjection::perspective((128., 96.), std::f64::consts::FRAC_PI_2, 10., 1000.)
            .unwrap(),
    )
    .unwrap();
    let image = Image {
        rgba: vec![0, 255, 0, 255],
        pixel_width: 1,
        pixel_height: 1,
    };
    let poses = [
        Transform3::<Generic>::translate(Vector3::new(-40., -30., -80.))
            * Transform3::<Generic>::rotate_y(0.8),
        Transform3::<Generic>::translate(Vector3::new(0., -10., -30.))
            * Transform3::<Generic>::rotate_y(-1.),
        Transform3::<Generic>::translate(Vector3::new(-40., -30., -80.))
            * Transform3::<Generic>::rotate_y(0.8),
        Transform3::<Generic>::translate(Vector3::new(0., -10., -30.))
            * Transform3::<Generic>::rotate_y(-1.),
    ];
    for (index, pose) in poses.into_iter().enumerate() {
        let plane = camera.project_plane(pose).unwrap();
        let plane = if index == 3 {
            plane.post_mapping(pax_runtime_api::math::PlanarProjection([
                1., 0., 0.002, 0., 1., 0., 0., 0., 1.,
            ]))
        } else {
            plane
        };
        renderer.begin_node(0, 0, 0);
        renderer.fill_path(
            rect(0., 0., 128., 96.),
            Fill::Solid(Color::rgba(0., 0., 0., 1.)),
        );
        renderer.end_node(0);
        renderer.begin_node(1, 1, 0);
        renderer.save();
        renderer.project(plane);
        renderer.fill_path(
            rect(0., 0., 80., 60.),
            Fill::Solid(Color::rgba(1., 0., 0., 1.)),
        );
        renderer.restore();
        renderer.end_node(1);
        renderer.begin_node(2, 2, 0);
        renderer.save();
        renderer.project(plane);
        renderer.clip(rect(10., 10., 60., 40.));
        renderer.clip_alpha(
            vec![crate::AlphaMaskPaint {
                path: rect(12., 0., 56., 60.),
                transform: Transform2D::identity(),
                fill: Fill::Solid(Color::rgba(1., 1., 1., 1.)),
                opacity: 1.,
                composition: None,
            }],
            0.,
        );
        renderer.draw_image(
            "perspective-green",
            1,
            &image,
            Box2D::new(point(0., 0.), point(80., 60.)),
        );
        renderer.restore();
        renderer.end_node(2);
        renderer.request_screenshot_capture(index as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let captured = renderer
            .take_screenshot_capture(index as u32)
            .expect("captured frame");
        // Pick several interior points through exactly the same matrix used by
        // native/input projection; include the partially near-clipped frame.
        for (x, y, color) in [(5., 20., [255, 0, 0, 255]), (15., 20., [0, 255, 0, 255])] {
            let world = pose.project_point(Point3::new(x, y, 0.)).unwrap();
            let _ = camera
                .project(world)
                .expect("sample lies inside the camera clip range");
            let screen = plane.mapping().project(kurbo::Point::new(x, y)).unwrap();
            assert_pixel(
                &captured,
                screen.x.floor() as usize,
                screen.y.floor() as usize,
                color,
            );
        }
    }
}

#[cfg(all(feature = "3d", feature = "shaders"))]
#[test]
#[ignore = "requires a macOS Metal device"]
fn perspective_effect_and_detached_source_follow_camera_and_tile_charts() {
    use pax_runtime_api::{
        camera::{Camera, CameraProjection, CameraSpace},
        math::{Generic, PlanarProjection, Transform3, Vector3},
        ShaderEffect, ShaderInput, ShaderPass, ShaderProgram,
    };
    static PROGRAM: ShaderProgram = ShaderProgram {
        label: "projected local sampling",
        passes: &[ShaderPass {
            label: "projected-local.wgsl",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> { let a = sample_input0(p - vec2<f32>(5.0,0.0)).a; return select(vec4<f32>(a,0.0,0.0,a),vec4<f32>(0.0,a,0.0,a),p.x >= 35.0); }",
            parameters: &[], inputs: [ShaderInput::Subtree; 2], downsample: 1,
        }],
    };
    let camera: Camera = Camera::new(
        Transform3::<Generic, CameraSpace>::identity(),
        CameraProjection::perspective((128., 96.), std::f64::consts::FRAC_PI_2, 10., 1000.)
            .unwrap(),
    )
    .unwrap();
    let poses = [
        Transform3::<Generic>::translate(Vector3::new(-40., -30., -80.))
            * Transform3::<Generic>::rotate_y(0.8),
        Transform3::<Generic>::translate(Vector3::new(-40., -30., -60.))
            * Transform3::<Generic>::rotate_y(0.5),
        Transform3::<Generic>::translate(Vector3::new(-20., -15., -30.))
            * Transform3::<Generic>::rotate_y(-0.9),
    ];
    for (width, tile_x) in [(128., 0.), (64., 0.), (64., 64.)] {
        let layer = MetalLayer::new();
        let backend = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer(
                layer.0.cast(),
                RenderConfig::new(true, width as u32, 96, [1., 1.]),
            )
        })
        .unwrap();
        let device = backend.device.clone();
        let mut renderer = WgpuRenderer::new(backend);
        renderer.set_surface_transform(Transform2D::translation(-tile_x, 0.));
        for frame in 0..6 {
            let plane = camera
                .project_plane(poses[frame / 2])
                .unwrap()
                .post_mapping(PlanarProjection([1., 0., 0.001, 0., 1., 0., 0., 0., 1.]));
            let effect = ShaderEffect {
                lighting: None,
                program: &PROGRAM,
                parameters: vec![vec![]],
                outset: 6.,
            };
            renderer.begin_projected_shader_effect(1, 1, &effect, plane, (80., 60.), &[], &[2, 4]);
            renderer.begin_node(2, 1, 0);
            renderer.save();
            renderer.begin_alpha_source(Transform2D::identity(), 0.);
            renderer.begin_node(3, 1, 0);
            renderer.save();
            renderer.project(plane);
            renderer.fill_path(
                rect(10., 0., 60., 60.),
                Fill::Solid(Color::rgba(1., 1., 1., 1.)),
            );
            renderer.restore();
            renderer.end_node(3);
            renderer.end_alpha_source();
            renderer.end_node(2);
            renderer.begin_node(4, 2, 0);
            renderer.save();
            renderer.project(plane);
            renderer.fill_path(
                rect(0., 0., 80., 60.),
                Fill::Solid(Color::rgba(1., 1., 1., 1.)),
            );
            renderer.restore();
            renderer.end_node(4);
            renderer.restore();
            renderer.end_shader_effect();
            renderer.request_screenshot_capture(frame as u32);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let pixels = renderer.take_screenshot_capture(frame as u32).unwrap();
            for (x, expected) in [
                (6., [0, 0, 0, 0]),
                (22., [255, 0, 0, 255]),
                (48., [0, 255, 0, 255]),
            ] {
                let local = kurbo::Point::new(x, 25.);
                if !plane.contains_local(local) {
                    continue;
                }
                let point = plane.mapping().project(local).unwrap();
                let x = point.x - tile_x as f64;
                if x < 2. || x >= width as f64 - 2. || point.y < 2. || point.y >= 94. {
                    continue;
                }
                assert_pixel(
                    &pixels,
                    x.floor() as usize,
                    point.y.floor() as usize,
                    expected,
                );
            }
            let stats = renderer.take_resource_churn_stats();
            if frame % 2 == 1 {
                assert_eq!(
                    stats.effect_source_renders, 0,
                    "unchanged camera retains source capture"
                );
                assert_eq!(
                    stats.effect_passes, 0,
                    "unchanged camera retains filtered pixels"
                );
            }
        }
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn opacity_capture_capacity_reuses_storage_and_reclaims_large_shapes() {
    use super::capture::CaptureKey;
    let layer = MetalLayer::new();
    let mut backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 512, 512, [1.0, 1.0]),
        )
    })
    .expect("Metal backend");
    backend.memory_diagnostics = Some(MemoryDiagnostics::default());
    let key = CaptureKey::Opacity(1, 2);
    backend.capture_is_cached(key, 0);
    for (frame, (width, height)) in [(256, 128), (257, 129), (260, 132), (240, 120)]
        .into_iter()
        .enumerate()
    {
        backend.begin_capture();
        backend.end_capture_rect(key, frame as u64, (0, 0, width, height));
        assert_eq!(
            backend
                .memory_diagnostics
                .as_ref()
                .unwrap()
                .capture_allocations,
            1
        );
    }
    // These copies remain queued while old capacity is replaced. WGPU must keep
    // their resources alive until submission, without us retaining a historical pool.
    for (frame, (width, height)) in [(500, 8), (8, 500), (500, 8), (8, 8), (1, 1)]
        .into_iter()
        .enumerate()
    {
        backend.begin_capture();
        backend.end_capture_rect(key, frame as u64 + 10, (0, 0, width, height));
        let (groups, _, stack) = backend.retained_surfaces.as_ref().unwrap().memory_totals();
        assert_eq!(groups.count, 1);
        assert_eq!(stack, 0);
        assert!(groups.bytes <= u64::from(width) * u64::from(height) * 4 * 2);
    }
    assert_eq!(
        backend
            .memory_diagnostics
            .as_ref()
            .unwrap()
            .capture_allocations,
        6
    );
    backend.retain_captures(&HashSet::new());
    let (groups, scratch, _) = backend.retained_surfaces.as_ref().unwrap().memory_totals();
    assert_eq!((groups.count, scratch.count), (0, 0));
    backend.submit_pending_commands();
    backend
        .device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn opacity_capture_capacity_preserves_patterned_nested_siblings() {
    use crate::{GradientStop, GradientType};
    use pax_runtime_api::OpacityScope;

    let record = |renderer: &mut WgpuRenderer, frame: u32, sibling: usize, w: f32, h: f32| {
        for node in 1..=2 {
            renderer.begin_node(node, node as i32, 0);
            renderer.set_node_opacity_scopes(
                node,
                &[
                    OpacityScope {
                        node_id: 100,
                        opacity: 0.75,
                    },
                    OpacityScope {
                        node_id: 200 + node,
                        opacity: 0.5,
                    },
                ],
            );
            renderer.save();
            // Different fractional transforms and colors make each sibling's history distinct.
            let angle = (frame as f32 % 4.0 - 1.5) * 0.035 * node as f32;
            let (sin, cos) = angle.sin_cos();
            renderer.transform(Transform2D::from_array([
                cos,
                sin,
                -sin,
                cos,
                3.25 + sibling as f32 * 1.5 + node as f32 * 3.0,
                4.75 + node as f32 * 3.0,
            ]));
            let width = w / node as f32;
            let height = h / node as f32;
            let phase = (frame as usize + sibling + node as usize) % 3;
            let colors = [
                Color::rgba(1.0, 0.1, 0.0, 1.0),
                Color::rgba(0.0, 1.0, 0.2, 1.0),
                Color::rgba(0.1, 0.0, 1.0, 1.0),
            ];
            renderer.fill_path(
                rect(0.0, 0.0, width, height),
                Fill::Gradient {
                    gradient_type: GradientType::Linear,
                    pos: point(0.0, 0.0),
                    main_axis: Vector2D::new(width, 0.0),
                    off_axis: Vector2D::zero(),
                    stops: vec![
                        GradientStop {
                            color: colors[phase].clone(),
                            stop: 0.0,
                        },
                        GradientStop {
                            color: colors[(phase + 1) % 3].clone(),
                            stop: width,
                        },
                    ],
                },
            );
            // One-pixel stripes reaching the logical edge catch shifted UVs and stale padding,
            // unlike an interior sample from a solid rectangle.
            for stripe in 0..(width / 3.0) as u32 {
                renderer.fill_path(
                    rect(stripe as f32 * 3.0 + 0.25, 0.0, 1.0, height),
                    Fill::Solid(if stripe % 2 == 0 {
                        Color::rgba(1.0, 1.0, 1.0, 0.9)
                    } else {
                        Color::rgba(0.0, 0.0, 0.0, 0.9)
                    }),
                );
            }
            renderer.restore();
            renderer.end_node(node);
        }
        renderer.request_screenshot_capture(frame);
        renderer.flush_deferred();
    };

    for dpr in [1.0, 1.5, 2.0] {
        let layers = [
            MetalLayer::new(),
            MetalLayer::new(),
            MetalLayer::new(),
            MetalLayer::new(),
        ];
        let new_renderer = |layer: &MetalLayer, context: Option<SharedGpuContext>| {
            let (backend, context) = pollster::block_on(unsafe {
                RenderBackend::to_core_animation_layer_with_context(
                    layer.0.cast(),
                    RenderConfig::new(true, (96.0 * dpr) as u32, (96.0 * dpr) as u32, [dpr, dpr]),
                    context,
                )
            })
            .expect("Metal backend");
            let mut renderer = WgpuRenderer::new(backend);
            renderer.set_viewport(96.0, 96.0, [dpr, dpr]);
            (renderer, context)
        };
        let (first, context) = new_renderer(&layers[0], None);
        let (second, _) = new_renderer(&layers[1], Some(context.clone()));
        let mut reused = [first, second];
        for (frame, (width, height)) in [
            (72.0, 40.0),
            (70.0, 38.0),
            (71.0, 39.0),
            (68.0, 36.0),
            (84.0, 8.0),
            (8.0, 84.0),
            (64.0, 32.0),
            (32.0, 16.0),
            (16.0, 8.0),
            (72.0, 40.0),
        ]
        .into_iter()
        .enumerate()
        {
            let frame = frame as u32;
            // Fresh renderers have no old pixels in spare capacity. Compare complete frames,
            // including antialiased edges, against the history-bearing captures.
            let mut fresh = [
                new_renderer(&layers[2], Some(context.clone())).0,
                new_renderer(&layers[3], Some(context.clone())).0,
            ];
            let mut commands = super::attachments::CommandBatch::default();
            for sibling in 0..2 {
                for renderer in [&mut reused[sibling], &mut fresh[sibling]] {
                    record(renderer, frame, sibling, width, height);
                    assert_eq!(
                        renderer.take_resource_churn_stats().opacity_group_renders,
                        3
                    );
                    commands.append(&mut renderer.take_pending_command_buffers());
                }
            }
            context.submit_command_buffers(commands);
            context
                .device
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            for sibling in 0..2 {
                let mut pixels = Vec::new();
                for renderer in [&mut reused[sibling], &mut fresh[sibling]] {
                    renderer.complete_submitted_work();
                    renderer.present_deferred_frame();
                    pixels.push(renderer.take_screenshot_capture(frame).unwrap());
                }
                assert_eq!(pixels[0].rgba.len(), pixels[1].rgba.len());
                for (byte, (actual, expected)) in
                    pixels[0].rgba.iter().zip(&pixels[1].rgba).enumerate()
                {
                    assert!(actual.abs_diff(*expected) <= 1,
                        "DPR {dpr}, frame {frame}, sibling {sibling}, byte {byte}: {actual} != {expected}");
                }
            }
        }
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn retained_resource_changing_fill_updates_existing_buffers() {
    use pax_runtime_api::OpacityScope;
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 32, 32, [1.0, 1.0]),
        )
    })
    .expect("Metal backend");
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    for frame_id in 0..12 {
        let channel = frame_id as usize % 3;
        let mut rgb = [0.0; 3];
        rgb[channel] = 1.0;
        let opacity = if frame_id % 2 == 0 { 1.0 } else { 0.5 };
        renderer.begin_node(1, 1, 0);
        // Force the retained mixed-scene path; the vector-only batch path does
        // not use ensure_vector_resource_for_node's exclusive update attempt.
        renderer.set_node_opacity_scopes(
            1,
            &[OpacityScope {
                node_id: 100,
                opacity: 0.5,
            }],
        );
        renderer.fill_path_with_opacity(
            rect(0.0, 0.0, 32.0, 32.0),
            Fill::Solid(Color::rgba(rgb[0], rgb[1], rgb[2], 1.0)),
            opacity,
        );
        renderer.end_node(1);
        renderer.request_screenshot_capture(frame_id);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let frame = renderer.take_screenshot_capture(frame_id).unwrap();
        let alpha = if opacity == 1.0 { 128 } else { 64 };
        let mut expected = [0, 0, 0, alpha];
        expected[channel] = alpha;
        assert_pixel(&frame, 16, 16, expected);
        let stats = renderer.take_resource_churn_stats();
        if frame_id == 0 {
            assert_eq!(stats.vector_resource_creates, 1);
        } else {
            assert_eq!(stats.vector_resource_creates, 0, "frame {frame_id}");
            assert_eq!(stats.vector_resource_recreates, 0, "frame {frame_id}");
            assert_eq!(stats.vector_resource_updates, 1, "frame {frame_id}");
            assert!(stats.vector_resource_update_bytes > 0, "frame {frame_id}");
            assert_eq!(stats.vector_resource_create_bytes, 0, "frame {frame_id}");
            assert_eq!(stats.vector_geometry_rebuilds, 0, "unchanged geometry");
        }
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn retained_resource_changing_fill_preserves_shared_sibling() {
    use pax_runtime_api::OpacityScope;
    let layers = [MetalLayer::new(), MetalLayer::new()];
    let mut context = None;
    let mut renderers: Vec<WgpuRenderer<'static>> = Vec::new();
    for layer in &layers {
        let (backend, shared) = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer_with_context(
                layer.0.cast(),
                RenderConfig::new(true, 32, 32, [1.0, 1.0]),
                context.clone(),
            )
        })
        .expect("Metal backend");
        context = Some(shared);
        let mut renderer = WgpuRenderer::new(backend);
        if let Some(first) = renderers.first() {
            renderer.share_vector_caches_from(first);
        }
        renderers.push(renderer);
    }
    for frame_id in 0..4 {
        let mut commands = super::attachments::CommandBatch::default();
        for (surface, renderer) in renderers.iter_mut().enumerate() {
            let channel = match (frame_id, surface) {
                (0, _) | (1 | 2, 1) => 0,
                (1, 0) | (3, 1) => 2,
                _ => 1,
            };
            let mut rgb = [0.0; 3];
            rgb[channel] = 1.0;
            renderer.begin_node(1, 1, 0);
            renderer.set_node_opacity_scopes(
                1,
                &[OpacityScope {
                    node_id: 100,
                    opacity: 0.5,
                }],
            );
            // Redraw even the unchanged sibling's capture; a cached image would
            // otherwise conceal accidental writes into its shared vector data.
            renderer.save();
            renderer.transform(Transform2D::translation(frame_id as f32, 0.0));
            renderer.fill_path(
                rect(0.0, 0.0, 32.0, 32.0),
                Fill::Solid(Color::rgba(rgb[0], rgb[1], rgb[2], 1.0)),
            );
            renderer.restore();
            renderer.end_node(1);
            renderer.request_screenshot_capture(frame_id);
            renderer.flush_deferred();
            commands.append(&mut renderer.take_pending_command_buffers());
            let stats = renderer.take_resource_churn_stats();
            assert_eq!(
                stats.opacity_group_renders, 1,
                "both siblings redraw their buffers"
            );
            match (frame_id, surface) {
                (0, 1) => {
                    assert_eq!(stats.vector_resource_creates, 0);
                    assert_eq!(
                        stats.vector_resource_cache_hits, 1,
                        "initially shared buffers"
                    );
                }
                (1, 0) => {
                    assert_eq!(
                        stats.vector_resource_creates, 1,
                        "shared data needs copy-on-write"
                    );
                    assert_eq!(stats.vector_resource_update_bytes, 0);
                }
                (2, 0) | (3, 1) => {
                    assert_eq!(
                        stats.vector_resource_creates, 0,
                        "exclusive buffers can update"
                    );
                    assert_eq!(stats.vector_resource_recreates, 0);
                    assert!(stats.vector_resource_update_bytes > 0);
                }
                _ => {}
            }
        }
        // Both siblings are encoded before submission so accidental mutation of
        // their shared buffers cannot hide behind an earlier readback/submission.
        let context = context.as_ref().unwrap();
        context.submit_command_buffers(commands);
        context
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        for (surface, renderer) in renderers.iter_mut().enumerate() {
            renderer.complete_submitted_work();
            renderer.present_deferred_frame();
            let frame = renderer.take_screenshot_capture(frame_id).unwrap();
            let expected = match (frame_id, surface) {
                (0, _) | (1 | 2, 1) => [128, 0, 0, 128],
                (1, 0) | (3, 1) => [0, 0, 128, 128],
                _ => [0, 128, 0, 128],
            };
            assert_pixel(&frame, 16, 16, expected);
        }
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn mesh_paint_retained_pixels_blends_and_masks() {
    use crate::{AlphaMaskPaint, Vector2D};
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 96, 64, [1.0, 1.0]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    let mesh = |color: Color| Fill::Mesh {
        rows: (0..2)
            .map(|y| (0..2).map(|x| ([x as f32, y as f32], color)).collect())
            .collect(),
        pos: point(8.0, 8.0),
        main_axis: Vector2D::new(80.0, 0.0),
        off_axis: Vector2D::new(0.0, 48.0),
    };
    for frame in 0..3 {
        renderer.begin_node(0, 0, 0);
        renderer.fill_path(
            rect(0.0, 0.0, 96.0, 64.0),
            Fill::Solid(Color::rgba(0.0, 0.0, 0.0, 1.0)),
        );
        renderer.end_node(0);
        renderer.begin_node(1, 1, 0);
        renderer.save();
        if frame == 2 {
            renderer.clip_alpha(
                vec![AlphaMaskPaint {
                    path: rect(8.0, 8.0, 80.0, 48.0),
                    transform: Transform2D::identity(),
                    fill: mesh(Color::rgba(1.0, 1.0, 1.0, 0.5)),
                    opacity: 1.0,
                    composition: None,
                }],
                0.0,
            );
        }
        let red = mesh(Color::rgba(1.0, 0.0, 0.0, 0.5));
        let blue = mesh(Color::rgba(0.0, 0.0, 1.0, 0.5));
        renderer.fill_path(
            rect(8.0, 8.0, 80.0, 48.0),
            Fill::Blend(vec![
                (red, if frame == 0 { 0.25 } else { 0.5 }),
                (blue, if frame == 0 { 0.75 } else { 0.5 }),
            ]),
        );
        renderer.restore();
        renderer.end_node(1);
        renderer.request_screenshot_capture(frame);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let result = renderer.take_screenshot_capture(frame).unwrap();
        let expected: [u8; 4] = match frame {
            0 => [32, 0, 96, 255],
            1 => [64, 0, 64, 255],
            _ => [32, 0, 32, 255],
        };
        let pixel = &result.rgba[(32 * 96 + 48) * 4..][..4];
        for c in 0..4 {
            assert!(
                pixel[c].abs_diff(expected[c]) <= 1,
                "frame {frame}: {pixel:?} expected {expected:?}"
            );
        }
        assert_pixel(&result, 2, 2, [0, 0, 0, 255]);
        let stats = renderer.take_resource_churn_stats();
        if frame == 1 {
            assert_eq!(stats.mesh_texture_allocations, 0);
            assert_eq!(
                stats.mesh_raster_passes, 0,
                "changing blend weights reuses endpoint fields"
            );
            assert_eq!(stats.vector_geometry_rebuilds, 0);
        }
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn mesh_retained_pages_cull_share_capture_and_fail_closed() {
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 96, 64, [1.0, 1.0]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    let mesh = |alpha: f32, x: f32, invalid: bool| Fill::Mesh {
        rows: if invalid {
            vec![]
        } else {
            (0..2)
                .map(|y| {
                    (0..2)
                        .map(|x| ([x as f32, y as f32], Color::rgba(1.0, 0.0, 0.0, alpha)))
                        .collect()
                })
                .collect()
        },
        pos: point(x, 0.0),
        main_axis: Vector2D::new(12.0, 0.0),
        off_axis: Vector2D::new(0.0, 64.0),
    };
    for frame in 0..3 {
        // More than the concatenating fast-path threshold: each ordered draw must bind its page.
        for id in 0..72 {
            let x = if id < 8 { id as f32 * 12.0 } else { 200.0 };
            renderer.begin_node(id, id as i32, 0);
            renderer.fill_path(rect(x, 0.0, 12.0, 64.0), mesh(0.5, x, frame == 2));
            renderer.end_node(id);
        }
        // The same field is also sampled during detached alpha capture, then group opacity.
        if frame == 1 {
            renderer.begin_node(80, 80, 0);
            renderer.save();
            renderer.begin_alpha_source(Transform2D::identity(), 0.0);
            renderer.begin_node(81, 0, 0);
            renderer.fill_path(rect(0.0, 0.0, 12.0, 64.0), mesh(0.5, 0.0, false));
            renderer.end_node(81);
            renderer.end_alpha_source();
            renderer.fill_path(
                rect(0.0, 0.0, 12.0, 64.0),
                Fill::Solid(Color::rgba(0.0, 0.0, 1.0, 1.0)),
            );
            renderer.restore();
            renderer.end_node(80);
        } else {
            renderer.remove_node(80);
        }
        renderer.request_screenshot_capture(frame);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let result = renderer.take_screenshot_capture(frame).unwrap();
        if frame < 2 {
            assert_pixel(&result, 20, 32, [128, 0, 0, 128]);
        } else {
            assert_pixel(&result, 20, 32, [0; 4]);
        }
        let stats = renderer.take_resource_churn_stats();
        if frame == 0 {
            assert_eq!(
                stats.mesh_texture_allocations, 1,
                "one live shared page, no offscreen allocations"
            );
        }
        if frame == 1 {
            assert_eq!(
                stats.mesh_texture_allocations, 0,
                "source capture shares the field"
            );
            assert_eq!(stats.mesh_raster_passes, 0);
            let pixel = &result.rgba[(32 * 96 + 6) * 4..][..4];
            assert!(
                pixel[2] > pixel[0] && pixel[3] > 128,
                "capture contributes blue over red: {pixel:?}"
            );
        }
    }
    renderer.reset_retained_scene();
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn disjoint_nested_scissors_never_draw_the_gap() {
    let (_layer, mut renderer, device) = retained_update_renderer(false);
    // One draw exercises retained segments. At 64 the vector batch takes over.
    for count in [1, 64] {
        for (frame, x, y) in [(0, 24., 0.), (1, 4., 4.), (2, 0., 24.)] {
            for id in 0..count {
                renderer.begin_node(id, id as i32, 0);
                renderer.save();
                renderer.clip(rect(0., 0., 8., 8.));
                renderer.clip(rect(x, y, 8., 8.));
                renderer.fill_path(
                    rect(0., 0., 32., 32.),
                    Fill::Solid(Color::rgba(1., 0., 0., 1.)),
                );
                renderer.restore();
                renderer.end_node(id);
            }
            renderer.request_screenshot_capture(frame);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let pixels = renderer.take_screenshot_capture(frame).unwrap();
            assert_pixel(&pixels, 16, 4, [0; 4]);
            assert_pixel(&pixels, 4, 16, [0; 4]);
            let overlap = if frame == 1 { [255, 0, 0, 255] } else { [0; 4] };
            assert_pixel(&pixels, 6, 6, overlap);
        }
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn retained_clip_pixels() {
    for mirror in [false, true] {
        for deferred in [false, true] {
            let layer = MetalLayer::new();
            let mut backend = pollster::block_on(unsafe {
                RenderBackend::to_core_animation_layer(
                    layer.0.cast(),
                    RenderConfig::new(true, 128, 64, [1.0, 1.0]),
                )
            })
            .expect("Metal backend");
            let device = backend.device.clone();
            if mirror {
                // Exercise the web-style screenshot mirror even when Metal can copy the surface.
                backend.surface_config.usage.remove(TextureUsages::COPY_SRC);
            } else {
                assert!(backend.surface_supports_copy_src());
            }
            let mut renderer = WgpuRenderer::new(backend);
            for frame_id in 0..2 {
                eprintln!("mirror={mirror}, deferred={deferred}, frame={frame_id}");
                renderer.begin_node(0, 0, 0);
                renderer.fill_path(
                    rect(0.0, 0.0, 128.0, 64.0),
                    Fill::Solid(Color::rgba(0.0, 0.0, 1.0, 1.0)),
                );
                renderer.end_node(0);

                // Two distinct masks at the same depth: saving only the depth cannot identify
                // the mask that each image must see. Rotate again on the second retained frame.
                for (id, x, rgba) in [(1, 24.0, [255, 0, 0, 255]), (2, 64.0, [0, 255, 0, 255])] {
                    renderer.begin_node(id, id as i32, 0);
                    renderer.save();
                    renderer.transform(
                        Transform2D::rotation(Angle::degrees(30.0 + frame_id as f32 * 15.0))
                            .then_translate(crate::Vector2D::new(x, 32.0)),
                    );
                    renderer.clip(rect(-12.0, -12.0, 24.0, 24.0));
                    // A larger image makes a missing or wrong clip observable outside the mask.
                    renderer.draw_image(
                        &format!("image-{id}"),
                        0,
                        &Image {
                            rgba: rgba.to_vec(),
                            pixel_width: 1,
                            pixel_height: 1,
                        },
                        Box2D::new(point(-24.0, -24.0), point(24.0, 24.0)),
                    );
                    renderer.restore();
                    renderer.end_node(id);
                }

                // Nested stencil push/pop followed by a scissor-only draw. This also exercises
                // vectors in the mixed image path and returning to stencil depth zero.
                renderer.begin_node(3, 3, 0);
                renderer.save();
                renderer.transform(
                    Transform2D::rotation(Angle::degrees(45.0))
                        .then_translate(crate::Vector2D::new(104.0, 32.0)),
                );
                renderer.clip(rect(-16.0, -16.0, 32.0, 32.0));
                renderer.clip(rect(-8.0, -8.0, 16.0, 16.0));
                renderer.fill_path(
                    rect(-24.0, -24.0, 48.0, 48.0),
                    Fill::Solid(Color::rgba(1.0, 1.0, 0.0, 1.0)),
                );
                renderer.restore();
                renderer.end_node(3);

                renderer.begin_node(4, 4, 0);
                renderer.save();
                renderer.clip(rect(120.0, 0.0, 8.0, 8.0));
                renderer.fill_path(
                    rect(0.0, 0.0, 128.0, 64.0),
                    Fill::Solid(Color::rgba(1.0, 0.0, 1.0, 1.0)),
                );
                renderer.restore();
                renderer.end_node(4);
                renderer.request_screenshot_capture(frame_id);
                if deferred {
                    renderer.flush_deferred();
                    let commands = renderer.take_pending_command_buffers();
                    renderer.submit_command_buffers(commands);
                    renderer.complete_submitted_work();
                    renderer.present_deferred_frame();
                } else {
                    renderer.flush();
                }
                device
                    .poll(wgpu::PollType::wait_indefinitely())
                    .expect("GPU readback");
                let frame = renderer
                    .take_screenshot_capture(frame_id)
                    .expect("captured frame");
                assert_pixel(&frame, 24, 32, [255, 0, 0, 255]);
                assert_pixel(&frame, 64, 32, [0, 255, 0, 255]);
                assert_pixel(&frame, 104, 32, [255, 255, 0, 255]);
                assert_pixel(&frame, 124, 4, [255, 0, 255, 255]);
                for x in [24, 64, 104] {
                    assert_pixel(&frame, x, 12, [0, 0, 255, 255]);
                }
            }
        }
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn retained_clip_pixels_preserve_shared_inner_stencil() {
    let layer = MetalLayer::new();
    let mut tile = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 32, 32, [1., 1.]),
        )
    })
    .unwrap();
    let errors = tile.device.push_error_scope(wgpu::ErrorFilter::Validation);
    tile.clear();
    tile.update_scene_clip_transforms(&[GpuTransform::default(); 2]);
    let geometry = VertexBuffers {
        vertices: [[0., 0.], [32., 0.], [32., 32.], [0., 32.]]
            .map(|position| stencil::Vertex { position })
            .to_vec(),
        indices: vec![0, 1, 2, 0, 2, 3],
    };
    let bounds = |min_x, min_y, max_x, max_y| ScissorRect {
        min_x,
        min_y,
        max_x,
        max_y,
    };
    let clip = |clip_id, rect| stencil::SceneClipDraw {
        draw: stencil::ClipDraw {
            clip_id,
            geometry_signature: 17,
            geometry: &geometry,
        },
        raster_bounds: Some(rect),
    };
    let inner = || clip(1, bounds(0., 8., 32., 24.));
    let red = [255, 0, 0, 255];
    let green = [0, 255, 0, 255];
    let (left, _) = tile.create_cached_texture("left", 0, &red, 1, 1);
    let (right, _) = tile.create_cached_texture("right", 0, &green, 1, 1);
    let draw = tile.create_image_draw(
        "quad".into(),
        Transform2D::identity(),
        Box2D::new(point(0., 0.), point(32., 32.)),
        1.,
    );
    let segment = |stencil_depth, clips: Vec<_>, texture, scissor| RetainedBatchSegment {
        run: RetainedBatchRun {
            alpha_mask: None,
            stencil_index: stencil_depth + clips.len() as u32,
            scissor,
            draws: vec![RetainedDraw::Image {
                texture,
                draw: &draw,
            }],
        },
        stencil_depth,
        clips,
    };
    // Only the inner mask cancels. The outer mask reuses its geometry and
    // transform slot, but its raster scissor moves to the other half.
    let a = clip(0, bounds(0., 0., 16., 32.));
    let b = clip(0, bounds(16., 0., 32., 32.));
    tile.request_screenshot_capture(0);
    tile.draw_retained_segments(
        vec![
            segment(0, vec![a, inner()], &left, None),
            segment(0, vec![b, inner()], &right, None),
            // Popping the inner mask exposes the top right. Popping the
            // outer one lets the final stripe cross both old boundaries.
            segment(1, vec![], &right, Some(bounds(0., 0., 32., 4.))),
            segment(0, vec![], &left, Some(bounds(0., 6., 32., 10.))),
        ],
        true,
    );
    tile.present();
    tile.device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    let pixels = tile.take_screenshot_capture(0).unwrap();
    for y in 0..32 {
        for x in 0..32 {
            let expected = match (x, y) {
                (_, 6..10) | (0..16, 8..24) => red,
                (16.., 0..4 | 8..24) => green,
                _ => [0; 4],
            };
            assert_pixel(&pixels, x, y, expected);
        }
    }
    assert!(pollster::block_on(errors.pop()).is_none());
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn retained_clip_sync_preserves_clamped_counts_until_empty() {
    let layer = MetalLayer::new();
    let mut tile = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 8, 8, [1., 1.]),
        )
    })
    .unwrap();
    let geometry = VertexBuffers {
        vertices: [[0., 0.], [8., 0.], [0., 8.]]
            .map(|position| stencil::Vertex { position })
            .to_vec(),
        indices: vec![0, 1, 2],
    };
    let mut sync = |depth, pushes| {
        let clips: Vec<_> = (0..pushes)
            .map(|_| stencil::SceneClipDraw {
                draw: stencil::ClipDraw {
                    clip_id: 0,
                    geometry_signature: 1,
                    geometry: &geometry,
                },
                raster_bounds: None,
            })
            .collect();
        tile.stencil_renderer
            .prepare_stencil_stack_sync(&tile.device, depth, &clips, tile.globals)
    };
    assert!(!sync(0, 255).is_empty());
    assert!(sync(254, 1).is_empty());
    assert!(!sync(255, 1).is_empty());
    // At depth 256 the sample clamped to 255. After popping 255, it is
    // zero, so the last pop/push must still execute to bring it back to one.
    assert!(!sync(1, 0).is_empty());
    assert!(!sync(0, 1).is_empty());
    assert!(!sync(0, 0).is_empty());
    assert!(!sync(0, 1).is_empty());
    assert!(sync(0, 1).is_empty());
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn retained_clip_segments_preserve_scissor_alpha_and_mirror_pixels() {
    let diamond = |x: f32, radius: f32| {
        let mut path = Path::builder();
        path.begin(point(x, 32. - radius));
        path.line_to(point(x + radius, 32.));
        path.line_to(point(x, 32. + radius));
        path.line_to(point(x - radius, 32.));
        path.end(true);
        path.build()
    };
    let mut reference_frames = Vec::new();
    for mirror in [true, false] {
        let layer = MetalLayer::new();
        let mut backend = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer(
                layer.0.cast(),
                RenderConfig::new(true, 96, 64, [1., 1.]),
            )
        })
        .unwrap();
        let device = backend.device.clone();
        if mirror {
            backend.surface_config.usage.remove(TextureUsages::COPY_SRC);
        }
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let mut renderer = WgpuRenderer::new(backend);
        for frame_id in 0..2 {
            // An image keeps this on the mixed retained path, not vector-only batching.
            renderer.begin_node(0, 0, 0);
            renderer.draw_image(
                "segment-background",
                0,
                &Image {
                    rgba: vec![0, 0, 255, 255],
                    pixel_width: 1,
                    pixel_height: 1,
                },
                Box2D::new(point(0., 0.), point(96., 64.)),
            );
            renderer.end_node(0);

            renderer.begin_node(1, 1, 0);
            renderer.save();
            renderer.clip(diamond(16., 14.));
            renderer.clip(rect(0., 0., 24., 64.));
            renderer.fill_path(
                rect(0., 0., 96., 64.),
                Fill::Solid(Color::rgba(1., 0., 0., 1.)),
            );
            renderer.restore();
            renderer.end_node(1);

            // The preceding narrow scissor must not restrict these stencil pushes/pops.
            renderer.begin_node(2, 2, 0);
            renderer.save();
            renderer.clip(diamond(48., 16.));
            renderer.clip(diamond(48., 10.));
            renderer.draw_image(
                "segment-green",
                0,
                &Image {
                    rgba: vec![0, 255, 0, 255],
                    pixel_width: 1,
                    pixel_height: 1,
                },
                Box2D::new(point(0., 0.), point(96., 64.)),
            );
            renderer.restore();
            renderer.end_node(2);

            renderer.begin_node(3, 3, 0);
            renderer.save();
            renderer.clip(diamond(80., 16.));
            renderer.clip_alpha(
                vec![crate::render_context::AlphaMaskPaint {
                    path: rect(64., 0., if frame_id == 0 { 16. } else { 24. }, 64.),
                    transform: Transform2D::identity(),
                    fill: Fill::Solid(Color::rgba(1., 1., 1., 1.)),
                    opacity: 1.,
                    composition: None,
                }],
                0.,
            );
            renderer.fill_path(
                rect(0., 0., 96., 64.),
                Fill::Solid(Color::rgba(1., 1., 0., 1.)),
            );
            renderer.restore();
            renderer.end_node(3);

            // Leaving both alpha and stencil clips must restore an unclipped draw.
            renderer.begin_node(4, 4, 0);
            renderer.fill_path(
                rect(88., 2., 6., 6.),
                Fill::Solid(Color::rgba(1., 0., 1., 1.)),
            );
            renderer.end_node(4);
            renderer.request_screenshot_capture(frame_id);
            renderer.flush_deferred();
            let commands = renderer.take_pending_command_buffers();
            renderer.submit_command_buffers(commands);
            renderer.complete_submitted_work();
            renderer.present_deferred_frame();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let pixels = renderer.take_screenshot_capture(frame_id).unwrap();
            assert_pixel(&pixels, 16, 32, [255, 0, 0, 255]);
            assert_pixel(&pixels, 28, 32, [0, 0, 255, 255]);
            assert_pixel(&pixels, 48, 32, [0, 255, 0, 255]);
            assert_pixel(&pixels, 60, 32, [0, 0, 255, 255]);
            assert_pixel(&pixels, 72, 32, [255, 255, 0, 255]);
            assert_pixel(
                &pixels,
                84,
                32,
                if frame_id == 0 {
                    [0, 0, 255, 255]
                } else {
                    [255, 255, 0, 255]
                },
            );
            assert_pixel(&pixels, 90, 4, [255, 0, 255, 255]);
            if mirror {
                reference_frames.push(pixels.rgba);
            } else {
                assert_eq!(
                    pixels.rgba, reference_frames[frame_id as usize],
                    "mirror and direct readback differ"
                );
            }
        }
        assert!(pollster::block_on(scope.pop()).is_none());
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn retained_image_opacity_pixels() {
    for mirror in [false, true] {
        let layer = MetalLayer::new();
        let mut backend = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer(
                layer.0.cast(),
                RenderConfig::new(true, 64, 64, [1.0, 1.0]),
            )
        })
        .expect("Metal backend");
        let device = backend.device.clone();
        if mirror {
            backend.surface_config.usage.remove(TextureUsages::COPY_SRC);
        }
        let mut renderer = WgpuRenderer::new(backend);
        // Transparent clear makes alpha directly measurable without color-space rounding.
        // Revisit full opacity after zero to catch stale retained draw data as well.
        for (frame_id, opacity) in [1.0, 0.5, 0.0, 1.0].into_iter().enumerate() {
            for (id, x, source_alpha) in [(1, 0.0, 255), (2, 32.0, 128)] {
                renderer.begin_node(id, id as i32, 0);
                renderer.save();
                renderer.clip(rect(x + 4.0, 4.0, 24.0, 56.0));
                renderer.draw_image_with_opacity(
                    &format!("opacity-{id}"),
                    0,
                    &Image {
                        rgba: vec![255, 255, 255, source_alpha],
                        pixel_width: 1,
                        pixel_height: 1,
                    },
                    Box2D::new(point(x, 0.0), point(x + 32.0, 64.0)),
                    opacity,
                );
                renderer.restore();
                renderer.end_node(id);
            }
            renderer.request_screenshot_capture(frame_id as u32);
            renderer.flush();
            device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("GPU readback");
            let frame = renderer
                .take_screenshot_capture(frame_id as u32)
                .expect("captured frame");
            for (x, source_alpha) in [(16, 255.0), (48, 128.0)] {
                let alpha = frame.rgba[(32 * frame.width as usize + x) * 4 + 3];
                let expected = (source_alpha * opacity).round() as u8;
                assert!(
                    alpha.abs_diff(expected) <= 1,
                    "mirror={mirror}, opacity={opacity}: {alpha} != {expected}"
                );
            }
            assert_pixel(&frame, 1, 32, [0, 0, 0, 0]);
            let stats = renderer.take_resource_churn_stats();
            assert_eq!(stats.texture_creates, if frame_id == 0 { 2 } else { 0 });
            assert_eq!(
                stats.texture_upload_bytes,
                if frame_id == 0 { 8 } else { 0 }
            );
        }
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn gradient_segments_preserve_hard_stops_endpoints_and_bank_boundaries() {
    use crate::{GradientStop, GradientType};

    let (_layer, mut renderer, device) = retained_update_renderer(true);
    // Pixel centers coincide with the first, interior and last duplicated stops.
    let positions = [2.5, 2.5, 6.5, 12.5, 12.5, 20.5, 28.5, 28.5];
    for (frame, count) in [8, 5, 1, 4, 7, 2, 6, 3, 8].into_iter().enumerate() {
        renderer.begin_node(1, 0, 0);
        renderer.fill_path(
            rect(0., 0., 32., 32.),
            Fill::Gradient {
                gradient_type: GradientType::Linear,
                pos: point(0., 0.),
                main_axis: Vector2D::new(32., 0.),
                off_axis: Vector2D::zero(),
                stops: positions[..count]
                    .iter()
                    .enumerate()
                    .map(|(i, &stop)| GradientStop {
                        color: Color::rgba(i as f32 / 7., 0., 0., 1.),
                        stop,
                    })
                    .collect(),
            },
        );
        renderer.end_node(1);
        renderer.request_screenshot_capture(frame as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let image = renderer.take_screenshot_capture(frame as u32).unwrap();
        for x in 0..32 {
            let at = x as f32 + 0.5;
            let index = if at <= positions[0] {
                0.
            } else if at >= positions[count - 1] {
                (count - 1) as f32
            } else {
                let right = positions[..count].iter().position(|&s| s > at).unwrap();
                let start = positions[right - 1];
                (right - 1) as f32 + (at - start) / (positions[right] - start)
            };
            let expected = (index * 255. / 7.).round() as u8;
            let actual = image.rgba[(8 * 32 + x) * 4];
            assert!(
                expected.abs_diff(actual) <= 1,
                "count={count}, x={x}, expected={expected}, actual={actual}"
            );
        }
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn paint_blend_pixels_preserve_alpha_geometry_and_retained_updates() {
    use crate::{GradientStop, GradientType, Vector2D};
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 64, 64, [1.0, 1.0]),
        )
    })
    .expect("Metal backend");
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    let gradient = |reverse: bool, color0: Color, color1: Color| Fill::Gradient {
        gradient_type: GradientType::Linear,
        pos: point(if reverse { 64.0 } else { 0.0 }, 0.0),
        main_axis: Vector2D::new(if reverse { -64.0 } else { 64.0 }, 0.0),
        off_axis: Vector2D::zero(),
        stops: vec![
            GradientStop {
                color: color0,
                stop: 0.0,
            },
            GradientStop {
                color: color1,
                stop: 64.0,
            },
        ],
    };
    for (frame_id, opacity) in [1.0, 0.5, 0.25].into_iter().enumerate() {
        renderer.begin_node(1, 0, 0);
        renderer.fill_path(
            rect(0.0, 0.0, 64.0, 32.0),
            Fill::Blend(vec![
                (
                    gradient(
                        false,
                        Color::rgba(1.0, 0.0, 0.0, 0.0),
                        Color::rgba(1.0, 0.0, 0.0, 0.0),
                    ),
                    0.5,
                ),
                (Fill::Solid(Color::rgba(0.0, 0.0, 1.0, opacity)), 0.5),
            ]),
        );
        renderer.end_node(1);
        renderer.begin_node(2, 1, 0);
        // More than a uniform batch's former 64-gradient ceiling. This is one
        // paint, not 160 source-over draws; reversing the axes cancels the ramp.
        let black = Color::rgba(0.0, 0.0, 0.0, 1.0);
        let white = Color::rgba(1.0, 1.0, 1.0, 1.0);
        renderer.fill_path(
            rect(0.0, 32.0, 64.0, 32.0),
            Fill::Blend(
                (0..160)
                    .map(|i| (gradient(i % 2 == 0, black, white), 1.0 / 160.0))
                    .collect(),
            ),
        );
        renderer.end_node(2);
        renderer.request_screenshot_capture(frame_id as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let frame = renderer.take_screenshot_capture(frame_id as u32).unwrap();
        for x in [4, 32, 60] {
            let pixel = &frame.rgba[(16 * 64 + x) * 4..(16 * 64 + x) * 4 + 4];
            assert_eq!(
                pixel[0], 0,
                "transparent red must not contaminate the mixture"
            );
            assert!(
                pixel[2].abs_diff(pixel[3]) <= 1,
                "premultiplied blue: {pixel:?}"
            );
            assert!(
                pixel[3].abs_diff((opacity * 0.5 * 255.0).round() as u8) <= 1,
                "{pixel:?}"
            );
            let gray = &frame.rgba[(48 * 64 + x) * 4..(48 * 64 + x) * 4 + 4];
            for channel in &gray[..3] {
                assert!(channel.abs_diff(128) <= 1, "{gray:?}");
            }
            assert_eq!(gray[3], 255);
        }
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn radial_pixels_cover_focus_transforms_masks_and_crossfades() {
    use crate::{AlphaMaskPaint, GradientStop, GradientType, Vector2D};
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 128, 128, [1.0, 1.0]),
        )
    })
    .expect("Metal backend");
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    // Expected positions follow circles at known t: center=(1-t)*focus, radius=t.
    // Negative t below denotes the unpainted region outside the radial cone.
    let cases = [
        (
            point(0.0, 0.0),
            Vector2D::new(24.0, 0.0),
            Vector2D::new(0.0, 24.0),
            vec![
                (64, 64, 0.0),
                (76, 64, 0.5),
                (64, 76, 0.5),
                (52, 64, 0.5),
                (40, 64, 1.0),
            ],
        ),
        (
            point(0.5, 0.0),
            Vector2D::new(24.0, 0.0),
            Vector2D::new(0.0, 24.0),
            vec![
                (76, 64, 0.0),
                (64, 64, 1.0 / 3.0),
                (70, 76, 0.5),
                (82, 64, 0.5),
                (40, 64, 1.0),
            ],
        ),
        // Reflection + shear + nonuniform scale must preserve the signed inverse basis.
        (
            point(0.5, 0.0),
            Vector2D::new(-32.0, 0.0),
            Vector2D::new(16.0, 16.0),
            vec![
                (48, 64, 0.0),
                (64, 72, 0.5),
                (40, 64, 0.5),
                (72, 64, 0.5),
                (80, 80, 1.0),
            ],
        ),
        // Focus on the outer circle uses the linear limit of the quadratic.
        (
            point(1.0, 0.0),
            Vector2D::new(24.0, 0.0),
            Vector2D::new(0.0, 24.0),
            vec![(64, 64, 0.5), (76, 76, 0.5), (40, 64, 1.0), (100, 64, -1.0)],
        ),
        (
            point(2.0, 0.0),
            Vector2D::new(24.0, 0.0),
            Vector2D::new(0.0, 24.0),
            vec![
                (64, 64, 2.0),
                (88, 64, 1.0),
                (40, 64, 3.0),
                (100, 64, 0.5),
                (112, 64, -1.0),
                (112, 88, -1.0),
            ],
        ),
        // A collapsed transform paints nothing, rather than a spuriously huge circle.
        (
            point(0.0, 0.0),
            Vector2D::new(24.0, 0.0),
            Vector2D::new(12.0, 0.0),
            vec![(64, 64, -1.0), (76, 64, -1.0), (64, 76, -1.0)],
        ),
    ];
    let mut capture = 0;
    for dpr in [[1.0, 1.0], [2.0, 3.0]] {
        renderer.resize_surface(128.0 * dpr[0], 128.0 * dpr[1]);
        renderer.set_viewport(128.0, 128.0, dpr);
        for (focus, axis, off, samples) in cases.clone() {
            let radial = Fill::Gradient {
                gradient_type: GradientType::Radial { focal_point: focus },
                pos: point(64.0 + 0.5 / dpr[0], 64.0 + 0.5 / dpr[1]),
                main_axis: axis,
                off_axis: off,
                stops: vec![
                    GradientStop {
                        color: Color::rgba(1.0, 0.0, 0.0, 1.0),
                        stop: 0.0,
                    },
                    GradientStop {
                        color: Color::rgba(1.0, 0.0, 0.0, 0.0),
                        stop: 1.0,
                    },
                ],
            };
            let linear = Fill::Gradient {
                gradient_type: GradientType::Linear,
                pos: point(0.0, 0.0),
                main_axis: Vector2D::new(128.0, 0.0),
                off_axis: Vector2D::zero(),
                stops: vec![
                    GradientStop {
                        color: Color::rgba(0.0, 0.0, 1.0, 0.5),
                        stop: 0.0,
                    },
                    GradientStop {
                        color: Color::rgba(0.0, 0.0, 1.0, 0.5),
                        stop: 128.0,
                    },
                ],
            };
            // Reuse the same retained node as geometry, focus, weights and masking change.
            // The reversal visits an earlier displayed mixture, then returns to radial.
            for weight in [1.0, 0.375, 0.75, 1.0] {
                let paint = if weight == 1.0 {
                    radial.clone()
                } else {
                    Fill::Blend(vec![
                        (radial.clone(), weight),
                        (linear.clone(), 1.0 - weight),
                    ])
                };
                for masked in [false, true] {
                    renderer.begin_node(1, 0, 0);
                    renderer.save();
                    if masked {
                        renderer.clip_alpha(
                            vec![AlphaMaskPaint {
                                composition: None,
                                path: rect(0.0, 0.0, 128.0, 128.0),
                                transform: Transform2D::identity(),
                                fill: paint.clone(),
                                opacity: 1.0,
                            }],
                            0.0,
                        );
                    }
                    renderer.fill_path(
                        rect(0.0, 0.0, 128.0, 128.0),
                        if masked {
                            Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 1.0))
                        } else {
                            paint.clone()
                        },
                    );
                    renderer.restore();
                    renderer.end_node(1);
                    renderer.request_screenshot_capture(capture);
                    renderer.flush();
                    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                    let frame = renderer.take_screenshot_capture(capture).unwrap();
                    capture += 1;
                    for &(x, y, t) in &samples {
                        let red = if t < 0.0 {
                            0.0
                        } else {
                            (1.0_f32 - t).clamp(0.0, 1.0) * weight
                        };
                        let blue = 0.5 * (1.0 - weight);
                        let alpha = red + blue;
                        let expected = if masked {
                            [alpha; 4]
                        } else {
                            [red, 0.0, blue, alpha]
                        };
                        let offset =
                            (y * dpr[1] as usize * frame.width as usize + x * dpr[0] as usize) * 4;
                        let pixel = &frame.rgba[offset..offset + 4];
                        for (actual, expected) in pixel.iter().zip(expected) {
                            assert!(actual.abs_diff((expected*255.0).round() as u8)<=2,
                            "focus={focus:?} axis={axis:?} off={off:?} weight={weight} mask={masked} ({x},{y}) t={t}: {pixel:?}");
                        }
                    }
                }
            }
        }
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn retained_subtree_opacity_pixels_and_reuse() {
    use pax_runtime_api::OpacityScope;
    for mirror in [false, true] {
        let layer = MetalLayer::new();
        let mut backend = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer(
                layer.0.cast(),
                RenderConfig::new(true, 96, 64, [1.0, 1.0]),
            )
        })
        .expect("Metal backend");
        let device = backend.device.clone();
        if mirror {
            backend.surface_config.usage.remove(TextureUsages::COPY_SRC);
        }
        let mut renderer = WgpuRenderer::new(backend);
        for (frame_id, opacity) in [0.75, 1.0, 0.5, 0.25, 0.0, 1.0].into_iter().enumerate() {
            for (id, x) in [(1, 0.0), (2, 16.0)] {
                renderer.begin_node(id, id as i32, 0);
                renderer.set_node_opacity_scopes(
                    id,
                    &[OpacityScope {
                        node_id: 100,
                        opacity,
                    }],
                );
                renderer.save();
                renderer.clip(rect(4.0, 4.0, 52.0, 56.0));
                renderer.fill_path(
                    rect(x, 0.0, 40.0, 64.0),
                    Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 1.0)),
                );
                renderer.restore();
                renderer.end_node(id);
            }
            // A nested group containing an image and an overlapping vector. Half source alpha
            // tests transparent-on-transparent composition: .5 over .5 = .75, then two fades.
            for id in [3, 4] {
                renderer.begin_node(id, id as i32, 0);
                renderer.set_node_opacity_scopes(
                    id,
                    &[
                        OpacityScope {
                            node_id: 200,
                            opacity,
                        },
                        OpacityScope {
                            node_id: 201,
                            opacity: 0.5,
                        },
                    ],
                );
                if id == 3 {
                    renderer.draw_image(
                        "translucent",
                        0,
                        &Image {
                            rgba: vec![255, 255, 255, 128],
                            pixel_width: 1,
                            pixel_height: 1,
                        },
                        Box2D::new(point(64.0, 0.0), point(96.0, 64.0)),
                    );
                } else {
                    renderer.fill_path(
                        rect(64.0, 0.0, 32.0, 64.0),
                        Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 0.5)),
                    );
                }
                renderer.end_node(id);
            }
            renderer.request_screenshot_capture(frame_id as u32);
            renderer.flush();
            device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("readback");
            let frame = renderer
                .take_screenshot_capture(frame_id as u32)
                .expect("capture");
            let expected = (255.0 * opacity).round() as u8;
            for x in [8, 24, 48] {
                let actual = frame.rgba[(32 * frame.width as usize + x) * 4 + 3];
                assert!(actual.abs_diff(expected) <= 1, "mirror={mirror}, opacity={opacity}, x={x}, alpha={actual}, expected={expected}");
            }
            let nested = frame.rgba[(32 * frame.width as usize + 80) * 4 + 3];
            let expected_nested =
                (255.0 * (0.5 + (128.0 / 255.0) * 0.5) * 0.5 * opacity).round() as u8;
            assert!(
                nested.abs_diff(expected_nested) <= 2,
                "nested alpha {nested} != {expected_nested}"
            );
            assert_pixel(&frame, 1, 32, [0, 0, 0, 0]);
            let stats = renderer.take_resource_churn_stats();
            assert_eq!(
                stats.opacity_group_renders,
                if frame_id == 0 { 3 } else { 0 }
            );
            assert_eq!(stats.texture_creates, if frame_id == 0 { 1 } else { 0 });
            if frame_id > 0 {
                assert_eq!(stats.vector_buffer_rebuilds, 0);
                assert_eq!(stats.texture_upload_bytes, 0);
                assert_eq!(stats.image_draw_creates, 0);
                assert_eq!(
                    stats.retained_draws, 0,
                    "cached fades must not replay their contents"
                );
            }
        }
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn retained_subtree_content_invalidation_and_color() {
    use pax_runtime_api::OpacityScope;
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 128, 64, [1.0, 1.0]),
        )
    })
    .expect("Metal backend");
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    for frame_id in 0..5 {
        let color = if frame_id < 2 {
            Color::rgba(0.2, 0.7, 0.4, 1.0)
        } else {
            Color::rgba(0.8, 0.3, 0.1, 1.0)
        };
        let shift = if frame_id >= 3 { 8.0 } else { 0.0 };
        for id in [1, 2, 3] {
            renderer.begin_node(id, id as i32, 0);
            if id < 3 {
                renderer.set_node_opacity_scopes(
                    id,
                    &[OpacityScope {
                        node_id: 100,
                        opacity: 0.5,
                    }],
                );
            }
            renderer.save();
            let x = if id == 3 { 64.0 } else { 0.0 };
            renderer.transform(Transform2D::translation(x + 32.0, 32.0));
            renderer.transform(Transform2D::rotation(Angle::degrees(20.0)));
            // Nonrectangular stencil, changing independently of the node's paint transform.
            renderer.clip(rect(-20.0 + shift, -20.0, 32.0, 32.0));
            renderer.fill_path_with_opacity(
                rect(-32.0, -32.0, 64.0, 64.0),
                Fill::Solid(color),
                if id == 3 { 0.5 } else { 1.0 },
            );
            renderer.restore();
            renderer.end_node(id);
        }
        if frame_id == 4 {
            renderer.remove_node(1);
        }
        renderer.request_screenshot_capture(frame_id);
        renderer.flush();
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("readback");
        let frame = renderer.take_screenshot_capture(frame_id).expect("capture");
        for y in 4..60 {
            for x in 4..60 {
                let a = (y * 128 + x) * 4;
                let b = (y * 128 + x + 64) * 4;
                // Antialiased overlapping edges accumulate coverage before the group fade;
                // compare only the fully covered interior and exterior to the single paint.
                let alpha = frame.rgba[b + 3];
                if alpha == 128 || alpha == 0 {
                    for channel in 0..4 {
                        assert!(
                            frame.rgba[a + channel].abs_diff(frame.rgba[b + channel]) <= 2,
                            "frame={frame_id} pixel=({x},{y}) grouped={:?} reference={:?}",
                            &frame.rgba[a..a + 4],
                            &frame.rgba[b..b + 4]
                        );
                    }
                }
            }
        }
        let stats = renderer.take_resource_churn_stats();
        assert_eq!(
            stats.opacity_group_renders,
            u64::from(frame_id != 1),
            "content changes must invalidate the cache"
        );
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn retained_subtree_shared_image_refresh_and_final_removal() {
    use pax_runtime_api::OpacityScope;
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 64, 32, [1.0, 1.0]),
        )
    })
    .expect("Metal backend");
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    for frame_id in 0..5 {
        // Only the outside consumer replays when new shared artwork arrives.
        // The group must notice the new texture version despite retaining its draw.
        for id in [1, 2] {
            if id == 1 && frame_id > 0 {
                continue;
            }
            if frame_id >= 3 {
                continue;
            }
            renderer.begin_node(id, id as i32, 0);
            if id == 1 {
                renderer.set_node_opacity_scopes(
                    id,
                    &[OpacityScope {
                        node_id: 100,
                        opacity: 0.5,
                    }],
                );
            }
            let changed = frame_id >= 1;
            renderer.draw_image(
                "shared",
                u64::from(changed),
                &Image {
                    rgba: if changed {
                        vec![0, 255, 0, 255]
                    } else {
                        vec![255, 0, 0, 255]
                    },
                    pixel_width: 1,
                    pixel_height: 1,
                },
                Box2D::new(
                    point((id - 1) as f32 * 32.0, 0.0),
                    point(id as f32 * 32.0, 32.0),
                ),
            );
            renderer.end_node(id);
        }
        if frame_id == 3 {
            renderer.remove_node(1);
            renderer.remove_node(2);
        }
        renderer.request_screenshot_capture(frame_id);
        renderer.flush();
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("readback");
        let frame = renderer.take_screenshot_capture(frame_id).expect("capture");
        if frame_id < 3 {
            let pixel = &frame.rgba[(16 * 64 + 16) * 4..(16 * 64 + 16) * 4 + 4];
            let channel = usize::from(frame_id > 0);
            assert!(
                pixel[channel] > 100,
                "shared image color at frame {frame_id}: {pixel:?}"
            );
            assert!(pixel[1 - channel] <= 1);
            assert!(pixel[3].abs_diff(128) <= 1);
        } else {
            assert_pixel(&frame, 16, 16, [0, 0, 0, 0]);
            assert_pixel(&frame, 48, 16, [0, 0, 0, 0]);
        }
        let stats = renderer.take_resource_churn_stats();
        assert_eq!(stats.opacity_group_renders, u64::from(frame_id <= 1));
        assert_eq!(stats.texture_creates, u64::from(frame_id <= 1));
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn retained_subtree_gradient_image_seam_at_fractional_translation() {
    use crate::{GradientStop, GradientType, Vector2D};
    use pax_runtime_api::OpacityScope;
    for dpr in [1.0, 1.25, 2.0, 3.0] {
        let layer = MetalLayer::new();
        let backend = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer(
                layer.0.cast(),
                RenderConfig::new(true, (64.0 * dpr) as u32, (80.0 * dpr) as u32, [dpr, dpr]),
            )
        })
        .expect("Metal backend");
        let device = backend.device.clone();
        let mut renderer = WgpuRenderer::new(backend);
        for step in 0..256 {
            let y = 8.0 + (step % 64) as f32 / 64.0;
            // Start opaque to cover the uncached path before introducing a group surface.
            let opacity = [1.0, 0.25, 0.5, 0.75][step as usize / 64];
            for id in [1, 2, 3] {
                renderer.begin_node(id, id as i32, 0);
                renderer.set_node_opacity_scopes(
                    id,
                    &[OpacityScope {
                        node_id: 100,
                        opacity,
                    }],
                );
                renderer.save();
                renderer.transform(Transform2D::translation(8.0, y));
                match id {
                    1 => renderer.fill_path(
                        rect(0.0, 0.0, 48.0, 64.0),
                        Fill::Solid(Color::rgba(0.0, 0.0, 0.0, 1.0)),
                    ),
                    2 => {
                        // ImageFit::Fill draws a larger image through the element's clip.
                        renderer.clip(rect(0.0, 0.0, 48.0, 40.0));
                        renderer.draw_image(
                            "bright",
                            0,
                            &Image {
                                rgba: vec![255, 255, 255, 255],
                                pixel_width: 1,
                                pixel_height: 1,
                            },
                            Box2D::new(point(0.0, -4.0), point(48.0, 44.0)),
                        );
                    }
                    _ => renderer.fill_path(
                        rect(0.0, 0.0, 48.0, 40.0),
                        Fill::Gradient {
                            gradient_type: GradientType::Linear,
                            pos: point(8.0, y),
                            main_axis: Vector2D::new(0.0, 40.0),
                            off_axis: Vector2D::new(1.0, 0.0),
                            stops: vec![
                                GradientStop {
                                    stop: 0.0,
                                    color: Color::rgba(0.0, 0.0, 0.0, 0.0),
                                },
                                GradientStop {
                                    stop: 40.0,
                                    color: Color::rgba(0.0, 0.0, 0.0, 1.0),
                                },
                            ],
                        },
                    ),
                }
                renderer.restore();
                renderer.end_node(id);
            }
            renderer.request_screenshot_capture(step);
            renderer.flush();
            device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("readback");
            let frame = renderer.take_screenshot_capture(step).expect("capture");
            let seam_y = ((y + 40.0) * dpr).floor() as usize;
            for py in seam_y.saturating_sub(1)..=seam_y + 1 {
                let offset = (py * frame.width as usize + (32.0 * dpr) as usize) * 4;
                let pixel = &frame.rgba[offset..offset + 4];
                // At most one pixel above the edge, the gradient has already almost
                // reached opaque black. An exposed white-image fringe is a regression.
                assert!(
                    pixel[0] < 40,
                    "dpr={dpr} opacity={opacity} step={step} y={py} seam={seam_y}: {pixel:?}"
                );
            }
        }
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn paint_blend_updates_invalidate_composed_group_pixels() {
    use pax_runtime_api::OpacityScope;
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 32, 32, [1.0, 1.0]),
        )
    })
    .expect("Metal backend");
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    for (frame_id, weight) in [0.25, 0.75, 0.25, 0.25].into_iter().enumerate() {
        renderer.begin_node(1, 0, 0);
        renderer.set_node_opacity_scopes(
            1,
            &[OpacityScope {
                node_id: 100,
                opacity: 0.5,
            }],
        );
        renderer.fill_path(
            rect(0.0, 0.0, 32.0, 32.0),
            Fill::Blend(vec![
                (Fill::Solid(Color::rgba(1.0, 0.0, 0.0, 1.0)), weight),
                (Fill::Solid(Color::rgba(0.0, 0.0, 1.0, 1.0)), 1.0 - weight),
            ]),
        );
        renderer.end_node(1);
        renderer.request_screenshot_capture(frame_id as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let frame = renderer.take_screenshot_capture(frame_id as u32).unwrap();
        let pixel = &frame.rgba[(16 * 32 + 16) * 4..(16 * 32 + 16) * 4 + 4];
        for (actual, expected) in pixel
            .iter()
            .zip([weight * 0.5, 0.0, (1.0 - weight) * 0.5, 0.5])
        {
            assert!(
                actual.abs_diff((expected * 255.0).round() as u8) <= 1,
                "{pixel:?}"
            );
        }
        assert_eq!(
            renderer.take_resource_churn_stats().opacity_group_renders,
            u64::from(frame_id != 3)
        );
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn layered_gradient_strokes_match_fill_and_reuse_geometry() {
    use crate::{
        DrawRange, GradientStop, GradientType, Material, Stroke, StrokeCap, StrokeJoin, Vector2D,
    };
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 128, 80, [1.0, 1.0]),
        )
    })
    .expect("Metal backend");
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    let mut builder = Path::builder();
    builder.begin(point(16.0, 45.0));
    builder.line_to(point(112.0, 45.0));
    builder.end(false);
    let path = builder.build();
    for frame_id in 0..4 {
        let paint = Fill::Gradient {
            gradient_type: GradientType::Linear,
            pos: point(16.0, 0.0),
            main_axis: Vector2D::new(96.0, 0.0),
            off_axis: Vector2D::new(0.0, 1.0),
            stops: vec![
                GradientStop {
                    color: Color::rgba(1.0, 0.0, 0.0, 1.0),
                    stop: 0.0,
                },
                GradientStop {
                    color: Color::rgba(0.0, (frame_id % 2) as f32, 1.0, 1.0),
                    stop: 96.0,
                },
            ],
        };
        renderer.begin_node(1, 0, 0);
        renderer.fill_path(rect(16.0, 5.0, 96.0, 16.0), paint.clone());
        // Back-to-front submission: wide gradient, then narrow white highlight.
        for (width, fill) in [
            (12.0, paint),
            (2.0, Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 1.0))),
        ] {
            renderer.stroke_path_with_draw_range_and_material_and_opacity(
                path.clone(),
                Stroke {
                    fill,
                    weight: width,
                    cap: StrokeCap::Round,
                    join: StrokeJoin::Round,
                },
                Material::default(),
                1.0,
                DrawRange::enabled(0.0, if frame_id % 2 == 0 { 0.5 } else { 0.9 }),
            );
        }
        renderer.end_node(1);
        renderer.request_screenshot_capture(frame_id);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let frame = renderer.take_screenshot_capture(frame_id).unwrap();
        let pixel = |x: usize, y: usize| &frame.rgba[(y * 128 + x) * 4..(y * 128 + x) * 4 + 4];
        assert_eq!(
            pixel(40, 10),
            pixel(40, 49),
            "fill/stroke paint coordinates disagree"
        );
        assert_eq!(
            pixel(40, 45),
            &[255; 4],
            "top stroke must cover lower paint"
        );
        let stats = renderer.take_resource_churn_stats();
        if frame_id > 0 {
            assert_eq!(
                stats.tessellated_vertices, 0,
                "paint and reveal must reuse geometry"
            );
            assert_eq!(stats.vector_geometry_cache_misses, 0);
        }
    }
    renderer.remove_node(1);
    renderer.flush();
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn layered_alpha_paint_updates_reuse_mask_tessellation() {
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 32, 32, [1.0, 1.0]),
        )
    })
    .expect("Metal backend");
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    for (frame_id, alpha) in [0.5, 1.0, 0.5].into_iter().enumerate() {
        renderer.begin_node(1, 0, 0);
        renderer.save();
        renderer.clip_alpha(
            (0..2)
                .map(|_| crate::AlphaMaskPaint {
                    path: rect(0.0, 0.0, 32.0, 32.0),
                    transform: Transform2D::identity(),
                    fill: Fill::Solid(Color::rgba(1.0, 1.0, 1.0, alpha)),
                    opacity: 1.0,
                    composition: Some((20, 0.5)),
                })
                .collect(),
            0.0,
        );
        renderer.fill_path(
            rect(0.0, 0.0, 32.0, 32.0),
            Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 1.0)),
        );
        renderer.restore();
        renderer.end_node(1);
        renderer.request_screenshot_capture(frame_id as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let frame = renderer.take_screenshot_capture(frame_id as u32).unwrap();
        let expected = ((1.0 - (1.0 - alpha).powi(2)) * 0.5 * 255.0).round() as u8;
        assert!(frame.rgba[(16 * 32 + 16) * 4 + 3].abs_diff(expected) <= 1);
        let stats = renderer.take_resource_churn_stats();
        if frame_id > 0 {
            assert_eq!(stats.tessellated_vertices, 0);
        }
    }
    renderer.remove_node(1);
    renderer.flush();
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn captured_alpha_subtree_opacity_clips_reveal_and_retirement() {
    use crate::{DrawRange, Material, Stroke, StrokeCap, StrokeJoin};
    use pax_runtime_api::OpacityScope;
    for dpr in [[1.0, 1.0], [2.0, 2.0]] {
        let layer = MetalLayer::new();
        let backend = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer(
                layer.0.cast(),
                RenderConfig::new(true, (128.0 * dpr[0]) as u32, (64.0 * dpr[1]) as u32, dpr),
            )
        })
        .unwrap();
        let device = backend.device.clone();
        let mut renderer = WgpuRenderer::new(backend);
        renderer.set_viewport(128.0, 64.0, dpr);
        let mut path = Path::builder();
        path.begin(point(16.0, 48.0));
        path.line_to(point(112.0, 48.0));
        path.end(false);
        let path = path.build();
        for (frame_id, reveal) in [0.5, 0.9, 0.9, 0.25].into_iter().enumerate() {
            renderer.begin_node(10, 0, 0);
            renderer.save();
            renderer.begin_alpha_source(Transform2D::identity(), 0.0);
            renderer.begin_node(11, 0, 0);
            renderer.save();
            renderer.clip(rect(8.0, 8.0, 104.0, 48.0));
            renderer.end_node(11);
            for (id, x) in [(12, 0.0), (13, 32.0)] {
                renderer.begin_node(id, 0, 0);
                renderer.set_node_opacity_scopes(
                    id,
                    &[OpacityScope {
                        node_id: 100,
                        opacity: 0.5,
                    }],
                );
                // Black source RGB must produce the same mask as white.
                renderer.fill_path(
                    rect(x, 0.0, 64.0, 28.0),
                    Fill::Solid(Color::rgba(0.0, 0.0, 0.0, 1.0)),
                );
                renderer.end_node(id);
            }
            renderer.begin_node(14, 0, 0);
            renderer.stroke_path_with_draw_range_and_material_and_opacity(
                path.clone(),
                Stroke {
                    fill: Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 1.0)),
                    weight: 8.0,
                    cap: StrokeCap::Round,
                    join: StrokeJoin::Round,
                },
                Material::default(),
                1.0,
                DrawRange::enabled(0.0, reveal),
            );
            renderer.end_node(14);
            renderer.restore();
            renderer.end_alpha_source();
            renderer.fill_path(
                rect(0.0, 0.0, 128.0, 64.0),
                Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 1.0)),
            );
            renderer.restore();
            renderer.end_node(10);
            renderer.request_screenshot_capture(frame_id as u32);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let frame = renderer.take_screenshot_capture(frame_id as u32).unwrap();
            let alpha = |x: usize, y: usize| {
                frame.rgba
                    [((y * dpr[1] as usize) * frame.width as usize + x * dpr[0] as usize) * 4 + 3]
            };
            for x in [16, 48, 80] {
                assert!(
                    alpha(x, 16).abs_diff(128) <= 1,
                    "source group opacity at {x}: {}",
                    alpha(x, 16)
                );
            }
            assert_eq!(alpha(4, 16), 0, "source-side clip");
            assert_eq!(
                alpha(100, 16),
                0,
                "source must not appear in visible sequence"
            );
            assert_eq!(alpha(24, 48), 255);
            assert_eq!(alpha(90, 48), if reveal > 0.8 { 255 } else { 0 });
            let stats = renderer.take_resource_churn_stats();
            if frame_id > 0 {
                assert_eq!(
                    stats.tessellated_vertices, 0,
                    "source reveals reuse stroke geometry"
                );
            }
            assert_eq!(stats.alpha_source_renders, u64::from(frame_id != 2));
            assert_eq!(renderer.visible_node_count(), 1);
        }
        renderer.remove_node(10);
        renderer.flush();
        assert_eq!(renderer.visible_node_count(), 0);
        assert_eq!(renderer.alpha_source_resource_counts(), (0, 0, 0));
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn captured_alpha_feather_reads_beyond_tile_and_nested_sources() {
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 64, 64, [1.0, 1.0]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    for frame_id in 0..2 {
        renderer.begin_node(1, 0, 0);
        renderer.save();
        // This parent mask applies to the consuming content, not to source capture or its blur.
        renderer.clip(rect(0.0, 8.0, 64.0, 48.0));
        renderer.begin_alpha_source(Transform2D::identity(), 4.0);
        renderer.begin_node(2, 0, 0);
        renderer.save();
        renderer.begin_alpha_source(Transform2D::identity(), 0.0);
        renderer.begin_node(3, 0, 0);
        renderer.fill_path(
            rect(-24.0, -24.0, 112.0, 112.0),
            Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 0.5)),
        );
        renderer.end_node(3);
        renderer.end_alpha_source();
        renderer.fill_path(
            rect(-24.0, -24.0, 112.0, 112.0),
            Fill::Solid(Color::rgba(1.0, 0.0, 0.0, 1.0)),
        );
        renderer.restore();
        renderer.end_node(2);
        renderer.end_alpha_source();
        renderer.fill_path(
            rect(0.0, 0.0, 64.0, 64.0),
            Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 1.0)),
        );
        renderer.restore();
        renderer.end_node(1);
        renderer.request_screenshot_capture(frame_id);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let frame = renderer.take_screenshot_capture(frame_id).unwrap();
        for (x, y) in [(0, 32), (1, 8), (32, 8), (63, 32), (32, 55)] {
            let alpha = frame.rgba[(y * 64 + x) * 4 + 3];
            assert!(
                alpha.abs_diff(128) <= 1,
                "feather/source domain at {x},{y}: {alpha}"
            );
        }
        assert_pixel(&frame, 32, 4, [0, 0, 0, 0]);
        let stats = renderer.take_resource_churn_stats();
        assert_eq!(
            stats.alpha_source_renders,
            if frame_id == 0 { 2 } else { 0 }
        );
    }
    renderer.remove_node(1);
    renderer.flush();
    assert_eq!(renderer.alpha_source_resource_counts(), (0, 0, 0));
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn detached_mask_stencil_changes_repaint_the_feathered_tile_edge() {
    let (_layer, mut renderer, device) = retained_update_renderer(false);
    let stencil = |renderer: &mut WgpuRenderer, open: bool| {
        renderer.begin_node(2, 0, 0);
        let mut path = Path::builder();
        if open {
            path.begin(point(-10., 0.));
            path.line_to(point(16., 16.));
            path.line_to(point(-10., 32.));
            path.end(true);
        }
        renderer.clip(path.build());
        renderer.end_node(2);
    };

    renderer.begin_node(1, 0, 0);
    renderer.save();
    renderer.begin_alpha_source(Transform2D::identity(), 4.);
    stencil(&mut renderer, true);
    renderer.begin_node(3, 0, 0);
    // All source ink ends two pixels left of the tile. Only its feather reaches x=0.
    renderer.fill_path(
        rect(-8., 4., 6., 24.),
        Fill::Solid(Color::rgba(1., 1., 1., 1.)),
    );
    renderer.end_node(3);
    renderer.end_alpha_source();
    renderer.fill_path(
        rect(0., 0., 32., 32.),
        Fill::Solid(Color::rgba(1., 1., 1., 1.)),
    );
    renderer.restore();
    renderer.end_node(1);

    for (id, open) in [(0, true), (1, false), (2, true)] {
        if id != 0 {
            assert!(!renderer.pending_repaint());
            renderer.save();
            stencil(&mut renderer, open);
            renderer.restore();
            assert!(
                renderer.pending_repaint(),
                "off-tile mask stencil edit did not invalidate the receiver (open={open})"
            );
        }
        submit_changed_scene(&mut renderer);
        renderer.request_screenshot_capture(id);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let pixels = renderer.take_screenshot_capture(id).unwrap();
        let alpha = pixels.rgba[16 * 32 * 4 + 3];
        if open {
            assert!(alpha > 5, "missing feather at the tile edge: {alpha}");
        } else {
            assert_eq!(alpha, 0, "closed stencil left stale feather");
        }
    }

    // An edit to the retained mask can reach the tile without a clip change.
    for (id, opacity) in [(3, 0.), (4, 1.)] {
        renderer.save();
        stencil(&mut renderer, true);
        renderer.begin_node(3, 0, 0);
        renderer.fill_path(
            rect(-8., 4., 6., 24.),
            Fill::Solid(Color::rgba(1., 1., 1., opacity)),
        );
        renderer.end_node(3);
        renderer.restore();
        submit_changed_scene(&mut renderer);
        renderer.request_screenshot_capture(id);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let pixels = renderer.take_screenshot_capture(id).unwrap();
        assert_eq!(pixels.rgba[16 * 32 * 4 + 3] > 5, opacity > 0.);
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn captured_alpha_matches_transformed_layered_gradient_strokes() {
    use crate::{
        DrawRange, GradientStop, GradientType, Material, Stroke, StrokeCap, StrokeJoin, Vector2D,
    };
    use pax_runtime_api::OpacityScope;
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 192, 96, [1.0, 1.0]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    let mut builder = Path::builder();
    builder.begin(point(8.0, 20.0));
    builder.line_to(point(65.0, 20.0));
    builder.end(false);
    let path = builder.build();
    for frame_id in 0..3 {
        let paint = Fill::Gradient {
            gradient_type: if frame_id == 0 {
                GradientType::Linear
            } else {
                GradientType::Radial {
                    focal_point: point(0.15, 0.0),
                }
            },
            pos: point(8.0, 20.0),
            main_axis: Vector2D::new(57.0, 0.0),
            off_axis: Vector2D::new(0.0, 57.0),
            stops: vec![
                GradientStop {
                    color: Color::rgba(1.0, 0.0, 0.0, 0.15),
                    stop: 0.0,
                },
                GradientStop {
                    color: Color::rgba(0.0, 1.0, 1.0, 0.85),
                    stop: 57.0,
                },
            ],
        };
        let paint = if frame_id == 2 {
            Fill::Blend(vec![
                (paint, 0.7),
                (Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 0.4)), 0.3),
            ])
        } else {
            paint
        };
        for masked in [false, true] {
            let offset = if masked { 96.0 } else { 0.0 };
            fn shifted(fill: &Fill, x: f32) -> Fill {
                match fill {
                    Fill::Gradient {
                        gradient_type,
                        pos,
                        main_axis,
                        off_axis,
                        stops,
                    } => Fill::Gradient {
                        gradient_type: gradient_type.clone(),
                        pos: point(pos.x + x, pos.y),
                        main_axis: *main_axis,
                        off_axis: *off_axis,
                        stops: stops.clone(),
                    },
                    Fill::Blend(terms) => Fill::Blend(
                        terms
                            .iter()
                            .map(|(fill, weight)| (shifted(fill, x), *weight))
                            .collect(),
                    ),
                    _ => fill.clone(),
                }
            }
            // Low-level GPU paints are already resolved in surface coordinates by the runtime.
            let paint = shifted(&paint, offset);
            let id = if masked { 10 } else { 1 };
            renderer.begin_node(id, id as i32, 0);
            renderer.save();
            if masked {
                renderer.begin_alpha_source(Transform2D::identity(), 0.0);
                renderer.begin_node(11, 0, 0);
            }
            let draw_id = if masked { 11 } else { 1 };
            renderer.set_node_opacity_scopes(
                draw_id,
                &[OpacityScope {
                    node_id: draw_id + 100,
                    opacity: 0.6,
                }],
            );
            renderer.save();
            // Shear and nonuniform scaling keep paint and geometry in the same local frame.
            renderer.transform(Transform2D::from_array([
                1.0,
                0.25,
                0.15,
                1.3,
                offset + 2.0,
                10.0,
            ]));
            renderer.fill_path(rect(8.0, 16.0, 57.0, 8.0), paint.clone());
            for (width, fill) in [
                (12.0, paint.clone()),
                (2.0, Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 0.3))),
            ] {
                renderer.stroke_path_with_draw_range_and_material_and_opacity(
                    path.clone(),
                    Stroke {
                        fill,
                        weight: width,
                        cap: StrokeCap::Round,
                        join: StrokeJoin::Round,
                    },
                    Material::default(),
                    0.8,
                    DrawRange::enabled(0.0, 0.8),
                );
            }
            renderer.restore();
            if masked {
                renderer.end_node(11);
                renderer.end_alpha_source();
                renderer.fill_path(
                    rect(96.0, 0.0, 96.0, 96.0),
                    Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 1.0)),
                );
            }
            renderer.restore();
            renderer.end_node(id);
        }
        renderer.request_screenshot_capture(frame_id);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let frame = renderer.take_screenshot_capture(frame_id).unwrap();
        for y in 0..96 {
            for x in 0..96 {
                let a = frame.rgba[(y * 192 + x) * 4 + 3];
                let b = frame.rgba[(y * 192 + x + 96) * 4 + 3];
                assert!(
                    a.abs_diff(b) <= 2,
                    "gradient frame {frame_id} at {x},{y}: visible={a}, mask={b}"
                );
            }
        }
        if frame_id > 0 {
            assert_eq!(renderer.take_resource_churn_stats().tessellated_vertices, 0);
        } else {
            renderer.take_resource_churn_stats();
        }
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn captured_empty_and_oversized_sources_fail_closed_independently() {
    let layer = MetalLayer::new();
    let mut backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 64, 32, [1.0, 1.0]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    // A small artificial limit exercises the failure path without allocating huge textures.
    backend.max_surface_dimension = 96;
    let mut renderer = WgpuRenderer::new(backend);
    for frame_id in 0..2 {
        for (owner, x) in [(1, 0.0), (10, 20.0), (20, 40.0)] {
            renderer.begin_node(owner, owner as i32, 0);
            renderer.save();
            renderer.begin_alpha_source(
                Transform2D::identity(),
                if owner == 10 && frame_id == 0 {
                    10.0
                } else {
                    0.0
                },
            );
            if owner != 1 {
                renderer.begin_node(owner + 1, 0, 0);
                renderer.fill_path(
                    rect(x, 0.0, 20.0, 32.0),
                    Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 1.0)),
                );
                renderer.end_node(owner + 1);
            }
            renderer.end_alpha_source();
            renderer.fill_path(
                rect(x, 0.0, 20.0, 32.0),
                Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 1.0)),
            );
            renderer.restore();
            renderer.end_node(owner);
        }
        renderer.request_screenshot_capture(frame_id);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let frame = renderer.take_screenshot_capture(frame_id).unwrap();
        assert_pixel(&frame, 10, 16, [0; 4]);
        assert_pixel(
            &frame,
            30,
            16,
            if frame_id == 0 { [0; 4] } else { [255; 4] },
        );
        assert_pixel(&frame, 50, 16, [255; 4]);
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn only_explicitly_lit_retained_scenes_redraw_when_lighting_changes() {
    for lit in [false, true] {
        for grouped in [false, true] {
            let layer = MetalLayer::new();
            let backend = pollster::block_on(unsafe {
                RenderBackend::to_core_animation_layer(
                    layer.0.cast(),
                    RenderConfig::new(true, 32, 32, [1.0, 1.0]),
                )
            })
            .expect("Metal backend");
            let mut renderer = WgpuRenderer::new(backend);
            renderer.begin_node(0, 0, 0);
            if grouped {
                renderer.set_node_opacity_scopes(
                    0,
                    &[pax_runtime_api::OpacityScope {
                        node_id: 100,
                        opacity: 0.5,
                    }],
                );
            }
            renderer.fill_path_with_material_and_opacity(
                rect(0.0, 0.0, 32.0, 32.0),
                Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 1.0)),
                if lit {
                    crate::Material::matte()
                } else {
                    crate::Material::default()
                },
                1.0,
            );
            renderer.end_node(0);
            let mut lighting = crate::SceneLighting::default();
            renderer.set_scene_lighting(lighting.clone());
            renderer.flush();
            let stats = renderer.take_resource_churn_stats();
            assert_eq!(stats.retained_nodes_considered, 1);
            assert_eq!(stats.opacity_group_renders, u64::from(grouped));

            for _ in 0..10 {
                renderer.set_scene_lighting(lighting.clone());
                renderer.flush_deferred();
                assert!(renderer.take_pending_command_buffers().is_empty());
            }
            let stats = renderer.take_resource_churn_stats();
            assert_eq!(stats.retained_nodes_considered, 0);
            assert_eq!(stats.opacity_group_renders, 0);

            lighting.active = true;
            lighting.ambient_is_authored = true;
            lighting.ambient_intensity = 0.5;
            renderer.set_scene_lighting(lighting);
            renderer.flush();
            let stats = renderer.take_resource_churn_stats();
            assert_eq!(stats.retained_nodes_considered, u64::from(lit));
            assert_eq!(stats.opacity_group_renders, u64::from(grouped && lit));
        }
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn default_paint_pixels_ignore_lights_while_explicit_matte_responds() {
    use crate::{LightShape, Material, SceneLight, SceneLighting};
    for queued in [false, true] {
        let (_layer, mut renderer, device) = retained_update_renderer(queued);
        renderer.begin_node(1, 0, 1);
        renderer.fill_path(
            rect(0., 0., 16., 32.),
            Fill::Solid(Color::rgba(1., 1., 1., 1.)),
        );
        renderer.end_node(1);
        renderer.begin_node(2, 1, 1);
        renderer.fill_path_with_material_and_opacity(
            rect(16., 0., 16., 32.),
            Fill::Solid(Color::rgba(1., 1., 1., 1.)),
            Material::matte(),
            1.,
        );
        renderer.end_node(2);
        for (frame, color) in [Color::rgba(1., 0., 0., 1.), Color::rgba(0., 0., 1., 1.)]
            .into_iter()
            .enumerate()
        {
            renderer.set_scene_lighting(SceneLighting {
                active: true,
                ambient_intensity: 0.,
                lights: vec![SceneLight {
                    shape: LightShape::Directional,
                    half_extent: [0.; 3],
                    position: [0., 0., 10.],
                    direction: [0., 0., -1.],
                    color,
                    intensity: 1.,
                    radius: 100.,
                }],
                ..Default::default()
            });
            renderer.request_screenshot_capture(frame as u32);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let pixels = renderer.take_screenshot_capture(frame as u32).unwrap();
            assert_pixel(&pixels, 8, 16, [255; 4]);
            let offset = (16 * 32 + 24) * 4;
            let lit = &pixels.rgba[offset..offset + 4];
            assert!(lit[if frame == 0 { 0 } else { 2 }] > 190, "{lit:?}");
            assert_eq!(lit[1], 0);
            assert_eq!(lit[if frame == 0 { 2 } else { 0 }], 0);
            assert_eq!(lit[3], 255);
        }
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn retained_transform_pages_pixels() {
    for (low_limits, mixed) in [(false, false), (true, false), (true, true)] {
        let layer = MetalLayer::new();
        let mut config = RenderConfig::new(true, 360, 256, [1.0, 1.0]);
        if low_limits {
            config.required_limits = Some(wgpu::Limits {
                max_storage_buffers_per_shader_stage: 1,
                max_storage_buffer_binding_size: 128 * 1024 * 1024,
                ..wgpu::Limits::downlevel_webgl2_defaults()
            });
        }
        let mut backend = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer(layer.0.cast(), config)
        })
        .expect("Metal backend");
        let device = backend.device.clone();
        // Cover the browser-style mirror and deferred submission together.
        backend.surface_config.usage.remove(TextureUsages::COPY_SRC);
        let mut renderer = WgpuRenderer::new(backend);
        if mixed {
            // One image selects the retained mixed-resource path instead of CPU batching.
            renderer.begin_node(1001, 1001, 0);
            renderer.draw_image(
                "blue",
                0,
                &Image {
                    rgba: vec![0, 0, 255, 255],
                    pixel_width: 1,
                    pixel_height: 1,
                },
                Box2D::new(point(350.0, 245.0), point(360.0, 256.0)),
            );
            renderer.end_node(1001);
        }
        for frame_id in 0..4 {
            eprintln!("limits={low_limits}, mixed={mixed}, frame={frame_id}");
            renderer.begin_node(1000, -1, 0);
            renderer.fill_path(
                rect(0.0, 0.0, 360.0, 256.0),
                Fill::Solid(Color::rgba(0.0, 0.0, 1.0, 1.0)),
            );
            renderer.end_node(1000);
            if frame_id == 2 {
                for id in 0..600 {
                    assert!(renderer.remove_node(id));
                }
            }
            for id in 0..600 {
                let x = (id % 30) as f32 * 12.0 + 1.0 + (frame_id % 2) as f32;
                let y = (id / 30) as f32 * 12.0 + 1.0;
                renderer.begin_node(id, id as i32, 0);
                renderer.save();
                renderer.transform(Transform2D::from_array([1.0, 0.1, 0.0, 1.0, x, y]));
                renderer.clip(rect(1.0, 1.0, 6.0, 6.0));
                let opacity = if id % 2 == 0 { 1.0 } else { 0.5 };
                renderer.draw_local_paint(id as u64, opacity, |renderer| {
                    assert!(frame_id == 0 || frame_id == 2, "a warm placement re-recorded its fill");
                    renderer.fill_path_with_opacity(
                        rect(0.0, 0.0, 10.0, 10.0),
                        Fill::Solid(Color::rgba(1.0, 0.0, 0.0, 1.0)),
                        opacity as f32,
                    );
                });
                renderer.restore();
                renderer.end_node(id);
            }
            renderer.request_screenshot_capture(frame_id);
            renderer.flush_deferred();
            let commands = renderer.take_pending_command_buffers();
            assert!(
                commands.len() <= 4,
                "clip count must not multiply command buffers"
            );
            renderer.submit_command_buffers(commands);
            renderer.complete_submitted_work();
            renderer.present_deferred_frame();
            device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("GPU readback");
            let capture = renderer
                .take_screenshot_capture(frame_id)
                .expect("captured frame");
            for id in 0..600 {
                let x = (id % 30) as usize * 12 + 4 + (frame_id % 2) as usize;
                let y = (id / 30) as usize * 12 + 4;
                let expected = if id % 2 == 0 {
                    [255, 0, 0, 255]
                } else {
                    [128, 0, 127, 255]
                };
                let offset = (y * capture.width as usize + x) * 4;
                for (actual, expected) in capture.rgba[offset..offset + 4].iter().zip(expected) {
                    assert!(
                        (*actual as i32 - expected).abs() <= 1,
                        "limits={low_limits}, frame={frame_id}, node={id}, actual={:?}",
                        &capture.rgba[offset..offset + 4]
                    );
                }
                assert_pixel(&capture, x + 5, y, [0, 0, 255, 255]);
            }
            assert_pixel(&capture, 359, 255, [0, 0, 255, 255]);
            let stats = renderer.take_resource_churn_stats();
            if frame_id == 1 || frame_id == 3 {
                assert_eq!(stats.vector_buffer_rebuilds, 0);
                assert_eq!(stats.vector_geometry_rebuilds, 0);
                assert_eq!(stats.vector_resource_creates, 0);
                assert_eq!(stats.vector_resource_update_bytes, 0);
            }
        }
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn retained_resource_page_spans_pixels() {
    let layer = MetalLayer::new();
    let mut config = RenderConfig::new(true, 360, 256, [1.0, 1.0]);
    config.required_limits = Some(wgpu::Limits {
        max_storage_buffers_per_shader_stage: 1,
        max_storage_buffer_binding_size: 128 * 1024 * 1024,
        ..wgpu::Limits::downlevel_webgl2_defaults()
    });
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(layer.0.cast(), config)
    })
    .expect("Metal backend");
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    for frame_id in 0..4 {
        // Grow past the page boundary after resources have already been retained.
        let groups = if frame_id == 0 { 1 } else { 2 };
        for group in 0..groups {
            renderer.begin_node(group, group as i32, 0);
            for local in 0..300 {
                let id = group * 300 + local;
                renderer.save();
                renderer.transform(Transform2D::translation(
                    (id % 30) as f32 * 12.0 + 1.0 + (frame_id % 2) as f32,
                    (id / 30) as f32 * 12.0 + 1.0,
                ));
                renderer.fill_path_with_opacity(
                    rect(0.0, 0.0, 6.0, 6.0),
                    Fill::Solid(Color::rgba(1.0, 0.0, 0.0, 1.0)),
                    if id % 2 == 0 { 1.0 } else { 0.5 },
                );
                renderer.restore();
            }
            // Identity appears after page-spanning geometry and must not use that page's slot 0.
            renderer.fill_path(
                rect(0.0, 244.0 + group as f32 * 6.0, 6.0, 4.0),
                Fill::Solid(Color::rgba(0.0, 1.0, 0.0, 1.0)),
            );
            renderer.end_node(group);
        }
        renderer.begin_node(1000, -1, 0);
        renderer.fill_path(
            rect(0.0, 0.0, 360.0, 256.0),
            Fill::Solid(Color::rgba(0.0, 0.0, 1.0, 1.0)),
        );
        renderer.end_node(1000);
        renderer.request_screenshot_capture(frame_id);
        renderer.flush();
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("GPU readback");
        let capture = renderer
            .take_screenshot_capture(frame_id)
            .expect("captured frame");
        for id in 0..groups * 300 {
            let x = (id % 30) as usize * 12 + 4 + (frame_id % 2) as usize;
            let y = (id / 30) as usize * 12 + 4;
            let expected = if id % 2 == 0 {
                [255, 0, 0, 255]
            } else {
                [128, 0, 127, 255]
            };
            let offset = (y * capture.width as usize + x) * 4;
            for (actual, expected) in capture.rgba[offset..offset + 4].iter().zip(expected) {
                assert!(
                    (*actual as i32 - expected).abs() <= 1,
                    "frame={frame_id}, node={id}"
                );
            }
        }
        for group in 0..groups {
            assert_pixel(&capture, 2, 246 + group as usize * 6, [0, 255, 0, 255]);
        }
        let stats = renderer.take_resource_churn_stats();
        if frame_id >= 2 {
            assert_eq!(stats.vector_geometry_rebuilds, 0);
            assert_eq!(stats.vector_resource_creates, 0);
            assert_eq!(stats.vector_resource_update_bytes, 0);
        }
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn retained_shared_surfaces_keep_transform_pages_independent() {
    let layers = [MetalLayer::new(), MetalLayer::new()];
    let mut context = None;
    let mut renderers: Vec<WgpuRenderer<'static>> = Vec::new();
    for layer in &layers {
        let mut config = RenderConfig::new(true, 360, 240, [1.0, 1.0]);
        config.required_limits = Some(wgpu::Limits {
            max_storage_buffers_per_shader_stage: 1,
            max_storage_buffer_binding_size: 128 * 1024 * 1024,
            ..wgpu::Limits::downlevel_webgl2_defaults()
        });
        let (backend, shared) = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer_with_context(
                layer.0.cast(),
                config,
                context.clone(),
            )
        })
        .expect("Metal surface");
        context = Some(shared);
        let mut renderer = WgpuRenderer::new(backend);
        if let Some(first) = renderers.first() {
            renderer.share_vector_caches_from(first);
        }
        renderers.push(renderer);
    }
    for frame_id in 0..3 {
        let mut commands = CommandBatch::default();
        for (surface, renderer) in renderers.iter_mut().enumerate() {
            for group in 0..2 {
                renderer.begin_node(group, group as i32, 0);
                for local in 0..300 {
                    let id = group * 300 + local;
                    renderer.save();
                    renderer.transform(Transform2D::translation(
                        (id % 30) as f32 * 12.0 + 1.0 + surface as f32 * 6.0 + frame_id as f32,
                        (id / 30) as f32 * 12.0 + 1.0,
                    ));
                    renderer.fill_path(
                        rect(0.0, 0.0, 3.0, 3.0),
                        Fill::Solid(Color::rgba(1.0, 0.0, 0.0, 1.0)),
                    );
                    renderer.restore();
                }
                renderer.end_node(group);
            }
            renderer.request_screenshot_capture(frame_id);
            renderer.flush_deferred();
            commands.append(&mut renderer.take_pending_command_buffers());
            let stats = renderer.take_resource_churn_stats();
            if surface == 1 && frame_id == 0 {
                assert_eq!(stats.vector_resource_creates, 0);
                assert_eq!(stats.vector_resource_cache_hits, 2);
            }
            if frame_id > 0 {
                assert_eq!(stats.vector_resource_creates, 0);
                assert_eq!(stats.vector_resource_update_bytes, 0);
            }
        }
        context.as_ref().unwrap().submit_command_buffers(commands);
        context
            .as_ref()
            .unwrap()
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("GPU readback");
        for (surface, renderer) in renderers.iter_mut().enumerate() {
            renderer.complete_submitted_work();
            renderer.present_deferred_frame();
            let frame = renderer
                .take_screenshot_capture(frame_id)
                .expect("captured surface");
            for id in 0..600 {
                let x = id % 30 * 12 + 2 + surface * 6 + frame_id as usize;
                let y = id / 30 * 12 + 2;
                assert_pixel(&frame, x, y, [255, 0, 0, 255]);
            }
        }
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn retained_mask_source_clip_pages_pixels() {
    let layer = MetalLayer::new();
    let mut config = RenderConfig::new(true, 360, 240, [1.0, 1.0]);
    config.required_limits = Some(wgpu::Limits {
        max_storage_buffers_per_shader_stage: 1,
        max_storage_buffer_binding_size: 128 * 1024 * 1024,
        ..wgpu::Limits::downlevel_webgl2_defaults()
    });
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(layer.0.cast(), config)
    })
    .expect("Metal backend");
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    for frame_id in 0..3 {
        // Grow the clip arena after the bounded capture stencil exists, then move its clips.
        let count = if frame_id == 0 { 300 } else { 600 };
        let shift = if frame_id == 2 { 1.0 } else { 0.0 };
        renderer.begin_node(1000, 0, 0);
        renderer.save();
        renderer.begin_alpha_source(Transform2D::identity(), 0.0);
        for id in 0..count {
            let x = (id % 30) as f32 * 12.0 + 1.0 + shift;
            let y = (id / 30) as f32 * 12.0 + 1.0;
            renderer.begin_node(id, id as i32, 0);
            renderer.save();
            // Shear prevents the clip from taking the axis-aligned scissor shortcut.
            renderer.transform(Transform2D::from_array([1.0, 0.1, 0.0, 1.0, x, y]));
            renderer.clip(rect(1.0, 1.0, 6.0, 6.0));
            renderer.fill_path(
                rect(0.0, 0.0, 10.0, 10.0),
                Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 1.0)),
            );
            renderer.restore();
            renderer.end_node(id);
        }
        renderer.end_alpha_source();
        renderer.fill_path(
            rect(0.0, 0.0, 360.0, 240.0),
            Fill::Mesh {
                rows: (0..2)
                    .map(|y| {
                        (0..2)
                            .map(|x| ([x as f32, y as f32], Color::rgba(1.0, 0.0, 0.0, 1.0)))
                            .collect()
                    })
                    .collect(),
                pos: point(0.0, 0.0),
                main_axis: Vector2D::new(360.0, 0.0),
                off_axis: Vector2D::new(0.0, 240.0),
            },
        );
        renderer.restore();
        renderer.end_node(1000);
        renderer.request_screenshot_capture(frame_id);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let frame = renderer.take_screenshot_capture(frame_id).unwrap();
        for id in 0..600 {
            let x = (id % 30) as usize * 12 + 4 + shift as usize;
            let y = (id / 30) as usize * 12 + 4;
            let expected = if id < count {
                [255, 0, 0, 255]
            } else {
                [0, 0, 0, 0]
            };
            assert_pixel(&frame, x, y, expected);
            assert_pixel(&frame, x + 5, y, [0, 0, 0, 0]);
        }
    }
}

#[cfg(all(feature = "3d", feature = "shaders"))]
#[test]
#[ignore = "requires a macOS Metal device"]
fn shader_effect_cells_match_direct_across_tiles_and_updates() {
    use pax_runtime_api::{
        math::{PlanarProjection, ProjectedPlane},
        ShaderEffect, ShaderInput, ShaderParameter, ShaderParameterType, ShaderPass, ShaderProgram,
        ShaderValue,
    };
    const fn spacing(padding: u32) -> ShaderParameter {
        ShaderParameter {
            name: "step",
            ty: ShaderParameterType::CellSpacing { padding },
        }
    }
    const PASS: ShaderPass = ShaderPass {
        label: "cell comparison",
        source: "
        fn prepare_cell(c: vec2<i32>) -> vec4<f32> {
            let p = (vec2<f32>(c) + 0.5) * parameters.step;
            let ink = sample_input0(p);
            let px = input0_pixel_size().x;
            return vec4<f32>(ink.rgb * scene_ambient() + vec3<f32>(fract(px * 2.5) * 0.1), ink.a);
        }
        fn effect(p: vec2<f32>) -> vec4<f32> {
            let c = vec2<i32>(floor(p / parameters.step));
            let near = load_cell(c + vec2<i32>(-1, 1));
            let far = load_cell(c + vec2<i32>(77, 0));
            return vec4<f32>(near.rgb + far.rgb * 0.1, near.a);
        }",
        parameters: &[spacing(1)],
        inputs: [ShaderInput::Subtree; 2],
        downsample: 1,
    };
    static CACHED: ShaderProgram = ShaderProgram {
        label: "prepared",
        passes: &[PASS],
    };
    static DIRECT: ShaderProgram = ShaderProgram {
        label: "oversized grid",
        passes: &[ShaderPass {
            parameters: &[spacing(u32::MAX)],
            ..PASS
        }],
    };
    let render = |program: &'static ShaderProgram, width: u32, tile_x: f32| {
        let layer = MetalLayer::new();
        let config = RenderConfig::new(true, width, 48, [1., 1.]);
        let backend = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer(layer.0.cast(), config)
        })
        .unwrap();
        let device = backend.device.clone();
        let mut renderer = WgpuRenderer::new(backend);
        renderer.set_surface_transform(Transform2D::translation(-tile_x, 0.));
        let mut frames = Vec::new();
        for frame in 0..5 {
            renderer.set_scene_lighting(crate::SceneLighting {
                active: true,
                ambient_is_authored: true,
                ambient_color: if frame == 0 {
                    Color::rgba(1., 0.2, 0.1, 1.)
                } else {
                    Color::rgba(0.1, 0.8, 1., 1.)
                },
                ..Default::default()
            });
            let plane = ProjectedPlane::affine(kurbo::Affine::translate((19.5, 8.25)))
                .post_mapping(PlanarProjection([
                    1.,
                    0.,
                    if frame >= 3 { 0.002 } else { 0. },
                    0.,
                    1.,
                    0.,
                    0.,
                    0.,
                    1.,
                ]));
            let effect = ShaderEffect {
                program,
                lighting: Some(Default::default()),
                parameters: vec![vec![ShaderValue::Float(if frame >= 2 { 7. } else { 9. })]],
                outset: 16.,
            };
            renderer.begin_projected_shader_effect(1, 0, &effect, plane, (96., 48.), &[], &[2]);
            if frame != 4 {
                renderer.begin_node(2, 0, 0);
                renderer.save();
                renderer.project(plane);
                renderer.fill_path(
                    rect(-30., -20., 130., 75.),
                    Fill::Solid(if frame < 2 {
                        Color::rgba(1., 0.8, 0.6, 1.)
                    } else {
                        Color::rgba(0.3, 0.4, 0.9, 1.)
                    }),
                );
                renderer.restore();
                renderer.end_node(2);
            }
            renderer.end_shader_effect();
            renderer.request_screenshot_capture(frame);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let stats = renderer.take_resource_churn_stats();
            let expected = if frame == 4 {
                0
            } else if std::ptr::eq(program, &CACHED) {
                2
            } else {
                1
            };
            assert_eq!(
                stats.effect_passes, expected,
                "{} frame {frame}",
                program.label
            );
            frames.push(renderer.take_screenshot_capture(frame).unwrap().rgba);
        }
        assert_ne!(
            frames[0], frames[1],
            "scene lighting must reach prepared cells"
        );
        assert_ne!(
            frames[1], frames[2],
            "source and spacing must reach prepared cells"
        );
        assert_eq!(frames[3], frames[4]);
        frames
    };
    let full = render(&DIRECT, 96, 0.);
    assert_eq!(render(&CACHED, 96, 0.), full);
    for offset in [0, 48] {
        let tile = render(&CACHED, 48, offset as f32);
        for (frame, reference) in tile.iter().zip(&full) {
            for (row, full_row) in frame
                .chunks_exact(48 * 4)
                .zip(reference.chunks_exact(96 * 4))
            {
                let expected = &full_row[offset * 4..(offset + 48) * 4];
                assert!(
                    row.iter().zip(expected).all(|(a, b)| a.abs_diff(*b) <= 1),
                    "tile at {offset}"
                );
            }
        }
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn shader_effect_cells_share_storage_in_pass_order() {
    use pax_runtime_api::{
        ShaderEffect, ShaderInput, ShaderParameter, ShaderParameterType, ShaderPass, ShaderProgram,
        ShaderValue,
    };
    const PASS: ShaderPass = ShaderPass {
        label: "two prepared fields",
        parameters: &[ShaderParameter {
            name: "step",
            ty: ShaderParameterType::CellSpacing { padding: 0 },
        }],
        inputs: [ShaderInput::Subtree; 2],
        downsample: 1,
        source: "fn prepare_cell(c: vec2<i32>) -> vec4<f32> {
            let p = (vec2<f32>(c) + 0.5) * parameters.step;
            return sample_input0(p) * 0.5 + vec4<f32>(parameters.step / 32.0, 0.0, 0.0, 0.5);
        }
        fn effect(p: vec2<f32>) -> vec4<f32> {
            return load_cell(vec2<i32>(floor(p / parameters.step)));
        }",
    };
    static PROGRAM: ShaderProgram = ShaderProgram {
        label: "ordered cell fields",
        passes: &[
            PASS,
            ShaderPass {
                inputs: [ShaderInput::Pass(0); 2],
                ..PASS
            },
        ],
    };
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 64, 64, [1., 1.]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    for (frame, step) in [8., 12.].into_iter().enumerate() {
        renderer.begin_shader_effect(
            1,
            0,
            &ShaderEffect {
                program: &PROGRAM,
                lighting: None,
                parameters: vec![
                    vec![ShaderValue::Float(step)],
                    vec![ShaderValue::Float(16.)],
                ],
                outset: 0.,
            },
            Transform2D::identity(),
            (64., 64.),
            &[],
            &[2],
        );
        if frame == 0 {
            renderer.begin_node(2, 0, 0);
            renderer.fill_path(
                rect(0., 0., 64., 64.),
                Fill::Solid(Color::rgba(0., 1., 0., 1.)),
            );
            renderer.end_node(2);
        }
        renderer.end_shader_effect();
        renderer.request_screenshot_capture(frame as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let image = renderer.take_screenshot_capture(frame as u32).unwrap();
        assert_pixel(
            &image,
            32,
            32,
            [((step / 64. + 0.5) * 255.).round() as u8, 64, 0, 255],
        );
        let stats = renderer.take_resource_churn_stats();
        assert_eq!(stats.effect_passes, 4);
        assert_eq!(
            stats.effect_texture_allocations,
            if frame == 0 { 3 } else { 0 }
        );
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn shader_effect_pixels_clip_cache_and_tile_halo() {
    use pax_runtime_api::{
        OpacityScope, ShaderEffect, ShaderInput, ShaderParameter, ShaderParameterType, ShaderPass,
        ShaderProgram, ShaderValue,
    };
    static PROGRAM: ShaderProgram = ShaderProgram { label: "test displacement", passes: &[ShaderPass {
        label: "translate.wgsl", source: "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p - vec2<f32>(parameters.shift,0.0)); }",
        parameters: &[ShaderParameter {name:"shift",ty:ShaderParameterType::Float}], inputs:[ShaderInput::Subtree;2],downsample:1,
    }] };
    for (dpr, multisampling) in [(1.0, true), (2.0, true), (3.0, true), (1.5, false)] {
        let layer = MetalLayer::new();
        let backend = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer(
                layer.0.cast(),
                RenderConfig::new(true, (64.0 * dpr) as u32, (32.0 * dpr) as u32, [dpr, dpr])
                    .with_multisampling(multisampling),
            )
        })
        .unwrap();
        if !multisampling {
            assert_eq!(backend.sample_count, 1);
            assert!(backend.multisampled_target.get().is_none());
        }
        let device = backend.device.clone();
        let mut renderer = WgpuRenderer::new(backend);
        renderer.set_viewport(64., 32., [dpr, dpr]);
        for frame in 0..3 {
            renderer.begin_node(9, 9, 0);
            renderer.save();
            renderer.clip(rect(2., 0., 60., 32.));
            renderer.end_node(9);
            let effect = ShaderEffect {
                lighting: None,
                program: &PROGRAM,
                parameters: vec![vec![ShaderValue::Float(if frame == 0 { 0. } else { 24. })]],
                outset: 28.,
            };
            renderer.begin_shader_effect(
                1,
                1,
                &effect,
                Transform2D::identity(),
                (64., 32.),
                &[],
                &[2],
            );
            if frame == 0 {
                renderer.begin_node(2, 0, 0);
                renderer.set_node_opacity_scopes(
                    2,
                    &[OpacityScope {
                        node_id: 2,
                        opacity: 0.5,
                    }],
                );
                renderer.fill_path(
                    rect(-16., 8., 8., 16.),
                    Fill::Solid(Color::rgba(1., 0., 0., 1.)),
                );
                renderer.end_node(2);
            }
            renderer.end_shader_effect();
            renderer.restore();
            renderer.request_screenshot_capture(frame);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let result = renderer.take_screenshot_capture(frame).unwrap();
            assert_pixel(
                &result,
                (12. * dpr) as usize,
                (16. * dpr) as usize,
                if frame == 0 {
                    [0, 0, 0, 0]
                } else {
                    [128, 0, 0, 128]
                },
            );
            assert_pixel(&result, 0, (16. * dpr) as usize, [0, 0, 0, 0]);
            assert_eq!(
                renderer.effect_source_domain_entries(),
                1,
                "cached sources, including uniform-only effect changes, need no capture clear"
            );
        }
        let stats = renderer.take_resource_churn_stats();
        assert_eq!(stats.effect_source_renders, 1);
        assert_eq!(stats.effect_source_cache_hits, 2);
        assert_eq!(stats.effect_pipeline_compilations, 1);
        assert_eq!(stats.effect_texture_allocations, 1);
        assert_eq!(stats.effect_passes, 2);
        assert_eq!(stats.effect_cache_hits, 1);
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn shader_effect_shares_live_programs_and_keeps_tile_outputs_private() {
    use pax_runtime_api::{
        ShaderEffect, ShaderInput, ShaderParameter, ShaderParameterType, ShaderPass, ShaderProgram,
        ShaderValue,
    };
    const TINT: ShaderPass = ShaderPass {
        label: "tint",
        source:
            "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p) * parameters.tint; }",
        parameters: &[ShaderParameter {
            name: "tint",
            ty: ShaderParameterType::Vec4,
        }],
        inputs: [ShaderInput::SolidColor([255; 4]); 2],
        downsample: 1,
    };
    macro_rules! tint_programs {
        ($($label:literal),+) => {
            [$(ShaderProgram {
                label: $label,
                passes: &[ShaderPass { label: $label, ..TINT }],
            }),+]
        };
    }
    static PROGRAMS: [ShaderProgram; 9] =
        tint_programs!("first", "a", "b", "c", "d", "e", "f", "g", "h");
    let layer_a = MetalLayer::new();
    let layer_b = MetalLayer::new();
    let tile = |layer: &MetalLayer, context| {
        let (backend, context) = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer_with_context(
                layer.0.cast(),
                RenderConfig::new(true, 32, 32, [1., 1.]),
                context,
            )
        })
        .unwrap();
        (WgpuRenderer::new(backend), context)
    };
    let (mut a, context) = tile(&layer_a, None);
    let (mut b, _) = tile(&layer_b, Some(context.clone()));
    let draw = |renderer: &mut WgpuRenderer<'static>, program, rgba: [u8; 4], frame| {
        let effect = ShaderEffect {
            program,
            parameters: vec![vec![ShaderValue::Vec4(rgba.map(|v| f32::from(v) / 255.))]],
            lighting: None,
            outset: 0.,
        };
        renderer.begin_shader_effect(7, 0, &effect, Transform2D::identity(), (24., 24.), &[], &[]);
        renderer.end_shader_effect();
        renderer.request_screenshot_capture(frame);
        renderer.flush();
        context
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        let pixels = renderer.take_screenshot_capture(frame).unwrap();
        assert_pixel(&pixels, 12, 12, rgba);
        assert_pixel(&pixels, 28, 28, [0; 4]);
        renderer
            .take_resource_churn_stats()
            .effect_pipeline_compilations
    };
    assert!(context.effect_compositions.borrow().is_empty());
    assert_eq!(draw(&mut a, &PROGRAMS[0], [255, 0, 0, 255], 1), 1);
    assert_eq!(draw(&mut b, &PROGRAMS[0], [0, 0, 255, 255], 1), 0);
    let composition = {
        let cache = context.effect_compositions.borrow();
        assert_eq!(cache.len(), 1);
        Rc::downgrade(cache.values().next().unwrap())
    };
    assert_eq!(composition.strong_count(), 3, "context and two tiles");
    drop(a);
    assert_eq!(draw(&mut b, &PROGRAMS[0], [0, 255, 0, 255], 2), 0);
    drop(b);
    assert_eq!(composition.strong_count(), 1);
    let (mut fresh, _) = tile(&layer_a, Some(context.clone()));
    assert_eq!(draw(&mut fresh, &PROGRAMS[0], [255, 255, 0, 255], 1), 0);
    assert_eq!(composition.strong_count(), 2);
    // Eviction releases only device ownership. Once the tile also retires, the
    // old program must compile again on this same device.
    for (i, program) in PROGRAMS[1..].iter().enumerate() {
        assert_eq!(draw(&mut fresh, program, [0, 255, 0, 255], i as u32 + 2), 1);
    }
    drop(fresh);
    let (mut last, _) = tile(&layer_a, Some(context.clone()));
    assert_eq!(draw(&mut last, &PROGRAMS[0], [255, 0, 0, 255], 1), 1);
}

// Copy the eight pixels immediately under an offset lens. Reading outside the
// layout makes the sampled color distinguishable from the final composite.
#[cfg(feature = "shaders")]
fn backdrop_shift() -> pax_runtime_api::ShaderEffect {
    use pax_runtime_api::{ShaderEffect, ShaderInput, ShaderPass, ShaderProgram};
    static PROGRAM: ShaderProgram = ShaderProgram {
        label: "backdrop shift",
        passes: &[ShaderPass {
            label: "offset",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> {
                if p.x < 0.0 || p.x >= 8.0 || p.y < 0.0 || p.y >= 8.0 { return vec4<f32>(0.0); }
                return sample_input0(p - vec2<f32>(12.0, 0.0));
            }",
            parameters: &[],
            inputs: [ShaderInput::Backdrop; 2],
            downsample: 1,
        }],
    };
    ShaderEffect {
        program: &PROGRAM,
        parameters: vec![vec![]],
        lighting: None,
        outset: 12.,
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn backdrop_replays_only_earlier_draws_and_tracks_order() {
    use pax_runtime_api::{ShaderEffect, ShaderInput, ShaderPass, ShaderProgram};
    let (_layer, mut renderer, device) = retained_update_renderer(true);
    let errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let draw = |r: &mut WgpuRenderer<'_>, id, z, color| {
        r.begin_node(id, z, 0);
        r.fill_path(rect(0., 0., 8., 8.), Fill::Solid(color));
        r.end_node(id);
    };
    draw(&mut renderer, 1, 0, Color::rgba(1., 0., 0., 1.));
    draw(&mut renderer, 3, 3, Color::rgba(0., 1., 0., 1.));
    renderer.begin_shader_effect(
        2,
        2,
        &backdrop_shift(),
        Transform2D::translation(12., 0.),
        (8., 8.),
        &[],
        &[],
    );
    renderer.end_shader_effect();

    // These two earlier magenta draws live in a detached mask and in another
    // effect's private subtree. Neither should contribute to this lens.
    let magenta = Color::rgba(1., 0., 1., 1.);
    renderer.begin_node(90, 4, 0);
    renderer.save();
    renderer.begin_alpha_source(Transform2D::identity(), 0.);
    draw(&mut renderer, 91, 0, magenta);
    renderer.end_alpha_source();
    renderer.fill_path(rect(26., 26., 4., 4.), Fill::Solid(magenta));
    renderer.restore();
    renderer.end_node(90);

    static PRIVATE: ShaderProgram = ShaderProgram {
        label: "private",
        passes: &[ShaderPass {
            label: "discard private source",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> { return vec4<f32>(0.0); }",
            parameters: &[],
            inputs: [ShaderInput::Subtree; 2],
            downsample: 1,
        }],
    };
    let private = ShaderEffect {
        program: &PRIVATE,
        parameters: vec![vec![]],
        lighting: None,
        outset: 0.,
    };
    renderer.begin_shader_effect(
        9,
        10,
        &private,
        Transform2D::identity(),
        (8., 8.),
        &[],
        &[8],
    );
    draw(&mut renderer, 8, 1, magenta);
    renderer.end_shader_effect();
    let red = [255, 0, 0, 255];
    let blue = [0, 0, 255, 255];
    for (frame, (front, lens)) in [
        ([0, 255, 0, 255], red),
        (blue, red),
        (blue, blue),
        (red, red),
        ([0; 4], [0; 4]),
    ]
    .into_iter()
    .enumerate()
    {
        match frame {
            1 => draw(&mut renderer, 3, 3, Color::rgba(0., 0., 1., 1.)),
            2 => assert!(renderer.update_node_orders(&[(3, 1)])),
            3 => {
                renderer.remove_node(3);
            }
            4 => {
                renderer.remove_node(1);
            }
            _ => {}
        }
        renderer.request_screenshot_capture(frame as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let result = renderer.take_screenshot_capture(frame as u32).unwrap();
        assert_pixel(&result, 4, 4, front);
        assert_pixel(&result, 16, 4, lens);
        let stats = renderer.take_resource_churn_stats();
        if frame == 1 {
            assert_eq!(stats.effect_source_cache_hits, 2);
            assert_eq!(stats.effect_passes, 0);
        } else if frame > 1 {
            assert_eq!(stats.effect_source_renders, 1);
        }
    }
    assert!(pollster::block_on(errors.pop()).is_none());
}

#[cfg(all(feature = "shaders", feature = "3d"))]
#[test]
#[ignore = "requires a macOS Metal device"]
fn backdrop_tracks_presentation_layers_before_retained_order() {
    use pax_runtime_api::DepthPlane;
    let (_layer, mut renderer, device) = retained_update_renderer(true);
    let errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
    for (id, color) in [
        (1, Color::rgba(1., 0., 0., 1.)),
        (3, Color::rgba(0., 0., 1., 1.)),
    ] {
        renderer.begin_node(id, id as i32, 0);
        renderer.fill_path(rect(0., 0., 8., 8.), Fill::Solid(color));
        renderer.end_node(id);
    }
    let plane = |presentation_layer| {
        Some(DepthPlane {
            presentation_layer,
            ..Default::default()
        })
    };
    renderer.begin_shader_effect(
        2,
        2,
        &backdrop_shift(),
        Transform2D::translation(12., 0.),
        (8., 8.),
        &[],
        &[],
    );
    renderer.set_node_depth_plane(2, plane(1));
    renderer.end_shader_effect();

    // The lens stays in layer one. Red has a smaller z and blue a larger
    // one. Only the presentation layers change from frame to frame.
    let red = [255, 0, 0, 255];
    let blue = [0, 0, 255, 255];
    for (frame, (red_layer, blue_layer, expected)) in [
        (0, 1, red),
        (2, 1, [0; 4]),
        (2, 0, blue),
        (1, 0, red),
        (1, 2, red),
    ]
    .into_iter()
    .enumerate()
    {
        renderer.set_node_depth_plane(1, plane(red_layer));
        renderer.set_node_depth_plane(3, plane(blue_layer));
        assert!(renderer.pending_repaint());
        renderer.request_screenshot_capture(frame as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let image = renderer.take_screenshot_capture(frame as u32).unwrap();
        assert_pixel(&image, 16, 4, expected);
    }
    assert!(pollster::block_on(errors.pop()).is_none());
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn backdrop_reads_neighbor_edits_and_applies_shared_fade_once() {
    use pax_runtime_api::OpacityScope;
    let (_layer, mut renderer, device) = retained_update_renderer(false);
    let errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
    for (frame, expected) in [
        [128, 0, 0, 128],
        [0, 0, 128, 128],
        [0, 0, 64, 64],
        [0, 0, 32, 32],
    ]
    .into_iter()
    .enumerate()
    {
        let fade = OpacityScope {
            node_id: 77,
            opacity: if frame == 3 { 0.25 } else { 0.5 },
        };
        if frame < 2 {
            renderer.begin_node(1, 0, 0);
            let color = if frame == 0 {
                Color::rgba(1., 0., 0., 1.)
            } else {
                Color::rgba(0., 0., 1., 1.)
            };
            renderer.fill_path(rect(-12., 0., 8., 8.), Fill::Solid(color));
            renderer.end_node(1);
            assert!(renderer.pending_repaint(), "off-tile edit is sampled");
        }
        let scopes = [
            fade,
            OpacityScope {
                node_id: 78,
                opacity: 0.5,
            },
        ];
        renderer.set_node_opacity_scopes(1, &scopes[..if frame < 2 { 1 } else { 2 }]);
        if frame == 0 || frame == 3 {
            // The second lens sees the first one's output, with the same group fade.
            for (id, x) in [(3, 12.), (2, 0.)] {
                renderer.begin_shader_effect(
                    id,
                    id as i32,
                    &backdrop_shift(),
                    Transform2D::translation(x, 0.),
                    (8., 8.),
                    &scopes[..1],
                    &[],
                );
                renderer.end_shader_effect();
            }
        }
        renderer.request_screenshot_capture(frame as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let result = renderer.take_screenshot_capture(frame as u32).unwrap();
        assert_pixel(&result, 4, 4, expected);
        assert_pixel(&result, 16, 4, expected);
        let stats = renderer.take_resource_churn_stats();
        if frame == 3 {
            assert_eq!(stats.effect_source_cache_hits, 2);
            assert_eq!(stats.effect_passes, 0);
        }
    }
    assert!(pollster::block_on(errors.pop()).is_none());
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn shader_effect_solid_inputs_use_layout_and_release_capture_storage() {
    use pax_runtime_api::{ShaderEffect, ShaderInput, ShaderPass, ShaderProgram};
    const RED: ShaderInput = ShaderInput::SolidColor([255, 0, 0, 128]);
    const SPLIT: ShaderPass = ShaderPass {
        label: "split inputs",
        source: "fn effect(p: vec2<f32>) -> vec4<f32> {
            if abs(input0_pixel_size().x - 0.5) > 0.001 { return vec4<f32>(1.0); }
            if p.x < 8.0 { return sample_input0(p); }
            return sample_input1(p);
        }",
        parameters: &[],
        inputs: [RED, ShaderInput::SolidColor([0, 255, 0, 255])],
        downsample: 2,
    };
    const COPY: ShaderPass = ShaderPass {
        label: "read earlier solid pass",
        source: "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p); }",
        inputs: [ShaderInput::Pass(0); 2],
        ..SPLIT
    };
    static SOLID: ShaderProgram = ShaderProgram {
        label: "solid",
        passes: &[SPLIT, COPY],
    };
    static MIXED: ShaderProgram = ShaderProgram {
        label: "mixed",
        passes: &[
            ShaderPass {
                inputs: [RED, ShaderInput::Subtree],
                ..SPLIT
            },
            COPY,
        ],
    };
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 128, 64, [2., 2.]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    renderer.set_viewport(64., 32., [2., 2.]);
    for (frame, (mixed, width)) in [
        (false, 16.),
        (true, 16.),
        (false, 16.),
        (false, 20.),
        (false, 20.),
    ]
    .into_iter()
    .enumerate()
    {
        let effect = ShaderEffect {
            program: if mixed { &MIXED } else { &SOLID },
            parameters: vec![vec![], vec![]],
            lighting: None,
            outset: 4.,
        };
        renderer.begin_shader_effect(
            1,
            1,
            &effect,
            Transform2D::translation(4., 2.),
            (width, 16.),
            &[],
            if frame == 0 { &[] } else { &[2] },
        );
        if frame == 1 {
            renderer.begin_node(2, 0, 0);
            renderer.fill_path(
                rect(4., 2., 30., 16.),
                Fill::Solid(Color::rgba(0., 0., 1., 1.)),
            );
            renderer.end_node(2);
        }
        renderer.end_shader_effect();
        renderer.request_screenshot_capture(frame as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let image = renderer.take_screenshot_capture(frame as u32).unwrap();
        assert_pixel(&image, 14, 16, [128, 0, 0, 128]);
        assert_pixel(
            &image,
            32,
            16,
            if mixed {
                [0, 0, 255, 255]
            } else {
                [0, 255, 0, 255]
            },
        );
        assert_pixel(
            &image,
            44,
            16,
            if mixed {
                [0, 0, 255, 255]
            } else if width == 20. {
                [0, 255, 0, 255]
            } else {
                [0; 4]
            },
        );
        assert_pixel(&image, 4, 16, [0; 4]);
        let stats = renderer.take_resource_churn_stats();
        assert_eq!(stats.effect_source_renders, u64::from(mixed));
        assert_eq!(renderer.capture_scratch_sizes_for_test().is_empty(), !mixed);
        if frame >= 3 {
            assert_eq!(stats.effect_texture_allocations, 0);
        }
        if frame == 4 {
            assert_eq!(stats.effect_passes, 0);
        }
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn zero_outer_opacity_skips_subtree_shader_until_first_visible_frame() {
    use pax_runtime_api::{
        OpacityScope, ShaderEffect, ShaderInput, ShaderParameter, ShaderParameterType, ShaderPass,
        ShaderProgram, ShaderValue,
    };
    static PROGRAM: ShaderProgram = ShaderProgram {
        label: "retained subtree tint",
        passes: &[ShaderPass {
            label: "tint",
            source:
                "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p) * parameters.tint; }",
            parameters: &[ShaderParameter {
                name: "tint",
                ty: ShaderParameterType::Vec4,
            }],
            inputs: [ShaderInput::Subtree; 2],
            downsample: 1,
        }],
    };
    let (_layer, mut renderer, device) = retained_update_renderer(true);
    let scopes = |opacity| {
        [
            OpacityScope {
                node_id: 100,
                opacity,
            },
            OpacityScope {
                node_id: 1,
                opacity: 0.5,
            },
        ]
    };
    for (frame, (hidden_tint, expected)) in [
        (Some([1., 0., 0., 1.]), [0; 4]),
        (None, [128, 0, 0, 128]),
        (Some([0., 1., 0., 1.]), [0; 4]),
        (Some([0., 0., 1., 1.]), [0; 4]),
        (None, [0, 0, 128, 128]),
    ]
    .into_iter()
    .enumerate()
    {
        let sibling_blue = if frame >= 3 { 255 } else { 0 };
        if let Some(tint) = hidden_tint {
            let effect = ShaderEffect {
                program: &PROGRAM,
                parameters: vec![vec![ShaderValue::Vec4(tint)]],
                lighting: None,
                outset: 0.,
            };
            renderer.begin_shader_effect(
                1,
                1,
                &effect,
                Transform2D::identity(),
                (16., 16.),
                &scopes(0.),
                &[2],
            );
            if frame == 0 {
                renderer.begin_node(2, 0, 0);
                renderer.fill_path(
                    rect(4., 4., 8., 8.),
                    Fill::Solid(Color::rgba(1., 1., 1., 1.)),
                );
                renderer.end_node(2);
            }
            renderer.end_shader_effect();

            // Force real tile work even on the second consecutive hidden edit.
            renderer.begin_node(3, 2, 0);
            renderer.fill_path(
                rect(20., 4., 8., 8.),
                Fill::Solid(Color::rgba(0., 1., f32::from(sibling_blue) / 255., 1.)),
            );
            renderer.end_node(3);
        } else {
            // Reveal only the retained state. No replay can supply the missing tint.
            renderer.set_node_opacity_scopes(1, &scopes(1.));
            assert!(renderer.pending_repaint());
        }
        renderer.request_screenshot_capture(frame as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let pixels = renderer.take_screenshot_capture(frame as u32).unwrap();
        assert_pixel(&pixels, 8, 8, expected);
        assert_pixel(&pixels, 2, 2, [0; 4]);
        assert_pixel(&pixels, 24, 8, [0, 255, sibling_blue, 255]);
        let stats = renderer.take_resource_churn_stats();
        let passes = u64::from(hidden_tint.is_none());
        assert_eq!(stats.effect_passes, passes, "frame {frame}");
        if hidden_tint.is_some() {
            assert_eq!(stats.effect_source_renders, 0, "frame {frame}");
        }
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn offscreen_procedural_clip_still_supplies_a_parent_filter() {
    use pax_runtime_api::{OpacityScope, ShaderEffect, ShaderInput, ShaderPass, ShaderProgram};
    static SHIFT: ShaderProgram = ShaderProgram {
        label: "shift clipped child",
        passes: &[ShaderPass {
            label: "shift",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p - vec2<f32>(48.0, 0.0)); }",
            parameters: &[],
            inputs: [ShaderInput::Subtree; 2],
            downsample: 1,
        }],
    };
    static SOLID: ShaderProgram = ShaderProgram {
        label: "solid blue",
        passes: &[ShaderPass {
            label: "solid blue",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p); }",
            parameters: &[],
            inputs: [ShaderInput::SolidColor([0, 0, 255, 255]); 2],
            downsample: 1,
        }],
    };
    let (_layer, mut renderer, device) = retained_update_renderer(false);
    let outer = ShaderEffect {
        program: &SHIFT,
        outset: 50.,
        ..identity_filter()
    };
    let inner = ShaderEffect {
        program: &SOLID,
        ..identity_filter()
    };
    renderer.begin_shader_effect(
        1,
        1,
        &outer,
        Transform2D::identity(),
        (32., 32.),
        &[],
        &[2, 3],
    );
    renderer.begin_node(2, 1, 0);
    renderer.save();
    renderer.clip(rect(-48., 0., 16., 16.));
    renderer.end_node(2);
    renderer.begin_shader_effect(
        3,
        2,
        &inner,
        Transform2D::translation(-48., 0.),
        (28., 28.),
        &[],
        &[],
    );
    renderer.end_shader_effect();
    renderer.restore();
    renderer.end_shader_effect();
    let blue = [0, 0, 255, 255];
    let frames = [(1, None, blue), (2, Some(0.), [0; 4]), (3, Some(1.), blue)];
    for (frame, opacity, expected) in frames {
        if let Some(opacity) = opacity {
            // Only the parent's sampling halo reaches the child. Hide and
            // reveal it without replaying either shader or the clip.
            renderer.set_node_opacity_scopes(
                3,
                &[OpacityScope {
                    node_id: 3,
                    opacity,
                }],
            );
            assert!(renderer.pending_repaint());
        }
        renderer.request_screenshot_capture(frame);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let image = renderer.take_screenshot_capture(frame).unwrap();
        assert_pixel(&image, 8, 8, expected);
        assert_pixel(&image, 22, 8, [0; 4]);
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn changing_source_stencil_respects_the_parent_effect_domain() {
    let (_layer, mut renderer, device) = retained_update_renderer(false);
    for (frame, (x, side)) in [(200., 18.), (200., 6.), (0., 6.), (0., 18.)]
        .into_iter()
        .enumerate()
    {
        renderer.begin_shader_effect(
            1,
            0,
            &identity_filter(),
            Transform2D::translation(x, 0.),
            (20., 20.),
            &[],
            &[2, 3],
        );
        renderer.save();
        renderer.begin_node(2, 1, 0);
        let mut path = Path::builder();
        path.begin(point(x, 0.));
        path.line_to(point(x + side, 0.));
        path.line_to(point(x, side));
        path.end(true);
        renderer.clip(path.build());
        renderer.end_node(2);
        renderer.begin_node(3, 2, 0);
        renderer.fill_path(
            rect(x, 0., 20., 20.),
            Fill::Solid(Color::rgba(0., 1., 0., 1.)),
        );
        renderer.end_node(3);
        renderer.restore();
        renderer.end_shader_effect();
        assert_eq!(renderer.pending_repaint(), frame != 1, "frame {frame}");
        if frame != 1 {
            submit_changed_scene(&mut renderer);
        }
        renderer.request_screenshot_capture(frame as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let image = renderer.take_screenshot_capture(frame as u32).unwrap();
        let green = [0, 255, 0, 255];
        assert_pixel(&image, 1, 1, if x == 0. { green } else { [0; 4] });
        assert_pixel(&image, 6, 6, if frame == 3 { green } else { [0; 4] });
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn clipped_procedural_effect_retains_hidden_edits_until_first_exposure() {
    use pax_runtime_api::{
        ShaderEffect, ShaderInput, ShaderParameter, ShaderParameterType, ShaderPass, ShaderProgram,
        ShaderValue,
    };
    static PROGRAM: ShaderProgram = ShaderProgram {
        label: "procedural tint",
        passes: &[ShaderPass {
            label: "procedural tint",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> { return parameters.tint; }",
            parameters: &[ShaderParameter {
                name: "tint",
                ty: ShaderParameterType::Vec4,
            }],
            inputs: [ShaderInput::SolidColor([255; 4]); 2],
            downsample: 1,
        }],
    };
    // An integral rectangle uses scissor clipping. Fractional edges need stencil.
    for (left, translate) in [(0., false), (0.25, false), (0.25, true)] {
        let (_layer, mut renderer, device) = retained_update_renderer(false);
        for (frame, top) in [-60., -60., 0., -60., -60., 0.].into_iter().enumerate() {
            let tint = if (1..4).contains(&frame) {
                [0, 255, 0, 255]
            } else {
                [255, 0, 0, 255]
            };
            let effect = ShaderEffect {
                program: &PROGRAM,
                parameters: vec![vec![ShaderValue::Vec4(tint.map(|v| f32::from(v) / 255.))]],
                lighting: None,
                outset: 0.,
            };
            renderer.begin_node(9, 9, 0);
            renderer.save();
            // Every vertex can be outside without a shared separating edge.
            let clip = if translate {
                renderer.transform(Transform2D::translation(0., top));
                rect(left, 0., 28., 28.)
            } else if frame == 5 {
                rect(left - 160., -160., 360., 360.)
            } else {
                rect(left, top, 28., 28.)
            };
            renderer.clip(clip);
            if translate {
                renderer.transform(Transform2D::translation(0., -top));
            }
            renderer.end_node(9);
            renderer.begin_shader_effect(
                1,
                2,
                &effect,
                Transform2D::identity(),
                (32., 32.),
                &[],
                &[],
            );
            renderer.end_shader_effect();
            renderer.restore();
            let changed = frame != 1 && frame != 4;
            assert_eq!(renderer.pending_repaint(), changed, "{left} frame {frame}");
            if !changed {
                assert_eq!(renderer.take_resource_churn_stats().effect_passes, 0);
                continue;
            }
            // Read the submission that reveals the effect, before any subsequent refresh.
            renderer.request_screenshot_capture(frame as u32);
            submit_changed_scene(&mut renderer);
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let image = renderer.take_screenshot_capture(frame as u32).unwrap();
            assert_pixel(&image, 8, 8, if top == 0. { tint } else { [0; 4] });
            assert_eq!(
                renderer.take_resource_churn_stats().effect_passes,
                u64::from(top == 0.),
                "{left} frame {frame}"
            );
        }
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn solid_effect_skips_empty_stencil_and_returns_on_first_exposed_frame() {
    use pax_runtime_api::{ShaderEffect, ShaderInput, ShaderPass, ShaderProgram};
    static PROGRAM: ShaderProgram = ShaderProgram {
        label: "solid red",
        passes: &[ShaderPass {
            label: "solid red",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> {return sample_input0(p);}",
            parameters: &[],
            inputs: [ShaderInput::SolidColor([255, 0, 0, 255]); 2],
            downsample: 1,
        }],
    };
    let (_layer, mut renderer, device) = retained_update_renderer(false);
    let effect = ShaderEffect {
        program: &PROGRAM,
        parameters: vec![vec![]],
        lighting: None,
        outset: 0.,
    };
    renderer.clear();
    renderer.flush();
    // A Frame can change its rounded clip around an otherwise static shader.
    // Both shapes have triangles and the shader's retained clip ID stays fixed.
    let mut previous = 0.;
    for (frame, side) in [0., 32., 8., 8., 32., 0., 32.].into_iter().enumerate() {
        renderer.begin_node(9, 9, 0);
        renderer.save();
        let mut path = Path::builder();
        #[cfg(feature = "3d")]
        renderer.project(pax_runtime_api::math::ProjectedPlane::affine(
            kurbo::Affine::IDENTITY,
        ));
        if side > 0. {
            path.begin(point(0., 0.));
            path.line_to(point(side, 0.));
            path.line_to(point(0., side));
            path.end(true);
        }
        renderer.clip(path.build());
        renderer.end_node(9);
        // A new pass over a completed clear would exceed texture limits,
        // but the empty stencil excludes its entire output.
        if frame == 0 {
            assert!(!renderer.pending_repaint());
        }
        let pass = ShaderEffect {
            outset: if frame == 0 { 100_000. } else { 0. },
            ..effect.clone()
        };
        renderer.begin_shader_effect(1, 2, &pass, Transform2D::identity(), (32., 32.), &[], &[]);
        renderer.end_shader_effect();
        renderer.restore();
        // A screenshot forces a redraw, so check ordinary damage first.
        let changed = frame == 0 || side != previous;
        assert_eq!(renderer.pending_repaint(), changed, "frame {frame}");
        if changed {
            submit_changed_scene(&mut renderer);
        }
        renderer.request_screenshot_capture(frame as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let image = renderer.take_screenshot_capture(frame as u32).unwrap();
        let red = [255, 0, 0, 255];
        assert_pixel(&image, 2, 2, if side > 0. { red } else { [0; 4] });
        assert_pixel(&image, 8, 8, if side > 16. { red } else { [0; 4] });
        assert_pixel(&image, 24, 24, [0; 4]);
        let stats = renderer.take_resource_churn_stats();
        assert_eq!(stats.effect_passes, u64::from(side > 0. && previous == 0.));
        previous = side;
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn empty_stencil_changes_follow_the_tiles_its_draws_can_reach() {
    let (_layer, mut renderer, device) = retained_update_renderer(false);
    // A different clip has visible paint throughout. Only members of the
    // changing clip can require a new submission.
    renderer.save();
    renderer.begin_node(7, 7, 0);
    let mut path = Path::builder();
    path.begin(point(0., 0.));
    path.line_to(point(26., 0.));
    path.line_to(point(0., 26.));
    path.end(true);
    renderer.clip(path.build());
    renderer.end_node(7);
    renderer.begin_node(8, 8, 0);
    renderer.fill_path(
        rect(0., 0., 24., 24.),
        Fill::Solid(Color::rgba(0., 1., 0., 1.)),
    );
    renderer.end_node(8);
    renderer.restore();
    for (frame, open) in [false, true, false, true, false].into_iter().enumerate() {
        renderer.save();
        renderer.begin_node(9, 9, 0);
        let mut path = Path::builder();
        if open {
            path.begin(point(128., 0.));
            path.line_to(point(160., 0.));
            path.line_to(point(128., 32.));
            path.end(true);
        }
        renderer.clip(path.build());
        renderer.end_node(9);
        if frame == 0 {
            renderer.begin_node(1, 1, 0);
            renderer.fill_path(
                rect(128., 0., 32., 32.),
                Fill::Solid(Color::rgba(1., 0., 0., 1.)),
            );
            renderer.end_node(1);
        }
        renderer.restore();
        if frame == 0 {
            submit_changed_scene(&mut renderer);
            continue;
        }
        if frame <= 3 {
            renderer.flush_deferred();
            assert!(renderer.take_pending_command_buffers().is_empty());
            if frame < 3 {
                continue;
            }
            // Reveal the last stencil without replaying either node.
            renderer.set_viewport(160., 32., [0.2, 1.]);
        }
        submit_changed_scene(&mut renderer);
        renderer.request_screenshot_capture(frame as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let pixels = renderer.take_screenshot_capture(frame as u32).unwrap();
        assert_pixel(&pixels, 1, 6, [0, 255, 0, 255]);
        assert_pixel(&pixels, 27, 6, if open { [255, 0, 0, 255] } else { [0; 4] });
        assert_pixel(&pixels, 30, 24, [0; 4]);
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn removing_a_culled_leaf_effect_preserves_visible_damage_and_reentry() {
    use pax_runtime_api::{ShaderEffect, ShaderInput, ShaderPass, ShaderProgram};
    static PROGRAM: ShaderProgram = ShaderProgram {
        label: "solid red",
        passes: &[ShaderPass {
            label: "solid red",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p); }",
            parameters: &[],
            inputs: [ShaderInput::SolidColor([255, 0, 0, 255]); 2],
            downsample: 1,
        }],
    };
    let effect = ShaderEffect {
        program: &PROGRAM,
        parameters: vec![vec![]],
        lighting: None,
        outset: 0.,
    };
    let (_layer, mut renderer, device) = retained_update_renderer(false);
    let paint = |renderer: &mut WgpuRenderer, x, children: &[u32]| {
        renderer.begin_shader_effect(
            1,
            2,
            &effect,
            Transform2D::translation(x, 0.),
            (16., 16.),
            &[],
            children,
        );
        renderer.end_shader_effect();
    };
    let check = |renderer: &mut WgpuRenderer, frame, color| {
        renderer.request_screenshot_capture(frame);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        assert_pixel(
            &renderer.take_screenshot_capture(frame).unwrap(),
            4,
            4,
            color,
        );
    };

    paint(&mut renderer, -128., &[]);
    submit_changed_scene(&mut renderer);
    assert!(renderer.remove_node(1));
    renderer.flush_deferred();
    assert!(renderer.take_pending_command_buffers().is_empty());
    assert!(!renderer.remove_node(1));

    // Reusing the ID must show current pixels. Removing those pixels must clear them.
    paint(&mut renderer, 0., &[]);
    submit_changed_scene(&mut renderer);
    check(&mut renderer, 0, [255, 0, 0, 255]);
    assert!(renderer.remove_node(1));
    submit_changed_scene(&mut renderer);
    check(&mut renderer, 1, [0; 4]);

    // An unrelated edit still has to reach the screen.
    paint(&mut renderer, -128., &[]);
    renderer.begin_node(2, 1, 0);
    renderer.fill_path(
        rect(0., 0., 12., 12.),
        Fill::Solid(Color::rgba(0., 1., 0., 1.)),
    );
    renderer.end_node(2);
    assert!(renderer.remove_node(1));
    submit_changed_scene(&mut renderer);
    check(&mut renderer, 2, [0, 255, 0, 255]);

    // A solid-only effect can own a child even though it never samples it.
    paint(&mut renderer, -128., &[2]);
    submit_changed_scene(&mut renderer);
    check(&mut renderer, 3, [0; 4]);
    assert!(renderer.remove_node(1));
    submit_changed_scene(&mut renderer);
    check(&mut renderer, 4, [0, 255, 0, 255]);

    // Even a culled receiver can be the last reference to a mask texture.
    renderer.begin_node(9, 5, 0);
    renderer.save();
    renderer.begin_alpha_source(Transform2D::identity(), 0.);
    renderer.begin_node(8, 1, 0);
    renderer.fill_path(
        rect(0., 0., 16., 16.),
        Fill::Solid(Color::rgba(1., 1., 1., 1.)),
    );
    renderer.end_node(8);
    renderer.end_alpha_source();
    renderer.end_node(9);
    paint(&mut renderer, -128., &[]);
    renderer.restore();
    submit_changed_scene(&mut renderer);
    assert_eq!(renderer.alpha_source_resource_counts(), (1, 1, 1));
    assert!(renderer.remove_node(1));
    renderer.flush();
    assert_eq!(renderer.alpha_source_resource_counts(), (0, 0, 0));
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn retiring_effects_keeps_encoded_passes_and_cached_composites_alive() {
    use pax_runtime_api::{ShaderEffect, ShaderInput, ShaderPass, ShaderProgram};
    const PASS: ShaderPass = ShaderPass {
        label: "copy",
        source: "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p); }",
        parameters: &[],
        inputs: [ShaderInput::SolidColor([255, 0, 0, 255]); 2],
        downsample: 1,
    };
    static PROGRAM: ShaderProgram = ShaderProgram {
        label: "two-pass red",
        passes: &[
            PASS,
            ShaderPass {
                inputs: [ShaderInput::Pass(0); 2],
                ..PASS
            },
        ],
    };
    let effect = ShaderEffect {
        program: &PROGRAM,
        parameters: vec![vec![], vec![]],
        lighting: None,
        outset: 0.,
    };
    for cached in [false, true] {
        let (_layer, mut renderer, device) = retained_update_renderer(false);
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        renderer.begin_shader_effect(1, 2, &effect, Transform2D::identity(), (32., 32.), &[], &[]);
        renderer.end_shader_effect();
        if cached {
            submit_changed_scene(&mut renderer);
            renderer.take_resource_churn_stats();
        }
        renderer.request_screenshot_capture(1);
        renderer.flush_deferred();
        let stats = renderer.take_resource_churn_stats();
        assert_eq!(stats.effect_passes, if cached { 0 } else { 2 });
        let batch = renderer.take_pending_command_buffers();
        assert!(!batch.is_empty());
        // Reassignment drops the effect cache between encoding and submission.
        renderer.reset_retained_scene();
        renderer.submit_command_buffers(batch);
        renderer.complete_submitted_work();
        renderer.present_deferred_frame();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        assert!(pollster::block_on(scope.pop()).is_none());
        let pixels = renderer.take_screenshot_capture(1).unwrap();
        assert_pixel(&pixels, 16, 16, [255, 0, 0, 255]);
    }
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn opaque_depth_reopens_empty_stencil_without_rebuilding_paint() {
    use pax_runtime_api::DepthPlane;
    let (_layer, mut renderer, device) = retained_update_renderer(true);
    for (frame, exposed) in [false, true, false, true].into_iter().enumerate() {
        renderer.begin_node(9, 9, 0);
        renderer.save();
        let mut path = Path::builder();
        if exposed {
            path.begin(point(0., 0.));
            path.line_to(point(32., 0.));
            path.line_to(point(0., 32.));
            path.end(true);
        }
        renderer.clip(path.build());
        renderer.end_node(9);
        if frame == 0 {
            renderer.begin_node(1, 1, 0);
            renderer.set_node_depth_plane(1, Some(DepthPlane::default()));
            renderer.fill_path(
                rect(0., 0., 32., 32.),
                Fill::Solid(Color::rgba(1., 0., 0., 1.)),
            );
            renderer.end_node(1);
        }
        renderer.restore();
        submit_changed_scene(&mut renderer);
        let stats = renderer.take_resource_churn_stats();
        assert_eq!(stats.opaque_depth_draws, u64::from(exposed));
        if frame > 0 {
            assert_eq!(stats.vector_geometry_rebuilds, 0, "only the clip changed");
        }
        renderer.request_screenshot_capture(frame as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let image = renderer.take_screenshot_capture(frame as u32).unwrap();
        assert_pixel(
            &image,
            8,
            8,
            if exposed { [255, 0, 0, 255] } else { [0; 4] },
        );
        assert_pixel(&image, 24, 24, [0; 4]);
        renderer.take_resource_churn_stats();
    }
}

// A screenshot request forces a redraw. Verify ordinary rendering submitted
// the change before requesting a separate pixel capture.
fn submit_changed_scene(renderer: &mut WgpuRenderer) {
    renderer.flush_deferred();
    let batch = renderer.take_pending_command_buffers();
    assert!(!batch.is_empty());
    renderer.submit_command_buffers(batch);
    renderer.complete_submitted_work();
    renderer.present_deferred_frame();
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn a_vector_moving_outside_a_tile_retains_its_latest_paint_without_submitting() {
    for queued in [false, true] {
        let (_layer, mut renderer, device) = retained_update_renderer(queued);
        let paint = |r: &mut WgpuRenderer, id, x, color| {
            r.begin_node(id, id as i32, 0);
            r.save();
            r.transform(Transform2D::translation(x, 0.));
            r.fill_path(rect(0., 0., 16., 16.), Fill::Solid(color));
            r.restore();
            r.end_node(id);
        };
        let red = Color::rgba(1., 0., 0., 1.);
        let blue = Color::rgba(0., 0., 1., 1.);
        paint(&mut renderer, 1, 0., red);
        submit_changed_scene(&mut renderer);
        // The old position still has visible ink to erase.
        paint(&mut renderer, 1, 64., red);
        submit_changed_scene(&mut renderer);
        paint(&mut renderer, 1, 128., blue);
        renderer.flush_deferred();
        assert!(renderer.take_pending_command_buffers().is_empty());

        // Expose the new position without replaying the vector.
        renderer.set_viewport(160., 32., [0.2, 1.]);
        submit_changed_scene(&mut renderer);
        renderer.request_screenshot_capture(1);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let image = renderer.take_screenshot_capture(1).unwrap();
        assert_pixel(&image, 27, 6, [0, 0, 255, 255]);
        assert_pixel(&image, 1, 6, [0; 4]);

        renderer.set_viewport(32., 32., [1., 1.]);
        submit_changed_scene(&mut renderer);
        paint(&mut renderer, 1, 8., red);
        submit_changed_scene(&mut renderer);
        paint(&mut renderer, 1, 64., red);
        submit_changed_scene(&mut renderer);
        // A culled update must not consume an unrelated visible change.
        paint(&mut renderer, 2, 0., blue);
        paint(&mut renderer, 1, 128., red);
        submit_changed_scene(&mut renderer);
    }
}

#[cfg(feature = "shaders")]
fn identity_filter() -> pax_runtime_api::ShaderEffect {
    use pax_runtime_api::{ShaderEffect, ShaderInput, ShaderPass, ShaderProgram};
    static PROGRAM: ShaderProgram = ShaderProgram {
        label: "identity",
        passes: &[ShaderPass {
            label: "identity",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p); }",
            parameters: &[],
            inputs: [ShaderInput::Subtree; 2],
            downsample: 1,
        }],
    };
    ShaderEffect {
        program: &PROGRAM,
        parameters: vec![vec![]],
        lighting: None,
        outset: 0.,
    }
}

#[cfg(feature = "shaders")]
fn directional_light(color: Color) -> crate::SceneLighting {
    use crate::{LightShape, SceneLight, SceneLighting};
    SceneLighting {
        active: true,
        ambient_intensity: 0.,
        lights: vec![SceneLight {
            shape: LightShape::Directional,
            position: [0.; 3],
            half_extent: [0.; 3],
            direction: [0., 0., -1.],
            color,
            intensity: 1.,
            radius: 64.,
        }],
        ..Default::default()
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn culled_image_rebind_repaints_a_visible_draw_with_the_same_key() {
    let effect = identity_filter();
    let image = |renderer: &mut WgpuRenderer, id, x, version, rgba: [u8; 4]| {
        renderer.begin_node(id, 0, 0);
        renderer.draw_image(
            "shared-key",
            version,
            &Image {
                rgba: rgba.to_vec(),
                pixel_width: 1,
                pixel_height: 1,
            },
            Box2D::new(point(x, 0.), point(x + 8., 8.)),
        );
        renderer.end_node(id);
    };
    for queued in [false, true] {
        let (_layer, mut renderer, device) = retained_update_renderer(queued);
        let red = [255, 0, 0, 255];
        let blue = [0, 0, 255, 255];
        image(&mut renderer, 1, 0., 1, red);
        for (version, x, color) in [(1, 74., red), (2, 75., blue)] {
            // Only the offscreen child rebinds the shared key. Both placements
            // overflow the layout and stay outside the tile's sampling domain.
            renderer.begin_shader_effect(
                2,
                1,
                &effect,
                Transform2D::translation(64., 0.),
                (8., 8.),
                &[],
                &[3],
            );
            image(&mut renderer, 3, x, version, color);
            renderer.end_shader_effect();
            assert!(renderer.pending_image_repaint());
            submit_changed_scene(&mut renderer);
            assert!(!renderer.pending_image_repaint());
            renderer.request_screenshot_capture(1);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            assert_pixel(&renderer.take_screenshot_capture(1).unwrap(), 4, 4, color);
        }
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn culled_image_replacement_releases_the_last_binding() {
    let effect = identity_filter();
    let red = [255, 0, 0, 255];
    let blue = [0, 0, 255, 255];
    let image = |renderer: &mut WgpuRenderer, key: &str, x, rgba: [u8; 4]| {
        renderer.draw_image(
            key,
            1,
            &Image {
                rgba: rgba.to_vec(),
                pixel_width: 1,
                pixel_height: 1,
            },
            Box2D::new(point(x, 0.), point(x + 8., 8.)),
        );
    };
    for queued in [false, true] {
        let (_layer, mut renderer, device) = retained_update_renderer(queued);
        let context = renderer.shared_gpu_context();
        renderer.begin_node(1, 0, 0);
        image(&mut renderer, "visible", 0., blue);
        renderer.end_node(1);
        for (frame, (replacement, live)) in [
            (Some(("private", red)), 2),
            (Some(("visible", blue)), 1),
            (Some(("private", red)), 2),
            (None, 1),
        ]
        .into_iter()
        .enumerate()
        {
            renderer.begin_shader_effect(
                2,
                1,
                &effect,
                Transform2D::translation(64., 0.),
                (8., 8.),
                &[],
                &[3],
            );
            let x = 74. + frame as f32;
            renderer.begin_node(3, 0, 0);
            if let Some((key, rgba)) = replacement {
                image(&mut renderer, key, x, rgba);
            } else {
                renderer.fill_path(
                    rect(x, 0., 8., 8.),
                    Fill::Solid(Color::rgba(1., 0., 0., 1.)),
                );
            }
            renderer.end_node(3);
            renderer.end_shader_effect();
            renderer.flush();
            // Check before requesting a screenshot, which forces its own redraw.
            assert_eq!(
                context.image_textures.borrow().live_count(),
                live,
                "frame {frame}"
            );
            renderer.request_screenshot_capture(frame as u32);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let pixels = renderer.take_screenshot_capture(frame as u32).unwrap();
            assert_pixel(&pixels, 4, 4, blue);
            assert_pixel(&pixels, 16, 4, [0; 4]);
        }
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn shader_source_repaints_only_the_tiles_its_capture_can_reach() {
    use pax_runtime_api::{ShaderEffect, ShaderInput, ShaderPass, ShaderProgram};
    static PROGRAM: ShaderProgram = ShaderProgram {
        label: "source replay across adjoining tiles",
        passes: &[ShaderPass {
            label: "identity",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p); }",
            parameters: &[],
            inputs: [ShaderInput::Subtree; 2],
            downsample: 1,
        }],
    };
    let effect = ShaderEffect {
        program: &PROGRAM,
        parameters: vec![vec![]],
        lighting: None,
        outset: 0.,
    };
    for origin in [0., 32.] {
        let (_layer, mut renderer, device) = retained_update_renderer(false);
        renderer.set_surface_transform(Transform2D::translation(-origin, 0.));
        for (frame, (effect_x, child_x, blue, adjoining_draw)) in [
            (0., 1., false, true),  // Both fresh targets need their initial contents.
            (0., 1., true, false),  // A real paint edit wholly inside the left tile.
            (0., 2., false, false), // A real placement edit inside the same source.
            (0., 30., true, true),  // An overflowing source crosses the seam.
            (0., 2., true, true),   // The previously painted neighbor must clear.
            (0., 1., false, false),
            (0., 8., true, false), // Outside the fixed 8px effect, short of the neighbor's halo.
            (0., 9., false, false), // Changing overflow can stay outside the sampling domain.
            (0., 30., true, true), // The same child now crosses the seam.
            (0., 8., false, true), // Clear its old pixels, even though it still overflows.
            (2., 3., true, false), // The effect and its source move together.
            (3., 30., false, true), // Only the replayed source reaches the neighbor.
            (1., 2., true, true),
            (0., 1., false, false),
        ]
        .into_iter()
        .enumerate()
        {
            renderer.begin_shader_effect(
                1,
                0,
                &effect,
                Transform2D::translation(effect_x, 0.),
                (8., 8.),
                &[],
                &[2],
            );
            renderer.begin_node(2, 1, 0);
            // A projected child can change depth on every animation step,
            // including while the entire filter is outside this tile.
            #[cfg(feature = "3d")]
            renderer.set_node_depth_plane(
                2,
                Some(pax_runtime_api::DepthPlane {
                    coefficients: [0., 0., frame as f64],
                    ..Default::default()
                }),
            );
            let color = if blue {
                Color::rgba(0., 0., 1., 1.)
            } else {
                Color::rgba(1., 0., 0., 1.)
            };
            renderer.fill_path(rect(child_x, 0., 4., 8.), Fill::Solid(color));
            renderer.end_node(2);
            renderer.end_shader_effect();
            renderer.flush_deferred();
            let buffers = renderer.take_pending_command_buffers();
            assert_eq!(
                !buffers.is_empty(),
                origin == 0. || adjoining_draw,
                "frame {frame}, tile origin {origin}"
            );
            if !buffers.is_empty() {
                renderer.submit_command_buffers(buffers);
                renderer.complete_submitted_work();
                renderer.present_deferred_frame();
            }

            // Read back separately so the capture request cannot force the submit above.
            renderer.request_screenshot_capture(frame as u32);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let pixels = renderer.take_screenshot_capture(frame as u32).unwrap();
            for x in 0..32 {
                let logical = origin + x as f32 + 0.5;
                let expected = if (child_x..child_x + 4.).contains(&logical) {
                    if blue {
                        [0, 0, 255, 255]
                    } else {
                        [255, 0, 0, 255]
                    }
                } else {
                    [0; 4]
                };
                assert_pixel(&pixels, x, 3, expected);
            }
        }
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn culled_effect_mount_waits_for_its_source_and_preserves_visible_damage() {
    use pax_runtime_api::{ShaderEffect, ShaderInput, ShaderPass, ShaderProgram};
    static PROGRAM: ShaderProgram = ShaderProgram {
        label: "new row",
        passes: &[ShaderPass {
            label: "offset ink",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p - vec2<f32>(8., 0.)); }",
            parameters: &[],
            inputs: [ShaderInput::Subtree; 2],
            downsample: 1,
        }],
    };
    let effect = ShaderEffect {
        program: &PROGRAM,
        parameters: vec![vec![]],
        lighting: None,
        outset: 8.,
    };
    for staged in [false, true] {
        let (_layer, mut renderer, device) = retained_update_renderer(staged);
        let paint = |renderer: &mut WgpuRenderer, id, x| {
            renderer.begin_node(id, 1, 0);
            renderer.fill_path(
                rect(x, 0., 6., 8.),
                Fill::Solid(Color::rgba(1., 0., 0., 1.)),
            );
            renderer.end_node(id);
        };
        renderer.clear();
        renderer.flush();
        let transform = Transform2D::translation(-128., 0.);
        if staged {
            // Mount can report several source lists before any ink arrives.
            for children in [&[][..], &[2, 7][..]] {
                renderer.begin_shader_effect(1, 0, &effect, transform, (6., 8.), &[], children);
                renderer.end_shader_effect();
                renderer.flush_deferred();
                assert!(renderer.take_pending_command_buffers().is_empty());
            }
        }
        renderer.begin_shader_effect(1, 0, &effect, transform, (6., 8.), &[], &[2]);
        paint(&mut renderer, 2, -128.);
        renderer.end_shader_effect();
        renderer.flush_deferred();
        assert!(renderer.take_pending_command_buffers().is_empty());
        // An overflowing first draw can reach this surface through the
        // filter's sampling halo even with owner and source both outside.
        renderer.begin_shader_effect(3, 1, &effect, transform, (6., 8.), &[], &[4]);
        paint(&mut renderer, 4, -7.);
        renderer.end_shader_effect();
        submit_changed_scene(&mut renderer);
        renderer.request_screenshot_capture(1);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        assert_pixel(
            &renderer.take_screenshot_capture(1).unwrap(),
            4,
            4,
            [255, 0, 0, 255],
        );

        // Adopting a previously independent visible draw must remove its
        // old ink even when the new filter output lies entirely offscreen.
        paint(&mut renderer, 6, 24.);
        submit_changed_scene(&mut renderer);
        renderer.begin_shader_effect(5, 2, &effect, transform, (6., 8.), &[], &[6]);
        paint(&mut renderer, 6, -128.);
        renderer.end_shader_effect();
        submit_changed_scene(&mut renderer);
        renderer.request_screenshot_capture(2);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        assert_pixel(&renderer.take_screenshot_capture(2).unwrap(), 27, 4, [0; 4]);
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn culled_effect_keeps_root_and_private_child_fades_without_submitting_a_distant_tile() {
    use pax_runtime_api::OpacityScope;

    let (_layer, mut renderer, device) = retained_update_renderer(true);
    let effect = identity_filter();
    let update = |renderer: &mut WgpuRenderer, x, opacity, child_opacity| {
        let replay = renderer.begin_shader_effect(
            1,
            0,
            &effect,
            Transform2D::translation(x, 0.),
            (12., 12.),
            &[OpacityScope {
                node_id: 5,
                opacity,
            }],
            &[2],
        );
        renderer.set_node_opacity_scopes(
            2,
            &[OpacityScope {
                node_id: 2,
                opacity: child_opacity,
            }],
        );
        if replay {
            renderer.begin_node(2, 1, 0);
            renderer.fill_path(
                rect(x, 0., 12., 12.),
                Fill::Solid(Color::rgba(1., 0., 0., 1.)),
            );
            renderer.end_node(2);
        }
        renderer.end_shader_effect();
    };

    renderer.clear();
    renderer.flush();
    // Mount, move and fade a private effect while its whole output is elsewhere.
    for (x, opacity, child) in [
        (96., 0.25, 1.),
        (128., 0., 1.),
        (128., 1., 1.),
        (128., 1., 0.),
        (128., 1., 0.5),
    ] {
        update(&mut renderer, x, opacity, child);
        renderer.flush_deferred();
        assert!(renderer.take_pending_command_buffers().is_empty());
    }

    // Expose the retained draw without replay, then cross zero in both directions.
    renderer.set_viewport(160., 32., [0.2, 1.]);
    for (frame, expected) in [[128, 0, 0, 128], [0; 4], [255, 0, 0, 255]]
        .into_iter()
        .enumerate()
    {
        if frame != 0 {
            update(&mut renderer, 128., if frame == 1 { 0. } else { 1. }, 1.);
        }
        submit_changed_scene(&mut renderer);
        renderer.request_screenshot_capture(frame as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let pixels = renderer.take_screenshot_capture(frame as u32).unwrap();
        assert_pixel(&pixels, 27, 6, expected);
    }

    // Fade on the tile, then move and edit the source while fully hidden.
    // Revealing the new pose needs the retained edits without a source replay.
    update(&mut renderer, 128., 0., 1.);
    submit_changed_scene(&mut renderer);
    update(&mut renderer, 48., 0., 0.5);
    renderer.flush_deferred();
    assert!(renderer.take_pending_command_buffers().is_empty());
    update(&mut renderer, 48., 1., 0.5);
    submit_changed_scene(&mut renderer);
    renderer.request_screenshot_capture(3);
    renderer.flush();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let pixels = renderer.take_screenshot_capture(3).unwrap();
    assert_pixel(&pixels, 27, 6, [0; 4]);
    assert_pixel(&pixels, 10, 6, [128, 0, 0, 128]);
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn culled_effect_child_opacity_repaints_a_shared_detached_mask() {
    use pax_runtime_api::OpacityScope;

    let (_layer, mut renderer, device) = retained_update_renderer(false);
    let effect = identity_filter();
    let white = || Fill::Solid(Color::rgba(1., 1., 1., 1.));

    renderer.begin_node(1, 0, 0);
    renderer.save();
    renderer.begin_alpha_source(Transform2D::identity(), 24.);
    renderer.begin_node(3, 0, 0);
    // The leaf is beyond the filter guard. Only its feather reaches the tile.
    renderer.fill_path(rect(56., 0., 32., 32.), white());
    renderer.end_node(3);
    renderer.end_alpha_source();
    renderer.fill_path(rect(0., 0., 32., 32.), white());
    renderer.restore();
    renderer.end_node(1);

    for (frame, opacity) in [(0, 1.), (1, 0.), (2, 1.)] {
        if frame != 0 {
            assert!(!renderer.pending_repaint());
        }
        renderer.begin_shader_effect(
            2,
            1,
            &effect,
            Transform2D::translation(56., 0.),
            (32., 32.),
            &[],
            &[3],
        );
        renderer.set_node_opacity_scopes(
            3,
            &[OpacityScope {
                node_id: 3,
                opacity,
            }],
        );
        renderer.end_shader_effect();
        assert!(
            renderer.pending_repaint(),
            "missed mask update on frame {frame}"
        );
        submit_changed_scene(&mut renderer);
        renderer.request_screenshot_capture(frame);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let pixels = renderer.take_screenshot_capture(frame).unwrap();
        let alpha = pixels.rgba[(16 * 32 + 31) * 4 + 3];
        if opacity == 0. {
            assert_eq!(alpha, 0);
        } else {
            assert!(alpha > 5, "missing mask feather on frame {frame}");
        }
        assert_eq!(renderer.take_resource_churn_stats().effect_passes, 0);
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn moving_culled_effect_preserves_outset_and_independent_damage() {
    use pax_runtime_api::{ShaderEffect, ShaderInput, ShaderPass, ShaderProgram};
    static SHADOW: ShaderProgram = ShaderProgram {
        label: "offset shadow",
        passes: &[ShaderPass {
            label: "shift source right",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p - vec2<f32>(8.0, 0.0)); }",
            parameters: &[],
            inputs: [ShaderInput::Subtree; 2],
            downsample: 1,
        }],
    };
    let effect = ShaderEffect {
        program: &SHADOW,
        parameters: vec![vec![]],
        lighting: None,
        outset: 8.,
    };
    let (_layer, mut renderer, device) = retained_update_renderer(false);
    for (frame, (x, width, expect_submit)) in [
        (-128., 4., true),
        (-126., 4., false),
        (-124., 4., true), // An unrelated writer changes the destination during replay.
        (-6., 4., true),   // Only the shadow reaches the tile.
        (-128., 4., true), // Its old pixels need to clear on reversal.
        (-126., 4., false),
        // Resize in place, without a projection change to trigger the bounds check.
        (-126., 1., false),
        (-126., 32., false),
        (-126., 64., true),  // Remove the independent drawing.
        (-126., 124., true), // Only the shadow reaches the tile again.
        (-126., 1., true),   // Shrinking must clear the old shadow.
    ]
    .into_iter()
    .enumerate()
    {
        renderer.begin_shader_effect(
            1,
            0,
            &effect,
            Transform2D::translation(x, 0.),
            (f64::from(width), 8.),
            &[],
            &[2],
        );
        renderer.begin_node(2, 1, 0);
        renderer.fill_path(
            rect(x, 0., width, 8.),
            Fill::Solid(Color::rgba(1., 0., 0., 1.)),
        );
        renderer.end_node(2);
        if frame == 2 {
            renderer.begin_node(3, 2, 0);
            renderer.fill_path(
                rect(10., 10., 5., 5.),
                Fill::Solid(Color::rgba(0., 1., 0., 1.)),
            );
            renderer.end_node(3);
        } else if frame == 8 {
            assert!(renderer.remove_node(3));
        }
        renderer.end_shader_effect();
        renderer.flush_deferred();
        let buffers = renderer.take_pending_command_buffers();
        assert_eq!(!buffers.is_empty(), expect_submit, "frame {frame}");
        if expect_submit {
            renderer.submit_command_buffers(buffers);
            renderer.complete_submitted_work();
            renderer.present_deferred_frame();
        }
        renderer.request_screenshot_capture(frame as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let pixels = renderer.take_screenshot_capture(frame as u32).unwrap();
        assert_pixel(
            &pixels,
            3,
            3,
            if matches!(frame, 3 | 9) {
                [255, 0, 0, 255]
            } else {
                [0; 4]
            },
        );
        assert_pixel(
            &pixels,
            12,
            12,
            if (2..8).contains(&frame) {
                [0, 255, 0, 255]
            } else {
                [0; 4]
            },
        );
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn editing_a_shared_shader_source_updates_the_visible_consumer() {
    use pax_runtime_api::{ShaderEffect, ShaderInput, ShaderPass, ShaderProgram};
    static VISIBLE: ShaderProgram = ShaderProgram {
        label: "visible consumer of shared source",
        passes: &[ShaderPass {
            label: "shift source onto tile",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p + vec2<f32>(64.0, 0.0)); }",
            parameters: &[],
            inputs: [ShaderInput::Subtree; 2],
            downsample: 1,
        }],
    };
    static CULLED: ShaderProgram = ShaderProgram {
        label: "off-tile consumer of shared source",
        passes: &[ShaderPass {
            label: "identity",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p); }",
            parameters: &[],
            inputs: [ShaderInput::Subtree; 2],
            downsample: 1,
        }],
    };
    let (_layer, mut renderer, device) = retained_update_renderer(false);
    let visible = ShaderEffect {
        program: &VISIBLE,
        parameters: vec![vec![]],
        lighting: None,
        outset: 64.,
    };
    let culled = ShaderEffect {
        program: &CULLED,
        parameters: vec![vec![]],
        lighting: None,
        outset: 0.,
    };
    // A retained consumer can still name a drawing after the ID is reused.
    {
        let (_layer, mut renderer, device) = retained_update_renderer(false);
        renderer.begin_shader_effect(1, 0, &visible, Transform2D::identity(), (8., 8.), &[], &[3]);
        renderer.begin_node(3, 0, 0);
        renderer.fill_path(
            rect(64., 0., 8., 8.),
            Fill::Solid(Color::rgba(1., 0., 0., 1.)),
        );
        renderer.end_node(3);
        renderer.end_shader_effect();
        renderer.flush();
        assert!(renderer.remove_node(3));
        for (frame, (x, color, pixel)) in [
            (64., Color::rgba(1., 0., 0., 1.), [255, 0, 0, 255]),
            (66., Color::rgba(0., 0., 1., 1.), [0, 0, 255, 255]),
        ]
        .into_iter()
        .enumerate()
        {
            renderer.begin_shader_effect(
                2,
                1,
                &culled,
                Transform2D::translation(64., 0.),
                (8., 8.),
                &[],
                &[3],
            );
            renderer.begin_node(3, 0, 0);
            renderer.fill_path(rect(x, 0., 8., 8.), Fill::Solid(color));
            renderer.end_node(3);
            renderer.end_shader_effect();
            submit_changed_scene(&mut renderer);
            renderer.request_screenshot_capture(frame as u32);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            assert_pixel(
                &renderer.take_screenshot_capture(frame as u32).unwrap(),
                4,
                4,
                pixel,
            );
        }
        // The visible shader samples this same child. A change in its
        // off-tile sibling must still wake the visible consumer.
        renderer.begin_shader_effect(
            2,
            1,
            &culled,
            Transform2D::translation(64., 0.),
            (8., 8.),
            &[],
            &[3],
        );
        renderer.set_node_opacity_scopes(
            3,
            &[pax_runtime_api::OpacityScope {
                node_id: 3,
                opacity: 0.5,
            }],
        );
        renderer.end_shader_effect();
        submit_changed_scene(&mut renderer);
        renderer.request_screenshot_capture(2);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        assert_pixel(
            &renderer.take_screenshot_capture(2).unwrap(),
            4,
            4,
            [0, 0, 128, 128],
        );
    }
    let clip = |renderer: &mut WgpuRenderer, open: bool| {
        renderer.begin_node(9, 0, 0);
        let mut path = Path::builder();
        if open {
            path.begin(point(64., 0.));
            path.line_to(point(84., 0.));
            path.line_to(point(64., 20.));
            path.end(true);
        }
        renderer.clip(path.build());
        renderer.end_node(9);
    };
    let colors = [
        (Color::rgba(1., 0., 0., 1.), [255, 0, 0, 255]),
        (Color::rgba(0., 0., 1., 1.), [0, 0, 255, 255]),
    ];
    // Repeat the same edits with the off-tile consumer also faded.
    // Its sibling still samples node 3 in both cases.
    let faded = [pax_runtime_api::OpacityScope {
        node_id: 2,
        opacity: 0.,
    }];
    for (frame, (color, pixel)) in colors.into_iter().cycle().take(4).enumerate() {
        renderer.begin_shader_effect(1, 0, &visible, Transform2D::identity(), (8., 8.), &[], &[3]);
        renderer.end_shader_effect();
        renderer.begin_shader_effect(
            2,
            1,
            &culled,
            Transform2D::translation(64., 0.),
            (8., 8.),
            if frame < 2 { &[] } else { &faded },
            &[3],
        );
        renderer.save();
        clip(&mut renderer, true);
        renderer.begin_node(3, 0, 0);
        renderer.fill_path(rect(64., 0., 8., 8.), Fill::Solid(color));
        renderer.end_node(3);
        renderer.restore();
        renderer.end_shader_effect();
        submit_changed_scene(&mut renderer);
        renderer.request_screenshot_capture(frame as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        assert_pixel(
            &renderer.take_screenshot_capture(frame as u32).unwrap(),
            4,
            4,
            pixel,
        );
    }

    // The inverse mapping goes away with the second consumer. The first
    // still samples node 3 from outside the tile when only its clip changes.
    assert!(renderer.remove_node(2));
    renderer.flush();
    for (id, open) in [(2, false), (3, true)] {
        renderer.save();
        clip(&mut renderer, open);
        renderer.restore();
        assert!(renderer.pending_repaint());
        submit_changed_scene(&mut renderer);
        renderer.request_screenshot_capture(id);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        assert_pixel(
            &renderer.take_screenshot_capture(id).unwrap(),
            4,
            4,
            if open { [0, 0, 255, 255] } else { [0; 4] },
        );
    }

    // The visible filter still samples the same off-tile vector after
    // the inverse mapping is gone. Change only the vector's paint.
    renderer.save();
    clip(&mut renderer, true);
    renderer.begin_node(3, 0, 0);
    renderer.fill_path(
        rect(64., 0., 8., 8.),
        Fill::Solid(Color::rgba(0., 1., 0., 1.)),
    );
    renderer.end_node(3);
    renderer.restore();
    submit_changed_scene(&mut renderer);
    renderer.request_screenshot_capture(4);
    renderer.flush();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    assert_pixel(
        &renderer.take_screenshot_capture(4).unwrap(),
        4,
        4,
        [0, 255, 0, 255],
    );

    use crate::Material;
    for reused in [false, true] {
        renderer.remove_node(2);
        renderer.begin_shader_effect(1, 0, &visible, Transform2D::identity(), (8., 8.), &[], &[3]);
        renderer.end_shader_effect();
        if reused {
            // The visible filter still names this ID after the inverse mapping is removed.
            assert!(renderer.remove_node(3));
        }
        renderer.set_scene_lighting(directional_light(Color::rgba(1., 0., 0., 1.)));
        renderer.begin_shader_effect(
            2,
            1,
            &culled,
            Transform2D::translation(64., 0.),
            (8., 8.),
            &[],
            &[3],
        );
        renderer.begin_node(3, 0, 1);
        renderer.fill_path_with_material_and_opacity(
            rect(64., 0., 8., 8.),
            Fill::Solid(Color::rgba(1., 1., 1., 1.)),
            Material::custom(0., 1., 0., 0.5, Color::rgba(0., 0., 0., 1.), 0.),
            1.,
        );
        renderer.end_node(3);
        renderer.end_shader_effect();
        submit_changed_scene(&mut renderer);
        assert!(
            renderer.set_scene_lighting(directional_light(Color::rgba(0., 0., 1., 1.))),
            "visible receiver lost its light, reused={reused}"
        );
        submit_changed_scene(&mut renderer);
        renderer.request_screenshot_capture(2);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        assert_pixel(
            &renderer.take_screenshot_capture(2).unwrap(),
            4,
            4,
            [0, 0, 255, 255],
        );
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn culled_effect_wakes_with_current_light_on_resize_and_child_overflow() {
    use crate::Material;
    use pax_runtime_api::{ShaderEffect, ShaderInput, ShaderLighting, ShaderPass, ShaderProgram};
    static PROGRAM: ShaderProgram = ShaderProgram {
        label: "lit overflow",
        passes: &[ShaderPass {
            label: "light.wgsl",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> {
                return vec4<f32>(scene_incident_light(p, 0u).rgb, 1.0) * sample_input0(p).a;
            }",
            parameters: &[],
            inputs: [ShaderInput::Subtree; 2],
            downsample: 1,
        }],
    };
    for queued in [false, true] {
        let (_layer, mut renderer, device) = retained_update_renderer(queued);
        let effect = ShaderEffect {
            program: &PROGRAM,
            parameters: vec![vec![]],
            lighting: Some(ShaderLighting {
                light_mask: 1,
                ..Default::default()
            }),
            outset: 0.,
        };
        let draw = |renderer: &mut WgpuRenderer, x| {
            renderer.begin_shader_effect(
                1,
                0,
                &effect,
                Transform2D::translation(128., 0.),
                (12., 12.),
                &[],
                &[2],
            );
            renderer.begin_node(2, 1, 0);
            renderer.fill_path_with_material_and_opacity(
                rect(x, 0., 12., 12.),
                Fill::Solid(Color::rgba(1., 1., 1., 1.)),
                Material::unlit(),
                1.,
            );
            renderer.end_node(2);
            renderer.end_shader_effect();
        };
        let red = directional_light(Color::rgba(1., 0., 0., 1.));
        let blue = directional_light(Color::rgba(0., 0., 1., 1.));
        renderer.set_scene_lighting(red.clone());
        draw(&mut renderer, 128.);
        renderer.flush();
        assert!(!renderer.set_scene_lighting(blue.clone()));
        renderer.flush_deferred();
        assert!(renderer.take_pending_command_buffers().is_empty());

        // Resize can expose the same capture without replaying a single node.
        renderer.set_viewport(160., 32., [0.2, 1.]);
        submit_changed_scene(&mut renderer);
        renderer.request_screenshot_capture(0);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        assert_pixel(
            &renderer.take_screenshot_capture(0).unwrap(),
            27,
            6,
            [0, 0, 255, 255],
        );
        assert!(renderer.set_scene_lighting(red.clone()));
        submit_changed_scene(&mut renderer);
        renderer.set_viewport(32., 32., [1., 1.]);
        submit_changed_scene(&mut renderer);
        assert!(!renderer.set_scene_lighting(blue));

        draw(&mut renderer, 0.);
        submit_changed_scene(&mut renderer);
        renderer.request_screenshot_capture(1);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        assert_pixel(
            &renderer.take_screenshot_capture(1).unwrap(),
            6,
            6,
            [0, 0, 255, 255],
        );
        assert!(renderer.set_scene_lighting(red));
        submit_changed_scene(&mut renderer);
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn culled_effect_relights_a_private_vector_only_on_reveal() {
    use crate::Material;
    let effect = identity_filter();
    let red = directional_light(Color::rgba(1., 0., 0., 1.));
    let blue = directional_light(Color::rgba(0., 0., 1., 1.));
    let (_layer, mut renderer, device) = retained_update_renderer(false);
    let draw = |renderer: &mut WgpuRenderer, x| {
        renderer.begin_shader_effect(
            1,
            0,
            &effect,
            Transform2D::translation(64., 0.),
            (8., 8.),
            &[],
            &[2],
        );
        renderer.begin_node(2, 1, 1);
        renderer.fill_path_with_material_and_opacity(
            rect(x, 0., 8., 8.),
            Fill::Solid(Color::rgba(1., 1., 1., 1.)),
            Material::custom(0., 1., 0., 0.5, Color::rgba(0., 0., 0., 1.), 0.),
            1.,
        );
        renderer.end_node(2);
        renderer.end_shader_effect();
    };
    renderer.set_scene_lighting(red.clone());
    draw(&mut renderer, 64.);
    renderer.flush();
    assert!(!renderer.set_scene_lighting(blue));
    renderer.flush_deferred();
    assert!(renderer.take_pending_command_buffers().is_empty());

    // A child can reach the surface while the effect's layout stays off it.
    draw(&mut renderer, 0.);
    submit_changed_scene(&mut renderer);
    renderer.request_screenshot_capture(1);
    renderer.flush();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    assert_pixel(
        &renderer.take_screenshot_capture(1).unwrap(),
        4,
        4,
        [0, 0, 255, 255],
    );
    assert!(renderer.set_scene_lighting(red));
    submit_changed_scene(&mut renderer);
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn culled_effect_keeps_uniform_edits_for_an_overflowing_child() {
    use pax_runtime_api::{
        ShaderEffect, ShaderInput, ShaderParameter, ShaderParameterType, ShaderPass, ShaderProgram,
        ShaderValue,
    };
    static PROGRAM: ShaderProgram = ShaderProgram {
        label: "retained tint",
        passes: &[ShaderPass {
            label: "tint.wgsl",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> { return parameters.tint * sample_input0(p).a; }",
            parameters: &[ShaderParameter { name: "tint", ty: ShaderParameterType::Vec4 }],
            inputs: [ShaderInput::Subtree; 2],
            downsample: 1,
        }],
    };
    let (_layer, mut renderer, device) = retained_update_renderer(false);
    let mut effect = ShaderEffect {
        program: &PROGRAM,
        parameters: vec![vec![ShaderValue::Vec4([1., 0., 0., 1.])]],
        lighting: None,
        outset: 0.,
    };
    let record = |renderer: &mut WgpuRenderer, effect: &ShaderEffect, child_x: Option<f32>| {
        renderer.begin_shader_effect(
            1,
            0,
            effect,
            Transform2D::translation(128., 0.),
            (12., 12.),
            &[],
            &[2],
        );
        if let Some(x) = child_x {
            renderer.begin_node(2, 1, 0);
            renderer.fill_path(
                rect(x, 0., 12., 12.),
                Fill::Solid(Color::rgba(1., 1., 1., 1.)),
            );
            renderer.end_node(2);
        }
        renderer.end_shader_effect();
    };
    record(&mut renderer, &effect, Some(128.));
    renderer.flush();
    effect.parameters[0][0] = ShaderValue::Vec4([0., 0., 1., 1.]);
    record(&mut renderer, &effect, None);
    renderer.flush_deferred();
    assert!(renderer.take_pending_command_buffers().is_empty());

    record(&mut renderer, &effect, Some(0.));
    submit_changed_scene(&mut renderer);
    renderer.request_screenshot_capture(1);
    renderer.flush();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    assert_pixel(
        &renderer.take_screenshot_capture(1).unwrap(),
        6,
        6,
        [0, 0, 255, 255],
    );
    record(&mut renderer, &effect, None);
    renderer.flush_deferred();
    assert!(renderer.take_pending_command_buffers().is_empty());

    effect.parameters[0][0] = ShaderValue::Vec4([0., 1., 0., 1.]);
    record(&mut renderer, &effect, None);
    submit_changed_scene(&mut renderer);

    // The next pass reads the cached source through its old bind group.
    // Rebinding the tile before submission must not destroy that texture.
    renderer.take_resource_churn_stats();
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    effect.parameters[0][0] = ShaderValue::Vec4([1., 0., 0., 1.]);
    record(&mut renderer, &effect, None);
    assert!(renderer.pending_repaint());
    renderer.request_screenshot_capture(2);
    renderer.flush_deferred();
    let stats = renderer.take_resource_churn_stats();
    assert_eq!(stats.effect_source_cache_hits, 1);
    assert_eq!(stats.effect_texture_allocations, 0);
    assert_eq!(stats.effect_passes, 1);
    let batch = renderer.take_pending_command_buffers();
    assert!(!batch.is_empty());
    renderer.reset_retained_scene();
    renderer.submit_command_buffers(batch);
    renderer.complete_submitted_work();
    renderer.present_deferred_frame();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    assert!(pollster::block_on(scope.pop()).is_none());
    let pixels = renderer.take_screenshot_capture(2).unwrap();
    assert_pixel(&pixels, 6, 6, [255, 0, 0, 255]);
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn off_tile_vectors_retain_depth_until_reveal() {
    let plane = |z| pax_runtime_api::DepthPlane {
        coefficients: [0., 0., z],
        ..Default::default()
    };
    for queued in [false, true] {
        let (_layer, mut renderer, device) = retained_update_renderer(queued);
        let red = Color::rgba(1., 0., 0., 1.);
        let blue = Color::rgba(0., 0., 1., 1.);
        let paint = |renderer: &mut WgpuRenderer, id, x, z, color| {
            renderer.begin_node(id, id as i32, 0);
            renderer.set_node_depth_plane(id, Some(plane(z)));
            renderer.fill_path(rect(x, 0., 16., 16.), Fill::Solid(color));
            renderer.end_node(id);
        };
        paint(&mut renderer, 1, 64., 0., red);
        paint(&mut renderer, 2, 64., 1., blue);
        submit_changed_scene(&mut renderer);

        // A plane change with and without a simultaneous paint update.
        paint(&mut renderer, 1, 66., 0.5, red);
        renderer.set_node_depth_plane(1, Some(plane(2.)));
        renderer.flush_deferred();
        assert!(renderer.take_pending_command_buffers().is_empty());

        renderer.set_viewport(128., 32., [0.25, 1.]);
        for (frame, expected) in [(0, [255, 0, 0, 255]), (1, [0, 0, 255, 255])] {
            if frame == 1 {
                renderer.set_node_depth_plane(1, Some(plane(0.)));
            }
            submit_changed_scene(&mut renderer);
            renderer.request_screenshot_capture(frame);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let pixels = renderer.take_screenshot_capture(frame).unwrap();
            assert_pixel(&pixels, 18, 8, expected);
        }
    }
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn empty_node_keeps_its_plane_without_repainting_the_tile() {
    let (_layer, mut renderer, device) = retained_update_renderer(false);
    let plane = |z| pax_runtime_api::DepthPlane {
        coefficients: [0., 0., z],
        ..Default::default()
    };
    renderer.begin_node(1, 1, 0);
    renderer.set_node_depth_plane(1, Some(plane(1.)));
    renderer.fill_path(
        rect(0., 0., 16., 16.),
        Fill::Solid(Color::rgba(0., 0., 1., 1.)),
    );
    renderer.end_node(1);
    submit_changed_scene(&mut renderer);

    // A broadcast drawing can have no ink on this physical tile.
    for depth in [Some(0.), None, Some(2.)] {
        renderer.begin_node(2, 0, 0);
        renderer.set_node_depth_plane(2, depth.map(plane));
        renderer.end_node(2);
        renderer.flush_deferred();
        assert!(renderer.take_pending_command_buffers().is_empty());
    }

    // First paint uses the last stored plane. Existing ink must still redraw
    // when its order changes or the node becomes empty again.
    let blue = [0, 0, 255, 255];
    for (frame, expected) in [
        (0, [255, 0, 0, 255]),
        (1, blue),
        (2, [255, 0, 0, 255]),
        (3, blue),
    ] {
        match frame {
            0 => {
                renderer.begin_node(2, 0, 0);
                renderer.fill_path(
                    rect(0., 0., 16., 16.),
                    Fill::Solid(Color::rgba(1., 0., 0., 1.)),
                );
                renderer.end_node(2);
            }
            1 => renderer.set_node_depth_plane(2, Some(plane(0.))),
            2 => renderer.set_node_depth_plane(2, Some(plane(2.))),
            _ => {
                renderer.begin_node(2, 0, 0);
                renderer.end_node(2);
            }
        }
        submit_changed_scene(&mut renderer);
        renderer.request_screenshot_capture(frame);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let pixels = renderer.take_screenshot_capture(frame).unwrap();
        assert_pixel(&pixels, 8, 8, expected);
    }
}

#[cfg(all(feature = "shaders", feature = "3d"))]
#[test]
#[ignore = "requires a macOS Metal device"]
fn culled_shader_source_keeps_depth_changes_until_reveal() {
    let (_layer, mut renderer, device) = retained_update_renderer(false);
    let effect = identity_filter();
    let begin = |renderer: &mut WgpuRenderer| {
        renderer.begin_shader_effect(
            1,
            0,
            &effect,
            Transform2D::translation(128., 0.),
            (12., 12.),
            &[],
            &[2, 3],
        );
    };
    let plane = |z| pax_runtime_api::DepthPlane {
        coefficients: [0., 0., z],
        ..Default::default()
    };
    begin(&mut renderer);
    for (id, color, z) in [
        (2, Color::rgba(1., 0., 0., 1.), 0.),
        (3, Color::rgba(0., 0., 1., 1.), 1.),
    ] {
        renderer.begin_node(id, id as i32, 0);
        renderer.fill_path(rect(128., 0., 12., 12.), Fill::Solid(color));
        renderer.end_node(id);
        renderer.set_node_depth_plane(id, Some(plane(z)));
    }
    renderer.end_shader_effect();
    submit_changed_scene(&mut renderer);

    for (frame, z, expected) in [(0, 2., [255, 0, 0, 255]), (1, 0., [0, 0, 255, 255])] {
        begin(&mut renderer);
        renderer.set_node_depth_plane(2, Some(plane(z)));
        renderer.end_shader_effect();
        if frame == 0 {
            renderer.flush_deferred();
            assert!(renderer.take_pending_command_buffers().is_empty());
            // Reveal without replaying either child. The old front color must change.
            renderer.set_viewport(160., 32., [0.2, 1.]);
        }
        submit_changed_scene(&mut renderer);
        renderer.request_screenshot_capture(frame);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        assert_pixel(
            &renderer.take_screenshot_capture(frame).unwrap(),
            27,
            6,
            expected,
        );
    }
}

#[cfg(all(feature = "shaders", feature = "3d"))]
#[test]
#[ignore = "requires a macOS Metal device"]
fn shader_effect_redraws_when_its_final_depth_changes() {
    use pax_runtime_api::{DepthPlane, ShaderEffect, ShaderInput, ShaderPass, ShaderProgram};
    static BLUE: ShaderProgram = ShaderProgram {
        label: "blue plane",
        passes: &[ShaderPass {
            label: "blue.wgsl",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p); }",
            parameters: &[],
            inputs: [ShaderInput::SolidColor([0, 0, 255, 255]); 2],
            downsample: 1,
        }],
    };
    let (_layer, mut renderer, device) = retained_update_renderer(false);
    let plane = |z| DepthPlane {
        coefficients: [0., 0., z],
        ..Default::default()
    };
    let effect = ShaderEffect {
        program: &BLUE,
        parameters: vec![vec![]],
        lighting: None,
        outset: 0.,
    };
    renderer.begin_node(2, 1, 0);
    renderer.fill_path(
        rect(0., 0., 24., 24.),
        Fill::Solid(Color::rgba(0., 1., 0., 1.)),
    );
    renderer.end_node(2);
    renderer.set_node_depth_plane(2, Some(plane(1.)));
    for (frame, explicit) in [Some(2.), Some(2.), None, Some(2.), Some(2.)]
        .into_iter()
        .enumerate()
    {
        renderer.begin_shader_effect(1, 0, &effect, Transform2D::identity(), (24., 24.), &[], &[]);
        if frame == 4 {
            // An explicit draw inside the scope observes the inferred plane.
            submit_changed_scene(&mut renderer);
        }
        if let Some(z) = explicit {
            renderer.set_node_depth_plane(1, Some(plane(z)));
        }
        renderer.end_shader_effect();
        if frame == 1 {
            renderer.flush_deferred();
            assert!(renderer.take_pending_command_buffers().is_empty());
        } else {
            submit_changed_scene(&mut renderer);
            renderer.request_screenshot_capture(frame as u32);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let pixels = renderer.take_screenshot_capture(frame as u32).unwrap();
            assert_pixel(
                &pixels,
                12,
                12,
                if explicit.is_some() {
                    [0, 0, 255, 255]
                } else {
                    [0, 255, 0, 255]
                },
            );
        }
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn shader_effect_off_tile_and_cached_sources_skip_capture_setup() {
    use pax_runtime_api::{ShaderEffect, ShaderInput, ShaderPass, ShaderProgram};
    static PROGRAM: ShaderProgram = ShaderProgram {
        label: "off-tile identity",
        passes: &[ShaderPass {
            label: "off-tile-identity.wgsl",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p); }",
            parameters: &[],
            inputs: [ShaderInput::Subtree; 2],
            downsample: 1,
        }],
    };
    for dpr in [1., 2.] {
        let layer = MetalLayer::new();
        let mut backend = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer(
                layer.0.cast(),
                RenderConfig::new(true, (320. * dpr) as u32, (192. * dpr) as u32, [dpr, dpr]),
            )
        })
        .unwrap();
        if dpr == 2. {
            backend.staging_belt = ordered_uploads::OrderedUploads::queued(
                backend.device.clone(),
                backend.queue.clone(),
                4096,
            );
        }
        let device = backend.device.clone();
        let mut renderer = WgpuRenderer::new(backend);
        let effect = ShaderEffect {
            lighting: None,
            program: &PROGRAM,
            parameters: vec![vec![]],
            outset: 4.,
        };
        renderer.set_viewport(320., 192., [dpr, dpr]);
        let mut previous_offset = None;
        for (frame, (offset, entries)) in
            [(500., 0), (500., 0), (0., 2), (0., 2), (500., 2), (0., 4)]
                .into_iter()
                .enumerate()
        {
            let transform = Transform2D::translation(offset, 0.);
            renderer.begin_shader_effect(1, 1, &effect, transform, (16., 16.), &[], &[2]);
            renderer.begin_shader_effect(2, 2, &effect, transform, (16., 16.), &[], &[3]);
            if previous_offset != Some(offset) {
                renderer.begin_node(3, 3, 0);
                renderer.fill_path(
                    rect(offset, 0., 16., 16.),
                    Fill::Solid(Color::rgba(1., 0., 0., 1.)),
                );
                renderer.end_node(3);
            }
            previous_offset = Some(offset);
            renderer.end_shader_effect();
            renderer.end_shader_effect();
            renderer.request_screenshot_capture(frame as u32);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let pixels = renderer.take_screenshot_capture(frame as u32).unwrap();
            assert_pixel(
                &pixels,
                (8. * dpr) as usize,
                (8. * dpr) as usize,
                if offset == 0. {
                    [255, 0, 0, 255]
                } else {
                    [0, 0, 0, 0]
                },
            );
            assert_eq!(renderer.effect_source_domain_entries(), entries);
            assert_pixel(
                &pixels,
                (319. * dpr) as usize,
                (191. * dpr) as usize,
                [0, 0, 0, 0],
            );
            if offset == 0. {
                let sizes = renderer.capture_scratch_sizes_for_test();
                assert!(!sizes.is_empty());
                assert!(
                    sizes.iter().all(|&[w, h]| w <= 128 && h <= 128),
                    "small nested effects must not clear padded tile-sized scratch: {sizes:?}"
                );
            }
            if offset != 0. {
                assert!(!renderer.alpha_source_has_working_storage());
            }
        }
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn shader_effect_sibling_padding_does_not_invalidate_sources_or_masks() {
    use pax_runtime_api::{ShaderEffect, ShaderInput, ShaderPass, ShaderProgram};
    static PROGRAM: ShaderProgram = ShaderProgram {
        label: "isolated capture domains",
        passes: &[ShaderPass {
            label: "identity.wgsl",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p); }",
            parameters: &[],
            inputs: [ShaderInput::Subtree; 2],
            downsample: 1,
        }],
    };
    for dpr in [1., 2.] {
        let layer = MetalLayer::new();
        let mut backend = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer(
                layer.0.cast(),
                RenderConfig::new(true, (240. * dpr) as u32, (96. * dpr) as u32, [dpr, dpr]),
            )
        })
        .unwrap();
        if dpr == 2. {
            backend.staging_belt = ordered_uploads::OrderedUploads::queued(
                backend.device.clone(),
                backend.queue.clone(),
                4096,
            );
        }
        let device = backend.device.clone();
        let mut renderer = WgpuRenderer::new(backend);
        renderer.set_viewport(240., 96., [dpr, dpr]);
        let fixed = ShaderEffect {
            lighting: None,
            program: &PROGRAM,
            parameters: vec![vec![]],
            outset: 4.,
        };
        let moving = ShaderEffect {
            outset: 64.,
            ..fixed.clone()
        };
        for (frame, scale) in [1., 1.5, 0.75, 1.25].into_iter().enumerate() {
            renderer.begin_shader_effect(
                1,
                1,
                &fixed,
                Transform2D::identity(),
                (64., 64.),
                &[],
                &[2],
            );
            if frame == 0 {
                renderer.begin_node(2, 0, 0);
                renderer.save();
                renderer.begin_alpha_source(Transform2D::identity(), 1.);
                renderer.begin_node(3, 0, 0);
                renderer.fill_path(
                    rect(8., 8., 32., 32.),
                    Fill::Solid(Color::rgba(1., 1., 1., 1.)),
                );
                renderer.end_node(3);
                renderer.end_alpha_source();
                renderer.fill_path(
                    rect(0., 0., 64., 64.),
                    Fill::Solid(Color::rgba(0., 1., 0., 1.)),
                );
                renderer.restore();
                renderer.end_node(2);
            }
            renderer.end_shader_effect();
            let transform = Transform2D::from_array([scale, 0., 0., 1. / scale, 160., 16.]);
            renderer.begin_shader_effect(10, 10, &moving, transform, (24., 24.), &[], &[11]);
            renderer.begin_node(11, 0, 0);
            renderer.save();
            renderer.transform(transform);
            renderer.fill_path(
                rect(0., 0., 24., 24.),
                Fill::Solid(Color::rgba(1., 0., 0., 1.)),
            );
            renderer.restore();
            renderer.end_node(11);
            renderer.end_shader_effect();
            renderer.request_screenshot_capture(frame as u32);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let pixels = renderer.take_screenshot_capture(frame as u32).unwrap();
            assert_pixel(
                &pixels,
                (24. * dpr) as usize,
                (24. * dpr) as usize,
                [0, 255, 0, 255],
            );
            assert_pixel(
                &pixels,
                (168. * dpr) as usize,
                (24. * dpr) as usize,
                [255, 0, 0, 255],
            );
            let stats = renderer.take_resource_churn_stats();
            assert_eq!(stats.alpha_source_renders, u64::from(frame == 0));
            assert_eq!(stats.alpha_source_cache_hits, u64::from(frame != 0));
            assert_eq!(stats.effect_source_renders, if frame == 0 { 2 } else { 1 });
            assert_eq!(stats.effect_source_cache_hits, u64::from(frame != 0));
            assert_eq!(stats.effect_passes, if frame == 0 { 2 } else { 1 });
        }
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn shader_effect_nested_sampling_domains_include_ancestor_and_mask_halos() {
    use pax_runtime_api::{
        ShaderEffect, ShaderInput, ShaderParameter, ShaderParameterType, ShaderPass, ShaderProgram,
        ShaderValue,
    };
    static PROGRAM: ShaderProgram = ShaderProgram {
        label: "nested displacement domains",
        passes: &[ShaderPass {
            label: "shift.wgsl",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p - vec2<f32>(parameters.shift,0.0)); }",
            parameters: &[ShaderParameter { name: "shift", ty: ShaderParameterType::Float }],
            inputs: [ShaderInput::Subtree; 2], downsample: 1,
        }],
    };
    for dpr in [1., 2.] {
        let mut whole: Option<(u32, Vec<u8>)> = None;
        for (width, offset) in [(128., 0.), (64., 0.), (64., 64.)] {
            let layer = MetalLayer::new();
            let backend = pollster::block_on(unsafe {
                RenderBackend::to_core_animation_layer(
                    layer.0.cast(),
                    RenderConfig::new(true, (width * dpr) as u32, (32. * dpr) as u32, [dpr, dpr]),
                )
            })
            .unwrap();
            let device = backend.device.clone();
            let mut renderer = WgpuRenderer::new(backend);
            renderer.set_viewport(width, 32., [dpr, dpr]);
            renderer.save();
            renderer.transform(Transform2D::translation(-offset, 0.));
            for (id, shift, child) in [(1, 80., 2), (2, 16., 3)] {
                let effect = ShaderEffect {
                    lighting: None,
                    program: &PROGRAM,
                    parameters: vec![vec![ShaderValue::Float(shift)]],
                    outset: shift as f64,
                };
                renderer.begin_shader_effect(
                    id,
                    id as i32,
                    &effect,
                    Transform2D::identity(),
                    (128., 32.),
                    &[],
                    &[child],
                );
            }
            renderer.begin_node(3, 0, 0);
            renderer.save();
            renderer.begin_alpha_source(Transform2D::identity(), 1.);
            renderer.begin_node(4, 0, 0);
            renderer.fill_path(
                rect(-84., 8., 160., 16.),
                Fill::Solid(Color::rgba(1., 1., 1., 1.)),
            );
            renderer.end_node(4);
            renderer.end_alpha_source();
            renderer.fill_path(
                rect(-200., -100., 512., 232.),
                Fill::Solid(Color::rgba(1., 0., 0., 1.)),
            );
            renderer.restore();
            renderer.end_node(3);
            renderer.end_shader_effect();
            renderer.end_shader_effect();
            renderer.restore();
            renderer.request_screenshot_capture(0);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let pixels = renderer.take_screenshot_capture(0).unwrap();
            assert_pixel(
                &pixels,
                (24. * dpr) as usize,
                (16. * dpr) as usize,
                [255, 0, 0, 255],
            );
            if let Some((whole_width, ref rgba)) = whole {
                // Verify off-tile sample availability across the entire flat
                // interior, including the tile seam. Feather edge quality is
                // independent of the ancestor-halo dependency being tested here.
                for y in (12. * dpr) as u32..(20. * dpr) as u32 {
                    for x in (20. * dpr) as u32..pixels.width {
                        let src = ((y * whole_width + x + (offset * dpr) as u32) * 4) as usize;
                        let dst = ((y * pixels.width + x) * 4) as usize;
                        for c in 0..4 {
                            assert!(
                                pixels.rgba[dst + c].abs_diff(rgba[src + c]) <= 2,
                                "nested tiled capture differs at {x},{y}, channel {c}, DPR {dpr}, tile {offset}: {} vs {}",
                                pixels.rgba[dst + c], rgba[src + c]
                            );
                        }
                    }
                }
            } else {
                whole = Some((pixels.width, pixels.rgba));
            }
        }
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn shader_effect_movement_reuses_textures_and_updates_coordinates() {
    use pax_runtime_api::{OpacityScope, ShaderEffect, ShaderInput, ShaderPass, ShaderProgram};
    static PROGRAM: ShaderProgram = ShaderProgram {
        label: "local coordinates",
        passes: &[ShaderPass {
            label: "local-colors.wgsl",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> { let a = sample_input0(p).a; return select(vec4<f32>(a,0.0,0.0,a),vec4<f32>(0.0,a,0.0,a),p.x >= 8.0); }",
            parameters: &[],
            inputs: [ShaderInput::Subtree; 2],
            downsample: 1,
        }],
    };
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 64, 32, [1., 1.]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    let effect = ShaderEffect {
        lighting: None,
        program: &PROGRAM,
        parameters: vec![vec![]],
        outset: 0.,
    };
    let transforms = [
        Transform2D::translation(8., 8.),
        Transform2D::translation(24., 8.),
        Transform2D::from_array([0., 1., -1., 0., 40., 8.]),
    ];
    for (frame, transform) in transforms.into_iter().enumerate() {
        renderer.begin_shader_effect(
            1,
            1,
            &effect,
            transform,
            (16., 16.),
            &[OpacityScope {
                node_id: 1,
                opacity: 0.5,
            }],
            &[2],
        );
        renderer.begin_node(2, 0, 0);
        renderer.save();
        renderer.transform(transform);
        renderer.fill_path(
            rect(0., 0., 16., 16.),
            Fill::Solid(Color::rgba(1., 1., 1., 1.)),
        );
        renderer.restore();
        renderer.end_node(2);
        renderer.end_shader_effect();
        renderer.request_screenshot_capture(frame as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let pixels = renderer.take_screenshot_capture(frame as u32).unwrap();
        let (red, green) = match frame {
            0 => ((12, 12), (20, 12)),
            1 => ((28, 12), (36, 12)),
            _ => ((36, 12), (36, 20)),
        };
        assert_pixel(&pixels, red.0, red.1, [128, 0, 0, 128]);
        assert_pixel(&pixels, green.0, green.1, [0, 128, 0, 128]);
        assert_pixel(&pixels, if frame == 0 { 28 } else { 12 }, 12, [0, 0, 0, 0]);
        let stats = renderer.take_resource_churn_stats();
        assert_eq!(stats.effect_texture_allocations, u64::from(frame == 0));
        assert_eq!(stats.effect_pipeline_compilations, u64::from(frame == 0));
        assert_eq!(stats.effect_passes, 1);
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn shader_effect_animated_bounds_reuse_storage_without_stretching_or_leaking() {
    use pax_runtime_api::{ShaderEffect, ShaderInput, ShaderPass, ShaderProgram};
    static PROGRAM: ShaderProgram = ShaderProgram {
        label: "animated capture bounds",
        passes: &[
            ShaderPass {
                label: "coarse-source.wgsl",
                source: "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p); }",
                parameters: &[],
                inputs: [ShaderInput::Subtree; 2],
                downsample: 2,
            },
            ShaderPass {
                label: "active-source-and-procedural-bounds.wgsl",
                // The blue band is procedural: spare storage must not expand it.
                // Below it, sample both resolutions and verify local pixel size.
                source: "fn effect(p: vec2<f32>) -> vec4<f32> { if p.y < 4.0 { return vec4<f32>(0.0,0.0,1.0,1.0); } let coarse = sample_input0(p); let full = sample_input1(p); let red = select(0.0, coarse.r, abs(input0_pixel_size().x - parameters.pixel_size) < 0.001); return vec4<f32>(red,full.g,0.0,full.a); }",
                parameters: &[pax_runtime_api::ShaderParameter { name: "pixel_size", ty: pax_runtime_api::ShaderParameterType::Float }],
                inputs: [ShaderInput::Pass(0), ShaderInput::Subtree],
                downsample: 1,
            },
        ],
    };
    for dpr in [1., 2., 3.] {
        let layer = MetalLayer::new();
        let backend = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer(
                layer.0.cast(),
                RenderConfig::new(true, (80. * dpr) as u32, (40. * dpr) as u32, [dpr, dpr]),
            )
        })
        .unwrap();
        let device = backend.device.clone();
        let mut renderer = WgpuRenderer::new(backend);
        renderer.set_viewport(80., 40., [dpr, dpr]);
        let effect = ShaderEffect {
            lighting: None,
            program: &PROGRAM,
            parameters: vec![vec![], vec![pax_runtime_api::ShaderValue::Float(2. / dpr)]],
            outset: 0.,
        };
        for (frame, width) in [40., 42., 38., 44., 40.].into_iter().enumerate() {
            renderer.begin_shader_effect(
                1,
                1,
                &effect,
                Transform2D::translation(8., 8.),
                (16., 16.),
                &[],
                &[2],
            );
            renderer.begin_node(2, 0, 0);
            renderer.fill_path(
                rect(8., 8., width, 16.),
                Fill::Solid(Color::rgba(1., 1., 1., 1.)),
            );
            renderer.end_node(2);
            renderer.end_shader_effect();
            renderer.request_screenshot_capture(frame as u32);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let pixels = renderer.take_screenshot_capture(frame as u32).unwrap();
            for (x, y, color) in [
                (12., 10., [0, 0, 255, 255]),
                (8. + width - 1., 10., [0, 0, 255, 255]),
                (8. + width - 1., 20., [255, 255, 0, 255]),
                (8. + width + 1., 10., [0, 0, 0, 0]),
                (8. + width + 1., 20., [0, 0, 0, 0]),
                (12., 26., [0, 0, 0, 0]),
            ] {
                assert_pixel(&pixels, (x * dpr) as usize, (y * dpr) as usize, color);
            }
            let stats = renderer.take_resource_churn_stats();
            assert_eq!(
                stats.effect_pipeline_compilations,
                if frame == 0 { 2 } else { 0 }
            );
            assert_eq!(
                stats.effect_texture_allocations,
                // The 44px frame at DPR 3 grows past the initial 128px capacity.
                if frame == 0 || (frame == 3 && dpr == 3.) {
                    2
                } else {
                    0
                }
            );
            assert_eq!(stats.effect_source_renders, 1);
            assert_eq!(stats.effect_passes, 2);
        }
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn shader_effect_nested_pixels_and_relative_opacity() {
    use pax_runtime_api::{
        OpacityScope, ShaderEffect, ShaderInput, ShaderParameter, ShaderParameterType, ShaderPass,
        ShaderProgram, ShaderValue,
    };
    static PROGRAM:ShaderProgram=ShaderProgram {label:"user gain",passes:&[ShaderPass {label:"gain.wgsl",source:"fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p) * parameters.gain; }",parameters:&[ShaderParameter {name:"gain",ty:ShaderParameterType::Float}],inputs:[ShaderInput::Subtree;2],downsample:1}]};
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 64, 32, [1., 1.]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    for frame in 0..3 {
        let outer = ShaderEffect {
            lighting: None,
            program: &PROGRAM,
            parameters: vec![vec![ShaderValue::Float(1.)]],
            outset: 0.,
        };
        let inner = ShaderEffect {
            lighting: None,
            program: &PROGRAM,
            parameters: vec![vec![ShaderValue::Float(if frame == 0 { 1. } else { 0.5 })]],
            outset: 0.,
        };
        renderer.begin_shader_effect(
            1,
            3,
            &outer,
            Transform2D::identity(),
            (64., 32.),
            &[OpacityScope {
                node_id: 1,
                opacity: 0.5,
            }],
            &[2],
        );
        renderer.begin_shader_effect(2, 2, &inner, Transform2D::identity(), (64., 32.), &[], &[3]);
        if frame != 1 {
            renderer.begin_node(3, 1, 0);
            renderer.set_node_opacity_scopes(
                3,
                &[OpacityScope {
                    node_id: 3,
                    opacity: 0.5,
                }],
            );
            renderer.draw_image(
                "source",
                frame as u64,
                &Image {
                    rgba: vec![255, 0, 0, if frame == 0 { 255 } else { 128 }],
                    pixel_width: 1,
                    pixel_height: 1,
                },
                Box2D::new(point(8., 8.), point(40., 24.)),
            );
            renderer.end_node(3);
        }
        renderer.end_shader_effect();
        renderer.end_shader_effect();
        renderer.request_screenshot_capture(frame);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let result = renderer.take_screenshot_capture(frame).unwrap();
        let expected = [64, 32, 16][frame as usize];
        let offset = (16 * result.width as usize + 16) * 4;
        for channel in [0, 3] {
            assert!(
                (result.rgba[offset + channel] as i32 - expected).abs() <= 1,
                "frame {frame}: {:?}",
                &result.rgba[offset..offset + 4]
            );
        }
    }
    let stats = renderer.take_resource_churn_stats();
    assert_eq!(
        stats.effect_source_renders, 5,
        "inner source changes only with image version; outer source also changes with inner uniforms"
    );
    assert_eq!(stats.effect_texture_allocations, 2);
    assert_eq!(stats.effect_pipeline_compilations, 1);
    assert_eq!(stats.effect_passes, 6);
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn shader_effect_gaussian_matches_across_tiles() {
    use pax_runtime_api::{
        ShaderEffect, ShaderInput, ShaderParameter, ShaderParameterType as T, ShaderPass,
        ShaderProgram, ShaderValue as V,
    };
    const PARAMETERS: &[ShaderParameter] = &[
        ShaderParameter {
            name: "sigma",
            ty: T::Float,
        },
        ShaderParameter {
            name: "axis",
            ty: T::Vec2,
        },
        ShaderParameter {
            name: "spacing",
            ty: T::Float,
        },
        ShaderParameter {
            name: "enabled",
            ty: T::Uint,
        },
    ];
    const GAUSSIAN: &str = r#"fn effect(p: vec2<f32>) -> vec4<f32> {
    if parameters.enabled == 0u { return vec4<f32>(0.0); }
    let sigma = parameters.sigma;
    if sigma < 0.001 { return sample_input0(p); }
    let step_size = dot(input0_pixel_size(), parameters.axis) * parameters.spacing;
    let n = i32(ceil(3.0 * sigma / step_size));
    var sum = vec4<f32>(0.0);
    var weight_sum = 0.0;
    for (var i = -n; i <= n; i += 1) {
        let offset = f32(i) * step_size;
        let weight = exp(-0.5 * offset * offset / (sigma * sigma));
        sum += sample_input0(p + parameters.axis * offset) * weight;
        weight_sum += weight;
    }
    return sum / weight_sum;
}
"#;
    static PROGRAM: ShaderProgram = ShaderProgram {
        label: "reference blur",
        passes: &[
            ShaderPass {
                label: "gaussian-x",
                source: GAUSSIAN,
                parameters: PARAMETERS,
                inputs: [ShaderInput::Subtree; 2],
                downsample: 1,
            },
            ShaderPass {
                label: "gaussian-y",
                source: GAUSSIAN,
                parameters: PARAMETERS,
                inputs: [ShaderInput::Pass(0); 2],
                downsample: 1,
            },
        ],
    };
    static COARSE: ShaderProgram = ShaderProgram {
        label: "coarse blur",
        passes: &[
            ShaderPass {
                label: "gaussian-x",
                source: GAUSSIAN,
                parameters: PARAMETERS,
                inputs: [ShaderInput::Subtree; 2],
                downsample: 4,
            },
            ShaderPass {
                label: "gaussian-y",
                source: GAUSSIAN,
                parameters: PARAMETERS,
                inputs: [ShaderInput::Pass(0); 2],
                downsample: 4,
            },
        ],
    };
    for (program, spacing) in [(&PROGRAM, 1.0), (&COARSE, 4.0)] {
        for dpr in [1., 2., 3.] {
            for sigma in [0., 2., 8., 48.] {
                let mut frames = Vec::new();
                for (width, origin) in [(62., 0.), (31., 0.), (31., 31.)] {
                    let layer = MetalLayer::new();
                    let backend = pollster::block_on(unsafe {
                        RenderBackend::to_core_animation_layer(
                            layer.0.cast(),
                            RenderConfig::new(
                                true,
                                (width * dpr) as u32,
                                (32. * dpr) as u32,
                                [dpr, dpr],
                            ),
                        )
                    })
                    .unwrap();
                    let device = backend.device.clone();
                    let mut renderer = WgpuRenderer::new(backend);
                    renderer.set_viewport(width, 32., [dpr, dpr]);
                    renderer.transform(Transform2D::translation(-origin, 0.));
                    let effect = ShaderEffect {
                        lighting: None,
                        program,
                        parameters: vec![
                            vec![
                                V::Float(sigma),
                                V::Vec2([1., 0.]),
                                V::Float(spacing),
                                V::Uint(1),
                            ],
                            vec![V::Float(sigma), V::Vec2([0., 1.]), V::Float(1.), V::Uint(1)],
                        ],
                        outset: 145.,
                    };
                    renderer.begin_shader_effect(
                        1,
                        2,
                        &effect,
                        Transform2D::identity(),
                        (62., 32.),
                        &[],
                        &[2],
                    );
                    renderer.begin_node(2, 1, 0);
                    renderer.fill_path(
                        rect(28., 8., 8., 16.),
                        Fill::Solid(Color::rgba(1., 1., 1., 1.)),
                    );
                    renderer.end_node(2);
                    renderer.end_shader_effect();
                    renderer.request_screenshot_capture(1);
                    renderer.flush();
                    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                    frames.push(renderer.take_screenshot_capture(1).unwrap());
                }
                if program.label == "reference blur" {
                    let response = |pixel: i32, low: f32, high: f32| {
                        if sigma == 0.0 {
                            return if pixel >= (low * dpr) as i32 && pixel < (high * dpr) as i32 {
                                1.0
                            } else {
                                0.0
                            };
                        }
                        let n = (3.0 * sigma * dpr).ceil() as i32;
                        let mut total = 0.0f64;
                        let mut covered = 0.0f64;
                        for i in -n..=n {
                            let w = (-0.5 * (i as f64 / (sigma * dpr) as f64).powi(2)).exp();
                            total += w;
                            if pixel + i >= (low * dpr) as i32 && pixel + i < (high * dpr) as i32 {
                                covered += w;
                            }
                        }
                        covered / total
                    };
                    for x in [26., 30., 34., 38.] {
                        for y in [8., 16., 24.] {
                            let px = (x * dpr) as usize;
                            let py = (y * dpr) as usize;
                            let expected =
                                response(px as i32, 28., 36.) * response(py as i32, 8., 24.) * 255.;
                            let actual =
                                frames[0].rgba[(py * frames[0].width as usize + px) * 4 + 3] as f64;
                            assert!((actual-expected).abs()<=2.0,"Gaussian CPU reference: sigma={sigma} dpr={dpr}, ({x},{y}): {actual} vs {expected}");
                        }
                    }
                }
                for tile in 0..2 {
                    for y in 0..frames[tile + 1].height as usize {
                        for x in 0..frames[tile + 1].width as usize {
                            let a = (y * frames[0].width as usize
                                + x
                                + tile * frames[tile + 1].width as usize)
                                * 4;
                            let b = (y * frames[tile + 1].width as usize + x) * 4;
                            for channel in 0..4 {
                                assert!(
                                    (frames[0].rgba[a + channel] as i32
                                        - frames[tile + 1].rgba[b + channel] as i32)
                                        .abs()
                                        <= 1,
                                    "program={} sigma={sigma} dpr={dpr} tile={tile} pixel={x},{y}: {} vs {}", program.label,frames[0].rgba[a+channel],frames[tile+1].rgba[b+channel]
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn shader_effect_output_obeys_stencil_and_alpha() {
    use pax_runtime_api::{ShaderEffect, ShaderInput, ShaderPass, ShaderProgram};
    static PROGRAM: ShaderProgram = ShaderProgram {
        label: "identity",
        passes: &[ShaderPass {
            label: "identity.wgsl",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> {return sample_input0(p);}",
            parameters: &[],
            inputs: [ShaderInput::Subtree; 2],
            downsample: 1,
        }],
    };
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 64, 32, [1., 1.]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    renderer.begin_node(9, 9, 0);
    renderer.save();
    let mut path = Path::builder();
    path.begin(point(0., 0.));
    path.line_to(point(64., 0.));
    path.line_to(point(0., 32.));
    path.end(true);
    renderer.clip(path.build());
    renderer.clip_alpha(
        vec![crate::AlphaMaskPaint {
            path: rect(0., 0., 64., 32.),
            transform: Transform2D::identity(),
            fill: Fill::Solid(Color::rgba(1., 1., 1., 0.5)),
            opacity: 1.,
            composition: None,
        }],
        0.,
    );
    renderer.end_node(9);
    renderer.begin_shader_effect(
        1,
        2,
        &ShaderEffect {
            lighting: None,
            program: &PROGRAM,
            parameters: vec![vec![]],
            outset: 0.,
        },
        Transform2D::identity(),
        (64., 32.),
        &[],
        &[2],
    );
    renderer.begin_node(2, 1, 0);
    renderer.fill_path(
        rect(0., 0., 64., 32.),
        Fill::Solid(Color::rgba(1., 0., 0., 1.)),
    );
    renderer.end_node(2);
    renderer.end_shader_effect();
    renderer.restore();
    renderer.request_screenshot_capture(1);
    renderer.flush();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let frame = renderer.take_screenshot_capture(1).unwrap();
    assert_pixel(&frame, 8, 8, [128, 0, 0, 128]);
    assert_pixel(&frame, 48, 24, [0, 0, 0, 0]);
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn strip_light_has_a_continuous_rotatable_band_and_zero_length_matches_point() {
    use crate::{LightShape, Material, SceneLight, SceneLighting};
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 128, 128, [1.0, 1.0]),
        )
    })
    .expect("Metal backend");
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    let mut lighting = SceneLighting {
        active: true,
        ambient_intensity: 0.0,
        lights: vec![SceneLight {
            shape: LightShape::Strip,
            half_extent: [40.0, 0.0, 0.0],
            position: [64.0, 64.0, 16.0],
            direction: [0.0, 0.0, -1.0],
            color: Color::rgba(1.0, 1.0, 1.0, 1.0),
            intensity: 1.0,
            radius: 100.0,
        }],
        ..Default::default()
    };
    renderer.set_scene_lighting(lighting.clone());
    renderer.begin_node(1, 1, 1);
    renderer.fill_path_with_material_and_opacity(
        rect(0.0, 0.0, 128.0, 128.0),
        Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 1.0)),
        Material::custom(0.0, 1.0, 0.0, 0.5, Color::rgba(0.0, 0.0, 0.0, 1.0), 0.0),
        1.0,
    );
    renderer.end_node(1);
    let capture = |renderer: &mut WgpuRenderer, id| {
        renderer.request_screenshot_capture(id);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        renderer.take_screenshot_capture(id).unwrap()
    };
    let horizontal = capture(&mut renderer, 1);
    let red = |frame: &CapturedFrame, x: usize, y: usize| {
        frame.rgba[(y * frame.width as usize + x) * 4] as i32
    };
    let center = red(&horizontal, 64, 64);
    for x in 32..96 {
        assert!(
            (red(&horizontal, x, 64) - center).abs() <= 1,
            "no point-light scalloping"
        );
    }
    assert!(
        center > red(&horizontal, 64, 104) + 50,
        "finite transverse falloff"
    );
    assert!(
        center > red(&horizontal, 4, 64) + 30,
        "finite endpoint falloff"
    );

    lighting.lights[0].half_extent = [0.0, 40.0, 0.0];
    assert!(renderer.set_scene_lighting(lighting.clone()));
    let vertical = capture(&mut renderer, 2);
    assert!((red(&vertical, 64, 32) - center).abs() <= 1);
    assert!(red(&vertical, 64, 32) > red(&vertical, 32, 64) + 30);

    lighting.lights[0].half_extent = [0.0; 3];
    renderer.set_scene_lighting(lighting.clone());
    let collapsed = capture(&mut renderer, 3);
    lighting.lights[0].shape = LightShape::Point;
    renderer.set_scene_lighting(lighting);
    let point = capture(&mut renderer, 4);
    assert_eq!(collapsed.rgba, point.rgba);
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn transparent_vectors_skip_relighting_and_reveal_with_current_light() {
    use crate::{LightShape, Material, SceneLight, SceneLighting};
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 32, 32, [1.; 2]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    let mut lighting = SceneLighting {
        active: true,
        ambient_intensity: 0.,
        lights: vec![SceneLight {
            shape: LightShape::Directional,
            half_extent: [0.; 3],
            position: [0., 0., 10.],
            direction: [0., 0., -1.],
            color: Color::rgba(1., 0., 0., 1.),
            intensity: 1.,
            radius: 100.,
        }],
        ..Default::default()
    };
    renderer.set_scene_lighting(lighting.clone());
    let record = |renderer: &mut WgpuRenderer<'_>, alpha, opacity| {
        renderer.begin_node(1, 0, 1);
        renderer.fill_path_with_material_and_opacity(
            rect(0., 0., 32., 32.),
            Fill::Solid(Color::rgba(1., 1., 1., alpha)),
            Material::custom(0., 1., 0., 0.5, Color::rgba(0., 0., 0., 1.), 0.),
            opacity,
        );
        renderer.end_node(1);
    };
    let capture = |renderer: &mut WgpuRenderer<'_>, id| {
        renderer.request_screenshot_capture(id);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        renderer.take_screenshot_capture(id).unwrap()
    };
    for (index, (alpha, opacity)) in [(0., 1.), (1., 0.)].into_iter().enumerate() {
        record(&mut renderer, alpha, opacity);
        let transparent = capture(&mut renderer, index as u32 * 3);
        assert_pixel(&transparent, 16, 16, [0, 0, 0, 0]);
        renderer.take_resource_churn_stats();
        lighting.lights[0].color = Color::rgba(0., 0., 1., 1.);
        assert!(!renderer.set_scene_lighting(lighting.clone()));
        renderer.flush_deferred();
        assert!(renderer.take_pending_command_buffers().is_empty());
        record(&mut renderer, 1., 1.);
        let visible = capture(&mut renderer, index as u32 * 3 + 1);
        assert_pixel(&visible, 16, 16, [0, 0, 255, 255]);
        assert_eq!(
            renderer
                .take_resource_churn_stats()
                .vector_geometry_rebuilds,
            0
        );
        lighting.lights[0].color = Color::rgba(1., 0., 0., 1.);
        assert!(renderer.set_scene_lighting(lighting.clone()));
        assert_pixel(
            &capture(&mut renderer, index as u32 * 3 + 2),
            16,
            16,
            [255, 0, 0, 255],
        );
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn lighting_changes_preserve_unrelated_captures_and_geometry() {
    use crate::{LightShape, Material, SceneLight, SceneLighting};
    use pax_runtime_api::OpacityScope;
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 64, 32, [1.0, 1.0]),
        )
    })
    .expect("Metal backend");
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    let mut lighting = SceneLighting {
        active: true,
        ambient_intensity: 0.0,
        lights: vec![SceneLight {
            shape: LightShape::Directional,
            half_extent: [0.0; 3],
            position: [0.0, 0.0, 10.0],
            direction: [0.0, 0.0, -1.0],
            color: Color::rgba(1.0, 0.0, 0.0, 1.0),
            intensity: 1.0,
            radius: 100.0,
        }],
        ..Default::default()
    };
    assert!(!renderer.set_scene_lighting(lighting.clone()), "empty tile");
    for (id, mask, material) in [
        (
            1,
            1,
            Material::custom(0.0, 1.0, 0.0, 0.5, Color::rgba(0.0, 0.0, 0.0, 1.0), 0.0),
        ),
        (2, 0, Material::matte()),
        (3, 1, Material::unlit()),
    ] {
        renderer.begin_node(id, id as i32, mask);
        renderer.set_node_opacity_scopes(
            id,
            &[OpacityScope {
                node_id: 100 + id,
                opacity: 0.5,
            }],
        );
        renderer.fill_path_with_material_and_opacity(
            rect((id - 1) as f32 * 16.0, 0.0, 16.0, 32.0),
            Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 1.0)),
            material,
            1.0,
        );
        renderer.end_node(id);
    }
    // An unrelated detached mask source must keep its composed pixels, too.
    renderer.begin_node(10, 10, 0);
    renderer.save();
    renderer.begin_alpha_source(Transform2D::identity(), 0.0);
    renderer.begin_node(11, 0, 0);
    renderer.fill_path(
        rect(48.0, 0.0, 16.0, 32.0),
        Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 1.0)),
    );
    renderer.end_node(11);
    renderer.end_alpha_source();
    renderer.fill_path(
        rect(48.0, 0.0, 16.0, 32.0),
        Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 1.0)),
    );
    renderer.restore();
    renderer.end_node(10);
    renderer.request_screenshot_capture(0);
    renderer.flush();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let first = renderer.take_screenshot_capture(0).unwrap();
    let stats = renderer.take_resource_churn_stats();
    assert_eq!(stats.opacity_group_renders, 3);
    assert_eq!(stats.alpha_source_renders, 1);

    lighting.lights[0].color = Color::rgba(0.0, 0.0, 1.0, 1.0);
    assert!(renderer.set_scene_lighting(lighting.clone()));
    renderer.request_screenshot_capture(1);
    renderer.flush();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let second = renderer.take_screenshot_capture(1).unwrap();
    assert_ne!(
        &first.rgba[(16 * 64 + 8) * 4..(16 * 64 + 8) * 4 + 4],
        &second.rgba[(16 * 64 + 8) * 4..(16 * 64 + 8) * 4 + 4]
    );
    for x in [24, 40, 56] {
        assert_eq!(
            &first.rgba[(16 * 64 + x) * 4..(16 * 64 + x) * 4 + 4],
            &second.rgba[(16 * 64 + x) * 4..(16 * 64 + x) * 4 + 4]
        );
    }
    let stats = renderer.take_resource_churn_stats();
    assert_eq!(stats.opacity_group_renders, 1);
    assert!(stats.opacity_group_cache_hits >= 2);
    assert_eq!(stats.alpha_source_renders, 0);
    assert_eq!(stats.vector_geometry_rebuilds, 0);
    assert_eq!(stats.vector_resource_updates, 0);

    renderer.remove_node(1);
    renderer.flush();
    renderer.take_resource_churn_stats();
    lighting.lights[0].intensity = 0.25;
    assert!(
        !renderer.set_scene_lighting(lighting.clone()),
        "unlit and excluded draws remain"
    );
    renderer.flush_deferred();
    assert!(renderer.take_pending_command_buffers().is_empty());

    // A detached source is a dependency even when the visible consumer is unlit.
    renderer.begin_node(11, 0, 1);
    renderer.fill_path_with_material_and_opacity(
        rect(48.0, 0.0, 16.0, 32.0),
        Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 1.0)),
        Material::matte(),
        1.0,
    );
    renderer.end_node(11);
    renderer.flush();
    renderer.take_resource_churn_stats();
    let observations = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let sink = observations.clone();
    renderer.set_render_work_observer(Some(std::rc::Rc::new(move |sample| {
        sink.borrow_mut().push(sample);
    })));
    lighting.lights[0].intensity = 0.5;
    assert!(renderer.set_scene_lighting(lighting));
    renderer.flush();
    assert_eq!(renderer.take_resource_churn_stats().alpha_source_renders, 1);
    assert!(observations.borrow().iter().any(|sample| {
        sample.node == Some(11) && sample.operation == "lighting detached source recipient"
    }));
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn lighting_changes_invalidate_only_affected_shader_sources() {
    use crate::{LightShape, Material, SceneLight, SceneLighting};
    use pax_runtime_api::{ShaderEffect, ShaderInput, ShaderPass, ShaderProgram};
    static PROGRAM: ShaderProgram = ShaderProgram {
        label: "lighting identity",
        passes: &[ShaderPass {
            label: "lighting-identity.wgsl",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p); }",
            parameters: &[],
            inputs: [ShaderInput::Subtree; 2],
            downsample: 1,
        }],
    };
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 48, 32, [1.0, 1.0]),
        )
    })
    .expect("Metal backend");
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    let mut lighting = SceneLighting {
        active: true,
        ambient_intensity: 0.0,
        lights: vec![SceneLight {
            shape: LightShape::Directional,
            half_extent: [0.0; 3],
            position: [0.0, 0.0, 10.0],
            direction: [0.0, 0.0, -1.0],
            color: Color::rgba(1.0, 0.0, 0.0, 1.0),
            intensity: 1.0,
            radius: 100.0,
        }],
        ..Default::default()
    };
    renderer.set_scene_lighting(lighting.clone());
    for (id, mask, material) in [
        (
            1,
            1,
            Material::custom(0.0, 1.0, 0.0, 0.5, Color::rgba(0.0, 0.0, 0.0, 1.0), 0.0),
        ),
        (2, 0, Material::default()),
        (3, 1, Material::unlit()),
    ] {
        renderer.begin_shader_effect(
            100 + id,
            id as i32,
            &ShaderEffect {
                lighting: None,
                program: &PROGRAM,
                parameters: vec![vec![]],
                outset: 0.0,
            },
            Transform2D::identity(),
            (48.0, 32.0),
            &[],
            &[id],
        );
        renderer.begin_node(id, id as i32, mask);
        renderer.fill_path_with_material_and_opacity(
            rect((id - 1) as f32 * 16.0, 0.0, 16.0, 32.0),
            Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 1.0)),
            material,
            1.0,
        );
        renderer.end_node(id);
        renderer.end_shader_effect();
    }
    renderer.request_screenshot_capture(0);
    renderer.flush();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let before = renderer.take_screenshot_capture(0).unwrap();
    assert_eq!(
        renderer.take_resource_churn_stats().effect_source_renders,
        3
    );
    let observations = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let sink = observations.clone();
    renderer.set_render_work_observer(Some(std::rc::Rc::new(move |sample| {
        sink.borrow_mut().push(sample);
    })));
    lighting.lights[0].color = Color::rgba(0.0, 0.0, 1.0, 1.0);
    assert!(renderer.set_scene_lighting(lighting));
    renderer.request_screenshot_capture(1);
    renderer.flush();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let after = renderer.take_screenshot_capture(1).unwrap();
    assert_pixel(&before, 8, 16, [255, 0, 0, 255]);
    assert_pixel(&after, 8, 16, [0, 0, 255, 255]);
    for x in [24, 40] {
        assert_pixel(&before, x, 16, [255, 255, 255, 255]);
        assert_pixel(&after, x, 16, [255, 255, 255, 255]);
    }
    let stats = renderer.take_resource_churn_stats();
    assert_eq!(stats.effect_source_renders, 1);
    assert_eq!(stats.effect_source_cache_hits, 2);
    assert_eq!(stats.effect_passes, 1);
    assert_eq!(stats.effect_pipeline_compilations, 0);
    assert_eq!(stats.effect_texture_allocations, 0);
    assert_eq!(stats.vector_geometry_rebuilds, 0);
    assert_eq!(stats.vector_resource_updates, 0);
    let count = |node, operation| {
        observations
            .borrow()
            .iter()
            .filter(|sample| sample.node == node && sample.operation == operation)
            .map(|sample| sample.count)
            .sum::<u64>()
    };
    assert_eq!(count(None, "lighting surface invalidation"), 1);
    assert_eq!(count(None, "lighting direct values changed"), 1);
    assert_eq!(count(Some(1), "lighting recipient"), 1);
    // Shader children remain ordinary retained nodes; only alpha-mask sources
    // are detached from the runtime's visible tree.
    assert_eq!(count(Some(1), "lighting detached source recipient"), 0);
    assert_eq!(count(Some(2), "lighting recipient"), 0);
    assert_eq!(count(Some(3), "lighting recipient"), 0);
    assert_eq!(count(Some(101), "effect source raster"), 1);
    assert_eq!(count(Some(102), "effect source reuse"), 1);
    assert_eq!(count(Some(103), "effect source reuse"), 1);
    assert_eq!(count(Some(101), "effect passes"), 1);
    let len = observations.borrow().len();
    renderer.set_render_work_observer(None);
    renderer.clear();
    renderer.flush();
    assert_eq!(observations.borrow().len(), len);
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn startup_alpha_source_empty_and_first_capture_pixels() {
    use crate::{DrawRange, Material, Stroke, StrokeCap, StrokeJoin};
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 32, 32, [1.0, 1.0]),
        )
    })
    .expect("Metal backend");
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    renderer.set_viewport(32.0, 32.0, [1.0, 1.0]);
    for (frame_id, mode) in [0, 1, 2, 0].into_iter().enumerate() {
        renderer.begin_node(10, 0, 0);
        renderer.save();
        renderer.begin_alpha_source(Transform2D::identity(), 0.0);
        if mode != 0 {
            renderer.begin_node(11, 0, 0);
            let mut path = Path::builder();
            path.begin(point(4.0, 16.0));
            path.line_to(point(28.0, 16.0));
            path.end(false);
            renderer.stroke_path_with_draw_range_and_material_and_opacity(
                path.build(),
                Stroke {
                    fill: Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 1.0)),
                    weight: 8.0,
                    cap: StrokeCap::Butt,
                    join: StrokeJoin::Round,
                },
                Material::default(),
                1.0,
                DrawRange::enabled(0.0, if mode == 1 { 0.0 } else { 1.0 }),
            );
            renderer.end_node(11);
        }
        renderer.end_alpha_source();
        renderer.end_node(10);
        renderer.begin_node(20, 1, 0);
        renderer.fill_path(
            rect(0.0, 0.0, 32.0, 32.0),
            Fill::Mesh {
                rows: (0..2)
                    .map(|y| {
                        (0..2)
                            .map(|x| ([x as f32, y as f32], Color::rgba(1.0, 0.0, 0.0, 1.0)))
                            .collect()
                    })
                    .collect(),
                pos: point(0.0, 0.0),
                main_axis: Vector2D::new(32.0, 0.0),
                off_axis: Vector2D::new(0.0, 32.0),
            },
        );
        renderer.end_node(20);
        renderer.begin_node(10, 0, 0);
        renderer.restore();
        renderer.end_node(10);
        renderer.request_screenshot_capture(frame_id as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let frame = renderer.take_screenshot_capture(frame_id as u32).unwrap();
        assert_pixel(
            &frame,
            16,
            16,
            if mode == 2 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 0, 0]
            },
        );
        assert_pixel(&frame, 16, 2, [0, 0, 0, 0]);
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn empty_alpha_sources_skip_working_storage_and_reenter_padded_domain() {
    for scale in [1.0, 2.0] {
        let layer = MetalLayer::new();
        let backend = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer(
                layer.0.cast(),
                RenderConfig::new(
                    true,
                    (64.0 * scale) as u32,
                    (32.0 * scale) as u32,
                    [scale; 2],
                ),
            )
        })
        .unwrap();
        let device = backend.device.clone();
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let mut renderer = WgpuRenderer::new(backend);
        renderer.set_viewport(64.0, 32.0, [scale; 2]);
        for (frame_id, x) in [-80.0, -80.0, 20.0, 20.0, -80.0, -8.0, -80.0]
            .into_iter()
            .enumerate()
        {
            renderer.begin_node(1, 0, 0);
            renderer.save();
            renderer.begin_alpha_source(Transform2D::translation(x, 0.0), 4.0);
            renderer.begin_node(2, 0, 0);
            renderer.save();
            renderer.clip(rect(-1.0, 0.0, 8.0, 32.0));
            renderer.fill_path(
                rect(0.0, 4.0, 6.0, 24.0),
                Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 1.0)),
            );
            renderer.restore();
            renderer.end_node(2);
            renderer.end_alpha_source();
            renderer.fill_path(
                rect(0.0, 0.0, 64.0, 32.0),
                Fill::Solid(Color::rgba(1.0, 0.0, 0.0, 1.0)),
            );
            renderer.restore();
            renderer.end_node(1);
            renderer.request_screenshot_capture(frame_id as u32);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let frame = renderer.take_screenshot_capture(frame_id as u32).unwrap();
            let stats = renderer.take_resource_churn_stats();
            if x == -80.0 {
                assert_eq!(renderer.alpha_source_resource_counts().2, 0);
                assert!(!renderer.alpha_source_has_working_storage());
                assert_eq!(stats.alpha_source_renders, 0);
                assert!(frame.rgba.chunks_exact(4).all(|p| p == [0, 0, 0, 0]));
            } else {
                assert!(renderer.alpha_source_has_working_storage());
                let pixel_x = if x < 0.0 { 0 } else { (23.0 * scale) as usize };
                let alpha =
                    frame.rgba[((16.0 * scale) as usize * frame.width as usize + pixel_x) * 4 + 3];
                assert!(
                    alpha > 5,
                    "source at {x} must contribute at DPR {scale}: {alpha}"
                );
                if frame_id == 3 {
                    assert_eq!(stats.alpha_source_renders, 0);
                    assert!(stats.alpha_source_cache_hits > 0);
                }
            }
        }
        assert!(pollster::block_on(scope.pop()).is_none());
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn empty_alpha_source_at_surface_limit_fails_closed_without_capture() {
    let layer = MetalLayer::new();
    let mut backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 32, 32, [1.0; 2]),
        )
    })
    .unwrap();
    // Model a surface at the device limit without allocating a maximum-size texture.
    backend.max_surface_dimension = 32;
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    renderer.begin_node(1, 0, 0);
    renderer.save();
    renderer.begin_alpha_source(Transform2D::identity(), 0.0);
    renderer.end_alpha_source();
    renderer.fill_path(
        rect(0.0, 0.0, 32.0, 32.0),
        Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 1.0)),
    );
    renderer.restore();
    renderer.end_node(1);
    renderer.request_screenshot_capture(0);
    renderer.flush();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let frame = renderer.take_screenshot_capture(0).unwrap();
    assert!(frame.rgba.chunks_exact(4).all(|p| p == [0, 0, 0, 0]));
    assert!(!renderer.alpha_source_has_working_storage());
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn empty_parent_alpha_masks_remain_transparent_to_nested_sources() {
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 32, 32, [1.0; 2]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    renderer.set_viewport(32.0, 32.0, [1.0; 2]);
    for (frame_id, visible) in [false, true, false, true].into_iter().enumerate() {
        renderer.begin_node(1, 0, 0);
        renderer.save();
        renderer.begin_alpha_source(Transform2D::identity(), 0.0);
        if visible {
            renderer.begin_node(2, 0, 0);
            renderer.fill_path(
                rect(0.0, 0.0, 32.0, 32.0),
                Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 1.0)),
            );
            renderer.end_node(2);
        }
        renderer.end_alpha_source();
        renderer.end_node(1);
        renderer.begin_node(10, 1, 0);
        renderer.save();
        renderer.begin_alpha_source(Transform2D::identity(), 0.0);
        renderer.begin_node(11, 0, 0);
        renderer.fill_path(
            rect(8.0, 8.0, 16.0, 16.0),
            Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 1.0)),
        );
        renderer.end_node(11);
        renderer.end_alpha_source();
        renderer.fill_path(
            rect(0.0, 0.0, 32.0, 32.0),
            Fill::Solid(Color::rgba(1.0, 0.0, 0.0, 1.0)),
        );
        renderer.restore();
        renderer.end_node(10);
        renderer.begin_node(1, 0, 0);
        renderer.restore();
        renderer.end_node(1);
        renderer.request_screenshot_capture(frame_id as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let frame = renderer.take_screenshot_capture(frame_id as u32).unwrap();
        assert_pixel(
            &frame,
            16,
            16,
            if visible { [255, 0, 0, 255] } else { [0; 4] },
        );
        assert_pixel(&frame, 2, 2, [0; 4]);
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
#[cfg(feature = "3d")]
fn intersecting_spatial_planes_preserve_transparency_clips_and_retained_updates() {
    check_intersecting_spatial_planes(false);
}

#[test]
#[ignore = "requires a macOS Metal device"]
#[cfg(feature = "3d")]
fn spatial_screenshot_mirror_preserves_intersection_clip_order() {
    check_intersecting_spatial_planes(true);
}

#[cfg(feature = "3d")]
fn check_intersecting_spatial_planes(mirror: bool) {
    use pax_runtime_api::DepthPlane;
    let layer = MetalLayer::new();
    let mut backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 64, 32, [1.0, 1.0]),
        )
    })
    .expect("Metal backend");
    if mirror {
        backend.surface_config.usage.remove(TextureUsages::COPY_SRC);
    }
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    renderer.set_viewport(64.0, 32.0, [1.0, 1.0]);
    for (frame, coefficients) in [[1.0, 0.0, -32.0], [-1.0, 0.0, 32.0], [0.0, 0.0, 100.0]]
        .into_iter()
        .enumerate()
    {
        // Frame-like clip owners end before the children draw. On subsequent frames
        // only the moving child is recorded; the other child keeps its retained clip.
        renderer.begin_node(100, 0, 0);
        renderer.save();
        let mut clip = Path::builder();
        if frame == 2 {
            renderer.transform(Transform2D::new(-1.0, 0.0, 0.0, 1.0, 64.0, 0.0));
        }
        clip.begin(point(0.0, 4.0));
        clip.line_to(point(64.0, 4.0));
        clip.line_to(point(60.0, 28.0));
        clip.line_to(point(4.0, 28.0));
        clip.close();
        renderer.clip(clip.build());
        renderer.end_node(100);
        if frame == 2 {
            renderer.transform(Transform2D::new(-1.0, 0.0, 0.0, 1.0, 64.0, 0.0));
        }
        for (id, color) in [
            (1, Color::rgba(1.0, 0.0, 0.0, 0.5)),
            (2, Color::rgba(0.0, 0.0, 1.0, 0.5)),
        ] {
            if frame == 1 && id == 2 {
                continue;
            }
            renderer.begin_node(id, id as i32, 0);
            renderer.save();
            if frame > 0 {
                renderer.transform(Transform2D::new(-1.0, 0.0, 0.0, 1.0, 64.0, 0.0));
            }
            if id == 1 {
                renderer.fill_path(rect(0.0, 0.0, 64.0, 32.0), Fill::Solid(color));
            } else {
                renderer.draw_image_with_opacity(
                    "blue-plane",
                    0,
                    &Image {
                        rgba: vec![0, 0, 255, 255],
                        pixel_width: 1,
                        pixel_height: 1,
                    },
                    Box2D::new(point(0.0, 0.0), point(64.0, 32.0)),
                    0.5,
                );
            }
            renderer.restore();
            renderer.end_node(id);
        }
        renderer.restore();
        renderer.set_node_depth_plane(
            1,
            Some(DepthPlane {
                presentation_layer: 0,
                coefficients,
                backface: false,
            }),
        );
        renderer.request_screenshot_capture(frame as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let pixels = renderer.take_screenshot_capture(frame as u32).unwrap();
        for x in [8, 24, 40, 56] {
            let red_front = coefficients[0] * (x as f64 + 0.5) + coefficients[2] > 0.0;
            // Screenshot data is premultiplied; intersecting translucent surfaces
            // must change color order within one draw, retaining 75% total coverage.
            assert_pixel(
                &pixels,
                x,
                16,
                if red_front {
                    [128, 0, 64, 191]
                } else {
                    [64, 0, 128, 191]
                },
            );
        }
        assert_pixel(&pixels, 16, 1, [0, 0, 0, 0]);
    }
    let stats = renderer.take_resource_churn_stats();
    assert_eq!(stats.vector_geometry_rebuilds, 1);
}

#[test]
#[ignore = "requires a macOS Metal device"]
#[cfg(feature = "3d")]
fn disjoint_spatial_surfaces_share_clips_without_replaying_the_entire_scene() {
    use pax_runtime_api::DepthPlane;
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 128, 96, [1.0, 1.0]),
        )
    })
    .expect("Metal backend");
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    renderer.set_viewport(128.0, 96.0, [1.0, 1.0]);
    renderer.begin_node(1, 0, 0);
    renderer.fill_path(
        rect(0.0, 0.0, 128.0, 96.0),
        Fill::Solid(Color::rgba(0.0, 0.0, 1.0, 1.0)),
    );
    renderer.end_node(1);
    renderer.set_node_depth_plane(
        1,
        Some(DepthPlane {
            presentation_layer: 0,
            coefficients: [0.0, 0.0, -100.0],
            backface: false,
        }),
    );
    for i in 0..8_u32 {
        let x = 8.0 + (i % 4) as f32 * 32.0;
        let y = 12.0 + (i / 4) as f32 * 48.0;
        renderer.begin_node(i + 2, i as i32 + 1, 0);
        renderer.fill_path(
            rect(x, y, 8.0, 8.0),
            Fill::Solid(Color::rgba(1.0, 0.0, 0.0, 0.5)),
        );
        renderer.end_node(i + 2);
        let a = (i as f64 * 0.77).cos();
        let b = (i as f64 * 0.77).sin();
        renderer.set_node_depth_plane(
            i + 2,
            Some(DepthPlane {
                presentation_layer: 0,
                coefficients: [a, b, 30.0 - a * x as f64 - b * y as f64],
                backface: false,
            }),
        );
    }
    // Empty clip owners still participate in clipping, but never in paint order.
    for i in 20..40 {
        renderer.begin_node(i, i as i32, 0);
        renderer.end_node(i);
        renderer.set_node_depth_plane(
            i,
            Some(DepthPlane {
                presentation_layer: 0,
                coefficients: [i as f64, -(i as f64), 13.0],
                backface: false,
            }),
        );
    }
    renderer.request_screenshot_capture(0);
    renderer.flush();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let pixels = renderer.take_screenshot_capture(0).unwrap();
    for i in 0..8 {
        assert_pixel(
            &pixels,
            12 + (i % 4) * 32,
            16 + (i / 4) * 48,
            [128, 0, 128, 255],
        );
    }
    assert_pixel(&pixels, 4, 4, [0, 0, 255, 255]);
    let stats = renderer.take_resource_churn_stats();
    assert!(
        stats.retained_draws < 200,
        "{} retained draws",
        stats.retained_draws
    );
}

#[test]
#[ignore = "requires a macOS Metal device"]
#[cfg(feature = "3d")]
fn repeated_local_intersections_bound_scene_replays() {
    use pax_runtime_api::DepthPlane;
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 256, 128, [1.0, 1.0]),
        )
    })
    .expect("Metal backend");
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    renderer.set_viewport(256.0, 128.0, [1.0, 1.0]);
    renderer.begin_node(1, 0, 0);
    renderer.fill_path(
        rect(0.0, 0.0, 256.0, 128.0),
        Fill::Solid(Color::rgba(0.0, 0.0, 0.0, 1.0)),
    );
    renderer.end_node(1);
    renderer.set_node_depth_plane(
        1,
        Some(DepthPlane {
            presentation_layer: 0,
            coefficients: [0.0, 0.0, -1000.0],
            backface: false,
        }),
    );
    // Eight independent intersections: each contains two translucent surfaces.
    // Their equality lines must not split all the other solids' draw regions.
    for i in 0..8u32 {
        let x = (i % 4) as f32 * 64.0 + 12.0;
        let y = (i / 4) as f32 * 64.0 + 12.0;
        for side in 0..2u32 {
            let id = 2 + i * 2 + side;
            renderer.begin_node(id, id as i32, 0);
            renderer.fill_path(
                rect(x, y, 40.0, 40.0),
                Fill::Solid(if side == 0 {
                    Color::rgba(1.0, 0.0, 0.0, 0.5)
                } else {
                    Color::rgba(0.0, 0.0, 1.0, 0.5)
                }),
            );
            renderer.end_node(id);
        }
    }
    let mut max_draws = 0;
    for frame in 0..120u32 {
        for i in 0..8u32 {
            let x = (i % 4) as f64 * 64.0 + 32.0;
            let y = (i / 4) as f64 * 64.0 + 32.0;
            let angle = i as f64 * 0.37 + frame as f64 * 0.015;
            let (b, a) = angle.sin_cos();
            renderer.set_node_depth_plane(
                2 + i * 2,
                Some(DepthPlane {
                    presentation_layer: 0,
                    coefficients: [a, b, -a * x - b * y],
                    backface: false,
                }),
            );
            renderer.set_node_depth_plane(3 + i * 2, Some(DepthPlane::default()));
        }
        renderer.request_screenshot_capture(frame);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let pixels = renderer.take_screenshot_capture(frame).unwrap();
        for i in 0..8u32 {
            let x = i % 4 * 64 + 32;
            let y = i / 4 * 64 + 32;
            let angle = i as f64 * 0.37 + frame as f64 * 0.015;
            for dx in [-12i32, 12] {
                let px = (x as i32 + dx) as u32;
                let delta = angle.cos() * (dx as f64 + 0.5) + angle.sin() * 0.5;
                if delta.abs() > 1.0 {
                    assert_pixel(
                        &pixels,
                        px as usize,
                        y as usize,
                        if delta > 0.0 {
                            [128, 0, 64, 255]
                        } else {
                            [64, 0, 128, 255]
                        },
                    );
                }
            }
        }
        assert_pixel(&pixels, 2, 2, [0, 0, 0, 255]);
        let stats = renderer.take_resource_churn_stats();
        max_draws = max_draws.max(stats.retained_draws);
        assert!(
            stats.retained_draws <= 80,
            "frame {frame}: {} draws for 17 nodes",
            stats.retained_draws
        );
    }
    eprintln!("120 intersection frames: maximum {max_draws} retained draws for 17 nodes");
}

#[test]
#[ignore = "requires a macOS Metal device"]
#[cfg(feature = "3d")]
fn spatial_group_opacity_and_backface_reuse_paint_without_stale_captures() {
    use pax_runtime_api::{DepthPlane, OpacityScope};
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 64, 32, [1.0, 1.0]),
        )
    })
    .expect("Metal backend");
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    renderer.set_viewport(64.0, 32.0, [1.0, 1.0]);
    for (id, color) in [
        (1, Color::rgba(1.0, 0.0, 0.0, 1.0)),
        (2, Color::rgba(0.0, 0.0, 1.0, 1.0)),
        (3, Color::rgba(0.0, 1.0, 0.0, 1.0)),
    ] {
        renderer.begin_node(id, id as i32, 0);
        renderer.fill_path(rect(0.0, 0.0, 64.0, 32.0), Fill::Solid(color));
        renderer.end_node(id);
        if id < 3 {
            renderer.set_node_opacity_scopes(
                id,
                &[OpacityScope {
                    node_id: 10,
                    opacity: 0.5,
                }],
            );
        }
    }
    for (frame, (slope, backface)) in [(1.0, false), (-1.0, false), (-1.0, true)]
        .into_iter()
        .enumerate()
    {
        for id in [1, 2] {
            renderer.set_node_depth_plane(
                id,
                Some(DepthPlane {
                    presentation_layer: 0,
                    coefficients: [slope, 0.0, -32.0 * slope],
                    backface,
                }),
            );
        }
        renderer.request_screenshot_capture(frame as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let pixels = renderer.take_screenshot_capture(frame as u32).unwrap();
        for x in 0..64 {
            let group_front = slope * (x as f64 + 0.5 - 32.0) > 0.0;
            assert_pixel(
                &pixels,
                x,
                16,
                if !group_front {
                    [0, 255, 0, 255]
                } else if backface {
                    [128, 128, 0, 255]
                } else {
                    [0, 128, 128, 255]
                },
            );
        }
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn opacity_texture_capacity_reuses_jitter_and_reclaims_large_changes() {
    use super::capture::CaptureKey;
    let layer = MetalLayer::new();
    let mut backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 160, 96, [1., 1.]),
        )
    })
    .expect("Metal backend");
    let key = CaptureKey::Opacity(1, 1);
    assert!(!backend.capture_is_cached(key, 0));
    let mut previous = None;
    for (frame, (width, height)) in [(32, 20), (31, 21), (60, 24), (70, 30), (31, 20)]
        .into_iter()
        .enumerate()
    {
        let bounds = ScissorRect {
            min_x: 0.,
            min_y: 0.,
            max_x: width as f32,
            max_y: height as f32,
        };
        assert!(backend.begin_bounded_capture(bounds));
        backend.end_capture(key, frame as u64, bounds);
        let texture = backend.capture_texture_for_test(key);
        if let Some(previous) = previous {
            if frame == 1 {
                assert_eq!(texture, previous, "pixel-sized jitter reuses capacity");
            } else {
                assert_ne!(
                    texture, previous,
                    "growth and substantial shrink resize storage"
                );
            }
        }
        assert!(texture.width() >= width && texture.height() >= height);
        assert!(texture.width() <= 160 && texture.height() <= 96);
        assert!(
            u64::from(texture.width()) * u64::from(texture.height())
                <= 2 * u64::from(width) * u64::from(height)
        );
        previous = Some(texture);
        backend.submit_pending_commands();
    }
    backend
        .device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
}

#[test]
#[ignore = "requires a macOS Metal device"]
#[cfg(feature = "3d")]
fn near_edge_on_group_uses_projected_coverage_without_false_interleaving() {
    use pax_runtime_api::{DepthPlane, OpacityScope};
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 64, 32, [1., 1.]),
        )
    })
    .expect("Metal backend");
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    renderer.set_viewport(64., 32., [1., 1.]);
    renderer.begin_node(1, 0, 0);
    renderer.fill_path(
        rect(0., 0., 64., 32.),
        Fill::Solid(Color::rgba(0., 1., 0., 1.)),
    );
    renderer.end_node(1);
    renderer.set_node_depth_plane(
        1,
        Some(DepthPlane {
            presentation_layer: 0,
            coefficients: [0., 0., -100.],
            backface: false,
        }),
    );
    for (frame, degrees) in [80.0f64, 89., 89.9, 89.99, 90.01, 90.1, 91., 100.]
        .into_iter()
        .enumerate()
    {
        let (s, c) = degrees.to_radians().sin_cos();
        let (sx, cx) = 0.4f64.sin_cos();
        let a = -s / c;
        let b = sx / (c * cx);
        renderer.begin_node(2, 1, 0);
        renderer.save();
        renderer.transform(crate::Transform2D::new(
            c as f32,
            0.,
            (s * sx) as f32,
            cx as f32,
            20.,
            4.,
        ));
        renderer.fill_path(
            rect(0., 0., 30., 20.),
            Fill::Solid(Color::rgba(1., 0., 0., 1.)),
        );
        renderer.restore();
        renderer.end_node(2);
        renderer.set_node_depth_plane(
            2,
            Some(DepthPlane {
                presentation_layer: 0,
                coefficients: [a, b, -a * 20. - b * 4.],
                backface: c < 0.,
            }),
        );
        renderer.set_node_opacity_scopes(
            2,
            &[OpacityScope {
                node_id: 10,
                opacity: 0.5,
            }],
        );
        renderer.request_screenshot_capture(frame as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let capture = renderer.take_screenshot_capture(frame as u32).unwrap();
        assert_pixel(&capture, 50, 16, [0, 255, 0, 255]);
        let stats = renderer.take_resource_churn_stats();
        assert_eq!(stats.opacity_group_renders, 1, "pose {degrees}");
        assert_eq!(stats.spatial_paint_passes, 2, "pose {degrees}");
        assert_eq!(
            stats.spatial_clip_fragments, 0,
            "the backdrop never crosses this surface"
        );
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
#[cfg(feature = "3d")]
fn distant_tilted_panel_does_not_fragment_a_translucent_group_into_captures() {
    use pax_runtime_api::{DepthPlane, OpacityScope};
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 64, 96, [1., 1.]),
        )
    })
    .expect("Metal backend");
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    renderer.set_viewport(64., 96., [1., 1.]);
    for (id, path, color, plane) in [
        (
            1,
            rect(0., 0., 64., 96.),
            Color::rgba(0., 0., 0., 1.),
            [0., 0., -100.],
        ),
        // Its infinite plane crosses the group above; its finite pixels do not.
        (
            2,
            rect(0., 60., 64., 30.),
            Color::rgba(0., 1., 0., 1.),
            [0., 1., -20.],
        ),
        (
            3,
            rect(10., 10., 30., 20.),
            Color::rgba(1., 0., 0., 1.),
            [0., 0., -5.],
        ),
        (
            4,
            rect(10., 10., 30., 20.),
            Color::rgba(0., 0., 1., 1.),
            [0., 0., 5.],
        ),
    ] {
        renderer.begin_node(id, id as i32, 0);
        renderer.fill_path(path, Fill::Solid(color));
        renderer.end_node(id);
        renderer.set_node_depth_plane(
            id,
            Some(DepthPlane {
                presentation_layer: 0,
                coefficients: plane,
                backface: false,
            }),
        );
        if id >= 3 {
            renderer.set_node_opacity_scopes(
                id,
                &[OpacityScope {
                    node_id: 10,
                    opacity: 0.5,
                }],
            );
        }
    }
    renderer.request_screenshot_capture(0);
    renderer.flush();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let capture = renderer.take_screenshot_capture(0).unwrap();
    for y in [12, 18, 22, 28] {
        assert_pixel(&capture, 20, y, [0, 0, 128, 255]);
    }
    assert_pixel(&capture, 20, 70, [0, 255, 0, 255]);
    let stats = renderer.take_resource_churn_stats();
    assert_eq!(stats.opacity_group_renders, 1);
    assert!(stats.retained_draws <= 8, "{stats:?}");
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn many_opacity_captures_share_encoding_without_exhausting_metal_queue() {
    use pax_runtime_api::OpacityScope;
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 100, 80, [1.0, 1.0]),
        )
    })
    .expect("Metal backend");
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    renderer.set_viewport(100., 80., [1., 1.]);
    renderer.begin_node(1000, -1, 0);
    renderer.fill_path(
        rect(0., 0., 100., 80.),
        Fill::Solid(Color::rgba(0., 0., 0., 1.)),
    );
    renderer.end_node(1000);
    // Separate capture clear/copy/present encoders used to exhaust Metal's pool
    // of unsubmitted command buffers before flush could submit any of them.
    for id in 0..80 {
        renderer.begin_node(id, id as i32, 0);
        renderer.fill_path(
            rect((id % 10 * 10) as f32, (id / 10 * 10) as f32, 10., 10.),
            Fill::Solid(Color::rgba(1., 0., 0., 1.)),
        );
        renderer.end_node(id);
        renderer.set_node_opacity_scopes(
            id,
            &[OpacityScope {
                node_id: id,
                opacity: 0.5,
            }],
        );
    }
    renderer.request_screenshot_capture(0);
    renderer.flush();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let capture = renderer.take_screenshot_capture(0).unwrap();
    for y in (5..80).step_by(10) {
        for x in (5..100).step_by(10) {
            assert_pixel(&capture, x, y, [128, 0, 0, 255]);
        }
    }
    assert_eq!(
        renderer.take_resource_churn_stats().opacity_group_renders,
        80
    );
}

#[test]
#[ignore = "requires a macOS Metal device"]
#[cfg(feature = "3d")]
fn spatial_opacity_reuses_alpha_but_invalidates_changed_fragment_clips() {
    use pax_runtime_api::{DepthPlane, OpacityScope};
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 64, 32, [1.0, 1.0]),
        )
    })
    .expect("Metal backend");
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    renderer.set_viewport(64.0, 32.0, [1.0, 1.0]);
    for (id, color) in [
        (1, Color::rgba(1., 0., 0., 1.)),
        (2, Color::rgba(0., 0., 1., 1.)),
        (3, Color::rgba(0., 1., 0., 1.)),
    ] {
        renderer.begin_node(id, id as i32, 0);
        renderer.fill_path(rect(0., 0., 64., 32.), Fill::Solid(color));
        renderer.end_node(id);
    }
    // Alpha-only changes reuse the capture. Moving the intersection changes only
    // fragment clips, and an outside plane then requires exact presence views.
    for (frame, (alpha, crossing, outside_z)) in [
        (0.5, 32., -100.),
        (0.25, 32., -100.),
        (0.5, 16., -100.),
        (0.5, 16., 0.),
        (0.5, 32., -100.),
        (0.25, 32., -100.),
    ]
    .into_iter()
    .enumerate()
    {
        for (id, slope) in [(1, 1.), (2, -1.)] {
            renderer.set_node_depth_plane(
                id,
                Some(DepthPlane {
                    presentation_layer: 0,
                    coefficients: [slope, 0., -crossing * slope],
                    backface: false,
                }),
            );
            renderer.set_node_opacity_scopes(
                id,
                &[OpacityScope {
                    node_id: 10,
                    opacity: alpha,
                }],
            );
        }
        renderer.set_node_depth_plane(
            3,
            Some(DepthPlane {
                presentation_layer: 0,
                coefficients: [0., 0., outside_z],
                backface: false,
            }),
        );
        renderer.request_screenshot_capture(frame as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let pixels = renderer.take_screenshot_capture(frame as u32).unwrap();
        for x in [8, 24, 48] {
            let red = x as f64 + 0.5 > crossing;
            let expected = [
                if red { alpha } else { 0. },
                1. - alpha,
                if red { 0. } else { alpha },
            ];
            for channel in 0..3 {
                let actual = pixels.rgba[(16 * 64 + x) * 4 + channel] as f32;
                assert!(
                    (actual - expected[channel] * 255.).abs() < 1.1,
                    "frame {frame}, x={x}: {actual}, expected {expected:?}"
                );
            }
        }
        let stats = renderer.take_resource_churn_stats();
        if frame == 1 {
            assert_eq!(stats.opacity_group_renders, 0);
            assert_eq!(stats.opacity_group_cache_hits, 1);
        } else if frame < 3 {
            assert_eq!(stats.opacity_group_renders, 1);
        } else {
            assert_eq!(stats.opacity_group_renders, 0);
            if frame == 5 {
                assert_eq!(stats.spatial_fade_renders, 0);
                assert_eq!(stats.spatial_fade_cache_hits, 2);
            } else {
                assert_eq!(stats.spatial_fade_renders, 2);
            }
        }
        if frame > 0 {
            assert_eq!(stats.vector_geometry_rebuilds, 0);
        }
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
#[cfg(feature = "3d")]
fn nested_rotating_cuboids_bound_spatial_work_and_match_depth_oracle() {
    check_nested_rotating_cuboids(false);
}

#[test]
#[ignore = "requires a macOS Metal device"]
#[cfg(feature = "3d")]
fn fading_spatial_group_matches_depth_oracle_with_one_capture() {
    check_nested_rotating_cuboids(true);
}

#[cfg(feature = "3d")]
fn check_nested_rotating_cuboids(grouped: bool) {
    // The analytic oracle skips antialiased edges. Compare those samples too,
    // including the frames where an enclosing clip survives a region change.
    let reference = render_nested_rotating_cuboids(grouped, true);
    let bounded = render_nested_rotating_cuboids(grouped, false);
    for (frame, (expected, actual)) in reference.iter().zip(&bounded).enumerate() {
        assert!(expected == actual, "bounded stencil changed frame {frame}");
    }
}

#[cfg(feature = "3d")]
fn render_nested_rotating_cuboids(grouped: bool, full_tile: bool) -> Vec<Vec<u8>> {
    use pax_runtime_api::{DepthPlane, OpacityScope};
    let polygon_path = |points: &[[f64; 2]]| {
        let mut path = Path::builder();
        path.begin(point(points[0][0] as f32, points[0][1] as f32));
        for p in &points[1..] {
            path.line_to(point(p[0] as f32, p[1] as f32));
        }
        path.close();
        path.build()
    };
    // Signed edge distance also excludes antialiased boundary pixels from the oracle.
    let coverage = |points: &[[f64; 2]], p: [f64; 2]| {
        let distances: Vec<_> = (0..points.len())
            .map(|i| {
                let a = points[i];
                let b = points[(i + 1) % points.len()];
                ((b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]))
                    / (b[0] - a[0]).hypot(b[1] - a[1])
            })
            .collect();
        (
            distances.iter().all(|d| *d >= 0.0) || distances.iter().all(|d| *d <= 0.0),
            distances.iter().any(|d| d.abs() < 1.0),
        )
    };
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 160, 112, [1.0, 1.0]),
        )
    })
    .expect("Metal backend");
    // These pixel assertions exercise inline stencil updates, not screenshot-mirror fallback.
    assert!(backend.surface_supports_copy_src());
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    renderer.set_viewport(160.0, 112.0, [1.0, 1.0]);
    renderer.full_tile_stencils = full_tile;
    let mut frames = Vec::new();
    let aperture = [[4.0, 5.0], [156.0, 9.0], [150.0, 107.0], [8.0, 103.0]];
    let cube_faces = [
        [[-1., -1., 1.], [1., -1., 1.], [1., 1., 1.], [-1., 1., 1.]],
        [
            [1., -1., -1.],
            [-1., -1., -1.],
            [-1., 1., -1.],
            [1., 1., -1.],
        ],
        [[1., -1., 1.], [1., -1., -1.], [1., 1., -1.], [1., 1., 1.]],
        [
            [-1., -1., -1.],
            [-1., -1., 1.],
            [-1., 1., 1.],
            [-1., 1., -1.],
        ],
        [
            [-1., -1., -1.],
            [1., -1., -1.],
            [1., -1., 1.],
            [-1., -1., 1.],
        ],
        [[-1., 1., 1.], [1., 1., 1.], [1., 1., -1.], [-1., 1., -1.]],
    ];
    let mut max_fragments = 0;
    for frame in 0..24 {
        renderer.begin_node(1, 0, 0);
        renderer.fill_path(
            rect(0., 0., 160., 112.),
            Fill::Solid(Color::rgba(0., 0., 0., 1.)),
        );
        renderer.end_node(1);
        renderer.set_node_depth_plane(
            1,
            Some(DepthPlane {
                presentation_layer: 0,
                // Keep even near-edge-on bounding-plane extrapolations ahead of
                // this backdrop: this case specifically checks the contiguous path.
                coefficients: [0., 0., -1.0e6],
                backface: false,
            }),
        );
        renderer.begin_node(1000, 0, 0);
        renderer.save();
        renderer.clip(polygon_path(&aperture));
        renderer.end_node(1000);
        let mut oracle = Vec::new();
        for cube in 0..2 {
            let angle = frame as f64 * 0.09 + cube as f64 * 1.1;
            let (sy, cy) = angle.sin_cos();
            let (sx, cx) = (-0.31f64).sin_cos();
            // Two tilted route panels, each with a nested solid and its own aperture.
            let route = [
                [12.0 + cube as f64 * 24.0, 15.0],
                [139.0, 18.0],
                [145.0, 98.0],
                [16.0, 95.0],
            ];
            renderer.begin_node(1001 + cube, 0, 0);
            renderer.save();
            renderer.clip(polygon_path(&route));
            renderer.end_node(1001 + cube);
            let mut surfaces = vec![(
                route.to_vec(),
                DepthPlane {
                    presentation_layer: 0,
                    coefficients: [0.08 * (cube as f64 - 0.5), 0.02, -50.0],
                    backface: false,
                },
                [0.2, 0.15, 0.1, 0.5],
            )];
            for (face, corners) in cube_faces.iter().enumerate() {
                let world: Vec<[f64; 3]> = corners
                    .iter()
                    .map(|p| {
                        let x = p[0] * 26.;
                        let y = p[1] * 26. * cx - p[2] * 26. * sx;
                        let z = p[1] * 26. * sx + p[2] * 26. * cx;
                        [
                            x * cy + z * sy + 61. + cube as f64 * 35.,
                            y + 56.,
                            -x * sy + z * cy + cube as f64 * 10.,
                        ]
                    })
                    .collect();
                let u: [f64; 3] = std::array::from_fn(|i| world[1][i] - world[0][i]);
                let v: [f64; 3] = std::array::from_fn(|i| world[3][i] - world[0][i]);
                let n = [
                    u[1] * v[2] - u[2] * v[1],
                    u[2] * v[0] - u[0] * v[2],
                    u[0] * v[1] - u[1] * v[0],
                ];
                let a = -n[0] / n[2];
                let b = -n[1] / n[2];
                let plane = DepthPlane {
                    presentation_layer: 0,
                    coefficients: [a, b, world[0][2] - a * world[0][0] - b * world[0][1]],
                    backface: n[2] < 0.,
                };
                let color = [
                    (face % 3 == 0) as u8 as f64,
                    (face % 3 == 1) as u8 as f64,
                    (face % 3 == 2) as u8 as f64,
                    0.5,
                ];
                surfaces.push((world.iter().map(|p| [p[0], p[1]]).collect(), plane, color));
            }
            for (i, (points, plane, color)) in surfaces.into_iter().enumerate() {
                let id = 2 + cube * 7 + i as u32;
                renderer.begin_node(id, id as i32, 0);
                renderer.save();
                // Sibling scissor changes must not constrain the next stencil push/pop.
                renderer.clip(rect(10., 10., 140., 92.));
                renderer.fill_path(
                    polygon_path(&points),
                    Fill::Solid(Color::rgba(
                        color[0] as f32,
                        color[1] as f32,
                        color[2] as f32,
                        color[3] as f32,
                    )),
                );
                renderer.restore();
                renderer.end_node(id);
                renderer.set_node_depth_plane(id, Some(plane));
                if grouped {
                    renderer.set_node_opacity_scopes(
                        id,
                        &[OpacityScope {
                            node_id: 2000,
                            opacity: 0.25 + (frame % 3) as f32 * 0.25,
                        }],
                    );
                }
                oracle.push((points, plane, color, route));
            }
            renderer.restore();
        }
        renderer.restore();
        renderer.request_screenshot_capture(frame);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let pixels = renderer.take_screenshot_capture(frame).unwrap();
        let mut samples = 0;
        for y in (12..100).step_by(7) {
            for x in (12..148).step_by(7) {
                let p = [x as f64 + 0.5, y as f64 + 0.5];
                if coverage(&aperture, p).1 {
                    continue;
                }
                let mut layers = Vec::new();
                let mut edge = false;
                for (polygon, plane, color, route) in &oracle {
                    let (inside, near) = coverage(polygon, p);
                    let (in_route, near_route) = coverage(route, p);
                    edge |= near || near_route;
                    if inside && in_route && coverage(&aperture, p).0 {
                        layers.push((plane.depth_at(p[0], p[1]), color, plane));
                    }
                }
                if edge {
                    continue;
                }
                layers.sort_by(|a, b| a.0.total_cmp(&b.0));
                // MSAA pixels straddling an intersection blend both depth orders.
                // Compare the center-depth oracle only away from those boundaries.
                if layers.iter().enumerate().any(|(i, a)| {
                    layers[..i].iter().any(|b| {
                        let slope = (a.2.coefficients[0] - b.2.coefficients[0])
                            .hypot(a.2.coefficients[1] - b.2.coefficients[1]);
                        (a.0 - b.0).abs() < slope + 0.1
                    })
                }) {
                    continue;
                }
                let mut rgb = [0.0; 3];
                for (_, color, _) in layers {
                    for i in 0..3 {
                        rgb[i] = rgb[i] * (1. - color[3]) + color[i] * color[3];
                    }
                }
                if grouped {
                    for channel in &mut rgb {
                        *channel *= 0.25 + (frame % 3) as f64 * 0.25;
                    }
                }
                let offset = (y * 160 + x) * 4;
                for i in 0..3 {
                    let expected = (rgb[i] * 255.).round() as i32;
                    assert!(
                        (pixels.rgba[offset + i] as i32 - expected).abs() <= 3,
                        "frame {frame}, ({x},{y}), channel {i}: {} != {expected}",
                        pixels.rgba[offset + i]
                    );
                }
                samples += 1;
            }
        }
        assert!(samples > 80, "only {samples} interior samples");
        let stats = renderer.take_resource_churn_stats();
        max_fragments = max_fragments.max(stats.spatial_fragments);
        assert_eq!(
            stats.spatial_paint_passes,
            if grouped { 2 } else { 1 },
            "clip changes must stay in one color pass per target"
        );
        assert_eq!(stats.opacity_group_renders, u64::from(grouped));
        assert!(
            stats.retained_draws <= 200,
            "frame {frame}: {} draws for 15 surfaces",
            stats.retained_draws
        );
        assert!(stats.spatial_clip_fragments < stats.spatial_fragments);
        frames.push(pixels.rgba);
    }
    eprintln!("nested cuboids: maximum {max_fragments} spatial fragments");
    frames
}

#[test]
#[ignore = "requires a macOS Metal device"]
#[cfg(feature = "3d")]
fn spatial_lighting_uses_world_depth_and_normal_without_retessellation() {
    use crate::{LightShape, Material, SceneLight, SceneLighting};
    use pax_runtime_api::LightingSurface;
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 32, 32, [1., 1.]),
        )
    })
    .expect("Metal backend");
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    let mut lighting = SceneLighting {
        active: true,
        ambient_intensity: 0.,
        lights: vec![SceneLight {
            shape: LightShape::Point,
            position: [1016.5, 2016.5, 100.],
            half_extent: [0.; 3],
            direction: [0., 0., -1.],
            color: Color::rgba(1., 1., 1., 1.),
            intensity: 1.,
            radius: 100.,
        }],
        ..Default::default()
    };
    let material = Material::custom(0., 1., 0., 0.5, Color::rgba(0., 0., 0., 1.), 0.);
    // World coordinates deliberately differ from raster coordinates: a tile/capture
    // rebase must never move a material relative to its light.
    for (frame, z, normal, expected) in [
        (0, 0., [0., 0., 1.], 0),
        (1, 50., [0., 0., 1.], 64),
        (2, 50., [1., 0., 0.], 0),
        (3, 50., [0., 0., -1.], 0),
    ] {
        renderer.set_scene_lighting(lighting.clone());
        renderer.begin_node(1, 1, 1);
        renderer.set_node_lighting_surface(
            1,
            Some(LightingSurface {
                origin: [1000., 2000., z],
                tangent_x: [1., 0., 0.],
                tangent_y: [0., 1., 0.],
                normal,
            }),
        );
        renderer.fill_path_with_material_and_opacity(
            rect(0., 0., 32., 32.),
            Fill::Solid(Color::rgba(1., 1., 1., 1.)),
            material,
            1.,
        );
        renderer.end_node(1);
        renderer.request_screenshot_capture(frame);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let capture = renderer.take_screenshot_capture(frame).unwrap();
        let pixel = &capture.rgba[(16 * 32 + 16) * 4..(16 * 32 + 16) * 4 + 4];
        assert!(
            (pixel[0] as i32 - expected).abs() <= 2,
            "frame {frame}: {pixel:?}"
        );
        let stats = renderer.take_resource_churn_stats();
        if frame > 0 {
            assert_eq!(stats.vector_geometry_rebuilds, 0);
            assert_eq!(stats.tessellated_vertices, 0);
        }
    }
    // Antiparallel light/view directions must remain finite (zero half-vector).
    lighting.lights[0].shape = LightShape::Directional;
    lighting.lights[0].direction = [0., 0., 1.];
    renderer.set_scene_lighting(lighting);
    renderer.request_screenshot_capture(4);
    renderer.flush();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    assert!(renderer.take_screenshot_capture(4).is_some());
    // Opacity capture changes raster origin, not the world-space lighting frame.
    let mut point_light = SceneLighting {
        active: true,
        ambient_intensity: 0.,
        lights: vec![SceneLight {
            shape: LightShape::Point,
            position: [1016.5, 2016.5, 100.],
            direction: [0., 0., -1.],
            half_extent: [0.; 3],
            color: Color::rgba(1., 1., 1., 1.),
            intensity: 1.,
            radius: 100.,
        }],
        ..Default::default()
    };
    renderer.set_scene_lighting(point_light.clone());
    renderer.begin_node(1, 1, 1);
    renderer.set_node_lighting_surface(
        1,
        Some(LightingSurface {
            origin: [1000., 2000., 50.],
            tangent_x: [1., 0., 0.],
            tangent_y: [0., 1., 0.],
            normal: [0., 0., 1.],
        }),
    );
    renderer.set_node_opacity_scopes(
        1,
        &[pax_runtime_api::OpacityScope {
            node_id: 10,
            opacity: 0.5,
        }],
    );
    renderer.fill_path_with_material_and_opacity(
        rect(0., 0., 32., 32.),
        Fill::Solid(Color::rgba(1., 1., 1., 1.)),
        material,
        1.,
    );
    renderer.end_node(1);
    renderer.request_screenshot_capture(5);
    renderer.flush();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let capture = renderer.take_screenshot_capture(5).unwrap();
    let pixel = &capture.rgba[(16 * 32 + 16) * 4..(16 * 32 + 16) * 4 + 4];
    assert!(
        (pixel[0] as i32 - 32).abs() <= 2,
        "captured lighting: {pixel:?}"
    );

    // The light always misses the tile at the origin. Only the explicit
    // world frame can establish these crossings without recording new paint.
    point_light.lights[0].position[0] += 500.;
    assert!(renderer.set_scene_lighting(point_light.clone()));
    renderer.request_screenshot_capture(6);
    renderer.flush();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let dark = renderer.take_screenshot_capture(6).unwrap();
    assert_pixel(&dark, 16, 16, [0, 0, 0, pixel[3]]);

    let revision = renderer.output_revision();
    point_light.lights[0].position[0] += 100.;
    assert!(!renderer.set_scene_lighting(point_light.clone()));
    renderer.flush();
    assert_eq!(renderer.output_revision(), revision);

    point_light.lights[0].position[0] = 1016.5;
    assert!(renderer.set_scene_lighting(point_light));
    renderer.request_screenshot_capture(7);
    renderer.flush();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let restored = renderer.take_screenshot_capture(7).unwrap();
    assert_eq!(restored.rgba, capture.rgba);
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn planar_strip_lighting_is_continuous_across_rebased_tiles() {
    use crate::{LightShape, Material, SceneLight, SceneLighting, Transform2D};
    let make_renderer = |width| {
        let layer = MetalLayer::new();
        let backend = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer(
                layer.0.cast(),
                RenderConfig::new(true, width, 32, [1., 1.]),
            )
        })
        .unwrap();
        let device = backend.device.clone();
        (layer, device, WgpuRenderer::new(backend))
    };
    let lighting = SceneLighting {
        active: true,
        ambient_intensity: 0.1,
        lights: vec![SceneLight {
            shape: LightShape::Strip,
            position: [32., 16., 16.],
            half_extent: [24., -12., 0.],
            direction: [0., 0., -1.],
            color: Color::rgba(1., 1., 1., 1.),
            intensity: 1.,
            radius: 100.,
        }],
        ..Default::default()
    };
    let draw = |renderer: &mut WgpuRenderer<'_>, device: &wgpu::Device, frame| {
        renderer.begin_node(1, 1, 1);
        renderer.fill_path_with_material_and_opacity(
            rect(0., 0., 64., 32.),
            Fill::Solid(Color::rgba(0.2, 0.2, 0.2, 1.)),
            Material::custom(0.5, 0.08, 3.8, 0.025, Color::rgba(0., 0., 0., 1.), 0.),
            1.,
        );
        renderer.end_node(1);
        renderer.request_screenshot_capture(frame);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        renderer.take_screenshot_capture(frame).unwrap()
    };
    let (_reference_layer, reference_device, mut reference_renderer) = make_renderer(64);
    reference_renderer.set_scene_lighting(lighting.clone());
    let reference = draw(&mut reference_renderer, &reference_device, 1);
    let (_tile_layer, tile_device, mut tile) = make_renderer(32);
    // Reusing one physical renderer also checks that a new origin updates the
    // lighting mapping even when the authored light values have not changed.
    for (frame, origin) in [0., 32., 0.].into_iter().enumerate() {
        tile.reset_retained_scene();
        tile.set_surface_transform(Transform2D::translation(-origin, 0.));
        if frame == 0 {
            tile.set_scene_lighting(lighting.clone());
        }
        let pixels = draw(&mut tile, &tile_device, frame as u32 + 2);
        for y in 1..31usize {
            for x in 1..31usize {
                let a = (y * 32 + x) * 4;
                let b = (y * 64 + x + origin as usize) * 4;
                assert!(
                    pixels.rgba[a..a + 4]
                        .iter()
                        .zip(&reference.rgba[b..b + 4])
                        .all(|(a, b)| a.abs_diff(*b) <= 1),
                    "lighting seam at origin={origin}, ({x},{y}): {:?} != {:?}",
                    &pixels.rgba[a..a + 4],
                    &reference.rgba[b..b + 4]
                );
            }
        }
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn planar_lighting_shares_a_world_frame_across_canvas_draws() {
    use crate::{LightShape, Material, SceneLight, SceneLighting};
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 32, 32, [1., 1.]),
        )
    })
    .expect("Metal backend");
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    let mut lighting = SceneLighting {
        active: true,
        ambient_intensity: 0.,
        lights: vec![SceneLight {
            shape: LightShape::Point,
            position: [16.5, 16.5, 50.],
            direction: [0., 0., -1.],
            half_extent: [0.; 3],
            color: Color::rgba(1., 1., 1., 1.),
            intensity: 1.,
            radius: 100.,
        }],
        ..Default::default()
    };
    renderer.begin_node(1, 1, 1);
    renderer.set_node_opacity_scopes(
        1,
        &[pax_runtime_api::OpacityScope {
            node_id: 10,
            opacity: 0.5,
        }],
    );
    renderer.fill_path_with_material_and_opacity(
        rect(0., 0., 32., 32.),
        Fill::Solid(Color::rgba(1., 1., 1., 1.)),
        Material::custom(0., 1., 0., 0.5, Color::rgba(0., 0., 0., 1.), 0.),
        1.,
    );
    renderer.end_node(1);
    let mut reference = Vec::new();
    for frame in 0..5 {
        if frame == 1 {
            // A quarter-turn and translation of the owning canvas and lamp preserve
            // their relative pose. This also exercises the opacity capture's cache.
            lighting.surface_to_world = [0., 1., -1., 0., 1000., 2000.];
            lighting.lights[0].position = [983.5, 2016.5, 50.];
        } else if frame == 2 || frame == 4 {
            lighting.surface_to_world[4] += 500.;
        } else if frame == 3 {
            // A screenshot would force a redraw. Move farther out of range
            // without a capture, then return to the original lit pose.
            let revision = renderer.output_revision();
            lighting.surface_to_world[4] += 100.;
            assert!(!renderer.set_scene_lighting(lighting.clone()));
            renderer.flush();
            assert_eq!(renderer.output_revision(), revision);
            assert_eq!(
                renderer.take_resource_churn_stats().opacity_group_renders,
                0
            );
            lighting.surface_to_world[4] = 1000.;
        }
        assert!(renderer.set_scene_lighting(lighting.clone()));
        renderer.request_screenshot_capture(frame);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let capture = renderer.take_screenshot_capture(frame).unwrap();
        let center = &capture.rgba[(16 * 32 + 16) * 4..(16 * 32 + 16) * 4 + 4];
        if frame == 0 {
            assert!(center[0] > 20, "fixture must be lit: {center:?}");
            reference = capture.rgba;
        } else if frame == 1 || frame == 3 {
            assert!(capture
                .rgba
                .iter()
                .zip(&reference)
                .all(|(a, b)| a.abs_diff(*b) <= 1));
        } else {
            assert!(
                center[0] < 2,
                "moving only the canvas must invalidate lighting: {center:?}"
            );
            assert!(capture
                .rgba
                .chunks_exact(4)
                .zip(reference.chunks_exact(4))
                .all(|(dark, lit)| dark[..3].iter().all(|&c| c < 2) && dark[3] == lit[3]));
        }
        let stats = renderer.take_resource_churn_stats();
        if frame > 0 {
            assert_eq!(stats.vector_geometry_rebuilds, 0);
        }
    }
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn opaque_ellipsoid_intersection_matches_mesh_depth_and_reuses_topology() {
    assert_opaque_mesh_intersection_and_retention(pax_runtime_api::mesh3::ConvexMesh::sphere(64, 32));
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn opaque_cuboid_intersection_matches_mesh_depth_and_reuses_topology() {
    assert_opaque_mesh_intersection_and_retention(pax_runtime_api::mesh3::ConvexMesh::cube());
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn solid_instance_pages_preserve_each_cube_across_edits_and_removal() {
    use pax_runtime_api::mesh3::{ConvexMesh, MeshProjection, OpaqueMeshDraw};
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 128, 96, [1., 1.]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    let cube = ConvexMesh::cube();
    for frame in 0..3 {
        for i in 0..70u32 {
            if frame == 2 && i == 32 {
                renderer.remove_node(i + 1);
                continue;
            }
            if frame > 0 && i != 35 {
                continue;
            }
            let x = (i % 10 * 12 + 6) as f64;
            let y = (i / 10 * 12 + 6) as f64;
            let depth = if i == 35 && frame > 0 { 8. } else { 3. };
            let world = [
                4., 0., 0., 0., 0., 4., 0., 0., 0., 0., depth, 0., x, y, 0., 1.,
            ];
            let color = if i == 35 && frame > 0 {
                Color::rgba(0., 0., 1., 1.)
            } else if i % 2 == 0 {
                Color::rgba(1., 0., 0., 1.)
            } else {
                Color::rgba(0., 1., 0., 1.)
            };
            renderer.begin_node(i + 1, i as i32, 0);
            renderer.draw_convex_mesh(
                &OpaqueMeshDraw {
                    mesh: cube.clone(),
                    world,
                    surface: MeshProjection::new(world, false).unwrap(),
                    paint: pax_runtime_api::Color::RED.into(),
                    material: pax_runtime_api::ResolvedMaterial::Unlit,
                },
                color,
                crate::Material::unlit(),
            );
            renderer.end_node(i + 1);
        }
        renderer.request_screenshot_capture(frame);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let image = renderer.take_screenshot_capture(frame).unwrap();
        for i in 0..70 {
            let offset = ((i / 10 * 12 + 6) * 128 + i % 10 * 12 + 6) * 4;
            let rgb = &image.rgba[offset..offset + 3];
            if frame == 2 && i == 32 {
                assert_eq!(image.rgba[offset + 3], 0);
            } else {
                let expected = if frame > 0 && i == 35 {
                    [0, 0, 255]
                } else if i % 2 == 0 {
                    [255, 0, 0]
                } else {
                    [0, 255, 0]
                };
                assert_eq!(rgb, expected, "frame {frame}, cube {i}");
            }
        }
        let stats = renderer.take_resource_churn_stats();
        assert!(
            stats.retained_draws <= 4 && stats.retained_draws > 0,
            "{stats:?}"
        );
        if frame == 1 {
            assert_eq!(stats.solid_uniform_updates, 1);
        }
    }
}

#[cfg(feature = "3d")]
fn assert_opaque_mesh_intersection_and_retention(mesh: std::rc::Rc<pax_runtime_api::mesh3::ConvexMesh>) {
    use pax_runtime_api::{
        mesh3::OpaqueMeshDraw,
        DepthPlane,
    };
    let layer = MetalLayer::new();
    let mut backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 128, 128, [1., 1.]),
        )
    })
    .unwrap();
    // Also exercise the browser's mirrored screenshot path with shared depth/stencil.
    backend.surface_config.usage.remove(TextureUsages::COPY_SRC);
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    let plane = DepthPlane {
        presentation_layer: 0,
        coefficients: [0.25, 0., -16.],
        backface: false,
    };
    for frame in 0..64u32 {
        let z = (frame as f64 - 31.) * 2.;
        let pose = [
            42., 0., 12., 0., 0., 38., 0., 0., 8., 0., 28., 0., 64., 64., z, 1.,
        ];
        let posed = mesh.posed(pose).unwrap();
        renderer.begin_node(1, 1, 0);
        renderer.save();
        renderer.clip(rect(28., 18., 70., 88.));
        renderer.draw_convex_mesh(
            &OpaqueMeshDraw {
                mesh: mesh.clone(),
                world: pose,
                surface: pax_runtime_api::mesh3::MeshProjection::new(pose, false).unwrap(),
                paint: pax_runtime_api::Color::RED.into(),
                material: pax_runtime_api::ResolvedMaterial::Unlit,
            },
            Color::rgba(1., 0., 0., 1.),
            crate::Material::unlit(),
        );
        renderer.restore();
        renderer.end_node(1);
        if frame == 0 {
            renderer.begin_node(2, 2, 0);
            renderer.set_node_depth_plane(2, Some(plane));
            renderer.save();
            renderer.clip(rect(16., 30., 96., 68.));
            renderer.fill_path(
                rect(0., 0., 128., 128.),
                Fill::Solid(Color::rgba(0., 0., 1., 1.)),
            );
            renderer.restore();
            renderer.end_node(2);
            renderer.begin_node(0, 0, 0);
            renderer.set_node_depth_plane(
                0,
                Some(DepthPlane {
                    presentation_layer: 0,
                    coefficients: [0., 0., -1000.],
                    backface: false,
                }),
            );
            renderer.fill_path(
                rect(0., 0., 128., 128.),
                Fill::Solid(Color::rgba(0., 0., 0., 1.)),
            );
            renderer.end_node(0);
        }
        renderer.request_screenshot_capture(frame);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let image = renderer.take_screenshot_capture(frame).unwrap();
        for y in (8..120).step_by(8) {
            for x in (8..120).step_by(8) {
                let sample = (x as f64 + 0.5, y as f64 + 0.5);
                let solid_depth = if x >= 28 && x < 98 && y >= 18 && y < 106 {
                    posed.depth_at(sample.0, sample.1)
                } else {
                    None
                };
                let panel = x >= 16 && x < 112 && y >= 30 && y < 98;
                // Exclude only antialiased intersection/silhouette edge samples.
                let unstable = [(-1., 0.), (1., 0.), (0., -1.), (0., 1.)]
                    .iter()
                    .any(|(dx, dy)| {
                        let d = posed.depth_at(sample.0 + dx, sample.1 + dy);
                        d.is_some() != posed.depth_at(sample.0, sample.1).is_some()
                            || d.zip(solid_depth).is_some_and(|(d, z)| {
                                panel
                                    && (d - plane.depth_at(sample.0 + dx, sample.1 + dy)).signum()
                                        != (z - plane.depth_at(sample.0, sample.1)).signum()
                            })
                    });
                if unstable {
                    continue;
                }
                let expected = if solid_depth
                    .is_some_and(|z| !panel || z > plane.depth_at(sample.0, sample.1))
                {
                    [255, 0, 0, 255]
                } else if panel {
                    [0, 0, 255, 255]
                } else {
                    [0, 0, 0, 255]
                };
                assert_pixel(&image, x, y, expected);
            }
        }
        let stats = renderer.take_resource_churn_stats();
        if frame > 0 {
            assert_eq!(
                stats.solid_geometry_upload_bytes, 0,
                "frame {frame} reuploaded immutable topology"
            );
            assert_eq!(stats.solid_uniform_updates, 1);
            assert_eq!(stats.vector_geometry_rebuilds, 0);
        }
    }
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn planar_fade_reuses_its_capture_across_a_separate_mesh_band() {
    use pax_runtime_api::{
        mesh3::{ConvexMesh, MeshProjection, OpaqueMeshDraw},
        OpacityScope,
    };

    for split in [true, false] {
        let (_layer, mut r, device) = retained_update_renderer(true);
        r.split_depth_bands = split;
        // The disjoint cube creates a depth band without adding a receiver
        // clip. Neither draw has an explicit plane, even at the fade endpoint.
        let world = [
            4., 0., 0., 0., 0., 4., 0., 0., 0., 0., 4., 0., 6., 16., -24., 1.,
        ];
        r.begin_node(1, 0, 0);
        r.draw_convex_mesh(
            &OpaqueMeshDraw {
                mesh: ConvexMesh::cube(),
                world,
                surface: MeshProjection::new(world, false).unwrap(),
                paint: pax_runtime_api::Color::RED.into(),
                material: pax_runtime_api::ResolvedMaterial::Unlit,
            },
            Color::rgba(1., 0., 0., 1.),
            crate::Material::unlit(),
        );
        r.end_node(1);
        r.begin_node(2, 1, 0);
        r.fill_path(
            rect(16., 8., 12., 16.),
            Fill::Solid(Color::rgba(0., 0., 1., 0.5)),
        );
        r.end_node(2);

        let mut captures = Vec::new();
        for (frame, opacity) in [0.5, 1., 0.5].into_iter().enumerate() {
            r.set_node_opacity_scopes(
                2,
                &[OpacityScope {
                    node_id: 3,
                    opacity,
                }],
            );
            r.request_screenshot_capture(frame as u32);
            r.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let pixels = r.take_screenshot_capture(frame as u32).unwrap();
            assert_pixel(&pixels, 6, 16, [255, 0, 0, 255]);
            let alpha = pixels.rgba[(16 * 32 + 22) * 4 + 3];
            assert!(alpha.abs_diff(if frame == 1 { 128 } else { 64 }) <= 1);
            let stats = r.take_resource_churn_stats();
            captures.push((stats.opacity_group_renders, stats.opacity_group_cache_hits));
        }
        assert_eq!(captures, [(1, 0), (0, 1), (0, 1)], "split={split}");
    }
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn overlapping_opaque_solids_respect_concave_clips_and_planar_opacity() {
    use pax_runtime_api::{
        mesh3::{ConvexMesh, OpaqueMeshDraw},
        DepthPlane, OpacityScope,
    };
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 128, 128, [1., 1.]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    let mesh = ConvexMesh::sphere(64, 32);
    let draw = |x, z| {
        let pose = [
            38., 0., 0., 0., 0., 38., 0., 0., 0., 0., 38., 0., x, 64., z, 1.,
        ];
        OpaqueMeshDraw {
            mesh: mesh.clone(),
            world: pose,
            surface: pax_runtime_api::mesh3::MeshProjection::new(pose, false).unwrap(),
            paint: pax_runtime_api::Color::RED.into(),
            material: pax_runtime_api::ResolvedMaterial::Unlit,
        }
    };
    for frame in 0..3 {
        let red = draw(50., if frame == 0 { 5. } else { 30. });
        let green = draw(78., 15.);
        renderer.begin_node(1, 2, 0);
        renderer.draw_convex_mesh(&red, Color::rgba(1., 0., 0., 1.), crate::Material::unlit());
        renderer.end_node(1);
        renderer.begin_node(2, 1, 0);
        renderer.save();
        let mut clip = Path::builder();
        clip.begin(point(10., 10.));
        for p in [
            [118., 10.],
            [118., 118.],
            [70., 118.],
            [70., 80.],
            [10., 80.],
        ] {
            clip.line_to(point(p[0], p[1]));
        }
        clip.close();
        renderer.clip(clip.build());
        renderer.draw_convex_mesh(
            &green,
            Color::rgba(0., 1., 0., 1.),
            crate::Material::unlit(),
        );
        renderer.restore();
        renderer.end_node(2);
        if frame == 0 {
            renderer.begin_node(0, 0, 0);
            renderer.set_node_depth_plane(
                0,
                Some(DepthPlane {
                    presentation_layer: 0,
                    coefficients: [0., 0., -1000.],
                    backface: false,
                }),
            );
            renderer.fill_path(
                rect(0., 0., 128., 128.),
                Fill::Solid(Color::rgba(0., 0., 0., 1.)),
            );
            renderer.end_node(0);
            renderer.begin_node(3, 3, 0);
            renderer.set_node_depth_plane(
                3,
                Some(DepthPlane {
                    presentation_layer: 0,
                    coefficients: [0., 0., 42.],
                    backface: false,
                }),
            );
            renderer.set_node_opacity_scopes(
                3,
                &[OpacityScope {
                    node_id: 10,
                    opacity: 0.5,
                }],
            );
            renderer.fill_path(
                rect(20., 20., 88., 88.),
                Fill::Solid(Color::rgba(0., 0., 1., 1.)),
            );
            renderer.end_node(3);
        }
        if frame == 2 {
            renderer.remove_node(2);
        }
        renderer.request_screenshot_capture(frame);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let image = renderer.take_screenshot_capture(frame).unwrap();
        let red = mesh.posed(red.surface.matrix()).unwrap();
        let green = mesh.posed(green.surface.matrix()).unwrap();
        for (x, y) in [
            (50, 48),
            (68, 60),
            (65, 90),
            (80, 94),
            (36, 50),
            (96, 60),
            (8, 8),
        ] {
            let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
            let r = red.depth_at(px, py);
            let g = if frame != 2 && (x >= 70 || y < 80) {
                green.depth_at(px, py)
            } else {
                None
            };
            let (depth, mut color) = match (r, g) {
                (Some(r), Some(g)) if g > r => (g, [0u8, 255, 0, 255]),
                (Some(r), _) => (r, [255, 0, 0, 255]),
                (_, Some(g)) => (g, [0, 255, 0, 255]),
                _ => (-1000., [0, 0, 0, 255]),
            };
            if x >= 20 && x < 108 && y >= 20 && y < 108 && depth < 42. {
                color[0] /= 2;
                color[1] /= 2;
                color[2] = 128;
            }
            let actual = &image.rgba[(y * 128 + x) * 4..][..4];
            for c in 0..4 {
                assert!(
                    actual[c].abs_diff(color[c]) <= 1,
                    "frame {frame} at ({x},{y}): {actual:?} != {color:?}"
                );
            }
        }
        let stats = renderer.take_resource_churn_stats();
        if frame > 0 {
            assert_eq!(stats.solid_geometry_upload_bytes, 0);
        }
    }
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn camera_clipped_solids_match_depth_and_keep_shared_topology() {
    use pax_runtime_api::{
        camera::{Camera, CameraProjection, CameraSpace},
        math::{Generic, PlanarProjection, Transform3, Vector3},
        mesh3::{ConvexMesh, MeshProjection, OpaqueMeshDraw},
        DepthPlane,
    };
    type M = Transform3<Generic>;
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 128, 128, [1., 1.]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    let mesh = ConvexMesh::sphere(32, 16);
    let camera = Camera::new(
        Transform3::<Generic, CameraSpace>::identity(),
        CameraProjection::perspective((128., 128.), 1.2, 1., 20.).unwrap(),
    )
    .unwrap();
    let view = camera.project_plane(M::identity()).unwrap().matrix();
    let plane = DepthPlane {
        presentation_layer: 0,
        coefficients: [0.001, 0., 0.45],
        backface: false,
    };
    for (frame, z) in [-4., -2., -1.3, -0.5, 1., -25., -2.]
        .into_iter()
        .enumerate()
    {
        let world = M::translate(Vector3::new(0., 0., z))
            * M::rotate_y(0.6)
            * M::scale(Vector3::new(1.4, 0.9, 1.));
        let mapping = if frame == 6 {
            PlanarProjection([1., 0., 0.003, 0., 1., 0., 20., 10., 1.])
        } else {
            PlanarProjection::default()
        };
        let projection = MeshProjection::new((view * world).coeffs(), true)
            .unwrap()
            .post_mapping(mapping);
        let projected = mesh.projected(projection, Some(kurbo::Rect::new(0., 0., 128., 128.)));
        renderer.begin_node(1, 1, 0);
        renderer.draw_convex_mesh(
            &OpaqueMeshDraw {
                mesh: mesh.clone(),
                world: world.coeffs(),
                surface: projection,
                paint: pax_runtime_api::Color::RED.into(),
                material: pax_runtime_api::ResolvedMaterial::Unlit,
            },
            Color::rgba(1., 0., 0., 1.),
            crate::Material::unlit(),
        );
        renderer.end_node(1);
        if frame == 0 {
            renderer.begin_node(2, 2, 0);
            renderer.set_node_depth_plane(2, Some(plane));
            renderer.fill_path(
                rect(0., 0., 128., 128.),
                Fill::Solid(Color::rgba(0., 0., 1., 1.)),
            );
            renderer.end_node(2);
        }
        renderer.request_screenshot_capture(frame as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let image = renderer.take_screenshot_capture(frame as u32).unwrap();
        let front = |x, y| {
            projected
                .depth_at(x, y)
                .is_some_and(|z| z > plane.depth_at(x, y) + 1e-7)
        };
        let mut samples = 0;
        for y in 4..124 {
            for x in 4..124 {
                let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                let expected = front(px, py);
                if [(-1., 0.), (1., 0.), (0., -1.), (0., 1.)]
                    .iter()
                    .any(|(dx, dy)| front(px + dx, py + dy) != expected)
                {
                    continue;
                }
                assert_eq!(
                    &image.rgba[(y * 128 + x) * 4..(y * 128 + x) * 4 + 4],
                    &if expected {
                        [255, 0, 0, 255]
                    } else {
                        [0, 0, 255, 255]
                    },
                    "frame {frame} z={z} at {x},{y}, depth {:?}",
                    projected.depth_at(px, py)
                );
                samples += 1;
            }
        }
        assert!(samples > 400, "frame {frame}: insufficient stable samples");
        let stats = renderer.take_resource_churn_stats();
        if frame > 0 {
            assert_eq!(stats.solid_geometry_upload_bytes, 0);
            assert_eq!(stats.solid_uniform_updates, 1);
        }
    }
}

#[cfg(all(feature = "shaders", feature = "3d"))]
#[test]
#[ignore = "requires a macOS Metal device"]
fn shader_composite_respects_overlay_domain_above_background() {
    use pax_runtime_api::{DepthPlane, ShaderEffect, ShaderInput, ShaderPass, ShaderProgram};
    static PROGRAM: ShaderProgram = ShaderProgram {
        label: "overlay composite",
        passes: &[ShaderPass {
            label: "identity",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p); }",
            parameters: &[],
            inputs: [ShaderInput::Subtree; 2],
            downsample: 1,
        }],
    };
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 64, 32, [1., 1.]),
        )
    })
    .expect("Metal backend");
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    renderer.set_viewport(64., 32., [1., 1.]);
    renderer.begin_node(1, 1, 0);
    renderer.fill_path(
        rect(0., 0., 64., 32.),
        Fill::Solid(Color::rgba(1., 0., 0., 1.)),
    );
    renderer.end_node(1);
    renderer.set_node_depth_plane(
        1,
        Some(DepthPlane {
            presentation_layer: 1,
            ..Default::default()
        }),
    );
    let effect = ShaderEffect {
        lighting: None,
        program: &PROGRAM,
        parameters: vec![vec![]],
        outset: 0.,
    };
    for (frame, domain) in [0, 2, 1, 0].into_iter().enumerate() {
        renderer.begin_shader_effect(
            2,
            2,
            &effect,
            Transform2D::identity(),
            (64., 32.),
            &[],
            &[3],
        );
        renderer.set_node_depth_plane(
            2,
            (domain > 0).then_some(DepthPlane {
                presentation_layer: domain,
                ..Default::default()
            }),
        );
        renderer.begin_node(3, 3, 0);
        renderer.fill_path(
            rect(8., 8., 48., 16.),
            Fill::Solid(Color::rgba(0., 0., 1., 1.)),
        );
        renderer.end_node(3);
        renderer.set_node_depth_plane(
            3,
            Some(DepthPlane {
                presentation_layer: 2,
                ..Default::default()
            }),
        );
        renderer.end_shader_effect();
        renderer.request_screenshot_capture(frame as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let pixels = renderer.take_screenshot_capture(frame as u32).unwrap();
        assert_pixel(
            &pixels,
            32,
            16,
            if domain == 0 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            },
        );
        assert_pixel(&pixels, 2, 16, [255, 0, 0, 255]);
    }
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn spatial_group_fade_keeps_hidden_surfaces_hidden_across_external_geometry() {
    use pax_runtime_api::{
        mesh3::{ConvexMesh, OpaqueMeshDraw},
        DepthPlane, OpacityScope,
    };
    let layer = MetalLayer::new();
    let mut backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 128, 128, [1., 1.]),
        )
    })
    .unwrap();
    backend.surface_config.usage.remove(TextureUsages::COPY_SRC);
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    let mesh = ConvexMesh::sphere(64, 32);
    let blue_plane = DepthPlane {
        presentation_layer: 0,
        coefficients: [0.15, 0., -20.],
        backface: false,
    };
    for frame in 0..36u32 {
        let g = [1., 0.5, 0.2, 0., 0.8, 1.][frame as usize % 6];
        let h = if frame < 12 { 1. } else { 0.65 };
        // First twelve frames change only opacity; subsequent poses invalidate
        // affected presence views while retaining mesh and clip-resource identity.
        let z = if frame < 12 {
            0.
        } else {
            (frame as f64 * 0.35).sin() * 24.
        };
        let poses = [
            [
                34.,
                0.,
                0.,
                0.,
                0.,
                36.,
                0.,
                0.,
                0.,
                0.,
                26.,
                0.,
                49.,
                64.,
                30. + z,
                1.,
            ],
            [
                34., 0., 0., 0., 0., 32., 0., 0., 0., 0., 22., 0., 78., 64., -40., 1.,
            ],
        ];
        for (index, pose) in poses.iter().enumerate() {
            let id = index as u32 + 1;
            renderer.begin_node(id, id as i32, 0);
            renderer.set_node_opacity_scopes(
                id,
                &[OpacityScope {
                    node_id: 100,
                    opacity: g,
                }],
            );
            renderer.draw_convex_mesh(
                &OpaqueMeshDraw {
                    mesh: mesh.clone(),
                    world: *pose,
                    surface: pax_runtime_api::mesh3::MeshProjection::new(*pose, false).unwrap(),
                    paint: pax_runtime_api::Color::RED.into(),
                    material: pax_runtime_api::ResolvedMaterial::Unlit,
                },
                if index == 0 {
                    Color::rgba(1., 0., 0., 1.)
                } else {
                    Color::rgba(0., 1., 0., 1.)
                },
                crate::Material::unlit(),
            );
            renderer.end_node(id);
        }
        if frame == 0 {
            renderer.begin_node(0, 0, 0);
            renderer.set_node_depth_plane(
                0,
                Some(DepthPlane {
                    presentation_layer: 0,
                    coefficients: [0., 0., -1000.],
                    backface: false,
                }),
            );
            renderer.fill_path(
                rect(0., 0., 128., 128.),
                Fill::Solid(Color::rgba(0., 0., 0., 1.)),
            );
            renderer.end_node(0);
            renderer.begin_node(3, 3, 0);
            renderer.set_node_depth_plane(
                3,
                Some(DepthPlane {
                    presentation_layer: 0,
                    coefficients: [0., 0., -75.],
                    backface: false,
                }),
            );
            renderer.fill_path(
                rect(22., 22., 84., 84.),
                Fill::Solid(Color::rgba(1., 1., 1., 1.)),
            );
            renderer.end_node(3);
            renderer.begin_node(4, 4, 0);
            renderer.set_node_depth_plane(4, Some(blue_plane));
            renderer.fill_path(
                rect(8., 8., 112., 112.),
                Fill::Solid(Color::rgba(0., 0., 1., 0.5)),
            );
            renderer.end_node(4);
        }
        renderer.set_node_opacity_scopes(
            3,
            &[OpacityScope {
                node_id: 100,
                opacity: g,
            }],
        );
        // Reparent the blue surface into the assembly in the final phase.
        // Its child opacity must become conditional on the parent being present.
        let nested = frame >= 24;
        let mut outside_scopes = vec![OpacityScope {
            node_id: 200,
            opacity: h,
        }];
        if nested {
            outside_scopes.insert(
                0,
                OpacityScope {
                    node_id: 100,
                    opacity: g,
                },
            );
        }
        renderer.set_node_opacity_scopes(4, &outside_scopes);
        renderer.request_screenshot_capture(frame);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let image = renderer.take_screenshot_capture(frame).unwrap();
        let red = mesh.posed(poses[0]).unwrap();
        let green = mesh.posed(poses[1]).unwrap();
        for (x, y) in [
            (49, 64),
            (72, 64),
            (88, 64),
            (54, 50),
            (38, 80),
            (28, 28),
            (110, 110),
            (3, 3),
        ] {
            let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
            let mut expected = [0.; 3];
            for present in [false, true] {
                for outside in [false, true] {
                    let weight = if nested && !present {
                        if outside {
                            continue;
                        }
                        (1. - g) as f64
                    } else {
                        (if present { g } else { 1. - g }) as f64
                            * (if outside { h } else { 1. - h }) as f64
                    };
                    let mut fragments = vec![(-1000., [0., 0., 0., 1.])];
                    if present {
                        if let Some(z) = red.depth_at(px, py) {
                            fragments.push((z, [1., 0., 0., 1.]));
                        }
                        if let Some(z) = green.depth_at(px, py) {
                            fragments.push((z, [0., 1., 0., 1.]));
                        }
                        if (22..106).contains(&x) && (22..106).contains(&y) {
                            fragments.push((-75., [1., 1., 1., 1.]));
                        }
                    }
                    if outside && (8..120).contains(&x) && (8..120).contains(&y) {
                        fragments.push((blue_plane.depth_at(px, py), [0., 0., 1., 0.5]));
                    }
                    fragments.sort_by(|a, b| a.0.total_cmp(&b.0));
                    let mut color = [0.; 3];
                    for (_, rgba) in fragments {
                        for c in 0..3 {
                            color[c] = rgba[c] * rgba[3] + color[c] * (1. - rgba[3]);
                        }
                    }
                    for c in 0..3 {
                        expected[c] += color[c] * weight;
                    }
                }
            }
            let actual = &image.rgba[(y * 128 + x) * 4..][..4];
            for c in 0..3 {
                assert!(
                    actual[c].abs_diff((expected[c] * 255.).round() as u8) <= 3,
                    "frame {frame}, pixel {x},{y}: {actual:?}, expected {expected:?}"
                );
            }
            assert!(actual[3] >= 253);
        }
        let stats = renderer.take_resource_churn_stats();
        assert_eq!(stats.spatial_fade_overflows, 0);
        assert!(stats.spatial_fade_renders <= 4);
        if frame > 0 {
            assert_eq!(stats.solid_geometry_upload_bytes, 0);
        }
        if (2..12).contains(&frame) {
            assert_eq!(
                stats.spatial_fade_renders, 0,
                "opacity-only updates must reuse both scene views"
            );
        }
        assert!(renderer.spatial_fade_capture_count() <= 8);
    }
    // Scope removal and physical-tile reuse must retire both capture residency
    // and admission state, even when the new tile reuses the same node IDs.
    for id in 1..=4 {
        renderer.set_node_opacity_scopes(id, &[]);
    }
    renderer.flush();
    assert_eq!(renderer.spatial_fade_capture_count(), 0);
    renderer.reset_retained_scene();
    renderer.begin_node(1, 1, 0);
    renderer.fill_path(
        rect(0., 0., 128., 128.),
        Fill::Solid(Color::rgba(0., 1., 0., 1.)),
    );
    renderer.end_node(1);
    renderer.request_screenshot_capture(99);
    renderer.flush();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    assert_pixel(
        &renderer.take_screenshot_capture(99).unwrap(),
        64,
        64,
        [0, 255, 0, 255],
    );
    assert_eq!(renderer.spatial_fade_capture_count(), 0);
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn spatial_fade_disjoint_components_and_overflow_are_bounded() {
    use pax_runtime_api::{
        mesh3::{ConvexMesh, OpaqueMeshDraw},
        DepthPlane, OpacityScope,
    };
    for dpr in [1., 2.] {
        let layer = MetalLayer::new();
        let backend = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer(
                layer.0.cast(),
                RenderConfig::new(true, (128. * dpr) as u32, (128. * dpr) as u32, [dpr, dpr]),
            )
        })
        .unwrap();
        let device = backend.device.clone();
        let mut renderer = WgpuRenderer::new(backend);
        renderer.set_viewport(128., 128., [dpr, dpr]);
        let pose = [
            3., 0., 0., 0., 0., 3., 0., 0., 0., 0., 3., 0., 12., 40., 20., 1.,
        ];
        renderer.begin_node(9, 9, 0);
        renderer.set_node_opacity_scopes(
            9,
            &[OpacityScope {
                node_id: 100,
                opacity: 0.5,
            }],
        );
        renderer.draw_convex_mesh(
            &OpaqueMeshDraw {
                mesh: ConvexMesh::sphere(16, 8),
                world: pose,
                surface: pax_runtime_api::mesh3::MeshProjection::new(pose, false).unwrap(),
                paint: pax_runtime_api::Color::RED.into(),
                material: pax_runtime_api::ResolvedMaterial::Unlit,
            },
            Color::rgba(1., 0., 0., 1.),
            crate::Material::unlit(),
        );
        renderer.end_node(9);
        for overlapping in [false, true] {
            for id in 0..4u32 {
                renderer.begin_node(id, id as i32, 0);
                renderer.set_node_depth_plane(
                    id,
                    Some(DepthPlane {
                        presentation_layer: 0,
                        coefficients: [0., 0., id as f64],
                        backface: false,
                    }),
                );
                renderer.set_node_opacity_scopes(
                    id,
                    &[OpacityScope {
                        node_id: 100 + id,
                        opacity: 0.5,
                    }],
                );
                renderer.fill_path(
                    rect(
                        if overlapping {
                            32.
                        } else {
                            id as f32 * 30. + 2.
                        },
                        20.,
                        24.,
                        60.,
                    ),
                    Fill::Solid(Color::rgba(1., 0., 0., 1.)),
                );
                renderer.end_node(id);
            }
            renderer.request_screenshot_capture(1);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let image = renderer.take_screenshot_capture(1).unwrap();
            let stats = renderer.take_resource_churn_stats();
            if overlapping {
                assert_eq!(stats.spatial_fade_overflows, 1);
                assert_eq!(stats.spatial_fade_renders, 0);
                assert_pixel(
                    &image,
                    (40. * dpr) as usize,
                    (40. * dpr) as usize,
                    [255, 0, 0, 255],
                );
            } else {
                assert_eq!(stats.spatial_fade_renders, 8);
                for x in [12, 42, 72, 102] {
                    assert_pixel(
                        &image,
                        (x as f32 * dpr) as usize,
                        (40. * dpr) as usize,
                        [128, 0, 0, 128],
                    );
                }
            }
        }
    }
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn spatial_fade_mirror_preserves_weights_across_repeated_capture_keys() {
    use capture::{CaptureBlend, CaptureKey};
    let layer = MetalLayer::new();
    let mut backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 32, 32, [1., 1.]),
        )
    })
    .unwrap();
    backend.surface_config.usage.remove(TextureUsages::COPY_SRC);
    backend.staging_belt = OrderedUploads::queued(
        backend.device.clone(),
        backend.queue.clone(),
        STAGING_BELT_CHUNK_SIZE,
    );
    backend.clear();
    backend.draw_weighted_captures(&[]);
    assert!(backend.pending_clear && backend.active_frame.is_none());

    let red = CaptureKey::SpatialVisibility(0, 1, 1);
    let blue = CaptureKey::SpatialVisibility(0, 1, 2);
    for (key, x, color) in [(red, 2., [255, 0, 0, 255]), (blue, 3., [0, 0, 255, 255])] {
        backend.begin_capture();
        draw_test_patch(&mut backend, x, color);
        backend.end_capture_rect(key, 1, (0, 0, 16, 16));
    }
    backend.request_screenshot_capture(1);
    backend.draw_weighted_captures(&[
        (red, 0.125, CaptureBlend::Replace),
        (blue, 0.5, CaptureBlend::Add),
        (red, 0.375, CaptureBlend::Add),
    ]);
    backend.present();
    backend
        .device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    let image = backend.take_screenshot_capture(1).unwrap();
    assert_pixel(&image, 6, 6, [128, 0, 128, 255]);
    assert_pixel(&image, 24, 6, [0; 4]);
}

#[cfg(feature = "3d")]
fn draw_faded_test_cube(renderer: &mut WgpuRenderer) {
    use pax_runtime_api::mesh3::{ConvexMesh, MeshProjection, OpaqueMeshDraw};
    let world = [
        4., 0., 0., 0., 0., 4., 0., 0., 0., 0., 4., 0., 8., 16., 20., 1.,
    ];
    renderer.begin_node(3, 3, 0);
    renderer.set_node_opacity_scopes(
        3,
        &[pax_runtime_api::OpacityScope {
            node_id: 30,
            opacity: 0.5,
        }],
    );
    renderer.draw_convex_mesh(
        &OpaqueMeshDraw {
            mesh: ConvexMesh::cube(),
            world,
            surface: MeshProjection::new(world, false).unwrap(),
            paint: pax_runtime_api::Color::RED.into(),
            material: pax_runtime_api::ResolvedMaterial::Unlit,
        },
        Color::rgba(1., 0., 0., 1.),
        crate::Material::unlit(),
    );
    renderer.end_node(3);
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn spatial_fade_shares_only_identical_uncached_scene_views() {
    use pax_runtime_api::{DepthPlane, OpacityScope};
    let (_layer, mut renderer, device) = retained_update_renderer(false);
    // The shared absence view must supply different backdrops to the two copies.
    for (id, x, color) in [
        (1, 0., Color::rgba(0., 0., 1., 1.)),
        (2, 16., Color::rgba(1., 0., 0., 1.)),
    ] {
        renderer.begin_node(id, id as i32, 0);
        renderer.fill_path(rect(x, 0., 16., 32.), Fill::Solid(color));
        renderer.end_node(id);
    }
    draw_faded_test_cube(&mut renderer);
    // Moving only the green panel leaves both cube views cached. Overlap
    // instead needs four distinct scenes, including both objects together.
    for (frame, x, opacity, misses, passes) in [
        (0, 20., 0.25, 4, 3),
        (1, 20., 0.75, 0, 0),
        (2, 17., 0.25, 2, 2),
        (3, 4., 0.25, 4, 4),
        (4, 20., 0.25, 4, 3),
    ] {
        if frame != 1 {
            renderer.begin_node(4, 4, 0);
            renderer.set_node_depth_plane(
                4,
                Some(DepthPlane {
                    coefficients: [0., 0., 40.],
                    ..Default::default()
                }),
            );
            renderer.fill_path(
                rect(x, 12., 8., 8.),
                Fill::Solid(Color::rgba(0., 1., 0., 1.)),
            );
            renderer.end_node(4);
        }
        renderer.set_node_opacity_scopes(
            4,
            &[OpacityScope {
                node_id: 40,
                opacity,
            }],
        );
        let before = renderer.spatial_visibility_pass_count();
        renderer.request_screenshot_capture(frame);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let image = renderer.take_screenshot_capture(frame).unwrap();
        assert_pixel(&image, 14, 16, [0, 0, 255, 255]);
        if frame == 3 {
            assert_pixel(&image, 8, 16, [96, 64, 96, 255]);
            assert_pixel(&image, 24, 16, [255, 0, 0, 255]);
        } else {
            assert_pixel(&image, 8, 16, [128, 0, 128, 255]);
            let green = if frame == 1 { 191 } else { 64 };
            assert_pixel(&image, x as usize + 1, 16, [255 - green, green, 0, 255]);
            if frame == 2 {
                assert_pixel(&image, 27, 16, [255, 0, 0, 255]);
            }
        }
        let stats = renderer.take_resource_churn_stats();
        assert_eq!(stats.spatial_fade_renders, misses, "frame {frame}");
        assert_eq!(stats.spatial_fade_cache_hits, 4 - misses, "frame {frame}");
        assert_eq!(
            renderer.spatial_visibility_pass_count() - before,
            passes,
            "frame {frame}"
        );
    }
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn spatial_fade_invalidates_coplanar_backdrop_order() {
    let (_layer, mut renderer, device) = retained_update_renderer(false);
    for (id, color) in [
        (1, Color::rgba(0., 1., 0., 1.)),
        (2, Color::rgba(0., 0., 1., 1.)),
    ] {
        renderer.begin_node(id, id as i32, 0);
        renderer.set_node_depth_plane(id, Some(Default::default()));
        renderer.fill_path(rect(0., 0., 32., 32.), Fill::Solid(color));
        renderer.end_node(id);
    }
    draw_faded_test_cube(&mut renderer);
    for (frame, expected) in [(0, [128, 0, 128, 255]), (1, [128, 128, 0, 255])] {
        if frame == 1 {
            assert!(renderer.update_node_orders(&[(1, 2), (2, 1)]));
        }
        renderer.request_screenshot_capture(frame);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        assert_pixel(
            &renderer.take_screenshot_capture(frame).unwrap(),
            8,
            16,
            expected,
        );
        assert_eq!(renderer.take_resource_churn_stats().spatial_fade_renders, 2);
    }
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn spatial_fade_reuses_opacity_but_invalidates_camera_projection_and_clip_planes() {
    use pax_runtime_api::{
        camera::{Camera, CameraProjection, CameraSpace},
        math::{Generic, Transform3, Vector3},
        mesh3::{ConvexMesh, MeshProjection, OpaqueMeshDraw},
        DepthPlane, OpacityScope,
    };
    type M = Transform3<Generic>;
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 128, 128, [1., 1.]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    let mesh = ConvexMesh::sphere(32, 16);
    let camera = Camera::new(
        Transform3::<Generic, CameraSpace>::identity(),
        CameraProjection::perspective((128., 128.), 1.2, 2., 20.).unwrap(),
    )
    .unwrap();
    let world = M::translate(Vector3::new(0., 0., -2.));
    let matrix = (camera.project_plane(M::identity()).unwrap().matrix() * world).coeffs();
    let plane = DepthPlane {
        presentation_layer: 0,
        coefficients: [0., 0., 0.9],
        backface: false,
    };
    renderer.begin_node(2, 2, 0);
    renderer.set_node_depth_plane(2, Some(plane));
    renderer.fill_path(
        rect(0., 0., 128., 128.),
        Fill::Solid(Color::rgba(0., 0., 1., 1.)),
    );
    renderer.end_node(2);
    for (frame, (clipped, pan, opacity)) in [
        (false, 0., 0.5),
        (false, 0., 0.25),
        (true, 0., 0.25),
        (false, 0., 0.5),
        (false, 24., 0.5),
        (false, 24., 0.25),
    ]
    .into_iter()
    .enumerate()
    {
        let projection = MeshProjection::new(matrix, clipped)
            .unwrap()
            .post_mapping(kurbo::Affine::translate((pan, 0.)).into());
        let projected = mesh.projected(projection, Some(kurbo::Rect::new(0., 0., 128., 128.)));
        renderer.begin_node(1, 1, 0);
        renderer.set_node_opacity_scopes(
            1,
            &[OpacityScope {
                node_id: 10,
                opacity,
            }],
        );
        renderer.draw_convex_mesh(
            &OpaqueMeshDraw {
                mesh: mesh.clone(),
                world: world.coeffs(),
                surface: projection,
                paint: pax_runtime_api::Color::RED.into(),
                material: pax_runtime_api::ResolvedMaterial::Unlit,
            },
            Color::rgba(1., 0., 0., 1.),
            crate::Material::unlit(),
        );
        renderer.end_node(1);
        renderer.request_screenshot_capture(frame as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let image = renderer.take_screenshot_capture(frame as u32).unwrap();
        let front = |x, y| projected.depth_at(x, y).is_some_and(|z| z > 0.9 + 1e-7);
        for y in (4..124).step_by(5) {
            for x in (4..124).step_by(5) {
                let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                let red = front(px, py);
                if [(-1., 0.), (1., 0.), (0., -1.), (0., 1.)]
                    .iter()
                    .any(|(dx, dy)| front(px + dx, py + dy) != red)
                {
                    continue;
                }
                let alpha = if red { opacity } else { 0. };
                assert_pixel(
                    &image,
                    x,
                    y,
                    [
                        (255. * alpha).round() as u8,
                        0,
                        (255. * (1. - alpha)).round() as u8,
                        255,
                    ],
                );
            }
        }
        let stats = renderer.take_resource_churn_stats();
        if frame > 0 {
            assert_eq!(stats.solid_geometry_upload_bytes, 0);
        }
        if frame == 1 || frame == 5 {
            assert_eq!(
                stats.spatial_fade_renders, 0,
                "opacity preserves both camera views"
            );
        } else {
            assert!(
                stats.spatial_fade_renders > 0,
                "camera/clip changes invalidate captures"
            );
        }
    }
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn receiver_bounded_solid_masks_match_full_tile_on_crossings_and_reversals() {
    use crate::{Stroke, StrokeCap, StrokeJoin, Transform2D};
    use pax_runtime_api::{
        mesh3::{ConvexMesh, MeshProjection, OpaqueMeshDraw},
        DepthPlane,
    };

    let render = |full_tile: bool, mirror: bool| {
        let layer = MetalLayer::new();
        let mut backend = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer(
                layer.0.cast(),
                RenderConfig::new(true, 128, 96, [1., 1.]),
            )
        })
        .unwrap();
        if mirror {
            backend.surface_config.usage.remove(TextureUsages::COPY_SRC);
        }
        let device = backend.device.clone();
        let mut renderer = WgpuRenderer::new(backend);
        renderer.force_ordered_spatial = true;
        renderer.full_tile_stencils = full_tile;
        let mesh = ConvexMesh::sphere(24, 12);
        for (id, x, color) in [
            (1, 42., Color::rgba(1., 0., 0., 1.)),
            (2, 79., Color::rgba(0., 1., 0., 1.)),
        ] {
            let pose = [
                32., 0., 0., 0., 0., 24., 0., 0., 0., 0., 18., 0., x, 48., 0., 1.,
            ];
            renderer.begin_node(id, id as i32, 0);
            renderer.draw_convex_mesh(
                &OpaqueMeshDraw {
                    mesh: mesh.clone(),
                    world: pose,
                    surface: MeshProjection::new(pose, false).unwrap(),
                    paint: pax_runtime_api::Color::RED.into(),
                    material: pax_runtime_api::ResolvedMaterial::Unlit,
                },
                color,
                crate::Material::unlit(),
            );
            renderer.end_node(id);
        }
        let mut frames = Vec::new();
        let mut reuses = 0;
        for (frame, x) in [-21.25, 18.375, 52.25, 91.875, 18.375, -21.25]
            .into_iter()
            .enumerate()
        {
            // Two coplanar siblings have different paint footprints on the same pair of solids.
            for id in [3, 4] {
                renderer.begin_node(id, id as i32, 0);
                renderer.set_node_depth_plane(id, Some(DepthPlane::default()));
                renderer.save();
                if id == 3 {
                    renderer.transform(Transform2D::new(2., 0.375, -0.625, 1.5, x, 28.75));
                    let mut path = Path::builder();
                    path.begin(point(-4., 12.));
                    path.line_to(point(12., -3.));
                    path.line_to(point(5., 15.));
                    path.end(false);
                    renderer.stroke_path(
                        path.build(),
                        Stroke {
                            fill: Fill::Solid(Color::rgba(0., 0., 1., 1.)),
                            weight: 6.,
                            cap: StrokeCap::Square,
                            join: StrokeJoin::Miter,
                        },
                    );
                } else {
                    renderer.fill_path(
                        rect(81.1 - x * 0.5, 50.4, 20.5, 21.75),
                        Fill::Solid(Color::rgba(1., 1., 0., 0.8)),
                    );
                }
                renderer.restore();
                renderer.end_node(id);
            }
            #[cfg(feature = "shaders")]
            {
                use pax_runtime_api::{ShaderEffect, ShaderInput, ShaderPass, ShaderProgram};
                static PROGRAM: ShaderProgram = ShaderProgram {
                    label: "aligned receiver",
                    passes: &[ShaderPass {
                        label: "constant output",
                        source: "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p); }",
                        parameters: &[],
                        inputs: [ShaderInput::SolidColor([255, 0, 255, 255]); 2],
                        downsample: 4,
                    }],
                };
                // A nonintegral layout extent paints to the next coarse sample.
                renderer.begin_shader_effect(
                    5,
                    5,
                    &ShaderEffect {
                        program: &PROGRAM,
                        parameters: vec![vec![]],
                        lighting: None,
                        outset: 0.,
                    },
                    Transform2D::translation(x + 10.25, 40.5),
                    (23.5, 17.5),
                    &[],
                    &[],
                );
                renderer.end_shader_effect();
                renderer.set_node_depth_plane(5, Some(DepthPlane::default()));
            }
            renderer.request_screenshot_capture(frame as u32);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            frames.push(renderer.take_screenshot_capture(frame as u32).unwrap().rgba);
            reuses += renderer.take_resource_churn_stats().solid_clip_reuses;
        }
        assert!(
            reuses > 0,
            "receiver motion must exercise cached stencil geometry"
        );
        frames
    };
    for mirror in [false, true] {
        let reference = render(true, mirror);
        assert!(
            reference[1] != reference[2],
            "motion must change visible pixels"
        );
        assert!(
            reference[1] == reference[4],
            "the reverse must revisit the same pose"
        );
        for (frame, (actual, expected)) in render(false, mirror).iter().zip(reference).enumerate() {
            let differences = actual
                .chunks_exact(4)
                .zip(expected.chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count();
            assert_eq!(differences, 0, "frame {frame}, capture mirror {mirror}");
        }
    }
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn contained_solid_masks_return_on_motion_clip_changes_and_removal() {
    use pax_runtime_api::{
        mesh3::{ConvexMesh, MeshProjection, OpaqueMeshDraw},
        DepthPlane,
    };
    let render = |reference: bool| {
        let layer = MetalLayer::new();
        let backend = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer(
                layer.0.cast(),
                RenderConfig::new(true, 96, 64, [1., 1.]),
            )
        })
        .unwrap();
        let device = backend.device.clone();
        let mut renderer = WgpuRenderer::new(backend);
        renderer.force_ordered_spatial = true;
        renderer.full_tile_stencils = reference;
        let mesh = ConvexMesh::cube();
        renderer.begin_node(3, 3, 0);
        renderer.set_node_depth_plane(3, Some(DepthPlane::default()));
        renderer.fill_path(
            rect(0., 0., 96., 64.),
            Fill::Solid(Color::rgba(0., 0., 1., 1.)),
        );
        renderer.end_node(3);
        let mut frames = Vec::new();
        for frame in 0..9 {
            let small_x = if frame == 1 { 81.25 } else { 54.25 };
            let large_z = if frame == 7 { -10. } else { 10. };
            for (id, x, rx, ry, z, color) in [
                (1, 48., 30., 22., large_z, Color::rgba(1., 0., 0., 1.)),
                (2, small_x, 5., 4., 20., Color::rgba(0., 1., 0., 1.)),
            ] {
                if id == 1 && frame == 5 {
                    renderer.remove_node(id);
                    continue;
                }
                let pose = [
                    rx, 0., 0., 0., 0., ry, 0., 0., 0., 0., 1., 0., x, 32., z, 1.,
                ];
                renderer.begin_node(id, id as i32, 0);
                renderer.save();
                if id == 1 && frame == 3 {
                    // The smaller box lies in a cutout of the larger box's silhouette.
                    let mut clip = Path::builder();
                    clip.begin(point(0., 0.));
                    for (x, y) in [(96., 0.), (96., 18.), (36., 18.), (36., 64.), (0., 64.)] {
                        clip.line_to(point(x, y));
                    }
                    clip.close();
                    renderer.clip(clip.build());
                }
                renderer.draw_convex_mesh(
                    &OpaqueMeshDraw {
                        mesh: mesh.clone(),
                        world: pose,
                        surface: MeshProjection::new(pose, false).unwrap(),
                        paint: pax_runtime_api::Color::RED.into(),
                        material: pax_runtime_api::ResolvedMaterial::Unlit,
                    },
                    color,
                    crate::Material::unlit(),
                );
                renderer.restore();
                renderer.end_node(id);
            }
            renderer.request_screenshot_capture(frame);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let image = renderer.take_screenshot_capture(frame).unwrap();
            assert_pixel(&image, small_x as usize, 32, [0, 255, 0, 255]);
            let beside_small = if matches!(frame, 3 | 5 | 7) {
                [0, 0, 255, 255]
            } else {
                [255, 0, 0, 255]
            };
            assert_pixel(&image, 48, 26, beside_small);
            let stats = renderer.take_resource_churn_stats();
            let masks = stats.solid_clip_preparations + stats.solid_clip_reuses;
            let expected = if matches!(frame, 5 | 7) {
                1
            } else if reference || frame == 1 || frame == 3 {
                2
            } else {
                1
            };
            assert_eq!(masks, expected, "frame {frame}, reference {reference}");
            frames.push(image.rgba);
        }
        frames
    };
    for (frame, (reference, actual)) in render(true).iter().zip(render(false)).enumerate() {
        assert!(
            reference == &actual,
            "mask pruning changed pixels at frame {frame}"
        );
    }
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn shared_solid_relations_reuse_stencils_and_retire_tile_dependencies() {
    use pax_runtime_api::{
        mesh3::{ConvexMesh, MeshProjection, OpaqueMeshDraw},
        visibility::{CoverageContext, Relations},
        DepthPlane,
    };
    use std::{cell::RefCell, rc::Rc};
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 128, 128, [1., 1.]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    // This test owns coverage/stencil fallback cache behavior.
    renderer.force_ordered_spatial = true;
    let relations = Rc::new(RefCell::new(Relations::default()));
    let context = |node, support| CoverageContext {
        node: (node, 1),
        support: (support, 1),
        domain: 4,
        relations: relations.clone(),
    };
    let mesh = ConvexMesh::sphere(16, 8);
    let pose = [
        40., 0., 0., 0., 0., 40., 0., 0., 0., 0., 30., 0., 64., 64., 0., 1.,
    ];
    for frame in 0..3 {
        renderer.begin_node(1, 1, 0);
        renderer.set_node_coverage_context(1, context(1, 1));
        renderer.save();
        renderer.clip(rect(if frame == 2 { 64. } else { 0. }, 0., 128., 128.));
        renderer.draw_convex_mesh(
            &OpaqueMeshDraw {
                mesh: mesh.clone(),
                world: pose,
                surface: MeshProjection::new(pose, false).unwrap(),
                paint: pax_runtime_api::Color::RED.into(),
                material: pax_runtime_api::ResolvedMaterial::Unlit,
            },
            Color::rgba(1., 0., 0., 1.),
            crate::Material::unlit(),
        );
        renderer.restore();
        renderer.end_node(1);
        for id in 2..8 {
            renderer.begin_node(id, id as i32, 0);
            renderer.set_node_coverage_context(id, context(id, 100));
            renderer.set_node_depth_plane(id, Some(DepthPlane::default()));
            renderer.fill_path(
                rect(0., 0., 128., 128.),
                Fill::Solid(if frame == 0 {
                    Color::rgba(0., 0., 1., 1.)
                } else {
                    Color::rgba(0., 1., 0., 1.)
                }),
            );
            renderer.end_node(id);
        }
        renderer.request_screenshot_capture(frame);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let capture = renderer.take_screenshot_capture(frame).unwrap();
        let pixel = |x: usize, y: usize| &capture.rgba[(y * 128 + x) * 4..(y * 128 + x) * 4 + 4];
        assert_eq!(
            pixel(48, 64),
            if frame == 2 {
                &[0, 255, 0, 255]
            } else {
                &[255, 0, 0, 255]
            }
        );
        let stats = renderer.take_resource_churn_stats();
        assert_eq!(
            relations.borrow().stats.evaluations,
            1,
            "six coplanar leaves and paint/clip updates share one geometric relation"
        );
        if frame == 1 {
            assert_eq!(stats.solid_clip_preparations, 0);
            assert!(stats.solid_clip_reuses >= 6);
            assert_eq!(stats.solid_geometry_upload_bytes, 0);
        } else {
            assert!(
                stats.solid_clip_preparations >= 6,
                "changed hard clip invalidates stencils"
            );
        }
    }
    assert_eq!(relations.borrow().residency().0, 1);
    drop(renderer);
    assert_eq!(
        relations.borrow().residency(),
        (0, 0),
        "tile destruction releases its chart"
    );
}

#[cfg(all(feature = "3d", feature = "shaders"))]
#[test]
#[ignore = "requires a macOS Metal device"]
fn spatial_captures_match_main_scene_depth_fades_and_retire() {
    use pax_runtime_api::{
        mesh3::{ConvexMesh, OpaqueMeshDraw},
        DepthPlane, OpacityScope, ShaderEffect, ShaderInput, ShaderPass, ShaderProgram,
    };
    static IDENTITY: ShaderProgram = ShaderProgram {
        label: "spatial capture identity",
        passes: &[ShaderPass {
            label: "identity",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p); }",
            parameters: &[],
            inputs: [ShaderInput::Subtree; 2],
            downsample: 1,
        }],
    };
    let mesh = ConvexMesh::sphere(64, 32);
    let mut references = Vec::new();
    for mode in 0..3 {
        let layer = MetalLayer::new();
        let backend = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer(
                layer.0.cast(),
                RenderConfig::new(true, 128, 96, [1., 1.]),
            )
        })
        .unwrap();
        let device = backend.device.clone();
        let mut renderer = WgpuRenderer::new(backend);
        for frame in 0..4 {
            if mode == 1 {
                renderer.begin_node(1, 0, 0);
                renderer.save();
                renderer.begin_alpha_source(Transform2D::identity(), 0.);
            } else if mode == 2 {
                renderer.begin_shader_effect(
                    1,
                    0,
                    &ShaderEffect {
                        lighting: None,
                        program: &IDENTITY,
                        parameters: vec![vec![]],
                        outset: 0.,
                    },
                    Transform2D::identity(),
                    (128., 96.),
                    &[],
                    &[11, 12, 13],
                );
            }
            // Retain the paint across the depth-only change on frame 1 and the
            // unchanged frame 2. The capture signature must include plane depth.
            if frame == 0 || frame == 3 || mode == 1 {
                let world = [
                    30.,
                    0.,
                    0.,
                    0.,
                    0.,
                    30.,
                    0.,
                    0.,
                    0.,
                    0.,
                    30.,
                    0.,
                    if frame == 3 { 80. } else { 54. },
                    48.,
                    0.,
                    1.,
                ];
                renderer.begin_node(11, 0, 0);
                renderer.draw_convex_mesh(
                    &OpaqueMeshDraw {
                        mesh: mesh.clone(),
                        world,
                        surface: pax_runtime_api::mesh3::MeshProjection::new(world, false).unwrap(),
                        paint: pax_runtime_api::Color::RED.into(),
                        material: pax_runtime_api::ResolvedMaterial::Unlit,
                    },
                    Color::rgba(1., 0., 0., 1.),
                    crate::Material::unlit(),
                );
                renderer.end_node(11);
                renderer.begin_node(12, 1, 0);
                renderer.fill_path(
                    rect(16., 20., 80., 50.),
                    Fill::Solid(Color::rgba(0., 1., 0., 1.)),
                );
                renderer.end_node(12);
                renderer.begin_node(13, 2, 0);
                renderer.fill_path(
                    rect(44., 8., 20., 80.),
                    Fill::Solid(Color::rgba(0., 0., 1., 1.)),
                );
                renderer.end_node(13);
            }
            renderer.set_node_depth_plane(
                12,
                Some(DepthPlane {
                    presentation_layer: 0,
                    coefficients: [0.8, 0., if frame == 0 { -45. } else { -20. }],
                    backface: false,
                }),
            );
            renderer.set_node_depth_plane(
                13,
                Some(DepthPlane {
                    presentation_layer: 0,
                    coefficients: [0., 0., 10.],
                    backface: false,
                }),
            );
            for id in [11, 12] {
                renderer.set_node_opacity_scopes(
                    id,
                    &[OpacityScope {
                        node_id: 10,
                        opacity: 0.5,
                    }],
                );
            }
            if mode == 1 {
                renderer.end_alpha_source();
                renderer.fill_path(
                    rect(0., 0., 128., 96.),
                    Fill::Solid(Color::rgba(1., 1., 1., 1.)),
                );
                renderer.restore();
                renderer.end_node(1);
            } else if mode == 2 {
                renderer.end_shader_effect();
            }
            renderer.request_screenshot_capture(frame);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let pixels = renderer.take_screenshot_capture(frame).unwrap();
            let stats = renderer.take_resource_churn_stats();
            if mode == 0 {
                references.push(pixels);
            } else {
                let expected = &references[frame as usize];
                // Interior samples avoid the extra texture sampling at silhouettes.
                for y in (24..68).step_by(7) {
                    for x in (22..92).step_by(7) {
                        let offset = (y * 128 + x) * 4;
                        for channel in if mode == 1 { 3..4 } else { 0..4 } {
                            let actual = pixels.rgba[offset + channel];
                            let wanted = expected.rgba[offset + channel];
                            assert!(actual.abs_diff(wanted) <= 2,
                                "mode {mode}, frame {frame}, ({x},{y}) channel {channel}: {actual} != {wanted}");
                        }
                    }
                }
                assert_eq!(
                    stats.alpha_source_renders + stats.effect_source_renders,
                    u64::from(frame != 2),
                    "capture redraw mode {mode} frame {frame}"
                );
                assert!(renderer.spatial_fade_capture_count() <= 4);
            }
        }
        for id in [1, 11, 12, 13] {
            renderer.remove_node(id);
        }
        renderer.flush();
        assert_eq!(renderer.alpha_source_resource_counts(), (0, 0, 0));
        assert_eq!(renderer.spatial_fade_capture_count(), 0);
        assert_eq!(renderer.spatial_capture_resource_counts(), (0, 0));
    }
}

#[cfg(all(feature = "3d", feature = "shaders"))]
#[test]
#[ignore = "requires a macOS Metal device"]
fn filtered_solid_uses_container_depth_against_outside_surfaces() {
    use pax_runtime_api::{
        math::{Generic, ProjectedPlane, Transform3},
        mesh3::{ConvexMesh, OpaqueMeshDraw},
        ShaderEffect, ShaderInput, ShaderPass, ShaderProgram,
    };
    static IDENTITY: ShaderProgram = ShaderProgram {
        label: "output plane",
        passes: &[ShaderPass {
            label: "identity",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p); }",
            parameters: &[],
            inputs: [ShaderInput::Subtree; 2],
            downsample: 1,
        }],
    };
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 96, 64, [1., 1.]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    let mesh = ConvexMesh::sphere(64, 32);
    for frame in 0..3 {
        // A shear leaves sampling XY unchanged while tilting the output depth.
        let projection = ProjectedPlane::new(
            Transform3::<Generic>::new([
                1.,
                0.,
                if frame == 2 { 1. } else { 0. },
                0.,
                0.,
                1.,
                0.,
                0.,
                0.,
                0.,
                1.,
                0.,
                0.,
                0.,
                if frame == 0 {
                    -10.
                } else if frame == 1 {
                    10.
                } else {
                    -48.
                },
                1.,
            ]),
            false,
        )
        .unwrap();
        renderer.begin_projected_shader_effect(
            1,
            1,
            &ShaderEffect {
                lighting: None,
                program: &IDENTITY,
                parameters: vec![vec![]],
                outset: 0.,
            },
            projection,
            (96., 64.),
            &[],
            &[2],
        );
        let world = [
            36., 0., 0., 0., 0., 24., 0., 0., 0., 0., 24., 0., 48., 32., 100., 1.,
        ];
        renderer.begin_node(2, 2, 0);
        renderer.draw_convex_mesh(
            &OpaqueMeshDraw {
                mesh: mesh.clone(),
                world,
                surface: pax_runtime_api::mesh3::MeshProjection::new(world, false).unwrap(),
                paint: pax_runtime_api::Color::RED.into(),
                material: pax_runtime_api::ResolvedMaterial::Unlit,
            },
            Color::rgba(1., 0., 0., 1.),
            crate::Material::unlit(),
        );
        renderer.end_node(2);
        renderer.end_shader_effect();
        renderer.begin_node(3, 3, 0);
        renderer.fill_path(
            rect(0., 0., 96., 64.),
            Fill::Solid(Color::rgba(0., 1., 0., 1.)),
        );
        renderer.end_node(3);
        renderer.request_screenshot_capture(frame);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let pixels = renderer.take_screenshot_capture(frame).unwrap();
        for x in [32, 64] {
            let front = frame == 1 || (frame == 2 && x > 48);
            assert_pixel(
                &pixels,
                x,
                32,
                if front {
                    [255, 0, 0, 255]
                } else {
                    [0, 255, 0, 255]
                },
            );
        }
    }
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn spatial_alpha_source_feather_matches_across_tiles_and_camera_clipping() {
    use pax_runtime_api::{
        camera::{Camera, CameraProjection, CameraSpace},
        math::{Generic, Transform3, Vector3},
        mesh3::{ConvexMesh, MeshProjection, OpaqueMeshDraw},
        OpacityScope,
    };
    type M = Transform3<Generic>;
    let mesh = ConvexMesh::sphere(32, 16);
    let camera = Camera::new(
        Transform3::<Generic, CameraSpace>::identity(),
        CameraProjection::perspective((96., 64.), 1.2, 1., 20.).unwrap(),
    )
    .unwrap();
    let view = camera.project_plane(M::identity()).unwrap().matrix();
    for z in [-4., -1.3] {
        for dpr in [1., 2.] {
            let mut frames = Vec::new();
            for (width, origin) in [(96., 0.), (48., 0.), (48., 48.)] {
                let layer = MetalLayer::new();
                let backend = pollster::block_on(unsafe {
                    RenderBackend::to_core_animation_layer(
                        layer.0.cast(),
                        RenderConfig::new(
                            true,
                            (width * dpr) as u32,
                            (64. * dpr) as u32,
                            [dpr, dpr],
                        ),
                    )
                })
                .unwrap();
                let device = backend.device.clone();
                let mut renderer = WgpuRenderer::new(backend);
                renderer.set_viewport(width, 64., [dpr, dpr]);
                renderer.transform(Transform2D::translation(-origin, 0.));
                renderer.begin_node(1, 0, 0);
                renderer.save();
                renderer.begin_alpha_source(Transform2D::identity(), 4.);
                renderer.begin_node(2, 0, 0);
                renderer.set_node_opacity_scopes(
                    2,
                    &[OpacityScope {
                        node_id: 10,
                        opacity: 0.6,
                    }],
                );
                let world =
                    M::translate(Vector3::new(0., 0., z)) * M::scale(Vector3::new(1.4, 0.9, 1.));
                renderer.draw_convex_mesh(
                    &OpaqueMeshDraw {
                        mesh: mesh.clone(),
                        world: world.coeffs(),
                        surface: MeshProjection::new((view * world).coeffs(), true).unwrap(),
                        paint: pax_runtime_api::Color::WHITE.into(),
                        material: pax_runtime_api::ResolvedMaterial::Unlit,
                    },
                    Color::rgba(1., 1., 1., 1.),
                    crate::Material::unlit(),
                );
                renderer.end_node(2);
                renderer.end_alpha_source();
                renderer.fill_path(
                    rect(0., 0., 96., 64.),
                    Fill::Solid(Color::rgba(1., 1., 1., 1.)),
                );
                renderer.restore();
                renderer.end_node(1);
                renderer.request_screenshot_capture(0);
                renderer.flush();
                device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                frames.push(renderer.take_screenshot_capture(0).unwrap());
            }
            let full = &frames[0];
            assert!(
                full.rgba.chunks_exact(4).any(|p| p[3] > 100),
                "source must be visible"
            );
            for (index, tile) in frames[1..].iter().enumerate() {
                for y in 0..tile.height as usize {
                    for x in 0..tile.width as usize {
                        let expected = full.rgba
                            [(y * full.width as usize + x + index * tile.width as usize) * 4 + 3];
                        let actual = tile.rgba[(y * tile.width as usize + x) * 4 + 3];
                        assert!(
                            actual.abs_diff(expected) <= 2,
                            "z {z} dpr {dpr} tile {index} ({x},{y}) {actual} != {expected}"
                        );
                    }
                }
            }
        }
    }
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn overlay_domain_stays_above_world_depth_and_reorders_retained_paint() {
    use pax_runtime_api::DepthPlane;
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 64, 32, [1.0, 1.0]),
        )
    })
    .expect("Metal backend");
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    renderer.set_viewport(64.0, 32.0, [1.0, 1.0]);
    for (id, z, color) in [
        (1, 10, Color::rgba(1.0, 0.0, 0.0, 1.0)),
        (2, -10, Color::rgba(0.0, 0.0, 1.0, 1.0)),
    ] {
        renderer.begin_node(id, z, 0);
        renderer.fill_path(rect(0.0, 0.0, 64.0, 32.0), Fill::Solid(color));
        renderer.end_node(id);
    }
    renderer.set_node_depth_plane(
        1,
        Some(DepthPlane {
            presentation_layer: 0,
            coefficients: [1.0, 0.0, 1_000_000.0],
            ..Default::default()
        }),
    );
    for (frame, domain) in [1, 0, 1].into_iter().enumerate() {
        renderer.set_node_depth_plane(
            2,
            Some(DepthPlane {
                presentation_layer: domain,
                ..Default::default()
            }),
        );
        renderer.request_screenshot_capture(frame as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let pixels = renderer.take_screenshot_capture(frame as u32).unwrap();
        for x in [8, 32, 56] {
            assert_pixel(
                &pixels,
                x,
                16,
                if domain == 1 {
                    [0, 0, 255, 255]
                } else {
                    [255, 0, 0, 255]
                },
            );
        }
    }
    renderer.set_node_depth_plane(
        2,
        Some(DepthPlane {
            presentation_layer: 1,
            ..Default::default()
        }),
    );
    renderer.begin_node(3, -20, 0);
    renderer.fill_path(
        rect(0.0, 0.0, 64.0, 32.0),
        Fill::Solid(Color::rgba(0.0, 1.0, 0.0, 1.0)),
    );
    renderer.end_node(3);
    renderer.begin_node(4, -30, 0);
    renderer.fill_path(
        rect(32.0, 0.0, 64.0, 32.0),
        Fill::Solid(Color::rgba(1.0, 1.0, 0.0, 1.0)),
    );
    renderer.end_node(4);
    renderer.set_node_depth_plane(
        4,
        Some(DepthPlane {
            presentation_layer: 3,
            ..Default::default()
        }),
    );
    for (frame, domain) in [2, 0, 2].into_iter().enumerate() {
        renderer.set_node_depth_plane(
            3,
            Some(DepthPlane {
                presentation_layer: domain,
                ..Default::default()
            }),
        );
        let capture = frame as u32 + 10;
        renderer.request_screenshot_capture(capture);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let pixels = renderer.take_screenshot_capture(capture).unwrap();
        assert_pixel(
            &pixels,
            8,
            16,
            if domain == 2 {
                [0, 255, 0, 255]
            } else {
                [0, 0, 255, 255]
            },
        );
        assert_pixel(&pixels, 56, 16, [255, 255, 0, 255]);
    }
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn overlay_domains_isolate_solid_depth_and_retire_composition_state() {
    use pax_runtime_api::{
        mesh3::{ConvexMesh, MeshProjection, OpaqueMeshDraw},
        DepthPlane,
    };
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 64, 64, [1.; 2]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    let mesh = ConvexMesh::sphere(32, 16);
    for (id, z, color) in [
        (1, 100., Color::rgba(1., 0., 0., 1.)),
        (2, -100., Color::rgba(0., 0., 1., 1.)),
    ] {
        let pose = [
            24., 0., 0., 0., 0., 24., 0., 0., 0., 0., 24., 0., 32., 32., z, 1.,
        ];
        renderer.begin_node(id, id as i32, 0);
        renderer.draw_convex_mesh(
            &OpaqueMeshDraw {
                mesh: mesh.clone(),
                world: pose,
                surface: MeshProjection::new(pose, false).unwrap(),
                paint: pax_runtime_api::Color::WHITE.into(),
                material: pax_runtime_api::ResolvedMaterial::Unlit,
            },
            color,
            crate::Material::unlit(),
        );
        renderer.end_node(id);
    }
    for (frame, domain) in [1, 0, 1].into_iter().enumerate() {
        renderer.set_node_depth_plane(
            2,
            Some(DepthPlane {
                presentation_layer: domain,
                ..Default::default()
            }),
        );
        renderer.request_screenshot_capture(frame as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let pixels = renderer.take_screenshot_capture(frame as u32).unwrap();
        assert_pixel(
            &pixels,
            32,
            32,
            if domain == 1 {
                [0, 0, 255, 255]
            } else {
                [255, 0, 0, 255]
            },
        );
    }
    renderer.begin_node(3, -100, 0);
    renderer.fill_path(
        rect(0., 0., 64., 64.),
        Fill::Solid(Color::rgba(0., 1., 0., 1.)),
    );
    renderer.end_node(3);
    renderer.set_node_depth_plane(
        3,
        Some(DepthPlane {
            presentation_layer: 2,
            ..Default::default()
        }),
    );
    renderer.request_screenshot_capture(3);
    renderer.flush();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    assert_pixel(
        &renderer.take_screenshot_capture(3).unwrap(),
        32,
        32,
        [0, 255, 0, 255],
    );
    renderer.remove_node(2);
    renderer.remove_node(3);
    renderer.flush();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    assert_eq!(renderer.spatial_capture_resource_counts(), (0, 0));
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn scene_lighting_shares_material_lights_and_reuses_unlit_sources() {
    use crate::{LightShape, Material, SceneLight, SceneLighting};
    use pax_runtime_api::{ShaderEffect, ShaderInput, ShaderLighting, ShaderPass, ShaderProgram};
    static PROGRAM: ShaderProgram = ShaderProgram {
        label: "scene-lit effect",
        passes: &[ShaderPass {
            label: "scene-lit.wgsl",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> {
                let source = sample_input0(p);
                if scene_light_count() == 0u { return source; }
                if p.x < 16.0 { return source; }
                let rgb = vec3<f32>(1.0) - exp(-scene_specular(p, vec3<f32>(0.0,0.0,1.0),32.0));
                return vec4<f32>(mix(source.rgb, rgb * source.a, 0.8), source.a);
            }",
            parameters: &[],
            inputs: [ShaderInput::Subtree; 2],
            downsample: 1,
        }],
    };
    for frosted in [false, true] {
        let layer = MetalLayer::new();
        let mut config = RenderConfig::new(true, 32, 32, [1., 1.]);
        config.required_limits = Some(wgpu::Limits {
            max_storage_buffers_per_shader_stage: 1,
            max_storage_buffer_binding_size: 128 * 1024 * 1024,
            ..wgpu::Limits::downlevel_webgl2_defaults()
        });
        let backend = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer(layer.0.cast(), config)
        })
        .unwrap();
        let device = backend.device.clone();
        let mut renderer = WgpuRenderer::new(backend);
        let light = SceneLight {
            shape: LightShape::Point,
            position: [116., 216., 64.],
            half_extent: [0.; 3],
            direction: [0., 0., -1.],
            color: Color::rgba(1., 0., 0., 1.),
            intensity: 4.,
            radius: 128.,
        };
        let mut lighting = SceneLighting {
            active: true,
            ambient_is_authored: true,
            ambient_intensity: 1.,
            surface_to_world: [1., 0., 0., 1., 100., 200.],
            lights: vec![
                SceneLight {
                    color: Color::rgba(0., 1., 0., 1.),
                    ..light
                },
                light,
            ],
            ..Default::default()
        };
        renderer.set_scene_lighting(lighting.clone());
        let mut effect_lighting = ShaderLighting::default();
        effect_lighting.light_mask = 2;
        effect_lighting.surface.origin = [100., 200., 0.];
        renderer.begin_shader_effect(
            10,
            0,
            &ShaderEffect {
                program: &PROGRAM,
                parameters: vec![vec![]],
                outset: 0.,
                lighting: Some(effect_lighting),
            },
            Transform2D::identity(),
            (32., 32.),
            &[],
            &[1],
        );
        renderer.begin_node(1, 0, 2);
        #[cfg(feature = "3d")]
        renderer.set_node_lighting_surface(1, Some(effect_lighting.surface));
        renderer.fill_path_with_material_and_opacity(
            rect(0., 0., 32., 32.),
            Fill::Solid(Color::rgba(0.1, 0.1, 0.1, 0.5)),
            if frosted {
                Material::custom(1., 0., 0., 64. / 88., Color::rgba(0., 0., 0., 1.), 0.)
                    .with_frosted(1.)
            } else {
                Material::unlit()
            },
            1.,
        );
        renderer.end_node(1);
        renderer.end_shader_effect();
        let capture = |renderer: &mut WgpuRenderer, id| {
            renderer.request_screenshot_capture(id);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            renderer.take_screenshot_capture(id).unwrap()
        };
        let pixel = |frame: &CapturedFrame, x: usize| -> [u8; 4] {
            frame.rgba[(16 * frame.width as usize + x) * 4..][..4]
                .try_into()
                .unwrap()
        };
        let red = capture(&mut renderer, 0);
        assert!(pixel(&red, 24)[0] > pixel(&red, 24)[2] + 40);
        assert!(
            (pixel(&red, 24)[3] as i32 - 128).abs() <= 1,
            "source alpha is retained"
        );
        if frosted {
            assert!(pixel(&red, 8)[0] > pixel(&red, 8)[2] + 40);
        } else {
            assert_eq!(pixel(&red, 8)[0], pixel(&red, 8)[2]);
        }
        renderer.take_resource_churn_stats();
        lighting.lights[1].color = Color::rgba(0., 0., 1., 1.);
        assert!(
            renderer.set_scene_lighting(lighting.clone()),
            "effect alone depends on its light"
        );
        let blue = capture(&mut renderer, 1);
        assert!(pixel(&blue, 24)[2] > pixel(&blue, 24)[0] + 40);
        if frosted {
            assert!(pixel(&blue, 8)[2] > pixel(&blue, 8)[0] + 40);
        }
        let stats = renderer.take_resource_churn_stats();
        assert_eq!(stats.effect_source_renders, u64::from(frosted));
        assert_eq!(stats.effect_source_cache_hits, u64::from(!frosted));
        assert_eq!(stats.effect_passes, 1);
        assert_eq!(stats.effect_pipeline_compilations, 0);
        assert_eq!(stats.effect_texture_allocations, 0);
        lighting.lights[0].position[0] += 100.;
        assert!(
            !renderer.set_scene_lighting(lighting.clone()),
            "out-of-scope lights do not invalidate"
        );
        let unchanged = capture(&mut renderer, 2);
        assert_eq!(blue.rgba, unchanged.rgba);
        lighting.lights[1].shape = LightShape::Strip;
        renderer.set_scene_lighting(lighting.clone());
        let strip = capture(&mut renderer, 3);
        assert_eq!(
            blue.rgba, strip.rgba,
            "zero-length strip matches point in both paths"
        );
        lighting.lights[1].position[0] += 1000.;
        assert!(renderer.set_scene_lighting(lighting.clone()));
        let dark = capture(&mut renderer, 4);
        assert_eq!(
            pixel(&dark, 24)[0],
            pixel(&dark, 24)[2],
            "radius applies to shader glints"
        );
        if frosted {
            assert_eq!(
                pixel(&dark, 8)[0],
                pixel(&dark, 8)[2],
                "radius applies to material sheen"
            );
        }
        lighting.lights[1].shape = LightShape::Directional;
        renderer.set_scene_lighting(lighting);
        let directional = capture(&mut renderer, 5);
        assert!(pixel(&directional, 24)[2] > pixel(&directional, 24)[0] + 60);
    }
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn incident_light_preserves_scoped_direction_distance_and_camera_side() {
    use crate::{LightShape, SceneLight, SceneLighting};
    use pax_runtime_api::{
        LightingSurface, ShaderEffect, ShaderInput, ShaderLighting, ShaderPass, ShaderProgram,
    };
    static PROBE: ShaderProgram = ShaderProgram {
        label: "incident light probe",
        passes: &[ShaderPass {
            label: "incident.wgsl",
            source: "fn effect(p: vec2<f32>) -> vec4<f32> {
                let l = scene_incident_light(p, firstTrailingBit(scene_light_mask()));
                let plane = scene_world_normal(vec3<f32>(0, 0, 1));
                let n = select(-plane, plane, dot(plane, scene_view_direction(p)) >= 0.0);
                let rear = dot(n, l.direction) < 0.0;
                let masked = scene_incident_light(p, 0u).rgb;
                let invalid = scene_incident_light(p, 8u).rgb;
                let rgb = vec3<f32>(select(l.rgb.b, 0.0, rear), select(0.0, l.rgb.b, rear),
                    select(l.distance / 64.0, 1.0, l.distance < 0.0));
                return vec4<f32>(rgb + masked + invalid, 1.0);
            }",
            parameters: &[],
            inputs: [ShaderInput::Subtree; 2],
            downsample: 1,
        }],
    };
    let (_layer, mut renderer, device) = retained_update_renderer(false);
    // Local X/Y lie in world Y/Z. A world-Z side test would fail all three poses.
    let effect = ShaderEffect {
        program: &PROBE,
        parameters: vec![vec![]],
        outset: 0.,
        lighting: Some(ShaderLighting {
            light_mask: 2,
            surface: LightingSurface {
                origin: [0.; 3],
                tangent_x: [0., 1., 0.],
                tangent_y: [0., 0., 1.],
                normal: [1., 0., 0.],
            },
        }),
    };
    let light = SceneLight {
        shape: LightShape::Point,
        position: [-32., 16.5, 16.5],
        half_extent: [0.; 3],
        direction: [1., 0., 0.],
        color: Color::rgba(0., 0., 1., 1.),
        intensity: 4.,
        radius: 64.,
    };
    renderer.begin_shader_effect(
        10,
        0,
        &effect,
        Transform2D::identity(),
        (32., 32.),
        &[],
        &[1],
    );
    renderer.begin_node(1, 0, 0);
    renderer.fill_path(
        rect(0., 0., 32., 32.),
        Fill::Solid(Color::rgba(1., 1., 1., 1.)),
    );
    renderer.end_node(1);
    renderer.end_shader_effect();
    for (id, (view, shape, expected)) in [
        ([1., 0., 0., 0.], LightShape::Point, [0, 255, 128, 255]),
        (
            [-80., 16.5, 16.5, 1.],
            LightShape::Strip,
            [255, 0, 128, 255],
        ),
        (
            [1., 0., 0., 0.],
            LightShape::Directional,
            [0, 255, 255, 255],
        ),
    ]
    .into_iter()
    .enumerate()
    {
        renderer.set_scene_lighting(SceneLighting {
            active: true,
            view,
            lights: vec![
                SceneLight {
                    color: Color::rgba(1., 0., 0., 1.),
                    ..light
                },
                SceneLight {
                    shape,
                    half_extent: [0., 20., 0.],
                    ..light
                },
            ],
            ..Default::default()
        });
        renderer.request_screenshot_capture(id as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        assert_pixel(
            &renderer.take_screenshot_capture(id as u32).unwrap(),
            16,
            16,
            expected,
        );
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn lighting_material_banks_preserve_both_uniform_tiers_at_browser_limits() {
    use crate::{Material, SceneLighting};
    let layer = MetalLayer::new();
    let mut config = RenderConfig::new(true, 66, 32, [1., 1.]);
    config.required_limits = Some(wgpu::Limits {
        max_storage_buffers_per_shader_stage: 1,
        max_storage_buffer_binding_size: 128 * 1024 * 1024,
        ..wgpu::Limits::downlevel_webgl2_defaults()
    });
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(layer.0.cast(), config)
    })
    .unwrap();
    let device = backend.device.clone();
    let context = Rc::clone(&backend.context);
    let mut renderer = WgpuRenderer::new(backend);
    renderer.set_scene_lighting(SceneLighting {
        active: true,
        ambient_is_authored: true,
        ambient_intensity: 0.,
        ..Default::default()
    });
    for count in [16, 17, 32, 33, 257, 512] {
        renderer.begin_node(1, 0, 0);
        for i in 0..count {
            renderer.fill_path_with_material_and_opacity(
                rect((i % 32) as f32 * 2., (i / 32) as f32 * 2., 2., 2.),
                Fill::Solid(Color::rgba(0., 0., 0., 1.)),
                Material::custom(
                    0.,
                    0.,
                    0.,
                    0.5,
                    Color::rgba(i as f32 / 511., 0., 0., 1.),
                    1.,
                ),
                1.,
            );
        }
        renderer.end_node(1);
        // An image keeps these draws on the retained path, where small material
        // tables actually use the compact shader and its 16-entry banks.
        renderer.begin_node(2, 1, 0);
        renderer.draw_image(
            "material-tier-pixel",
            0,
            &Image {
                rgba: vec![0, 0, 255, 255],
                pixel_width: 1,
                pixel_height: 1,
            },
            Box2D::new(point(64., 0.), point(66., 2.)),
        );
        renderer.end_node(2);
        renderer.request_screenshot_capture(count as u32);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let frame = renderer.take_screenshot_capture(count as u32).unwrap();
        assert_pixel(&frame, 65, 1, [0, 0, 255, 255]);
        for i in 0..count {
            assert_pixel(
                &frame,
                (i % 32) * 2,
                (i / 32) * 2,
                [(i as f32 / 511. * 255.).round() as u8, 0, 0, 255],
            );
        }
    }
    assert_eq!(context.vector_pipelines.borrow().len(), 2);
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn retained_unique_vector_fill_updates_reuse_gpu_buffers() {
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 64, 32, [1.0, 1.0]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    for frame in 0..7 {
        let (color, pixel) = match frame % 3 {
            0 => (Color::rgba(1.0, 0.0, 0.0, 1.0), [255, 0, 0, 255]),
            1 => (Color::rgba(0.0, 1.0, 0.0, 1.0), [0, 255, 0, 255]),
            _ => (Color::rgba(0.0, 0.0, 1.0, 1.0), [0, 0, 255, 255]),
        };
        renderer.begin_node(1, 0, 0);
        renderer.fill_path(rect(8.0, 8.0, 16.0, 16.0), Fill::Solid(color));
        if frame == 6 {
            // Growing the resource must still use the allocation fallback.
            renderer.fill_path(rect(32.0, 8.0, 16.0, 16.0), Fill::Solid(color));
        }
        renderer.end_node(1);
        renderer.request_screenshot_capture(frame);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let capture = renderer.take_screenshot_capture(frame).unwrap();
        assert_pixel(&capture, 16, 16, pixel);
        let stats = renderer.take_resource_churn_stats();
        if frame == 0 || frame == 6 {
            assert_eq!(stats.vector_resource_creates, 1);
        } else {
            assert_eq!(stats.vector_resource_updates, 1);
            assert_eq!(stats.vector_resource_creates, 0);
            assert_eq!(stats.vector_resource_recreates, 0);
            assert!(stats.vector_resource_update_bytes > 0);
        }
        if frame == 6 {
            assert_pixel(&capture, 40, 16, pixel);
        }
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn retained_shared_vector_fill_updates_preserve_other_surfaces() {
    let layers = [MetalLayer::new(), MetalLayer::new()];
    let mut context = None;
    let mut renderers: Vec<WgpuRenderer<'static>> = Vec::new();
    for layer in &layers {
        let (backend, shared) = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer_with_context(
                layer.0.cast(),
                RenderConfig::new(true, 32, 32, [1.0, 1.0]),
                context.clone(),
            )
        })
        .unwrap();
        context = Some(shared);
        let mut renderer = WgpuRenderer::new(backend);
        if let Some(first) = renderers.first() {
            renderer.share_vector_caches_from(first);
        }
        renderers.push(renderer);
    }
    for frame in 0..3 {
        let mut commands = super::attachments::CommandBatch::default();
        for (surface, renderer) in renderers.iter_mut().enumerate() {
            let color = match (surface, frame) {
                (0, 1) => Color::rgba(0.0, 1.0, 0.0, 1.0),
                (0, 2) => Color::rgba(0.0, 0.0, 1.0, 1.0),
                _ => Color::rgba(1.0, 0.0, 0.0, 1.0),
            };
            renderer.begin_node(1, 0, 0);
            renderer.fill_path(rect(8.0, 8.0, 16.0, 16.0), Fill::Solid(color));
            renderer.end_node(1);
            renderer.request_screenshot_capture(frame);
            renderer.flush_deferred();
            commands.append(&mut renderer.take_pending_command_buffers());
            let stats = renderer.take_resource_churn_stats();
            if surface == 0 && frame == 1 {
                assert_eq!(stats.vector_resource_creates, 1, "shared data needs a copy");
            } else if surface == 0 && frame == 2 {
                assert_eq!(stats.vector_resource_creates, 0);
                assert_eq!(stats.vector_resource_updates, 1);
            } else if surface == 1 {
                assert_eq!(stats.vector_resource_creates, 0);
            }
        }
        let context = context.as_ref().unwrap();
        context.submit_command_buffers(commands);
        context
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        for (surface, renderer) in renderers.iter_mut().enumerate() {
            renderer.complete_submitted_work();
            renderer.present_deferred_frame();
            let capture = renderer.take_screenshot_capture(frame).unwrap();
            let pixel = match (surface, frame) {
                (0, 1) => [0, 255, 0, 255],
                (0, 2) => [0, 0, 255, 255],
                _ => [255, 0, 0, 255],
            };
            assert_pixel(&capture, 16, 16, pixel);
        }
    }
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn adjacent_painter_bands_keep_crossing_depth_and_clip_order() {
    use pax_runtime_api::DepthPlane;

    let layer = MetalLayer::new();
    let config = || RenderConfig::new(true, 64, 48, [1., 1.]);
    let surface = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(layer.0.cast(), config())
    })
    .unwrap();
    let device = surface.device.clone();
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    for msaa in [false, true] {
        let render = |split: bool, mirror: bool, poses: &[(bool, bool, bool)]| {
            let mut tile = RenderBackend::to_texture(
                surface.shared_context(),
                TextureFormat::Rgba8Unorm,
                config().with_multisampling(msaa),
            )
            .unwrap();
            assert_eq!(tile.sample_count, if msaa { 4 } else { 1 });
            tile.enable_shared_surface_samples();
            tile.staging_belt = OrderedUploads::queued(
                tile.device.clone(),
                tile.queue.clone(),
                STAGING_BELT_CHUNK_SIZE,
            );
            if mirror {
                tile.surface_config.usage.remove(TextureUsages::COPY_SRC);
            }
            assert_eq!(tile.surface_supports_copy_src(), !mirror);
            let mut r = WgpuRenderer::new(tile);
            r.split_depth_bands = split;
            let mut frames = Vec::new();
            for (frame, &(reverse, crossing, masked)) in poses.iter().enumerate() {
                // Two ordered bands behind crossing opaque planes, three in front.
                // The perimeter exposes both rear draws, including their overlap.
                for id in 1..=8_u32 {
                    r.begin_node(id, 9 - id as i32, 0);
                    r.save();
                    if matches!(id, 2 | 5 | 8) {
                        let mut p = Path::builder();
                        let x = if reverse { 44.25 } else { 11.25 };
                        p.begin(point(1., 1.));
                        p.line_to(point(63., 3.));
                        p.line_to(point(x, 47.));
                        p.close();
                        r.clip(p.build());
                    }
                    if matches!(id, 3 | 5 | 7) {
                        r.clip(rect(4., 2., 52., 44.));
                    }
                    if masked && matches!(id, 5..=7) {
                        // The two planes switch masks, leaving a gap through both.
                        let x = if id == 7 { 36. } else { 0. };
                        r.clip_alpha(
                            vec![crate::AlphaMaskPaint {
                                path: rect(x, 0., 28., 48.),
                                transform: Transform2D::identity(),
                                fill: Fill::Solid(Color::rgba(1., 1., 1., 1.)),
                                opacity: 0.5,
                                composition: None,
                            }],
                            0.,
                        );
                    }
                    if id == 2 {
                        r.draw_image(
                            "ordered-band",
                            0,
                            &Image {
                                rgba: vec![210, 70, 45, 184],
                                pixel_width: 1,
                                pixel_height: 1,
                            },
                            Box2D::new(point(1., 1.), point(63., 47.)),
                        );
                    } else {
                        let (area, color) = match id {
                            1 => (rect(0., 0., 64., 48.), Color::rgba(0., 0.1, 0.8, 0.6)),
                            3 => (rect(8., 8., 48., 32.), Color::rgba(0., 1., 0., 1.)),
                            4 => (rect(8., 8., 48., 32.), Color::rgba(1., 0., 0., 1.)),
                            5 => (rect(3., 4., 58., 17.), Color::rgba(0., 0., 1., 0.6)),
                            6 => (rect(6., 9., 46., 14.), Color::rgba(1., 0.3, 0., 0.5)),
                            7 => (rect(12., 6., 46., 14.), Color::rgba(0., 0.5, 1., 0.5)),
                            _ => (rect(4., 5., 50., 17.), Color::rgba(1., 1., 0., 0.4)),
                        };
                        r.fill_path(area, Fill::Solid(color));
                    }
                    r.restore();
                    r.end_node(id);
                    r.set_node_depth_plane(
                        id,
                        Some(DepthPlane {
                            coefficients: match id {
                                1 => [0., 0., if reverse { -50. } else { -64. }],
                                2 => [0., 0., if reverse { -64. } else { -50. }],
                                3 if reverse => [-1., 0., 32.],
                                3 => [1., 0., -32.],
                                4 => [0., 0., 0.],
                                5 if crossing => [0.25, 0., 56.],
                                5 => [0., 0., 50.],
                                6 | 7 => [0., 0., 64.],
                                _ => [0., 0., 75.],
                            },
                            backface: reverse && matches!(id, 6 | 7),
                            presentation_layer: 0,
                        }),
                    );
                }
                #[cfg(feature = "shaders")]
                if masked {
                    use pax_runtime_api::{ShaderEffect, ShaderInput, ShaderPass, ShaderProgram};
                    static CYAN: ShaderProgram = ShaderProgram {
                        label: "unmasked band",
                        passes: &[ShaderPass {
                            label: "cyan",
                            source:
                                "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p); }",
                            parameters: &[],
                            inputs: [ShaderInput::SolidColor([0, 255, 255, 255]); 2],
                            downsample: 1,
                        }],
                    };
                    let effect = ShaderEffect {
                        program: &CYAN,
                        ..identity_filter()
                    };
                    // The front band must drop the previous alpha mask before this effect.
                    let placement = Transform2D::translation(16., 16.);
                    r.begin_shader_effect(9, 0, &effect, placement, (32., 12.), &[], &[]);
                    r.end_shader_effect();
                    r.set_node_depth_plane(
                        9,
                        Some(DepthPlane {
                            coefficients: [0., 0., 75.],
                            ..Default::default()
                        }),
                    );
                }
                r.request_screenshot_capture(frame as u32);
                r.flush_deferred();
                let mut batch = CommandBatch::default();
                assert!(r.append_completed_tile(&mut batch));
                r.submit_command_buffers(batch);
                r.complete_submitted_work();
                r.present_deferred_frame();
                device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                let image = r.take_screenshot_capture(frame as u32).unwrap();
                // An uncovered scan line witnesses both sides of the depth crossing.
                assert_pixel(&image, if reverse { 16 } else { 48 }, 30, [0, 255, 0, 255]);
                assert_pixel(&image, if reverse { 48 } else { 16 }, 30, [255, 0, 0, 255]);
                #[cfg(feature = "shaders")]
                if masked {
                    assert_pixel(&image, 32, 25, [0, 255, 255, 255]);
                }
                let stats = r.take_resource_churn_stats();
                assert_eq!(stats.opaque_depth_draws, 2);
                if crossing {
                    assert!(stats.spatial_clip_fragments > 0);
                } else {
                    assert_eq!(stats.spatial_clip_fragments, 0);
                    assert_eq!(r.spatial_capture_resource_counts().1, 0);
                    assert_eq!(stats.spatial_fragments, 5);
                    if !mirror {
                        assert_eq!(stats.spatial_paint_passes, if split { 5 } else { 2 });
                    }
                }
                frames.push(image.rgba);
            }
            frames
        };

        let poses = [
            (false, false, false),
            (true, false, false),
            (true, true, false),
            (false, false, false),
            (false, false, true),
        ];
        let oracle = render(true, false, &poses);
        assert_ne!(oracle[0], oracle[1]);
        assert_ne!(oracle[1], oracle[2]);
        assert_eq!(oracle[0], oracle[3]);
        let gap = (12 * 64 + 34) * 4;
        assert_ne!(&oracle[0][gap..gap + 4], &oracle[4][gap..gap + 4]);
        // Keep the split direct path as the oracle even when the mirror is
        // forced to use separate per-segment passes for a shared stencil.
        for (split, mirror) in [(false, false), (true, true), (false, true)] {
            let output = render(split, mirror, &poses);
            for (frame, (actual, expected)) in output.iter().zip(&oracle).enumerate() {
                let mismatch = actual.iter().zip(expected).position(|(a, b)| a != b);
                assert_eq!(
                    mismatch, None,
                    "msaa={msaa} split={split} mirror={mirror} frame={frame}"
                );
            }
        }
        let fresh = render(false, false, &[(true, false, false)]);
        assert!(fresh[0] == oracle[1], "reversal differs from a cold draw");
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn opaque_depth_clears_once_per_direct_batch_across_clip_changes() {
    use pax_runtime_api::DepthPlane;

    let layer = MetalLayer::new();
    let config = || RenderConfig::new(true, 32, 32, [1., 1.]);
    let surface = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(layer.0.cast(), config())
    })
    .unwrap();
    let device = surface.device.clone();
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    for multisampling in [false, true] {
        let mut tile = RenderBackend::to_texture(
            surface.shared_context(),
            TextureFormat::Rgba8Unorm,
            config().with_multisampling(multisampling),
        )
        .unwrap();
        assert!(tile.surface_supports_copy_src());
        assert_eq!(tile.sample_count, if multisampling { 4 } else { 1 });
        tile.enable_shared_surface_samples();
        tile.clear();
        tile.clear_solid_depth();
        assert!(tile.retained_encoder.is_none(), "standalone depth clear");
        let mut renderer = WgpuRenderer::new(tile);
        renderer.begin_node(2, 2, 0);
        renderer.fill_path(
            rect(0., 0., 32., 32.),
            Fill::Solid(Color::rgba(1., 0., 0., 1.)),
        );
        renderer.end_node(2);
        renderer.set_node_depth_plane(2, Some(DepthPlane::default()));

        for frame in 0..2 {
            // The near triangle draws first. Its depth must survive the stencil
            // pop before the far rectangle, but disappear when it moves away.
            let (edge, tip) = if frame == 0 { (0., 24.) } else { (32., 8.) };
            let mut clip = Path::builder();
            clip.begin(point(edge, 0.));
            clip.line_to(point(tip, 0.));
            clip.line_to(point(edge, 24.));
            clip.end(true);
            renderer.begin_node(1, 1, 0);
            renderer.save();
            renderer.clip(clip.build());
            renderer.fill_path(
                rect(0., 0., 32., 32.),
                Fill::Solid(Color::rgba(0., 1., 0., 1.)),
            );
            renderer.restore();
            renderer.end_node(1);
            renderer.set_node_depth_plane(
                1,
                Some(DepthPlane {
                    coefficients: [0., 0., 20.],
                    ..Default::default()
                }),
            );
            renderer.request_screenshot_capture(frame);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let pixels = renderer.take_screenshot_capture(frame).unwrap();
            assert_eq!(renderer.take_resource_churn_stats().opaque_depth_draws, 2);
            let (near, far) = if frame == 0 { (4, 28) } else { (28, 4) };
            assert_pixel(&pixels, near, 8, [0, 255, 0, 255]);
            assert_pixel(&pixels, far, 8, [255, 0, 0, 255]);
            assert_pixel(&pixels, 16, 28, [255, 0, 0, 255]);
        }
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn opaque_depth_matches_ordered_pixels_and_retains_parameters() {
    use pax_runtime_api::{DepthPlane, OpacityScope};
    let clip_path = || {
        let mut p = Path::builder();
        p.begin(point(4., 4.));
        for [x, y] in [[60., 4.], [60., 44.], [36., 44.], [36., 36.], [4., 36.]] {
            p.line_to(point(x, y));
        }
        p.close();
        p.build()
    };
    let render = |ordered: bool, mirror: bool, backdrop_alpha: f32| {
        let layer = MetalLayer::new();
        let mut backend = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer(
                layer.0.cast(),
                RenderConfig::new(true, 64, 48, [1., 1.]),
            )
        })
        .unwrap();
        // Exercise the browser upload transport, with several versions encoded
        // before a single submit. No version may use a later frame's depth.
        backend.staging_belt = OrderedUploads::queued(
            backend.device.clone(),
            backend.queue.clone(),
            STAGING_BELT_CHUNK_SIZE,
        );
        if mirror {
            backend.surface_config.usage.remove(TextureUsages::COPY_SRC);
        }
        // A warm tile may have presented transparent pixels before its first
        // real solid-depth pass. It must enter that pass with fresh scratch.
        let original_clear = std::mem::replace(&mut backend.clear_color, wgpu::Color::TRANSPARENT);
        backend.clear();
        backend.present();
        assert!(backend.multisampled_target.get().is_none());
        assert!(!backend.stencil_renderer.has_attachment());
        backend.clear_color = original_clear;
        let device = backend.device.clone();
        let mut renderer = WgpuRenderer::new(backend);
        renderer.force_ordered_spatial = ordered;
        let mut commands = CommandBatch::default();
        for frame in 0..9 {
            for id in 1..=3 {
                renderer.begin_node(id, id as i32, 0);
                renderer.save();
                renderer.clip(clip_path());
                renderer.fill_path(
                    rect(0., 0., 64., 48.),
                    Fill::Solid(match id {
                        1 => Color::rgba(0., 0., 0., backdrop_alpha),
                        2 => Color::rgba(1., 0., 0., if frame == 2 { 0.5 } else { 1. }),
                        _ => Color::rgba(0., if frame >= 3 { 1. } else { 0. }, 1., 1.),
                    }),
                );
                renderer.restore();
                renderer.end_node(id);
                renderer.set_node_depth_plane(
                    id,
                    Some(DepthPlane {
                        coefficients: match id {
                            1 => [0., 0., if frame == 7 { 10. } else { -100. }],
                            2 if frame < 4 || frame == 7 => [
                                if frame == 1 { -1. } else { 1. },
                                0.,
                                if frame == 1 { 32. } else { -32. },
                            ],
                            _ => [0., 0., 0.],
                        },
                        backface: frame == 5,
                        presentation_layer: 0,
                    }),
                );
                let scopes = [OpacityScope {
                    node_id: id,
                    opacity: 0.75,
                }];
                renderer.set_node_opacity_scopes(id, if frame == 6 { &scopes } else { &[] });
            }
            renderer.request_screenshot_capture(frame);
            renderer.flush_deferred();
            commands.append(&mut renderer.take_pending_command_buffers());
            let stats = renderer.take_resource_churn_stats();
            let depth =
                !ordered && frame != 2 && frame != 6 && !(frame == 7 && backdrop_alpha < 1.);
            assert_eq!(
                stats.opaque_depth_draws,
                if ordered || frame == 6 || (frame == 7 && backdrop_alpha < 1.) {
                    0
                } else if frame == 2 {
                    u64::from(backdrop_alpha == 1.)
                } else if backdrop_alpha == 1. {
                    3
                } else {
                    2
                }
            );
            if depth {
                assert_eq!(stats.spatial_fragments, u64::from(backdrop_alpha < 1.));
                assert_eq!(stats.solid_clip_preparations, 0);
                assert!(stats.opaque_depth_upload_bytes <= 3 * 32);
            }
            if frame == 1 {
                assert_eq!(stats.vector_geometry_rebuilds, 0);
                assert_eq!(stats.vector_resource_update_bytes, 0);
                assert_eq!(stats.vector_resource_creates, 0);
                if depth {
                    assert!(stats.opaque_depth_upload_bytes > 0);
                }
            }
            if frame == 3 {
                assert_eq!(
                    stats.vector_resource_creates, 0,
                    "depth cache must not prevent in-place paint updates"
                );
                assert_eq!(stats.vector_resource_recreates, 0);
            }
        }
        renderer.submit_command_buffers(commands);
        renderer.complete_submitted_work();
        renderer.present_deferred_frame();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        (0..9)
            .map(|i| renderer.take_screenshot_capture(i).unwrap().rgba)
            .collect::<Vec<_>>()
    };
    for backdrop_alpha in [1., 0.5] {
        let oracle = render(true, false, backdrop_alpha);
        for mirror in [false, true] {
            let depth = render(false, mirror, backdrop_alpha);
            for (frame, (actual, expected)) in depth.iter().zip(&oracle).enumerate() {
                // Skip only the intersection's one-pixel AA band: depth coverage is
                // per sample, whereas the painter introduces a tessellated stencil.
                for y in 0..48 {
                    for x in 0..64 {
                        if (31..=32).contains(&x) {
                            continue;
                        }
                        let i = (y * 64 + x) * 4;
                        for c in 0..4 {
                            assert!(
                                actual[i + c].abs_diff(expected[i + c]) <= 2,
                                "frame {frame}, mirror {mirror}, ({x},{y}), channel {c}: {} != {}",
                                actual[i + c],
                                expected[i + c]
                            );
                        }
                    }
                }
            }
        }
    }
}


#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn opaque_depth_preserves_rear_occlusion_with_edge_on_faces_and_tiles() {
    use pax_runtime_api::math::{Generic, ProjectedPlane, Transform3, Vector3};
    use pax_runtime_api::mesh3::{ConvexMesh, MeshProjection, OpaqueMeshDraw};
    type M = Transform3<Generic>;
    let translate = |x, y, z| M::translate(Vector3::new(x, y, z));
    for dpr in [1., 2.] {
        let layer = MetalLayer::new();
        let mut backend = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer(
                layer.0.cast(),
                RenderConfig::new(true, (128. * dpr) as u32, (96. * dpr) as u32, [dpr, dpr]),
            )
        })
        .unwrap();
        backend.staging_belt = OrderedUploads::queued(
            backend.device.clone(),
            backend.queue.clone(),
            STAGING_BELT_CHUNK_SIZE,
        );
        let device = backend.device.clone();
        let mut renderer = WgpuRenderer::new(backend);
        renderer.set_viewport(128., 96., [dpr, dpr]);
        let mesh = ConvexMesh::sphere(16, 8);
        let mut frame = 0;
        for origin in [0., 2048.] {
            renderer.set_surface_transform(Transform2D::translation(0., -origin));
            for scale in [0.83, 1.13] {
                for degrees in [0., 20., 90., 179.999, 180., 200., 270., 360.] {
                    let pose = translate(64.123, origin as f64 + 48.321, 600.)
                        * M::rotate_y(f64::to_radians(degrees))
                        * M::scale(Vector3::new(scale, scale, 1.));
                    // The horizontal cuboid faces are edge-on at every Y angle.
                    // Their screen-space inverse must not determine the depth range.
                    for (id, local, w, h, color) in [
                        (
                            1,
                            translate(-48., -32., 0.),
                            96.,
                            64.,
                            Color::rgba(0., 0., 1., 1.),
                        ),
                        (
                            2,
                            translate(-48., -32., -12.),
                            96.,
                            64.,
                            Color::rgba(0., 1., 0., 1.),
                        ),
                        (
                            3,
                            translate(-16., -8., 20.),
                            32.,
                            16.,
                            Color::rgba(1., 0., 0., 1.),
                        ),
                        (
                            4,
                            translate(-48., -32., -12.) * M::rotate_x(std::f64::consts::FRAC_PI_2),
                            96.,
                            12.,
                            Color::rgba(1., 0., 1., 1.),
                        ),
                        (
                            5,
                            translate(-48., 32., -12.) * M::rotate_x(std::f64::consts::FRAC_PI_2),
                            96.,
                            12.,
                            Color::rgba(1., 0., 1., 1.),
                        ),
                    ] {
                        let projection = ProjectedPlane::new(pose * local, false).unwrap();
                        renderer.begin_node(id, id as i32, 0);
                        renderer.set_node_depth_plane(id, projection.depth_plane());
                        renderer.save();
                        renderer.project(projection);
                        renderer.fill_path(rect(0., 0., w, h), Fill::Solid(color));
                        renderer.restore();
                        renderer.end_node(id);
                    }
                    let bead =
                        (pose * translate(-28., 0., -18.) * M::scale(Vector3::new(4., 4., 4.)))
                            .coeffs();
                    renderer.begin_node(6, 6, 0);
                    renderer.draw_convex_mesh(
                        &OpaqueMeshDraw {
                            mesh: mesh.clone(),
                            world: bead,
                            surface: MeshProjection::new(bead, false).unwrap(),
                            paint: pax_runtime_api::Color::WHITE.into(),
                            material: pax_runtime_api::ResolvedMaterial::Unlit,
                        },
                        Color::rgba(1., 1., 1., 1.),
                        crate::Material::unlit(),
                    );
                    renderer.end_node(6);
                    renderer.request_screenshot_capture(frame);
                    renderer.flush();
                    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                    let capture = renderer.take_screenshot_capture(frame).unwrap();
                    let pixel = |x: f32, y: f32, color| {
                        assert_pixel(&capture, (x * dpr) as usize, (y * dpr) as usize, color)
                    };
                    if degrees == 0. || degrees == 360. {
                        pixel(64., 48., [255, 0, 0, 255]);
                        pixel(64. - 28. * scale as f32, 48., [0, 0, 255, 255]);
                    } else if degrees == 180. || degrees == 179.999 {
                        pixel(64., 48., [0, 255, 0, 255]);
                        pixel(64. + 28. * scale as f32, 48., [255, 255, 255, 255]);
                    }
                    let stats = renderer.take_resource_churn_stats();
                    assert!(stats.opaque_depth_draws > 0);
                    if frame > 0 {
                        assert_eq!(stats.vector_geometry_rebuilds, 0);
                        assert_eq!(stats.vector_resource_update_bytes, 0);
                    }
                    frame += 1;
                }
            }
        }
    }
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn opaque_depth_keeps_translated_coplanar_decals_stable_during_rotation() {
    use pax_runtime_api::math::{Generic, ProjectedPlane, Transform3, Vector3};
    type M = Transform3<Generic>;
    let translate = |x, y, z| M::translate(Vector3::new(x, y, z));
    for dpr in [1., 2.] {
        let layer = MetalLayer::new();
        let backend = pollster::block_on(unsafe {
            RenderBackend::to_core_animation_layer(
                layer.0.cast(),
                RenderConfig::new(true, (128. * dpr) as u32, (96. * dpr) as u32, [dpr, dpr]),
            )
        })
        .unwrap();
        let device = backend.device.clone();
        let mut renderer = WgpuRenderer::new(backend);
        renderer.set_viewport(128., 96., [dpr, dpr]);
        renderer.set_surface_transform(Transform2D::translation(0., -2048.));
        for frame in 0..82 {
            let angle = -20. + (frame % 41) as f64 + if frame >= 41 { 180. } else { 0. };
            let pose = translate(64.123, 2096.321, 600.)
                * M::rotate_y(angle.to_radians())
                * M::scale(Vector3::new(0.83, 0.83, 1.));
            for (id, x, y, z, w, h, color) in [
                (1, -40., -28., -12., 80., 56., Color::rgba(0., 0., 1., 1.)),
                (2, -40., -28., 0., 80., 56., Color::rgba(0., 0., 1., 1.)),
                (3, -29.3, -17.7, 0., 12., 10., Color::rgba(1., 0., 0., 1.)),
                (4, -35.2, -23.1, 0., 65., 3., Color::rgba(0., 1., 0., 1.)),
            ] {
                let projection = ProjectedPlane::new(pose * translate(x, y, z), false).unwrap();
                renderer.begin_node(id, id as i32, 0);
                renderer.set_node_depth_plane(id, projection.depth_plane());
                renderer.save();
                renderer.project(projection);
                renderer.fill_path(rect(0., 0., w, h), Fill::Solid(color));
                renderer.restore();
                renderer.end_node(id);
            }
            renderer.request_screenshot_capture(frame);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let capture = renderer.take_screenshot_capture(frame).unwrap();
            for (x, y, front) in [
                (-23.3, -12.7, [255, 0, 0, 255]),
                (-2.7, -21.6, [0, 255, 0, 255]),
            ] {
                let m = pose.coeffs();
                let px = ((m[0] * x + m[4] * y + m[12]) * dpr as f64) as usize;
                let py = ((m[1] * x + m[5] * y + m[13] - 2048.) * dpr as f64) as usize;
                assert_pixel(
                    &capture,
                    px,
                    py,
                    if frame < 41 { front } else { [0, 0, 255, 255] },
                );
            }
            let stats = renderer.take_resource_churn_stats();
            assert_eq!(stats.opaque_depth_draws, 4);
            if frame > 0 {
                assert_eq!(stats.vector_geometry_rebuilds, 0);
                assert_eq!(stats.vector_resource_update_bytes, 0);
            }
        }
    }
}
#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn extruded_neck_intersection_matches_triangle_depth() {
    use pax_runtime_api::mesh3::extrusion::{extrude, ExtrusionSection};
    let mesh = extrude(
        ExtrusionSection::Ellipse,
        &[[0., 0.6], [0.35, 1.1], [0.8, 0.34], [1., 0.56]],
    )
    .unwrap();
    assert_opaque_mesh_intersection_and_retention(mesh);
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn extrusion_profile_uploads_only_uniforms_and_matches_cpu_pixels() {
    use pax_runtime_api::mesh3::{
        extrusion::{extrude, ExtrusionSection},
        MeshProjection, OpaqueMeshDraw,
    };
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 128, 128, [1., 1.]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    renderer.set_scene_lighting(crate::SceneLighting {
        active: true,
        ambient_is_authored: true,
        ambient_intensity: 0.22,
        lights: vec![crate::SceneLight {
            shape: crate::LightShape::Point,
            position: [20., 12., 94.],
            half_extent: [0.; 3],
            direction: [0., 0., -1.],
            color: Color::rgba(1., 1., 1., 1.),
            intensity: 1.6,
            radius: 430.,
        }],
        ..Default::default()
    });
    let world = [
        30., 0., 0., 0., 0., 10., 26., 0., 0., -34., 9., 0., 64., 65., 0., 1.,
    ];
    let mut reference = Vec::new();
    for baked in [true, false] {
        renderer.remove_node(1);
        for (frame, (kind, neck)) in [
            (ExtrusionSection::Ellipse, 0.48),
            (ExtrusionSection::Ellipse, 0.68),
            (ExtrusionSection::Rectangle, 0.48),
        ]
        .into_iter()
        .enumerate()
        {
            let mesh = extrude(kind, &[[0., 0.7], [0.35, 1.12], [0.8, neck], [1., 0.72]]).unwrap();
            let draw = OpaqueMeshDraw {
                mesh: if baked { mesh.baked() } else { mesh },
                world,
                surface: MeshProjection::new(world, false).unwrap(),
                paint: pax_runtime_api::Color::RED.into(),
                material: pax_runtime_api::ResolvedMaterial::Unlit,
            };
            renderer.begin_node(1, 1, 1);
            renderer.draw_convex_mesh(
                &draw,
                Color::rgba(0.85, 0.58, 0.37, 1.),
                crate::Material::matte(),
            );
            renderer.end_node(1);
            renderer.request_screenshot_capture(frame as u32);
            renderer.flush();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let pixels = renderer.take_screenshot_capture(frame as u32).unwrap().rgba;
            let stats = renderer.take_resource_churn_stats();
            if baked {
                reference.push(pixels);
                continue;
            }
            assert!(pixels.chunks_exact(4).any(|p| p[3] == 255));
            let max_error = pixels
                .iter()
                .zip(&reference[frame])
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap();
            assert!(max_error <= 1, "frame {frame}, channel error {max_error}");
            if frame == 1 {
                assert_eq!(stats.solid_geometry_upload_bytes, 0);
                assert_eq!(stats.solid_uniform_updates, 1);
            } else {
                assert!(stats.solid_geometry_upload_bytes > 0);
            }
        }
    }
}
#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn extrusion_tapered_cutout_matches_cpu_inner_wall_lighting() {
    use pax_runtime_api::mesh3::{
        extrusion::{SectionEdge, TriangulatedSection},
        MeshProjection, OpaqueMeshDraw,
    };

    let points = vec![
        [-1., -1.],
        [1., -1.],
        [1., 1.],
        [-1., 1.],
        [0.1, -0.4],
        [0.8, -0.4],
        [0.8, 0.4],
        [0.1, 0.4],
    ];
    let mut faces = Vec::new();
    let mut edges = Vec::new();
    for (i, [nx, ny]) in [[0., -1.], [1., 0.], [0., 1.], [-1., 0.]]
        .into_iter()
        .enumerate()
    {
        let a = i as u32;
        let b = (a + 1) % 4;
        faces.extend([[a, b, b + 4], [a, b + 4, a + 4]]);
        edges.push(SectionEdge {
            ends: [a, b],
            normals: [[nx, ny]; 2],
        });
        edges.push(SectionEdge {
            ends: [b + 4, a + 4],
            normals: [[-nx, -ny]; 2],
        });
    }
    let mesh = TriangulatedSection::new(points, faces, edges)
        .unwrap()
        .extrude(&[[0., 0.5], [1., 1.]])
        .unwrap();
    let (_layer, mut renderer, device) = retained_update_renderer(false);
    renderer.set_scene_lighting(crate::SceneLighting {
        active: true,
        ambient_is_authored: true,
        ambient_intensity: 0.1,
        lights: vec![crate::SceneLight {
            shape: crate::LightShape::Point,
            position: [24., 16., 40.],
            half_extent: [0.; 3],
            direction: [0., 0., -1.],
            color: Color::rgba(1., 1., 1., 1.),
            intensity: 1.,
            radius: 400.,
        }],
        ..Default::default()
    });
    let world = [
        15., 0., 0., 0., 0., 15., 0., 0., 0., 0., 3., 0., 16., 16., 0., 1.,
    ];
    let [cpu, gpu] = [mesh.baked(), mesh].map(|mesh| {
        renderer.begin_node(1, 1, 1);
        renderer.draw_convex_mesh(
            &OpaqueMeshDraw {
                mesh,
                world,
                surface: MeshProjection::new(world, false).unwrap(),
                paint: pax_runtime_api::Color::WHITE.into(),
                material: pax_runtime_api::ResolvedMaterial::Unlit,
            },
            Color::rgba(1., 1., 1., 1.),
            crate::Material::matte(),
        );
        renderer.end_node(1);
        renderer.request_screenshot_capture(0);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let frame = renderer.take_screenshot_capture(0).unwrap();
        renderer.remove_node(1);
        frame
    });
    // At y=16 the right hole boundary projects to x=22 at the back cap
    // and x=28 at the front. Its inward normal has signed support -0.8.
    // Sightlines at x=19 miss both caps and walls; x=23..26 sees the lit wall.
    for frame in [&cpu, &gpu] {
        assert_pixel(frame, 19, 16, [0; 4]);
    }
    for y in 14..18 {
        for x in 23..27 {
            let i = (32 * y + x) * 4;
            assert!(
                cpu.rgba[i] > 80 && cpu.rgba[i + 3] == 255,
                "CPU inner wall at ({x},{y})"
            );
            let expected = &cpu.rgba[i..i + 4];
            let actual = &gpu.rgba[i..i + 4];
            assert!(
                expected
                    .iter()
                    .zip(actual)
                    .all(|(a, b)| a.abs_diff(*b) <= 1),
                "inner wall at ({x},{y}): GPU {actual:?}, CPU {expected:?}"
            );
        }
    }
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn extrusion_gradient_matches_flat_caps_and_continues_down_a_tapered_wall() {
    use api::mesh3::{
        extrusion::{extrude, ExtrusionSection},
        MeshProjection, OpaqueMeshDraw, OpaqueMeshPaint, SectionLinearGradient,
    };
    use pax_runtime_api as api;
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 128, 128, [1., 1.]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let mut renderer = WgpuRenderer::new(backend);
    let capture = |renderer: &mut WgpuRenderer| {
        renderer.request_screenshot_capture(0);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        renderer.take_screenshot_capture(0).unwrap()
    };
    // Straddle the packed stop banks on both the flat storage buffer and
    // the extruded uniform. The last blue stop starts the wall's ramp.
    let stops = [
        (0., api::Color::RED),
        (24., api::Color::RED),
        (24., api::Color::BLUE),
        (24., api::Color::BLUE),
        (24., api::Color::BLUE),
        (64., api::Color::GREEN),
        (64., api::Color::GREEN),
        (64., api::Color::GREEN),
    ];
    let gpu_color = |color: &api::Color| Color {
        rgba: color.to_rgba_0_1().map(|c| c as f32),
    };
    renderer.begin_node(1, 0, 0);
    renderer.fill_path(
        rect(32., 32., 64., 64.),
        Fill::Gradient {
            gradient_type: crate::GradientType::Linear,
            pos: point(32., 32.),
            main_axis: Vector2D::new(64., 0.),
            off_axis: Vector2D::new(0., 64.),
            stops: stops
                .iter()
                .map(|(d, c)| crate::GradientStop {
                    color: gpu_color(c),
                    stop: *d,
                })
                .collect(),
        },
    );
    renderer.end_node(1);
    let flat = capture(&mut renderer);
    renderer.remove_node(1);

    let gradient = |first: api::Color| {
        let mut g = api::LinearGradient {
            start: (api::Size::ZERO(), api::Size::ZERO()),
            end: (api::Size::Percent(100.into()), api::Size::ZERO()),
            stops: stops
                .iter()
                .map(|(d, c)| {
                    api::GradientStop::get(c.clone(), api::Size::Pixels((*d as f64).into()))
                })
                .collect(),
        };
        g.stops[0].color = first.clone();
        g.stops[1].color = first;
        OpaqueMeshPaint::LinearGradient(Rc::new(
            SectionLinearGradient::resolve(&g, (64., 64.)).unwrap(),
        ))
    };
    let mesh = extrude(ExtrusionSection::Rectangle, &[[0., 0.5], [1., 1.5]]).unwrap();
    for baked in [false, true] {
        let mesh = if baked { mesh.baked() } else { mesh.clone() };
        let draw = |renderer: &mut WgpuRenderer, world, paint| {
            renderer.begin_node(2, 1, 0);
            renderer.draw_convex_mesh(
                &OpaqueMeshDraw {
                    mesh: mesh.clone(),
                    world,
                    surface: MeshProjection::new(world, false).unwrap(),
                    paint,
                    material: api::ResolvedMaterial::Unlit,
                },
                Color::rgba(1., 1., 1., 1.),
                crate::Material::unlit(),
            );
            renderer.end_node(2);
            capture(renderer)
        };
        // Give the facing cap the same screen footprint as the flat reference.
        for (scale, sign) in [(1.5, 1.), (0.5, -1.)] {
            let k = 32. / scale;
            let world = [
                k,
                0.,
                0.,
                0.,
                0.,
                k * sign,
                0.,
                0.,
                0.,
                0.,
                20. * sign,
                0.,
                64.,
                64.,
                0.,
                1.,
            ];
            let cap = draw(&mut renderer, world, gradient(api::Color::RED));
            for x in 34..94 {
                let i = (64 * 128 + x) * 4;
                let err = cap.rgba[i..i + 4]
                    .iter()
                    .zip(&flat.rgba[i..i + 4])
                    .map(|(a, b)| a.abs_diff(*b))
                    .max()
                    .unwrap();
                assert!(
                    err <= 1,
                    "cap at {x}, baked={baked}, z sign={sign}, error={err}"
                );
            }
        }
        // Facing the wall makes axial progress a known function of screen Y.
        // Sample both triangles and several intermediate widths along the taper.
        let wall = [
            32., 0., 0., 0., 0., 0., 24., 0., 0., -40., 0., 0., 64., 64., 0., 1.,
        ];
        let image = draw(&mut renderer, wall, gradient(api::Color::RED));
        for y in (30usize..99).step_by(5) {
            let scale = 1. + (64. - (y as f64 + 0.5)) / 80.;
            for x in 20usize..108 {
                let source = 0.5 + (x as f64 + 0.5 - 64.) / (64. * scale);
                if !(0.03..0.97).contains(&source) || (source - 0.375).abs() < 0.025 {
                    continue;
                }
                let i = (y * 128 + x) * 4;
                let j = (64 * 128 + (32. + 64. * source).floor() as usize) * 4;
                let err = image.rgba[i..i + 4]
                    .iter()
                    .zip(&flat.rgba[j..j + 4])
                    .map(|(a, b)| a.abs_diff(*b))
                    .max()
                    .unwrap();
                assert!(err <= 5, "wall at ({x}, {y}), baked={baked}, error={err}");
            }
        }
        renderer.take_resource_churn_stats();
        let edited = draw(&mut renderer, wall, gradient(api::Color::WHITE));
        assert_pixel(
            &image,
            44,
            64,
            api::Color::RED
                .to_rgba_0_1()
                .map(|c| (255. * c).round() as u8),
        );
        assert_pixel(&edited, 44, 64, [255; 4]);
        assert_eq!(
            renderer
                .take_resource_churn_stats()
                .solid_geometry_upload_bytes,
            0
        );
        renderer.remove_node(2);
    }
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn wide_compound_stencil_draws_the_last_triangle() {
    let layer = MetalLayer::new();
    let backend = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(
            layer.0.cast(),
            RenderConfig::new(true, 64, 64, [1., 1.]),
        )
    })
    .unwrap();
    let device = backend.device.clone();
    let errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = WgpuRenderer::new(backend);
    let mut clip = Path::builder();
    // Lyon emits the visible triangle after 66,000 vertices above the viewport.
    for i in 0..22_000 {
        let x = (i % 200) as f32 * 2.;
        let y = (i / 200) as f32 * 2. - 250.;
        clip.begin(point(x, y));
        clip.line_to(point(x + 1., y));
        clip.line_to(point(x, y + 1.));
        clip.end(true);
    }
    clip.begin(point(8., 8.));
    clip.line_to(point(60., 8.));
    clip.line_to(point(8., 60.));
    clip.end(true);
    renderer.begin_node(1, 1, 0);
    renderer.save();
    renderer.clip(clip.build());
    renderer.fill_path(
        rect(0., 0., 64., 64.),
        Fill::Solid(Color::rgba(1., 0., 0., 1.)),
    );
    renderer.restore();
    renderer.end_node(1);
    renderer.request_screenshot_capture(0);
    renderer.flush();
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let frame = renderer.take_screenshot_capture(0).unwrap();
    assert_pixel(&frame, 16, 16, [255, 0, 0, 255]);
    assert_pixel(&frame, 55, 55, [0; 4]);
    assert!(pollster::block_on(errors.pop()).is_none());
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn retiring_a_mask_keeps_shared_and_reused_drawing_ids() {
    const LEAF: u32 = 11;
    const A: u32 = 10;
    const B: u32 = 30;
    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];

    fn paint(renderer: &mut WgpuRenderer, id: u32, x: f32, width: f32, color: Color) {
        renderer.begin_node(id, id as i32, 0);
        renderer.fill_path(rect(x, 0., width, 32.), Fill::Solid(color));
        renderer.end_node(id);
    }

    fn mask(renderer: &mut WgpuRenderer, owner: u32, source: bool, install_receiver: bool) {
        renderer.begin_node(owner, 5, 0);
        renderer.save();
        renderer.begin_alpha_source(Transform2D::identity(), 0.);
        if source {
            paint(renderer, LEAF, 0., 32., Color::rgba(1., 1., 1., 1.));
        }
        renderer.end_alpha_source();
        renderer.end_node(owner);
        if install_receiver {
            let (x, color) = if owner == A {
                (0., Color::rgba(1., 0., 0., 1.))
            } else {
                (16., Color::rgba(0., 1., 0., 1.))
            };
            paint(renderer, owner + 1_000, x, 16., color);
        }
        renderer.begin_node(owner, 5, 0);
        renderer.restore();
        renderer.end_node(owner);
    }

    let (_layer, mut renderer, device) = retained_update_renderer(false);
    let mut revision = 0;
    let mut check = |renderer: &mut WgpuRenderer, left: [u8; 4], right: [u8; 4]| {
        submit_changed_scene(renderer);
        renderer.request_screenshot_capture(revision);
        renderer.flush();
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let image = renderer.take_screenshot_capture(revision).unwrap();
        revision += 1;
        for (i, rgba) in image.rgba.chunks_exact(4).enumerate() {
            assert_eq!(rgba, if i % 32 < 16 { &left } else { &right });
        }
    };
    paint(&mut renderer, 1, 0., 32., Color::rgba(0., 0., 1., 1.));
    submit_changed_scene(&mut renderer);
    // This tile receives the mask recording during a layer traversal, but
    // none of its retained draws samples it. Its displayed blue remains valid.
    mask(&mut renderer, A, true, false);
    renderer.flush_deferred();
    assert!(renderer.take_pending_command_buffers().is_empty());
    assert_eq!(renderer.alpha_source_resource_counts(), (0, 0, 0));
    mask(&mut renderer, A, true, true);
    mask(&mut renderer, B, true, true);
    check(&mut renderer, RED, GREEN);

    // Replacing either snapshot leaves the other receiver's source intact.
    mask(&mut renderer, A, false, false);
    check(&mut renderer, BLUE, GREEN);
    mask(&mut renderer, A, true, false);
    mask(&mut renderer, B, false, false);
    check(&mut renderer, RED, BLUE);

    // Editing the current detached drawing in place cannot expose it as ordinary paint.
    let right = |r: &mut WgpuRenderer| paint(r, LEAF, 16., 16., Color::rgba(0., 1., 0., 1.));
    right(&mut renderer);
    check(&mut renderer, BLUE, BLUE);

    // Explicit removal permits ordinary reuse while A's old snapshot still exists.
    renderer.remove_node(LEAF);
    right(&mut renderer);
    mask(&mut renderer, A, false, false);
    check(&mut renderer, BLUE, GREEN);

    // A prior snapshot must also release its claim if the reused ID returns to B.
    mask(&mut renderer, A, true, false);
    renderer.remove_node(LEAF);
    right(&mut renderer);
    mask(&mut renderer, B, true, false);
    mask(&mut renderer, A, false, false);
    check(&mut renderer, BLUE, GREEN);

    // Pruning the last receiver retires the detached draw and permits a fresh ID reuse.
    renderer.remove_node(A + 1_000);
    renderer.remove_node(B + 1_000);
    check(&mut renderer, BLUE, BLUE);
    assert_eq!(renderer.alpha_source_resource_counts(), (0, 0, 0));
    right(&mut renderer);
    check(&mut renderer, BLUE, GREEN);
    // Taking an existing ordinary drawing into an unused source must erase
    // the pixels it had already contributed to the tile.
    mask(&mut renderer, A, true, false);
    check(&mut renderer, BLUE, BLUE);

    // Both draws reference the tile's binding for this image. A new image
    // version recorded inside an unused source can change the ordinary draw.
    let image = |renderer: &mut WgpuRenderer, id, revision, rgba: [u8; 4]| {
        renderer.begin_node(id, 500, 0);
        renderer.draw_image(
            "shared-mask-image",
            revision,
            &Image {
                rgba: rgba.to_vec(),
                pixel_width: 1,
                pixel_height: 1,
            },
            Box2D::new(point(0., 0.), point(32., 32.)),
        );
        renderer.end_node(id);
    };
    image(&mut renderer, 60, 1, RED);
    check(&mut renderer, RED, RED);
    renderer.begin_node(A, 5, 0);
    renderer.save();
    renderer.begin_alpha_source(Transform2D::identity(), 0.);
    image(&mut renderer, LEAF, 2, GREEN);
    renderer.end_alpha_source();
    renderer.restore();
    renderer.end_node(A);
    check(&mut renderer, GREEN, GREEN);
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn retained_tiles_reuse_resolved_samples_in_one_ordered_submission() {
    check_ordered_sample_reuse(true, true);
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn retained_tiles_reuse_resolved_samples_with_eager_stencil() {
    check_ordered_sample_reuse(false, true);
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn retained_tiles_share_single_sample_stencil_without_color_storage() {
    check_ordered_sample_reuse(false, false);
    check_ordered_sample_reuse(true, false);
}

fn check_ordered_sample_reuse(reduced: bool, multisampling: bool) {
    let layer = MetalLayer::new();
    let config = || {
        RenderConfig::new(true, 32, 32, [1., 1.])
            .with_reduced_attachment_memory(reduced)
            .with_multisampling(multisampling)
    };
    let surface = pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer(layer.0.cast(), config())
    })
    .unwrap();
    let device = surface.device.clone();
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let mut tiles = [0, 1].map(|_| {
        let backend = RenderBackend::to_texture(
            surface.shared_context(),
            TextureFormat::Rgba8Unorm,
            config(),
        )
        .unwrap();
        let mut tile = WgpuRenderer::new(backend);
        tile.enable_shared_surface_samples();
        tile
    });
    let frames = if cfg!(feature = "3d") { 6 } else { 4 };
    for frame in 0usize..frames {
        let clipped = frame >= 2;
        let mut batch = CommandBatch::default();
        for side in 0usize..2 {
            let tile = &mut tiles[side ^ (frame % 2)];
            let red = side == 0;
            tile.begin_node(1, 0, 0);
            #[cfg(feature = "3d")]
            if frame >= 4 {
                tile.set_node_depth_plane(1, Some(pax_runtime_api::DepthPlane::default()));
            }
            tile.save();
            if clipped {
                // A full-width fill tests both nested stencil increments.
                // Any leftover values from the opposite tile affect the
                // second draw even though the color buffer was cleared.
                for width in [32., 16.] {
                    let mut path = Path::builder();
                    let (edge, tip) = if red { (0., width) } else { (32., 32. - width) };
                    path.begin(point(edge, 0.));
                    path.line_to(point(tip, 0.));
                    path.line_to(point(edge, width));
                    path.end(true);
                    tile.clip(path.build());
                }
            }
            tile.fill_path(
                if clipped {
                    rect(0., 0., 32., 32.)
                } else {
                    rect(if red { 0. } else { 24. }, 0., 8., 32.)
                },
                Fill::Solid(if red {
                    Color::rgba(1., 0., 0., 1.)
                } else {
                    Color::rgba(0., 1., 0., 1.)
                }),
            );
            tile.restore();
            tile.end_node(1);
            tile.request_screenshot_capture(frame as u32);
            tile.flush_deferred();
            assert!(tile.append_completed_tile(&mut batch));
            assert!(!tile.append_completed_tile(&mut batch));
            assert_eq!(
                tile.try_release_surface_scratch(),
                SurfaceScratchRelease::Busy
            );
        }
        // Both resolves are queued, neither drawable has been submitted or presented.
        assert_ne!(
            tiles[0].output_texture().unwrap(),
            tiles[1].output_texture().unwrap()
        );
        let stencil_bytes = if cfg!(feature = "3d") { 4 } else { 1 };
        let color_bytes = if multisampling { 4 } else { 0 };
        let samples = if multisampling { 4 } else { 1 };
        let depth_bytes = if clipped || !reduced {
            stencil_bytes
        } else {
            0
        };
        for tile in &tiles {
            assert_eq!(tile.output_revision(), frame as u64);
            assert_eq!(tile.exclusive_surface_scratch_bytes(), 0, "frame {frame}");
            assert_eq!(
                tile.surface_scratch_bytes(),
                32 * 32 * samples * (color_bytes + depth_bytes) / 2
            );
        }
        tiles[0].submit_command_buffers(batch);
        for tile in &mut tiles {
            tile.complete_submitted_work();
        }
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        for side in 0usize..2 {
            let tile = &mut tiles[side ^ (frame % 2)];
            tile.present_deferred_frame();
            let pixels = tile.take_screenshot_capture(frame as u32).unwrap();
            assert_pixel(&pixels, 13, 7, [0; 4]);
            assert_pixel(&pixels, 18, 7, [0; 4]);
            assert_pixel(
                &pixels,
                4,
                8,
                if side == 0 { [255, 0, 0, 255] } else { [0; 4] },
            );
            assert_pixel(
                &pixels,
                28,
                8,
                if side == 1 { [0, 255, 0, 255] } else { [0; 4] },
            );
        }
    }
    assert!(pollster::block_on(scope.pop()).is_none());
}
