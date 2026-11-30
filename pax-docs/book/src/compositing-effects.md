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

On iOS and iPadOS, the chassis applies native scene updates and presents Metal
surfaces in the same Core Animation transaction. Native text and Scroller
occlusion masks are also resolved and applied synchronously in that update,
so a new popup does not wait on separate mask callbacks to cover underlying
rows. Unchanged masks reuse their applied image; changed masks use a raster
cache or are generated before presentation. Cache misses therefore contribute
to frame time. Image loading remains asynchronous; supply a placeholder if
an image must be visible immediately.

## Choose the boundary

Earlier siblings in a Pax template appear in front of later siblings. Put
the label before its surface and the surface before its shadow. Nesting
gives a subtree a shared coordinate system, so moving or rotating its
container carries its descendants with it. See
[element order](template-language.md#element-order) and
[transforms](layout-responsiveness.md#transforms-and-origins) for those foundations.

Native text, images, controls, and clipping containers follow inherited layout
changes as well as changes to their own properties. Resizing or animating an
ancestor updates their native geometry; a changed text width also requests a
fresh measurement when its height is content-driven. This works in ordinary
2D builds without enabling the optional `3d` feature. With `3d` enabled, native
geometry follows the projected presentation instead.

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

An entrance animation may scale a native element to zero. While collapsed, it
has no drawable area, so Pax clears its native occlusion mask instead of trying
to invert that transform. The mask is recomputed when the element expands;
small nonzero scales keep their normal masking behavior.

Native controls also have geometric cutouts where drawn content overlaps them.
Within a clipped, independently composited Scroller, those cutouts stay in
content coordinates: scrolling the controls and drawings together does not
rebuild their masks. Shared ancestor clips remain on the native containers;
clips that apply only to an overlapping drawing remain part of its cutout.
Moving or changing the drawing itself still updates the overlap. Backends or
scenes that share a rendering layer across scrollers, or use escaped content,
retain conservative reconciliation. Tile preparation and visibility tracking
still follow scrolling independently of these masks.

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
| `alpha=true` | Painted alpha controls how much content remains visible at each point | GPU-rendered canvas content |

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

A primitive source combines all its fill and stroke layers before applying
its own opacity. Two opaque layers on one 50%-opaque source contribute 50%
alpha; two 50%-opaque layers on an opaque source contribute 75%. Layer paint
uses the full smoothed geometry bounds, independent of outline width or reveal.
Alpha sources use the same retained vector draws and offscreen surfaces as
ordinary group opacity. Group boundaries apply after their children compose:
two overlapping opaque shapes under `Group opacity=50%` produce 50% coverage
throughout, including their overlap. This differs from setting 50% opacity on
each shape, which produces 75% in the overlap.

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

The source is captured independently of the consuming content's ancestor clips
and opacity. Its alpha is then feathered, if requested, and combined with the
consumer's enclosing alpha mask. The content still uses its own ordinary clips
and opacity; those factors are not applied again inside the source.

Path strokes used as alpha sources respect `draw_start` and `draw_end`.
A reusable vector-producing component can supply the source too. Its template
expands and its mount handler runs normally; reactive properties, timelines and
tick/pre-render handlers remain live until the source is removed. For example,
A [mesh gradient](drawing-styling.md#mesh-gradients) on the painted surface keeps one continuous field across the word while handwriting reveals it.

Handwriter can reveal a colored surface as its generated stroke is drawn:

```pax
<Mask width=300px height=100px alpha=true>
    <Rectangle width=100% height=100% fill=rgb(0, 220, 235)/>
    <Handwriter width=100% height=100%
        stroke={paint: WHITE, width: 5px}
        draw_end=@timeline { duration: 2s, 0: 0%, 100%: 100% }>Pax</Handwriter>
</Mask>
```

The source is a live component tree, but its output goes only to the mask. It
does not create visible native surfaces or input targets. Native Text and
controls—including Handwriter's invisible selectable text equivalent—do not
contribute mask pixels. Keep a text equivalent outside the mask when a vector
reveal carries meaning. Source mount handlers can still perform application
side effects, so use the same lifetime/cleanup discipline as visible components.
Detached sources do not receive viewport-proximity events: their local geometry
supplies the mask and does not represent visible viewport content.

This does not make every component a supported source: the rendered leaves
must still be supported vector shapes. Scrollers and native leaves inside the
source are excluded; this does not capture across native surfaces. The default
geometric mode also differs from painted alpha:
a Path's nonempty draw range contributes its complete stroke outline to
geometric coverage, not the progressively drawn segment. Use `alpha=true` for
handwriting reveals.

Add `feather=2.0` to the Mask to soften its painted coverage. `feather` is the
Gaussian standard deviation in logical pixels, rather than a percentage or a
Pax length literal. It defaults to zero; negative values are treated as zero.
It affects alpha masks only and does not blur the revealed content itself.
Captures include a gutter for the blur's three-standard-deviation support,
including nested feathering, so tile edges do not cut off nearby source pixels.
If the padded capture exceeds the GPU texture-size limit, the mask hides its
content and reports a rendering diagnostic.

Living Quilt uses `alpha=true feather=2.0` for its moving color waves. See the
[live Living Quilt and its source](what-is-pax.md#try-it-living-quilt) for the
complete two-child composition: a colored quilt followed by a Group of repeated
animated paths that supplies the coverage.

Nested alpha masks on the content multiply their coverage, while ordinary
geometric clips further restrict the result. An empty or fully transparent
alpha source hides all content. Alpha masking modulates individual canvas
draws; it does not flatten the content into an isolated group before applying
transparency.

On WGPU, a source whose drawing bounds miss a tile's padded capture domain
uses a shared transparent mask without allocating full-size capture surfaces.
This does not suspend the source component or its reactive updates. Moving it
back into the domain restores its coverage, and nearby off-tile geometry is
still captured when its feathered edge can contribute.

WGPU captures the intersecting source bounds and processes alpha only over those
bounds plus the feather halo. Nested masks keep their own bounds and combine in
surface coordinates. With zero feather, extracting captured alpha and multiplying
the enclosing mask take one pass; no blur passes run. These optimizations are
automatic in debug and release builds and preserve source-side opacity, clips,
and stroke reveals.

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

Spatial sources use the same depth and bounded group-fade compositor as the
main canvas. Source geometry is isolated from visible scene ordering; it
cannot occlude outside content. The [Surface / Solid fixture](https://github.com/paxproject/pax/tree/dev/examples/fixtures/solid-intersection)
includes a **Mask study** with rotation, feather, opacity, and unmount controls.
This enables solids as sources, not alpha-masked solid content: placing an
Ellipsoid in the mask's first child remains unsupported. CPU rendering omits
Ellipsoids. Shader containers inside detached sources remain unsupported.
`Cuboid` preserves its existing paint behavior by using rectangular faces for
alpha-masked content; eligible opaque bodies use a retained mesh elsewhere. See
[Cuboids with live face content](layout-responsiveness.md#cuboids-with-live-face-content).

On WGPU, paint, layer opacity, and stroke-reveal changes reuse retained geometry. A
changing reveal redraws the source texture with GPU draw-range parameters; it
does not trim and tessellate a new outline on the CPU. Unchanged captures reuse
their pixels. Removing a source retires its retained draws, mask textures, and
capture resources. Vello CPU replays dirty vector captures and reuses raster
storage across tiles. Its feathered capture, including the three-sigma halo,
must fit within 4096 pixels in each dimension; an oversized or nonfinite
capture hides masked content and reports a bounded diagnostic.
This limit is evaluated against the complete tile, including during a partial repaint.

Changed vector paint can update existing GPU buffers when the draw owns them
exclusively and their capacity is sufficient. Shared draws keep independent
pixels by allocating a replacement when needed. This reduces allocation churn;
it does not eliminate uploads or the cost of redrawing an animated capture.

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

The WGPU renderer retains cropped opacity textures between frames. For ordinary
2D opacity groups, when their bounds animate, it can reuse a texture with spare capacity instead of replacing
it for each pixel-sized change. A new allocation adds up to one eighth on each
axis, limited by the capture surface; a retained allocation never exceeds twice
the current cropped pixel area. Substantial shrinkage or a changed aspect ratio
reclaims excess capacity. Removing the capture releases its retained resources.
This trades a bounded amount of texture memory for fewer allocations; animated
content still needs drawing and copying. Spatial composition uses a separate
surface-bounded allocation policy. Alpha-mask textures keep their exact source
dimensions; [shader captures](#experimental-shader-containers) retain their own
spare capacity while preserving exact visible bounds.

Paint alpha remains useful for a different purpose. Lower a background's fill
alpha to let content behind it show through while its label stays crisp. Set
the container's opacity to fade its assembled canvas artwork. See
[paint alpha](drawing-styling.md#color-and-transparency), including `rgba` units.
Independent sibling fades still overlap using source-over; complementary
opacities do not keep a crossfading silhouette fully opaque. Spatial GPU groups
preserve internal opaque occlusion while fading, including a bounded form of
outside depth interleaving; see [Spatial group fades](layout-responsiveness.md#spatial-group-fades)
for its scene-view budget and native-surface limits.

**Current backend limits:** both renderers compose each canvas portion
separately. Live native text and controls, and content in separate native
Scroller surfaces, fade independently. Their overlap can therefore differ
from an exact image of the whole mixed subtree. The native coverage masks
below remain approximate. The focused `examples/fixtures/group-compositing` fixture
has matching overlap probes on web WGPU, native macOS, iPhone/iPad simulators
and a physical iPad. Its interrupted exit preserves edited native text on
web, macOS and that iPad. These checks do not establish full accessibility
coverage or performance for larger applications. Those historical platform
checks predate the Vello CPU migration; CPU coverage is established separately
by software pixel tests and browser checks.
There is no author-selectable legacy mode.

WGPU retains visible group content across opacity changes. At zero opacity,
the group contributes no color pass. When it becomes visible again, it can
reuse its previous capture if the content still matches. Source image,
paint, transform, clip and lighting changes invalidate that content; outer
translation and native mask updates still perform work. Group surfaces add
memory and composition passes, so caching is not a guarantee of faster frames.
Ordinary WGPU opacity groups use scratch surfaces bounded to their visible
content, with spare capacity for small size changes. At full opacity, a valid
capture can still be reused; changed content draws directly instead of refreshing
an unnecessary capture. This preserves group blending during partial opacity.
Vello CPU compares replayed drawing commands with the last presented frame.
Unchanged tiles need no rasterization or upload. Changed tiles recompose the
affected rectangle, including its backdrop, opacity groups, clips and masks;
pixels elsewhere stay on the browser canvas. Tile reassignment or resizing
requires a complete repaint. It reuses framebuffer storage across sequential
tiles and does not retain composed group pixels separately. Fully opaque scopes bypass
isolation and fully transparent scopes skip painting. Nested alpha sources
require additional temporary raster storage. The browser still owns live
native text and controls.

Opacity does not unmount a component, disable a control, or manage keyboard
focus. Keep those state and interaction decisions explicit. Likewise, a
visual mask is not an accessibility description or a promise of pixel-exact
hit testing for every control. See
[Accessibility and Native Controls](accessibility-native-controls.md#focus-and-keyboard-interaction).

## Native compositing

Pax draws vector primitives and Image content through its renderer. Text,
NativeImage, and form controls use native surfaces supplied by the browser
or operating system. Those surfaces share the Pax scene's transforms and
ordering, even though they are not all painted into the same canvas.

To make rendered content appear above a native control, Pax computes its
coverage and masks the corresponding portion of the native surface. This
is often called **punch-through** in the implementation. You normally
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

On Apple targets, changing coverage can require CPU rasterization of native
punch-through masks. These masks store one coverage byte per pixel, and unchanged
results are cached. A moving or fading overlay can invalidate that cache every
frame, so a large masked surface can still be expensive. Native and rendered
content are published synchronously to keep their coverage aligned. The browser
uses SVG/CSS masks; the Apple rasterization cost is not a measurement of that path.
On macOS, editable text and form controls use live layer masks, preserving native
caret and selection updates as coverage changes. Read-only Text under affine
presentation uses snapshots that consume the same coverage, including fully
hidden pixels and partial opacity; changing text reapplies the mask to the new
snapshot. Experimental perspective hosts keep their native content live; see
[perspective support](layout-responsiveness.md#experimental-perspective).

Safari and iOS WebKit apply native punch-through coverage directly through CSS
when it is exactly one opaque, axis-aligned rectangle. This includes a panel
whose other occluding shapes are safely inside that rectangle. Its coverage
updates synchronously with native patches, without waiting for an image to
encode or decode. Rounded corners, translucent coverage, protruding shapes,
and geometry that cannot be proven rectangular retain the bitmap path; no
authored opt-in or special navigation component is needed.

For that bitmap path, decoding an SVG image does not guarantee that WebKit has
rasterized it for CSS composition. Pax rasterizes the occluding paths and their
clips at the screen's pixel density, cropped to their conservative bounds. An
opaque CSS base minus this bitmap preserves the rest of the element without encoding a
mostly empty viewport-sized image. Partial opacity is preserved; changing
display density regenerates the bitmap.

Where worker-side 2D canvas is available, rasterization and PNG encoding run in
one worker shared by the mounted host's native masks, with one raster job active
at a time. Bitmap decoding and the CSS handoff remain on the browser's main
thread. This avoids synchronous PNG compression delaying input and rendered
tile preparation. Hosts without worker-side canvas, or with a Content Security
Policy that blocks `blob:` workers, retain main-thread preparation; correct
coverage does not require weakening the site's policy. That fallback can still
stall on large changing masks. Disposing the host terminates its mask worker.

Pax keeps the previous ready mask until the replacement bitmap has decoded.
There is at most one preparation in flight per element; rapid changes coalesce
to the latest pending request rather than building a queue. Animated coverage
can therefore lag the scene while preparation is busy. Before the first mask
is ready, the surface retains its existing presentation. Preparation failure
retains the last ready mask. Replacement releases the old bitmap and URL;
clearing a mask, removing its element, or disposing the host cancels pending
swaps and releases their resources. Switching to synchronous rectangular
coverage also cancels obsolete jobs, whose completions cannot overwrite it.
Other browsers retain their synchronous SVG-reference path. This handoff does
not change tile budgets or guarantee
readiness of incoming rendered content.

Inside browser-owned scrollers, the Web host keeps native content above its
sibling GPU canvases in a dedicated compositing wrapper. This prevents Safari
from painting an accelerated canvas over native text despite the authored
stacking order. The compositing hint belongs only to registered scroller-island
wrappers and is released when they are replaced or disposed. Individual text
and control elements are not pinned to composited rasters, so projected content
can still rerasterize as its scale changes. Frame clips, native punch-through
masks, and authored z-order remain in force; this does not change tile budgets.

On macOS, masked Text snapshots include the text's painted overflow when
`clip=false`; entering an overlap does not itself crop the label to its layout
box. `clip=true` and ancestor Frame clips still constrain the text. Occlusion
candidates are currently selected using layout bounds, so give text a box that
covers its visible content when accurate masking of all overflow is required.

### Updating native content

Only mounted scene nodes participate in native occlusion invalidation. Settings
providers can remain reactive as detached sidecars without requesting visible
coverage records. Mounted mask-source subtrees still invalidate their captured
geometry and owning mask, including nested sources. This is a lifecycle boundary,
not viewport culling: mounted offscreen content still participates, and mounting
or removing content separately reconciles its scene membership.

Ordinary leaf animation updates shared scene geometry and queries nearby native
surfaces to refresh punch-through masks. Both the old and new coverage matter:
a moving or disappearing shape must uncover the surface it leaves behind.
`Path` retains its local fill/stroke coverage across placement and common-opacity
changes, so moving a stroked path does not regenerate its stroke outline. The
runtime still maps that shape into the current presentation and updates nearby
native masks. Layout, shape, and paint changes invalidate the local coverage;
each mounted occurrence owns its cache and releases it on unmount. This applies
to both 2D and 3D runtime builds, independently of the rendering backend.
Scroll-content geometry stays indexed in content coordinates, so scrolling a
clipped, independently layered scroller queries the old and new visible regions
without reindexing every descendant. Nested Scrollers and Frames retain their
compositing topology during scroll-only movement: Pax refreshes affected container
presentation bounds and nearby native masks in the descendant scroll islands.
Rotated views use a conservative query envelope consistent with native masking.

Moving, scaling, rotating, or resizing an existing clipped scroller also retains
its content layer when that scroll island and its descendants remain isolated.
The runtime refreshes the affected clip branch, container presentation bounds,
and native masks, rather than rebuilding unrelated scene branches. Changes to
viewport or content extents update surface planning without being treated as
layer-ownership changes. This is shared-runtime behavior, not a web-only CSS
shortcut; it still depends on the backend enabling isolated scroll layers.

When an existing Frame or geometry Mask animates its clip, the shared runtime
updates the drawables, native elements, and nested containers that inherit it,
including those reached through layout-only groups. It checks native masks
overlapping their old or new paint. Adding/removing a clip boundary still changes topology
and requires full reconciliation. This does not change exact clipping into
bounding-box clipping; bounds only narrow which native masks need recomputing.

On macOS and iOS, the Swift native host also applies leaf patches to retained
views by element ID. An unchanged native control keeps its view, selection, and
focus. Opacity and stacking updates avoid rewriting native geometry; actual
scale changes still use the platform's geometry path. On macOS, updated native
content keeps its punch-through mask even when the mask geometry is unchanged.
On macOS, clipped scroller islands containing native leaves can also detach
offscreen Text and NativeImage views outside the renderer's warm region. This
uses the same geometry index and platform prewarm margins as canvas rendering;
it does not change the fixed margins of `@viewport_proximity_*` events. The
runtime keeps the Pax nodes alive, and the native host retains each view and
continues applying its patches. Re-entry restores that instance with its latest
content, geometry, mask, and stacking order. This reduces the attached AppKit
hierarchy, rather than the number of Pax nodes or retained native instances.

Editable text, focused or selected text, text overflowing its layout bounds,
glass-backed content, and other native controls stay attached. Enabling VoiceOver
or Switch Control restores the full native hierarchy. This culling optimization
is currently macOS-only; web, iOS, and iPadOS retain their existing behavior.
Nested presentation containers and unclipped/escaping content keep the
conservative view-detachment path (their native views stay attached).

Adding or removing ordinary vector/native leaves retains unchanged coverage
and recomputes nearby native masks from the old and new overlaps. Pax still
walks the tree to establish paint order: a numeric z-order shift caused by an
insertion is not treated as a change to every later drawing. The GPU renderer
updates retained order, including cached tile replay, without rebuilding those
drawings. Real reordering still updates composition and native punch-through;
unchanged relative order preserves cached opacity and mask-source captures.
Custom render backends that do not support retained order updates use redraw.

During an [exit transition](animation-motion.md#retention-and-interrupted-motion),
children remain mounted until their exits finish. Checking for completion does
not itself invalidate scene topology while the retained children are unchanged.
Animated paint, opacity, and geometry still update normally; actual removals or
interrupted transitions continue to reconcile the mounted scene.

Clip-boundary or scroller-ownership changes, singular scroller transforms,
escaping unclippable branches, and scroll domains with
disabled clipping or disabled scroll islands currently use full
reconciliation. These optimizations do not guarantee a particular frame
rate; layout, native controls, and GPU work still contribute to frame time.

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

The experimental Windows `ScrollViewer` adapter retains native mouse-wheel
input when its visual is redirected through a fractional mask. Server 2022/T4
NativeScene checks cover mask/input behavior and default prevention in visible
and captured native controls. Ordinary Debug and default baked Release
Rust-callback wheel fixtures each passed 121 assertions across 14 cases with
30 native observations and normal retirement, using the ordinary CLI and
automatic SDK without an override. These include the DX12 cache-budget and
startup-subtiming changes. Fresh Debug and default baked Release snapping
fixtures on that same core passed 36 checks each. CLI Release website checks cover demos,
all 72 exact source occurrences, and local-route retirement/return. The package
with the D3D12 cache allocation-budget correction and startup reconciliation
diagnostics has aggregate coverage across an interrupted combined run and a
successful resource-section/route replay; the earlier package passed one combined
matrix. Selection, clipboard and responsive checks retain separate package
provenance. See the
[Windows probe guide](https://github.com/paxdotdev/pax/blob/main/tests/src/native-platform-probes/windows/README.md#website-acceptance-workload)
and [desktop qualification boundary](targets-build-deploy.md#current-desktop-limits)
for exact scope and omitted interactions. Touchscreens, precision touchpads,
open native popups, and exhaustive whole-site behavior remain unqualified.
The alpha-only color approximation above remains. Test both final colors and
interactive overlaps on the target where they will ship.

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

Windows and Linux also paint this solid background in the native layer. An
opaque background hides the controls underneath; a translucent background
dims them, and a fully transparent background still blocks pointer input.
Changing `background` updates the retained surface without replacing its input
node. Its color alpha combines with the node's `opacity`, clipping, and native
occlusion mask. This does not change the separate approximation for translucent
vectors above native content described earlier in this chapter.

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
input and frame delivery active. This makes stable-scene comparisons possible;
the [fixture instructions](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/neon-opacity)
also describe opt-in native resource counters and their measurement limits.
Verify the target and renderer you intend to ship: web, macOS, iOS, and
iPadOS share the authoring model, but their native surfaces and effect
implementations have the qualifications described here.

## Read more

Continue with [Scrolling and Viewports](scrolling-viewports.md) for content
coordinates and scroll-driven composition. Revisit
[Layout](layout-responsiveness.md) for transforms and bounds,
[Drawing](drawing-styling.md) for paint and geometry, and
[Animation](animation-motion.md) for changing those values over time.
The [Frame](api/pax-std/core/frame.md), [Mask](api/pax-std/core/mask.md), and
[EventBlocker](api/pax-std/core/event_blocker.md) references list their public APIs.

## Experimental shader containers

A userland primitive can filter its rendered descendants with a sequence of
WGSL fragment passes. `pax_std::shaders` provides `GaussianBlur`,
`Impressionist`, `Corona`, `Radiance`, `RimRefraction`, `CloudGlass`, and `Flashy`, also exported by `pax_std::*` and `pax_kit::*`. They use the
same public renderer extension API available to your own primitives. The
`shader-studio` example imports these standard-library components.

Shader containers are **opt-in**. Enable the `shaders` Cargo feature on
your existing `pax-kit` dependency (keep any existing `path` and other features):

```toml
[dependencies]
pax-kit = { version = "0.39.0", features = ["shaders"] }
```

This enables both the standard-library effects and the generic renderer support
for custom effects. Applications using `pax-std` directly can enable its feature
of the same name. Existing applications using shader containers must add this
feature before rebuilding. `shader-studio` already enables it.

The feature is off by default in both debug and release builds. Without it,
shader components, runtime hooks, capture/compositing code, and their runtime
WGSL validation path are excluded. On web, this also avoids embedding the
Naga WGSL parser/validator in the application Wasm. Ordinary drawing, opacity,
and masks remain available. Cargo features are additive: if any dependency
enables `shaders`, the support is included even when no effect is mounted.
Template usage does not automatically enable the feature. When enabled,
effect textures and pipelines are still allocated only when needed.

```pax
<Frame width=420px height=280px corner_radius=18>
    <GaussianBlur width=100% height=100% radius=8.0>
        <Ellipse x=40% y=40% width=120px height=120px fill=CYAN />
        <Rectangle width=100% height=100% fill=rgb(20,31,32) />
    </GaussianBlur>
</Frame>
```

This experimental slice captures vectors, renderer-backed `Image` nodes, and
opaque `Ellipsoid` meshes when `3d` is also enabled.
Native `Text`, `NativeImage`, controls, native materials, descendant Scrollers,
and `unclippable` descendants cannot be captured; unsupported content produces
a diagnostic. A shader container may live **inside** a Scroller. Effects inside
detached mask sources are also unsupported. WGPU executes the shader; Vello CPU preserves the ordinary child content
without applying the filter, as described below. The first target is web WebGPU, with
Metal pixel tests covering the shared renderer.

<a id="spatial-filter-composition"></a>

Custom shader primitives can request scene lighting by setting
`ShaderEffect.lighting = Some(ShaderLighting::default())`; use `None` for filters
that do not need it. The runtime supplies the container's world plane, scoped
light mask, and camera. Existing Rust recipes must add `lighting: None` when
upgrading. WGSL receives these helpers without declaring resources:

- `scene_specular(p, normal, shininess)` returns summed RGB specular irradiance.
  Position uses effect-local pixels; normal uses an orthonormal surface tangent
  frame, so scaling the artwork preserves facet slopes. Shininess is positive.
- `scene_world_position(p)` and `scene_world_normal(normal)` convert to world space.
- `scene_light_count()` returns the number of eligible direct lights (up to eight);
  lights outside this node's scope do not contribute.
- `scene_ambient()` returns eligible ambient RGB illumination.

Point, strip, and directional sampling uses the same calculation as vector
materials. Opted-in effects invalidate when their eligible lights or camera
change. Unlit source pixels can remain cached while only the shader reruns;
light-reactive child materials also redraw their source. Changing lighting
reuses shader pipelines and pass textures. Without opt-in the helpers return
no illumination. Low-level renderer callers must provide the resolved
`ShaderLighting` plane and mask themselves.

For effects that shade each light separately, `scene_light_mask()` returns the
eligible slots as bits. A slot identifies a light within this sample; membership
can change when lights are enabled, moved between scopes, or replaced.
`scene_incident_light(p, slot)` returns the world direction toward the emitter,
`distance` in world pixels (negative for a directional light), and `rgb` with
intensity and attenuation already applied. A strip samples its closest point.
Ineligible or invalid slots return zero energy. At exact coincidence a finite
light has zero direction and distance. `scene_view_direction(p)` points from the
effect surface toward the viewer for both orthographic and perspective cameras.

For example, this WGSL function collects rear illumination relative to the
viewer. The geometric plane decides the side, so tilting the plane or reversing
the camera also changes which lights shine through.

```wgsl
fn rear_illumination(p: vec2<f32>) -> vec3<f32> {
    let plane = scene_world_normal(vec3<f32>(0, 0, 1));
    let normal = select(-plane, plane, dot(plane, scene_view_direction(p)) >= 0.0);
    var rgb = vec3<f32>(0.0);
    var mask = scene_light_mask();
    while mask != 0u {
        let light = scene_incident_light(p, firstTrailingBit(mask));
        mask &= mask - 1u;
        rgb += light.rgb * max(-dot(normal, light.direction), 0.0);
    }
    return rgb;
}
```

The [glass-bricks fixture](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/glass-bricks)
combines colored rear illumination with front reflections on a moulded rim.
The shader approximates depth on a single opaque-backed plane. Each roaming
point light clears the wall by its full radius before beginning another pass.
Use **Brick size** to scale both dimensions of the square bricks and **Rear speed**
to slow, hold, or accelerate the lights while preserving their individual speeds.
Switch to **Light mode** to compare the material on white. The fixture exposes
the inner lip and outer shoulder highlights separately, along with color,
intensity and radius for each rear light.
The appearance does not require sampling content behind the wall.

The [curtain-panel fixture](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/curtain-panel)
uses a gathered height field to shade black sateen. Pause the draft and move
the strip light to see the highlight travel across a stationary fold. Fold
spacing stays in local pixels as the panel resizes. Relief affects shading
on the container plane. The shader declares a
[solid-color input](primitives.md#shader-primitives) and shades at half
resolution by default. The resolution control also offers full resolution.
The CPU renderer shows a plain dark panel.

The `rain-pane` fixture uses these helpers with an analytic shared water contour
over a dark captured Rectangle. Drops land across the glass as brief splotches,
then develop smooth tails as they descend with seeded creep-and-slip timing.
Nearby drops contribute to a shared potential before shading, giving contacts a
fuller pooled shape. Its 0–12× rain-frequency control changes arrival cadence without
speeding descent. Tight specular highlights leave the underlying source visible
without a diffuse body-colour fill. The surface is passive and uses neither generated image uploads
nor persistent fluid simulation.
Three drifting cyan, magenta and yellow point lights demonstrate coloured illumination from ordinary
scoped `LightSource` nodes, with white point and strip comparisons available.
Those emitters and their animation belong to the example; `WetPane` consumes its
host's scoped lighting and creates no lights of its own.
The effect defines the tuned surface defaults, and the fixture initializes its
controls from them; a host can override individual properties and drive `time`.
Its water and light clocks can be paused independently,
and its plain-Rectangle and identity-filter views separate the visual effect
from capture overhead. Foreground Text and controls remain outside the capture.
This is a web/WGPU study, not a texture-map material or backdrop-refraction API;
CPU treatment is deferred. See the fixture's
[controls and limitations](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/rain-pane).

With `3d` and `shaders` enabled, a shader container resolves the internal depth
of its subtree before filtering. Its result is a flat image on the container's
plane. Outside surfaces and solids intersect that plane, including when it is
tilted; they do not interleave with the filtered descendants' original depths.
This applies to nested shader containers too: the inner result is a plane in
the outer capture. Node/group fades inside the capture use the same bounded
spatial compositor as the main canvas.

```pax
<GaussianBlur width=320px height=240px rotate_y=18deg radius=5.0>
    <Ellipsoid x=50% y=50% width=180px height=180px depth=120px
        color=rgb(75, 212, 184)/>
    <Rectangle x=50% y=50% width=240px height=100px rotate_y=-30deg
        fill=rgb(65, 111, 191)/>
</GaussianBlur>
```

Logical hit testing still uses the descendants' original geometry. Native
occlusion retains the pre-effect geometry/coverage approximation described
below; it does not adopt the filtered pixels or output plane. Keep native text
and controls outside the capture. Ordinary `Mask` continues to act as a
projected aperture without flattening its consuming content. An alpha mask
may mask a shader's planar output, but cannot directly mask a solid inside
the capture. Shader effects inside detached mask sources remain unsupported.

Clips and opacity inside a shader container become part of its source image.
Descendant masks affect only that captured layer; they do not clip or restore
unrelated layers when surrounding native controls or source drawers change.
Clips outside the container apply to the filtered output, and the container's
own opacity applies after filtering. Nested containers run from the inside
out. Filters may expand beyond layout bounds by their declared sampling
support; an enclosing Frame clips that expansion. Layout and hit testing
continue to use the original tree.

With `3d` and a perspective `@camera`, shader sampling coordinates remain local
to the effect container. The renderer projects those coordinates into the source
capture and clips output at the camera's near/far planes. A blur radius therefore
follows the surface's local units. Detached vector alpha-mask sources likewise
project into their consuming canvas, including a scroller's content space;
feathering remains measured in that canvas's logical pixels. Existing capture
restrictions and allocation limits still apply.

The filtered output carries the container's presentation order. Moving a subtree
with a shader into an `Overlay` preserves the effect above ordinary page content,
including during an animated transfer and after it docks. The caller still owns
the effect's animation clock; keep advancing it while the moved content is visible.

WGPU reuses capture textures when only their origin changes. Shader captures also
retain spare texture capacity, so small animated changes in their pixel dimensions
can reuse the source and pass textures. The visible capture bounds and sampling
coordinates remain exact; unused storage neither stretches nor expands the output.
Transformed or changed content still needs rendering. Growing past that capacity,
substantially shrinking the capture, or changing its shader program can allocate
new textures. Use `sample_input0`, `sample_input1`, and `input0_pixel_size` to address
the active image; raw texture dimensions include the renderer's spare capacity.
The runtime also [bounds unfinished GPU frames](how-pax-runs.md#from-a-property-change-to-the-screen),
so a costly effect cannot build an unbounded queue of old animation states.
The capture envelope includes descendant drawing bounds and sampling support,
so a moving child that extends beyond the container can change that envelope
although the container's layout size is fixed.
On first display or when a scrolled-away surface is recreated, the renderer
replays the complete filtered subtree from settled scene state. This does not
advance the application clock or require an animation or geometry change to
produce the first frame; stationary filters work too.
Source paint and shader-parameter changes also update already-visible tiles
while new scroll tiles are being prepared. A palette switch does not require
replaying an animation or changing the source geometry.

Effect bounds are checked against each tile's padded sampling domain before
setting up capture attachments. Off-tile effects do not allocate or clear those
attachments. Visible sources use scratch color and stencil attachments bounded
to their aligned capture envelope, including sampling support and spare capacity,
rather than the entire padded tile. The larger sampling domain defines coordinates;
entering it does not allocate or clear a separate tile-sized stencil. This preserves coarse sampling alignment
across adjacent tiles. A cached source needs no capture setup even when shader
parameters change. This is a rendering optimization, not deferred component
mounting; reactive updates and the sampling support of nearby effects remain
active.

Sampling domains are isolated per effect: an animated sibling's padding does not
invalidate an unchanged source capture elsewhere on the tile. Nested effects
include their ancestors' sampling needs, and detached alpha masks include the
needs of the effects that actually consume them. This preserves off-tile samples
without making every capture pay for the largest unrelated effect. Changes to an
effect's own source, sampling domain, or dependencies still require recapture.

Recapturing an unchanged subtree for a new scroll tile is rendering work, not
a scene edit. It redraws the required canvas descendants without invalidating
their settled layout or geometry, including through nested shader containers.
The tile can then finish preparation and submission without waiting for an
unrelated application change. Actual content and layout changes still follow
the normal reactive update path.

During incremental startup, shader captures follow mounted presentation children,
just like ordinary drawing. Deferred children join the capture when they mount;
an early viewport reveal does not force the remaining subtree to expand.

For an inexpensive exit, stop both source animation and shader `phase`, then
fade a stationary ancestor Group. WGPU can reuse the assembled pixels across
that opacity-only fade. Continuing paint, mask, or transform changes adds work;
opacity alone does not freeze those descendants. To animate a radial color field
without moving its capture bounds, animate the gradient's center inside fixed
geometry. Keep effects around the smallest useful subtree.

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

`scale_pitch` measures the distance between rows along the body in logical
pixels and defaults to 43. A wider panel reveals more scales. `scale_overlap` (0–2, default 0.2)
adjusts how far the tips cover the following row at that pitch. At 0 the rows
meet edge to edge. Higher values expose less of each underlying scale.

The default `speed=3.125` moves one pitch every 1.28 seconds. At 1× it takes four seconds. Zero holds the
current pose, and values through 16 speed up both travel and bending. `wave_amplitude` (0–2, default 0.2) controls the bend
and rib excursion. Zero gives straight travel. `wave_frequency` (0.25–3,
default 1.15) controls how closely the bends follow each other. At 2× the bends
are half as far apart and pass twice as often at the same travel speed. Scale
spacing is still set by `scale_pitch`. `roughness` ranges from 0 (the polished default) to 1
(broader reflections). The lights belong to the host. For pointer tracking,
move an eligible point light over the panel, as demonstrated in the fixture.
Lights can still move over a held pose.

The GPU computes relief on a single plane. It supports scoped illumination
and planar composition. Scale ridges affect shading only. The default shader
output uses half backing resolution on each axis. Set `full_resolution=true` for
fine-scale detail. The panel clock stops outside the viewport. A host can bind
`speed=0.0` for reduced motion. The CPU renderer draws the selected base paint.

### Sunlit pool floors

The [pool-floor fixture](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/pool-floor)
exports `PoolFloor`, a straight-down view of rippling light on a colored floor.
Depend on the fixture package with `default-features = false` and import
`pool_floor::PoolFloor` in the Rust module that owns the template.

```pax
<PoolFloor width=100% height=320px density=1.0 amplitude=0.65 speed=1.0
    floor_color=rgb(0,197,211)/>
```

Density scales the pattern in logical pixels. A wider panel reveals more water.
Amplitude controls refraction and focusing. Zero amplitude shows the base paint.
Zero speed holds the current wave shapes, so a moving scoped light can still
catch a reflection. The moving bands on the floor assume steady overhead sun.
The wave troughs follow `floor_color`. White paint produces gray troughs and white crests.
A scoped point, strip, or directional light adds a separate surface reflection.
The effect uses the panel's own paint. Place native foreground text and controls
above it as siblings. On CPU the panel displays the same floor color and the
water clock stays idle.

The fixture uses the standard [`PoolFloorSurface` shader](api/pax-std/shaders/pool_floor_surface.md). To fit water to a
custom outline, project its painted shape into the shader and supply a wave
`phase` in seconds. The shape supplies both floor color and alpha coverage.
See [source tabs and button faces](components-composition.md#inputs-and-state-ownership) for
the `ButtonRim` preset.

### Built-in effects

`GaussianBlur.radius` is Gaussian standard deviation in local logical pixels,
clamped to 0–48. Zero is identity. Its reference mode performs full-resolution
horizontal and vertical convolution truncated at three standard deviations.
The default mode smoothly blends to quarter-resolution convolution between
6 and 10 logical pixels. That reduced-resolution result is an approximation;
it trades fine detail for lower sampling cost at large radii. `reference=true`
keeps the full-resolution result for comparison. Both operate on premultiplied
RGBA in the renderer's capture color space, without a linear-light guarantee.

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

These are techniques inspired by the painters, not reproductions of their
compositions. The simulated paint relief is color shading, not actual surface
geometry or scene lighting. Pale pigment stays within source coverage;
transparent content does not acquire an opaque white background.

Every mode samples the source's orientation before painting at full resolution.
Signac and Seurat share a pointillist brush with different spacing, shape,
direction, pigment, relief, and drift. When enough pixels share each dab, WGPU
prepares its center and axis once per draw. The brush still computes coverage
and shading at each output pixel. The authoring controls are `mode`, `size`,
`seed`, and `phase`.

`seed` fixes surface anchors and seeds the directional fields. `phase` is an
absolute **motion position**, not elapsed time owned by the shader. It drives
breathing and bounded mark movement around those anchors: broad slow drift
in Gauguin, grouped shifts in Cezanne, and smaller motions in the pointillist
modes. VanGogh also moves and deforms its swirl contours and ripples paint
ridges along the strokes, so motion extends beyond the vortex centers.
These motions work over a stationary source. They are procedural, not fluid
simulation: they use no history texture or additional rendering pass. Mark
colors and contour alignment still respond to changing source content.
There is no motion tracking or previous-frame state.
Stopping phase updates freezes brush motion while source updates continue.
Identical source content, mode, seed, size, and phase give identical output.
Changing mode switches the treatment immediately. Animating phase can reuse
an unchanged source capture. Changing the mode or brush size can resize the
capture because shorter sweeps and pointillist dabs need fewer source pixels
beyond the tile edge. The visible paint still renders at the same resolution.
`size` is an overall brush scale in local logical pixels, clamped to 4–32.
Each mode applies its own proportions: a Seurat dot is smaller than a Gauguin
sweep at the same setting. Size also scales directional patterns, including
VanGogh's whorls. Changing it redistributes the marks rather than scaling the
source scene. Its default value of zero resolves to the minimum size.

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

See the API references for
[`GaussianBlur`](api/pax-std/shaders/gaussian_blur.md) and
[`Impressionist`](api/pax-std/shaders/impressionist.md).

These inputs are ordinary properties. Bind or animate them using existing
[expressions and motion](animation-motion.md), without an effect-specific clock.
The example keeps brush phase and source animation independently controllable
and includes a selector for comparing all six modes on the same scene. Its
brush-size slider starts at 24 and remembers a separate value per mode for
the current session; reloading resets those values. A separate motion-speed
slider ranges from −5× to 5×, initially 1×, and affects brush phase only.

Run the canonical example from the repository root:

```sh
pax-cli run -p examples/fixtures/shader-studio -t web
```

#### Corona

`Corona` emits a moving, contour-following field around a two-color stencil.
It works with arbitrary captured shapes, including internal boundaries, and
keeps the full-resolution source geometry in front of the emissions. Clips,
opacity, and partially revealed shapes inside the container contribute to the
current stencil. The field is deterministic and periodic, with no simulation
history.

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

| Property | Default | Range / meaning |
| --- | --- | --- |
| `emission` | 1.00 | Emission opacity, clamped to 0–1. |
| `reach` | 20 | Maximum distance in container-local logical pixels, 0–120. |
| `amplitude` | 0.80 | Flare-length variation, 0–1. |
| `falloff` | 2.70 | Distance attenuation exponent, 0.5–5. |
| `surface` | 0.04 | Source tonal depth, 0–0.35. |
| `phase` | 0 | Motion position in cycles, wrapped to 0–1. |

Advance `phase` from the owning component to animate; holding it fixed freezes
the field while source changes can continue. The `logo-corona` fixture starts
at 0.08 cycles per second (its 2× motion preset). There is no internal clock or
automatic operating-system reduced-motion integration. Outer transforms scale
the whole effect, including its local-pixel reach and field pattern.

Corona uses two passes: a half-resolution emission search and a full-resolution
source composite. Its 144-local-pixel capture padding stays fixed while tuning
reach. This is an experimental optical treatment with a bounded contour search,
not a physical light simulation; large captures still need application-specific
performance checks. CPU rendering preserves the plain source. For a live
comparison, run `pax-cli run --path examples/fixtures/logo-corona --target web`.

See the [`Corona` API reference](api/pax-std/shaders/corona.md) for its properties.

For the Rust extension contract, see [shader primitives](primitives.md#shader-primitives).


<a id="radiant-aperture"></a>

#### Radiance

`Radiance` projects a two-color stencil about a caller-positioned light
behind its plane. Moving the shared light turns the whole fan coherently. The
full-resolution silhouette stays crisp; background-colored coverage can
transmit light and catch an obsidian-like polished sheen. Its reflection band
stays vertical as the light moves. All glass shading stays inside the original
coverage. Contour glints are a separate [RimRefraction](#rimrefraction) effect;
the logo examples and website hero do not apply it.

```pax
<Radiance width=920.72px height=463.95px
    foreground=WHITE background=BLACK light_color=WHITE
    light_x=160.0 light_y=225.0 light_depth=340.0 brightness=1.70>
    <AnimatedPaxLogo width=920.72px height=463.95px
        background_mode=LogoBackgroundMode::Dark fill=BLACK letter_fill=WHITE
        progress=1.0 click_to_replay=false/>
</Radiance>
```

Enable the `shaders` feature and match `foreground` and `background` to the
source's distinct opaque solid colors. Arbitrary multicolor/gradient sources
are unsupported. `light_color` defaults to white independently of that palette,
so a black-on-light stencil still projects white beams. Its alpha scales light
strength, including the sheen. To reproduce a previously colored
projection, set `light_color` to the source's `foreground` color explicitly.
Use an off-white surrounding surface to give white beams visible contrast.
Transparent exteriors, antialiasing, masks, and partial
reveals are captured. The shader has no internal clock; position and intensity
can come from a timeline or application state.

| Property | Default | Range / meaning |
| --- | --- | --- |
| `light_x`, `light_y` | 820, 185 | Container-local logical pixels |
| `light_color` | White | Projected beam and sheen color; alpha scales light strength |
| `light_depth` | 340 | 120–900 local pixels behind the stencil |
| `brightness` | 2.20 | 0–6; zero bypasses rays and glass shading |
| `reach` | 190 | 0–360 local pixels of projected travel |
| `falloff` | 1 | 0.5–4 distance attenuation exponent |
| `prism_dispersion` | 0 | 0–1 CMY separation of the projected field; zero disables it |
| `prism_saturation` | 0.25 | 0–1 saturation of the separated light; zero is neutral |
| `transmission` | 0.16 | 0–0.5 light transmission through background-colored coverage |
| `polish` | 0.55 | 0–1 vertical moving sheen |

For a prism-like fan on a light surface, set `prism_dispersion=1.0` and
`prism_saturation=0.25` on `Radiance` for the restrained logo preset. Raise
saturation toward 1 for a fully chromatic fan. Dispersion separates cyan,
magenta, and yellow copies of the captured
projection in directions transverse to the moving point light, capped at
36 local pixels per side. Saturation removes the shared white component of
the overlapping lobes while keeping their brightness separate.
Equal lobes converge smoothly to neutral. Setting either control to zero
restores the original light-color projection.

```pax
<Radiance width=920.72px height=463.95px
    light_x={self.light_x} light_y={self.light_y}
    foreground=rgb(10, 12, 16) background=rgb(248, 248, 245)
    prism_dispersion=1.0 prism_saturation=0.25>
    <AnimatedPaxLogo width=920.72px height=463.95px progress=1.0
        background_mode=LogoBackgroundMode::Light
        fill=rgb(10, 12, 16) letter_fill=rgb(248, 248, 245)/>
</Radiance>
```

This is continuous light dispersion; there is no particle emission API or
simulation. The full-resolution source is never displaced, and the glass
samples the same colored field for transmission. The vertical polished sheen
retains `light_color`. The prism resamples the existing projection in the
composite pass; it adds no ray marches or passes. Active dispersion adds up to
36 local pixels of capture padding, proportional to `prism_dispersion`.
Zero saturation disables that extra padding. This remains a
stylized approximation rather than physically calibrated spectral transport.

The `logo-radiance` fixture enables this experiment only in light mode, with
**Ray dispersion**, **Ray saturation**, and **White light (A/B)** controls.
The main logo example also enables dispersion in light mode. The reusable
primitive and dark website hero keep neutral light unless dispersion is enabled.

Setting transmission and polish to zero restores solid source coverage while
retaining exterior rays. Glass transmission concerns this captured light
field; it does not refract arbitrary scene content behind the container or
change source alpha. The two-pass effect uses a half-resolution projection and
a full-resolution source composite. Capture padding follows `reach` (clamped to
0–360 local pixels), plus a 16-pixel filtering/refraction guard and any active
prism dispersion. A restrained `reach=36` preset therefore reserves 52 pixels
without dispersion, rather than the full tuning range. Moving the light or
changing brightness does not resize this envelope; changing reach or dispersion
can. Scaling an enclosing Group scales the whole treatment.

Projection quality remains fixed at 96 evenly spaced stencil samples per
half-resolution pixel. Transparent samples skip attenuation calculations, and
opaque source pixels skip exterior-light sampling in the composite; partial
coverage still blends the projected light at the original antialiased edge.
CMY dispersion adds composite texture reads. Cost depends on capture size and
whether the light is moving: lowering a nonzero brightness is an artistic
adjustment, not a quality or performance setting. Pause the caller's light
animation when the effect is not visible.

This is a stylized 2.5D scattering approximation, not a calibrated optical
simulation. The WGPU-only capture, native-child, hit-region, and CPU fallback
limitations above apply. Web debug and baked release builds are validated;
native parity and production performance remain unqualified.

The `logo-radiance` fixture provides direct material/light controls and a
**Black on light** / **White on dark** toggle that preserves those settings
while switching both the source and shader palette. Brightness is remembered
separately for each mode: initially 2.20 on dark and 5 on light. The main
`pax-logo` example enables the effect by default behind `radiance_enabled`,
follows its unfurl with an accelerating slide left, dimming to brightness
1.70 as it passes the original left endpoint. Its 12-second idle loop spans
−20% to 120% of the original path. See [Animation & Motion](animation-motion.md#paths-interaction-and-motion-choices)
for choreography ownership. The website hero uses the same treatment and
pauses its light clock while offscreen; its `HeroSection.radiance_enabled` flag
selects the plain logo. See the
[`Radiance` API reference](api/pax-std/shaders/radiance.md).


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
    <LightSource x={(self.light_x)px} y=90px z=180px width=1px height=1px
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
and provide a pause control. Changing spacing or seed redistributes reflectors.

Values from 0–1 add rays and haze. `flare=2` doubles their reach relative to 1;
`flare=5` gives five times the reach. This does not move reflectors or broaden
the pinpoint cores. Cores follow the projected facet shapes, while long
starburst rays share a fixed orientation in the effect's local viewing frame.
Transforming the container also transforms those rays.

WGPU prepares source coverage and scene lighting once per reflector in a
draw-local grid. A full-resolution pass combines those values with each
pixel's distance from the reflector. It visits nine cells at `flare<=1` and
up to 121 cells at `flare=5`. Source, light and parameter changes refresh
the result. When the projected grid is too large to prepare efficiently,
WGPU evaluates reflectors directly. Keep the container close to
the artwork; capture size and display resolution affect cost. Support is bounded
to `0.95 * spacing * max(1, flare)`. Capture padding is `4.75 * spacing + 12`
local pixels per side: enough for the maximum flare plus a filtering allowance.
It follows clamped spacing, but stays fixed while flare, phase, brightness, and
lights animate. Changing spacing can resize the capture; prefer light or phase
animation for a stable reflector field. Outer clips can cut off flares.

This remains a stylized surface treatment. Glints sample the container plane,
not a depth/normal map of its children; use it for coplanar artwork. The frosted
material uses each vector's own geometry. Neither performs backdrop blur or
refraction. WGPU applies the treatment; CPU renders ordinary child paint.
The [capture restrictions](#experimental-shader-containers) apply in debug and
release. The interactive fixture includes lettering, a disc surface, shared
light pause/scrub, independent material sheen and flare controls, and A/B:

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
    <CloudGlass width=100% height=100% button_rim=true phase={self.phase}>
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

At the captured contour the shader evaluates three slightly different bevel
normals. Each lighting probe sums the scoped direct lights. The strongest
of the three luminances starts revealing color at `light_threshold`, with a
soft transition over the next 0.08 response units. Ambient illumination
affects lit source materials only.
For a broad light on a scene but a small glint on a button, set
`light_span=0.22` on the rim (the `ButtonRim` preset). Each finite light's contribution fades along
the contour, reaching zero half a span to either side of its projected
position along that edge. These contributions add **before** the threshold:
a pointer can catch a rim on its own or brighten it during a strip's sweep.
Increase `light_span` to lengthen the illuminated stretch without changing
its thickness (`rim_width`) or its activation threshold. The face, neighboring
materials, and directional lights keep their usual response.
Set `hue_cycles=1` (default) for approximately one cyan, one magenta, and one
yellow band across each visible focused glint. Use `hue_cycles=2` to repeat
the triplet twice within the same footprint, or `0.5` to stretch the colors
over twice the distance. Independently, set `hue_travel=2` to roll the palette
twice as the glint moves one surface width to the right or down. The brightest
point changes hue without adding bands to the glint. At zero (the default),
the colors keep their relative positions as the highlight moves. Neither
setting uses a clock: hold the light to hold the colors, or retrace its path to
reverse the roll. A corner or overlapping lights
may show a partial or blended triplet. Unfocused and sphere modes ignore this dial.
Use `intensity` to adjust highlight strength. In scene mode, the alpha
of `light_color` scales the final tint blend. The example blends a 1 px
rim at 75% opacity while preserving the button's own alpha. A centered
light produces similarly broad bands on opposite edges. The bands cycle
through cyan, magenta and yellow as the glint travels over the artwork.
Reversing the motion retraces the colors. Sphere position, depth, radius
and brightness apply only in the default mode.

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

| Property | Default | Range / meaning |
| --- | --- | --- |
| `surface_color` | `None` | Alpha silhouette; `Some(color)` selects one fill |
| `contrast_color` | White | Other fill in palette mode |
| `light_color` | White | Neutral highlight color. Alpha scales final tint opacity in scene mode and light strength in sphere mode. |
| `scene_lighting` | false | Use scoped direct lights and the scene camera |
| `light_threshold` | 0.30 | Nonnegative direct specular response at which the scene-lit rim starts to appear |
| `light_span` | 0 | Scene mode: full along-edge falloff span for finite lights, as a fraction of container width (0–1); zero disables the additional falloff |
| `hue_cycles` | 1 | CMY repeats across a visible focused glint from point or strip lights (0.25–8); independent of rim width and light span |
| `hue_travel` | 0 | Palette turns per surface width of rightward or downward focused-glint travel (−8–8); negative values reverse the roll |
| `light_x`, `light_y` | 820, 185 | Container-local logical pixels |
| `light_depth` | 340 | 120–900 local pixels behind the surface |
| `light_radius` | 60 | 1–160 local pixels; larger spheres broaden glints |
| `brightness` | 5 | 0–6; zero bypasses the effect |
| `intensity` | 0.795 | 0–1 tone-mapped contour tint strength |
| `rim_width` | 3.4 | 0–8 local pixels inward; zero disables the effect |
| `dispersion` | 0.98 | 0–1 angular separation, up to ±40 degrees |
| `saturation` | 0.77 | 0–1 chromatic strength |

These defaults preserve the last logo rim study independently of `Radiance`.
The caller drives light motion. Stylized contour rays intersect a finite sphere
in 3D, so glints travel along an edge instead of illuminating its entire length.
Zero dispersion overlaps the CMY lobes into neutral light; zero saturation also
removes color. Color and tone-mapped exposure remain separate to avoid washing
out the highlights on white surfaces.

Both modes use one full-resolution effect pass plus capture and composition.
The pass reads the source pixel and up to four neighbors to find the edge.
This lookup count is independent of the source path or mesh complexity.
Sphere mode reserves 9 local pixels of sampling support. Scene mode reserves
the rim width rounded up plus one local pixel. Moving a light keeps that
margin fixed. Light-reactive child materials can require recapture even where
the rim is below threshold. The glint changes surface color while preserving
the silhouette and the backdrop. CPU rendering displays the ordinary children.

Try `pax-cli run --path examples/fixtures/rim-refraction --target web` to
compare the plain face, identity capture and CMY rim on both finishes.

The former `Radiance.rim_*` controls and `light_radius` have moved here:
`rim_intensity`, `rim_dispersion`, and `rim_saturation` become `intensity`,
`dispersion`, and `saturation`; `rim_width` and `light_radius` keep their names.
Use a separate container around the intended source and pass the same light
coordinates if both effects should share a light. The current logo treatment
intentionally uses only `Radiance`.
See the [`RimRefraction` API reference](api/pax-std/shaders/rim_refraction.md).
