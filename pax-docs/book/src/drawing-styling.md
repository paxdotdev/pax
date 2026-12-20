<a id="drawing--styling"></a>

# Drawing and Styling
<!-- summary: Shapes, color, strokes, gradients, reusable visual settings, paths, SVG, and lighting. -->
<!-- tags: drawing, styling, gradients, paths, svg, materials -->

Pax's vector elements let you draw shapes, outlines, and gradients in the same
template that positions your text and controls.

This chapter builds on [Layout](layout-responsiveness.md) and
[PAXEL](data-binding-expressions.md). The examples can go inside a component's
template, with `use pax_kit::*;` in its Rust file. Start with ordinary shapes
and paint; the later sections introduce custom paths, SVG, and lighting.

<a id="shapes-and-gradients"></a>

## Compose a surface

Here is a small surface for the Field notes content from the previous chapter:

```pax
<Group x=24px y=24px width=280px height=156px>
    <Text x=24px y=24px width=232px height=36px
        style={font: "Arial", font_size: 24px, fill: rgb(36, 54, 47)}>Field notes</Text>
    <Line x=24px y=80px width=232px height=1px
        x1=0px y1=0px x2=100% y2=0px
        stroke={paint: rgb(152, 168, 146), width: 1px} />
    <Ellipse x=24px y=108px width=12px height=12px fill=rgb(67, 112, 86) />
    <Rectangle width=100% height=100% corner_radius=18
        fill=rgb(237, 241, 226)
        stroke={paint: rgb(178, 192, 168), width: 1px} />
</Group>
```

The rectangle is last because it sits behind the other elements. Keep this
foreground-first order when adding a highlight or a background; see
[Element ordering](template-language.md#element-order).

Rectangle fills its bounds; Ellipse fits an oval inside them. Equal width and
height give Ellipse a circle. Line connects two local endpoints, while Path
describes a longer sequence of segments and curves. They share layout
properties with other elements, so percentages, transforms, and reactive
bindings apply to drawings too.

A Group organizes these elements but does not paint a background of its own.
Likewise, rounding a Rectangle changes that rectangle's geometry; it does not
clip its siblings. Use a [Frame](layout-responsiveness.md#choose-a-container) when content
needs to stay inside a rounded boundary.

## Color and transparency

Use `rgb` for an opaque color and `rgba` when its paint should be translucent.
RGB channels and an integer alpha use the range 0–255. Percent channels are
also accepted. These two rectangles use equivalent half-opacity paint:

```pax
<Rectangle x=24px y=24px width=120px height=72px
    fill=rgba(56, 120, 91, 50%) />
<Rectangle x=160px y=24px width=120px height=72px
    fill=rgb(56, 120, 91) opacity=50% />
```

For an integer alpha, `255` is fully opaque and `128` is approximately half.
Use `50%` when you mean an exact half: a decimal `0.5` in `rgba` is not a
normalized alpha value. Element `opacity`, by contrast, accepts `0.5` or
`50%`. Paint alpha and element opacity multiply, so applying both halves
leaves one-quarter opacity for that paint.

`hsl(150deg, 30%, 45%)` describes hue, saturation, and lightness;
`hsla(150deg, 30%, 45%, 50%)` adds alpha. Named colors such as `WHITE`, `BLACK`,
`BLUE`, and `TEAL` are convenient palette values. The colored names use Pax's
palette: `RED`, for example, is not a synonym for `rgb(255, 0, 0)`. Use explicit
channels when matching a design precisely. `TRANSPARENT` provides clear paint.

For a vector, `fill` paints the interior and `stroke` paints its outline.
An omitted fill uses one SLATE layer; an omitted stroke is an empty stack.
Set `fill=[]` when you want only an outline. `fill=TRANSPARENT` supplies one
transparent fill layer.

Opacity on a container also affects its descendants. The behavior of
overlapping children and native elements belongs to
[Compositing](compositing-effects.md); do not assume a group fades as a
single flattened image. Text's `style.fill` has its own native-rendering
limits, covered in [Text and fonts](text-fonts-images.md#display-text).

## Paint layers

`Paint` supplies a solid color or gradient. A `Fill` supplies an interior layer;
a `Stroke` supplies an outline layer. Both have `paint`, `material`, and `opacity`.
Rectangle, Ellipse, and Path accept ordered lists for `fill` and `stroke`.
Line and Handwriter accept a stroke list. The property names stay singular.

```pax
<Rectangle width=240px height=120px fill=[
    Fill {paint: @gradient {0%: rgba(255, 255, 255, 0), 100%: WHITE}, opacity: 40%},
    TEAL
] stroke=[
    {paint: WHITE, width: 2px},
    {paint: @gradient {0%: CYAN, 100%: FUCHSIA}, width: 10px}
]/>
```

Index zero is on top within each list, matching element ordering. Every stroke
is above every fill. The thin white outline here overlays the wider gradient.
`fill=RED`, `fill={paint: RED}`, `fill=Fill {paint: RED}`, and `fill=[RED]`
are equivalent. Mix paints and typed or untyped layer objects in one flat list.
Use `[]` for no layers. Bindings and settings use the same conversions; see
[appearance values](data-binding-expressions.md#appearance-values).

Each layer defaults to SLATE paint, unlit material, and opacity 1. Stroke also
defaults to width 1px, butt caps, and miter joins. Handwriter's omitted stroke
remains one black 3px round stroke; an explicit stroke replaces that default.
Nonpositive widths draw nothing. Opacity is clamped to 0–1.

Layer opacity multiplies paint alpha before source-over composition. Element
opacity then fades the completed appearance once. Two opaque fills on an
element at 50% opacity give 50% alpha; two fills each at 50% layer opacity give
75% alpha. Material is per layer and uses the element's lighting context.
Blend modes and interleaving fills with strokes are not exposed yet.

Paint coordinates follow the complete local shape after smoothing. Changing
stroke width or reveal progress does not move the paint. Transforms carry
paint and geometry together. A Path's subpaths share one paint domain.

Native Text and controls retain their single-paint interfaces and existing
solid-color limitations. They do not acquire appearance stacks or materials.
Vello CPU supports vector layers, linear/radial gradient paints and alpha masks.
Lighting materials use their base paint without lighting. See
[CPU effect fallbacks](compositing-effects.md#cpu-effect-fallbacks) for authored alternatives.

### Migrating existing drawing code

Change `stroke={color: RED, width: 2px}` to `stroke={paint: RED, width: 2px}`.
Rename the old paint enum's constructors from `Fill::...` to `Paint::...`.
Move primitive `material` onto each fill/stroke layer that should use it.
In Rust, vector properties now hold `Vec<Fill>` and `Vec<Stroke>`;
`Stroke::default()` means a 1px stroke, so use an empty vector for absence.
Element opacity now applies once after the layers are assembled. Rebuild the
application after updating.

## Outlines and corners

### Strokes

A stroke combines a paint, pixel width, cap, join, material, and opacity. It is centered on the
path, so a 4px outline extends about 2px to either side of its centerline.
Leave room for that extension near a clipping edge.

```pax
<Line x=24px y=24px width=240px height=40px
    x1=8px y1=20px x2={100% - 8px} y2=20px
    stroke={
        paint: rgb(56, 120, 91)
        width: 8px
        cap: StrokeCap::Round
    }
/>
```

`StrokeCap::Butt` ends at the endpoint, `Round` adds a semicircle, and `Square`
extends a squared end by half the stroke width. Butt is the default. Closed
contours have no exposed endpoints, so cap selection is useful for Line and
open Path contours.

For joined segments, choose `StrokeJoin::Miter`, `Round`, or `Bevel`. Miter is
the default and extends edges toward a point; Round softens the turn; Bevel
cuts the corner across. Strokes support the same solid, linear, radial, and
interpolated paints as fills. A bare `stroke=RED` creates a 1px stroke.
Use pixel widths such as `2px`; percentage stroke widths are not supported by
the current vector renderers.

### Corner radii

Rectangle accepts one to four corner values. They are unitless numbers
representing local pixel radii. A single number rounds every corner:

```pax
<Rectangle x=24px y=24px width=240px height=100px
    corner_radius=[24, 8, 24, 8] fill=rgb(220, 232, 211) />
```

The list expands clockwise from the top-left:

| Input | Top-left | Top-right | Bottom-right | Bottom-left |
| --- | --- | --- | --- | --- |
| `12` or `[12]` | 12 | 12 | 12 | 12 |
| `[12, 6]` | 12 | 6 | 12 | 6 |
| `[12, 6, 3]` | 12 | 6 | 3 | 6 |
| `[12, 6, 3, 1]` | 12 | 6 | 3 | 1 |

Use a named object when the corner names make an asymmetric shape clearer:
`corner_radius={top_left: 12, top_right: 6, bottom_right: 3, bottom_left: 1}`.
The explicit `CornerRadii { ... }` form is also available. Size, anchoring,
and transforms remain the responsibilities described in Layout.

## Gradients

A gradient varies paint across a shape or its outline. `@gradient` lists the colors at
positions along it; the renderer blends between those stops:

```pax
<Rectangle x=24px y=24px width=280px height=140px corner_radius=18
    fill=@gradient {
        linear: {
            start: [0%, 0%]
            end: [100%, 100%]
        }
        0%: rgb(237, 241, 226)
        55%: rgb(173, 205, 173)
        100%: rgb(67, 112, 86)
    }
/>
```

Points are `[x, y]` pairs in the shape's local coordinate space. Here the
gradient runs from the top-left to the bottom-right. Percent coordinates
follow the shape's bounds as it resizes. For linear gradients, use at least two
stops in ascending order. Percentage stops resolve along the gradient axis;
pixel stops use its local logical-pixel length on WGPU and Vello CPU. WGPU uses
at most eight stops.

A rectangle, ellipse or compound path can carry an opaque linear gradient across
both caps and down the boundary walls of a 3D extrusion. [Extruding a cross-section](2d-and-3d.md#extruding-a-cross-section)

Omitting the `linear` block gives a left-to-right gradient, from `[0%, 0%]`
to `[100%, 0%]`:

```pax
<Rectangle x=24px y=24px width=280px height=80px
    fill=@gradient {
        0%: rgb(237, 241, 226)
        100%: rgb(67, 112, 86)
    }
/>
```

Put transparency in each stop's color, such as `rgba(255, 255, 255, 0)`.
There is no separate stop-opacity field. A translucent gradient over a
surface can supply a highlight while preserving the underlying color.

Fills also participate in [automatic settings transitions](animation-motion.md#automatic-settings-transitions).
Gradient changes crossfade the two paints, even with different stop counts or
positions. Solid colors interpolate their RGBA channels.

### Radial gradients

A `radial` block grows from a focal point (`start`) to an outer circle whose
center is `end`. Its numeric `radius` is in local logical pixels. Equal start
and end points produce concentric circles. Points resolve against the actual
shape bounds, so percentages remain useful on non-square shapes:

```pax
<Rectangle width=280px height=180px
    fill=@gradient {
        radial: {
            start: [55%, 40%]
            end: [50%, 50%]
            radius: 90
        }
        0%: rgba(137, 179, 213, 180)
        60%: rgba(137, 179, 213, 60)
        100%: rgba(137, 179, 213, 0)
    }
/>
```

The 0% stop is at the focus; the 100% stop lies on the outer circle. Moving the
focus creates directional highlights. A focus outside the outer circle creates
a cone of paint, with transparent pixels outside that cone. Rotation, reflection,
shear, and nonuniform scaling transform the whole gradient with its shape.
WGPU and Vello CPU use the same local coordinates and radius.

Radial stops accept percentages or logical pixels measured against the radius:
with `radius: 90`, a stop at `45px` equals `50%`. Use ascending stops within
0–100% (or the equivalent pixel range), a positive radius, and at most eight
stops for WGPU.

**Migration:** older radial fills and masks used different coordinates across
backends. Recheck existing artwork: use equal start and end points for a centered
glow, set `end` to the intended outer center, and express the radius in local
pixels.

### Mesh gradients

A mesh places colored anchors in a rectangular set of rows. Each anchor has
independent x and y coordinates: rows determine which anchors connect, and do
not require a shared y coordinate. Pax joins neighboring anchors with smooth
bicubic patches and automatic Bézier controls.

```pax
<Rectangle width=100% height=240px
    fill=@gradient {
        mesh: {
            rows: [
                [{position: [0%, 0%], color: CYAN},
                 {position: [100%, 0%], color: FUCHSIA}],
                [{position: [0%, 100%], color: YELLOW},
                 {position: [100%, 100%], color: CYAN}]
            ]
        }
    }/>
```

Use 2–8 rows with the same number of anchors in every row, and 2–8 anchors per
row. A mesh has no percentage color-stop list. Positions accept pixels,
percentages, or combined units such as `{50% + 10px}`. Alpha belongs in the
anchor color: for example, `rgba(255, 0, 255, 35%)`.

Bind an individual coordinate or color to animate the field:
`{position: [{self.center_x}, {self.center_y}], color: {self.accent}}`.
Alternatively, bind the entire grid with `mesh: {rows: {self.rows}}`, where
Rust declares `rows: Property<Vec<Vec<MeshPoint>>>`. `MeshPoint` has ordinary
`position: (Size, Size)` and `color: Color` fields. Rust can also construct
`Paint::MeshGradient(MeshGradient { rows })` directly. Changing points morphs
the field; transitioning between complete `Paint` values crossfades the two
sampled fields, even when their grids have matching dimensions.

Mesh paints work in WGPU fills, strokes, and painted alpha masks. To keep a
continuous field across an entire Handwriter word, use a single painted
rectangle behind a [Handwriter alpha mask](compositing-effects.md#painted-alpha-masks).

The field is transparent outside the actual mesh coverage. Moving outer
anchors inward can expose gaps; keep them around the area you want to cover,
or add a lower fill. Curves can overshoot anchor positions and colors. At folds,
later patches in row order replace earlier ones. Explicit Bézier handles are
not supported yet.

The full mesh field requires **WGPU**. Vello CPU uses a flat average of the
anchor colors, weighted by alpha. Use `@gpu` / `@cpu` to supply an alternate
gradient or subtree. Native text controls do not support mesh text paint.
Invalid static grids are rejected during compilation. Invalid dynamic grids or
meshes that exceed GPU rendering limits paint nothing and report a diagnostic.

The runnable `examples/fixtures/mesh-gradients` study demonstrates nested bindings,
whole-row bindings, a continuous Handwriter mask, a revealed stroke, and
translucent anchors. Its Pause, Show/Hide anchors, and Narrow controls help
inspect the field as it moves and resizes. The stroke extends its outer anchors
beyond 0–100% so paint also covers the stroke's outer edges and caps.

<pax-example
  path="mesh-gradients"
  title="Mesh gradients"
  height="840"
  files="src/lib.pax,src/lib.rs">
</pax-example>

## Reusable visual settings

Choose a small vocabulary for your interface: perhaps a paper surface, a
quiet outline, an accent color, and two corner sizes. Classes can name those
roles so that repeated elements stay consistent:

```pax
<Rectangle x=24px y=24px width=120px height=80px class="paper" />
<Rectangle x=160px y=24px width=120px height=80px class="paper"
    fill=rgb(219, 233, 212) />

@settings {
    .paper {
        fill: rgb(237, 241, 226)
        stroke: {paint: rgb(178, 192, 168), width: 1px}
        corner_radius: 16
    }
}
```

Both surfaces share an outline and corner shape; the second supplies its own
fill inline. Class names describe a role here, which makes them useful when
the palette changes. Keep typography roles in the same visual system, using
TextStyle on the Text elements that need them.

When several components need those choices, use a theme component through
[`ImportSettings`](template-language.md#imported-settings). Templates owns
the provider setup, scope, and override order. A child component imports the
settings needed by its own template; placing a theme above it does not
automatically style its internals.

The `examples/fixtures/runtime-settings-themes` example separates color,
typography, and corners into providers and switches them with reactive state.

`examples/paxflix` shows a shared runtime dark/light choice across nested
components. Each visual component imports `CinemaTheme is_dark={!light_mode}`
and uses its semantic classes for text, surfaces, controls, and image fades.
The profile menu changes the root's bound mode; the imported provider updates
reactively while the catalog's Scrollers remain mounted.

## Paths and SVG

### Describe a path

Path's `elements` property holds commands and points. Start with a Point,
then add a segment command followed by its endpoint:

```pax
<Path x=24px y=24px width=280px height=120px fill=TRANSPARENT
    stroke={paint: rgb(56, 120, 91), width: 4px, cap: StrokeCap::Round}
    elements=[
        PathElement::Point(0%, 75%),
        PathElement::Cubic(25%, 0%, 75%, 100%),
        PathElement::Point(100%, 25%)
    ]
/>
```

The Cubic supplies two control points, which pull the curve toward them;
the following Point supplies its destination. Coordinates belong to the
Path's own bounds. Percentages reshape the curve with those bounds; pixels
give fixed local distances.

| Command | Meaning |
| --- | --- |
| `Point(x, y)` by itself | Move to a point and begin a new contour |
| `Line`, then `Point(x, y)` | Draw a straight segment |
| `Quadratic(cx, cy)`, then `Point(x, y)` | Draw a curve with one control point |
| `Cubic(c1x, c1y, c2x, c2y)`, then `Point(x, y)` | Draw a curve with two control points |
| `Close` | Connect back to the contour's starting point |

These entries all use the `PathElement::` prefix in a template. Close a
contour deliberately when drawing a filled shape:

```pax
<Path x=24px y=24px width=160px height=100px
    fill=rgb(220, 232, 211)
    stroke={paint: rgb(56, 120, 91), width: 3px, join: StrokeJoin::Round}
    elements=[
        PathElement::Point(50%, 8%),
        PathElement::Line, PathElement::Point(92%, 92%),
        PathElement::Line, PathElement::Point(8%, 92%),
        PathElement::Close
    ]
/>
```

Fills use **non-zero winding**. Overlapping contours that run in the same
direction remain filled; an inner contour running in the opposite direction
cuts a hole. This also preserves overlaps within imported font outlines.
Earlier GPU builds used even-odd winding for ordinary fills, which could cut
out overlapping regions. If your drawing relied on that cancellation, reverse
the intended hole's contour so it also works with non-zero winding.

Give a filled path depth by placing it inside an `Extruder`. Its holes become
through-holes. Its outline, holes, islands and paint scale together along the profile. [Extruding a logo or cutout](2d-and-3d.md#extruding-a-logo-or-cutout)

For data-driven drawings, keep a `Property<Vec<PathElement>>` in Rust and
bind it to `elements`. Updating the property changes the drawing through
the usual reactive loop. Rust helpers `Path::start`, `Path::line_to`, and
`Path::curve_to` can assemble a command list; the last makes a quadratic
curve. See [Properties](state-properties.md#collections-and-value-snapshots)
for collection updates.

Path geometry may extend outside its layout bounds. Use Frame or Mask when
you want clipping, rather than relying on width and height to crop it.
`smoothing=PathSmoothing::Light` or `Strong` can soften polyline runs;
the default `None` preserves the authored geometry. Smoothing changes the
shape, so inspect corners and lettering after enabling it.

### Reveal a stroke

`draw_start` and `draw_end` select a range along the total path length. This
line shows its first half:

```pax
<Path x=24px y=24px width=280px height=40px fill=TRANSPARENT
    stroke={paint: rgb(56, 120, 91), width: 6px, cap: StrokeCap::Round}
    draw_start=0% draw_end=50%
    elements=[
        PathElement::Point(0%, 50%),
        PathElement::Line, PathElement::Point(100%, 50%)
    ]
/>
```

The default range is 0 to 1, showing the full stroke. `0.5` and `50%` mean the
same progress; values are clamped to this range. An empty or reversed range
shows no stroke. The fill remains intact: these properties reveal the
outline, so use a transparent fill for a pen-like drawing effect.

On the GPU renderer, the revealed range cuts across the existing stroke;
round caps at the original endpoints do not add a rounded tip at that cut.
Original endpoint caps appear as a whole when the reveal reaches their path
position; they are not progressively swept like a mask. This can be visible
when a wide, round-capped stroke reaches `draw_end=100%`.

Bind the range to application state or animate it with a timeline. The
`path-drawing` example combines authored curves and imported lettering;
[Animation and Motion](animation-motion.md) owns the timing and playback
model. `Handwriter` is a higher-level component that turns text into paths
using bundled stroke fonts, with the same draw-range controls. See its
[API reference](api/pax-std/drawing/handwriter.md) for font and text options.

Handwriter accepts a [text body](template-language.md#text-bodies), including
multiline text and reactive expressions:

```pax
<Handwriter width=320px height=100px font=HandwriterFont::HersheyScript1>
    First line
    Second line
</Handwriter>
```

The body sets its existing `text` property. Physical newlines start additional
baselines. For compatibility, Handwriter's renderer also interprets a literal
backslash followed by `n` as a line break, even when supplied in a raw string.
Prefer physical newlines for new text. This is Handwriter-specific rendering
behavior; ordinary Text does not perform that conversion.

### Bring in an SVG

SVG import converts supported vector artwork into Pax Paths at build time.
First validate the source from your project directory:

```sh
pax-cli svg-import assets/signature.svg
```

For a concrete source to try, copy
`examples/fixtures/path-drawing/assets/svg/signature-strokes.svg` to that location.
The command reports its viewBox, generated path count, and warnings. Review
those warnings and compare the result visually before adopting the artwork.

The importer requires a valid viewBox and supports paths and polygons, line
and Bézier commands, transforms, solid fills, and strokes. It is a bounded
subset of SVG: convert shapes and text to paths before importing; convert
arc commands to curves. Gradient paints are rejected. Filters, masks, and
other unsupported elements are not reproduced. Complex SVG styling and
compositing need a separate fidelity check.

To keep the SVG as your source, declare a component in Rust. This example
can live in `src/signature.rs`:

```rust
use pax_kit::*;

#[pax]
#[custom(Default)]
#[svg("assets/signature.svg")]
pub struct Signature {
    pub draw_start: Property<UnitValue>,
    pub draw_end: Property<UnitValue>,
}

impl Default for Signature {
    fn default() -> Self {
        Self {
            draw_start: Property::new(UnitValue::Unitless(0.0.into())),
            draw_end: Property::new(UnitValue::Unitless(1.0.into())),
        }
    }
}
```

Declare `pub mod signature;` and `use signature::Signature;` in `src/lib.rs`,
then place the component in the template:

```pax
<Signature x=24px y=24px width=320px height=80px />
```

The example preserves the source's 4:1 aspect ratio. Imported coordinates
scale into the component's allocated bounds; use a matching ratio when you
want the original shape proportions. Emitted stroke widths remain pixel
values, so inspect their weight at the size you intend to display. The
draw-range properties let the generated strokes participate in the same
reveal workflow as a hand-authored Path.

To edit the generated Pax instead, eject a component:

```sh
pax-cli svg-import assets/signature.svg --component Signature --out src/signature
```

This writes `src/signature.rs` and `src/signature.pax`; use that pair **instead
of** the `#[svg]` declaration above. Existing files are protected unless you
explicitly pass `--force`. After ejection, the Pax file is editable source:
changes to the original SVG do not automatically update it. To inspect the
generated template without writing files, use `--stdout`.

## A discrete display inside a scene

The [LED Oscilloscope example](https://github.com/paxdotdev/pax/tree/main/examples/led-oscilloscope)
samples waves, text, and hand-drawn strokes onto a grid of cells. Pax draws the
lit cells as paths grouped by color, keeping the template small while preserving
the individual round bulbs and black gaps. The glow is a separate shader effect.

```pax
<LedOscilloscope width=100% height=420px message="DREAM IT. BUILD IT."/>
```

Import `led_oscilloscope::LedOscilloscope` from the example package to reuse it.
The cabinet fills its assigned bounds and moves its controls below the display
in narrow containers. Click or tap the display to edit the message or draw your
own. The knobs control the waves, playback rate, and color saturation.

The glow and foreground coloring require WGPU and the opt-in `shaders` feature.
See [shader containers](shaders-gpu-effects.md#enable-shader-containers)
for effect authoring, and the example's README for its controls and rendering.
It animates while visible and does not yet follow the system reduced-motion
preference. See [motion choices](animation-motion.md#paths-interaction-and-motion-choices).

<pax-example
  path="led-oscilloscope"
  title="LED Oscilloscope"
  height="520"
  files="src/lib.pax,src/lib.rs,src/foreground.rs,src/display.rs,src/font.rs,src/knob.pax,src/knob.rs,src/geometry.rs">
</pax-example>

## Lighting and materials

Vector materials can respond to authored lights on the GPU renderer. A
LightSource describes illumination; a Material describes how a surface
responds. LightFrame keeps a local light from spilling into neighboring
component instances:

```pax
<LightFrame x=24px y=24px width=280px height=160px>
    <Rectangle width=100% height=100% corner_radius=20
        fill={paint: rgb(67, 112, 86), material: {Material::glossy(0.6)}}  />
    <LightSource x=64px y=40px width=1px height=1px
        z=90px radius=240px intensity=1.5 color=rgb(255, 231, 192) />
</LightFrame>
```

LightSource is a non-rendering resource; it does not draw a visible lamp.
Its point-light position is its local center transformed through common
`x`, `y`, and `z` placement and ancestor transforms. The common
[`position` shorthand](layout-responsiveness.md#multi-axis-common-properties)
also works here. Use pixel values for `radius`; `z` accepts numbers or pixels
but not percentages. The light emits no visible surface to order by depth.
Directional lights are also
available through `shape=LightShape::Directional` and a `direction` vector.

A light begins contributing when its component is first presented. Once
presented, an offscreen light can still illuminate visible surfaces in its scope.

**Migration:** light depth now uses common `z`, defaulting to zero. If an older
light omitted its light-specific `z`, add `z=200px` to preserve its former height.
With the `3d` feature, depth and rotation inherit from ancestors; see
[Spatial lighting](2d-and-3d.md#spatial-lighting).

### Strip lights

For a continuous band of light, use `StripLight` from `pax-std`:

```pax
<LightFrame width=320px height=100px>
    <StripLight x=50% y=50% width=260px height=1px rotate=-60deg
        z=58px radius=360px intensity=1.4 color=WHITE/>
    <Rectangle width=100% height=100% corner_radius=16
        fill={paint: rgb(35, 39, 46), material: {Material::glossy(0.8)}}/>
</LightFrame>
```

The strip runs along its local x-axis: `width` sets its length, its center sets
position, and `rotate` sets orientation. Ancestor rotation and scaling transform
both endpoints. Animate its position or bind it to scroll progress to move the
reflection over a surface. Rougher materials soften the highlight.

Each surface point receives light from the closest point on the strip. Intensity
is independent of strip length. `height` is a layout dimension, not emitter
thickness; set `z` explicitly to lift the light above a surface. A zero-length
strip behaves as a point light. Use `LightSource shape=LightShape::Strip` when
switching between light shapes dynamically.

### Choose a material

Each fill and stroke layer has its own material; the default is **unlit**.
Color and gradient shorthand, such as `fill=BLUE`, preserves its authored paint
independently of lights. Opt in per layer with `material: {Material::matte()}`,
`Material::glossy(...)`, `Material::metallic(...)`, or `Material::custom(...)`.
For example, `fill={paint: BLUE, material: {Material::matte()}}` responds to lights;
an omitted material or explicit `Material::unlit()` does not. `LightFrame` scopes
lights but does not opt its descendants into lighting. `Material::emissive(...)` adds
color to its own surface; it does not turn the shape into a light source
for its neighbors. The [material reference](api/pax-runtime-api/drawing.md)
describes explicit response coefficients.

**Migration:** earlier versions defaulted omitted materials to matte. Add an
explicit `Material::matte()` to the fill, stroke, or solid material whose light
response you want to preserve.

### Frosted surfaces

`Material::frosted(strength)` adds fine stationary grain and a broad highlight
colored by scene lights. Strength ranges from 0 to 1. Use
`AmbientLight intensity=1` to keep the base color between highlights. For a
custom response, `MaterialParams.frosted` controls the sheen and `roughness`
controls its width.

```pax
<LightFrame width=400px height=180px>
    <Ellipse x=50% y=50% width=320px height=120px
        fill={paint: rgb(50, 65, 95) material: {Material::frosted(0.8)}}/>
    <LightSource x=140px y=90px z=180px width=1px height=1px
        anchor=0px radius=1200px intensity=2.0 color=WHITE/>
    <AmbientLight intensity=1 color=WHITE/>
</LightFrame>
```

Animate the light's `x` to pass the highlight across the shape. Grain follows
the surface's local coordinates. Frosted materials do not blur or refract the
backdrop. Wrap the vector in [`Flashy`](shaders-gpu-effects.md#flashy) to add
glints and flares from the same scoped light.

### Light scope and renderer support

LightFrame containment is one-way: outside lights can enter, while lights
inside cannot affect parents or sibling frames. Canvas-layer reachability
still applies, and `AmbientLight` is layer-wide rather than confined by
LightFrame. A primitive without eligible direct lights or authored ambient
keeps its unlit appearance.

Light positions and properties update reactively as they animate or their
containers scroll. On the web, when the root `Scroller` uses page scrolling,
a point light outside it stays fixed to the window as the artwork scrolls
past. A light inside it moves with the artwork.

Offscreen lights can still illuminate visible surfaces.
For flat vector artwork, WGPU can reuse a tile while every eligible point
light stays beyond the entire tile’s bounds. Crossing the edge of a light’s
radius redraws the tile, including when a highlight disappears. This
optimization leaves the material’s ambient shading intact. Projected draws,
detached mask sources and shader effects use the full lighting dependencies.
When a light enters or leaves a drawing’s scope, Pax redraws the affected
artwork. The light itself and any detached mask paths need no separate draw.
When a conditional shape reappears, it picks up the lights in its current
scope, even if it disappeared and returned between draws.

WGPU supports up to eight active direct lights per canvas layer, shared across
its LightFrames. Vello CPU draws the base fills and strokes without the material
response. Native Text, native controls, and bitmap Images are not lit vector
materials. Texture maps and cast shadows are not implemented. Keep information
legible when lighting is absent.

Try [Materials in Compositing and Effects](compositing-effects.md#lighting-and-other-effects)
to compare surface responses as scrolling moves a light through the scene.
The source tabs show the material parameters and scroll-driven light position.

<a id="spatial-lighting"></a>

For lighting on tilted surfaces and solids, see
[Spatial lighting in 2D & 3D](2d-and-3d.md#spatial-lighting).

## Read more

Continue with [User Interface Controls](user-interface-controls.md) to add familiar
inputs, [Animation and Motion](animation-motion.md) to change these values
over time, and [Compositing](compositing-effects.md) to combine clipping,
masking, and native content.

The API references cover [Rectangle and corners](api/pax-std/drawing/rectangle.md),
[Ellipse](api/pax-std/drawing/ellipse.md), [Line](api/pax-std/drawing/line.md),
[Path](api/pax-std/drawing/path.md), [colors](api/pax-runtime-api/color.md),
and [light resources](api/pax-std/drawing/lighting.md).
