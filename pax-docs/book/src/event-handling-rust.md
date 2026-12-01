<a id="event-handling--rust-logic"></a>

# Events and Rust
<!-- summary: Connect interactions to Rust handlers; initialize roots, own dependencies, and start scoped async work with explicit executors. -->
<!-- tags: events, rust, lifecycle, input, application, services, async, tokio -->

Event handlers connect interactions to Rust: change state, navigate, save data,
or start work. The examples continue the `Notes` component and its `title` and
`progress` properties from [State & Properties](state-properties.md#reading-and-updating-state).
Keep `use pax_kit::*;` in the Rust file.

Space Game combines keyboard and touch input with a running simulation.
Click the game to focus it, then use `w`, `a`, `s`, and `d` to move and Space
to fire. On touch screens, hold a position to steer toward it and release to
stop; firing is automatic.

<pax-example
  path="space-game"
  title="Space Game"
  height="560"
  files="src/lib.pax,src/lib.rs,src/animation.rs">
</pax-example>

## Connect an action to Rust

The panel's button names the method to call when it is activated:

```pax
<Button x=24px y=76px width=160px height=28px @button_click=self.advance>Advance</Button>
```

The corresponding method lives in `impl Notes`:

```rust
impl Notes {
    pub fn advance(&mut self, _ctx: &NodeContext, _event: Event<ButtonClick>) {
        let next = (self.progress.get() + 0.25).min(1.0);
        self.progress.set(next);
    }
}
```

The binding calls a public Rust method with three arguments:

- `&mut self` accesses the `Notes` instance that owns the template.
- `&NodeContext` describes the receiving node and provides operations such as
  coordinate conversion and navigation.
- `Event<ButtonClick>` carries the event. This payload has no fields.

The handler writes the new progress value, and the label and bar update.
Leading underscores mark arguments this method does not use.

### Buttons and custom activation

Use `@button_click` with the native `Button` control. For custom content, such
as a card or drawing, `@click` and `@tap` provide general activation handlers.
Both receive `Event<Click>`, which includes position, button, and modifier
information through `event.mouse`.

Either binding alone receives mouse clicks and single-touch taps. With both
on the same node, mouse input selects `@click` and touch input selects `@tap`.

A tap activates on release. For pressed feedback or dragging, use the
mouse and touch events described under [Events and coordinates](#events-and-coordinates).

### Dismiss a panel with an outside click

Bind `@click_outside` to the subtree that should stay open. For example, a
component with an `open: Property<bool>` field can show a panel like this:

```pax
if self.open {
    <Group width=240px height=120px @click_outside=self.dismiss>
        <Textbox width=200px height=32px/>
        <Rectangle width=100% height=100% fill=WHITE/>
    </Group>
}
```

```rust
pub fn dismiss(&mut self, _ctx: &NodeContext, _event: Event<Click>) {
    self.open.set(false);
}
```

A qualified mouse click or single-touch tap on another target delivers one
outside event to this group. Clicking the Textbox or the panel background
keeps it open. Pax uses the hit target and its template ancestors, so a
descendant placed in an `Overlay` still counts as inside. Include the trigger
in that same subtree if it should toggle the panel itself.

The original target receives its ordinary activation. Each outside listener
receives a separate event, even if the target stops propagation. Calling
`prevent_default()` or `stop_propagation()` on the outside event affects only
that notification. Keyboard activation of a native Button has no pointer
location. For keyboard dismissal, handle Escape separately.

Each mounted instance owns its registration. Removing an `if` branch or
a `for` row unregisters its listeners. A row retained for an exit animation
stops observing as soon as it leaves the active list. If its key returns during
the animation, the rescued row resumes observing. Nodes mounted by an activation begin
observing with the next activation. The same binding is available on a
component in `@settings { @click_outside: dismiss }`.

When input is routed through a captured frame, Pax uses that frame's template
ancestry. A node must appear in the displayed frame and remain mounted to
receive an outside event.

On web, physical clicks and taps on native form controls take part in this
routing. Other hosts deliver outside events for gestures they forward to Pax
as pointer activations. A host control that reports only a semantic action,
such as an AppKit Button or a UIKit control inside a Scroller, can activate
without generating an outside event.

## Use event data

An event's type tells you what data the handler receives.

| Binding | Handler argument | Useful data |
| --- | --- | --- |
| `@button_click` | `Event<ButtonClick>` | Activation of a native Button |
| `@submit` | `Event<Submit>` | `event.origin` (originating node ID), `event.trigger` |
| `@click`, `@tap` | `Event<Click>` | `event.mouse.x`, `.y`, `.button`, `.modifiers` |
| `@click_outside` | `Event<Click>` | Window position of a click or tap outside this subtree |
| `@mouse_move` | `Event<MouseMove>` | Pointer position through `event.mouse` |
| `@wheel` | `Event<Wheel>` | Window position, raw `delta_x` / `delta_y`, and modifiers |
| `@scroll` | `Event<Scroll>` | Scroll deltas; use bound Scroller positions for reading progress |
| `@touch_start`, `@touch_move`, `@touch_end`, `@touch_cancel` | `Event<TouchStart>`, `Event<TouchMove>`, `Event<TouchEnd>`, `Event<TouchCancel>` | `event.touches`, including identifiers and positions |
| `@key_down`, `@key_up` | `Event<KeyDown>`, `Event<KeyUp>` | `event.keyboard.key`, `.modifiers`, `.is_repeat` |
| `@mouse_cancel` | `Event<MouseCancel>` | Last mouse position and cancelled button; clear drag state |
| `@textbox_input`, `@textbox_change` | `Event<TextboxInput>`, `Event<TextboxChange>` | `event.text` |
| `@checkbox_change` | `Event<CheckboxChange>` | `event.checked` |
| `@slider_change` | `Event<SliderChange>` | `event.value` |
| `@viewport_proximity_enter` | `Event<ViewportProximityEnter>` | Initial nearby `current` sample |
| `@viewport_proximity_change` | `Event<ViewportProximityChange>` | `previous` and `current` geometry |
| `@viewport_proximity_exit` | `Event<ViewportProximityExit>` | Last inside and terminal outside samples |

`Event<T>` exposes payload fields directly, such as `event.text`.
See the [event API](api/pax-runtime-api/events.md) for complete payloads.

To edit the panel's title, add this Textbox after the panel's outer `Group`
in `lib.pax`:

```pax
<Textbox x=24px y=260px width=320px height=32px
    text={self.title} @textbox_input=self.rename
/>
```

Add its handler to the Rust file:

```rust
impl Notes {
    pub fn rename(&mut self, _ctx: &NodeContext, event: Event<TextboxInput>) {
        self.title.set(event.text.clone());
    }
}
```


### Copy text to the clipboard

Call `ctx.write_clipboard_text` from a user activation handler. The request
starts immediately; its callback reports the platform's actual result on a
later UI turn. Returning `Ok(())` only means the request was accepted. Keep
success feedback in the callback rather than showing “Copied” on click.

For a component with `title: Property<String>` and `copy_status: Property<String>`:

```rust
pub fn copy_title(&mut self, ctx: &NodeContext, _event: Event<ButtonClick>) {
    let status = self.copy_status.clone();
    let request = ctx.write_clipboard_text(&self.title.get(), move |result| {
        status.set(match result {
            Ok(()) => "Copied".into(),
            Err(error) => format!("Couldn't copy: {error}"),
        });
    });
    if let Err(error) = request {
        self.copy_status.set(format!("Couldn't start copying: {error}"));
    }
}
```

Bind it with `<Button label="Copy title" @button_click=self.copy_title />`.
Completion belongs to the context node's mount lifetime: unmounting suppresses
the callback, but cannot undo a clipboard write already started. The API only
writes plain text; it never reads the user's clipboard.

The web chassis supports this API in both debug and release builds. It uses
the browser's [Clipboard API](https://developer.mozilla.org/en-US/docs/Web/API/Clipboard/writeText),
which requires HTTPS (or a trustworthy localhost origin) and may require a
user gesture or permission. Call directly from the handler, not after awaiting
other work. Embedded documents may also be restricted by Permissions Policy.
Denied access is reported as `ClipboardError::NotAllowed`; unavailable APIs
as `Unsupported`; other platform failures as `Failed`. Offer selectable text
as a fallback rather than assuming copying always works.

The shared API is available on all targets, but native macOS, iOS/iPadOS,
Android, Windows, and Linux do not yet install clipboard adapters and return
`ClipboardError::Unsupported`. Custom chassis install a per-engine `Clipboard`
adapter; they must start the request inline and reply once on success or failure.

## Choose the binding's scope

An inline binding belongs to the element where it is written. In the Advance
example, the Button is the receiving node, and `self` is the containing
`Notes` component. Consequently, `ctx.bounds_self` describes the Button's
bounds, even though `self.progress` is a field on Notes.

A binding in the component's `@settings` block runs at component scope. For
example, to handle button activations that reach Notes, move the binding off
the Button and into the template's settings:

```pax
@settings {
    @button_click: advance
}
```



### Submit an action

Use `@submit` to connect single-line Return/Enter and an explicit submit button
to one action. It is a request to attempt the action; application validation
and persistence belong in the handler.

```pax
<Group width=100% height=120px @submit=self.save>
    <Textbox width={100% - 96px} height=40px text=bind:self.title />
    <Button x=100% width=88px height=40px label="Save" submit=true />
</Group>
```

```rust
pub fn save(&mut self, _ctx: &NodeContext, event: Event<Submit>) {
    event.stop_propagation();
    let title = self.title.get();
    // Validate and persist title here.
}
```

The Textbox's bound value is current before the handler runs. Submission bubbles
through template parents. Call `stop_propagation()` in the owning handler, even
when validation fails, so an ancestor form does not also handle the request.

Single-line Textbox submits on Return on web, iOS/iPadOS, and macOS. Multiline
Return inserts a newline. IME confirmation, held-key repeats, blur, and
`@textbox_change` do not submit. Submission leaves focus and the keyboard unchanged.

Windows, Linux, and Android do not yet emit Textbox submission on Return.
Use an explicit `submit=true` button or `ctx.submit()` on those targets.

Buttons submit only with `submit=true`, after delivering `@button_click`.
Calling `prevent_default()` on the click suppresses submission;
`stop_propagation()` only stops the click from bubbling. Put the action in
`@submit` to avoid performing it twice.

`Submit` carries the originating node's ID and a trigger: `Return`, `Button`,
or `Programmatic`. `NodeContext` describes the node receiving the event.

Custom controls can call `ctx.submit()`. It queues a submission from the
context's node for the end of the tick, using values current at delivery.
If the source has been removed, the request is discarded.

## Do application work

Handlers can validate input, update properties, and use Rust libraries. Share
ordinary Rust methods when several interactions perform the same work.

For example, let the right arrow key advance the panel as well as the button.
Replace the original `impl Notes` containing `advance` with:

```rust
impl Notes {
    fn advance_progress(&mut self) {
        let next = (self.progress.get() + 0.25).min(1.0);
        self.progress.set(next);
    }

    pub fn advance(&mut self, _ctx: &NodeContext, _event: Event<ButtonClick>) {
        self.advance_progress();
    }

    pub fn key_down(&mut self, _ctx: &NodeContext, event: Event<KeyDown>) {
        if event.keyboard.key == "ArrowRight" && !event.keyboard.is_repeat {
            self.advance_progress();
            event.prevent_default();
        }
    }
}
```

Keep `rename` and any other methods in their existing `impl` blocks. Add the
keyboard binding to the template's `@settings` block, or create that block if
there is none:

```pax
@settings {
    @key_down: key_down
}
```

The `is_repeat` check limits this action to the initial key press. On web,
try it while focus is outside the Textbox and other native controls. The
keyboard dispatch and default-prevention boundaries are explained below.

Handlers run synchronously on the UI thread and cannot be `async fn`.
Keep them short. Start [asynchronous work](#asynchronous-work) for network
requests or lengthy operations, and use properties for loading, result, and
error states. See [Routing](routing.md) for navigation and
[Animation & Motion](animation-motion.md) for transitions.

## Component lifecycle

Some work follows the lifetime of a component rather than an input event.
Pax recognizes public lifecycle methods on its Rust implementation:

| Method | When it runs | Typical use |
| --- | --- | --- |
| `on_mount` | When the component mounts | Install computations or subscriptions that need established bindings or context |
| `on_tick` | On runtime ticks while the component is active | Advance an application simulation or other time-driven logic |
| `on_pre_render` | After tick handlers, in the pre-render phase | Synchronize work that must follow that tick's updates |
| `on_pre_unmount` | Before the node or its children are torn down | Return borrowed nodes while their mounted state is intact |
| `on_unmount` | When the component is removed from the mounted tree | Release application-owned registrations or finish mounted work |

Lifecycle methods take `&mut self` and `&NodeContext`, without an `Event`
argument. For a small way to observe the panel's lifetime, add:

```rust
impl Notes {
    pub fn on_mount(&mut self, _ctx: &NodeContext) {
        log::info!("Notes mounted");
    }

    pub fn on_unmount(&mut self, _ctx: &NodeContext) {
        log::info!("Notes unmounted");
    }
}
```

On web, open the app with `?pax_log=info` to see these messages in the browser
console. The unmount message appears when Pax removes the component from the
tree, for example through a template conditional. It is not a guarantee of
cleanup on browser or process termination.

If Notes already has an `on_mount`, add the new work to that method. The
[computed-property example](state-properties.md#computed-properties) uses
mount to establish a derived label. Ordinary initial values can live in
`Default`; mount is useful for setup that needs the mounted context or
property connections. Do not assume that all children have finished mounting
or measuring when the parent's mount handler runs.

During [resumable web startup](how-pax-runs.md#resumable-startup-on-web),
children can mount across browser frames. A child removed before attachment
receives neither mount nor teardown callbacks. A mounted child's teardown can
wait for its exit transition. Its mount handler and property reads can run
before it appears or accepts input.

A component mounted later reads the current shared state when its subscription
first evaluates, including changes made by already-mounted controls. Browser
yields are not application tick boundaries.
The short names `mount`, `tick`, `pre_render`, `pre_unmount`, and `unmount` are also recognized.
When both forms exist, the `on_*` name is selected. To use a different method
name, bind it explicitly, for example `@mount: initialize` in `@settings`,
with a public `initialize(&mut self, ctx: &NodeContext)` method. An explicit
binding replaces automatic selection for that lifecycle event.

Use computed properties or mount-time subscriptions for work that depends only
on property changes, such as resizing an artboard when its bounds change. A
pre-render callback runs every active tick even when its inputs are unchanged.

Lifecycle bindings also work inline on a child element:

```pax
<Group width=100% height=120px @mount=self.panel_mount>
    <Text width=100% height=100%>{self.title}</Text>
</Group>
```

```rust
impl Notes {
    pub fn panel_mount(&mut self, ctx: &NodeContext) {
        log::info!("{}: panel mounted at {:?}", self.title.get(), ctx.bounds_self.get());
    }
}
```

Here `self` is Notes and `ctx` describes the Group. Subscriptions and async work
started through `ctx` belong to that child's lifetime. The binding can run
alongside a child's own lifecycle methods; it does not replace them or bubble.
Moving the child does not change which Rust component owns the handler.

Suspended nodes skip tick and pre-render handlers. Their mount and unmount
handlers still follow the node's mounted lifetime.

`on_tick` is driven by the runtime, with no fixed frame-rate guarantee. Use
elapsed time for behavior that should progress at a stable real-time rate;
`ctx.elapsed_frames` and `ctx.elapsed_millis` expose the runtime's clocks.
For ordinary visual transitions, start with the facilities in
[Motion](animation-motion.md).

Register [subtree stores](components-composition.md#shared-state-farther-down-the-tree)
in the provider's own mount handler with `ctx.provide_store(...)`.
Final unmount clears stores and subscriptions. Clean up other application-owned
resources yourself. [Exit transitions](components-composition.md#conditional-content)
can delay final unmount.

### Find and move existing nodes

Use `ctx.app_root()?` to address content outside the current component. Queries
follow the current destination tree, cross component boundaries, and accept
Pax ID, class, and type selectors. Chain queries to narrow a destination:

```rust
fn put_logo_in_nav(ctx: &NodeContext) -> Result<(), NodeError> {
    let root = ctx.app_root()?;
    let logo = root.query("#logo").one()?;
    let destination = root.query("#nav").query("#logo_container").one()?;
    logo.move_to_append_child(&destination)
}
```

The destination can be a `Group` in a [fixed Overlay](compositing-effects.md#fixed-overlays).
Queries return ordered snapshots. `one()` requires exactly one match; use
`nth(index)`, `len()`, `index_of(&node)`, or `all()` to inspect other results.
These methods return errors for invalid selectors or expired references.

For repeated content, narrow with `.key("item-id")` or `.key(42_i64)`.
String and integer keys are distinct. An iteration can have several roots,
so combine a key with a selector before calling `one()`.

The moved node is the receiver of each operation:

| Operation | Destination |
| --- | --- |
| `node.move_to_insert_before(&sibling)` | Immediately before an active sibling |
| `node.move_to_insert_after(&sibling)` | Immediately after an active sibling |
| `node.move_to_append_child(&parent)` | After the parent's active content children |
| `node.move_to_insert_child(&parent, index)` | Final zero-based content index, after removing the moving node from that sequence |
| `node.move_to_home()` | The declaration's current placement, including repeat reordering |

An index equal to the remaining child count appends. Invalid indices, cycles,
and cross-application moves fail without changing placement. Destinations must
be `Group` or `Overlay`; put a Group inside other containers. Control-flow
wrappers, mask-source nodes, and Overlay roots cannot themselves be moved.
Moves affect the running interface, leaving the authored template unchanged.

A live move adopts the destination's coordinate system, percentage sizing,
clipping, scrolling, and opacity. It preserves the component instance, private
state, and authored expression/event ownership. To ease the current footprint
toward the destination's layout, configure the move:

```rust
logo.animated(Duration::Milliseconds(480.into()), EasingCurve::InOutQuad)
    .move_to_append_child(&destination)?;
```

An interrupted move continues from its current visible position toward the
new destination. It interpolates the projected 2D footprint. Zero-size or
singular starting geometry is rejected.

Across an Overlay boundary, the moving subtree temporarily appears above the
higher participating Overlay, while layout and queries already use its new
parent. Its own clips and effects remain active. The destination's ancestor
clipping, opacity, and scrolling apply when the animation settles.

### Return visitors before unmounting

The original declaration owns a moved node's lifetime. If its new host
unmounts, the moved subtree loses its component state, subscriptions, and native
elements. The original owner can retrieve it through `ctx.detached_nodes()` and
move it home or elsewhere, starting a fresh mount. Removing the original
declaration permanently invalidates those handles.

Return visitors before their host disappears to preserve their mounted state:

```rust
impl FixedNav {
    pub fn on_pre_unmount(&mut self, ctx: &NodeContext) {
        if let Ok(visitors) = ctx.visiting_nodes().all() {
            for node in visitors {
                // Home may already be ending during whole-application teardown.
                let _ = node.move_to_home();
            }
        }
    }
}
```

`visiting_nodes()` finds externally declared nodes hosted in this component's
subtree. `detached_nodes()` finds abandoned transfers declared by this component.
Both return snapshots you can iterate while moving nodes.

`on_pre_unmount` runs before descendant teardown, after any exit transition.
Use `on_unmount` for final cleanup. Web moves retain DOM elements, but preserving
focus and selection requires browser support for `Element.moveBefore`.
Apple first-responder behavior is not yet verified.

Try the [overlay-transfer fixture](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/overlay-transfer)
with `pax-cli run --path examples/fixtures/overlay-transfer --target web`, or
read it with `pax-cli docs examples overlay-transfer`.


## Dispatch custom events

A reusable control can report an application-level action such as “advance,”
“save,” or “dismiss.” Its caller chooses how to respond. Use
`NodeContext::dispatch_event` to connect that named action to a handler on the
caller.

Consider an Advance control whose internal Button should ask Notes to update
progress. Add this declaration to `lib.rs`, keeping the existing
`use pax_kit::*;` import:

```rust
#[pax]
#[inlined(
    <Button width=100% height=100% label="Advance"
        @button_click=self.activate
    />
)]
pub struct AdvanceButton {}

impl AdvanceButton {
    pub fn activate(&mut self, ctx: &NodeContext, _event: Event<ButtonClick>) {
        ctx.dispatch_event("advance")
            .expect("AdvanceButton requires an @advance binding");
    }
}
```

The internal Button calls `activate`, which dispatches the custom name
`"advance"`. Choose an action name distinct from built-in event names.

Replace the panel's original Button in `lib.pax` with:

```pax
<AdvanceButton x=24px y=76px width=160px height=28px
    @advance=self.advance_from_control
/>
```

Add the receiver to Notes:

```rust
impl Notes {
    pub fn advance_from_control(&mut self, _ctx: &NodeContext) {
        self.progress.set((self.progress.get() + 0.25).min(1.0));
    }
}
```

Pressing the Button queues `advance`, then Pax calls
`Notes::advance_from_control`. The reusable control reports the action;
its caller owns the response.

### Context and receiver

`dispatch_event` uses the emitting handler's context to find the containing
component, `AdvanceButton` here. Its invocation supplies the `@advance` binding.
The receiver's `self` is Notes, and its context describes the AdvanceButton
invocation.

Custom events connect a component to its caller. They do not bubble or
broadcast. Bind them inline; custom names are not supported in `@settings`.
A root component has no outer caller to receive them.

### Delivery and data

`dispatch_event` returns `Result<(), String>`. A missing receiver is an error.
Success means the callback is queued for the end of the tick, so do not assume
it has already changed state when dispatch returns. Use `expect` only when
the binding is required by the control's contract.

Custom callbacks take `&mut self` and `&NodeContext`, without an `Event<T>`
payload. Pass data through properties or shared state. The receiver reads it
at delivery time; preserve separate values if several queued actions need
different data.

Dispatching a custom event does not stop the original Button event from
bubbling. Avoid binding the same action to both paths. See
[Component actions](components-composition.md#component-actions) for reusable
component interfaces.

## Event delivery

The remaining sections are useful when interactions span several elements,
share shortcuts, or depend on pointer geometry.

### Targeting and propagation

Pointer input targets the topmost eligible node. Earlier siblings appear on
top, as described in [Element order](template-language.md#element-order).
Clipping, including rounded Scroller corners, also limits hit targets.
Native controls can send events directly to their corresponding node.

Common pointer and control events then *bubble* through template parents.
Each node runs its handlers with its own context. Call
`event.stop_propagation()` to stop before the next parent; other handlers on
the current node still run.

The path follows template ancestry, which can differ from visual placement.
Slotted children inside `if` or `for` still bubble to their template component;
the visual slot container need not be on that path. Propagation includes click,
tap, and control events such as `@submit`. The stop flag is shared by cloned
event wrappers and is independent of default prevention.
`@mouse_over` and `@mouse_out` stay local. Keyboard events use the global
delivery described below.

### Default actions

`event.prevent_default()` asks the platform to suppress its default response,
such as scrolling for an arrow key. It does not stop Pax handlers or bubbling.
Likewise, stopping propagation does not cancel a default action.

Web wheel listeners are passive by default. To let a handler cancel scrolling
or wheel-driven zoom, set `wheel_events = "cancellable"` under
`[package.metadata.pax.web]`, or pass `wheelEvents: "cancellable"` to `Pax.init_web`.
This makes the browser wait for synchronous handlers and applies to the whole
mount. See [Wheel input policy](scrolling-viewports.md#wheel-input-policy).

Web touch-start, touch-end, and touch-cancel listeners are also passive.
On Windows/Linux, mouse handlers cannot cancel native editing, selection,
or scrolling. Use the target's documented keyboard and wheel behavior rather
than assuming default prevention can take over any native interaction.

### Wheel input and scrolling

`@wheel` reports input, which may not move content: a Scroller could already
be at its limit. Dragging a scrollbar, touch scrolling, and momentum can also
move content without wheel events.

Bind `scroll_pos_x` and `scroll_pos_y` to observe actual movement. A native
Scroller also reports movement through `@scroll`; outside a Scroller, that
event may describe raw input. Avoid accumulating wheel deltas into a separate
copy of the scroll position.

See [Position versus scroll events](scrolling-viewports.md#position-versus-scroll-events)
for target behavior and the [native-wheel fixture](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/native-wheel)
for nested scrolling and cancellation.

### Keyboard delivery

`@key_down`, `@key_up`, and `@key_press` are supported on web, macOS,
iOS/iPadOS with a hardware keyboard, and the alpha Windows/Linux hosts.
Events dispatch across the mounted tree, so gate shortcuts on the active
view or mode when only one component should act.

On web, ordinary keys reach Pax while its mount has focus. Native text controls
keep text input. Escape also reaches Pax handlers from controls inside the
mount, except during IME composition, so a modal can dismiss while editing.

Standalone native hosts initially focus the Pax canvas. Click rendered content
to return focus after using a native control. Embedded Apple mounts preserve
the host's focus. Native text controls keep their own keyboard and IME handling.
Losing canvas focus releases held keys through `@key_up`.

`event.keyboard.key` contains a character or a name such as `Enter`, `Escape`,
or `ArrowLeft`. Modifiers use `ModifierKey::{Shift, Control, Alt, Command}`.
Check `is_repeat` for actions that should run only on the initial press.

On Apple targets, `prevent_default()` suppresses forwarding to the next native
responder. On Windows/Linux, it suppresses toolkit handling of the canvas key.
Cancelling native `@key_down` also suppresses `@key_press`. Prefer
`@key_down`/`@key_up` for shortcuts and held-key state, and use native text
controls for IME composition and software keyboards. See
[Accessibility](accessibility.md#focus-and-keyboard-interaction) for focus and keyboard navigation.

## Events and coordinates

Mouse, touch, and wheel positions use Pax's window coordinate space. An interaction
inside a translated, scaled, rotated, or scrolling node needs local
coordinates. Use `ctx.local_point` to convert through the node handling the
event.

For example, add a pad below the title editor:

```pax
<Rectangle x=24px y=320px width=320px height=100px
    fill=rgb(220, 216, 206) corner_radius=12
    @mouse_move=self.track_mouse
/>
```

Import `Point2` alongside the existing `pax_kit` import and add this handler:

```rust
use pax_kit::math::Point2;

impl Notes {
    pub fn track_mouse(&mut self, ctx: &NodeContext, event: Event<MouseMove>) {
        let local = ctx.local_point(Point2::new(event.mouse.x, event.mouse.y));
        self.progress.set(local.x.clamp(0.0, 1.0));
    }
}
```

Moving across the pad maps its left edge to zero progress and its right edge
to one. `local_point` returns normalized coordinates: `(0, 0)` at the local
origin and `(1, 1)` at the opposite corner. Multiply by `ctx.bounds_self.get()`
when you need local layout units.

The conversion accounts for transforms and ancestor scrolling. It also works
for projected [3D surfaces](2d-and-3d.md#rotating-flat-surfaces-in-3d).
A transform or camera change does not itself generate a pointer move or change
an existing capture target.

`ctx.raycast(point, false)` returns hits at a window-space point, front to back,
without dispatching events or acquiring capture. Zero opacity alone does not
disable input; use `_raycastable=false`. Raycasts respect clipping and
[custom hit shapes](primitives.md#input-geometry). They do not advance a frame;
a newly introduced 3D depth can require the next tick before hit ordering reflects it.

### Wheel input

Wheel positions use window coordinates. `delta_x` and `delta_y` are positive
rightward and downward; their magnitude varies by platform and device.
For a custom adjustment, convert the delta to a useful value and request default
prevention to keep an ancestor Scroller from moving:

```rust
pub fn adjust(&mut self, _: &NodeContext, event: Event<Wheel>) {
    event.prevent_default();
    self.value.set((self.value.get() + event.delta_y * 0.002).clamp(0., 1.));
}
```

Bind this with `@wheel=self.adjust`. On web, enable the
[cancellable wheel policy](#default-actions) for default prevention to work.
Wheel input follows the current hit node independently of mouse-drag capture.

### Mouse sequences and capture

On web and Apple targets, a mouse press captures its hit node for that button.
Move and release events keep targeting that node, even outside its bounds,
with normal bubbling. Hover still follows the physical pointer, so do not
end a drag on `@mouse_out`.

Release or cancellation ends capture. Unmounting the target discards the
remaining sequence. A click requires a matching press and release over the
same node; releasing over another control does not activate it.

On web, a press on painted content covering a native control belongs to the
painted content for the whole gesture, even if that content closes before release.
Releasing over an exposed button underneath does not activate it; a fresh press
can activate it normally.

On macOS, Textboxes forward press, release, and qualifying clicks while AppKit
handles selection. They do not stream intermediate `@mouse_move` events.
An interrupted selection-tracking loop releases capture with `@mouse_cancel`.

Clear drag state in both `@mouse_up` and `@mouse_cancel`. Web sends cancellation
on focus loss or a missed release. Apple hosts do not yet emit equivalent
focus-loss cancellation. Capture routes delivered coordinates; it does not
lock the cursor or provide movement beyond screen edges.

### Touch sequences and capture

Use `@touch_start`, `@touch_move`, `@touch_end`, and `@touch_cancel` for custom
touch interactions. Payloads include positions, deltas, and identifiers.
Retain the identifier your interaction accepts.

The primary touch captures its initial hit node. Move, end, and cancel events
continue there, with normal bubbling, even outside its bounds. This does not
provide a general multi-touch gesture recognizer.

Clear pressed or dragging state on both end and cancel. Cancellation never
produces a tap. Use `@click` or `@tap` for activation and the lower-level events
for transient feedback.

If a control handles both raw touch and mouse releases, a browser can send
compatibility mouse events after a tap. Increment Cube calls
`event.prevent_default()` on the **handled touch end** so a single tap cannot
increment twice. It leaves touch start and drag events alone so the page can
still scroll when a swipe starts on the cube.

### Touches inside a Scroller

On iOS/iPadOS, custom content inside a native Scroller receives touch start,
move, and end events even during scrolling. A recognized scroll prevents tap
activation. Use end/cancel to clear feedback and `@click` or `@tap` to activate.

The innermost Scroller owns the sequence. Native controls retain their own
actions. `local_point` includes the scrolling transform, keeping coordinates
relative to the child as it moves. On web, a touch that moves beyond the tap
tolerance also produces no activation.

## Application setup

Use a root initializer for startup configuration and dependencies. Select it
in `runnable!`:

```rust
use pax_kit::*;

pax_kit::runnable! { root: crate::Notes, init: init_notes }

#[pax]
#[file("lib.pax")]
pub struct Notes { pub title: Property<String> }

fn init_notes(cx: &InitContext) -> AppResult<Notes> {
    let _target = cx.target;
    Ok(Notes { title: Property::new("Field notes".into()) })
}
```

The initializer runs once on the UI thread. Pax mounts the value it returns.
Without `init:`, the root uses `Default::default()`. `InitContext` supplies
target facts; viewport bounds become available after mounting.

Keep initialization quick. Return a loading state and start asynchronous work
for data the app needs. Pax does not create an async runtime automatically.
See [Entry and mounting](targets-build-deploy.md#entry-and-mounting) for native
and web entry points.

<a id="services-and-application-lifetime"></a>

### Dependencies and application lifetime

Keep dependencies in ordinary Rust fields, constructor inputs, or component
stores. Use `#[pax(rust)]` for a field that should stay outside the template
value system. It still needs the component's `Clone`, `Debug`, and `Default`
behavior; `Option<Rc<Resources>>` is useful for initializer-supplied resources.
These fields cannot be bound from templates.

| Owner | Suitable state | Lifetime |
| --- | --- | --- |
| Component properties | Presentation and interaction state | Component instance |
| Lexical local store | Dependencies shared within a subtree | Providing node |
| Initialized root fields | Configuration, clients, shared state, executor clients | Application instance, across child remounts |

Use [component stores](components-composition.md#shared-state-farther-down-the-tree)
to share dependencies with descendants. `ctx.application()` provides weak
lifetime and cancellation access, without keeping a closed application alive.

<a id="managed-service-shutdown"></a>

### Executor and resource shutdown

Closing an application cancels scoped work, unmounts its tree, and starts
executor cleanup. The root and its dependencies remain allocated until cleanup
finishes. Rust destructors must return promptly; Pax cannot make a blocking
`Drop` asynchronous. See [Managed shutdown](api/pax-runtime-api/application_shutdown.md)
for shutdown integration.

## Asynchronous work

Event handlers start work and return so input and rendering can continue. Pax
tracks work against an application, node or operation lifetime and wakes the UI
when results are ready. Do not poll a channel from `@tick` or block the UI loop
with `Runtime::block_on`.

### Set up Tokio

Add the adapter under the application's native dependencies:

```toml
[target.'cfg(not(target_arch = "wasm32"))'.dependencies]
pax-tokio = "0.39.1"
tokio = { version = "1", features = ["rt-multi-thread", "time", "net"] }
```

You construct and configure the exact runtime. The adapter does not initialize
another Tokio instance. In a native root initializer:

```rust
fn init_notes(cx: &InitContext) -> AppResult<Notes> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let executor = pax_tokio::Executor::owned(runtime, cx.lifetime())?;
    Ok(Notes {
        title: Property::new("Loading".into()),
        executor: Some(executor),
    })
}
```

For this variant, add `#[pax(rust)] pub executor: Option<pax_tokio::Executor>`
to `Notes`. A synchronous handler can then use that explicitly supplied client:

```rust
impl Notes {
    pub fn load_title(&mut self, ctx: &NodeContext, _: Event<ButtonClick>) {
        self.executor.as_ref().unwrap().for_node(ctx).unwrap()
            .spawn_into(&self.title, async {
                tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                "Ready".to_owned()
            }).unwrap();
    }
}
```

Bind a Button's `@button_click=self.load_title` to try it. Construct Tokio I/O
and timers inside the async block, where its executor is active. UI callbacks
do not implicitly enter Tokio; free-standing `tokio::spawn` in such a callback
is not the integration pattern. The portable Workbench selects the appropriate
executor through a target-specific module.

### Choose ownership and result delivery

`spawn_into` publishes its return value to the supplied property. Cancellation
or unmount prevents late results from overwriting it. Keep the returned
`TaskControl` to cancel work or observe its status; dropping the handle does
not cancel the task.

`for_node(ctx)` uses the exact node in the context. In an inline button handler,
that is the button. For component lifetime, retain a scope from the component's
`on_mount`. Use `for_application(&app)` for work that should survive child
unmounts. Native futures must be `Send + 'static`; keep `NodeContext`,
`LocalProperty`, and `Rc` values on the UI thread.

For replaceable requests, call
`owner.replace(&mut previous, &result, loading_state)`, then pass its scope to
`executor.for_scope(scope)`. Replacement revokes the previous request before
setting the new loading state, so an old result cannot overwrite the new one.

Raw shared `Property` clones captured by `spawn` remain writable after scope
cancellation. Use `spawn_into` or a scope's guarded publisher when cancellation
must prevent further writes.

Use `spawn_with_completion(future, callback)` to update local state on the UI
thread after work finishes. For ordinary threads or callback APIs,
`scope.completion(callback)` provides a transferable, single-use endpoint.

Use `scope.channel(capacity, callback)` for ordered messages. Keep the returned
`UiSubscription`; dropping it closes the channel. Producers can use `try_send`
to handle `Full`/`Closed` errors, or await `send` for capacity. Closing the
lifetime can discard messages awaiting delivery. Keep UI callbacks short.

Task panics are reported separately from ordinary `Result<T, E>` failures in
unwinding builds. With `panic=abort`, including typical browser builds, a panic
terminates execution.

### Runtime ownership and target limits

`Executor::owned` takes ownership of a multithread Tokio runtime.
`Executor::borrowed(handle, lifetime)` leaves ownership with your code, which
must keep the runtime running through cleanup. Started `spawn_blocking` jobs
cannot be forcibly aborted; keep them bounded and cooperate with cancellation.

Scoped tasks created during initialization or mounting wait for host activation.
Template hot reload preserves root dependencies; node unmounts cancel their
scopes. Tasks spawned directly through the raw Tokio handle bypass Pax's tracking
and cancellation.

On web, construct `pax_web_async::Executor::new(cx.lifetime())?` with a Wasm-only
dependency. It offers the same bound task helpers. Browser futures run on the
browser thread, may be non-`Send`, and use browser timers and fetch. Their I/O
implementations must release or abort external resources when cancelled.

Backgrounding, browser suspension, and abrupt termination can interrupt work
without cleanup. Native networking also needs platform permissions, including
[macOS network entitlements](targets-build-deploy.md#apple-property-lists-and-entitlements)
when sandboxed. The Async Workbench README records tested targets and build modes.



## Read further

Continue with [Components & Composition](components-composition.md) for
reusable component interfaces, shared state, and custom event contracts.
