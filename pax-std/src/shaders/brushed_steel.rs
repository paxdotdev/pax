use pax_engine::*;
use pax_runtime::api::*;

/// Opaque brushed steel with fine directional grain and a narrow, bright scene-lit reflection.
/// Painted children supply the silhouette by default.
#[pax]
#[engine_import_path("pax_engine")]
#[custom(Default)]
#[primitive("pax_std::shaders::brushed_steel::BrushedSteelInstance")]
pub struct BrushedSteel {
    /// Opaque metal tint.
    pub base_color: Property<Color>,
    /// Directional grain contrast (0–2). One is the original steel; zero is smooth.
    pub grain_strength: Property<f64>,
    /// Fill the local layout rectangle on WGPU, skipping the child alpha capture. Defaults to false.
    pub rectangular_coverage: Property<bool>,
}

impl Default for BrushedSteel {
    fn default() -> Self {
        Self {
            base_color: Property::new(Color::from_rgba_0_1([0.64, 0.66, 0.68, 1.0])),
            grain_strength: Property::new(1.0),
            rectangular_coverage: Property::new(false),
        }
    }
}

const STEEL_PASS: ShaderPass = ShaderPass {
    label: "Brushed steel",
    source: include_str!("brushed_steel.wgsl"),
    parameters: &[ShaderParameter {
        name: "steel",
        ty: ShaderParameterType::Vec4,
    }],
    inputs: [ShaderInput::Subtree; 2],
    downsample: 1,
};

static STEEL: ShaderProgram = ShaderProgram {
    label: STEEL_PASS.label,
    passes: &[STEEL_PASS],
};
static RECTANGULAR_STEEL: ShaderProgram = ShaderProgram {
    label: STEEL_PASS.label,
    passes: &[ShaderPass {
        inputs: [ShaderInput::SolidColor([255; 4]); 2],
        ..STEEL_PASS
    }],
};

impl BrushedSteel {
    fn recipe(&self) -> ShaderEffect {
        let [r, g, b, _] = self.base_color.get().to_rgba_0_1();
        ShaderEffect {
            program: if self.rectangular_coverage.get() {
                &RECTANGULAR_STEEL
            } else {
                &STEEL
            },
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
    fn rectangular_coverage_skips_the_capture_and_preserves_the_finish() {
        let steel = BrushedSteel::default();
        steel.grain_strength.set(0.5);
        let captured = steel.recipe();
        assert!(captured.program.samples_subtree());

        steel.rectangular_coverage.set(true);
        let rectangle = steel.recipe();
        assert!(!rectangle.program.samples_subtree());
        assert_eq!(
            rectangle.program.passes[0].inputs,
            [ShaderInput::SolidColor([255; 4]); 2]
        );
        assert_eq!(
            rectangle.program.passes[0].source,
            captured.program.passes[0].source
        );
        assert_eq!(rectangle.parameters, captured.parameters);
        assert_eq!(rectangle.lighting, captured.lighting);

        steel.rectangular_coverage.set(false);
        assert!(steel.recipe().program.samples_subtree());
    }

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
