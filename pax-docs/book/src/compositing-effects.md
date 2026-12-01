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
<Overlay>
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

Clipping changes visibility, not the child's layout size or application
state. A clipped child remains mounted. Nested Frames further restrict the
visible area; a child's transform does not free it from an ancestor's clip.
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
[timeline](animation-motion.md#timelines). Moving the source changes the
window without moving the content underneath it.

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

Living Quilt uses `alpha=true feather=2.0` for its moving color waves. See the
[live Living Quilt and its source](what-is-pax.md#try-it-living-quilt) for the
complete two-child composition: a colored quilt followed by a Group of repeated
animated paths that supplies the coverage.

Nested alpha masks on the content multiply their coverage, while ordinary
geometric clips further restrict the result. An empty or fully transparent
alpha source hides all content. Alpha masking modulates individual canvas
draws; it does not flatten the content into an isolated group before applying
transparency.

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
native and rendered content update together. Safari and iOS WebKit apply simple
opaque rectangular coverage synchronously; other shapes use prepared bitmaps.
During rapid changes, that bitmap coverage can lag the scene while a replacement
is prepared. Test animated overlaps on the browsers and devices you intend to use.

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

### Apple Liquid Glass

LiquidGlass provides an inherited effect scope for supported Apple native
surfaces. A Group inside it can supply a rounded glass surface, while
supported controls receive the native treatment:

```pax
<LiquidGlass x=24px y=24px width=280px height=160px
    spacing=12px variant="regular">
    <Group width=100% height=100% corner_radius=20>
        <Text x=20px y=20px width=240px height=32px
            style={font: "Arial", font_size: 18px, fill: rgb(36, 54, 47)}>Field notes</Text>
        <Button x=20px y=76px width=240px height=44px>Continue</Button>
    </Group>
</LiquidGlass>
```

`variant` supports `"regular"` and `"clear"`. `tint` supplies an optional
color; `spacing` controls grouping distance. `interactive=true` requests
the interactive treatment where supported. A nested
`<LiquidGlass enabled=false>` opts its descendants out of the inherited scope.

The Apple implementation uses native glass on macOS 26 and iOS/iPadOS 26
or later, with native visual-effect fallbacks on earlier supported OS
versions. The details differ by platform; for example, the current UIKit
implementation applies the interactive flag, while the macOS implementation
does not provide the same response. Web retains ordinary controls without
the Apple glass treatment. Give that fallback an intentional, readable
composition rather than depending on glass for contrast.

Use `examples/liquid-glass` to explore the native effect and nested
opt-outs on Apple targets. A successful web run checks the fallback, not
the Apple appearance. The [LiquidGlass API](api/pax-std/core/liquid_glass.md)
lists the scope's properties.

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

An experimental GPU subtree blur is available through
[`GaussianBlur`](#experimental-shader-containers). Configurable blend modes
and portable backdrop materials are not part of the current public toolkit.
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

## Experimental shader containers

Shader containers filter rendered descendants. The standard library includes
`GaussianBlur`, `Impressionist`, `Corona`, `Radiance`, `RimRefraction`,
`CloudGlass`, `Flashy`, and `PoolFloorSurface`, available through `use pax_kit::*;`.
Use these components for effects on drawn content; keep native labels and
controls outside the filtered subtree.

Shader containers are **opt-in**. Enable the `shaders` Cargo feature on
your existing `pax-kit` dependency (keep any existing `path` and other features):

```toml
[dependencies]
pax-kit = { version = "0.39.0", features = ["shaders"] }
```

Applications using `pax-std` directly can enable its `shaders` feature instead.
The feature is off by default in both debug and release builds. Template usage
does not enable it automatically; ordinary drawing, opacity, and masks do not
require it.

```pax
<Frame width=420px height=280px corner_radius=18>
    <GaussianBlur width=100% height=100% radius=8.0>
        <Ellipse x=40% y=40% width=120px height=120px fill=CYAN />
        <Rectangle width=100% height=100% fill=rgb(20,31,32) />
    </GaussianBlur>
</Frame>
```

WGPU captures vectors, renderer-backed `Image` nodes, and opaque Ellipsoids
when `3d` is also enabled. Native Text, NativeImage, controls, native materials,
descendant Scrollers, and `unclippable` descendants cannot be captured.
Unsupported content produces a diagnostic. A shader container may live inside
a Scroller, but not inside a detached mask source. Vello CPU displays the
children without the filter; see [CPU effect fallbacks](#cpu-effect-fallbacks).

Effects such as Flashy and CloudGlass use scoped [scene lighting](drawing-styling.md#light-scope-and-renderer-support).
For custom WGSL filters, see [Shader primitives](primitives.md#shader-primitives)
and the [shader lighting API](api/pax-runtime-api/shader_effect.md#lighting).

For examples of custom materials, explore the
[glass bricks](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/glass-bricks),
[curtain panel](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/curtain-panel),
and [rain pane](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/rain-pane)
fixtures. Each uses a shader on a plane; its README covers the controls and
rendering limits.

<a id="spatial-filter-composition"></a>

Filtering a spatial subtree flattens its appearance onto the container's plane.
See [Filters flatten depth](2d-and-3d.md#filters-flatten-depth) for how this
affects outside surfaces, input, native occlusion, and perspective.

Clips and opacity inside a shader container become part of its source image.
Descendant masks affect only that captured layer; they do not clip or restore
unrelated layers when surrounding native controls or source drawers change.
Clips outside the container apply to the filtered output, and the container's
own opacity applies after filtering. Nested containers run from the inside
out. Filters may expand beyond layout bounds by their declared sampling
support; an enclosing Frame clips that expansion. Layout and hit testing
continue to use the original tree.

The filtered output carries the container's presentation order. Moving a subtree
with a shader into an `Overlay` preserves the effect above ordinary page content,
including during an animated transfer and after it docks. The caller still owns
the effect's animation clock; keep advancing it while the moved content is visible.

Keep effects around the smallest useful subtree. Large captures, wide blur
radii, and animated children increase rendering work. Changing only effect
parameters can reuse the captured source, while changing its contents requires
rendering it again.

For an inexpensive exit, stop both source animation and shader `phase`, then
fade a stationary ancestor Group. WGPU can reuse the assembled pixels across
that opacity-only fade. Continuing paint, mask, or transform changes adds work;
opacity alone does not freeze those descendants. To animate a radial color field
without moving its capture bounds, animate the gradient's center inside fixed
geometry.

When filtered GPU content overlaps native content, native punch-through masks
continue to use the **original geometry and coverage opacity**. Ordinary
transforms, clips, and opacity still update those masks. Shader displacement,
output alpha, and blurred edges do not change the native cutout. This deliberate
approximation means native overlap need not match the filtered silhouette.
Native pixels are not sampled by the shader.

### Lighting a moving snakeskin panel

The [snakeskin fixture](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/snakeskin)
exports `Snakeskin`. Its staggered scales move together as a bend travels along
the body. The inside rows bunch and the outer rows spread. A grazing light
catches different scale crowns as the flank turns. Add the fixture crate as a
path dependency with default features disabled and import `snakeskin::Snakeskin`
in your component module.

```pax
<LightFrame width=100% height=480px>
    <Snakeskin width=100% height=100% base_color=rgb(16,16,18)
        scale_pitch=43.0 scale_overlap=0.2 speed=3.125
        wave_amplitude=0.2 wave_frequency=1.15 roughness=0.0/>
    <StripLight x={100% + 56px} y=48% anchor=50% width=520px height=1px
        rotate=90deg z=158px radius=1400px intensity=1.65/>
</LightFrame>
```

`scale_pitch` sets scale spacing in local pixels; `scale_overlap` controls how
far tips cover the next row. Use `speed` for travel, `wave_amplitude` and
`wave_frequency` for bending, and `roughness` for the reflection. Lights belong
to the host and can move over a held pose.

The relief changes shading on a plane, not its geometry. The effect uses half
resolution by default; set `full_resolution=true` for finer detail. Its clock
stops offscreen, and `speed=0.0` holds the pose. CPU rendering shows the base paint.
The fixture's README describes the controls and their ranges.

### Sunlit pool floors

The [pool-floor fixture](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/pool-floor)
exports `PoolFloor`, a straight-down view of rippling light on a colored floor.
Depend on the fixture package with `default-features = false` and import
`pool_floor::PoolFloor` in the Rust module that owns the template.

```pax
<PoolFloor width=100% height=320px density=1.0 amplitude=0.65 speed=1.0
    floor_color=rgb(0,197,211)/>
```

`density` sets pattern scale, `amplitude` controls refraction and focusing, and
`speed=0.0` holds the wave shapes. Zero amplitude shows the base paint. A scoped
light adds surface reflections independently of the moving bands on the floor.
Keep native foreground text and controls above the effect as siblings.
CPU rendering shows `floor_color` without animation.

The fixture uses the standard [`PoolFloorSurface` shader](api/pax-std/shaders/pool_floor_surface.md). To fit water to a
custom outline, project its painted shape into the shader and supply a wave
`phase` in seconds. The shape supplies both floor color and alpha coverage.
See [source tabs and button faces](components-composition.md#inputs-and-state-ownership) for
the `ButtonRim` preset.

### Built-in effects

`GaussianBlur.radius` is Gaussian standard deviation in local pixels, clamped
to 0–48. Zero leaves the source unchanged. Large radii use a reduced-resolution
approximation to lower sampling cost; `reference=true` keeps full resolution
for comparison. See the [GaussianBlur API](api/pax-std/shaders/gaussian_blur.md).

`Impressionist.mode` selects a procedural brush treatment. The enum is exported
alongside the component as `ImpressionistMode`:

| Mode | Treatment |
| --- | --- |
| `Basic` (default) | The original three scales of softly layered oval marks. |
| `Gauguin` | Broad directional sweeps, simplified color planes, and subtle bristles. |
| `VanGogh` | Evolving curling flows with highlight/shadow ridges suggesting thick paint. |
| `Signac` | Fine, closely packed rectangular dabs interweaving pale and chromatic pigment. |
| `Cezanne` | Varied patches of parallel marks and nested arcs, with broken blue-violet contours. |
| `Seurat` | Smaller, denser rounded points with restrained pale pigment. |

```pax
<Impressionist width=100% height=100%
    mode=ImpressionistMode::Cezanne size=24.0 seed=17>
    <Ellipse x=50% y=38% width=110px height=110px fill=rgb(248,213,141)/>
    <Rectangle width=100% height=100% fill=rgb(77,112,118)/>
</Impressionist>
```

The simulated paint relief changes color shading rather than surface geometry.
Pale pigment stays within source coverage;
transparent content does not acquire an opaque white background.

`size` controls brush scale in local pixels, clamped to 4–32. Each mode has its
own proportions, so a Seurat dot is smaller than a Gauguin sweep at the same
setting. Changing size redistributes the marks; it does not scale the scene.

`seed` fixes the marks' anchors. `phase` is a motion position controlled by your
application. Advancing it moves the brush field; holding it still freezes that
motion while source colors can continue to change. The same source, mode,
seed, size, and phase produce the same result.

For an interactive control, declare `pub brush_size: Property<f64>` on your
component, initialize it to `24.0` in its mount handler, and bind both a Slider
and the effect to it. Keep the native Slider outside the filtered subtree:

```pax
<Slider width=100% height=28px value=bind:brush_size min=4.0 max=32.0 step=1.0/>
<Impressionist y=44px anchor_y=0% width=100% height=240px
    mode=ImpressionistMode::VanGogh size={self.brush_size} phase={self.phase}>
    <Rectangle width=100% height=100% fill=rgb(77,112,118)/>
</Impressionist>
```

Here `phase` is another `Property<f64>`; advance it from a tick handler or
bind the effect's phase to a timeline to animate the flow. Leave it constant
to keep the brush field still. For adjustable speed, accumulate
`phase += delta_seconds * speed`: zero holds the current pose and negative
speed reverses it. Change the accumulated phase's rate rather than multiplying
total elapsed time by a changing speed, which would jump the current pose.
The same phase value always reconstructs the same motion position, so ordinary
Pax property transitions can ease or scrub it without simulation state.

See the [Impressionist API](api/pax-std/shaders/impressionist.md) for the
component's properties.

The `shader-studio` example compares all six modes and controls brush phase
separately from source animation.

Run the canonical example from the repository root:

```sh
pax-cli run -p examples/fixtures/shader-studio -t web
```

#### Corona

`Corona` emits a moving field around the contours of a two-color stencil,
including internal boundaries. The source stays crisp in front of the emissions.

```pax
<Corona width=400px height=260px tint=rgb(106,202,255) phase=0.25>
    <Ellipse x=50% y=50% width=160px height=160px fill=WHITE/>
</Corona>
```

`foreground` (white by default) and `background` (black by default) identify
the source palette: supply the distinct, opaque solid colors actually used by
the descendants. Foreground regions emit; background regions receive the
emissions, as does transparent space. Detection is independent of luminance,
so reversing both source colors also supports a dark mark on a light surface.
Transparent areas, antialiasing, and source opacity are supported; arbitrary
gradients or multicolor imagery are not suitable stencils for this effect.

The optional `tint` defaults to `None`, following `foreground`. Setting it changes
the emitted color without recoloring the source or changing its emitting shape.
Tint alpha scales emission coverage. The `surface` control independently shades
the source toward `background`; set it to zero to retain the original colors.

Use `emission` for strength, `reach` for distance in local pixels, `amplitude`
for flare-length variation, and `falloff` for attenuation. Advance `phase` in
cycles to animate; holding it still freezes the field while the source can
continue changing. The effect has no internal clock.

This is a stylized treatment, not a physical light simulation. CPU rendering
preserves the plain source. Try `pax-cli run --path examples/fixtures/logo-corona --target web`
and see the [Corona API](api/pax-std/shaders/corona.md) for ranges and defaults.

<a id="radiant-aperture"></a>

#### Radiance

`Radiance` projects light through a two-color stencil. Moving its light turns
the fan while the original silhouette stays crisp. Background-colored coverage
can transmit light and catch a polished sheen. Use [RimRefraction](#rimrefraction)
for contour glints.

```pax
<Radiance width=920.72px height=463.95px
    foreground=WHITE background=BLACK light_color=WHITE
    light_x=160.0 light_y=225.0 light_depth=340.0 brightness=1.70>
    <AnimatedPaxLogo width=920.72px height=463.95px
        background_mode=LogoBackgroundMode::Dark fill=BLACK letter_fill=WHITE
        progress=1.0 click_to_replay=false/>
</Radiance>
```

Match `foreground` and `background` to the source's distinct opaque solid
colors. Arbitrary multicolor or gradient sources are unsupported.
`light_color` defaults to white independently of that palette; its alpha scales
light strength. For a colored projection, set it explicitly. Transparent
exteriors, antialiasing, masks, and partial reveals remain supported.

`light_x` and `light_y` position the light in container-local pixels;
`light_depth` places it behind the stencil. Animate those properties or
`brightness` from your component. `reach` sets projected travel distance;
a smaller reach also reduces the area the effect must render.

Set `prism_dispersion=1.0` and `prism_saturation=0.25` for a restrained CMY fan.
Raise saturation for stronger color. Setting either to zero restores the
neutral or `light_color` projection.

`transmission` controls light through background-colored coverage, and `polish`
controls its sheen. Set both to zero for solid source colors with exterior
rays. This glass treatment uses the captured light field; it does not refract
arbitrary scene content behind the container.

The caller owns light animation. Pause it when the effect is hidden; lowering
nonzero brightness alone does not reduce the rendering work. The
[logo-radiance fixture](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/logo-radiance)
provides light, palette, and material controls. See the
[Radiance API](api/pax-std/shaders/radiance.md) for ranges and defaults.

#### Flashy

`Flashy` adds surface-anchored specular glints and atmospheric flares from scoped
scene `LightSource`s. Compose it with `Material::frosted(...)` on the child
vector for a broad grainy sheen. Both use the same light positions, colors,
intensities, radius falloff, and camera. Moving one light sweeps both responses
across the artwork; no independent sparkle clock is needed.

```pax
<LightFrame width=400px height=180px>
    <Flashy width=100% height=100% seed=17 spacing=18 brightness=1.4 flare=0.65>
        <Ellipse x=50% y=50% width=320px height=120px
            fill={paint: rgb(50, 65, 95) material: {Material::frosted(0.8)}}/>
    </Flashy>
    <LightSource x=200px y=90px z=180px width=1px height=1px
        anchor=0px radius=1200px intensity=2.0 color=WHITE/>
    <AmbientLight intensity=1 color=WHITE/>
</LightFrame>
```

Enable the `shaders` feature as described above. Reflectors sample captured
**alpha**, so dark and light painted areas can both host glints. Keep the page
background outside the container. Native `Text` cannot be captured; use vector
`Path` outlines for treated lettering. Thin outlines host fewer reflectors;
reduce `spacing` to place more. A changing alpha mask reveals or hides them.

| Property | Default | Meaning |
| --- | --- | --- |
| `phase` | `0.0` | Optional facet rocking in turns; leave fixed for a stationary surface |
| `seed` | `17` | Deterministic positions and reflector orientations |
| `spacing` | `18.0` | Local logical pixels between reflectors, clamped to 8–48; also scales glints |
| `brightness` | `1.4` | Glint strength, clamped to 0–4; zero preserves the captured material |
| `flare` | `0.65` | Atmospheric spread/strength, clamped to 0–5; zero retains pinpoint cores |

Control shared illumination with `LightSource.intensity`; control the surface
sheen with `Material::frosted(strength)`. Materials and effects already compose:
the material shades the vector, then Flashy filters those pixels. A plain or
unlit vector can also host glints. With no eligible direct light, Flashy adds
nothing. Point, strip, and directional lights obey normal LightFrame scope.

Flashy owns no clock. For the example, animate the light's `x` from `-100px` to
`500px`. Fixed lights and phase freeze the lighting. To rock facets as well,
animate `phase`; one turn loops seamlessly. Pause decorative motion when hidden
and provide a pause control.

Increasing `flare` extends the rays and haze without broadening the pinpoint
cores. Large flares cost more to render, and outer clips can cut them off.
Keep the container close to its artwork. Animating light or phase preserves
the reflector arrangement; changing spacing or seed redistributes it.

Flashy shades the container plane, not a depth or normal map of its children.
Use it for coplanar artwork. It does not blur or refract the backdrop, and CPU
rendering shows ordinary child paint. The fixture compares material sheen,
glints, and light motion:

```sh
pax-cli run --path examples/fixtures/flashy --target web
```

Migration from the earlier experimental recipe: replace Flashy's `light_x`,
`light_y`, `light_depth`, and `light_color` with a sibling `LightSource` inside
a common `LightFrame`; put `Material::frosted(sheen)` on the child fill/stroke.
Light coordinates are now in the scene's transformed frame. `brightness` only
scales glints; `LightSource.intensity` scales both responses. Retune intensity
and radius for the scene light's finite-radius falloff.

See the [`Flashy` API reference](api/pax-std/shaders/flashy.md) and
[materials guide](drawing-styling.md#lighting-and-materials).

#### CloudGlass

`CloudGlass` fills a vector silhouette with drifting gas inside a clear shell.
Lower `density` (0–8, default 2.9) to break the banks into wisps with clear
spaces between them. Lower `gas_opacity` (0–1, default 0.95) to fade the same
wisps in place. At zero density or opacity, the shell can still catch light.
Pixels with no gas, bevel or reflection have zero alpha.

```pax
<LightFrame width=320px height=56px>
    <CloudGlass width=100% height=100% button_rim=true phase=0.0>
        <Rectangle width=100% height=100% corner_radius=6 fill=WHITE/>
    </CloudGlass>
    <LightSource x=45% y=50% width=1px height=1px z=95px radius=640px intensity=0.9 color=WHITE/>
</LightFrame>
```

Use the child's alpha to shape the shell. Keep native labels, icons and hit
targets alongside it. The CPU renderer displays the child paint directly.
`gas_color` defaults to white and `billow_scale` to 23 local pixels (range
4–128). Supply `phase` in seconds of normal-speed drift, or hold it constant
for a still frame. At four times normal speed, advance it by four seconds per
elapsed second. A scoped direct light adds a sharp shell reflection and a
broader pool of light in the gas. `button_rim=true` adds a 2 px CMY contour
in the same pass. The effect samples its own silhouette and requires no
backdrop capture or animation textures. See the [CloudGlass API reference](api/pax-std/shaders/cloud_glass.md).

#### RimRefraction

`RimRefraction` adds localized CMY contour glints to GPU-rendered shapes without
projected beams or a glass sheen. Its default follows the alpha silhouette of
its children, so transparent space around the shape is required. The effect
preserves source alpha and blends color inward from the contour. It can tint
light surfaces as well as brighten dark ones.

```pax
<RimRefraction width=320px height=220px
    light_x=360.0 light_y=110.0 light_depth=120.0>
    <Ellipse x=20px y=30px width=240px height=160px fill=rgb(20, 24, 30)/>
</RimRefraction>
```

To let a pointer light or passing strip catch the contour, set
`scene_lighting=true` and place the emitter in scope. In this example the
point light sits over the center of a 56 px tall button and catches both its
top and bottom edges. Moving the light sideways moves both glints with it.

```pax
<LightFrame width=320px height=56px>
    <RimRefraction width=100% height=100% scene_lighting=true
        rim_width=1 light_color=rgba(255, 255, 255, 75%) light_threshold=0.30 saturation=0.94>
        <Rectangle width=100% height=100% corner_radius=5.333 fill=rgb(35, 38, 44)/>
    </RimRefraction>
    <LightSource x=50% y=50% anchor=50% width=1px height=1px
        z=95px radius=480px intensity=0.9 color=WHITE/>
</LightFrame>
```

In scene mode, `light_threshold` controls when a glint appears and `rim_width`
controls its thickness. Use `light_span=0.22` for a short focused glint from a
point or strip light; increase it to illuminate more of the edge. Ambient
light affects the source material, not the rim.

`hue_cycles` sets CMY repetitions within the glint, while `hue_travel` rolls the
palette as the light moves. Both follow light position rather than a clock.
Use `intensity` for highlight strength and `light_color` alpha for tint opacity.
The explicit light position, depth, radius, and brightness apply only in the
default mode.

A path's visible outline and transparent holes can both catch the light.
Closely spaced or subpixel features can merge in the coverage samples. With
the optional 3D feature, a captured opaque solid contributes its projected
silhouette. The lighting probes lie on the container plane. Keep native
labels, links' input surfaces and icons outside the filtered subtree.

For internal contours in two-color artwork, set `surface_color=Some(BLACK)`
and `contrast_color=WHITE`, matching its distinct opaque fills. Only the
selected color receives the rim, including antialiased mixed pixels. Reverse
those colors for white glass in black artwork. This palette mode does not
support arbitrary multicolor or gradient sources; alpha mode does.

Zero `dispersion` overlaps the CMY lobes into neutral light; zero `saturation`
also removes color. The effect preserves the source silhouette and alpha.
CPU rendering displays the ordinary children.

Try `pax-cli run --path examples/fixtures/rim-refraction --target web` to
compare the plain face, identity capture and CMY rim on both finishes.

The former `Radiance.rim_*` controls and `light_radius` have moved here:
`rim_intensity`, `rim_dispersion`, and `rim_saturation` become `intensity`,
`dispersion`, and `saturation`; `rim_width` and `light_radius` keep their names.
Use a separate container around the intended source and pass the same light
coordinates if both effects should share a light.
See the [`RimRefraction` API reference](api/pax-std/shaders/rim_refraction.md).

## Read more

Continue with [Scrolling and Viewports](scrolling-viewports.md) for content
coordinates and scroll-driven composition. Revisit
[Layout](layout-responsiveness.md) for transforms and bounds,
[Drawing](drawing-styling.md) for paint and geometry, and
[Animation](animation-motion.md) for changing those values over time.
The [Frame](api/pax-std/core/frame.md), [Mask](api/pax-std/core/mask.md), and
[EventBlocker](api/pax-std/core/event_blocker.md) references list their public APIs.
