use super::*;
use crate::engine::deferred::{Preparation, PreparationState::*};
use std::cell::Cell;

struct Case {
    engine: PaxEngine,
    clock: Rc<Cell<u128>>,
    group: Rc<ExpandedNode>,
    root: Rc<ExpandedNode>,
    signal: Rc<Preparation>,
}

impl Case {
    fn new(budget: u64, rows: Vec<Rc<dyn InstanceNode>>) -> Self {
        CALLS.with_borrow_mut(Vec::clear);
        let clock = Rc::new(Cell::new(0u128));
        let read = clock.clone();
        let mut engine = crate::test_support::empty_engine(
            (320., 240.),
            Platform::Web,
            OS::Mac,
            Box::new(move || read.get()),
            Default::default(),
        );
        let ctx = engine.runtime_context.clone();
        let root = engine.mount_root_component(component(vec![boundary(rows)]));
        let group = root.children.get()[0].clone();
        let signal = ctx.observe_preparation(&group, budget).unwrap();
        assert_eq!(signal.sample(), Preparing(None));
        assert!(Rc::ptr_eq(
            &signal,
            &ctx.observe_preparation(&group, 9999).unwrap()
        ));
        ctx.drain_node_effects();
        Self {
            engine,
            clock,
            root,
            group,
            signal,
        }
    }
    fn step(&self) {
        step(&self.engine.runtime_context);
    }
    fn to_preflight(&self) {
        for _ in 0..500 {
            self.step();
            if let Preparing(Some(v)) = self.signal.sample() {
                if v >= 90. {
                    return;
                }
            }
        }
        panic!("no nearby work");
    }
    fn finish(&self) -> usize {
        let mut previous = 0.;
        for i in 1..2000 {
            match self.signal.sample() {
                Ready => {
                    assert!(!self.group.is_preparing());
                    assert_eq!(
                        self.root
                            .presentation_children(&self.engine.runtime_context)
                            .len(),
                        1
                    );
                    return i;
                }
                Cancelled => panic!("unexpected cancellation"),
                Preparing(v) => {
                    assert!(self
                        .root
                        .presentation_children(&self.engine.runtime_context)
                        .is_empty());
                    let v = v.unwrap_or(0.);
                    assert!(v >= previous && v < 100.);
                    previous = v;
                }
            }
            self.step();
        }
        panic!("owner remained blocked");
    }
}

fn row(x: f64, count: usize) -> Rc<dyn InstanceNode> {
    box_at(
        x,
        (0..count)
            .map(|_| component(vec![]) as Rc<dyn InstanceNode>)
            .collect(),
    )
}
#[test]
fn no_work_finishes_without_spending_the_cap() {
    for x in [20., 3000.] {
        let run = |budget| {
            let c = Case::new(budget, vec![row(x, 20)]);
            let turns = c.finish();
            assert_eq!(c.clock.get(), 0);
            assert_eq!(c.group.children.get()[0].is_preparing(), x > 320.);
            turns
        };
        assert_eq!(run(0), run(2000));
    }
}

#[test]
fn zero_cap_skips_nearby_and_a_long_cap_stops_at_the_margin() {
    for cap in [0, 1000] {
        let c = Case::new(
            cap,
            vec![row(10., 1), row(380., 5), row(510., 3), row(910., 1)],
        );
        c.finish();
        let rows = c.group.children.get();
        assert!(!rows[0].is_preparing());
        assert_eq!(rows[1].is_preparing(), cap == 0);
        assert_eq!(rows[2].is_preparing(), cap == 0);
        assert!(rows[3].is_preparing());
        assert_eq!(c.clock.get(), 0);
        for _ in 0..300 {
            c.step();
        }
        for r in &rows {
            assert_eq!(calls(r.id.0), ["mount", "tick", "pre_render"]);
        }
    }
}

#[test]
fn expiry_keeps_work_in_flight_and_does_not_restart_the_clock() {
    let c = Case::new(20, vec![row(350., 80)]);
    c.to_preflight();
    let shelf = c.group.children.get()[0].clone();
    for _ in 0..10 {
        c.step();
    }
    assert_eq!(calls(shelf.id.0), ["mount"]);
    c.clock.set(10);
    assert_eq!(c.signal.sample(), Preparing(Some(94.5)));
    c.clock.set(9);
    assert_eq!(c.signal.sample(), Preparing(Some(94.5)));
    c.clock.set(20);
    assert_eq!(c.signal.sample(), Preparing(Some(99.)));
    assert!(c.finish() < 5);
    assert!(shelf.is_preparing());
    for _ in 0..600 {
        c.step();
    }
    assert_eq!(calls(shelf.id.0), ["mount", "tick", "pre_render"]);
    assert!(!shelf.is_preparing());
}

#[test]
fn resize_promotes_an_unfinished_row_even_after_deadline() {
    let mut c = Case::new(20, vec![row(350., 55), row(2050., 12)]);
    c.to_preflight();
    for _ in 0..5 {
        c.step();
    }
    c.engine.set_viewport_size((520., 240.));
    c.clock.set(21);
    let turns = c.finish();
    assert!(turns > 55);
    let rows = c.group.children.get();
    assert!(!rows[0].is_preparing());
    assert_eq!(calls(rows[0].id.0), ["mount", "tick", "pre_render"]);
    assert!(rows[1].is_preparing());
}

#[test]
fn cancellation_does_not_keep_the_prefix_alive() {
    for steps in [0, 1, 5, 27] {
        let mut c = Case::new(80, vec![row(380., 80)]);
        c.to_preflight();
        let shelf = c.group.children.get()[0].clone();
        for _ in 0..steps {
            c.step();
        }
        let mounted = shelf.attached.get() > 0;
        c.engine.unmount();
        assert_eq!(c.signal.sample(), Cancelled);
        assert!(!c.engine.runtime_context.has_deferred_mounts());
        if mounted {
            assert_eq!(calls(shelf.id.0), ["mount", "pre_unmount", "unmount"]);
        }
        let weak = Rc::downgrade(&shelf);
        let signal = c.signal.clone();
        drop(shelf);
        drop(c);
        assert!(weak.upgrade().is_none());
        assert_eq!(signal.sample(), Cancelled);
    }
}

#[test]
fn dynamic_expansion_is_monotone_and_delay_is_not_inferred_from_queued_counts() {
    let c = Case::new(
        0,
        (0..80)
            .map(|i| row(if i % 3 == 0 { 0. } else { 2000. }, i % 8))
            .collect(),
    );
    c.finish();
    assert!(c.engine.runtime_context.has_deferred_mounts());
}

#[test]
fn stale_native_receipt_cannot_complete_a_replacement() {
    let mut c = Case::new(0, vec![Output::<true>::instantiate(output_args())]);
    let ctx = c.engine.runtime_context.clone();
    ctx.enable_native_staging();
    ctx.configure_visible_groups(true);
    ctx.visible_groups.borrow_mut().first_viewport_published();
    grant(&ctx, 500.);
    let (id, ticket, _) = ctx.ready_visible_groups().pop().unwrap();
    assert!(matches!(c.signal.sample(),Preparing(Some(v)) if v<100.));
    assert!(!ctx.open_visible_group(id, ticket.wrapping_add(1)));
    c.engine.unmount();
    assert!(!ctx.open_visible_group(id, ticket));
    assert_eq!(c.signal.sample(), Cancelled);
}

#[test]
fn pending_native_content_consumes_none_of_the_preflight_clock() {
    let c = Case::new(
        10,
        vec![Output::<true>::instantiate(output_args()), row(390., 8)],
    );
    let ctx = c.engine.runtime_context.clone();
    ctx.enable_native_staging();
    ctx.configure_visible_groups(true);
    ctx.visible_groups.borrow_mut().first_viewport_published();
    grant(&ctx, 500.);
    c.clock.set(500);
    assert!(matches!(c.signal.sample(),Preparing(Some(v)) if v<90.));
    let (id, ticket, _) = ctx.ready_visible_groups().pop().unwrap();
    assert!(ctx.open_visible_group(id, ticket));
    c.to_preflight();
    assert_eq!(c.signal.sample(), Preparing(Some(90.)));
    c.finish();
    assert!(!c.group.children.get()[1].is_preparing());
}

#[test]
fn resizing_into_parked_native_shelf_rechecks_acknowledgement() {
    let mut c = Case::new(
        30,
        vec![
            box_at(355., vec![Output::<true>::instantiate(output_args())]),
            row(502., 45),
        ],
    );
    let ctx = c.engine.runtime_context.clone();
    ctx.enable_native_staging();
    ctx.configure_visible_groups(true);
    ctx.visible_groups.borrow_mut().first_viewport_published();
    c.to_preflight();
    for _ in 0..35 {
        c.step();
    }
    let first = c.group.children.get()[0].clone();
    assert!(first.is_preparing());
    assert!(ctx.ready_visible_groups().is_empty());
    c.engine.set_viewport_size((485., 240.));
    c.clock.set(60);
    grant(&ctx, 200.);
    let (id, receipt, _) = ctx
        .ready_visible_groups()
        .pop()
        .expect("visible row needs late content");
    assert!(c.group.is_preparing());
    assert!(!ctx.open_visible_group(id, receipt + 1));
    assert!(ctx.open_visible_group(id, receipt));
    c.finish();
    assert!(!first.is_preparing());
    assert_eq!(calls(first.id.0), ["mount", "tick", "pre_render"]);
}

#[test]
fn a_deferred_child_prepared_during_preflight_keeps_its_own_lifetime() {
    let mut c = Case::new(
        50,
        vec![
            row(350., 0),
            box_at(460., vec![boundary(vec![component(vec![])])]),
        ],
    );
    c.finish();
    let outer = c.group.children.get()[1].clone();
    let nested = outer.children.get()[0].clone();
    for _ in 0..100 {
        c.step();
    }
    assert!(!nested.is_preparing());
    assert!(!c.engine.runtime_context.has_deferred_mounts());
    let leaf = nested.children.get()[0].clone();
    assert_eq!(calls(leaf.id.0), ["mount", "tick", "pre_render"]);
    c.engine.unmount();
    assert_eq!(
        calls(leaf.id.0),
        ["mount", "tick", "pre_render", "pre_unmount", "unmount"]
    );
}

#[test]
fn a_split_panel_in_an_offscreen_row_has_its_own_recovery_surface() {
    use pax_manifest::{SettingElement, TemplateNodeDefinition, Token, TypeId, ValueDefinition};
    const DEFERRED: &str = "pax_std::core::deferred::Deferred";
    static PANEL: crate::ErasedComponentDescriptor = crate::ErasedComponentDescriptor::new(
        DEFERRED,
        &(),
        || PaxAny::Builtin(PaxValue::default()),
        |_, _, _, _, _| {},
        |_, _| Default::default(),
        &[],
        |args| Boundary::<false>::instantiate(args),
    );
    let node = TemplateNodeDefinition {
        type_id: TypeId::build_singleton(DEFERRED, None),
        settings: Some(vec![SettingElement::Setting(
            Token::new_without_location("split".into()),
            ValueDefinition::LiteralValue(PaxValue::Bool(true)),
        )]),
        ..Default::default()
    };
    let mut args = output_args();
    args.template_node_type_id = Some(node.type_id.clone());
    args.prototypical_properties = crate::PropertiesInit::Template {
        descriptor: &PANEL,
        plan: Rc::new(crate::TemplatePropertyPlan::new(
            node,
            Default::default(),
            None,
            &[],
        )),
    };
    // No fixed height. A regular autosized child would join the row.
    let panel = Boundary::<false>::instantiate(args);
    let c = Case::new(0, vec![box_at(460., vec![panel])]);
    c.finish();
    let row = c.group.children.get()[0].clone();
    let ctx = &c.engine.runtime_context;
    assert!(row.is_preparing());
    c.step();
    let panel = row.children.get()[0].clone();
    assert!(ctx.observe_preparation(&row, 0).is_none());
    assert!(ctx.observe_preparation(&panel, 0).is_some());
    for _ in 0..100 {
        c.step();
    }
    assert!(!ctx.has_deferred_mounts());
}

#[test]
fn cancellation_after_parking_revokes_all_child_requests() {
    let mut c = Case::new(800, vec![row(355., 1), row(460., 100)]);
    c.to_preflight();
    // Wait for the next neighbor to attach. A single-step grant may go
    // to the foreground owner, so a fixed grant count is not a fence.
    let rows = c.group.children.get();
    for _ in 0..500 {
        c.step();
        if rows[1].attached.get() != 0 {
            break;
        }
    }
    assert_ne!(rows[1].attached.get(), 0);
    let first = rows[0].clone();
    assert!(first.is_preparing());
    assert_eq!(calls(first.id.0), ["mount", "tick", "pre_render"]);
    c.engine.unmount();
    assert_eq!(c.signal.sample(), Cancelled);
    assert!(!c.engine.runtime_context.has_deferred_mounts());
    assert_eq!(
        calls(first.id.0),
        ["mount", "tick", "pre_render", "pre_unmount", "unmount"]
    );
}

#[test]
fn no_work_is_pulled_by_observing_progress() {
    let c = Case::new(100, vec![row(355., 8)]);
    c.to_preflight();
    let row = c.group.children.get()[0].clone();
    assert!(calls(row.id.0).is_empty());
    for i in 0..200 {
        c.clock.set(i);
        let Preparing(Some(p)) = c.signal.sample() else {
            panic!("observation ended work")
        };
        assert!(p < 100.);
    }
    assert!(calls(row.id.0).is_empty());
    c.finish();
}

#[test]
fn progress_survives_repeated_insertions_before_measurement() {
    let visible = pax_runtime_api::LocalProperty::new(false);
    let c = Case::new(
        0,
        vec![when_true(visible.clone(), row(0., 25)), row(120., 20)],
    );
    let mut previous = 0.;
    for i in 0..1500 {
        if [8, 17, 25].contains(&i) {
            visible.set(i != 17);
            c.engine.runtime_context.drain_node_effects();
        }
        match c.signal.sample() {
            Preparing(next) => {
                let next = next.unwrap_or(0.);
                assert!(previous <= next && next < 100.);
                previous = next;
            }
            Ready => {
                assert!(previous > 0. && i > 25);
                return;
            }
            Cancelled => panic!("owner removed"),
        }
        c.step();
    }
    panic!("never revealed");
}

// Model a consistent 16ms frame cadence with 12 work units per frame.
// The number of work units is synthetic. No wall-clock speed assumption.
#[test]
fn compare_preflight_caps_with_an_immediate_scroll() {
    fn run(cap_ms: u64, target: usize, delegated: bool) -> (usize, usize) {
        CALLS.with_borrow_mut(Vec::clear);
        let clock = Rc::new(Cell::new(0u128));
        let read = clock.clone();
        let mut engine = crate::test_support::empty_engine(
            (320., 240.),
            Platform::Web,
            OS::Mac,
            Box::new(move || read.get()),
            Default::default(),
        );
        let ctx = engine.runtime_context.clone();
        let x = |i: usize| 360. + 640. * i as f64;
        let mut args = output_args();
        args.children = Some(RefCell::new((0..40).map(|i| row(x(i), 36)).collect()));
        let root =
            engine.mount_root_component(component(vec![Boundary::<true, true>::instantiate(args)]));
        let group = root.children.get()[0].clone();
        let signal = ctx.observe_preparation(&group, cap_ms).unwrap();
        let id = group.id.to_u32();
        if delegated {
            ctx.set_root_scroller_id(Some(id));
        }
        let scroll = |offset| {
            if delegated {
                ctx.set_visual_viewport_state(crate::VisualViewportState {
                    width: 320.,
                    height: 240.,
                    page_scroll_x: offset,
                    ..Default::default()
                });
            } else {
                ctx.set_scroller_surface_state(
                    id,
                    crate::ScrollerSurfaceState {
                        scroll_x: offset,
                        presentation_scroll_x: offset,
                        viewport_width: 320.,
                        viewport_height: 240.,
                        content_width: x(40),
                        content_height: 240.,
                        clip_content: true,
                        ..Default::default()
                    },
                );
            }
            ctx.drain_node_effects();
        };
        let frame = || {
            grant(&ctx, 12.);
            clock.set(clock.get() + 16);
        };
        scroll(0.);
        let mut reveal = 0;
        while group.is_preparing() {
            frame();
            reveal += 1;
            assert!(reveal < 100);
        }
        assert_eq!(signal.sample(), Ready);
        let rows = group.children.get();
        assert!(rows[39].is_preparing());
        scroll(x(target));
        let mut after = 0;
        while rows[target].is_preparing() {
            frame();
            after += 1;
            assert!(after < 50);
        }
        assert_eq!(calls(rows[target].id.0), ["mount", "tick", "pre_render"]);
        engine.unmount();
        (reveal, after)
    }
    for delegated in [true, false] {
        for target in [0, 39] {
            let results = [0, 64, 160, 480].map(|cap| run(cap, target, delegated));
            if target == 0 {
                assert!(results[0].1 > results[1].1);
                assert_eq!(results[3].1, 0);
            } else {
                assert!(results.iter().all(|r| r.1 > 0));
            }
        }
    }
}

#[test]
fn the_boundary_reads_its_preflight_property_once_even_without_an_indicator() {
    use pax_runtime_api::{Duration, LocalProperty, Variable};
    for millis in [0, 100] {
        let mut engine = live();
        let ctx = engine.runtime_context.clone();
        let root = engine.mount_root_component(component(vec![boundary(vec![row(380., 5)])]));
        let owner = root.children.get()[0].clone();
        let cap = LocalProperty::new(Duration::Milliseconds(millis.into()));
        owner.properties_scope.borrow_mut().insert(
            "preflight".into(),
            Variable::new_from_typed_property(cap.clone()),
        );
        ctx.drain_node_effects();
        step(&ctx);
        cap.set(Duration::Milliseconds((100 - millis).into()));
        for _ in 0..500 {
            if !owner.is_preparing() {
                break;
            }
            step(&ctx);
        }
        assert!(!owner.is_preparing());
        assert_eq!(owner.children.get()[0].is_preparing(), millis == 0);
        engine.unmount();
    }
}
