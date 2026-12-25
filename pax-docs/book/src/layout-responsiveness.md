<a id="layout--responsiveness"></a>

# Layout and Responsiveness
<!-- summary: Understand parent-local geometry, percentage alignment, containers, content-driven size, and responsive composition. -->
<!-- tags: layout, responsive, positioning, anchors, autosize, padding -->

Pax lays out each element in its container's coordinate space. Sizes,
positions, and anchors describe where it belongs; containers arrange children
into rows, columns, or layered compositions.

This chapter uses the cards from
[Components & Composition](components-composition.md#make-a-reusable-component)
to introduce fluid sizing and responsive arrangements.
[Templates](template-language.md) explains settings syntax; [2D & 3D](2d-and-3d.md)
extends the same layout model into depth and camera projection.

## The coordinate and size model

A node has a width and height, and a transform that places those bounds in
its parent's space. The local origin is the upper-left corner; x increases
to the right and y increases downward. Children use that local space, even
when the whole group is moved or rotated.

Children usually use the parent's content area, reduced by padding. A Stacker
instead assigns each child a cell to use for its layout.
A cell can move when an earlier cell grows without changing its own size.
Its percentage-sized children keep their dimensions until their available space
changes.

Use `px` for a concrete length and `%` for a proportion of the available axis.
These are logical units: `1px` need not equal one physical display pixel.
Width percentages use available width; height percentages use available height.

For example:

```pax
<Group x=24px y=24px width={100% - 48px} height=160px>
    <Rectangle x=16px y=16px width={100% - 32px} height=128px
        fill=rgb(246, 241, 230) corner_radius=12
    />
</Group>
```

The Group leaves 24 pixels on each side of its parent; the Rectangle leaves
16 pixels inside the Group. Its percentage width refers to the Group.
`100% - 32px` means “the available width minus 32 pixels.”

Ordinary omitted dimensions fill the available axis. Text, native controls,
and autosized containers can supply omitted dimensions through measurement.
Declare a fixed card height explicitly; give a wrapping paragraph a width
and room to grow. See [Text, Fonts & Images](text-fonts-images.md).

A group with a fixed pixel width and height keeps its local size when its
parent resizes. Its position can still move, for example when centered with
`x=50%`. If a binding switches the group's width from `200px` to `50%`,
a synchronous read of a child's bounds uses the new width immediately.

### Position and alignment

Percentage positions also supply a default anchor on the node's own bounds.
That makes `x=50%` a convenient way to center an element, and `x=100%` a way
to align its right edge. The inferred anchor is clamped to 0–100%; pixel
positions default to a zero anchor.

For an untransformed 100-pixel-wide child in a 400-pixel-wide area:

| Position | Default anchor | Child's left edge |
| --- | --- | --- |
| `x=0%` | Left edge | 0px |
| `x=50%` | Center | 150px |
| `x=100%` | Right edge | 300px |
| `x=200px` | Left edge | 200px |

Within the usual zero-to-100-percent range, the default behavior can be read
as a percentage of the remaining travel: `left = (parent width - child width)
* percentage`. The same rule applies vertically.

```pax
<Group width=400px height=160px>
    <Rectangle x=50% y=50% width=100px height=40px
        fill=rgb(55, 120, 90)
    />
</Group>
```

This centers the rectangle on both axes. To align an element with a pixel
inset from the far edge, combine units:

```pax
<Rectangle x={100% - 24px} y=24px width=100px height=40px
    fill=rgb(55, 120, 90)
/>
```

The percentage part anchors the right edge; the pixel part moves it 24 pixels
inward.

### Explicit anchors

Set `anchor_x` or `anchor_y` when you want a particular point on the element
to meet a particular point in the parent:

```pax
<Rectangle x=50% y=24px anchor_x=0px width=100px height=40px
    fill=rgb(55, 120, 90)
/>
```

Here the left edge begins halfway across the parent. An explicit anchor
takes precedence over the anchor inferred from position. Anchors are measured
against the node's own bounds: `anchor_x=50%` selects its center, while
`anchor_x=12px` selects a point 12 pixels from its left edge.

To place a child below its parent, use `y={100% + 8px} anchor_y=0px`.
The explicit anchor places its top edge eight pixels below the parent.

## Choose a container

A Group establishes a shared coordinate space. It does not automatically
arrange siblings into rows. Use it for deliberately positioned content,
layered backgrounds, badges, and pieces that should transform together.

A Frame provides similar grouping with clipping at its bounds by default.
Its `corner_radius` rounds the clipping boundary:

```pax
<Frame width=240px height=100px corner_radius=12>
    <Rectangle x=200px y=20px width=120px height=60px
        fill=rgb(55, 120, 90)
    />
    <Rectangle width=100% height=100% fill=rgb(246, 241, 230) />
</Frame>
```

Only the portion of the green rectangle inside the Frame is visible. A Group
of the same size would allow it to extend beyond the group's bounds.
[Compositing](compositing-effects.md) explains clipping and native/rendered
content in more detail.

### Rows and columns with Stacker

A Stacker assigns one cell to each participating child. Its default direction
is vertical; use `StackerDirection::Horizontal` for a row.

```pax
<Stacker width=100% height=160px
    direction=StackerDirection::Horizontal gutter=16px
>
    <NoteCard width=100% height=100% title="Field notes" progress=0.25 />
    <NoteCard width=100% height=100% title="Sketchbook" progress=0.75 />
</Stacker>
```

The cells divide the remaining space equally. In a 400-pixel row with a
16-pixel gutter, each gets 192 pixels. Each card's `width=100%` fills its cell.
A smaller child can use `x=50%` or `y=50%` to center itself within that cell.

Nest Stackers for more complex arrangements. Each forms one row or column;
it does not wrap.

To assign different cell sizes, supply `sizes` along the extending axis:

```pax
<Stacker width=400px height=160px
    direction=StackerDirection::Horizontal gutter=16px
    sizes=[Some(120px), None]
>
    <Rectangle width=100% height=100% fill=rgb(220, 216, 206) />
    <Rectangle width=100% height=100% fill=rgb(55, 120, 90) />
</Stacker>
```

The first cell is 120 pixels wide; the second receives the remaining 264.
`None` and omitted entries share the remaining space. Flexible cells in top-down
layout each get at least 5 pixels and can extend past the Stacker’s bounds. Keep sizes and gutters
within the available space. A child's own dimensions size its content within
the cell; `sizes` controls the allocation.

Earlier siblings still render in front. Keep backgrounds after their content,
as in the Frame example. See [Element order](template-language.md#element-order).

## Padding

`padding_x` adds equal inner spacing at the left and right;
`padding_y` does the same at the top and bottom. They change the area
available to children while leaving the node's outer bounds in place.

```pax
<Group width=240px height=160px padding_x=12px padding_y=16px>
    <Text width=100% height=100%
        style={font_size: 18px, fill: rgb(32, 40, 48)}>Room around an idea.</Text>
</Group>
```

The Text receives a 216-by-128-pixel area, offset by 12 and 16 pixels.
Percentage padding resolves against the corresponding outer dimension:
`padding_x=10%` reserves one tenth of the width on each side.

To cover the outer surface with a background, place it beside a padded
content Group so it does not receive the content inset.

<a id="content-driven-size"></a>
## Autosize

Generally Pax's layouts are calculated top-down -- determine how much space a container gets, and divide it like cutting slices of a pie, all the way down to the smallest elements.

Sometimes, however, smaller elements need to determine their own size.  Text, for example, doesn't know how large its container should be until it has prepared its glyphs for rendering.  Sometimes, we need layouts to respond "bottom-up," to let an element take exactly as much space as it needs, instead of pre-apportioning it.

This is the purpose of `autosize`.

```pax
<Stacker width=280px autosize=true gutter=12px>
    <Group height=48px>
        <Text x=12px y=12px width={100% - 24px} height=24px>A short note</Text>
        <Rectangle width=100% height=100% fill=rgb(246, 241, 230) />
    </Group>
    <Group height=96px>
        <Text x=12px y=12px width={100% - 24px} height=72px>A longer note has more room for its contents.</Text>
        <Rectangle width=100% height=100% fill=rgb(220, 216, 206) />
    </Group>
</Stacker>
```

The stack measures 280 by 156 pixels: heights of 48 and 96, plus a 12-pixel
gutter. An explicit height would constrain that axis instead.

Group and Frame measure the placed extent of their content, including padding.
A child at `x=200px` with width 20 contributes an extent of 220 pixels from
the origin. Content wholly before the origin adds no positive width.

Ordinary Group overflow contributes to ancestor measurement even when the
Group has an explicit size. Scroller is a boundary: ancestors measure its
viewport, while its own `autosize` establishes the scroll range. See
[Autosized scrollers](scrolling-viewports.md#autosized-scrollers).

[Deferred](components-composition.md#preparing-a-subtree-with-deferred) follows
Group sizing. Give it explicit dimensions to reserve space immediately. With
`width=100% autosize=true`, for example, the proposed width lets text wrap
before the group knows its height. A Stacker that already has measured rows
keeps them in place while it waits for a required intrinsic extent. When the
content is ready, the group and the new row positions appear together. Empty
content can measure zero. Later changes to width, text or fonts reflow normally.

An explicitly sized nested Deferred can appear later. If the outer layout needs
the inner group's intrinsic size, Pax prepares them together. The usual rules
for padding, breakout children and percentage sizing still apply.

### Axis controls

With `autosize=true`, these are the defaults:

| Container | Measured axes |
| --- | --- |
| Vertical Stacker | Its extending axis: height |
| Horizontal Stacker | Its extending axis: width |
| Group, Frame and Deferred | Both axes |
| Scroller | Scroll-content height, separately from the viewport |
| Link | Both axes from supplied content |
| Tooltip | Both axes from its trigger content |

`autosize_x` and `autosize_y` override these choices. Use `autosize=true`
alongside Stacker's axis overrides. Explicit dimensions still win.

A Group, Frame, Link, or Tooltip measures its children for its own size only while an
omitted dimension has autosizing enabled. If a binding enables autosizing
or removes an explicit dimension at runtime, the container uses the current
children, including any that changed while measurement was off. For example,
a Link with an explicit width, an omitted height, and `autosize_y=false`
follows its container's available height as the container resizes.

An autosizing Stacker uses known cell sizes to position subsequent cells while
measurements are pending. Its intrinsic size becomes available when the
required dimensions are known.

With `autosize=false`, changes to intrinsic child size leave Stacker cells in
place. Adding a child or changing its breakout role redistributes the cells.
Enabling autosize picks up the current child sizes.

Autosize needs a measurable starting point. A parent whose height depends
only on a child at `height=100%` creates a circular calculation. Use concrete
child sizes or intrinsic measurements on the measured axis. Unresolved axes
can fall back to top-down layout; empty measured content collapses to zero.

Adding, removing, or resizing children updates the measurement. After an
autosized Stacker has settled, it keeps its measured size and existing row or
column positions while a new text row is waiting for its intrinsic size. New
cells receive layout bounds for measurement and appear in the completed layout,
without an intermediate equal-cell reflow. This does not turn parent-dependent
percentages into intrinsic sizes. Text and native controls may report sizes after initial layout, so check the settled result
with realistic text and fonts. Try the
[`auto-sized-containers` example](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/auto-sized-containers).

## Responsive layout

Start with percentage widths, insets, and flexible cells. Add a breakpoint
when the content needs a different arrangement, such as cards becoming too
narrow to read side by side.

Use the `Notes` and `NoteCard` declarations from Components, including the
`advance` handler. Replace `lib.pax` with this small responsive board:

```pax
<Group class="board" x=24px y=24px width={100% - 48px}>
    <Text width=100% height=36px
        style={font_size: 24px, fill: rgb(32, 40, 48)}>On the workbench</Text>
    <Stacker class="cards" y=64px width=100% gutter=16px>
        <NoteCard width=100% height=100%
            title={self.title} progress={self.progress}
        />
        <NoteCard width=100% height=100%
            title="Sketchbook" progress=0.75
        />
    </Stacker>
    <Button class="advance" width=160px height=36px @button_click=self.advance>Advance</Button>
</Group>

@settings {
    .board { height: 296px }
    .cards {
        height: 160px
        direction: StackerDirection::Horizontal
    }
    .advance { y: 248px }

    if @viewport.width < 720 {
        .board { height: 472px }
        .cards {
            height: 336px
            direction: StackerDirection::Vertical
        }
        .advance { y: 424px }
    }
}
```

At 720 pixels and above, the cards share a row. Below that, they occupy two
160-pixel rows with a 16-pixel gutter, and the Button moves beneath them.
Both layouts keep the 24-pixel outer inset.

Conditional settings change existing nodes, preserving the cards' state
across the breakpoint. A structural `if` creates or removes subtrees; see
[Conditional content](components-composition.md#conditional-content).
Paint order follows the mounted branches, including children retained for an
exit transition.

Choose breakpoints from the space your content needs. Test widths on both
sides of each threshold and short windows too. Use a
[Scroller](scrolling-viewports.md) when content can exceed the viewport.

### Viewport or component bounds?

`@viewport.width` and `@viewport.height` describe the app's viewport in logical
pixels. In an embed, they describe the embed's area. See
[Built-in globals](data-binding-expressions.md#built-in-globals).

A reusable component may receive much less space. A sidebar should follow its
allocated width, even in a wide app. Derive its layout policy from its own bounds.

For Notes, add `pub compact: Property<bool>` and initialize it with
`compact: Property::new(false)` in the existing custom default. Then add:

```rust
impl Notes {
    pub fn on_mount(&mut self, ctx: &NodeContext) {
        let bounds = ctx.bounds_self.clone();
        let deps = [bounds.untyped()];
        self.compact.replace_with(LocalProperty::computed(
            move || bounds.get().0 < 720.0,
            &deps,
        ));
    }
}
```

If Notes already has an `on_mount`, add the computation there. Change the
settings condition to `if self.compact` so it follows Notes' allocated width.
Read bounds in Notes' lifecycle context; a Button's event context describes
the Button instead.

Use a caller-supplied width as the input. Making the computation depend on
the size it controls can create a cycle. See
[Computed properties](state-properties.md#computed-properties).

`bounds_self` contains both dimensions. If the component also feeds an
autosized height back to its parent, a width-only computation can still form
a cycle through those shared bounds. For a policy that settles through
measurement feedback, use this mount-owned subscription instead:

```rust
let bounds = ctx.bounds_self.clone();
let compact = self.compact.local();
let deps = [bounds.untyped()];
let update = move || { compact.set_if_neq(bounds.get().0 < 720.0); };
update();
ctx.subscribe(&deps, update);
```

The initial call sets the policy before descendants mount. `set_if_neq`
avoids unnecessary updates; a policy that oscillates still needs its layout
dependencies redesigned.

### Shared visual settings

Conditional settings can adapt typography, spacing, and appearance too.
Keep a card's appearance in its component or shared settings, and let the
containing layout own the arrangement. See
[Imported settings](template-language.md#imported-settings) and
[Drawing & Styling](drawing-styling.md).

Text alignment positions content within a Text node. Position and anchors
place that node within its parent. See [Text, Fonts & Images](text-fonts-images.md)
for `style.align_horizontal`, `style.align_vertical`, and `style.align_multiline`.

## Transforms and origins

`rotate`, `scale_x`/`scale_y`, and `skew_x`/`skew_y` transform a node and
its descendants around its anchor. Scaling changes the displayed geometry;
`width` and `height` remain the node's unscaled layout bounds.

```pax
<Group width=320px height=180px>
    <Rectangle x=50% y=50% width=160px height=80px
        rotate=-8deg scale=90% fill=rgb(55, 120, 90)
    />
</Group>
```

The inferred center anchors keep the rectangle centered as it turns and
scales. Explicit anchors choose a different pivot. A parent's transform
also transforms its children, including native text and controls.

Descendants retain local layout measurements even beneath a zero-scaled
ancestor, so content changes can resize autosized containers before they become
visible again.

Stacker and autosize do not reserve space for the full rotated, scaled, or
skewed silhouette. Allow for overlap in the containing layout. See
[Animation & Motion](animation-motion.md) and
[Events and coordinates](event-handling-rust.md#events-and-coordinates).

<a id="turn-a-circuit-board-over"></a>
<a id="rotating-flat-surfaces-in-3d"></a>
<a id="opaque-curved-solids"></a>
<a id="spatial-group-fades"></a>
<a id="cuboids-with-live-face-content"></a>
<a id="controlling-the-root-camera"></a>
<a id="experimental-perspective"></a>
<a id="spatial-math-for-engine-integrations"></a>

For spatial transforms, solids, lighting, and camera projection, continue with
[2D & 3D](2d-and-3d.md).

## Multi-Axis Common Properties

`position` sets common layout placement in `[x, y, z]` order. A two-item
`position=[x, y]` sets depth to zero. X and Y accept the same pixels,
percentages, and mixed-unit expressions as their longhands; percentage
positioning still infers an anchor. Z accepts numbers or pixels, without
percentages. A scalar or a list of any other length is invalid.

```pax
<Group width=240px height=120px position=[50%, 50%, 40px]>
    <Rectangle width=100% height=100% fill=rgb(220, 216, 206) />
</Group>
```

Use a reactive expression such as `position={[self.left, 50%, self.depth]}`
or animate the shorthand with a timeline. In one settings layer, `x`, `y`,
and `z` override their corresponding shorthand axes, regardless of source
order. A longhand's `@base` sees that axis of `position`. An overriding
two-item position resets any earlier depth to zero.

X and Y contribute to measured content extents. Z positions along the parent's
depth axis without introducing 3D flow layout.

The deprecated `translate_z` alias emits a warning; use `z` in templates and
`CommonProperties::z` in Rust. `position` and `z` are common settings, so custom
component inputs with other meanings need distinct names.

The `anchor`, `scale`, and `skew` shorthands accept a scalar for both axes
or a two-item list in `[x, y]` order:

```pax
<Group width=240px height=120px
    x=50% y=50% anchor=[50%, 50%] scale=80% skew=[0deg, 4deg]
>
    <Rectangle width=100% height=100% fill=rgb(220, 216, 206) />
</Group>
```

Axis-specific properties remain available. In the same settings layer, a
longhand such as `scale_y` takes precedence over the corresponding shorthand
axis. A longhand expression using `@base` sees that axis's shorthand value.
The wider settings precedence rules belong to
[Templates](template-language.md#multiple-and-reactive-classes).

## Layout Role

`layout_role=LayoutRole::Breakout` excludes a child from its parent's flow
and measured content extent. It is useful for a badge or floating panel that
should remain near its owner without making the owner larger.

```pax
<Group width=160px autosize=true>
    <Group y={100% + 8px} anchor_y=0px width=220px height=64px
        layout_role=LayoutRole::Breakout
    >
        <Text x=12px y=12px width={100% - 24px} height=40px>More room for a thought.</Text>
        <Rectangle width=100% height=100% fill=rgb(246, 241, 230) />
    </Group>
    <Text width=160px height=32px>Field notes</Text>
</Group>
```

The label sets the Group's measured height to 32 pixels. The floating panel
starts eight pixels below it without enlarging that measurement. Earlier
source order keeps the panel in front.

Breakout retains normal ancestry: it still scrolls, clips, renders, and
receives input within that tree. It cannot escape a clipping Frame or pin
itself to the window. Percentage sizes still use the parent area.
`LayoutRole::Default` participates normally in flow and measurement.

## Opt into native safe-area spacing

The iOS, iPadOS, and Android API 30+ chassis draw edge to edge. Add a standard-library
`DynamicIslandSpacer` where content should avoid the status bar or top cutout:

```pax
<Stacker width=100% autosize=true gutter=0px>
    <DynamicIslandSpacer />
    <Text width=100% height=40px>Below the safe area</Text>
</Stacker>
```

The spacer fills its container's width and measures the current top safe-area
inset in logical pixels. It draws nothing and receives no input. An autosized
Stacker gives it a cell; adding it to a Group does not move siblings.

The optional `edge` selects `SafeAreaEdge::Top` (the default), `Bottom`, `Left`,
or `Right`. Top and Bottom fill width and measure height; Left and Right fill
height and measure width. Explicit width or height overrides that axis's
measurement. The read-only `inset` output supports deliberate positioning:

```pax
<DynamicIslandSpacer inset=bind:self.safe_top />
<Group y={(self.safe_top)px} width=100% height={100% - (self.safe_top)px}>
    <Text width=100% height=40px>A safe heading</Text>
</Group>
```

Declare `pub safe_top: Property<f64>` on the owning component. The
[calculator example](https://github.com/paxdotdev/pax/tree/main/examples/calculator)
uses all four edges to protect its content while its background fills the window.

Insets include status bars and cutouts on devices without a Dynamic Island,
and update on rotation and resizing in debug and release. Reserve each edge
once; the spacer does not detect padding already applied by an ancestor.
When sizing an inset container from `@viewport`, subtract its reserved insets.

Android API 30+ uses system-bar and display-cutout insets. The viewport shrinks
for the keyboard, so a bottom spacer does not add keyboard height again.
API 29 has a system-fitted viewport and reports zero extra inset. Web, macOS,
and other platforms also report zero. A Stacker's gutter still applies around
a zero-sized spacer.

## Read more

- [2D & 3D](2d-and-3d.md): depth, spatial primitives, and camera projection.
- [Text, Fonts & Images](text-fonts-images.md): content measurement and text alignment.
- [Drawing & Styling](drawing-styling.md): fills, materials, and lighting.
- [Scrolling & Viewports](scrolling-viewports.md): content larger than its viewport.
- [Animation & Motion](animation-motion.md): changing layout and transforms over time.
