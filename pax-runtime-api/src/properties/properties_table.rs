use std::{any::Any, cell::RefCell, collections::HashMap, num::NonZeroU64, rc::Rc};

use slotmap::SlotMap;
#[cfg(debug_assertions)]
use slotmap::SparseSecondaryMap;

use crate::{LocalProperty, TransitionManager, TransitionQueueEntry};

use super::{private::PropertyId, PropertyValue, UntypedProperty};

// Keep the WebAssembly slot map small on growth. Boxing the payload lets
// an evaluator take and restore it by pointer while membership stays live.
#[cfg(target_arch = "wasm32")]
type StoredData = Box<PropertyData>;
#[cfg(not(target_arch = "wasm32"))]
type StoredData = PropertyData;

#[derive(Clone, Debug, Default)]
pub struct EffectDrainReport {
    pub ran: usize,
    pub popped: usize,
    pub skipped_clean: usize,
    pub skipped_unregistered: usize,
    pub skipped_missing: usize,
    pub remaining: usize,
    pub cutoffs_evaluated: usize,
    pub cutoffs_suppressed: usize,
    pub cutoffs_propagated: usize,
    pub remaining_cutoffs: usize,
    pub budget_exhausted: bool,
    pub top_effects: Vec<(String, usize)>,
    pub top_cutoffs: Vec<(String, usize)>,
}

thread_local! {
    // Global property table used to store data backing dirty-dag
    pub(crate) static PROPERTY_TABLE: PropertyTable = PropertyTable::default();
    // Fallback clock for standalone local properties without an entered graph.
    pub(crate) static PROPERTY_TIME: RefCell<LocalProperty<u64>> = RefCell::new(LocalProperty::new(0));
    // Fallback millisecond clock for standalone local properties.
    pub(crate) static PROPERTY_MILLIS: RefCell<LocalProperty<u64>> = RefCell::new(LocalProperty::new(0));
}

// Only the value type varies. The predicate and its captured state live
// on the typed property, so settling a cutoff needs no separate allocation.
type CutoffSettler = fn(&PropertyTable, PropertyId) -> CutoffEvaluation;

// The main collection of data associated with a specific property id
pub struct PropertyData {
    owner_graph: Option<NonZeroU64>,
    owner_scope: Option<std::rc::Weak<super::shared_graph::BindingScopeInner>>,
    // typed data for this property,
    // can always be downcast to TypedPropertyData<T>
    // where T matches the property type
    typed_data: Box<dyn Any>,
    // List of properties that this property depends on
    pub inbound: Vec<PropertyId>,
    // List of properties that depend on this value
    pub outbound: Vec<PropertyId>,
    // Dirty bit set if a dependency further up in the dirty-dag tree
    // has been changed. For computed this can be any other props,
    // for literals, only time variable
    pub dirty: bool,
    pub(super) invalidation_events: Option<Box<super::untyped_property::DependencyReaders>>,
    // Only this presentation listener may observe a coalesced cutoff.
    // A regular graph edge promotes the computation back to the eager queue.
    presentation_listener: Option<PropertyId>,
    presentation_effect: bool,
    // Type-erased entry point used to settle cutoff properties from the worklist.
    pub(super) cutoff_settler: Option<CutoffSettler>,
}

impl PropertyData {
    pub(super) fn has_unobserved_presentation_cutoff(&self) -> bool {
        self.presentation_listener.is_some()
            && self.outbound.is_empty()
            && self.invalidation_events.is_none()
    }

    pub(super) fn notify_readers(&mut self) {
        if let Some(watchers) = &mut self.invalidation_events {
            watchers.notify();
        }
    }

    fn typed_data<T: 'static>(&mut self) -> &mut TypedPropertyData<T> {
        self.typed_data
            .downcast_mut::<TypedPropertyData<T>>()
            .unwrap_or_else(|| panic!("Failed to downcast to TypedPropertyData<{}>. The actual type does not match the expected type.", std::any::type_name::<T>()))
    }
}

// Type-specialized payload for one `LocalProperty<T>` table entry.
pub struct TypedPropertyData<T> {
    value: T,
    shared: Option<std::sync::Weak<super::shared_property::SharedCell<T>>>,
    publisher: Option<Rc<dyn Fn(T)>>,
    transition_manager: Option<Box<TransitionManager<T>>>,
    // Specialization data (computed/literal etc)
    property_type: PropertyType<T>,
}

// Specialization data only needed for different kinds of properties
#[derive(Clone)]
pub(crate) enum PropertyType<T> {
    Literal,
    Computed {
        // Information needed to recompute on change
        evaluator: Rc<dyn Fn(PropertyId) -> T>,
        cutoff: Option<Cutoff<T>>,
    },
}

impl<T: PropertyValue> PropertyType<T> {
    pub(super) fn computed(
        evaluator: impl Fn() -> T + 'static,
        cutoff: Option<Rc<dyn Fn(&T, &T) -> bool>>,
    ) -> Self {
        Self::computed_for_slot(move |_| evaluator(), cutoff)
    }

    pub(super) fn computed_for_slot(
        evaluator: impl Fn(PropertyId) -> T + 'static,
        cutoff: Option<Rc<dyn Fn(&T, &T) -> bool>>,
    ) -> Self {
        Self::Computed {
            evaluator: Rc::new(super::shared_graph::owner_evaluator(evaluator)),
            cutoff: cutoff.map(|predicate| Cutoff {
                predicate,
                initialized: false,
            }),
        }
    }

    fn cutoff_settler(&self) -> Option<CutoffSettler> {
        matches!(
            self,
            Self::Computed {
                cutoff: Some(_),
                ..
            }
        )
        .then_some(PropertyTable::update_value::<T>)
    }
}

#[derive(Clone)]
pub(crate) struct Cutoff<T> {
    pub(super) predicate: Rc<dyn Fn(&T, &T) -> bool>,
    pub(super) initialized: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CutoffEvaluation {
    NotCutoff,
    Initialized,
    Suppressed,
    Propagated,
}

#[derive(Default)]
pub(crate) struct PropertyTable {
    pub(crate) property_map: RefCell<SlotMap<PropertyId, Entry>>,
    #[cfg(debug_assertions)]
    debug_names: RefCell<SparseSecondaryMap<PropertyId, String>>,
    effect_debug_names: RefCell<HashMap<PropertyId, String>>,
    diagnostic_names: RefCell<HashMap<PropertyId, (u64, Rc<str>)>>,
    queued_effects: RefCell<super::work_queue::WorkQueue>,
    queued_cutoffs: RefCell<super::work_queue::WorkQueue>,
    queued_presentation_cutoffs: RefCell<super::work_queue::WorkQueue>,
    queued_presentation_effects: RefCell<super::work_queue::WorkQueue>,
    retirement_watchers: RefCell<
        HashMap<PropertyId, HashMap<(u64, u64), std::sync::Weak<super::shared_graph::GraphInbox>>>,
    >,
}

// Reference-counted entry for one property id.
pub struct Entry {
    // Membership stays available while an evaluator temporarily owns the payload.
    registered_effect: bool,
    ref_count: usize,
    data: Option<StoredData>,
}

impl PropertyTable {
    pub(crate) fn set_diagnostic_name(&self, id: PropertyId, name: &str) {
        if super::shared_graph::diagnostic_names_enabled() {
            if let Some(owner) = self
                .work_schedule(id)
                .0
                .filter(|owner| Some(*owner) == super::shared_graph::current_graph_id())
            {
                self.diagnostic_names
                    .borrow_mut()
                    .insert(id, (owner, Rc::from(name)));
            }
        }
    }

    pub(crate) fn clear_diagnostic_names(&self, graph: u64) {
        let mut names = self.diagnostic_names.borrow_mut();
        names.retain(|_, (owner, _)| *owner != graph);
        if names.is_empty() {
            *names = HashMap::new();
        }
    }

    pub(super) fn watch_retirement(
        &self,
        local: PropertyId,
        graph: u64,
        shared: u64,
        inbox: std::sync::Weak<super::shared_graph::GraphInbox>,
    ) {
        self.retirement_watchers
            .borrow_mut()
            .entry(local)
            .or_default()
            .insert((graph, shared), inbox);
    }

    pub(super) fn unwatch_retirement(&self, local: PropertyId, graph: u64, shared: u64) {
        let mut watchers = self.retirement_watchers.borrow_mut();
        if let Some(entry) = watchers.get_mut(&local) {
            entry.remove(&(graph, shared));
            if entry.is_empty() {
                watchers.remove(&local);
            }
        }
    }

    pub(super) fn set_shared<T: super::SharedPropertyValue>(
        &self,
        id: PropertyId,
        shared: std::sync::Weak<super::shared_property::SharedCell<T>>,
        publisher: Rc<dyn Fn(T)>,
    ) {
        let promote = self.with_property_data_mut(id, |data| {
            let typed = data.typed_data::<T>();
            typed.shared = Some(shared);
            typed.publisher = Some(publisher);
            data.presentation_listener.take().is_some() && data.dirty
        });
        if promote {
            self.queued_presentation_cutoffs.borrow_mut().remove(&id);
            self.enqueue_cutoff(id);
        }
    }

    pub(super) fn clear_shared<T: PropertyValue>(&self, id: PropertyId) {
        self.with_property_data_mut(id, |data| {
            let typed = data.typed_data::<T>();
            typed.shared = None;
            typed.publisher = None;
        });
    }

    pub(super) fn shared_storage<T: super::SharedPropertyValue>(
        &self,
        id: PropertyId,
    ) -> Option<std::sync::Arc<super::shared_property::SharedCell<T>>> {
        self.with_property_data_mut(id, |data| data.typed_data::<T>().shared.as_ref()?.upgrade())
    }

    fn publish_stored<T: PropertyValue>(&self, id: PropertyId) {
        let publication = self.with_property_data_mut(id, |data| {
            let typed = data.typed_data::<T>();
            Some((typed.publisher.as_ref()?.clone(), typed.value.clone()))
        });
        if let Some((publish, value)) = publication {
            publish(value);
        }
    }

    pub(crate) fn has_value_type<T: PropertyValue>(&self, id: PropertyId) -> bool {
        self.read_metadata(id, |data| data.typed_data.is::<TypedPropertyData<T>>())
    }

    // A computed property clears its dirty bit before calling its evaluator.
    // Only a literal can be copied here without observing a partial evaluation.
    pub(super) fn copy_ready_literal<T: Copy + 'static>(&self, id: PropertyId) -> Option<T> {
        super::reads::record(id);
        let slots = self.property_map.borrow();
        let data = slots.get(id)?.data.as_ref()?;
        if data.dirty {
            return None;
        }
        let typed = data.typed_data.downcast_ref::<TypedPropertyData<T>>()?;
        matches!(typed.property_type, PropertyType::Literal).then_some(typed.value)
    }

    // Main function to get access to a value inside of a property.
    // Makes sure the value is up to date before returning in the case
    // of computed properties.
    pub fn get_value<T: PropertyValue>(&self, id: PropertyId) -> T {
        super::reads::record(id);
        self.update_value::<T>(id);
        self.with_property_data_mut(id, |property_data| {
            property_data.typed_data::<T>().value.clone()
        })
    }

    // Reads a property value by reference after updating dirty dependencies.
    pub fn read_value<T: PropertyValue, V>(&self, id: PropertyId, f: impl FnOnce(&T) -> V) -> V {
        super::reads::record(id);
        self.update_value::<T>(id);
        self.with_property_data_mut(id, |property_data| {
            f(&property_data.typed_data::<T>().value)
        })
    }

    // Main function to set a value of a property.
    // NOTE: This always assumes the underlying data was changed, and marks
    // it and its dependents as dirty irrespective of actual modification
    pub fn set_value<T: PropertyValue>(&self, id: PropertyId, new_val: T) {
        if self.import_shared(id, new_val) {
            self.publish_stored::<T>(id);
        }
    }

    // A local write needs a second lookup only for a connected publisher.
    // Worker imports ignore the result to avoid echoing the publication.
    pub(super) fn import_shared<T: PropertyValue>(&self, id: PropertyId, new_val: T) -> bool {
        let publishes = self.with_property_data_mut(id, |property_data| {
            let typed = property_data.typed_data();
            typed.value = new_val;
            let publishes = typed.publisher.is_some();
            property_data.dirty = false;
            publishes
        });
        // Invalidation queues work without running observers or changing attachments.
        self.dirtify_outbound(id);
        publishes
    }

    pub fn invalidate(&self, id: PropertyId) {
        let (newly_dirty, is_cutoff) = self.with_property_data_mut(id, |property_data| {
            property_data.notify_readers();
            if property_data.dirty {
                (false, property_data.cutoff_settler.is_some())
            } else {
                property_data.dirty = true;
                (true, property_data.cutoff_settler.is_some())
            }
        });
        if newly_dirty {
            if is_cutoff {
                self.enqueue_cutoff(id);
            } else {
                self.enqueue_effect_if_registered(id);
                self.dirtify_outbound(id);
            }
        }
    }

    // Adds a new untyped property entry
    pub fn add_entry<T: PropertyValue>(
        &self,
        start_val: T,
        inbound: Vec<PropertyId>,
        data: PropertyType<T>,
        debug_name: Option<&str>,
    ) -> PropertyId {
        let cutoff_settler = data.cutoff_settler();
        let dirty = !matches!(data, PropertyType::Literal);
        let has_inputs = !inbound.is_empty();

        let id = {
            let Ok(mut sm) = self.property_map.try_borrow_mut() else {
                #[cfg(debug_assertions)]
                panic!(
                    "couldn't create new property \"{}\"- table already borrowed",
                    debug_name.unwrap_or("<no name>")
                );
                #[cfg(not(debug_assertions))]
                panic!("couldn't create new property - table already borrowed");
            };
            let entry = Entry {
                registered_effect: false,
                ref_count: 1,
                data: Some(StoredData::from(PropertyData {
                    invalidation_events: None,
                    owner_graph: super::shared_graph::current_graph_owner(),
                    owner_scope: super::shared_graph::current_binding_scope(),
                    inbound,
                    // A literal already holds its initial value. Only a computation
                    // needs a first evaluation before its value can be observed.
                    dirty,
                    typed_data: Box::new(TypedPropertyData {
                        value: start_val,
                        shared: None,
                        publisher: None,
                        property_type: data,
                        transition_manager: None,
                    }),
                    outbound: Vec::with_capacity(0),
                    presentation_listener: None,
                    presentation_effect: false,
                    cutoff_settler,
                })),
            };
            sm.insert(entry)
        };
        #[cfg(debug_assertions)]
        {
            if let Some(name) = debug_name {
                self.debug_names.borrow_mut().insert(id, name.to_owned());
            }
        }
        if let Some(name) = debug_name {
            self.set_diagnostic_name(id, name);
        }
        if has_inputs {
            self.connect_inbound(id);
        }
        id
    }

    // Add a transition to the transitionmanager, making the value slowly change over time
    // Currently this only transitions the literal value of the property (and updates dependents accordingly)
    // This has no special interactions with computed properties
    pub fn transition<T: PropertyValue>(
        &self,
        id: PropertyId,
        transition: TransitionQueueEntry<T>,
        overwrite: bool,
    ) {
        let mut should_reconnect_inbound = false;
        let (time_id, curr_time) = super::with_frame_clock(|time| (time.untyped.id, time.get()));
        let (millis_id, curr_millis) =
            super::with_millis_clock(|time| (time.untyped.id, time.get()));
        let starts_literal = self.with_property_data_mut(id, |property_data: &mut PropertyData| {
            let typed_data = property_data.typed_data::<T>();
            let transition_manager = typed_data.transition_manager.get_or_insert_with(|| {
                Box::new(TransitionManager::new(
                    typed_data.value.clone(),
                    curr_time,
                    curr_millis,
                ))
            });
            if overwrite {
                transition_manager.reset_transitions(curr_time, curr_millis);
            }
            let starts_now = transition_manager.is_empty();
            transition_manager.push_transition(transition);
            let starts_literal =
                starts_now && matches!(typed_data.property_type, PropertyType::Literal);
            if !property_data.inbound.contains(&time_id) {
                should_reconnect_inbound = true;
                property_data.inbound.push(time_id);
            }
            if !property_data.inbound.contains(&millis_id) {
                should_reconnect_inbound = true;
                property_data.inbound.push(millis_id);
            }
            starts_literal
        });
        if should_reconnect_inbound {
            self.disconnect_inbound(id);
            self.connect_inbound(id);
        }
        // A new head can resolve immediately at the current clock; a segment
        // queued behind an active transition cannot change this sample.
        if starts_literal {
            self.invalidate(id);
        }
    }

    pub fn cancel_transitions<T: PropertyValue>(&self, id: PropertyId) {
        let (time_id, curr_time) = super::with_frame_clock(|time| (time.untyped.id, time.get()));
        let (millis_id, curr_millis) =
            super::with_millis_clock(|time| (time.untyped.id, time.get()));
        let has_transition = self.with_property_data(id, |property_data| {
            property_data
                .typed_data
                .downcast_ref::<TypedPropertyData<T>>()
                .expect("property type should match")
                .transition_manager
                .is_some()
        });
        if !has_transition {
            return;
        }

        self.disconnect_inbound(id);
        let value_changed = self.with_property_data_mut(id, |property_data| {
            let typed_data = property_data.typed_data::<T>();
            let current_value = typed_data
                .transition_manager
                .as_mut()
                .and_then(|manager| manager.compute_eased_value(curr_time, curr_millis));
            let value_changed = current_value.is_some();
            if let Some(current_value) = current_value {
                typed_data.value = current_value;
            }
            typed_data.transition_manager = None;
            property_data
                .inbound
                .retain(|dependency| *dependency != time_id && *dependency != millis_id);
            property_data.dirty = false;
            value_changed
        });
        self.connect_inbound(id);

        if value_changed {
            self.dirtify_outbound(id);
        }
    }

    // Gives mutable access to a entry in the property table
    // WARNING: this function is dangerous, f can not drop, create, set, get
    // or in any other way modify the global property table or this will panic
    // with multiple mutable borrows. Letting f contain any form of userland
    // code is NOT a good idea.
    fn with_entry_mut<V>(&self, id: PropertyId, f: impl FnOnce(&mut Entry) -> V) -> V {
        let mut sm = self.property_map.borrow_mut();
        let data = sm.get_mut(id).unwrap();
        let return_value = f(data);
        return_value
    }

    // Inspect metadata in place. Release the table borrow before following
    // edges, running evaluators or cloning and dropping user values.
    fn read_metadata<R>(&self, id: PropertyId, read: impl FnOnce(&PropertyData) -> R) -> R {
        let slots = self.property_map.borrow();
        read(
            slots[id]
                .data
                .as_ref()
                .expect("property data should not have already been taken"),
        )
    }

    // Dependency edges and invalidation notifications contain only IDs and weak queues.
    pub(super) fn with_invalidation_metadata<R>(
        &self,
        id: PropertyId,
        update: impl FnOnce(&mut PropertyData) -> R,
    ) -> R {
        self.with_entry_mut(id, |entry| {
            update(entry.data.as_mut().expect("property data is in use"))
        })
    }

    // Allows mutable access to the data associated with a property id.
    // WARNING while this method is being run, the entry corresponding to id
    // is not present in the table, and methods such as .get(), .set(), and
    // possibly others on the property with the id parameter bellow will panic.
    pub fn with_property_data_mut<V>(
        &self,
        id: PropertyId,
        f: impl FnOnce(&mut PropertyData) -> V,
    ) -> V {
        self.try_with_property_data_mut(id, f)
            .expect("property should exist while it is in use")
    }

    fn try_with_property_data_mut<V>(
        &self,
        id: PropertyId,
        f: impl FnOnce(&mut PropertyData) -> V,
    ) -> Option<V> {
        let mut property_data = self
            .property_map
            .borrow_mut()
            .get_mut(id)?
            .data
            .take()
            .expect("property data should not have already been taken");

        // run f, without table being borrowed
        // NOTE: need to make sure with_property_data_mut is not run recursively
        // with the same id
        let res = f(&mut property_data);

        // return value to the table that was taken
        self.with_entry_mut(id, |entry| {
            entry.data = Some(property_data);
        });

        Some(res)
    }

    // Allows access to the data associated with a property id.
    // WARNING while this method is being run, the entry corresponding to id
    // is not present in the table, and methods such as .get(), .set(), and
    // possibly others on the property with the id parameter bellow will panic.
    pub fn with_property_data<V>(&self, id: PropertyId, f: impl FnOnce(&PropertyData) -> V) -> V {
        self.with_property_data_mut(id, |property_data| f(&*property_data))
    }

    // Increase the ref count of a property
    pub fn increase_ref_count(&self, id: PropertyId) -> usize {
        self.with_entry_mut(id, |entry| {
            entry.ref_count += 1;
            entry.ref_count
        })
    }

    pub(super) fn try_retain_live_entry(&self, id: PropertyId) -> bool {
        let mut slots = self.property_map.borrow_mut();
        let Some(entry) = slots.get_mut(id).filter(|entry| entry.data.is_some()) else {
            return false;
        };
        entry.ref_count += 1;
        true
    }

    // Decrease the ref count of a property
    pub fn decrease_ref_count(&self, id: PropertyId) -> usize {
        self.with_entry_mut(id, |entry| {
            entry.ref_count -= 1;
            entry.ref_count
        })
    }

    // Replaces the way the source parameters property is being
    // computed / its value to the way target does.
    // NOTE: source_id and target_id need to both contain
    // the type T, or else this panics
    pub fn replace_property_keep_outbound_connections<T: PropertyValue>(
        &self,
        source_id: PropertyId,
        target_id: PropertyId,
        defer_unobserved_cutoff: bool,
        presentation_listener: Option<PropertyId>,
    ) {
        if source_id == target_id {
            return;
        }

        // Reconnect even identical dependencies: their outbound order affects
        // effect scheduling. Only the vector's allocation is reusable.
        self.disconnect_inbound(source_id);

        // copy necessary internal state from target to source
        let was_cutoff = self.with_property_data_mut(source_id, |source_property_data| {
            let was_cutoff = source_property_data.cutoff_settler.is_some();
            self.with_property_data_mut(target_id, |target_property_data| {
                // Copy over inbound, dirty state, and current value to source
                source_property_data
                    .inbound
                    .clone_from(&target_property_data.inbound);
                // Literal replacement is already resolved. Mark it clean so
                // the new authored value publishes below, without evaluating
                // computations eagerly or echoing an old projection snapshot.
                source_property_data.dirty = target_property_data.dirty
                    && !matches!(
                        target_property_data.typed_data::<T>().property_type,
                        PropertyType::Literal
                    );
                source_property_data.presentation_effect = false;
                source_property_data.presentation_listener =
                    if source_property_data.typed_data::<T>().shared.is_none() {
                        presentation_listener
                    } else {
                        None
                    };
                source_property_data.cutoff_settler = target_property_data.cutoff_settler;
                source_property_data.owner_graph = target_property_data.owner_graph;
                source_property_data.owner_scope = target_property_data.owner_scope.clone();
                let source_typed = source_property_data.typed_data::<T>();
                let target_typed = target_property_data.typed_data::<T>();
                source_typed.value = target_typed.value.clone();
                source_typed.property_type = target_typed.property_type.clone();
                if target_property_data.dirty {
                    if let PropertyType::Computed {
                        cutoff: Some(cutoff),
                        ..
                    } = &mut source_typed.property_type
                    {
                        cutoff.initialized = false;
                    }
                }
            });
            was_cutoff
        });

        self.reconnect_replacement::<T>(source_id, defer_unobserved_cutoff, was_cutoff);

        #[cfg(debug_assertions)]
        {
            // overwrite with more descriptive name
            let target_name = self.debug_name(target_id);
            let mut names = self.debug_names.borrow_mut();
            names.insert(source_id, format!("{}", target_name));
        }

        {
            let mut names = self.diagnostic_names.borrow_mut();
            if let Some(name) = names.get(&target_id).cloned() {
                names.insert(source_id, name);
            } else {
                names.remove(&source_id);
            }
        }
        if !self.is_dirty(source_id) {
            self.publish_stored::<T>(source_id);
        }
    }

    // Only the stable destination enters the dependency lists. Drop the previous
    // evaluator after disconnecting it, just as replacing from an existing slot does.
    pub(super) fn install_binding<T: PropertyValue>(
        &self,
        id: PropertyId,
        value: T,
        binding: PropertyType<T>,
        dependencies: &[super::UntypedProperty],
        name: Option<&str>,
        presentation_effect: bool,
    ) {
        let literal = matches!(binding, PropertyType::Literal);
        self.disconnect_inbound(id);
        let (was_cutoff, publishes) = self.with_property_data_mut(id, |data| {
            let was_cutoff = data.cutoff_settler.is_some();
            data.inbound.clear();
            data.inbound.extend(dependencies.iter().map(|p| p.get_id()));
            data.owner_graph = super::shared_graph::current_graph_owner();
            data.owner_scope = super::shared_graph::current_binding_scope();
            data.dirty = !literal;
            data.presentation_listener = None;
            data.presentation_effect = presentation_effect;
            data.cutoff_settler = binding.cutoff_settler();
            let typed = data.typed_data::<T>();
            typed.value = value;
            typed.property_type = binding;
            (was_cutoff, typed.publisher.is_some())
        });
        self.reconnect_replacement::<T>(id, false, was_cutoff);
        #[cfg(debug_assertions)]
        {
            let mut names = self.debug_names.borrow_mut();
            if let Some(name) = name {
                names.insert(id, name.to_owned());
            } else {
                names.remove(id);
            }
        }
        self.diagnostic_names.borrow_mut().remove(&id);
        if let Some(name) = name {
            self.set_diagnostic_name(id, name);
        }
        if literal && publishes {
            self.publish_stored::<T>(id);
        }
    }

    fn reconnect_replacement<T: PropertyValue>(
        &self,
        id: PropertyId,
        defer_unobserved_cutoff: bool,
        was_cutoff: bool,
    ) {
        let registered = self.is_registered_effect(id);
        let cutoff = self.is_cutoff(id);
        if registered || was_cutoff {
            let (owner, presentation) = self.work_schedule(id);
            if registered {
                if presentation {
                    self.queued_effects.borrow_mut().remove(&id);
                    self.queued_presentation_effects
                        .borrow_mut()
                        .reassign(id, owner);
                } else {
                    self.queued_presentation_effects.borrow_mut().remove(&id);
                    self.queued_effects.borrow_mut().reassign(id, owner);
                }
            }
            if was_cutoff {
                // A property that loses its cutoff cannot settle pending work.
                // Keeping its old entry can hold a presentation until the next drain.
                if cutoff {
                    self.queued_cutoffs.borrow_mut().reassign(id, owner);
                } else {
                    self.queued_cutoffs.borrow_mut().remove(&id);
                }
                self.queued_presentation_cutoffs.borrow_mut().remove(&id);
            }
        }

        // Reconnect the new dependencies and enqueue any dirty upstream cutoffs.
        self.connect_inbound(id);

        if registered && cutoff {
            panic!("cutoff properties cannot be registered as effects");
        }
        if cutoff && self.is_dirty(id) {
            let defer = defer_unobserved_cutoff
                && self.with_property_data_mut(id, |p| {
                    p.outbound.is_empty()
                        && p.invalidation_events.is_none()
                        && p.typed_data::<T>().publisher.is_none()
                        && p.typed_data::<T>().shared.is_none()
                });
            if !defer {
                self.enqueue_cutoff(id);
            }
        }

        // make sure dependencies of self
        // know that something has changed
        self.dirtify_outbound(id);

        if registered {
            self.enqueue_effect(id);
        }
    }

    // re-computes the value if dirty
    pub fn update_value<T: PropertyValue>(&self, id: PropertyId) -> CutoffEvaluation {
        // Only borrow the table for the dirty bit. An evaluator can reenter it.
        if !self.is_dirty(id) {
            return CutoffEvaluation::NotCutoff;
        }
        let mut remove_dep_from_literal = false;
        let mut publish_literal = false;
        let evaluator = self.with_property_data_mut(id, |property_data| {
            property_data.dirty = false;
            let typed_data = property_data.typed_data::<T>();
            match &mut typed_data.property_type {
                PropertyType::Computed { evaluator, cutoff } => Some((
                    Rc::clone(&evaluator),
                    cutoff.as_ref().map(|cutoff| {
                        (
                            Rc::clone(&cutoff.predicate),
                            cutoff.initialized,
                            typed_data.value.clone(),
                        )
                    }),
                )),
                PropertyType::Literal => {
                    let tm = typed_data.transition_manager.as_mut()?;
                    let curr_time = super::with_frame_clock(|time| time.get());
                    let curr_millis = super::with_millis_clock(|time| time.get());
                    let value = tm.compute_eased_value(curr_time, curr_millis);
                    if let Some(interp_value) = value {
                        typed_data.value = interp_value;
                        publish_literal = true;
                    } else {
                        //transition must be over, let's remove dependencies
                        remove_dep_from_literal = true;
                        typed_data.transition_manager = None;
                    }
                    None
                }
            }
        });

        if remove_dep_from_literal {
            self.disconnect_inbound(id);
            self.with_property_data_mut(id, |property_data| {
                property_data.inbound.clear();
            });
        }

        if publish_literal {
            self.publish_stored::<T>(id);
        }

        if let Some((evaluator, cutoff)) = evaluator {
            // WARNING: the evaluator should not be run while the table is in
            // an invalid state (borrowed, in with_property_data closure, etc.)
            // as this function is provided by a user of the property system and
            // can do arbitrary sets/ gets/drops etc (that need the prop data)
            let new_value = evaluator(id);
            // Cutoff predicates are API callbacks too, so run them while the
            // property is present in the table for the same reason as evaluators.
            let cutoff_evaluation = match cutoff.as_ref() {
                None => CutoffEvaluation::NotCutoff,
                Some((_, false, _)) => CutoffEvaluation::Initialized,
                Some((predicate, true, old_value)) if predicate(old_value, &new_value) => {
                    CutoffEvaluation::Suppressed
                }
                Some(_) => CutoffEvaluation::Propagated,
            };
            let committed = self.try_with_property_data_mut(id, |property_data| {
                let typed_data = property_data.typed_data();
                if let PropertyType::Computed {
                    cutoff: Some(cutoff),
                    ..
                } = &mut typed_data.property_type
                {
                    cutoff.initialized = true;
                }

                if cutoff_evaluation != CutoffEvaluation::Suppressed {
                    typed_data.value = new_value;
                }
                // Local-only slots have no snapshot to publish. Check while the
                // value is already borrowed, before traversing outbound edges.
                typed_data.publisher.is_some()
            });

            // Even an ID-only evaluation must not commit into a slot reused
            // by its evaluator or cutoff predicate.
            let Some(publishes) = committed else {
                return if cutoff.is_some() {
                    CutoffEvaluation::Suppressed
                } else {
                    CutoffEvaluation::NotCutoff
                };
            };
            if cutoff_evaluation == CutoffEvaluation::Propagated {
                self.dirtify_outbound(id);
            }
            if publishes && cutoff_evaluation != CutoffEvaluation::Suppressed {
                self.publish_stored::<T>(id);
            }
            cutoff_evaluation
        } else {
            CutoffEvaluation::NotCutoff
        }
    }

    // drop a properties underlying data, making any subsequent calls invalid by panic
    pub fn remove_entry(&self, id: PropertyId) {
        self.diagnostic_names.borrow_mut().remove(&id);
        let retired = {
            let Ok(mut sm) = self.property_map.try_borrow_mut() else {
                #[cfg(debug_assertions)]
                panic!(
                    "failed to remove property \"{}\" - propertytable already borrowed",
                    self.debug_name(id),
                );
                #[cfg(not(debug_assertions))]
                panic!("failed to remove property - propertytable already borrowed");
            };
            sm.remove(id).expect("tried to remove non-existent prop")
        };
        // The removed slot owns the complete edge lists. Unlink its neighbors
        // before notifying watchers or dropping any user-owned values.
        let data = retired.data.as_ref().expect("property data is in use");
        if retired.registered_effect {
            self.effect_debug_names.borrow_mut().remove(&id);
            self.queued_presentation_effects.borrow_mut().remove(&id);
            self.queued_effects.borrow_mut().remove(&id);
        }
        if data.cutoff_settler.is_some() {
            self.queued_cutoffs.borrow_mut().remove(&id);
            self.queued_presentation_cutoffs.borrow_mut().remove(&id);
        }
        self.disconnect_removed(id, data);
        let watchers = self.retirement_watchers.borrow_mut().remove(&id);
        if let Some(watchers) = watchers {
            for ((_, shared), inbox) in watchers {
                if let Some(inbox) = inbox.upgrade() {
                    inbox.retire(shared);
                }
            }
        }
        drop(retired);
    }

    // Returns a human-readable name for diagnostics, falling back to the raw id.
    #[cfg(debug_assertions)]
    pub fn debug_name(&self, id: PropertyId) -> String {
        self.debug_names
            .borrow()
            .get(id)
            .as_ref()
            .map(|s| s.as_str())
            .unwrap_or("<NO DEBUG NAME>")
            .to_owned()
    }

    // Returns the number of live property-table slots.
    pub(crate) fn total_properties_count(&self) -> usize {
        self.property_map.borrow().len()
    }

    // Called only for a new publication observer whose input was just copied
    // from the shared cell. A clean observer queues normally on invalidation.
    pub(super) fn register_current_publication(&self, id: PropertyId) {
        self.with_entry_mut(id, |entry| {
            entry.registered_effect = true;
            entry.data.as_mut().expect("new publication observer").dirty = false;
        });
    }

    pub(crate) fn register_effect(&self, id: PropertyId) {
        self.register_effect_with_name(id, None);
    }

    pub(crate) fn register_effect_with_name(&self, id: PropertyId, debug_name: Option<&str>) {
        if self.is_cutoff(id) {
            panic!("cutoff properties cannot be registered as effects");
        }
        if let Some(debug_name) = debug_name {
            self.effect_debug_names
                .borrow_mut()
                .insert(id, debug_name.to_owned());
        }
        self.with_entry_mut(id, |entry| entry.registered_effect = true);
        self.enqueue_effect(id);
    }

    pub(crate) fn has_pending_effects(&self) -> bool {
        self.pending_effect_count() > 0
    }

    pub(crate) fn pending_effect_count(&self) -> usize {
        let owner = super::shared_graph::current_graph_id();
        self.pending_effects(owner) + self.pending_cutoffs(owner)
    }

    pub(crate) fn drain_effects(&self, max_iterations: usize) -> usize {
        self.drain_effects_observed(max_iterations, |_, _| (), |_, _| {})
    }

    pub(crate) fn drain_effects_profiled(
        &self,
        max_iterations: usize,
        profile: &mut super::ReactiveWorkProfile,
        now_ms: impl FnMut() -> f64,
    ) -> usize {
        let clock = RefCell::new(now_ms);
        self.drain_effects_observed(
            max_iterations,
            |id, cutoff| {
                // Capture before evaluation: a callback may retire its own binding.
                let name = self
                    .diagnostic_names
                    .borrow()
                    .get(&id)
                    .map(|(_, name)| name.clone());
                (name, cutoff, (clock.borrow_mut())())
            },
            |(name, cutoff, start), outcome| {
                let elapsed = (clock.borrow_mut())() - start;
                profile.record(
                    name.as_deref().unwrap_or(if cutoff {
                        "<unnamed cutoff>"
                    } else {
                        "<unnamed effect>"
                    }),
                    outcome,
                    elapsed,
                );
            },
        )
    }

    fn drain_effects_observed<T>(
        &self,
        max_iterations: usize,
        mut before: impl FnMut(PropertyId, bool) -> T,
        mut after: impl FnMut(T, CutoffEvaluation),
    ) -> usize {
        let mut work_ran = 0;
        while work_ran < max_iterations {
            let Some((id, cutoff)) = self.pop_queued_work() else {
                break;
            };
            // The queue is weak, but an executing callback can unmount its own
            // last owner. Retain the slot through evaluation and publication.
            let Some(_running) = UntypedProperty::try_from_id(id) else {
                continue;
            };
            if cutoff {
                if !self.is_cutoff(id) || !self.is_dirty(id) || !self.work_enabled(id) {
                    continue;
                }
                let settler = self.cutoff_settler(id);
                let sample = before(id, true);
                let outcome = settler(self, id);
                after(sample, outcome);
                work_ran += 1;
                continue;
            }

            if !self.is_registered_effect(id) {
                continue;
            }
            let dirty = self.is_dirty(id);
            if !self.work_enabled(id) {
                continue;
            }
            if dirty {
                let sample = before(id, false);
                self.update_value::<()>(id);
                after(sample, CutoffEvaluation::NotCutoff);
                work_ran += 1;
            }
        }
        work_ran
    }

    pub(crate) fn drain_effects_with_report(&self, max_iterations: usize) -> EffectDrainReport {
        let mut report = EffectDrainReport::default();
        let mut effect_counts = HashMap::new();
        let mut cutoff_counts = HashMap::new();

        let mut work_ran = 0;
        while work_ran < max_iterations {
            let Some((id, cutoff)) = self.pop_queued_work() else {
                break;
            };
            if !cutoff {
                report.popped += 1;
                if !self.is_registered_effect(id) {
                    report.skipped_unregistered += 1;
                    continue;
                }
            }
            let Some(_running) = UntypedProperty::try_from_id(id) else {
                if !cutoff {
                    report.skipped_missing += 1;
                }
                continue;
            };
            if cutoff {
                if !self.is_cutoff(id) || !self.is_dirty(id) || !self.work_enabled(id) {
                    continue;
                }
                let cutoff_name = self.debug_name_for_diagnostics(id);
                let cutoff_category = cutoff_name
                    .split_once(" (")
                    .map(|(category, _)| category)
                    .unwrap_or(&cutoff_name)
                    .to_owned();
                let settler = self.cutoff_settler(id);
                match settler(self, id) {
                    CutoffEvaluation::Suppressed => report.cutoffs_suppressed += 1,
                    CutoffEvaluation::Propagated => report.cutoffs_propagated += 1,
                    CutoffEvaluation::NotCutoff | CutoffEvaluation::Initialized => {}
                }
                report.cutoffs_evaluated += 1;
                work_ran += 1;
                *cutoff_counts.entry(cutoff_category).or_insert(0) += 1;
                continue;
            }

            if !self.work_enabled(id) {
                continue;
            }
            let dirty = self.is_dirty(id);
            if dirty {
                let effect_name = self.debug_name_for_diagnostics(id);
                self.update_value::<()>(id);
                report.ran += 1;
                work_ran += 1;
                *effect_counts.entry(effect_name).or_insert(0) += 1;
            } else {
                report.skipped_clean += 1;
            }
        }

        report.remaining = self.pending_effects(super::shared_graph::current_graph_id());
        report.remaining_cutoffs = self.pending_cutoffs(super::shared_graph::current_graph_id());
        report.budget_exhausted =
            work_ran == max_iterations && (report.remaining > 0 || report.remaining_cutoffs > 0);
        report.top_effects = effect_counts.into_iter().collect();
        report
            .top_effects
            .sort_by(|(left_name, left_count), (right_name, right_count)| {
                right_count
                    .cmp(left_count)
                    .then_with(|| left_name.cmp(right_name))
            });
        report.top_effects.truncate(8);
        report.top_cutoffs = cutoff_counts.into_iter().collect();
        report
            .top_cutoffs
            .sort_by(|(left_name, left_count), (right_name, right_count)| {
                right_count
                    .cmp(left_count)
                    .then_with(|| left_name.cmp(right_name))
            });
        report.top_cutoffs.truncate(8);
        report
    }

    pub(crate) fn enqueue_effect_if_registered(&self, id: PropertyId) {
        if self.is_registered_effect(id) {
            self.enqueue_effect(id);
        }
    }

    fn work_schedule(&self, id: PropertyId) -> (Option<u64>, bool) {
        self.property_map
            .borrow()
            .get(id)
            .and_then(|entry| entry.data.as_ref())
            .map(|data| {
                (
                    data.owner_graph.map(NonZeroU64::get),
                    data.presentation_effect,
                )
            })
            .unwrap_or_default()
    }

    fn enqueue_effect(&self, id: PropertyId) {
        let (owner, presentation) = self.work_schedule(id);
        let queue = if presentation {
            &self.queued_presentation_effects
        } else {
            &self.queued_effects
        };
        queue.borrow_mut().push(id, owner);
    }

    pub(super) fn set_presentation_listener<T: PropertyValue>(
        &self,
        id: PropertyId,
        listener: PropertyId,
    ) {
        let dirty = self.with_property_data_mut(id, |data| {
            assert!(
                data.cutoff_settler.is_some(),
                "presentation input must be a cutoff"
            );
            if data.typed_data::<T>().shared.is_some() {
                return false;
            }
            data.presentation_listener = Some(listener);
            data.dirty && !data.has_unobserved_presentation_cutoff()
        });
        if dirty {
            self.enqueue_cutoff(id);
        }
    }

    fn pending_effects(&self, owner: Option<u64>) -> usize {
        self.queued_effects.borrow().len(owner)
            + self.queued_presentation_effects.borrow().len(owner)
    }

    fn pending_cutoffs(&self, owner: Option<u64>) -> usize {
        self.queued_cutoffs.borrow().len(owner)
            + self.queued_presentation_cutoffs.borrow().len(owner)
    }

    fn pop_queued_work(&self) -> Option<(PropertyId, bool)> {
        let owner = super::shared_graph::current_graph_id();
        if let Some(id) = self.queued_cutoffs.borrow_mut().pop(owner) {
            return Some((id, true));
        }
        if let Some(id) = self.queued_effects.borrow_mut().pop(owner) {
            return Some((id, false));
        }
        if let Some(id) = self.queued_presentation_cutoffs.borrow_mut().pop(owner) {
            return Some((id, true));
        }
        self.queued_presentation_effects
            .borrow_mut()
            .pop(owner)
            .map(|id| (id, false))
    }

    pub(crate) fn enqueue_cutoff(&self, id: PropertyId) {
        let (owner, listener, presentation_only) = self.read_metadata(id, |data| {
            (
                data.owner_graph.map(NonZeroU64::get),
                data.presentation_listener,
                data.presentation_listener.is_some_and(|listener| {
                    data.outbound.iter().all(|&observer| observer == listener)
                }),
            )
        });
        if presentation_only {
            self.queued_cutoffs.borrow_mut().remove(&id);
            self.queued_presentation_cutoffs
                .borrow_mut()
                .push(id, owner);
        } else {
            if listener.is_some() {
                self.queued_presentation_cutoffs.borrow_mut().remove(&id);
            }
            self.queued_cutoffs.borrow_mut().push(id, owner);
        }
    }

    fn work_enabled(&self, id: PropertyId) -> bool {
        self.read_metadata(id, |data| {
            data.owner_scope.as_ref().map_or(true, |scope| {
                scope
                    .upgrade()
                    .is_some_and(|scope| !scope.closed.get() && !scope.effects_suspended.get())
            })
        })
    }

    fn is_registered_effect(&self, id: PropertyId) -> bool {
        self.property_map
            .borrow()
            .get(id)
            .is_some_and(|entry| entry.registered_effect)
    }

    pub(crate) fn is_cutoff(&self, id: PropertyId) -> bool {
        self.read_metadata(id, |data| data.cutoff_settler.is_some())
    }

    fn is_dirty(&self, id: PropertyId) -> bool {
        self.read_metadata(id, |data| data.dirty)
    }

    fn cutoff_settler(&self, id: PropertyId) -> CutoffSettler {
        self.read_metadata(id, |data| {
            data.cutoff_settler
                .expect("queued cutoff property must have a settler")
        })
    }

    pub(super) fn has_live_entry(&self, id: PropertyId) -> bool {
        self.property_map
            .borrow()
            .get(id)
            .and_then(|entry| entry.data.as_ref())
            .is_some()
    }

    fn debug_name_for_diagnostics(&self, id: PropertyId) -> String {
        if let Some(name) = self.effect_debug_names.borrow().get(&id) {
            return name.clone();
        }

        #[cfg(debug_assertions)]
        {
            if let Some(name) = self.debug_names.borrow().get(id) {
                return name.clone();
            }
        }

        format!("{id:?}")
    }

    pub(crate) fn outbound_debug_names(&self, id: PropertyId) -> Vec<String> {
        self.with_property_data(id, |data| {
            data.outbound
                .iter()
                .copied()
                .filter(|outbound_id| self.has_live_entry(*outbound_id))
                .map(|outbound_id| self.debug_name_for_diagnostics(outbound_id))
                .collect()
        })
    }

    pub(crate) fn has_direct_outbound(
        &self,
        source_id: PropertyId,
        outbound_id: PropertyId,
    ) -> bool {
        self.with_property_data(source_id, |data| data.outbound.contains(&outbound_id))
    }
}
