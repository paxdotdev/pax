use pax_kit::pax_engine::pax_runtime::{
    BaseInstance, ExpandedNode, InstanceFlags, InstanceNode, InstantiationArgs,
};
use pax_kit::*;
use std::rc::Rc;

/// Gather the satin and its printed alpha together. The lettering is stationary
/// in the capture; scrolling only changes shader uniforms.
#[pax]
#[primitive("pax_website::paper_vortex::PaperVortexInstance")]
pub struct PaperVortex {
    pub progress: Property<f64>,
    pub release: Property<f64>,
    pub focus_y: Property<f64>,
    pub light_mode: Property<bool>,
    pub compact: Property<bool>,
}

static PAPER: ShaderProgram = ShaderProgram {
    label: "Satin vortex",
    passes: &[ShaderPass {
        label: "Gather printed satin",
        source: include_str!("paper_vortex.wgsl"),
        parameters: &[
            ShaderParameter {
                name: "progress",
                ty: ShaderParameterType::Float,
            },
            ShaderParameter {
                name: "release",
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
                ShaderValue::Float(paper.release.get() as f32),
                ShaderValue::Float(u8::from(paper.light_mode.get()) as f32),
                ShaderValue::Vec2([
                    if paper.compact.get() { 0.5 } else { 0.25 },
                    paper.focus_y.get() as f32,
                ]),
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
