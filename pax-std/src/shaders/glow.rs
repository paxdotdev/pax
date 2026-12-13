#[allow(unused_imports)] // Referenced by the NeonTube template.
use crate::Path;
use pax_engine::*;
use pax_runtime::api::*;

/// A small colored halo underneath the original, crisp artwork. Requires WGPU.
#[pax]
#[engine_import_path("pax_engine")]
#[custom(Default)]
#[primitive("pax_std::shaders::glow::GlowInstance")]
pub struct Glow {
    /// Halo sampling radius in local logical pixels (0–48). Defaults to 8.
    pub radius: Property<f64>,
    /// Halo opacity, clamped to 0–1. Zero preserves the source image.
    pub strength: Property<f64>,
}

impl Default for Glow {
    fn default() -> Self {
        Self {
            radius: Property::new(8.0),
            strength: Property::new(1.0),
        }
    }
}

/// A luminous vector stroke with a white core and a colored glass edge.
/// WGPU adds a diffuse halo with `Glow`. CPU renderers retain the layered strokes.
/// Use a parent opacity for flicker, or animate `draw_end` to trace the path.
#[pax]
#[engine_import_path("pax_engine")]
#[custom(Default)]
#[file("shaders/neon_tube.pax")]
pub struct NeonTube {
    /// Centerline in local coordinates, using the same commands as `Path`.
    pub elements: Property<Vec<PathElement>>,
    /// Color of the glass and its halo. Defaults to hot pink.
    pub color: Property<Color>,
    /// Tube diameter in logical pixels, excluding the halo. Defaults to 5.
    pub diameter: Property<f64>,
    /// Fraction of the path to illuminate from its start, from 0 to 1. Defaults to 1.
    pub draw_end: Property<UnitValue>,
}

impl Default for NeonTube {
    fn default() -> Self {
        Self {
            elements: Property::new(Vec::new()),
            color: Property::new(Color::from_hex("ff1680")),
            diameter: Property::new(5.0),
            draw_end: Property::new(UnitValue::Unitless(1.0.into())),
        }
    }
}

static GLOW: ShaderProgram = ShaderProgram {
    label: "LED glow",
    passes: &[
        ShaderPass {
            label: "led-glow-x.wgsl",
            source: r#"
fn effect(p: vec2<f32>) -> vec4<f32> {
    let step = vec2<f32>(parameters.spacing, 0.0);
    var color = sample_input0(p) * 0.227027;
    color += (sample_input0(p - step) + sample_input0(p + step)) * 0.1945946;
    color += (sample_input0(p - 2.0 * step) + sample_input0(p + 2.0 * step)) * 0.1216216;
    color += (sample_input0(p - 3.0 * step) + sample_input0(p + 3.0 * step)) * 0.054054;
    color += (sample_input0(p - 4.0 * step) + sample_input0(p + 4.0 * step)) * 0.016216;
    return color;
}
"#,
            parameters: &[ShaderParameter {
                name: "spacing",
                ty: ShaderParameterType::Float,
            }],
            inputs: [ShaderInput::Subtree; 2],
            downsample: 2,
        },
        ShaderPass {
            label: "led-glow-composite.wgsl",
            source: r#"
fn effect(p: vec2<f32>) -> vec4<f32> {
    let source = sample_input1(p);
    if parameters.strength <= 0.0 { return source; }
    let step = vec2<f32>(0.0, parameters.spacing);
    var halo = sample_input0(p) * 0.227027;
    halo += (sample_input0(p - step) + sample_input0(p + step)) * 0.1945946;
    halo += (sample_input0(p - 2.0 * step) + sample_input0(p + 2.0 * step)) * 0.1216216;
    halo += (sample_input0(p - 3.0 * step) + sample_input0(p + 3.0 * step)) * 0.054054;
    halo += (sample_input0(p - 4.0 * step) + sample_input0(p + 4.0 * step)) * 0.016216;

    // Stationary fine grain catches the moving light without a separate animation clock.
    let grain = fract(sin(dot(floor(p), vec2<f32>(12.9898, 78.233))) * 43758.5453);
    halo *= parameters.strength * (0.94 + 0.06 * grain);
    // Source-over keeps the fully lit bulb cores unchanged and the output premultiplied.
    return source + halo * (1.0 - source.a);
}
"#,
            parameters: &[
                ShaderParameter {
                    name: "spacing",
                    ty: ShaderParameterType::Float,
                },
                ShaderParameter {
                    name: "strength",
                    ty: ShaderParameterType::Float,
                },
            ],
            inputs: [ShaderInput::Pass(0), ShaderInput::Subtree],
            downsample: 1,
        },
    ],
};

impl Glow {
    fn recipe(&self) -> ShaderEffect {
        let radius = self.radius.get().clamp(0., 48.);
        let spacing = (radius / 4.) as f32;
        ShaderEffect {
            lighting: None,
            program: &GLOW,
            parameters: vec![
                vec![ShaderValue::Float(spacing)],
                vec![
                    ShaderValue::Float(spacing),
                    ShaderValue::Float(self.strength.get().clamp(0., 1.) as f32),
                ],
            ],
            // Includes four taps on either axis and the half-resolution sampling footprint.
            outset: (radius + 3.).ceil(),
        }
    }
}

effect_instance!(GlowInstance, Glow);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sampling_reach_matches_padding_at_each_radius() {
        let glow = Glow::default();
        for (requested, reach) in [(-1., 0.), (7.2, 7.2), (60., 48.)] {
            glow.radius.set(requested);
            let effect = glow.recipe();
            for pass in &effect.parameters {
                let ShaderValue::Float(step) = pass[0] else {
                    panic!("sample spacing")
                };
                assert_eq!(step * 4., reach as f32);
            }
            assert_eq!(effect.outset, (reach + 3_f64).ceil());
        }
    }
}
