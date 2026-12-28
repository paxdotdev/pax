use super::*;
use pax_manifest::{cartridge_generation::ComponentTransitionConfig, TypeId};
use pax_runtime_api::{LoaderKind, LoaderStage, LocalProperty, Size};

fn slot(children: Vec<Rc<dyn InstanceNode>>) -> Rc<dyn InstanceNode> {
    let mut args = output_args();
    args.template_node_type_id = Some(TypeId::build_singleton(
        "pax_std::core::deferred::Loader",
        None,
    ));
    args.children = Some(RefCell::new(children));
    Output::<false>::instantiate(args)
}

fn with_loader(exit_frames: u64) -> Rc<dyn InstanceNode> {
    let mut args = output_args();
    args.template_node_type_id = Some(TypeId::build_singleton(
        "pax_std::core::deferred::Deferred",
        None,
    ));
    let indicator = component_with_transition(
        vec![component(vec![])],
        crate::CommonPropertiesInit::Default,
        ComponentTransitionConfig {
            has_exit: exit_frames > 0,
            exit_frame_count: exit_frames,
            timeout_ms: 2000,
            ..Default::default()
        },
    );
    args.children = Some(RefCell::new(vec![
        slot(vec![indicator]),
        component(vec![component(vec![])]),
    ]));
    args.prototypical_common_properties = crate::CommonPropertiesInit::Factory(Box::new(|_, _| {
        Some(Rc::new(RefCell::new(crate::api::CommonProperties {
            x: LocalProperty::new(Some(Size::Pixels(30.into()))),
            width: LocalProperty::new(Some(Size::Pixels(180.into()))),
            height: LocalProperty::new(Some(Size::Pixels(80.into()))),
            ..Default::default()
        })))
    }));
    Boundary::<false>::instantiate(args)
}

#[test]
fn only_the_loader_is_presented_and_its_scope_does_not_leak() {
    let mut engine = live();
    let ctx = engine.runtime_context.clone();
    let root = engine.mount_root_component(component(vec![with_loader(0)]));
    let group = root.children.get()[0].clone();
    ctx.drain_node_effects();
    step(&ctx);
    let indicator = root.presentation_children(&ctx)[0].clone();
    let custom = indicator.children.get()[0].clone();
    let nested = custom.children.get()[0].clone();
    let scope = nested.get_node_context(&ctx).loader().unwrap();
    assert_eq!(scope.snapshot().unwrap().kind, LoaderKind::Deferred);
    assert!(nested.stack.resolve_symbol("@loader").is_some());
    assert!(!scope.retry() && !scope.cancel());
    assert_ne!(indicator.id, group.id);
    assert_eq!(root.logical_children(&ctx)[0].id, group.id);
    assert_eq!(root.mounted_presentation_children(&ctx)[0].id, indicator.id);
    assert_eq!(indicator.presentation_bounds().get(), (180., 80.));
    group
        .get_common_properties()
        .borrow()
        .width
        .set(Some(Size::Pixels(215.into())));
    assert_eq!(indicator.presentation_bounds().get(), (215., 80.));
    assert_eq!(group.children.get().len(), 1);
    assert!(group.stack.resolve_symbol("@loader").is_none());
    assert!(group.children.get()[0]
        .get_node_context(&ctx)
        .loader()
        .is_none());
    engine.set_deferred_mount_budget(0.);
    engine.tick();
    assert!(calls(nested.id.0).contains(&"tick"));
    assert!(scope.snapshot().unwrap().mount.percent.is_some());
    engine.set_deferred_mount_budget(100.);
    engine.tick();
    assert_eq!(root.presentation_children(&ctx)[0].id, group.id);
    assert_eq!(indicator.attached.get(), 0);
    assert!(scope.snapshot().is_none());
    assert!(calls(custom.id.0).ends_with(&["pre_unmount", "unmount"]));
    engine.unmount();
    assert_eq!(
        calls(custom.id.0)
            .iter()
            .filter(|n| **n == "unmount")
            .count(),
        1
    );
}

#[test]
fn an_indicator_can_paint_before_the_split_boundary_is_attached() {
    let mut engine = live();
    let ctx = engine.runtime_context.clone();
    let root = engine.mount_root_component(component(vec![with_loader(0)]));
    let owner = root.children.get()[0].clone();
    ctx.drain_node_effects();
    step(&ctx);
    let indicator = root.presentation_children(&ctx)[0].clone();
    // Model the attachment state during a network wait. Occlusion and input
    // must agree with the regular paint walk before the first mount hook.
    let attached = owner.attached.replace(0);
    assert!(owner.is_preparing());
    let visible = root.mounted_presentation_children(&ctx);
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].id, indicator.id);
    owner.attached.set(attached);
    engine.unmount();
}

#[test]
fn exit_is_concurrent_with_destination_entry_and_does_not_hold_layout() {
    let mut engine = live();
    let ctx = engine.runtime_context.clone();
    let root = engine.mount_root_component(component(vec![with_loader(3)]));
    let group = root.children.get()[0].clone();
    ctx.drain_node_effects();
    step(&ctx);
    let marker = root.presentation_children(&ctx)[0].clone();
    let scope = marker.get_node_context(&ctx).loader().unwrap();
    engine.set_deferred_mount_budget(100.);
    engine.tick();
    assert!(!group.is_preparing());
    assert_eq!(root.logical_children(&ctx).len(), 1);
    assert_eq!(root.presentation_children(&ctx).len(), 2);
    let state = scope.snapshot().unwrap();
    assert_eq!(state.stage, LoaderStage::Revealing);
    assert!(ctx.accepts_displayed_input(&marker));
    assert!(ctx.accepts_displayed_input(&root));
    assert!(!ctx.accepts_displayed_input(&group));
    assert!(!ctx.accepts_displayed_input(&group.children.get()[0]));
    assert_eq!(state.percent.unwrap().0.to_float(), 100.);
    for _ in 0..5 {
        engine.tick();
    }
    assert_eq!(root.presentation_children(&ctx).len(), 1);
    assert_eq!(marker.attached.get(), 0);
    assert!(ctx.accepts_displayed_input(&group.children.get()[0]));
    assert!(scope.snapshot().is_none());
    assert!(!ctx.has_deferred_work());
}

#[test]
fn cancellation_expires_loader_context_and_does_not_rescue_pending_content() {
    let mut engine = live();
    let ctx = engine.runtime_context.clone();
    let template = component(vec![with_loader(8)]);
    for _ in 0..2 {
        let root = engine.mount_root_component(template.clone());
        ctx.drain_node_effects();
        step(&ctx);
        let marker = root.presentation_children(&ctx)[0].clone();
        let scope = marker.get_node_context(&ctx).loader().unwrap();
        let content = root.children.get()[0].children.get()[0].clone();
        assert!(calls(content.id.0).is_empty());
        engine.unmount();
        assert_eq!(marker.attached.get(), 0);
        assert!(scope.snapshot().is_none());
        assert!(!ctx.has_deferred_work());
        assert!(calls(content.id.0).is_empty());
    }
}

#[test]
fn startup_projects_only_content_and_never_installs_a_second_loader() {
    let mut engine = live();
    engine.enable_resumable_startup();
    let ctx = engine.runtime_context.clone();
    let root = engine.mount_root_component(component(vec![with_loader(0)]));
    reach_checkpoint(&mut engine);
    let group = root.children.get()[0].clone();
    assert_eq!(group.children.get().len(), 1);
    assert!(group.children.get()[0]
        .stack
        .resolve_symbol("@loader")
        .is_none());
    assert!(!ctx.has_deferred_work());
    engine.unmount();
}

#[test]
fn an_indicator_can_cancel_its_own_boundary_in_mount_without_reentrant_teardown() {
    fn cancel(value: Rc<RefCell<PaxAny>>, ctx: &NodeContext, _: Option<PaxAny>) {
        let _state = value.borrow_mut();
        let indicator = ctx.expanded_node.upgrade().unwrap();
        let marker = indicator.render_parent_node().unwrap();
        let outer = marker.render_parent_node().unwrap();
        outer.with_properties_unwrapped(|p: &mut crate::ConditionalProperties| {
            p.boolean_expression.set(false);
        });
        assert!(outer.children.get().is_empty());
        CALLS.with_borrow_mut(|v| v.push(("return", indicator.id.0)));
    }
    fn cleanup(value: Rc<RefCell<PaxAny>>, ctx: &NodeContext, args: Option<PaxAny>) {
        let _state = value.borrow_mut();
        pre_unmount(value.clone(), ctx, args);
    }
    let mut engine = live();
    let ctx = engine.runtime_context.clone();
    let indicator = component(vec![]);
    let registry = indicator.base().get_handler_registry().unwrap();
    registry.borrow_mut().handlers.insert(
        "mount".into(),
        vec![
            Handler::new_component_handler(cancel),
            Handler::new_component_handler(|_, _, _| panic!("callback after removal")),
        ],
    );
    registry.borrow_mut().handlers.insert(
        "pre_unmount".into(),
        vec![Handler::new_component_handler(cleanup)],
    );
    let mut args = output_args();
    args.template_node_type_id = Some(TypeId::build_singleton(
        "pax_std::core::deferred::Deferred",
        None,
    ));
    args.children = Some(RefCell::new(vec![slot(vec![indicator]), component(vec![])]));
    let root = engine.mount_root_component(component(vec![when_true(
        LocalProperty::new(true),
        Boundary::<false>::instantiate(args),
    )]));
    ctx.drain_node_effects();
    step(&ctx);
    let id = CALLS.with_borrow(|calls| calls.iter().find(|c| c.0 == "return").unwrap().1);
    assert_eq!(calls(id), ["return", "pre_unmount", "unmount"]);
    assert!(root.children.get()[0].children.get().is_empty());
    assert!(!ctx.has_deferred_work());
    engine.unmount();
}

#[test]
fn the_nearest_loader_shadows_an_outer_scope_only_for_its_indicator() {
    use pax_runtime_api::loading::LoadingController;
    let mut engine = live();
    let ctx = engine.runtime_context.clone();
    let outer = LoadingController::new();
    outer.begin(Default::default());
    let root = engine.mount_loading_component(component(vec![with_loader(0)]), outer.context());
    ctx.drain_node_effects();
    step(&ctx);
    let group = root.children.get()[0].clone();
    let marker = root.presentation_children(&ctx)[0].clone();
    let kind = |n: &Rc<ExpandedNode>| {
        n.get_node_context(&ctx)
            .loader()
            .unwrap()
            .snapshot()
            .unwrap()
            .kind
    };
    assert_eq!(kind(&group), LoaderKind::Application);
    assert_eq!(kind(&marker.children.get()[0]), LoaderKind::Deferred);
    engine.set_deferred_mount_budget(100.);
    engine.tick();
    assert_eq!(kind(&group.children.get()[0]), LoaderKind::Application);
    assert_eq!(kind(&root), LoaderKind::Application);
}
