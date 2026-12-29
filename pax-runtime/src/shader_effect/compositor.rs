//! Optional platform backdrops at browser-owned presentation boundaries.
use crate::{ExpandedNode, RuntimeContext};
use pax_message::{AnyCreatePatch, CompositorEffectPatch, CompositorSurfacePatch, NativeMessage};
use pax_runtime_api::{borrow, properties::UntypedProperty, CompositorEffect, LocalProperty};
use std::cell::RefCell;
use std::rc::Rc;

/// Install the default compositor binding for a layout-only primitive overriding
/// mount. Call after expanding children. The runtime owns surface teardown.
pub fn bind_compositor_effect(node: &Rc<ExpandedNode>, context: &Rc<RuntimeContext>) {
    let deps: Vec<_> = borrow!(node.properties_scope)
        .values()
        .map(|v| v.get_untyped_property().clone())
        .chain([
            node.presentation_transform_and_bounds.untyped(),
            #[cfg(feature = "3d")]
            node.presentation_geometry().untyped(),
            node.presentation_layer.untyped(),
            node.parent_frame.untyped(),
            node.computed_opacity.untyped(),
            node.occlusion.untyped(),
        ])
        .collect();
    let weak = Rc::downgrade(node);
    let context = Rc::clone(context);
    let binding = CompositorBinding::default();
    node.changed_listener.replace_with(LocalProperty::computed(
        move || {
            if let Some(node) = weak.upgrade() {
                binding.sync(&node, &context, true, &[]);
            }
        },
        &deps,
    ));
}

struct Surface {
    recipe: LocalProperty<Option<Rc<CompositorEffect>>>,
    previous: Option<Rc<CompositorEffect>>,
    placement: CompositorSurfacePatch,
}

impl Surface {
    fn new(node: &Rc<ExpandedNode>, inputs: &[UntypedProperty]) -> Self {
        // Displacement fields are local. Translating or fading the surface
        // must not rebuild or reserialize a field on every animation tick.
        let tab = node.presentation_transform_and_bounds.clone();
        let size = LocalProperty::computed_with_cutoff(
            move || tab.get().bounds,
            &[node.presentation_transform_and_bounds.untyped()],
            PartialEq::eq,
        );
        let common = node.get_common_properties();
        let common = borrow!(common);
        let deps: Vec<_> = borrow!(node.properties_scope)
            .iter()
            .filter(|(name, v)| !common.is_common_slot(name, v))
            .map(|(_, v)| v.get_untyped_property().clone())
            .chain([size.untyped()])
            .chain(inputs.iter().cloned())
            .collect();
        let weak = Rc::downgrade(node);
        let recipe = LocalProperty::computed_with_cutoff(
            move || {
                let node = weak.upgrade()?;
                let _ = size.get();
                let effect = borrow!(node.instance_node).compositor_effect(&node);
                effect.map(Rc::new)
            },
            &deps,
            PartialEq::eq,
        );
        Self {
            recipe,
            previous: None,
            placement: Default::default(),
        }
    }

    fn update(&mut self, node: &ExpandedNode, ctx: &RuntimeContext, effect: Rc<CompositorEffect>) {
        let id = node.id.to_u32();
        let mut patch = CompositorSurfacePatch {
            id,
            ..Default::default()
        };
        let (width, height) = node.presentation_transform_and_bounds.get().bounds;
        let old = &mut self.placement;
        macro_rules! update {
            ($field:ident, $value:expr) => {{
                let value = $value;
                if old.$field.as_ref() == Some(&value) {
                    false
                } else {
                    old.$field = Some(value.clone());
                    patch.$field = Some(value);
                    true
                }
            }};
        }
        let changes = [
            update!(parent_frame, node.parent_frame.get().map(|id| id.to_u32())),
            update!(size_x, width),
            update!(size_y, height),
            update!(
                corner_radius,
                effect.corner_radius.max(0.).min(0.5 * width.min(height))
            ),
            update!(transform, ctx.native_presentation_matrix_for_node(node)),
            update!(opacity, node.native_surface_opacity(ctx)),
            update!(z_index, node.occlusion.get().z_index),
        ];
        if !self
            .previous
            .as_ref()
            .is_some_and(|old| Rc::ptr_eq(old, &effect))
        {
            patch.effect = Some(CompositorEffectPatch {
                blur: effect.blur.max(0.),
                saturation: effect.saturation.max(0.),
                tint: effect.tint.map(|c| c.clamp(0., 1.)),
                edge_light: effect.edge_light.clamp(0., 1.),
                displacement: (self.previous.as_ref().and_then(|e| e.displacement.as_ref())
                    != effect.displacement.as_ref())
                .then(|| effect.displacement.clone()),
            });
            self.previous = Some(effect);
        }
        if patch.effect.is_some() || changes.into_iter().any(|changed| changed) {
            ctx.enqueue_native_message(NativeMessage::CompositorSurfaceUpdate(patch));
        }
    }
}

// Keep the cache off ordinary layout nodes. A surface exists only while its
// backing can see the browser's scrolling layers.
#[derive(Default)]
#[doc(hidden)]
pub struct CompositorBinding(RefCell<Option<Box<Surface>>>);

// A flat lens can share the browser's scrolling pane. Its native parent
// must be that Scroller itself, never an intervening Frame or Mask. An
// authored viewport Overlay instead lives at the root. Temporary flights
// and descendants needed for subtree captures stay on the canvas.
fn browser_backdrop(node: &ExpandedNode) -> bool {
    let frame = node.parent_frame.get();
    let viewport = node.presentation_layer.get() != 0;
    if frame.is_none() && !viewport {
        return false;
    }
    let mut parent = node.presentation_parent_node();
    while let Some(ancestor) = parent {
        if ancestor.shader_effect_bound.get() {
            return false;
        }
        let instance = borrow!(ancestor.instance_node);
        if instance.is_overlay() {
            return viewport && frame.is_none();
        }
        if instance.scrolls_content(&ancestor) {
            return frame == Some(ancestor.id) && !node.move_in_flight.get();
        }
        parent = ancestor.presentation_parent_node();
    }
    false
}

impl CompositorBinding {
    pub fn sync(
        &self,
        node: &Rc<ExpandedNode>,
        ctx: &RuntimeContext,
        enabled: bool,
        inputs: &[UntypedProperty],
    ) -> bool {
        let eligible = enabled
            && ctx.gpu_target().is_some_and(|target| target.web)
            && !node.is_render_source()
            && !node.has_perspective_camera()
            && browser_backdrop(node);
        if !eligible && self.0.borrow().is_none() {
            return false;
        }
        let mut state = self.0.borrow_mut();
        let recipe = if eligible {
            state
                .get_or_insert_with(|| Box::new(Surface::new(node, inputs)))
                .recipe
                .get()
        } else {
            *state = None;
            None
        };
        let active = recipe.is_some();
        if node.compositor_backing.replace(active) != active {
            let id = node.id.to_u32();
            ctx.invalidate_scene_geometry(id);
            ctx.mark_occlusion_dirty_for_node(id);
            // Recreated native leaves have no copy of the previous occlusion mask.
            node.native_mask_hash.set(0);
            if active {
                if node.shader_effect_bound.get() {
                    let layer = node.occlusion.get().render_layer_id;
                    ctx.enqueue_canvas_node_removal(layer, id);
                    ctx.clear_canvas_node_dirty(&node.id);
                    ctx.set_canvas_dirty(layer);
                }
                ctx.enqueue_native_message(NativeMessage::CompositorSurfaceCreate(
                    AnyCreatePatch {
                        id,
                        parent_frame: node.parent_frame.get().map(|id| id.to_u32()),
                        render_layer_id: 0,
                    },
                ));
            } else {
                *state = None;
                ctx.enqueue_native_message(NativeMessage::CompositorSurfaceDelete(id));
            }
        }
        if let Some(effect) = recipe {
            state.as_mut().unwrap().update(node, ctx, effect);
        }
        active
    }
}
