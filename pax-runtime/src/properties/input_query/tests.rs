use super::*;
use crate::{
    BaseInstance, CommonPropertiesInit, ComponentInstance, InstanceFlags, InstanceNode,
    InstantiationArgs, PaxEngine, PropertiesInit, PropertiesScopeInit,
};
use kurbo::Rect;
use pax_runtime_api::{Layer, Platform, Size, OS};

fn args(children: Vec<Rc<dyn InstanceNode>>) -> InstantiationArgs {
    InstantiationArgs {
        prototypical_common_properties: CommonPropertiesInit::Default,
        prototypical_properties: PropertiesInit::Factory(Box::new(|_, node| {
            node.is_none().then(|| {
                Rc::new(RefCell::new(pax_runtime_api::pax_value::PaxAny::Builtin(
                    Default::default(),
                )))
            })
        })),
        handler_registry: None,
        children: Some(RefCell::new(children)),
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

struct HitNode {
    base: BaseInstance,
    bounded: bool,
    clip: bool,
    overlay: bool,
    scroll: bool,
    scroll_y: LocalProperty<f64>,
    tests: Rc<Cell<u64>>,
    shape: RefCell<Option<Rect>>,
}
impl HitNode {
    fn new(
        children: Vec<Rc<dyn InstanceNode>>,
        bounded: bool,
        clip: bool,
        shape: Option<Rect>,
        tests: Rc<Cell<u64>>,
    ) -> Rc<Self> {
        Self::with_flags(
            children,
            bounded,
            clip,
            shape,
            tests,
            Layer::DontCare,
            false,
        )
    }
    fn with_flags(
        children: Vec<Rc<dyn InstanceNode>>,
        bounded: bool,
        clip: bool,
        shape: Option<Rect>,
        tests: Rc<Cell<u64>>,
        layer: Layer,
        invisible_to_raycasting: bool,
    ) -> Rc<Self> {
        let scroll_y = LocalProperty::new(0.0);
        let offset = scroll_y.clone();
        let mut arguments = args(children);
        arguments.properties_scope = PropertiesScopeInit::Factory(Box::new(move |_| {
            std::collections::HashMap::from([(
                "scroll_y".into(),
                pax_runtime_api::Variable::new_from_typed_property(offset.clone()),
            )])
        }));
        Rc::new(Self {
            base: BaseInstance::new(
                arguments,
                InstanceFlags {
                    layer,
                    invisible_to_slot: false,
                    invisible_to_raycasting,
                    is_component: false,
                    is_slot: false,
                },
            ),
            bounded,
            clip,
            overlay: false,
            scroll: false,
            scroll_y,
            tests,
            shape: RefCell::new(shape),
        })
    }
}
impl InstanceNode for HitNode {
    fn instantiate(_: InstantiationArgs) -> Rc<Self> {
        unreachable!()
    }
    fn base(&self) -> &BaseInstance {
        &self.base
    }
    fn geometry_is_scroller_local(&self) -> bool {
        true
    }
    fn resolve_debug(
        &self,
        f: &mut std::fmt::Formatter,
        _: Option<&ExpandedNode>,
    ) -> std::fmt::Result {
        f.debug_struct("HitNode").finish()
    }
    fn is_overlay(&self) -> bool {
        self.overlay
    }
    fn clips_content(&self, _: &ExpandedNode) -> bool {
        self.clip
    }
    fn accepts_transferred_children(&self) -> bool {
        true
    }
    fn scrolls_content(&self, _: &ExpandedNode) -> bool {
        self.scroll
    }
    fn resolve_scroll_offset(&self, _: &ExpandedNode) -> Option<(f64, f64)> {
        self.scroll.then(|| (0., self.scroll_y.get()))
    }
    fn property_requires_input_recompute(&self, name: &str) -> bool {
        self.scroll && name == "scroll_y"
    }
    fn property_requires_clip_recompute(&self, _: &str) -> bool {
        false
    }
    fn resolve_local_clip_path(&self, node: &ExpandedNode) -> Option<kurbo::BezPath> {
        use kurbo::Shape;
        let (w, h) = node.layout_bounds.get();
        self.clip.then(|| Rect::new(0., 0., w, h).to_path(0.1))
    }

    fn prepare_hit_shape(&self, node: &ExpandedNode) -> pax_runtime_api::HitShape {
        self.tests.set(self.tests.get() + 1);
        let (w, h) = node.presentation_transform_and_bounds.get().bounds;
        let mut rect = self.shape.borrow().unwrap_or(Rect::new(0., 0., w, h));
        if !self.bounded {
            rect.x0 = f64::NEG_INFINITY;
        }
        pax_runtime_api::HitShape::Rect(rect)
    }
}

fn fixture(children: Vec<Rc<dyn InstanceNode>>) -> (PaxEngine, Rc<ExpandedNode>) {
    let mut engine = crate::test_support::empty_engine(
        (800., 600.),
        Platform::Web,
        OS::Mac,
        Box::new(|| 0),
        Default::default(),
    );
    let mut root_args = args(vec![]);
    root_args.component_template = Some(RefCell::new(children));
    let root = engine.mount_root_component(ComponentInstance::instantiate(root_args));
    engine.tick();
    (engine, root)
}
fn place(node: &ExpandedNode, x: f64, y: f64, w: f64, h: f64) {
    let props = node.get_common_properties().borrow().clone();
    props.x.set(Some(Size::Pixels(x.into())));
    props.y.set(Some(Size::Pixels(y.into())));
    props.width.set(Some(Size::Pixels(w.into())));
    props.height.set(Some(Size::Pixels(h.into())));
}
fn query(
    ctx: &RuntimeContext,
    root: Option<Rc<ExpandedNode>>,
    point: (f64, f64),
    invisible: bool,
) -> Vec<ExpandedNodeIdentifier> {
    ctx.get_elements_beneath_ray(
        root,
        Point2::new(point.0, point.1),
        false,
        vec![],
        invisible,
    )
    .iter()
    .map(|node| node.id)
    .collect()
}
fn oracle(
    ctx: &RuntimeContext,
    root: Option<Rc<ExpandedNode>>,
    point: (f64, f64),
    invisible: bool,
) -> Vec<ExpandedNodeIdentifier> {
    assert!(!ctx.input_query_unindexed.replace(true));
    let result = query(ctx, root, point, invisible);
    ctx.input_query_unindexed.set(false);
    result
}

fn native_scroll(ctx: &RuntimeContext, node: &ExpandedNode, y: f64) {
    ctx.set_scroller_surface_state(
        node.id.to_u32(),
        crate::ScrollerSurfaceState {
            viewport_width: 600.,
            viewport_height: 500.,
            content_width: 1200.,
            content_height: 200_000.,
            scroll_y: y,
            presentation_scroll_y: y,
            clip_content: true,
            ..Default::default()
        },
    );
}

#[cfg(panic = "unwind")]
#[test]
fn interrupted_retirement_plan_does_not_lose_the_only_removal() {
    use crate::properties::input_capture::InputPublisher;

    let mut host = HitNode::new(vec![], true, true, None, Default::default());
    Rc::get_mut(&mut host).unwrap().scroll = true;
    let fixed = HitNode::new(vec![], true, false, None, Default::default());
    let (mut engine, root) = fixture(vec![host, fixed]);
    let ctx = engine.runtime_context.clone();
    let children = root.children.get();
    let host = &children[0];
    place(host, 0., 0., 400., 400.);
    native_scroll(&ctx, host, 20.);
    engine.tick();
    let mut publisher = InputPublisher::default();
    let before = publisher.capture(&ctx).unwrap();
    assert_eq!(before.scroll_hosts().count(), 1);

    let attached = root.attach_children(children[1..].to_vec(), &ctx, &root.parent_frame);
    root.children.set(attached);
    assert!(ctx.get_expanded_node_by_eid(host.id).is_none());
    ctx.remove_scroller_surface_state(host.id.to_u32());
    engine.tick();
    ctx.prepare_scene_geometry();
    assert!(ctx.can_present_settled_surfaces());

    // Interrupt the branch walk after it consumes the only removal notification.
    // This borrow never changes the tree or emits another invalidation.
    let held = root.exiting_children.borrow_mut();
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = publisher.capture(&ctx);
    }));
    drop(held);
    assert!(failed.is_err());

    let retried = publisher.capture(&ctx).unwrap();
    let fresh = InputPublisher::default().capture(&ctx).unwrap();
    assert_eq!(before.scroll_hosts().count(), 1);
    assert_eq!(fresh.scroll_hosts().count(), 0);
    assert_eq!(retried.scroll_hosts().count(), 0);
    assert_eq!(retried.node_count(), fresh.node_count());
}

#[test]
fn displayed_scroller_retirement_and_reentry_preserve_unaffected_input() {
    use crate::properties::input_capture::{CapturedInputView, InputPublisher};
    #[derive(Clone, Copy, PartialEq)]
    enum Change {
        Retire,
        Remount,
        KnownBefore,
        KnownAfter,
        Unknown,
        StillMounted,
    }
    use Change::*;

    for change in [
        Retire,
        Remount,
        KnownBefore,
        KnownAfter,
        Unknown,
        StillMounted,
    ] {
        let leaf = HitNode::new(vec![], true, false, None, Default::default());
        let mut host = HitNode::new(vec![leaf], true, true, None, Default::default());
        Rc::get_mut(&mut host).unwrap().scroll = true;
        let reads = Rc::new(Cell::new(0));
        let fixed = HitNode::new(vec![], true, false, None, reads.clone());
        let shape = HitNode::new(vec![], true, false, None, Default::default());
        let (mut engine, root) = fixture(vec![host, fixed, shape.clone()]);
        let ctx = engine.runtime_context.clone();
        let children = root.children.get();
        let (host, fixed, edited) = (&children[0], &children[1], &children[2]);
        place(fixed, 450., 100., 40., 40.);
        place(edited, 550., 100., 40., 40.);
        let layout = |offset| {
            place(host, 0., 0., 400., 400.);
            let child = host.children.get()[0].clone();
            place(&child, 20., 120., 40., 40.);
            native_scroll(&ctx, host, offset);
            child.id.to_u32()
        };
        let hits = |v: &CapturedInputView, x, y| {
            v.hit_targets((x, y).into(), &HashMap::new(), false)
                .unwrap()
        };
        let ids = |v: &CapturedInputView, x, y| {
            hits(v, x, y)
                .into_iter()
                .map(|h| (h.identity.id, h.identity.mount_epoch))
                .collect::<Vec<_>>()
        };
        let mut publisher = InputPublisher::default();
        let mut leaf_id = layout(80.);
        engine.tick();
        let front = publisher.capture(&ctx).unwrap();
        let before = hits(&front, 30., 50.);
        assert!(before.iter().any(|h| h.identity.id == leaf_id));
        let old = *before
            .iter()
            .find(|h| h.identity.id == host.id.to_u32())
            .unwrap();
        assert!(front.resolve_target(&ctx, old).is_some());
        assert!(ids(&front, 570., 120.).contains(&(edited.id.to_u32(), 1)));
        reads.set(0);
        let attach = |nodes| {
            let next = root.attach_children(nodes, &ctx, &root.parent_frame);
            root.children.set(next);
        };
        if change != StillMounted {
            attach(children[1..].to_vec());
            assert!(ctx.get_expanded_node_by_eid(host.id).is_none());
        }
        if change == Unknown {
            ctx.mark_occlusion_dirty();
        }
        if change == KnownBefore {
            ctx.invalidate_input_topology(Some(edited.id.to_u32()));
        }
        ctx.remove_scroller_surface_state(host.id.to_u32());
        if change == KnownAfter {
            ctx.invalidate_input_topology(Some(edited.id.to_u32()));
        }
        if change == Remount {
            // The same ID and pointer return before the next capture.
            attach(children.clone());
            leaf_id = layout(0.);
        }
        *shape.shape.borrow_mut() = Some(Rect::new(0., 0., 5., 5.));
        ctx.mark_node_input_dirty(edited.id.to_u32());
        engine.tick();
        let next = publisher.capture(&ctx).unwrap();
        assert_eq!(publisher.branch_captures(), usize::from(change == Retire));
        assert_eq!(front.scroll_hosts().count(), 1);
        let retained = matches!(change, Retire | Remount | KnownBefore | KnownAfter);
        assert_eq!(next.shares_record(&front, fixed.id), retained);
        assert_eq!(reads.get(), u64::from(!retained));
        assert_eq!(hits(&front, 30., 50.), before);
        assert_eq!(
            front.resolve_target(&ctx, old).is_some(),
            change == StillMounted
        );
        let live = matches!(change, Remount | StillMounted);
        assert_eq!(next.scroll_hosts().count(), usize::from(live));
        assert_eq!(ids(&next, 30., 130.).iter().any(|h| h.0 == leaf_id), live);
        assert!(!ids(&next, 570., 120.).contains(&(edited.id.to_u32(), 1)));

        let reference = InputPublisher::default().capture(&ctx).unwrap();
        let stale = HashMap::from([(old.identity, (0., 80.))]);
        assert_eq!(next.node_count(), reference.node_count());
        assert_eq!(next.payload_bytes(), reference.payload_bytes());
        for (x, y) in [(30., 50.), (30., 130.), (470., 120.), (570., 120.)] {
            assert_eq!(ids(&next, x, y), ids(&reference, x, y));
            assert_eq!(
                next.hit_targets((x, y).into(), &stale, false).unwrap(),
                hits(&next, x, y)
            );
        }
    }
}

#[test]
fn displayed_scroller_on_a_surviving_lexical_route_needs_rediscovery() {
    use crate::properties::input_capture::InputPublisher;

    let leaf = HitNode::new(vec![], true, false, None, Default::default());
    let mut host = HitNode::new(vec![leaf], true, true, None, Default::default());
    Rc::get_mut(&mut host).unwrap().scroll = true;
    let group = HitNode::new(vec![], true, false, None, Default::default());
    let (mut engine, root) = fixture(vec![host, group]);
    let ctx = engine.runtime_context.clone();
    let children = root.children.get();
    let (host, group) = (&children[0], &children[1]);
    let leaf = host.children.get()[0].clone();
    place(host, 0., 0., 400., 400.);
    place(group, 0., 0., 400., 400.);
    place(&leaf, 20., 120., 40., 40.);
    native_scroll(&ctx, host, 80.);

    // A different presentation parent still leaves a route through the host.
    group
        .children
        .set(group.attach_children(vec![leaf.clone()], &ctx, &group.parent_frame));
    host.children.set(vec![]);
    engine.tick();
    let mut publisher = InputPublisher::default();
    let moved = publisher.capture(&ctx).unwrap();
    assert!(moved.scroll_hosts().any(|key| key.id == host.id.to_u32()));

    root.children
        .set(root.attach_children(vec![group.clone()], &ctx, &root.parent_frame));
    ctx.remove_scroller_surface_state(host.id.to_u32());
    engine.tick();
    assert!(ctx.get_expanded_node_by_eid(host.id).is_none());
    assert_eq!(leaf.template_parent.upgrade().unwrap().id, host.id);
    let next = publisher.capture(&ctx).unwrap();
    assert_eq!(publisher.branch_captures(), 0);
    let fresh = InputPublisher::default().capture(&ctx).unwrap();
    for view in [&next, &fresh] {
        let _scope = view
            .enter(&ctx, &HashMap::from([(host.id.to_u32(), (0., 80.))]))
            .unwrap();
        assert_eq!(ctx.captured_input_descendant(&leaf, group.id), Some(true));
        assert_eq!(ctx.captured_input_descendant(&leaf, host.id), Some(false));
        assert_eq!(ctx.captured_scroller_ancestor(&leaf), Some(true));
        assert!(!ctx.accepts_displayed_input(host));
        for (y, expected) in [(50., false), (130., true)] {
            let hits = query(&ctx, None, (30., y), false);
            assert_eq!(hits.contains(&leaf.id), expected);
            assert!(!hits.contains(&host.id));
        }
    }
}

#[test]
fn delegated_page_keeps_the_host_clip_and_fixed_siblings_in_viewport_space() {
    use crate::properties::input_capture::InputPublisher;

    let calls = Rc::new(Cell::new(0));
    let leaf = HitNode::new(vec![], true, false, None, calls.clone());
    let mut host = HitNode::new(vec![leaf], true, true, None, calls.clone());
    Rc::get_mut(&mut host).unwrap().scroll = true;
    let fixed = HitNode::new(vec![], true, false, None, calls);
    let (mut engine, root) = fixture(vec![host, fixed]);
    let host = root.children.get()[0].clone();
    let fixed = root.children.get()[1].clone();
    let content = host.children.get()[0].clone();
    place(&host, 0., 0., 400., 500.);
    place(&content, 70., 4140., 120., 60.);
    place(&fixed, 10., 10., 60., 60.);
    let ctx = engine.runtime_context.clone();
    ctx.set_root_scroller_id(Some(host.id.to_u32()));
    let mut publisher = InputPublisher::default();
    let mut scroll_to = |y| {
        ctx.set_visual_viewport_state(crate::VisualViewportState {
            width: 400.,
            height: 500.,
            page_scroll_x: 35.,
            page_scroll_y: y,
            ..Default::default()
        });
        native_scroll(&ctx, &host, y);
        engine.tick();
        publisher.capture(&ctx).unwrap()
    };
    let mut held = scroll_to(4000.);
    for y in [3900., 4000.] {
        let current = scroll_to(y);
        assert!(current.shares_record(&held, content.id));
        assert!(current.shares_record(&held, fixed.id));
        let fresh = InputPublisher::default().capture(&ctx).unwrap();
        let observed = HashMap::from([(host.id.to_u32(), (35., y))]);
        assert!(current.matches_displayed_scroll(&held, &ctx, host.id.to_u32(), &observed));
        for point in [(50., 155.), (50., 255.), (20., 20.), (50., 4155.)] {
            let hits = oracle(&ctx, None, point, false);
            assert_eq!(query(&ctx, None, point, false), hits);
            assert_eq!(hits.contains(&content.id), point.1 == 4155. - y);
            assert_eq!(hits.contains(&fixed.id), point.1 == 20.);
            for view in [&held, &current, &fresh] {
                let _scope = view.enter(&ctx, &observed).unwrap();
                assert_eq!(query(&ctx, None, point, false), hits);
            }
        }
        held = current;
    }
    let p = kurbo::Point::new(50., 155.);
    assert_eq!(
        ctx.point_in_input_presentation(&content, p),
        kurbo::Point::new(85., 4155.)
    );
    assert_eq!(ctx.point_in_input_presentation(&host, p), p);
    assert_eq!(ctx.point_in_input_presentation(&fixed, p), p);
    let local = content
        .get_node_context(&ctx)
        .local_point(Point2::new(p.x, p.y));
    assert!((local.x - 15. / 120.).abs() < 1e-8);
    assert!((local.y - 15. / 60.).abs() < 1e-8);

    // A scroll and a real edit can land in the same tick. Both snapshots
    // follow the browser, but only the new one should see the moved child.
    place(&content, 240., 4140., 120., 60.);
    let moved = scroll_to(3900.);
    assert!(!moved.shares_record(&held, content.id));
    assert!(moved.shares_record(&held, fixed.id));
    let observed = HashMap::from([(host.id.to_u32(), (35., 3900.))]);
    assert!(!moved.matches_displayed_scroll(&held, &ctx, host.id.to_u32(), &observed));
    for x in [50., 220.] {
        let point = (x, 255.);
        let hits = oracle(&ctx, None, point, false);
        assert_eq!(hits.contains(&content.id), x == 220.);
        {
            let _scope = moved.enter(&ctx, &observed).unwrap();
            assert_eq!(query(&ctx, None, point, false), hits);
        }
        let _scope = held.enter(&ctx, &observed).unwrap();
        assert_eq!(
            query(&ctx, None, point, false).contains(&content.id),
            x == 50.
        );
    }
}

#[test]
fn displayed_scroll_equivalence_requires_one_live_override_and_unchanged_geometry() {
    let calls = Rc::new(Cell::new(0));
    let content = HitNode::new(vec![], true, false, None, calls.clone());
    let mut instance = HitNode::new(vec![content], true, true, None, calls);
    Rc::get_mut(&mut instance).unwrap().scroll = true;
    let (mut engine, root) = fixture(vec![instance.clone()]);
    let host = root.children.get()[0].clone();
    let content = host.children.get()[0].clone();
    let id = host.id.to_u32();
    place(&host, 0., 0., 400., 500.);
    place(&content, 20., 120., 50., 30.);
    let ctx = engine.runtime_context.clone();
    ctx.set_root_scroller_id(Some(id));
    let mut publisher =
        crate::properties::input_capture::InputPublisher::for_page_publication(true);
    let mut sample = |y| {
        native_scroll(&ctx, &host, y);
        engine.tick();
        ctx.mark_node_input_dirty(id);
        ctx.mark_node_input_dirty(content.id.to_u32());
        publisher.capture(&ctx).unwrap()
    };
    let front = sample(0.);
    let middle = sample(40.);
    let current = sample(80.);
    let observed = HashMap::from([(id, (0., 80.))]);
    assert!(!front.shares_record(&current, host.id));
    assert!(!front.shares_record(&current, content.id));
    for previous in [&front, &middle] {
        assert!(current.matches_displayed_scroll(previous, &ctx, id, &observed));
        let _scope = previous.enter(&ctx, &observed).unwrap();
        assert!(query(&ctx, None, (30., 50.), false).contains(&content.id));
    }
    for offsets in [HashMap::new(), HashMap::from([(id, (0., f64::NAN))])] {
        assert!(!current.matches_displayed_scroll(&front, &ctx, id, &offsets));
    }
    {
        let _scope = front.enter(&ctx, &HashMap::new()).unwrap();
        assert!(!query(&ctx, None, (30., 50.), false).contains(&content.id));
    }
    *instance.shape.borrow_mut() = Some(Rect::new(0., 0., 20., 20.));
    let clipped = sample(100.);
    assert!(!clipped.matches_displayed_scroll(&front, &ctx, id, &observed));
    assert!(clipped.matches_displayed_scroll(&clipped, &ctx, id, &observed));
    host.clone().recurse_unmount(&ctx);
    assert!(!clipped.matches_displayed_scroll(&clipped, &ctx, id, &observed));
}

#[test]
fn retiring_a_nested_scroller_keeps_the_page_but_not_its_old_input_basis() {
    use crate::properties::input_capture::InputPublisher;

    let mut rail = HitNode::new(vec![], true, true, None, Default::default());
    Rc::get_mut(&mut rail).unwrap().scroll = true;
    let target = HitNode::new(vec![], true, false, None, Default::default());
    let mut page = HitNode::new(vec![rail, target], true, true, None, Default::default());
    Rc::get_mut(&mut page).unwrap().scroll = true;
    let (mut engine, root) = fixture(vec![page]);
    let ctx = engine.runtime_context.clone();
    let page = root.children.get()[0].clone();
    let rail = page.children.get()[0].clone();
    let target = page.children.get()[1].clone();
    let id = page.id.to_u32();
    place(&page, 0., 0., 400., 500.);
    place(&rail, 0., 0., 400., 200.);
    place(&target, 20., 120., 40., 40.);
    ctx.set_root_scroller_id(Some(id));
    native_scroll(&ctx, &page, 0.);
    native_scroll(&ctx, &rail, 20.);
    engine.tick();
    let mut publisher = InputPublisher::for_page_publication(true);
    let before = publisher.capture(&ctx).unwrap();

    let attached = page.attach_children(vec![target.clone()], &ctx, &page.parent_frame);
    page.children.set(attached);
    ctx.remove_scroller_surface_state(rail.id.to_u32());
    place(&target, 100., 120., 40., 40.);
    engine.tick();
    let next = publisher.capture(&ctx).unwrap();
    assert_eq!(publisher.branch_captures(), 1);
    assert_eq!(before.scroll_hosts().count(), 2);
    assert!(next.scroll_hosts().map(|host| host.id).eq([id]));

    let observed = HashMap::from([(id, (0., 80.)), (rail.id.to_u32(), (0., 200.))]);
    assert!(next.matches_displayed_scroll(&next, &ctx, id, &observed));
    assert!(!next.matches_displayed_scroll(&before, &ctx, id, &observed));
    let fresh = InputPublisher::default().capture(&ctx).unwrap();
    for view in [next, fresh] {
        let _scope = view.enter(&ctx, &observed).unwrap();
        assert!(!query(&ctx, None, (30., 50.), false).contains(&target.id));
        assert!(query(&ctx, None, (110., 50.), false).contains(&target.id));
    }
}

#[test]
fn retiring_sibling_scrollers_rediscovers_both_routes() {
    use crate::properties::input_capture::{CapturedInputView, InputPublisher};

    let scroller = |children: Vec<Rc<dyn InstanceNode>>| {
        let mut node = HitNode::new(children, true, true, None, Default::default());
        Rc::get_mut(&mut node).unwrap().scroll = true;
        node
    };
    let target = HitNode::new(vec![], true, false, None, Default::default());
    let page = scroller(vec![scroller(vec![]), scroller(vec![]), target]);
    let (mut engine, root) = fixture(vec![page]);
    let ctx = engine.runtime_context.clone();
    let page = root.children.get()[0].clone();
    let children = page.children.get();
    let (rails, target) = (&children[..2], &children[2]);
    let id = page.id.to_u32();
    place(&page, 0., 0., 400., 500.);
    ctx.set_root_scroller_id(Some(id));
    native_scroll(&ctx, &page, 0.);
    for (rail, x) in rails.iter().zip([0., 200.]) {
        place(rail, x, 0., 200., 200.);
        native_scroll(&ctx, rail, 20.);
    }
    place(target, 0., 120., 400., 40.);
    engine.tick();
    let mut publisher = InputPublisher::for_page_publication(true);
    let before = publisher.capture(&ctx).unwrap();

    let attached = page.attach_children(vec![target.clone()], &ctx, &page.parent_frame);
    page.children.set(attached);
    let mut observed = HashMap::from([(id, (0., 80.))]);
    for rail in rails {
        assert!(ctx.get_expanded_node_by_eid(rail.id).is_none());
        ctx.remove_scroller_surface_state(rail.id.to_u32());
        observed.insert(rail.id.to_u32(), (0., 200.));
    }
    engine.tick();
    let next = publisher.capture(&ctx).unwrap();
    assert_eq!(publisher.branch_captures(), 0);
    assert!(next.shares_record(&before, target.id));
    assert_eq!(before.scroll_hosts().count(), 3);
    assert!(next.scroll_hosts().map(|host| host.id).eq([id]));
    assert!(!next.matches_displayed_scroll(&before, &ctx, id, &observed));

    let hits = |view: &Rc<CapturedInputView>| {
        let _scope = view.enter(&ctx, &observed).unwrap();
        [30., 230.].map(|x| query(&ctx, None, (x, 50.), false))
    };
    let actual = hits(&next);
    let fresh = InputPublisher::default().capture(&ctx).unwrap();
    assert_eq!(actual, hits(&fresh));
    assert!(actual.iter().all(|ids| ids.contains(&target.id)));
}

#[test]
fn displayed_scroll_accepts_only_inert_canvas_leaf_edits() {
    for (invisible, clip, compatible) in [
        (true, false, true),
        (false, false, false),
        (true, true, false),
    ] {
        let leaf = HitNode::with_flags(
            vec![],
            true,
            clip,
            None,
            Default::default(),
            Layer::Canvas,
            invisible,
        );
        let shown = LocalProperty::new(false);
        let mut host = HitNode::with_flags(
            vec![
                HitNode::new(vec![], true, false, None, Default::default()),
                conditional_hit_node(shown.clone(), leaf),
            ],
            true,
            true,
            None,
            Default::default(),
            Layer::DontCare,
            true,
        );
        Rc::get_mut(&mut host).unwrap().scroll = true;
        let (mut engine, root) = fixture(vec![host]);
        let host = root.children.get()[0].clone();
        let target = host.children.get()[0].clone();
        place(&host, 0., 0., 400., 500.);
        place(&target, 20., 120., 50., 30.);
        let id = host.id.to_u32();
        let ctx = engine.runtime_context.clone();
        ctx.set_root_scroller_id(Some(id));
        let observed = HashMap::from([(id, (0., 80.))]);
        let mut publisher =
            crate::properties::input_capture::InputPublisher::for_page_publication(true);
        let mut capture = |value| {
            shown.set(value);
            engine.tick();
            let height = if value { 720. } else { 500. };
            host.subtree_layout_hull
                .set(crate::LayoutHull::from_bounds((400., height)));
            engine.tick();
            assert_eq!(host.subtree_layout_hull.get().max_y, height);
            ctx.mark_node_input_dirty(id);
            publisher.capture(&ctx).unwrap()
        };
        let front = capture(false);
        let added = capture(true);
        assert_eq!(added.node_count(), front.node_count() + 1);
        assert_eq!(
            added.matches_displayed_scroll(&front, &ctx, id, &observed),
            compatible
        );
        if compatible {
            for view in [&front, &added] {
                let key = view.scroll_hosts().find(|key| key.id == id).unwrap();
                let offsets = HashMap::from([(key, observed[&id])]);
                let point = kurbo::Point::new(30., 50.);
                let hit = view
                    .hit_targets(point, &offsets, false)
                    .unwrap()
                    .into_iter()
                    .find(|hit| hit.identity.id == target.id.to_u32())
                    .unwrap();
                let local = view.local_point(hit, point, &offsets).unwrap().unwrap();
                assert!((local.x - 0.2).abs() < 1e-8);
                assert!((local.y - 1. / 3.).abs() < 1e-8);
            }
        }
        let removed = capture(false);
        assert_eq!(
            removed.matches_displayed_scroll(&added, &ctx, id, &observed),
            compatible
        );
        assert_eq!(
            removed.matches_displayed_scroll(&front, &ctx, id, &observed),
            compatible
        );
        if compatible {
            // Adding a decoration must not hide an interactive sibling's move.
            // Removing just the decoration cannot restore the original hit map.
            place(&target, 90., 120., 50., 30.);
            ctx.mark_node_input_dirty(target.id.to_u32());
            let moved = capture(true);
            assert!(!moved.matches_displayed_scroll(&front, &ctx, id, &observed));
            let still_moved = capture(false);
            assert!(still_moved.matches_displayed_scroll(&moved, &ctx, id, &observed));
            assert!(!still_moved.matches_displayed_scroll(&front, &ctx, id, &observed));
        }
    }
}

#[test]
fn native_scroll_reuses_descendant_input_bounds_at_both_collection_sizes() {
    for count in [32, 1024] {
        let calls = Rc::new(Cell::new(0));
        let leaves = (0..count)
            .map(|_| HitNode::new(vec![], true, false, None, calls.clone()) as Rc<dyn InstanceNode>)
            .collect();
        let mut host = HitNode::new(leaves, true, true, None, calls);
        Rc::get_mut(&mut host).unwrap().scroll = true;
        let (mut engine, root) = fixture(vec![host]);
        let host = root.children.get()[0].clone();
        let leaves = host.children.get();
        place(&host, 0., 0., 600., 500.);
        for (i, leaf) in leaves.iter().enumerate() {
            place(leaf, 10., i as f64 * 96., 60., 60.);
        }
        native_scroll(&engine.runtime_context, &host, 0.);
        engine.tick();
        query(&engine.runtime_context, None, (20., 20.), false);
        let before = engine.runtime_context.input_query_stats();
        for i in [5, 1, 20, 3, 0] {
            native_scroll(&engine.runtime_context, &host, i as f64 * 96.);
            // The pre-settlement fallback must still observe the new offset.
            let ctx = &engine.runtime_context;
            assert_eq!(
                query(ctx, None, (20., 20.), false),
                oracle(ctx, None, (20., 20.), false)
            );
            engine.tick();
            let ctx = &engine.runtime_context;
            let result = query(ctx, None, (20., 20.), false);
            assert!(result.contains(&leaves[i].id));
            assert_eq!(result, oracle(ctx, None, (20., 20.), false));
            assert_eq!(
                ctx.input_query_stats().bounds_prepared,
                before.bounds_prepared,
                "native scroll should not rebuild {count} descendant footprints"
            );
            assert_eq!(
                ctx.input_query_stats().topology_rebuilds,
                before.topology_rebuilds
            );
        }
    }
}

#[test]
fn nested_rotated_scroll_charts_preserve_clip_escape_and_current_geometry() {
    let calls = Rc::new(Cell::new(0));
    let leaf = HitNode::new(vec![], true, false, None, calls.clone());
    let mut inner = HitNode::new(vec![leaf], true, true, None, calls.clone());
    Rc::get_mut(&mut inner).unwrap().scroll = true;
    let mut outer = HitNode::new(vec![inner], true, true, None, calls);
    Rc::get_mut(&mut outer).unwrap().scroll = true;
    let (mut engine, root) = fixture(vec![outer]);
    let outer = root.children.get()[0].clone();
    let inner = outer.children.get()[0].clone();
    let leaf = inner.children.get()[0].clone();
    place(&outer, 100., 100., 600., 500.);
    place(&inner, 30., 50., 300., 200.);
    place(&leaf, 80., 180., 60., 60.);
    outer
        .get_common_properties()
        .borrow()
        .rotate
        .set(Some(pax_runtime_api::Rotation::Degrees(17.into())));
    inner
        .get_common_properties()
        .borrow()
        .scale_x
        .set(Some(Size::Percent(75.into())));
    native_scroll(&engine.runtime_context, &outer, 0.);
    native_scroll(&engine.runtime_context, &inner, 0.);
    engine.tick();
    query(&engine.runtime_context, None, (20., 20.), false);
    let before = engine.runtime_context.input_query_stats().bounds_prepared;
    for (a, b) in [(30., 70.), (0., 0.), (160., 210.), (10., 90.)] {
        native_scroll(&engine.runtime_context, &outer, a);
        native_scroll(&engine.runtime_context, &inner, b);
        engine.tick();
        let ctx = &engine.runtime_context;
        for x in (0..800).step_by(31) {
            for y in (0..600).step_by(37) {
                let p = (x as f64, y as f64);
                assert_eq!(
                    query(ctx, None, p, false),
                    oracle(ctx, None, p, false),
                    "{a},{b} at {p:?}"
                );
            }
        }
        assert_eq!(ctx.input_query_stats().bounds_prepared, before);
    }
    // Host motion uses the same local chart as scrolling, including rotated
    // ancestors. Compare exact results to uncached world-space preparation.
    for (x, angle) in [(60., -12.), (140., 30.)] {
        outer
            .get_common_properties()
            .borrow()
            .x
            .set(Some(Size::Pixels(x.into())));
        outer
            .get_common_properties()
            .borrow()
            .rotate
            .set(Some(pax_runtime_api::Rotation::Degrees(angle.into())));
        engine.tick();
        let ctx = &engine.runtime_context;
        let before_move = ctx.input_query_stats().bounds_prepared;
        for x in (0..800).step_by(31) {
            for y in (0..600).step_by(37) {
                let point = (x as f64, y as f64);
                assert_eq!(
                    query(ctx, None, point, false),
                    oracle(ctx, None, point, false)
                );
            }
        }
        assert!(ctx.input_query_stats().bounds_prepared - before_move <= 1);
    }
    leaf.get_common_properties()
        .borrow()
        .unclippable
        .set(Some(true));
    place(&leaf, 80., 400., 60., 60.);
    engine.tick();
    let ctx = &engine.runtime_context;
    let world = ctx.presentation_scroll_transform_for_node(&leaf)
        * Affine::from(leaf.presentation_transform_and_bounds.get().transform);
    let p = world * Point::new(20., 20.);
    let result = query(ctx, None, (p.x, p.y), false);
    assert!(result.contains(&leaf.id));
    assert_eq!(result, oracle(ctx, None, (p.x, p.y), false));
    assert!(
        ctx.input_query_stats().bounds_prepared > before,
        "real geometry still invalidates"
    );
}

#[test]
fn input_charts_follow_reparenting_and_scoped_query_roots() {
    let calls = Rc::new(Cell::new(0));
    let leaf = HitNode::new(vec![], true, false, None, calls.clone());
    let mut a = HitNode::new(vec![leaf], true, true, None, calls.clone());
    Rc::get_mut(&mut a).unwrap().scroll = true;
    let mut b = HitNode::new(vec![], true, true, None, calls);
    Rc::get_mut(&mut b).unwrap().scroll = true;
    let (mut engine, root) = fixture(vec![a, b]);
    let a = root.children.get()[0].clone();
    let b = root.children.get()[1].clone();
    let leaf = a.children.get()[0].clone();
    place(&a, 0., 0., 200., 300.);
    place(&b, 300., 0., 200., 300.);
    place(&leaf, 20., 100., 50., 50.);
    native_scroll(&engine.runtime_context, &a, 30.);
    native_scroll(&engine.runtime_context, &b, 60.);
    engine.tick();
    assert!(query(&engine.runtime_context, None, (30., 80.), false).contains(&leaf.id));
    crate::NodeRef::new(&leaf, &engine.runtime_context)
        .move_to_append_child(&crate::NodeRef::new(&b, &engine.runtime_context))
        .unwrap();
    assert!(!query(&engine.runtime_context, None, (30., 80.), false).contains(&leaf.id));
    assert!(query(&engine.runtime_context, None, (330., 50.), false).contains(&leaf.id));
    engine.tick();
    let ctx = &engine.runtime_context;
    for root in [None, Some(b.clone()), Some(leaf.clone()), None] {
        for p in [(30., 80.), (330., 50.), (330., 110.)] {
            assert_eq!(
                query(ctx, root.clone(), p, false),
                oracle(ctx, root.clone(), p, false)
            );
        }
    }
    assert!(query(ctx, None, (330., 50.), false).contains(&leaf.id));
    #[cfg(feature = "3d")]
    {
        let samples = |ctx: &RuntimeContext| {
            (300..400)
                .step_by(2)
                .map(|x| {
                    let point = (x as f64, 51.);
                    let hits = query(ctx, None, point, false);
                    assert_eq!(hits, oracle(ctx, None, point, false));
                    hits.contains(&leaf.id)
                })
                .collect::<Vec<_>>()
        };
        let flat = samples(ctx);
        let tilt = leaf.get_common_properties().borrow().rotate_y.clone();
        tilt.set(Some(pax_runtime_api::Rotation::Degrees(60.into())));
        let tilted = samples(ctx);
        assert_ne!(tilted, flat);
        engine.tick();
        assert_eq!(samples(&engine.runtime_context), tilted);
        tilt.set(None);
        assert_eq!(samples(&engine.runtime_context), flat);
        engine.tick();
        assert_eq!(samples(&engine.runtime_context), flat);
    }
    let ctx = &engine.runtime_context;
    leaf.clone().recurse_unmount(ctx);
    assert!(!query(ctx, None, (330., 50.), false).contains(&leaf.id));
}

#[cfg(feature = "3d")]
#[test]
fn perspective_input_reprojects_on_scroll_and_matches_uncached_queries() {
    use pax_manifest::{
        ExpressionInfo, LiteralBlockDefinition, SettingElement, Token, ValueDefinition,
    };
    let calls = Rc::new(Cell::new(0));
    let leaf = HitNode::new(vec![], true, false, None, calls.clone());
    let mut host = HitNode::new(vec![leaf], true, true, None, calls);
    Rc::get_mut(&mut host).unwrap().scroll = true;
    let mut root_args = args(vec![]);
    root_args.component_template = Some(RefCell::new(vec![host]));
    root_args.component_camera = Some(LiteralBlockDefinition::new(
        [("projection", "CameraMode::Perspective"), ("z", "600px")]
            .into_iter()
            .map(|(key, value)| {
                SettingElement::Setting(
                    Token::new_without_location(key.into()),
                    ValueDefinition::Expression(ExpressionInfo::new(
                        pax_language::parse_pax_expression(value).unwrap(),
                    )),
                )
            })
            .collect(),
    ));
    let mut engine = crate::test_support::empty_engine(
        (800., 600.),
        Platform::Web,
        OS::Mac,
        Box::new(|| 0),
        Default::default(),
    );
    let root = engine.mount_root_component(ComponentInstance::instantiate(root_args));
    engine.tick();
    let host = root.children.get()[0].clone();
    let leaf = host.children.get()[0].clone();
    place(&host, 100., 100., 400., 300.);
    place(&leaf, 50., 100., 120., 120.);
    leaf.get_common_properties()
        .borrow()
        .z
        .set(Some(100.0.into()));
    native_scroll(&engine.runtime_context, &host, 0.);
    let native = leaf.native_placement(&engine.runtime_context);
    engine.tick();
    query(&engine.runtime_context, None, (200., 200.), false);
    let mut before = engine.runtime_context.input_query_stats().bounds_prepared;
    for offset in [30., 60., 0.] {
        native_scroll(&engine.runtime_context, &host, offset);
        engine.tick();
        let ctx = &engine.runtime_context;
        assert_eq!(
            native.get(),
            (None, ctx.native_presentation_matrix_for_node(&leaf)),
            "native scroll compensation at {offset}"
        );
        for x in (50..700).step_by(43) {
            for y in (50..500).step_by(41) {
                let p = (x as f64, y as f64);
                assert_eq!(
                    query(ctx, None, p, false),
                    oracle(ctx, None, p, false),
                    "scroll={offset} at {p:?}"
                );
            }
        }
        let after = ctx.input_query_stats().bounds_prepared;
        assert!(
            after > before,
            "perspective geometry cannot reuse an affine scroll chart"
        );
        before = after;
    }
}

#[test]
fn bounded_layout_only_nodes_scale_by_candidates_and_reuse_preparation() {
    for count in [32, 1024] {
        let tests = Rc::new(Cell::new(0));
        let children = (0..count)
            .map(|_| HitNode::new(vec![], true, false, None, tests.clone()) as Rc<dyn InstanceNode>)
            .collect();
        let (mut engine, root) = fixture(children);
        let nodes = root.children.get();
        for (i, node) in nodes.iter().enumerate() {
            place(node, i as f64 * 512., 0., 64., 64.);
        }
        engine.tick();
        let ctx = &engine.runtime_context;
        let result = query(ctx, None, (20., 20.), false);
        assert_eq!(result, [nodes[0].id]);
        assert_eq!(tests.get(), count, "prepare each shape once");
        let first = ctx.input_query_stats();
        assert_eq!(first.indexed_queries, 1);
        assert_eq!(first.exact_tests, 1, "only the local interactive candidate");
        assert_eq!(query(ctx, None, (21., 22.), false), result);
        let second = ctx.input_query_stats();
        assert_eq!(second.bounds_prepared, first.bounds_prepared);
        assert_eq!(
            tests.get(),
            count,
            "unchanged queries reuse prepared values"
        );
        assert_eq!(second.topology_rebuilds, first.topology_rebuilds);
        assert_eq!(oracle(ctx, None, (20., 20.), false), result);
        nodes[0]
            .get_common_properties()
            .borrow()
            ._raycastable
            .set(Some(false));
        assert!(query(ctx, None, (20., 20.), false).is_empty());
        nodes[0]
            .get_common_properties()
            .borrow()
            ._raycastable
            .set(Some(true));
        place(&nodes[1], 0., 0., 64., 64.);
        assert_eq!(
            query(ctx, None, (20., 20.), false),
            oracle(ctx, None, (20., 20.), false)
        );
        assert!(ctx.input_query_stats().pending_queries > 0);
        engine.tick();
        let ctx = &engine.runtime_context;
        assert_eq!(
            query(ctx, None, (20., 20.), false),
            [nodes[0].id, nodes[1].id]
        );
        assert_eq!(
            ctx.input_query_stats().topology_rebuilds,
            first.topology_rebuilds
        );
    }
}

#[test]
fn unbounded_shapes_use_the_same_index_and_skip_unrelated_exact_tests() {
    let calls = Rc::new(Cell::new(0));
    let unbounded = HitNode::new(
        vec![],
        false,
        false,
        Some(Rect::new(-200., -200., 0., 0.)),
        calls.clone(),
    );
    let known_calls = Rc::new(Cell::new(0));
    let mut children: Vec<Rc<dyn InstanceNode>> = vec![unbounded];
    children.extend((0..128).map(|_| {
        HitNode::new(vec![], true, false, None, known_calls.clone()) as Rc<dyn InstanceNode>
    }));
    let (mut engine, root) = fixture(children);
    let nodes = root.children.get();
    place(&nodes[0], 100., 100., 20., 20.);
    for node in &nodes[1..] {
        place(node, 2000., 2000., 20., 20.);
    }
    engine.tick();
    let ctx = &engine.runtime_context;
    assert_eq!(query(ctx, None, (10., 10.), false), [nodes[0].id]);
    assert_eq!(calls.get(), 1);
    assert_eq!(known_calls.get(), 128);
    assert_eq!(ctx.input_query_stats().indexed_queries, 1);
    assert_eq!(ctx.input_query_stats().exact_tests, 1);
    assert_eq!(ctx.input_query_stats().unknown_tests, 1);
    assert_eq!(
        query(ctx, None, (10., 10.), false),
        oracle(ctx, None, (10., 10.), false)
    );
}

#[test]
fn custom_shape_invalidation_and_unmount_retire_prepared_values() {
    let preparations = Rc::new(Cell::new(0));
    let instance = HitNode::new(
        vec![],
        true,
        false,
        Some(Rect::new(-100., -100., 0., 0.)),
        preparations.clone(),
    );
    let (mut engine, root) = fixture(vec![instance.clone()]);
    let node = root.children.get()[0].clone();
    place(&node, 100., 100., 20., 20.);
    engine.tick();
    let ctx = &engine.runtime_context;
    assert_eq!(query(ctx, None, (10., 10.), false), [node.id]);
    *instance.shape.borrow_mut() = Some(Rect::new(0., 0., 20., 20.));
    ctx.mark_node_input_dirty(node.id.to_u32());
    assert!(query(ctx, None, (10., 10.), false).is_empty());
    assert_eq!(query(ctx, None, (110., 110.), false), [node.id]);
    assert_eq!(preparations.get(), 2);
    node.clone().recurse_unmount(ctx);
    assert!(!ctx
        .scene_geometry
        .borrow()
        .input
        .records
        .contains_key(&node.id.to_u32()));
}

#[test]
fn indexed_clip_escape_subtree_scope_and_exit_policy_match_traversal() {
    let calls = Rc::new(Cell::new(0));
    let child = HitNode::new(vec![], true, false, None, calls.clone());
    let parent = HitNode::new(vec![child], true, true, None, calls.clone());
    let (mut engine, root) = fixture(vec![parent]);
    let parent = root.children.get()[0].clone();
    let child = parent.children.get()[0].clone();
    place(&parent, 0., 0., 80., 80.);
    place(&child, 100., 0., 50., 50.);
    engine.tick();
    let ctx = &engine.runtime_context;
    assert!(query(ctx, None, (120., 20.), false).is_empty());
    assert_eq!(
        query(ctx, Some(child.clone()), (120., 20.), false),
        [child.id]
    );
    child
        .get_common_properties()
        .borrow()
        .unclippable
        .set(Some(true));
    engine.tick();
    let ctx = &engine.runtime_context;
    for point in [
        (20., 20.),
        (80., 20.),
        (100., 20.),
        (120., 20.),
        (150., 20.),
    ] {
        for invisible in [false, true] {
            assert_eq!(
                query(ctx, None, point, invisible),
                oracle(ctx, None, point, invisible)
            );
        }
    }
    child.transition_phase.set(TRANSITION_PHASE_EXIT);
    assert!(query(ctx, None, (120., 20.), false).is_empty());
    assert!(query(ctx, None, (120., 20.), true).contains(&child.id));
}

#[test]
fn presentation_lineages_and_clip_shapes_share_work_and_observe_native_scroll_immediately() {
    let calls = Rc::new(Cell::new(0));
    let leaves = (0..64)
        .map(|_| HitNode::new(vec![], true, false, None, calls.clone()) as Rc<dyn InstanceNode>)
        .collect();
    let mut inner = HitNode::new(leaves, true, true, None, calls.clone());
    Rc::get_mut(&mut inner).unwrap().scroll = true;
    let mut outer = HitNode::new(vec![inner], true, true, None, calls);
    Rc::get_mut(&mut outer).unwrap().scroll = true;
    let (mut engine, root) = fixture(vec![outer]);
    let outer = root.children.get()[0].clone();
    let inner = outer.children.get()[0].clone();
    let leaves = inner.children.get();
    place(&outer, 0., 0., 600., 500.);
    place(&inner, 0., 0., 500., 400.);
    for leaf in &leaves {
        place(leaf, 50., 70., 20., 20.);
    }
    engine.tick();
    let ctx = &engine.runtime_context;
    let read_all = || {
        for leaf in &leaves {
            ctx.presented_projection_for_node(leaf);
            ctx.presentation_scroll_transform_for_node(leaf);
            ctx.presented_clip_path(&inner);
        }
        ctx.occlusion_stats()
    };
    let first = read_all();
    let clip = inner.local_clip_geometry.get().0.unwrap();
    outer
        .get_common_properties()
        .borrow()
        .opacity
        .set(Some(0.4.into()));
    let painted = read_all();
    assert_eq!(
        first.scroll_lineage_preparations,
        painted.scroll_lineage_preparations
    );
    assert_eq!(
        first.clip_geometry_preparations,
        painted.clip_geometry_preparations
    );
    assert_eq!(
        first.projection_preparations,
        painted.projection_preparations
    );
    assert!(Rc::ptr_eq(
        &clip,
        &inner.local_clip_geometry.get().0.unwrap()
    ));
    ctx.set_scroller_surface_state(
        outer.id.to_u32(),
        crate::ScrollerSurfaceState {
            viewport_width: 600.,
            viewport_height: 500.,
            content_width: 1000.,
            content_height: 1000.,
            scroll_y: 30.,
            presentation_scroll_y: 30.,
            clip_content: true,
            ..Default::default()
        },
    );
    let scrolled = read_all();
    assert_eq!(
        scrolled.scroll_lineage_preparations - painted.scroll_lineage_preparations,
        2,
        "compose the two scrollers once, not once per leaf"
    );
    assert_eq!(
        scrolled.clip_geometry_preparations,
        painted.clip_geometry_preparations
    );
    assert_eq!(
        ctx.presentation_scroll_transform_for_node(&leaves[0]) * Point::ZERO,
        Point::new(0., -30.)
    );
    let p = ctx
        .presented_projection_for_node(&leaves[0])
        .unwrap()
        .mapping()
        .project(Point::ZERO)
        .unwrap();
    assert!(
        (p.y - 40.).abs() < 1e-9,
        "native scroll is visible before effects are drained: {p:?}"
    );
    let again = read_all();
    assert_eq!(
        again.scroll_lineage_preparations,
        scrolled.scroll_lineage_preparations
    );
    assert_eq!(
        again.projection_preparations,
        scrolled.projection_preparations
    );
    assert_eq!(
        again.clip_geometry_preparations,
        scrolled.clip_geometry_preparations
    );
    inner
        .get_common_properties()
        .borrow()
        .width
        .set(Some(Size::Pixels(300.into())));
    read_all();
    assert!(!Rc::ptr_eq(
        &clip,
        &inner.local_clip_geometry.get().0.unwrap()
    ));
    ctx.mark_node_clip_dirty(inner.id.to_u32());
    let before = ctx.occlusion_stats().clip_geometry_preparations;
    read_all();
    assert_eq!(ctx.occlusion_stats().clip_geometry_preparations, before + 1);
}

#[test]
fn web_display_observations_only_invalidate_when_accepted_state_changes() {
    let (engine, _) = fixture(vec![]);
    let ctx = &engine.runtime_context;
    let bounds = ctx.globals().viewport.get().bounds;
    for ratio in [2.0, 0.8] {
        let before = ctx.layer_canvas_plan_generation();
        assert_eq!(ctx.observe_web_backing_density(ratio), ratio);
        let after = ctx.layer_canvas_plan_generation();
        assert_ne!(before, after);
        for duplicate_or_invalid in [ratio, 0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(ctx.observe_web_backing_density(duplicate_or_invalid), ratio);
            assert_eq!(ctx.layer_canvas_plan_generation(), after);
        }
    }
    let viewport = crate::VisualViewportState {
        width: 400.0,
        height: 300.0,
        offset_y: 20.0,
        ..Default::default()
    };
    ctx.set_visual_viewport_state(viewport);
    let generation = ctx.layer_canvas_plan_generation();
    ctx.set_visual_viewport_state(viewport);
    ctx.set_visual_viewport_state(crate::VisualViewportState {
        page_scroll_y: f64::NAN,
        ..viewport
    });
    assert_eq!(ctx.layer_canvas_plan_generation(), generation);
    assert_eq!(ctx.get_visual_viewport_state(), Some(viewport));
    ctx.clear_visual_viewport_state();
    let cleared = ctx.layer_canvas_plan_generation();
    assert_ne!(generation, cleared);
    ctx.clear_visual_viewport_state();
    assert_eq!(ctx.layer_canvas_plan_generation(), cleared);
    assert_eq!(ctx.get_visual_viewport_state(), None);
    assert_eq!(ctx.globals().viewport.get().bounds, bounds);
}

#[test]
fn retained_scroll_follows_reactive_writes_page_delegation_and_reparenting() {
    use crate::VisualViewportState;
    let calls = Rc::new(Cell::new(0));
    let leaf = HitNode::new(vec![], true, false, None, calls.clone());
    let mut a = HitNode::new(vec![leaf], true, true, None, calls.clone());
    Rc::get_mut(&mut a).unwrap().scroll = true;
    let offset_a = a.scroll_y.clone();
    let mut b = HitNode::new(vec![], true, true, None, calls);
    Rc::get_mut(&mut b).unwrap().scroll = true;
    let offset_b = b.scroll_y.clone();
    let (mut engine, root) = fixture(vec![a, b]);
    let a = root.children.get()[0].clone();
    let b = root.children.get()[1].clone();
    let leaf = a.children.get()[0].clone();
    place(&a, 0., 0., 400., 300.);
    place(&b, 0., 0., 400., 300.);
    place(&leaf, 20., 100., 50., 50.);
    engine.tick();
    let ctx = &engine.runtime_context;
    let y = || {
        ctx.presented_projection_for_node(&leaf)
            .unwrap()
            .mapping()
            .project(Point::ZERO)
            .unwrap()
            .y
    };
    assert_eq!(y(), 100.);
    offset_a.set(30.);
    assert_eq!(
        y(),
        70.,
        "reactive writes are observed before draining effects"
    );
    assert!(query(ctx, None, (30., 80.), false).contains(&leaf.id));
    ctx.set_root_scroller_id(Some(a.id.to_u32()));
    ctx.set_visual_viewport_state(VisualViewportState {
        width: 800.,
        height: 600.,
        offset_x: 0.,
        offset_y: 0.,
        page_scroll_x: 0.,
        page_scroll_y: 30.,
    });
    assert_eq!(y(), 100., "page delegation must not apply scroll twice");
    ctx.clear_visual_viewport_state();
    assert_eq!(y(), 70.);
    ctx.set_root_scroller_id(None);
    offset_b.set(60.);
    b.attach_children(vec![leaf.clone()], ctx, &b.parent_frame);
    assert_eq!(y(), 40.);
    offset_a.set(90.);
    assert_eq!(y(), 40., "the former parent no longer supplies placement");
    offset_b.set(20.);
    assert_eq!(y(), 80.);
    #[cfg(feature = "3d")]
    let prepared = Rc::downgrade(&ctx.prepared_presentation(&leaf));
    leaf.clone().recurse_unmount(ctx);
    assert_eq!(leaf.scroll_state.get(), Default::default());
    assert!(leaf.local_clip_geometry.get().0.is_none());
    assert!(leaf.world_clip_geometry.get().0.is_none());
    #[cfg(feature = "3d")]
    assert!(
        prepared.upgrade().is_none(),
        "retired mounts release their projection"
    );
}

#[test]
fn pending_placement_reads_follow_each_pose_and_preserve_displayed_hits() {
    use crate::properties::input_capture::InputPublisher;

    let leaf = HitNode::new(vec![], true, false, None, Default::default());
    let (mut engine, root) = fixture(vec![leaf]);
    let node = root.children.get()[0].clone();
    place(&node, 10., 10., 20., 20.);
    engine.tick();
    let mut publisher = InputPublisher::default();
    let displayed = publisher.capture(&engine.runtime_context).unwrap();
    let points = [10.25, 30.25, 50.25];
    let hits =
        |ctx: &RuntimeContext| points.map(|x| query(ctx, None, (x, 20.), false).contains(&node.id));
    let x = node.get_common_properties().borrow().x.clone();
    x.set(Some(Size::Pixels(30.into())));
    assert_eq!(hits(&engine.runtime_context), [false, true, false]);
    x.set(Some(Size::Pixels(50.into())));
    assert_eq!(hits(&engine.runtime_context), [false, false, true]);
    {
        let ctx = &engine.runtime_context;
        let _scope = displayed.enter(ctx, &HashMap::new()).unwrap();
        assert_eq!(hits(ctx), [true, false, false]);
    }
    engine.tick();
    let ctx = &engine.runtime_context;
    let next = publisher.capture(ctx).unwrap();
    for view in [&next, &InputPublisher::default().capture(ctx).unwrap()] {
        let _scope = view.enter(ctx, &HashMap::new()).unwrap();
        assert_eq!(hits(ctx), [false, false, true]);
    }
    let _scope = displayed.enter(ctx, &HashMap::new()).unwrap();
    assert_eq!(hits(ctx), [true, false, false]);
}

#[test]
fn displayed_one_pixel_edit_preserves_the_old_hit_and_skips_unrelated_shapes() {
    let mut visits = Vec::new();
    for count in [16, 160] {
        let calls = Rc::new(Cell::new(0));
        let leaves = (0..count)
            .map(|_| HitNode::new(vec![], true, false, None, calls.clone()) as Rc<dyn InstanceNode>)
            .collect();
        let (mut engine, root) = fixture(leaves);
        let selected = root.children.get()[0].clone();
        for (i, child) in root.children.get().iter().enumerate() {
            place(child, 40. + i as f64 * 60., 100., 34., 34.);
        }
        engine.tick();
        let ctx = &engine.runtime_context;
        let mut producer = crate::properties::input_capture::InputPublisher::default();
        let front = producer.capture(ctx).unwrap();
        place(&selected, 40., 99., 34., 34.);
        engine.tick();
        calls.set(0);
        let next = producer.capture(&engine.runtime_context).unwrap();
        visits.push(calls.get());
        let ctx = &engine.runtime_context;
        let hit = || query(ctx, None, (45., 99.5), false).contains(&selected.id);
        assert!(hit());
        {
            let _scope = front.enter(ctx, &HashMap::new()).unwrap();
            assert!(!hit());
        }
        let _scope = next.enter(ctx, &HashMap::new()).unwrap();
        assert!(hit());
    }
    assert!(visits[0] > 0);
    assert_eq!(
        visits[0], visits[1],
        "unrelated siblings must retain their records"
    );
}

#[test]
fn resizing_the_viewport_preserves_fixed_hit_shapes_and_updates_event_context() {
    use crate::properties::input_capture::InputPublisher;
    let shape_reads = Rc::new(Cell::new(0));
    let leaf = HitNode::new(vec![], true, false, None, shape_reads.clone());
    let parent = HitNode::new(vec![leaf], true, true, None, Default::default());
    let fluid = HitNode::new(vec![], true, false, None, Default::default());
    let (mut engine, root) = fixture(vec![parent, fluid]);
    let children = root.children.get();
    let parent = &children[0];
    let leaf = parent.children.get()[0].clone();
    let fluid = &children[1];
    place(parent, 5., 5., 50., 50.);
    place(&leaf, 5., 5., 20., 20.);
    place(fluid, 0., 80., 1., 20.);
    fluid
        .get_common_properties()
        .borrow()
        .width
        .set(Some(Size::Percent(50.into())));
    engine.tick();

    let mut publisher = InputPublisher::default();
    let old = publisher.capture(&engine.runtime_context).unwrap();
    engine.set_viewport_size((840., 620.));
    engine.tick();
    shape_reads.set(0);
    let ctx = &engine.runtime_context;
    let next = publisher.capture(ctx).unwrap();
    assert_eq!(
        shape_reads.get(),
        0,
        "fixed descendant retained its local shape"
    );
    let fresh = InputPublisher::default().capture(ctx).unwrap();
    let offsets = HashMap::new();
    for (view, width, height, hits_wider_child) in [
        (&old, 800., 600., false),
        (&next, 840., 620., true),
        (&fresh, 840., 620., true),
    ] {
        let target = view
            .hit_targets(kurbo::Point::new(15., 15.), &offsets, false)
            .unwrap()
            .into_iter()
            .find(|t| t.identity.id == leaf.id.to_u32())
            .unwrap();
        let event = view.event_context(ctx, target, &offsets).unwrap().unwrap();
        let viewport = event.viewport.get();
        assert_eq!((viewport.width, viewport.height), (width, height));
        assert_eq!(event.bounds_parent.get(), (50., 50.));
        assert_eq!(
            view.hit_targets(kurbo::Point::new(410., 85.), &offsets, false)
                .unwrap()
                .iter()
                .any(|t| t.identity.id == fluid.id.to_u32()),
            hits_wider_child
        );
    }
}

#[test]
fn displayed_capture_reuses_equal_geometry_and_honors_other_changes_in_the_same_tick() {
    let calls = Rc::new(Cell::new(0));
    let instance = HitNode::new(vec![], true, false, None, calls.clone());
    let (mut engine, root) = fixture(vec![instance.clone()]);
    let node = root.children.get()[0].clone();
    place(&node, 100., 100., 20., 20.);
    engine.tick();
    let mut producer = crate::properties::input_capture::InputPublisher::default();
    let front = producer.capture(&engine.runtime_context).unwrap();
    calls.set(0);

    node.presentation_transform_and_bounds.invalidate();
    engine.tick();
    producer.capture(&engine.runtime_context).unwrap();
    assert_eq!(
        calls.get(),
        0,
        "equal projected geometry should retain the prepared shape"
    );

    node.presentation_transform_and_bounds.invalidate();
    node.measured_size.set(Some((17., 19.)));
    engine.tick();
    producer.capture(&engine.runtime_context).unwrap();
    assert_eq!(calls.get(), 1, "the measured-size watch must still fire");

    *instance.shape.borrow_mut() = Some(Rect::new(0., 0., 5., 5.));
    node.presentation_transform_and_bounds.invalidate();
    engine.tick();
    let ctx = &engine.runtime_context;
    ctx.mark_node_input_dirty(node.id.to_u32());
    let next = producer.capture(ctx).unwrap();
    assert_eq!(
        calls.get(),
        2,
        "explicit custom shape invalidation must still fire"
    );
    {
        let _scope = front.enter(ctx, &HashMap::new()).unwrap();
        assert!(query(ctx, None, (110., 110.), false).contains(&node.id));
    }
    let _scope = next.enter(ctx, &HashMap::new()).unwrap();
    assert!(!query(ctx, None, (110., 110.), false).contains(&node.id));
}

#[test]
fn retry_after_failed_shape_capture_preserves_the_only_invalidation() {
    use crate::properties::input_capture::{
        CapturedInputView, InputCaptureError, InputCaptureLimits, InputPublisher,
    };

    let calls = Rc::new(Cell::new(0));
    let instance = HitNode::new(vec![], true, false, None, calls.clone());
    let (mut engine, root) = fixture(vec![instance.clone()]);
    let node = root.children.get()[0].clone();
    place(&node, 100., 100., 20., 20.);
    engine.tick();
    let ctx = &engine.runtime_context;
    let mut publisher = InputPublisher::default();
    let hit = |view: &CapturedInputView| {
        view.hit_targets((110., 110.).into(), &HashMap::new(), false)
            .unwrap()
            .iter()
            .any(|target| target.identity.id == node.id.to_u32())
    };
    let front = publisher.capture(ctx).unwrap();
    assert!(hit(&front));

    // One nonreactive edit. No topology change, tick or second notification.
    *instance.shape.borrow_mut() = Some(Rect::new(0., 0., 5., 5.));
    ctx.mark_node_input_dirty(node.id.to_u32());
    calls.set(0);
    let limit = InputCaptureLimits {
        nodes: front.node_count(),
        payload_bytes: 0,
    };
    assert!(matches!(
        publisher.capture_with_limits(ctx, limit),
        Err(InputCaptureError::Capacity)
    ));
    assert_eq!(calls.get(), 1, "failure should follow shape preparation");

    let retried = publisher.capture(ctx).unwrap();
    let fresh = InputPublisher::default().capture(ctx).unwrap();
    assert!(hit(&front));
    assert!(!hit(&fresh));
    assert_eq!(hit(&retried), hit(&fresh), "retry lost the shape edit");
}

#[test]
fn unchanged_captures_keep_the_view_and_its_input_subscriptions() {
    use crate::properties::input_capture::InputPublisher;

    let calls = Rc::new(Cell::new(0));
    let instance = HitNode::new(vec![], true, false, None, calls.clone());
    let (mut engine, root) = fixture(vec![instance]);
    let node = root.children.get()[0].clone();
    place(&node, 100., 100., 20., 20.);
    engine.tick();
    let mut publisher = InputPublisher::default();
    let front = publisher.capture(&engine.runtime_context).unwrap();

    // A no-op must keep the producer's reference for the next no-op.
    calls.set(0);
    for _ in 0..3 {
        let same = publisher.capture(&engine.runtime_context).unwrap();
        assert!(Rc::ptr_eq(&front, &same));
    }
    assert_eq!(calls.get(), 0);

    // A different source in the same record still needs its subscription.
    node.measured_size.set(Some((17., 19.)));
    engine.tick();
    let next = publisher.capture(&engine.runtime_context).unwrap();
    assert!(!Rc::ptr_eq(&front, &next));
    assert_eq!(calls.get(), 1);
    for _ in 0..2 {
        let same = publisher.capture(&engine.runtime_context).unwrap();
        assert!(Rc::ptr_eq(&next, &same));
    }
    assert_eq!(calls.get(), 1);
}

fn conditional_hit_node(
    condition: LocalProperty<bool>,
    leaf: Rc<dyn InstanceNode>,
) -> Rc<dyn InstanceNode> {
    use crate::conditional::{ConditionalInstance, ConditionalProperties};
    use pax_runtime_api::pax_value::ToFromPaxAny;

    let mut arguments = args(vec![leaf]);
    arguments.prototypical_properties = PropertiesInit::Factory(Box::new(move |_, node| {
        node.is_none().then(|| {
            Rc::new(RefCell::new(
                ConditionalProperties {
                    boolean_expression: condition.clone(),
                    conditional_branches: vec![],
                }
                .to_pax_any(),
            ))
        })
    }));
    ConditionalInstance::instantiate(arguments)
}

#[cfg(feature = "3d")]
#[test]
fn displayed_branch_edits_track_geometry_source_lifetimes() {
    use crate::properties::input_capture::{CapturedInputView, InputPublisher};

    #[derive(Clone, Copy)]
    enum Change {
        Geometry,
        RemountSource,
        ReplaceBody,
        Mask,
    }

    // Mirror Extruder's two child paths and its owner-before-source retirement.
    struct Owner {
        template: Rc<HitNode>,
        change: Change,
    }
    impl InstanceNode for Owner {
        fn instantiate(_: InstantiationArgs) -> Rc<Self> {
            unreachable!()
        }
        fn base(&self) -> &BaseInstance {
            self.template.base()
        }
        fn resolve_debug(
            &self,
            f: &mut std::fmt::Formatter,
            node: Option<&ExpandedNode>,
        ) -> std::fmt::Result {
            self.template.resolve_debug(f, node)
        }
        fn handle_mount(self: Rc<Self>, node: &Rc<ExpandedNode>, ctx: &Rc<RuntimeContext>) {
            let detached = |children| {
                let template: Rc<dyn InstanceNode> =
                    HitNode::new(children, true, false, None, Default::default());
                node.create_children_detached(
                    [(template, node.stack.clone())],
                    ctx,
                    &Rc::downgrade(node),
                )
            };
            let leaf = HitNode::new(vec![], true, false, None, Default::default());
            let roots = node.attach_sidecar_children(detached(vec![leaf]), ctx, &node.parent_frame);
            if matches!(self.change, Change::Mask) {
                roots[0].mount_as_render_source(node, ctx);
            } else {
                roots[0].mount_as_geometry_source(node, ctx);
            }
            let generate = || {
                let body = node.attach_children(detached(vec![]), ctx, &node.parent_frame);
                node.children.set(body);
            };
            if matches!(self.change, Change::ReplaceBody) {
                // This ordinary child also vanishes before capture. It has no source proof.
                generate();
            }
            generate();
        }
        fn handle_unmount(&self, node: &Rc<ExpandedNode>, ctx: &Rc<RuntimeContext>) {
            let sources = std::mem::take(&mut *node.sidecar_children.borrow_mut());
            for source in sources {
                source.recurse_unmount(ctx);
            }
        }
    }

    let hits = |view: &CapturedInputView| {
        view.hit_targets((35., 35.).into(), &HashMap::new(), false)
            .unwrap()
            .into_iter()
            .map(|hit| (hit.identity.id, hit.identity.mount_epoch))
            .collect::<Vec<_>>()
    };
    for (change, after_add, after_remove) in [
        (Change::Geometry, 1, 2),
        (Change::RemountSource, 0, 0),
        (Change::ReplaceBody, 0, 1),
        (Change::Mask, 0, 0),
    ] {
        let shown = LocalProperty::new(false);
        let instance = Owner {
            template: HitNode::new(vec![], true, false, None, Default::default()),
            change,
        };
        let conditional = conditional_hit_node(shown.clone(), Rc::new(instance));
        let (mut engine, root) = fixture(vec![conditional]);
        let ctx = engine.runtime_context.clone();
        let branch = root.children.get()[0].clone();
        place(&branch, 20., 20., 60., 60.);
        engine.tick();
        let mut publisher = InputPublisher::default();
        let empty = publisher.capture(&ctx).unwrap();

        shown.set(true);
        engine.tick();
        let owner = branch.children.get()[0].clone();
        let source = owner.sidecar_children.borrow()[0].clone();
        let body = owner.children.get()[0].clone();
        if matches!(change, Change::RemountSource) {
            // Reusing a source ID before capture invalidates its initial mount proof.
            let _graph = ctx.property_graph.enter();
            source.clone().recurse_unmount(&ctx);
            source.mount_as_geometry_source(&owner, &ctx);
            assert_eq!(source.mount_epoch.get(), 2);
        }
        let nested = source.children.get()[0].clone();
        assert_eq!(nested.is_geometry_source(), !matches!(change, Change::Mask));
        assert_eq!(nested.render_source_owner(), Some(owner.id));
        for node in [&owner, &source, &nested, &body] {
            place(node, 0., 0., 60., 60.);
        }
        engine.tick();
        let visible = publisher.capture(&ctx).unwrap();
        let reference = InputPublisher::default().capture(&ctx).unwrap();
        let before = hits(&visible);
        assert_eq!(before, hits(&reference));
        assert_eq!(visible.node_count(), empty.node_count() + 2);
        assert!(before.contains(&(owner.id.to_u32(), 1)));
        assert!(before.contains(&(body.id.to_u32(), 1)));
        assert_eq!(publisher.branch_captures(), after_add);

        shown.set(false);
        engine.tick();
        assert!(ctx.get_expanded_node_by_eid(nested.id).is_none());
        let retired = publisher.capture(&ctx).unwrap();
        assert_eq!(retired.node_count(), empty.node_count());
        assert_eq!(hits(&retired), hits(&empty));
        assert_eq!(hits(&visible), before);
        assert_eq!(publisher.branch_captures(), after_remove);
    }
}

#[test]
fn displayed_conditional_tracks_clip_motion_resize_and_branch_replacement() {
    use crate::properties::input_capture::InputPublisher;

    let shown = LocalProperty::new(true);
    let leaf = HitNode::new(vec![], true, false, None, Default::default());
    let host = HitNode::new(
        vec![conditional_hit_node(shown.clone(), leaf)],
        true,
        true,
        None,
        Default::default(),
    );
    let (mut engine, root) = fixture(vec![host]);
    let host = root.children.get()[0].clone();
    let branch = host.children.get()[0].clone();
    let mut publisher = InputPublisher::default();
    let offsets = HashMap::new();
    for (x, width, visible) in [
        (40., 60., true),
        (115., 60., true),
        (65., 25., false),
        (65., 25., true),
        (40., 60., true),
    ] {
        place(&host, x, 50., width, 60.);
        place(&branch, 10., 0., width + 30., 40.);
        shown.set(visible);
        engine.tick();
        let child = branch.children.get().first().map(|n| n.id.to_u32());
        assert_eq!(child.is_some(), visible);
        let ctx = &engine.runtime_context;
        let displayed = publisher.capture(ctx).unwrap();
        let fresh = InputPublisher::default().capture(ctx).unwrap();
        assert_eq!(displayed.payload_bytes(), fresh.payload_bytes());
        // Include the structural record itself, which ordinary pointer queries skip.
        for point in [
            (x + 15., 65.),
            (x + width - 1., 65.),
            (x + width + 1., 65.),
            (55., 65.),
        ] {
            let ids = |view: &crate::properties::input_capture::CapturedInputView| {
                view.hit_targets(point.into(), &offsets, true)
                    .unwrap()
                    .into_iter()
                    .map(|target| (target.identity.id, target.identity.mount_epoch))
                    .collect::<Vec<_>>()
            };
            assert_eq!(ids(&displayed), ids(&fresh));
        }
        let hits = displayed
            .hit_targets((x + 15., 65.).into(), &offsets, true)
            .unwrap();
        let target = hits
            .iter()
            .find(|hit| hit.identity.id == branch.id.to_u32())
            .unwrap();
        let captured = displayed
            .event_context(ctx, *target, &offsets)
            .unwrap()
            .unwrap();
        assert_eq!(
            captured.bounds_self.get(),
            branch.transform_and_bounds.get().bounds
        );
        assert_eq!(
            captured.subtree_layout_hull.get(),
            branch.subtree_layout_hull.get()
        );
        if let Some(child) = child {
            assert!(hits.iter().any(|hit| hit.identity.id == child));
            let outside = displayed
                .hit_targets((x + width + 1., 65.).into(), &offsets, true)
                .unwrap();
            assert!(outside.iter().all(|hit| hit.identity.id != child));
        }
    }
    assert_eq!(publisher.branch_captures(), 2, "hide and show stay local");
}

#[test]
fn displayed_conditional_stays_local_only_with_stable_unrelated_overlays() {
    use crate::properties::input_capture::{CapturedInputView, InputPublisher};

    let leaf = |overlay| {
        let mut node = HitNode::new(vec![], true, false, None, Default::default());
        Rc::get_mut(&mut node).unwrap().overlay = overlay;
        node
    };
    let shown = LocalProperty::new(true);
    let extra = LocalProperty::new(false);
    let owner = HitNode::new(
        vec![leaf(true), conditional_hit_node(extra.clone(), leaf(true))],
        true,
        false,
        None,
        Default::default(),
    );
    let (mut engine, root) = fixture(vec![
        conditional_hit_node(shown.clone(), leaf(false)),
        owner,
    ]);
    let ctx = engine.runtime_context.clone();
    let children = root.children.get();
    let (ordinary, owner) = (&children[0], &children[1]);
    let overlays = owner.children.get();
    let (fixed, optional) = (&overlays[0], &overlays[1]);
    let mut publisher = InputPublisher::default();
    let hits = |view: &CapturedInputView| {
        view.hit_targets((20., 20.).into(), &HashMap::new(), false)
            .unwrap()
            .into_iter()
            .map(|t| (t.identity.id, t.identity.mount_epoch))
            .collect::<Vec<_>>()
    };
    for (visible, second, local_edits) in [
        (true, false, 0),
        (false, false, 1),
        (true, true, 1),
        (false, true, 2),
        (true, false, 2),
        (false, false, 3),
    ] {
        shown.set(visible);
        extra.set(second);
        engine.tick();
        for node in [ordinary, owner, fixed, optional] {
            place(node, 0., 0., 50., 50.);
        }
        for branch in [ordinary, optional] {
            for node in branch.children.get().iter() {
                place(node, 0., 0., 50., 50.);
            }
        }
        engine.tick();
        // Rewarm order even on membership changes before taking the snapshot.
        assert_eq!(root.presentation_children(&ctx)[0].id, fixed.id);
        let next = publisher.capture(&ctx).unwrap();
        assert_eq!(publisher.branch_captures(), local_edits);
        let fresh = InputPublisher::default().capture(&ctx).unwrap();
        assert_eq!(next.payload_bytes(), fresh.payload_bytes());
        assert_eq!(hits(&next), hits(&fresh));
        let contains =
            |node: &ExpandedNode| hits(&next).iter().any(|&(id, _)| id == node.id.to_u32());
        assert!(contains(fixed));
        for (branch, on) in [(ordinary, visible), (optional, second)] {
            assert_eq!(branch.children.get().len(), usize::from(on));
            if on {
                assert!(contains(&branch.children.get()[0]));
            }
        }
    }

    let eligible = |node: &ExpandedNode| {
        ctx.presentation
            .borrow()
            .branches_use_authored_order([node.id])
    };
    assert!(!eligible(&root));
    assert!(!eligible(owner));
    assert!(!eligible(fixed));
    assert!(eligible(ordinary));
    ctx.presentation.borrow_mut().clear_overlay_order();
    assert!(!eligible(ordinary));
}

#[test]
fn displayed_hover_branch_switch_retires_old_paths_and_keeps_the_previous_view() {
    use crate::conditional::{ConditionalInstance, ConditionalProperties};
    use crate::properties::input_capture::{InputCaptureError, InputCaptureLimits, InputPublisher};
    use pax_runtime_api::pax_value::ToFromPaxAny;

    let badge = |shown: LocalProperty<bool>| {
        let dot = HitNode::new(vec![], true, false, None, Default::default());
        let group = HitNode::new(vec![dot], true, false, None, Default::default());
        let mut args = args(vec![group]);
        args.prototypical_properties = PropertiesInit::Factory(Box::new(move |_, node| {
            node.is_none().then(|| {
                Rc::new(RefCell::new(
                    ConditionalProperties {
                        boolean_expression: shown.clone(),
                        conditional_branches: vec![],
                    }
                    .to_pax_any(),
                ))
            })
        }));
        ConditionalInstance::instantiate(args)
    };
    let a = LocalProperty::new(false);
    let b = LocalProperty::new(false);
    let (mut engine, root) = fixture(vec![badge(a.clone()), badge(b.clone())]);
    let cards = root.children.get();
    let ctx = engine.runtime_context.clone();
    let mut publisher = InputPublisher::default();
    let hits = |view: &crate::properties::input_capture::CapturedInputView, x| {
        view.hit_targets((x, 35.).into(), &HashMap::new(), false)
            .unwrap()
            .into_iter()
            .map(|target| target.identity.id)
            .collect::<Vec<_>>()
    };
    let lay_out = || {
        for (index, card) in cards.iter().enumerate() {
            place(card, 20. + index as f64 * 100., 20., 60., 60.);
            for group in card.children.get().iter() {
                place(group, 0., 0., 60., 60.);
                place(&group.children.get()[0], 0., 0., 40., 40.);
            }
        }
    };
    lay_out();
    engine.tick();
    let empty = InputPublisher::default().capture(&ctx).unwrap();
    a.set(true);
    engine.tick();
    lay_out();
    engine.tick();
    let old = publisher.capture(&ctx).unwrap();
    let before = hits(&old, 35.);
    let dot = cards[0].children.get()[0].children.get()[0].id.to_u32();
    assert!(before.contains(&dot));
    a.set(false);
    b.set(true);
    engine.tick();
    lay_out();
    engine.tick();
    let next = publisher.capture(&ctx).unwrap();
    assert_eq!(publisher.branch_captures(), 1);
    let fresh = InputPublisher::default().capture(&ctx).unwrap();
    assert_eq!(next.node_count(), fresh.node_count());
    assert_eq!(next.payload_bytes(), fresh.payload_bytes());
    assert!(!hits(&next, 35.).contains(&dot));
    for x in [35., 135.] {
        assert_eq!(hits(&next, x), hits(&fresh, x));
    }
    assert_eq!(hits(&old, 35.), before);
    b.set(false);
    engine.tick();
    let limit = InputCaptureLimits {
        nodes: empty.node_count(),
        payload_bytes: empty.payload_bytes(),
    };
    let trimmed = publisher.capture_with_limits(&ctx, limit).unwrap();
    assert_eq!(publisher.branch_captures(), 2);
    assert_eq!(trimmed.payload_bytes(), empty.payload_bytes());
    assert_eq!(hits(&trimmed, 135.), hits(&empty, 135.));
    a.set(true);
    engine.tick();
    assert!(matches!(
        publisher.capture_with_limits(&ctx, limit),
        Err(InputCaptureError::Capacity)
    ));
    let recovered = publisher.capture(&ctx).unwrap();
    let fresh = InputPublisher::default().capture(&ctx).unwrap();
    assert_eq!(recovered.node_count(), fresh.node_count());
    assert_eq!(hits(&recovered, 35.), hits(&fresh, 35.));
}

#[test]
fn displayed_local_shapes_follow_parent_poses_and_match_fresh_capture() {
    use crate::properties::input_capture::{CapturedInputView, InputPublisher};
    let calls = Rc::new(Cell::new(0));
    let leaf = HitNode::new(vec![], true, false, None, calls.clone());
    let host = HitNode::new(vec![leaf.clone()], true, true, None, Default::default());
    let mut scroller = HitNode::new(vec![], true, true, None, Default::default());
    Rc::get_mut(&mut scroller).unwrap().scroll = true;
    let (mut engine, root) = fixture(vec![host, scroller]);
    let parent = root.children.get()[0].clone();
    let child = parent.children.get()[0].clone();
    let other = root.children.get()[1].clone();
    place(&other, 101., 60., 40., 40.);
    place(&parent, 40., 40., 50., 50.);
    place(&child, 10., 10., 50., 50.);
    engine.tick();
    let mut publisher = InputPublisher::default();
    let initial = publisher.capture(&engine.runtime_context).unwrap();
    let targets = |view: &CapturedInputView, x, y| {
        view.hit_targets((x, y).into(), &HashMap::new(), false)
            .unwrap()
            .into_iter()
            .map(|t| (t.identity.id, t.identity.mount_epoch))
            .collect::<Vec<_>>()
    };
    let old = targets(&initial, 51., 51.);
    assert!(old.iter().any(|t| t.0 == child.id.to_u32()));
    for (step, x) in [75., 55., 15., 40., 45., 50.].into_iter().enumerate() {
        parent
            .get_common_properties()
            .borrow()
            .x
            .set(Some(Size::Pixels(x.into())));
        #[cfg(feature = "3d")]
        parent.get_common_properties().borrow().rotate_y.set(Some(
            pax_runtime_api::Rotation::Degrees((step as f64 * 15.).into()),
        ));
        if step == 2 {
            *leaf.shape.borrow_mut() = Some(Rect::new(1., 1., 7., 8.));
            engine
                .runtime_context
                .mark_node_input_dirty(child.id.to_u32());
        }
        if step == 3 {
            place(&child, 10., 10., 19., 45.);
        }
        if step == 4 {
            crate::NodeRef::new(&child, &engine.runtime_context)
                .move_to_append_child(&crate::NodeRef::new(&other, &engine.runtime_context))
                .unwrap();
        }
        if step == 5 {
            native_scroll(&engine.runtime_context, &other, 5.);
        }
        // An unrelated structural change can arrive in the same tick as a
        // rigid pose, a custom shape change or a resize.
        if (1..=3).contains(&step) {
            engine
                .runtime_context
                .invalidate_input_topology(Some(other.id.to_u32()));
        }
        engine.tick();
        calls.set(0);
        let next = publisher.capture(&engine.runtime_context).unwrap();
        if step < 4 {
            assert_eq!(calls.get(), u64::from(step >= 2));
        }
        let fresh = InputPublisher::default()
            .capture(&engine.runtime_context)
            .unwrap();
        for x in (15..151).step_by(3) {
            for y in (35..104).step_by(3) {
                assert_eq!(
                    targets(&next, x as f64 + 0.5, y as f64 + 0.5),
                    targets(&fresh, x as f64 + 0.5, y as f64 + 0.5),
                    "step {step} at ({x}, {y})"
                );
            }
        }
        assert_eq!(targets(&initial, 51., 51.), old);
    }
}

#[test]
fn displayed_branch_replacement_shares_unrelated_shapes_and_keeps_the_old_hit_order() {
    use crate::properties::input_capture::{CapturedInputView, InputPublisher};

    let other_calls = Rc::new(Cell::new(0));
    let other = HitNode::new(vec![], true, false, None, other_calls.clone());
    let sibling = HitNode::new(vec![], true, false, None, Default::default());
    let old_leaf = HitNode::new(vec![], true, false, None, Default::default());
    let branch = HitNode::new(vec![old_leaf], true, false, None, Default::default());
    let (mut engine, root) = fixture(vec![other, sibling.clone(), branch]);
    let children = root.children.get();
    let sibling_node = &children[1];
    let parent = &children[2];
    let old = parent.children.get()[0].clone();
    place(&children[0], 300., 100., 25., 25.);
    place(sibling_node, 20., 100., 25., 25.);
    place(parent, 100., 100., 100., 100.);
    place(&old, 0., 0., 45., 45.);
    engine.tick();
    let ctx = engine.runtime_context.clone();
    let mut publisher = InputPublisher::default();
    let front = publisher.capture(&ctx).unwrap();
    let hits = |view: &CapturedInputView, x, y| {
        view.hit_targets((x, y).into(), &HashMap::new(), false)
            .unwrap()
    };
    let previous_target = hits(&front, 108., 108.)
        .into_iter()
        .find(|target| target.identity.id == old.id.to_u32())
        .unwrap();
    let make_leaf =
        || HitNode::new(vec![], true, false, None, Default::default()) as Rc<dyn InstanceNode>;
    let replacements = parent.create_children_detached(
        vec![
            (make_leaf(), parent.stack.clone()),
            (make_leaf(), parent.stack.clone()),
        ],
        &ctx,
        &Rc::downgrade(parent),
    );
    let attached = parent.attach_children(replacements.clone(), &ctx, &parent.parent_frame);
    parent.children.set(attached);
    for node in &replacements {
        place(node, 0., 0., 45., 45.);
    }
    *sibling.shape.borrow_mut() = Some(Rect::new(0., 0., 3., 3.));
    ctx.mark_node_input_dirty(sibling_node.id.to_u32());
    engine.tick();
    let replacement_order = |view: &CapturedInputView| {
        hits(view, 108., 108.)
            .into_iter()
            .map(|t| t.identity.id)
            .filter(|&id| replacements.iter().any(|n| n.id.to_u32() == id))
            .collect::<Vec<_>>()
    };
    let mut first: Option<(Rc<CapturedInputView>, Vec<u32>)> = None;
    for step in 0..2 {
        if step == 1 {
            let reversed = replacements.iter().rev().cloned().collect();
            let attached = parent.attach_children(reversed, &ctx, &parent.parent_frame);
            parent.children.set(attached);
            engine.tick();
        }
        other_calls.set(0);
        let next = publisher.capture(&ctx).unwrap();
        assert_eq!(
            other_calls.get(),
            0,
            "stable sibling was recorded again on edit {step}"
        );
        let fresh = InputPublisher::default().capture(&ctx).unwrap();
        let ids = |view: &CapturedInputView, x, y| {
            hits(view, x, y)
                .into_iter()
                .map(|target| (target.identity.id, target.identity.mount_epoch))
                .collect::<Vec<_>>()
        };
        for (x, y) in [
            (108., 108.),
            (102., 102.),
            (22., 102.),
            (32., 115.),
            (312., 112.),
        ] {
            assert_eq!(
                ids(&next, x, y),
                ids(&fresh, x, y),
                "edit {step} at ({x},{y})"
            );
        }
        assert!(hits(&front, 108., 108.).contains(&previous_target));
        assert!(
            front.resolve_target(&ctx, previous_target).is_none(),
            "a late click on a retired incarnation must not reach its replacement"
        );
        let ordered = replacement_order(&next);
        if let Some((earlier, earlier_order)) = &first {
            assert_eq!(replacement_order(earlier), *earlier_order);
            assert_eq!(
                ordered,
                earlier_order.iter().rev().copied().collect::<Vec<_>>()
            );
        } else {
            assert_eq!(ordered.len(), 2);
            first = Some((next.clone(), ordered));
        }
        assert!(hits(&front, 32., 115.)
            .iter()
            .any(|t| t.identity.id == sibling_node.id.to_u32()));
        assert!(!hits(&next, 32., 115.)
            .iter()
            .any(|t| t.identity.id == sibling_node.id.to_u32()));
    }

    // A subsequent local notification cannot narrow a scene-wide invalidation.
    ctx.mark_occlusion_dirty();
    ctx.mark_occlusion_dirty_for_node(parent.id.to_u32());
    engine.tick();
    other_calls.set(0);
    publisher.capture(&ctx).unwrap();
    assert_eq!(other_calls.get(), 1);
}

#[test]
fn displayed_membership_tracks_additions_and_equal_count_replacements() {
    use crate::properties::input_capture::InputPublisher;
    let (mut engine, root) = fixture(vec![HitNode::new(
        vec![],
        true,
        false,
        None,
        Default::default(),
    )]);
    let parent = root.children.get()[0].clone();
    place(&parent, 20., 20., 120., 120.);
    engine.tick();
    let ctx = engine.runtime_context.clone();
    let mut publisher = InputPublisher::default();
    let original = publisher.capture(&ctx).unwrap();
    let add = || {
        let leaf: Rc<dyn InstanceNode> =
            HitNode::new(vec![], true, false, None, Default::default());
        parent.create_children_detached(
            vec![(leaf, parent.stack.clone())],
            &ctx,
            &Rc::downgrade(&parent),
        )
    };
    let attach = |nodes| {
        let attached = parent.attach_children(nodes, &ctx, &parent.parent_frame);
        parent.children.set(attached);
    };
    let first = add();
    place(&first[0], 0., 0., 40., 40.);
    attach(first.clone());
    engine.tick();
    let early = publisher.capture(&ctx).unwrap();
    assert_eq!(early.node_count(), original.node_count() + 1);
    let at = |view: &crate::properties::input_capture::CapturedInputView| {
        view.hit_targets((28., 28.).into(), &HashMap::new(), false)
            .unwrap()
    };
    let old_target = at(&early)
        .into_iter()
        .find(|t| t.identity.id == first[0].id.to_u32())
        .unwrap();
    let later = add();
    place(&later[0], 0., 0., 40., 40.);
    attach(later.clone());
    engine.tick();
    let next = publisher.capture(&ctx).unwrap();
    let reference = InputPublisher::default().capture(&ctx).unwrap();
    assert_eq!(next.node_count(), early.node_count());
    assert_eq!(next.node_count(), reference.node_count());
    let ids = |view: &crate::properties::input_capture::CapturedInputView| {
        at(view)
            .into_iter()
            .map(|t| t.identity.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&next), ids(&reference));
    assert!(ids(&next).contains(&later[0].id.to_u32()));
    assert!(!ids(&next).contains(&first[0].id.to_u32()));
    assert!(at(&early).contains(&old_target));
    assert!(early.resolve_target(&ctx, old_target).is_none());

    // The previous view is only a sizing hint. Grow well past it, retire the
    // whole branch, and grow again while an old view remains queryable.
    for count in [33, 0, 9] {
        let batch: Vec<_> = (0..count).flat_map(|_| add()).collect();
        for leaf in &batch {
            place(leaf, 0., 0., 40., 40.);
        }
        attach(batch);
        engine.tick();
        let updated = publisher.capture(&ctx).unwrap();
        let fresh = InputPublisher::default().capture(&ctx).unwrap();
        assert_eq!(updated.node_count(), original.node_count() + count);
        assert_eq!(updated.payload_bytes(), fresh.payload_bytes());
        assert_eq!(ids(&updated), ids(&fresh));
        assert!(at(&early).contains(&old_target));
    }
}

#[test]
fn displayed_startup_insertions_match_fresh_hits_and_preserve_earlier_views() {
    check_displayed_startup_insertions(false);
}

#[test]
fn retry_after_failed_startup_capture_rediscovers_inserted_children() {
    check_displayed_startup_insertions(true);
}

fn check_displayed_startup_insertions(retry: bool) {
    use crate::properties::input_capture::{
        CapturedInputView, InputCaptureError, InputCaptureLimits, InputPublisher,
    };

    let mut engine = crate::test_support::empty_engine(
        (800., 600.),
        Platform::Web,
        OS::Mac,
        Box::new(|| 0),
        Default::default(),
    );
    let ctx = engine.runtime_context.clone();
    let _graph = ctx.property_graph.enter();
    engine.enable_resumable_startup();
    engine.hold_presentation();
    let leaf = || HitNode::new(vec![], true, false, None, Default::default());
    let branch = HitNode::new(vec![leaf(), leaf()], true, true, None, Default::default());
    let mut template = args(vec![]);
    template.component_template = Some(RefCell::new(vec![branch, leaf(), leaf()]));
    let root = engine.mount_root_component(ComponentInstance::instantiate(template));
    let children = root.children.get();
    let (branch, middle, last) = (&children[0], &children[1], &children[2]);
    place(branch, 20., 20., 40., 40.);
    place(middle, 20., 20., 100., 100.);
    place(last, 20., 20., 100., 100.);
    // Choose the initial membership independently of the overlapping hit bounds.
    root.get_node_context(&ctx)
        .set_startup_planner(|root, plan| {
            plan.require(&root.children.get()[1], plan.demand());
        });
    for _ in 0..8 {
        engine.service_startup(1., || 0.);
        if engine.accept_startup_measurements() {
            break;
        }
    }
    assert!(engine.begin_background_mounting());
    engine.publish_presentation();
    engine.tick();

    let hits = |view: &CapturedInputView, x| {
        view.hit_targets((x, 35.).into(), &HashMap::new(), false)
            .unwrap()
    };
    let ids = |view: &CapturedInputView, x| {
        hits(view, x)
            .into_iter()
            .map(|hit| (hit.identity.id, hit.identity.mount_epoch))
            .collect::<Vec<_>>()
    };
    let mut publisher = InputPublisher::default();
    let mut check = |insertions: usize, expected: &[&Rc<ExpandedNode>]| {
        if retry && insertions == 1 {
            // Fail after the attachment notifications were drained. The next
            // capture gets no new input and must still find both additions.
            let limits = InputCaptureLimits {
                nodes: 1,
                payload_bytes: usize::MAX,
            };
            assert!(matches!(
                publisher.capture_with_limits(&ctx, limits),
                Err(InputCaptureError::Capacity)
            ));
        }
        let staged = publisher.capture(&ctx).unwrap();
        assert_eq!(
            publisher.branch_captures(),
            insertions.saturating_sub(usize::from(retry))
        );
        let fresh = InputPublisher::default().capture(&ctx).unwrap();
        assert_eq!(staged.node_count(), fresh.node_count());
        for x in [15., 25., 35., 75., 125.] {
            assert_eq!(ids(&staged, x), ids(&fresh, x), "at x = {x}");
        }
        assert_eq!(
            ids(&staged, 35.),
            expected
                .iter()
                .map(|n| (n.id.to_u32(), n.mount_epoch.get()))
                .collect::<Vec<_>>()
        );
        staged
    };
    let initial = check(0, &[middle]);
    let original = hits(&initial, 35.);

    // Two mount units insert siblings on both sides of the displayed child.
    let mut clock = 0.;
    assert!(engine.service_background_mounts(2., || {
        clock += 1.;
        clock
    }));
    engine.tick();
    let siblings = check(1, &[branch, middle, last]);
    let before_grandchildren = hits(&siblings, 35.);
    let grandchildren = branch.children.get();
    for child in &grandchildren {
        place(child, 10., 10., 60., 60.);
    }
    let (first, second) = (&grandchildren[0], &grandchildren[1]);
    assert!(engine.service_background_mounts(0., || 0.));
    engine.tick();
    let nested = check(2, &[branch, first, middle, last]);
    let before_removal = hits(&nested, 35.);
    assert!(hits(&nested, 75.)
        .iter()
        .all(|hit| hit.identity.id != first.id.to_u32()));

    // The last local insertion must not mask a removal and reorder elsewhere.
    let remaining =
        root.attach_children(vec![last.clone(), branch.clone()], &ctx, &root.parent_frame);
    root.children.set(remaining);
    assert!(engine.service_background_mounts(0., || 0.));
    engine.tick();
    assert!(engine.startup_pending());
    check(2, &[last, branch, first, second]);
    assert_eq!(hits(&initial, 35.), original);
    assert_eq!(hits(&siblings, 35.), before_grandchildren);
    assert_eq!(hits(&nested, 35.), before_removal);
    assert!(initial.resolve_target(&ctx, original[0]).is_none());
}
