<a id="components--composition"></a>

# Components and Composition
<!-- summary: Build reusable components, compose caller-provided content, preserve identity, and share state. -->
<!-- tags: components, composition, control-flow, slots, stores -->

A component gives a reusable view a name and an interface: the values it
accepts, the actions it offers, and the content its caller supplies.

This chapter turns the Field notes panel from [State & Properties](state-properties.md)
and [Events & Rust](event-handling-rust.md) into a reusable card, then adds
conditional views, lists, slots, and shared state.

To display an independently built macOS application inside a component, use
`<InlineFrame session="project" />` with a session registered by the launcher.
See [Host a macOS development session](targets-build-deploy.md#host-a-macos-development-session).

## Make a reusable component

Create `src/note_card.rs` and `src/note_card.pax` beside your application's
`lib.rs` and `lib.pax`:

```text
src/
├── lib.rs          Notes: application state and actions
├── lib.pax         places cards and supplies their inputs
├── note_card.rs    NoteCard: its public properties and defaults
└── note_card.pax   the card's internal interface
```

In `src/note_card.rs`, declare the card's inputs:

```rust
use pax_kit::*;

#[pax]
#[file("note_card.pax")]
#[custom(Default)]
pub struct NoteCard {
    pub title: Property<String>,
    pub progress: Property<f64>,
}

impl Default for NoteCard {
    fn default() -> Self {
        Self {
            title: Property::new("Untitled note".to_string()),
            progress: Property::new(0.0),
        }
    }
}
```

Public properties form the card's interface. Defaults apply when the caller omits an input, and each card gets its
own initial properties.

Give `src/note_card.pax` the display portion of the panel:

```pax
<Text x=24px y=24px width={100% - 48px} height=36px
    style={font_size: 24px, fill: rgb(32, 40, 48)}>{self.title}</Text>
<Text x=24px y=72px width={100% - 48px} height=28px
    style={font_size: 16px, fill: rgb(72, 80, 88)}>{"Progress: " + (self.progress * 100) + "%"}</Text>
<Group x=24px y=116px width={100% - 48px} height=12px>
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
```

The card fills the area supplied by its caller. Its background stays last so
the text and bar render in front. See [Layout & Responsiveness](layout-responsiveness.md)
for sizing and containers.

### Receiving text content

A component or primitive can designate one named `Property<String>` field as
its scalar content receiver. The field keeps its normal Rust and attribute API:

```rust
#[pax]
#[file("notice.pax")]
pub struct Notice {
    #[pax(content)]
    pub message: Property<String>,
}
```

In `notice.pax`, display it with
`<Text width=100% height=100%>{self.message}</Text>`. A caller can then write
`<Notice width=320px height=40px>Changes saved.</Notice>` or
`<Notice width=320px height=40px>{self.status}</Notice>`.

Without `#[pax(content)]`, a component accepts structural children but rejects
scalar bodies. The receiver must be a single `Property<String>` field on a
component or primitive, and cannot also use `#[pax(rust)]`.

A component can support both text content and slots. See
[Text bodies](template-language.md#text-bodies) for whitespace and raw strings.

### Use the card

Here is a complete `src/lib.rs` for the two-card example:

```rust
use pax_kit::*;

pub mod note_card;
pub use note_card::NoteCard;

pax_kit::runnable! { root: crate::Notes }

#[pax]
#[file("lib.pax")]
#[custom(Default)]
pub struct Notes {
    pub title: Property<String>,
    pub progress: Property<f64>,
}

impl Default for Notes {
    fn default() -> Self {
        Self {
            title: Property::new("Field notes".to_string()),
            progress: Property::new(0.25),
        }
    }
}

impl Notes {
    pub fn advance(&mut self, _ctx: &NodeContext, _event: Event<ButtonClick>) {
        self.progress.set((self.progress.get() + 0.25).min(1.0));
    }
}
```

`pub mod` includes the Rust module, and `pub use` exposes `NoteCard` at the crate
root. `#[file(...)]` associates its template.

Template paths are looked up from the package root, with a `src/` fallback.
If you move the pair into a deeper directory, update that path explicitly,
for example `#[file("src/cards/note_card.pax")]`, along with the Rust module
wiring. The path is not relative to the Rust file containing the attribute.

In `src/lib.pax`, place two cards and an application-level button:

```pax
<Button x=24px y=24px width=160px height=28px @button_click=self.advance>Advance</Button>
<NoteCard x=24px y=72px width=320px height=160px
    title={self.title} progress={self.progress}
/>
<NoteCard x=24px y=248px width=320px height=160px
    title="Sketchbook" progress=0.75
/>
```

Advance changes the first card's progress; the second stays at 75 percent.
Remove the second card's title and progress attributes to try its defaults:
“Untitled note” and zero progress.

Rebuild and restart after adding Rust files. Subsequent template edits use
[hot reload](developer-workflow.md#hot-reloading).

<a id="select-a-cartridge-root"></a>

### Declare a runnable UI

`runnable!` selects a root component and an optional initializer. The same
component can also be used as a child in another application.
`src/main.rs` remains the native process entry.

For a nested layout, put this in `src/lib.rs`:

```rust
pub mod ui;
pax_kit::runnable! { root: crate::ui::App, init: crate::ui::init }
```

Put the component and initializer in `src/ui/mod.rs`:

```rust
use pax_kit::*;

#[pax]
#[file("src/ui/app.pax")]
pub struct App { pub title: Property<String> }

pub fn init(_: &InitContext) -> AppResult<App> {
    Ok(App { title: Property::new("My application".into()) })
}
```

`src/ui/app.pax` can contain `<Text text={title} width=100% height=100%/>`.
Use ordinary Rust module paths and public re-exports to make components
available. Reusable libraries must expose the component and value types their
templates use, including types from dependencies.

Without `init:`, Pax constructs the root with Rust `Default` and applies its
declared property defaults. An initializer accepts `&InitContext` and returns
`AppResult<App>`. Its return value supplies the complete root. When the same
component appears as a child, it inherits its ordinary declarations. See
[default precedence](state-properties.md#precedence-and-reset) and
[application setup](application-lifecycle-async.md#application-setup).

With several runnable roots, select one through `InitOptions::entry`, such as
`Some("crate::ui::App".into())`, or the browser's `entry` mount option. One active
native mount is supported at a time. See [Entry and mounting](targets-build-deploy.md#entry-and-mounting).

Keep component and runnable declarations in ordinary Rust modules. Cargo
features and `cfg` control which definitions are included; arbitrary macros
that generate these declarations are not supported.

You can keep `runnable!` on a component library you also use as a Web
application. Pax exports Web startup functions only for the selected UI
library. Each runnable can declare its own loading screen. The browser's
`entry` option selects among roots in that library.

To exclude application-only modules and dependencies from an embedded build,
put them behind a Cargo feature. The host can then use
`default-features = false` to include only the shared components. Check the
resolved feature graph because other dependencies can enable those features.

### Use a separate UI package

In a Cargo workspace, a host package can own `src/main.rs` while a sibling UI
package owns the library, declaration, initializer, templates, and assets.
Both packages must be workspace members. Add this to the **host** `Cargo.toml`:

```toml
[dependencies]
my-ui = { path = "../my-ui", default-features = false }

[package.metadata.pax.cartridge]
package = "my-ui"
lib = "my_ui"
```

`package` is the UI's Cargo package name. Optional `lib` checks its library
target name. Without this metadata, Pax uses the host's own library. The UI
library needs `crate-type = ["rlib", "cdylib"]` and its Pax dependencies; the
host needs a direct dependency on it and a
[native launcher](targets-build-deploy.md#entry-and-mounting) for native targets.

Run from the host, or use `pax-cli run --path path/to/host --target web`.
Platform metadata, web `public/`, and generated `.pax/` output belong to the
host. Templates and `assets/` resolve from the UI package. Referenced component
packages contribute assets too; use distinct asset paths for differing files.

Debug sessions watch the host, UI package, and referenced templates and assets.
Rust changes require rebuilding and restarting. See the
[cartridge-layouts fixture](https://github.com/paxdotdev/pax/tree/main/tests/src/cartridge-layouts)
for a complete workspace.

## Inputs and state ownership

In `lib.pax`, `{self.title}` reads `Notes.title`; in `note_card.pax`, it reads
that card's `NoteCard.title`. The invocation connects the two scopes.
Caller-supplied inputs replace the child's defaults, so avoid overwriting
them unconditionally in a mount handler.

`progress={self.progress}` derives the child's input from the parent.
Writing that input from the child does not update the parent. When the parent
owns progress, its actions should update the source property.

For a component designed to edit a shared value, `bind:` explicitly connects
the same property handle at both ends:

```pax
<NoteCard x=24px y=72px width=320px height=160px
    title={self.title} progress=bind:progress
/>
```

A card handler that calls `self.progress.set(...)` can now update
`Notes.progress` too. Both properties must have compatible types, and `bind:`
takes a property identifier rather than a formula. See
[Bindings](data-binding-expressions.md#bindings) and
[Property handles](state-properties.md#property-handles).

For example, ExampleHost's source tabs edit its `selected_source` property.
Separate hosts keep independent selections. Bind them to the same parent
property when their selections should stay synchronized. Choosing a different
source resets its scroll position; changing theme or reselecting the current
tab preserves it.

The title takes one tab width. Scroll the strip horizontally to reach more files.
When you select a file, the strip shows the full title too if both fit.
Hover over a clipped label or tap it to read through to the end. Move the
pointer away or tap again to return to the start. The file icon uses
`ExampleSource.language` (`pax`, `rust` or `rs`, otherwise a document).

The drawer and expanded viewer show selectable code in 14px monospace.
Long lines scroll horizontally rather than wrapping.

Set `drawer_width=50%` for an even split, or use a pixel width (430px by default).
Dragging the divider saves a pixel width for that mounted host. The layout
keeps at least 280px for code and 320px for the preview; below 600px, the inline
drawer replaces the preview. The preview retains its layout width while the
drawer opens, then reserves the drawer's width after the animation. Closing
restores its full width immediately. Dragging the settled divider resizes it live.
The drawer's moving overflow does not contribute to the host's measured extent.

`source_light_mode` selects Solarized Light or Dark for the code pane.
`chrome_light_mode` themes the surrounding drawer, tabs, and handle separately.
Each host keeps its theme while mounted. To share an app-wide theme, hide the
local toggle and bind the palette to a parent property:

```pax
<ThemeToggle width=72px height=44px light_mode=bind:self.light_mode
    chrome_light_mode={self.light_mode}/>
<ExampleHost title="My example" sources={self.sources} show_theme_toggle=false
    source_light_mode={self.light_mode} chrome_light_mode={self.light_mode}>
    <MyExample />
</ExampleHost>
```

Place the toggle in navigation and the host in the content layout. The toggle's
optional `label` supplies its accessible action name. These palette properties
also work on a separately mounted `ExampleSourceViewer`; sharing a theme does
not couple selected tabs or open state.

For a lit source-tab outline, set `source_tab_rim=true` with `pax-kit/shaders`
and the GPU renderer. Customize its face with `source_tab_fill`. Add
`source_tab_pool_density={Some(1.7)}` for water or
`source_tab_cloud_density={Some(3.4)}` for clouds. Either surface works with
`source_tab_rim=false` when you want the texture without a lit outline. Keep text outside the effect.
[ButtonRim](api/pax-std/reference/button_rim.md) provides the same effect for
other controls, including amplitude, surface-only, and shared phase controls.
See [CloudGlass](shaders-gpu-effects.md#cloudglass) for the cloud surface.
CPU rendering retains the face paint without its lighting.

For a tinted [Liquid Glass](compositing-effects.md#apple-liquid-glass) tab,
set `source_tab_glass_tint=rgba(246,250,255,248)` on `ExampleHost`,
`ExampleSourceViewer` or `ExampleSourceToggle`. With `pax-kit/shaders` and a
GPU renderer, the clear glass replaces the rim and textures. Supply
`source_tab_fill` to paint a backing under the lens, or leave it unset
to let the preview show through.
The pointed edge clips the lens. On Web it samples earlier artwork on the
same canvas. The native button keeps its label and keyboard behavior.
The glass tab chooses black or white lettering for contrast with its tint,
independently of the drawer theme. Check translucent tints over the lightest
and darkest parts of your preview. CPU and shader-free builds use the
painted tab. Omit the tint to keep the existing tab style.

To show source full-screen, place `ExampleSourceViewer` above and outside the
page's Scroller. On the web its solid code background moves with the native
text so the page underneath stays covered as the viewer slides into place.
Disable the host's inline drawer and bind both views to the
same open, selection, and theme properties:

```pax
<Group width=100% height=100%>
    if self.source_open {
        <ExampleSourceViewer width=100% height=100% title="My example"
            sources={self.sources} open=bind:self.source_open
            selected_source=bind:self.source_index source_light_mode=bind:self.source_light/>
    }
    <Scroller width=100% height=100% autosize=true>
        <ExampleHost width=100% height=400px title="My example" sources={self.sources}
            inline_source_viewer=false drawer_open=bind:self.source_open
            selected_source=bind:self.source_index source_light_mode=bind:self.source_light>
            <Text width=100% height=40px>Your example goes here.</Text>
        </ExampleHost>
    </Scroller>
</Group>
```

The owner declares `sources: Property<Vec<ExampleSource>>`,
`source_open: Property<bool>`, `source_index: Property<usize>`, and
`source_light: Property<bool>`. Initialize `source_light` to `true` for the
light theme. The viewer blocks pointer input behind it but does not trap
keyboard focus. Keep fixed navigation below it or hide it while source is open.
See the [ExampleHost reference](api/pax-std/reference/example_host.md) for its
presentation options.

To offer both a drawer and a full-screen reader, keep the inline drawer
enabled and replace `inline_source_viewer=false drawer_open=bind:self.source_open`
in the example above with `show_expand=true expanded=bind:self.source_open`.
The fixed expand button sets `expanded`; the parent still mounts the viewer
above the Scroller. Closing that viewer leaves the drawer open. The button
is hidden when the inline drawer already fills the host below 600px.

State used only inside one card can stay there. Shared state usually belongs
in the cards' common owner. A [named action](#component-actions) lets that owner
decide how the state should change.

<a id="control-flow-and-identity"></a>
## Data-driven components

A component invocation can be part of a conditional branch or a repeated
group. The template describes which instances should exist for the current
state; Rust changes that state in response to actions.

### Conditional content

For example, replace the first card with a completion message once progress
reaches one:

```pax
<Group x=24px y=72px width=320px height=160px>
    if self.progress < 1.0 {
        <NoteCard width=100% height=100%
            title={self.title} progress={self.progress}
        />
    } else {
        <Text width=100% height=100%
            style={font_size: 20px, fill: rgb(55, 120, 90)}>Ready for the next idea.</Text>
    }
</Group>
```

Conditions use PAXEL directly after `if`; the braces enclose template
content. An `else if` chain can choose among several states, and `else` is
optional. Pax uses the first true branch, or the final `else` when present.
Each branch can contain several elements.

While the condition stays true, the same card remains mounted and its
bindings continue updating.

Changing branches removes the old content and mounts the new content. Local
state belongs to those component instances: if a card is removed and later
created again, its local state starts again. Keep state that must survive
that change in `Notes` or another longer-lived owner. Exit transitions can
retain departing content temporarily, and rapid re-entry can reuse it; see
[Animation and Motion](animation-motion.md) for that lifecycle.

A structural `if` controls which elements exist. A conditional inside
[`@settings`](template-language.md#conditional-settings) changes settings on
existing elements. Choose according to whether the interface needs different
content or different styling.

### Preparing a subtree with Deferred

Put `Deferred` inside an `if` when opening a panel would otherwise build a
large tree in one turn. Keep controls that should respond immediately outside
the group. For example, a component with an `expanded: Property<bool>` and a
`details: Property<String>` can keep the next row in place while text wraps.

```pax
<Stacker width=320px autosize=true gutter=8px>
    <Text height=32px>Summary</Text>
    if self.expanded {
        <Deferred width=100% autosize=true>
            <Text width=100% wrap=true>{self.details}</Text>
        </Deferred>
    }
    <Text height=32px>Next section</Text>
</Stacker>
```

Pax can spread the first expansion, mounting and measurement over several
frames. A small group may appear in the same frame. The rest of the interface
continues to accept input. The group contributes no drawing, clip or hit surface
of its own. Use a `Frame` for clipping, or an `EventBlocker` outside the group
if an open panel should already cover the controls beneath it.

Closing before the group appears cancels its pending work. Each new instance
gets its own preparation. After the group appears, changes inside it use
ordinary reactive and conditional behavior. To defer each replacement, put
the boundary **inside** the changing branch.

To show progress, put a `LoaderBasic`, `LoaderPax` or custom `Loader` directly
inside `Deferred`. Omit it for a silent mount. Give the panel a size if the indicator
needs space before the content has been measured.

```pax
if self.expanded {
    <Deferred width=100% height=240px preflight=120ms split=true>
        <LoaderBasic background={rgb(16,76,81)}/>
        <Chart/>
    </Deferred>
}
```

Here `split=true` also [loads the chart code on demand](#loading-code-on-demand)
in a Web release. Leave it off to prepare the same panel from code already
in the application.

`preflight` gives nearby content up to the specified time after the visible
layout is ready. Pax reads this allowance once when preparation begins.
It defaults to zero. If there is no useful nearby work, the panel can appear
immediately. The allowance works with or without an indicator and uses the
existing frame budget. Work required by a resize or the current viewport
must still finish. Like a Rust handler, an individual mount step can
run past the deadline. Prefer wall-clock units such as `120ms` or `0.2s`.
Frame units use the nominal 60 Hz conversion.

Content outside the viewport can finish later if the visible layout does
not need its size. Pax gives newly visible items priority as you scroll.
A large jump can still reach a row before it is ready. Pax continues building
the rest even if you never scroll to it. For a large collection, limit how
many items you create at once.

On the web, visible `Text` and `NativeImage` elements can load while hidden.
Pax waits for the text to be ready and for the browser to finish each image
request, including failed requests. Native hosts measure text before showing
the group, but images can arrive later. If a screen needs a particular asset
or a successful request before it can appear, use an `if` to select it when
that data is ready.

Give a live counter or clock an explicit width and height. Once a plain
text label is ready, its next value can appear with the group. If the
content needs intrinsic measurement, changing it every frame can keep
invalidating the measurement before the group appears.

Preparation runs on the UI thread. A single expensive handler can still
stall a frame. Use [asynchronous work](application-lifecycle-async.md#asynchronous-work)
for data loading. See [Autosize](layout-responsiveness.md#autosize) for
placement and [Component lifecycle](event-handling-rust.md#component-lifecycle)
for setup and cancellation.

### Ranges and collections

Use `for` to repeat template content. A range is useful for a fixed set of
decorative elements or positions:

```pax
for i in 0..3 {
    <Text x=24px y={(24 + i * 32)px} width=240px height=28px>{"Position " + i}</Text>
}
```

This produces positions 0, 1, and 2. The upper bound is excluded. A loop
receives each value as its item. With `for (item, i) in ...`, the second
binding is its current zero-based index. Bindings are available inside that
loop's body; nested loops can give their own items and indices distinct names.

For application data, add a small record to `lib.rs`:

```rust
#[pax]
pub struct NoteEntry {
    pub id: usize,
    pub title: String,
}
```

Add `pub entries: Property<Vec<NoteEntry>>` to `Notes`. In its existing
`Default` implementation, initialize that field with:

```rust
entries: Property::new(vec![
    NoteEntry { id: 10, title: "Field notes".to_string() },
    NoteEntry { id: 20, title: "Sketchbook".to_string() },
    NoteEntry { id: 30, title: "References".to_string() },
]),
```

The outer property publishes collection changes. Use `set` or `update` as
shown in [Collections and value snapshots](state-properties.md#collections-and-value-snapshots).
Replacing the collection updates the item bindings whose values changed.

### Keyed lists

Replace the two individual cards with a list:

```pax
<Group x=24px y=72px width=320px height=528px>
    for (entry, i) in self.entries key entry.id {
        <NoteCard y={(i * 176)px} width=100% height=160px
            title={entry.title}
        />
    }
</Group>
```

Here `i` determines position, while `entry.id` determines identity. If the
entries change from `[10, 20, 30]` to `[30, 10, 20]`, Pax reuses the existing
component groups in their new order. Local state, such as a card's expanded
view or an in-progress edit, follows the entry with the same key. New keys
mount new groups; removed keys leave the active list and can play exit
transitions. A loop body may contain several elements, which share that
iteration's identity.

Choose a string or integer key that is stable for the item's lifetime and
unique within that loop. The current index is generally a poor key for a
list that can be reordered. Duplicate or unsupported key values cause a
runtime warning and positional fallback, so check the data instead of relying
on that fallback to preserve state.

An unkeyed loop reuses positions. It is useful for fixed grids and repeated
decoration; for mutable application lists, use an item identifier. Keys govern
reuse within their own loop, not identity across unrelated loops or branches.
Layout remains a separate choice: this example uses explicit row positions;
[Stacker](layout-responsiveness.md) and [Scroller](scrolling-viewports.md) can
arrange or reveal a larger collection.

[Transition Grid](animation-motion.md#try-it-transition-grid) demonstrates
insertion, removal, and reordering with animated child components.

## Slots

Slots place caller-provided content inside a component's template. A card
frame, for example, can reserve a header and a body while letting its caller
supply text, controls, or other components.

Add a component declaration to `lib.rs`:

```rust
#[pax]
#[file("note_frame.pax")]
pub struct NoteFrame {}
```

In `src/note_frame.pax`, use one explicit slot and a remainder slot:

```pax
<Group x=24px y=24px width={100% - 48px} height=32px>
    slot(0)
</Group>
<Group x=24px y=72px width={100% - 48px} height={100% - 96px}>
    slot()
</Group>
<Rectangle width=100% height=100%
    fill=rgb(246, 241, 230) corner_radius=12
/>
```

Use it from `lib.pax` with content between its opening and closing tags:

```pax
<NoteFrame x=24px y=72px width=320px height=220px>
    <Text width=100% height=100%
        style={font_size: 24px, fill: rgb(32, 40, 48)}>{self.title}</Text>
    <Text width=100% height=32px
        style={font_size: 16px, fill: rgb(72, 80, 88)}>Make room for the next idea.</Text>
    <Button y=48px width=100% height=36px
        @button_click=self.advance>Advance</Button>
</NoteFrame>
```

`slot(0)` projects the first child into the header area. `slot()` projects all
children not consumed by an earlier active slot site in this component; here
the body Group receives the second Text and the Button. The caller positions
those body elements within the area the frame supplies. The slot syntax is
positional, with zero-based indices. These children remain authored in
`Notes`: their `self.title` and `self.advance` still refer to `Notes`, even
though the frame supplies their layout containers.

A component can forward its slots through another component. For example,
placing `slot(0)` inside a `Scroller` keeps that slot associated with the
component that authored it. The Scroller forwards its received children in
order through one `slot()` inside its scrolling host. Inserting or removing an
earlier sibling keeps a surviving child mounted as long as it retains its
identity. Each component resolves its own slot indices.

Slots project the existing child content. They do not make a new independent
copy at each insertion site. An explicit index that is out of range or already
consumed renders empty and produces a warning. An empty remainder slot is
valid and silent. When a caller supplies no content, the runtime can omit a
top-level remainder slot. Supplying an `if` or `for` keeps that slot available
as its content changes. Put fixed slot sites before the remainder site; an earlier
`slot()` can consume everything before a later explicit site gets a chance.

Consumption follows the active slot sites in template-tree order. Conditional
sites or a changing slot index can change which children reach the remainder.
Likewise, `if` and `for` in caller content can change the currently available
projected children. Wrap several elements in one Group when they should be
supplied together as one child. The
[`slot-projection-resolver` example](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/slot-projection-resolver)
explores these dynamic cases.

For custom container implementations, `NodeContext::received_children`
provides the supplied content independently of private template structure.
See [Primitives](primitives.md) for runtime-level authoring.

## Component actions

A reusable component can report an action such as “advance” while its caller
decides how to respond. The [custom-event example](event-handling-rust.md#dispatch-custom-events)
builds an `AdvanceButton` that dispatches `advance` to Notes.

Custom events carry a name only. Pass associated data through properties or
shared state, and make required bindings part of the component's interface.

## Shared state farther down the tree

A store shares state throughout a subtree without passing it through every
intermediate component. Its provider owns the registration for its mounted
lifetime.

### Provide and borrow a store

Define a type that names the store's purpose in `lib.rs`, alongside `Notes`.
`Store`, `Property`, and `NodeContext` are available through `use pax_kit::*;`:

```rust
pub struct NotesStore {
    pub progress: Property<f64>,
}

impl Store for NotesStore {}

impl Notes {
    pub fn on_mount(&mut self, ctx: &NodeContext) {
        ctx.provide_store(NotesStore {
            progress: self.progress.clone(),
        })
        .expect("Notes is mounting");
    }
}
```

If `Notes` already has `on_mount`, add this registration to that method.
Cloning the property shares the owner's handle. The store is ordinary Rust
data; it does not need `#[pax]` or expose every field on `Notes`.

A descendant can borrow the store to obtain that handle. Add this component
to `lib.rs`:

```rust
#[pax]
#[inlined(
    <Button label="Reset progress" @button_click=self.reset />
)]
pub struct ResetProgress {}

impl ResetProgress {
    pub fn reset(&mut self, ctx: &NodeContext, _event: Event<ButtonClick>) {
        let progress = ctx
            .with_store(|store: &mut NotesStore| store.progress.clone())
            .expect("ResetProgress needs a NotesStore provider");
        progress.set(0.0);
    }
}
```

Place two instances in the `Notes` template, wherever the layout has room:

```pax
<Group width=360px height=36px>
    <ResetProgress width=172px height=36px />
    <ResetProgress x=188px width=172px height=36px />
</Group>
```

Both buttons share the same progress handle and reset the owner's label and
bar. Intermediate components need no forwarding code.

Keep `with_store` closures short: they exclusively borrow the store. Clone the
property inside the closure, then read or write it after the borrow ends.
To display store state, connect that handle to a component field with a
[computed property](state-properties.md#computed-properties). Stores are accessed
from Rust; plain fields in a store do not become reactive automatically.

### Types, sharing, and shadowing

The Rust type is the lookup key. Here, the `&mut NotesStore` annotation
selects the store.

Lookup starts at the context's node and walks its logical ancestors. The
nearest provider of the requested type wins. It never searches siblings or
children. That gives these composition rules:

| Arrangement | Result |
| --- | --- |
| Two consumers below one Notes provider | Both share its progress handle. |
| Two sibling Notes providers | Each owns its own store; their descendants remain independent. |
| A Notes provider nested inside another | The inner provider shadows `NotesStore` for its subtree. The outer state is unchanged. |
| An ancestor provides a different store type | It remains available through the inner provider. |

For example, each editor panel can provide its own selection store while
still finding an application-wide theme store above it.

Use distinct structs or newtypes when two roles need separate stores with
the same payload. A Rust `type` alias does not create a different lookup key:

```rust
pub struct PrimaryProgress(pub Property<f64>);
pub struct ComparisonProgress(pub Property<f64>);
impl Store for PrimaryProgress {}
impl Store for ComparisonProgress {}
```

Providing the same type again on the same owner replaces the entry for future
lookups. Existing handles still refer to their original state. Prefer providing
once at mount and updating properties inside that stable store.

### Context and projected children

Registration belongs to the exact node identified by `ctx`. Register in the
component's own mount handler to make that component the owner. In an inline
handler on a descendant Button, Rust `self` can be the containing component
while `ctx` identifies the Button; publishing there would make the Button
the owner. See [binding scope](event-handling-rust.md#choose-the-bindings-scope).

A provider is visible to both its private template descendants and content
supplied by its caller. For example, in `<Table><Row /></Table>`, Row can
find Table's store while expressions and inline handlers on that invocation
retain the caller's scope. A private wrapper around Table's `slot()` does not become
a provider ancestor of that Row. Forwarding slots or moving their rendered
position also leaves provider ancestry unchanged. To expose state from a
private implementation component, the receiving component must publish the
intended interface itself.

### Lifetime and lookup errors

In a [keyed list](#keyed-lists), reordering preserves the item's provider and
state. Final unmount clears the registration; a later mount starts fresh.
Exit transitions retain providers until final unmount, and unmount handlers
can still access them.

A cloned property handle can outlive its provider but does not connect to a
new instance. Own state that must survive a view in a longer-lived component
or application persistence.

Template hot reload preserves stores on reused providers with stable property
handles. Changing a `bind:` target remounts the affected provider subtree so
consumers receive the new handles. Recreated regions and application restarts
start fresh.

Both APIs return `Result`; [`StoreError`](api/pax-runtime-api/store.md#storeerror)
distinguishes these failures:

| Error | Meaning |
| --- | --- |
| `Missing { type_name }` | No provider of the requested type exists here or above. |
| `ExpiredScope` | The context is not mounted, its mount ended, or its provider ancestry expired. |
| `BorrowConflict { type_name }` | The chosen provider is already borrowed by a `with_store` closure. |

An expired scope or borrow conflict does not fall back to an outer provider.
The reset example uses `expect` because its provider is required. A component
that also works independently should handle `Missing` explicitly.

See the [store-ownership example](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/store-ownership)
for sharing, shadowing, and lifetime behavior, or the
[`NodeContext` reference](api/internal/pax-runtime/api.md#nodecontext) for method
signatures. Application-wide dependencies can be created in the
[root initializer](application-lifecycle-async.md#application-setup) and shared through
inputs or stores.

<a id="authoring-primitives"></a>
<a id="declare-and-connect-a-runtime-node"></a>
<a id="implement-behavior-at-the-right-level"></a>
<a id="native-integration-and-engine-changes"></a>
<a id="source-examples-to-study"></a>

For an advanced alternative that implements an element directly through the
Rust runtime, read [Primitives](primitives.md). That chapter covers when to
use a primitive, how to author one, and its rendering and lifecycle responsibilities.

<a id="loading-context-components-experimental"></a>

## Loading Screens

### Loading a panel or route

A [Deferred panel](#preparing-a-subtree-with-deferred) or an ordinary
[Route](routing.md) can show an indicator while its content prepares. Use
`LoaderPax` for the Pax logo on black, `LoaderBasic` for the same bar centered
without the logo, or compose any Pax children. Both built-ins fill the bar
and fade out over 250 ms. The basic background defaults to black. For a
picture or gradient put a sibling below the transparent bar.

```pax
<Deferred width=100% height=320px>
    <Loader>
        <LoaderBasic background=TRANSPARENT/>
        <Rectangle width=100% height=100% _raycastable=false corner_radius=10
            fill=@gradient {
                linear: { start: [0%, 0%] end: [100%, 100%] }
                0%: rgb(9, 55, 73)
                64%: rgb(13, 117, 127)
                100%: rgb(232, 116, 66)
            }/>
    </Loader>
    <Editor/>
</Deferred>
```

Choose one indicator per boundary. Use a direct built-in for a single bar
or put conditions, artwork and custom components inside `Loader`. A
[Router default](routing.md#preparing-a-destination) can cover many routes.
Pax mounts the indicator separately within the owner's bounds. Its children
never count toward projected content or intrinsic size.

Controls in the loader and elsewhere on the page can accept input. The new
content waits for the loader's exit before accepting input, even when its
`@in` runs alongside the loader's `@out`. During a route change the outgoing
screen also stops accepting input. A fast mount may show the indicator only
briefly. There is no minimum duration.

Keep this subtree inexpensive. It shares the UI thread with the page.
The nearest [loading scope](#reading-loader-progress) supplies progress to
every descendant, including separately authored components.

### Loading code on demand

Add `split=true` to a `Deferred` or an ordinary `Route` to postpone downloading
code until its content is needed. A [Router](routing.md#preparing-a-destination)
can set the default for its routes. Write the boolean literal directly on
the tag. The default is `false`. To decide *when* a panel loads, put it
inside an `if`.

```pax
if self.editing {
    <Deferred width=100% height=320px split=true>
        <LoaderBasic/>
        <Editor document=bind:self.document/>
    </Deferred>
}
```

The owner, indicator and bindings stay available. The first opening loads
the editor and any missing shared modules. Closing cancels the pending
presentation. A transfer needed by another open panel can continue. Opening
again reuses installed code and mounts a fresh editor.

A split panel owns its indicator and retry control even inside a page
that is still preparing. The page can appear before the panel. An
autosized panel updates the surrounding layout as its content arrives.

Splitting works at component boundaries. Put the editor's implementation
in `Editor`. Code also used by an eager component stays available up front.
If all the needed components are already present, Pax can omit the download.
Shared code can ship in a module used by several destinations. File counts
and names can change between builds. Splitting can reduce the first download
while increasing total bytes and requests across a visit. Measure the pages
your visitors open. Images, fonts and requests from your own handlers retain
their usual loading behavior.

A successful load is silent if you omit the indicator or specify `<Loader/>`.
A failed transfer shows a small error with **Retry** inside the boundary.
In a panel smaller than 184 by 68 logical pixels, the button appears
on its own. Leave room for the button, normally 100 by 30 pixels.
A custom indicator owns its error state and
can [offer retry](#reading-loader-progress) when `@loader.can_retry` is true.
A failed installation into shared Wasm memory requires a fresh runtime.

On-demand code requires the [Web splitter tools](#web-splitter-tools) in
release and profiling builds. Debug and `--optimized-dev` Web builds keep
panel and route code together for template reload. Native targets also
keep this code together. Indicators and deferred mounting still work.

### Loading the Web application

Declare one loader at the top level of the selected runnable's template.
For example, an app without a top-level Router can show the standard Pax
screen while the rest of the app downloads and mounts.

```pax
<LoaderPax/>
<Workspace/>
```

Use `<LoaderBasic/>` for just the bar or `<Loader><BootScreen/></Loader>`
for your own screen. This standalone loader runs before the app exists.
Give it one self-contained Pax component initialized through `Default`.
Put its styling and logic inside the component. It cannot take bindings or
children from the app, refer back to the app or require split content. It
needs no separate `runnable!`. Web builds emit this screen in the bootstrap
and put the app in `split_application.wasm` in both debug and release.
Native applications start directly.

With one `Router` directly at the top level, a runnable's loader instead
supplies the [outlet default](routing.md#preparing-a-destination). The same
indicator appears on a deep link and on later visits. There is no additional
startup screen. With multiple top-level Routers, declare each default on
its own Router. For other components use a `Deferred` around the content
whose preparation you want to show.

The template replaces the former `package.metadata.pax.loader` Cargo setting.
Remove that key when rebuilding. Keep the [Web files from one build
together](targets-build-deploy.md#precompress-and-verify-webassembly).

### Web splitter tools

This experimental packaging uses the upstream Leptos/Yew splitter. Install
`wasm_split_cli_support` 0.2.4 with its binary feature and a `wasm-bindgen-cli`
version matching the project's resolved `wasm-bindgen` dependency:

```sh
cargo +1.95.0 install wasm_split_cli_support --version 0.2.4 --features build-binary --locked
cargo install wasm-bindgen-cli --version 0.2.130 --locked
pax-cli build --path my-app --target web --release
```

The version in the install command is an example; check your application's
resolved version with `cargo tree -i wasm-bindgen` before choosing it.
`PAX_WASM_SPLIT` and `PAX_WASM_BINDGEN` select explicit executable file paths;
relative paths select files from the directory where you launch the CLI.
Otherwise the CLI searches `PATH`. For `wasm-bindgen`, it also checks wasm-pack
caches, including Windows' `LOCALAPPDATA`. Multiple cached executables require
an explicit selection instead of guessing compatibility from their names.
The build prints the selected bindgen path and version. A schema mismatch
requires a `wasm-bindgen-cli` version matching the resolved Rust dependency.

The optional Binaryen optimizer follows `PAX_WASM_OPT`, then `WASM_OPT`, then
`PATH`, then wasm-pack caches. A missing explicitly selected file is an error;
unset the variable to resume discovery. If Binaryen fails, the diagnostic names
the selected executable; choose a compatible version with `PAX_WASM_OPT`.

### Previewing a Web loading screen

For a standalone `LoaderPax` or an unambiguous literal route with `LoaderPax`
in a single full-page Router, the generated Web page puts the Pax logo and bar
before the [reader article](accessibility.md#reading-static-web-content) and the
interface script. The preview includes its own styles and artwork so it can
paint while the rest of the page downloads. If you package the page with an
explicit runtime stylesheet, place its link after the article and before
`pax-interface-web.js`. A stylesheet in the head can delay the preview.

The bar eases from 1% toward 15% to show activity. With reduced motion it
starts at 15%. The page keeps this preview until the Pax loading screen
publishes its first frame.
The preview never delays a fast load. During a module download the Pax bar
advances from 15% to 67%. Preparation and exit use the remaining space.
Other indicators start when the bootstrap is ready. A custom screen can
read decoded bytes even when the server sends compressed data.

Append `?pax_loader_ms=5000` to a preview URL to slow the module stream for
inspection. Remove it to observe real loading behavior.

### Standalone application handoff

These settings apply to a separate Web application screen. Use
[preflight](routing.md#preparing-a-destination) for a Router or panel.

A visible document using the default HTML preview, `first_viewport` and
a positive `before_exit_ms` can download the bootstrap Wasm while the
browser imports its JavaScript dependencies. The application module can
then start downloading while the Pax loading screen initializes.
The loader reads the application response,
reports progress and starts streaming compilation after its first frame
is ready. The bar can advance quickly if bytes have already arrived.
Cancelling the last view stops an unfinished request. Some data may
already have transferred if an import or the loading screen fails.

The loader remains active while the application downloads and mounts. Download
and compilation can be cancelled and retried. Installation must finish once
started; a failed installation requires recreating the runtime.

The main application prepares in a hidden, inert surface. It first appears
beneath the loader after its viewport has settled, including native measurements
and visible canvas submission. Late resize or measurement changes delay that
reveal until the updated viewport is ready.

By default, `loader_exit = "full_mount"` waits for mounting to finish, then
runs the loader's `@out` while the application's `@in` starts underneath.
The default loader fades out over 250 ms.

To start the loader’s exit when the first viewport is ready, set the exit policy in `Cargo.toml`.

```toml
[package.metadata.pax.web]
loader_exit = "first_viewport" # default: "full_mount"
loader_prep_headroom_ms = 100 # example override, omit for 200 ms
```

On WebGPU, the first viewport can animate during the authored exit. The
scheduler uses that time to mount content in and near the viewport. If nearby
mounts still need work when the exit finishes, `loader_prep_headroom_ms`
allows up to **200 additional milliseconds by default** before the host hides
the loader and enables input, scrolling, and accessibility. The handoff happens
as soon as the scheduler finishes that nearby work. Set the value to `0` to
hand off at the end of the exit and keep the preparation done during it.

Use a nonnegative whole number of milliseconds. The setting applies only to
WebGPU with `"first_viewport"`. The scheduler can continue mounting
distant content after handoff. Images can still be downloading or waiting for
their first draw when scrolling begins. A synchronous callback already running
when the deadline expires can also delay input handoff.

For a page where readers may scroll immediately, you can give the scheduler
more time to mount the next screenfuls **before** the loader starts its exit.
Use a static, opaque loading screen here: larger mounting batches can slow
the loader's own animations. With a positive `before_exit_ms`, the main
application's animation clock stays at zero while nearby content mounts.
It starts when the loader begins its exit, so the first viewport's entrance
animations play during the reveal. Time reserved **after** the exit delays
input, not the clock.

```toml
[package.metadata.pax.web]
loader_exit = "first_viewport"

[package.metadata.pax.web.loader_prep_by_route]
"/films" = { before_exit_ms = 450, after_exit_ms = 0 }
```

Here the loader can continue preparing nearby content for up to 450 ms. It starts its
exit sooner if nearby mounting finishes. Input opens as soon as the authored
exit ends. Both durations are required, in whole nonnegative milliseconds.
They apply to the initial WebGPU document load. The key matches the exact
route path, ignoring a trailing slash, query and fragment. Other paths keep
the ordinary schedule. In-app navigation and embedded hosts without
`documentRouting` skip route-specific preparation.

During a `before_exit_ms` hold, the WebGPU mounting budget per grant is
40 ms on desktop Chrome, 28 ms on iPhone Safari and 15 ms elsewhere.
Pax limits each grant to the remaining hold time. On desktop Chrome,
Pax can also mount more rows along the page's scroll axis before the first
gesture. This leaves the tile budget unchanged.

On iPhone Safari, a page that starts at the top and scrolls vertically
can use spare WebGPU capacity to draw up to two more full-width tile
rows during the hold. Pax starts each row only after the closer tiles
have submitted their drawings. The extra rows yield to other work
as you scroll. This does not extend the hold or change the display scale.

On iPad Safari with WebGPU, a tile just outside the viewport can finish
its first draw before its content mounts. Late in a `before_exit_ms` hold,
Pax can use one preparation turn to refresh that empty tile and an
adjoining tile in the same row. During loader exit, spare time after a
visible frame can finish a missed turn or refresh
[images that arrived later](scrolling-viewports.md#large-collections-and-practical-checks).
Each update can cover up to 3,145,728 optional backing pixels across
both tiles. This adds no separate waiting period.

On iPhone Safari with WebGPU, a page using `before_exit_ms` can refresh
[one nearby image](scrolling-viewports.md#large-collections-and-practical-checks)
during the loader exit if it
arrives after the tile's first drawing. This uses spare time after a
visible frame and adds no waiting period.

In Safari on Mac and iPhone with WebGPU, Pax can prepare GPU pipelines
for mounted shader effects during `before_exit_ms` when the grant is
at least 15 ms. Desktop Safari can also prepare pipelines
for opaque 3D geometry. This can reduce a pause when the content first
scrolls into view. Pipeline preparation draws no extra tiles and shares
the mounting budget, so a page with many effects may mount fewer rows
before the exit. A shader that depends on the visible size of its cells
waits for the actual draw.

A large batch can delay loader updates during preparation.
A timed exit starts when the host requests it. Work between the last
loader frame and that request does not count toward the animation's
duration. Work during the animation can still delay individual frames.
On desktop Chrome with WebGPU, a route with a positive `before_exit_ms`
can keep mounting rows during the exit even when tiles are waiting for
their first draw. Mounting can use up to 4 ms of the current refresh's
remaining shared budget. This adds no separate wait and leaves any
configured post-exit preparation time available.

After input opens, applying native updates on desktop Safari can leave
no time to mount nearby content during a scroll. With WebGPU, Pax can
move the next mounting slice ahead of those updates. It uses the same
time allowance and rechecks the visible area before showing the frame.

A title, its artwork, and its interactive link can become ready separately.
Pointer events follow the displayed geometry. Later text measurements can move
following content; reserving a known illustration height helps reduce those
shifts. The fallback renderer waits for full mounting before starting the main
animation clock.

Rebuild after changing metadata. A custom JavaScript host can override it with
`loaderExit` and `loaderPrepHeadroomMs` when calling `init_web`, for example
`init_web({ element, cartridgeUrl, loaderExit: "first_viewport", loaderPrepHeadroomMs: 100 })`. The
`loaderPrepHeadroomMs` option replaces both route durations with a single
post-exit budget. The `init_web` promise resolves after full mounting and input handoff under either
policy; it does not wait for every offscreen asset or application async task.
A failure during mounting closes the partial app and shows the loader's error
and available retry controls.

Application startup packaging is experimental. Synchronous initializers and handlers can still block the UI thread. See
[Web startup](how-pax-runs.md#experimental-resumable-startup-on-web) and the
[custom loader fixture](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/loading-screen).

### Reading loader progress

A custom component inside `Loader` or the configured startup screen
can use `@loader` without a property passed by its caller. The scope ends
at the loader boundary. It is unavailable in the destination content.

```pax
<Group width=184px height=5px>
    <Rectangle width={@loader.percent ?? 0%} height=100% fill=WHITE _raycastable=false/>
    <Rectangle width=100% height=100% fill={rgb(49,49,49)} _raycastable=false/>
</Group>
```

| Field | Meaning |
| --- | --- |
| `kind` | `"application"`, `"route"` or `"deferred"`. |
| `stage` | `"downloading"`, `"preparing"`, `"ready"`, `"revealing"`, `"active"`, `"failed"` or `"cancelled"`. |
| `attempt` | Zero for the first attempt. A retry increments this value. |
| `elapsed_ms`, `stage_elapsed_ms` | Milliseconds since the attempt or the current stage began. |
| `percent` | Optional overall estimate. It can hold steady as new work appears. Only readiness reaches 100%. |
| `mount.percent` | Optional estimate for preparation of the first presentation, including preflight. |
| `download.received_bytes`, `download.total_bytes` | Decoded module bytes and an optional expected total, including shared modules needed for this load. |
| `download.percent` | Optional percentage of decoded bytes. A missing or zero total yields `None`. |
| `error` | Optional failure message. |
| `can_retry`, `can_cancel` | Actions that the owner currently accepts. |

Percentages use Pax `Percent` values from `0%` to `100%`. An unknown estimate
is `None`. The example draws an empty track in that case. A download can
finish while the application still needs to compile, mount or measure.
Progress reflects discovered work toward the selected presentation boundary.
It cannot predict the duration of individual callbacks or browser work.

`ready` includes preflight. With `"first_viewport"` some offscreen content
may still be pending. `revealing` covers exit. For Web startup it also covers
any remaining wait for full mounting after the loader disappears and input
opens. The hidden Web loader stops receiving frame ticks and releases its
render targets. Its context remains alive through the handoff. Several
stages can pass in one frame, so a view may never draw a distinct ready frame.

Rust handlers use `ctx.loader()`, which returns `None` outside a live
loading scope. Its `snapshot()` method reads the current state and `observe()`
provides a reactive property. Both are one-way views of the owner's state.

```rust
pub fn retry(&mut self, ctx: &NodeContext, _event: Event<ButtonClick>) {
    if let Some(loader) = ctx.loader() {
        loader.retry();
    }
}
```

`retry()` and `cancel()` return whether the owner accepted the request.
Only one action can be pending. After a recoverable transfer failure, check
`@loader.can_retry` before offering a retry. Only the standalone Web loader
can offer `cancel()`. To cancel a panel, change the owning `if` condition.
To cancel a route, navigate away.

## Read more

Continue with [Primitives](primitives.md) for custom runtime elements, or
[Layout & Responsiveness](layout-responsiveness.md) to arrange your components.
[Routing](routing.md), [Scrolling](scrolling-viewports.md), and
[Motion](animation-motion.md) cover screens, larger collections, and transitions.

<a id="document-extraction-contracts"></a>

For components that project their children through Rust, see
[Component contracts for reader content](accessibility.md#component-contracts-for-reader-content).
