<a id="components--composition"></a>

# Components and Composition
<!-- summary: Build reusable components, compose caller-provided content, preserve identity, and share state. -->
<!-- tags: components, composition, control-flow, slots, stores -->

A panel becomes more useful when it can appear in several places, with a
different title or progress value each time. A component gives that panel a
name and an interface: the values it accepts, the actions it offers, and the
content its caller can supply.

This chapter extracts the Field notes panel from [Properties](state-properties.md)
and [Events and Rust](event-handling-rust.md) into a small reusable card. It
then builds on the same boundary to explain conditional views, lists, slots,
and shared state. If you are new to Pax source, start with
[Templates](template-language.md#reading-a-template).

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

The type has `#[pax]` and an associated template, like any root component.
A separate `runnable!` declaration selects the application root. Public properties form the card's
value interface; here progress uses a zero-to-one range. The custom default
provides useful values when a caller omits an input. Each new card instance
gets its own initial properties.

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

The card uses the layout area supplied by its caller. The percentage widths
follow that area; the fixed offsets give this example its padding. Its
background remains last so the text and bar render in front. For sizing and
container choices, read [Layout and Responsiveness](layout-responsiveness.md).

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

The annotation is optional; components without it accept structural children
but reject scalar bodies. It requires exactly one `Property<String>` receiver
and cannot be combined with `#[pax(rust)]` or applied to a struct-only value.
It does not add children or a runtime wrapper. A receiver can coexist with a
slot-based template, but each invocation supplies either scalar content or
structural children. [Text bodies](template-language.md#text-bodies) defines
whitespace, character references, and raw strings.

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

`pub mod` includes the Rust module, and `pub use` makes `NoteCard` available
at the crate root. This is a straightforward pattern for a project's reusable
components. The `.pax` file is associated through `#[file(...)]`; it needs no
separate Rust module declaration.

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

The first card starts at 25 percent and follows the application's progress.
The second displays 75 percent independently. Pressing Advance changes only
the first card. Remove the second card's title and progress attributes to try
its defaults: “Untitled note” and zero progress.

Restart the app after adding the Rust files and declarations. The default
hot-reload lane updates template edits; see
[Developer Workflow](developer-workflow.md#hot-reloading) for the application-logic
reload options.

<a id="select-a-cartridge-root"></a>

### Declare a runnable UI

`runnable!` declares a Pax UI that can be launched as an application or embedded
in a host. It selects an ordinary component as the root, connects its optional
initializer, and generates the host-facing entry functions. The component can
also be used as a subtree in another application. The declaration itself runs
no initialization and mounts no UI; a host invokes those entry functions later.
The compiled UI remains a cartridge with a separate linkage boundary.
`src/main.rs` remains the native process entry and does not need to contain UI.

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
Template paths remain relative to the package root, with a `src/` fallback;
they are **not relative to the Rust module**. Nested inline and file modules
are discovered statically. Use an ordinary Rust path or explicit `use`/`pub use`
for the selected type. A public re-export can expose a component from a private
module. Generated descriptors use an accessible qualified path and preserve one
type identity across imports in the cartridge.

When publishing a reusable component library, expose every component and value
type that its templates need to the consuming cartridge. For a transitive library,
an explicit `pub use controls::Counter;` in your library's public API lets code
generation reach that type through your library. Alternatively, the consuming
cartridge can depend directly on `controls`. Generated descriptors follow normal
Rust visibility; they cannot reach private, unexported component internals.

`init:` is optional and defaults to `App::default()`. When supplied, Rust checks
that the function accepts `&InitContext` and returns `AppResult<App>`. The compiler
does not run `main` or `init` to discover UI. Multiple `runnable!` declarations
share one catalog of component definitions. Repeated declarations of a root are
deduplicated; a root must have one unambiguous initializer. With several distinct
roots, choose a canonical path through `InitOptions::entry`, such as
`Some("crate::ui::App".into())`, or `entry` in the browser mount options.
Initializers run only for the selected mount, not when a runnable is used as a
child component. One active native mount is supported at a time.

Rust selects `cfg` and `cfg_attr` in each owning crate, including dependency
features, target conditions, tests, and custom build-script cfgs. Disabled
modules and templates are not loaded. Definitions produced by arbitrary Rust
macros are not source-discoverable; keep component and runnable declarations
in ordinary modules. Compilation caches parsed source and shares the catalog
across runnable declarations.
Keep slow work asynchronous after returning the initial root; see
[application setup](event-handling-rust.md#application-setup).

Migration: remove `#[main]` and `#[init(path)]` from the component, then add
`pax_kit::runnable! { root: YourRoot, init: path }` beside the module declarations.
The old `#[main]` plus optional `#[init(path)]` remains a compatibility shorthand
when no explicit declaration exists. Mixing the legacy shorthand with explicit declarations produces an error.
Its custom initializer can remain private to the library and runs only when that
program is selected, including when another application reuses the component.
Library use does not initialize or mount the application; each cartridge keeps
its own platform entrypoints and immutable program definitions.
Pax generates distinct native linker names automatically when runnable libraries
are composed. No extra launcher crate or changes to a reused library are needed;
see [entry and mounting](targets-build-deploy.md#entry-and-mounting) for the
rebuild and shared-runtime requirements.

For a lightweight embedded bundle, also separate **compilation** from mounting.
A dependency's exported runnable entrypoints can retain application code even
when that application is never mounted. Put application-only modules, runnable
declarations, optional dependencies, and capabilities such as `pax-kit/shaders`
behind a Cargo feature; leave shared components available without it. A host can
then use `default-features = false`. That setting does not disable unconditional
dependencies or features explicitly requested by another dependency. Check the
resolved feature graph and measure the release bundle, not just the mounted tree.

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

`package` is the Cargo package name. Optional `lib` checks the selected library
target name (including a custom `[lib].name`); Cargo permits one library target
per package. Without the table, Pax selects the host package's own library.
The UI library needs `crate-type = ["rlib", "cdylib"]` and its Pax dependencies.
The host needs the [native launcher target](targets-build-deploy.md#entry-and-mounting)
when building for Apple, Windows, or Linux. The direct dependency lets Cargo schedule the UI
artifacts; metadata alone does not add a Cargo dependency. `init!()` selects
that library through its metadata helper, including renamed dependencies,
while preserving the separate native cartridge boundary.

Run from the host, or use `pax-cli run --path path/to/host --target web`. Pax reads
platform metadata and web `public/` from the host and writes generated `.pax/`
output there. It compiles the selected UI library using Cargo's workspace target
directory, including a configured `CARGO_TARGET_DIR`. UI template paths and
`assets/` resolve from the UI package. Assets from referenced component packages
are included too; give differing files distinct paths under `assets/` to avoid
collisions. Identical shared files may use the same path.

Debug sessions watch the host, selected UI package, and referenced template and
asset directories. Template reload and dev inspection use their real source
paths. Rust changes still require rebuilding and restarting. Debug and release
use the same root selection and qualified component identities. The repository
fixture `tests/src/cartridge-layouts` exercises this layout, including a reused
legacy root exposed through a public re-export.

## Inputs and state ownership

In `lib.pax`, `{self.title}` reads `Notes.title`. Inside `note_card.pax`, the
same expression reads that particular `NoteCard.title`. The attribute on the
invocation connects the two scopes. A child template can use its own fields
without knowing the containing application's type or variable names.

Values supplied by the caller take the place of the child's defaults for
those inputs. Use defaults for fallback state, and avoid unconditionally
writing caller-supplied inputs in a mount handler. Such a write can replace
the displayed value even though the parent is meant to own it.

An ordinary binding such as `progress={self.progress}` derives the child's
input from the parent. It does not provide write-through to the parent.
When the parent owns progress, have application actions update that source.
The card's label and bar then follow its input. [Properties](state-properties.md#computed-properties)
explains what happens if Rust writes directly to a computed field.

For a component designed to edit a shared value, `bind:` explicitly connects
the same property handle at both ends:

```pax
<NoteCard x=24px y=72px width=320px height=160px
    title={self.title} progress=bind:progress
/>
```

The read-only card looks the same. If it gains an editing handler that calls
`self.progress.set(...)`, that handler can now update `Notes.progress` too.
Both fields must have compatible property types; `bind:` takes a property
identifier, not an arbitrary formula. Use it when editing that value is part
of the component's intended interface. See
[PAXEL](data-binding-expressions.md#bindings) for the binding syntax and
[property handles](state-properties.md#property-handles) for the Rust model.

For example, ExampleHost's source tabs bind to their own host's
`selected_source` property. Clicking a tab changes that drawer only; sibling
hosts keep independent selections. They do not need a local store for this
direct parent/child connection. Callers can deliberately bind multiple hosts
to the same selection property when synchronized selection is wanted.
Changing the selected source resets the code pane to its top-left corner, so a
previous file's scroll offset cannot hide the new file. Changing the Solarized
theme or selecting the already-active tab preserves the current scroll position.

ExampleHost's VIEW SOURCE tab attaches to the drawer's leading edge. Its white,
stroke-free shape has semibold black lettering. VIEW SOURCE has a convex,
left-pointing tip that animates through a flat edge into a concave notch when
opened, reversing on close. The 8px-deep tip and notch stay within the tab's bounds;
its leftmost edge does not drift during the shape morph. The tab follows
the drawer as it opens, closes, or resizes, shrinking to a compact
× tab while open; there is no separate close button inside the header. The native
tab button supports keyboard focus and activation.

Set `source_tab_rim=true` on an `ExampleHost` or a separately mounted
`ExampleSourceViewer` to highlight the moving tab outline with a scoped point
or strip light. The effect requires the `pax-kit/shaders` feature and a GPU
renderer. To customize the face independently of the rim, supply
`source_tab_fill` on the host or viewer, for example
`source_tab_fill=rgb(217, 220, 221)`. A material-bearing `Fill` works too.
It follows the animated outline in both states; keep its color readable behind
the chrome's existing label. CPU rendering keeps the paint without the lighting.
To give another control
the same one-pixel CMY rim, wrap its painted face in `ButtonRim` and place
the native label and input control alongside it.

```pax
<ButtonRim width=120px height=40px enabled=true>
    <Rectangle width=100% height=100% corner_radius=6 fill=BLACK/>
</ButtonRim>
```

For a water-filled tab, set `source_tab_rim=true`,
`source_tab_pool_density={Some(1.7)}` and `source_tab_fill=rgb(238,238,238)`.
You can also project a painted shape into `ButtonRim`.

```pax
<ButtonRim width=120px height=40px enabled=true pool_density={Some(1.5)}>
    <Rectangle width=100% height=100% corner_radius=6 fill=rgb(238,238,238)/>
</ButtonRim>
```

The pool uses the projected paint as the floor, full-amplitude waves by default,
and a two-pixel scene-lit rim. For a dark face with a white label, try a near-black
fill with `pool_density={Some(0.95)}` and `pool_amplitude={Some(0.18)}`.
Lowering amplitude softens the reflected light without dimming the rim or label.
To keep the moving water but omit the contour, set `surface_only=true`.
The pool preserves the projected fill's opacity; keep the label outside the
effect to make a translucent face with fully opaque text.
Provide a `ButtonSurfacePhase` store on an ancestor
to animate visible faces from a shared phase in seconds. Holding the phase
freezes the waves. `pool_density` takes precedence if cloud glass is also enabled.

For a cloud-filled tab, combine `source_tab_rim=true` with
`source_tab_cloud_density=Some(3.4)` and an opaque face. On another button,
set `cloud_density=Some(2.9)` on `ButtonRim`. Both use the 2 px cloud bevel
by default; `surface_only=true` on `ButtonRim` omits it.
A Rust ancestor can provide `ButtonCloudPhase` with a shared
`LocalProperty<f64>` in drift seconds. Visible cloud buttons subscribe to
that phase and disconnect offscreen. With no clock the clouds hold still.
See [CloudGlass](compositing-effects.md#cloudglass) for direct control over the gas.

On desktop, set `drawer_width=50%` on `ExampleHost` for an even split, or use a
pixel width (the default is 430px). Percentages follow the host's width until
the user drags the divider, which saves the chosen width in pixels for that
mounted host. The layout keeps at least 280px for code and 320px for the
preview; below 600px, the inline drawer replaces the preview.

On desktop, the preview keeps its layout width while the fixed-width drawer
slides open. The moving divider clips the preview, including 3D content and
native controls. One UI tick after the drawer arrives, the host reserves its
width in a single layout update. Closing restores the full layout width at
once and reveals the preview as the divider retreats. A responsive example
can change the section's height when its layout width changes. The delay is
not a native/GPU presentation-readiness guarantee. Dragging
the divider is available once the split settles and still resizes the preview
live. Pointer moves are coalesced to the latest requested width per UI tick;
the drawer and preview reservation change together. The divider captures the
primary mouse gesture, suppressing browser text selection only during that drag,
and cancels cleanly on focus loss. No full-preview input overlay is mounted for
dragging. Compact and separately mounted full-screen viewers do not reserve a
side-by-side preview column.

The drawer, divider, and tab use `LayoutRole::Breakout`: their moving overflow
does not contribute to the host's measured content extent. They retain normal
rendering, input, and ancestor clipping; only the preview reservation changes
the example's layout.

A smaller moon/sun pill
switch aligns with the header's right gutter and the center of its first text line.
The extra-bold title wraps as needed; the
tabs and code pane follow its measured height. Filenames are shown in the tabs, without
a duplicate subheading. The horizontally scrollable tab strip reserves space
below the tabs for the platform scrollbar, keeping it clear of their click targets.
That scrollbar lane shares the code pane's background. The switch changes only
the code pane and its scrollbar lane between Solarized Light (the default) and
Solarized Dark; the surrounding chrome is dark by default. Set
`source_light_mode=false` on a host to start in Dark mode, or use
`source_light_mode=bind:theme_light` when several hosts should deliberately share
a parent's Boolean property (initialize it to `true` for Light). This updates
every bound viewer, including separately mounted mobile presentations; it does
not couple their selected tabs or open state. Otherwise each host keeps its own choice while
mounted, including closing and reopening the drawer; the choice is not saved
across page reloads.

For an app-wide theme, set `show_theme_toggle=false` to omit the local switch
and give the heading its space back. Drive `source_light_mode` from the parent
and optionally set `chrome_light_mode` to the same value to theme the drawer,
tabs and edge handle too. Both properties work independently of whether a
switch is visible. For example:

```pax
<ThemeToggle width=72px height=44px light_mode=bind:self.light_mode
    chrome_light_mode={self.light_mode}/>
<ExampleHost title="My example" sources={self.sources} show_theme_toggle=false
    source_light_mode={self.light_mode} chrome_light_mode={self.light_mode}>
    <MyExample />
</ExampleHost>
```

Place the `ThemeToggle` in your navigation and the host in your content layout.
The switch centers its moon/sun artwork inside the button's hit area. The optional
`label` overrides its accessible action name. `chrome_light_mode` controls icon
contrast independently, for example if a dark toolbar hosts a light editor.
Apply the same palette settings to a separately mounted `ExampleSourceViewer`.
The palettes use the
[canonical Solarized colors](https://ethanschoonover.com/solarized/), including
their deliberately subdued comments, rather than a high-contrast variant.
Only the selected source file is syntax-highlighted. Switching tabs or palettes
prepares that file on demand instead of highlighting every hidden tab on open.
The tabs and code surface fill the panel width, and the code surface reaches
its bottom edge with square corners; the text inside retains reading padding.
The divider has a narrow silver gradient grip with a wider invisible drag target.

The inline drawer fills its host, which may be a short section inside a
Scroller rather than the whole screen. To present source full-screen, mount
`ExampleSourceViewer` at the page root, above and outside the Scroller. Set the
section host's `inline_source_viewer=false`, and bind both presentations to the
same open, selected-source, and theme state:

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

The owning component declares `sources: Property<Vec<ExampleSource>>`,
`source_open: Property<bool>`, `source_index: Property<usize>`, and
`source_light: Property<bool>`. The viewer's opaque native backdrop absorbs
pointer input over the page; this is explicit composition, not a portal or a
general keyboard-focus-trapping modal. Keep any fixed navigation below the
viewer or hide it while source is open. Bindings preserve theme and selection
when a responsive layout moves between inline and full-screen presentations.
The standalone viewer supplies its own close tab at the top-right screen edge,
above the header so it remains reachable in a full-screen presentation. Set
`show_close_tab=false` only when supplying an external `ExampleSourceToggle`
bound to the same open state (as the inline host does).
To animate a full-screen viewer, wrap it in an ordinary component with
[`@in` and `@out` timelines](animation-motion.md#structural-transitions).
Move the viewer and its opaque backdrop together. If the underlying page must
remain non-interactive while the sheet is moving, place a transparent
`EventBlocker` behind the sheet and retain it through actual unmount, including
the exit interval. Routing is only needed if opening source should also change
the application location or browser history.

State used only inside one card can stay on that card. State shared by several
cards usually belongs in their common owner. For an action such as “advance
this note,” a named event can let the owner decide how state should change;
we will build that connection [below](#component-actions).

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

When a condition's inputs change but its Boolean result does not, Pax keeps
the branch and suppresses downstream structural invalidation. Reactive bindings
inside that branch still update independently—for example, the card's
`progress` above continues changing before the condition switches branches.
This behavior applies to development and release builds.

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

### Ranges and collections

Use `for` to repeat template content. A range is useful for a fixed set of
decorative elements or positions:

```pax
for i in 0..3 {
    <Text x=24px y={(24 + i * 32)px} width=240px height=28px>{"Position " + i}</Text>
}
```

This produces positions 0, 1, and 2; the upper bound is excluded. A loop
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

The record's plain fields describe one value in the collection. The outer
property publishes changes to the collection; use `set` or `update` as
described in [Properties](state-properties.md#collections-and-value-snapshots).
Replacing a collection updates the item bindings whose values changed. An
unchanged item does not invalidate its body's geometry or paint merely because
a sibling changed. This applies to keyed and unkeyed loops in debug and release;
it does not defer mounting, and changes to other dependencies still propagate.
Item comparison preserves exact value representations, including small numeric
changes, rather than using PAXEL's approximate numeric equality.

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

Explore [Transition Grid](animation-motion.md#try-it-transition-grid) to see
a keyed list being inserted into, removed from, and reversed. Its child
components animate while Stacker owns their placement. The tile counters
are stored in the parent collection; the child's animated color is local
component state.

## Slots

Sometimes the reusable part is a frame around content its caller supplies.
A card frame might reserve a header area while accepting text, controls, or
another component in its body. Slots specify where that caller-provided
content appears inside the frame's template.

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
component that authored it. The Scroller's own slots handle its received
content separately; they do not consume the outer component's children.

Slots project the existing child content. They do not make a new independent
copy at each insertion site. An explicit index that is out of range or already
consumed renders empty and produces a warning. An empty remainder slot is
valid and silent. Put fixed slot sites before the remainder site; an earlier
`slot()` can consume everything before a later explicit site gets a chance.

Consumption follows the active slot sites in template-tree order. Conditional
sites or a changing slot index can change which children reach the remainder.
Likewise, `if` and `for` in caller content can change the currently available
projected children. Wrap several elements in one Group when they should be
supplied together as one child. The
[`slot-projection-resolver` example](https://github.com/paxproject/pax/tree/dev/examples/fixtures/slot-projection-resolver)
explores these dynamic cases.

The frame's private background and layout structure stay inside its template.
Caller content and private implementation structure serve different roles;
container code should use `NodeContext::received_children` for its semantic
content rather than treating all runtime descendants as supplied children.
Its structural subscriptions follow insertions, removals, reorders, moves, and
fresh mount or parent bindings. Reconciliation that leaves those facts unchanged
does not notify consumers again. Subscribe to each child's geometry separately
when layout also depends on changes to its size or position.
Custom container internals are beyond this chapter.

## Component actions

A reusable component can name an action without prescribing the application's
response. For example, an Advance control can ask its owner to advance a note.
The owner may update progress, validate some data, or choose another note.

The complete [custom-event example in Events](event-handling-rust.md#dispatch-custom-events)
builds an `AdvanceButton` that dispatches `advance` to a handler on Notes.
Use that pattern when the component should express an intent and leave the
state change to its caller. Use an input for a value the component reads,
and an explicit `bind:` when editing the shared value is part of its interface.

Custom events carry a name only, so design their data interface alongside
the component's properties or shared state. Keep the action's required or
optional binding explicit. Events owns the sender/receiver code, context,
delivery timing, and error behavior; this chapter's component boundary is
what makes that connection reusable.

## Shared state farther down the tree

Explicit inputs and actions keep a small component easy to reuse. For state
needed throughout a larger subtree, a store lets descendants find a shared
value without passing it through every intermediate component. The provider
owns that registration for its mounted lifetime.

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

Both find the same `NotesStore` registration and clone the same progress
handle. Either button resets the owner's progress, including the existing
label and bar bound to it. Intermediate components need no forwarding code.

Keep the borrowed-store closure short. It exclusively borrows that store
until it returns; cloning a property inside the closure lets later reads,
writes, and callbacks happen after the borrow ends. To display store state
in another component, connect the handle to one of that component's fields
using a [computed property](state-properties.md#computed-properties), as the
[store-ownership example](https://github.com/paxproject/pax/tree/dev/examples/fixtures/store-ownership)
does in `CounterConsumer::mount`. Stores are looked up from Rust, not directly
from PAXEL. Plain Rust fields in a store do not become reactive automatically.

### Types, sharing, and shadowing

The concrete Rust type is the lookup key: the `&mut NotesStore` annotation
selects the provider. No string ID, child position, or traversal path is
needed. A store's contents can use your own enums, record IDs, or maps; they
are not tied to indices in the rendered tree.

Lookup starts at the context's node and walks its logical ancestors. The
nearest provider of the requested type wins. It never searches siblings or
children. That gives these composition rules:

| Arrangement | Result |
| --- | --- |
| Two consumers below one Notes provider | Both share its progress handle. |
| Two sibling Notes providers | Each owns its own store; their descendants remain independent. |
| A Notes provider nested inside another | The inner provider shadows `NotesStore` for its subtree. The outer state is unchanged. |
| An ancestor provides a different store type | It remains available through the inner provider. |

Shadowing makes a reusable subtree independent without making its consumers
know where it is placed. For example, each editor panel can provide its own
selection store, while all panels still find a shared application theme.

Use distinct structs or newtypes when two roles need separate stores with
the same payload. A Rust `type` alias does not create a different lookup key:

```rust
pub struct PrimaryProgress(pub Property<f64>);
pub struct ComparisonProgress(pub Property<f64>);
impl Store for PrimaryProgress {}
impl Store for ComparisonProgress {}
```

Providing the same type again on the **same owner** replaces its entry for
future lookups. Already cloned handles still refer to their original state;
replacement does not retarget consumers. Prefer publishing once at mount
and updating properties inside that stable store. If two providers should
intentionally share state, give them the same handle through `bind:` or Rust
before publishing it.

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

Stores follow component identity. In a [keyed list](#keyed-lists), reordering
an item preserves its provider and state; an unkeyed list reuses positions.
Final unmount clears the owner's providers and local state. A later mount
starts fresh. Exit transitions retain providers until final unmount, and a
return before the exit completes can reuse that instance. Unmount handlers
can still access the departing scope before it is cleared.

A cloned property handle can keep its old state alive after unmount, but it
does not connect to a new instance. A saved `NodeContext` cannot access a
later mount's providers. For state that should outlive a view, own it in a
longer-lived component above that view or in application-managed persistence.

During template hot reload, a reused provider with stable property handles
keeps its registration. A changed property alias, such as changing a
`bind:` target, remounts the affected provider subtree so its consumers
receive the new handles. Recreated regions and a full application restart
start fresh stores. These development rules are not a persistence API;
see [Hot reloading](developer-workflow.md#hot-reloading).

Both APIs return `Result`; [`StoreError`](api/pax-runtime-api/store.md#storeerror)
distinguishes these failures:

| Error | Meaning |
| --- | --- |
| `Missing { type_name }` | No provider of the requested type exists here or above. |
| `ExpiredScope` | The context is not mounted, its mount ended, or its provider ancestry expired. |
| `BorrowConflict { type_name }` | The chosen provider is already borrowed by a `with_store` closure. |

`provide_store` can report expiration or a conflict when replacing an entry.
A conflict or expired scope does not fall back to a different outer provider.
The reset example uses `expect` because its provider is required; a component
that also works independently should handle `Missing` explicitly. Keep
expiration and conflicting borrows distinct from optional absence.

Try the [store-ownership example](https://github.com/paxproject/pax/tree/dev/examples/fixtures/store-ownership)
for shared private/projected consumers, sibling isolation, nested shadowing,
keyed reorder, and remove/remount controls. The
[router-playground example](https://github.com/paxproject/pax/tree/dev/examples/fixtures/router-playground)
uses a store for mobile-menu state. Read
[Property handles](state-properties.md#property-handles) for sharing and thread
constraints, and the [`NodeContext` reference](api/internal/pax-runtime/api.md#nodecontext)
for the method signatures.

Application-wide dependencies are ordinary root fields created by the
[typed initializer](event-handling-rust.md#application-setup). Pass them explicitly
or provide a lexical store from a component that owns them. Remounting a child
does not repeat initialization. Local `Rc` handles stay on the UI thread; only
explicitly transferable clients and shared property values cross threads.

<a id="authoring-primitives"></a>
<a id="declare-and-connect-a-runtime-node"></a>
<a id="implement-behavior-at-the-right-level"></a>
<a id="native-integration-and-engine-changes"></a>
<a id="source-examples-to-study"></a>

For an advanced alternative that implements an element directly through the
Rust runtime, read [Primitives](primitives.md). That chapter covers when to
use a primitive, how to author one, and its rendering and lifecycle responsibilities.

## Loading-context components (experimental)

`DefaultLoadingScreen` is an ordinary Pax component: a still Pax logo and an
unlabeled progress bar on black. It consumes the same scoped state as a custom
loading component. The normal screen uses vectors; failure and retry controls
use native text with a system font. Its optional `@replay` event lets a preview
restart its simulation when the logo is clicked. It does not restart a real
application download by itself.

Web applications opt in through the selected UI library's `Cargo.toml`:

```toml
[package.metadata.pax]
loader = true # false (the default), true, or "crate::BootScreen"
```

`true` selects `DefaultLoadingScreen`. A component path selects a templated Pax
component initialized through `Default`; it does not need its own `runnable!`.
There is at most one configured loader per UI library. The CLI emits a bootstrap
Wasm containing the runtime and loader, and a second `split_application.wasm`
containing the application code and definitions. Both files come from the same
build and must be deployed together, with the generated JavaScript and assets.
This is not a stable ABI between independently versioned runtime cartridges.

This experimental packaging uses the upstream Leptos/Yew splitter. Install
`wasm_split_cli_support` 0.2.4 with its binary feature and a `wasm-bindgen-cli`
version matching the project's resolved `wasm-bindgen` dependency:

```sh
cargo +1.95.0 install wasm_split_cli_support --version 0.2.4 --features build-binary --locked
cargo install wasm-bindgen-cli --version 0.2.129 --locked
pax-cli run --path my-app --target web --release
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
Normal builds without a loader retain their existing packaging path. The bootstrap
must finish loading before a Pax component can render; progress covers the
second Wasm download. Append `?pax_loader_ms=5000` to a preview URL to artificially
slow that stream for inspection. Remove it to observe real loading behavior.

The host compiles the application stream, then installs the compiled module
asynchronously. This also supports large application modules in browsers that
limit synchronous Wasm instantiation on the UI thread. Download and compilation
can be cancelled and retried. Once installation begins, it must finish because
Wasm cannot roll back writes to the shared runtime's memory or function table.
Closing a view still prevents that view from mounting or revealing its
application; another view using the same runtime waits for the same installation
or reuses its completed result. An installation failure requires recreating the
runtime, rather than retrying against potentially modified memory.

The web host mounts the loader in its own application lifetime and keeps it
active while the main application prepares in a hidden, inert surface. Native
controls retain layout for font and measurement feedback, but cannot receive
input or appear in the accessibility tree. The first reveal waits for the
initial viewport's mounting requirements, native measurements, and submission
of its visible canvas surfaces. This includes dependencies such as a Mask's
complete source. Viewport selection uses the conservative, approximate
[startup rules](how-pax-runs.md#resumable-startup-on-web); some
layouts require more content before they can settle.

The prepared canvas and native elements become visible together beneath the
loader. If a late resize or text measurement invalidates a held viewport, the
host waits for the updated measurements and visible pixels before revealing it.
By default, `loader_exit = "full_mount"` keeps the loader active until
mounting completes and the main animation clock can advance. The loader then
runs its `@out`; the default loader fades over 250 ms. The main application's
`@in` starts underneath that exit.

To end the loading screen as soon as the first viewport is settled, configure:

```toml
[package.metadata.pax.web]
loader_exit = "first_viewport" # default: "full_mount"
```

This starts the loader's `@out` at the first settled viewport, after native
measurement and visible surface submission. Once the exit finishes, the host
hides the loader even if background mounting is still pending. On the WebGPU
presentation path, the prepared viewport can animate during the loader exit.
Scrolling, application input, and accessibility become available when the
exit finishes. The host uses spare frame time to mount additional branches
and gives newly visible content priority when the user scrolls. A component
with both canvas artwork and native text can mount and measure its text before
the host presents the artwork, text, and hit targets together. Repeated
decorations such as the leads on a labeled chip share that first presentation.
Repeated cards with their own artwork and text can become interactive
individually. A parked card never receives a click through its future location.
When an earlier section obtains a new intrinsic height, later sections move
with it. Reserving the known height of a responsive illustration helps a jump
land closer to its final content while native text is being measured. The fallback
renderer starts the main animation clock after full mounting. This
option works in debug and release web builds with a configured loader; it does
not affect Apple targets or applications without a loader. Rebuild after changing
metadata. A custom JavaScript host can override it with
`init_web({..., loaderExit: "first_viewport"})` or `"full_mount"`.

The `init_web` promise resolves after the full mounting and input handoff under
either policy. This does not wait for every offscreen asset or
application-defined async task. A failure during the remaining mount closes the
partial application and displays the error and any retry action in the active
loader. If that loader has started exiting or has disappeared, the host prepares
a fresh loader for the error and retry.

During remaining mount work, viewport resize and native layout/asset feedback
pause background admission for another viewport checkpoint. The mounted graph
and any newly required content settle before native measurement and visible
surface submission release the background queue again. A resize therefore need
not wait for unrelated offscreen mounts. This still uses the shared reactive
graph: reactive work already admitted before the feedback must drain, even when
it concerns offscreen content. That backlog, complex measurement dependencies,
or an indivisible callback can delay a checkpoint. A resize retains the previous
canvas presentation while that work settles; a late resize on a large tree can
therefore still be slow.

Mount and render continuations share a soft work budget across hosted
applications. Drawing that exhausts an allowance continues across display
frames; input or property changes first return through normal settlement.
A synchronous Rust initializer, event handler, work inside a Wasm start function,
or indivisible browser/GPU operation can still block the UI thread; a loader
cannot make arbitrary synchronous work preemptible. Move expensive application
work into yielding tasks where appropriate.

This integration currently targets web, in development and release builds.
Native chassis still initialize the main application directly. The loading-state
API is portable, but native preparation and coordinated publication need chassis
integration before they can use this metadata. Invoking a loading component in
an ordinary application tree does not create the host loading scope.
See the [custom loading-screen fixture](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/loading-screen)
for a complete component with cancellation and exit/entry timelines.

Within a loading scope, a custom component can bind progress without polling:

```pax
<Group width=184px height=5px>
    <Rectangle width={((@loading.download.fraction ?? 0) * 100)%}
        height=100% fill=WHITE/>
    <Rectangle width=100% height=100% fill={rgb(49, 49, 49)}/>
</Group>
```

`@loading` is inherited by the loader's descendants, not by the main application.
Its fields are:

| Field | Meaning |
| --- | --- |
| `phase` | `"downloading"`, `"preparing"`, `"ready"`, `"revealing"`, `"active"`, `"failed"`, or `"cancelled"`. |
| `download.received_bytes` | Decoded application-module bytes received in this attempt. |
| `download.total_bytes` | Optional expected decoded size; not compressed transfer size. |
| `download.fraction` | Optional fraction in 0–1. Unknown or zero total yields `None`. |
| `error` | Optional failure message. |
| `can_retry`, `can_cancel` | Actions the host can currently accept safely. |

`preparing` lasts until the selected `loader_exit` boundary. `ready` means that
boundary has been reached and the loader can begin its exit. With
`"first_viewport"`, remaining mounts may still be pending. `revealing` covers
the exit and any remaining wait for full mounting, including time after the
loader disappears and input is enabled. `active` means full mounting has
finished. On the WebGPU first-viewport path the main clock is already running.

A completed download is not a ready application. There is no overall percentage
for compilation, mounting or rendering. The default screen dedicates the first
67% of its bar to download progress and the remaining 33% to initialization.
Without a known positive total, the same fill gradually approaches 62%.
During initialization it advances from 67% toward 95%, slowing as it approaches
that limit and never moving backward within an attempt. This is visual activity,
not a measured initialization percentage;
it does not change `@loading.download.fraction`. Once ready, the loader's 250 ms
exit timeline fills the remaining width to 100% as the entire screen fades away.
A retry or preview replay starts a new progress cycle.

Rust handlers access the same state through `ctx.loading()`. This returns `None`
outside the loading scope, after node unmount, or after the host closes loading.
Use `snapshot()` for an optional current `LoadingState`, or `observe()` for a
one-way reactive property that can be passed to `ctx.subscribe`. Editing a
snapshot or the observation does not mutate host state. Closing the loading
experience changes the observation to `None`.

For example, a custom Retry button can call:

```rust
pub fn retry(&mut self, ctx: &NodeContext, _event: Event<ButtonClick>) {
    if let Some(loading) = ctx.loading() {
        loading.retry();
    }
}
```

`retry()` and `cancel()` return whether the request was accepted. Requests are
queued for the host, not executed reentrantly from the handler. Only one action
can be pending; the capabilities become false until the host publishes its next
state. A Cancel accepted during preparation still takes effect if mounting
finishes before the host drains the request: that attempt is closed without
revealing the application, and an available Retry starts a fresh attempt.
A saved handle does not keep the host alive. Async completions from a retired
attempt cannot update a new attempt's state.

## Read more

You can now give a reusable view its own interface, choose the owner of its
state, and assemble instances from data and caller-provided content. Continue
with [Layout and Responsiveness](layout-responsiveness.md) to make those
components fit different spaces. [Scrolling](scrolling-viewports.md) covers
larger collections, [Routing](routing.md) organizes screens, and
[Motion](animation-motion.md) adds transitions as content enters, leaves, or
changes position.

## Document extraction contracts

The web compiler normally follows a component's template and slots when
[extracting page text](template-language.md#static-page-text-on-the-web).
Components that arrange projected content through Rust-owned state can declare
that their document consists of their authored children:

```rust
#[pax]
#[file("carousel.pax")]
#[pax_document(children)]
pub struct Carousel {
    // Runtime state used to position or recycle projected children.
}
```

This is a source-only Rust declaration, not a reactive Pax setting. It asks the
extractor to visit each authored child once, in source order, without following
the component's internal template. Use it only when that reading order represents
the component's content; it would be incorrect for a component that conditionally
selects unrelated alternatives. `Stacker`, `Scroller`, `LightFrame`, and
`ExampleHost` use this contract. In particular, wrapping copy in a lighting scope
does not remove it from the extracted document. Without a contract, unresolved
runtime projection produces a build diagnostic; template-less primitives omit
their children.

The standard library also owns the `text`, `link`, `mask`, and `settings`
contracts. `text` reads the component's declared scalar content receiver (or
`text`) and optional `markdown` mode; `link` reads `url` and projects its children;
`mask` visits only its first authored content child; `settings` identifies a
non-rendering settings provider subtree. These contracts describe compiler
extraction only. They do not change mounting, rendering, or native accessibility.
