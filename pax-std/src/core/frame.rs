use pax_engine::api::LocalProperty;
use std::iter;
use std::rc::Rc;

use crate::common::{native_surface_opacity, patch_if_needed};
use kurbo::{Affine, BezPath, RoundedRect, Shape};
use pax_engine::*;
use pax_message::{AnyCreatePatch, FramePatch};
use pax_runtime::api::{bez_path_to_svg_path_data, Layer, Property, RenderContext};
use pax_runtime::{
    bind_content_autosize, BaseInstance, ExpandedNode, ExpandedNodeIdentifier, InstanceFlags,
    InstanceNode, InstantiationArgs, RuntimeContext,
};
use_RefCell!();
use pax_runtime::api::{borrow, borrow_mut, use_RefCell};

#[derive(PartialEq)]
enum ClipSurface {
    Scroller(ExpandedNodeIdentifier),
    Layer(usize),
}

fn mark_canvas_descendants_dirty(
    expanded_node: &ExpandedNode,
    context: &Rc<RuntimeContext>,
    resize_only: bool,
) {
    for child in expanded_node.presentation_children(context).iter() {
        // This Frame clips its own canvas layer. A nested native scroll surface
        // owns its clipping/exposure and must not have its contents re-recorded.
        if child.occlusion.get().render_layer_id != expanded_node.occlusion.get().render_layer_id
            && context
                .get_layer_scroller_owner(child.occlusion.get().render_layer_id)
                .is_some()
        {
            continue;
        }
        if borrow!(child.instance_node).base().flags().layer == Layer::Canvas {
            if resize_only {
                context.mark_canvas_node_clip_dirty(child);
            } else {
                context.mark_canvas_node_dirty(child.id);
            }
            context.set_canvas_dirty(child.occlusion.get().render_layer_id);
        }
        mark_canvas_descendants_dirty(child, context, resize_only);
    }
}

/// A primitive that gathers children underneath a single render node with a shared base transform,
/// like `Group`, except `Frame` has the option of clipping rendering outside
/// of its bounds.
///
/// If clipping or the option of clipping is not required,
/// a `Group` will generally be a more performant and otherwise-equivalent
/// to `Frame`, since `Frame` creates a clipping mask.
#[pax]
#[engine_import_path("pax_engine")]
#[primitive("pax_std::core::frame::FrameInstance")]
#[custom(Default)]
#[pax_document(children)]
pub struct Frame {
    /// Automatically sizes the frame to its direct content children when possible.
    pub autosize: Property<bool>,
    /// Optional override for whether autosize manages the `x` axis.
    pub autosize_x: Property<Option<bool>>,
    /// Optional override for whether autosize manages the `y` axis.
    pub autosize_y: Property<Option<bool>>,
    // Controls whether this frame clips descendants outside its bounds.
    pub _clip_content: Property<bool>,
    /// Corner radius used for the frame clipping mask, in pixels.
    pub corner_radius: Property<f64>,
}

impl Default for Frame {
    fn default() -> Self {
        Self {
            autosize: Property::new(false),
            autosize_x: Property::new(None),
            autosize_y: Property::new(None),
            _clip_content: Property::new(true),
            corner_radius: Property::new(0.0),
        }
    }
}

// Runtime instance backing `<Frame>`.
pub struct FrameInstance {
    base: BaseInstance,
}

impl FrameInstance {
    fn clip_path_in_space(expanded_node: &ExpandedNode, transform: Affine) -> Option<BezPath> {
        expanded_node.with_properties_unwrapped(|frame: &mut Frame| {
            frame._clip_content.local().get().then(|| {
                frame_clip_path(
                    expanded_node.presentation_transform_and_bounds.get().bounds,
                    frame.corner_radius.local().get(),
                    transform,
                )
            })
        })
    }
}

fn frame_clip_path(bounds: (f64, f64), corner_radius: f64, transform: Affine) -> BezPath {
    let (width, height) = bounds;
    let max_radius = 0.5 * width.max(0.0).min(height.max(0.0));
    let radius = corner_radius.clamp(0.0, max_radius);
    transform * RoundedRect::new(0.0, 0.0, width, height, radius).to_path(0.1)
}

impl InstanceNode for FrameInstance {
    fn geometry_is_scroller_local(&self) -> bool {
        true
    }

    fn property_requires_clip_recompute(&self, name: &str) -> bool {
        matches!(name, "_clip_content" | "corner_radius")
    }

    fn property_requires_input_recompute(&self, _property_name: &str) -> bool {
        false
    }

    fn property_requires_occlusion_recompute(&self, name: &str) -> bool {
        // Viewport observers need the same clip inputs. Autosizing is tracked by placement.
        self.property_requires_clip_recompute(name)
    }

    fn supports_alpha_source_render(&self) -> bool {
        true
    }

    fn instantiate(args: InstantiationArgs) -> Rc<Self>
    where
        Self: Sized,
    {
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

    fn requires_non_reactive_update(&self, expanded_node: &ExpandedNode) -> bool {
        !expanded_node.content_measurement_bound.get()
    }

    fn update(self: Rc<Self>, expanded_node: &Rc<ExpandedNode>, context: &Rc<RuntimeContext>) {
        if expanded_node.content_measurement_bound.get() {
            return;
        }
        let ctx = expanded_node.get_node_context(context);
        let (autosize, autosize_x, autosize_y) =
            expanded_node.with_properties_unwrapped(|frame: &mut Frame| {
                (
                    frame.autosize.local(),
                    frame.autosize_x.local(),
                    frame.autosize_y.local(),
                )
            });
        bind_content_autosize(
            expanded_node,
            &ctx,
            "frame autosize",
            autosize,
            autosize_x,
            autosize_y,
        );
    }

    fn resolve_local_clip_path(&self, node: &ExpandedNode) -> Option<BezPath> {
        Self::clip_path_in_space(node, Affine::IDENTITY)
    }

    fn handle_pre_render(
        &self,
        expanded_node: &ExpandedNode,
        rtc: &Rc<RuntimeContext>,
        rcs: &mut dyn RenderContext,
    ) {
        // Only clip the node's own render layer; other layers can be hosted in different
        // DOM coordinate spaces (browser-owned scroller islands), so cross-layer clipping
        // can misalign and cull content.
        let layer_id = rcs
            .alpha_source_layer()
            .unwrap_or(expanded_node.occlusion.get().render_layer_id);

        if rcs.alpha_source_layer().is_none() && !rtc.is_canvas_dirty(&layer_id) {
            return;
        }

        // Render clips share the leaf primitives' owning-surface coordinate space.
        // World-space paths remain available above for occlusion and hit testing.
        let Some(local_path) = Self::clip_path_in_space(expanded_node, Affine::IDENTITY) else {
            return;
        };
        let projection =
            if rcs.alpha_source_layer().is_some() && expanded_node.has_perspective_camera() {
                rtc.canvas_projection_on_layer(expanded_node, layer_id)
            } else {
                rtc.canvas_surface_projection_for_node(expanded_node)
            };
        let transformed_bez_path = projection
            .map(|p| p.project_path(&local_path, None))
            .unwrap_or_default();

        // Clip stack nodes affect all descendant canvas draws on this layer. They intentionally
        // use the unbounded begin path; primitive tile culling happens at leaf draw nodes.
        if !rcs.begin_node(
            layer_id,
            expanded_node.id.to_u32(),
            expanded_node.occlusion.get().z_index,
            0,
        ) {
            return;
        }
        // our "save point" before clipping — restored to in the post_render
        rcs.save(layer_id);
        rcs.clip(layer_id, transformed_bez_path);
        let _ = rcs.end_node(layer_id, expanded_node.id.to_u32());
    }

    fn handle_post_render(
        &self,
        expanded_node: &ExpandedNode,
        rtc: &Rc<RuntimeContext>,
        rcs: &mut dyn RenderContext,
    ) {
        if !expanded_node
            .with_properties_unwrapped(|frame: &mut Frame| frame._clip_content.local().get())
        {
            return;
        }

        let layer_id = rcs
            .alpha_source_layer()
            .unwrap_or(expanded_node.occlusion.get().render_layer_id);

        if rcs.alpha_source_layer().is_none() && !rtc.is_canvas_dirty(&layer_id) {
            return;
        }

        // pop the clipping context from the stack
        rcs.restore(layer_id);
    }

    fn handle_mount(
        self: Rc<Self>,
        expanded_node: &Rc<ExpandedNode>,
        context: &Rc<RuntimeContext>,
    ) {
        let id = expanded_node.id.clone();
        if !expanded_node.is_render_source() {
            context.enqueue_native_message(pax_message::NativeMessage::FrameCreate(
                AnyCreatePatch {
                    id: id.to_u32(),
                    parent_frame: expanded_node.parent_frame.get().map(|v| v.to_u32()),
                    render_layer_id: 0,
                },
            ));
        }

        // below is the same as default impl for adding children in instance_node
        let env = Rc::clone(&expanded_node.stack);
        let children = borrow!(self.base().get_instance_children());
        let children_with_envs = children.iter().cloned().zip(iter::repeat(env));

        // NOTE: overwrite frame to be a new prop for all deps
        let this_frame_prop = LocalProperty::new(Some(expanded_node.id));
        let new_children =
            expanded_node.generate_children(children_with_envs, context, &this_frame_prop, true);
        expanded_node.children.set(new_children);

        // A source Frame has logical children/layout but no native container.
        if expanded_node.is_render_source() {
            return;
        }

        // send update message when relevant properties change
        let weak_self_ref = Rc::downgrade(&expanded_node);
        let cloned_context = Rc::clone(context);
        let last_patch = Rc::new(RefCell::new(FramePatch {
            id: id.to_u32(),
            ..Default::default()
        }));
        let last_canvas_clip = RefCell::new(None);

        let placement = expanded_node.native_placement(context);
        let size = expanded_node.presentation_bounds();
        let deps = [size.untyped()];
        let bounds = LocalProperty::computed_with_cutoff(move || size.get(), &deps, PartialEq::eq);
        let (clip_content, radius) = expanded_node.with_properties_unwrapped(|p: &mut Frame| {
            (p._clip_content.local(), p.corner_radius.local())
        });
        let deps = [
            placement.untyped(),
            bounds.untyped(),
            clip_content.untyped(),
            radius.untyped(),
            expanded_node.computed_opacity.untyped(),
            expanded_node.parent_frame.untyped(),
            expanded_node.occlusion.untyped(),
            expanded_node.canvas_owner_dependency(),
        ];

        expanded_node
            .changed_listener
            .replace_with(LocalProperty::computed_with_optional_inputs(
                &deps,
                [expanded_node.canvas_transform_and_bounds.untyped()],
                move |[observe_canvas]| {
                    let Some(expanded_node) = weak_self_ref.upgrade() else {
                        return;
                    };
                    let id = expanded_node.id.to_u32();
                    let mut old_state = borrow_mut!(last_patch);

                    let mut patch = FramePatch {
                        id,
                        ..Default::default()
                    };
                    expanded_node.with_properties_unwrapped(|properties: &mut Frame| {
                        let (owner, transform) = placement.get();
                        let (width, height) = bounds.get();
                        let layer = expanded_node.occlusion.get().render_layer_id;
                        let surface_owner = cloned_context.get_layer_scroller_owner(layer);
                        // The native affine placement is already in canvas coordinates
                        // when both name the same scroller. Composing through the window
                        // and back can change low bits even for a stationary local clip.
                        let local_clip_transform = owner
                            .filter(|id| Some(*id) == surface_owner.map(|n| n.to_u32()))
                            .and_then(|_| transform.as_slice().try_into().ok())
                            .map(Affine::new);
                        observe_canvas(local_clip_transform.is_none());
                        let corner_radius = properties.corner_radius.local().get();
                        let max_radius = 0.5 * width.max(0.0).min(height.max(0.0));
                        let clamped_radius = corner_radius.clamp(0.0, max_radius);
                        let geometry_changed = old_state.transform_scroller != Some(owner)
                            || old_state.transform.as_ref() != Some(&transform)
                            || old_state.size_x != Some(width)
                            || old_state.size_y != Some(height)
                            || old_state.corner_radius != Some(corner_radius)
                            || old_state.clip_content != Some(clip_content.get());
                        // Order/opacity-only updates do not project or serialize paths.
                        let clip_path = if !geometry_changed {
                            old_state.clip_path.clone().unwrap_or_default()
                        } else if properties._clip_content.local().get()
                            && clamped_radius > f64::EPSILON
                        {
                            let rect = RoundedRect::new(0.0, 0.0, width, height, clamped_radius);
                            let bez_path = if owner.is_some() {
                                Affine::new(transform.clone().try_into().unwrap())
                                    * rect.to_path(0.1)
                            } else {
                                cloned_context
                                    .native_presentation_projection_for_node(&expanded_node)
                                    .map(|plane| plane.project_path(&rect.to_path(0.1), None))
                                    .unwrap_or_default()
                            };
                            bez_path_to_svg_path_data(&bez_path)
                        } else {
                            String::new()
                        };

                        let owner_changed = patch_if_needed(
                            &mut old_state.transform_scroller,
                            &mut patch.transform_scroller,
                            owner,
                        );
                        let updates = [
                            patch_if_needed(
                                &mut old_state.clip_is_rect,
                                &mut patch.clip_is_rect,
                                true,
                            ),
                            patch_if_needed(
                                &mut old_state.clip_content,
                                &mut patch.clip_content,
                                properties._clip_content.local().get(),
                            ),
                            patch_if_needed(
                                &mut old_state.corner_radius,
                                &mut patch.corner_radius,
                                corner_radius,
                            ),
                            patch_if_needed(&mut old_state.size_x, &mut patch.size_x, width),
                            patch_if_needed(&mut old_state.size_y, &mut patch.size_y, height),
                            patch_if_needed(
                                &mut old_state.transform,
                                &mut patch.transform,
                                transform.clone(),
                            ),
                            patch_if_needed(
                                &mut old_state.clip_path,
                                &mut patch.clip_path,
                                clip_path,
                            ),
                            patch_if_needed(
                                &mut old_state.opacity,
                                &mut patch.opacity,
                                native_surface_opacity(&expanded_node, &cloned_context),
                            ),
                            patch_if_needed(
                                &mut old_state.parent_frame,
                                &mut patch.parent_frame,
                                expanded_node.parent_frame.get().map(|v| v.to_u32()),
                            ),
                        ];

                        if owner_changed {
                            patch.transform = Some(transform);
                            patch.clip_path = old_state.clip_path.clone();
                        }
                        let content_changed = owner_changed || updates.into_iter().any(|v| v);
                        let clips = clip_content.get();
                        let native_canvas_changed = if clips {
                            content_changed
                        } else {
                            patch.transform.is_some()
                                || patch.opacity.is_some()
                                || patch.parent_frame.is_some()
                        };
                        let order_changed = patch_if_needed(
                            &mut old_state.z_index,
                            &mut patch.z_index,
                            expanded_node.occlusion.get().z_index,
                        );
                        if content_changed || order_changed {
                            cloned_context.enqueue_native_message(
                                pax_message::NativeMessage::FrameUpdate(patch),
                            );
                        }
                        // A scroller keeps the same clip when an earlier scroller
                        // takes its layer number. Reconciliation replays the new slot.
                        let surface =
                            surface_owner.map_or(ClipSurface::Layer(layer), ClipSurface::Scroller);
                        let (transform, size) = local_clip_transform
                            .map(|transform| (transform, (width, height)))
                            .unwrap_or_else(|| {
                                let p = expanded_node.canvas_transform_and_bounds.get();
                                (Affine::from(p.transform), p.bounds)
                            });
                        // A disabled clip has no shape. Children that depend on the
                        // Frame's dimensions still observe their own layout changes.
                        let clip_context = (
                            transform,
                            clips.then_some(clamped_radius),
                            expanded_node.computed_opacity.get(),
                            surface,
                            expanded_node.parent_frame.get(),
                        );
                        let canvas_clip = (clip_context, clips.then_some(size));
                        // Resizing just the aperture needs fresh coverage but not fresh
                        // local paint. Resized children invalidate their own bounds.
                        let previous = last_canvas_clip.borrow();
                        let canvas_changed = previous.as_ref() != Some(&canvas_clip);
                        let resize_only = canvas_changed
                            && previous.as_ref().is_some_and(|old| old.0 == canvas_clip.0);
                        drop(previous);
                        *last_canvas_clip.borrow_mut() = Some(canvas_clip);
                        if canvas_changed
                            || (native_canvas_changed
                                && local_clip_transform.is_none()
                                && !expanded_node.has_surface_local_canvas_placement())
                        {
                            mark_canvas_descendants_dirty(
                                &expanded_node,
                                &cloned_context,
                                resize_only,
                            );
                        }
                    });
                },
            ));
    }

    fn handle_unmount(&self, expanded_node: &Rc<ExpandedNode>, context: &Rc<RuntimeContext>) {
        let id = expanded_node.id.clone();
        // Reset so that native_message sending updates while unmounted
        expanded_node
            .changed_listener
            .replace_with(LocalProperty::default());
        if !expanded_node.is_render_source() {
            context.enqueue_native_message(pax_message::NativeMessage::FrameDelete(id.to_u32()));
        }
    }

    fn resolve_debug(
        &self,
        f: &mut std::fmt::Formatter,
        expanded_node: Option<&ExpandedNode>,
    ) -> std::fmt::Result {
        match expanded_node {
            Some(expanded_node) => expanded_node
                .with_properties_unwrapped(|_f: &mut Frame| f.debug_struct("Frame").finish()),
            None => f.debug_struct("Frame").finish_non_exhaustive(),
        }
    }

    fn base(&self) -> &BaseInstance {
        &self.base
    }

    fn clips_content(&self, expanded_node: &ExpandedNode) -> bool {
        expanded_node
            .with_properties_unwrapped(|props: &mut Frame| props._clip_content.local().get())
    }
}

#[cfg(test)]
mod invalidation_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_clip_tracks_its_surface_without_reapplying_the_scroller_offset() {
        let scroller_world = Affine::translate((32.0, 80.0)) * Affine::scale(1.5);
        let tile_in_scroller = Affine::translate((288.0, 140.0));
        let tile_world = scroller_world * tile_in_scroller;
        let bounds = (288.0, 140.0);
        for radius in [0.0, 18.0, 500.0] {
            let world_path = frame_clip_path(bounds, radius, tile_world);
            let surface_path =
                frame_clip_path(bounds, radius, scroller_world.inverse() * tile_world);
            let expected = frame_clip_path(bounds, radius, tile_in_scroller);
            assert_eq!(surface_path.bounding_box(), expected.bounding_box());
            assert_eq!(
                (scroller_world * surface_path).bounding_box(),
                world_path.bounding_box()
            );
        }
    }
}
