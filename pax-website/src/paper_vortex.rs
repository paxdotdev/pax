use pax_kit::pax_engine::pax_runtime::{
    BaseInstance, ExpandedNode, InstanceFlags, InstanceNode, InstantiationArgs,
};
use pax_kit::*;
use std::rc::Rc;

/// An opaque sheet printed with its children's alpha. Keep the lettering
/// stationary so scrubbing the fold only changes uniforms, not the capture.
#[pax]
#[primitive("pax_website::paper_vortex::PaperVortexInstance")]
pub struct PaperVortex {
    pub progress: Property<f64>,
    pub light_mode: Property<bool>,
    pub compact: Property<bool>,
}

static PAPER: ShaderProgram = ShaderProgram {
    label: "Paper vortex",
    passes: &[ShaderPass {
        label: "Fold printed sheet",
        source: include_str!("paper_vortex.wgsl"),
        parameters: &[
            ShaderParameter {
                name: "progress",
                ty: ShaderParameterType::Float,
            },
            ShaderParameter {
                name: "light",
                ty: ShaderParameterType::Float,
            },
            ShaderParameter {
                name: "focus",
                ty: ShaderParameterType::Vec2,
            },
            ShaderParameter {
                name: "reach",
                ty: ShaderParameterType::Float,
            },
        ],
        inputs: [ShaderInput::Subtree; 2],
        downsample: 1,
    }],
};

pub struct PaperVortexInstance {
    base: BaseInstance,
}

impl InstanceNode for PaperVortexInstance {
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
        f.debug_struct("PaperVortex").finish()
    }

    fn shader_effect(&self, node: &ExpandedNode) -> Option<ShaderEffect> {
        let (width, height) = node.presentation_transform_and_bounds.get().bounds;
        // Each tile needs its neighbors' ink, but the full viewport is far
        // too large a halo. The shader bounds displacement to this fixed reach.
        let reach = (width.min(height) * 0.2).clamp(1., 144.);
        let parameters = node.with_properties_unwrapped(|paper: &mut PaperVortex| {
            vec![
                ShaderValue::Float(paper.progress.get().clamp(0., 1.) as f32),
                ShaderValue::Float(u8::from(paper.light_mode.get()) as f32),
                ShaderValue::Vec2(if paper.compact.get() {
                    [0.48, 0.50]
                } else {
                    [0.40, 0.53]
                }),
                ShaderValue::Float(reach as f32),
            ]
        });
        Some(ShaderEffect {
            program: &PAPER,
            parameters: vec![parameters],
            outset: reach.ceil() + 1.,
            lighting: None,
        })
    }

    fn property_requires_occlusion_recompute(&self, _: &str) -> bool {
        false
    }
}
