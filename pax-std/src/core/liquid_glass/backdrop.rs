use crate::shaders::gaussian_blur::BLUR_PARAMETERS;
use pax_runtime::api::{
    LiquidGlassVariant, NativeLiquidGlassScope, ShaderEffect, ShaderInput, ShaderParameter,
    ShaderParameterType as T, ShaderPass, ShaderProgram, ShaderValue as V,
};

const REGULAR_SIGMA: f32 = 4.8;

// Peak reflectance of the thin outer edge. The center retains its full tint.
fn edge_light(variant: LiquidGlassVariant) -> f32 {
    match variant {
        LiquidGlassVariant::Regular => 0.12,
        LiquidGlassVariant::Clear => 0.155,
    }
}

fn blur_sigma(variant: LiquidGlassVariant) -> f32 {
    match variant {
        LiquidGlassVariant::Regular => REGULAR_SIGMA,
        LiquidGlassVariant::Clear => 1.68,
    }
}

// The lens samples inward. Only the blur kernel and downsampled
// bilinear footprint need pixels outside the original bounds.
pub(crate) const OUTSET: f64 = 3.0 * REGULAR_SIGMA as f64 + 4.0;

// Keep a sharp copy for the rim. Both variants share the same pass layout,
// capture extent and pipelines so switching styles only changes uniforms.
static GLASS: ShaderProgram = ShaderProgram {
    label: "Liquid Glass",
    passes: &[
        ShaderPass {
            label: "glass-blur-x.wgsl",
            source: include_str!("../../shaders/gaussian.wgsl"),
            parameters: BLUR_PARAMETERS,
            inputs: [ShaderInput::Backdrop; 2],
            downsample: 2,
        },
        ShaderPass {
            label: "glass-blur-y.wgsl",
            source: include_str!("../../shaders/gaussian.wgsl"),
            parameters: BLUR_PARAMETERS,
            inputs: [ShaderInput::Pass(0); 2],
            downsample: 2,
        },
        ShaderPass {
            label: "liquid-glass.wgsl",
            source: include_str!("liquid_glass.wgsl"),
            parameters: &[
                ShaderParameter {
                    name: "radius",
                    ty: T::Float,
                },
                ShaderParameter {
                    name: "frost",
                    ty: T::Float,
                },
                ShaderParameter {
                    name: "edge_light",
                    ty: T::Float,
                },
                ShaderParameter {
                    name: "tint",
                    ty: T::Vec4,
                },
            ],
            inputs: [ShaderInput::Backdrop, ShaderInput::Pass(1)],
            downsample: 1,
        },
    ],
};

pub(crate) fn backdrop_effect(scope: &NativeLiquidGlassScope, radius: f64) -> ShaderEffect {
    let clear = scope.variant == LiquidGlassVariant::Clear;
    let tint = scope.tint.as_ref().map_or([0.; 4], |color| {
        color.to_rgba_0_1().map(|v| v.clamp(0., 1.) as f32)
    });
    let blur = |axis, spacing| {
        vec![
            V::Float(blur_sigma(scope.variant)),
            V::Vec2(axis),
            V::Float(spacing),
            V::Uint(1),
        ]
    };
    ShaderEffect {
        program: &GLASS,
        lighting: None,
        parameters: vec![
            blur([1., 0.], 2.),
            blur([0., 1.], 1.),
            vec![
                V::Float(radius.max(0.) as f32),
                V::Float(if clear { 0. } else { 1. }),
                V::Float(edge_light(scope.variant)),
                V::Vec4(tint),
            ],
        ],
        outset: OUTSET,
    }
}

// The compositor receives a sampled lens, never the scene beneath it.
// Use the same shoulder profile as liquid_glass.wgsl.
pub(crate) fn compositor_glass(
    scope: &NativeLiquidGlassScope,
    (width, height): (f64, f64),
    radius: f64,
) -> pax_runtime::api::CompositorEffect {
    let clear = scope.variant == LiquidGlassVariant::Clear;
    let radius = radius.max(0.).min(0.5 * width.min(height));
    let base = if clear {
        [1., 1., 1., 0.12]
    } else {
        [0.15, 0.15, 0.15, 0.71]
    };
    let tint = scope
        .tint
        .as_ref()
        .map_or(base, |c| c.to_rgba_0_1().map(|v| v as f32));
    pax_runtime::api::CompositorEffect {
        corner_radius: radius,
        blur: blur_sigma(scope.variant),
        saturation: if clear { 0.98 } else { 1.7 },
        tint,
        edge_light: edge_light(scope.variant),
        displacement: lens_map(width, height, radius),
    }
}

fn lens_map(w: f64, h: f64, r: f64) -> Option<pax_runtime::api::DisplacementMap> {
    if !(w > 0. && h > 0. && w.is_finite() && h.is_finite()) {
        return None;
    }
    // Adjacent panels often have identical geometry. Keep just the last
    // local field, independent of tint, translation and the backdrop pixels.
    type Lens = ((f64, f64, f64), pax_runtime::api::DisplacementMap);
    thread_local! {
        static LAST: std::cell::RefCell<Option<Lens>> = const { std::cell::RefCell::new(None) };
    }
    let shape = (w, h, r);
    LAST.with(|last| {
        let mut last = last.borrow_mut();
        if let Some((key, map)) = last.as_ref() {
            if *key == shape {
                return Some(map.clone());
            }
        }
        let map = sample_lens(w, h, r);
        *last = Some((shape, map.clone()));
        Some(map)
    })
}

fn sample_lens(w: f64, h: f64, r: f64) -> pax_runtime::api::DisplacementMap {
    // One sample per logical pixel on small lenses. Bound both work and
    // transfer size on large panels, preserving the map's aspect ratio.
    let density = (1024. / w.max(h)).min((131072. / (w * h)).sqrt()).min(1.);
    let width = (w * density).ceil().max(1.) as u32;
    let height = (h * density).ceil().max(1.) as u32;
    let extent = w.min(h) * 0.5;
    // The active macOS test chart shows the same falloff on straight
    // sections and arcs. Limit its width before opposing sides can meet.
    let shoulder = r.clamp(4., 22.).min(extent * 0.46);
    // Turn the sampling normal a little earlier than the surface edge.
    // Cap the optical radius at a capsule so opposing corners stay joined.
    let turn = (extent - r).min((shoulder - r).max(0.55 * shoulder));
    // Both signed channels must accommodate the 2.45 peak without clipping.
    let scale = 5. * shoulder;
    let mut rg = Vec::with_capacity((width * height * 2) as usize);
    for y in 0..height {
        let py = ((y as f64 + 0.5) / height as f64 - 0.5) * h;
        let qy = py.abs() - h * 0.5 + r;
        for x in 0..width {
            let px = ((x as f64 + 0.5) / width as f64 - 0.5) * w;
            let qx = px.abs() - w * 0.5 + r;
            let span = (qx.max(0.).powi(2) + qy.max(0.).powi(2)).sqrt();
            let distance = r - span - qx.max(qy).min(0.);
            // Most of a large pane is flat and needs no normal or ray.
            if distance >= shoulder {
                rg.extend_from_slice(&[128, 128]);
                continue;
            }
            // Match the shader's grazing-angle bend and smooth flat join.
            let depth = (distance / shoulder).max(0.);
            let rim = 1. - depth;
            let travel = shoulder * rim * rim * (2.45 - 1.82 * depth.sqrt());
            let u = (qx + turn).max(0.);
            let v = (qy + turn).max(0.);
            let offset = -travel / ((u * u + v * v).max(1e-8).sqrt() * scale);
            for normal in [u * px.signum(), v * py.signum()] {
                rg.push(((0.5 + normal * offset) * 255.).round() as u8);
            }
        }
    }
    pax_runtime::api::DisplacementMap {
        width,
        height,
        scale: scale as f32,
        rg,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lens_validates_against_the_effect_contract() {
        let pass = GLASS.passes.last().unwrap();
        let mut source = String::from("struct Parameters {\n");
        for parameter in pass.parameters {
            let ty = match parameter.ty {
                T::Float => "f32",
                T::Vec4 => "vec4<f32>",
                _ => panic!("unexpected lens parameter"),
            };
            source.push_str(&format!("@align(16) @size(16) {}: {ty},\n", parameter.name));
        }
        source.push_str(
            "};
            @group(0) @binding(1) var<uniform> parameters: Parameters;
            struct Domain { local_size: vec4<f32> };
            var<private> domain: Domain;
            fn input0_pixel_size() -> vec2<f32> { return vec2<f32>(1.0); }
            fn sample_input0(p: vec2<f32>) -> vec4<f32> { return vec4<f32>(p, 0.0, 1.0); }
            fn sample_input1(p: vec2<f32>) -> vec4<f32> { return sample_input0(p); }
            @fragment fn main(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> { return effect(p.xy); }
",
        );
        source.push_str(pass.source);
        let module = naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
    }

    #[test]
    fn repeated_lenses_follow_exact_logical_geometry() {
        let original = lens_map(48., 32., 5.).unwrap();
        assert_eq!(lens_map(48., 32., 5.).unwrap(), original);
        for (w, h, r) in [(48., 32., 13.), (47.6, 32., 13.), (47.6, 31.5, 13.)] {
            assert_eq!(lens_map(w, h, r).unwrap(), sample_lens(w, h, r));
        }
    }

    fn shift(map: &pax_runtime::api::DisplacementMap, x: usize, y: usize, c: usize) -> f32 {
        let byte = map.rg[2 * (y * map.width as usize + x) + c];
        map.scale * (byte as f32 / 255. - 0.5)
    }

    #[test]
    fn only_the_outer_shoulder_reverses_the_backdrop() {
        for (width, height) in [(474, 52), (232, 48), (52, 52), (128, 128)] {
            let radius = height / 2;
            let field = sample_lens(width as f64, height as f64, radius as f64);
            // Check the quantized browser field, including both sides of the
            // turn. A second reversal would produce a duplicate band of type.
            for axis in 0..2 {
                let source = |depth| {
                    let (x, y) = if axis == 0 {
                        (depth, radius)
                    } else {
                        (width / 2, depth)
                    };
                    depth as f32 + shift(&field, x, y, axis)
                };
                let turn = (0..radius)
                    .min_by(|&a, &b| source(a).total_cmp(&source(b)))
                    .unwrap();
                assert!((2..radius / 2).contains(&turn));
                assert!(source(0) - source(turn) > 4.);
                assert!(source(0) < radius as f32);
                // One step of the displacement map can obscure the minimum.
                let tolerance = field.scale / 255.;
                for d in 1..radius {
                    let delta = source(d) - source(d - 1);
                    assert!(if d <= turn {
                        delta <= tolerance
                    } else {
                        delta >= -tolerance
                    });
                }
                assert!(shift(&field, width / 2, radius, axis).abs() < tolerance);
            }
        }
    }

    #[test]
    fn compositor_field_bends_inward_at_the_rim_and_bounds_allocation() {
        let field = lens_map(475., 53., 26.).unwrap();
        let tip = shift(&field, 0, 26, 0);
        let flat = shift(&field, 237, 0, 1);
        assert!((22.0..24.0).contains(&tip));
        assert!((tip - flat).abs() < 0.01);
        assert!((tip + shift(&field, 474, 26, 0)).abs() < 0.01);
        assert!((flat + shift(&field, 237, 52, 1)).abs() < 0.01);
        // The reflected strip follows the curved normal through both axes.
        let (dx, dy) = (shift(&field, 8, 8, 0), shift(&field, 8, 8, 1));
        assert!(dx > 5. && dy > 5.);
        assert!((dx + shift(&field, 466, 8, 0)).abs() < 0.01);
        assert!((dy + shift(&field, 8, 44, 1)).abs() < 0.01);
        for c in 0..2 {
            assert!(shift(&field, 237, 26, c).abs() < field.scale / 255.);
        }

        assert!(lens_map(0., 40., 0.).is_none());
        let large = lens_map(4000., 4000., 20.).unwrap();
        assert!(large.rg.len() < 270_000);
        // Even at the maximum shoulder width, the displacement must fit
        // in the signed field without clipping the inverted part.
        let wide = lens_map(480., 80., 40.).unwrap();
        assert!(wide.rg.iter().all(|&byte| byte > 0 && byte < 255));
    }

    #[test]
    fn small_lenses_keep_samples_inside_the_backing() {
        // No extra capture margin for the lens itself. Exercise the
        // minimum shoulder, thin controls and both capsule directions.
        for (w, h, r) in [
            (1, 1, 0.5),
            (8, 8, 0.),
            (17, 73, 8.5),
            (46, 18, 3.),
            (84, 44, 22.),
            (208, 96, 24.),
        ] {
            let map = sample_lens(w as f64, h as f64, r);
            for y in 0..h {
                for x in 0..w {
                    for (axis, p, size) in [(0, x, w), (1, y, h)] {
                        let source = p as f32 + 0.5 + shift(&map, x, y, axis);
                        assert!((0.0..size as f32).contains(&source));
                    }
                }
            }
        }
    }

    #[test]
    fn chart_reflects_the_disk_then_returns_to_the_flat_face() {
        // The center row of the Clear test chart starts in teal. The
        // orange disk starts 24 px in, so the edge should see it twice.
        let map = sample_lens(208., 96., 24.);
        let sample = |x| x as f32 + 0.5 + shift(&map, x, 48, 0);
        assert!(sample(4) > 24. && sample(6) < 24.);
        assert!(sample(18) < 24. && sample(25) > 24.);
        assert!(shift(&map, 24, 48, 0).abs() < map.scale / 255.);
        // At the tangent the reflection is already turning, even
        // though the physical edge is still horizontal.
        assert!(shift(&map, 24, 3, 0) > 5.);
        assert!(shift(&map, 24, 3, 1) > 20.);
    }

    #[test]
    fn both_glass_paths_share_blur_and_edge_light() {
        for (variant, sigma) in [
            (LiquidGlassVariant::Regular, 4.8),
            (LiquidGlassVariant::Clear, 1.68),
        ] {
            let scope = NativeLiquidGlassScope {
                variant,
                ..Default::default()
            };
            let shader = backdrop_effect(&scope, 20.);
            assert_eq!(shader.parameters[0][0], V::Float(sigma));
            assert_eq!(shader.parameters[1][0], V::Float(sigma));
            let compositor = compositor_glass(&scope, (120., 40.), 20.);
            assert_eq!(compositor.blur, sigma);
            assert!(compositor.edge_light > 0.);
            assert_eq!(shader.parameters[2][2], V::Float(compositor.edge_light));
        }
    }

    #[test]
    fn glass_styles_reuse_the_capture_and_preserve_the_tint() {
        let mut scope = NativeLiquidGlassScope {
            tint: Some(pax_runtime::api::Color::WHITE),
            ..Default::default()
        };
        let regular = backdrop_effect(&scope, 20.);
        scope.variant = LiquidGlassVariant::Clear;
        let clear = backdrop_effect(&scope, 20.);
        assert!(regular.program.samples_backdrop());
        assert!(!regular.program.samples_subtree());
        assert!(std::ptr::eq(regular.program, clear.program));
        assert_eq!(regular.outset, clear.outset);
        assert_ne!(
            regular.encode_parameters().unwrap(),
            clear.encode_parameters().unwrap()
        );
        assert_eq!(clear.parameters[2][3], V::Vec4([1.; 4]));
    }
}
