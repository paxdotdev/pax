use pax_kit::pax_engine::pax_runtime::{
    BaseInstance, ExpandedNode, InstanceFlags, InstanceNode, InstantiationArgs,
};
use pax_kit::*;
use std::rc::Rc;

/// Fold the captured outlines with the paper. Compression is
/// a transform on the entire surface, so the shader only samples nearby ink.
#[pax]
#[primitive("pax_website::pleated_blind::PleatedBlindInstance")]
pub struct PleatedBlind {
    pub fold: Property<f64>,
    pub pairs: Property<f64>,
    pub light_mode: Property<bool>,
    pub vertical: Property<bool>,
}

const PASS: ShaderPass = ShaderPass {
    label: "Fold printed panel",
    source: include_str!("pleated_blind.wgsl"),
    parameters: &[
        ShaderParameter {
            name: "fold",
            ty: ShaderParameterType::Float,
        },
        ShaderParameter {
            name: "pairs",
            ty: ShaderParameterType::Float,
        },
        ShaderParameter {
            name: "light",
            ty: ShaderParameterType::Float,
        },
        ShaderParameter {
            name: "vertical",
            ty: ShaderParameterType::Float,
        },
    ],
    inputs: [ShaderInput::Subtree; 2],
    downsample: 1,
};
static BLIND: ShaderProgram = ShaderProgram {
    label: "Concertina",
    passes: &[PASS],
};

pub struct PleatedBlindInstance {
    base: BaseInstance,
}

impl InstanceNode for PleatedBlindInstance {
    fn instantiate(args: InstantiationArgs) -> Rc<Self> {
        Rc::new(Self {
            base: BaseInstance::with_authored_children(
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
        f.debug_struct("PleatedBlind").finish()
    }

    fn shader_effect(&self, node: &ExpandedNode) -> Option<ShaderEffect> {
        let parameters = node.with_properties_unwrapped(|paper: &mut PleatedBlind| {
            vec![
                ShaderValue::Float(paper.fold.get() as f32),
                ShaderValue::Float(paper.pairs.get() as f32),
                ShaderValue::Float(u8::from(paper.light_mode.get()) as f32),
                ShaderValue::Float(u8::from(paper.vertical.get()) as f32),
            ]
        });
        Some(ShaderEffect {
            program: &BLIND,
            parameters: vec![parameters],
            // Up to 9 px of foreshortening plus bilinear coverage at tile joins.
            outset: 11.,
            lighting: None,
        })
    }

    fn property_requires_occlusion_recompute(&self, _: &str) -> bool {
        false
    }
}
