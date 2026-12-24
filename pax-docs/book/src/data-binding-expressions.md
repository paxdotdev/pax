# PAXEL and reactive values
<!-- summary: Derive interface values from state with PAXEL formulas, units, helpers, and reactive bindings. -->
<!-- tags: paxel, bindings, expressions, reactivity -->

PAXEL is Pax's expression language, written inside `{...}` in templates.
Like spreadsheet formulas, expressions derive values from their inputs.
When Rust updates application state, the interface follows automatically.

<a id="bindings"></a>
## Reactive bindings

Start with a literal, then replace it with a property read:

```pax
<Text>Field notes</Text>
<Text>{self.title}</Text>
```

The second element reads `title` from the component's Rust `Property<T>` field.
Building on the panel from [Templates & UI Structure](template-language.md),
give `Notes` a title and a progress value:

```rust
use pax_kit::*;

pax_kit::runnable! { root: crate::Notes }

#[pax]
#[file("lib.pax")]
pub struct Notes {
    pub title: Property<String>,
    pub progress: Property<f64>,
}

impl Notes {
    pub fn on_mount(&mut self, _ctx: &NodeContext) {
        self.title.set("Field notes".to_string());
        self.progress.set(0.25);
    }
}
```

`on_mount` sets the initial values. In `lib.pax`, one progress value can drive
the slider, label, bar width, and color:

```pax
<Group x=24px y=24px width=320px height=220px>
    <Text x=24px y=24px width={100% - 48px} height=36px
        style={font_size: 24px, fill: rgb(32, 40, 48)}>{self.title}</Text>
    <Slider x=24px y=76px width={100% - 48px} height=24px
        value=bind:progress min=0.0 max=1.0 step=0.25
    />
    <Text x=24px y=116px width={100% - 48px} height=28px
        style={font_size: 16px, fill: rgb(72, 80, 88)}>{"Progress: " + (self.progress * 100) + "%"}</Text>
    <Group x=24px y=160px width={100% - 48px} height=12px>
        <Rectangle width={(self.progress * 100)%} height=100%
            fill={self.progress >= 0.5 ? rgb(55, 120, 90) : rgb(75, 100, 160)}
            corner_radius=6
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

Dragging the slider writes to `progress`. The label reads it to form a string;
the foreground rectangle reads it to choose a percentage width and a color.
At `0.25`, the bar fills a quarter of its container. At `0.5`, it fills half
and turns green.

Pax tracks the properties each formula reads and updates its result when those
inputs change.

### Reading versus writing

An expression such as `text={self.title}` reads state. A supporting control can
also write back through `bind:`:

```pax
<Textbox text=bind:title />
```

Typing updates the `title` property that the heading reads. `bind:` takes a
property name. Use `{...}` for calculated values and [Rust event handlers](event-handling-rust.md)
for updates that need application logic.

On Web, typing takes precedence over older text updates waiting to appear.
When the bound value matches the field, Pax leaves the caret and selection
alone. Your app can still replace the text, for example by clearing
`title` on submission.

In expressions, `self.title` and `title` read the same component property.

## Literals

The receiving property determines the expected type: `Text.text` takes a string,
while `Rectangle.width` takes a size. Pax converts compatible values to that type.

| Kind | Examples |
| --- | --- |
| Number | `24`, `0.25` |
| Boolean | `true`, `false` |
| String | `"Field notes"` |
| Size | `24px`, `50%` |
| Rotation | `15deg`, `0.5rad` |
| Time | `250ms`, `1s`, `5f` |
| Color | `BLUE`, `rgb(32, 40, 48)`, `rgba(32, 40, 48, 128)` |
| List | `[120px, None, 30%]` |
| Contextual object | `{font_size: 16px, fill: BLUE}` |
| Empty option | `None` |

List entries have meanings specific to the property. A Stacker's `sizes` list
describes its cells; a rectangle's `corner_radius` list describes its corners.

### Units in formulas

Combine units with arithmetic:

```pax
<Rectangle width={100% - 48px} />
<Rectangle width={(self.progress * 100)%} />
```

The first width is the parent's width minus 48 pixels. The second turns a
numeric fraction into a percentage. See [Layout & Responsiveness](layout-responsiveness.md)
for how sizes and positions relate to their container.

Write a unit immediately after its number or parenthesized expression:
`24px` and `(self.progress * 100)%`. A space between the value and the unit
breaks that form. `%` means percent; the modulo operator is `%%`.

Time suffixes follow the same pattern: `(100 + self.delay)ms` produces a
duration if `delay` is numeric. [Animation & Motion](animation-motion.md)
covers durations, frame counts, and clocks.

## Choosing values

A ternary selects a value using a boolean condition:

```pax
<Text>{self.progress >= 1.0 ? "Ready" : "In progress"}</Text>
```

The form is `condition ? when_true : when_false`. Pax evaluates only the chosen
branch. Use [conditional content](components-composition.md#conditional-content)
when a condition should add or remove elements.

For optional data, `??` supplies a fallback. If the component declares
`maybe_title: Property<Option<String>>`, its template can use:

```pax
<Text>{self.maybe_title ?? "Untitled"}</Text>
```

`??` unwraps `Some(value)` or evaluates the fallback for `None`. Other values,
including `false`, zero, and an empty string, pass through unchanged. It does
not catch expression errors.

When assigning to an `Option<T>` property, use a compatible value directly or
`None` for the empty case.

## Structured values

Use `.` to read a field and square brackets to read a zero-based list entry.
For a nonempty `Property<Vec<String>>`, `self.items[0]` reads the first string.
The index must be within the list's bounds.

A list can itself be derived. Given `first_size: Property<Size>`, this Stacker
uses it for the first cell and leaves the second flexible:

```pax
<Stacker sizes={[self.first_size, None]}>
    <Text>First cell</Text>
    <Text>Flexible cell</Text>
</Stacker>
```

The outer braces make the list an expression. Use a literal list such as
`[120px, None]` for fixed values.

Contextual objects can hold individual bindings. With
`heading_size: Property<Size>`, a text style can keep its color fixed while
reading the font size:

```pax
<Text style={
    font_size: {self.heading_size}
    fill: rgb(32, 40, 48)
}>Field notes</Text>
```

The outer braces describe the style's fields. The inner braces bind
`font_size` to `self.heading_size`.

### Appearance values

Vector `fill` and `stroke` properties accept a single paint or a list of layers:

```pax
<Rectangle width=240px height=120px fill=[
    Fill {paint: {self.accent}, opacity: 50%},
    @gradient {0%: CYAN, 100%: FUCHSIA}
]/>
```

Layer fields can bind to state, as `paint` does here. Rust bindings such as
`Property<Vec<Stroke>>` also track changes to the layers' nested properties.

These lists must be flat and cannot contain `None`. `@gradient` works in
template lists, but not inside arbitrary PAXEL expressions. An invalid dynamic
list becomes an empty paint stack. See [Paint layers](drawing-styling.md#paint-layers)
for layer fields, defaults, and ordering.

### Loops

A range such as `0..3` includes 0, 1, and 2. Its upper bound is exclusive.
Ranges often provide the source for a template `for`:

```pax
for i in 0..3 {
    <Text y={(i * 24)px}>{"Item " + i}</Text>
}
```

See [Data-driven components](components-composition.md#data-driven-components)
for iteration over data and keyed lists.

## Function calls

`Math::min` and `Math::max` choose between two values. `Math::len` returns a
list's length. Here, `Math::max` gives a numeric `desired_width` an 80-pixel minimum:

```pax
<Rectangle width={(Math::max(80, self.desired_width))px} />
```

Functions use `Type::function(...)` syntax. Enum values use paths too, such as
`StackerDirection::Horizontal`. To expose your own Rust functions, declare helpers.

### A small Rust helper

To give the panel a reusable progress label, add `#[has_helpers]` alongside the
attributes on the existing `Notes` declaration. Then add a separate helper
implementation:

```rust
#[helpers]
impl Notes {
    pub fn progress_label(progress: f64) -> String {
        format!("{:.0}% complete", progress * 100.0)
    }
}
```

Call it with the changing value as an explicit argument:

```pax
<Text>{Notes::progress_label(self.progress)}</Text>
```

Helpers are public associated functions without a `self` receiver. Keep
lifecycle methods such as `on_mount` in a separate, ordinary `impl` block.

Pass changing inputs as arguments so Pax can track their dependencies. Keep
helpers free of side effects; use Rust event handlers for state changes and I/O.

## Built-in globals

Built-in values describe the running app and its environment. They use an `@`
prefix and can appear in expressions, such as `width={(@viewport.width / 2)px}`.

| Value | What it provides |
| --- | --- |
| `@viewport` | Scene width and height in logical pixels; `major`, `minor`, `aspect`, `landscape`, `portrait`, and `square`. |
| `@target` | Boolean platform and operating-system facts, such as `web`, `native`, `macos`, `ios`, `iphone`, and `ipad`. |
| `@gpu`, `@cpu` | Complementary booleans identifying the renderer selected before app mount. |
| `@frames`, `@millis` | Runtime frame count and elapsed time in milliseconds. |
| `@loading` | Startup state inside an experimental [loading scope](components-composition.md#loading-context-components-experimental). Unavailable in ordinary application templates. |
| `@gyro`, `@accel` | Device orientation and acceleration readings, where supplied by the target and permitted by the user. |

Viewport orientation and shape fields also have short aliases, including
`@landscape`, `@portrait`, `@square`, `@major`, `@minor`, and `@aspect`:

```pax
<Group width={@landscape ? 50% : 100%} />
<Rectangle width={(@viewport.width / 2)px} />
```

Viewport dimensions are numbers. Attach a unit to produce a size, or use
parent-relative percentages for nested content.

Each `@target` field also has an alias: `@web` means `@target.web`. The remaining
fields are `android`, `windows`, `linux`, `mobile`, and `desktop`. Facts can
overlap: a browser app on macOS has both `@web` and `@macos` set. These values
describe where the app is running; they do not select a build target.

Use `@gpu` and `@cpu` to customize an appearance for the selected renderer:

```pax
if @gpu {
    <GaussianBlur width=100% height=100% radius=8.0>
        <Ellipse width=120px height=120px fill=CYAN />
    </GaussianBlur>
} else {
    <Ellipse width=120px height=120px fill=CYAN opacity=65% />
}
```

See [CPU effect fallbacks](compositing-effects.md#cpu-effect-fallbacks) for
supported effects and [Rendering backends](how-pax-runs.md#rendering-backends)
for backend selection.

Sensor values expose `x`, `y`, and `z`: orientation in degrees and acceleration
in meters per second squared. Web acceleration includes gravity when available.
On Mobile WebKit, request sensor access by calling
`window.paxRequestDeviceSensorPermissions()` from a JavaScript button handler
in response to a user gesture.


## `@base`

`@base` refers to the earlier value of the same property while Pax resolves
its settings. It lets a later assignment build on what an earlier one supplied:

```pax
<Rectangle class="card" width={@base + 24px} height=80px />

@settings {
    .card {
        width: 240px
    }
}
```

The class supplies 240 pixels and the inline expression adds 24, producing a
width of 264 pixels. If the class width changes, the formula follows it.

`@base` refers to this property's earlier settings layer, not a parent element
or the previous animation frame. See [Imported settings](template-language.md#imported-settings)
for layer order and [relative animation values](animation-motion.md#relative-values-and-property-ownership)
for its use in timelines.

<a id="common-gotchas"></a>
## Operators

Use parentheses to make grouping explicit when mixing operations.

| Purpose | Operators | Example |
| --- | --- | --- |
| Fallback | `??` | `maybe_title ?? "Untitled"` |
| Choice | `? :` | `selected ? BLUE : GRAY` |
| Boolean | `!`, `&&`, `\|\|` | `enabled && !disabled` |
| Equality | `==`, `!=` | `mode != "hidden"` |
| Comparison | `<`, `<=`, `>`, `>=` | `progress >= 0.5` |
| Arithmetic | `+`, `-`, `*`, `/`, `%%`, `^` | `(index + 1) * 24` |
| Range | `..` | `0..count` |
| Access | `.`, `[...]` | `user.name`, `items[0]` |
| Grouping and units | `(...)` with optional suffix | `(width + 12)px` |

`+` also joins strings and displayable values, as in the panel's progress
label. `^` is exponentiation. The unit suffixes are `px`, `%`, `deg`, `rad`,
`ms`, `s`, and `f`.

### Raw string literals

Raw strings such as `r"literal \n"` and `r#"a "quote" and <markup>"#` preserve
their contents exactly. See [raw strings](template-language.md#exact-text-with-raw-strings)
for delimiters and multiline examples.

## Shape value reference

See [Drawing & Styling](drawing-styling.md) for structured drawing values.

### Corner radii

See [Corner radii](drawing-styling.md#corner-radii) for the one-to-four-value
list, its per-corner mapping, and the named-object longhand.

### Gradients

See [Gradients](drawing-styling.md#gradients) for `@gradient` stops, `[x, y]`
points, alpha, linear defaults, and current radial/backend limits.

### Timeline-relative values

See [Relative values and property ownership](animation-motion.md#relative-values-and-property-ownership)
for using `@base` in timeline keyframes, setting a base layout value, and
understanding when an inline assignment overrides an ordinary timeline track.

## Evaluating expressions from Rust

In a mount handler, `paxel!{…}` turns a PAXEL formula into a reactive
`LocalProperty<T>`. For example, the Field notes panel can tell when the
reader reaches the halfway point.

```rust
let halfway: LocalProperty<bool> = paxel!{self.progress >= 0.5};
```

The macro is available through `use pax_kit::*`. It parses the formula at
compile time and captures the property handles it reads. Pax evaluates the
formula lazily and converts the result to the requested type as it does for
a template binding. Keep the handle, install it with `replace_with`, or
[watch its value](state-properties.md#watch-a-value) to keep it live.

Write `self.progress` for a component field. A bare name refers to a Rust
variable holding a `Property` or `LocalProperty`. For example, a threshold
can itself be a property.

```rust
let threshold = LocalProperty::new(0.5_f64);
let reached: LocalProperty<bool> = paxel!{self.progress >= threshold};
```

Rust tokenizes the macro body first. Use Rust identifiers for inputs and
double quotes for strings. Use distinct names for local inputs and fields
in the same formula.
The inputs must convert to Pax values and the result must support Pax
coercion. Syntax and missing property names are checked when Rust compiles.
As in a template, a failed conversion at runtime logs a warning and uses
the target type's default value.

Template globals such as `@viewport`, repeat variables and `@base` have
no implicit scope here. Pass a property handle from Rust when needed.
Editing the macro requires a Rust rebuild. If the interface already binds
the result to a field, watch that field directly.

### Evaluate a snapshot

Use `pax-language` to evaluate a formula against a map of values without
running a Pax app. This requires the crate's default `parser` feature:

```rust
use pax_language::interpreter::compute_paxel;
use pax_runtime_api::{Functions, Numeric, PaxValue};
use std::{collections::HashMap, rc::Rc};

Functions::register_all_functions();
let values = HashMap::from([("count".to_string(), PaxValue::Numeric(Numeric::I64(3)))]);
let result = compute_paxel("count * 2", Rc::new(values)).unwrap();
assert_eq!(result, PaxValue::Numeric(Numeric::I64(6)));
```

This evaluates a snapshot of the supplied values. For reactive calculations
in application code, see [State & Properties](state-properties.md).

## Read more

[State & Properties](state-properties.md) is the next step for the Rust side
of reactivity. [Events & Rust](event-handling-rust.md) connects user actions
to state changes. For a larger template, continue with
[Components & Composition](components-composition.md), including conditional
content, lists, and keyed identity.
