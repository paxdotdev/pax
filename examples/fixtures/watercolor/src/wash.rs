use pax_kit::pax_engine::pax_runtime::{
    BaseInstance, ExpandedNode, InstanceFlags, InstanceNode, InstantiationArgs,
};
use pax_kit::*;
use std::rc::Rc;

/// A pigment field whose children supply the negative-space alpha mask.
#[pax]
#[primitive("watercolor::wash::WashInstance")]
pub struct Wash {
    /// Position in the absorption sequence, from untouched paper (0) to dry pigment (1).
    pub progress: Property<f64>,
    /// Use translucent dye on a light substrate.
    pub light: Property<bool>,
    pub single: Property<bool>,
    pub portrait: Property<bool>,
    /// A positive distance in pixels selects a trailing wash and marks where
    /// it clears the foreground. Zero draws the standalone bloom or lettering.
    pub clear_at: Property<f64>,
}

const PASS: ShaderPass = ShaderPass {
    label: "Watercolor",
    source: include_str!("wash.wgsl"),
    parameters: &[
        ShaderParameter {
            name: "extent",
            ty: ShaderParameterType::Vec2,
        },
        ShaderParameter {
            name: "progress",
            ty: ShaderParameterType::Float,
        },
        ShaderParameter {
            name: "light",
            ty: ShaderParameterType::Float,
        },
        ShaderParameter {
            name: "single",
            ty: ShaderParameterType::Float,
        },
        ShaderParameter {
            name: "portrait",
            ty: ShaderParameterType::Float,
        },
        ShaderParameter {
            name: "clear_at",
            ty: ShaderParameterType::Float,
        },
    ],
    inputs: [ShaderInput::Subtree; 2],
    downsample: 1,
};

static PROGRAM: ShaderProgram = ShaderProgram {
    label: "Confluence",
    passes: &[PASS],
};

// The runoff branch returns before sampling the lettering. Asking for the
// empty subtree still allocates a capture and multisample target per tile.
static RUNOFF: ShaderProgram = ShaderProgram {
    label: "Confluence runoff",
    passes: &[ShaderPass {
        inputs: [ShaderInput::SolidColor([0; 4]); 2],
        ..PASS
    }],
};

impl Wash {
    fn recipe(&self, bounds: (f64, f64)) -> ShaderEffect {
        let clear_at = self.clear_at.get() as f32;
        ShaderEffect {
            program: if clear_at > 0. { &RUNOFF } else { &PROGRAM },
            parameters: vec![vec![
                ShaderValue::Vec2([bounds.0 as f32, bounds.1 as f32]),
                ShaderValue::Float(self.progress.get().clamp(0., 1.) as f32),
                ShaderValue::Float(if self.light.get() { 1. } else { 0. }),
                ShaderValue::Float(if self.single.get() { 1. } else { 0. }),
                ShaderValue::Float(if self.portrait.get() { 1. } else { 0. }),
                ShaderValue::Float(clear_at),
            ]],
            outset: 0.,
            lighting: None,
        }
    }
}

pub struct WashInstance {
    base: BaseInstance,
}

impl InstanceNode for WashInstance {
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
        f.debug_struct("Wash").finish()
    }
    fn shader_effect(&self, node: &ExpandedNode) -> Option<ShaderEffect> {
        let bounds = node.presentation_transform_and_bounds.get().bounds;
        Some(node.with_properties_unwrapped(|p: &mut Wash| p.recipe(bounds)))
    }
    fn property_requires_occlusion_recompute(&self, _: &str) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_trailing_wash_skips_its_mask() {
        let wash = Wash::default();
        for clear_at in [600., 0., -1.] {
            wash.clear_at.set(clear_at);
            let effect = wash.recipe((1376., 800.));
            effect.encode_parameters().unwrap();
            assert_eq!(effect.program.samples_subtree(), clear_at <= 0.);
        }
    }

    #[test]
    fn validate_watercolor_pass_and_uniform_layout() {
        let effect = Wash::default().recipe((1056., 528.));
        effect.encode_parameters().unwrap();
        assert!(effect.program.samples_subtree());

        let mut source = String::from("struct Parameters {\n");
        for parameter in PASS.parameters {
            let ty = match parameter.ty {
                ShaderParameterType::Float => "f32",
                ShaderParameterType::Vec2 => "vec2<f32>",
                _ => panic!("unexpected uniform type"),
            };
            source.push_str(&format!("@align(16) @size(16) {}: {ty},\n", parameter.name));
        }
        source.push_str("};\n@group(0) @binding(1) var<uniform> parameters: Parameters;\n");
        source.push_str("fn sample_input0(p:vec2<f32>) -> vec4<f32> {return vec4<f32>(p,0,1);}\n");
        source.push_str(
            &include_str!("../../../../pax-gpu/src/render_backend/effect.wgsl").replace(
                "PAX_INPUT0_ACTIVE_PIXELS",
                "active_pixels(textureDimensions(input0))",
            ),
        );
        source.push_str(PASS.source);
        let module = naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|error| panic!("{}", error.emit_to_string(&source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap_or_else(|error| panic!("{}", error.emit_to_string(&source)));
    }
}
