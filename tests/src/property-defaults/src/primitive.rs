use pax_kit::pax_engine::api::Layer;
use pax_kit::pax_engine::pax_runtime::{
    BaseInstance, ExpandedNode, InstanceFlags, InstanceNode, InstantiationArgs, RuntimeContext,
};
use pax_kit::*;
use std::rc::Rc;

#[pax]
#[primitive("crate::primitive::WaveReadingInstance")]
pub struct WaveReading {
    #[pax_default(1.0)]
    pub density: Property<f64>,
    #[pax_default({self.density * 0.65})]
    pub amplitude: Property<f64>,
    pub reading: Property<f64>,
}

pub struct WaveReadingInstance {
    base: BaseInstance,
}

impl InstanceNode for WaveReadingInstance {
    fn instantiate(args: InstantiationArgs) -> Rc<Self> {
        Rc::new(Self {
            base: BaseInstance::new(
                args,
                InstanceFlags {
                    layer: Layer::DontCare,
                    invisible_to_slot: true,
                    invisible_to_raycasting: true,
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
        f.debug_struct("WaveReading").finish()
    }

    fn handle_mount(self: Rc<Self>, node: &Rc<ExpandedNode>, _: &Rc<RuntimeContext>) {
        // Publish the actual mounted primitive input to the containing sample.
        node.with_properties_unwrapped(|p: &mut WaveReading| {
            let input = p.amplitude.local();
            let deps = [input.untyped()];
            p.reading
                .local()
                .replace_with_computed(move || input.get(), &deps, None);
        });
    }
}
