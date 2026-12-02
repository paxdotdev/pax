use pax_runtime::api::{
    mesh3::{OpaqueMeshDraw, OpaqueMeshPaint},
    RenderContext, ResolvedMaterial,
};
use pax_runtime::{ExpandedNode, RuntimeContext};
use std::{cell::RefCell, collections::HashMap};

/// Local paint revisions already track nested material edits. A rigid pose can
/// reuse the resolved values while its projection and depth plane move.
#[derive(Default)]
pub struct MeshPaint(RefCell<HashMap<u32, (u64, ResolvedMaterial)>>);

impl MeshPaint {
    fn resolve(
        &self,
        id: u32,
        revision: u64,
        resolve: impl FnOnce() -> ResolvedMaterial,
    ) -> ResolvedMaterial {
        if let Some((_, value)) = self.0.borrow().get(&id).filter(|(old, _)| *old == revision) {
            return value.clone();
        }
        // A property read may evaluate user code. Keep it outside the cache borrow.
        let value = resolve();
        self.0.borrow_mut().insert(id, (revision, value.clone()));
        value
    }

    /// Draws this node's prepared opaque mesh using its ordinary depth, lighting,
    /// clipping and opacity scopes. Material resolution is cached per paint revision.
    pub fn render<P: Into<OpaqueMeshPaint>>(
        &self,
        node: &ExpandedNode,
        ctx: &RuntimeContext,
        rc: &mut dyn RenderContext,
        opaque_paint: impl FnOnce() -> Option<P>,
        resolve_material: impl FnOnce() -> ResolvedMaterial,
        warn_unsupported: impl FnOnce(),
    ) {
        if rc.alpha_source_layer().is_none() && !ctx.is_canvas_node_dirty(&node.id) {
            return;
        }
        let Some(scope) = crate::common::begin_bounded_canvas_node(rc, node, ctx) else {
            return;
        };
        if let Some(paint) = rc.is_gpu().then(opaque_paint).flatten() {
            let geometry = ctx.canvas_geometry_for_node(node);
            if let Some(solid) = &geometry.solid {
                let surface = if node.is_render_source() && node.has_perspective_camera() {
                    ctx.canvas_mesh_projection_on_layer(node, scope.layer_id, solid.transform)
                } else {
                    geometry.solid_projection
                };
                let Some(surface) = surface else {
                    rc.end_node(scope.layer_id, scope.node_id);
                    return;
                };
                let material = self.resolve(
                    node.id.to_u32(),
                    geometry.local_paint_revision,
                    resolve_material,
                );
                rc.set_node_depth_plane(
                    scope.layer_id,
                    scope.node_id,
                    ctx.depth_plane_in_presentation(node, None),
                );
                rc.draw_convex_mesh(
                    scope.layer_id,
                    OpaqueMeshDraw {
                        mesh: solid.mesh.clone(),
                        world: solid.transform,
                        surface,
                        paint: paint.into(),
                        material,
                    },
                );
            }
        } else if node.computed_opacity.get() != 0. {
            warn_unsupported();
        }
        if rc.end_node(scope.layer_id, scope.node_id) {
            ctx.clear_canvas_node_dirty(&node.id);
        }
    }

    /// Releases an expanded node's paint on unmount.
    pub fn remove(&self, id: u32) {
        self.0.borrow_mut().remove(&id);
    }
}
