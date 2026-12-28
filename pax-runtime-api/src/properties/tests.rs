use super::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[test]
fn test_literal_set_get() {
    let prop = LocalProperty::new(5);
    assert_eq!(prop.get(), 5);
    prop.set(2);
    assert_eq!(prop.get(), 2);
}

#[test]
fn render_read_copies_only_ready_literals_and_preserves_read_tracking() {
    let value = LocalProperty::new(5_u32);
    let capture = PropertyReadScope::enter(1);
    assert_eq!(copy_ready_literal(&value), Some(5));
    let reads = capture.finish().unwrap();
    assert_eq!(reads.len(), 1);
    assert_eq!(reads[0].get_id(), value.untyped().get_id());

    value.read(|_| assert_eq!(copy_ready_literal(&value), None));
    value.invalidate();
    assert_eq!(copy_ready_literal(&value), None);
    assert_eq!(value.get(), 5);
    assert_eq!(copy_ready_literal(&value), Some(5));

    let called = Rc::new(Cell::new(false));
    value.replace_with(LocalProperty::computed(
        {
            let called = called.clone();
            move || {
                called.set(true);
                10
            }
        },
        &[],
    ));
    assert_eq!(copy_ready_literal(&value), None);
    assert!(!called.get());
    assert_eq!(value.get(), 10);
    assert_eq!(copy_ready_literal(&value), None);
    value.replace_with_literal(7, None);
    assert_eq!(copy_ready_literal(&value), Some(7));
}

#[test]
fn fresh_literals_are_ready_and_new_computations_announce_their_first_read() {
    let literal = LocalProperty::new(2_u32);
    let formula = LocalProperty::computed(
        {
            let literal = literal.clone();
            move || literal.get() + 1
        },
        &[literal.untyped()],
    );
    let events = DependencyEventQueue::default();
    let _literal = events.watch(&[literal.untyped()], 1);
    let _formula = events.watch(&[formula.untyped()], 2);
    assert_eq!(events.pop(), Some(2));
    assert_eq!(events.pop(), None);
    assert_eq!(formula.get(), 3);
    literal.set(7);
    let mut changed = vec![events.pop().unwrap(), events.pop().unwrap()];
    changed.sort();
    assert_eq!(changed, [1, 2]);
    assert_eq!(events.pop(), None);
    assert_eq!(formula.get(), 8);
}

#[test]
fn an_immediate_ease_reaches_fresh_and_previously_read_literals() {
    let frames = LocalProperty::new(0_u64);
    let millis = LocalProperty::new(0_u64);
    register_time(&frames);
    register_millis(&millis);
    for read_first in [false, true] {
        let value = LocalProperty::new(2.0);
        let projected = LocalProperty::computed(
            {
                let value = value.clone();
                move || value.get() * 2.0
            },
            &[value.untyped()],
        );
        if read_first {
            assert_eq!(projected.get(), 4.0);
        }
        value.ease_to(9.0, Duration::Milliseconds(0.into()), EasingCurve::Linear);
        assert_eq!(projected.get(), 18.0);
        value.ease_to(
            19.0,
            Duration::Milliseconds(100.into()),
            EasingCurve::Linear,
        );
        assert_eq!(projected.get(), 18.0);
        let events = DependencyEventQueue::default();
        let _watch = events.watch(&[value.untyped()], 3);
        value.ease_to_later(21.0, Duration::Frames(0.into()), EasingCurve::Linear);
        assert_eq!(events.pop(), None);
        assert_eq!(projected.get(), 18.0);
        millis.set(millis.get() + 50);
        assert_eq!(projected.get(), 28.0);
        millis.set(millis.get() + 50);
        assert_eq!(projected.get(), 42.0);
    }
}

#[test]
fn test_cancel_transitions_freezes_value_and_clears_queue() {
    let frames = LocalProperty::new(0_u64);
    let millis = LocalProperty::new(0_u64);
    register_time(&frames);
    register_millis(&millis);

    let prop = LocalProperty::new(0.0);
    prop.ease_to(
        10.0,
        Duration::Milliseconds(100.into()),
        EasingCurve::Linear,
    );
    prop.ease_to_later(
        20.0,
        Duration::Milliseconds(100.into()),
        EasingCurve::Linear,
    );

    millis.set(40);
    assert_eq!(prop.get(), 4.0);
    prop.cancel_transitions();

    millis.set(180);
    assert_eq!(prop.get(), 4.0);

    prop.set(7.5);
    millis.set(220);
    assert_eq!(prop.get(), 7.5);
}

#[test]
fn test_computed_get() {
    let prop = LocalProperty::<i32>::computed(|| 42, &[]);
    assert_eq!(prop.get(), 42);
}

#[test]
fn test_computed_dependent_on_literal() {
    let prop_1 = LocalProperty::new_with_name(2, "p1");
    let p1 = prop_1.clone();
    let prop_2 =
        LocalProperty::<i32>::computed_with_name(move || p1.get() * 5, &[prop_1.untyped()], "p2");
    assert_eq!(prop_2.get(), 10);
    prop_1.set(3);
    assert_eq!(prop_2.get(), 15);
}

#[test]
fn optional_inputs_follow_the_evaluated_slot_after_replacement() {
    let active = LocalProperty::new(false);
    let input = LocalProperty::new(1);
    let computation = {
        let (active, input) = (active.clone(), input.clone());
        LocalProperty::computed_with_optional_inputs(
            &[active.untyped()],
            [input.untyped()],
            move |[select_input]| {
                let enabled = active.get();
                select_input(enabled);
                if enabled {
                    input.get()
                } else {
                    0
                }
            },
        )
    };
    assert_eq!(computation.get(), 0);
    let copied = LocalProperty::new(-1);
    copied.replace_with(computation.clone());
    active.set(true);
    assert_eq!(copied.get(), 1);
    input.set(2);
    assert_eq!(copied.get(), 2);
    assert_eq!(computation.get(), 2);
    active.set(false);
    assert_eq!(computation.get(), 0);
    drop(computation);
    active.set(true);
    input.set(3);
    assert_eq!(copied.get(), 3);
    input.set(4);
    assert_eq!(copied.get(), 4);
}

#[test]
fn test_property_replacement() {
    let prop_1 = LocalProperty::new(2);
    let p1 = prop_1.clone();
    let prop_2 = LocalProperty::computed(move || p1.get(), &[prop_1.untyped()]);

    let prop_3 = LocalProperty::new(6);
    let p3 = prop_3.clone();
    let prop_4 = LocalProperty::computed(move || p3.get(), &[prop_3.untyped()]);

    assert_eq!(prop_2.get(), 2);
    assert_eq!(prop_4.get(), 6);
    prop_3.replace_with(prop_2);
    assert_eq!(prop_4.get(), 2);
}

#[test]
fn test_property_replacement_with_self_is_noop() {
    let prop = LocalProperty::new(7);

    prop.replace_with(prop.clone());

    assert_eq!(prop.get(), 7);
}

#[test]
fn test_property_replacement_disconnects_previous_dependencies() {
    let old_source = LocalProperty::new(1);
    let old_source_for_computed = old_source.clone();
    let slot = LocalProperty::computed(
        move || old_source_for_computed.get(),
        &[old_source.untyped()],
    );
    let effect_runs = Rc::new(Cell::new(0));
    let effect_runs_for_effect = Rc::clone(&effect_runs);
    let slot_for_effect = slot.clone();
    let effect = LocalProperty::computed(
        move || {
            let _ = slot_for_effect.get();
            effect_runs_for_effect.set(effect_runs_for_effect.get() + 1);
        },
        &[slot.untyped()],
    );
    register_effect_property(&effect);
    drain_effects(10);

    slot.replace_with(LocalProperty::new(0));
    drain_effects(10);
    let runs_after_replacement = effect_runs.get();

    old_source.set(2);
    assert_eq!(drain_effects(10), 0);
    assert_eq!(effect_runs.get(), runs_after_replacement);
    assert_eq!(slot.get(), 0);
}

#[test]
fn test_replacement_reuses_dependency_storage_without_reusing_binding_state() {
    let initial_count = property_table_total_properties_count();
    let a = LocalProperty::new(1);
    let b = LocalProperty::new(2);
    let c = LocalProperty::new(3);
    let read_a = a.clone();
    let slot = LocalProperty::computed(
        move || read_a.get(),
        &[a.untyped(), b.untyped(), c.untyped()],
    );
    let read_slot = slot.clone();
    let dependent = LocalProperty::computed(move || read_slot.get() * 10, &[slot.untyped()]);
    assert_eq!(dependent.get(), 10);
    let storage = PROPERTY_TABLE
        .with(|table| table.with_property_data(slot.untyped.id, |data| data.inbound.as_ptr()));

    // Reuse capacity across shrinking, empty, duplicate, and reordered inputs.
    // The evaluator, value, graph edges, and dirty propagation must still change.
    for dependencies in [
        vec![c.clone(), b.clone()],
        vec![],
        vec![b.clone(), b.clone(), a.clone()],
    ] {
        let inputs = dependencies
            .iter()
            .map(LocalProperty::untyped)
            .collect::<Vec<_>>();
        let reads = dependencies.clone();
        let replacement = LocalProperty::computed(
            move || reads.iter().map(LocalProperty::get).sum::<i32>(),
            &inputs,
        );
        let expected = replacement.get(); // Also cover replacing from a clean property.
        slot.replace_with(replacement);
        assert_eq!(dependent.get(), expected * 10);
        PROPERTY_TABLE.with(|table| {
            let (pointer, inbound) = table.with_property_data(slot.untyped.id, |data| {
                (data.inbound.as_ptr(), data.inbound.clone())
            });
            assert_eq!(pointer, storage);
            assert_eq!(
                inbound,
                inputs.iter().map(|input| input.id).collect::<Vec<_>>()
            );
            for input in [&a, &b, &c] {
                let connections = table.with_property_data(input.untyped.id, |data| {
                    data.outbound
                        .iter()
                        .filter(|id| **id == slot.untyped.id)
                        .count()
                });
                assert_eq!(
                    connections,
                    inputs.iter().filter(|id| id.id == input.untyped.id).count()
                );
            }
        });
    }
    a.set(7);
    assert_eq!(dependent.get(), 110);
    b.set(4);
    assert_eq!(dependent.get(), 150);
    c.set(100);
    assert_eq!(dependent.get(), 150);
    drop(dependent);
    drop(slot);
    drop([a, b, c]);
    assert_eq!(property_table_total_properties_count(), initial_count);
}

#[test]
fn test_replacement_preserves_dependency_connection_order_and_shared_target() {
    let source = LocalProperty::new(1);
    let read_source = source.clone();
    let first = LocalProperty::computed(move || read_source.get(), &[source.untyped()]);
    let read_source = source.clone();
    let sibling = LocalProperty::computed(move || read_source.get(), &[source.untyped()]);
    let read_source = source.clone();
    let replacement = LocalProperty::computed(move || read_source.get() + 10, &[source.untyped()]);

    first.replace_with(replacement.clone());
    PROPERTY_TABLE.with(|table| {
        let outbound = table.with_property_data(source.untyped.id, |data| data.outbound.clone());
        // Even identical dependencies reconnect at the end: dirtification
        // traverses this order when scheduling dependent effects.
        assert_eq!(
            outbound,
            vec![sibling.untyped.id, replacement.untyped.id, first.untyped.id]
        );
    });
    source.set(3);
    assert_eq!(first.get(), 13);
    assert_eq!(replacement.get(), 13);
    drop(replacement);
    source.set(4);
    assert_eq!(first.get(), 14);
    assert_eq!(sibling.get(), 4);
}

#[test]
fn direct_rebinding_preserves_synchronous_reads_order_and_cutoff_propagation() {
    let source = LocalProperty::new(3);
    let old = LocalProperty::new(99);
    let previous = old.clone();
    let slot = LocalProperty::computed(move || previous.get(), &[old.untyped()]);
    let sibling = LocalProperty::computed(|| 0, &[source.untyped()]);
    let read = slot.clone();
    let runs = Rc::new(Cell::new(0));
    let count = runs.clone();
    let effect = LocalProperty::computed(
        move || {
            read.get();
            count.set(count.get() + 1);
        },
        &[slot.untyped()],
    );
    register_effect_property(&effect);
    drain_effects(10);

    let input = source.clone();
    slot.replace_with_computed(
        move || input.get() + 10,
        &[source.untyped(), source.untyped()],
        None,
    );
    assert_eq!(slot.get(), 13);
    PROPERTY_TABLE.with(|table| {
        assert!(table.with_property_data(old.untyped.id, |p| p.outbound.is_empty()));
        assert_eq!(
            table.with_property_data(source.untyped.id, |p| p.outbound.clone()),
            vec![sibling.untyped.id, slot.untyped.id, slot.untyped.id]
        );
    });
    let input = source.clone();
    slot.replace_with_computed_cutoff(
        move || input.get() % 2,
        &[source.untyped()],
        i32::eq,
        "parity",
    );
    assert_eq!(slot.get(), 1);
    drain_effects(10);
    let before = runs.get();
    source.set(5);
    drain_effects(10);
    assert_eq!(runs.get(), before);
    source.set(6);
    assert_eq!(slot.get(), 0);
    drain_effects(10);
    assert_eq!(runs.get(), before + 1);
}

#[test]
fn test_larger_network() {
    let prop_1 = LocalProperty::new(2);
    let prop_2 = LocalProperty::new(6);

    let p1 = prop_1.clone();
    let p2 = prop_2.clone();
    let prop_3 = LocalProperty::computed(
        move || p1.get() * p2.get(),
        &[prop_1.untyped(), prop_2.untyped()],
    );
    let p1 = prop_1.clone();
    let p3 = prop_3.clone();
    let prop_4 = LocalProperty::computed(
        move || p1.get() + p3.get(),
        &[prop_1.untyped(), prop_3.untyped()],
    );

    assert_eq!(prop_4.get(), 14);
    prop_1.set(1);
    assert_eq!(prop_4.get(), 7);
    prop_2.set(2);
    assert_eq!(prop_4.get(), 3);
}

#[test]
fn test_cleanup() {
    assert!(PROPERTY_TABLE.with(|t| t.property_map.borrow().is_empty()));
    let prop = LocalProperty::new(5);
    assert_eq!(PROPERTY_TABLE.with(|t| t.property_map.borrow().len()), 1);
    drop(prop);
    assert!(PROPERTY_TABLE.with(|t| t.property_map.borrow().is_empty()));
}

#[test]
fn test_recursive_props() {
    {
        let prop_of_prop = LocalProperty::new(LocalProperty::new(3));
        let prop_of_prop_clone = prop_of_prop.clone();
        prop_of_prop_clone.get().set(1);
        assert_eq!(prop_of_prop.get().get(), prop_of_prop_clone.get().get());
    }
    assert!(PROPERTY_TABLE.with(|t| t.property_map.borrow().is_empty()));
}

#[test]
fn test_registered_effect_drains_when_dirty() {
    let source = LocalProperty::new(1);
    let eval_count = Rc::new(Cell::new(0));
    let seen_value = Rc::new(Cell::new(0));

    let source_for_effect = source.clone();
    let eval_count_for_effect = Rc::clone(&eval_count);
    let seen_value_for_effect = Rc::clone(&seen_value);
    let effect = LocalProperty::computed(
        move || {
            eval_count_for_effect.set(eval_count_for_effect.get() + 1);
            seen_value_for_effect.set(source_for_effect.get());
        },
        &[source.untyped()],
    );
    register_effect_property(&effect);

    assert_eq!(eval_count.get(), 0);
    assert_eq!(drain_effects(10), 1);
    assert_eq!(eval_count.get(), 1);
    assert_eq!(seen_value.get(), 1);

    source.set(2);
    source.set(3);
    assert_eq!(eval_count.get(), 1);
    assert_eq!(drain_effects(10), 1);
    assert_eq!(eval_count.get(), 2);
    assert_eq!(seen_value.get(), 3);
    assert_eq!(drain_effects(10), 0);
}

#[test]
fn test_set_if_neq_skips_noop_write() {
    let source = LocalProperty::new(1);
    let eval_count = Rc::new(Cell::new(0));

    let source_for_effect = source.clone();
    let eval_count_for_effect = Rc::clone(&eval_count);
    let effect = LocalProperty::computed(
        move || {
            eval_count_for_effect.set(eval_count_for_effect.get() + 1);
            let _ = source_for_effect.get();
        },
        &[source.untyped()],
    );
    register_effect_property(&effect);

    assert_eq!(drain_effects(10), 1);
    assert_eq!(eval_count.get(), 1);

    assert!(!source.set_if_neq(1));
    assert_eq!(drain_effects(10), 0);
    assert_eq!(eval_count.get(), 1);

    assert!(source.set_if_neq(2));
    assert_eq!(drain_effects(10), 1);
    assert_eq!(eval_count.get(), 2);
}

#[test]
fn test_invalidate_preserves_pending_computed_update() {
    let source = LocalProperty::new(false);
    let source_for_computed = source.clone();
    let computed = LocalProperty::computed(move || source_for_computed.get(), &[source.untyped()]);

    assert!(!computed.get());
    source.set(true);
    computed.invalidate();

    assert!(computed.get());
}

#[test]
fn test_cutoff_suppresses_equivalent_output_propagation() {
    let source = LocalProperty::new(1);
    let source_for_cutoff = source.clone();
    let cutoff = LocalProperty::computed_with_cutoff(
        move || source_for_cutoff.get() % 2,
        &[source.untyped()],
        i32::eq,
    );
    let effect_runs = Rc::new(Cell::new(0));
    let seen = Rc::new(Cell::new(0));
    let cutoff_for_effect = cutoff.clone();
    let effect_runs_for_effect = Rc::clone(&effect_runs);
    let seen_for_effect = Rc::clone(&seen);
    let effect = LocalProperty::computed(
        move || {
            effect_runs_for_effect.set(effect_runs_for_effect.get() + 1);
            seen_for_effect.set(cutoff_for_effect.get());
        },
        &[cutoff.untyped()],
    );
    register_effect_property(&effect);

    drain_effects(10);
    assert_eq!(effect_runs.get(), 1);
    assert_eq!(seen.get(), 1);

    source.set(3);
    drain_effects(10);
    assert_eq!(effect_runs.get(), 1);
    assert_eq!(cutoff.get(), 1);

    source.set(4);
    drain_effects(10);
    assert_eq!(effect_runs.get(), 2);
    assert_eq!(seen.get(), 0);
}

#[test]
fn test_cutoff_retains_last_accepted_value() {
    let source = LocalProperty::new(0.0);
    let source_for_cutoff = source.clone();
    let cutoff = LocalProperty::computed_with_cutoff(
        move || source_for_cutoff.get(),
        &[source.untyped()],
        |previous: &f64, candidate: &f64| (previous - candidate).abs() < 1.0,
    );

    assert_eq!(cutoff.get(), 0.0);

    source.set(0.6);
    assert_eq!(cutoff.get(), 0.0);

    source.set(1.2);
    assert_eq!(cutoff.get(), 1.2);
}

#[test]
fn test_chained_cutoffs_settle_before_effects() {
    let source = LocalProperty::new(1);
    let source_for_first = source.clone();
    let first = LocalProperty::computed_with_cutoff(
        move || source_for_first.get() % 2,
        &[source.untyped()],
        i32::eq,
    );
    let first_for_second = first.clone();
    let second = LocalProperty::computed_with_cutoff(
        move || first_for_second.get() * 10,
        &[first.untyped()],
        i32::eq,
    );
    let effect_runs = Rc::new(Cell::new(0));
    let seen = Rc::new(Cell::new(0));
    let second_for_effect = second.clone();
    let effect_runs_for_effect = Rc::clone(&effect_runs);
    let seen_for_effect = Rc::clone(&seen);
    let effect = LocalProperty::computed(
        move || {
            effect_runs_for_effect.set(effect_runs_for_effect.get() + 1);
            seen_for_effect.set(second_for_effect.get());
        },
        &[second.untyped()],
    );
    register_effect_property(&effect);

    drain_effects(10);
    assert_eq!(effect_runs.get(), 1);
    assert_eq!(seen.get(), 10);

    source.set(3);
    drain_effects(10);
    assert_eq!(effect_runs.get(), 1);

    source.set(4);
    drain_effects(10);
    assert_eq!(effect_runs.get(), 2);
    assert_eq!(seen.get(), 0);
}

#[test]
fn test_diamond_effect_observes_settled_cutoff_once() {
    let source = LocalProperty::new(1);
    let source_for_cutoff = source.clone();
    let cutoff_branch = LocalProperty::computed_with_cutoff(
        move || source_for_cutoff.get() * 2,
        &[source.untyped()],
        i32::eq,
    );
    let source_for_eager = source.clone();
    let eager_branch =
        LocalProperty::computed(move || source_for_eager.get() * 3, &[source.untyped()]);
    let effect_runs = Rc::new(Cell::new(0));
    let seen = Rc::new(Cell::new((0, 0)));
    let cutoff_for_effect = cutoff_branch.clone();
    let eager_for_effect = eager_branch.clone();
    let effect_runs_for_effect = Rc::clone(&effect_runs);
    let seen_for_effect = Rc::clone(&seen);
    let effect = LocalProperty::computed(
        move || {
            effect_runs_for_effect.set(effect_runs_for_effect.get() + 1);
            seen_for_effect.set((cutoff_for_effect.get(), eager_for_effect.get()));
        },
        &[cutoff_branch.untyped(), eager_branch.untyped()],
    );
    register_effect_property(&effect);

    drain_effects(10);
    assert_eq!(effect_runs.get(), 1);
    assert_eq!(seen.get(), (2, 3));

    source.set(2);
    drain_effects(10);
    assert_eq!(effect_runs.get(), 2);
    assert_eq!(seen.get(), (4, 6));
}

#[test]
fn test_get_settles_queued_cutoff_before_drain() {
    let source = LocalProperty::new(1);
    let source_for_cutoff = source.clone();
    let cutoff = LocalProperty::computed_with_cutoff(
        move || source_for_cutoff.get(),
        &[source.untyped()],
        i32::eq,
    );

    assert_eq!(cutoff.get(), 1);
    source.set(2);
    assert_eq!(cutoff.get(), 2);
    assert_eq!(drain_effects(10), 0);
}

#[test]
fn test_dropped_queued_cutoff_is_ignored() {
    let source = LocalProperty::new(1);
    let source_for_cutoff = source.clone();
    let cutoff = LocalProperty::computed_with_cutoff(
        move || source_for_cutoff.get(),
        &[source.untyped()],
        i32::eq,
    );

    assert_eq!(cutoff.get(), 1);
    source.set(2);
    drop(cutoff);

    assert_eq!(drain_effects(10), 0);
}

#[test]
fn cutoff_survives_property_table_growth_during_a_read() {
    let source = LocalProperty::new(7_u32);
    let input = source.clone();
    let derived =
        LocalProperty::computed_with_cutoff(move || input.get() * 2, &[source.untyped()], u32::eq);
    let capacity = || PROPERTY_TABLE.with(|t| t.property_map.borrow().capacity());
    let previous = capacity();
    derived.read(|value| {
        // Mounting children can grow the table while a parent's payload
        // is checked out. Both the read and the next wakeup must survive.
        let children: Vec<_> = (0..=previous).map(|_| LocalProperty::new(0_u32)).collect();
        assert!(capacity() > previous);
        assert_eq!(*value, 14);
        drop(children);
    });
    source.set(9);
    assert_eq!(drain_effects(10), 1);
    assert_eq!(derived.get(), 18);
}

#[test]
fn queued_cutoff_can_lose_its_last_owner_while_settling() {
    for report in [false, true] {
        let changed = LocalProperty::new(false);
        let owner = Rc::new(RefCell::new(None));
        let cutoff = LocalProperty::computed_with_cutoff(
            {
                let changed = changed.clone();
                let owner = Rc::clone(&owner);
                move || {
                    let value = changed.get();
                    if value {
                        owner.borrow_mut().take();
                    }
                    value
                }
            },
            &[changed.untyped()],
            bool::eq,
        );
        assert!(!cutoff.get());
        let id = cutoff.untyped().get_id();
        *owner.borrow_mut() = Some(cutoff);
        changed.set(true);
        if report {
            assert_eq!(drain_effects_with_report(10).cutoffs_evaluated, 1);
        } else {
            assert_eq!(drain_effects(10), 1);
        }
        assert!(UntypedProperty::try_from_id(id).is_none());
        assert!(!has_pending_effects());
    }
}

#[test]
fn queued_effect_can_lose_its_last_owner_while_running() {
    for report in [false, true] {
        let owner = Rc::new(RefCell::new(None));
        let effect = LocalProperty::computed(
            {
                let owner = Rc::clone(&owner);
                move || {
                    owner.borrow_mut().take();
                }
            },
            &[],
        );
        register_effect_property(&effect);
        let id = effect.untyped().get_id();
        *owner.borrow_mut() = Some(effect);
        if report {
            assert_eq!(drain_effects_with_report(10).ran, 1);
        } else {
            assert_eq!(drain_effects(10), 1);
        }
        assert!(UntypedProperty::try_from_id(id).is_none());
        assert!(!has_pending_effects());
    }
}

#[test]
fn test_cutoff_initializes_without_being_pulled_by_effect() {
    let source = LocalProperty::new(1);
    let source_for_cutoff = source.clone();
    let cutoff = LocalProperty::computed_with_cutoff(
        move || source_for_cutoff.get(),
        &[source.untyped()],
        i32::eq,
    );
    let effect_runs = Rc::new(Cell::new(0));
    let effect_runs_for_effect = Rc::clone(&effect_runs);
    let effect = LocalProperty::computed(
        move || effect_runs_for_effect.set(effect_runs_for_effect.get() + 1),
        &[cutoff.untyped()],
    );
    register_effect_property(&effect);

    drain_effects(10);
    assert_eq!(effect_runs.get(), 1);

    source.set(2);
    drain_effects(10);
    assert_eq!(effect_runs.get(), 2);
}

#[test]
fn test_cutoff_requeues_when_invalidated_during_evaluation() {
    let source = LocalProperty::new(1);
    let source_for_cutoff = source.clone();
    let source_to_invalidate = source.clone();
    let cutoff = LocalProperty::computed_with_cutoff(
        move || {
            let value = source_for_cutoff.get();
            if value == 2 {
                source_to_invalidate.set(3);
            }
            value
        },
        &[source.untyped()],
        i32::eq,
    );
    let seen = Rc::new(Cell::new(0));
    let cutoff_for_effect = cutoff.clone();
    let seen_for_effect = Rc::clone(&seen);
    let effect = LocalProperty::computed(
        move || seen_for_effect.set(cutoff_for_effect.get()),
        &[cutoff.untyped()],
    );
    register_effect_property(&effect);

    drain_effects(10);
    assert_eq!(seen.get(), 1);

    source.set(2);
    assert_eq!(drain_effects(10), 3);
    assert_eq!(cutoff.get(), 3);
    assert_eq!(seen.get(), 3);
}

#[test]
fn test_replacement_preserves_cutoff_semantics() {
    let source = LocalProperty::new(1);
    let source_for_cutoff = source.clone();
    let cutoff = LocalProperty::computed_with_cutoff(
        move || source_for_cutoff.get() % 2,
        &[source.untyped()],
        i32::eq,
    );
    let slot = LocalProperty::new(99);
    let effect_runs = Rc::new(Cell::new(0));
    let seen = Rc::new(Cell::new(0));
    let slot_for_effect = slot.clone();
    let effect_runs_for_effect = Rc::clone(&effect_runs);
    let seen_for_effect = Rc::clone(&seen);
    let effect = LocalProperty::computed(
        move || {
            effect_runs_for_effect.set(effect_runs_for_effect.get() + 1);
            seen_for_effect.set(slot_for_effect.get());
        },
        &[slot.untyped()],
    );
    register_effect_property(&effect);
    drain_effects(10);

    slot.replace_with(cutoff);
    drain_effects(10);
    assert_eq!(seen.get(), 1);
    let baseline_runs = effect_runs.get();

    source.set(3);
    drain_effects(10);
    assert_eq!(effect_runs.get(), baseline_runs);

    source.set(4);
    drain_effects(10);
    assert_eq!(effect_runs.get(), baseline_runs + 1);
    assert_eq!(seen.get(), 0);
}

#[test]
fn paint_cutoffs_settle_after_layout_but_read_the_current_pose_immediately() {
    let source = LocalProperty::new(0);
    let next = LocalProperty::new(0);
    let samples = Rc::new(RefCell::new(Vec::new()));
    let placement = LocalProperty::new(0);
    let paint = LocalProperty::computed(
        {
            let placement = placement.clone();
            move || {
                placement.get();
            }
        },
        &[placement.untyped()],
    );
    let cutoff = LocalProperty::computed_with_cutoff(
        {
            let source = source.clone();
            let samples = samples.clone();
            move || {
                let value = source.get();
                samples.borrow_mut().push(value);
                value
            }
        },
        &[source.untyped()],
        i32::eq,
    );
    placement.replace_with_paint_cutoff(cutoff, &paint, false);
    register_effect_property(&paint);
    let layout = LocalProperty::computed(
        {
            let next = next.clone();
            let source = source.clone();
            move || source.set(next.get())
        },
        &[next.untyped()],
    );
    register_effect_property(&layout);
    drain_effects(10);
    samples.borrow_mut().clear();

    source.set(1);
    next.set(2);
    let report = drain_effects_with_report(1);
    assert_eq!((report.ran, report.remaining_cutoffs), (1, 1));
    assert!(samples.borrow().is_empty());
    assert_eq!(drain_effects(10), 2);
    assert_eq!(&*samples.borrow(), &[2]);

    source.set(3);
    assert_eq!(placement.get(), 3);
    source.set(4);
    drain_effects(10);
    assert_eq!(&*samples.borrow(), &[2, 3, 4]);
}

#[test]
fn presentation_effect_coalesces_layout_writes_and_replacement_restores_normal_order() {
    let source = LocalProperty::new(0);
    let layout_target = LocalProperty::new(0);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let effect = LocalProperty::new(());
    let clip = LocalProperty::computed_with_cutoff(
        {
            let source = source.clone();
            move || source.get()
        },
        &[source.untyped()],
        i32::eq,
    )
    .for_presentation_listener(&effect);
    effect.replace_with_presentation_effect(
        {
            let clip = clip.clone();
            let seen = seen.clone();
            move || seen.borrow_mut().push(clip.get())
        },
        &[source.untyped(), clip.untyped()],
        None,
    );
    register_effect_property(&effect);
    let layout = LocalProperty::computed(
        {
            let source = source.clone();
            let target = layout_target.clone();
            move || source.set(target.get())
        },
        &[layout_target.untyped()],
    );
    register_effect_property(&layout);
    drain_effects(20);
    seen.borrow_mut().clear();

    source.set(1);
    assert_eq!(clip.get(), 1);
    layout_target.set(2);
    assert_eq!(drain_effects_with_report(1).remaining, 1);
    drain_effects(20);
    assert_eq!(&*seen.borrow(), &[2]);

    source.set(3);
    effect.get();
    assert_eq!(&*seen.borrow(), &[2, 3]);
    source.set(4);
    effect.replace_with_computed(
        {
            let source = source.clone();
            let seen = seen.clone();
            move || seen.borrow_mut().push(source.get())
        },
        &[source.untyped()],
        None,
    );
    layout_target.set(5);
    drain_effects(20);
    assert_eq!(&*seen.borrow(), &[2, 3, 4, 5]);
}

#[test]
fn unused_paint_is_pulled_on_read_or_on_its_first_subscription() {
    let source = LocalProperty::new(0);
    let placement = LocalProperty::new(0);
    let paint = LocalProperty::new(());
    let reads = Rc::new(Cell::new(0));
    let cutoff = LocalProperty::computed_with_cutoff(
        {
            let source = source.clone();
            let reads = reads.clone();
            move || {
                reads.set(reads.get() + 1);
                source.get()
            }
        },
        &[source.untyped()],
        i32::eq,
    );
    placement.replace_with_paint_cutoff(cutoff, &paint, false);
    drain_effects(10);
    reads.set(0);
    for value in [1, 2] {
        source.set(value);
        drain_effects(10);
    }
    assert_eq!(reads.get(), 0);
    assert_eq!(placement.get(), 2);
    source.set(3);
    let observed = LocalProperty::computed(
        {
            let placement = placement.clone();
            move || placement.get()
        },
        &[placement.untyped()],
    );
    drain_effects(10);
    assert_eq!(reads.get(), 2);
    assert_eq!(observed.get(), 3);
    source.set(4);
    drain_effects(10);
    assert_eq!(reads.get(), 3);
    assert_eq!(observed.get(), 4);

    drop(observed);
    source.set(5);
    drain_effects(10);
    assert_eq!(reads.get(), 3);
    let events = DependencyEventQueue::default();
    let _watch = events.watch(&[placement.untyped()], 7);
    assert_eq!(events.pop(), Some(7));
    assert_eq!(placement.get(), 5);
    source.set(6);
    drain_effects(10);
    assert_eq!(events.pop(), Some(7));
    assert_eq!(reads.get(), 5);
}

#[test]
fn adding_an_ordinary_observer_promotes_already_queued_paint() {
    let source = LocalProperty::new(0);
    let placement = LocalProperty::new(0);
    let paint = LocalProperty::new(());
    // Without the paint edge an unobserved cutoff would stay off both queues.
    paint.replace_with_presentation_effect(|| (), &[placement.untyped()], None);
    register_effect_property(&paint);
    let cutoff = LocalProperty::computed_with_cutoff(
        {
            let source = source.clone();
            move || source.get()
        },
        &[source.untyped()],
        i32::eq,
    );
    placement.replace_with_paint_cutoff(cutoff, &paint, false);
    drain_effects(10);
    source.set(1);
    assert_eq!(pending_effect_count(), 1);
    let regular = LocalProperty::computed(
        {
            let placement = placement.clone();
            move || placement.get()
        },
        &[placement.untyped()],
    );
    let effect = LocalProperty::computed(|| {}, &[]);
    register_effect_property(&effect);
    let report = drain_effects_with_report(1);
    assert_eq!(
        (
            report.cutoffs_evaluated,
            report.ran,
            report.remaining_cutoffs
        ),
        (1, 0, 0)
    );
    assert_eq!(regular.get(), 1);
    drain_effects(10);
    source.set(2);
    effect.invalidate();
    assert_eq!(drain_effects_with_report(1).cutoffs_evaluated, 1);
    assert_eq!(regular.get(), 2);
    drain_effects(10);

    drop(regular);
    source.set(3);
    effect.invalidate();
    let report = drain_effects_with_report(1);
    assert_eq!((report.ran, report.remaining_cutoffs), (1, 1));
    assert_eq!(drain_effects(10), 2);
}

#[test]
fn test_cutoff_work_obeys_drain_budget() {
    let source = LocalProperty::new(1);
    let source_for_cutoff = source.clone();
    let cutoff = LocalProperty::computed_with_cutoff(
        move || source_for_cutoff.get(),
        &[source.untyped()],
        i32::eq,
    );
    let effect_runs = Rc::new(Cell::new(0));
    let cutoff_for_effect = cutoff.clone();
    let effect_runs_for_effect = Rc::clone(&effect_runs);
    let effect = LocalProperty::computed(
        move || {
            let _ = cutoff_for_effect.get();
            effect_runs_for_effect.set(effect_runs_for_effect.get() + 1);
        },
        &[cutoff.untyped()],
    );
    register_effect_property(&effect);

    let report = drain_effects_with_report(1);
    assert_eq!(report.cutoffs_evaluated, 1);
    assert_eq!(report.ran, 0);
    assert!(report.budget_exhausted);
    assert_eq!(report.remaining, 1);

    let report = drain_effects_with_report(1);
    assert_eq!(report.cutoffs_evaluated, 0);
    assert_eq!(report.ran, 1);
    assert_eq!(effect_runs.get(), 1);
    assert!(!report.budget_exhausted);
}

#[test]
fn disconnect_temporary_and_duplicate_dependencies_preserves_other_edge_order() {
    let source = LocalProperty::new(1);
    let dependencies = [source.untyped(), source.untyped()];
    let first = LocalProperty::computed(|| 1, &dependencies);
    let middle = LocalProperty::computed(|| 2, &dependencies);
    let last = LocalProperty::computed(|| 3, &dependencies);
    let outbound = || {
        properties_table::PROPERTY_TABLE.with(|table| {
            table.with_property_data(source.untyped().get_id(), |data| data.outbound.clone())
        })
    };
    let original = outbound();
    assert_eq!(original.len(), 6);
    drop(last);
    assert_eq!(outbound(), original[..4]);
    drop(first);
    assert_eq!(outbound(), original[2..4]);
    source.set(4);
    assert_eq!(middle.get(), 2);
    drop(middle);
    assert!(outbound().is_empty());
}

#[test]
fn queued_cutoff_unlinks_both_sides_before_dropping_its_evaluator() {
    struct Probe {
        input: LocalProperty<i32>,
        listener: LocalProperty<()>,
        retired: Rc<Cell<bool>>,
    }

    impl Drop for Probe {
        fn drop(&mut self) {
            self.retired.set(!has_pending_effects());
            // Each operation follows an edge that used to point at the retired slot.
            self.input.set(3);
            self.listener.replace_with_literal((), None);
        }
    }

    for presentation in [false, true] {
        let input = LocalProperty::new(1);
        let listener = LocalProperty::new(());
        let retired = Rc::new(Cell::new(false));
        let probe = Probe {
            input: input.clone(),
            listener: listener.clone(),
            retired: retired.clone(),
        };
        let cutoff = LocalProperty::computed_with_cutoff(
            move || probe.input.get(),
            &[input.untyped(), input.untyped()],
            i32::eq,
        );
        let cutoff = if presentation {
            cutoff.for_presentation_listener(&listener)
        } else {
            cutoff
        };
        // Non-owning input edges let the middle slot retire first.
        listener.replace_with_computed(|| {}, &[cutoff.untyped(), cutoff.untyped()], None);
        drain_effects(8);
        input.set(2);
        assert_eq!(pending_effect_count(), 1);
        drop(cutoff);
        assert!(retired.get());
        assert_eq!(input.get(), 3);
        assert!(!has_pending_effects());
    }
}

#[test]
fn applications_ease_against_their_own_clock() {
    fn create() -> (PropertyGraph, LocalProperty<u64>, LocalProperty<f64>) {
        let graph = PropertyGraph::new(|| {});
        let _entered = graph.enter();
        register_time(&LocalProperty::new(0));
        let millis = LocalProperty::new(0);
        register_millis(&millis);
        let value = LocalProperty::new(0.0);
        value.ease_to(
            10.0,
            Duration::Milliseconds(100.into()),
            EasingCurve::Linear,
        );
        drop(_entered);
        (graph, millis, value)
    }
    let (loader, loader_clock, loader_value) = create();
    let (app, app_clock, app_value) = create();
    {
        let _entered = loader.enter();
        loader_clock.set(50);
        assert_eq!(loader_value.get(), 5.0);
    }
    {
        let _entered = app.enter();
        assert_eq!(app_value.get(), 0.0);
        app_clock.set(20);
        assert_eq!(app_value.get(), 2.0);
    }
    let _entered = loader.enter();
    loader_clock.set(80);
    assert_eq!(loader_value.get(), 8.0);
}

#[test]
fn retired_cutoff_results_do_not_overwrite_reused_slots() {
    use slotmap::Key;

    #[derive(Clone, Copy)]
    enum Read {
        Direct,
        Queued,
        Unowned,
    }

    for retire_in_predicate in [false, true] {
        for read in [Read::Direct, Read::Queued, Read::Unowned] {
            let input = LocalProperty::new(false);
            let owner = Rc::new(RefCell::new(None::<LocalProperty<u32>>));
            let replacement = Rc::new(RefCell::new(None::<LocalProperty<u32>>));
            let retire = {
                let owner = Rc::downgrade(&owner);
                let replacement = replacement.clone();
                move || {
                    owner.upgrade().unwrap().borrow_mut().take();
                    *replacement.borrow_mut() = Some(LocalProperty::new(91));
                }
            };
            let cutoff = LocalProperty::computed_with_cutoff(
                {
                    let input = input.clone();
                    let retire = retire.clone();
                    move || {
                        if input.get() {
                            if !retire_in_predicate {
                                retire();
                            }
                            42
                        } else {
                            1
                        }
                    }
                },
                &[input.untyped()],
                move |old, new| {
                    if retire_in_predicate && old != new {
                        retire();
                    }
                    old == new
                },
            );
            assert_eq!(cutoff.get(), 1);
            let live_reader = matches!(read, Read::Direct).then(|| cutoff.clone());
            let original_id = cutoff.untyped.get_id();
            *owner.borrow_mut() = Some(cutoff);

            input.set(true);
            if let Some(reader) = live_reader {
                assert_eq!(reader.get(), 42);
            } else if matches!(read, Read::Unowned) {
                // Exercise the generational guard directly. A queue drain
                // takes an owning handle before it enters this same path.
                PROPERTY_TABLE.with(|table| {
                    assert_eq!(
                        table.update_value::<u32>(original_id),
                        properties_table::CutoffEvaluation::Suppressed
                    );
                });
            }
            drain_effects(8);
            assert!(owner.borrow().is_none());
            assert!(!PROPERTY_TABLE.with(|table| table.has_live_entry(original_id)));

            let replacement = replacement.borrow();
            let replacement = replacement.as_ref().unwrap();
            let replacement_id = replacement.untyped.get_id();
            assert_ne!(replacement_id, original_id);
            // Direct reads and drained callbacks retain their slots until
            // publication. Only the unowned evaluation reuses storage here.
            assert_eq!(
                original_id.data().as_ffi() as u32 == replacement_id.data().as_ffi() as u32,
                matches!(read, Read::Unowned)
            );
            assert_eq!(replacement.get(), 91);
            input.set(false);
            assert_eq!(drain_effects(8), 0);
        }
    }
}

#[test]
fn a_drained_effect_can_retire_its_last_owner_during_its_callback() {
    let source = LocalProperty::new(false);
    let owner = Rc::new(RefCell::new(None::<LocalProperty<()>>));
    let runs = Rc::new(Cell::new(0));
    let effect = LocalProperty::computed(
        {
            let source = source.clone();
            let owner = Rc::downgrade(&owner);
            let runs = runs.clone();
            move || {
                runs.set(runs.get() + 1);
                if source.get() {
                    owner.upgrade().unwrap().borrow_mut().take();
                }
            }
        },
        &[source.untyped()],
    );
    register_effect_property_with_name(&effect, "self-retiring test effect");
    *owner.borrow_mut() = Some(effect);
    assert_eq!(drain_effects(8), 1);
    source.set(true);
    assert_eq!(drain_effects(8), 1);
    assert!(owner.borrow().is_none());
    assert_eq!(runs.get(), 2);
    source.set(false);
    assert_eq!(drain_effects(8), 0);
}

#[test]
fn duration_constructors_preserve_units_and_fractional_values() {
    assert_eq!(Duration::ms(90), Duration::Milliseconds(90.into()));
    assert_eq!(Duration::s(0.3), Duration::Seconds(0.3.into()));
    assert_eq!(Duration::frames(12), Duration::Frames(12.into()));
    assert_eq!(Duration::ms(0.5).as_milliseconds_f64(), 0.5);
    assert_eq!(Duration::frames(1.5).as_frames_f64(), 1.5);
}

#[test]
fn smoothing_binds_the_display_only_and_disconnects_the_clock_at_rest() {
    let graph = PropertyGraph::new(|| {});
    let _entered = graph.enter();
    let clock = LocalProperty::new(0);
    register_millis(&clock);
    let source = Property::new(244.0);
    let pose = Property::new(0.);
    pose.replace_with(source.local().smooth(Duration::ms(90)));
    let published = || {
        graph.import();
        drain_effects(32);
        pose.get()
    };
    let attached = || property_has_direct_outbound(&clock.untyped(), &pose.local().untyped());
    assert_eq!(published(), 244.);
    assert!(!attached());
    clock.set(10_000);
    source.set(64.);
    assert_eq!(published(), 244.);
    assert_eq!(source.get(), 64.);
    assert!(attached());
    clock.set(10_045);
    assert_eq!(published(), 97.75);
    source.set(64.);
    clock.set(10_090);
    assert_eq!(published(), 64.);
    assert!(!attached());
    source.set(100.);
    assert_eq!(published(), 64.);
    assert!(attached());
    source.set(64.);
    assert_eq!(published(), 64.);
    assert!(!attached());
}

#[test]
fn smoothing_uses_the_selected_graph_clock_and_never_converts_frames_at_60hz() {
    let graph = PropertyGraph::new(|| {});
    let _entered = graph.enter();
    let millis = LocalProperty::new(800);
    let frames = LocalProperty::new(1);
    register_millis(&millis);
    register_time(&frames);
    let source = LocalProperty::new(0.);
    let timed = source.smooth(Duration::s(0.5));
    let counted = source.smooth(Duration::frames(2));
    assert_eq!((timed.get(), counted.get()), (0., 0.));
    source.set(16.);
    assert_eq!((timed.get(), counted.get()), (0., 0.));
    frames.set(2);
    assert_eq!((timed.get(), counted.get()), (0., 13.));
    millis.set(1300);
    assert_eq!((timed.get(), counted.get()), (16., 13.));
    frames.set(3);
    assert_eq!(counted.get(), 16.);
}

#[test]
fn smoothing_reversal_preserves_position_and_velocity_then_settles() {
    let clock = LocalProperty::new(0);
    register_millis(&clock);
    let source = LocalProperty::new(0.2);
    let pose = source.smooth(Duration::ms(90));
    assert_eq!(pose.get(), 0.2);
    source.set(0.8);
    assert_eq!(pose.get(), 0.2);
    clock.set(29);
    let before = pose.get();
    clock.set(30);
    let turn = pose.get();
    source.set(0.1);
    assert_eq!(pose.get(), turn);
    clock.set(31);
    let incoming = turn - before;
    let outgoing = pose.get() - turn;
    assert!(incoming > 0.01 && (incoming - outgoing).abs() < 0.0015);
    clock.set(70);
    assert!(pose.get() < turn);
    clock.set(120);
    assert_eq!(pose.get(), 0.1);
    assert!(!property_has_direct_outbound(
        &clock.untyped(),
        &pose.untyped()
    ));
}

#[test]
fn smoothing_is_independent_of_tick_spacing_and_coalesces_same_time_changes() {
    let sample = |step: u64| {
        let clock = LocalProperty::new(0);
        register_millis(&clock);
        let source = LocalProperty::new(0.);
        let pose = source.smooth(Duration::ms(90));
        assert_eq!(pose.get(), 0.);
        let mut observed = Vec::new();
        for (now, target) in [
            (0, 1.),
            (17, 0.),
            (17, 0.75),
            (43, 1.),
            (110, 0.),
            (540, 0.),
        ] {
            while clock.get() + step < now {
                clock.set(clock.get() + step);
                assert!((0.0..=1.0).contains(&pose.get()));
            }
            clock.set(now);
            source.set(target);
            observed.push(pose.get());
        }
        assert_eq!(pose.get(), 0.);
        observed
    };
    let dense = sample(1);
    for step in [8, 16, 1000] {
        assert_eq!(sample(step), dense);
    }
}

#[test]
fn disabling_smoothing_clears_pending_motion_even_when_the_target_has_not_changed() {
    let clock = LocalProperty::new(0);
    register_millis(&clock);
    let enabled = LocalProperty::new(true);
    let source = LocalProperty::new(0.);
    let pose = source.smooth_while(Duration::ms(90), &enabled);
    assert_eq!(pose.get(), 0.);
    source.set(120.);
    assert_eq!(pose.get(), 0.);
    clock.set(15);
    assert!((0.0..120.0).contains(&pose.get()));
    enabled.set(false);
    assert_eq!(pose.get(), 120.);
    assert!(!property_has_direct_outbound(
        &clock.untyped(),
        &pose.untyped()
    ));
    source.set(80.);
    assert_eq!(pose.get(), 80.);
    enabled.set(true);
    clock.set(30);
    assert_eq!(pose.get(), 80.);
    source.set(0.);
    assert_eq!(pose.get(), 80.);
    clock.set(120);
    assert_eq!(pose.get(), 0.);
}

#[test]
fn smoothing_opposite_finite_extremes_does_not_overflow_the_step() {
    let clock = LocalProperty::new(0);
    register_millis(&clock);
    let source = LocalProperty::new(-f64::MAX);
    let pose = source.smooth(Duration::ms(90));
    assert_eq!(pose.get(), -f64::MAX);
    source.set(f64::MAX);
    assert_eq!(pose.get(), -f64::MAX);
    clock.set(45);
    assert!(pose.get().is_finite());
    clock.set(90);
    assert_eq!(pose.get(), f64::MAX);
}

#[test]
fn smoothing_passes_through_invalid_durations_and_recovers_after_discontinuities() {
    let clock = LocalProperty::new(100);
    register_millis(&clock);
    for duration in [
        Duration::ms(0),
        Duration::s(-1),
        Duration::ms(f64::NAN),
        Duration::ms(f64::INFINITY),
    ] {
        let source = LocalProperty::new(0.);
        let pose = source.smooth(duration);
        assert_eq!(pose.get(), 0.);
        source.set(42.);
        assert_eq!(pose.get(), 42.);
        assert!(!property_has_direct_outbound(
            &clock.untyped(),
            &pose.untyped()
        ));
    }
    let source = LocalProperty::new(4.);
    let pose = source.smooth(Duration::ms(90));
    assert_eq!(pose.get(), 4.);
    source.set(8.);
    assert_eq!(pose.get(), 4.);
    clock.set(5);
    assert_eq!(pose.get(), 8.);
    source.set(f64::NAN);
    assert!(pose.get().is_nan());
    source.set(1.);
    assert_eq!(pose.get(), 1.);
}
