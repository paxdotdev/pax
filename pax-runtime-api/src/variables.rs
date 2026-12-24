//! LocalProperty adapters that expose runtime values to expression scopes.

use super::*;
use std::{
    cell::{Cell, LazyCell},
    rc::Rc,
};

// Erase the shared cell's type so its one-shot initializer lives in the
// same allocation. Most common variables never need to build a conversion.
type PaxValueAdapter = dyn std::ops::Deref<Target = LocalProperty<PaxValue>>;

// Keep fast preparation explicit if CommonProperties gains a new value type.
// Nested reactive fields or custom conversions require the normal path.
pub(crate) trait CommonPropertyValue: PropertyValue + ToPaxValue {}
impl CommonPropertyValue for Option<String> {}
impl CommonPropertyValue for Option<Size> {}
impl CommonPropertyValue for Option<Rotation> {}
impl CommonPropertyValue for Option<Depth> {}
impl CommonPropertyValue for Option<Transform2D> {}
impl CommonPropertyValue for Option<Opacity> {}
impl CommonPropertyValue for Option<LayoutRole> {}
impl CommonPropertyValue for Option<WheelEvents> {}
impl CommonPropertyValue for Option<bool> {}

#[cfg(test)]
mod tests;

/// Runtime property adapter used by expression scopes.
///
/// Scope construction and typed forwarding keep the original property handle.
/// Clones share the cached `PaxValue` conversion in the original graph and
/// node scope. `prepare()` initializes the value before lifecycle work
/// and can defer conversion of built-in values until the first dynamic read.
#[derive(Clone)]
pub struct Variable {
    inner: Rc<VariableData<PaxValueAdapter>>,
}

// A scope snapshot clones every variable. Share the original graph handle
// with the lazy adapter so taking a snapshot never edits the property table.
struct VariableData<A: ?Sized> {
    untyped_property: UntypedProperty,
    rust_type: std::any::TypeId,
    prepare_value: Option<fn(&UntypedProperty)>,
    adapter_reads: Cell<u32>,
    #[cfg(feature = "designtime")]
    save_binding: fn(&UntypedProperty) -> Rc<dyn Fn()>,
    converted_to_pax_value: A,
}

impl Variable {
    /// Wraps an untyped property and exposes it as a `PaxValue`.
    pub fn new<T: PropertyValue + ToPaxValue>(untyped_property: UntypedProperty) -> Self {
        Self::from_local(LocalProperty::<T>::new_from_untyped(untyped_property), None)
    }

    /// Wraps a typed property and exposes it as a `PaxValue`.
    pub fn new_from_typed_property<T: PropertyValue + ToPaxValue>(
        property: impl PropertyBinding<T>,
    ) -> Self {
        Self::from_local(property.local(), None)
    }

    fn from_local<T: PropertyValue + ToPaxValue>(
        property: LocalProperty<T>,
        prepare: Option<fn(&UntypedProperty)>,
    ) -> Self {
        let untyped_property = property.untyped();
        let initialize = crate::properties::owner_initializer(move || {
            let deps = [property.untyped()];
            let nested_watch = std::cell::RefCell::<Option<LocalProperty<()>>>::new(None);
            LocalProperty::computed(
                move || {
                    let value = property.get();
                    let dependencies = value.nested_properties();
                    let mut watch = nested_watch.borrow_mut();
                    if dependencies.is_empty() {
                        // Primitive snapshots need no nested subscription. Release
                        // a previous one when a compound value loses its fields.
                        watch.take();
                    } else {
                        let source = property.clone();
                        let initial = std::cell::Cell::new(true);
                        // Graph edges store IDs, not owning handles. Retain the
                        // nested views so unmount/remount can restore their identity.
                        let observed = dependencies.clone();
                        let next = LocalProperty::computed(
                            move || {
                                let _ = &observed;
                                if !initial.replace(false) {
                                    source.notify_nested_change();
                                }
                            },
                            &dependencies,
                        );
                        if let Some(watch) = watch.as_ref() {
                            watch.replace_with(next);
                        } else {
                            *watch = Some(next);
                        }
                        let watch = watch.as_ref().unwrap();
                        crate::properties::register_effect_property(watch);
                        watch.get();
                    }
                    value.to_pax_value_in_graph()
                },
                &deps,
            )
        });
        // These built-ins always convert directly. A custom type can have an
        // exact roundtrip and still need conversion work or nested observers.
        let rust_type = std::any::TypeId::of::<T>();
        let plain = rust_type == std::any::TypeId::of::<bool>()
            || rust_type == std::any::TypeId::of::<String>()
            || rust_type == std::any::TypeId::of::<f64>()
            || rust_type == std::any::TypeId::of::<usize>()
            || rust_type == std::any::TypeId::of::<Option<f64>>()
            || rust_type == std::any::TypeId::of::<Option<bool>>()
            // A path can have many commands. Keep those and its scalar controls
            // typed. Fill and stroke layers still need their nested observers.
            || rust_type == std::any::TypeId::of::<Vec<PathElement>>()
            || rust_type == std::any::TypeId::of::<PathSmoothing>()
            || rust_type == std::any::TypeId::of::<UnitValue>();
        // Common properties already supply a typed initializer, including
        // for optional booleans. Only erased inputs need the extra check.
        let prepare_value: Option<fn(&UntypedProperty)> = if prepare.is_none() && plain {
            Some(|slot| {
                // Erased adapters can name the wrong type. Validate on read so
                // constructing a variable while its source is borrowed stays lazy.
                assert!(slot.has_value_type::<T>(), "variable storage type mismatch");
                slot.prepare_value::<T>();
            })
        } else {
            prepare
        };
        let inner = Rc::new(VariableData {
            untyped_property,
            converted_to_pax_value: LazyCell::new(initialize),
            rust_type,
            prepare_value,
            adapter_reads: Cell::new(0),
            #[cfg(feature = "designtime")]
            save_binding: |untyped| {
                let slot = LocalProperty::<T>::new_from_untyped(untyped.clone());
                let baseline = LocalProperty::<T>::default();
                baseline.replace_with_lazy(slot.clone());
                Rc::new(move || slot.replace_with(baseline.clone()))
            },
        });
        Variable { inner }
    }

    /// Capture the current evaluator and dependencies before installing a source
    /// default on a retained development root. Invoking the returned function
    /// restores the original binding in the same property slot.
    #[cfg(feature = "designtime")]
    pub fn save_binding(&self) -> Rc<dyn Fn()> {
        (self.inner.save_binding)(&self.inner.untyped_property)
    }

    // CommonProperties also opts in its known plain optional value types.
    pub(crate) fn new_from_common_property<T: CommonPropertyValue>(
        property: LocalProperty<T>,
    ) -> Self {
        Self::from_local(property, Some(UntypedProperty::prepare_value::<T>))
    }

    /// Initializes the current value before lifecycle work.
    ///
    /// Common properties, `bool`, `f64`, `usize`, `Option<bool>`, `Option<f64>`,
    /// `String`, `Vec<PathElement>`, `PathSmoothing` and `UnitValue` evaluate their
    /// typed value directly. A dynamic read creates the cached `PaxValue` adapter
    /// on demand. Other variables use the normal conversion path to preserve
    /// custom conversions and nested observers. Repeated calls reuse clean
    /// values and subsequent writes remain reactive.
    pub fn prepare(&self) {
        if let Some(prepare_value) = self.inner.prepare_value {
            let reads = self.inner.adapter_reads.get();
            prepare_value(&self.inner.untyped_property);
            // A reentrant read inside the evaluator can cache the previous
            // snapshot before the typed value commits. Refresh on the next read.
            if self.inner.adapter_reads.get() != reads {
                self.inner.converted_to_pax_value.invalidate();
            }
        } else {
            self.inner.converted_to_pax_value.prepare_value();
        }
    }

    /// Creates an independent one-way binding when exact typed forwarding is
    /// safe. Unlike a double binding, writes/easing on the result never mutate
    /// the source. Mismatched types and custom conversions return `None`.
    pub fn try_typed_binding<T: PropertyValue + CoercionRules>(
        &self,
        name: &str,
    ) -> Option<LocalProperty<T>> {
        if !pax_value::is_typed_binding_safe::<T>() {
            return None;
        }
        // Both adapter and storage types were checked. Replacement preserves T
        // and the generational property handle; no borrowed value escapes.
        let source = self.typed_property::<T>()?;
        Some(LocalProperty::computed_with_name(
            move || source.get(),
            std::slice::from_ref(&self.inner.untyped_property),
            name,
        ))
    }

    /// Access the original graph-local property when its adapter and storage have the requested type.
    pub fn typed_property<T: PropertyValue>(&self) -> Option<LocalProperty<T>> {
        (self.inner.rust_type == std::any::TypeId::of::<T>()
            && self.inner.untyped_property.has_value_type::<T>())
        .then(|| LocalProperty::<T>::new_from_untyped(self.inner.untyped_property.clone()))
    }

    // Returns the underlying untyped property for dependency graph wiring.
    pub fn get_untyped_property(&self) -> &UntypedProperty {
        &self.inner.untyped_property
    }

    fn adapter(&self) -> &LocalProperty<PaxValue> {
        let reads = &self.inner.adapter_reads;
        reads.set(reads.get().wrapping_add(1));
        &self.inner.converted_to_pax_value
    }

    /// Reads the current value as a `PaxValue`.
    pub fn get_as_pax_value(&self) -> PaxValue {
        self.adapter().get()
    }

    /// Reads the current `PaxValue` by reference.
    pub fn read_pax_value_ref<V>(&self, f: impl FnOnce(&PaxValue) -> V) -> V {
        self.adapter().read(f)
    }
}
