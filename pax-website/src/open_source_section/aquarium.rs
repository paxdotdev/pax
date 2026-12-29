use pax_kit::pax_engine::pax_runtime::{
    BaseInstance, ExpandedNode, InstanceFlags, InstanceNode, InstantiationArgs,
};
use pax_kit::*;
use std::rc::Rc;

#[pax]
pub enum AquariumPart {
    #[default]
    Floor,
    Wall,
    Coral,
    Urchin,
    Crab,
}

// All five drawings share the letter clock. Water and coral share one
// low-frequency light field while the animal moves at the display rate.
// Keeping the coral's footprint and contact shadow in the same pass
// lets both follow the pencil reveal without another animated surface.
#[pax]
#[primitive("pax_website::open_source_section::aquarium::AquariumArtInstance")]
pub struct AquariumArt {
    pub part: Property<AquariumPart>,
    pub light_mode: Property<bool>,
    pub progress: Property<f64>,
    pub phase: Property<f64>,
    pub pinch: Property<f64>,
    pub yaw: Property<f64>,
    pub drive: Property<f64>,
    pub tank_width: Property<f64>,
    pub tank_height: Property<f64>,
}

macro_rules! drawing {
    ($name:ident, $source:expr, $sample:literal $(, $param:literal : $ty:ident)*) => {
        static $name: ShaderProgram = ShaderProgram {
            label: stringify!($name),
            passes: &[ShaderPass {
                label: stringify!($name),
                source: $source,
                parameters: &[
                    ShaderParameter { name: "progress", ty: ShaderParameterType::Float },
                    ShaderParameter { name: "light", ty: ShaderParameterType::Float },
                    $(ShaderParameter { name: $param, ty: ShaderParameterType::$ty },)*
                ],
                inputs: [ShaderInput::SolidColor([0; 4]); 2],
                downsample: $sample,
            }],
        };
    };
}

drawing!(FLOOR, concat!(
    include_str!("../../../pax-std/src/shaders/pool_floor.wgsl"),
    include_str!("shafts.wgsl"),
    include_str!("floor.wgsl")
), 2, "wave": Vec4);
drawing!(WALL, concat!(include_str!("shafts.wgsl"), include_str!("wall.wgsl")), 2, "wave": Float);
drawing!(CORAL, concat!(include_str!("shafts.wgsl"), include_str!("reef.wgsl")), 2, "reef": Vec4);
drawing!(URCHIN, concat!(include_str!("shafts.wgsl"), include_str!("reef.wgsl")), 1, "reef": Vec4);
drawing!(CRAB, include_str!("crab.wgsl"), 1, "rig": Vec4, "pinch": Float);

pub struct AquariumArtInstance {
    base: BaseInstance,
}

impl InstanceNode for AquariumArtInstance {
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
        f.debug_struct("AquariumArt").finish()
    }

    fn shader_effect(&self, node: &ExpandedNode) -> Option<ShaderEffect> {
        node.with_properties_unwrapped(|art: &mut AquariumArt| {
            use AquariumPart::*;
            use ShaderValue::{Float, Vec4};
            let mut values = vec![
                Float(art.progress.get() as f32),
                Float(u8::from(art.light_mode.get()) as f32),
            ];
            let mut lighting = None;
            let program = match art.part.get() {
                Floor => {
                    values.push(Vec4([art.phase.get() as f32, 0.57, 0.54, 2.]));
                    lighting = Some(Default::default());
                    &FLOOR
                }
                Wall => {
                    values.push(Float(art.phase.get() as f32));
                    &WALL
                }
                Coral => {
                    values.push(Vec4([
                        art.phase.get() as f32,
                        art.tank_width.get() as f32,
                        art.tank_height.get() as f32,
                        0.,
                    ]));
                    &CORAL
                }
                Urchin => {
                    values.push(Vec4([0., 0., 0., 1.]));
                    &URCHIN
                }
                Crab => {
                    let (sin, cos) = art.yaw.get().sin_cos();
                    values.push(Vec4([
                        cos as f32,
                        sin as f32,
                        art.phase.get().rem_euclid(1.) as f32,
                        art.drive.get() as f32,
                    ]));
                    values.push(Float(art.pinch.get() as f32));
                    &CRAB
                }
            };
            Some(ShaderEffect {
                program,
                parameters: vec![values],
                outset: 0.,
                lighting,
            })
        })
    }

    fn property_requires_occlusion_recompute(&self, _: &str) -> bool {
        false
    }
}
