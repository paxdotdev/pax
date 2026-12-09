use pax_kit::pax_engine::pax_runtime::{
    BaseInstance, ExpandedNode, InstanceFlags, InstanceNode, InstantiationArgs,
};
use pax_kit::*;
use std::rc::Rc;

/// Opaque brushed steel inside the painted silhouette of its children.
#[pax]
#[primitive("increment_cube::brushed_steel::BrushedSteelInstance")]
pub struct BrushedSteel {}

static STEEL: ShaderProgram = ShaderProgram {
    label: "Brushed steel",
    passes: &[ShaderPass {
        label: "Brushed steel",
        source: include_str!("brushed_steel.wgsl"),
        parameters: &[],
        inputs: [ShaderInput::Subtree; 2],
        downsample: 1,
    }],
};

pub struct BrushedSteelInstance {
    base: BaseInstance,
}

impl InstanceNode for BrushedSteelInstance {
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
        f.debug_struct("BrushedSteel").finish()
    }

    fn shader_effect(&self, _: &ExpandedNode) -> Option<ShaderEffect> {
        Some(ShaderEffect {
            program: &STEEL,
            parameters: vec![vec![]],
            lighting: Some(ShaderLighting::default()),
            outset: 0.0,
        })
    }

    fn property_requires_occlusion_recompute(&self, _: &str) -> bool {
        false
    }
}
