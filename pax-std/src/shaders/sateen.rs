use pax_engine::*;
use pax_runtime::api::*;
use pax_runtime::{BaseInstance, ExpandedNode, InstanceFlags, InstanceNode, InstantiationArgs};
use std::rc::Rc;

/// A panel of gathered cloth. The shader supplies its uniform body colour.
/// The host supplies a cyclic phase and scoped Pax lights.
#[pax]
#[engine_import_path("pax_engine")]
#[custom(Default)]
#[primitive("pax_std::shaders::sateen::SateenInstance")]
pub struct Sateen {
    /// Opaque cloth tint, independent of the lights. Defaults to black sateen.
    pub body_color: Property<Color>,
    pub phase: Property<f64>,
    /// Average fold pitch in logical pixels.
    pub spacing: Property<f64>,
    pub depth: Property<f64>,
    pub sheen: Property<f64>,
    pub roughness: Property<f64>,
    pub half_resolution: Property<bool>,
    pub identity: Property<bool>,
}

impl Default for Sateen {
    fn default() -> Self {
        Self {
            body_color: Property::new(Color::from_hex("131114")),
            phase: Property::new(Self::INITIAL_PHASE),
            spacing: Property::new(187.),
            depth: Property::new(0.21),
            sheen: Property::new(0.25),
            roughness: Property::new(0.53),
            half_resolution: Property::new(true),
            identity: Property::new(false),
        }
    }
}

const fn float(name: &'static str) -> ShaderParameter {
    ShaderParameter {
        name,
        ty: ShaderParameterType::Float,
    }
}

const CLOTH: ShaderPass = ShaderPass {
    label: "Black sateen",
    source: include_str!("sateen.wgsl"),
    parameters: &[
        float("phase"),
        float("spacing"),
        float("depth"),
        float("sheen"),
        float("roughness"),
        ShaderParameter {
            name: "body_color",
            ty: ShaderParameterType::Vec4,
        },
        ShaderParameter {
            name: "extent",
            ty: ShaderParameterType::Vec2,
        },
    ],
    inputs: [ShaderInput::SolidColor([19, 17, 20, 255]); 2],
    downsample: 1,
};
const IDENTITY: ShaderPass = ShaderPass {
    label: "Curtain comparison",
    source: "fn effect(p: vec2<f32>) -> vec4<f32> { return sample_input0(p); }",
    // Include phase so playback invalidates the identity pass at the same cadence as the cloth.
    parameters: &[float("phase")],
    ..CLOTH
};

const fn program(label: &'static str, passes: &'static [ShaderPass]) -> ShaderProgram {
    ShaderProgram { label, passes }
}
static FULL: ShaderProgram = program("Sateen / full", &[CLOTH]);
static HALF: ShaderProgram = program(
    "Sateen / half",
    &[ShaderPass {
        downsample: 2,
        ..CLOTH
    }],
);
static IDENTITY_FULL: ShaderProgram = program("Identity / full", &[IDENTITY]);
static IDENTITY_HALF: ShaderProgram = program(
    "Identity / half",
    &[ShaderPass {
        downsample: 2,
        ..IDENTITY
    }],
);

impl Sateen {
    /// Playback speed used by the fixture and website for the passive side draft.
    pub const DEFAULT_DRAFT_SPEED: f64 = 1.95;

    /// Advance the cyclic cloth phase at the fixture’s desktop or compact cadence.
    /// Initialize `last_ms` when the visible clock mounts to resume the held pose.
    pub fn advance_draft(
        ctx: &NodeContext,
        last_ms: &Property<f64>,
        phase: &Property<f64>,
        speed: f64,
    ) {
        let now = ctx.elapsed_time_millis() as f64;
        let elapsed = now - last_ms.get();
        let hz = if ctx.viewport.get().width < 700. {
            30.
        } else {
            60.
        };
        if elapsed >= 100. || elapsed < 0. {
            last_ms.set(now);
        } else if elapsed >= 1000. / hz - 1. {
            last_ms.set(now);
            phase.set((phase.get() + speed * elapsed / 11000.).rem_euclid(1.));
        }
    }

    /// The tuned starting pose, in turns of the draft cycle.
    pub const INITIAL_PHASE: f64 = 0.16;

    fn recipe(&self, (w, h): (f64, f64)) -> ShaderEffect {
        let identity = self.identity.get();
        let mut values = vec![ShaderValue::Float(self.phase.get().rem_euclid(1.) as f32)];
        if !identity {
            values.extend([
                ShaderValue::Float(self.spacing.get().clamp(100., 480.) as f32),
                ShaderValue::Float(self.depth.get().clamp(0., 2.) as f32),
                ShaderValue::Float(self.sheen.get().clamp(0., 1.5) as f32),
                ShaderValue::Float(self.roughness.get().clamp(0., 1.) as f32),
                ShaderValue::Vec4(self.body_color.get().to_rgba_0_1().map(|c| c as f32)),
                ShaderValue::Vec2([w.max(1.) as f32, h.max(1.) as f32]),
            ]);
        }
        ShaderEffect {
            program: match (identity, self.half_resolution.get()) {
                (false, false) => &FULL,
                (false, true) => &HALF,
                (true, false) => &IDENTITY_FULL,
                (true, true) => &IDENTITY_HALF,
            },
            lighting: (!identity).then(ShaderLighting::default),
            parameters: vec![values],
            outset: 0.,
        }
    }
}

pub struct SateenInstance {
    base: BaseInstance,
}
impl InstanceNode for SateenInstance {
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
        f.debug_struct("Sateen").finish()
    }
    fn shader_effect(&self, node: &ExpandedNode) -> Option<ShaderEffect> {
        let bounds = node.presentation_transform_and_bounds.get().bounds;
        Some(node.with_properties_unwrapped(|cloth: &mut Sateen| cloth.recipe(bounds)))
    }
    fn property_requires_occlusion_recompute(&self, _: &str) -> bool {
        false
    }
}
