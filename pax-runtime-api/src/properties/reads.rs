//! Bounded observation of actual local reads by conservative CPU producers.
//! The normal read path owns no collector. Captures never retain typed values.
use super::{private::PropertyId, UntypedProperty};
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    rc::Rc,
};

struct Reads {
    parent: Option<Rc<RefCell<Reads>>>,
    ids: Vec<PropertyId>,
    many: Option<HashSet<PropertyId>>,
    limit: usize,
    overflow: bool,
}

impl Reads {
    fn record(&mut self, id: PropertyId) {
        if self.overflow {
            return;
        }
        // Most preparations finish before this buffer fills. Record reads in
        // order and deduplicate once. Larger scopes switch to bounded hashing.
        if self.many.is_none() && self.ids.len() < self.limit.min(64) {
            self.ids.push(id);
            return;
        }
        let ids = self
            .many
            .get_or_insert_with(|| self.ids.drain(..).collect());
        if ids.len() < self.limit {
            ids.insert(id);
        } else if !ids.contains(&id) {
            self.overflow = true;
        }
    }
}

thread_local! {
    static ACTIVE: RefCell<Option<Rc<RefCell<Reads>>>> = const { RefCell::new(None) };
    static ENABLED: Cell<bool> = const { Cell::new(false) };
}

/// Observe the local Properties read by a bounded engine preparation scope.
///
/// Includes reads inside lazy evaluators and nested observation scopes. The
/// returned handles belong to the mutable producer; never store them in an
/// immutable visual commit. Raw shared snapshots are not local graph reads.
#[doc(hidden)]
#[must_use]
pub struct PropertyReadScope {
    reads: Rc<RefCell<Reads>>,
}

impl PropertyReadScope {
    pub fn enter(limit: usize) -> Self {
        let reads = ACTIVE.with(|active| {
            let reads = Rc::new(RefCell::new(Reads {
                parent: active.borrow().clone(),
                ids: Vec::new(),
                many: None,
                limit,
                overflow: false,
            }));
            *active.borrow_mut() = Some(reads.clone());
            reads
        });
        ENABLED.with(|enabled| enabled.set(true));
        Self { reads }
    }

    /// Overflow records no more than `limit` identities and returns that limit.
    /// Properties retired inside the scope cannot be future dependencies.
    pub fn finish(self) -> Result<Vec<UntypedProperty>, usize> {
        let (mut ids, many, overflow, limit) = {
            let mut reads = self.reads.borrow_mut();
            (
                std::mem::take(&mut reads.ids),
                reads.many.take(),
                reads.overflow,
                reads.limit,
            )
        };
        drop(self);
        if overflow {
            Err(limit)
        } else if let Some(unique) = many {
            Ok(unique
                .into_iter()
                .filter_map(UntypedProperty::try_from_id)
                .collect())
        } else {
            ids.sort_unstable();
            ids.dedup();
            Ok(ids
                .into_iter()
                .filter_map(UntypedProperty::try_from_id)
                .collect())
        }
    }
}

impl Drop for PropertyReadScope {
    fn drop(&mut self) {
        ACTIVE.with(|active| {
            let mut active = active.borrow_mut();
            assert!(
                active
                    .as_ref()
                    .is_some_and(|current| Rc::ptr_eq(current, &self.reads)),
                "property read scopes must close in stack order"
            );
            *active = self.reads.borrow().parent.clone();
            ENABLED.with(|enabled| enabled.set(active.is_some()));
        });
    }
}

pub(super) fn record(id: PropertyId) {
    if !ENABLED.with(Cell::get) {
        return;
    }
    let mut current = ACTIVE.with(|active| active.borrow().clone());
    while let Some(reads) = current {
        let mut reads = reads.borrow_mut();
        reads.record(id);
        current = reads.parent.clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{properties::DependencyEventQueue, LocalProperty};
    #[test]
    fn actual_reads_include_lazy_and_nested_dependencies_without_watching_unrelated_state() {
        let source = LocalProperty::new(1_u32);
        let unrelated = LocalProperty::new(2_u32);
        let dependency = source.clone();
        let computed = LocalProperty::computed(move || dependency.get() + 1, &[source.untyped()]);
        let outer = PropertyReadScope::enter(4);
        let inner = PropertyReadScope::enter(4);
        assert_eq!(computed.read(|value| *value), 2);
        assert_eq!(inner.finish().unwrap().len(), 2);
        assert_eq!(source.get(), 1);
        let reads = outer.finish().unwrap();
        assert_eq!(reads.len(), 2);
        let queue = DependencyEventQueue::default();
        let _watch = queue.watch(&reads, 7);
        unrelated.set(4);
        assert!(queue.is_empty());
        source.set(3);
        assert_eq!(queue.pop(), Some(7));
    }

    #[test]
    fn refreshing_a_subscription_preserves_pending_reads_and_replaces_changed_branches() {
        let a = LocalProperty::new(1_u32);
        let b = LocalProperty::new(2_u32);
        let source = a.clone();
        let lazy = LocalProperty::computed(move || source.get(), &[a.untyped()]);
        lazy.get();
        let queue = DependencyEventQueue::default();
        let mut watch = queue.watch(&[lazy.untyped(), b.untyped()], 7);
        a.set(3);
        watch.refresh(&[b.untyped(), lazy.untyped(), b.untyped()]);
        assert_eq!(queue.pop(), Some(7));
        assert!(queue.is_empty());
        watch.refresh(&[lazy.untyped(), b.untyped()]);
        assert_eq!(queue.pop(), Some(7));
        lazy.get();
        b.get();
        watch.refresh(&[b.untyped()]);
        // Settling the lazy source can have queued its former registration.
        while queue.pop().is_some() {}
        a.set(4);
        assert!(queue.is_empty());
        b.set(5);
        assert_eq!(queue.pop(), Some(7));
    }

    #[test]
    fn refreshing_ordered_reads_keeps_their_place_and_rearms_dirty_inputs() {
        let source = LocalProperty::new(1_u32);
        let input = source.clone();
        let lazy = LocalProperty::computed(move || input.get(), &[source.untyped()]);
        let other = LocalProperty::new(2_u32);
        assert_eq!(lazy.get(), 1);
        let queue = DependencyEventQueue::default();
        let mut reads = [lazy.untyped(), other.untyped()];
        reads.sort_unstable_by_key(UntypedProperty::get_id);
        let mut watch = queue.watch(&reads, 3);
        let _peer = queue.watch(&reads, 7);

        // Both the ordered and canonicalized paths must keep the first reader first.
        watch.refresh(&reads);
        watch.refresh(&[other.untyped(), lazy.untyped(), other.untyped()]);
        source.set(4);
        assert_eq!(queue.pop(), Some(3));
        // The first notification was drained before the lazy input settled.
        watch.refresh(&reads);
        watch.refresh(&reads);
        assert_eq!((queue.pop(), queue.pop()), (Some(7), Some(3)));
        assert!(queue.is_empty());

        assert_eq!(lazy.get(), 4);
        while queue.pop().is_some() {}
        watch.refresh(&reads);
        assert!(queue.is_empty());
        watch.refresh(&[]);
        other.set(5);
        assert_eq!(queue.pop(), Some(7));
        assert!(queue.is_empty());
    }

    #[test]
    fn repeated_and_retired_reads_respect_the_distinct_property_limit() {
        let properties: Vec<_> = (0..70).map(LocalProperty::new).collect();
        let outer = PropertyReadScope::enter(71);
        let inner = PropertyReadScope::enter(70);
        for _ in 0..3 {
            for property in &properties {
                property.get();
            }
        }
        assert_eq!(inner.finish().unwrap().len(), 70);
        let retired = LocalProperty::new(0);
        retired.get();
        drop(retired);
        assert_eq!(outer.finish().unwrap().len(), 70);

        let short = PropertyReadScope::enter(1);
        for _ in 0..100 {
            properties[0].get();
        }
        assert_eq!(short.finish().unwrap().len(), 1);
    }

    #[test]
    fn overflow_and_unwind_restore_the_outer_scope() {
        let first = LocalProperty::new(1_u32);
        let second = LocalProperty::new(2_u32);
        let outer = PropertyReadScope::enter(2);
        let inner = PropertyReadScope::enter(1);
        first.get();
        first.get();
        second.get();
        assert_eq!(inner.finish().unwrap_err(), 1);
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _inner = PropertyReadScope::enter(0);
            panic!("interrupted recording");
        }))
        .is_err());
        first.get();
        assert_eq!(outer.finish().unwrap().len(), 2);
        let next = PropertyReadScope::enter(0);
        assert!(next.finish().unwrap().is_empty());
    }
}
