use pax_kit::pax_engine::pax_runtime::{
    BaseInstance, ExpandedNode, InstanceFlags, InstanceNode, InstantiationArgs,
};
use pax_kit::*;
use std::rc::Rc;

/// A bank of lamps painted in one pass, without adding lights to the room.
#[pax]
#[primitive("pax_website::marquee_arrow::MarqueeArrowInstance")]
pub struct MarqueeArrow {
    pub columns: Property<f64>,
    pub outage: Property<f64>,
    pub vertical: Property<bool>,
    pub light_mode: Property<bool>,
    pub overlay: Property<bool>,
}

static LAMPS: ShaderProgram = ShaderProgram {
    label: "Marquee arrow",
    passes: &[ShaderPass {
        label: "Incandescent bulbs",
        source: include_str!("marquee_arrow.wgsl"),
        parameters: &[
            ShaderParameter {
                name: "columns",
                ty: ShaderParameterType::Float,
            },
            ShaderParameter {
                name: "outage",
                ty: ShaderParameterType::Float,
            },
            ShaderParameter {
                name: "vertical",
                ty: ShaderParameterType::Float,
            },
            ShaderParameter {
                name: "daylight",
                ty: ShaderParameterType::Float,
            },
            ShaderParameter {
                name: "overlay",
                ty: ShaderParameterType::Float,
            },
        ],
        inputs: [ShaderInput::SolidColor([0; 4]); 2],
        downsample: 1,
    }],
};

pub struct MarqueeArrowInstance {
    base: BaseInstance,
}

impl InstanceNode for MarqueeArrowInstance {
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
        f.debug_struct("MarqueeArrow").finish()
    }

    fn shader_effect(&self, node: &ExpandedNode) -> Option<ShaderEffect> {
        let values = node.with_properties_unwrapped(|arrow: &mut MarqueeArrow| {
            vec![
                ShaderValue::Float(arrow.columns.get() as f32),
                ShaderValue::Float(arrow.outage.get() as f32),
                ShaderValue::Float(u8::from(arrow.vertical.get()) as f32),
                ShaderValue::Float(u8::from(arrow.light_mode.get()) as f32),
                ShaderValue::Float(u8::from(arrow.overlay.get()) as f32),
            ]
        });
        Some(ShaderEffect {
            program: &LAMPS,
            parameters: vec![values],
            outset: 0.,
            lighting: None,
        })
    }

    fn property_requires_occlusion_recompute(&self, _: &str) -> bool {
        false
    }
}

// Nine columns, then a beat at full power and a beat with the bulbs cold.
// Negative values cool every filament together. Sampling at 25 Hz limits
// redraws during the chase and leaves both holds completely still.
fn chase(ms: u64) -> f64 {
    const COLUMN: u64 = 160;
    const FULL: u64 = 9 * COLUMN;
    const RESET: u64 = FULL + 840;
    const COOL: u64 = 160;
    let t = ms % (RESET + COOL + 640) / 40 * 40;
    if t < RESET {
        t.min(FULL) as f64 / COLUMN as f64
    } else {
        (t - RESET).min(COOL) as f64 / COOL as f64 - 1.
    }
}

pub(crate) fn chase_clock(
    now: LocalProperty<u64>,
    visible: LocalProperty<bool>,
    fired: LocalProperty<bool>,
) -> LocalProperty<f64> {
    use std::cell::Cell;
    let start = Cell::new(None);
    let last = Cell::new(0.);
    LocalProperty::computed_with_optional_inputs_and_cutoff(
        &[visible.untyped(), fired.untyped()],
        [now.untyped()],
        move |[tick]| {
            let running = visible.get() && !fired.get();
            tick(running);
            if running {
                let ms = now.get();
                let first = start.get().unwrap_or(ms);
                start.set(Some(first));
                last.set(chase(ms.saturating_sub(first)));
            } else {
                // Keep the charge in the lit bulbs when the explosion interrupts a wave.
                start.set(None);
            }
            last.get()
        },
        PartialEq::eq,
        "marquee chase",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_column_lights_once_before_the_two_holds() {
        for i in 0..=9 {
            assert_eq!(chase(i * 160), i as f64);
        }
        assert_eq!(chase(2200), 9.);
        assert_eq!(chase(2360), -0.5);
        assert_eq!(chase(2500), 0.);
        assert_eq!(chase(3079), 0.);
        assert_eq!(chase(3240), 1.);
    }

    #[test]
    fn clock_freezes_at_ignition_and_restarts_when_visible() {
        let now = LocalProperty::new(1000);
        let visible = LocalProperty::new(false);
        let fired = LocalProperty::new(false);
        let columns = chase_clock(now.clone(), visible.clone(), fired.clone());
        assert_eq!(columns.get(), 0.);
        visible.set(true);
        assert_eq!(columns.get(), 0.);
        now.set(1800);
        assert_eq!(columns.get(), 5.);
        fired.set(true);
        now.set(2200);
        assert_eq!(columns.get(), 5.);
        visible.set(false);
        fired.set(false);
        now.set(5500);
        assert_eq!(columns.get(), 5.);
        visible.set(true);
        assert_eq!(columns.get(), 0.);
    }
}
