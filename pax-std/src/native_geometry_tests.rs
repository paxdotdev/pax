use crate::core::{event_blocker::*, frame::*, group::*, mask::*, scroller::*, text::*};
use crate::drawing::rectangle::{Rectangle, RectangleInstance};
use crate::forms::{
    button::*, checkbox::*, dropdown::*, photo_picker::*, radio_list::*, slider::*, textbox::*,
};
use crate::media::{native_image::*, native_video::*, youtube_video::*};
use pax_message::NativeMessage;
use pax_runtime::api::pax_value::ToFromPaxAny;
use pax_runtime::api::{CommonProperties, NativeLiquidGlassScope, Platform, Size, OS};
use pax_runtime::{
    CommonPropertiesInit, ComponentInstance, ExpandedNode, InstanceNode, InstantiationArgs,
    PropertiesInit, PropertiesScopeInit, RuntimeContext,
};
use std::{cell::RefCell, rc::Rc};

mod deferred;

fn args<T: ToFromPaxAny + Clone + 'static>(
    props: T,
    common: CommonProperties,
) -> InstantiationArgs {
    InstantiationArgs {
        prototypical_common_properties: CommonPropertiesInit::Factory(Box::new(move |_, _| {
            Some(Rc::new(RefCell::new(common.clone())))
        })),
        prototypical_properties: PropertiesInit::Factory(Box::new(move |_, _| {
            Some(Rc::new(RefCell::new(props.clone().to_pax_any())))
        })),
        properties_scope: PropertiesScopeInit::None,
        handler_registry: None,
        children: None,
        component_template: None,
        component_settings: None,
        component_camera: None,
        template_node_identifier: None,
        template_node_type_id: None,
        template_node_selector_info: None,
        transition_config: Default::default(),
    }
}

fn child_common() -> CommonProperties {
    let common = CommonProperties::default();
    common.width.set(Some(Size::Percent(50.into())));
    common.height.set(Some(Size::Percent(50.into())));
    common
}

#[test]
fn independent_mixed_cells_retain_their_native_content_until_their_ancestors_open() {
    use crate::layout::stacker::{Stacker, StackerInstance};
    use pax_runtime::{PaxEngine, Slot, SlotInstance};

    let text = || TextInstance::instantiate(args(Text::default(), child_common()));
    let canvas = || RectangleInstance::instantiate(args(Rectangle::default(), child_common()));
    for (cells, passes_content, child_first) in [
        (true, false, false),
        (true, false, true),
        (true, true, false),
        (false, false, false),
    ] {
        let mut item = args(Group::default(), child_common());
        let mut template: Vec<Rc<dyn InstanceNode>> = vec![text(), canvas()];
        if passes_content {
            let mut slot = args(Group::default(), child_common());
            slot.prototypical_properties = PropertiesInit::Factory(Box::new(|_, existing| {
                existing
                    .is_none()
                    .then(|| Rc::new(RefCell::new(Slot::default().to_pax_any())))
            }));
            template.push(SlotInstance::instantiate(slot));
            item.children = Some(RefCell::new(vec![text()]));
        }
        item.component_template = Some(RefCell::new(template));
        let children: Vec<Rc<dyn InstanceNode>> =
            vec![text(), canvas(), ComponentInstance::instantiate(item)];
        let container: Rc<dyn InstanceNode> = if cells {
            let mut stack = args(Stacker::default(), child_common());
            stack.children = Some(RefCell::new(children));
            StackerInstance::instantiate(stack)
        } else {
            let mut group = args(Group::default(), child_common());
            group.children = Some(RefCell::new(children));
            GroupInstance::instantiate(group)
        };
        let common = child_common();
        common.x.set(Some(Size::Pixels(1200.into())));
        let mut section = args(Group::default(), common);
        section.component_template = Some(RefCell::new(vec![container]));
        let mut root = args(Group::default(), Default::default());
        root.component_template = Some(RefCell::new(vec![ComponentInstance::instantiate(section)]));
        let ctx = Rc::new(crate::test_support::runtime_context_with_target(
            (320., 240.),
            Platform::Web,
            OS::Mac,
        ));
        let mut engine = PaxEngine {
            runtime_context: ctx.clone(),
            root_expanded_node: None,
            scroller_tiling_policy: Default::default(),
        };
        engine.enable_resumable_startup();
        engine.hold_presentation();
        ctx.configure_visible_groups(true);
        let root = engine.mount_root_component(ComponentInstance::instantiate(root));
        for _ in 0..200 {
            engine.service_startup(0., || 0.);
            if engine.accept_startup_measurements() {
                break;
            }
        }
        assert!(engine.begin_background_mounting());
        engine.publish_presentation();
        for _ in 0..100 {
            let pending = engine.service_background_mounts(0., || 0.);
            engine.tick();
            if !pending {
                break;
            }
        }
        let mut ready = ctx.ready_visible_groups();
        let section = root.children.get()[0].id.to_u32();
        ready.sort_by_key(|(id, _, _)| (*id == section) == child_first);
        let ids: Vec<_> = ready
            .iter()
            .flat_map(|(_, _, ids)| ids.iter().copied())
            .collect();
        assert_eq!(ids.len(), if passes_content { 3 } else { 2 });
        assert_eq!(ctx.hidden_native_group_members(&ids), ids);
        if cells && !passes_content {
            assert_eq!(ready.len(), 2);
            assert_eq!(ready[0].2.len(), 1);
            assert_eq!(ready[1].2.len(), 1);
            let (id, epoch, _) = &ready[0];
            assert!(ctx.open_visible_group(*id, *epoch));
            engine.tick();
            let expected = if child_first { &ids } else { &ready[1].2 };
            assert_eq!(&ctx.hidden_native_group_members(&ids), expected);
            ready.remove(0);
        }
        assert_eq!(ready.len(), 1);
        let (id, epoch, _) = &ready[0];
        assert!(ctx.open_visible_group(*id, *epoch));
        engine.tick();
        assert!(ctx.hidden_native_group_members(&ids).is_empty());
    }
}

#[test]
fn web_startup_group_transfer_keeps_native_parent_clip_and_observed_hits() {
    assert_web_startup_group_transfer(false);
}

#[test]
fn web_startup_group_transfer_with_dom_measurements_keeps_clip_and_observed_hits() {
    assert_web_startup_group_transfer(true);
}

fn assert_web_startup_group_transfer(dom_measurements: bool) {
    use pax_runtime::properties::input_capture::InputPublisher;
    use pax_runtime::PaxEngine;
    use std::collections::HashMap;

    let bounds = |x: i32, y: i32, w: i32, h: i32| {
        let cp = CommonProperties::default();
        cp.x.set(Some(Size::Pixels(x.into())));
        cp.y.set(Some(Size::Pixels(y.into())));
        cp.width.set(Some(Size::Pixels(w.into())));
        cp.height.set(Some(Size::Pixels(h.into())));
        cp
    };
    let host = |w: i32, h: i32| {
        let props = ScrollerHost::default();
        props.scroll_width.set(Size::Pixels(w.into()));
        props.scroll_height.set(Size::Pixels(h.into()));
        props.corner_radius.set(16.);
        props
    };
    let rect = |cp| RectangleInstance::instantiate(args(Rectangle::default(), cp));
    let mut rail = args(host(240, 96), bounds(0, 40, 160, 96));
    rail.children = Some(RefCell::new(vec![rect(bounds(30, 0, 160, 96))]));
    // Keep the new parent outside the initial viewport, so only the rail
    // receives an island on the first pass.
    let mut page = args(host(96, 200), bounds(800, 0, 96, 80));
    page.children = Some(RefCell::new(vec![GroupInstance::instantiate(args(
        Group::default(),
        bounds(0, 0, 160, 200),
    ))]));
    let mut frame = args(Frame::default(), bounds(0, 0, 320, 240));
    frame.children = Some(RefCell::new(vec![
        ScrollerHostInstance::instantiate(rail),
        ScrollerHostInstance::instantiate(page),
        rect(bounds(0, 0, 320, 240)),
    ]));
    let mut app = args(Group::default(), Default::default());
    app.component_template = Some(RefCell::new(vec![FrameInstance::instantiate(frame)]));
    let ctx = Rc::new(crate::test_support::runtime_context_with_target(
        (320., 240.),
        Platform::Web,
        OS::Mac,
    ));
    assert!(ctx.globals().renderer_is_gpu);
    if dom_measurements {
        ctx.enable_dom_scroller_measurements();
    }
    let mut engine = PaxEngine {
        runtime_context: ctx.clone(),
        root_expanded_node: None,
        scroller_tiling_policy: Default::default(),
    };
    engine.enable_resumable_startup();
    engine.retain_startup_scroller_layers();
    engine.hold_presentation();
    let root = engine.mount_root_component(ComponentInstance::instantiate(app));
    for _ in 0..200 {
        engine.service_startup(0., || 0.);
        if engine.accept_startup_measurements() {
            break;
        }
    }
    assert!(engine.begin_background_mounting());
    engine.publish_presentation();
    let frame = root.children.get()[0].clone();
    let children = frame.children.get();
    let (inner, outer, back) = (&children[0], &children[1], &children[2]);
    let front = inner.children.get()[0].clone();
    assert_eq!(inner.parent_frame.get(), Some(frame.id));
    assert_eq!(inner.browser_content_layer_id.get(), Some(1));
    assert_eq!(outer.attached.get(), 0);
    let rebuilds = ctx.occlusion_stats().rebuilds;
    ctx.take_native_messages();

    // Admit the Group and transfer the live rail before the next settlement.
    outer
        .get_common_properties()
        .borrow()
        .x
        .set(Some(Size::Pixels(0.into())));
    assert!(engine.service_background_mounts(1., || 0.));
    let app = root.get_node_context(&ctx).app_root().unwrap();
    let siblings = app.content_children().one().unwrap().content_children();
    let group = siblings.nth(1).unwrap().content_children().one().unwrap();
    siblings
        .nth(0)
        .unwrap()
        .move_to_append_child(&group)
        .unwrap();
    let messages = engine.tick();
    assert_eq!(ctx.occlusion_stats().rebuilds, rebuilds);
    assert_eq!(ctx.get_layer_scroller_owner(2), Some(outer.id));
    assert_eq!(ctx.get_layer_scroller_owner(1), Some(inner.id));
    assert_eq!(inner.occlusion.get().render_layer_id, 2);
    assert_eq!(inner.parent_frame.get(), Some(outer.id));
    assert_eq!(front.occlusion.get().render_layer_id, 1);
    let mut parent = None;
    let mut clip = None;
    for message in messages {
        if let NativeMessage::ScrollerUpdate(p) = message {
            if p.id == inner.id.to_u32() {
                assert!(p.content_layer_id.is_none());
                parent = p.parent_frame.or(parent);
                clip = p.presented_clip_bounds.or(clip);
            }
        }
    }
    assert_eq!(parent, Some(Some(outer.id.to_u32())));
    assert_eq!(clip, Some([0., 40., 96., 80.]));

    let view = InputPublisher::default().capture(&ctx).unwrap();
    let identity = |id| view.scroll_hosts().find(|host| host.id == id).unwrap();
    let x = (identity(inner.id.to_u32()), (30., 0.));
    let y = (identity(outer.id.to_u32()), (0., 20.));
    let first = |point: (f64, f64), offsets: &HashMap<_, _>| {
        view.hit_targets(point.into(), offsets, false).unwrap()[0]
            .identity
            .id
    };
    for offset in [x, y] {
        assert_eq!(first((8., 28.), &HashMap::from([offset])), back.id.to_u32());
    }
    let both = HashMap::from([x, y]);
    for point in [(8., 28.), (88., 72.)] {
        assert_eq!(first(point, &both), front.id.to_u32());
    }
    // Each point is inside both boxes but outside a different rounded clip.
    for point in [(1., 21.), (95., 79.)] {
        assert_eq!(first(point, &both), back.id.to_u32());
    }

    // The transfer above must publish the new parent and clip in either mode.
    // Only the subsequent inherited scroll can rely on the DOM alone.
    ctx.update_scroller_surface_scroll(outer.id.to_u32(), 0., 20., 0., 20.);
    let inherited_clip = engine.tick().into_iter().find_map(|message| match message {
        NativeMessage::ScrollerUpdate(p) if p.id == inner.id.to_u32() => p.presented_clip_bounds,
        _ => None,
    });
    let expected_clip = (!dom_measurements).then_some([0., 20., 96., 80.]);
    assert_eq!(inherited_clip, expected_clip);
}

struct Fixture {
    context: Rc<RuntimeContext>,
    _root: Rc<ExpandedNode>,
    parent: CommonProperties,
    node: Rc<ExpandedNode>,
}

impl Fixture {
    fn mount(instance: Rc<dyn InstanceNode>) -> Self {
        Self::mount_on(instance, Platform::Web, OS::Mac, true)
    }

    fn mount_on(instance: Rc<dyn InstanceNode>, platform: Platform, os: OS, gpu: bool) -> Self {
        let context = Rc::new(crate::test_support::runtime_context_with_target(
            (320.0, 240.0),
            platform,
            os,
        ));
        context.edit_globals(|globals| globals.renderer_is_gpu = gpu);
        let parent = CommonProperties::default();
        let mut parent_args = args(Group::default(), parent.clone());
        parent_args.children = Some(RefCell::new(vec![instance]));
        let mut root_args = args(Group::default(), CommonProperties::default());
        root_args.component_template =
            Some(RefCell::new(vec![GroupInstance::instantiate(parent_args)]));
        let root =
            ExpandedNode::initialize_root(ComponentInstance::instantiate(root_args), &context);
        root.recurse_update(&context);
        context.drain_node_effects();
        let node = root.children.get()[0].children.get()[0].clone();
        context.take_native_messages();
        Self {
            context,
            _root: root,
            parent,
            node,
        }
    }

    fn messages(&self) -> Vec<NativeMessage> {
        // Deliberately do not mutate the leaf, dirty its occlusion, or run a
        // full frame: inherited geometry must wake the native patch listener.
        self.context.drain_node_effects();
        self.context.take_native_messages()
    }
}

#[test]
fn native_frame_publishes_the_last_parent_pose_in_a_property_drain() {
    use pax_runtime::api::LocalProperty;

    let fixture = Fixture::mount(FrameInstance::instantiate(args(
        Frame::default(),
        child_common(),
    )));
    let final_x = LocalProperty::new(0.);
    let writer = LocalProperty::computed(
        {
            let x = fixture.parent.x.clone();
            let final_x = final_x.clone();
            move || x.set(Some(Size::Pixels(final_x.get().into())))
        },
        &[final_x.untyped()],
    );
    fixture
        .context
        .register_node_effect_property(fixture.node.id, &writer);
    fixture.messages();
    for (first, last) in [(35., 35.5), (35.5, 35.), (36., 36.5)] {
        fixture.parent.x.set(Some(Size::Pixels(first.into())));
        final_x.set(last);
        let last_patch = fixture
            .messages()
            .into_iter()
            .filter_map(|message| {
                if let NativeMessage::FrameUpdate(p) = message {
                    if p.id == fixture.node.id.to_u32() {
                        return p.transform;
                    }
                }
                None
            })
            .last();
        let actual = fixture
            .context
            .native_presentation_matrix_for_node(&fixture.node);
        assert_eq!(actual[4], last);
        assert_eq!(last_patch.as_ref(), Some(&actual));
    }
}

#[test]
fn mask_publishes_one_settled_clip_and_preserves_synchronous_source_reads() {
    use kurbo::Shape;
    use pax_runtime::api::{bez_path_to_svg_path_data, Color, LocalProperty};

    let source_common = CommonProperties::default();
    let source = Rectangle::default();
    source.fill.set(vec![Color::WHITE.into()]);
    let mut mask_args = args(Mask::default(), CommonProperties::default());
    mask_args.children = Some(RefCell::new(vec![
        RectangleInstance::instantiate(args(Rectangle::default(), child_common())),
        RectangleInstance::instantiate(args(source, source_common.clone())),
    ]));
    let mask = MaskInstance::instantiate(mask_args);
    let fixture = Fixture::mount(mask.clone());
    let _graph = fixture.context.property_graph.enter();
    let content = fixture.node.children.get()[0].clone();
    let revision = || {
        fixture
            .context
            .canvas_geometry_for_node(&content)
            .local_paint_revision
    };
    let final_x = LocalProperty::new(0.);
    let writer = LocalProperty::computed(
        {
            let x = source_common.x.clone();
            let final_x = final_x.clone();
            move || x.set(Some(Size::Pixels(final_x.get().into())))
        },
        &[final_x.untyped()],
    );
    fixture
        .context
        .register_node_effect_property(fixture.node.id, &writer);
    fixture.messages();
    let initial_revision = revision();
    source_common.x.set(Some(Size::Pixels(5.into())));
    let clip = || mask.resolve_effect_clip_path(&fixture.node).unwrap();
    assert_eq!(clip().bounding_box().x0, 5.);
    final_x.set(15.);
    fixture.context.clear_canvas_node_dirty(&content.id);
    let paths: Vec<_> = fixture
        .messages()
        .into_iter()
        .filter_map(|message| match message {
            NativeMessage::FrameUpdate(p) if p.id == fixture.node.id.to_u32() => p.clip_path,
            _ => None,
        })
        .collect();
    assert_eq!(clip().bounding_box().x0, 15.);
    assert_eq!(paths, [bez_path_to_svg_path_data(&clip())]);
    assert!(fixture.context.is_canvas_node_dirty(&content.id));
    assert_eq!(revision(), initial_revision);

    // A real edit to the visible leaf must still win in the same drain.
    final_x.set(20.);
    content.with_properties_unwrapped(|r: &mut Rectangle| r.fill.set(vec![Color::RED.into()]));
    fixture.messages();
    assert_eq!(clip().bounding_box().x0, 20.);
    assert_ne!(revision(), initial_revision);
}

#[test]
fn leaving_an_empty_alpha_mask_redraws_without_a_native_clip_patch() {
    let props = Mask::default();
    props.alpha.set(true);
    let mut mask_args = args(props.clone(), CommonProperties::default());
    mask_args.children = Some(RefCell::new(vec![
        RectangleInstance::instantiate(args(Rectangle::default(), child_common())),
        GroupInstance::instantiate(args(Group::default(), child_common())),
    ]));
    let fixture = Fixture::mount(MaskInstance::instantiate(mask_args));
    let _graph = fixture.context.property_graph.enter();
    let content = fixture.node.children.get()[0].clone();
    for alpha in [false, true] {
        fixture.context.clear_canvas_node_dirty(&content.id);
        props.alpha.set(alpha);
        let messages = fixture.messages();
        assert!(fixture.context.is_canvas_node_dirty(&content.id));
        assert!(messages.iter().all(|m| !matches!(m,
            NativeMessage::FrameUpdate(p) if p.id == fixture.node.id.to_u32())));
    }
}

#[test]
fn link_measures_projected_content_only_for_implicit_autosized_axes() {
    use crate::core::link::Link;
    use pax_engine::api::properties::property_outbound_debug_names;
    use pax_runtime::{Slot, SlotInstance};

    let px = |n: i32| Some(Size::Pixels(n.into()));
    let child = CommonProperties::default();
    child.width.set(px(40));
    child.height.set(px(24));
    let common = CommonProperties::default();
    common.width.set(px(120));
    common.height.set(px(48));
    let mut link = Link::default();
    link.autosize.set(true);
    let mut link_args = args(link.clone(), common.clone());
    link_args.children = Some(RefCell::new(vec![RectangleInstance::instantiate(args(
        Rectangle::default(),
        child.clone(),
    ))]));
    let mut slot_args = args(Group::default(), CommonProperties::default());
    slot_args.prototypical_properties = PropertiesInit::Factory(Box::new(|_, _| {
        Some(Rc::new(RefCell::new(Slot::default().to_pax_any())))
    }));
    link_args.component_template = Some(RefCell::new(vec![SlotInstance::instantiate(slot_args)]));
    let fixture = Fixture::mount(ComponentInstance::instantiate(link_args));
    let _graph = fixture.context.property_graph.enter();
    let ctx = fixture.node.get_node_context(&fixture.context);
    let hull = ctx.received_children.get()[0].subtree_layout_hull.untyped();
    let hull_subscriptions = || property_outbound_debug_names(&hull).len();
    let initial_subscriptions = hull_subscriptions();
    link.on_mount(&ctx);
    fixture.context.drain_node_effects();
    assert_eq!(link._projected_children.get(), 1);
    assert_eq!(fixture.node.measured_size.get(), None);
    assert_eq!(hull_subscriptions(), initial_subscriptions);

    child.height.set(px(35));
    link.autosize_y.set(Some(false));
    common.height.set(None);
    fixture.context.drain_node_effects();
    assert_eq!(fixture.node.measured_size.get(), None);
    fixture.parent.height.set(px(200));
    assert_eq!(fixture.node.transform_and_bounds.get().bounds, (120., 200.));

    link.autosize_y.set(Some(true));
    fixture.context.drain_node_effects();
    assert_eq!(fixture.node.measured_size.get(), Some((120., 35.)));
    assert!(hull_subscriptions() > initial_subscriptions);
    child.height.set(px(46));
    fixture.context.drain_node_effects();
    assert_eq!(fixture.node.transform_and_bounds.get().bounds, (120., 46.));

    common.height.set(px(50));
    fixture.context.drain_node_effects();
    assert_eq!(fixture.node.measured_size.get(), None);
    assert_eq!(fixture.node.transform_and_bounds.get().bounds, (120., 50.));
    assert_eq!(hull_subscriptions(), initial_subscriptions);
}

#[test]
fn drawer_preview_keeps_its_padded_layout_width_during_motion() {
    let content = CommonProperties::default();
    content.width.set(Some(Size::Percent(100.into())));
    let fixture = Fixture::mount(GroupInstance::instantiate(args(Group::default(), content)));
    let _graph = fixture.context.property_graph.enter();
    fixture.parent.width.set(Some(Size::Pixels(320.into())));
    fixture.parent.padding_x.set(Some(Size::Pixels(20.into())));
    let mut host = crate::ExampleHost::default();
    let ctx = fixture.node.get_node_context(&fixture.context);
    assert_eq!(ctx.bounds_self.get().0, 280.);
    host.bind_preview_width(&ctx);
    let preview_width = host._preview_layout_width_px.local();
    assert_eq!(preview_width.get(), 280.);
    host._drawer_progress.local().set(0.5);
    assert_eq!(preview_width.get(), 280.);
    host._preview_reserved_width_px.local().set(80.);
    assert_eq!(preview_width.get(), 200.);
    fixture.parent.padding_x.set(Some(Size::Percent(10.into())));
    fixture.context.drain_node_effects();
    assert_eq!(preview_width.get(), 176.);
}

#[test]
fn primitive_autosize_binding_does_not_sample_world_pose() {
    use pax_runtime::api::properties::PropertyReadScope;

    let context = Rc::new(crate::test_support::runtime_context_with_target(
        (320., 240.),
        Platform::Web,
        OS::Mac,
    ));
    let _graph = context.property_graph.enter();
    let containers: Vec<Rc<dyn InstanceNode>> = vec![
        GroupInstance::instantiate(args(Group::default(), child_common())),
        FrameInstance::instantiate(args(Frame::default(), child_common())),
    ];
    let mut component = args(Group::default(), child_common());
    component.component_template = Some(RefCell::new(containers.clone()));
    let root = ExpandedNode::initialize_root(ComponentInstance::instantiate(component), &context);
    let children = root.children.get();
    assert_eq!(children.len(), containers.len());
    let sampled: Vec<_> = containers
        .into_iter()
        .zip(&children)
        .map(|(instance, node)| {
            assert!(!node.content_measurement_bound.get());
            let pose = node.transform_and_bounds.untyped().get_id();
            let scope = PropertyReadScope::enter(512);
            instance.update(node, &context);
            let reads = scope.finish().unwrap();
            assert!(node.content_measurement_bound.get());
            reads.iter().any(|property| property.get_id() == pose)
        })
        .collect();
    context.drain_node_effects();
    root.recurse_unmount(&context);
    assert_eq!(sampled, [false, false]);
}

fn check_settings_discovery(build: impl Fn(Option<Rc<dyn InstanceNode>>) -> Rc<dyn InstanceNode>) {
    use crate::core::import_settings::{ImportSettings, ImportSettingsInstance};
    use pax_manifest::{LiteralBlockDefinition, SettingsBlockElement, Token, TypeId};

    for with_import in [false, true] {
        let context = Rc::new(crate::test_support::runtime_context_with_target(
            (320., 240.),
            Platform::Web,
            OS::Mac,
        ));
        let _graph = context.property_graph.enter();
        context.enable_work_profiling();
        context.begin_work_profile();
        let import = with_import.then(|| {
            let mut theme = args(Group::default(), child_common());
            theme.component_settings = Some(vec![SettingsBlockElement::SelectorBlock(
                Token::new_without_location("Path".into()),
                LiteralBlockDefinition::new(Vec::new()),
            )]);
            let mut import = args(ImportSettings::default(), child_common());
            import.template_node_type_id = Some(TypeId::build_singleton(
                "pax_std::ImportSettings",
                Some("ImportSettings"),
            ));
            import.children = Some(RefCell::new(vec![ComponentInstance::instantiate(theme)]));
            ImportSettingsInstance::instantiate(import) as Rc<dyn InstanceNode>
        });
        let mut component = args(Group::default(), child_common());
        component.component_template = Some(RefCell::new(vec![build(import)]));
        let root =
            ExpandedNode::initialize_root(ComponentInstance::instantiate(component), &context);
        root.recurse_update(&context);
        context.drain_node_effects();
        let layers = root.imported_settings_layers.borrow().len();
        let report = context.take_work_profile().unwrap();
        root.recurse_unmount(&context);
        context.drain_node_effects();
        assert_eq!(layers, usize::from(with_import));
        assert_eq!(
            report
                .effect_categories
                .iter()
                .any(|(name, _)| name == "imported settings discovery"),
            with_import
        );
    }
}

#[test]
fn path_settings_discovery_follows_its_authored_children() {
    use crate::drawing::path::{Path, PathInstance};

    check_settings_discovery(|import| {
        let mut path = args(Path::default(), child_common());
        path.children = import.map(|child| RefCell::new(vec![child]));
        PathInstance::instantiate(path)
    });
}

#[test]
fn native_leaves_do_not_trigger_settings_discovery() {
    check_settings_discovery(|import| {
        let mut group = args(Group::default(), child_common());
        let mut children: Vec<Rc<dyn InstanceNode>> = vec![
            NativeImageInstance::instantiate(args(NativeImage::default(), child_common())),
            NativeVideoInstance::instantiate(args(NativeVideo::default(), child_common())),
            ButtonInstance::instantiate(args(Button::default(), child_common())),
        ];
        children.extend(import);
        group.children = Some(RefCell::new(children));
        GroupInstance::instantiate(group)
    });
}

#[test]
fn blocker_settings_discovery_follows_its_authored_children() {
    check_settings_discovery(|import| {
        let mut blocker = args(EventBlocker::default(), child_common());
        blocker.children = import.map(|child| RefCell::new(vec![child]));
        EventBlockerInstance::instantiate(blocker)
    });
}

#[test]
fn mask_settings_discovery_covers_content_and_detached_source() {
    for source in [false, true] {
        check_settings_discovery(|import| {
            let mut mask = args(Mask::default(), child_common());
            let mut children = Vec::<Rc<dyn InstanceNode>>::new();
            for is_source in [false, true] {
                let mut group = args(Group::default(), child_common());
                let mut content: Vec<Rc<dyn InstanceNode>> = vec![RectangleInstance::instantiate(
                    args(Rectangle::default(), child_common()),
                )];
                if is_source == source {
                    content.extend(import.clone());
                }
                group.children = Some(RefCell::new(content));
                children.push(GroupInstance::instantiate(group));
            }
            mask.children = Some(RefCell::new(children));
            MaskInstance::instantiate(mask)
        });
    }
}

#[cfg(feature = "shaders")]
#[test]
fn shader_settings_discovery_follows_its_authored_children() {
    use crate::shaders::glow::{Glow, GlowInstance};

    check_settings_discovery(|import| {
        let mut glow = args(Glow::default(), child_common());
        glow.children = import.map(|child| RefCell::new(vec![child]));
        GlowInstance::instantiate(glow)
    });
}

#[cfg(feature = "3d")]
#[test]
fn extruder_settings_discovery_follows_its_authored_sources() {
    use crate::{Extruder, ExtruderInstance};

    check_settings_discovery(|import| {
        // An import is not a sweepable shape, but discovery must still see it
        // in the authored sidecar. A real sweep creates only inert draw leaves.
        let source = import.unwrap_or_else(|| {
            let rect = Rectangle::default();
            rect.fill.set(vec![pax_runtime::api::Color::RED.into()]);
            RectangleInstance::instantiate(args(rect, child_common()))
        });
        let mut extruder = args(Extruder::default(), child_common());
        extruder.children = Some(RefCell::new(vec![source]));
        ExtruderInstance::instantiate(extruder)
    });
}

#[test]
fn settings_importer_keeps_current_geometry_for_explicit_queries() {
    use crate::core::import_settings::{ImportSettings, ImportSettingsInstance};
    use pax_runtime::api::math::Point2;

    let common = CommonProperties::default();
    common.width.set(Some(Size::Pixels(30.into())));
    common.height.set(Some(Size::Pixels(20.into())));
    let importer = ImportSettingsInstance::instantiate(args(ImportSettings::default(), common));
    let mut scroller = args(ScrollerHost::default(), CommonProperties::default());
    scroller.children = Some(RefCell::new(vec![importer]));
    let fixture = Fixture::mount(ScrollerHostInstance::instantiate(scroller));
    let mut engine = pax_runtime::PaxEngine {
        runtime_context: fixture.context.clone(),
        root_expanded_node: Some(fixture._root.clone()),
        scroller_tiling_policy: Default::default(),
    };
    engine.tick();
    let importer = fixture.node.children.get()[0].clone();
    let hits = |x, include_invisible| {
        fixture
            .context
            .get_elements_beneath_ray(
                Some(fixture._root.clone()),
                Point2::new(x, 10.),
                false,
                vec![],
                include_invisible,
            )
            .iter()
            .any(|node| node.id == importer.id)
    };
    assert!(hits(15., true));
    fixture.parent.x.set(Some(Size::Pixels(70.into())));
    let pose = importer.presentation_transform_and_bounds.get();
    assert_eq!(kurbo::Affine::from(pose.transform).translation().x, 70.);
    engine.tick();
    assert!(!hits(15., true));
    assert!(hits(85., true));
    assert!(!hits(85., false));
}

#[derive(Debug)]
struct GeometryPatch {
    transform: Option<Vec<f64>>,
    width: Option<f64>,
    height: Option<f64>,
}

fn exercise_inherited_geometry(
    fixture: Fixture,
    extract: impl Fn(NativeMessage, u32) -> Option<GeometryPatch>,
) {
    let id = fixture.node.id.to_u32();
    let check = |expect_transform: bool, expect_size: bool| {
        let patches: Vec<_> = fixture
            .messages()
            .into_iter()
            .filter_map(|m| extract(m, id))
            .collect();
        assert!(
            !patches.is_empty(),
            "ancestor-only change did not emit a native patch"
        );
        let expected = fixture
            .context
            .native_presentation_matrix_for_node(&fixture.node);
        let bounds = fixture.node.presentation_transform_and_bounds.get().bounds;
        if expect_transform {
            assert!(
                patches
                    .iter()
                    .any(|p| p.transform.as_ref() == Some(&expected)),
                "{patches:?}"
            );
        }
        if expect_size {
            assert!(
                patches
                    .iter()
                    .any(|p| p.width == Some(bounds.0) && p.height == Some(bounds.1)),
                "{patches:?}"
            );
        }
        assert!(
            fixture
                .messages()
                .into_iter()
                .all(|m| extract(m, id).is_none()),
            "unchanged geometry must not resend patches"
        );
    };

    // Includes returning a fixed nav from its initially offscreen position.
    for y in [-96.0, 0.0, 45.0] {
        fixture.parent.y.set(Some(Size::Pixels(y.into())));
        check(true, false);
    }
    fixture.parent.scale_x.set(Some(Size::Percent(150.into())));
    fixture.parent.scale_y.set(Some(Size::Percent(75.into())));
    check(true, false);

    #[cfg(feature = "3d")]
    {
        fixture
            .parent
            .rotate_y
            .set(Some(pax_runtime::api::Rotation::Degrees(25.into())));
        check(true, false);
    }

    fixture
        .context
        .globals()
        .viewport
        .update(|v| v.bounds = (688.0, 900.0));
    check(false, true);
    fixture.parent.width.set(Some(Size::Pixels(200.into())));
    fixture.parent.height.set(Some(Size::Pixels(160.into())));
    check(false, true);
}

macro_rules! native_geometry_test {
    ($name:ident, $instance:ident, $props:ident, $message:ident) => {
        #[test]
        fn $name() {
            let instance = $instance::instantiate(args($props::default(), child_common()));
            exercise_inherited_geometry(Fixture::mount(instance), |message, id| match message {
                NativeMessage::$message(p) if p.id == id => Some(GeometryPatch {
                    transform: p.transform,
                    width: p.size_x,
                    height: p.size_y,
                }),
                _ => None,
            });
        }
    };
}

native_geometry_test!(
    text_follows_inherited_geometry,
    TextInstance,
    Text,
    TextUpdate
);
native_geometry_test!(
    image_follows_inherited_geometry,
    NativeImageInstance,
    NativeImage,
    NativeImageUpdate
);
native_geometry_test!(
    native_video_follows_inherited_geometry,
    NativeVideoInstance,
    NativeVideo,
    NativeVideoUpdate
);
native_geometry_test!(
    video_follows_inherited_geometry,
    YoutubeVideoInstance,
    YoutubeVideo,
    YoutubeVideoUpdate
);
native_geometry_test!(
    button_follows_inherited_geometry,
    ButtonInstance,
    Button,
    ButtonUpdate
);
native_geometry_test!(
    checkbox_follows_inherited_geometry,
    CheckboxInstance,
    Checkbox,
    CheckboxUpdate
);
native_geometry_test!(
    dropdown_follows_inherited_geometry,
    DropdownInstance,
    Dropdown,
    DropdownUpdate
);
native_geometry_test!(
    radio_list_follows_inherited_geometry,
    RadioListInstance,
    RadioList,
    RadioListUpdate
);
native_geometry_test!(
    slider_follows_inherited_geometry,
    SliderInstance,
    Slider,
    SliderUpdate
);
native_geometry_test!(
    textbox_follows_inherited_geometry,
    TextboxInstance,
    Textbox,
    TextboxUpdate
);
native_geometry_test!(
    photo_picker_follows_inherited_geometry,
    PhotoPickerInputInstance,
    PhotoPickerInput,
    PhotoPickerUpdate
);
native_geometry_test!(
    event_blocker_follows_inherited_geometry,
    EventBlockerInstance,
    EventBlocker,
    EventBlockerUpdate
);
native_geometry_test!(
    frame_follows_inherited_geometry,
    FrameInstance,
    Frame,
    FrameUpdate
);
native_geometry_test!(
    scroller_follows_inherited_geometry,
    ScrollerHostInstance,
    ScrollerHost,
    ScrollerUpdate
);

#[test]
fn native_video_scrubbing_preserves_the_source_and_releases_playback() {
    let context = Rc::new(crate::test_support::runtime_context_with_target(
        (320., 240.),
        Platform::Web,
        OS::Mac,
    ));
    let _graph = context.property_graph.enter();
    let props = NativeVideo::default();
    props.url.set("assets/clip.mp4".into());
    props.poster.set("assets/poster.jpg".into());
    props.fit.set(crate::ImageFit::Paint);
    props.autoplay.set(true);
    props.muted.set(true);
    props.looping.set(true);
    let video = NativeVideoInstance::instantiate(args(props.clone(), child_common()));
    let mut root_args = args(Group::default(), CommonProperties::default());
    root_args.component_template = Some(RefCell::new(vec![video]));
    let root = ExpandedNode::initialize_root(ComponentInstance::instantiate(root_args), &context);
    root.recurse_update(&context);
    let id = root.children.get()[0].id.to_u32();
    let messages = || {
        context.drain_node_effects();
        context.take_native_messages()
    };
    let initial = messages();
    assert!(initial.iter().any(|m| matches!(m,
        NativeMessage::NativeVideoCreate(p) if p.id == id)));
    let first = initial
        .iter()
        .find_map(|m| match m {
            NativeMessage::NativeVideoUpdate(p) if p.id == id => Some(p),
            _ => None,
        })
        .expect("initial video patch");
    assert_eq!(first.url.as_deref(), Some("assets/clip.mp4"));
    assert_eq!(first.poster.as_deref(), Some("assets/poster.jpg"));
    assert_eq!(first.fit, Some("cover"));
    assert_eq!(first.autoplay, Some(true));
    assert_eq!(first.muted, Some(true));
    assert_eq!(first.looping, Some(true));
    assert_eq!(first.controls, Some(false));
    assert_eq!(first.time, Some(-1.));

    let update = || {
        let mut changes = messages().into_iter().filter_map(|m| match m {
            NativeMessage::NativeVideoUpdate(p) if p.id == id => Some(p),
            _ => None,
        });
        let patch = changes.next();
        assert!(changes.next().is_none());
        patch
    };
    for (input, expected) in [
        (Some(1.25), 1.25),
        (Some(-0.1), 0.),
        (Some(2.), 2.),
        (Some(f64::NAN), 0.),
        (None, -1.),
    ] {
        props.time.set(input);
        let patch = update().expect("changed seek time");
        assert_eq!(patch.time, Some(expected));
        assert!(patch.url.is_none() && patch.poster.is_none() && patch.transform.is_none());
        props.time.set(input);
        assert!(update().is_none());
    }
    props.time.set(Some(0.5));
    props.poster.set(String::new());
    props.controls.set(true);
    let patch = update().unwrap();
    assert_eq!(patch.poster.as_deref(), Some(""));
    assert_eq!(patch.controls, Some(true));
    assert_eq!(patch.time, Some(0.5));
    assert!(patch.url.is_none());
    props.url.set("assets/next.mp4".into());
    let patch = update().unwrap();
    assert_eq!(patch.url.as_deref(), Some("assets/next.mp4"));
    assert!(patch.time.is_none());
    root.recurse_unmount(&context);
    assert!(messages().iter().any(|m| matches!(m,
        NativeMessage::NativeVideoDelete(deleted) if *deleted == id)));
    props.time.set(Some(3.));
    assert!(update().is_none());
}

#[test]
fn glass_group_follows_inherited_geometry() {
    for os in [OS::IPhone, OS::IPad, OS::Mac] {
        let fixture = Fixture::mount_on(
            GroupInstance::instantiate(args(Group::default(), child_common())),
            Platform::Native,
            os,
            true,
        );
        fixture
            .node
            .liquid_glass_scope
            .set(Some(NativeLiquidGlassScope::default()));
        fixture.messages();
        assert!(!fixture.node.has_shader_backing());
        exercise_inherited_geometry(fixture, |message, id| match message {
            NativeMessage::GlassSurfaceUpdate(p) if p.id == id => Some(GeometryPatch {
                transform: p.transform,
                width: p.size_x,
                height: p.size_y,
            }),
            _ => None,
        });
    }
}

#[test]
fn glass_group_requires_both_gpu_and_shaders() {
    for (platform, os) in [(Platform::Native, OS::Linux), (Platform::Web, OS::IPhone)] {
        for gpu in [false, true] {
            let fixture = Fixture::mount_on(
                GroupInstance::instantiate(args(Group::default(), child_common())),
                platform,
                os,
                gpu,
            );
            assert!(!fixture.node.has_shader_backing());
            fixture
                .node
                .liquid_glass_scope
                .set(Some(NativeLiquidGlassScope::default()));
            fixture.messages();
            assert_eq!(
                fixture.node.has_shader_backing(),
                gpu && cfg!(feature = "shaders")
            );
        }
    }
}

#[cfg(feature = "shaders")]
mod compositor_overlays {
    use super::*;
    use crate::core::liquid_glass::{LiquidGlass, LiquidGlassInstance};
    use crate::core::overlay::{Overlay, OverlayInstance};
    use pax_runtime::api::{CompositorEffect, Layer, LiquidGlassVariant};
    use pax_runtime::{BaseInstance, InstanceFlags, PaxEngine};

    fn mount(child: Rc<dyn InstanceNode>) -> (PaxEngine, Rc<ExpandedNode>) {
        let mut overlay = args(Overlay::default(), Default::default());
        overlay.children = Some(RefCell::new(vec![child]));
        let mut app = args(Group::default(), Default::default());
        app.component_template = Some(RefCell::new(vec![OverlayInstance::instantiate(overlay)]));
        let mut engine = PaxEngine {
            runtime_context: Rc::new(crate::test_support::runtime_context_with_target(
                (320., 240.),
                Platform::Web,
                OS::Mac,
            )),
            root_expanded_node: None,
            scroller_tiling_policy: Default::default(),
        };
        let root = engine.mount_root_component(ComponentInstance::instantiate(app));
        let child = root.children.get()[0].children.get()[0].clone();
        (engine, child)
    }

    #[test]
    fn glass_sends_a_field_on_mount_and_resize_but_only_placement_on_motion() {
        let glass = LiquidGlass::default();
        let group = Group::default();
        group.corner_radius.set(12.);
        let common = child_common();
        let mut scope = args(glass.clone(), Default::default());
        scope.children = Some(RefCell::new(vec![GroupInstance::instantiate(args(
            group,
            common.clone(),
        ))]));
        let (mut engine, scope) = mount(LiquidGlassInstance::instantiate(scope));
        let initial = engine.tick();
        let surface = scope.children.get()[0].clone();
        let id = surface.id.to_u32();
        assert!(surface.has_compositor_backing());
        assert!(!surface.has_shader_backing());
        assert!(!engine.runtime_context.layer_has_canvas_drawables(0));
        let created = |messages: &[NativeMessage]| {
            messages
                .iter()
                .filter(|m| matches!(m, NativeMessage::CompositorSurfaceCreate(p) if p.id == id))
                .count()
        };
        let deleted = |messages: &[NativeMessage]| {
            messages
                .iter()
                .filter(|m| matches!(m, NativeMessage::CompositorSurfaceDelete(n) if *n == id))
                .count()
        };
        let field_size = |messages: &[NativeMessage]| {
            messages.iter().find_map(|message| match message {
                NativeMessage::CompositorSurfaceUpdate(p) if p.id == id => {
                    let field = p.effect.as_ref()?.displacement.as_ref()?.as_ref()?;
                    assert_eq!(field.rg.len(), (field.width * field.height * 2) as usize);
                    assert!(field.scale > 0.);
                    Some((field.width, field.height))
                }
                _ => None,
            })
        };
        assert_eq!(created(&initial), 1);
        let original = field_size(&initial).expect("initial lens field");

        common.y.set(Some(Size::Pixels(14.into())));
        let moved = engine.tick();
        assert!(moved.iter().any(|m| matches!(m,
            NativeMessage::CompositorSurfaceUpdate(p) if p.id == id && p.transform.is_some())));
        assert!(!moved.iter().any(|m| matches!(m,
            NativeMessage::CompositorSurfaceUpdate(p) if p.id == id && p.effect.is_some())));
        common.width.set(Some(Size::Pixels(90.into())));
        assert_ne!(
            field_size(&engine.tick()).expect("resized lens field"),
            original
        );

        glass.variant.set(LiquidGlassVariant::Clear);
        assert!(engine.tick().iter().any(|m| matches!(m,
            NativeMessage::CompositorSurfaceUpdate(p) if p.id == id &&
            p.effect.as_ref().is_some_and(|e| e.blur < 2. && e.displacement.is_none())
        )));
        glass.enabled.set(false);
        assert_eq!(deleted(&engine.tick()), 1);
        assert!(!surface.has_compositor_backing() && !surface.has_shader_backing());
        glass.enabled.set(true);
        let restored = engine.tick();
        assert_eq!(created(&restored), 1);
        assert!(field_size(&restored).is_some());
        engine.unmount();
        assert_eq!(deleted(&engine.runtime_context.take_native_messages()), 1);
    }

    #[test]
    fn framed_glass_stays_on_the_canvas_inside_an_overlay() {
        let mut frame = args(Frame::default(), Default::default());
        let mut scope = args(LiquidGlass::default(), Default::default());
        scope.children = Some(RefCell::new(vec![GroupInstance::instantiate(args(
            Group::default(),
            child_common(),
        ))]));
        frame.children = Some(RefCell::new(vec![LiquidGlassInstance::instantiate(scope)]));
        let (mut engine, frame) = mount(FrameInstance::instantiate(frame));
        let messages = engine.tick();
        let glass = frame.children.get()[0].children.get()[0].clone();
        assert!(glass.has_shader_backing() && !glass.has_compositor_backing());
        assert!(!messages
            .iter()
            .any(|m| matches!(m, NativeMessage::CompositorSurfaceCreate(_))));
    }

    #[test]
    fn glass_inside_a_subtree_shader_stays_in_its_capture() {
        use crate::shaders::gaussian_blur::{GaussianBlur, GaussianBlurInstance};

        let mut blur = args(GaussianBlur::default(), child_common());
        let mut scope = args(LiquidGlass::default(), Default::default());
        scope.children = Some(RefCell::new(vec![GroupInstance::instantiate(args(
            Group::default(),
            child_common(),
        ))]));
        blur.children = Some(RefCell::new(vec![LiquidGlassInstance::instantiate(scope)]));
        let (mut engine, blur) = mount(GaussianBlurInstance::instantiate(blur));
        let messages = engine.tick();
        let glass = blur.children.get()[0].children.get()[0].clone();
        assert!(glass.has_shader_backing() && !glass.has_compositor_backing());
        assert!(!messages
            .iter()
            .any(|m| matches!(m, NativeMessage::CompositorSurfaceCreate(_))));
    }

    #[test]
    fn userland_backdrop_uses_default_mount_without_a_glass_scope() {
        struct Frost {
            base: BaseInstance,
            evaluations: std::cell::Cell<u32>,
        }
        impl InstanceNode for Frost {
            fn instantiate(args: InstantiationArgs) -> Rc<Self> {
                Rc::new(Self {
                    evaluations: Default::default(),
                    base: BaseInstance::new(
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
            fn base(&self) -> &BaseInstance {
                &self.base
            }
            fn resolve_debug(
                &self,
                f: &mut std::fmt::Formatter,
                _: Option<&ExpandedNode>,
            ) -> std::fmt::Result {
                f.write_str("Frost")
            }
            fn compositor_effect(&self, _: &ExpandedNode) -> Option<CompositorEffect> {
                self.evaluations.set(self.evaluations.get() + 1);
                Some(CompositorEffect {
                    blur: 6.,
                    saturation: 1.25,
                    ..Default::default()
                })
            }
        }
        let common = child_common();
        let instance = Frost::instantiate(args((), common.clone()));
        let (mut engine, frost) = mount(instance.clone());
        let messages = engine.tick();
        assert!(frost.liquid_glass_scope.get().is_none());
        assert!(frost.has_compositor_backing());
        assert!(messages.iter().any(|m| matches!(m,
            NativeMessage::CompositorSurfaceUpdate(p)
                if p.id == frost.id.to_u32() && p.effect.as_ref().is_some_and(|effect|
                    effect.blur == 6. && effect.saturation == 1.25
                        && effect.edge_light == 0. && effect.displacement.is_none())
        )));
        let evaluations = instance.evaluations.get();
        common.x.set(Some(Size::Pixels(12.into())));
        let moved = engine.tick();
        assert!(moved.iter().any(|m| matches!(m,
            NativeMessage::CompositorSurfaceUpdate(p) if p.transform.is_some())));
        assert_eq!(instance.evaluations.get(), evaluations);
    }
}

#[cfg(feature = "shaders")]
#[test]
fn glass_on_a_fixed_layer_never_samples_the_scrollers_canvas() {
    use crate::core::liquid_glass::{LiquidGlass, LiquidGlassInstance};

    let lens = || {
        let mut scope = args(LiquidGlass::default(), child_common());
        scope.children = Some(RefCell::new(vec![GroupInstance::instantiate(args(
            Group::default(),
            child_common(),
        ))]));
        LiquidGlassInstance::instantiate(scope)
    };
    let host = ScrollerHost::default();
    host.scroll_height.set(Size::Pixels(800.into()));
    let mut scroll = args(host, child_common());
    scroll.children = Some(RefCell::new(vec![
        lens(),
        RectangleInstance::instantiate(args(Rectangle::default(), child_common())),
    ]));
    let mut app = args(Group::default(), Default::default());
    app.component_template = Some(RefCell::new(vec![
        lens(),
        ScrollerHostInstance::instantiate(scroll),
    ]));
    let context = Rc::new(crate::test_support::runtime_context_with_target(
        (320., 240.),
        Platform::Web,
        OS::Mac,
    ));
    context.enable_dom_scroller_measurements();
    let root = ExpandedNode::initialize_root(ComponentInstance::instantiate(app), &context);
    root.recurse_update(&context);
    context.drain_node_effects();
    pax_runtime::engine::occlusion::update_node_occlusion(&root, &context);
    context.drain_node_effects();

    let fixed = root.children.get()[0].children.get()[0].clone();
    let scroller = root.children.get()[1].clone();
    let moving = scroller.children.get()[0].children.get()[0].clone();
    let art = scroller.children.get()[1].clone();
    assert!(fixed.has_shader_backing() && !fixed.has_compositor_backing());
    assert!(moving.has_compositor_backing() && !moving.has_shader_backing());
    let layer = art.occlusion.get().render_layer_id;
    assert_eq!(context.get_layer_scroller_owner(layer), Some(scroller.id));
    assert_eq!(moving.occlusion.get().render_layer_id, layer);
    assert_ne!(fixed.occlusion.get().render_layer_id, layer);
    assert!(art.occlusion.get().z_index < moving.occlusion.get().z_index);
}

#[cfg(feature = "shaders")]
#[test]
fn nested_scroller_glass_keeps_its_native_parent_and_foreground_cutout_during_scroll() {
    use crate::core::liquid_glass::{LiquidGlass, LiquidGlassInstance};
    use pax_runtime::{PaxEngine, ScrollerSurfaceStateChange};

    let glass = LiquidGlass::default();
    let body = CommonProperties::default();
    body.width.set(Some(Size::Pixels(140.into())));
    body.height.set(Some(Size::Pixels(64.into())));
    body.y.set(Some(Size::Pixels(40.into())));
    let mut group = args(Group::default(), body);
    let foreground = child_common();
    group.children = Some(RefCell::new(vec![RectangleInstance::instantiate(args(
        Rectangle::default(),
        foreground.clone(),
    ))]));
    let mut scope = args(glass.clone(), Default::default());
    scope.children = Some(RefCell::new(vec![GroupInstance::instantiate(group)]));
    let scroller = |common, child: Rc<dyn InstanceNode>| {
        let host = ScrollerHost::default();
        host.scroll_width.set(Size::Pixels(320.into()));
        host.scroll_height.set(Size::Pixels(800.into()));
        let mut scroll = args(host, common);
        scroll.children = Some(RefCell::new(vec![child]));
        ScrollerHostInstance::instantiate(scroll)
    };
    let pane = child_common();
    pane.opacity.set(Some(0.5.into()));
    let inner = scroller(pane, LiquidGlassInstance::instantiate(scope));
    let mut app = args(Group::default(), Default::default());
    app.component_template = Some(RefCell::new(vec![scroller(Default::default(), inner)]));
    let ctx = Rc::new(crate::test_support::runtime_context_with_target(
        (320., 240.),
        Platform::Web,
        OS::Mac,
    ));
    ctx.enable_dom_scroller_measurements();
    let mut engine = PaxEngine {
        runtime_context: ctx.clone(),
        root_expanded_node: None,
        scroller_tiling_policy: Default::default(),
    };
    let root = engine.mount_root_component(ComponentInstance::instantiate(app));
    let initial = engine.tick();
    let outer = root.children.get()[0].clone();
    let inner = outer.children.get()[0].clone();
    let surface = inner.children.get()[0].children.get()[0].clone();
    let id = surface.id.to_u32();
    let owner = inner.id.to_u32();
    assert!(surface.has_compositor_backing() && !surface.has_shader_backing());
    assert_eq!(surface.parent_frame.get(), Some(inner.id));
    let layer = surface.occlusion.get().render_layer_id;
    assert_eq!(ctx.get_layer_scroller_owner(layer), Some(inner.id));
    assert!(initial.iter().any(|m| matches!(m,
        NativeMessage::CompositorSurfaceCreate(p) if p.id == id && p.parent_frame == Some(owner))));
    assert!(initial.iter().any(|m| matches!(m,
        NativeMessage::CompositorSurfaceUpdate(p) if p.id == id
            && p.parent_frame == Some(Some(owner))
            && p.opacity == Some(1.0))));
    let cutout = |messages: &[NativeMessage]| {
        messages.iter().find_map(|m| match m {
            NativeMessage::NativeMaskUpdate(p) if p.id == id => Some(!p.entries.is_empty()),
            _ => None,
        })
    };
    assert_eq!(cutout(&initial), Some(true));
    let mask = surface.native_mask_hash.get();

    // Both DOM panes move the glass and the vector together. Their relative
    // placement and mask stay valid without another lens or placement patch.
    for host in [outer.id, inner.id] {
        assert_eq!(
            ctx.update_scroller_surface_scroll(host.to_u32(), 0., 10., 0., 10.),
            ScrollerSurfaceStateChange::ScrollOnly
        );
        let moved = engine.tick();
        assert!(!moved.iter().any(|m| matches!(m,
            NativeMessage::CompositorSurfaceUpdate(p) if p.id == id)));
        assert_eq!(surface.native_mask_hash.get(), mask);
        assert_eq!(cutout(&moved), None);
    }

    // A recreated native leaf needs its own copy of the unchanged mask.
    glass.enabled.set(false);
    engine.tick();
    glass.enabled.set(true);
    assert_eq!(cutout(&engine.tick()), Some(true));
    foreground.x.set(Some(Size::Pixels(180.into())));
    assert_eq!(cutout(&engine.tick()), Some(false));
}

#[cfg(feature = "shaders")]
#[test]
fn glass_backing_replays_behind_children_and_leaves_no_draw_after_disable_or_unmount() {
    use crate::core::liquid_glass::{LiquidGlass, LiquidGlassInstance};

    let glass = LiquidGlass::default();
    let group = Group::default();
    let mut surface = args(group.clone(), child_common());
    surface.children = Some(RefCell::new(vec![TextInstance::instantiate(args(
        Text::default(),
        child_common(),
    ))]));
    let mut scope = args(glass.clone(), CommonProperties::default());
    scope.children = Some(RefCell::new(vec![GroupInstance::instantiate(surface)]));
    let mut root_args = args(Group::default(), CommonProperties::default());
    root_args.component_template =
        Some(RefCell::new(vec![LiquidGlassInstance::instantiate(scope)]));
    let context = Rc::new(crate::test_support::runtime_context_with_target(
        (320.0, 240.0),
        Platform::Web,
        OS::Mac,
    ));
    let _graph = context.property_graph.enter();
    let requested = pax_runtime::api::LocalProperty::new(true);
    glass
        .enabled
        .replace_with(pax_runtime::api::LocalProperty::computed(
            {
                let requested = requested.clone();
                move || requested.get()
            },
            &[requested.untyped()],
        ));
    let root = ExpandedNode::initialize_root(ComponentInstance::instantiate(root_args), &context);
    root.recurse_update(&context);
    let surface = root.children.get()[0].children.get()[0].clone();
    let text = surface.children.get()[0].clone();
    let id = surface.id.to_u32();
    let settle = || {
        context.drain_node_effects();
        pax_runtime::engine::occlusion::update_node_occlusion(&root, &context);
        context.drain_node_effects();
    };
    let visible = || {
        context
            .canvas_nodes_intersecting(0, &[kurbo::Rect::new(0., 0., 320., 240.)])
            .unwrap_or_default()
    };
    let tile = kurbo::Rect::new(0., 0., 80., 80.);
    settle();
    assert!(surface.has_shader_backing());
    let padded = context.backdrop_draw_bounds(0, tile);
    assert!(padded.x0 < tile.x0 && padded.y0 < tile.y0);
    assert!(padded.x1 > tile.x1 && padded.y1 > tile.y1);
    assert!(surface.occlusion.get().z_index < text.occlusion.get().z_index);
    assert!(context.layer_has_canvas_drawables(0));
    assert_eq!(visible(), vec![id]);
    context.clear_canvas_node_dirty(&surface.id);
    context.mark_canvas_nodes_on_layer_dirty_by_id(0, &[id]);
    assert!(context.is_canvas_node_dirty(&surface.id));
    context.clear_canvas_node_dirty(&surface.id);
    group.corner_radius.set(16.);
    settle();
    assert!(context.is_canvas_node_dirty(&surface.id));

    requested.set(false);
    assert!(surface.liquid_glass_scope.get().is_none());
    settle();
    assert!(!surface.has_shader_backing());
    assert_eq!(context.backdrop_draw_bounds(0, tile), tile);
    assert!(!context.layer_has_canvas_drawables(0));
    assert!(!context.is_canvas_node_dirty(&surface.id));
    assert!(visible().is_empty());
    assert_eq!(context.take_canvas_node_removals(), vec![(0, id)]);

    requested.set(true);
    assert!(surface.liquid_glass_scope.get().is_some());
    settle();
    assert!(surface.has_shader_backing());
    assert!(context.is_canvas_node_dirty(&surface.id));
    assert_eq!(visible(), vec![id]);
    assert_eq!(context.backdrop_draw_bounds(0, tile), padded);
    root.recurse_unmount(&context);
    assert!(!surface.has_shader_backing());
    assert_eq!(context.backdrop_draw_bounds(0, tile), tile);
    assert_eq!(context.take_canvas_node_removals(), vec![(0, id)]);
    assert!(!context
        .take_native_messages()
        .iter()
        .any(|message| matches!(
            message,
            NativeMessage::GlassSurfaceCreate(_)
                | NativeMessage::GlassSurfaceUpdate(_)
                | NativeMessage::GlassSurfaceDelete(_)
        )));
}

#[test]
fn mask_follows_inherited_geometry() {
    let mut mask_args = args(Mask::default(), child_common());
    mask_args.children = Some(RefCell::new(vec![
        RectangleInstance::instantiate(args(Rectangle::default(), CommonProperties::default())),
        RectangleInstance::instantiate(args(Rectangle::default(), CommonProperties::default())),
    ]));
    exercise_inherited_geometry(
        Fixture::mount(MaskInstance::instantiate(mask_args)),
        |message, id| match message {
            NativeMessage::FrameUpdate(p) if p.id == id => Some(GeometryPatch {
                transform: p.transform,
                width: p.size_x,
                height: p.size_y,
            }),
            _ => None,
        },
    );
}

#[test]
fn text_measurement_moves_native_text_without_changing_its_properties() {
    let common = child_common();
    common.height.set(None);
    common.y.set(Some(Size::Percent(50.into())));
    let fixture = Fixture::mount(TextInstance::instantiate(args(Text::default(), common)));
    let before = fixture
        .context
        .native_presentation_matrix_for_node(&fixture.node);
    fixture.node.measured_size.set(Some((100.0, 48.0)));
    let messages = fixture.messages();
    let after = fixture
        .context
        .native_presentation_matrix_for_node(&fixture.node);
    assert_ne!(before, after);
    assert!(messages
        .into_iter()
        .any(|m| matches!(m, NativeMessage::TextUpdate(p)
        if p.id == fixture.node.id.to_u32() && p.transform.as_ref() == Some(&after))));
}

#[test]
fn inherited_width_change_requests_fresh_native_text_measurement() {
    let common = child_common();
    common.height.set(None);
    let fixture = Fixture::mount(TextInstance::instantiate(args(Text::default(), common)));
    fixture.node.measured_size.set(Some((160.0, 48.0)));
    fixture.messages();
    let bounds = fixture.node.presentation_bounds();
    let mut previous_generation = 0;
    for viewport_width in [688.0, 320.0] {
        fixture
            .context
            .globals()
            .viewport
            .update(|v| v.bounds.0 = viewport_width);
        assert_eq!(bounds.get().0, viewport_width * 0.5);
        let patch = fixture
            .messages()
            .into_iter()
            .find_map(|m| match m {
                NativeMessage::TextUpdate(p) if p.id == fixture.node.id.to_u32() => Some(p),
                _ => None,
            })
            .expect("resized text must receive its new width");
        assert_eq!(patch.size_x, Some(viewport_width * 0.5));
        let generation = patch
            .measure_generation
            .expect("changed wrapping width needs remeasurement");
        assert!(generation > previous_generation);
        previous_generation = generation;
    }
}

#[test]
fn image_placement_and_source_changes_redraw_without_reloading_for_motion() {
    use crate::media::image::{Image, ImageInstance, ImageSource};
    let image = Image::default();
    let source = image.source.clone();
    let fixture = Fixture::mount(ImageInstance::instantiate(args(image, child_common())));
    let node = &fixture.node;
    fixture.context.prepare_scene_geometry();
    let initial = node.canvas_transform_and_bounds.get();
    fixture.context.clear_canvas_node_dirty(&node.id);
    fixture.parent.x.set(Some(Size::Pixels(10.into())));
    assert_ne!(node.canvas_transform_and_bounds.get(), initial);
    let image_load = |m: &NativeMessage| matches!(m, NativeMessage::ImageLoad(_));
    assert!(!fixture.messages().iter().any(image_load));
    // The tick settles inherited image motion when it prepares drawing geometry.
    fixture.context.prepare_scene_geometry();
    assert!(fixture.context.is_canvas_node_dirty(&node.id));

    fixture.context.clear_canvas_node_dirty(&node.id);
    source.set(ImageSource::Url("cover.png".into()));
    let messages = fixture.messages();
    assert_eq!(
        messages
            .iter()
            .filter(|m| matches!(m, NativeMessage::ImageLoad(p)
                if p.id == node.id.to_u32() && p.path.as_deref() == Some("cover.png")))
            .count(),
        1
    );
    assert!(fixture.context.is_canvas_node_dirty(&node.id));
    fixture.context.clear_canvas_node_dirty(&node.id);
    source.set(ImageSource::Data(1, 1, vec![255; 4]));
    assert!(!fixture.messages().iter().any(image_load));
    assert!(fixture.context.is_canvas_node_dirty(&node.id));
}

#[test]
fn image_paint_changes_preserve_coverage_but_moving_the_image_changes_the_mask() {
    use crate::media::image::{Image, ImageFit, ImageInstance, ImageSource};
    let image = Image::default();
    let mut group = args(Group::default(), CommonProperties::default());
    group.children = Some(RefCell::new(vec![
        ImageInstance::instantiate(args(image.clone(), child_common())),
        TextInstance::instantiate(args(Text::default(), child_common())),
    ]));
    let fixture = Fixture::mount(GroupInstance::instantiate(group));
    let canvas = fixture.node.children.get()[0].clone();
    let native = fixture.node.children.get()[1].clone();
    let hash = || {
        fixture.context.drain_node_effects();
        pax_runtime::engine::occlusion::update_node_occlusion(&fixture._root, &fixture.context);
        native.native_mask_hash.get()
    };
    let original = hash();
    assert_ne!(original, 0);
    fixture.context.clear_canvas_node_dirty(&canvas.id);
    image.source.set(ImageSource::Data(1, 1, vec![255; 4]));
    assert_eq!(hash(), original);
    assert!(fixture.context.is_canvas_node_dirty(&canvas.id));
    fixture.context.clear_canvas_node_dirty(&canvas.id);
    image.fit.set(ImageFit::Paint);
    assert_eq!(hash(), original);
    assert!(fixture.context.is_canvas_node_dirty(&canvas.id));
    let x = canvas.get_common_properties().borrow().x.clone();
    assert!(!pax_runtime::api::properties::property_has_direct_outbound(
        &x.untyped(),
        &canvas.occlusion_listener.untyped()
    ));
    x.set(Some(Size::Pixels(10.into())));
    assert_ne!(hash(), original);
}

#[test]
fn retained_rectangle_coverage_tracks_nested_radius_edits_and_replacement() {
    use crate::drawing::rectangle::CornerRadii;
    let radii = CornerRadii::radii(0.into(), 0.into(), 0.into(), 0.into());
    let rectangle = Rectangle::default();
    rectangle.corner_radius.set(radii.clone());
    let mut group = args(Group::default(), CommonProperties::default());
    group.children = Some(RefCell::new(vec![
        RectangleInstance::instantiate(args(rectangle.clone(), child_common())),
        TextInstance::instantiate(args(Text::default(), child_common())),
    ]));
    let fixture = Fixture::mount(GroupInstance::instantiate(group));
    let native = fixture.node.children.get()[1].clone();
    let hash = || {
        fixture.context.drain_node_effects();
        pax_runtime::engine::occlusion::update_node_occlusion(&fixture._root, &fixture.context);
        native.native_mask_hash.get()
    };
    let square = hash();
    assert_ne!(square, 0);
    radii.top_left.set(20.into());
    let rounded = hash();
    assert_ne!(rounded, square);
    radii.top_left.set(0.into());
    assert_eq!(hash(), square);
    rectangle
        .corner_radius
        .set(CornerRadii::radii(0.into(), 30.into(), 0.into(), 0.into()));
    let replaced = hash();
    assert_ne!(replaced, rounded);
    assert_ne!(replaced, square);
    radii.top_left.set(45.into());
    assert_eq!(
        hash(),
        replaced,
        "replaced radii no longer own the retained outline"
    );
}
