use crate::common::{native_surface_opacity, patch_if_needed};
use kurbo::{Affine, BezPath, RoundedRect, Shape};
use pax_engine::api::{LocalProperty, PropertyBinding};
use pax_engine::api::{Property, Size};
use pax_engine::*;
use pax_message::{AnyCreatePatch, NativeInterrupt, ScrollerPatch};
use pax_runtime::api::{borrow, borrow_mut, use_RefCell, Layer, NodeContext};
use pax_runtime::{
    bind_content_measurement_effect, measure_content_children_forward_extents, BaseInstance,
    ContentMeasurementGeometry, ExpandedNode, ExpandedNodeIdentifier, InstanceFlags, InstanceNode,
    InstantiationArgs, RuntimeContext, ScrollerSurfaceState, ScrollerSurfaceStateChange,
};
use std::iter;
use std::rc::Rc;

use_RefCell!();

/// A scrolling container, which clips its bounds and offers platform-native scrolling
/// on either or both of the horizontal and vertical axes.
#[pax]
#[engine_import_path("pax_engine")]
#[inlined(
    <ScrollerHost
        scroll_pos_x=bind:scroll_pos_x
        scroll_pos_y=bind:scroll_pos_y
        scroll_width={self._resolved_scroll_width}
        scroll_height={self._resolved_scroll_height}
        corner_radius={self.corner_radius}
        snap_positions_x={self.snap_positions_x}
        snap_positions_y={self.snap_positions_y}
        _clip_content={!@suspended}
    >
        slot()
    </ScrollerHost>

    @settings {
        @mount: on_mount
    }

)]
#[custom(Default)]
#[pax_document(children)]
pub struct Scroller {
    /// Horizontal scroll offset, in pixels.
    pub scroll_pos_x: Property<f64>,
    /// Vertical scroll offset, in pixels.
    pub scroll_pos_y: Property<f64>,
    /// Width of the scrollable content pane.
    pub scroll_width: Property<Size>,
    /// Height of the scrollable content pane.
    pub scroll_height: Property<Size>,
    /// Automatically sizes the scroll pane on its default axes when possible.
    ///
    /// For `Scroller`, the default autosized axis is `y`; `x` remains bound to
    /// `scroll_width` unless `autosize_x` explicitly opts in.
    pub autosize: Property<bool>,
    /// Optional override for whether autosize manages the `x` axis.
    pub autosize_x: Property<Option<bool>>,
    /// Optional override for whether autosize manages the `y` axis.
    pub autosize_y: Property<Option<bool>>,
    /// Corner radius for the scroller clipping region, in pixels.
    /// When clipping is enabled, pointer targeting follows the same rounded boundary.
    pub corner_radius: Property<f64>,
    /// Scroll snap anchors expressed in px/% along each axis.
    /// Web uses CSS snapping; Apple and Windows use native snapping. Linux preserves
    /// GTK momentum, then snaps after a guarded settling period. Actual native positions
    /// are mirrored back to the bound scroll offsets.
    pub snap_positions_x: Property<Vec<Size>>,
    /// Vertical scroll snap anchors expressed in px/%.
    pub snap_positions_y: Property<Vec<Size>>,

    // Controls whether the scroller clips content to its own bounds.
    // Used by pax create; might become public once the API is settled.
    pub _clip_content: Property<bool>,

    // Host-facing resolved content width after applying autosize semantics.
    pub _resolved_scroll_width: Property<Size>,
    // Host-facing resolved content height after applying autosize semantics.
    pub _resolved_scroll_height: Property<Size>,
}

impl Default for Scroller {
    fn default() -> Self {
        Self {
            scroll_pos_x: Default::default(),
            scroll_pos_y: Default::default(),
            scroll_width: Default::default(),
            scroll_height: Default::default(),
            autosize: Property::new(false),
            autosize_x: Property::new(None),
            autosize_y: Property::new(None),
            corner_radius: Property::new(0.0),
            snap_positions_x: Default::default(),
            snap_positions_y: Default::default(),
            _clip_content: Property::new(true),
            _resolved_scroll_width: Default::default(),
            _resolved_scroll_height: Default::default(),
        }
    }
}

#[pax]
#[engine_import_path("pax_engine")]
#[primitive("pax_std::core::scroller::ScrollerHostInstance")]
#[custom(Default)]
// Internal native-host component used by `Scroller`.
pub struct ScrollerHost {
    // Internal web-host origin for cyclic rails. Children keep stable content
    // coordinates while the finite browser scroll pane recenters. Not a public
    // cross-platform Scroller API; ordinary Scroller leaves these at zero.
    pub _content_origin_x: Property<f64>,
    pub _content_origin_y: Property<f64>,
    // A standing request in local pixels/second. Zero pauses; an omitted
    // property keeps ordinary scrollers out of web motion tracking entirely.
    pub _auto_scroll_velocity_x: Property<Option<f64>>,
    // Host feedback only. Defer equivalent position changes during native input.
    pub _user_scrolling_x: Property<bool>,
    // Bound horizontal scroll offset mirrored to/from the platform-native host.
    pub scroll_pos_x: Property<f64>,
    // Bound vertical scroll offset mirrored to/from the platform-native host.
    pub scroll_pos_y: Property<f64>,
    // Native inner pane width.
    pub scroll_width: Property<Size>,
    // Native inner pane height.
    pub scroll_height: Property<Size>,
    // Native clipping corner radius.
    pub corner_radius: Property<f64>,
    // Horizontal native snap anchors.
    pub snap_positions_x: Property<Vec<Size>>,
    // Vertical native snap anchors.
    pub snap_positions_y: Property<Vec<Size>>,
    // Scroll offset actually presented by the native host, including tile-window offsets.
    pub _presentation_scroll_x: Property<f64>,
    // Scroll offset actually presented by the native host, including tile-window offsets.
    pub _presentation_scroll_y: Property<f64>,
    // Controls native host clipping.
    pub _clip_content: Property<bool>,
}

impl Default for ScrollerHost {
    fn default() -> Self {
        Self {
            _content_origin_x: Default::default(),
            _content_origin_y: Default::default(),
            _auto_scroll_velocity_x: Default::default(),
            _user_scrolling_x: Default::default(),
            scroll_pos_x: Default::default(),
            scroll_pos_y: Default::default(),
            scroll_width: Default::default(),
            scroll_height: Default::default(),
            corner_radius: Property::new(0.0),
            snap_positions_x: Default::default(),
            snap_positions_y: Default::default(),
            _presentation_scroll_x: Default::default(),
            _presentation_scroll_y: Default::default(),
            _clip_content: Property::new(true),
        }
    }
}

// Runtime instance backing `<ScrollerHost>`.
pub struct ScrollerHostInstance {
    base: BaseInstance,
    // Instance templates can expand more than once. Track observation revisions
    // per mounted host, never as shared state between those expansions.
    native_observations: Rc<RefCell<std::collections::HashMap<u32, NativeScrollObservation>>>,
}

#[derive(Default)]
struct NativeScrollObservation {
    property_revisions: [Option<u64>; 2],
    input_revisions: [Option<u32>; 2],
}

fn mark_canvas_descendants_dirty(expanded_node: &ExpandedNode, context: &Rc<RuntimeContext>) {
    for child in expanded_node.presentation_children(context).iter() {
        if borrow!(child.instance_node).base().flags().layer == Layer::Canvas {
            context.mark_canvas_node_dirty(child.id);
            context.set_canvas_dirty(child.occlusion.get().render_layer_id);
        }
        mark_canvas_descendants_dirty(child, context);
    }
}

fn resolve_scroller_island_layer(
    expanded_node: &ExpandedNode,
    context: &RuntimeContext,
) -> Option<usize> {
    if let Some(layer_id) = expanded_node.browser_content_layer_id.get() {
        return Some(layer_id as usize);
    }

    let own_layer = expanded_node.occlusion.get().render_layer_id;
    fn find_descendant_layer(
        node: &ExpandedNode,
        own_layer: usize,
        context: &RuntimeContext,
    ) -> Option<usize> {
        let mut resolved: Option<usize> = None;
        for child in node.presentation_children(context).iter() {
            let child_layer = child.occlusion.get().render_layer_id;
            if child_layer != own_layer {
                resolved = Some(match resolved {
                    Some(current) => current.min(child_layer),
                    None => child_layer,
                });
            }
            if let Some(descendant_layer) = find_descendant_layer(child, own_layer, context) {
                resolved = Some(match resolved {
                    Some(current) => current.min(descendant_layer),
                    None => descendant_layer,
                });
            }
        }
        resolved
    }

    find_descendant_layer(expanded_node, own_layer, context)
}

fn scroller_rounded_clip(bounds: (f64, f64), corner_radius: f64) -> Option<RoundedRect> {
    let (width, height) = bounds;
    let max_radius = 0.5 * width.max(0.0).min(height.max(0.0));
    let radius = corner_radius.clamp(0.0, max_radius);
    (radius > f64::EPSILON).then(|| RoundedRect::new(0.0, 0.0, width, height, radius))
}

fn scroller_local_clip_path(
    expanded_node: &ExpandedNode,
    clip_content: bool,
    corner_radius: f64,
) -> Option<BezPath> {
    if !clip_content {
        return None;
    }

    let t_and_b = expanded_node.presentation_transform_and_bounds.get();
    let (width, height) = t_and_b.bounds;
    let bez_path = if let Some(rounded) = scroller_rounded_clip(t_and_b.bounds, corner_radius) {
        rounded.to_path(0.1)
    } else {
        let mut bez_path = BezPath::new();
        bez_path.move_to((0.0, 0.0));
        bez_path.line_to((width, 0.0));
        bez_path.line_to((width, height));
        bez_path.line_to((0.0, height));
        bez_path.line_to((0.0, 0.0));
        bez_path.close_path();
        bez_path
    };

    Some(bez_path)
}

fn clamp_offset(value: f64, content: f64, viewport: f64) -> f64 {
    if content <= viewport {
        return 0.0;
    }
    if !value.is_finite() {
        return 0.0;
    }
    value.max(0.0).min((content - viewport).max(0.0))
}

fn root_scroller_delegates_to_page_scroll(
    expanded_node: &ExpandedNode,
    context: &RuntimeContext,
) -> bool {
    context.get_root_scroller_id() == Some(expanded_node.id.to_u32())
        && context.get_visual_viewport_state().is_some()
}

fn effective_presentation_scroll(
    expanded_node: &ExpandedNode,
    context: &RuntimeContext,
) -> (f64, f64) {
    let (scroll_x, scroll_y) = context
        .get_scroller_surface_scroll(expanded_node.id.to_u32())
        .unwrap_or_else(|| {
            expanded_node.with_properties_unwrapped(|scroller: &mut ScrollerHost| {
                (
                    scroller._presentation_scroll_x.local().get(),
                    scroller._presentation_scroll_y.local().get(),
                )
            })
        });
    if context.get_root_scroller_id() == Some(expanded_node.id.to_u32()) {
        if let Some(visual) = context.get_visual_viewport_state() {
            let visual_x = visual.page_scroll_x + visual.offset_x;
            let visual_y = visual.page_scroll_y + visual.offset_y;
            if visual_x.is_finite() && visual_y.is_finite() {
                let computed_tab = expanded_node.presentation_transform_and_bounds.get();
                let (fallback_viewport_width, fallback_viewport_height) = computed_tab.bounds;
                let viewport_width = if visual.width.is_finite() {
                    visual.width
                } else {
                    fallback_viewport_width
                };
                let viewport_height = if visual.height.is_finite() {
                    visual.height
                } else {
                    fallback_viewport_height
                };
                let (content_width, content_height) =
                    expanded_node.with_properties_unwrapped(|scroller: &mut ScrollerHost| {
                        (
                            scroller
                                .scroll_width
                                .local()
                                .get()
                                .get_pixels(fallback_viewport_width),
                            scroller
                                .scroll_height
                                .local()
                                .get()
                                .get_pixels(fallback_viewport_height),
                        )
                    });
                return (
                    clamp_offset(visual_x, content_width, viewport_width),
                    clamp_offset(visual_y, content_height, viewport_height),
                );
            }
        }
    }
    (scroll_x, scroll_y)
}

impl InstanceNode for ScrollerHostInstance {
    #[cfg(feature = "designtime")]
    fn scroll_design_viewport(
        &self,
        node: &ExpandedNode,
        ctx: &RuntimeContext,
        mut delta: [f64; 2],
    ) -> [f64; 2] {
        let Some(surface) = ctx.get_scroller_surface_state(node.id.to_u32()) else {
            return delta;
        };
        node.with_properties_unwrapped(|scroller: &mut ScrollerHost| {
            let axes = [
                (
                    &scroller.scroll_pos_x,
                    surface.content_width,
                    surface.viewport_width,
                ),
                (
                    &scroller.scroll_pos_y,
                    surface.content_height,
                    surface.viewport_height,
                ),
            ];
            for (i, (position, content, viewport)) in axes.into_iter().enumerate() {
                if delta[i] == 0.0 || content <= viewport {
                    continue;
                }
                let origin = surface.content_origin[i];
                // A resize can leave the saved position beyond the visible edge.
                // Read the last publication so successive wheel events accumulate
                // even before the local graph imports the first movement.
                let current = clamp_offset(position.get() + origin, content, viewport);
                let next = clamp_offset(current + delta[i], content, viewport);
                if next != current {
                    position.set_if_neq(next - origin);
                    delta[i] -= next - current;
                }
            }
        });
        delta
    }

    fn geometry_is_scroller_local(&self) -> bool {
        true
    }

    fn is_layout_measurement_boundary(&self) -> bool {
        true
    }

    fn instantiate(args: InstantiationArgs) -> Rc<Self>
    where
        Self: Sized,
    {
        Rc::new(Self {
            native_observations: Default::default(),
            base: BaseInstance::with_authored_children(
                args,
                InstanceFlags {
                    invisible_to_slot: false,
                    invisible_to_raycasting: true,
                    layer: Layer::Native,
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
        let id = expanded_node.id.to_u32();
        if expanded_node.parent_frame.get().is_none() {
            context.set_root_scroller_id(Some(id));
        }
        context.enqueue_native_message(pax_message::NativeMessage::ScrollerCreate(
            AnyCreatePatch {
                id,
                parent_frame: expanded_node.parent_frame.get().map(|v| v.to_u32()),
                render_layer_id: 0,
            },
        ));

        let env = Rc::clone(&expanded_node.stack);
        let children = borrow!(self.base().get_instance_children());
        let children_with_envs = children.iter().cloned().zip(iter::repeat(env));
        let child_parent_frame: LocalProperty<Option<ExpandedNodeIdentifier>> =
            LocalProperty::new(Some(expanded_node.id));
        let new_children =
            expanded_node.generate_children(children_with_envs, context, &child_parent_frame, true);
        expanded_node.children.set(new_children);

        let weak_self_ref = Rc::downgrade(&expanded_node);
        let context = Rc::clone(context);
        let last_patch = Rc::new(RefCell::new(ScrollerPatch {
            id,
            ..Default::default()
        }));
        let last_presentation_scroll = Rc::new(RefCell::new((0.0, 0.0)));
        let native_observations = self.native_observations.clone();
        let target = context.globals().target;
        let appkit = target.native && target.macos;
        native_observations.borrow_mut().insert(
            id,
            NativeScrollObservation {
                property_revisions: [None; 2],
                input_revisions: [target.web.then_some(0); 2],
            },
        );

        let deps: Vec<_> = borrow!(expanded_node.properties_scope)
            .values()
            .cloned()
            .map(|v| v.get_untyped_property().clone())
            .chain([
                crate::common::native_geometry_dependency(expanded_node),
                expanded_node.computed_opacity.untyped(),
                expanded_node.occlusion.untyped(),
            ])
            .collect();
        expanded_node
            .changed_listener
            .replace_with(LocalProperty::computed(
                move || {
                    let Some(expanded_node) = weak_self_ref.upgrade() else {
                        return;
                    };
                    let mut old_state = borrow_mut!(last_patch);
                    let mut previous_presentation_scroll = borrow_mut!(last_presentation_scroll);
                    let mut patch = ScrollerPatch {
                        id,
                        ..Default::default()
                    };

                    expanded_node.with_properties_unwrapped(|properties: &mut ScrollerHost| {
                        let computed_tab = expanded_node.presentation_transform_and_bounds.get();
                        let (width, height) = computed_tab.bounds;
                        let corner_radius = properties.corner_radius.local().get();
                        let max_radius = 0.5 * width.max(0.0).min(height.max(0.0));
                        let clamped_radius = corner_radius.clamp(0.0, max_radius);
                        let scroll_width = properties.scroll_width.local().get().get_pixels(width);
                        let scroll_height =
                            properties.scroll_height.local().get().get_pixels(height);
                        let snap_points_x: Vec<f64> = properties
                            .snap_positions_x
                            .local()
                            .get()
                            .iter()
                            .map(|pos| pos.get_pixels(width))
                            .collect();
                        let snap_points_y: Vec<f64> = properties
                            .snap_positions_y
                            .local()
                            .get()
                            .iter()
                            .map(|pos| pos.get_pixels(height))
                            .collect();
                        let scroll_enabled_x = scroll_width > width + 0.5;
                        let scroll_enabled_y = scroll_height > height + 0.5;
                        let logical_scroll = (
                            properties.scroll_pos_x.local().get(),
                            properties.scroll_pos_y.local().get(),
                        );
                        let content_origin = [
                            properties._content_origin_x.local().get(),
                            properties._content_origin_y.local().get(),
                        ]
                        .map(|v| if v.is_finite() { v } else { 0.0 });
                        // A property write is a new scroll request, not a replay of the last
                        // native observation. Move presentation by the same delta, preserving
                        // any host-relative offset. Before the first observation, start at the
                        // authored position so native hosts and tile plans agree on the viewport.
                        let previous = context.get_scroller_surface_state(id);
                        let mut presentation_scroll = previous
                            .map(|previous| {
                                let advance = |requested: f64, logical: f64, presented: f64| {
                                    if presented.is_finite() {
                                        presented + (requested - logical)
                                    } else {
                                        requested
                                    }
                                };
                                (
                                    advance(
                                        logical_scroll.0,
                                        previous.scroll_x,
                                        previous.presentation_scroll_x + content_origin[0]
                                            - previous.content_origin[0],
                                    ),
                                    advance(
                                        logical_scroll.1,
                                        previous.scroll_y,
                                        previous.presentation_scroll_y + content_origin[1]
                                            - previous.content_origin[1],
                                    ),
                                )
                            })
                            .unwrap_or((
                                logical_scroll.0 + content_origin[0],
                                logical_scroll.1 + content_origin[1],
                            ));
                        // AppKit clamps its clip view during layout without reporting scroll
                        // input. Recompute from the saved request when the range changes in
                        // either direction. Leave live native bounce on unchanged axes alone.
                        if appkit {
                            if previous.is_none_or(|p| {
                                p.scroll_x != logical_scroll.0
                                    || p.content_width != scroll_width
                                    || p.viewport_width != width
                            }) {
                                presentation_scroll.0 =
                                    clamp_offset(logical_scroll.0, scroll_width, width);
                            }
                            if previous.is_none_or(|p| {
                                p.scroll_y != logical_scroll.1
                                    || p.content_height != scroll_height
                                    || p.viewport_height != height
                            }) {
                                presentation_scroll.1 =
                                    clamp_offset(logical_scroll.1, scroll_height, height);
                            }
                        }
                        properties
                            ._presentation_scroll_x
                            .local()
                            .set_if_neq(presentation_scroll.0);
                        properties
                            ._presentation_scroll_y
                            .local()
                            .set_if_neq(presentation_scroll.1);
                        let presentation_changed =
                            (presentation_scroll.0 - previous_presentation_scroll.0).abs() > 1e-4
                                || (presentation_scroll.1 - previous_presentation_scroll.1).abs()
                                    > 1e-4;
                        *previous_presentation_scroll = presentation_scroll;
                        let scroller_island_layer =
                            resolve_scroller_island_layer(&expanded_node, &context);
                        let has_scroller_island = scroller_island_layer.is_some();
                        let surface_change = context.set_scroller_surface_state(
                            id,
                            ScrollerSurfaceState {
                                viewport_width: width,
                                viewport_height: height,
                                content_width: scroll_width,
                                content_height: scroll_height,
                                content_origin,
                                scroll_x: properties.scroll_pos_x.local().get(),
                                scroll_y: properties.scroll_pos_y.local().get(),
                                presentation_scroll_x: presentation_scroll.0,
                                presentation_scroll_y: presentation_scroll.1,
                                clip_content: properties._clip_content.local().get(),
                            },
                        );
                        if surface_change == ScrollerSurfaceStateChange::ScrollOnly
                            && !has_scroller_island
                            && !expanded_node.is_preparing()
                        {
                            context.mark_occlusion_dirty();
                        }
                        let velocity = properties._auto_scroll_velocity_x.local().get();
                        let updates = [
                            (velocity.is_some() || old_state.auto_scroll_velocity_x.is_some())
                                && patch_if_needed(
                                    &mut old_state.auto_scroll_velocity_x,
                                    &mut patch.auto_scroll_velocity_x,
                                    velocity.unwrap_or_default(),
                                ),
                            patch_if_needed(
                                &mut old_state.content_origin_x,
                                &mut patch.content_origin_x,
                                content_origin[0],
                            ),
                            patch_if_needed(
                                &mut old_state.content_origin_y,
                                &mut patch.content_origin_y,
                                content_origin[1],
                            ),
                            patch_if_needed(&mut old_state.size_x, &mut patch.size_x, width),
                            patch_if_needed(&mut old_state.size_y, &mut patch.size_y, height),
                            patch_if_needed(
                                &mut old_state.corner_radius,
                                &mut patch.corner_radius,
                                clamped_radius,
                            ),
                            patch_if_needed(
                                &mut old_state.parent_frame,
                                &mut patch.parent_frame,
                                expanded_node.parent_frame.get().map(|v| v.to_u32()),
                            ),
                            patch_if_needed(
                                &mut old_state.z_index,
                                &mut patch.z_index,
                                expanded_node.occlusion.get().z_index,
                            ),
                            patch_if_needed(
                                &mut old_state.size_inner_pane_x,
                                &mut patch.size_inner_pane_x,
                                scroll_width,
                            ),
                            patch_if_needed(
                                &mut old_state.size_inner_pane_y,
                                &mut patch.size_inner_pane_y,
                                scroll_height,
                            ),
                            patch_if_needed(
                                &mut old_state.snap_points_x,
                                &mut patch.snap_points_x,
                                snap_points_x,
                            ),
                            patch_if_needed(
                                &mut old_state.snap_points_y,
                                &mut patch.snap_points_y,
                                snap_points_y,
                            ),
                            patch_if_needed(
                                &mut old_state.scroll_x,
                                &mut patch.scroll_x,
                                properties.scroll_pos_x.local().get(),
                            ),
                            patch_if_needed(
                                &mut old_state.scroll_y,
                                &mut patch.scroll_y,
                                properties.scroll_pos_y.local().get(),
                            ),
                            patch_if_needed(
                                &mut old_state.presentation_scroll_x,
                                &mut patch.presentation_scroll_x,
                                presentation_scroll.0,
                            ),
                            patch_if_needed(
                                &mut old_state.presentation_scroll_y,
                                &mut patch.presentation_scroll_y,
                                presentation_scroll.1,
                            ),
                            patch_if_needed(
                                &mut old_state.scroll_enabled_x,
                                &mut patch.scroll_enabled_x,
                                scroll_enabled_x,
                            ),
                            patch_if_needed(
                                &mut old_state.scroll_enabled_y,
                                &mut patch.scroll_enabled_y,
                                scroll_enabled_y,
                            ),
                            patch_if_needed(
                                &mut old_state.transform,
                                &mut patch.transform,
                                context.native_presentation_matrix_for_node(&expanded_node),
                            ),
                            patch_if_needed(
                                &mut old_state.opacity,
                                &mut patch.opacity,
                                native_surface_opacity(&expanded_node, &context),
                            ),
                            patch_if_needed(
                                &mut old_state.clip_content,
                                &mut patch.clip_content,
                                properties._clip_content.local().get(),
                            ),
                        ];
                        let scroll_updated = patch.scroll_x.is_some()
                            || patch.scroll_y.is_some()
                            || patch.presentation_scroll_x.is_some()
                            || patch.presentation_scroll_y.is_some();
                        // An observed native position updates layout/presentation, but is
                        // not a command to rewind a host that may already have moved on.
                        // Compare revisions, not values or "currently scrolling": an
                        // application write after the observation must still reach the host.
                        if let Some(observed) = native_observations.borrow().get(&id) {
                            if observed.property_revisions[0].is_some()
                                && observed.property_revisions[0]
                                    == properties.scroll_pos_x.observed_revision()
                            {
                                patch.scroll_x = None;
                            }
                            if observed.property_revisions[1].is_some()
                                && observed.property_revisions[1]
                                    == properties.scroll_pos_y.observed_revision()
                            {
                                patch.scroll_y = None;
                            }
                            if patch.scroll_x.is_some() || patch.presentation_scroll_x.is_some() {
                                patch.scroll_revision_x = observed.input_revisions[0];
                            }
                            if patch.scroll_y.is_some() || patch.presentation_scroll_y.is_some() {
                                patch.scroll_revision_y = observed.input_revisions[1];
                            }
                        }
                        let retained_pose =
                            has_scroller_island && !expanded_node.has_perspective_camera();
                        #[cfg(feature = "3d")]
                        let retained_pose = retained_pose
                            && expanded_node
                                .spatial_geometry()
                                .get()
                                .world_transform()
                                .try_as_2d()
                                .is_some();
                        let resized = patch.size_x.is_some()
                            || patch.size_y.is_some()
                            || patch.size_inner_pane_x.is_some()
                            || patch.size_inner_pane_y.is_some();
                        // Surface state already refreshes exposure and residency. Its
                        // host owns the aperture; child layout changes have their own
                        // drawing dependencies. A shared canvas still bakes the clip.
                        let owns_surface = scroller_island_layer.is_some_and(|layer| {
                            context.get_layer_scroller_owner(layer) == Some(expanded_node.id)
                        });
                        let visual_update = (resized && !(owns_surface && retained_pose))
                            || patch.scroll_enabled_x.is_some()
                            || patch.scroll_enabled_y.is_some()
                            || (patch.transform.is_some() && !retained_pose)
                            || patch.opacity.is_some()
                            || patch.clip_content.is_some();
                        if updates.into_iter().any(|updated| updated) {
                            context.enqueue_native_message(
                                pax_message::NativeMessage::ScrollerUpdate(patch),
                            );
                            if visual_update {
                                // Browser-owned scroller islands now keep tiled canvases mounted in
                                // content coordinates, so ordinary scroll motion is handled by the
                                // browser moving the host. Reserve descendant canvas invalidation
                                // for real visual/layout changes; tile-window shifts are handled by
                                // the chassis surface-refresh path instead of rerendering every
                                // canvas node on each scroll tick.
                                mark_canvas_descendants_dirty(&expanded_node, &context);
                            } else if scroll_updated && !has_scroller_island {
                                // Root/non-island scrollers still render into a fixed surface; when
                                // scroll changes, their vector content needs a redraw to stay aligned.
                                mark_canvas_descendants_dirty(&expanded_node, &context);
                            } else if scroll_updated {
                                // The browser moves an owned planar WebGPU surface. The
                                // surface state already schedules inherited lighting, even
                                // when the chassis observed the offset before this patch.
                                let globals = context.globals();
                                if !(owns_surface
                                    && retained_pose
                                    && globals.platform.is_web()
                                    && globals.renderer_is_gpu)
                                {
                                    if let Some(layer) = scroller_island_layer {
                                        context.set_canvas_dirty(layer);
                                    }
                                }
                            }
                        } else if presentation_changed && !scroll_updated {
                            mark_canvas_descendants_dirty(&expanded_node, &context);
                        }
                    });
                },
                &deps,
            ));
    }

    fn handle_unmount(&self, expanded_node: &Rc<ExpandedNode>, context: &Rc<RuntimeContext>) {
        self.native_observations
            .borrow_mut()
            .remove(&expanded_node.id.to_u32());
        expanded_node
            .changed_listener
            .replace_with(LocalProperty::default());
        if context.get_root_scroller_id() == Some(expanded_node.id.to_u32()) {
            context.set_root_scroller_id(None);
        }
        context.remove_scroller_surface_state(expanded_node.id.to_u32());
        context.enqueue_native_message(pax_message::NativeMessage::ScrollerDelete(
            expanded_node.id.to_u32(),
        ));
    }

    fn handle_native_interrupt(
        &self,
        expanded_node: &Rc<ExpandedNode>,
        interrupt: &NativeInterrupt,
    ) {
        if let NativeInterrupt::ScrollerPosition(args) = interrupt {
            expanded_node.with_properties_unwrapped(|props: &mut ScrollerHost| {
                // Legacy hosts report both axes. A stamped host may acknowledge a
                // single axis while an authored change on the other still awaits its tick.
                if let Some(active) = args.user_scrolling_x {
                    props._user_scrolling_x.set_if_neq(active);
                }
                let unstamped = args.scroll_revision_x.is_none()
                    && args.scroll_revision_y.is_none()
                    && args.user_scrolling_x.is_none();
                let observe_x = unstamped || args.scroll_revision_x.is_some();
                let observe_y = unstamped || args.scroll_revision_y.is_some();
                if observe_x && (props.scroll_pos_x.local().get() - args.scroll_x).abs() > 1e-4 {
                    props.scroll_pos_x.set(args.scroll_x);
                }
                if observe_y && (props.scroll_pos_y.local().get() - args.scroll_y).abs() > 1e-4 {
                    props.scroll_pos_y.set(args.scroll_y);
                }
                let mut observations = self.native_observations.borrow_mut();
                let observation = observations.entry(expanded_node.id.to_u32()).or_default();
                if observe_x {
                    observation.property_revisions[0] = Some(props.scroll_pos_x.revision());
                    observation.input_revisions[0] = args.scroll_revision_x;
                }
                if observe_y {
                    observation.property_revisions[1] = Some(props.scroll_pos_y.revision());
                    observation.input_revisions[1] = args.scroll_revision_y;
                }
            });
        }
    }

    fn prepare_hit_shape(&self, node: &ExpandedNode) -> pax_engine::api::HitShape {
        let bounds = node.presentation_transform_and_bounds.get().bounds;
        node.with_properties_unwrapped(|scroller: &mut ScrollerHost| {
            if scroller._clip_content.local().get() {
                if let Some(clip) =
                    scroller_rounded_clip(bounds, scroller.corner_radius.local().get())
                {
                    return pax_engine::api::HitShape::RoundedRect(clip);
                }
            }
            pax_engine::api::HitShape::Rect(kurbo::Rect::new(0.0, 0.0, bounds.0, bounds.1))
        })
    }

    fn resolve_local_clip_path(&self, expanded_node: &ExpandedNode) -> Option<BezPath> {
        let (clip_content, corner_radius) =
            expanded_node.with_properties_unwrapped(|scroller: &mut ScrollerHost| {
                (
                    scroller._clip_content.local().get(),
                    scroller.corner_radius.local().get(),
                )
            });
        scroller_local_clip_path(expanded_node, clip_content, corner_radius)
    }

    fn handle_pre_render(
        &self,
        expanded_node: &ExpandedNode,
        rtc: &Rc<RuntimeContext>,
        rcs: &mut dyn pax_runtime::api::RenderContext,
    ) {
        let layers = rcs.layers();
        let has_dirty_layer = (0..layers).any(|layer| rtc.is_canvas_dirty(&layer));
        if !has_dirty_layer {
            return;
        }

        if resolve_scroller_island_layer(expanded_node, rtc).is_some()
            || root_scroller_delegates_to_page_scroll(expanded_node, rtc)
        {
            return;
        }

        let clip_content =
            expanded_node.with_properties_unwrapped(|scroller: &mut ScrollerHost| {
                scroller._clip_content.local().get()
            });
        let (scroll_x, scroll_y) = effective_presentation_scroll(expanded_node, rtc);
        let should_translate = scroll_x.abs() > f64::EPSILON || scroll_y.abs() > f64::EPSILON;
        if !clip_content && !should_translate {
            return;
        }
        let transformed_bez_path = clip_content
            .then(|| self.resolve_effect_clip_path(expanded_node))
            .flatten();

        #[cfg(debug_assertions)]
        let mut applied_layers = 0;

        for layer in 0..layers {
            if !rtc.is_canvas_dirty(&layer) {
                continue;
            }
            // Scroller clip/translation is inherited by descendants. Bounds-aware culling belongs
            // to leaf draw nodes so the transform stack remains balanced on every active renderer.
            if !rcs.begin_node(
                layer,
                expanded_node.id.to_u32(),
                expanded_node.occlusion.get().z_index,
                0,
            ) {
                continue;
            }
            rcs.save(layer);
            if let Some(transformed_bez_path) = transformed_bez_path.clone() {
                rcs.clip(layer, transformed_bez_path);
            }
            if should_translate {
                rcs.transform(layer, Affine::translate((-scroll_x, -scroll_y)));
            }
            let _ = rcs.end_node(layer, expanded_node.id.to_u32());
            #[cfg(debug_assertions)]
            {
                applied_layers += 1;
            }
        }

        #[cfg(debug_assertions)]
        log::trace!(
            "scroller layer pre_render: node={}, total_layers={}, applied_layers={}, clip={}, translate={}",
            expanded_node.id.to_u32(),
            layers,
            applied_layers,
            clip_content,
            should_translate,
        );
    }

    fn handle_post_render(
        &self,
        expanded_node: &ExpandedNode,
        rtc: &Rc<RuntimeContext>,
        rcs: &mut dyn pax_runtime::api::RenderContext,
    ) {
        if resolve_scroller_island_layer(expanded_node, rtc).is_some()
            || root_scroller_delegates_to_page_scroll(expanded_node, rtc)
        {
            return;
        }

        let clip_content =
            expanded_node.with_properties_unwrapped(|scroller: &mut ScrollerHost| {
                scroller._clip_content.local().get()
            });
        let (scroll_x, scroll_y) = effective_presentation_scroll(expanded_node, rtc);
        if !clip_content && scroll_x.abs() <= f64::EPSILON && scroll_y.abs() <= f64::EPSILON {
            return;
        }

        let layers = rcs.layers();
        let has_dirty_layer = (0..layers).any(|layer| rtc.is_canvas_dirty(&layer));
        if !has_dirty_layer {
            return;
        }

        #[cfg(debug_assertions)]
        let mut restored_layers = 0;

        for layer in 0..layers {
            if !rtc.is_canvas_dirty(&layer) {
                continue;
            }
            rcs.restore(layer);
            #[cfg(debug_assertions)]
            {
                restored_layers += 1;
            }
        }

        #[cfg(debug_assertions)]
        log::trace!(
            "scroller layer post_render: node={}, total_layers={}, restored_layers={}",
            expanded_node.id.to_u32(),
            layers,
            restored_layers,
        );
    }

    fn clips_content(&self, expanded_node: &ExpandedNode) -> bool {
        expanded_node.with_properties_unwrapped(|scroller: &mut ScrollerHost| {
            scroller._clip_content.local().get()
        })
    }

    fn property_requires_clip_recompute(&self, name: &str) -> bool {
        matches!(name, "_clip_content" | "corner_radius")
    }

    fn property_requires_input_recompute(&self, name: &str) -> bool {
        matches!(
            name,
            "scroll_pos_x"
                | "scroll_pos_y"
                | "_presentation_scroll_x"
                | "_presentation_scroll_y"
                | "_clip_content"
                | "corner_radius"
        )
    }

    fn scrolls_content(&self, _expanded_node: &ExpandedNode) -> bool {
        true
    }

    fn property_requires_occlusion_recompute(&self, property_name: &str) -> bool {
        // Scroll deltas update presentation state without changing scroller ownership, clipping,
        // or native mask structure; structural scroller properties still recompute occlusion.
        !matches!(
            property_name,
            "scroll_pos_x"
                | "scroll_pos_y"
                | "_presentation_scroll_x"
                | "_presentation_scroll_y"
                | "_content_origin_x"
                | "_content_origin_y"
                | "_auto_scroll_velocity_x"
                | "_user_scrolling_x"
        )
    }

    fn resolve_scroll_offset(&self, expanded_node: &ExpandedNode) -> Option<(f64, f64)> {
        Some(
            expanded_node.with_properties_unwrapped(|scroller: &mut ScrollerHost| {
                (
                    scroller._presentation_scroll_x.local().get(),
                    scroller._presentation_scroll_y.local().get(),
                )
            }),
        )
    }

    fn resolve_debug(
        &self,
        f: &mut std::fmt::Formatter,
        expanded_node: Option<&ExpandedNode>,
    ) -> std::fmt::Result {
        match expanded_node {
            Some(expanded_node) => {
                expanded_node.with_properties_unwrapped(|_scroller: &mut ScrollerHost| {
                    f.debug_struct("ScrollerHost").finish()
                })
            }
            None => f.debug_struct("ScrollerHost").finish_non_exhaustive(),
        }
    }

    fn base(&self) -> &BaseInstance {
        &self.base
    }
}

impl Scroller {
    pub fn on_mount(&mut self, ctx: &NodeContext) {
        let Some(expanded_node) = ctx.expanded_node.upgrade() else {
            return;
        };

        self._resolved_scroll_width.set(self.scroll_width.get());
        self._resolved_scroll_height.set(self.scroll_height.get());

        let autosize = self.autosize.local();
        let autosize_x = self.autosize_x.local();
        let autosize_y = self.autosize_y.local();
        let scroll_width = self.scroll_width.local();
        let scroll_height = self.scroll_height.local();
        let resolved_scroll_width = self._resolved_scroll_width.local();
        let resolved_scroll_height = self._resolved_scroll_height.local();
        let deps = [
            autosize.untyped(),
            autosize_x.untyped(),
            autosize_y.untyped(),
            scroll_width.untyped(),
            scroll_height.untyped(),
        ];
        bind_content_measurement_effect(
            &expanded_node,
            ctx,
            "scroller autosize",
            ContentMeasurementGeometry::Placed,
            &deps,
            move |_node, node_ctx| {
                sync_scroller_autosize(
                    node_ctx,
                    &autosize,
                    &autosize_x,
                    &autosize_y,
                    &scroll_width,
                    &scroll_height,
                    &resolved_scroll_width,
                    &resolved_scroll_height,
                );
            },
        );
    }
}

fn resolve_axis_autosize(
    autosize: bool,
    axis_override: Option<bool>,
    default_when_enabled: bool,
) -> bool {
    axis_override.unwrap_or(autosize && default_when_enabled)
}

fn sync_scroller_autosize(
    ctx: &NodeContext,
    autosize: &impl PropertyBinding<bool>,
    autosize_x: &impl PropertyBinding<Option<bool>>,
    autosize_y: &impl PropertyBinding<Option<bool>>,
    scroll_width: &impl PropertyBinding<Size>,
    scroll_height: &impl PropertyBinding<Size>,
    resolved_scroll_width: &impl PropertyBinding<Size>,
    resolved_scroll_height: &impl PropertyBinding<Size>,
) {
    let manage_width =
        resolve_axis_autosize(autosize.local().get(), autosize_x.local().get(), false);
    let manage_height =
        resolve_axis_autosize(autosize.local().get(), autosize_y.local().get(), true);

    // Scroll extent does not size the viewport or the child layout frame.
    // It can grow as deferred content mounts; requiring it to be final here
    // would turn an outer autosized Scroller into a whole-page startup gate.
    let (content_width, content_height) = measure_content_children_forward_extents(ctx);

    let resolved_width = if manage_width {
        content_width
            .map(|width| Size::Pixels(width.into()))
            .unwrap_or_else(|| scroll_width.local().get())
    } else {
        scroll_width.local().get()
    };
    if resolved_scroll_width.local().get() != resolved_width {
        resolved_scroll_width.local().set(resolved_width);
    }

    let resolved_height = if manage_height {
        content_height
            .map(|height| Size::Pixels(height.into()))
            .unwrap_or_else(|| scroll_height.local().get())
    } else {
        scroll_height.local().get()
    };
    if resolved_scroll_height.local().get() != resolved_height {
        resolved_scroll_height.local().set(resolved_height);
    }
}

#[cfg(test)]
mod scroll_position_tests;

#[cfg(test)]
mod layout_measurement_tests;

#[cfg(test)]
mod canvas_isolation_tests;

#[cfg(test)]
mod tests {
    use super::resolve_axis_autosize;

    #[test]
    fn autosize_defaults_only_manage_y_for_scroller() {
        assert!(!resolve_axis_autosize(true, None, false));
        assert!(resolve_axis_autosize(true, None, true));
    }

    #[test]
    fn axis_override_precedence_beats_default_autosize_semantics() {
        assert!(resolve_axis_autosize(false, Some(true), false));
        assert!(!resolve_axis_autosize(true, Some(false), true));
    }
}
