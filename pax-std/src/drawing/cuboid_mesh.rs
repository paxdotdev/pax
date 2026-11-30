use pax_engine::{
    api::{Depth, Fill, Layer, LocalProperty, Property, RenderContext},
    pax,
};
use pax_runtime::api as pax_runtime_api;
use pax_runtime::{
    BaseInstance, ExpandedNode, InstanceFlags, InstanceNode, InstantiationArgs, RuntimeContext,
};
use pax_runtime_api::{
    math::{Generic, Transform3},
    mesh3::{ConvexMesh, PosedConvexMesh},
    use_RefCell,
};
use std::collections::HashMap;
use std::rc::Rc;
use_RefCell!();

// Internal Cuboid body. The wrapper keeps layered/transparent paints on planar
// faces and keeps authored CuboidFace subtrees mounted across mode changes.
#[doc(hidden)]
#[pax]
#[custom(Default)]
#[engine_import_path("pax_engine")]
#[primitive("pax_std::drawing::cuboid_mesh::CuboidMeshInstance")]
pub struct CuboidMesh {
    /// Absolute local Z extent; defaults to 100 logical pixels.
    pub depth: Property<Depth>,
    pub fill: Property<Vec<Fill>>,
    // The public Cuboid selects the mesh or this body's planar children.
    pub mesh_enabled: Property<bool>,
}
impl Default for CuboidMesh {
    fn default() -> Self {
        Self {
            depth: Property::new(Depth::from(100.)),
            mesh_enabled: Property::new(true),
            fill: Property::new(vec![Fill::default()]),
        }
    }
}
thread_local! {
    static CUBE: Rc<ConvexMesh> = ConvexMesh::cube();
}
type Matrix = Transform3<Generic>;

pub struct CuboidMeshInstance {
    base: BaseInstance,
    gpu: std::cell::Cell<bool>,
    paint: super::mesh_paint::MeshPaint,
    // A template instance can serve several expanded nodes (for example in a
    // repeat). Each mounted solid owns its pose; unmount retires that entry.
    poses: RefCell<HashMap<u32, Rc<PosedConvexMesh>>>,
}

fn opaque_color(node: &ExpandedNode) -> Option<pax_runtime_api::Color> {
    let color = node.with_properties_unwrapped(|p: &mut CuboidMesh| {
        if !p.mesh_enabled.get() {
            return None;
        }
        super::cuboid::mesh_fill(&p.fill.local().get())
    });
    color.filter(|_| node.permits_opaque_mesh_content())
}
fn polygon_path(points: &[[f64; 2]]) -> kurbo::BezPath {
    let mut p = kurbo::BezPath::new();
    if let Some(first) = points.first() {
        p.move_to((first[0], first[1]));
        for v in &points[1..] {
            p.line_to((v[0], v[1]));
        }
        p.close_path();
    }
    p
}
impl InstanceNode for CuboidMeshInstance {
    fn may_supply_clip(&self) -> bool {
        false
    }

    fn supports_retained_motion(&self) -> bool {
        true
    }
    fn canvas_geometry_is_local(&self) -> bool {
        // The default local paint bound is unbounded; the posed volume is
        // resolved independently for each current world-space record.
        true
    }
    fn supports_alpha_source_render(&self) -> bool {
        true
    }
    fn instantiate(args: InstantiationArgs) -> Rc<Self> {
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
            gpu: std::cell::Cell::new(false),
            paint: Default::default(),
            poses: RefCell::new(HashMap::new()),
        })
    }
    fn resolve_debug(
        &self,
        f: &mut std::fmt::Formatter,
        _: Option<&ExpandedNode>,
    ) -> std::fmt::Result {
        f.debug_struct("CuboidMesh").finish()
    }
    fn base(&self) -> &BaseInstance {
        &self.base
    }
    fn handle_mount(self: Rc<Self>, node: &Rc<ExpandedNode>, context: &Rc<RuntimeContext>) {
        self.gpu.set(context.globals().renderer_is_gpu);
        let (depth, fill, enabled) = node.with_properties_unwrapped(|p: &mut CuboidMesh| {
            (p.depth.local(), p.fill.local(), p.mesh_enabled.local())
        });
        if !self.base.get_instance_children().borrow().is_empty() {
            // Authored face content is projected by the public Cuboid. Only its
            // private planar body belongs to this representation switch.
            let weak_node = Rc::downgrade(node);
            let body = self.clone();
            let ctx = context.clone();
            let dependencies = [enabled.untyped()];
            let mode = enabled.clone();
            // A newly mounted body starts without planar children.
            let previous = std::cell::Cell::new(true);
            node.children
                .replace_with(LocalProperty::computed_with_name(
                    move || {
                        let node = weak_node.upgrade().expect("mounted Cuboid body");
                        let mesh = mode.get();
                        if previous.replace(mesh) == mesh {
                            return node.mounted_children.borrow().clone();
                        }
                        let templates = body.base.get_instance_children().borrow();
                        let faces = if mesh { &[][..] } else { &templates[..] };
                        node.generate_children(
                            faces.iter().cloned().map(|t| (t, node.stack.clone())),
                            &ctx,
                            &node.parent_frame,
                            true,
                        )
                    },
                    &dependencies,
                    "Cuboid planar faces",
                ));
        }
        // The scope's fill adapter already observes the nested paint, opacity
        // and material fields. A solid has no planar outline or stroke stack.
        let variable = node
            .properties_scope
            .borrow()
            .get("fill")
            .cloned()
            .filter(|v| v.get_untyped_property().get_id() == fill.untyped().get_id())
            .unwrap_or_else(|| pax_runtime_api::Variable::new_from_typed_property(fill.clone()));
        let weak = Rc::downgrade(node);
        let appearance = LocalProperty::computed(
            move || {
                variable.prepare();
                if let Some(node) = weak.upgrade() {
                    node.invalidate_coverage_opacity();
                }
            },
            &[fill.untyped()],
        );
        let mut deps = vec![
            depth.untyped(),
            enabled.untyped(),
            node.opaque_mesh_content_allowed().untyped(),
            appearance.untyped(),
            node.computed_opacity.untyped(),
            node.computed_opacity_scopes.untyped(),
        ];
        deps.extend(node.canvas_placement_dependencies());
        let n = node.clone();
        let ctx = context.clone();
        node.changed_listener.replace_with(LocalProperty::computed(
            move || {
                appearance.get();
                ctx.mark_canvas_node_dirty(n.id);
                ctx.mark_node_occlusion_dirty(n.id.to_u32());
                ctx.set_canvas_dirty(n.occlusion.get().render_layer_id);
            },
            &deps,
        ));
    }
    fn handle_unmount(&self, node: &Rc<ExpandedNode>, _: &Rc<RuntimeContext>) {
        self.paint.remove(node.id.to_u32());
        self.poses.borrow_mut().remove(&node.id.to_u32());
    }
    fn occlusion_is_mesh_silhouette(&self) -> bool {
        true
    }
    fn resolve_convex_mesh(&self, node: &ExpandedNode) -> Option<Rc<PosedConvexMesh>> {
        let id = node.id.to_u32();
        if !self.gpu.get() || opaque_color(node).is_none() {
            self.poses.borrow_mut().remove(&id);
            return None;
        }
        let Some(local) =
            self.rigid_mesh_local_transform(node, node.transform_and_bounds.get().bounds)
        else {
            self.poses.borrow_mut().remove(&id);
            return None;
        };
        let local = Matrix::new(local);
        let world = Matrix::new(node.spatial_geometry().get().world_transform().coeffs()) * local;
        let mut retained = self.poses.borrow_mut();
        if let Some(pose) = retained.get(&id).filter(|p| p.transform == world.coeffs()) {
            return Some(pose.clone());
        }
        let pose = CUBE.with(|mesh| mesh.posed(world.coeffs()));
        if let Some(pose) = &pose {
            retained.insert(id, pose.clone());
        } else {
            retained.remove(&id);
        }
        pose
    }
    fn rigid_mesh_local_transform(
        &self,
        node: &ExpandedNode,
        (w, h): (f64, f64),
    ) -> Option<[f64; 16]> {
        let d =
            node.with_properties_unwrapped(|p: &mut CuboidMesh| p.depth.local().get().to_float());
        if ![w, h, d].iter().all(|v| v.is_finite() && *v > 0.) {
            return None;
        }
        Some([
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
            d / 2.,
            0.,
            w / 2.,
            h / 2.,
            0.,
            1.,
        ])
    }
    fn resolve_coverage_path(&self, node: &ExpandedNode) -> Option<kurbo::BezPath> {
        self.resolve_convex_mesh(node)
            .and_then(|s| node.project_convex_mesh(&s))
            .map(|s| polygon_path(&s.silhouette()))
    }
    fn resolve_coverage_opacity(&self, node: &ExpandedNode) -> f64 {
        if opaque_color(node).is_some() {
            node.computed_opacity.get().clamp(0., 1.)
        } else {
            0.
        }
    }
    fn prepare_hit_shape(&self, node: &ExpandedNode) -> pax_runtime_api::HitShape {
        self.resolve_convex_mesh(node)
            .map(pax_runtime_api::HitShape::Mesh)
            .unwrap_or_default()
    }
    fn render(&self, node: &ExpandedNode, ctx: &Rc<RuntimeContext>, rc: &mut dyn RenderContext) {
        self.paint.render(
            node,
            ctx,
            rc,
            || opaque_color(node),
            || {
                node.with_properties_unwrapped(|p: &mut CuboidMesh| {
                    p.fill.local().get()[0].material.local().get().resolve_in_graph()
                })
            },
            || {
                // Finishing the empty draw retires a previously retained mesh.
                // The planar children supply the expected fallback on either renderer.
                if !node.with_properties_unwrapped(|p: &mut CuboidMesh| p.mesh_enabled.get()) {
                    return;
                }
                static WARN: std::sync::Once = std::sync::Once::new();
                WARN.call_once(|| log::warn!("CuboidMesh requires the GPU renderer, opaque surface color, and hard clips; translucent materials and alpha-masked solid content are not supported yet"));
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pax_runtime::api::{pax_value::ToFromPaxAny, CommonProperties, Size};
    use pax_runtime::{
        CommonPropertiesInit, ComponentInstance, PropertiesInit, PropertiesScopeInit,
    };

    fn args() -> InstantiationArgs {
        InstantiationArgs {
            prototypical_common_properties: CommonPropertiesInit::Factory(Box::new(|_, _| {
                Some(Rc::new(RefCell::new(CommonProperties {
                    width: LocalProperty::new(Some(Size::Pixels(100.into()))),
                    height: LocalProperty::new(Some(Size::Pixels(100.into()))),
                    ..Default::default()
                })))
            })),
            prototypical_properties: PropertiesInit::Factory(Box::new(|_, _| {
                Some(Rc::new(RefCell::new(CuboidMesh::default().to_pax_any())))
            })),
            handler_registry: None,
            children: None,
            component_template: None,
            component_settings: None,
            component_camera: None,
            template_node_identifier: None,
            template_node_type_id: None,
            template_node_selector_info: None,
            transition_config: Default::default(),
            properties_scope: PropertiesScopeInit::None,
        }
    }

    #[test]
    fn a_face_introduced_after_mount_uses_the_cuboids_live_geometry() {
        use super::super::cuboid::{Cuboid, CuboidFace, CuboidSide};
        use pax_runtime::conditional::{ConditionalInstance, ConditionalProperties};
        use pax_runtime::{Slot, SlotInstance};

        fn with_properties<T: ToFromPaxAny>(make: impl Fn() -> T + 'static) -> InstantiationArgs {
            let mut args = args();
            args.prototypical_properties = PropertiesInit::Factory(Box::new(move |_, node| {
                node.is_none()
                    .then(|| Rc::new(RefCell::new(make().to_pax_any())))
            }));
            args
        }

        let ctx = Rc::new(crate::test_support::runtime_context());
        let _graph = ctx.property_graph.enter();
        let show = LocalProperty::new(false);
        let condition = show.clone();
        let mut branch = with_properties(move || ConditionalProperties {
            boolean_expression: condition.clone(),
            ..Default::default()
        });
        branch.children = Some(RefCell::new(vec![ComponentInstance::instantiate(
            with_properties(CuboidFace::default),
        )]));
        let slot = SlotInstance::instantiate(with_properties(|| Slot {
            is_remainder: LocalProperty::new(true),
            ..Default::default()
        }));
        let mut cube = with_properties(Cuboid::default);
        cube.component_template = Some(RefCell::new(vec![slot]));
        cube.children = Some(RefCell::new(vec![ConditionalInstance::instantiate(branch)]));
        let mut host = args();
        host.component_template = Some(RefCell::new(vec![ComponentInstance::instantiate(cube)]));
        let root = ExpandedNode::initialize_root(ComponentInstance::instantiate(host), &ctx);
        let cube = root.children.get()[0].clone();
        assert_eq!(cube.flattened_projected_children_count.get(), 0);
        cube.with_properties_unwrapped(|p: &mut Cuboid| p.on_mount(&cube.get_node_context(&ctx)));

        show.set(true);
        root.recurse_update(&ctx);
        let face = cube.children.get()[0].children.get()[0].clone();
        face.with_properties_unwrapped(|p: &mut CuboidFace| {
            p.side.local().set(CuboidSide::Right);
            p.on_mount(&face.get_node_context(&ctx));
            assert_eq!(p._surface.local().get().width, 100.);
        });
        cube.with_properties_unwrapped(|p: &mut Cuboid| p.depth.local().set(Depth::from(35.)));
        face.with_properties_unwrapped(|p: &mut CuboidFace| {
            assert_eq!(p._surface.local().get().width, 35.);
        });
        root.recurse_unmount(&ctx);
    }

    #[test]
    fn cuboid_body_mode_tracks_nested_paints_dimensions_and_stack_replacement() {
        use super::super::cuboid::Cuboid;
        use pax_engine::api::{Color, Paint};
        let context = Rc::new(crate::test_support::runtime_context());
        let _graph = context.property_graph.enter();
        let mut root_args = args();
        root_args.prototypical_properties = PropertiesInit::Factory(Box::new(|_, _| {
            Some(Rc::new(RefCell::new(Cuboid::default().to_pax_any())))
        }));
        let root =
            ExpandedNode::initialize_root(ComponentInstance::instantiate(root_args), &context);
        root.with_properties_unwrapped(|p: &mut Cuboid| {
            p.on_mount(&root.get_node_context(&context))
        });
        root.recurse_update(&context);
        let (mode, fill, depth) = root.with_properties_unwrapped(|p: &mut Cuboid| {
            (p._mesh.local(), p.fill.local(), p.depth.local())
        });
        assert!(mode.get());
        let layer = fill.get()[0].clone();
        layer.opacity.local().set(0.5.into());
        assert!(!mode.get());
        layer.opacity.local().set(1.0.into());
        assert!(mode.get());
        layer.paint.local().set(Paint::Solid(Color::rgba(
            1.0.into(),
            0.0.into(),
            0.0.into(),
            0.5.into(),
        )));
        assert!(!mode.get());
        layer.paint.local().set(Paint::Solid(Color::RED));
        assert!(mode.get());
        depth.set(Depth::from(0.));
        assert!(!mode.get());
        depth.set(Depth::from(40.));
        assert!(mode.get());
        fill.set(vec![Fill::default(), Fill::default()]);
        assert!(!mode.get());
        let replacement = Fill::default();
        fill.set(vec![replacement.clone()]);
        assert!(mode.get());
        replacement.opacity.local().set(0.4.into());
        assert!(!mode.get());
        replacement.opacity.local().set(1.0.into());
        layer.opacity.local().set(0.1.into());
        assert!(mode.get());
        root.recurse_unmount(&context);
    }

    #[test]
    fn childless_cuboid_keeps_its_padded_body_as_the_ray_target() {
        use super::super::cuboid::Cuboid;
        use pax_runtime::{
            api::math::Point2, node_interface::NodeInterface, Handler, HandlerRegistry,
        };
        use pax_runtime_api::{Event, MouseButton, MouseDown, MouseEventArgs};
        let ctx = Rc::new(crate::test_support::runtime_context());
        let _graph = ctx.property_graph.enter();
        let mut body = args();
        body.prototypical_common_properties = CommonPropertiesInit::Factory(Box::new(|_, _| {
            Some(Rc::new(RefCell::new(CommonProperties {
                width: LocalProperty::new(Some(Size::Percent(100.into()))),
                height: LocalProperty::new(Some(Size::Percent(100.into()))),
                ..Default::default()
            })))
        }));
        let mut cube = args();
        cube.prototypical_properties = PropertiesInit::Factory(Box::new(|_, _| {
            Some(Rc::new(RefCell::new(Cuboid::default().to_pax_any())))
        }));
        cube.handler_registry = Some(Rc::new(RefCell::new(HandlerRegistry {
            handlers: [(
                "mouse_down".into(),
                vec![Handler::new_component_handler(|_, _, args| {
                    Event::<MouseDown>::from_pax_any(args.unwrap())
                        .unwrap()
                        .prevent_default()
                })],
            )]
            .into_iter()
            .collect(),
        })));
        cube.component_template = Some(RefCell::new(vec![CuboidMeshInstance::instantiate(body)]));
        let mut host = args();
        host.component_template = Some(RefCell::new(vec![ComponentInstance::instantiate(cube)]));
        let root = ExpandedNode::initialize_root(ComponentInstance::instantiate(host), &ctx);
        let owner = root.children.get()[0].clone();
        let handle = NodeInterface::from(owner.clone());
        let body = handle.children().pop().unwrap();
        assert!(body.is_of_type::<CuboidMesh>());
        assert_eq!(body.render_parent().unwrap().engine_id(), owner.id);
        let common = owner.get_common_properties();
        common.borrow().padding_x.set(Some(Size::Pixels(20.into())));
        assert_eq!(body.transform_and_bounds().get().bounds, (60., 100.));
        let body_at = |x| {
            ctx.get_elements_beneath_ray(
                Some(root.clone()),
                Point2::new(x, 50.),
                false,
                Vec::new(),
                false,
            )
            .into_iter()
            .find(|hit| hit.id == body.engine_id())
        };
        let hit = body_at(50.).unwrap();
        let press = Event::new(MouseDown {
            mouse: MouseEventArgs {
                x: 50.,
                y: 50.,
                button: MouseButton::Left,
                modifiers: vec![],
            },
        });
        assert!(hit.dispatch_mouse_down(press, &ctx.globals(), &ctx));
        assert!(body_at(10.).is_none());
        common.borrow().padding_x.set(Some(Size::Pixels(2.into())));
        assert!(body_at(10.).is_some());
        assert_eq!(handle.children()[0].engine_id(), body.engine_id());
        root.recurse_unmount(&ctx);
    }

    #[test]
    fn replacing_a_surface_material_keeps_only_its_live_paint_dependencies() {
        use pax_runtime_api::{Material, MaterialParams};
        let ctx = Rc::new(crate::test_support::runtime_context());
        let _graph = ctx.property_graph.enter();
        let mut host = args();
        host.component_template = Some(RefCell::new(vec![CuboidMeshInstance::instantiate(args())]));
        let root = ExpandedNode::initialize_root(ComponentInstance::instantiate(host), &ctx);
        let body = root.children.get()[0].clone();
        let fill = body.with_properties_unwrapped(|p: &mut CuboidMesh| p.fill.local());
        let layer = fill.get()[0].clone();
        let first = MaterialParams::default();
        let second = MaterialParams::default();
        let revision = || {
            ctx.drain_node_effects();
            ctx.canvas_geometry_for_node(&body).local_paint_revision
        };
        layer.material.local().set(Material::Lit(first.clone()));
        let mounted = revision();
        first.roughness.local().set(0.12);
        let edited = revision();
        assert_ne!(edited, mounted);
        layer.material.local().set(Material::Lit(second.clone()));
        let replaced = revision();
        assert_ne!(replaced, edited);
        first.roughness.local().set(0.44);
        assert_eq!(revision(), replaced);
        second.roughness.local().set(0.19);
        assert_ne!(revision(), replaced);
        root.recurse_unmount(&ctx);
    }

    #[test]
    fn planar_body_replaces_mesh_coverage_and_hits_on_a_synchronous_read() {
        use crate::drawing::rectangle::{Rectangle, RectangleInstance};
        let ctx = Rc::new(crate::test_support::runtime_context());
        let _graph = ctx.property_graph.enter();
        let mut face = args();
        face.prototypical_properties = PropertiesInit::Factory(Box::new(|_, _| {
            Some(Rc::new(RefCell::new(Rectangle::default().to_pax_any())))
        }));
        let face: Rc<dyn InstanceNode> = RectangleInstance::instantiate(face);
        let mut body_args = args();
        body_args.children = Some(RefCell::new(vec![face; 6]));
        let body = CuboidMeshInstance::instantiate(body_args);
        let mut root_args = args();
        root_args.component_template = Some(RefCell::new(vec![body.clone()]));
        let root = ExpandedNode::initialize_root(ComponentInstance::instantiate(root_args), &ctx);
        let node = root.children.get()[0].clone();
        let mode = node.with_properties_unwrapped(|p: &mut CuboidMesh| p.mesh_enabled.local());
        assert!(node.children.get().is_empty());
        assert!(matches!(
            body.prepare_hit_shape(&node),
            pax_runtime_api::HitShape::Mesh(_)
        ));

        mode.set(false);
        let faces = node.children.get();
        assert_eq!(faces.len(), 6);
        assert!(faces.iter().all(|face| face.attached.get() > 0));
        assert!(matches!(
            body.prepare_hit_shape(&node),
            pax_runtime_api::HitShape::Empty
        ));
        assert_eq!(body.resolve_coverage_opacity(&node), 0.);
        assert!(body.resolve_coverage_path(&node).is_none());
        mode.set(false);
        assert!(Rc::ptr_eq(&node.children.get()[0], &faces[0]));

        mode.set(true);
        assert!(node.children.get().is_empty());
        assert!(faces.iter().all(|face| face.attached.get() == 0));
        assert!(matches!(
            body.prepare_hit_shape(&node),
            pax_runtime_api::HitShape::Mesh(_)
        ));
        root.recurse_unmount(&ctx);
    }

    #[test]
    fn inherited_tile_placement_matches_direct_reads_and_a_fresh_cuboid_record() {
        let ctx = Rc::new(crate::test_support::runtime_context());
        let _graph = ctx.property_graph.enter();
        let body = CuboidMeshInstance::instantiate(args());
        let mut root_args = args();
        root_args.component_template = Some(RefCell::new(vec![body.clone()]));
        let root = ExpandedNode::initialize_root(ComponentInstance::instantiate(root_args), &ctx);
        root.recurse_update(&ctx);
        let child = root.children.get()[0].clone();
        let child_layout = child.get_common_properties().borrow().clone();
        child_layout.x.set(Some(Size::Pixels(143.0.into())));
        child_layout
            .rotate_x
            .set(Some(pax_runtime_api::Rotation::Degrees(23.0.into())));
        let layout = root.get_common_properties().borrow().clone();
        ctx.drain_node_effects();
        ctx.prepare_scene_geometry();
        for angle in [31., 89.99999999, 90., 117., -32., 0.] {
            let close = |field: &str, a: f64, b: f64| {
                assert!(
                    (a - b).abs() <= 1e-8 * (1. + a.abs().max(b.abs())),
                    "{angle} degrees, {field}: {a} vs {b}"
                )
            };
            layout
                .rotate_y
                .set(Some(pax_runtime_api::Rotation::Degrees(angle.into())));
            if angle == 117. {
                child_layout.width.set(Some(Size::Pixels(218.0.into())));
                child.with_properties_unwrapped(|p: &mut CuboidMesh| {
                    p.depth.local().set(Depth::from(46.))
                });
            }
            // A synchronous consumer can request the new world pose before the tick.
            let direct = body.resolve_convex_mesh(&child).unwrap();
            ctx.drain_node_effects();
            ctx.prepare_scene_geometry();
            let indexed = ctx.canvas_geometry_for_node(&child);
            ctx.mark_canvas_node_dirty(child.id);
            ctx.prepare_scene_geometry();
            let fresh = ctx.canvas_geometry_for_node(&child);
            assert_eq!(indexed.bounds, fresh.bounds);
            for (a, b) in indexed
                .solid
                .as_ref()
                .unwrap()
                .transform
                .into_iter()
                .zip(direct.transform)
            {
                close("live mesh", a, b);
            }
            for (a, b) in indexed
                .solid_projection
                .unwrap()
                .matrix()
                .into_iter()
                .zip(fresh.solid_projection.unwrap().matrix())
            {
                close("projection", a, b);
            }
            for (a, b) in indexed
                .surface_transform
                .as_coeffs()
                .into_iter()
                .zip(fresh.surface_transform.as_coeffs())
            {
                close("canvas transform", a, b);
            }
            for (a, b) in indexed
                .spatial_geometry
                .world_transform()
                .coeffs()
                .into_iter()
                .zip(fresh.spatial_geometry.world_transform().coeffs())
            {
                close("spatial transform", a, b);
            }
            let a = indexed.coverage_bounds.unwrap();
            let b = fresh.coverage_bounds.unwrap();
            for (x, y) in [a.x0, a.y0, a.x1, a.y1]
                .into_iter()
                .zip([b.x0, b.y0, b.x1, b.y1])
            {
                close("coverage", x, y);
            }
        }
        root.recurse_unmount(&ctx);
    }

    #[test]
    fn repeated_solids_retain_independent_poses_and_release_them_on_unmount() {
        let context = Rc::new(crate::test_support::runtime_context());
        let solid = CuboidMeshInstance::instantiate(args());
        let mut root_args = args();
        root_args.component_template = Some(RefCell::new(vec![solid.clone(), solid.clone()]));
        let root =
            ExpandedNode::initialize_root(ComponentInstance::instantiate(root_args), &context);
        root.recurse_update(&context);
        let nodes = root.children.get();
        let first = solid.resolve_convex_mesh(&nodes[0]).unwrap();
        let second = solid.resolve_convex_mesh(&nodes[1]).unwrap();
        nodes[0]
            .common_properties
            .borrow()
            .borrow()
            .opacity
            .set(Some(0.4.into()));
        root.recurse_update(&context);
        assert!((nodes[0].computed_opacity.get() - 0.4).abs() < 1e-9);
        assert!(Rc::ptr_eq(
            &first,
            &solid.resolve_convex_mesh(&nodes[0]).unwrap()
        ));
        nodes[0].with_properties_unwrapped(|p: &mut CuboidMesh| p.depth.set(Depth::from(200.)));
        root.recurse_update(&context);
        let changed = solid.resolve_convex_mesh(&nodes[0]).unwrap();
        assert!(!Rc::ptr_eq(&first, &changed));
        assert!(Rc::ptr_eq(
            &second,
            &solid.resolve_convex_mesh(&nodes[1]).unwrap()
        ));
        let weak = Rc::downgrade(&changed);
        drop(changed);
        nodes[0].clone().recurse_unmount(&context);
        assert!(!solid.poses.borrow().contains_key(&nodes[0].id.to_u32()));
        assert!(weak.upgrade().is_none());
        assert!(Rc::ptr_eq(
            &second,
            &solid.resolve_convex_mesh(&nodes[1]).unwrap()
        ));
        root.recurse_unmount(&context);
        assert!(solid.poses.borrow().is_empty());
    }
}
