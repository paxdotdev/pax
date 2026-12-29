# Scrolling and Viewports
<!-- summary: Size scrollable content, bind its position, and build paged or scroll-driven interfaces. -->
<!-- tags: scrolling, viewports, scroller, carousel, snapping, autosize -->
<a id="scrolling--viewports"></a>

A list of notes, a horizontal shelf, and an illustrated story all need a way
to show content that extends beyond the available space. `Scroller` gives
that content a viewport, clips it at the edges, and connects it to the
platform's native scrolling behavior.

The scroll position is also a property. You can use it to return to the top,
show reading progress, or move through an animation as the reader explores.

This chapter builds on [Layout](layout-responsiveness.md) and
[property handles and bindings](state-properties.md#property-handles). For Rust handlers,
see [Event Handling](event-handling-rust.md).

## Viewport, content, and position

A Scroller has three related sets of dimensions:

| Property | Meaning |
| --- | --- |
| `width`, `height` | The visible viewport, placed by ordinary Pax layout |
| `scroll_width`, `scroll_height` | The extent of the scrollable content pane |
| `scroll_pos_x`, `scroll_pos_y` | The offset into that pane, as numeric pixel values |

Here is a 240-pixel-tall viewport onto 720 pixels of notes. Paste this into
`src/lib.pax` in a project whose Rust main component imports `pax_kit::*`:

```pax
<Scroller x=24px y=24px width={100% - 48px} height=240px
    scroll_width=100% scroll_height=720px corner_radius=16>
    <Group width=100% height=720px>
        for i in 0..4 {
            <Group y={(i * 180)px} width=100% height=180px>
                <Text x=20px y=20px width={100% - 40px} height=40px
                    style={font: "Arial", font_size: 24px, fill: rgb(36, 54, 47)}>{"Field note " + (i + 1)}</Text>
                <Rectangle x=8px y=8px width={100% - 16px} height=164px
                    corner_radius=12 fill=rgb(225, 234, 220) />
            </Group>
        }
    </Group>
</Scroller>
```

Increasing `scroll_pos_y` moves the visible window farther down the content;
the notes move upward on screen. At rest, the vertical range here is
`0` through `720 - 240 = 480` pixels. If the content fits inside the
viewport, there is no travel on that axis. Platform overscroll and bounce
can temporarily present the edges differently.

Content that is smaller than the viewport keeps its origin at the viewport's
top-left corner; the native host does not center the pane. Use ordinary child
layout to center content when that is the intended design.

`scroll_height=300%` would also describe 720 pixels for this viewport:
percentages on the scroll extent are relative to the Scroller's own viewport.
The extent establishes how far you can scroll; it does not stretch the child
tree to that size. A direct child at `height=100%` still receives the
viewport-height layout frame. The explicit 720-pixel Group above gives its
descendants a content-sized coordinate space.

These dimensions and offsets are in the Scroller's local, unscaled coordinates.
For example, putting the 240/720-pixel example inside a `scale=50%` Group
halves its on-screen size, but its vertical scroll range remains 480 local
pixels. On web, the declared content pane bounds browser scrollable overflow;
transformed native overlays do not add empty travel beyond that extent.

Scroller does not paint a background. Place painted content inside it, or a
background sibling behind it, depending on which should move. Earlier Pax
siblings appear in front; that is why each note's Text precedes its Rectangle.
`corner_radius` is a numeric pixel radius for the viewport clip. Pointer and
wheel targeting use the same rounded boundary: a point in a cut-off corner
does not target that Scroller or its clipped descendants. An eligible element
behind it can receive the event instead.

### Document scrolling on the web

On a standalone Pax page, the browser document scrolls by default when a
root Scroller fills the window from the top left, clips its content, and
has vertical travel only. For example, a top-level Scroller with
`width=100% height=100% scroll_width=100% scroll_height=300%` gives the
document two viewport heights of travel. Bind
[`scroll_pos_y`](#read-and-set-the-scroll-position) as usual. Siblings
outside the Scroller stay in viewport space.

When only the document scroll position changes, Pax can reuse the hit
regions of unchanged elements. It applies the current scroll offset when
testing a pointer against the document. A fixed sibling still receives
input at its position in the window.

For a scroll-driven animation, reserve travel in the Scroller and bind
the timeline to `scroll_pos_y`. Place the stage in an
[Overlay](compositing-effects.md#fixed-overlays) so the browser scrolls the
document without moving the stage. The stage keeps the
[root camera](2d-and-3d.md#controlling-the-root-camera). Buttons, text selection
and form fields on it can still receive input. Put controls that should ignore
the camera, such as a scroll hint, in an earlier `<Overlay screen_space=true>`.

Nested Scrollers, smaller panels, rounded or tilted viewports and regions
with horizontal overflow keep their own scroll positions. This includes
fixed-width content that would overflow once the page scrollbar appears.
If resizing moves scrolling between the document and the root Scroller,
Pax preserves the current offset within the new range.
[Embedded web apps](targets-build-deploy.md#mount-in-an-existing-application)
keep scrolling inside their host by default.

### Rendering density

Web vector surfaces target the browser's device-pixel ratio at their
presented scale, including inside Scrollers. For example, a 1,000-unit-wide
Scroller inside `scale=50%` appears 500 CSS pixels wide. On a 2× display it
needs about 1,000 backing pixels. This applies to WebGPU and the Vello CPU
fallback; native text uses the browser's rasterization.

Pax divides large panes into smaller surfaces and prepares a bounded region
around the viewport. Becoming scrollable does not opt content into lower
resolution. Backend surface limits can still force a resolution fallback,
reported by a console warning and `data-pax-resolution-fallback` on the canvas.

On the Web, a nearby nested Scroller containing only native elements, such
as selectable text, can become ready before it enters view without taking
a canvas slot. Its ancestor clips still apply. The browser controls when
the text is painted.

When a projected Web surface shrinks, Pax normally waits for its scale
to stay steady for 500 ms before allocating fewer pixels. On desktop
Chrome with WebGPU, a nested scroller can keep its existing grid for up
to 750 ms while an ancestor is scrolling.
This helps a pane that zooms back in as it approaches the viewport.
An increase in resolution takes effect immediately.

On iPhone Safari with WebGPU, a scroller can return at the current scale sooner if
it gave up all drawing surfaces and reusable images. A parked canvas, a
new allocation or a displayed sibling keeps the usual delay. If the visible
area cannot fit, Pax can release the extra resolution and retry on the
same turn.

A [root camera](2d-and-3d.md#controlling-the-root-camera) changes the presented
view without changing local scroll extents or offsets. On the web, a fixed
sibling of a document Scroller stays in viewport coordinates, including any
nested Scrollers in that sibling. You can bind its animation to the document
scroll position while keeping its projected content in view. Scaling or
perspective can increase rendering cost. Test the scene at the sizes and pixel
densities you intend to support.

## Autosized Scrollers

For a document that grows as you add content, let Scroller measure its pane:

```pax
<Scroller x=24px y=24px width={100% - 48px} height=240px
    scroll_width=100% autosize=true corner_radius=16>
    <Stacker width=100% autosize=true gutter=12px>
        for i in 0..5 {
            <Text width=100% height=80px
                style={font: "Arial", font_size: 24px, fill: rgb(36, 54, 47)}>{"Measured note " + (i + 1)}</Text>
        }
    </Stacker>
</Scroller>
```

The stack measures five 80-pixel children and four 12-pixel gutters. Scroller
uses that 448-pixel content height while its viewport remains 240 pixels tall.
Changing the children or their measured sizes updates the scrollable extent.

A Scroller contributes its **viewport** to ancestor autosizing. The example
above occupies 240 pixels in an outer vertical Stacker, even though its content
is 448 pixels tall. Changing the content updates the inner scroll range without
expanding the surrounding layout.

`autosize=true` on Scroller manages the **vertical content extent** by default.
Horizontal size continues to use `scroll_width`; `autosize_x=true` opts into
horizontal measurement. `autosize_y=false` turns off vertical measurement even
when `autosize=true`.

On a measured axis, Scroller uses its resolved content measurement in preference
to `scroll_height` or `scroll_width`; the explicit value is a fallback if that
measurement cannot be resolved. The public size property remains the input,
so reading `self.some_scroll_height` does not automatically give you the
measured result. This differs from asking a container to measure its own
outer dimensions.

Give measured content a useful starting point: concrete row heights, text
measurement, or an autosized stack. Avoid making an expanding document depend
only on `height=100%`. Font loading and native measurements can change the
settled extent. [Layout's autosize section](layout-responsiveness.md#autosize)
explains the shared measurement rules.

## Read and set the scroll position

Use `bind:` to share the Scroller's position with a component property. User
scrolling updates that property; setting it from Rust requests a new position.
This also gives buttons and visual indicators one place to read the state.

Initial offsets can come from bindings or a mount handler. Later property
writes request a new position, including during a gesture. Keep destinations
within the available travel and avoid repeatedly restoring a saved offset
while the person is scrolling.

For a responsive document, derive destinations from current layout and content.
For example, center a two-dimensional pane with
`(content extent - viewport extent) / 2` on each axis, updating the offsets
alongside the content extent when zooming.

In `src/lib.rs`:

```rust
use pax_kit::*;

pax_kit::runnable! { root: crate::Example }

#[pax]
#[file("lib.pax")]
pub struct Example {
    pub scroll_y: Property<f64>,
}

impl Example {
    pub fn back_to_top(&mut self, _ctx: &NodeContext, _event: Event<ButtonClick>) {
        self.scroll_y.set(0.0);
    }

    pub fn last_note(&mut self, _ctx: &NodeContext, _event: Event<ButtonClick>) {
        self.scroll_y.set(480.0);
    }
}
```

In `src/lib.pax`:

```pax
<Button x=24px y=24px width=120px height=36px
    @button_click=self.back_to_top>Back to top</Button>
<Button x=156px y=24px width=120px height=36px
    @button_click=self.last_note>Last note</Button>
<Text x=24px y=72px width=280px height=28px
    style={font: "Arial", font_size: 18px, fill: rgb(36, 54, 47)}>{"Offset: " + self.scroll_y}</Text>

<Scroller x=24px y=120px width={100% - 48px} height=240px
    scroll_width=100% scroll_height=720px scroll_pos_y=bind:self.scroll_y>
    <Group width=100% height=720px>
        for i in 0..4 {
            <Text x=16px y={(i * 180 + 16)px} width={100% - 32px} height=80px
                style={font: "Arial", font_size: 24px, fill: rgb(36, 54, 47)}>{"Field note " + (i + 1)}</Text>
        }
        <Rectangle width=100% height=100% fill=rgb(225, 234, 220) />
    </Group>
</Scroller>
```

Use plain numbers for these offsets: `480.0`, rather than `480px`. Their Rust
type is `f64`; the extent properties use `Size` and accept `px` or `%`.

On web, native scrolling can move between application frames. Bound properties
and scroll handlers receive the latest observed position on the next
application frame. Intermediate observations may coalesce; the final position
is delivered when scrolling stops.

Writing a bound offset in `@pre_render` advances it at the application's
frame rate, which can be lower than the display's refresh rate. The Pax
website's feature gallery uses an internal web host for continuous motion.
The gallery sets the desired speed to zero on hover; the host yields to
native gestures and momentum even when a speed is requested. The public
`Scroller` takes positions, not a velocity.

If you drive offsets with a timer, pause it on wheel or touch input across
the whole viewport, including gaps between items. Keep it paused while
the bound offset changes, then resume from that offset after a quiet interval.
On the WebGPU presentation path, a new gesture supersedes an older
position-only command still waiting to be displayed on that scroller and axis.
This doesn't prevent your code from issuing a new command during the gesture.

Content shrinkage and viewport resizing can constrain the position. On Apple
hosts, a requested offset can become visible again when content regrows, unless
user scrolling or another write replaces it. On macOS, enlarging the viewport
also preserves that request. For example, if the notes above are scrolled to
480 and the viewport grows to 600 pixels, the visible offset becomes 120.
Hit testing and selection outlines follow the visible notes. Shrinking the
viewport back to 240 pixels restores the 480-pixel offset.

Linux reports the clamped offset after layout. If autosized content later grows,
Linux does not restore a saved offset that was already clamped.

### Position versus scroll events

`@scroll` sends an `Event<Scroll>` with `delta_x` and `delta_y`. It is a shared
delta stream used by wheel/touch input and native position notifications.
Use bound offsets for reading progress or a return position, rather than
building a second position by accumulating deltas.

Native position notifications describe movement that has already happened;
they are not a cancellable “before scrolling” hook. `@wheel` describes wheel
input, which is only one way to scroll. A handler can cancel the native wheel
default on macOS, Windows, and Linux. Web requires the opt-in below.
See [Event Handling](event-handling-rust.md) for binding and propagation.

### Wheel input policy

Web wheel delivery is passive by default in debug and release builds. Handlers
receive `@wheel`, but `event.prevent_default()` cannot stop browser scrolling
or wheel-driven zoom. For a custom interaction that must cancel that behavior,
opt in through Cargo metadata:

```toml
[package.metadata.pax.web]
wheel_events = "cancellable"
```

An embedded host can instead pass `wheelEvents: "cancellable"` to `Pax.init_web`;
the host option takes precedence. `"passive"` restores the default. This applies
to the whole mount, and makes the browser wait for synchronous event dispatch
before scrolling. Some browser events may still be noncancelable.

Cancellation does not cover keyboard, touch, or scrollbar gestures. To disable
travel on an axis, keep its content extent within the viewport. Apps relying
on wheel default prevention must select cancellable delivery explicitly;
the former `pax_wheel_passive` query switch is no longer read.

### A resizable two-dimensional graph

The canonical `calculator` example uses both scroll axes for a function plot.
Its visible graph grows with the LCD, while zoom changes the content pane
size. The important template relationship is:

```pax
<Scroller width={(self.graph_width)px} height={(self.graph_height)px}
    scroll_width={(self.graph_extent)px} scroll_height={(self.graph_extent)px}
    scroll_pos_x=bind:self.scroll_x scroll_pos_y=bind:self.scroll_y>
    <Group width={(self.graph_extent)px} height={(self.graph_extent)px}>
        <!-- Axes, labels, and bounded curve geometry share this coordinate space. -->
    </Group>
</Scroller>
```

The Rust component supplies the five numeric properties shown here. Zooming
changes the pane extent and offsets together, preserving the world-space center
where the finite boundary permits. Bound positions drive subsequent updates;
the application generates curve geometry for the visible viewport to keep
sampling work bounded.

Run `pax-cli run --path examples/calculator --target web` and switch to Graph.
Try `1/x`, pan, then resize the window. Calculate mode uses a separate vertical
Scroller for history, with a fixed editor outside it. New results set the bound
offset to the bottom; ordinary updates leave user scrolling in control.
The [example README](https://github.com/paxdotdev/pax/blob/main/examples/calculator/README.md)
documents the plotting controls and numerical limits.

## Horizontal regions and snapping

For a horizontal shelf, make `scroll_width` larger than `width` and keep the
vertical extent at `100%`. The same geometry works on both axes.

Snap positions add landing points. This strip contains three viewport-width
panels and snaps at their starts:

```pax
<Scroller x=24px y=24px width={100% - 48px} height=180px
    scroll_width=300% scroll_height=100%
    snap_positions_x=[0px, 100%, 200%] corner_radius=16>
    for i in 0..3 {
        <Group x={(i * 100)%} anchor_x=0% width=100% height=100%>
            <Text x=20px y=20px width={100% - 40px} height=48px
                style={font: "Arial", font_size: 24px, fill: rgb(36, 54, 47)}>{"Panel " + (i + 1)}</Text>
            <Rectangle x=6px width={100% - 12px} height=100%
                corner_radius=16 fill=rgb(225, 234, 220) />
        </Group>
    }
</Scroller>
```

Each panel uses `anchor_x=0%` so its percentage position locates its left edge.
Snap percentages resolve against the viewport on the corresponding axis.
`snap_positions_y` provides the vertical equivalent. Leave the lists empty
for continuous scrolling.

Web uses CSS scroll snapping; Apple and Windows use native snap endpoints.
Linux preserves GTK momentum, then snaps after a short settling period;
new input interrupts the snap. You can replace or remove snap positions and
resize the viewport. After a native snap, bound offsets report the new
position. A [resize that limits the scroll range](#read-and-set-the-scroll-position)
can temporarily leave the saved offset outside the visible range on Apple hosts.
Test momentum and settling on the platforms you support.

On web, a wheel, touch, or scrollbar movement can reach the viewport while a
frame containing an earlier programmatic scroll is still waiting to display.
When applying the delayed frame, Pax preserves the newer browser-reported
offset on that axis. Once the binding receives the new offset, application
code can move that axis again. A simultaneous command on the other axis
still takes effect.

### Carousel pages

`Carousel` packages page layout, content extents, and snapping. Each supplied
child becomes a page:

```pax
<Carousel x=24px y=24px width={100% - 48px} height=220px
    axis=CarouselAxis::Horizontal page_size=100% show_dots=true>
    <Rectangle width=100% height=100% fill=rgb(225, 234, 220) />
    <Rectangle width=100% height=100% fill=rgb(242, 218, 183) />
    <Rectangle width=100% height=100% fill=rgb(205, 224, 236) />
</Carousel>
```

Horizontal paging and `page_size=100%` are the defaults. Choose
`CarouselAxis::Vertical` for vertical pages, and bind `scroll_pos_x` or
`scroll_pos_y` when the application needs the position. `page_size` controls
each page's extent along the scrolling axis; its percentage is relative to
the Carousel viewport. With only one child, that page fills the viewport.

Dots are optional position indicators, hidden when there is only one page.
They are not clickable navigation controls. Provide explicit previous/next
buttons when your interface needs them, using the bound scroll position.

## Scroll-driven motion

Scrolling can reveal a drawing, turn a diagram, or carry a caption through
a sequence. Start with a normalized position:

`progress = scroll position / (content extent - viewport extent)`

Clamp the result to `0..1` and handle a zero-length scroll range. Then map
progress to the timeline's playhead range. The dimensions in the state
example give a travel of 480 pixels, so this addition to its `lib.pax` makes
a reading-progress bar. Add the Group before the Scroller and place the
timeline at the end of the file:

```pax
<Group x=24px y=104px width={100% - 48px} height=6px>
    <Rectangle id=reading_progress height=100% fill=rgb(56, 100, 78) />
    <Rectangle width=100% height=100% fill=rgb(210, 218, 206) />
</Group>

@timeline reading {
    duration: 100,
    playhead: {Math::min(1, Math::max(0, self.scroll_y / 480)) * 100},
    loop: false,
    #reading_progress {
        width: {
            0%: 0%, Linear,
            100%: 100%,
        },
    },
}
```

Here `duration: 100` defines the timeline's sampling range. There is no
running clock: scrolling backward samples earlier positions, and resting
leaves the bar still. A responsive version needs current viewport and content
measurements in place of the fixed `480` denominator. Keep the Scroller's
geometry independent of the decorative animation so the progress mapping
does not change its own scroll range.

For a single section, choose two alignments. For example, start when the
section's top reaches the bottom of the usable viewport and finish when
it reaches the bottom of the fixed navigation. Call the corresponding
scroll offsets `start` and `end`. Clamp `(scroll_y - start) / (end - start)`
to `0..1`. Recalculate those offsets from the stationary section after a
resize or inset change. Use zero while measurements are unavailable,
nonfinite or equal. This gives the same pose when you jump to a position,
restore a page there or scroll back to it.

The same playhead can drive several tracks. The canonical `scroll-garden`
example binds a vertical Carousel to a playhead for its articulated scenes.
[Animation and Motion](animation-motion.md#share-a-playhead) explains track
ownership, easing, and playback; [Drawing](drawing-styling.md#paths-and-svg)
owns Path and Handwriter reveals.

For a logo that leaves a Scroller and joins fixed navigation, the
`overlay-transfer` fixture uses the scroll position to move the same instance
into an additive Overlay. See [fixed Overlays](compositing-effects.md#fixed-overlays)
and [moving existing nodes](event-handling-rust.md#find-and-move-existing-nodes).

### Smooth a display value

A mouse wheel can move a playhead in large steps. To soften them, add a
second `Property<f64>` named `smoothed_scroll_y` to the component above and
bind it once in the mount handler.

```rust
pub fn on_mount(&mut self, _ctx: &NodeContext) {
    self.smoothed_scroll_y.replace_with(
        self.scroll_y.local().smooth(Duration::ms(90)),
    );
}
```

Use `self.smoothed_scroll_y` in the timeline's `playhead` expression. Keep
`scroll_pos_y=bind:self.scroll_y` on the Scroller. Use that original value
for measurements, restoration and threshold checks.

`LocalProperty<f64>::smooth` takes an explicit
[duration](animation-motion.md#imperative-easing). The first sample is
exact. Each observed change blends in over that duration, even during a
reversal. The changes overlap, so the display reaches the exact destination
one duration after the last change and stops following the clock. A zero
or negative duration passes changes through immediately.

Smoothing applies to all changes, including trackpad input and programmatic
jumps. To bypass it for reduced motion or hidden content, use
`smooth_while(Duration::ms(90), &enabled)` with a `LocalProperty<bool>`.
When `enabled` becomes false the display takes the current value immediately
and discards unfinished motion. Re-enabling starts from there.

### React to a threshold

A playhead samples a pose at each position. To start a timed animation on
entry, [watch a value](state-properties.md#watch-a-value) instead. For example,
suppose `fraction` measures the visible share of a stationary panel from 0 to
1, and `reading` is a boolean property on your component. In the mount handler,
use different thresholds for opening and closing.

```rust
let reading = self.reading.local();
ctx.watch(&fraction, move |_, visible| {
    let threshold = if reading.get() { 0.50 } else { 0.70 };
    reading.set_if_neq(visible >= threshold);
});
```

The first sample opens the panel if the page is restored at 75% visibility.
It stays open at 50% and closes below that point. Starting closed at 60%
leaves it closed. For a panel taller than the usable viewport, divide the
visible height by the smaller of the panel height and the usable height.
Wait for a valid measurement before treating zero as an exit.

For continuous motion, use the scroll position and current measurements
directly. A jump can skip a nearby interval entirely. Browser scrolling can
continue while the application thread is busy, so an application-driven
transfer can lag behind it.

## Observe viewport proximity

Bind `@viewport_proximity_enter`, `@viewport_proximity_change`, and
`@viewport_proximity_exit` to prepare nearby content, animate a first visible
sample, or release work after departure. Bind any subset; enter works on its
own. The element carrying the binding is the observed target, including when
it is a Group. The reference is always the **global viewport**, with ancestor
clipping and native scroll presentation applied.

For visible-only animation, initialize your running/visible flag to `false` and
update it from `event.current.is_in_viewport()` in the change handler. An
initially distant target emits no event until it approaches, so an exit handler
cannot stop animation that was enabled at mount. Proximity entry alone is also
too early: it includes the surrounding preparation region. Keep initial layout
and painting independent of this animation flag so nearby content can still be
prepared before it becomes visible.

```pax
<Group width=100% height=200px
    @viewport_proximity_enter=self.prepare
    @viewport_proximity_change=self.measure
    @viewport_proximity_exit=self.release>
    <Group id=card x=50% y=80px anchor_x=50% anchor_y=50% width=100% height=160px>
        <Rectangle width=100% height=100% fill=rgb(49, 96, 201)/>
    </Group>
</Group>

@timeline reveal {
    duration: 100,
    playhead: {self.playhead},
    loop: false,
    #card {
        opacity: { 0%: 0, Linear, 35%: 1, 100%: 1, },
        y: { 0%: 98px, OutQuad, 100%: 80px, },
    },
}
```

Declare `playhead: Property<f64>` and `departing: Property<bool>` on the
owning component. These handlers reveal the contents at the first sampled
positive overlap, and reverse the timeline when at most 40 logical pixels
remain visible and the visible height is decreasing:

```rust
pub fn prepare(&mut self, _ctx: &NodeContext, _event: Event<ViewportProximityEnter>) {
    // Acquire application resources here; this also runs for initially nearby content.
}

pub fn measure(&mut self, _ctx: &NodeContext, event: Event<ViewportProximityChange>) {
    let visible = event.current.viewport_intersection.map_or(0.0, |r| r.height());
    let previous = event.previous.and_then(|p| p.viewport_intersection)
        .map_or(0.0, |r| r.height());
    if visible > 0.0 && (previous == 0.0 || (self.departing.get() && visible > previous)) {
        self.departing.set(false);
        self.playhead.local().cancel_transitions();
        self.playhead.local().ease_to(100.0, Duration::Milliseconds(420.into()), EasingCurve::Linear);
    } else if visible <= 40.0 && visible < previous && !self.departing.get() {
        self.departing.set(true);
        self.playhead.local().cancel_transitions();
        self.playhead.local().ease_to(0.0, Duration::Milliseconds(180.into()), EasingCurve::Linear);
    }
}

pub fn release(&mut self, _ctx: &NodeContext, _event: Event<ViewportProximityExit>) {
    self.departing.set(false);
    self.playhead.local().cancel_transitions();
    self.playhead.set(0.0);
    // Release this target's resource lease here, and separately on unmount.
}
```

Observe a stable wrapper and animate its children so the animation does not
change its own measurement. Layout, resizing, and transforms can also change
the visible height; two samples do not establish physical scroll velocity.

The runnable example below adds visit counters and asynchronous field notes.
Nearby cards share requests; completion updates a card only while its resource
lease and data identity still match. Exit and unmount both release the lease.
Scroll to reveal cards, then reverse direction to restore departing cards.

<pax-example
  path="viewport-proximity"
  title="Close Enough — Viewport Proximity"
  height="720"
  files="src/lib.pax,src/card.pax,src/lib.rs,src/notes.rs,public/field-notes.txt">
</pax-example>

### Samples and delivery

Each `current` is a `ViewportProximitySnapshot`: `bounds` is the transformed
layout bounding rectangle, `viewport_intersection` is the positive-area
intersection after clipping (or `None`), and `in_proximity` reports proximity
membership. Coordinates are logical pixels relative to the global visual
viewport's origin. `is_in_viewport()` and `intersection_ratio()` provide
convenient derived values. The ratio uses bounding rectangle area, not opaque
pixel coverage.

| Situation | Delivery, for the handlers that are bound |
| --- | --- |
| Initially nearby, or reentering proximity | Enter with `current`, then change with `previous: None` |
| Changed bounds or intersection while nearby | Change with `previous` and `current` |
| Unchanged sample | No event |
| Leaves proximity | Final change, then exit; both share the last inside and terminal outside samples |
| Remains outside, including a jump across the entire region | No event |
| Unmounts | Observation stops; use unmount for cleanup, with no synthetic exit |

Sampling happens once per engine tick after layout settles. Enter and change
share the same frozen initial sample. Handlers can update properties; those
updates settle for rendering and are observed on the next tick. Events are
local and do not bubble or have a cancellable default action. Suspension
clears the visit history; resuming nearby produces a fresh enter/change pair.
Only the previous and current samples are retained. Keep longer histories in
application state if needed, and do not infer movement across a cold gap.

These are sampled observations. Fast scrolling can skip a first-pixel position
or the 40px band, and native scrolling may present pixels before its notification
reaches Pax. Author initial animation state in the template; this API does not
guarantee a callback before the first physical pixel appears.

### Region and cost

Proximity extends one **global viewport width on each horizontal side** and
one **global viewport height on each vertical side**. Scroll clips receive the
same expansion; ordinary Frame and hard-mask clips remain strict.
Viewport intersection uses the unexpanded clips. `unclippable` retains its
escape behavior. There is no configurable margin or alternate observation root.

Rounded, rotated, and path clips use bounding envelopes. Zero-area targets
are outside; opacity, painted alpha, sibling occlusion, and other windows are
ignored. Use these events for geometry and preparation, not pixel-visibility
or impression measurement.

Bindings register targets for observation. Registration and whole-list relayout
still scale with the collection, and observing content does not defer its
mounting or tick handlers. Keep expensive animation and data work tied to the
state you actually need; profile the complete app on its intended target.

Run the example from the repository root:

```sh
pax-cli run --path examples/viewport-proximity --target web
```

## Nested viewports and native content

A horizontal shelf can live inside a vertical document. Give each Scroller a
bounded viewport and its own content extent. For example, place the horizontal
strip above inside a taller content Group in the outer Scroller. Its `width`
then follows that group's width, while its 180-pixel height remains a visible
window onto the strip.

Use nesting when the regions have distinct jobs. Same-axis nesting makes
gesture ownership harder to anticipate; test what happens at each edge with
the target's trackpad, mouse, and touch input. Pax relies on the platform
scroll container for native scrolling, momentum, and gesture arbitration.

A macOS horizontal shelf forwards vertical wheel/trackpad gestures to its
ancestor. On Windows, an inner axis with no scroll travel can pass wheel input
to its ancestor, but a nonempty viewport at its start or end currently consumes
further wheel input on that axis. Physical precision-touchpad behavior on
Windows and Linux still needs qualification on the intended device.

Text, form controls, vectors, and images can share the content tree. On iPhone
Safari, address-bar changes during [document scrolling](#document-scrolling-on-the-web)
adjust the visible area without changing the root Scroller's layout height.
During pinch zoom, WebGPU tile preparation follows the exposed area. Moving
between displays updates surface density independently of layout. Native
vector masks retain at least one raster pixel per CSS pixel when browser
zoom takes the device-pixel ratio below one.

On mobile Safari, Pax can prepare a translated, fixed Scroller
directly alongside the page Scroller using its applied position. This
keeps a stationary toolbar in view even when a browser measurement lags
behind the document scroll position. If the toolbar contains another
Scroller, Pax measures both together so their clipping bounds agree.

A wheel, touch, or scrollbar movement takes precedence over an older
programmatic offset waiting to display on the same axis. The other axis can
still accept its command.

On mobile Safari, a horizontal shelf directly inside a scrolling panel can
move between displayed frames. Pax uses the shelf’s current browser position
to prepare incoming tiles when both scrollers use translation only and the
outer scroller handles its own scrolling. If the shelf contains another
scroller, or the browser and the app use different origins for the outer
scroller, Pax keeps the presented bounds.
These measurements guide preparation. Each new frame still publishes its
pixels and input revision together.

For a toolbar that stays in place, keep it outside the Scroller as a sibling,
usually reserving space for it in the surrounding layout. A child at `y=0px`
belongs to the scrolling content and moves with it. `layout_role=LayoutRole::Breakout`
removes a child from the relevant layout measurement/placement rules; it
does not let that child escape the Scroller's clipping or rendering tree.

Use `NodeContext::local_point` for custom pointer interaction inside moving
content; do not add the scroll offset to event coordinates yourself.
On iOS and iPadOS, scroll recognition can suppress a tap while
the child still receives its lower-level touch sequence. The
[touches-inside-a-Scroller section](event-handling-rust.md#touches-inside-a-scroller)
explains how to clear transient feedback. Check native controls and nested
gestures together on the targets you ship.

On macOS, a native control inside a Scroller cannot receive a new press
where the viewport is clipped or an opaque overlay masks it. A translucent
overlay can still let a press through. Use an `EventBlocker` to intercept
input across the whole panel.

For glass that moves with the page on the Web GPU renderer, make the
Scroller the glass surface's native parent. In a nested Scroller, the
inner pane hosts the glass. For a fixed glass toolbar, use a viewport
Overlay. See [Glass above scrolling content](compositing-effects.md#glass-above-scrolling-content)
for both layouts.

To dim the page behind a modal across native scroll regions, use an
[EventBlocker with a translucent background](compositing-effects.md#scroller-islands-and-modal-underlays).

## Large collections and practical checks

Pax uses viewport-aware drawing and tiled surfaces to limit rendering work.
This does not make `for` a virtualized list: repeated children still mount,
hold state, and run their lifecycle handlers. Releasing distant drawing
surfaces does not unmount components or defer image decoding and data loading.
Stable keys preserve item identity; they do not defer initialization.

On WebGPU, mounting follows the part of each nested scroller exposed through
its ancestors. A settled nested viewport can inform mount order before its
browser host appears. An unclipped item with affine placement can reuse its
bounds in the enclosing scroller as that scroller moves. A layout change
refreshes those bounds for the next scheduling decision. Paging across the
exposed part of a shelf gives new content the foreground mount allowance,
normally up to 2 ms per grant.

On iPad Safari with WebGPU, Pax can use a pause after a page scroll to
mount more cards. After 120 ms without page motion or a new scroll gesture,
mounting can use up to 3 ms before drawing or up to 4 ms while waiting for
a submission. These grants use the time left in the same refresh budget.
Continued movement along the gesture axis keeps the usual allowance during
momentum.

When a new nested scroller can use its own WebGPU layer without moving
existing layers, adding the empty host leaves the page's painted tiles in
place. Its artwork still needs a first draw. Changes to a drawing or its
inherited clip still trigger the corresponding updates.

You can group the artwork inside a shelf without losing its placement
relative to the shelf. For example, a `Group` around a row of cards can
move with the shelf's own drawing surface. Pax includes the group's
offset when positioning the artwork and its clips. If a nested scroller
shares an ancestor's surface, Pax also accounts for the inner scroll offset.

Before the first scroll gesture, Pax can start mounting cards farther down
the page while the loader exits. It favors the columns you would see by
scrolling straight down over columns that also require a sideways scroll
on a hidden shelf. Cards just outside a visible shelf still get priority.
This ordering resumes after input opens. On desktop Chrome with WebGPU,
a [preparation hold before the loader exits](components-composition.md#loading-context-components-experimental)
lets Pax look farther along the page for cards to mount. The first wheel
or touch gesture ends that extra reach. Any hold after the exit still
covers only nearby work, and the tile budget stays the same.

During background mounting, a vertical scroll through horizontal shelves
favors the columns each shelf can expose at its current offset. Scrolling
the shelf itself changes that priority. Recent wheel or touch input can
defer distant mounts, with periodic turns for distant work even during
continuous input. Once Pax retains a complete snapshot of the visible scene,
it can use spare time to mount more cards while submitting that scene. This
shares the same allowance as waiting for the GPU. The new cards cannot
change the snapshot's clips or hit targets. A fast fling immediately after
the loader disappears can still reach a shelf before its cards have mounted.

An exposed scroller prepares one local viewport on either side at rest. At
a content edge the unused distance shifts to the other side. Mount and tile
preparation use the same forward-distance calculation on each moving axis.
Mounting in the active scroller then looks one extra viewport ahead. In a
nested gesture, measured movement determines which scroller gets that lead.
Repeated observations at the same offset between two movements do not
shorten the interval used to estimate speed. At rest, mounting splits that
extra viewport between the available directions. During a pause,
nearby artwork can draw once admitted, including before the first scroll while
the current viewport animates. During WebGPU first-viewport startup,
browsers with spare capacity and speculation enabled can prepare one more tile
below the viewport. Nearby tiles must already have displayed their content.
While the loader owns input, the renderer can use remaining time after
submitting the visible frame to repaint nearby tiles as their images decode.
On desktop Chrome with WebGPU, one waiting repaint per refresh can go
ahead of a new offscreen tile during loading. On Mac Safari with WebGPU,
one repaint can take that turn when its entire layer is offscreen and the
tile has the highest priority on that layer.

During a [preparation hold](components-composition.md#loading-context-components-experimental),
WebGPU can finish nearby rows that were still transparent when first
drawn. The row must belong to a layer with a visible tile. The renderer
can prioritize at most one row per refresh.

- After the first third of the hold, desktop Chrome can give up to two
  cleared rows priority. A later repaint can favor an image that arrived
  after its tile was drawn.
- Desktop Firefox can refresh up to three rows. It can start after the
  first third when publishing a visible frame, or in the final third
  during ordinary drawing. The first row can include a closer tile with
  a newly bound image.
- Safari can refresh one row in the final third.

Each row can use up to 2,097,152 backing pixels, or 3,145,728 on iPad Safari.
An image that finishes decoding after every consumer has unmounted or
switched URLs can still enter the cache without delaying a ready row.

When a page grows during loading, a resize notification can arrive even
though the viewport stayed the same. On a delegated page, an exact match
in size and pixel density can preserve the opportunity to finish a row.
The renderer leaves the last 15 ms free of new row starts. A draw already
underway can finish later. Once input opens, an incoming tile gets its
usual first-draw priority.

On iPhone and iPad Safari with WebGPU, an image can finish decoding
after its tile has shown other artwork. During loader exit, a visible
frame can leave time for one more update. On iPhone, one nearby tile
on the same layer can submit a newly bound image. On iPad, Pax can
finish the initial row if it missed its turn during the hold. A tile
with a newly bound image can also use this opportunity while other
images are still loading. Two adjoining tiles can share the iPad
update if each has a new binding and they fit the same combined pixel
limit.

This opportunity ends when input opens. The loader does not wait for
the image, and a draw can take longer than one refresh.

An offscreen cell with a compatible displayed bitmap can yield its first-draw
turn to a blank cell while its replacement remains scheduled.
Before the first scroll, the renderer can look one additional viewport down
the outer scroller for a blank tile. Nested scrollers stay at their current
offsets, and the same tile and pixel budgets apply.

During fast scrolling, the browser can deliver multiple steps as one movement
larger than a viewport. When that movement agrees with
recent motion on the same axis, preparation continues ahead. A jump to a
distant position gives the destination first service. With spare capacity
the renderer can retain compatible submitted tiles from a previous view for
up to five seconds to help on an immediate return.

On WebGPU in desktop Chrome, desktop Firefox and Safari on Mac, iPad and
iPhone, inserting a shelf earlier in the list during startup can leave other
isolated scrollers on their current surfaces. This lets a shelf keep a first
draw already in progress.

On iPhone Safari with WebGPU, visible tiles come first. Pax can reserve
offscreen space for an approaching tile before preparing for a reversal.
A narrow strip, such as a tab bar inside a nested scroller, can share
that space with the approaching page tile. Both must fit the available
surface and pixel budgets.

When you scroll vertically toward a stationary horizontal shelf, several
cards can enter view at once. With spare capacity, Pax on iPhone Safari
can prepare up to two tile columns for one aligned shelf directly
inside the page. Only columns within the shelf's current horizontal
viewport qualify. Pax starts one at a time and keeps space for visible work.
When both columns are ready, Pax can keep the second column instead
of allocating a new tile behind you for a possible reversal. A tile
that already has a drawing buffer or a displayed image keeps its place.
If the page's own next tile is less than 35 ms away at the measured
speed, that tile keeps its turn to draw first.

When the page comes to rest with the shelf fully in view, Pax can
prepare one neighboring column on the nearer side. This uses spare
capacity while the page still predicts forward motion and requires
all admitted tiles to have submitted their pixels. Once that prediction
expires, Pax can keep the prepared column through the pause. New
visible work and the shared surface and pixel limits still take priority.

When a single tile spans the page width, spare capacity can also cover
one more row once the nearest row has submitted its pixels. When a
nested scroller comes into view first, Pax can keep an already drawn
page row next to the viewport while preparing the nested content.
On the return side, only tiles already prepared can use that extra space.
At the top or bottom of the page, a stationary nested scroller can
leave the viewport just as you stop. If its tile and the adjacent
full-width page row are already drawn, Pax can keep both through
the pause when they fit the remaining surface and pixel budgets.

If you reverse direction, Pax can keep a prepared row just behind you
while it draws the next row ahead. This preference ends when you move
again or after 50 ms, whichever comes first. It helps with quick changes
of direction and uses the same surface and pixel budgets.

If you stop scrolling the page and swipe a visible shelf sideways, the
page’s previous speed can still predict another vertical tile. After about
33 ms without page movement, Pax can give the next tile along the shelf
that reserved space. This applies to an aligned horizontal shelf directly
inside the page scroller. When both are moving, the usual order applies.

On a stationary page, a fast swipe can also keep one prepared column
behind the shelf’s viewport for a reversal. Small, already drawn controls
in other scrollers can share the strip allowance without displacing that
column. If the shelf has the offscreen budget to itself, Pax can start a
second approaching column once the first has submitted its pixels and
the second is due within 125 ms at the measured speed. Each column must
fit in a single tile spanning the shelf’s height. The shared surface and
pixel limits still apply.

As a swipe slows, the next column can slip outside the predicted path.
Pax can keep that column alongside a prepared return column while the
page stays still. If no tile is predicted to enter and the current work
is ready, a moving shelf can use spare capacity to start one column
ahead, even while keeping a return column. After displaying a frame
of visible tiles, Pax gives the renderer
a chance to draw that column before taking another visible-only snapshot.
Scrolling the page again ends this preference.

During a pause, a ready return takes priority.
When no tile is approaching and the visible tiles have been drawn, Pax
can use the existing first-draw slot to finish a blank tile it kept
behind the viewport. A rapid reversal can still expose a tile before
it finishes drawing.

On iPad Safari with WebGPU, Pax normally prepares up to 3,145,728
offscreen backing pixels. As a row leaves the viewport, Pax keeps its tiles
nearby for an immediate reversal. Farther into the scroll, tiles likely to
enter next take priority over more distant return tiles. This prediction
uses measured scroll speed and direction.

Once the page stops, an aligned horizontal shelf directly inside it can
use that space for its next column ahead of tiles kept for a page return.
An immediate reversal on the shelf itself still has priority. Moving the
page and the shelf together keeps the usual order.

When you scroll a vertical pane inside a stationary page, a row about
to leave the pane may soon need space for a reversal. Pax can leave
that space free instead of drawing a distant page tile that would
immediately lose its backing.

At a tile boundary, a row can leave the view just before the next one
enters. When capacity permits, Pax can keep the previous row and prepare
the next one on the same scroller within twice the usual offscreen
allowance. The visible tiles must already be installed. A pause can
preserve a nearby tile still waiting for its first draw. Fast motion can
expose a tile before it is ready.

When a vertical pane is fully visible from top to bottom, Pax can also
keep one incoming horizontal shelf tile whose drawing has already been
submitted. This can happen while the pane prepares its next row or
when a visible row already has the background behind the incoming shelf.
The tile must span the shelf viewport, fit within the same allowance
and leave both the outgoing shelf and pane row available for an
immediate reversal.

When a shelf scrolls out of view on desktop Chrome with WebGPU, spare
capacity can keep its last exposed strip for up to 250 ms. This only
preserves matching submitted tiles. New work for the current view takes
priority.

While a page moves vertically through stationary horizontal shelves, Pax
keeps one viewport of horizontal preparation on each side. At the end of
a shelf it can defer the extra tiles that would normally use the other
side’s unused reach. This applies to new tiles on aligned WebGPU surfaces
in desktop Chrome. Desktop Firefox can also defer that extra reach during
startup. If the page is moving fast enough to cover a viewport within the
prediction interval, Firefox can defer new tiles entirely to the left or
right of a stationary shelf’s viewport. A tile that overlaps the viewport
remains eligible, and scrolling the shelf itself restores the usual range.

After startup mounting finishes, desktop Chrome with WebGPU can also use
a slower vertical approach to prepare the first visible part of a shelf
before the page accelerates. For a stationary horizontal shelf directly
inside the page scroller, Pax can look up to two viewport heights beyond
the usual forward range. It assigns one extra tile at a time when the
ordinary tiles are ready and no return needs that space. These tiles use
the existing backing budget and can be evicted as the view changes.

On desktop Chrome with WebGPU, a long queue can extend the predicted
scroll path well beyond the next few screens. For a stationary horizontal
strip at least as tall as its page viewport, Pax normally starts new
tiles within two screens. In the direction of recent page movement,
the range extends to three screens to cover a second flick after a
short pause. During motion, a quarter second of predicted travel can
extend it farther. A tile beside the visible part of a shelf can take the first
optional draw ahead of a page tile more than a quarter second away.

A visible vertical pane inside that page can start scrolling independently.
While the pane is still, Pax can use an optional draw to prepare its next
row, including the part of a horizontal shelf that would enter with it.
An approaching page tile within half the usual prediction interval
keeps its turn. Once the pane itself moves vertically, its next tile can
draw before a stationary shelf inside it if that tile will enter view
sooner. A simultaneous swipe on the shelf keeps its own priority.

Once a full-height strip is visible, a slow horizontal drift can be
covered by the usual one-viewport margin. In that case Chrome can skip
starting more distant tiles along the strip. A faster sideways gesture
can extend the prepared area again. This leaves tiles already in use
and the margin for a quick reversal in place. These choices share the
existing backing budget.

Moving a planar scroller on its own WebGPU surface can reuse its artwork
while inherited lighting follows the new position.

On desktop Chrome and Firefox with WebGPU and `first_viewport` loading,
a wheel or touch gesture can give drawing more time once a scroller under
the pointer or touch moves on the gesture’s main axis. For up to 100 ms
after that input, the app can use a 6 ms shared allowance per refresh
instead of the usual 4 ms. During that gesture on Chrome, mounting can
use up to 3 ms before drawing or up to 4 ms while waiting for a submission.
Repeated checks on the same scene share that 4 ms until the next foreground
update.
Firefox’s GPU copy path waits for background mounting to finish before
using the larger allowance.
Work already done by other apps and background mounting
counts toward that allowance. Reversing direction does not refill it.
These are scheduling targets. An individual operation can take longer.

During sustained scrolling, the set of visible tiles can change while a
frame is waiting for the GPU. On desktop Chrome with WebGPU, Pax can
recheck the view as soon as the GPU finishes when a new tile needs its
first draw. During an active gesture or after background mounting finishes,
an incoming tile can use the rest of the current frame’s preparation budget
for its first draw. A retained snapshot covers only the visible tiles. After
one publishes, Pax checks the new layout before taking another snapshot.
If a tile needs its first draw soon, ordinary rendering resumes so it can
prepare that tile within the same budget.

If capacity becomes available while a complete view is waiting for the GPU,
Pax can show that view before allocating more tiles on the same turn.
Changes to the scroll position, coverage or backing density still require
a layout check first. After repeated changes, a completed submission gives the
current view a chance to appear before more offscreen drawing. The visible
tiles, native elements and hit geometry still have to agree. A tile that
has not finished drawing can still appear late.

On desktop Chrome with WebGPU and `first_viewport` loading, Pax can use
spare time just after reveal to refresh one nearby tile without extending
the loader. If several tiles qualify, a tile with a first drawing ready
to replace a transparent clear goes ahead of an animation update on a
tile that already has artwork.

During scrolling and briefly afterward, Pax can redraw one recently
visible neighbor alongside a visible tile when both change in the same
animation step. This helps an animation stay in sync across a tile
boundary. The neighbor must fit within its existing rendering budget.
An incoming first draw takes priority. The neighbor stays optional for
presentation.

After about 300 ms without scrolling, Pax can also
refresh one nearby tile before a reversal. For example, an animation may
have moved or removed artwork on a tile that just left the viewport.
A quick reversal can still expose the previous artwork until the next draw.

On Mac and iPad Safari with WebGPU and `first_viewport` loading, a pause
after scrolling can give Pax time to submit one nearby repaint after a
visible update. On iPad this refreshes a previously visible tile with
new drawings. On Mac a nearby tile can also receive its first artwork
or reflect an animation change. On Mac the pause follows measured page
scrolling or a gesture on a nested scroller. An unrelated shelf advancing
automatically does not reset the pause. If Safari rechecks hover under a
stationary mouse, Pax waits for hover changes to settle first.
A reversal before the pause still relies on the ordinary visible drawing path.

A vector that moves or changes entirely outside a WebGPU tile can keep its
latest drawing for the next reveal without repainting the tile. This applies
when both the old and new bounds miss the tile. Stencils, masks and filters
can still require a repaint if they carry the change into view.

WebGPU allocates multisample color storage on the first color write and
depth/stencil storage on the first pass that needs it. Resizing a backing
resets its clip state even when the pixel dimensions stay the same.

On desktop Chrome and on Mac, iPhone and iPad Safari with WebGPU, unclipped
vectors can draw without a stencil attachment. A later clip still uses
stencil. When multisampling is enabled, a full-size group such as a
fading loader can reuse the surface’s multisample storage if it paints first.
On iPhone, a full-size opacity group can draw directly into the texture
that Pax keeps for the next frame. A changing loader can reuse that
texture throughout its fade.

On desktop Chrome and Firefox and on Mac, iPhone and iPad Safari with WebGPU,
scroller tiles that display separate images can take turns using the same
depth/stencil storage. With multisampling enabled they can also share
multisample color storage. The size, format and sample count must match.
Each tile keeps its own image, clip placement and clip state. When two
tiles use the same small clip shape, WebGPU can reuse the uploaded
vertices and indices. A full redraw clears the shared storage before
drawing. Overlapping draws use separate storage.

On iPhone and iPad Safari, WebGPU limits each prepared scroller tile to 2,097,152
backing pixels. It splits larger areas into more tiles and keeps the
display density and the device’s existing sample count.

A tile can release this working storage while keeping its displayed texture.
Desktop Chrome and Firefox use a 256 MiB soft target for these attachments.
Under pressure, an idle scroller tile can release them once after 72 ms,
then uses the usual two-second idle threshold if it redraws.
On iPad Safari the soft target is 512 MiB and the idle threshold is two
seconds. When the application displays the root layer through a separate
canvas, iPad Safari can release that layer's working storage after its
first complete draw. A newly prepared scroller tile can do the same while
it remains offscreen. A later redraw recreates the attachments and keeps
them under the normal idle policy.
These targets apply only to working storage. Total GPU memory can be higher.

On iPad Safari, WebGPU can also release the temporary textures used to
draw a group inside a scroller while keeping the group's rendered image.
This applies to captures of at least 524,288 backing pixels, including
padding for effects. If the group draws again at the same size, Pax can
keep those textures for subsequent frames.

Rapid changes of direction can retire a WebGPU tile before its first draw.
Pax releases the private drawing buffer for an abandoned tile without waiting
for garbage collection. A buffer already used for a snapshot stays available
until the browser finishes reading it.

A change to a shelf’s layer number can also reuse its scroller and tile
cell’s bitmap if placement and raster size still match.
Later drawing recreates the working storage and publishes with native placement
and hit geometry.

On desktop Chrome and iPhone Safari with WebGPU, Pax can set up an
approaching tile and use the remaining time in the same turn to draw it
before repainting an animation. Visible tiles that still need their first
draw take priority. Setup that has to wait for the GPU yields the turn.

On iPhone Safari with WebGPU, a first draw can use up the remaining
drawing time. Preparing a tile just outside the viewport can also
finish drawing visible tiles in the same layer. If all visible work
is complete, Pax can submit the frame for display at the end of that
draw. A pending visible animation or submission still keeps it waiting.

On iPhone and iPad Safari with WebGPU, a tile can finish drawing just
before it enters view. If its snapshot is ready to appear for the first
time, Pax can check whether the whole frame is ready before drawing
another offscreen tile. When the frame appears immediately, the next
tile can use the time left in the same refresh.

On iPhone Safari, that next tile can enter view before the next
animation update. If its first snapshot is ready and the scene is
settled, Pax can finish the current frame before advancing the
animation. Pax uses the latest scroll position to select visible tiles.
Application scroll handlers can run on the following tick. A pending
resize, scroll command or property update keeps the ordinary schedule.
This check does not extend the drawing budget.

On iPhone Safari with WebGPU, scrolling back through a previously visited
vertical range can expose an empty page tile. Pax can show its first image
while another tile is still drawing. The GPU must have finished the image
at its current placement. Pax checks that the displayed controls, clipping
and pointer targets still match at the browser’s current scroll position.
Pax keeps the images together if native updates are pending, if
another displayed row on the page changes, or if a canvas update could
overlap the row. This lets a blank row appear sooner without advancing
an animation or changing what a tap will reach.

If scrolling repeatedly changes which tiles are visible, a finished
offscreen bitmap may become necessary while its frame is waiting for
display. Pax can then check the new visible set before starting another
offscreen tile. The bitmap must still match its placement and content.
The rest of the frame waits for visible pixels, GPU completion and
matching hit geometry.

On desktop Chrome with WebGPU, a tile's displayed bitmap is independent of
the drawing buffer that produced it. Once the renderer releases the tile
and all bitmap requests finish, Pax can release that buffer even if the
bitmap is still waiting for its turn to appear. Chrome controls when
the memory becomes available again.

In Safari on Mac, iPad and iPhone, Pax can snapshot a submitted WebGPU tile into
a separate 2D canvas. This keeps the submitted image available while the
renderer reuses the drawing surface. If the browser cannot make the 2D
copy, Pax requests a bitmap instead. Both paths wait for the GPU, native
placement and hit geometry before replacing the displayed tile.

On Mac and iPad Safari, an [opt-in WebGPU experiment](developer-workflow.md#profile-a-web-scene)
lets Pax submit several repaints before copying their images once the
scene has mounted and scrolling has settled. Tiles identified as
required page content copy immediately at rest. Other repaints can
wait for the GPU on Mac or finish within the current render service
on iPad. During fast vertical page travel on iPad, even the first
draw of a new tile can wait for GPU completion before copying. The
renderer must read the original image before reusing the buffer.
Publication still waits for matching artwork, native elements and input.

Once the renderer releases a tile that used only synchronous 2D copies,
Pax can release its private WebGPU drawing buffer while the separate
image stays on screen. If a bitmap request might still be reading that
buffer, Safari manages its lifetime.

On iPhone and iPad Safari, a pooled tile can also reuse its private canvas on
the next assignment. This limits how many new WebGPU canvases a long
horizontal or vertical scroll creates. Pax releases the drawing buffer
before returning the canvas to the pool and configures it for the new
tile before drawing. A canvas with a possible bitmap reader stays out
of reuse. The displayed copy keeps its own pixels throughout.

If Safari reports that a 2D canvas lost its context, Pax discards the
damaged copy. For a tile that is still assigned, Pax requests a fresh
drawing unless a replacement is already on the way. If the copy was
waiting for the GPU, the previous image can stay visible during the retry.
If the displayed canvas itself lost its pixels, the tile may be blank
until the new drawing is ready.

Desktop Firefox can copy a submitted WebGPU tile to a detached canvas on the
GPU. The previous tile remains displayed until the new pixels, native placement
and hit geometry are ready to publish together. If the GPU reports completion
before a required canvas copy arrives, delivery of that copy can trigger
another check within the same refresh. During active scrolling while the
page is still mounting, Pax can also wake Firefox's GPU queue once between
refreshes. The copy still has to complete before the tile can appear.
If the browser cannot expose
the canvas configuration or the source texture doesn't support copying, Pax
takes a bitmap snapshot.

After scrolling starts on Firefox’s GPU copy path, Pax can spend the
remaining drawing time on another tile once the visible
frame has its snapshots. This can continue during an active gesture after
mounting finishes. If the visible area keeps changing while copies are
pending, Pax can check the new view before queuing more offscreen drawing.
The visible tiles still have to finish copying. While a frame waits on
this path, Pax can spend up to 12 ms in total preparing new mounts across
refreshes during active scrolling. Each grant can use what remains of the
ordinary 4 ms refresh budget. Outside that gesture, the limits are 2 ms
per grant and 8 ms in total. Reversing direction does not restart this
allowance. An individual mounting operation can run past its grant.

When a tile or a parked scroller leaves the plan, its pending first-paint
notification retires so other visible scrollers can publish. A transparent
clear retires the displayed bitmap with the corresponding native and input
updates.

Repeated cards get mounting priority from their own positions and clips. This
also applies to a `for` passed directly through a component’s slot. If the
repeat changes while cards are queued, selection follows the current items.

For a large data set, consider application-level paging or loading bounded
batches. Generated content needs its own preparation region: a plot that
creates paths only for the current viewport has nothing to draw just beyond
it, even if the renderer has prepared a canvas there. Choose the margin with
the content's generation cost in mind.

Measure first paint as well as scrolling with realistic content. Check:

- Resizing, an empty or short list, and changes to content size.
- First and last items, position buttons, and scrolling after a programmatic jump.
- Nested gestures, native controls, and pointer ownership at rounded corners.
- Fast movement and reversals on the browsers and devices you support.

For browser diagnostics, add `?pax_surface_trace=1` to a debug or release URL.
Open **Surface trace snapshot** to inspect surface preparation and submission.
**Capture 20 seconds** records a bounded trace; **Stop / save capture** downloads
local JSON. **Mark visible blank** adds an observation marker. Tracing is opt-in
and sends no data to a server. To also record when mounts become eligible and
which grants attach them, see [Profile a web scene](developer-workflow.md#profile-a-web-scene). Add `&pax_scroll_perf=1` for CPU phase timings.

Surface submission is not proof that images have loaded or that the browser
has displayed complete pixels. Pair traces with visual observation and a run
without tracing. The inspector's programmatic scroll probes pause when the
main thread is busy, so include real wheel or trackpad input when diagnosing
content exposed during a busy frame.

<a id="experimental-cooperative-web-rendering"></a>
### Cooperative Web rendering

Cooperative rendering is the web default in debug and release builds. Pax
yields between drawing units so browser tasks can run. A complex unit can still
take substantial time, and native scrolling can expose content before drawing
finishes. This policy does not guarantee a frame rate or virtualize the scene.

On WebGPU with resumable mounting enabled, a frame that misses a refresh can
publish between refreshes when the GPU finishes. Pax publishes the canvas,
native updates, and hit geometry together, then gives the browser a chance to
paint that frame before replacing it. Once all visible tiles have pixels, Pax
can redraw smaller layers first to finish more work in one turn. This leaves
first-paint priority, stacking order, and hit testing unchanged.

With `loader_exit = "first_viewport"` on desktop Chrome, WebGPU animations
can also publish between refreshes after scrolling stops, while offscreen
content is still mounting. After a page scroll, Pax waits for 120 ms without
page movement or a new scroll gesture before treating the page as stationary.
A nested scroller that moves in response to input can still publish during
the gesture. Pax pauses stationary animation retries if input is pending or
mounting needs a turn to catch up.

An offscreen tile can use the time left in a rendering slice after it
initializes, provided visible work has been checked first.

The former `pax_render_yield` query switch is no longer read. Initial mounting
has a separate `yield_mount` setting; see
[resumable startup](how-pax-runs.md#resumable-startup-on-web) for that policy.

For larger examples, try `examples/fixtures/scroll-matrix` for nested regions
and controls, or `examples/fixtures/scroll-garden` for scroll-driven scenes.
[`native-scroll-snap`](https://github.com/paxdotdev/pax/blob/main/examples/fixtures/native-scroll-snap/README.md)
focuses on dynamic snap positions and resizing.

### A cinematic catalog

[`Paxflix`](https://github.com/paxdotdev/pax/blob/main/examples/paxflix/README.md)
places horizontal movie shelves inside a vertical Scroller. Opening a detail
panel keeps the shelves mounted, preserving their scroll positions. Previous
and next buttons animate bound offsets; wheel or touch input cancels the
animation so direct scrolling takes over.

On first entry, each card fades in its artwork, scrim and captions over
320 ms. The captions also slide into place over 480 ms, with staggered starts
up to 240 ms apart from the first. On return the artwork stays opaque. A full
departure from proximity rearms the captions. Hosts can set
`disable_card_entrances=true` to show the cards immediately at full opacity.
Entrance animation leaves image loading and card lifetime independent.

For a smaller live preview, embed the example with
`<Paxflix width=100% height=100% embedded=true shelf_limit=4/>`. Paxflix
reads `shelf_limit` at mount and builds only the first four shelves in this
example. Omit the limit or use zero for the complete 84-shelf catalog.

To keep the full width of each shelf while mounting fewer cards, combine
`window_cards=true` with `disable_card_entrances=true`. For example,
`<Paxflix width=100% height=100% embedded=true disable_card_entrances=true window_cards=true/>`
keeps all shelves and their scroll positions. Each shelf mounts visible and
nearby cards as you scroll sideways. The repeat uses the original column
as its key so a card that stays in range keeps its local state. Distant
cards can unmount, so keep selection and other lasting state outside the
cards. With entrance animations enabled, Paxflix mounts every card in
each included shelf.

Run it with `pax-cli run --path examples/paxflix --target web`.

## Read more

- [Layout and Responsiveness](layout-responsiveness.md): parent frames,
  measurement, and responsive structure.
- [Properties](state-properties.md): bindings and derived state.
- [Event Handling](event-handling-rust.md): coordinate conversion and gestures.
- [Animation and Motion](animation-motion.md): playheads, tracks, and motion choices.
- [Compositing and Effects](compositing-effects.md): clips, masks, and native surfaces.
- [Scroller API](api/pax-std/core/scroller.md) and
  [Carousel API](api/pax-std/layout/carousel.md): property reference.
