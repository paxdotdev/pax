use super::*;
use crate::{EllipseInstance, GroupInstance, RectangleInstance};
use pax_runtime::{CommonPropertiesInit, ComponentInstance, PropertiesInit, PropertiesScopeInit};
use pax_runtime_api::{
    math::Point2, pax_value::ToFromPaxAny, Color, CommonProperties, HitShape, Size,
};

fn linear_paint(last: Color) -> Paint {
    Paint::linearGradient(
        (Size::ZERO(), Size::ZERO()),
        (Size::Percent(100.into()), Size::ZERO()),
        vec![
            pax_runtime_api::GradientStop::get(Color::RED, Size::ZERO()),
            pax_runtime_api::GradientStop::get(last, Size::Percent(100.into())),
        ],
    )
}

fn args<T: ToFromPaxAny + Clone + 'static>(props: T, x: f64, w: f64, h: f64) -> InstantiationArgs {
    InstantiationArgs {
        prototypical_common_properties: CommonPropertiesInit::Factory(Box::new(move |_, _| {
            Some(Rc::new(RefCell::new(CommonProperties {
                x: LocalProperty::new(Some(Size::Pixels(x.into()))),
                width: LocalProperty::new(Some(Size::Pixels(w.into()))),
                height: LocalProperty::new(Some(Size::Pixels(h.into()))),
                ..Default::default()
            })))
        })),
        prototypical_properties: PropertiesInit::Factory(Box::new(move |_, node| {
            node.is_none()
                .then(|| Rc::new(RefCell::new(props.clone().to_pax_any())))
        })),
        properties_scope: PropertiesScopeInit::None,
        component_camera: None,
        component_template: None,
        component_settings: None,
        handler_registry: None,
        children: None,
        template_node_identifier: None,
        template_node_type_id: None,
        template_node_selector_info: None,
        transition_config: Default::default(),
    }
}

#[test]
fn disjoint_children_share_one_hit_target_and_recover_from_invalid_profiles() {
    let ctx = Rc::new(crate::test_support::runtime_context());
    let _graph = ctx.property_graph.enter();
    let rect = Rectangle {
        fill: Property::new(vec![Color::RED.into()]),
        ..Default::default()
    };
    let ellipse = Ellipse {
        fill: Property::new(vec![Color::BLUE.into()]),
        ..Default::default()
    };
    let mut group = args(Group::default(), 0., 100., 100.);
    group.children = Some(RefCell::new(vec![
        RectangleInstance::instantiate(args(rect, 0., 20., 20.)),
        EllipseInstance::instantiate(args(ellipse, 50., 20., 20.)),
    ]));
    let mut ext = args(Extruder::default(), 0., 100., 100.);
    ext.children = Some(RefCell::new(vec![GroupInstance::instantiate(group)]));
    let instance = ExtruderInstance::instantiate(ext);
    let mut host = args((), 0., 100., 100.);
    host.component_template = Some(RefCell::new(vec![instance.clone()]));
    let root = ExpandedNode::initialize_root(ComponentInstance::instantiate(host), &ctx);
    root.recurse_update(&ctx);
    ctx.drain_node_effects();
    let node = root.children.get()[0].clone();
    assert_eq!(node.children.get().len(), 2);
    let hit = |x| {
        ctx.get_elements_beneath_ray(
            Some(root.clone()),
            Point2::new(x, 10.),
            false,
            Vec::new(),
            false,
        )
        .iter()
        .any(|n| n.id == node.id)
    };
    assert!(hit(10.) && hit(60.) && !hit(35.));
    let bodies = || {
        node.children
            .get()
            .iter()
            .map(|n| n.instance_node.borrow().resolve_opaque_mesh(n).unwrap())
            .collect::<Vec<_>>()
    };
    let original = bodies();
    assert!((original[0].depth_at(10., 10.).unwrap() - 100.).abs() < 1e-6);
    let targets = node.children.get();
    node.with_properties_unwrapped(|p: &mut Extruder| {
        p.start.local().set(Depth::from(20.));
        p.end.local().set(Depth::from(-60.));
        p.profile.local().set(vec![
            ExtrusionStop { t: 0., scale: 0.6 },
            ExtrusionStop { t: 1., scale: 1. },
        ]);
    });
    let updated = instance.prepare_hit_shape(&node);
    let meshes = updated.meshes().unwrap();
    assert_eq!(meshes.len(), 2);
    assert!((meshes[0].depth_at(10., 10.).unwrap() - 20.).abs() < 1e-6);
    assert!((meshes[0].depth_at(19., 10.).unwrap() + 40.).abs() < 1e-4);
    assert!(Rc::ptr_eq(
        meshes[0].mesh.topology(),
        original[0].mesh.topology()
    ));
    ctx.drain_node_effects();
    assert!(Rc::ptr_eq(&targets[0], &node.children.get()[0]));
    assert!(Rc::ptr_eq(&meshes[0], &bodies()[0]));

    node.with_properties_unwrapped(|p: &mut Extruder| p.end.local().set(Depth::from(20.)));
    assert!(matches!(instance.prepare_hit_shape(&node), HitShape::Empty));
    ctx.drain_node_effects();
    assert!(node.children.get().is_empty());
    node.with_properties_unwrapped(|p: &mut Extruder| p.end.local().set(Depth::from(-60.)));
    ctx.drain_node_effects();
    assert_eq!(node.children.get().len(), 2);
    node.with_properties_unwrapped(|p: &mut Extruder| {
        p.profile.local().set(vec![
            ExtrusionStop { t: 0., scale: 1. },
            ExtrusionStop {
                t: 1. + f64::EPSILON,
                scale: 1.,
            },
        ])
    });
    assert!(matches!(instance.prepare_hit_shape(&node), HitShape::Empty));

    let set_scale = |scale| {
        node.with_properties_unwrapped(|p: &mut Extruder| {
            p.profile.local().set(vec![
                ExtrusionStop { t: 0., scale: 1. },
                ExtrusionStop { t: 1., scale },
            ]);
        })
    };
    set_scale(3.);
    assert!(
        !hit(10.),
        "overlap at the far end must immediately clear input"
    );
    ctx.drain_node_effects();
    assert!(node.children.get().is_empty());
    set_scale(1.);
    assert!(hit(10.));
    ctx.drain_node_effects();
    assert_eq!(node.children.get().len(), 2);
    let source = node.sidecar_children.borrow()[0].children.get()[0].clone();
    let original = bodies();
    let recolor = |color| {
        source.with_properties_unwrapped(|p: &mut Rectangle| {
            p.fill.local().get()[0]
                .paint
                .local()
                .set(linear_paint(color))
        })
    };
    for color in [Color::BLUE, Color::WHITE] {
        recolor(color.clone());
        ctx.drain_node_effects();
        let assembly = instance.assemblies.borrow()[&node.id.to_u32()].clone();
        let retained = assembly.bodies.borrow();
        let OpaqueMeshPaint::LinearGradient(paint) = &retained[0].section.paint else {
            panic!("a stop edit should reach the retained draw before input is queried");
        };
        assert_eq!(paint.stops().last().unwrap().1, color);
        drop(retained);
        let current = bodies();
        assert!(Rc::ptr_eq(&original[0], &current[0]));
        assert!(Rc::ptr_eq(&original[1], &current[1]));
        assert!(hit(10.) && hit(60.) && !hit(35.));
    }
    recolor(Color::TRANSPARENT);
    assert!(matches!(instance.prepare_hit_shape(&node), HitShape::Empty));
    ctx.drain_node_effects();
    assert!(node.children.get().is_empty());
    recolor(Color::BLUE);
    ctx.drain_node_effects();
    assert!(hit(10.));
    source.with_properties_unwrapped(|p: &mut Rectangle| {
        p.fill.local().get()[0].opacity.local().set(0.5.into())
    });
    assert!(matches!(instance.prepare_hit_shape(&node), HitShape::Empty));
    ctx.drain_node_effects();
    assert!(node.children.get().is_empty());
    source.with_properties_unwrapped(|p: &mut Rectangle| {
        p.fill.local().get()[0].opacity.local().set(1.0.into())
    });
    ctx.drain_node_effects();
    assert!(hit(60.));
    root.recurse_unmount(&ctx);
    assert!(instance.assemblies.borrow().is_empty());
}

#[test]
fn live_sources_stay_off_the_presenter_tree() {
    use crate::{Button, ButtonInstance};
    let ctx = Rc::new(crate::test_support::runtime_context());
    let _graph = ctx.property_graph.enter();
    let mut group = args(Group::default(), 0., 100., 100.);
    group.children = Some(RefCell::new(vec![
        RectangleInstance::instantiate(args(
            Rectangle {
                fill: Property::new(vec![Color::RED.into()]),
                ..Default::default()
            },
            0.,
            30.,
            30.,
        )),
        ButtonInstance::instantiate(args(Button::default(), 40., 40., 20.)),
    ]));
    let mut ext = args(Extruder::default(), 0., 100., 100.);
    ext.children = Some(RefCell::new(vec![GroupInstance::instantiate(group)]));
    let instance = ExtruderInstance::instantiate(ext);
    let mut host = args((), 0., 100., 100.);
    host.component_template = Some(RefCell::new(vec![
        instance.clone(),
        ButtonInstance::instantiate(args(Button::default(), 0., 100., 100.)),
    ]));
    let root = ExpandedNode::initialize_root(ComponentInstance::instantiate(host), &ctx);
    root.recurse_update(&ctx);
    ctx.drain_node_effects();
    let nodes = root.children.get();
    assert!(matches!(
        instance.prepare_hit_shape(&nodes[0]),
        HitShape::Empty
    ));
    assert!(nodes[0].children.get().is_empty());
    let presenters: Vec<_> = ctx
        .take_native_messages()
        .into_iter()
        .filter_map(|m| match m {
            pax_message::NativeMessage::ButtonCreate(p) => Some(p.id),
            _ => None,
        })
        .collect();
    assert_eq!(presenters, vec![nodes[1].id.to_u32()]);
    root.recurse_unmount(&ctx);
}

#[test]
fn separately_ordered_native_mask_keeps_the_gap_beside_a_neck() {
    use crate::{Button, ButtonInstance, Overlay, OverlayInstance};
    use kurbo::Shape;
    use pax_runtime_api::Rotation;
    let ctx = Rc::new(crate::test_support::runtime_context());
    let _graph = ctx.property_graph.enter();
    let mut ext = args(
        Extruder {
            end: Property::new(Depth::from(60.)),
            profile: Property::new(vec![
                ExtrusionStop { t: 0., scale: 1. },
                ExtrusionStop {
                    t: 0.65,
                    scale: 0.30,
                },
                ExtrusionStop { t: 1., scale: 0.68 },
            ]),
            ..Default::default()
        },
        10.,
        56.,
        56.,
    );
    ext.children = Some(RefCell::new(vec![EllipseInstance::instantiate(args(
        Ellipse {
            fill: Property::new(vec![linear_paint(Color::BLUE).into()]),
            ..Default::default()
        },
        0.,
        56.,
        56.,
    ))]));
    let mut over = args(Overlay::default(), 0., 100., 100.);
    over.children = Some(RefCell::new(vec![ExtruderInstance::instantiate(ext)]));
    let mut host = args((), 0., 100., 100.);
    host.component_template = Some(RefCell::new(vec![
        OverlayInstance::instantiate(over),
        ButtonInstance::instantiate(args(Button::default(), 0., 100., 100.)),
    ]));
    let root = ExpandedNode::initialize_root(ComponentInstance::instantiate(host), &ctx);
    ctx.register_root_expanded_node(&root);
    let nodes = root.children.get();
    let extruder = nodes[0].children.get()[0].clone();
    let native = &nodes[1];
    let props = extruder.get_common_properties();
    props
        .borrow()
        .rotate_x
        .set(Some(Rotation::Degrees(90.into())));
    props.borrow().y.set(Some(Size::Pixels(80.into())));
    native
        .get_common_properties()
        .borrow()
        .z
        .set(Some(Depth::from(1000.)));
    root.recurse_update(&ctx);
    ctx.drain_node_effects();
    pax_runtime::engine::occlusion::update_node_occlusion(&root, &ctx);
    let body = &extruder.children.get()[0];
    assert!(body.presentation_layer.get() > native.presentation_layer.get());
    let solid = body
        .instance_node
        .borrow()
        .resolve_opaque_mesh(body)
        .unwrap();
    let view = body.project_convex_mesh(&solid).unwrap();
    let mask = ctx
        .take_native_messages()
        .into_iter()
        .filter_map(|m| match m {
            pax_message::NativeMessage::NativeMaskUpdate(p) if p.id == native.id.to_u32() => {
                Some(p)
            }
            _ => None,
        })
        .last()
        .unwrap();
    let entries: Vec<_> = mask
        .entries
        .iter()
        .map(|e| kurbo::BezPath::from_svg(&e.path).unwrap())
        .collect();
    let mut hull = kurbo::BezPath::new();
    let polygon = view.silhouette();
    hull.move_to((polygon[0][0], polygon[0][1]));
    for p in &polygon[1..] {
        hull.line_to((p[0], p[1]));
    }
    hull.close_path();
    let mut gaps = 0;
    let mut walls = 0;
    for x in (2..98).step_by(3) {
        for y in (2..98).step_by(3) {
            let p = kurbo::Point::new(f64::from(x) + 0.13, f64::from(y) + 0.21);
            let hit = view.depth_at(p.x, p.y).is_some();
            assert_eq!(
                entries.iter().any(|e| e.contains(p)),
                hit,
                "native mask at {p:?}"
            );
            if hit {
                walls += 1;
            } else if hull.contains(p) {
                gaps += 1;
            }
        }
    }
    assert!(
        gaps > 8 && walls > 20,
        "expected visible neck gaps ({gaps}) and opaque walls ({walls})"
    );
    root.recurse_unmount(&ctx);
}
#[test]
fn separate_source_roots_keep_their_centers_and_reject_off_plane_or_collapsed_leaves() {
    let ctx = Rc::new(crate::test_support::runtime_context());
    let _graph = ctx.property_graph.enter();
    let mut ext = args(Extruder::default(), 0., 100., 100.);
    let groups = [(10., Color::RED), (65., Color::BLUE)]
        .into_iter()
        .map(|(x, color)| {
            let mut group = args(Group::default(), x, 30., 30.);
            let leaf = Ellipse {
                fill: Property::new(vec![color.into()]),
                ..Default::default()
            };
            group.children = Some(RefCell::new(vec![EllipseInstance::instantiate(args(
                leaf, 0., 20., 20.,
            ))]));
            GroupInstance::instantiate(group) as Rc<dyn InstanceNode>
        })
        .collect();
    ext.children = Some(RefCell::new(groups));
    let instance = ExtruderInstance::instantiate(ext);
    let mut host = args((), 0., 100., 100.);
    host.component_template = Some(RefCell::new(vec![instance.clone()]));
    let root = ExpandedNode::initialize_root(ComponentInstance::instantiate(host), &ctx);
    let owner = root.children.get()[0].clone();
    root.recurse_update(&ctx);
    ctx.drain_node_effects();
    let assembly = instance.assemblies.borrow()[&owner.id.to_u32()].clone();
    let sections = assembly.bodies.borrow();
    assert_eq!(sections.len(), 2);
    for (body, (x, color)) in sections.iter().zip([(20., Color::RED), (75., Color::BLUE)]) {
        assert_eq!(body.section.paint, color.into());
        assert_eq!(
            body.section
                .placement
                .transform_homogeneous([0., 0., 0., 1.]),
            [x, 10., 0., 1.]
        );
    }
    drop(sections);
    let props = owner.sidecar_children.borrow()[1].get_common_properties();
    props.borrow().z.set(Some(Depth::from(1.)));
    ctx.drain_node_effects();
    assert!(matches!(
        instance.prepare_hit_shape(&owner),
        HitShape::Empty
    ));
    assert!(owner.children.get().is_empty());
    props.borrow().z.set(None);
    ctx.drain_node_effects();
    assert_eq!(owner.children.get().len(), 2);
    props.borrow().scale_x.set(Some(Size::Percent(0.into())));
    ctx.drain_node_effects();
    assert!(owner.children.get().is_empty());
    props.borrow().scale_x.set(None);
    ctx.drain_node_effects();
    assert_eq!(owner.children.get().len(), 2);
    root.recurse_unmount(&ctx);
}

fn path_source(path: Path) -> Rc<crate::PathInstance> {
    let mut leaf = args(path, 0., 100., 100.);
    leaf.properties_scope = PropertiesScopeInit::Factory(Box::new(|props| {
        let props = props.borrow();
        let path = Path::ref_from_pax_any(&props).unwrap();
        [
            (
                "elements".into(),
                pax_runtime_api::Variable::new_from_typed_property(path.elements.clone()),
            ),
            (
                "fill".into(),
                pax_runtime_api::Variable::new_from_typed_property(path.fill.clone()),
            ),
        ]
        .into()
    }));
    crate::PathInstance::instantiate(leaf)
}

#[test]
fn rigid_ancestor_motion_moves_draw_and_hits_without_replaying_local_path_observers() {
    use pax_runtime_api::PathElement::{Close, Line, Point};
    use pax_runtime_api::{Material, MaterialParams};

    let ctx = Rc::new(crate::test_support::runtime_context());
    let _graph = ctx.property_graph.enter();
    ctx.enable_work_profiling();
    let outline = |width: i64| {
        let point = |x: i64, y: i64| Point(Size::Percent(x.into()), Size::Percent(y.into()));
        vec![
            point(0, 0),
            Line,
            point(width, 0),
            Line,
            point(width, 20),
            Line,
            point(0, 20),
            Close,
        ]
    };
    let path = path_source(Path {
        elements: Property::new(outline(20)),
        fill: Property::new(vec![Color::BLUE.into()]),
        ..Default::default()
    });
    let mut section = args(Group::default(), 0., 100., 100.);
    section.children = Some(RefCell::new(vec![path]));
    let mut ext = args(Extruder::default(), 0., 100., 100.);
    ext.children = Some(RefCell::new(vec![GroupInstance::instantiate(section)]));
    let instance = ExtruderInstance::instantiate(ext);
    let mut group = args(Group::default(), 0., 100., 100.);
    group.children = Some(RefCell::new(vec![instance.clone()]));
    let mut host = args((), 0., 100., 100.);
    host.component_template = Some(RefCell::new(vec![GroupInstance::instantiate(group)]));
    let root = ExpandedNode::initialize_root(ComponentInstance::instantiate(host), &ctx);
    root.recurse_update(&ctx);
    let parent = root.children.get()[0].clone();
    let owner = parent.children.get()[0].clone();
    let section = owner.sidecar_children.borrow()[0].clone();
    let source = section.children.get()[0].clone();
    let draw = || {
        let child = &owner.children.get()[0];
        let instance = child.instance_node.borrow();
        instance.resolve_opaque_mesh(child).unwrap()
    };
    let hit = |x| {
        ctx.get_elements_beneath_ray(
            Some(root.clone()),
            Point2::new(x, 10.),
            false,
            Vec::new(),
            false,
        )
        .iter()
        .any(|n| n.id == owner.id)
    };
    let observers = || {
        root.recurse_update(&ctx);
        let report = ctx.take_work_profile().unwrap();
        let watch = report
            .effect_categories
            .iter()
            .any(|(name, work)| name == "render source" && work.effects > 0);
        let listener = report.scopes.iter().any(|(node, name, work)| {
            *node == source.id.to_u32() && *name == "path changed listener" && work.calls > 0
        });
        assert_eq!(report.omitted_properties, 0);
        let placement = report.slowest_properties.iter().any(|(name, work)| {
            work.effects > 0
                && (name.starts_with("input geometry listener")
                    || name.starts_with("occlusion listener"))
                && [section.id, source.id]
                    .iter()
                    .any(|id| name.contains(&format!("(node id: {},", id.to_u32())))
        });
        (watch, listener, placement)
    };
    let original = draw();
    assert!(hit(10.) && !hit(50.));
    ctx.begin_work_profile();
    let pose = parent.get_common_properties();
    pose.borrow().x.set(Some(Size::Pixels(40.into())));
    pose.borrow().z.set(Some(Depth::from(12.)));
    assert_eq!(observers(), (false, false, false));
    let moved = draw();
    assert!(Rc::ptr_eq(&original.mesh, &moved.mesh));
    assert!((moved.depth_at(50., 10.).unwrap() - 112.).abs() < 1e-6);
    assert!(!hit(10.) && hit(50.));

    // Check retained draws before querying input, which can itself refresh the assembly.
    ctx.begin_work_profile();
    source.with_properties_unwrapped(|p: &mut Path| p.elements.local().set(outline(40)));
    assert_eq!(observers(), (true, true, true));
    assert!(draw().depth_at(70., 10.).is_some());
    source
        .get_common_properties()
        .borrow()
        .width
        .set(Some(Size::Pixels(50.into())));
    ctx.drain_node_effects();
    assert!(draw().depth_at(70., 10.).is_none());
    assert!(hit(50.) && !hit(70.));
    section
        .get_common_properties()
        .borrow()
        .x
        .set(Some(Size::Pixels(20.into())));
    ctx.drain_node_effects();
    assert!(draw().depth_at(70., 10.).is_some());
    assert!(!hit(50.) && hit(70.));

    let assembly = instance.assemblies.borrow()[&owner.id.to_u32()].clone();
    let layer = source.with_properties_unwrapped(|p: &mut Path| p.fill.local().get()[0].clone());
    let params = MaterialParams::default();
    layer.material.local().set(Material::Lit(params.clone()));
    ctx.drain_node_effects();
    params.roughness.local().set(0.17);
    ctx.drain_node_effects();
    assert_eq!(
        assembly.bodies.borrow()[0].section.material,
        Material::Lit(params).resolve_in_graph()
    );
    layer.paint.local().set(Paint::Solid(Color::RED));
    ctx.drain_node_effects();
    assert_eq!(assembly.bodies.borrow()[0].section.paint, Color::RED.into());
    root.recurse_unmount(&ctx);
}

#[test]
fn compound_path_reuses_its_tessellation_and_tracks_edits_to_geometry_paint_and_extent() {
    use pax_runtime_api::PathElement::{Close, Line, Point};
    let ctx = Rc::new(crate::test_support::runtime_context());
    let _graph = ctx.property_graph.enter();
    let point = |x: i64, y: i64| Point(Size::Pixels(x.into()), Size::Pixels(y.into()));
    let mut elements = vec![
        point(-20, 10),
        Line,
        point(60, 10),
        Line,
        point(60, 50),
        Line,
        point(-20, 50),
        Close,
        point(0, 20),
        Line,
        point(0, 40),
        Line,
        point(40, 40),
        Line,
        point(40, 20),
        Close,
    ];
    let path = Path {
        elements: Property::new(elements.clone()),
        fill: Property::new(vec![linear_paint(Color::BLUE).into()]),
        ..Default::default()
    };
    let mut ext = args(Extruder::default(), 0., 100., 100.);
    ext.children = Some(RefCell::new(vec![path_source(path)]));
    let instance = ExtruderInstance::instantiate(ext);
    let mut host = args((), 0., 100., 100.);
    host.component_template = Some(RefCell::new(vec![instance.clone()]));
    let root = ExpandedNode::initialize_root(ComponentInstance::instantiate(host), &ctx);
    root.recurse_update(&ctx);
    ctx.drain_node_effects();
    let owner = &root.children.get()[0];
    let source = &owner.sidecar_children.borrow()[0].clone();
    let pose = || instance.prepare_hit_shape(owner).meshes().unwrap()[0].clone();
    let original = pose();
    assert!(original.depth_at(20., 30.).is_none());
    assert_eq!(original.depth_at(-10., 30.).unwrap(), 100.);
    let assembly = &instance.assemblies.borrow()[&owner.id.to_u32()].clone();
    let gradient = || {
        let bodies = assembly.bodies.borrow();
        let OpaqueMeshPaint::LinearGradient(g) = &bodies[0].section.paint else {
            panic!("expected a gradient")
        };
        g.clone()
    };
    // The path spans [-20,60] in a 100px layout. Its gradient uses the 80px outline.
    assert_eq!(gradient().stops()[1].0, 80.);
    assert_eq!(gradient().axis, [40., 0.]);
    assert_eq!(gradient().origin, [-1.75, -2.]);
    source.with_properties_unwrapped(|p: &mut Path| {
        p.fill.local().get()[0]
            .paint
            .local()
            .set(linear_paint(Color::WHITE));
    });
    assert!(Rc::ptr_eq(&original, &pose()));
    assert_eq!(gradient().stops()[1].1, Color::WHITE);
    let profile = |a, b| {
        owner.with_properties_unwrapped(|p: &mut Extruder| {
            p.profile.local().set(vec![
                ExtrusionStop { t: 0., scale: a },
                ExtrusionStop { t: 1., scale: b },
            ]);
        })
    };
    profile(0.5, 0.5);
    owner.with_properties_unwrapped(|p: &mut Extruder| {
        p.start.local().set(Depth::from(15.));
        p.end.local().set(Depth::from(-30.));
    });
    let scaled = pose();
    assert!(Rc::ptr_eq(original.mesh.topology(), scaled.mesh.topology()));
    // The scale pivot is the leaf center (50,50). The hole and the overflow move with it.
    assert_eq!(scaled.depth_at(20., 40.).unwrap(), 15.);
    assert!(scaled.depth_at(35., 40.).is_none());
    profile(1., 0.5);
    let taper = pose();
    assert!(Rc::ptr_eq(original.mesh.topology(), taper.mesh.topology()));
    assert!(taper.depth_at(33., 37.).is_none());
    // The full-size cap has a hole at (20,34). Its sloping inner wall is the
    // first surface hit, where x = 50 - 50 * scale at scale 0.6.
    assert!((taper.depth_at(20., 34.).unwrap() + 21.).abs() < 1e-4);
    assert_eq!(taper.depth_at(-10., 30.).unwrap(), 15.);
    profile(0., 1.);
    assert!(matches!(instance.prepare_hit_shape(owner), HitShape::Empty));
    profile(1., 1.);
    assert!(pose().depth_at(20., 30.).is_none());
    elements.truncate(8); // Remove the reversed inner contour.
    let edited_from = pose();
    source.with_properties_unwrapped(|p: &mut Path| p.elements.local().set(elements));
    ctx.drain_node_effects();
    let draw = owner.children.get()[0].clone();
    let edited = draw
        .instance_node
        .borrow()
        .resolve_opaque_mesh(&draw)
        .unwrap();
    assert!(Rc::ptr_eq(&edited, &pose()));
    assert_eq!(edited.depth_at(20., 30.).unwrap(), 15.);
    assert!(!Rc::ptr_eq(
        edited.mesh.topology(),
        edited_from.mesh.topology()
    ));
    source.with_properties_unwrapped(|p: &mut Path| p.elements.local().set(Vec::new()));
    assert!(matches!(instance.prepare_hit_shape(owner), HitShape::Empty));
    root.recurse_unmount(&ctx);
}

#[test]
fn over_budget_profile_retires_the_body_and_recovers_with_fewer_stops() {
    use pax_runtime_api::PathElement::{Close, Line, Point};
    let ctx = Rc::new(crate::test_support::runtime_context());
    let _graph = ctx.property_graph.enter();
    let point = |x: i64, y: i64| Point(Size::Pixels(x.into()), Size::Pixels(y.into()));
    let mut elements = Vec::new();
    // At 16 stops these 1,089 disjoint squares exceed the vertex budget.
    for row in 0..33 {
        for col in 0..33 {
            let (x, y) = (3 * col, 3 * row);
            elements.extend([
                point(x, y),
                Line,
                point(x + 1, y),
                Line,
                point(x + 1, y + 1),
                Line,
                point(x, y + 1),
                Close,
            ]);
        }
    }
    let path = Path {
        elements: Property::new(elements),
        fill: Property::new(vec![Color::RED.into()]),
        ..Default::default()
    };
    let mut ext = args(Extruder::default(), 0., 100., 100.);
    ext.children = Some(RefCell::new(vec![crate::PathInstance::instantiate(args(
        path, 0., 100., 100.,
    ))]));
    let instance = ExtruderInstance::instantiate(ext);
    let mut host = args((), 0., 100., 100.);
    host.component_template = Some(RefCell::new(vec![instance.clone()]));
    let root = ExpandedNode::initialize_root(ComponentInstance::instantiate(host), &ctx);
    root.recurse_update(&ctx);
    ctx.drain_node_effects();
    let owner = &root.children.get()[0];
    let assembly = instance.assemblies.borrow()[&owner.id.to_u32()].clone();
    let set_stops = |count| {
        owner.with_properties_unwrapped(|p: &mut Extruder| {
            p.profile.local().set(
                (0..count)
                    .map(|i| ExtrusionStop {
                        t: f64::from(i) / f64::from(count - 1),
                        scale: 1.,
                    })
                    .collect(),
            );
        })
    };
    let original = match &assembly.bodies.borrow()[0].section.kind {
        SectionKind::Path(path) => Rc::downgrade(path),
        _ => panic!("expected path"),
    };
    set_stops(16);
    assert!(matches!(instance.prepare_hit_shape(owner), HitShape::Empty));
    ctx.drain_node_effects();
    assert!(owner.children.get().is_empty());
    assert!(assembly.diagnostic.get().unwrap().contains("262,144"));
    let retained = original
        .upgrade()
        .expect("retain the cap while over budget");
    set_stops(2);
    ctx.drain_node_effects();
    assert!(assembly.diagnostic.get().is_none());
    let children = owner.children.get();
    let body = &children[0];
    let pose = body
        .instance_node
        .borrow()
        .resolve_opaque_mesh(body)
        .unwrap();
    assert!(pose.depth_at(0.5, 0.5).is_some());
    assert!(pose.depth_at(2.5, 0.5).is_none());
    assert!(Rc::ptr_eq(
        &pose,
        &instance.prepare_hit_shape(owner).meshes().unwrap()[0]
    ));
    assert!(
        matches!(&assembly.bodies.borrow()[0].section.kind, SectionKind::Path(path) if Rc::ptr_eq(path, &retained))
    );
    root.recurse_unmount(&ctx);
}
