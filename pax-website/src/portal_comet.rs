use pax_kit::pax_engine::pax_runtime::{
    BaseInstance, ExpandedNode, InstanceFlags, InstanceNode, InstantiationArgs,
};
use pax_kit::*;
use std::rc::Rc;

use crate::SiteTheme;

// Draw the orbit and its pill cutout together. Only the angle changes during a turn.
#[pax]
#[primitive("pax_website::portal_comet::PortalCometInstance")]
pub struct PortalComet {
    pub angle: Property<f64>,
    pub light_mode: Property<bool>,
}

static COMET: ShaderProgram = ShaderProgram {
    label: "PortalComet",
    passes: &[ShaderPass {
        label: "Portal comet",
        source: include_str!("portal_comet.wgsl"),
        parameters: &[
            ShaderParameter {
                name: "angle",
                ty: ShaderParameterType::Float,
            },
            ShaderParameter {
                name: "ink",
                ty: ShaderParameterType::Vec4,
            },
        ],
        inputs: [ShaderInput::SolidColor([0; 4]); 2],
        downsample: 1,
    }],
};

pub struct PortalCometInstance {
    base: BaseInstance,
}

impl InstanceNode for PortalCometInstance {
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
        f.debug_struct("PortalComet").finish()
    }

    fn shader_effect(&self, node: &ExpandedNode) -> Option<ShaderEffect> {
        let parameters = node.with_properties_unwrapped(|comet: &mut PortalComet| {
            let ink = SiteTheme::ink(comet.light_mode.get()).to_rgba_0_1();
            vec![
                ShaderValue::Float(comet.angle.get() as f32),
                ShaderValue::Vec4(ink.map(|v| v as f32)),
            ]
        });
        Some(ShaderEffect {
            program: &COMET,
            parameters: vec![parameters],
            outset: 0.,
            lighting: None,
        })
    }

    fn property_requires_occlusion_recompute(&self, _: &str) -> bool {
        false
    }
}
