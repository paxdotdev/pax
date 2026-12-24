use pax_kit::pax_engine::pax_runtime::{
    BaseInstance, ExpandedNode, InstanceFlags, InstanceNode, InstantiationArgs,
};
use pax_kit::*;
use std::rc::Rc;

/// A short-lived strip of dust along the seam where the editor breaks through.
#[pax]
#[primitive("pax_website::charge_smoke::ChargeSmokeInstance")]
pub struct ChargeSmoke {
    pub age: Property<f64>,
    pub vertical: Property<bool>,
    pub light_mode: Property<bool>,
}

static SMOKE: ShaderProgram = ShaderProgram {
    label: "Edge charges",
    passes: &[ShaderPass {
        label: "Dust plumes",
        source: include_str!("charge_smoke.wgsl"),
        parameters: &[
            ShaderParameter {
                name: "time",
                ty: ShaderParameterType::Float,
            },
            ShaderParameter {
                name: "vertical",
                ty: ShaderParameterType::Float,
            },
            ShaderParameter {
                name: "light",
                ty: ShaderParameterType::Float,
            },
        ],
        // Procedural only: no capture of the moving panel or editor.
        inputs: [ShaderInput::SolidColor([0; 4]); 2],
        downsample: 2,
    }],
};

pub struct ChargeSmokeInstance {
    base: BaseInstance,
}

impl InstanceNode for ChargeSmokeInstance {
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
        f.debug_struct("ChargeSmoke").finish()
    }

    fn shader_effect(&self, node: &ExpandedNode) -> Option<ShaderEffect> {
        let parameters = node.with_properties_unwrapped(|smoke: &mut ChargeSmoke| {
            vec![
                ShaderValue::Float(smoke.age.get() as f32),
                ShaderValue::Float(u8::from(smoke.vertical.get()) as f32),
                ShaderValue::Float(u8::from(smoke.light_mode.get()) as f32),
            ]
        });
        Some(ShaderEffect {
            program: &SMOKE,
            parameters: vec![parameters],
            outset: 0.,
            lighting: None,
        })
    }

    // The shader paints without child geometry. Give its isolated surface
    // stable coverage so the compositor allocates a canvas for the plumes.
    fn resolve_local_occlusion_path(&self, node: &ExpandedNode) -> Option<kurbo::BezPath> {
        use kurbo::Shape;
        let (w, h) = node.presentation_transform_and_bounds.get().bounds;
        Some(kurbo::Rect::new(0., 0., w, h).into_path(0.1))
    }

    fn property_requires_occlusion_recompute(&self, _: &str) -> bool {
        false
    }
}
