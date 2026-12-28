use super::*;
use crate::PaxEngine;

struct Outlet {
    input: LocalProperty<RouteLocation>,
    router: Rc<ExpandedNode>,
    engine: PaxEngine,
}

impl Outlet {
    fn new() -> Self {
        let input = LocalProperty::new(route(&["team", "a"]));
        let routes = [
            ("/team/:id/*", true, false),
            ("/now", false, false),
            ("/modal", false, true),
        ];
        let (root, router, context) = mounted_router(
            input.clone(),
            routes
                .iter()
                .map(|(path, deferred, modal)| ControlFlowRouteBranchDefinition {
                    path: Some((*path).into()),
                    deferred: *deferred,
                    modal: *modal,
                    ..Default::default()
                })
                .collect(),
            vec![0..1, 1..2, 2..3],
            (0..3)
                .map(|_| hit_box(leaf_args().transition_config))
                .collect(),
        );
        assert!(
            !context.has_deferred_mounts(),
            "deep link belongs to startup"
        );
        let mut engine = crate::test_support::empty_engine(
            (100., 100.),
            Platform::Unknown,
            OS::Unknown,
            Box::new(|| 0),
            Default::default(),
        );
        engine.runtime_context = context.clone();
        context.register_root_expanded_node(&root);
        engine.root_expanded_node = Some(root);
        context.globals().elapsed_frames.set(20);
        engine.tick();
        Self {
            input,
            router,
            engine,
        }
    }

    fn go(&self, path: &[&str]) {
        self.input.set(route(path));
        self.router.recurse_update(&self.engine.runtime_context);
    }

    fn destination(&self) -> Rc<ExpandedNode> {
        self.router.active_children.borrow()[0].clone()
    }

    fn hit(&self) -> Option<crate::ExpandedNodeIdentifier> {
        self.engine
            .runtime_context
            .get_elements_beneath_ray(
                self.engine.root_expanded_node.clone(),
                Point2::<Window>::new(5., 5.),
                true,
                vec![],
                false,
            )
            .first()
            .map(|n| n.id)
    }

    fn one_mount(&self) {
        let ctx = &self.engine.runtime_context;
        let _graph = ctx.property_graph.enter();
        let mut now = 0.;
        ctx.service_preparations(1., || {
            now += 1.;
            now
        });
        ctx.drain_node_effects();
    }

    fn finish(&mut self) {
        self.engine.set_deferred_mount_budget(1_000.);
        self.engine.tick();
    }
}

#[test]
fn mounted_route_counters_distinguish_pending_cancelled_and_published_groups() {
    let mut app = Outlet::new();
    let startup = app.engine.background_counts();
    assert_eq!(app.engine.deferred_mount_counts(), [0, 0]);
    app.go(&["team", "b"]);
    app.one_mount();
    assert_eq!(app.engine.deferred_mount_counts(), [1, 1]);
    app.go(&["team", "a"]);
    assert_eq!(app.engine.deferred_mount_counts(), [1, 0]);
    app.go(&["team", "b"]);
    app.finish();
    assert_eq!(app.engine.deferred_mount_counts(), [2, 0]);
    assert_eq!(app.engine.background_counts(), startup);
}

#[test]
fn live_outlet_keeps_the_displayed_match_inert_until_a_single_handoff() {
    let mut app = Outlet::new();
    let a = app.destination();
    assert_eq!(app.hit(), Some(a.id));
    app.go(&["team", "b"]);
    let b = app.destination();
    assert!(b.is_preparing());
    assert_eq!(b.attached.get(), 0);
    assert_eq!(route_param(&a, "id").as_deref(), Some("a"));
    assert_eq!(route_param(&b, "id").as_deref(), Some("b"));
    assert_ne!(app.hit(), Some(a.id));
    let ctx = app.engine.runtime_context.clone();
    assert!(!ctx.accepts_displayed_input(&a));
    assert!(!ctx.accepts_startup_input(&a));
    assert!(ctx.accepts_displayed_input(&app.router));
    assert_eq!(
        ctx.inert_native_group_members(&[app.router.id.0, a.id.0]),
        [a.id.0]
    );
    app.one_mount();
    assert_eq!(b.attached.get(), 1);
    assert_eq!(b.transition_phase.get(), TRANSITION_PHASE_IDLE);
    assert_ne!(app.hit(), Some(a.id));
    assert_eq!(a.transition_phase.get(), TRANSITION_PHASE_IDLE);
    assert!(app.router.exiting_children.borrow().is_empty());
    let mut updated = route(&["team", "b", "panel"]);
    updated.fragment = Some("details".into());
    updated.query.insert("tab".into(), vec!["notes".into()]);
    app.input.set(updated.clone());
    app.router.recurse_update(&app.engine.runtime_context);
    assert_eq!(app.destination().id, b.id);
    let matched = RouterInstance::child_route_match(&b).unwrap();
    assert_eq!(matched.location, updated);
    assert_eq!(matched.remainder, ["panel"]);
    app.finish();
    assert_eq!(app.hit(), Some(b.id));
    assert_eq!(app.router.active_children.borrow().len(), 1);
    assert_eq!(app.router.exiting_children.borrow()[0].id, a.id);
    let painted = app.router.presentation_children(&ctx);
    assert_eq!([painted[0].id, painted[1].id], [b.id, a.id]);
    assert!(!ctx.accepts_displayed_input(&a));
    assert_eq!(a.transition_phase.get(), TRANSITION_PHASE_EXIT);
    assert_eq!(b.transition_phase.get(), TRANSITION_PHASE_ENTER);
    assert!(!app.engine.runtime_context.has_deferred_mounts());
    app.go(&["team", "a"]);
    assert_eq!(app.destination().id, a.id);
    assert_eq!(app.hit(), Some(a.id));
    assert!(!app.engine.runtime_context.has_deferred_mounts());
}

#[test]
fn back_or_another_request_revokes_pending_work_before_or_after_attach() {
    for attached in [false, true] {
        let mut app = Outlet::new();
        let a = app.destination();
        for next in ["a", "c"] {
            app.go(&["team", "b"]);
            let b = app.destination();
            if attached {
                app.one_mount();
            }
            app.go(&["team", next]);
            assert!(!b.is_preparing());
            assert_eq!(b.attached.get(), 0);
            assert!(app.router.exiting_children.borrow().is_empty());
            assert_eq!(app.hit() == Some(a.id), next == "a");
            assert_eq!(
                app.engine.runtime_context.accepts_displayed_input(&a),
                next == "a"
            );
            assert_eq!(a.transition_phase.get(), TRANSITION_PHASE_IDLE);
            if next == "a" {
                assert_eq!(app.destination().id, a.id);
                assert!(!app.engine.runtime_context.has_deferred_mounts());
            }
            app.finish();
            assert_eq!(app.hit(), Some(app.destination().id));
            assert_eq!(b.attached.get(), 0);
        }
    }
}

#[test]
fn sync_modal_and_no_match_supersede_unpublished_destinations() {
    for next in ["now", "modal", "absent"] {
        let mut app = Outlet::new();
        let a = app.destination();
        app.go(&["team", "b"]);
        let b = app.destination();
        app.one_mount();
        app.go(&[next]);
        assert!(!app.engine.runtime_context.has_deferred_mounts());
        assert_eq!(b.attached.get(), 0);
        if next == "absent" {
            assert!(app.router.active_children.borrow().is_empty());
            assert_eq!(a.transition_phase.get(), TRANSITION_PHASE_EXIT);
        } else {
            let active = app.destination();
            assert_eq!(active.attached.get(), 1);
            assert_eq!(app.hit(), Some(active.id));
            if next == "modal" {
                assert_eq!(app.router.active_children.borrow()[1].id, a.id);
                assert_eq!(a.transition_phase.get(), TRANSITION_PHASE_IDLE);
                app.go(&["team", "a"]);
                assert_eq!(app.destination().id, a.id);
            }
        }
        app.finish();
        assert_eq!(b.attached.get(), 0);
    }
}

#[test]
fn a_press_cannot_activate_the_destination_that_replaced_its_target() {
    use pax_runtime_api::MouseButton;
    for released in [false, true] {
        let mut app = Outlet::new();
        let ctx = app.engine.runtime_context.clone();
        let at = Point2::<Window>::new(5., 5.);
        let a = app.destination();
        ctx.capture_touch_target(11, a.id);
        assert_eq!(
            ctx.mouse_down_target(MouseButton::Left, at).unwrap().id,
            a.id
        );
        app.go(&["team", "b"]);
        app.one_mount();
        let b = app.destination();
        assert!(!ctx.accepts_displayed_input(&b));
        assert_eq!(ctx.captured_touch_target(11).unwrap().id, a.id);
        if released {
            assert_eq!(ctx.touch_end_target(11, at).unwrap().id, a.id);
            ctx.mouse_up_target(MouseButton::Left, at, false);
        }
        app.finish();
        assert!(ctx.accepts_displayed_input(&b));
        if !released {
            assert_ne!(ctx.touch_end_target(11, at).map(|n| n.id), Some(b.id));
            assert_ne!(
                ctx.mouse_up_target(MouseButton::Left, at, false)
                    .map(|n| n.id),
                Some(b.id)
            );
        }
        assert!(ctx.mouse_click_target(MouseButton::Left, at).is_none());
        assert!(ctx.tap_target(at).is_none());
        // A new gesture belongs to the newly displayed destination.
        ctx.capture_touch_target(12, b.id);
        assert_eq!(ctx.touch_end_target(12, at).unwrap().id, b.id);
        assert_eq!(ctx.tap_target(at).unwrap().id, b.id);
        assert_eq!(
            ctx.tap_target(at).unwrap().id,
            b.id,
            "standalone activation"
        );
    }
}

#[test]
fn returning_after_exit_starts_a_new_route_while_old_bindings_retire() {
    let mut app = Outlet::new();
    let old = app.destination();
    let storage = Rc::downgrade(&old.properties.borrow());
    app.go(&["now"]);
    assert_eq!(old.attached.get(), 1);
    assert_eq!(old.transition_phase.get(), TRANSITION_PHASE_EXIT);
    let ctx = app.engine.runtime_context.clone();
    ctx.globals().elapsed_frames.set(41);
    ctx.drain_node_effects();
    assert!(app.router.exiting_children.borrow().is_empty());
    assert_eq!(old.attached.get(), 0);
    assert!(ctx.get_expanded_node_by_eid(old.id).is_none());
    assert!(storage.upgrade().is_some());
    app.go(&["team", "a"]);
    let fresh = app.destination();
    assert_ne!(old.id, fresh.id);
    assert!(fresh.is_preparing());
    app.finish();
    assert_eq!(app.hit(), Some(fresh.id));
    assert!(storage.upgrade().is_none());
}

#[test]
fn preflight_route_progress_is_owned_by_one_navigation() {
    use crate::engine::deferred::PreparationState::*;
    let mut app = Outlet::new();
    let a = app.destination();
    app.go(&["team", "b"]);
    let b = app.destination();
    let old = app
        .engine
        .runtime_context
        .observe_preparation(&b, 100)
        .unwrap();
    app.one_mount();
    assert!(matches!(old.sample(), Preparing(_)));
    assert_eq!(a.attached.get(), 1);
    assert_eq!(app.hit(), None);
    app.go(&["team", "c"]);
    let c = app.destination();
    let current = app
        .engine
        .runtime_context
        .observe_preparation(&c, 100)
        .unwrap();
    assert_eq!(old.sample(), Cancelled);
    assert_eq!(current.sample(), Preparing(None));
    assert_eq!(a.attached.get(), 1);
    assert_eq!(app.hit(), None);
    app.finish();
    assert_eq!(app.hit(), Some(c.id));
    assert_eq!(old.sample(), Cancelled);
    assert_eq!(current.sample(), Ready);
}

#[test]
fn a_deep_link_uses_its_own_indicator_even_when_the_code_is_eager() {
    for (indicator, deferred, expected) in [
        ("LoaderPax", true, true),
        ("LoaderPax", false, false),
        ("Loader", true, false),
    ] {
        let mut marker = hit_box_args(Default::default());
        marker.template_node_type_id = Some(pax_manifest::TypeId::build_singleton(
            if indicator == "Loader" {
                "pax_std::core::deferred::Loader"
            } else {
                "pax_std::loading_screen::LoaderPax"
            },
            None,
        ));
        let mut page = hit_box_args(Default::default());
        page.template_node_type_id = Some(pax_manifest::TypeId::build_singleton(
            "pax_std::core::router::Route",
            None,
        ));
        page.children = Some(RefCell::new(vec![HitBoxInstance::instantiate(marker)]));
        let (_root, router, ctx) = mounted_router(
            LocalProperty::new(route(&["team", "a"])),
            vec![ControlFlowRouteBranchDefinition {
                path: Some("/team/:id".into()),
                deferred,
                ..Default::default()
            }],
            vec![0..1],
            vec![HitBoxInstance::instantiate(page)],
        );
        assert_eq!(ctx.has_deferred_mounts(), expected);
        let selected = router.active_children.borrow()[0].clone();
        assert_eq!(selected.is_preparing(), expected);
        assert_eq!(route_param(&selected, "id").as_deref(), Some("a"));
    }
}
