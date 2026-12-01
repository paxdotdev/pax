use pax_kit::drawing::mesh_paint::MeshPaint;
use pax_kit::pax_engine::pax_runtime::{
    BaseInstance, ExpandedNode, InstanceFlags, InstanceNode, InstantiationArgs, RuntimeContext,
};
use pax_kit::{
    math::{Generic, Transform3},
    mesh3::{MeshVertex, PosedMesh, TriangleMesh},
    *,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

/// A fixed Blender asset used to check holes against live native controls.
#[pax]
#[primitive("extrusion::torus::BlenderTorusInstance")]
pub struct BlenderTorus {}

fn blender_torus() -> Rc<TriangleMesh> {
    let vertices = include_bytes!("../blender/torus.vertices")
        .chunks_exact(24)
        .map(|v| {
            let f = |i: usize| f32::from_le_bytes(v[i * 4..i * 4 + 4].try_into().unwrap());
            MeshVertex {
                position: [f(0), f(1), f(2)],
                normal: [f(3), f(4), f(5)],
                uv: [0., 0.],
            }
        })
        .collect();
    let indices = include_bytes!("../blender/torus.indices")
        .chunks_exact(2)
        .map(|v| u16::from_le_bytes(v.try_into().unwrap()) as u32)
        .collect();
    TriangleMesh::from_triangles(vertices, indices).expect("validated Blender torus")
}

pub struct BlenderTorusInstance {
    base: BaseInstance,
    mesh: Rc<TriangleMesh>,
    poses: RefCell<HashMap<u32, Rc<PosedMesh>>>,
    paint: MeshPaint,
    gpu: Cell<bool>,
}

impl InstanceNode for BlenderTorusInstance {
    fn instantiate(args: InstantiationArgs) -> Rc<Self> {
        thread_local! { static TORUS: Rc<TriangleMesh> = blender_torus(); }
        Rc::new(Self {
            base: BaseInstance::with_authored_children(
                args,
                InstanceFlags {
                    invisible_to_slot: false,
                    invisible_to_raycasting: false,
                    layer: Layer::Canvas,
                    is_component: false,
                    is_slot: false,
                },
            ),
            mesh: TORUS.with(Clone::clone),
            poses: Default::default(),
            paint: Default::default(),
            gpu: Cell::new(false),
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
        f.write_str("BlenderTorus")
    }
    fn may_supply_clip(&self) -> bool {
        false
    }
    fn canvas_geometry_is_local(&self) -> bool {
        true
    }
    fn supports_retained_motion(&self) -> bool {
        true
    }
    fn supports_alpha_source_render(&self) -> bool {
        true
    }
    fn occlusion_is_mesh_silhouette(&self) -> bool {
        true
    }
    fn handle_mount(self: Rc<Self>, node: &Rc<ExpandedNode>, ctx: &Rc<RuntimeContext>) {
        self.gpu.set(ctx.globals().renderer_is_gpu);
        let mut deps = node.canvas_placement_dependencies();
        deps.extend([
            node.opaque_mesh_content_allowed().untyped(),
            node.computed_opacity.untyped(),
            node.computed_opacity_scopes.untyped(),
        ]);
        let weak = Rc::downgrade(node);
        let ctx = ctx.clone();
        node.changed_listener.replace_with(LocalProperty::computed(
            move || {
                if let Some(node) = weak.upgrade() {
                    ctx.mark_canvas_node_dirty(node.id);
                    ctx.mark_node_occlusion_dirty(node.id.to_u32());
                    ctx.set_canvas_dirty(node.occlusion.get().render_layer_id);
                }
            },
            &deps,
        ));
    }
    fn handle_unmount(&self, node: &Rc<ExpandedNode>, _: &Rc<RuntimeContext>) {
        self.poses.borrow_mut().remove(&node.id.to_u32());
        self.paint.remove(node.id.to_u32());
    }
    fn resolve_opaque_mesh(&self, node: &ExpandedNode) -> Option<Rc<PosedMesh>> {
        if !self.gpu.get() || !node.permits_opaque_mesh_content() {
            return None;
        }
        let (w, h) = node.spatial_geometry().get().bounds;
        if w <= 0. || h <= 0. {
            return None;
        }
        type Matrix = Transform3<Generic>;
        let local = Matrix::new([
            w / 2.,
            0.,
            0.,
            0.,
            0.,
            h / 2.,
            0.,
            0.,
            0.,
            0.,
            w.min(h) / 2.,
            0.,
            w / 2.,
            h / 2.,
            0.,
            1.,
        ]);
        let world = Matrix::new(node.spatial_geometry().get().world_transform().coeffs()) * local;
        let mut poses = self.poses.borrow_mut();
        if let Some(old) = poses
            .get(&node.id.to_u32())
            .filter(|p| p.transform == world.coeffs())
        {
            return Some(old.clone());
        }
        let pose = self.mesh.posed(world.coeffs())?;
        poses.insert(node.id.to_u32(), pose.clone());
        Some(pose)
    }
    fn resolve_coverage_path(&self, node: &ExpandedNode) -> Option<kurbo::BezPath> {
        self.resolve_opaque_mesh(node)
            .and_then(|s| node.project_convex_mesh(&s))
            .map(|s| s.coverage_path().as_ref().clone())
    }
    fn resolve_coverage_opacity(&self, node: &ExpandedNode) -> f64 {
        if self.resolve_opaque_mesh(node).is_some() {
            node.computed_opacity.get()
        } else {
            0.
        }
    }
    fn prepare_hit_shape(&self, node: &ExpandedNode) -> HitShape {
        self.resolve_opaque_mesh(node)
            .map(HitShape::Mesh)
            .unwrap_or_default()
    }
    fn render(&self, node: &ExpandedNode, ctx: &Rc<RuntimeContext>, rc: &mut dyn RenderContext) {
        self.paint.render(
            node,
            ctx,
            rc,
            || Some(Color::rgb(120.into(), 156.into(), 185.into())),
            || Material::glossy(0.35).resolve_in_graph(),
            || {},
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::Shape;

    #[test]
    fn blender_torus_preserves_the_aperture_through_camera_and_receiver_cuts() {
        let mesh = blender_torus();
        assert_eq!(
            (mesh.vertices().len(), mesh.indices().len() / 3),
            (384, 768)
        );
        for (perspective, cut) in [(0., false), (0.14, false), (0.14, true)] {
            let matrix = [
                1.,
                0.,
                0.,
                0.,
                0.,
                0.87,
                0.5,
                perspective,
                0.,
                -0.5,
                0.87,
                0.,
                0.,
                0.,
                0.85,
                1.,
            ];
            let projection = mesh.projected(
                pax_kit::mesh3::MeshProjection::new(matrix, cut).unwrap(),
                None,
            );
            let coverage = projection.coverage_path();
            assert!(!coverage.contains((0., 0.).into()));
            assert!(coverage.contains((0.72, 0.).into()));
            let plane = DepthPlane {
                coefficients: [0.02, 0.08, 0.91],
                ..Default::default()
            };
            let mut front = kurbo::BezPath::new();
            for poly in projection.front_contours(plane) {
                front.move_to((poly[0][0], poly[0][1]));
                for p in &poly[1..] {
                    front.line_to((p[0], p[1]));
                }
                front.close_path();
            }
            for i in -12..=12 {
                for j in -12..=12 {
                    let p = kurbo::Point::new(i as f64 * 0.083 + 0.013, j as f64 * 0.082 + 0.011);
                    let depth = projection.depth_at(p.x, p.y);
                    assert_eq!(coverage.contains(p), depth.is_some());
                    assert_eq!(
                        front.contains(p),
                        depth.is_some_and(|z| z > plane.depth_at(p.x, p.y) + 1e-7)
                    );
                }
            }
        }
    }
}
