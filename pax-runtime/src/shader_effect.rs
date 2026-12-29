//! Runtime support for GPU subtree filters and leaf backdrops.
//! Available with the opt-in `shaders` Cargo feature.
use crate::{ExpandedNode, RuntimeContext};
use pax_runtime_api::{borrow, Layer, LocalProperty, RenderContext, ShaderEffect};
use std::collections::HashMap;

mod compositor;
pub use compositor::{bind_compositor_effect, CompositorBinding};
use std::rc::Rc;

// A tile must retain paint just outside its visible rectangle when a lens
// can read across the seam. Pad replay selection and ordinary drawing alike,
// without inflating hit regions, native occlusion or the logical scroll extent.
#[derive(Default)]
pub(crate) struct BackdropMargins {
    sources: HashMap<u32, (usize, f64, kurbo::Rect)>,
    layers: HashMap<usize, f64>,
}

impl BackdropMargins {
    // A lens may sample another lens across a tile edge. Add the support
    // along possible chains, but avoid summing disjoint rows or columns.
    // A gap on either axis breaks every chain across it.
    fn layer_margin(&self, layer: usize) -> f64 {
        let mut intervals = Vec::new();
        let mut bound = f64::INFINITY;
        for horizontal in [true, false] {
            intervals.clear();
            for &(owner, pad, rect) in self.sources.values() {
                if owner == layer {
                    intervals.push(if horizontal {
                        (rect.x0, rect.x1, pad)
                    } else {
                        (rect.y0, rect.y1, pad)
                    });
                }
            }
            intervals.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            let mut end = f64::NEG_INFINITY;
            let mut total = 0.;
            let mut largest = 0_f64;
            for &(start, stop, pad) in &intervals {
                if start > end {
                    total = 0.;
                }
                end = end.max(stop);
                total += pad;
                largest = largest.max(total);
            }
            bound = bound.min(largest);
        }
        // Quantize conservatively to avoid layer-wide replays while scaling.
        bound.log2().ceil().exp2()
    }

    // Only a larger sampling radius requires reacquiring previously culled paint.
    pub(crate) fn update(
        &mut self,
        id: u32,
        next: Option<(usize, f64, kurbo::Rect)>,
    ) -> Option<usize> {
        let old = self.sources.get(&id).copied();
        if old == next {
            return None;
        }
        if let Some(entry) = next {
            self.sources.insert(id, entry);
        } else {
            self.sources.remove(&id);
        }
        let mut enlarged = None;
        let retired = old.filter(|entry| next.is_none_or(|new| entry.0 != new.0));
        for (layer, _, _) in retired.into_iter().chain(next) {
            let margin = self.layer_margin(layer);
            if margin > self.layers.get(&layer).copied().unwrap_or_default() {
                enlarged = Some(layer);
            }
            if margin > 0. {
                self.layers.insert(layer, margin);
            } else {
                self.layers.remove(&layer);
            }
        }
        enlarged
    }
}

#[cfg(test)]
#[test]
fn overlapping_backdrops_accumulate_tile_support_only_on_their_layer() {
    let mut margins = BackdropMargins::default();
    let lens = |layer, x| Some((layer, 22., kurbo::Rect::new(x, 0., x + 50., 50.)));
    assert_eq!(margins.update(1, lens(0, 0.)), Some(0));
    assert_eq!(margins.update(2, lens(0, 120.)), None);
    assert_eq!(margins.layers[&0], 32.);
    assert_eq!(margins.update(2, lens(0, 45.)), Some(0));
    assert_eq!(margins.layers[&0], 64.);
    assert_eq!(margins.update(2, lens(1, 45.)), Some(1));
    assert_eq!(margins.layers[&0], 32.);
    margins.update(2, None);
    assert!(!margins.layers.contains_key(&1));
}

impl RuntimeContext {
    #[doc(hidden)]
    pub fn update_backdrop_outset(&self, node: &ExpandedNode, outset: Option<f64>) {
        let next = outset.and_then(|outset| {
            let projection = self
                .canvas_surface_projection_for_node(node)
                .unwrap_or_else(|| {
                    pax_runtime_api::math::ProjectedPlane::affine(
                        self.canvas_surface_transform_for_node(node),
                    )
                });
            let (w, h) = node.presentation_transform_and_bounds.get().bounds;
            let rect = kurbo::Rect::new(0., 0., w, h);
            let scale = projection.magnification_bound(rect.inflate(outset, outset), None)?;
            let support = (scale * outset * std::f64::consts::SQRT_2 + 2.).ceil();
            let bounds = projection.coverage(rect, None)?.inflate(support, support);
            Some((node.occlusion.get().render_layer_id, support, bounds))
        });
        let enlarged = self
            .backdrop_margins
            .borrow_mut()
            .update(node.id.to_u32(), next);
        if let Some(layer) = enlarged {
            self.mark_canvas_nodes_on_layer_dirty(layer);
            self.set_canvas_dirty(layer);
        }
    }

    #[doc(hidden)]
    pub fn backdrop_draw_bounds(&self, layer: usize, bounds: kurbo::Rect) -> kurbo::Rect {
        self.backdrop_margins
            .borrow()
            .layers
            .get(&layer)
            .map_or(bounds, |&pad| bounds.inflate(pad, pad))
    }

    pub(crate) fn backdrop_replay_regions(
        &self,
        layer: usize,
        regions: &[kurbo::Rect],
    ) -> Option<Vec<kurbo::Rect>> {
        let pad = *self.backdrop_margins.borrow().layers.get(&layer)?;
        Some(regions.iter().map(|r| r.inflate(pad, pad)).collect())
    }
}

/// Subscribe an effect primitive's typed inputs and presentation geometry to canvas updates.
/// The default `InstanceNode::handle_mount` installs this for primitives with a shader recipe.
/// A primitive overriding that hook must call this after expanding its children.
pub fn bind_shader_effect(node: &Rc<ExpandedNode>, context: &Rc<RuntimeContext>) {
    node.shader_effect_bound.set(true);
    let compositor = CompositorBinding::default();
    let deps: Vec<_> = borrow!(node.properties_scope)
        .values()
        .map(|v| v.get_untyped_property().clone())
        .chain([
            node.presentation_transform_and_bounds.untyped(),
            #[cfg(feature = "3d")]
            node.presentation_geometry().untyped(),
            node.presentation_layer.untyped(),
            node.computed_opacity_scopes.untyped(),
            node.computed_opacity.untyped(),
            node.parent_frame.untyped(),
            node.occlusion.untyped(),
            node.children.untyped(),
        ])
        .collect();
    let weak = Rc::downgrade(node);
    let context = Rc::clone(context);
    node.changed_listener.replace_with(LocalProperty::computed(
        move || {
            if let Some(node) = weak.upgrade() {
                // A property can switch programs. Establish the sampling region
                // before replay culls neighboring paint for the next frame.
                if context.gpu_target().is_some() {
                    let outset = borrow!(node.instance_node)
                        .shader_effect(&node)
                        .filter(|e| e.program.samples_backdrop())
                        .map(|e| e.outset);
                    if compositor.sync(&node, &context, outset.is_some(), &[]) {
                        context.update_backdrop_outset(&node, None);
                        return;
                    }
                    context.update_backdrop_outset(&node, outset);
                }
                context.mark_canvas_node_dirty(node.id);
                context.set_canvas_dirty(node.occlusion.get().render_layer_id);
            }
        },
        &deps,
    ));
}

impl ExpandedNode {
    pub(crate) fn render_shader_effect(
        self: &Rc<Self>,
        context: &Rc<RuntimeContext>,
        renderer: &mut dyn RenderContext,
    ) -> bool {
        if self.has_compositor_backing() {
            return false;
        }
        let Some(effect) = borrow!(self.instance_node).shader_effect(self) else {
            assert!(!self.shader_effect_bound.get(), "a mounted shader primitive must keep returning a recipe; use an identity pass to disable its effect");
            return false;
        };
        assert!(
            self.shader_effect_bound.get(),
            "shader primitives overriding mount must call bind_shader_effect"
        );
        if !renderer.is_gpu() {
            static WARNING: std::sync::Once = std::sync::Once::new();
            WARNING.call_once(|| log::warn!("CPU rendering preserves shader children without applying the effect; use @gpu / @cpu for an authored fallback"));
            return false;
        }
        let layer = self.occlusion.get().render_layer_id;
        let mut children = Vec::new();
        fn collect(
            node: &Rc<ExpandedNode>,
            context: &RuntimeContext,
            layer: usize,
            children: &mut Vec<u32>,
        ) {
            if node.is_render_source() {
                return;
            }
            let instance = borrow!(node.instance_node);
            assert!(!matches!(instance.base().flags().layer, Layer::Native | Layer::NativeNonOccluding)
                && !instance.scrolls_content(node) && !instance.materializes_native_surface(node)
                && !node.is_unclippable(),
                "shader effects capture GPU content only: native controls/Text/NativeImage, descendant Scrollers, native materials and unclippable descendants are unsupported (node {:?})", node.id);
            if node.uses_canvas_layer() {
                assert_eq!(
                    node.occlusion.get().render_layer_id,
                    layer,
                    "shader effect descendants must share one GPU layer"
                );
            }
            children.push(node.id.to_u32());
            if !node.shader_effect_bound.get() {
                for child in node.presentation_children(context).iter() {
                    collect(child, context, layer, children);
                }
            }
        }
        assert!(
            renderer.alpha_source_layer().is_none(),
            "shader effects inside detached mask sources are unsupported"
        );
        // Match ordinary rendering: raw children can include unmounted startup
        // continuations or nodes currently presented in a different destination.
        let presentation_children = self.presentation_children(context);
        assert!(
            !effect.program.samples_backdrop() || presentation_children.is_empty(),
            "a backdrop shader must be a leaf draw; paint foreground content as siblings"
        );
        for child in &presentation_children {
            collect(child, context, layer, &mut children);
        }
        let replay = self.begin_effect(context, renderer, effect, &children);
        if replay {
            fn collect_replay(
                node: &Rc<ExpandedNode>,
                context: &RuntimeContext,
                ids: &mut Vec<u32>,
            ) {
                if node.is_render_source() {
                    return;
                }
                ids.push(node.id.to_u32());
                for child in node.presentation_children(context).iter() {
                    collect_replay(child, context, ids);
                }
            }
            let mut ids = Vec::new();
            for child in &presentation_children {
                collect_replay(child, context, &mut ids);
            }
            // Capture replays unchanged drawing state. Invalidating geometry here
            // would make cold-surface preparation reject its own atomic fallback.
            context.mark_canvas_nodes_on_layer_dirty_by_id(layer, &ids);
        }
        for child in presentation_children.iter().rev() {
            child.recurse_render(context, renderer);
        }
        renderer.end_shader_effect(layer, self.id.to_u32());
        context.clear_canvas_node_dirty(&self.id);
        true
    }

    /// Draw a backdrop as an independent leaf. The node's foreground children
    /// retain their own canvas/native order, hit regions and opacity scopes.
    #[doc(hidden)]
    pub fn render_shader_backing(
        &self,
        context: &RuntimeContext,
        renderer: &mut dyn RenderContext,
        effect: ShaderEffect,
    ) {
        debug_assert!(self.has_shader_backing() && effect.program.samples_backdrop());
        self.begin_effect(context, renderer, effect, &[]);
        renderer.end_shader_effect(self.occlusion.get().render_layer_id, self.id.to_u32());
        context.clear_canvas_node_dirty(&self.id);
    }

    fn begin_effect(
        &self,
        context: &RuntimeContext,
        renderer: &mut dyn RenderContext,
        mut effect: ShaderEffect,
        children: &[u32],
    ) -> bool {
        let layer = self.occlusion.get().render_layer_id;
        let projected = context.canvas_surface_projection_for_node(self);
        let geometry = context.canvas_geometry_for_node(self);
        if effect.lighting.is_some() {
            #[cfg(feature = "3d")]
            let surface = self.spatial_geometry().get().lighting_surface();
            #[cfg(not(feature = "3d"))]
            let surface = {
                let m = (context.canvas_surface_to_world(layer) * geometry.surface_transform)
                    .as_coeffs();
                Some(pax_runtime_api::LightingSurface {
                    origin: [m[4] as f32, m[5] as f32, 0.],
                    tangent_x: [m[0] as f32, m[1] as f32, 0.],
                    tangent_y: [m[2] as f32, m[3] as f32, 0.],
                    normal: [0., 0., 1.],
                })
            };
            effect.lighting = Some(surface.map_or_else(
                || pax_runtime_api::ShaderLighting {
                    light_mask: 0,
                    ..Default::default()
                },
                |surface| pax_runtime_api::ShaderLighting {
                    surface,
                    light_mask: context.canvas_node_light_mask(self.id),
                },
            ));
        }

        let projection = projected.unwrap_or_else(|| {
            pax_runtime_api::math::ProjectedPlane::affine(geometry.surface_transform)
        });
        let replay = renderer.begin_projected_shader_effect(
            layer,
            self.id.to_u32(),
            self.occlusion.get().z_index,
            &effect,
            projection,
            self.presentation_transform_and_bounds.get().bounds,
            &self.computed_opacity_scopes.get(),
            children,
        );
        // The retained draw carries the effect's plane and Overlay/flight domain.
        #[cfg(feature = "3d")]
        renderer.set_node_depth_plane(
            layer,
            self.id.to_u32(),
            context.depth_plane_in_presentation(
                self,
                geometry
                    .projection
                    .and_then(|plane| plane.depth_plane())
                    .or_else(|| {
                        geometry.spatial_geometry.depth_plane(
                            pax_runtime_api::math::Transform2::new(
                                geometry.surface_transform.as_coeffs(),
                            ),
                        )
                    }),
            ),
        );
        replay
    }
}
