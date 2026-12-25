use super::*;
use crate::core::deferred::{Deferred, DeferredInstance};
use pax_message::{NativeInterrupt, TextMeasurementResponseArgs};
use pax_runtime::PaxEngine;

fn width_only() -> CommonProperties {
    let cp = CommonProperties::default();
    cp.width.set(Some(Size::Percent(100.into())));
    cp
}

fn scene(
    web: bool,
    children: Vec<Rc<dyn InstanceNode>>,
) -> (PaxEngine, Rc<ExpandedNode>, Rc<ExpandedNode>) {
    let group = Deferred::default();
    group.autosize.set(true);
    let mut arg = args(group, width_only());
    arg.children = Some(RefCell::new(children));
    let mut root = args(Group::default(), Default::default());
    root.component_template = Some(RefCell::new(vec![DeferredInstance::instantiate(arg)]));
    let context = crate::test_support::runtime_context_with_target(
        (320., 240.),
        if web { Platform::Web } else { Platform::Native },
        OS::Mac,
    );
    if web {
        context.enable_native_staging();
    }
    let mut engine = PaxEngine {
        runtime_context: Rc::new(context),
        root_expanded_node: None,
        scroller_tiling_policy: Default::default(),
    };
    let root = engine.mount_root_component(ComponentInstance::instantiate(root));
    let boundary = root.children.get()[0].clone();
    (engine, root, boundary)
}

fn tick(engine: &mut PaxEngine) -> Vec<NativeMessage> {
    engine.set_deferred_mount_budget(1000.);
    engine.tick()
}

fn measurement(messages: &[NativeMessage], web: bool) -> u64 {
    messages
        .iter()
        .find_map(|m| match m {
            NativeMessage::TextMeasure(p) if !web => p.measure_generation,
            NativeMessage::TextUpdate(p) if web => p.measure_generation,
            _ => None,
        })
        .expect("wrapping text requests feedback before its group can be shown")
}

fn respond(node: &Rc<ExpandedNode>, generation: u64, height: f64) {
    node.instance_node.borrow().handle_native_interrupt(
        node,
        &NativeInterrupt::TextMeasurementResponse(TextMeasurementResponseArgs {
            id: node.id.0,
            generation,
            width: node.presentation_bounds().get().0,
            height,
        }),
    );
}

#[test]
fn wrapping_text_waits_for_latest_constraints_with_an_inert_first_presentation() {
    for web in [false, true] {
        let text = Text::default();
        text.text.set("A line that wraps".into());
        text.wrap.set(true);
        let (mut engine, root, boundary) = scene(
            web,
            vec![
                TextInstance::instantiate(args(text, width_only())),
                RectangleInstance::instantiate(args(Rectangle::default(), child_common())),
            ],
        );
        let ctx = engine.runtime_context.clone();
        let initial = tick(&mut engine);
        let node = boundary.children.get()[0].clone();
        let first = measurement(&initial, web);
        assert!(boundary.is_preparing());
        assert!(boundary.measured_size.get().is_none());
        assert!(root.presentation_children(&ctx).is_empty());
        assert!(ctx.ready_visible_groups().is_empty());
        assert_eq!(ctx.hidden_native_group_members(&[node.id.0]), [node.id.0]);
        assert_eq!(
            initial
                .iter()
                .any(|m| matches!(m, NativeMessage::TextCreate(_))),
            web
        );
        engine.set_viewport_size((160., 240.));
        let resized = tick(&mut engine);
        let second = measurement(&resized, web);
        assert_ne!(first, second);
        respond(&node, first, 22.);
        tick(&mut engine);
        assert!(node.measured_size.get().is_none());
        assert!(root.presentation_children(&ctx).is_empty());
        respond(&node, second, 64.);
        let displayed = tick(&mut engine);
        if web {
            let mut ready = ctx.ready_visible_groups();
            assert_eq!(ready.len(), 1);
            let (id, epoch, ids) = ready.pop().unwrap();
            assert_eq!(ids, [node.id.0]);
            assert!(ctx.open_visible_group(id, epoch));
            assert!(root.presentation_children(&ctx).is_empty());
            tick(&mut engine);
            assert!(!ctx.open_visible_group(id, epoch));
        } else {
            assert_eq!(
                displayed
                    .iter()
                    .filter(|m| matches!(m, NativeMessage::TextCreate(_)))
                    .count(),
                1
            );
            let sizes = displayed
                .iter()
                .filter_map(|m| match m {
                    NativeMessage::TextUpdate(p) => p.size_x,
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(sizes, [160.], "never install the superseded 320px view");
            assert!(displayed.iter().any(|m| matches!(m,
                NativeMessage::TextUpdate(p) if p.content.as_deref() == Some("A line that wraps")
                    && p.wrap == Some(true) && p.measure_generation == Some(second)
            )));
        }
        assert!(!boundary.is_preparing());
        assert_eq!(root.presentation_children(&ctx).len(), 1);
        assert_eq!(boundary.presentation_bounds().get(), (160., 64.));
        assert!(ctx.hidden_native_group_members(&[node.id.0]).is_empty());
        assert!(!ctx.has_deferred_mounts());
        engine.unmount();
    }
}

#[test]
fn cancelled_measurement_never_installs_a_native_view_or_accepts_stale_feedback() {
    for web in [false, true] {
        let (mut engine, _, boundary) = scene(
            web,
            vec![TextInstance::instantiate(args(
                Text::default(),
                width_only(),
            ))],
        );
        let ctx = engine.runtime_context.clone();
        let messages = tick(&mut engine);
        let text = boundary.children.get()[0].clone();
        let generation = measurement(&messages, web);
        engine.unmount();
        let after = ctx.take_native_messages();
        assert_eq!(
            after
                .iter()
                .any(|m| matches!(m, NativeMessage::TextDelete(_))),
            web
        );
        assert!(!after
            .iter()
            .any(|m| matches!(m, NativeMessage::TextCreate(_))));
        assert!(!ctx.is_holding_native_patches(text.id.0));
        assert!(!ctx.has_deferred_mounts());
        respond(&text, generation, 212.);
        assert!(text.measured_size.get().is_none());
    }
}

#[test]
fn a_live_clock_cannot_starve_a_fixed_label_after_first_content() {
    use pax_runtime::api::LocalProperty;
    let props = Text::default();
    let label = props.text.clone();
    let (mut engine, root, boundary) = scene(
        true,
        vec![TextInstance::instantiate(args(props, child_common()))],
    );
    let ctx = engine.runtime_context.clone();
    let _graph = ctx.property_graph.enter();
    let clock = ctx.globals().elapsed_frames.clone();
    let deps = [clock.untyped()];
    label.replace_with(LocalProperty::computed(
        move || format!("Frame {}", clock.get()),
        &deps,
    ));
    tick(&mut engine);
    let (id, epoch, members) = ctx.ready_visible_groups().pop().unwrap();
    assert_eq!(members.len(), 1);
    assert!(root.presentation_children(&ctx).is_empty());
    assert!(ctx.open_visible_group(id, epoch));
    let messages = tick(&mut engine);
    assert!(!boundary.is_preparing());
    assert!(messages.iter().any(|m| matches!(m,
        NativeMessage::TextUpdate(p) if p.id == members[0] &&
            p.content.as_deref() == Some(&format!("Frame {}", ctx.globals().elapsed_frames.get()))
    )));
    assert!(!ctx.open_visible_group(id, epoch));
    assert!(!ctx.has_deferred_mounts());
    engine.unmount();
}

#[test]
fn changing_native_content_revokes_the_previous_acknowledgement() {
    let props = Text::default();
    let text = props.text.clone();
    let (mut engine, root, boundary) = scene(
        true,
        vec![TextInstance::instantiate(args(props, child_common()))],
    );
    let ctx = engine.runtime_context.clone();
    tick(&mut engine);
    let (id, old, _) = ctx.ready_visible_groups().pop().unwrap();
    assert!(ctx.open_visible_group(id, old));
    text.set("changed since the acknowledgement".into());
    tick(&mut engine);
    assert!(root.presentation_children(&ctx).is_empty());
    assert!(boundary.is_preparing());
    let (_, current, _) = ctx.ready_visible_groups().pop().unwrap();
    assert_ne!(current, old);
    assert!(!ctx.open_visible_group(id, old));
    assert!(ctx.open_visible_group(id, current));
    tick(&mut engine);
    assert!(!boundary.is_preparing());
}

#[test]
fn live_text_still_requires_the_current_resource_and_measurement() {
    for change in ["unconfirmed", "style", "markdown", "wrap", "measure"] {
        let props = Text::default();
        props.text.set("First sample".into());
        let common = if change == "measure" {
            width_only()
        } else {
            child_common()
        };
        let (mut engine, _, boundary) = scene(
            true,
            vec![TextInstance::instantiate(args(props.clone(), common))],
        );
        let ctx = engine.runtime_context.clone();
        let initial = tick(&mut engine);
        let node = boundary.children.get()[0].clone();
        if change == "measure" {
            respond(&node, measurement(&initial, true), 40.);
            tick(&mut engine);
        }
        let (id, old, _) = ctx.ready_visible_groups().pop().unwrap();
        if change != "unconfirmed" {
            assert!(ctx.open_visible_group(id, old));
        }
        props.text.set("Second sample".into());
        match change {
            "style" => {
                let style = TextStyle::default();
                style.font_size.set(Size::Pixels(31.into()));
                props.style.set(style);
            }
            "markdown" => props.markdown.set(true),
            "wrap" => props.wrap.set(false),
            _ => {}
        }
        let updated = tick(&mut engine);
        assert!(boundary.is_preparing(), "{change}");
        assert!(!ctx.open_visible_group(id, old));
        if change == "measure" {
            assert!(ctx.ready_visible_groups().is_empty());
            respond(&node, measurement(&updated, true), 62.);
            tick(&mut engine);
        }
        let (_, current, _) = ctx.ready_visible_groups().pop().unwrap();
        assert_ne!(old, current);
        assert!(ctx.open_visible_group(id, current));
        tick(&mut engine);
        assert!(!boundary.is_preparing());
        engine.unmount();
    }
}

#[test]
fn empty_and_canvas_only_boundaries_need_no_host_acknowledgement() {
    for height in [0., 27.] {
        let mut children: Vec<Rc<dyn InstanceNode>> = Vec::new();
        if height > 0. {
            let common = width_only();
            common.height.set(Some(Size::Pixels(height.into())));
            children.push(RectangleInstance::instantiate(args(
                Rectangle::default(),
                common,
            )));
        }
        let (mut engine, root, boundary) = scene(true, children);
        tick(&mut engine);
        assert_eq!(root.presentation_children(&engine.runtime_context).len(), 1);
        assert_eq!(boundary.presentation_bounds().get(), (320., height));
    }
}

fn measured_group(padding: i32) -> Rc<dyn InstanceNode> {
    let group = Deferred::default();
    group.autosize.set(true);
    let common = width_only();
    common.padding_y.set(Some(Size::Pixels(padding.into())));
    let mut setup = args(group, common);
    setup.children = Some(RefCell::new(vec![TextInstance::instantiate(args(
        Text::default(),
        width_only(),
    ))]));
    DeferredInstance::instantiate(setup)
}

#[test]
fn nested_intrinsic_content_settles_with_its_parent() {
    let (mut engine, root, boundary) = scene(false, vec![measured_group(4)]);
    let first = tick(&mut engine);
    let inner = boundary.children.get()[0].clone();
    let text = inner.children.get()[0].clone();
    assert!(root
        .presentation_children(&engine.runtime_context)
        .is_empty());
    assert!(boundary.measured_size.get().is_none());
    respond(&text, measurement(&first, false), 32.);
    tick(&mut engine);
    assert!(!boundary.is_preparing() && !inner.is_preparing());
    assert_eq!(inner.presentation_bounds().get(), (320., 40.));
    assert_eq!(boundary.presentation_bounds().get(), (320., 40.));
}

#[test]
fn an_offscreen_group_can_place_a_visible_autosized_boundary() {
    for (anchor, y, offset) in [(100, 240, -154.), (50, 120, -77.)] {
        let frame = width_only();
        frame.height.set(Some(Size::Pixels(20.into())));
        frame.y.set(Some(Size::Pixels(330.into())));
        let mut group = args(Group::default(), frame);
        group.children = Some(RefCell::new(vec![TextInstance::instantiate(args(
            Text::default(),
            width_only(),
        ))]));
        let (mut engine, root, boundary) = scene(false, vec![GroupInstance::instantiate(group)]);
        let common = boundary.get_common_properties();
        common.borrow().y.set(Some(Size::Pixels(y.into())));
        common
            .borrow()
            .anchor_y
            .set(Some(Size::Percent(anchor.into())));
        let patches = tick(&mut engine);
        let group = boundary.children.get()[0].clone();
        let text = group.children.get()[0].clone();
        assert!(
            root.presentation_children(&engine.runtime_context)
                .is_empty(),
            "an explicit box can still export its child's overflow"
        );
        respond(&text, measurement(&patches, false), 64.);
        tick(&mut engine);
        assert!(!boundary.is_preparing());
        assert_eq!(boundary.presentation_bounds().get(), (320., 394.));
        assert_eq!(boundary.transform_and_bounds.get().transform.m[5], offset);
    }
}

#[test]
fn a_scrolled_page_waits_for_first_content_in_the_current_visual_viewport() {
    // A live page scroller keeps document-space transforms. The root clip
    // follows the browser viewport even during a pending native response.
    let line = |y: i32, text| {
        let common = width_only();
        common.height.set(Some(Size::Pixels(32.into())));
        common.y.set(Some(Size::Pixels(y.into())));
        TextInstance::instantiate(args(text, common))
    };
    let common = width_only();
    common.height.set(Some(Size::Pixels(1000.into())));
    let mut body = args(Deferred::default(), common);
    let first = Text::default();
    body.children = Some(RefCell::new(vec![
        line(20, first.clone()),
        line(700, Text::default()),
    ]));
    let scroller = ScrollerHost::default();
    scroller._clip_content.set(true);
    scroller.scroll_height.set(Size::Pixels(1000.into()));
    let mut page = args(scroller, Default::default());
    page.children = Some(RefCell::new(vec![DeferredInstance::instantiate(body)]));
    let mut root = args(Group::default(), Default::default());
    root.component_template = Some(RefCell::new(vec![ScrollerHostInstance::instantiate(page)]));
    let context =
        crate::test_support::runtime_context_with_target((320., 240.), Platform::Web, OS::Mac);
    context.enable_native_staging();
    let mut engine = PaxEngine {
        runtime_context: Rc::new(context),
        root_expanded_node: None,
        scroller_tiling_policy: Default::default(),
    };
    let root = engine.mount_root_component(ComponentInstance::instantiate(root));
    let ctx = engine.runtime_context.clone();
    let page = root.children.get()[0].clone();
    let boundary = page.children.get()[0].clone();
    ctx.set_root_scroller_id(Some(page.id.0));
    let viewport = pax_runtime::VisualViewportState {
        width: 320.,
        height: 240.,
        ..Default::default()
    };
    ctx.set_visual_viewport_state(viewport);
    tick(&mut engine);
    let rows = boundary.children.get();
    let (id, old, needed) = ctx.ready_visible_groups().pop().unwrap();
    assert_eq!(id, boundary.id.0);
    assert_eq!(needed, [rows[0].id.0]);
    ctx.set_visual_viewport_state(pax_runtime::VisualViewportState {
        page_scroll_y: 450.,
        offset_y: 20.,
        ..viewport
    });
    tick(&mut engine);
    let (current, epoch, needed) = ctx.ready_visible_groups().pop().unwrap();
    assert_eq!(current, id);
    assert_eq!(needed, [rows[1].id.0]);
    assert!(!ctx.open_visible_group(id, old));
    assert!(ctx.open_visible_group(id, epoch));
    // A resource that left the viewport cannot revoke the current proof.
    first.text.set("Changed offscreen".into());
    first.markdown.set(true);
    tick(&mut engine);
    assert!(!boundary.is_preparing());
    assert!(!rows[1].is_preparing());
    engine.unmount();
}

#[test]
fn an_offscreen_shelf_can_finish_its_own_viewport_before_a_clipped_card() {
    // A horizontal scroller just below a vertical viewport. The second card
    // has a known box, but a child that still needs native measurement.
    for clip in [false, true] {
        let frame = width_only();
        frame.height.set(Some(Size::Pixels(100.into())));
        frame.y.set(Some(Size::Pixels(330.into())));
        let scroller = ScrollerHost::default();
        scroller._clip_content.set(clip);
        scroller.scroll_width.set(Size::Pixels(960.into()));
        let mut shelf = args(scroller, frame);
        let far = child_common();
        far.x.set(Some(Size::Pixels(620.into())));
        let mut card = args(Group::default(), far);
        card.children = Some(RefCell::new(vec![TextInstance::instantiate(args(
            Text::default(),
            width_only(),
        ))]));
        shelf.children = Some(RefCell::new(vec![
            RectangleInstance::instantiate(args(Rectangle::default(), child_common())),
            GroupInstance::instantiate(card),
        ]));
        let (mut engine, _, boundary) =
            scene(false, vec![ScrollerHostInstance::instantiate(shelf)]);
        let patches = tick(&mut engine);
        let shelf = boundary.children.get()[0].clone();
        let cards = shelf.children.get();
        assert!(!boundary.is_preparing());
        assert_eq!(boundary.presentation_bounds().get().1, 430.);
        assert!(cards[1].is_preparing());
        assert_eq!(shelf.is_preparing(), !clip);
        assert_eq!(cards[0].is_preparing(), !clip);
        let text = cards[1].children.get()[0].clone();
        respond(&text, measurement(&patches, false), 32.);
        tick(&mut engine);
        assert!(!engine.runtime_context.has_deferred_work());
        assert_eq!(
            shelf.presentation_children(&engine.runtime_context).len(),
            2
        );
        engine.unmount();
    }
}

#[test]
fn offscreen_breakout_and_scroller_content_do_not_hold_a_measured_parent() {
    for breakout in [true, false] {
        let frame = width_only();
        frame.height.set(Some(Size::Pixels(20.into())));
        frame.y.set(Some(Size::Pixels(330.into())));
        let children = || {
            Some(RefCell::new(vec![
                TextInstance::instantiate(args(Text::default(), width_only()))
                    as Rc<dyn InstanceNode>,
            ]))
        };
        let child: Rc<dyn InstanceNode> = if breakout {
            frame
                .layout_role
                .set(Some(pax_engine::api::LayoutRole::Breakout));
            let mut group = args(Group::default(), frame);
            group.children = children();
            GroupInstance::instantiate(group)
        } else {
            let mut viewport = args(ScrollerHost::default(), frame);
            viewport.children = children();
            ScrollerHostInstance::instantiate(viewport)
        };
        let (mut engine, _, boundary) = scene(false, vec![child]);
        let messages = tick(&mut engine);
        let independent = boundary.children.get()[0].clone();
        measurement(&messages, false);
        assert!(independent.is_preparing());
        assert!(!boundary.is_preparing());
        assert_eq!(
            boundary.presentation_bounds().get().1,
            if breakout { 0. } else { 350. }
        );
        engine.unmount();
    }
}

#[test]
fn inserting_a_measured_group_preserves_the_settled_rows_until_presentation() {
    use crate::layout::stacker::{Stacker, StackerInstance};
    use pax_runtime::api::properties::LocalProperty;
    let expanded = LocalProperty::new(false);
    let condition = expanded.clone();
    let mut branch = args(Group::default(), Default::default());
    branch.prototypical_properties = PropertiesInit::Factory(Box::new(move |_, node| {
        node.is_none().then(|| {
            Rc::new(RefCell::new(
                pax_runtime::ConditionalProperties {
                    boolean_expression: condition.local(),
                    conditional_branches: Vec::new(),
                }
                .to_pax_any(),
            ))
        })
    }));
    branch.children = Some(RefCell::new(vec![measured_group(2)]));
    let row = || {
        let common = width_only();
        common.height.set(Some(Size::Pixels(28.into())));
        RectangleInstance::instantiate(args(Rectangle::default(), common))
    };
    let props = Stacker::default();
    props.autosize.set(true);
    props.gutter.set(Size::Pixels(6.into()));
    let mut stack = args(props, width_only());
    stack.children = Some(RefCell::new(vec![
        row(),
        pax_runtime::ConditionalInstance::instantiate(branch),
        row(),
    ]));
    let (mut engine, _, outer) = scene(true, vec![StackerInstance::instantiate(stack)]);
    tick(&mut engine);
    let stack = outer.children.get()[0].clone();
    let footer = stack.children.get().last().unwrap().clone();
    let footer_y = || footer.transform_and_bounds.get().transform.m[5];
    assert_eq!(footer_y(), 34.);
    assert_eq!(stack.measured_size.get().unwrap().1, 62.);
    expanded.set(true);
    let patches = tick(&mut engine);
    let inner = stack.children.get()[1].clone();
    let text = inner.children.get()[0].clone();
    assert_eq!(footer_y(), 34.);
    assert_eq!(stack.measured_size.get().unwrap().1, 62.);
    respond(&text, measurement(&patches, true), 42.);
    tick(&mut engine);
    assert!(inner.is_preparing());
    assert_eq!(inner.subtree_layout_hull.get().forward_extent_y(), None);
    assert_eq!(footer_y(), 34.);
    let ctx = engine.runtime_context.clone();
    let (id, epoch, required) = ctx.ready_visible_groups().pop().unwrap();
    assert_eq!(required, [text.id.0]);
    assert!(ctx.open_visible_group(id, epoch));
    tick(&mut engine);
    assert_eq!(footer_y(), 86.);
    assert_eq!(stack.measured_size.get().unwrap().1, 114.);
    assert_eq!(inner.presentation_bounds().get().1, 46.);
    expanded.set(false);
    tick(&mut engine);
    assert_eq!(footer_y(), 34.);
    assert_eq!(footer.attached.get(), 1);
}
