use pax_kit::pax_engine::pax_runtime::{
    BaseInstance, ExpandedNode, InstanceFlags, InstanceNode, InstantiationArgs,
};
use pax_kit::*;
use std::rc::Rc;

/// A stationary pink bezel with a spring-loaded, concave cap.
#[pax]
#[primitive("pax_website::arcade_button::ArcadeButtonInstance")]
pub struct ArcadeButton {
    pub press: Property<f64>,
}

/// The flat silkscreen that the cap shader maps into its dish.
#[pax]
#[file("demo_ink.pax")]
pub struct DemoInk {}

static BUTTON: ShaderProgram = ShaderProgram {
    label: "Arcade button",
    passes: &[ShaderPass {
        label: "Candy pink plunger",
        source: include_str!("arcade_button.wgsl"),
        parameters: &[ShaderParameter {
            name: "press",
            ty: ShaderParameterType::Float,
        }],
        inputs: [ShaderInput::Subtree; 2],
        downsample: 1,
    }],
};

pub struct ArcadeButtonInstance {
    base: BaseInstance,
}

impl InstanceNode for ArcadeButtonInstance {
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
        f.debug_struct("ArcadeButton").finish()
    }

    fn shader_effect(&self, node: &ExpandedNode) -> Option<ShaderEffect> {
        let press = node.with_properties_unwrapped(|b: &mut ArcadeButton| b.press.get());
        Some(ShaderEffect {
            program: &BUTTON,
            parameters: vec![vec![ShaderValue::Float(press as f32)]],
            // Include the bezel's drop shadow.
            outset: 32.,
            lighting: Some(Default::default()),
        })
    }

    fn property_requires_occlusion_recompute(&self, _: &str) -> bool {
        false
    }
}
