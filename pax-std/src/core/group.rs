use crate::common::{native_surface_opacity, patch_if_needed};
use pax_engine::api::LocalProperty;
use pax_engine::api::Property;
use pax_engine::pax;
use pax_message::{AnyCreatePatch, GlassSurfacePatch};
use pax_runtime::api::{borrow, Layer};
use pax_runtime::{
    bind_primitive_content_autosize, BaseInstance, ExpandedNode, InstanceFlags, InstanceNode,
    InstantiationArgs, RuntimeContext,
};
use std::cell::{Cell, RefCell};
use std::iter;
use std::rc::Rc;

/// Gathers a set of children underneath a single render node:
/// useful for composing transforms and simplifying render trees.
#[pax]
#[engine_import_path("pax_engine")]
#[custom(Default)]
#[primitive("pax_std::core::group::GroupInstance")]
#[pax_document(children)]
pub struct Group {
    /// Automatically sizes the group to its direct content children when possible.
    pub autosize: Property<bool>,
    /// Optional override for whether autosize manages the `x` axis.
    pub autosize_x: Property<Option<bool>>,
    /// Optional override for whether autosize manages the `y` axis.
    pub autosize_y: Property<Option<bool>>,
    /// Corner radius of this group’s LiquidGlass surface, in pixels.
    pub corner_radius: Property<f64>,
}

impl Default for Group {
    fn default() -> Self {
        Self {
            autosize: Property::new(false),
            autosize_x: Property::new(None),
            autosize_y: Property::new(None),
            corner_radius: Property::new(0.0),
        }
    }
}

// Runtime instance backing `<Group>`.
pub struct GroupInstance {
    base: BaseInstance,
}

#[cfg(feature = "shaders")]
fn uses_glass_shader(context: &RuntimeContext) -> bool {
    context
        .gpu_target()
        .is_some_and(|target| !(target.native && (target.ios || target.macos)))
}

#[cfg(feature = "shaders")]
fn bind_glass_backing(node: &Rc<ExpandedNode>, context: &Rc<RuntimeContext>) {
    let radius = node.with_properties_unwrapped(|g: &mut Group| g.corner_radius.untyped());
    let weak = Rc::downgrade(node);
    let context = Rc::clone(context);
    let compositor = pax_runtime::shader_effect::CompositorBinding::default();
    // Every Group can enter a scope after mount. Ordinary layout-only groups
    // should not subscribe to paint inputs while no scope is active.
    node.changed_listener
        .replace_with(LocalProperty::computed_with_optional_inputs(
            &[node.liquid_glass_scope.untyped()],
            [
                radius.clone(),
                node.presentation_transform_and_bounds.untyped(),
                #[cfg(feature = "3d")]
                node.presentation_geometry().untyped(),
                node.presentation_layer.untyped(),
                node.parent_frame.untyped(),
                node.computed_opacity.untyped(),
                node.computed_opacity_scopes.untyped(),
                node.occlusion.untyped(),
            ],
            move |inputs| {
                let Some(node) = weak.upgrade() else { return };
                let active = node.liquid_glass_scope.get().is_some();
                for observe in inputs {
                    observe(active);
                }
                let hosted = compositor.sync(
                    &node,
                    &context,
                    active,
                    &[node.liquid_glass_scope.untyped(), radius.clone()],
                );
                let active = active && !hosted;
                if active || node.has_shader_backing() {
                    context.update_backdrop_outset(
                        &node,
                        active.then_some(crate::core::liquid_glass::OUTSET),
                    );
                }
                node.set_shader_backing(&context, active);
                if active {
                    crate::common::invalidate_shape(&node, &context);
                }
            },
        ));
}

impl InstanceNode for GroupInstance {
    fn may_supply_clip(&self) -> bool {
        false
    }

    fn geometry_is_scroller_local(&self) -> bool {
        true
    }

    fn accepts_transferred_children(&self) -> bool {
        true
    }

    fn property_requires_input_recompute(&self, _property_name: &str) -> bool {
        false
    }

    fn property_requires_occlusion_recompute(&self, _property_name: &str) -> bool {
        // Autosizing changes the placement already observed by the listener.
        false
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

    fn resolve_debug(
        &self,
        f: &mut std::fmt::Formatter,
        expanded_node: Option<&pax_runtime::ExpandedNode>,
    ) -> std::fmt::Result {
        match expanded_node {
            Some(expanded_node) => expanded_node
                .with_properties_unwrapped(|_g: &mut Group| f.debug_struct("Group").finish()),
            None => f.debug_struct("Group").finish_non_exhaustive(),
        }
    }

    fn base(&self) -> &BaseInstance {
        &self.base
    }

    fn requires_non_reactive_update(&self, expanded_node: &ExpandedNode) -> bool {
        !expanded_node.content_measurement_bound.get()
    }

    fn update(self: Rc<Self>, expanded_node: &Rc<ExpandedNode>, context: &Rc<RuntimeContext>) {
        if expanded_node.content_measurement_bound.get() {
            return;
        }
        let (autosize, autosize_x, autosize_y) =
            expanded_node.with_properties_unwrapped(|group: &mut Group| {
                (
                    group.autosize.local(),
                    group.autosize_x.local(),
                    group.autosize_y.local(),
                )
            });
        bind_primitive_content_autosize(
            expanded_node,
            context,
            "group autosize",
            autosize,
            autosize_x,
            autosize_y,
        );
    }

    fn handle_mount(
        self: Rc<Self>,
        expanded_node: &Rc<ExpandedNode>,
        context: &Rc<RuntimeContext>,
    ) {
        let id = expanded_node.id.to_u32();
        #[cfg(feature = "shaders")]
        let use_shader = uses_glass_shader(context);
        #[cfg(not(feature = "shaders"))]
        let use_shader = false;
        let initially_active = !use_shader
            && !expanded_node.is_render_source()
            && expanded_node.liquid_glass_scope.get().is_some();
        if initially_active {
            context.enqueue_native_message(pax_message::NativeMessage::GlassSurfaceCreate(
                AnyCreatePatch {
                    id,
                    parent_frame: expanded_node.parent_frame.get().map(|v| v.to_u32()),
                    render_layer_id: 0,
                },
            ));
        }

        let env = Rc::clone(&expanded_node.stack);
        let children = borrow!(self.base().get_instance_children());
        let children_with_envs = children.iter().cloned().zip(iter::repeat(env));
        let new_children = expanded_node.generate_children(
            children_with_envs,
            context,
            &expanded_node.parent_frame,
            true,
        );
        expanded_node.children.set(new_children);

        // Detached mask sources use only the Group's layout and children.
        if expanded_node.is_render_source() {
            return;
        }

        #[cfg(feature = "shaders")]
        if use_shader {
            bind_glass_backing(expanded_node, context);
            return;
        }

        let created = Rc::new(Cell::new(initially_active));
        let last_patch = Rc::new(RefCell::new(GlassSurfacePatch {
            id,
            ..Default::default()
        }));
        let weak_self_ref = Rc::downgrade(expanded_node);
        let context = Rc::clone(context);

        let deps: Vec<_> = borrow!(expanded_node.properties_scope)
            .values()
            .cloned()
            .map(|v| v.get_untyped_property().clone())
            .chain([
                crate::common::native_geometry_dependency(expanded_node),
                expanded_node.computed_opacity.untyped(),
                expanded_node.occlusion.untyped(),
                expanded_node.liquid_glass_scope.untyped(),
            ])
            .collect();

        expanded_node
            .changed_listener
            .replace_with(LocalProperty::computed(
                move || {
                    let Some(expanded_node) = weak_self_ref.upgrade() else {
                        return;
                    };
                    let Some(liquid_glass) = expanded_node.liquid_glass_scope.get() else {
                        if created.replace(false) {
                            context.enqueue_native_message(
                                pax_message::NativeMessage::GlassSurfaceDelete(id),
                            );
                            *last_patch.borrow_mut() = GlassSurfacePatch {
                                id,
                                ..Default::default()
                            };
                        }
                        return;
                    };

                    if !created.get() {
                        context.enqueue_native_message(
                            pax_message::NativeMessage::GlassSurfaceCreate(AnyCreatePatch {
                                id,
                                parent_frame: expanded_node.parent_frame.get().map(|v| v.to_u32()),
                                render_layer_id: 0,
                            }),
                        );
                        created.set(true);
                    }

                    let mut old_state = last_patch.borrow_mut();
                    let mut patch = GlassSurfacePatch {
                        id,
                        ..Default::default()
                    };

                    expanded_node.with_properties_unwrapped(|properties: &mut Group| {
                        let computed_tab = expanded_node.presentation_transform_and_bounds.get();
                        let (width, height) = computed_tab.bounds;
                        let max_radius = 0.5 * width.min(height);
                        let corner_radius = properties
                            .corner_radius
                            .local()
                            .get()
                            .clamp(0.0, max_radius);
                        let liquid_glass = liquid_glass.to_message();
                        let updates = [
                            patch_if_needed(&mut old_state.size_x, &mut patch.size_x, width),
                            patch_if_needed(&mut old_state.size_y, &mut patch.size_y, height),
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
                                &mut old_state.corner_radius,
                                &mut patch.corner_radius,
                                corner_radius,
                            ),
                            patch_if_needed(
                                &mut old_state.liquid_glass,
                                &mut patch.liquid_glass,
                                liquid_glass,
                            ),
                        ];

                        if updates.into_iter().any(|v| v) {
                            context.enqueue_native_message(
                                pax_message::NativeMessage::GlassSurfaceUpdate(patch),
                            );
                        }
                    });
                },
                &deps,
            ));
    }

    fn handle_control_flow_node_expansion(
        self: Rc<Self>,
        expanded_node: &Rc<ExpandedNode>,
        context: &Rc<RuntimeContext>,
    ) {
        // Detached sidecar trees are not mounted, but mask sources still need a
        // fully expanded subtree so their descendants can contribute coverage.
        let env = Rc::clone(&expanded_node.stack);
        let children = borrow!(self.base().get_instance_children());
        let children_with_envs = children.iter().cloned().zip(iter::repeat(env));
        let children = expanded_node.generate_children(
            children_with_envs,
            context,
            &expanded_node.parent_frame,
            true,
        );
        for child in children.iter() {
            child.recurse_control_flow_expansion(context);
        }
        expanded_node.children.set(children);
    }

    fn handle_unmount(&self, expanded_node: &Rc<ExpandedNode>, context: &Rc<RuntimeContext>) {
        expanded_node
            .changed_listener
            .replace_with(LocalProperty::default());
        // A pending scope change may not have reached the backing listener.
        // Never delete an Apple surface for a Group on the GPU-only route.
        #[cfg(feature = "shaders")]
        if uses_glass_shader(context) {
            return;
        }
        if !expanded_node.is_render_source() && self.materializes_native_surface(expanded_node) {
            context.enqueue_native_message(pax_message::NativeMessage::GlassSurfaceDelete(
                expanded_node.id.to_u32(),
            ));
        }
    }

    #[cfg(feature = "shaders")]
    fn compositor_effect(&self, node: &ExpandedNode) -> Option<pax_runtime::api::CompositorEffect> {
        let glass = node.liquid_glass_scope.get()?;
        let bounds = node.presentation_transform_and_bounds.get().bounds;
        let radius = node.with_properties_unwrapped(|g: &mut Group| g.corner_radius.local().get());
        Some(crate::core::liquid_glass::compositor_glass(
            &glass, bounds, radius,
        ))
    }

    #[cfg(feature = "shaders")]
    fn prepare_canvas_geometry(
        &self,
        node: &ExpandedNode,
    ) -> pax_runtime::scene_geometry::CanvasGeometry {
        if node.has_shader_backing() {
            pax_runtime::scene_geometry::CanvasGeometry::for_layout(
                node.presentation_transform_and_bounds.get().bounds,
            )
        } else {
            Default::default()
        }
    }

    #[cfg(feature = "shaders")]
    fn render(
        &self,
        node: &ExpandedNode,
        context: &Rc<RuntimeContext>,
        renderer: &mut dyn pax_runtime::api::RenderContext,
    ) {
        // The retained draw's z index precedes its children. Keep it separate
        // from their capture and never filter their native presentation.
        if !node.has_shader_backing() || !context.is_canvas_node_dirty(&node.id) {
            return;
        }
        if !renderer.is_gpu() {
            context.clear_canvas_node_dirty(&node.id);
            return;
        }
        let Some(glass) = node.liquid_glass_scope.get() else {
            return;
        };
        let (width, height) = node.presentation_transform_and_bounds.get().bounds;
        let radius = node.with_properties_unwrapped(|group: &mut Group| {
            group
                .corner_radius
                .local()
                .get()
                .clamp(0., 0.5 * width.min(height).max(0.))
        });
        let effect = crate::core::liquid_glass::backdrop_effect(&glass, radius);
        node.render_shader_backing(context, renderer, effect);
    }

    fn materializes_native_surface(&self, expanded_node: &ExpandedNode) -> bool {
        expanded_node.has_compositor_backing()
            || (!expanded_node.has_shader_backing()
                && expanded_node.liquid_glass_scope.get().is_some())
    }

    fn materializes_native_surface_before_children(&self, expanded_node: &ExpandedNode) -> bool {
        self.materializes_native_surface(expanded_node)
    }
}
