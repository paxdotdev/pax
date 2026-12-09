use super::snakeskin::SkinPose;
use pax_engine::*;
use pax_runtime::api::*;
use pax_runtime::{BaseInstance, ExpandedNode, InstanceFlags, InstanceNode, InstantiationArgs};
use std::rc::Rc;

/// Planar scale relief. The host supplies travel in scale pitches and the renderer
/// supplies scoped lighting and a view direction on the surface plane.
#[pax]
#[engine_import_path("pax_engine")]
#[primitive("pax_std::shaders::scale_surface::ScaleSurfaceInstance")]
pub struct ScaleSurface {
    pub base_color: Property<Color>,
    pub scale_pitch: Property<f64>,
    pub scale_overlap: Property<f64>,
    pub roughness: Property<f64>,
    pub pose: Property<SkinPose>,
    pub wave_amplitude: Property<f64>,
    pub wave_frequency: Property<f64>,
    pub full_resolution: Property<bool>,
    pub identity: Property<bool>,
}

const PASS: ShaderPass = ShaderPass {
    label: "Snakeskin scales",
    source: include_str!("scales.wgsl"),
    inputs: [ShaderInput::SolidColor([255; 4]); 2],
    parameters: &[
        ShaderParameter {
            name: "body",
            ty: ShaderParameterType::Vec4,
        },
        ShaderParameter {
            name: "shape",
            ty: ShaderParameterType::Vec4,
        },
        ShaderParameter {
            name: "wave",
            ty: ShaderParameterType::Vec4,
        },
    ],
    downsample: 1,
};
const IDENTITY: ShaderPass = ShaderPass {
    label: "Snakeskin identity",
    source: "fn effect(p: vec2<f32>) -> vec4<f32> { return parameters.body * sample_input0(p).a; }",
    ..PASS
};
static FULL: ShaderProgram = ShaderProgram {
    label: "Snakeskin",
    passes: &[PASS],
};
static HALF: ShaderProgram = ShaderProgram {
    label: "Snakeskin",
    passes: &[ShaderPass {
        downsample: 2,
        ..PASS
    }],
};
static ID_FULL: ShaderProgram = ShaderProgram {
    label: "Snakeskin identity",
    passes: &[IDENTITY],
};
static ID_HALF: ShaderProgram = ShaderProgram {
    label: "Snakeskin identity",
    passes: &[ShaderPass {
        downsample: 2,
        ..IDENTITY
    }],
};

pub struct ScaleSurfaceInstance {
    base: BaseInstance,
}
impl InstanceNode for ScaleSurfaceInstance {
    fn instantiate(args: InstantiationArgs) -> Rc<Self> {
        Rc::new(Self {
            base: BaseInstance::new(
                args,
                InstanceFlags {
                    invisible_to_slot: false,
                    invisible_to_raycasting: true,
                    layer: Layer::Canvas,
                    is_component: false,
                    is_slot: false,
                },
            ),
        })
    }
    fn base(&self) -> &BaseInstance {
        &self.base
    }
    fn resolve_debug(
        &self,
        f: &mut std::fmt::Formatter,
        _: Option<&ExpandedNode>,
    ) -> std::fmt::Result {
        f.debug_struct("ScaleSurface").finish()
    }
    fn property_requires_occlusion_recompute(&self, _: &str) -> bool {
        false
    }
    fn shader_effect(&self, node: &ExpandedNode) -> Option<ShaderEffect> {
        Some(node.with_properties_unwrapped(|skin: &mut ScaleSurface| {
            let [r, g, b, a] = skin.base_color.get().to_rgba_0_1().map(|v| v as f32);
            let pose = skin.pose.get();
            let program = match (skin.identity.get(), skin.full_resolution.get()) {
                (true, true) => &ID_FULL,
                (true, false) => &ID_HALF,
                (false, true) => &FULL,
                (false, false) => &HALF,
            };
            ShaderEffect {
                program,
                outset: 0.,
                lighting: Some(ShaderLighting::default()),
                parameters: vec![vec![
                    ShaderValue::Vec4([r * a, g * a, b * a, a]),
                    ShaderValue::Vec4([
                        skin.scale_pitch.get().clamp(20., 120.) as f32,
                        skin.roughness.get().clamp(0., 1.) as f32,
                        pose.travel as f32,
                        program.passes[0].downsample as f32,
                    ]),
                    ShaderValue::Vec4([
                        skin.wave_amplitude.get().clamp(0., 2.) as f32,
                        skin.wave_frequency.get().clamp(0.25, 3.) as f32,
                        pose.wave_turns as f32,
                        skin.scale_overlap.get().clamp(0., 2.) as f32,
                    ]),
                ]],
            }
        }))
    }
}
