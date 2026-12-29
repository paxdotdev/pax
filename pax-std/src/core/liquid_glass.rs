use pax_engine::api::LocalProperty;
use pax_engine::api::{Axis, Property};
use pax_engine::pax;
use pax_runtime::api::{
    borrow, Color, Layer, LiquidGlassVariant, NativeLiquidGlassScope, Numeric, Size,
};
use pax_runtime::{
    BaseInstance, ExpandedNode, InstanceFlags, InstanceNode, InstantiationArgs, RuntimeContext,
};
use std::iter;
use std::rc::Rc;

#[cfg(feature = "shaders")]
mod backdrop;
#[cfg(feature = "shaders")]
pub(super) use backdrop::{backdrop_effect, compositor_glass, OUTSET};

/// Styles descendant surfaces with the nearest glass scope.
///
/// Native Apple hosts use the system material. Elsewhere, the `shaders` feature
/// on WGPU gives each Group a rounded glass backing. On Web a flat Group in
/// a viewport Overlay or Scroller can filter the browser backdrop, including
/// scrolling artwork and text. Keep the lens outside intervening Frames,
/// Masks and subtree filters. Other Groups sample earlier GPU artwork on
/// the same canvas.
/// Keep foreground controls above the backing and outside the glass scope.
/// CPU rendering and builds without shaders keep the ordinary Group layout.
#[pax]
#[engine_import_path("pax_engine")]
#[custom(Default)]
#[primitive("pax_std::core::liquid_glass::LiquidGlassInstance")]
pub struct LiquidGlass {
    /// Whether this liquid-glass scope is active. When false, descendants opt out.
    pub enabled: Property<bool>,
    /// Desired spacing between grouped native Apple glass surfaces, in Pax units.
    pub spacing: Property<Size>,
    /// Whether supported Apple glass surfaces should use the interactive effect.
    pub interactive: Property<bool>,
    /// Optional tint for the glass material.
    pub tint: Property<Option<Color>>,
    /// Glass style. Defaults to `LiquidGlassVariant::Regular`. Use
    /// `LiquidGlassVariant::Clear` to see more of the backdrop.
    pub variant: Property<LiquidGlassVariant>,
}

impl Default for LiquidGlass {
    fn default() -> Self {
        Self {
            enabled: Property::new(true),
            spacing: Property::new(Size::Pixels(Numeric::F64(0.0))),
            interactive: Property::new(false),
            tint: Property::new(None),
            variant: Property::new(LiquidGlassVariant::Regular),
        }
    }
}

pub struct LiquidGlassInstance {
    base: BaseInstance,
}

impl LiquidGlassInstance {
    fn scope_property(
        expanded_node: &Rc<ExpandedNode>,
    ) -> LocalProperty<Option<NativeLiquidGlassScope>> {
        // Read the current binding before the shared snapshots are published.
        // Otherwise a glass surface can lag a button or slider by one event.
        let (enabled, spacing, interactive, tint, variant) = expanded_node
            .with_properties_unwrapped(|liquid_glass: &mut LiquidGlass| {
                (
                    liquid_glass.enabled.local(),
                    liquid_glass.spacing.local(),
                    liquid_glass.interactive.local(),
                    liquid_glass.tint.local(),
                    liquid_glass.variant.local(),
                )
            });
        let bounds = expanded_node.presentation_bounds();
        let group_id = expanded_node.id.to_u32();
        let deps = [
            enabled.untyped(),
            spacing.untyped(),
            interactive.untyped(),
            tint.untyped(),
            variant.untyped(),
            bounds.untyped(),
        ];

        // Only size affects spacing. Keep style changes immediately visible
        // without invalidating every descendant on translation.
        LocalProperty::computed(
            move || {
                if !enabled.get() {
                    return None;
                }
                let spacing = spacing.get().evaluate(bounds.get(), Axis::X).max(0.0);
                Some(NativeLiquidGlassScope {
                    group_id,
                    spacing,
                    interactive: interactive.get(),
                    tint: tint.get(),
                    variant: variant.get(),
                })
            },
            &deps,
        )
    }

    fn mount_children_with_scope(
        self: Rc<Self>,
        expanded_node: &Rc<ExpandedNode>,
        context: &Rc<RuntimeContext>,
        recurse_control_flow: bool,
    ) {
        let env = Rc::clone(&expanded_node.stack);
        let children = borrow!(self.base().get_instance_children());
        let children_with_envs = children.iter().cloned().zip(iter::repeat(env));
        let scope = Self::scope_property(expanded_node);
        let children = expanded_node.generate_children_with_liquid_glass_scope(
            children_with_envs,
            context,
            &expanded_node.parent_frame,
            &scope,
            true,
        );
        if recurse_control_flow {
            for child in children.iter() {
                child.recurse_control_flow_expansion(context);
            }
        }
        expanded_node.children.set(children);
    }
}

impl InstanceNode for LiquidGlassInstance {
    fn property_requires_input_recompute(&self, _property_name: &str) -> bool {
        false
    }

    fn instantiate(args: InstantiationArgs) -> Rc<Self>
    where
        Self: Sized,
    {
        Rc::new(Self {
            base: BaseInstance::new(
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

    fn handle_mount(
        self: Rc<Self>,
        expanded_node: &Rc<ExpandedNode>,
        context: &Rc<RuntimeContext>,
    ) {
        self.mount_children_with_scope(expanded_node, context, false);
    }

    fn handle_control_flow_node_expansion(
        self: Rc<Self>,
        expanded_node: &Rc<ExpandedNode>,
        context: &Rc<RuntimeContext>,
    ) {
        self.mount_children_with_scope(expanded_node, context, true);
    }

    fn resolve_debug(
        &self,
        f: &mut std::fmt::Formatter,
        expanded_node: Option<&ExpandedNode>,
    ) -> std::fmt::Result {
        match expanded_node {
            Some(expanded_node) => {
                expanded_node.with_properties_unwrapped(|_g: &mut LiquidGlass| {
                    f.debug_struct("LiquidGlass").finish()
                })
            }
            None => f.debug_struct("LiquidGlass").finish_non_exhaustive(),
        }
    }

    fn base(&self) -> &BaseInstance {
        &self.base
    }
}
