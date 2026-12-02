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
