use pax_engine::{
    api::{Duration, Property},
    pax,
};
use pax_runtime::{
    api::Layer, bind_content_autosize, engine::startup::StartupAxes, BaseInstance, ExpandedNode,
    InstanceFlags, InstanceNode, InstantiationArgs, RuntimeContext,
};
use std::rc::Rc;

/// Prepare the first presentation of a group of children over one or more frames.
///
/// Put this inside an `if` to prepare on each opening. Removing an unseen group
/// cancels its work. Mounted children can run setup before they become visible.
/// Keep immediately interactive controls, such as a close button, outside it.
///
/// Add one direct `LoaderPax`, `LoaderBasic` or custom `Loader` for an
/// indicator sized to this boundary. Its exit delays content input without
/// holding back surrounding controls or contributing to measurement.
///
/// Sizing follows Group. An intrinsic extent can arrive several frames later.
/// Explicit dimensions still constrain their axes. Content outside the viewport
/// can finish later if the visible layout does not depend on its size.
#[pax]
#[engine_import_path("pax_engine")]
#[primitive("pax_std::core::deferred::DeferredInstance")]
#[pax_document(children)]
pub struct Deferred {
    /// In Web release and profiling builds, load the children's component code
    /// on demand. Use a literal boolean. Defaults to false. Code also used by
    /// the owner or indicator stays available. A failed download offers local
    /// retry even when successful loads are silent.
    pub split: Property<bool>,
    /// Upper allowance for nearby content after visible layout is ready.
    /// Defaults to zero. Unused time never holds back the first presentation.
    pub preflight: Property<Duration>,
    /// Measure omitted dimensions from the children once their layout is ready.
    pub autosize: Property<bool>,
    /// Override automatic measurement of an omitted width.
    pub autosize_x: Property<Option<bool>>,
    /// Override automatic measurement of an omitted height.
    pub autosize_y: Property<Option<bool>>,
}

pub struct DeferredInstance {
    base: BaseInstance,
}

impl InstanceNode for DeferredInstance {
    fn defers_mount(&self) -> bool {
        true
    }

    fn instantiate(args: InstantiationArgs) -> Rc<Self> {
        Rc::new(Self {
            base: BaseInstance::with_authored_children(
                args,
                InstanceFlags {
                    invisible_to_slot: false,
                    invisible_to_raycasting: true,
                    layer: Layer::DontCare,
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
        f.debug_struct("Deferred").finish()
    }

    fn may_supply_clip(&self) -> bool {
        false
    }

    fn geometry_is_scroller_local(&self) -> bool {
        true
    }

    fn has_current_extent(&self, node: &Rc<ExpandedNode>, axes: StartupAxes) -> bool {
        if !node.is_preparing() {
            return true;
        }
        let common = node.get_common_properties();
        let common = common.borrow();
        (!axes.x || common.width.get().is_some()) && (!axes.y || common.height.get().is_some())
    }

    fn requires_non_reactive_update(&self, node: &ExpandedNode) -> bool {
        !node.content_measurement_bound.get()
    }

    fn update(self: Rc<Self>, node: &Rc<ExpandedNode>, context: &Rc<RuntimeContext>) {
        if node.content_measurement_bound.get() || !node.can_measure_content(context) {
            return;
        }
        let (autosize, x, y) = node.with_properties_unwrapped(|group: &mut Deferred| {
            (
                group.autosize.local(),
                group.autosize_x.local(),
                group.autosize_y.local(),
            )
        });
        bind_content_autosize(
            node,
            &node.get_node_context(context),
            "deferred autosize",
            autosize,
            x,
            y,
        );
    }
}

/// Temporary presentation for a Deferred, ordinary Route or runnable.
///
/// Use a built-in directly for a single indicator or put custom content inside
/// this slot. Descendants inherit `@loader` and `ctx.loader()`. Loader content
/// is separate from the prepared subtree, its slots and intrinsic size.
///
/// On a Router, supplies a default for each ordinary route, including direct
/// visits. A Route can override it with a different indicator or use `<Loader/>`
/// for silence. A failed split download still offers local retry.
///
/// At the top level of a runnable, supplies a default for its single direct
/// Router. Without a direct Router it selects a standalone Web startup screen.
/// That slot takes one self-contained component without arguments.
#[pax]
#[engine_import_path("pax_engine")]
#[primitive("pax_std::core::deferred::LoaderInstance")]
pub struct Loader {}

pub struct LoaderInstance {
    base: BaseInstance,
}

impl InstanceNode for LoaderInstance {
    fn instantiate(args: InstantiationArgs) -> Rc<Self> {
        Rc::new(Self {
            base: BaseInstance::with_authored_children(
                args,
                InstanceFlags {
                    invisible_to_slot: true,
                    invisible_to_raycasting: true,
                    layer: Layer::DontCare,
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
        f.debug_struct("Loader").finish()
    }

    fn may_supply_clip(&self) -> bool {
        false
    }

    fn geometry_is_scroller_local(&self) -> bool {
        true
    }
}
