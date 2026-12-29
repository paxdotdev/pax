<a id="compositing--effects"></a>

# Compositing and Effects
<!-- summary: Compose rendered and native content with clipping, geometric and alpha masks, subtree opacity, and platform-specific effects. -->
<!-- tags: compositing, masking, clipping, opacity, native, effects -->

A note card might combine a photograph, a vector border, editable text,
and a native button. Compositing brings those pieces into one scene: what
appears in front, what remains visible through a shape, and how transparency
changes the result.

This chapter builds on [Layout](layout-responsiveness.md) and
[Drawing](drawing-styling.md). It covers the boundaries around content;
[Animation](animation-motion.md) explains how to move those boundaries and
change their properties over time.

Neon Opacity's **Afterimage Observatory** combines moving vector layers,
transparency, and masked native controls. Adjust the **BEAM** slider in the
Console to change the shared opacity (initially 75%), then try the text field or
**ENGAGE** button while the scene moves. Watch how overlapping surfaces and
their controls fade together. **Open standalone** gives the composition more
room to explore.

The masks in this example use geometric coverage; the
[painted alpha mask](#painted-alpha-masks) section below describes a separate
mode. Its motion is driven by frame-based Rust updates.

<pax-example
  path="neon-opacity"
  title="Neon Opacity"
  height="900"
  files="src/lib.pax,src/lib.rs">
</pax-example>

## Choose the boundary

Earlier siblings in a Pax template appear in front of later siblings. Put
the label before its surface and the surface before its shadow. Nesting
gives a subtree a shared coordinate system, so moving or rotating its
container carries its descendants with it. See
[element order](template-language.md#element-order) and
[transforms](layout-responsiveness.md#transforms-and-origins) for those foundations.

Native elements follow inherited layout and transforms alongside drawn content.
For projected geometry, see [2D & 3D](2d-and-3d.md).

Choose a container based on what should happen at its edge:

| Container | Use it for |
| --- | --- |
| `Group` | A shared transform and layout space, with content free to overflow |
| `Frame` | A rectangular or rounded-rectangular clipping boundary |
| `Mask` | A boundary supplied by another subtree's geometry or painted alpha |

These containers do not paint a background by themselves in an ordinary
scene. Add a Rectangle or another drawing primitive when you want a
surface. A rounded Rectangle changes its own silhouette; it does not clip
text, images, or other siblings to that silhouette.

## Fixed Overlays

`Overlay` contributes content to a viewport-fixed presentation layer above the
ordinary scene, including its spatial depth. Each Overlay is additive: components
can contribute independent navigation, controls, or notices without a central
registry. Earlier authored contributions appear above later contributions.

```pax
<Overlay screen_space=true>
    <Group id=nav width=100% height=96px>
        <Group id=logo_container x=16px y=8px width=320px height=80px />
        <Rectangle width=100% height=100% fill=rgb(24, 56, 49) />
    </Group>
</Overlay>
```

The Overlay starts in viewport coordinates and escapes its authored ancestors'
transforms, scrolling, clipping, and opacity. Its own descendants still compose
normally. It has no background or implicit modal input barrier; only presented
content participates in hit testing. The declaration still owns its lifetime,
reactive bindings, and event handlers, so removing its authored subtree removes
its contribution too. Overlay order and depth separation are shared by native
and canvas content.

By default, an Overlay shares the [root camera](2d-and-3d.md#controlling-the-root-camera).
For example, a tilted card moved from a Scroller into an Overlay keeps its
perspective while leaving the Scroller's clip and scroll offset behind.
The camera projects the card at its new position; it does not freeze the
card's pixels. This also applies to content declared directly in the Overlay.

Use `screen_space=true` for navigation, captions or other controls that must
ignore camera motion and projection. This restores the previous behavior for
apps with a camera. Without a camera, the two modes look the same. Both use
viewport bounds for layout and keep their own depth above the ordinary scene.

To put an existing mounted node into a particular contribution, query its Group
and call a `move_to_*` method. The node adopts that destination's layout; a logo
with percentage dimensions therefore sizes against `logo_container`. See
[finding and moving nodes](event-handling-rust.md#find-and-move-existing-nodes)
for insertion, animation, and teardown/recovery semantics. The
`overlay-transfer` fixture exercises two contributions, including one authored
inside a transformed, faded Scroller subtree.

Animated transfers across contributions temporarily draw above the higher
participating Overlay, preserving the order of unrelated contributions above
it. A returning logo therefore remains visible over the nav until it settles
into its scrolling home, where normal stacking and clipping resume.

## Clip with a Frame

A Frame clips its descendants to its bounds by default. `corner_radius`
rounds that boundary, using a number of pixels:

```pax
<Frame x=24px y=24px width=280px height=160px corner_radius=24>
    <Text x=16px y=16px width=248px height=32px
        style={font: "Arial", font_size: 18px, fill: rgb(36, 54, 47)}>A view of the coast</Text>
    <Ellipse x=196px y=80px width=140px height=140px
        fill=rgb(72, 124, 112) />
    <Rectangle width=100% height=100% fill=rgb(237, 241, 226) />
</Frame>
```

The ellipse extends beyond the Frame's right and bottom edges. Only the
part inside the rounded boundary is visible. The Text participates in the
same clipped composition even though it uses a native text surface.

The radius is clamped to fit the smaller dimension. It is a single radius
for the clipping boundary; the four-corner list accepted by Rectangle is
a different property contract. For ordinary grouping without a crop, use
Group. [Layout](layout-responsiveness.md#choose-a-container) covers autosizing
and choosing the Frame's dimensions.

Clipped children stay mounted and retain their state. On the web, a Frame
can start with zero width or height and keep its clipped native controls
hidden until it opens. Give the content explicit dimensions if it should
keep its layout while the Frame changes size.

A child inside nested Frames is visible only where all their clips overlap.
If scrolling separates two clips completely, the child disappears even if
its own bounds extend across both Frames.
Leave room inside that boundary for strokes and animated overshoot, or
place the decoration outside the clipped subtree.

Image fitting and clipping are separate choices. An Image handles its own
rectangular fit; a surrounding Frame can add rounded corners. See
[image fitting](text-fonts-images.md#fit-an-image-into-its-bounds).

## Shape content with a Mask

A Mask takes **exactly two direct children**:

1. The content to show.
2. The subtree that supplies the mask.

The `alpha` property selects how that second subtree is used:

| Mode | Source behavior | Content support |
| --- | --- | --- |
| `alpha=false` (default) | Geometric coverage gives a hard clipping boundary | Rendered and native content |
| `alpha=true` | Painted alpha controls how much content remains visible at each point | Canvas content on WGPU and Vello CPU |

Use a Group when either side contains several elements. Here, the first
Group contains a surface, native text, and a native button. The second
child is an ellipse that selects the visible area:

```pax
<Mask x=24px y=24px width=280px height=180px>
    <Group width=100% height=100%>
        <Button x=70px y=84px width=140px height=36px>Open note</Button>
        <Text x=60px y=44px width=160px height=28px
            style={font: "Arial", font_size: 18px, fill: rgb(36, 54, 47)}>Moss and rain</Text>
        <Rectangle width=100% height=100% fill=rgb(237, 241, 226) />
    </Group>
    <Ellipse x=20px y=10px width=240px height=160px fill=BLACK />
</Mask>
```

The ellipse itself is not painted as a black foreground object. Pax uses
its transformed coverage path to clip the first child's descendants,
including native surfaces. Black is simply a convenient fill for the
source shape.

Both sides use the Mask's coordinate space. Percentage dimensions resolve
against that space; positions, rotations, and nested transforms carry
through to the resulting coverage. Bind a source shape's position or size
to a property to move the visible window, or animate those values with a
[timeline](animation-motion.md#declarative-timelines). Moving the source changes the
window without moving the content underneath it.

When the renderer applies a geometric mask directly, it tracks subpixel
edits to the path. Native clips, including those around browser-owned
scrollers, can round two paths to the same coordinates. Switching between
opaque fill colors preserves the outline.

### Use a path or a subtree

For a custom silhouette, replace the second child with a filled, closed
Path. This one cuts the corners off a rectangular label:

```pax
<Path width=100% height=100% fill=BLACK
    elements={[
        PathElement::Point(12%, 0%),
        PathElement::Line, PathElement::Point(88%, 0%),
        PathElement::Line, PathElement::Point(100%, 20%),
        PathElement::Line, PathElement::Point(100%, 80%),
        PathElement::Line, PathElement::Point(88%, 100%),
        PathElement::Line, PathElement::Point(12%, 100%),
        PathElement::Line, PathElement::Point(0%, 80%),
        PathElement::Line, PathElement::Point(0%, 20%),
        PathElement::Close
    ]} />
```

In the default geometry mode, Mask collects coverage paths from descendants of its second child.
A source Group can therefore contain several shapes. Keep the source
tree small and purposeful: only geometry with a coverage-path implementation
contributes. A Group by itself contributes no shape, and native text does
not turn into letter-shaped clipping geometry.

The source paths are combined for clipping; this is not a general boolean
geometry editor. For holes, overlapping contours, or self-intersections,
verify the result on the target renderer instead of assuming a particular
union or subtraction rule. Drawing owns
[path commands and SVG conversion](drawing-styling.md#paths-and-svg).

### Geometry and transparency

With `alpha=false`, the mask uses geometric coverage rather than painted
transparency. An Image contributes its rectangular bounds, not the silhouette
of its transparent pixels. Use `alpha=true` for soft coverage authored with
vector fills, strokes, and gradients, as shown below.

Use explicitly filled shapes for predictable source coverage. Shape APIs
decide which geometry contributes: for example, a Path with no visible fill
or stroke may have no coverage at all. If the source produces no coverage
path, geometry mode applies no clip; it does not hide
everything. Switching an empty source from painted alpha to geometry mode reveals
the content on the next presentation. Use conditional content when the intended
state is “show nothing.”

A nested Mask can further constrain already-masked content. In geometry
mode, the source's paint appearance does not determine coverage, and source-side
Frame and Mask clips are not applied to the collected coverage paths. Painted
alpha sources use the retained renderer and preserve those vector clips.

### Painted alpha masks

When using `WgpuRenderer` directly, mask captures can share a retained drawing
ID. Edits update both masks. Removing one capture leaves the other intact.
Call `remove_node` before reusing a detached drawing’s ID for ordinary paint.

WGPU can retain a tile’s displayed pixels when only the mask’s private drawing
changes and the tile has no drawing that samples an alpha mask.

Set `alpha=true` to reveal content according to the source's painted alpha.
Opaque paint reveals fully, transparent paint hides, and partial alpha gives
partial visibility. The source's RGB color is irrelevant: opaque black and
opaque white both reveal fully. This is alpha masking, not luminance masking.

Here a gradient reveals a green surface through the middle and fades it
away at both ends:

```pax
<Mask x=24px y=24px width=280px height=120px alpha=true>
    <Rectangle width=100% height=100% fill=rgb(56, 100, 78) />
    <Rectangle width=100% height=100%
        fill=@gradient {
            linear: { start: [0%, 50%] end: [100%, 50%] }
            0%: rgba(0, 0, 0, 0)
            25%: rgba(0, 0, 0, 255)
            75%: rgba(0, 0, 0, 255)
            100%: rgba(0, 0, 0, 0)
        } />
</Mask>
```

Rectangle, Ellipse, Path, and Line appearance layers can supply alpha, including
solid alpha and linear or radial gradient stops. Source transforms and
opacity apply too. Use up to eight ordered gradient stops. A Group or
repeated subtree can combine supported source shapes; overlapping paints
combine with source-over alpha, so two half-opacity shapes give 75%
coverage where they overlap.

A source combines its fill and stroke layers before applying its opacity.
Group opacity applies after its children compose: overlapping opaque shapes
inside `Group opacity=50%` produce 50% coverage throughout. Setting each shape
to 50% instead produces 75% coverage in their overlap.

When using `WgpuRenderer` directly, two mask captures can share a retained
drawing ID. Editing that drawing updates both masks. Removing one capture
leaves the other intact. Give an independent shader input its own drawing ID.
Call `remove_node` before reusing a detached drawing's ID for ordinary paint.

Source-side Frames and nested Masks apply their vector clips. For example:

```pax
<Mask width=280px height=100px alpha=true>
    <Rectangle width=100% height=100% fill=CYAN/>
    <Frame width=100% height=100%>
        <Group width=100% height=100% opacity=50%>
            <Rectangle width=65% height=100% fill=WHITE/>
            <Rectangle x=35% anchor_x=0% width=65% height=100% fill=WHITE/>
        </Group>
    </Frame>
</Mask>
```

Path strokes used as alpha sources respect `draw_start` and `draw_end`.
A component can supply the source too: its state and animations remain live.
The content can use a solid paint or a [mesh gradient](drawing-styling.md#mesh-gradients)
that stays continuous as the source reveals it.

Handwriter can reveal a colored surface as its generated stroke is drawn:

```pax
<Mask width=300px height=100px alpha=true>
    <Rectangle width=100% height=100% fill=rgb(0, 220, 235)/>
    <Handwriter width=100% height=100%
        stroke={paint: WHITE, width: 5px}
        draw_end=@timeline { duration: 2s, 0: 0%, 100%: 100% }>Pax</Handwriter>
</Mask>
```

The source produces no visible native surfaces or input targets. Native Text
and controls, including Handwriter's selectable text equivalent, do not supply
mask pixels. Keep meaningful text and interactive controls outside the source.
Mount handlers still run, so their side effects need normal cleanup. Sources
do not receive viewport-proximity events.

Use `alpha=true` for a progressive stroke reveal. Geometry mode uses the
complete stroke outline whenever the draw range is nonempty.

Add `feather=2.0` to the Mask to soften its painted coverage. `feather` is the
Gaussian standard deviation in logical pixels, rather than a percentage or a
Pax length literal. It defaults to zero; negative values are treated as zero.
It affects alpha masks only and does not blur the revealed content itself.
The capture includes space for the feathered edge. If it exceeds the renderer's
texture-size limit, masked content is hidden and a diagnostic is reported.
Vello CPU limits captures, including feathering, to 4096 pixels per dimension.

Nested alpha masks on the content multiply their coverage, while ordinary
geometric clips further restrict the result. An empty or fully transparent
alpha source hides all content. Alpha masking modulates individual canvas
draws; it does not flatten the content into an isolated group before applying
transparency.

<a id="living-quilt"></a>

**Try it: Living Quilt.** Click or tap the quilt to send a wave of color through
the tiles. In `src/lib.pax`, the first child of the mask is the colored quilt.
The second is a group of moving paths: their coverage reveals the quilt, and
`feather=2.0` softens the wave's edge. The mask works with either renderer;
the pointer-driven lighting requires the GPU.

<pax-example path="living-quilt" title="Living Quilt" height="640" files="src/lib.pax,src/lib.rs,src/quilt_scene.pax,src/logo_card.pax,src/wave.rs"></pax-example>

Alpha masks can reveal canvas content inside a Scroller, including a nested
Scroller with intervening Frames or Masks. The source and content use the
owning Scroller's content coordinates, so their authored offsets stay aligned
as the viewport scrolls. The `mask-strokes` example includes live handwriting,
a direct Path source, and a nested scrolling ring to exercise this boundary.
Source-side vector clipping is supported; a Scroller inside the source subtree
still cannot supply a cross-surface capture.

Alpha masks, including feathering, work on WGPU and Vello CPU. Native text and
controls are not supported as content inside an alpha mask. Images, text, and
native elements are not supported alpha sources. For a mixed native/rendered composition, keep
the default geometry mask; for a soft visual reveal, use supported vector
source paint and keep interactive hit targets separate. Alpha coverage does
not change hit testing.

With `pax-kit/3d` on WGPU, an opaque `Ellipsoid` can also supply the source.
Its projected silhouette, source-side hard clips, and node/group opacity
contribute to the mask. Rotate a shallow ellipsoid to animate the aperture:

```pax
<Mask width=400px height=280px alpha=true feather=8.0>
    <Rectangle width=100% height=100% fill=rgb(75, 212, 184)/>
    <Ellipsoid x=50% y=50% width=300px height=220px depth=80px
        rotate_y=40deg color=WHITE/>
</Mask>
```

The source's projected silhouette, clips, and opacity supply coverage without
occluding content outside the mask. The
[Surface / Solid fixture](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/solid-intersection)
includes a **Mask study** with rotation, feather, opacity, and unmount controls.

This supports an Ellipsoid as a source, not as alpha-masked content in the first
child. CPU rendering omits Ellipsoids. Shader containers inside mask sources
remain unsupported. See [3D primitives](2d-and-3d.md#3d-primitives) for solid
rendering and platform limits.

## Opacity through a subtree

A vector element assembles its fill and stroke layers before applying its
`opacity`, so overlapping layers fade together. Each layer also has independent
opacity; see [Paint layers](drawing-styling.md#paint-layers).

`opacity` accepts a normalized value such as `0.5`, or a percentage such as
`50%`. On WGPU and Vello CPU, it fades the composed
canvas content in a subtree. There is
no separate isolation setting. For example, these overlapping rectangles
form one silhouette with uniform 50% opacity:

```pax
<Group x=24px y=24px width=280px height=120px opacity=50%>
    <Rectangle x=0px y=0px width=160px height=100px
        fill=rgb(56, 100, 78) />
    <Rectangle x=100px y=20px width=160px height=100px
        fill=rgb(56, 100, 78) />
</Group>
```

The rectangles compose at their own paint alpha first; the Group then fades
that result once. Nested opacity works the same way: a child with `opacity=50%`
fades inside its parent, and a parent at 50% fades the assembled result again.
Setting a child to `opacity=1` cannot cancel an ancestor's fade. A Group does
not add clipping; use a Frame or Mask to restrict overflow.

Paint alpha remains useful for a different purpose. Lower a background's fill
alpha to let content behind it show through while its label stays crisp. Set
the container's opacity to fade its assembled canvas artwork. See
[paint alpha](drawing-styling.md#color-and-transparency), including `rgba` units.
Independent sibling fades still overlap using source-over; complementary
opacities do not keep a crossfading silhouette fully opaque. Spatial GPU groups
preserve internal opaque occlusion while fading, including a bounded form of
outside depth interleaving; see [Spatial group fades](2d-and-3d.md#spatial-group-fades)
for rendering and native-surface limits.

**Mixed-content limits:** native text and controls, and content in separate
native Scroller surfaces, fade independently of canvas portions. Their overlap
can differ from fading a single image of the whole subtree. Native coverage
also has the [blending limits](#coverage-has-limits) described below.

Group opacity can require intermediate surfaces. Keep fading groups close to
the content they need to contain; unchanged content can be reused, but animated
descendants still add rendering work.

Opacity does not unmount a component, disable a control, or manage keyboard
focus. Keep those state and interaction decisions explicit. Likewise, a
visual mask is not an accessibility description or a promise of pixel-exact
hit testing for every control. See
[Accessibility](accessibility.md#focus-and-keyboard-interaction).

## Native compositing

Pax draws vector primitives and Image content through its renderer. Text,
NativeImage, and form controls use native surfaces supplied by the browser
or operating system. Those surfaces share the Pax scene's transforms and
ordering, even though they are not all painted into the same canvas.

To make rendered content appear above a native control, Pax computes its
coverage and masks the corresponding portion of the native surface. This
is called **punch-through** in the implementation. You normally
express the desired order through the template:

```pax
<Group x=24px y=24px width=280px height=120px>
    <Ellipse x=180px y=0px width=80px height=80px fill=rgb(207, 120, 79) />
    <Button x=24px y=24px width=220px height=44px>Partly covered</Button>
    <Rectangle width=100% height=100% fill=rgb(237, 241, 226) />
</Group>
```

The ellipse is earlier in the template, so its overlapping area appears in
front of the Button. The later Rectangle stays behind both. Moving the
ellipse updates that relationship; wrapping the composition in a Mask
adds another visible boundary.

Large or frequently changing native masks can be expensive. On Apple targets,
native and rendered content update together. Safari and embedded WebKit views on macOS and iOS apply
simple opaque rectangular coverage immediately. For native text and controls,
Pax can also combine translucent rectangles that each cover the whole element
into one uniform mask. Their clips must cover the element too, and the mask
must span whole raster pixels. This leaves more room for moving shapes in
WebKit's pool of named CSS canvases. Where available, these canvases let Pax
paint a cropped mask in the same update as its moving shape, including over
nested scrollers.

When a transform shrinks a `NativeImage` or `NativeVideo`, WebKit on macOS and iOS
can draw its mask at a lower resolution to match its size on screen.
Pax uses the direction with the greatest stretch so rotation or shear keeps
enough detail along both axes. A perspective transform keeps the full mask
density.

Large masks and scenes with many overlapping surfaces can exceed the canvas
budget. Pax then prepares a bitmap and keeps the previous coverage until the
replacement is ready. This fallback also applies when CSS canvases are
unavailable. During rapid changes, bitmap coverage can lag the scene.
Test animated overlaps on the browsers and devices you intend to use.

On macOS, masked Text snapshots include the text's painted overflow when
`clip=false`; entering an overlap does not itself crop the label to its layout
box. `clip=true` and ancestor Frame clips still constrain the text. Occlusion
candidates are currently selected using layout bounds, so give text a box that
covers its visible content when accurate masking of all overflow is required.

### Updating native content

Changes to layout, paint, clips, and stacking update the affected native
surfaces automatically. Existing controls normally keep their native view,
selection, and focus when their appearance changes. Moving a control between
containers can affect focus; see [Accessibility](accessibility.md#focus-and-keyboard-interaction).

During an [exit transition](animation-motion.md#retention-and-interrupted-motion),
content remains mounted and continues updating until the exit finishes.

### Coverage has limits

Native punch-through uses coverage geometry and an opacity estimate;
it does not sample every final rendered pixel. This matters for subtle
cross-surface blends:

In particular, a translucent canvas popup above a native Scroller does not
behave like an isolated composited surface above that Scroller. The underlying
canvas is attenuated again where the partially masked native scroll surface
covers it. During a fade, artwork can therefore appear stronger in row gutters
than over the rows themselves, even when the masks update synchronously.
Per-primitive opacity does not correct this cross-surface blending limitation.

This also occurs without subtree opacity. For example, with a blue canvas
background, an opaque black native control, and a 50%-opaque red Rectangle
above the control, ordinary scene order produces dark red (`#800000`). The
current alpha-only native mask instead reveals dark purple (approximately
`#400040`): it attenuates the already blended canvas color a second time.
An alpha mask alone cannot supply the missing foreground color. Check final
colors, including native text edges, rather than only the shape of the hole.

- A gradient with changing alpha has one estimated coverage opacity for
  the native mask, rather than a separate alpha value at each pixel.
- A rendered Image's coverage is rectangular, including transparent pixels
  in the source image.
- A partially revealed Path can retain conservative coverage for its full
  stroke so the runtime does not rebuild native occlusion geometry on every
  animation sample.

These cases can differ from placing both pieces in a single paint surface.
Keep important text and controls clear of such overlaps, and verify an
intentional cross-surface effect on the target where it will ship. The
`occlusion` and `neon-opacity` examples are useful places to explore the
current behavior.

### Scroller islands and modal underlays

A native Scroller can host its own rendered-content surface, often called
an **island**. Its scrolling and clipping belong to that host. A translucent
Rectangle on the root canvas therefore cannot be assumed to tint every
native control and scroller island as if the whole interface were one image.

For a modal background that must both dim the scene and absorb pointer
input, use an EventBlocker with a translucent solid `background`. Place the
panel before it and the underlying content after it:

```pax
<Group width=100% height=100%>
    <Group x=50% y=50% width=280px height=120px>
        <Text x=20px y=20px width=240px height=32px
            style={font: "Arial", font_size: 18px, fill: rgb(36, 54, 47)}>A moment to pause</Text>
        <Rectangle width=100% height=100% corner_radius=16
            fill=rgb(237, 241, 226) />
    </Group>
    <EventBlocker width=100% height=100% background=rgba(0, 0, 0, 128) />
    <Button x=24px y=24px width=160px height=44px>Underlying action</Button>
    <Rectangle width=100% height=100% fill=rgb(248, 244, 234) />
</Group>
```

This demonstrates the surface ordering, not a complete modal component.
In an application, mount the panel and blocker conditionally and provide
dismissal and focus behavior. EventBlocker's background is transparent by
default. It is a native surface that absorbs pointer input; it does not
establish a keyboard focus trap. [Routing](routing.md) covers route-driven
panels and their lifecycle.

The background's alpha combines with the blocker's opacity and clips. A fully
transparent background still blocks pointer input. This native dimming surface
avoids relying on a translucent vector to tint every underlying surface.

On native iOS and iPadOS, the blocker retains UIKit touch ownership so the
content behind it cannot scroll. It forwards touch sequences into Pax's scene
hit test, allowing GPU-rendered panel controls above it and an `@click` handler
on the blocker itself to work. A single-finger tap activates once; drags,
cancelled touches, and multi-finger sequences do not become backdrop clicks.

## Platform-specific effects

<a id="apple-liquid-glass"></a>
### Liquid Glass

Wrap a `Group` in `LiquidGlass` to give it a rounded backing. The Group
sets the size and corner radius. Place the artwork below it in the template
so Pax paints the artwork first.

```pax
<Group width=320px height=200px>
    <LiquidGlass x=50% y=50% width=240px height=120px variant=LiquidGlassVariant::Clear>
        <Group width=100% height=100% corner_radius=28/>
    </LiquidGlass>
    <Ellipse x=8% y=25% width=112px height=112px fill=rgb(45, 122, 136) />
    <Rectangle width=100% height=100% fill=rgb(27, 39, 77) />
</Group>
```

The default, `LiquidGlassVariant::Regular`, gives a frosted surface.
Use `variant=LiquidGlassVariant::Clear` to keep more detail visible through
the lens. Use `tint` to add color or improve contrast behind labels.
The nearest scope wins.
Wrap a nested layout Group in `<LiquidGlass enabled=false>` to avoid
adding another glass surface.

When migrating older templates, replace `variant="regular"` with
`variant=LiquidGlassVariant::Regular` or omit it. Replace `variant="clear"`
with `variant=LiquidGlassVariant::Clear`. Rust bindings use
`Property<LiquidGlassVariant>` in place of `Property<String>`.

The Pax GPU shader and Chromium's Web compositor approximate the active
macOS material. The center stays nearly flat. Near the rim, the glass
bends the backdrop far enough to show a narrow reversed image. At the top
it flips vertically. The reflection starts turning just before each rounded
corner. Both treatments thin the tint at the rim so the highlight picks up
color from the artwork behind it.

The reflection narrows on small controls. Set `corner_radius` to half the
shorter dimension for a capsule. To see the effect clearly, place the
control over a stripe or a contrasting patch of color.

* **Native Apple hosts** use native glass on macOS 26 and iOS/iPadOS 26
  or later, with native visual effects on earlier supported systems.
  Supported controls inherit the material. `spacing` controls native grouping
  and `interactive=true` requests UIKit's interactive treatment. On macOS,
  native glass can blur overlapping labels or controls in the same Scroller.
  Place captions outside the glass bounds when comparing materials.
* **Web overlays and Scrollers** can use the browser compositor to filter
  other canvases and native Web elements. This requires the GPU renderer and
  the [`shaders` feature](shaders-gpu-effects.md).
  See [Glass above scrolling content](#glass-above-scrolling-content).
* **Other GPU surfaces** with `shaders` sample earlier GPU artwork on
  the same canvas. Regular glass uses a smoky tint and clear glass lets
  more light through. The shader ignores the system color scheme, `spacing`
  and `interactive`. Each surface filters independently. Native text and
  controls stay sharp.
* **Other renderers** keep the ordinary Group and its content. Provide enough
  contrast for labels even without a glass backing.

Run `pax-cli run --path examples/liquid-glass --target web` and drag the
sun behind both panes. The example wraps the artwork and panes in a `Frame`
to demonstrate the same-canvas shader. Toggle the glass to see the artwork.

For a closer comparison, open **Test chart** in a window at least 680 px
wide. Clear and Regular use identical artwork and no added tint. Compare the fine
bars for blur, the diagonal stripe for refraction, and the letters for detail
at the rim. On Web with the GPU renderer, **Use compositor** places the
lenses directly in the Scroller. **Use GPU shader** puts the Frame back.
Run the same example with `--target macos` to compare the native material.
Keep the Mac window active while comparing. On macOS 26, switching away
from the window can make even Clear look heavily blurred.

See the [LiquidGlass API](api/pax-std/core/liquid_glass.md) for all properties.

#### Glass above scrolling content

To keep a toolbar fixed on Web, place the glass in an `Overlay` outside the
page Scroller. Give it a separate foreground. The browser filters what's
already behind the lens as the page scrolls, including Web text. Put links,
labels and controls above the lens so they stay sharp.

```pax
<Overlay>
    <Text x=50% y=16px width=220px height=48px>Library</Text>
    <LiquidGlass x=50% y=16px width=220px height=48px variant=LiquidGlassVariant::Clear>
        <Group width=100% height=100% corner_radius=24/>
    </LiquidGlass>
</Overlay>
<Scroller width=100% height=100% scroll_height=1800px>
    <Ellipse x=50% y=200px width=160px height=160px fill=rgb(85, 168, 210)/>
</Scroller>
```

If the toolbar must stay below a Router loader, keep it inside the route.
Place two toolbar-sized Scrollers above the page Scroller. Set
`scroll_width=100% scroll_height=100%` on both so they have no scroll
range. Put the controls in the first and the glass in the second. This
keeps the controls out of the backdrop filter as the page moves behind them.

For a card that scrolls with the artwork, put both inside the Scroller.
Here the title stays sharp while the glass filters the blue circle behind it.

```pax
<Scroller width=320px height=240px scroll_width=100% scroll_height=720px>
    <Text x=50% y=96px width=220px height=48px
        style={font: "Arial", font_size: 18px, fill: WHITE}>Field notes</Text>
    <LiquidGlass x=50% y=80px width=260px height=80px>
        <Group width=100% height=100% corner_radius=20/>
    </LiquidGlass>
    <Ellipse x=50% y=40px width=160px height=160px fill=rgb(45, 122, 136)/>
    <Rectangle width=100% height=720px fill=rgb(27, 39, 77)/>
</Scroller>
```

For scrolling glass, the nearest Scroller must be the lens's native parent.
A layout `Group` can sit between them. In a nested Scroller, the lens
follows the inner pane and clips to its viewport. For either scrolling or
fixed glass, keep the lens flat and avoid an intervening `Frame`, `Mask`
or subtree shader.

The browser places the lens on a native layer in normal scene order.
An opaque canvas shape in front masks the glass beneath it. Translucent
canvas paint can produce unexpected colors where it overlaps glass.
See [Coverage has limits](#coverage-has-limits).

Chromium can bend the backdrop through a displacement map. Other browsers
use blur and saturation where available. Choose a tint with enough contrast
for the foreground even when only tint is available.

Outside an eligible Overlay or Scroller, even a flat Web lens uses the
same-canvas WGSL shader. It draws a translucent shell where there are no
backdrop pixels and cannot sample other canvases or native elements.

### Lighting and other effects

Light-reactive vector materials and LightFrame are taught in
[Drawing](drawing-styling.md#lighting-and-materials). Their GPU lighting
changes the drawn material; it does not automatically blur or refract all
the native content behind it. Vello CPU renders those materials unlit.

In **Materials**, scroll through the collection of imagined elements. Scrolling
moves a light across surfaces with matte, glossy, metallic, emissive, and custom
materials. Compare how their highlights respond, then open the Rust source to
see the material parameters and scroll-driven light position. The lighting
requires the WGPU renderer; Vello CPU shows the unlit fills and strokes.

<pax-example
  path="materials"
  title="Materials"
  height="760"
  files="src/lib.pax,src/lib.rs">
</pax-example>

Use [`GaussianBlur`](shaders-gpu-effects.md#gaussianblur) to blur a subtree
on the GPU. Configurable blend modes and portable backdrop materials are
not part of the current public toolkit.
You can also build depth with offset shapes, gradients, transparency, and
motion. Keep authored shadows and glows distinct from a sampled backdrop
effect when explaining what an example demonstrates.

## CPU effect fallbacks

Vello CPU supports ordinary vector fills and strokes, linear/radial gradients,
paint crossfades, images, geometric clips, subtree opacity, and painted alpha
masks. Effects with GPU implementations have these software defaults:

- Lighting and material response use each layer's ordinary base paint, unlit.
- Shader containers render their children without the shader. Clips, masks,
  layout, and ordinary subtree opacity still apply. An effect that generates
  all of its visible content needs an authored CPU alternative.
- Mesh paints use one flat color: the premultiplied average of their control
  point colors. This preserves visibility, not the mesh's shape or color field.

Shader bypass and mesh approximation each log a bounded diagnostic. Use
`if @gpu { ... } else { ... }`, `if @cpu { ... }`, or a property expression to
choose a deliberate alternative. These are backend checks, not per-effect
capability queries. The website's handwriting keeps its animated alpha source
on CPU and supplies a linear gradient in place of the GPU mesh. Native text
and controls keep their existing composition boundaries.

## Check the finished composition

Start with the smallest composition that shows the intended relationship.
Check it at rest, after resizing, during scrolling, and at intermediate
animation values. Include a native control in the test if the finished
interface mixes native and rendered content; an all-vector mockup does
not exercise that boundary.

When something disappears, inspect source order and ancestor clips first,
then Mask child order and source coverage, followed by subtree opacity and the current native/canvas limits.
If the issue appears only while crossing a native surface or Scroller,
compare the surface arrangement as well as the element's local geometry.

From the repository root, run a canonical testbed:

```sh
pax-cli run --path examples/fixtures/occlusion --target web
```

`neon-opacity` adds animated nested transparency and mixed controls.
Its **PAUSE ANIMATION** control freezes the moving scene while keeping native
input active. Verify the target and renderer you intend to ship, especially
when native surfaces and rendered effects overlap.

<a id="experimental-shader-containers"></a>
<a id="spatial-filter-composition"></a>
<a id="lighting-a-moving-snakeskin-panel"></a>
<a id="sunlit-pool-floors"></a>
<a id="built-in-effects"></a>
<a id="corona"></a>
<a id="radiance"></a>
<a id="radiant-aperture"></a>
<a id="flashy"></a>
<a id="cloudglass"></a>
<a id="rimrefraction"></a>

## GPU effects

See [Shaders & GPU Effects](shaders-gpu-effects.md) for shader containers,
built-in filters and materials, scene lighting, and custom WGSL primitives.
That chapter also covers capture limits and composition with native content.

## Read more

Continue with [Scrolling and Viewports](scrolling-viewports.md) for content
coordinates and scroll-driven composition. Revisit
[Layout](layout-responsiveness.md) for transforms and bounds,
[Drawing](drawing-styling.md) for paint and geometry, and
[Animation](animation-motion.md) for changing those values over time.
The [Frame](api/pax-std/core/frame.md), [Mask](api/pax-std/core/mask.md), and
[EventBlocker](api/pax-std/core/event_blocker.md) references list their public APIs.
