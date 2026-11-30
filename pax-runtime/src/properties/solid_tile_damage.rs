use super::*;
use crate::scene_geometry::{
    solid_tiles::{GroupKey, Matrix, Member, Motion, TileFrame},
    PreparedCanvasGeometry,
};

pub(super) type Frames = HashMap<GroupKey, Option<TileFrame>>;

impl ExpandedNode {
    pub(crate) fn is_solid_tile_anchor(&self) -> bool {
        // An existing placement host supplies a shared coordinate system. Any
        // render root can also be an anchor. This choice only sets index granularity.
        let instance = self.instance_node.borrow();
        instance.accepts_transferred_children()
            || instance.scrolls_content(self)
            || self.render_parent_node().is_none()
    }
}

impl RuntimeContext {
    pub(crate) fn has_solid_tile_motion(&self) -> bool {
        !self.scene_geometry.borrow().solid_tiles.members.is_empty()
            || !self.retained_motion.borrow().solid_damage.is_empty()
    }

    pub(crate) fn mark_inherited_canvas_placement_dirty(
        &self,
        node: &ExpandedNode,
        anchor: Option<u32>,
    ) {
        let enrolled = if let Some(member) = self
            .scene_geometry
            .borrow_mut()
            .solid_tiles
            .members
            .get_mut(&node.id.to_u32())
        {
            if member.motion != Motion::Refit {
                member.motion = if anchor == Some(member.key.1) {
                    Motion::Inherited
                } else {
                    Motion::Refit
                };
            }
            true
        } else {
            false
        };
        if !enrolled {
            self.retained_motion
                .borrow_mut()
                .solid_damage
                .remove(&node.id.to_u32());
            self.dirty_canvas_placement(node);
            return;
        }
        let newly_dirty = !self.is_canvas_node_dirty(&node.id);
        if !self.dirty_canvas_placement(node) {
            self.retained_motion
                .borrow_mut()
                .solid_damage
                .remove(&node.id.to_u32());
            return;
        }
        if newly_dirty {
            let id = node.id.to_u32();
            let old = self.scene_geometry.borrow().retained_paint(id);
            if old.is_some_and(|g| g.is_canvas && g.solid.is_some()) {
                self.retained_motion
                    .borrow_mut()
                    .solid_damage
                    .insert(id, node.occlusion.get().render_layer_id);
            }
        }
    }

    pub(super) fn orthographic_solid_canvas_mapping(&self, layer: usize) -> Affine {
        self.get_layer_scroller_owner(layer)
            .and_then(|id| self.get_expanded_node_by_eid(id))
            .map_or(Affine::IDENTITY, |owner| {
                Affine::from(
                    owner
                        .presentation_transform_and_bounds
                        .get()
                        .transform
                        .inverse(),
                )
            })
    }

    fn solid_tile_frame(&self, key: GroupKey, frames: &mut Frames) -> Option<TileFrame> {
        *frames.entry(key).or_insert_with(|| {
            let anchor = self.get_expanded_node_by_eid(ExpandedNodeIdentifier(key.1))?;
            if anchor.is_render_source() || anchor.move_origin.get().is_some() {
                return None;
            }
            let world = Matrix::new(anchor.spatial_geometry.get().world_transform().coeffs());
            let frame = TileFrame::new(
                world,
                anchor.presentation_view.get(),
                self.orthographic_solid_canvas_mapping(key.0),
            )?;
            self.scene_geometry
                .borrow_mut()
                .solid_tiles
                .update_frame(key, frame);
            Some(frame)
        })
    }

    pub(super) fn local_solid_placement(
        &self,
        node: &ExpandedNode,
        g: &PreparedCanvasGeometry,
        frames: &mut Frames,
    ) -> Option<(Member, TileFrame)> {
        let solid = g.solid.as_ref()?;
        if node.is_render_source()
            || node.move_origin.get().is_some()
            || node.has_perspective_camera()
            || !g.is_canvas
            || g.is_native
        {
            return None;
        }
        let intrinsic = Matrix::new(
            node.instance_node
                .borrow()
                .rigid_mesh_local_transform(node, g.bounds)?,
        );
        // Compose local poses directly. Inverting a nearly collapsed world
        // transform to recover a child's local pose loses precision.
        let mut node_local =
            Matrix::new(node.local_spatial_geometry.get().world_transform().coeffs());
        let mut ancestor = node.render_parent_node()?;
        while !ancestor.is_solid_tile_anchor() {
            if ancestor.move_origin.get().is_some() || ancestor.own_camera_view.get().is_some() {
                return None;
            }
            node_local = Matrix::new(
                ancestor
                    .local_spatial_geometry
                    .get()
                    .world_transform()
                    .coeffs(),
            ) * node_local;
            ancestor = ancestor.render_parent_node()?;
        }
        let key = (g.layer, ancestor.id.to_u32());
        let frame = self.solid_tile_frame(key, frames)?;
        if frame.view != node.presentation_view.get() {
            return None;
        }
        let mesh_local = node_local * intrinsic;
        // Transfers and independently placed content may have a different
        // effective parent. Enroll only a pose represented in this chart.
        let matches = (frame.world * mesh_local)
            .coeffs()
            .into_iter()
            .zip(solid.transform)
            .all(|(a, b)| {
                a.is_finite() && (a - b).abs() <= 64. * f64::EPSILON * (1. + a.abs().max(b.abs()))
            });
        matches.then_some((
            Member {
                key,
                node_local,
                mesh_local,
                motion: Motion::Settled,
            },
            frame,
        ))
    }

    pub(super) fn prepare_inherited_solid(
        &self,
        node: &ExpandedNode,
        frames: &mut Frames,
    ) -> Option<Rc<PreparedCanvasGeometry>> {
        let id = node.id.to_u32();
        let (member, old) = {
            let scene = self.scene_geometry.borrow();
            let member = *scene.solid_tiles.members.get(&id)?;
            if member.motion != Motion::Inherited {
                return None;
            }
            (member, scene.retained_paint(id)?)
        };
        let frame = self.solid_tile_frame(member.key, frames)?;
        if old.layer != node.occlusion.get().render_layer_id
            || node.move_origin.get().is_some()
            || node.is_render_source()
            || frame.view != node.presentation_view.get()
        {
            return None;
        }
        let world = crate::SpatialGeometry::new(
            pax_runtime_api::math::Transform3::new((frame.world * member.node_local).coeffs()),
            old.bounds,
        );
        let presented = frame.view.project(world);
        let world_transform = Affine::from(presented.orthographic_projection()?.transform);
        let solid = old
            .solid
            .as_ref()?
            .mesh
            .posed((frame.world * member.mesh_local).coeffs())?;
        let projection = frame.view.mesh(solid.transform)?;
        let mut prepared = old.as_ref().clone();
        prepared.world_transform = world_transform;
        prepared.surface_transform = if node.canvas_owner.get().is_some() {
            self.canvas_surface_transform_for_node(node)
        } else {
            frame.mapping * world_transform
        };
        prepared.spatial_geometry = presented;
        prepared.place_solid(solid, Some(projection), Some(frame.mapping.into()));
        let mut scene = self.scene_geometry.borrow_mut();
        scene.solid_tiles.members.get_mut(&id).unwrap().motion = Motion::Settled;
        Some(scene.insert(id, prepared))
    }

    pub(crate) fn resolve_solid_tile_damage(
        &self,
        renderer: &mut dyn pax_runtime_api::RenderContext,
        only_layer: Option<usize>,
    ) {
        if !self.scene_geometry.borrow().is_settled() {
            return;
        }
        let mut layers: HashMap<usize, HashSet<u32>> = HashMap::new();
        self.retained_motion
            .borrow_mut()
            .solid_damage
            .retain(|&id, layer| {
                if only_layer.is_some_and(|selected| selected != *layer) {
                    return true;
                }
                layers.entry(*layer).or_default().insert(id);
                false
            });
        for (layer, moved) in layers {
            let Some((regions, mut needed)) =
                renderer.invalidate_solid_tile_recordings(layer, &moved)
            else {
                continue;
            };
            if needed.len() == moved.len() {
                continue;
            }
            needed.extend(self.settled_canvas_nodes_intersecting(layer, &regions));
            let mut dirty = self.dirty_canvas_nodes.borrow_mut();
            let scene = self.scene_geometry.borrow();
            for id in moved.difference(&needed) {
                if scene
                    .get(*id)
                    .is_some_and(|g| g.layer == layer && g.is_canvas && g.solid.is_some())
                {
                    dirty.remove(&ExpandedNodeIdentifier(*id));
                }
            }
        }
    }
}
