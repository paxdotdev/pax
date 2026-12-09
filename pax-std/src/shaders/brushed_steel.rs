use pax_engine::*;
use pax_runtime::api::*;

/// Opaque brushed steel with fine directional grain and a narrow, bright scene-lit reflection.
/// The painted children supply the silhouette, not the metal's color or texture.
#[pax]
#[engine_import_path("pax_engine")]
#[custom(Default)]
#[primitive("pax_std::shaders::brushed_steel::BrushedSteelInstance")]
pub struct BrushedSteel {
    /// Opaque metal tint; the painted children supply alpha coverage.
    pub base_color: Property<Color>,
    /// Directional grain contrast (0–2). One is the original steel; zero is smooth.
    pub grain_strength: Property<f64>,
}

impl Default for BrushedSteel {
    fn default() -> Self {
        Self {
            base_color: Property::new(Color::from_rgba_0_1([0.64, 0.66, 0.68, 1.0])),
            grain_strength: Property::new(1.0),
        }
    }
}

static STEEL: ShaderProgram = ShaderProgram {
    label: "Brushed steel",
    passes: &[ShaderPass {
        label: "Brushed steel",
        source: include_str!("brushed_steel.wgsl"),
        parameters: &[ShaderParameter {
            name: "steel",
            ty: ShaderParameterType::Vec4,
        }],
        inputs: [ShaderInput::Subtree; 2],
        downsample: 1,
    }],
};

impl BrushedSteel {
    fn recipe(&self) -> ShaderEffect {
        let [r, g, b, _] = self.base_color.get().to_rgba_0_1();
        ShaderEffect {
            program: &STEEL,
            parameters: vec![vec![ShaderValue::Vec4([
                r as f32,
                g as f32,
                b as f32,
                self.grain_strength.get().clamp(0., 2.) as f32,
            ])]],
            lighting: Some(ShaderLighting::default()),
            outset: 0.0,
        }
    }
}

effect_instance!(BrushedSteelInstance, BrushedSteel);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tint_and_grain_are_independent_of_scene_lighting() {
        let steel = BrushedSteel::default();
        for (requested, expected) in [(1.0, 1.0), (-1.0, 0.0), (3.0, 2.0)] {
            steel.grain_strength.set(requested);
            let effect = steel.recipe();
            let ShaderValue::Vec4(uniform) = effect.parameters[0][0] else {
                panic!("steel uniform")
            };
            assert_eq!(uniform, [0.64, 0.66, 0.68, expected]);
            assert!(effect.lighting.is_some());
        }
    }
}
