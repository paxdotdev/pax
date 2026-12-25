<a id="state--properties"></a>

# State and Properties
<!-- summary: Initialize and update reactive Rust state, share property handles, derive values, and watch for changes. -->
<!-- tags: state, properties, reactivity, dag -->

Pax represents reactive state with `Property<T>`, where `T` is the value's Rust
type. Updating a property updates the template expressions and computed values
that depend on it.

This chapter continues the Field notes panel from
[Data Binding & Expressions](data-binding-expressions.md), adding a button and
computed state in Rust.

<a id="properties-and-computed-values"></a>
## State in a component

The panel has a title and a numeric progress value. Declare them as fields on
the Rust component that owns its template:

```rust
use pax_kit::*;

pax_kit::runnable! { root: crate::Notes }

#[pax]
#[file("lib.pax")]
pub struct Notes {
    pub title: Property<String>,
    pub progress: Property<f64>,
}
```

Rust reads a property with `self.progress.get()`; a template reads it with
`{self.progress}`. Use properties for values the interface should observe.
Changing a plain Rust field does not trigger a reactive update.

## Initial values

An ordinary mounted component starts with its Rust `Default`. The `#[pax]`
macro derives it unless you provide `#[custom(Default)]` and an
`impl Default for Notes`. A derived `Property<String>` starts empty and a
derived `Property<f64>` starts at zero.

To supply initial content for the panel, put this block in `lib.pax`.
Remove the initialization writes in `on_mount` if you are continuing from the
PAXEL example.

```pax
@defaults {
    title: "Field notes"
    progress: 0.25
}
```

A literal initializes each instance independently. A formula computes a
one-way binding from that instance's public sibling properties. For example,
a `WaveSample` with public `density: Property<f64>` and
`amplitude: Property<f64>` can declare the following in its template.

```pax
@defaults {
    amplitude: {self.density * 0.5}
    density: 1
}
```

`<WaveSample/>` starts at amplitude 0.5. With `density=2` it starts at 1.
With `density=bind:density`, a caller changing density to 3 updates the
amplitude to 1.5. A second instance with `amplitude=9` stays at 9. Try both
from the repository root with `pax-cli run --target web --path tests/src/property-defaults`
and click **Increase density**.

Use one top-level `@defaults` block per template, including templates in
`#[inlined(...)]`. Both `density` and `self.density` refer to the current
instance. Forward references work. A self-reference or a cycle through other
defaults is a compile error, even if a caller overrides the property. Formulas
can use PAXEL operations over sibling inputs. Caller variables, viewport
globals and `@base` belong to different scopes. Use a public property to pass
a caller value in. A [template-less primitive](primitives.md#field-defaults)
declares the same RHS on its Rust field.

### Precedence and reset

For each property, Pax applies these layers from lowest to highest.

1. The value or binding constructed by Rust, whether `Default` is handwritten or derived.
2. The component's source declaration, if present.
3. The containing template's matching type, class and ID settings, followed by imported settings in provider order.
4. The inline assignment on the instance, including an expression or a two-way `bind:` assignment.

A disabled conditional falls through. In a caller setting, `@base` reads the
preceding layer, which can include a source default. Removing an inline
assignment reveals the next applicable setting or default. Removing the
declaration itself reveals the Rust fallback on instances that inherit it.
A Rust handler calling `set` changes the live instance and leaves the source
untouched. During template hot reload, an unchanged root declaration preserves
its live value. Removing a root declaration restores the binding it displaced.

Direct Rust construction such as `Notes::default()` uses the Rust initializer.
An explicit `runnable! { root: App, init: initialize }` supplies the complete
root, including its property handles and computed bindings. The same type
mounted as a child still follows the precedence above. Keep setup that needs a
`NodeContext` in lifecycle handlers. Keep shared handles, computed Rust
closures, helper calls and `#[pax(rust)]` fields in Rust. Source tools can add
or edit a declaration for a public property while preserving its underlying
Rust implementation.

## Reading and updating state

Give the panel a button that advances progress by a quarter, up to one. Add
this handler to `Notes`:

```rust
impl Notes {
    pub fn advance(&mut self, _ctx: &NodeContext, _event: Event<ButtonClick>) {
        let next = (self.progress.get() + 0.25).min(1.0);
        self.progress.set(next);
    }
}
```

In `lib.pax`, bind the button to the handler and read progress in the label
and bar:

```pax
<Group x=24px y=24px width=320px height=220px>
    <Text x=24px y=24px width={100% - 48px} height=36px
        style={font_size: 24px, fill: rgb(32, 40, 48)}>{self.title}</Text>
    <Button x=24px y=76px width=160px height=28px @button_click=self.advance>Advance</Button>
    <Text x=24px y=116px width={100% - 48px} height=28px
        style={font_size: 16px, fill: rgb(72, 80, 88)}>{"Progress: " + (self.progress * 100) + "%"}</Text>
    <Group x=24px y=160px width={100% - 48px} height=12px>
        <Rectangle width={(self.progress * 100)%} height=100%
            fill=rgb(55, 120, 90) corner_radius=6
        />
        <Rectangle width=100% height=100%
            fill=rgb(220, 216, 206) corner_radius=6
        />
    </Group>
    <Rectangle width=100% height=100%
        fill=rgb(246, 241, 230) corner_radius=12
    />
</Group>
```

Clicking **Advance** changes progress from 0.25 to 0.5. The label and bar follow
the new value. Further clicks advance it to 0.75, then 1.0.

### Collections and value snapshots

`get()` returns a clone of the stored value. For a `Vec<String>`, you can edit
that copy and write it back, or use `update` to perform both steps:

```rust
let entries = Property::new(vec!["Sketch the header".to_string()]);

let mut draft = entries.get();
draft.push("Choose a palette".to_string());
assert_eq!(entries.get().len(), 1);

entries.set(draft);
assert_eq!(entries.get().len(), 2);

entries.update(|items| items.push("Add an interaction".to_string()));
assert_eq!(entries.get().len(), 3);
```

The first `push` changes only the copy. `set` writes it back to the property.
`update` performs the read, edit, and write atomically, so concurrent updates
do not overwrite one another. Use one struct-valued property when several
fields must change together.

| Method | Behavior |
| --- | --- |
| `get()` | Clone the current value. |
| `read(f)` | Read the value inside a closure without cloning it. |
| `set(value)` | Write a new value and notify dependents. |
| `set_if_neq(value)` | Set only when the value differs from the current one; return whether a write occurred. |
| `update(f)` | Atomically edit the value, invoking `f` once. |

`set` and `update` notify dependents even when the value is unchanged.
Use `set_if_neq` to skip those writes when equality is inexpensive. It requires
`T: PartialEq`; the button above could use it once progress reaches one.

For example, `entries.read(|items| items.len())` returns a count without cloning
the vector. Keep mutation closures short. Do not perform I/O, wait for another
thread, or mutate another shared property inside them.

## Property handles

Cloning a `Property<T>` gives you another handle to the same state. Writing
through either handle changes the value both observe:

```rust
let progress = Property::new(0.25_f64);
let progress_handle = progress.clone();
let earlier_value = progress.get();

progress_handle.set(0.5);
assert_eq!(progress.get(), 0.5);
assert_eq!(earlier_value, 0.25);
```

Move a cloned handle into a closure when it needs access to the current value.
Cloning a whole component also shares its property handles. Use `Property::new`
when you need independent state.

Update an existing field with `set` or `update`. Reassigning it with
`self.progress = Property::new(0.5)` leaves existing template bindings and
closures connected to the old handle. To change how a field is computed, use
`replace_with`, shown below.

See [Components & Composition](components-composition.md) for parent/child
bindings and [shared stores](components-composition.md#shared-state-farther-down-the-tree).

## Shared state and local views

`Property<T>` can be shared across threads. `set` publishes a value immediately,
and `get` reads the latest published value. The UI receives changes during its
next reactive update. Several writes may become one visible update, so use a
channel when every event must be delivered.

For example, a native worker can update a shared count:

```rust
let count = Property::new(0_usize);
let worker_count = count.clone();
std::thread::spawn(move || worker_count.update(|count| *count += 1));
```

Manage the worker's lifetime explicitly. A property handle can outlive its
view, and unmounting a component does not stop a thread you started.
See [asynchronous work](application-lifecycle-async.md#asynchronous-work) for managed tasks.

Use `LocalProperty<T>` for computations and values that stay on the UI thread,
including `Rc` and node handles. A local `get()` evaluates any outdated inputs
before returning. Shared `get()` only reads the last published value.

Inside a handler or mount callback, `property.local()` gives you the current
application's local view. Capture it in computed evaluators, as below. Easing
also uses this view: `self.progress.local().ease_to(...)`. See
[Animation & Motion](animation-motion.md) for transitions and the
[properties API](api/pax-runtime-api/properties.md) for type requirements.

## Computed properties

A computed property derives its value from other properties. Use PAXEL in a
template or [`paxel!{…}` in Rust](data-binding-expressions.md#evaluating-expressions-from-rust)
for formulas. Use `LocalProperty::computed` for a Rust closure with an
explicit dependency list.

For example, the panel can expose its formatted progress label as a property.
Add `pub progress_label: Property<String>` to `Notes` and
`progress_label: Property::default()` to its custom default. Then add this
mount method:

```rust
impl Notes {
    pub fn on_mount(&mut self, _ctx: &NodeContext) {
        let progress = self.progress.local();
        let dependencies = [progress.untyped()];

        self.progress_label.replace_with(LocalProperty::computed(
            move || format!("{:.0}% complete", progress.get() * 100.0),
            &dependencies,
        ));
    }
}
```

Replace the panel's progress text element with:

```pax
<Text x=24px y=116px width={100% - 48px} height=28px
    style={font_size: 16px, fill: rgb(72, 80, 88)}>{self.progress_label}</Text>
```

The initial label reads “25% complete.” Pressing Advance changes the source
property and the label becomes “50% complete.” The bar still reads progress
through its PAXEL formula.

`LocalProperty::computed` takes an evaluator and a dependency list. Include
every input whose changes should trigger recalculation, using `.untyped()` to
combine different property types. Reads inside a Rust evaluator do not register
dependencies automatically.

`replace_with` installs the computation on `progress_label` while preserving its
existing template bindings. For a standalone local value, use the handle returned
by `LocalProperty::computed` directly.

Update a computed value by changing its inputs. Writing to it with `set` leaves
the evaluator in place, so a later input change can overwrite that value.
Keep evaluators free of side effects, and avoid dependency cycles, including
reading the property being computed.

Use `property.published()` to give a consumer a read-only handle to published
results. The returned `Published<T>` can cross threads and provides `get`,
`read`, and `revision` without mutation methods.

## Subscriptions and effects

A subscription runs a callback when reactive dependencies change. Use it for
side effects, such as notifying an application service of a new selection.
Use computed properties or PAXEL for derived values.

### Watch a value

Use `ctx.watch` to react to a change in a `Property<T>` or `LocalProperty<T>`.
Rename `_ctx` to `ctx` in the panel's mount method above and add the following
after the computed label setup.

```rust
ctx.watch(&self.progress, |previous, current| {
    log::info!("Progress moved from {previous:?} to {current}");
});

ctx.watch(&paxel!{self.progress >= 0.5}, |previous, reached: bool| {
    if previous == Some(false) && reached {
        log::info!("Passed halfway");
    }
});
```

The `bool` annotation supplies the result type for the inline expression.
The first scheduled callback receives `(None, current)`, including any
writes before that evaluation. Use it to synchronize initial state.
The second example checks for `Some(false)` so opening the panel already
past halfway stays quiet. Going from 40% to 60% triggers both watches.
Going from 60% to 80% changes only the numeric result.

Each watch keeps its source alive and retains a clone of the last value.
The value type must implement `PartialEq`. Several writes can produce one
observation. A change from 40% to 60% and back to 40% before the next
evaluation can leave both watches quiet. For an action tied to a specific
press or release, use an [event handler](event-handling-rust.md).

### Subscribe to dependencies

Use `ctx.subscribe` when several inputs should trigger one callback, or
when you need to react to invalidation even if a result compares equal.
This version reads the progress itself.

```rust
let progress = self.progress.local();
let dependencies = [progress.untyped()];

ctx.subscribe(&dependencies, move || {
    log::info!("Progress observed: {}", progress.get());
});
```

On the web, append `?pax_log=info` to the running app's URL and reload to see
these messages in the browser console. Informational logs are hidden at the
default logging level.

Pax schedules the callback once for the initial state, then when dependencies
change. Several writes can produce one callback observing the latest value.
Registration itself does not call the callback immediately.

Watches and subscriptions end when their node unmounts.
`ctx.clear_subscriptions()` removes both kinds for that mount. A saved
`NodeContext` cannot register or clear callbacks on a later mount of the
same node. There is no individual cancellation handle.

Callbacks run on the UI thread. Keep them short, move blocking I/O elsewhere,
and avoid effects that continually trigger one another.

<a id="the-property-graph"></a>
## How updates travel

The property graph records which values depend on which inputs. The panel
now contains relationships like these:

```text
progress ----> bar width (PAXEL)
    |
    +--------> progress_label (Rust) ----> text (PAXEL)
```

An input change marks dependent computed values *dirty*, meaning their cached
results may be out of date. Pax recalculates them when they are needed. Until
another input changes, repeated reads reuse the cached result.

Watches and subscriptions observe changes even when no template reads the
value. Keep side effects in these callbacks and computed evaluators pure.

Queued reactive work does not keep a binding alive. If its last owner goes
away before the work starts, Pax skips it. If a running update removes the
component that owns the binding, that update can finish safely.

## Propagation cutoffs

Use `LocalProperty::computed_with_cutoff` when a frequently changing input
produces a mostly stable result and its dependents are expensive to update.
Pax compares each new result with the last accepted value before notifying
those dependents.

A watch checks for equality only at its own callback. A cutoff on a shared
calculation can spare every dependent from updating.

For example, a pointer position might select one bucket for every 20 units:

```rust
let pointer_x = LocalProperty::new(0.0_f64);
let pointer_x_for_bucket = pointer_x.clone();

let bucket = LocalProperty::computed_with_cutoff(
    move || (pointer_x_for_bucket.get() / 20.0).floor() as i64,
    &[pointer_x.untyped()],
    |last_accepted, candidate| last_accepted == candidate,
);
```

Moving from 2 to 3 leaves the bucket at zero. Moving to 21 changes it to one.
The predicate compares the last accepted output with the new candidate:

| Return value | Result |
| --- | --- |
| `true` | Discard the candidate, retain the last accepted value, and stop invalidation at the cutoff. |
| `false` | Accept the candidate and invalidate downstream dependents. |

The first result is always accepted. Later comparisons use the last accepted
value, even after a candidate is discarded. You can use equality or a custom
predicate, such as an approximate comparison.

The cutoff still runs its own calculation. It saves work in its dependents,
so measure before adding one and keep both callbacks inexpensive and free of
side effects.


For the complete method surface and value-type requirements, see
[the properties API](api/pax-runtime-api/properties.md). Continue with
[Events & Rust](event-handling-rust.md) to connect more kinds of actions to
state, [Components & Composition](components-composition.md) to organize
shared state, or [Animation & Motion](animation-motion.md) to change values
over time.
