//! Opt-in Metal coverage: cargo test -p pax-gpu shared_image_textures -- --ignored
use super::*;
use crate::{point, Color, Fill, Image, Path, Transform2D, WgpuRenderer};
use objc2::{
    msg_send,
    runtime::{AnyClass, AnyObject},
};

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

fn backend(
    layer: &MetalLayer,
    context: Option<SharedGpuContext>,
) -> (RenderBackend<'static>, SharedGpuContext) {
    pollster::block_on(unsafe {
        RenderBackend::to_core_animation_layer_with_context(
            layer.0.cast(),
            RenderConfig::new(true, 32, 32, [1.0, 1.0]),
            context,
        )
    })
    .expect("Metal backend")
}

fn draw(
    renderer: &mut WgpuRenderer,
    version: u64,
    rgba: [u8; 4],
    x: f32,
    opacity: f32,
    clipped: bool,
) {
    renderer.begin_node(1, 0, 0);
    renderer.save();
    if clipped {
        renderer.clip(rect(x + 4.0, 0.0, 8.0, 32.0));
    }
    renderer.draw_image_with_opacity(
        "artwork",
        version,
        &Image {
            rgba: rgba.to_vec(),
            pixel_width: 1,
            pixel_height: 1,
        },
        Box2D::new(point(x, 0.0), point(x + 16.0, 32.0)),
        opacity,
    );
    renderer.restore();
    renderer.end_node(1);
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Path {
    let mut path = Path::builder();
    path.begin(point(x, y));
    path.line_to(point(x + w, y));
    path.line_to(point(x + w, y + h));
    path.line_to(point(x, y + h));
    path.end(true);
    path.build()
}

fn capture(renderer: &mut WgpuRenderer, device: &wgpu::Device) -> CapturedFrame {
    renderer.request_screenshot_capture(1);
    renderer.flush();
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("GPU completion");
    renderer.take_screenshot_capture(1).expect("capture")
}
fn pixel(frame: &CapturedFrame, x: usize) -> &[u8] {
    let offset = (16 * frame.width as usize + x) * 4;
    &frame.rgba[offset..offset + 4]
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn shared_image_textures_bounded_residency_survives_last_tile_retirement() {
    let layer_a = MetalLayer::new();
    let layer_b = MetalLayer::new();
    let (a, context) = backend(&layer_a, None);
    *context.image_textures.borrow_mut() = ImageTextureCache::with_retention_budget(true, 4);
    let mut a = WgpuRenderer::new(a);
    draw(&mut a, 1, [255, 0, 0, 255], 0.0, 1.0, false);
    assert_eq!(
        pixel(&capture(&mut a, &context.device), 8),
        &[255, 0, 0, 255]
    );
    drop(a);
    assert_eq!(context.image_textures.borrow().retained_bytes(), 4);

    let (b, _) = backend(&layer_b, Some(context.clone()));
    let mut b = WgpuRenderer::new(b);
    draw(&mut b, 1, [255, 0, 0, 255], 0.0, 0.5, true);
    let stats = b.take_resource_churn_stats();
    assert_eq!((stats.texture_creates, stats.texture_cache_hits), (0, 1));
    let frame = capture(&mut b, &context.device);
    assert!(pixel(&frame, 8)[3].abs_diff(128) <= 1);
    assert_eq!(pixel(&frame, 1), &[0, 0, 0, 0]);
    drop(b);
    *context.image_textures.borrow_mut() = ImageTextureCache::with_retention_budget(true, 0);
    assert_eq!(context.image_textures.borrow().live_count(), 0);
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn shared_image_textures_residency_eviction_preserves_active_versions() {
    let layer_a = MetalLayer::new();
    let layer_b = MetalLayer::new();
    let (a, context) = backend(&layer_a, None);
    *context.image_textures.borrow_mut() = ImageTextureCache::with_retention_budget(true, 4);
    let (b, _) = backend(&layer_b, Some(context.clone()));
    let mut a = WgpuRenderer::new(a);
    let mut b = WgpuRenderer::new(b);
    draw(&mut a, 1, [255, 0, 0, 255], 0.0, 1.0, false);
    draw(&mut b, 2, [0, 255, 0, 255], 0.0, 1.0, false);
    assert_eq!(context.image_textures.borrow().retained_bytes(), 4);
    assert_eq!(context.image_textures.borrow().live_count(), 2);
    assert_eq!(
        pixel(&capture(&mut a, &context.device), 8),
        &[255, 0, 0, 255]
    );
    assert_eq!(
        pixel(&capture(&mut b, &context.device), 8),
        &[0, 255, 0, 255]
    );
    drop(a);
    assert_eq!(context.image_textures.borrow().live_count(), 1);
    drop(b);
    assert_eq!(context.image_textures.borrow().live_count(), 1);
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn shared_image_textures_residency_lru_dimensions_and_oversize() {
    let layer = MetalLayer::new();
    let (backend, context) = backend(&layer, None);
    *context.image_textures.borrow_mut() = ImageTextureCache::with_retention_budget(true, 8);
    let request = |key: &str, version: u64, width: u32| {
        let (binding, uploaded) = backend.create_cached_texture(
            key,
            version,
            &[255, 0, 0, 255].repeat(width as usize),
            width,
            1,
        );
        drop(binding);
        assert!(context.image_textures.borrow().retained_bytes() <= 8);
        uploaded
    };
    assert!(request("a", 1, 1));
    assert!(request("b", 1, 1));
    assert!(!request("a", 1, 1)); // Touch A, making B the eviction candidate.
    assert!(request("c", 1, 1));
    assert!(!request("a", 1, 1));
    assert!(request("b", 1, 1));
    assert!(request("b", 2, 1));
    assert!(request("b", 2, 2)); // Same identity/version, incompatible dimensions.
    assert!(!request("b", 2, 2));
    assert!(request("oversized", 1, 3));
    assert!(request("oversized", 1, 3));
    assert!(!request("b", 2, 2)); // Oversized uploads do not flush the working set.
    assert_eq!(context.image_textures.borrow().retained_bytes(), 8);
    assert_eq!(context.image_textures.borrow().live_count(), 1);
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn shared_image_textures_residency_caps_small_image_metadata() {
    let layer = MetalLayer::new();
    let (backend, context) = backend(&layer, None);
    *context.image_textures.borrow_mut() = ImageTextureCache::with_retention_budget(true, 4096);
    for id in 0..513 {
        let (binding, uploaded) = backend.create_cached_texture(&id.to_string(), 1, &[0; 4], 1, 1);
        assert!(uploaded);
        drop(binding);
    }
    assert_eq!(context.image_textures.borrow().retained_bytes(), 512 * 4);
    assert_eq!(context.image_textures.borrow().live_count(), 512);
    let (_, uploaded) = backend.create_cached_texture("0", 1, &[0; 4], 1, 1);
    assert!(uploaded);
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn shared_context_resources_survive_surface_resize_and_remain_device_local() {
    let layer_a = MetalLayer::new();
    let layer_b = MetalLayer::new();
    let layer_c = MetalLayer::new();
    let (mut a, context) = backend(&layer_a, None);
    let (b, _) = backend(&layer_b, Some(context.clone()));
    let (c, separate) = backend(&layer_c, None);
    assert!(Rc::ptr_eq(&a.empty_mesh_page, &b.empty_mesh_page));
    assert!(!Rc::ptr_eq(&a.empty_mesh_page, &c.empty_mesh_page));
    assert_eq!(
        a.alpha_masks.bind_group(None),
        b.alpha_masks.bind_group(None)
    );
    // Native handle IDs can coincide across independent wgpu instances.
    assert!(!Rc::ptr_eq(
        &context.alpha_mask_resources,
        &separate.alpha_mask_resources
    ));
    assert!(!Rc::ptr_eq(
        &context.mesh_pipeline_resources,
        &separate.mesh_pipeline_resources
    ));
    let neutral = a.alpha_masks.bind_group(None).clone();
    let empty = Rc::clone(&a.empty_mesh_page);
    // Surface-format/MSAA-specific pipelines still use distinct context entries.
    let rgba = context.vector_pipeline(TextureFormat::Rgba8Unorm, 1);
    let bgra = context.vector_pipeline(TextureFormat::Bgra8Unorm, 1);
    assert!(!Rc::ptr_eq(&rgba, &bgra));
    assert!(Rc::ptr_eq(
        &rgba,
        &context.vector_pipeline(TextureFormat::Rgba8Unorm, 1)
    ));
    assert_eq!(a.surface_size(), (32, 32));
    a.set_viewport(16.0, 20.0, [2.0, 1.6]);
    assert_eq!(
        a.surface_size(),
        (32, 32),
        "logical sizing is not backing sizing"
    );
    assert!(a.multisampled_target.get().is_none());
    a.resize_surface(64, 48);
    assert_eq!(a.surface_size(), (64, 48));
    assert_eq!(b.surface_size(), (32, 32));
    assert!(a.multisampled_target.get().is_none());
    assert_eq!(&neutral, a.alpha_masks.bind_group(None));
    assert!(Rc::ptr_eq(&empty, &a.empty_mesh_page));
    let mut renderer = WgpuRenderer::new(a);
    assert_eq!(renderer.surface_size(), (64, 48));
    renderer.set_viewport(128.0, 96.0, [0.5, 0.5]);
    assert_eq!(renderer.size(), (128.0, 96.0));
    assert_eq!(renderer.surface_size(), (64, 48));
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn shared_capture_pipelines_keep_tile_textures_private() {
    let layer_a = MetalLayer::new();
    let layer_b = MetalLayer::new();
    let (mut a, context) = backend(&layer_a, None);
    let (mut b, _) = backend(&layer_b, Some(context.clone()));
    let key = VectorPipelineKey {
        format: a.surface_config.format,
        sample_count: a.sample_count,
    };
    assert!(context.capture_pipelines.borrow().is_empty());
    let group = capture::CaptureKey::Opacity(1, 0);
    for (tile, signature) in [(&mut a, 1), (&mut b, 2)] {
        tile.begin_capture();
        tile.end_capture_rect(group, signature, (0, 0, 16, 16));
        tile.submit_pending_commands();
    }
    let shared = Rc::downgrade(&context.capture_pipelines.borrow()[&key]);
    assert_eq!(shared.strong_count(), 3, "context and two tiles");
    assert_ne!(
        a.capture_texture_for_test(group),
        b.capture_texture_for_test(group)
    );
    a.reset_captures();
    assert!(b.capture_is_cached(group, 2));
    b.reset_captures();
    assert_eq!(shared.strong_count(), 1);
    #[cfg(feature = "shaders")]
    assert!(context.effect_compositions.borrow().is_empty());

    let single = VectorPipelineKey {
        sample_count: 1,
        ..key
    };
    let resources = context.capture_pipeline_resources(single);
    assert_eq!(
        Rc::ptr_eq(&resources, &shared.upgrade().unwrap()),
        key == single
    );
    let other = VectorPipelineKey {
        format: match single.format {
            TextureFormat::Bgra8Unorm => TextureFormat::Rgba8Unorm,
            _ => TextureFormat::Bgra8Unorm,
        },
        ..single
    };
    assert!(!Rc::ptr_eq(
        &resources,
        &context.capture_pipeline_resources(other)
    ));
    context
        .device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
}

#[cfg(feature = "3d")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn shared_solid_pipelines_reuse_warmed_keys_but_keep_geometry_local() {
    let layer_a = MetalLayer::new();
    let layer_b = MetalLayer::new();
    let (mut a, context) = backend(&layer_a, None);
    let (mut b, _) = backend(&layer_b, Some(context.clone()));
    let key = VectorPipelineKey {
        format: a.surface_config.format,
        sample_count: a.sample_count,
    };
    assert!(context.solid_pipelines.borrow().is_empty());
    assert!(context.warm_solid_pipelines());
    let warmed = Rc::downgrade(&context.solid_pipelines.borrow()[&key]);
    assert!(context.warm_solid_pipelines());
    assert_eq!(context.solid_pipelines.borrow().len(), 1);
    assert!(a.solid_renderer.is_none() && b.solid_renderer.is_none());

    let mesh = pax_runtime_api::mesh3::ConvexMesh::cube();
    let depth_a = a.solid_depth_range(None, [0., 1., 1., 0.]);
    let depth_b = b.solid_depth_range(None, [0., 1., 1., 0.]);
    assert_eq!(warmed.strong_count(), 3, "context and both renderers");
    let (_retained, uploaded) = a.create_solid(&mesh, &depth_a);
    assert!(uploaded > 0);
    assert_eq!(a.create_solid(&mesh, &depth_a).1, 0);
    assert_eq!(b.create_solid(&mesh, &depth_b).1, uploaded);
    drop(a);
    drop(b);
    assert_eq!(warmed.strong_count(), 1);

    context.stencil_pipeline_resources(TextureFormat::Rgba8Unorm, 1);
    context.stencil_pipeline_resources(TextureFormat::Bgra8Unorm, 1);
    assert_eq!(context.solid_pipelines.borrow().len(), 1);
    assert!(context.warm_solid_pipelines());
    let solids = context.solid_pipelines.borrow();
    let stencils = context.stencil_pipelines.borrow();
    assert_eq!(solids.len(), stencils.len());
    assert!(stencils.keys().all(|key| solids.contains_key(key)));
}

#[cfg(feature = "shaders")]
#[test]
#[ignore = "requires a macOS Metal device"]
fn loader_shader_warmup_is_optional_and_reused_on_first_draw() {
    use pax_runtime_api::{ShaderEffect, ShaderInput, ShaderPass, ShaderProgram};
    const PASS: ShaderPass = ShaderPass {
        label: "loader",
        source: "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p); }",
        parameters: &[],
        inputs: [ShaderInput::SolidColor([255, 0, 0, 255]); 2],
        downsample: 1,
    };
    static INVALID: ShaderPass = ShaderPass {
        source: "?",
        ..PASS
    };
    static PROGRAM: ShaderProgram = ShaderProgram {
        label: "loader",
        passes: &[PASS],
    };

    let layer = MetalLayer::new();
    let (backend, context) = backend(&layer, None);
    let scope = context
        .device
        .push_error_scope(wgpu::ErrorFilter::Validation);
    assert!(!context.warm_shader_pass(&INVALID));
    context.stencil_pipeline_resources(backend.surface_config.format, 1);
    assert!(context.warm_shader_pass(&PROGRAM.passes[0]));
    assert!(context.effect_compositions.borrow().is_empty());
    assert!(backend.effects.is_none() && backend.retained_surfaces.is_none());

    let mut renderer = WgpuRenderer::new(backend);
    let effect = ShaderEffect {
        program: &PROGRAM,
        parameters: vec![vec![]],
        lighting: None,
        outset: 0.,
    };
    renderer.begin_shader_effect(1, 0, &effect, Transform2D::identity(), (24., 24.), &[], &[]);
    renderer.end_shader_effect();
    assert_eq!(
        pixel(&capture(&mut renderer, &context.device), 12),
        &[255, 0, 0, 255]
    );
    let stats = renderer.take_resource_churn_stats();
    assert_eq!(stats.effect_pipeline_compilations, 0);
    assert!(pollster::block_on(scope.pop()).is_none());

    context.stencil_pipeline_resources(TextureFormat::Bgra8Unorm, 1);
    context.stencil_pipeline_resources(TextureFormat::Rgba8Unorm, 1);
    assert!(!context.warm_shader_pass(&PROGRAM.passes[0]));
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn shared_image_textures_preserve_encoded_colors_across_target_formats() {
    check_shared_image_encodings(false);
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn shared_image_textures_without_alternate_views_preserve_encodings_and_lifetime() {
    check_shared_image_encodings(true);
}

fn check_shared_image_encodings(force_no_view_formats: bool) {
    let layer = MetalLayer::new();
    let (_, context) = backend(&layer, None);
    if force_no_view_formats {
        assert!(context
            .adapter
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::VIEW_FORMATS));
        // Exercise the downlevel allocation policy on a modern adapter, including
        // differently encoded targets sharing the same image identity/version.
        *context.image_textures.borrow_mut() = ImageTextureCache::new(false);
    }
    let device = context.device.clone();
    let mut renderers = Vec::new();
    for format in [
        TextureFormat::Bgra8Unorm,
        TextureFormat::Rgba8Unorm,
        TextureFormat::Bgra8UnormSrgb,
        TextureFormat::Rgba8UnormSrgb,
    ] {
        let backend = RenderBackend::new_for_target(
            RenderTarget::Texture(None),
            wgpu::SurfaceCapabilities {
                formats: vec![format],
                present_modes: vec![],
                alpha_modes: vec![CompositeAlphaMode::PreMultiplied],
                usages: TextureUsages::RENDER_ATTACHMENT
                    | TextureUsages::COPY_SRC
                    | TextureUsages::TEXTURE_BINDING,
            },
            context.clone(),
            RenderConfig::new(true, 32, 32, [1.0, 1.0]),
        )
        .expect("offscreen color target");
        let mut renderer = WgpuRenderer::new(backend);
        draw(&mut renderer, 1, [30, 120, 220, 255], 0.0, 1.0, false);
        let churn = renderer.take_resource_churn_stats();
        let needs_upload = renderers.is_empty()
            || (force_no_view_formats && format == TextureFormat::Bgra8UnormSrgb);
        assert_eq!(
            churn.texture_creates,
            u64::from(needs_upload),
            "upload only for a new required encoding: {format:?}"
        );
        assert_eq!(churn.texture_cache_hits, u64::from(!needs_upload));
        assert_eq!(churn.texture_upload_bytes, 4 * u64::from(needs_upload));
        let frame = capture(&mut renderer, &device);
        for (actual, expected) in pixel(&frame, 8).iter().zip([30u8, 120, 220, 255]) {
            assert!(
                actual.abs_diff(expected) <= 1,
                "{format:?}: {:?}",
                pixel(&frame, 8)
            );
        }
        // Native compositor outputs use byte-premultiplied encoded colors. An
        // sRGB attachment encodes after blending, so only check opacity here on
        // the UNORM outputs admitted by the native composition API.
        if !format.is_srgb() {
            draw(&mut renderer, 1, [30, 120, 220, 255], 0.0, 0.5, false);
            let frame = capture(&mut renderer, &device);
            for (actual, expected) in pixel(&frame, 8).iter().zip([15u8, 60, 110, 128]) {
                assert!(
                    actual.abs_diff(expected) <= 1,
                    "{format:?} opacity: {:?}",
                    pixel(&frame, 8)
                );
            }
        }
        renderers.push(renderer);
        assert_eq!(
            context.image_textures.borrow().live_count(),
            if force_no_view_formats && format.is_srgb() {
                2
            } else {
                1
            }
        );
    }
    drop(renderers.pop());
    assert_eq!(
        context.image_textures.borrow().live_count(),
        if force_no_view_formats { 2 } else { 1 }
    );
    drop(renderers.pop());
    assert_eq!(
        context.image_textures.borrow().live_count(),
        1,
        "last sRGB owner released"
    );
    drop(renderers.pop());
    assert_eq!(
        context.image_textures.borrow().live_count(),
        1,
        "UNORM sibling still owns its image"
    );
    drop(renderers);
    assert_eq!(
        context.image_textures.borrow().live_count(),
        0,
        "cache metadata must not own image storage"
    );
}

#[test]
#[ignore = "requires a macOS Metal device"]
fn shared_image_textures_preserve_tile_bindings_versions_and_lifetime() {
    let layer_a = MetalLayer::new();
    let layer_b = MetalLayer::new();
    let layer_c = MetalLayer::new();
    let (a, context) = backend(&layer_a, None);
    let device = context.device.clone();
    let (b, _) = backend(&layer_b, Some(context.clone()));
    let (c, separate) = backend(&layer_c, None);
    assert!(Rc::ptr_eq(&a.texture_renderer, &b.texture_renderer));
    assert!(!Rc::ptr_eq(&a.texture_renderer, &c.texture_renderer));
    let mut a = WgpuRenderer::new(a);
    let mut b = WgpuRenderer::new(b);
    let mut c = WgpuRenderer::new(c);
    b.set_surface_transform(Transform2D::translation(-32.0, 0.0));

    draw(&mut a, 1, [255, 0, 0, 255], 0.0, 1.0, false);
    draw(&mut b, 1, [255, 0, 0, 255], 32.0, 0.5, true);
    assert_eq!(a.take_resource_churn_stats().texture_upload_bytes, 4);
    let hit = b.take_resource_churn_stats();
    assert_eq!(
        (
            hit.texture_creates,
            hit.texture_cache_hits,
            hit.texture_upload_bytes
        ),
        (0, 1, 0)
    );
    assert_eq!(context.image_textures.borrow().live_count(), 1);
    assert_eq!(pixel(&capture(&mut a, &device), 8), &[255, 0, 0, 255]);
    let b_frame = capture(&mut b, &device);
    assert!(
        pixel(&b_frame, 8)[3].abs_diff(128) <= 1,
        "tile-local opacity"
    );
    assert_eq!(
        pixel(&b_frame, 1),
        &[0, 0, 0, 0],
        "tile-local clip/transform"
    );

    // The same identity in an unrelated GPU context must neither alias nor suppress upload.
    draw(&mut c, 1, [0, 0, 255, 255], 0.0, 1.0, false);
    assert_eq!(c.take_resource_churn_stats().texture_creates, 1);
    assert_eq!(
        pixel(&capture(&mut c, &separate.device), 8),
        &[0, 0, 255, 255]
    );

    // An update is immutable: B may still draw the old version while A uses the new one.
    draw(&mut a, 2, [0, 255, 0, 255], 0.0, 1.0, false);
    assert_eq!(a.take_resource_churn_stats().texture_creates, 1);
    assert_eq!(context.image_textures.borrow().live_count(), 2);
    assert_eq!(pixel(&capture(&mut a, &device), 8), &[0, 255, 0, 255]);
    b.clear();
    let old = capture(&mut b, &device);
    assert_eq!(
        pixel(&old, 8)[1],
        0,
        "version update changed a sibling's pixels"
    );
    draw(&mut b, 2, [0, 255, 0, 255], 32.0, 1.0, true);
    assert_eq!(b.take_resource_churn_stats().texture_cache_hits, 1);
    assert_eq!(pixel(&capture(&mut b, &device), 8), &[0, 255, 0, 255]);
    assert_eq!(context.image_textures.borrow().live_count(), 1);

    // Extent changes cannot reuse an incompatible allocation, even at the same version.
    a.begin_node(1, 0, 0);
    a.draw_image(
        "artwork",
        2,
        &Image {
            rgba: vec![255, 255, 0, 255, 255, 255, 0, 255],
            pixel_width: 2,
            pixel_height: 1,
        },
        Box2D::new(point(0.0, 0.0), point(16.0, 32.0)),
    );
    a.end_node(1);
    assert_eq!(a.take_resource_churn_stats().texture_creates, 1);
    assert_eq!(pixel(&capture(&mut a, &device), 8), &[255, 255, 0, 255]);
    assert_eq!(context.image_textures.borrow().live_count(), 2);
    drop(a);
    assert_eq!(
        context.image_textures.borrow().live_count(),
        1,
        "eviction retains no unused image"
    );
    b.clear();
    assert_eq!(pixel(&capture(&mut b, &device), 8), &[0, 255, 0, 255]);

    // Exercise the vector-only batching path, which must release the last image reference too.
    b.remove_node(1);
    for id in 2..66 {
        b.begin_node(id, id as i32, 0);
        b.fill_path(
            rect(32.0, 0.0, 32.0, 32.0),
            Fill::Solid(Color::rgba(0.0, 0.0, 1.0, 1.0)),
        );
        b.end_node(id);
    }
    assert_eq!(pixel(&capture(&mut b, &device), 8), &[0, 0, 255, 255]);
    assert_eq!(
        context.image_textures.borrow().live_count(),
        0,
        "cache must not own dead image pixels"
    );
    draw(&mut b, 2, [0, 255, 0, 255], 32.0, 1.0, false);
    assert_eq!(
        b.take_resource_churn_stats().texture_creates,
        1,
        "unreferenced image is uploaded again"
    );
    assert_eq!(context.image_textures.borrow().live_count(), 1);
    drop(b);
    assert_eq!(context.image_textures.borrow().live_count(), 0);
}
