use super::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Barrier,
    },
    thread,
};

#[test]
fn unobserved_replacement_cutoff_starts_at_first_read_or_subscription() {
    let graph = PropertyGraph::new(|| {});
    let _entered = graph.enter();
    let input = LocalProperty::new(1_u32);
    let calls = Rc::new(Cell::new(0));
    let bind = |p: &LocalProperty<u32>| {
        let source = input.clone();
        let calls = calls.clone();
        p.replace_with_lazy(LocalProperty::computed_with_cutoff(
            move || {
                calls.set(calls.get() + 1);
                source.get()
            },
            &[input.untyped()],
            u32::eq,
        ));
    };

    let read = LocalProperty::default();
    let observed = LocalProperty::default();
    bind(&read);
    bind(&observed);
    input.set(2);
    drain_effects(32);
    assert_eq!(calls.get(), 0);
    assert_eq!(read.get(), 2);
    assert_eq!(calls.get(), 1);

    let value = observed.clone();
    let seen = Rc::new(Cell::new(0));
    let output = seen.clone();
    let listener = LocalProperty::computed(move || output.set(value.get()), &[observed.untyped()]);
    register_effect_property(&listener);
    drain_effects(32);
    assert_eq!(seen.get(), 2);
    assert_eq!(calls.get(), 2);
    input.set(3);
    assert_eq!(read.get(), 3);
    drain_effects(32);
    assert_eq!(seen.get(), 3);
}

#[test]
fn property_names_follow_the_entered_graph_and_debug_mode() {
    let baseline = cfg!(debug_assertions);
    assert_eq!(property_names_enabled(), baseline);
    let graph = PropertyGraph::new(|| {});
    let other = PropertyGraph::new(|| {});
    {
        let _entered = graph.enter();
        assert_eq!(property_names_enabled(), baseline);
        graph.set_diagnostic_names_enabled(true);
        assert!(property_names_enabled());
        {
            let _nested = other.enter();
            assert_eq!(property_names_enabled(), baseline);
        }
        assert!(property_names_enabled());
        graph.set_diagnostic_names_enabled(false);
        assert_eq!(property_names_enabled(), baseline);
    }
    graph.close();
    other.close();
}

#[test]
fn startup_profile_counts_cutoffs_without_replaying_effects() {
    let graph = PropertyGraph::new(|| {});
    graph.set_diagnostic_names_enabled(true);
    let _entered = graph.enter();
    let source = LocalProperty::new(1_u32);
    let input = source.clone();
    let cutoff = LocalProperty::computed_with_cutoff_and_name(
        move || input.get(),
        &[source.untyped()],
        u32::eq,
        "bounds (node id: 7)",
    );
    let seen = Rc::new(RefCell::new(Vec::new()));
    let output = seen.clone();
    let input = cutoff.clone();
    let effect = LocalProperty::computed_with_name(
        move || output.borrow_mut().push(input.get()),
        &[cutoff.untyped()],
        "native update (node id: 7)",
    );
    register_effect_property(&effect);
    let mut profile = ReactiveWorkProfile::default();
    let mut time = 0.;
    let mut now = || {
        time += 1.;
        time
    };
    assert_eq!(drain_effects_profiled(10, &mut profile, &mut now), 2);
    source.set(1);
    assert_eq!(drain_effects_profiled(10, &mut profile, &mut now), 1);
    source.set(2);
    assert_eq!(drain_effects_profiled(10, &mut profile, &mut now), 2);
    assert_eq!(*seen.borrow(), vec![1, 2]);
    let report = profile.into_report(1);
    assert_eq!(report.totals.effects, 2);
    assert_eq!(report.totals.cutoffs_initialized, 1);
    assert_eq!(report.totals.cutoffs_suppressed, 1);
    assert_eq!(report.totals.cutoffs_propagated, 1);
    assert_eq!(report.totals.inclusive_ms, 5.);
    assert_eq!(report.categories.len(), 2);
    assert_eq!(report.top_properties[0].0, "bounds (node id: 7)");
    assert_eq!(report.omitted_labels, 1);
    assert!(!has_pending_effects());
    graph.close();
}

#[test]
fn startup_profile_names_follow_rebinding_and_remain_graph_local() {
    let graph = PropertyGraph::new(|| {});
    let other = PropertyGraph::new(|| {});
    graph.set_diagnostic_names_enabled(true);
    let a = {
        let _entered = graph.enter();
        let a = LocalProperty::computed_with_name(|| (), &[], "old name");
        a.replace_with(LocalProperty::computed_with_name(
            || (),
            &[],
            "replacement (node id: 9)",
        ));
        register_effect_property(&a);
        a
    };
    let b = {
        let _entered = other.enter();
        let b = LocalProperty::computed_with_name(|| (), &[], "must not be retained");
        register_effect_property(&b);
        b
    };
    let mut profile = ReactiveWorkProfile::default();
    {
        let _entered = graph.enter();
        assert_eq!(drain_effects_profiled(10, &mut profile, || 0.), 1);
    }
    let report = profile.into_report(64);
    assert_eq!(report.top_properties[0].0, "replacement (node id: 9)");
    assert_eq!(report.totals.effects, 1);
    let mut profile = ReactiveWorkProfile::default();
    {
        let _entered = other.enter();
        assert_eq!(drain_effects_profiled(10, &mut profile, || 0.), 1);
    }
    assert_eq!(
        profile.into_report(64).top_properties[0].0,
        "<unnamed effect>"
    );
    for (owner, slot, expected) in [
        (&graph, &a, "inline (node id: 9)"),
        (&other, &b, "<unnamed effect>"),
    ] {
        let _entered = owner.enter();
        slot.replace_with_computed(|| (), &[], Some("inline (node id: 9)"));
        let mut profile = ReactiveWorkProfile::default();
        assert_eq!(drain_effects_profiled(10, &mut profile, || 0.), 1);
        assert_eq!(profile.into_report(64).top_properties[0].0, expected);
    }
    graph.set_diagnostic_names_enabled(false);
    {
        let _entered = graph.enter();
        a.invalidate();
        let mut profile = ReactiveWorkProfile::default();
        drain_effects_profiled(10, &mut profile, || 0.);
        assert_eq!(
            profile.into_report(64).top_properties[0].0,
            "<unnamed effect>"
        );
    }
    drop((a, b));
    graph.close();
    other.close();
}

#[test]
fn a_new_projection_publishes_on_its_first_change() {
    let graph = PropertyGraph::new(|| {});
    let _entered = graph.enter();
    let shared = Property::new(7_u32);
    let local = shared.local();
    assert_eq!(local.get(), 7);
    assert_eq!(pending_effect_count(), 0);
    let source = LocalProperty::new(13_u32);
    let input = source.clone();
    local.replace_with_computed(move || input.get(), &[source.untyped()], None);
    assert!(has_pending_effects());
    drain_effects(16);
    assert_eq!(shared.get(), 13);
    source.set(21);
    drain_effects(16);
    let worker = shared.clone();
    thread::spawn(move || {
        assert_eq!(worker.get(), 21);
        worker.set(34);
    })
    .join()
    .unwrap();
    assert_eq!(graph.import(), 1);
    assert_eq!(local.get(), 34);
    graph.close();
}

#[test]
fn worker_publication_uses_shared_storage_and_only_owner_evaluates() {
    fn send_sync<T: Send + Sync>() {}
    send_sync::<Property<u32>>();
    let wakes = Arc::new(AtomicUsize::new(0));
    let signal = wakes.clone();
    let graph = PropertyGraph::new(move || {
        signal.fetch_add(1, Ordering::SeqCst);
    });
    let _entered = graph.enter();
    let shared = Property::new(7_u32);
    let local = shared.local();
    assert_eq!(shared.observed_revision(), Some(0));
    let source = local.clone();
    let owner = thread::current().id();
    let evaluations = Rc::new(Cell::new(0));
    let count = evaluations.clone();
    let computed = LocalProperty::computed(
        move || {
            assert_eq!(thread::current().id(), owner);
            count.set(count.get() + 1);
            source.get() * 2
        },
        &[local.untyped()],
    );
    assert_eq!(computed.get(), 14);
    let worker = shared.clone();
    thread::spawn(move || {
        let unrelated = LocalProperty::new(99_u32);
        assert_eq!(worker.get(), 7);
        for value in 8..=21 {
            worker.set(value);
        }
        assert_eq!(unrelated.get(), 99);
    })
    .join()
    .unwrap();
    assert_eq!(shared.get(), 21);
    assert_eq!(shared.observed_revision(), Some(0));
    assert_eq!(computed.get(), 14);
    assert_eq!(evaluations.get(), 1);
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    assert_eq!(graph.import(), 1);
    assert_eq!(shared.observed_revision(), Some(shared.revision()));
    assert_eq!(computed.get(), 42);
    assert_eq!(evaluations.get(), 2);
    shared.set(22);
    assert_eq!(wakes.load(Ordering::SeqCst), 2);
    graph.close();
    shared.set(23);
    assert_eq!(wakes.load(Ordering::SeqCst), 2);
    assert_eq!(graph.import(), 0);
}

#[test]
fn concurrent_updates_are_atomic_and_callbacks_run_once() {
    let value = Property::new(0_usize);
    let calls = Arc::new(AtomicUsize::new(0));
    let barrier = Arc::new(Barrier::new(5));
    let workers: Vec<_> = (0..4)
        .map(|_| {
            let value = value.clone();
            let calls = calls.clone();
            let barrier = barrier.clone();
            thread::spawn(move || {
                barrier.wait();
                for _ in 0..1000 {
                    value.update(|n| {
                        calls.fetch_add(1, Ordering::Relaxed);
                        *n += 1;
                    });
                }
            })
        })
        .collect();
    barrier.wait();
    for worker in workers {
        worker.join().unwrap();
    }
    assert_eq!(value.get(), 4000);
    assert_eq!(calls.load(Ordering::Relaxed), 4000);
    assert_eq!(value.revision(), 4000);
    assert!(!value.set_if_neq(4000));
    assert_eq!(value.revision(), 4000);
}

#[test]
fn read_snapshots_allow_reentrant_mutation_and_update_panic_rolls_back() {
    let value = Property::new(1_u32);
    value.read(|snapshot| {
        value.set(2);
        assert_eq!(*snapshot, 1);
        assert_eq!(value.get(), 2);
    });
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        value.update(|draft| {
            *draft = 99;
            panic!("stop");
        });
    }));
    assert!(failed.is_err());
    assert_eq!(value.get(), 2);
    value.update(|n| *n += 1);
    assert_eq!(value.get(), 3);
    let recursive = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        value.update(|_| value.set(999));
    }));
    assert!(recursive.is_err());
    assert_eq!(value.get(), 3);
    value.set(4);
    assert_eq!(value.get(), 4);
}

#[test]
fn local_alias_writes_and_computed_outputs_publish_back_to_shared_state() {
    let graph = PropertyGraph::new(|| {});
    let _entered = graph.enter();
    let source = Property::new(2_u32);
    let local = source.local();
    let alias = Property::<u32>::from_local(local.clone());
    local.set(3);
    assert_eq!(source.get(), 3);
    assert_eq!(alias.get(), 3);
    let read = local.clone();
    let computed = LocalProperty::computed(move || read.get() * 10, &[local.untyped()]);
    let output = Property::<u32>::from_local(computed);
    assert_eq!(output.get(), 30);
    source.set(4);
    assert_eq!(output.get(), 30);
    graph.import();
    drain_effects(100);
    assert_eq!(output.get(), 40);
    graph.close();
}

#[test]
fn local_writes_follow_attachment_and_worker_import_does_not_republish() {
    let graph = PropertyGraph::new(|| {});
    let _entered = graph.enter();
    let scope = graph.binding_scope();
    let local = LocalProperty::new(0_u32);
    local.set(1);
    let shared = {
        let _scope = scope.enter();
        Property::from_local(local.clone())
    };
    assert_eq!(shared.get(), 1);
    let initial = shared.revision();
    local.set(2);
    assert_eq!((shared.get(), shared.revision()), (2, initial + 1));

    let worker = shared.clone();
    thread::spawn(move || worker.set(3)).join().unwrap();
    let written = shared.revision();
    assert_eq!(graph.import(), 1);
    drain_effects(16);
    assert_eq!(local.get(), 3);
    assert_eq!(shared.revision(), written);

    scope.close();
    local.set(4);
    assert_eq!(local.get(), 4);
    assert_eq!((shared.get(), shared.revision()), (3, written));
    scope.resume();
    assert_eq!(local.get(), 3);
    local.set(5);
    assert_eq!((shared.get(), shared.revision()), (5, written + 1));
    scope.close();
    graph.close();
}

#[test]
fn literal_binding_publishes_on_settlement_without_an_animation() {
    let graph = PropertyGraph::new(|| {});
    let _entered = graph.enter();
    let label = Property::new(String::from("default"));
    label.replace_with(LocalProperty::new(String::from("authored")));
    drain_effects(100);
    assert_eq!(label.get(), "authored");
    graph.close();
}

#[test]
fn publication_during_evaluation_waits_for_next_import() {
    let graph = PropertyGraph::new(|| {});
    let _entered = graph.enter();
    let value = Property::new(1_u32);
    let local = value.local();
    let read = local.clone();
    let write = value.clone();
    let computed = LocalProperty::computed(
        move || {
            let before = read.get();
            write.set(before + 1);
            assert_eq!(read.get(), before);
            before
        },
        &[local.untyped()],
    );
    assert_eq!(computed.get(), 1);
    assert_eq!(value.get(), 2);
    assert_eq!(computed.get(), 1);
    graph.import();
    assert_eq!(computed.get(), 2);
    assert_eq!(value.get(), 3);
    graph.close();
}

#[test]
fn two_graphs_observe_independently_and_closed_graph_cannot_receive() {
    let value = Property::new(10_u32);
    let first = PropertyGraph::new(|| {});
    let a = {
        let _entered = first.enter();
        value.local()
    };
    let second = PropertyGraph::new(|| {});
    let b = {
        let _entered = second.enter();
        value.local()
    };
    value.set(11);
    first.import();
    assert_eq!(a.get(), 11);
    assert_eq!(b.get(), 10);
    first.close();
    value.set(12);
    second.import();
    assert_eq!(a.get(), 11);
    assert_eq!(b.get(), 12);
    second.close();
}

#[test]
fn dropped_shared_handles_release_owner_thread_graph_entries() {
    let before = property_table_total_properties_count();
    let graph = PropertyGraph::new(|| {});
    {
        let _entered = graph.enter();
        let value = Property::new(1_u32);
        let local = value.local();
        assert_eq!(local.get(), 1);
        thread::spawn(move || drop(value)).join().unwrap();
    }
    graph.collect();
    assert_eq!(property_table_total_properties_count(), before);
    graph.close();
}

fn property_with_owner_drop(on_drop: impl FnOnce() + 'static) -> Property<u32> {
    struct OnDrop(Option<Box<dyn FnOnce()>>);
    impl Drop for OnDrop {
        fn drop(&mut self) {
            self.0.take().unwrap()();
        }
    }
    let guard = OnDrop(Some(Box::new(on_drop)));
    Property::from_local(LocalProperty::computed(
        move || {
            let _ = &guard;
            1_u32
        },
        &[],
    ))
}

#[test]
fn worker_final_drop_is_reclaimed_by_import_on_owner_thread() {
    let before = property_table_total_properties_count();
    let wakes = Arc::new(AtomicUsize::new(0));
    let signal = wakes.clone();
    let graph = PropertyGraph::new(move || {
        signal.fetch_add(1, Ordering::SeqCst);
    });
    let _entered = graph.enter();
    let drops = Rc::new(Cell::new(0));
    let observed = drops.clone();
    let owner = thread::current().id();
    let value = property_with_owner_drop(move || {
        assert_eq!(thread::current().id(), owner);
        observed.set(observed.get() + 1);
    });
    thread::spawn(move || drop(value)).join().unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    assert_eq!(drops.get(), 0);
    assert!(graph.has_pending());
    assert_eq!(graph.import(), 0);
    assert_eq!(drops.get(), 1);
    assert!(!graph.has_pending());
    assert_eq!(property_table_total_properties_count(), before);
    graph.close();
}

#[test]
fn queued_update_and_final_drop_coalesce_without_importing_a_dead_value() {
    let graph = PropertyGraph::new(|| {});
    let _entered = graph.enter();
    let value = Property::new(1_u32);
    let retained = value.local();
    value.set(2);
    thread::spawn(move || drop(value)).join().unwrap();
    assert_eq!(graph.import_batch(1), 0);
    assert!(!graph.has_pending());
    // A retained local view remains readable after its shared owner disappears.
    assert_eq!(retained.get(), 1);
    retained.set(3);
    assert_eq!(retained.get(), 3);
    graph.close();
}

#[test]
fn live_and_dead_identities_share_the_fifo_import_budget() {
    let graph = PropertyGraph::new(|| {});
    let _entered = graph.enter();
    let a = Property::new(0_u32);
    let b = Property::new(0_u32);
    let a_local = a.local();
    let b_local = b.local();
    let drops = Rc::new(Cell::new(0));
    let observed = drops.clone();
    let dead = property_with_owner_drop(move || observed.set(observed.get() + 1));
    a.set(1);
    drop(dead);
    b.set(2);
    assert_eq!(graph.import_batch(0), 0);
    assert_eq!(drops.get(), 0);
    assert!(graph.has_pending());
    assert_eq!(graph.import_batch(1), 1);
    assert_eq!(a_local.get(), 1);
    assert_eq!(b_local.get(), 0);
    assert_eq!(drops.get(), 0);
    assert_eq!(graph.import_batch(1), 0);
    assert_eq!(drops.get(), 1);
    assert!(graph.has_pending());
    assert_eq!(graph.import_batch(1), 1);
    assert_eq!(b_local.get(), 2);
    assert!(!graph.has_pending());
    graph.close();
}

#[test]
fn retirement_destructor_can_attach_and_publish_without_graph_borrows() {
    let graph = PropertyGraph::new(|| {});
    let _entered = graph.enter();
    let value = Property::new(0_u32);
    let local = value.local();
    let published = value.clone();
    let graph_at_drop = graph.clone();
    let dead = property_with_owner_drop(move || {
        let _entered = graph_at_drop.enter();
        published.set(7);
        let transient = Property::new(9_u32);
        assert_eq!(transient.local().get(), 9);
    });
    drop(dead);
    assert_eq!(graph.import_batch(1), 0);
    assert_eq!(local.get(), 0);
    assert!(graph.has_pending());
    assert_eq!(graph.import(), 1);
    assert_eq!(local.get(), 7);
    assert!(!graph.has_pending());
    graph.close();
}

#[test]
fn retirement_destructor_queues_another_final_drop_for_a_later_batch() {
    let graph = PropertyGraph::new(|| {});
    let _entered = graph.enter();
    let drops = Rc::new(Cell::new(0));
    let observed = drops.clone();
    let second = property_with_owner_drop(move || observed.set(observed.get() + 1));
    let first = property_with_owner_drop(move || drop(second));
    drop(first);
    assert_eq!(graph.import_batch(1), 0);
    assert_eq!(drops.get(), 0);
    assert!(graph.has_pending());
    assert_eq!(graph.import_batch(1), 0);
    assert_eq!(drops.get(), 1);
    assert!(!graph.has_pending());
    graph.close();
}

#[test]
fn import_freezes_all_snapshots_before_clone_can_publish_another_value() {
    use std::sync::atomic::AtomicBool;
    #[derive(Default)]
    struct PublishOnClone {
        armed: Arc<AtomicBool>,
        target: Option<Property<u32>>,
    }
    impl Clone for PublishOnClone {
        fn clone(&self) -> Self {
            if self.armed.swap(false, Ordering::SeqCst) {
                self.target.as_ref().unwrap().set(99);
            }
            Self {
                armed: self.armed.clone(),
                target: self.target.clone(),
            }
        }
    }
    impl crate::Interpolatable for PublishOnClone {}
    let graph = PropertyGraph::new(|| {});
    let _entered = graph.enter();
    let second = Property::new(0_u32);
    let second_local = second.local();
    let first = Property::new(PublishOnClone::default());
    let _first_local = first.local();
    let armed = Arc::new(AtomicBool::new(false));
    first.set(PublishOnClone {
        armed: armed.clone(),
        target: Some(second.clone()),
    });
    second.set(2);
    armed.store(true, Ordering::SeqCst);
    assert_eq!(graph.import(), 2);
    assert_eq!(second.get(), 99);
    assert_eq!(second_local.get(), 2);
    assert!(graph.has_pending());
    assert_eq!(graph.import(), 1);
    assert_eq!(second_local.get(), 99);
    assert!(!graph.has_pending());
    graph.close();
}

#[test]
fn final_drop_during_an_import_action_retires_an_already_prepared_identity() {
    use std::sync::{atomic::AtomicBool, Mutex};
    #[derive(Default)]
    struct DropOnClone {
        armed: Arc<AtomicBool>,
        target: Arc<Mutex<Option<Property<u32>>>>,
    }
    impl Clone for DropOnClone {
        fn clone(&self) -> Self {
            if self.armed.swap(false, Ordering::SeqCst) {
                let last_owner = self.target.lock().unwrap().take();
                drop(last_owner);
            }
            Self {
                armed: self.armed.clone(),
                target: self.target.clone(),
            }
        }
    }
    impl crate::Interpolatable for DropOnClone {}
    let graph = PropertyGraph::new(|| {});
    let _entered = graph.enter();
    let drops = Rc::new(Cell::new(0));
    let observed = drops.clone();
    let owner = thread::current().id();
    let second = property_with_owner_drop(move || {
        assert_eq!(thread::current().id(), owner);
        observed.set(observed.get() + 1);
    });
    let retained = second.local();
    let first = Property::new(DropOnClone::default());
    let _first_local = first.local();
    let armed = Arc::new(AtomicBool::new(false));
    let target = Arc::new(Mutex::new(None));
    first.set(DropOnClone {
        armed: armed.clone(),
        target: target.clone(),
    });
    second.set(2);
    *target.lock().unwrap() = Some(second);
    armed.store(true, Ordering::SeqCst);
    assert_eq!(graph.import(), 2);
    assert_eq!(retained.get(), 2);
    assert!(!graph.has_pending());
    assert_eq!(drops.get(), 0);
    drop(retained);
    assert_eq!(drops.get(), 1);
    graph.close();
}

#[test]
fn nested_conversion_uses_explicit_graph_snapshots() {
    use crate::{Size, Stroke, ToPaxValue};
    let graph = PropertyGraph::new(|| {});
    let _entered = graph.enter();
    let stroke = Stroke::default();
    stroke.width.set(Size::Pixels(2.into()));
    let frozen = stroke.clone().to_pax_value_in_graph();
    let width = stroke.width.clone();
    thread::spawn(move || width.set(Size::Pixels(5.into())))
        .join()
        .unwrap();
    assert_eq!(stroke.clone().to_pax_value_in_graph(), frozen);
    assert_ne!(stroke.clone().to_pax_value(), frozen);
    graph.import();
    assert_eq!(
        stroke.clone().to_pax_value_in_graph(),
        stroke.to_pax_value()
    );
    graph.close();
}

#[test]
fn shared_cutoff_outputs_publish_only_accepted_values() {
    let graph = PropertyGraph::new(|| {});
    let _entered = graph.enter();
    let source = Property::new(10_u32);
    let local = source.local();
    let read = local.clone();
    let computed = LocalProperty::computed_with_cutoff(
        move || read.get() / 10,
        &[local.untyped()],
        |a, b| a == b,
    );
    let result = Property::from_local(computed);
    assert_eq!(result.get(), 1);
    let revision = result.revision();
    source.set(11);
    graph.import();
    drain_effects(100);
    assert_eq!(result.revision(), revision);
    source.set(20);
    graph.import();
    drain_effects(100);
    assert_eq!(result.get(), 2);
    assert_eq!(result.revision(), revision + 1);
    graph.close();
}

#[test]
fn replacing_the_last_queued_cutoff_releases_the_graphs_wait() {
    let graph = PropertyGraph::new(|| {});
    let _graph = graph.enter();
    for copy_binding in [false, true] {
        let input = LocalProperty::new(1_u32);
        let read = input.clone();
        let slot =
            LocalProperty::computed_with_cutoff(move || read.get(), &[input.untyped()], u32::eq);
        assert_eq!(slot.get(), 1);
        input.set(2);
        assert!(super::has_pending_effects());
        if copy_binding {
            slot.replace_with(LocalProperty::new(17));
        } else {
            slot.replace_with_literal(17, None);
        }
        assert!(!super::has_pending_effects());
        assert_eq!(slot.get(), 17);
    }
}

#[test]
fn literal_replacement_disconnects_queued_cutoff_and_publishes_synchronously() {
    let graph = PropertyGraph::new(|| {});
    let _graph = graph.enter();
    let input = LocalProperty::new(3_u32);
    let read = input.clone();
    let slot =
        LocalProperty::computed_with_cutoff(move || read.get() % 2, &[input.untyped()], u32::eq);
    let shared = Property::from_local(slot.clone());
    assert_eq!(shared.get(), 1);
    let read = slot.clone();
    let observed = Rc::new(Cell::new(0));
    let last = observed.clone();
    let effect = LocalProperty::computed(move || last.set(read.get()), &[slot.untyped()]);
    register_effect_property(&effect);
    drain_effects(100);

    input.set(4);
    slot.replace_with_literal(17, None);
    assert_eq!(slot.get(), 17);
    assert_eq!(shared.get(), 17);
    drain_effects(100);
    assert_eq!(observed.get(), 17);
    input.set(9);
    drain_effects(100);
    assert_eq!(slot.get(), 17);
    assert_eq!(shared.get(), 17);
}

#[test]
fn evaluator_keeps_its_graph_when_another_graph_is_entered() {
    let shared = Property::new(1_u32);
    let first = PropertyGraph::new(|| {});
    let installed = LocalProperty::new(0);
    let computed = {
        let _entered = first.enter();
        let local = shared.local();
        let replacement_source = shared.clone();
        installed.replace_with_computed(
            move || replacement_source.local().get(),
            &[local.untyped()],
            None,
        );
        let value = shared.clone();
        LocalProperty::computed(move || value.local().get(), &[local.untyped()])
    };
    let second = PropertyGraph::new(|| {});
    let _entered = second.enter();
    shared.set(2);
    assert_eq!(shared.local().get(), 2);
    assert_eq!(computed.get(), 1);
    assert_eq!(installed.get(), 1);
    first.import();
    assert_eq!(computed.get(), 2);
    assert_eq!(installed.get(), 2);
    first.close();
    second.close();
}

#[test]
fn draining_one_application_does_not_run_another_applications_effects() {
    let first = PropertyGraph::new(|| {});
    let second = PropertyGraph::new(|| {});
    let first_runs = Rc::new(Cell::new(0));
    let second_runs = Rc::new(Cell::new(0));
    let make_effect = |graph: &PropertyGraph, runs: Rc<Cell<u32>>| {
        let _entered = graph.enter();
        let effect = LocalProperty::computed(move || runs.set(runs.get() + 1), &[]);
        register_effect_property(&effect);
        effect
    };
    let _a = make_effect(&first, first_runs.clone());
    let _b = make_effect(&second, second_runs.clone());
    {
        let _entered = first.enter();
        assert_eq!(pending_effect_count(), 1);
        drain_effects(100);
        assert_eq!(pending_effect_count(), 0);
    }
    assert_eq!(first_runs.get(), 1);
    assert_eq!(second_runs.get(), 0);
    {
        let _entered = second.enter();
        assert_eq!(pending_effect_count(), 1);
        drain_effects(100);
        assert_eq!(pending_effect_count(), 0);
    }
    assert_eq!(second_runs.get(), 1);
}

#[test]
fn pending_work_count_includes_cutoffs_and_unowned_work_without_evaluating() {
    drain_effects(100);
    let unowned = LocalProperty::computed(|| (), &[]);
    register_effect_property(&unowned);
    let first = PropertyGraph::new(|| {});
    let second = PropertyGraph::new(|| {});
    let _other_effect = {
        let _entered = second.enter();
        let effect = LocalProperty::computed(|| (), &[]);
        register_effect_property(&effect);
        effect
    };
    {
        let _entered = first.enter();
        let source = LocalProperty::new(1);
        let read = source.clone();
        let cutoff =
            LocalProperty::computed_with_cutoff(move || read.get(), &[source.untyped()], i32::eq);
        assert_eq!(cutoff.get(), 1);
        source.set(2);
        assert_eq!(
            pending_effect_count(),
            2,
            "one cutoff and the unowned effect"
        );
        let report = drain_effects_with_report(1);
        assert_eq!(
            report.cutoffs_evaluated, 1,
            "counting did not evaluate the cutoff"
        );
        assert_eq!(pending_effect_count(), 1);
        drain_effects(100);
        assert_eq!(pending_effect_count(), 0);
    }
    {
        let _entered = second.enter();
        assert_eq!(pending_effect_count(), 1, "other graph work is still queued");
        drain_effects(100);
    }
    first.close();
    second.close();
}

#[test]
fn unmount_detaches_retained_data_and_remount_restores_existing_local_identity() {
    let wakes = Arc::new(AtomicUsize::new(0));
    let signal = wakes.clone();
    let graph = PropertyGraph::new(move || {
        signal.fetch_add(1, Ordering::SeqCst);
    });
    let _entered = graph.enter();
    let shared = Property::new(1_u32);
    let scope = graph.binding_scope();
    let local = {
        let _scope = scope.enter();
        shared.local()
    };
    let local_id = local.untyped().get_id();
    // An unscoped revisit must not pin a mounted view's projection.
    assert_eq!(shared.local().untyped().get_id(), local_id);
    scope.close();
    let worker = shared.clone();
    thread::spawn(move || worker.set(2)).join().unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
    assert_eq!(graph.import(), 0);
    assert_eq!(local.get(), 1);
    scope.resume();
    let _scope = scope.enter();
    assert_eq!(shared.local().untyped().get_id(), local_id);
    assert_eq!(local.get(), 2);
    shared.set(3);
    graph.import();
    assert_eq!(local.get(), 3);
    scope.close();
    graph.close();
}

#[test]
fn unmount_releases_local_evaluator_when_only_shared_value_is_retained() {
    let before = property_table_total_properties_count();
    let graph = PropertyGraph::new(|| {});
    let _entered = graph.enter();
    let scope = graph.binding_scope();
    let captured = Rc::new(());
    let shared = {
        let _scope = scope.enter();
        let captured = captured.clone();
        Property::from_local(LocalProperty::computed(
            move || {
                let _ = &captured;
                42_u32
            },
            &[],
        ))
    };
    assert_eq!(Rc::strong_count(&captured), 2);
    scope.close();
    graph.collect();
    assert_eq!(Rc::strong_count(&captured), 1);
    assert_eq!(property_table_total_properties_count(), before);
    assert_eq!(shared.get(), 42);
    shared.set(43);
    assert!(!graph.has_pending());
    graph.close();
}

#[test]
fn unmount_does_not_detach_another_live_views_projection() {
    let graph = PropertyGraph::new(|| {});
    let _entered = graph.enter();
    let shared = Property::new(1_u32);
    let first = graph.binding_scope();
    let second = graph.binding_scope();
    let a = {
        let _scope = first.enter();
        shared.local()
    };
    let b = {
        let _scope = second.enter();
        shared.local()
    };
    assert_eq!(a.untyped().get_id(), b.untyped().get_id());
    first.close();
    shared.set(2);
    assert_eq!(graph.import(), 1);
    assert_eq!(b.get(), 2);
    drain_effects(100);
    second.close();
    shared.set(3);
    assert!(!graph.has_pending());
    graph.close();
}

#[test]
fn retained_computation_cannot_resubscribe_after_its_view_closes() {
    let graph = PropertyGraph::new(|| {});
    let _entered = graph.enter();
    let shared = Property::new(1_u32);
    let scope = graph.binding_scope();
    let (local, computed) = {
        let _scope = scope.enter();
        let local = shared.local();
        let read = shared.clone();
        let computed = LocalProperty::computed(move || read.local().get(), &[local.untyped()]);
        (local, computed)
    };
    assert_eq!(computed.get(), 1);
    scope.close();
    shared.set(2);
    local.set(3);
    assert_eq!(computed.get(), 3);
    shared.set(4);
    assert!(!graph.has_pending());
    scope.resume();
    assert_eq!(computed.get(), 4);
    graph.close();
}

#[test]
fn remount_recomputes_a_retained_derived_binding_from_new_shared_inputs() {
    let graph = PropertyGraph::new(|| {});
    let _entered = graph.enter();
    let scope = graph.binding_scope();
    let input = Property::new(2_u32);
    let (result, retained) = {
        let _scope = scope.enter();
        let read = input.local();
        let deps = [read.untyped()];
        let computed = LocalProperty::computed(move || read.get() * 10, &deps);
        (Property::from_local(computed.clone()), computed)
    };
    assert_eq!(result.get(), 20);
    scope.close();
    input.set(7);
    assert!(!graph.has_pending());
    scope.resume();
    drain_effects(100);
    assert_eq!(retained.get(), 70);
    assert_eq!(result.get(), 70);
    graph.close();
}

#[test]
fn retained_local_computations_remain_readable_without_reviving_a_view() {
    let graph = PropertyGraph::new(|| {});
    let _graph = graph.enter();
    let scope = graph.binding_scope();
    let input = LocalProperty::new(1_u32);
    let calls = Rc::new(Cell::new(0));
    let computed = LocalProperty::default();
    {
        let _scope = scope.enter();
        let source = input.clone();
        let count = calls.clone();
        computed.replace_with(LocalProperty::computed(
            move || {
                count.set(count.get() + 1);
                source.get() * 2
            },
            &[input.untyped()],
        ));
    }
    assert_eq!(computed.get(), 2);
    scope.close();
    input.set(3);
    assert_eq!(computed.get(), 6);
    assert_eq!(calls.get(), 2);
    scope.resume();
    assert_eq!(computed.get(), 6);
    assert_eq!(calls.get(), 2);
    graph.close();
}

#[test]
fn bounded_imports_are_fifo_and_request_continuation() {
    let wakes = Arc::new(AtomicUsize::new(0));
    let signal = wakes.clone();
    let graph = PropertyGraph::new(move || {
        signal.fetch_add(1, Ordering::SeqCst);
    });
    let _entered = graph.enter();
    let a = Property::new(0_u32);
    let b = Property::new(0_u32);
    let a_local = a.local();
    let b_local = b.local();
    a.set(1);
    b.set(2);
    a.set(3);
    assert_eq!(graph.import_batch(1), 1);
    assert_eq!(a_local.get(), 3);
    assert_eq!(b_local.get(), 0);
    assert_eq!(wakes.load(Ordering::SeqCst), 2);
    a.set(4);
    assert_eq!(graph.import_batch(1), 1);
    assert_eq!(b_local.get(), 2);
    assert_eq!(a_local.get(), 3);
    assert_eq!(graph.import_batch(1), 1);
    assert_eq!(a_local.get(), 4);
    assert!(!graph.has_pending());
    graph.close();
}

#[test]
fn drawing_snapshots_use_settled_nested_fields_until_next_import() {
    use crate::{Material, MaterialParams, Size, Stroke};
    let graph = PropertyGraph::new(|| {});
    let _entered = graph.enter();
    let stroke = Stroke::default();
    let params = MaterialParams::default();
    let material = Material::Lit(params.clone());
    let before_stroke = stroke.resolve_in_graph();
    let before_material = material.resolve_in_graph();
    let width = stroke.width.clone();
    std::thread::spawn(move || {
        width.set(Size::Pixels(9.into()));
        params.roughness.set(0.12);
    })
    .join()
    .unwrap();
    assert_eq!(stroke.resolve_in_graph(), before_stroke);
    assert_eq!(material.resolve_in_graph(), before_material);
    assert_ne!(stroke.snapshot(), before_stroke);
    graph.import();
    assert_eq!(stroke.resolve_in_graph(), stroke.snapshot());
    assert_eq!(material.resolve_in_graph(), material.snapshot());
}

#[test]
fn struct_publications_remain_coherent_during_concurrent_reads() {
    #[derive(Clone, Default)]
    struct Versioned {
        generation: usize,
        checksum: usize,
    }
    impl crate::Interpolatable for Versioned {}
    let value = Property::new(Versioned::default());
    let start = Arc::new(Barrier::new(2));
    let worker_start = start.clone();
    let worker_value = value.clone();
    let worker = thread::spawn(move || {
        worker_start.wait();
        for generation in 1..=2000 {
            worker_value.set(Versioned {
                generation,
                checksum: generation * 37,
            });
        }
    });
    start.wait();
    for _ in 0..2000 {
        value.read(|snapshot| assert_eq!(snapshot.checksum, snapshot.generation * 37));
    }
    worker.join().unwrap();
    assert_eq!(value.get().generation, 2000);
}
