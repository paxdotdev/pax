# Shaders & GPU Effects
<!-- summary: Filter drawn content with built-in GPU effects, compose lit materials, and write a custom WGSL shader primitive. -->
<!-- tags: shaders, gpu, wgsl, effects, blur, lighting, materials -->

Shader containers transform pixels: soften a background, paint an image with
brush marks, or catch light on a glass edge. Their parameters are ordinary Pax
properties, so bindings and timelines can control them.

For clips, masks, and subtree opacity, see
[Compositing & Effects](compositing-effects.md).

<a id="experimental-shader-containers"></a>

## Enable shader containers

Shader containers filter rendered descendants. The standard library includes
`GaussianBlur`, `Impressionist`, `Corona`, `Radiance`, `RimRefraction`,
`CloudGlass`, `Flashy`, and `PoolFloorSurface`, available through `use pax_kit::*;`.
Use these components for effects on drawn content; keep native labels and
controls outside the filtered subtree.

Shader containers are **opt-in**. Enable the `shaders` Cargo feature on
your existing `pax-kit` dependency (keep any existing `path` and other features):

```toml
[dependencies]
pax-kit = { version = "{{pax-version}}", features = ["shaders"] }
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

## Composition and rendering limits

WGPU captures vectors, renderer-backed `Image` nodes, and opaque Ellipsoids
when `3d` is also enabled. Native Text, NativeImage, controls, native materials,
descendant Scrollers, and `unclippable` descendants cannot be captured.
Unsupported content produces a diagnostic. A shader container may live inside
a Scroller, but not inside a detached mask source. Vello CPU displays the
children without the filter; see [CPU effect fallbacks](compositing-effects.md#cpu-effect-fallbacks).

Effects such as Flashy and CloudGlass use scoped [scene lighting](drawing-styling.md#light-scope-and-renderer-support).
For custom WGSL filters, see [Writing a custom shader](#writing-a-custom-shader)
and the [shader lighting API](api/pax-runtime-api/shader_effect.md#lighting).

For interactive material studies, explore the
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

## Built-in effects

### GaussianBlur

`GaussianBlur.radius` is Gaussian standard deviation in local pixels, clamped
to 0–48. Zero leaves the source unchanged. Large radii use a reduced-resolution
approximation to lower sampling cost; `reference=true` keeps full resolution
for comparison. See the [GaussianBlur API](api/pax-std/shaders/gaussian_blur.md).

### Impressionist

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

### Corona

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

### Radiance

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

### Flashy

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

If you used the earlier Flashy recipe, replace `light_x`, `light_y`,
`light_depth`, and `light_color` with a sibling `LightSource` inside a shared
`LightFrame`. Apply `Material::frosted(sheen)` to the child’s fill or stroke.
Light coordinates are now in the scene's transformed frame. `brightness` only
scales glints; `LightSource.intensity` scales both responses. Retune intensity
and radius for the scene light's finite-radius falloff.

See the [`Flashy` API reference](api/pax-std/shaders/flashy.md) and
[materials guide](drawing-styling.md#lighting-and-materials).

### CloudGlass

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

### RimRefraction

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

### Sateen, BrushedSteel, and Glow

These standard containers use the same opt-in `shaders` feature as the filters above:

```pax
<LightFrame width=420px height=160px>
    <BrushedSteel width=100% height=100% base_color=rgb(90,95,101) grain_strength=0.5>
        <Rectangle width=100% height=100% corner_radius=12 fill=rgb(90,95,101)/>
    </BrushedSteel>
    <LightSource x=65% y=30% z=80px radius=500px intensity=1.5 color=WHITE/>
</LightFrame>
```

- [BrushedSteel](api/pax-std/shaders/brushed_steel.md) uses the child's alpha as its silhouette. The default is silver;
  `base_color` changes the metal without tinting its reflections. `grain_strength`
  sets the contrast of the directional marks (0–2, default 1). The grain stays
  still while scene lights or a rotating face move the highlight. For an opaque
  rectangular panel, set `rectangular_coverage=true` to fill its local bounds
  directly on WGPU and skip the child capture. The rectangle has filtered edges.
  Leave the property at its default of `false` for rounded corners, holes, or
  translucent child silhouettes. CPU rendering uses the painted children.
- [Sateen](api/pax-std/shaders/sateen.md) generates an opaque rectangular cloth panel without capturing its
  children. Set `body_color`, fold `spacing` in logical pixels, `depth`, `sheen`,
  and `roughness`. A fixed `phase` gives stationary fabric under moving lights;
  animate phase from 0 to 1 for one billow cycle. The shader owns no clock.
  Supply a matching painted rectangle as its child for CPU rendering.
- [Glow](api/pax-std/shaders/glow.md) puts a source-colored halo behind crisp GPU artwork. For example,
  wrap an ellipse in `<Glow width=80px height=80px radius=8.0 strength=0.85>`.
  Radius is the sampling reach in logical pixels (0–48); strength is 0–1.
  Leave space for the halo at ancestor clip edges. CPU rendering shows the
  original child without a halo. To migrate the oscilloscope's former
  `LedGlow` recipe, use `radius = 0.72 × lamp pitch`.

The curtain and increment-cube examples use the standard containers. Their
lights, timers, and button handlers live in the examples.

The [Increment Cube](animation-motion.md#wind-up-a-roll) uses the following
backing on each face. Its invitation and number are siblings of the steel.

```pax
<BrushedSteel width=100% height=100% rectangular_coverage=true>
    <Rectangle width=100% height=100% fill=rgb(168, 174, 179)/>
</BrushedSteel>
```

### Drawing neon tubing

[NeonTube](api/pax-std/shaders/glow.md#neontube) follows a `Path` centerline with rounded
ends, a narrow white core and a colored edge. Enable the `shaders` feature.
WGPU adds a diffuse halo. CPU rendering keeps the strokes without the halo.

```pax
<NeonTube width=240px height=96px diameter=6 color=rgb(255,22,121)
    elements=[PathElement::Point(24px,64px),
        PathElement::Cubic(72px,12px,168px,12px),
        PathElement::Point(216px,64px)]/>
```

`diameter` measures the glass in logical pixels. Leave room outside it for the
halo when using a clipping ancestor. Animate `draw_end` from 0 to 1 to trace the
path, or vary the parent group's opacity to light an entire run at once.

## Material examples

### Lighting a moving snakeskin panel

The [snakeskin fixture](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/snakeskin)
demonstrates the standard [Snakeskin](api/pax-std/shaders/snakeskin.md) component. Its staggered scales move together as a bend travels along
the body. The inside rows bunch and the outer rows spread. A grazing light
catches different scale crowns as the flank turns. Enable `pax-kit/shaders`
and use `pax_kit::*` in your component module; no fixture dependency is needed.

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
`speed=0.0` holds the wave shapes. Amplitude is clamped to 0–3: zero shows
the base paint, and values above 1 exaggerate refraction without speeding up the
water. For example, bind `amplitude={self.hovered ? 2.2 : 1.0}` for a button face. A scoped
light adds surface reflections independently of the moving bands on the floor.
Keep native foreground text and controls above the effect as siblings.
CPU rendering shows `floor_color` without animation.

The fixture uses the standard [`PoolFloorSurface` shader](api/pax-std/shaders/pool_floor_surface.md). To fit water to a
custom outline, project its painted shape into the shader and supply a wave
`phase` in seconds. The shape supplies both floor color and alpha coverage.
See [source tabs and button faces](components-composition.md#inputs-and-state-ownership) for
the `ButtonRim` preset.

<a id="shader-primitives"></a>

## Writing a custom shader

A custom filter pairs a Rust [primitive](primitives.md) with a WGSL function.
This example mixes the source toward grayscale. At `amount=0.0` it returns the
original colors; at `1.0` it removes their saturation. Alpha stays unchanged.

Create a project with `pax-cli create shader-demo`, then enable `shaders` on
its `pax-kit` dependency as [shown above](#enable-shader-containers). Keep the
generated Cargo configuration and `src/main.rs`.

Replace `src/lib.rs` with:

```rust
use pax_kit::*;
extern crate self as shader_demo;
pub mod desaturate;
pub use desaturate::Desaturate;

pax_kit::runnable! { root: crate::ShaderDemo }

#[pax]
#[file("lib.pax")]
pub struct ShaderDemo {
    pub amount: Property<f64>,
}
```

The primitive's fully qualified path below uses this crate's `shader_demo`
name. Create `src/desaturate.rs`:

```rust
use pax_kit::pax_engine::pax_runtime::{
    BaseInstance, ExpandedNode, InstanceFlags, InstanceNode, InstantiationArgs,
};
use pax_kit::*;
use std::rc::Rc;

#[pax]
#[primitive("shader_demo::desaturate::DesaturateInstance")]
pub struct Desaturate {
    pub amount: Property<f64>,
}

static PROGRAM: ShaderProgram = ShaderProgram {
    label: "Desaturate",
    passes: &[ShaderPass {
        label: "Desaturate",
        source: include_str!("desaturate.wgsl"),
        parameters: &[ShaderParameter {
            name: "amount",
            ty: ShaderParameterType::Float,
        }],
        inputs: [ShaderInput::Subtree; 2],
        downsample: 1,
    }],
};

impl Desaturate {
    fn recipe(&self) -> ShaderEffect {
        ShaderEffect {
            program: &PROGRAM,
            parameters: vec![vec![ShaderValue::Float(
                self.amount.get().clamp(0., 1.) as f32,
            )]],
            outset: 0.,
            lighting: None,
        }
    }
}

pub struct DesaturateInstance {
    base: BaseInstance,
}
impl InstanceNode for DesaturateInstance {
    fn instantiate(args: InstantiationArgs) -> Rc<Self> {
        Rc::new(Self {
            base: BaseInstance::new(args, InstanceFlags {
                invisible_to_slot: false,
                invisible_to_raycasting: true,
                layer: Layer::Canvas,
                is_component: false,
                is_slot: false,
            }),
        })
    }
    fn base(&self) -> &BaseInstance {
        &self.base
    }
    fn resolve_debug(
        &self, f: &mut std::fmt::Formatter, _: Option<&ExpandedNode>,
    ) -> std::fmt::Result {
        f.debug_struct("Desaturate").finish()
    }
    fn shader_effect(&self, node: &ExpandedNode) -> Option<ShaderEffect> {
        Some(node.with_properties_unwrapped(|p: &mut Desaturate| p.recipe()))
    }
    fn property_requires_occlusion_recompute(&self, _: &str) -> bool {
        false
    }
}
```

Create `src/desaturate.wgsl`:

```wgsl
fn effect(p: vec2<f32>) -> vec4<f32> {
    let source = sample_input0(p);
    let gray = dot(source.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    return vec4<f32>(mix(source.rgb, vec3<f32>(gray), parameters.amount), source.a);
}
```

Replace `src/lib.pax` with:

```pax
<Slider x=24px y=24px width={100% - 48px} height=28px
    value=bind:amount min=0.0 max=1.0 step=0.01/>
<Desaturate x=24px y=76px width={100% - 48px} height=240px
    amount={self.amount}>
    <Ellipse x=50% y=50% width=140px height=140px fill=CYAN/>
    <Rectangle width=100% height=100% fill=rgb(90, 30, 70)/>
</Desaturate>
```

Run `pax-cli run --target web` and move the slider from color to grayscale.
The Slider is a sibling of the filter because native controls cannot be
captured. The recipe uses no neighboring pixels, so `outset` is zero. Its
linear mix preserves premultiplied alpha, including along antialiased edges.
On the CPU renderer, the children retain their original colors.

### The primitive contract

To filter a subtree on the GPU, implement `InstanceNode::shader_effect` on a
primitive with `Layer::Canvas`. Return `Some(ShaderEffect)` for as long as the
node is mounted. Use an identity pass or parameter value to disable filtering.
The renderer captures descendant pixels when a pass requests a subtree input
and displays the final pass output. The original nodes remain responsible for
native coverage and hit testing.

The default mount hook expands children and calls
`bind_shader_effect` to subscribe to inputs. If you override mount, preserve
both steps. Exclude shader-only properties from
`property_requires_occlusion_recompute`; common geometry and opacity remain
tracked independently.

### Passes, inputs, and parameters

A `ShaderProgram` contains 1–8 ordered passes. Each declares WGSL source,
a diagnostic label, two inputs (subtree, backdrop, solid color, or earlier pass), a resolution
divisor of 1, 2, 4, 8, or 16, and up to 32 parameters.
`ShaderEffect.parameters` supplies matching values for each pass. Supported
types are `Float`, `Uint`, `Vec2`, and `Vec4`; floats must be finite.

A shader with a known uniform base can declare it directly in its Rust recipe.
For example, the curtain uses these pass fields:

```rust,ignore
inputs: [ShaderInput::SolidColor([19, 17, 20, 255]); 2],
downsample: 2,
```

The four bytes specify straight RGBA. Sampling returns premultiplied color
inside the primitive’s local layout rectangle, with filtered edges and
transparency outside. A solid input uses the full backing pixel density for
its edge and `input0_pixel_size()`, even when pass output is downsampled.
Passes can mix a color with `ShaderInput::Pass(n)` or `ShaderInput::Subtree`.
If no pass requests `Subtree` or `Backdrop`, WGPU skips the source texture, rasterization,
and capture attachments. The renderer only uses the inputs declared in the
recipe. Descendants still supply their usual hit and native coverage geometry.
Provide child paint or an authored CPU fallback for a CPU renderer.

A leaf primitive can use `inputs: [ShaderInput::Backdrop; 2]` to read GPU
artwork painted earlier in the same canvas. Pax replays that artwork within
the primitive's projected bounds plus `outset`, reusing the capture while
its inputs stay unchanged. Keep foreground content in separate draws.
A backdrop program cannot also request `Subtree`. Separate render layers,
native text and controls are outside the capture. See
[Liquid Glass](compositing-effects.md#liquid-glass) for a built-in use.

To filter across canvases on the Web GPU renderer, a primitive can also
offer a [compositor effect](primitives.md#web-compositor-backdrops).
It can back a flat viewport overlay or move with a Scroller that directly
hosts the native surface. Other placements keep the WGSL backdrop shader.

Coordinates are local logical pixels. `sample_input0(p)` and
`sample_input1(p)` sample the declared inputs,
returning transparent outside their capture domain. `input0_pixel_size()`
reports the local-axis texel spacing, including transform scale and DPR.
For antialiasing inside `effect`, use this spacing multiplied by the output
resolution divisor when sampling a solid input. The generated entry point
rejects clipped pixels before calling `effect`, so derivative operations such
as `fwidth` can fail WGSL uniform-control-flow validation here.
The engine supplies entry points, bind groups, and attachments. Image passes
use the surface color format and the final output uses premultiplied RGBA.
Custom shader code runs in fragment passes. Compute entry points, history
textures, external bindings, and raw-device callbacks are unsupported.

### Reusing work on a grid

For effects that revisit a regular grid, declare one positive `Float` value
with schema type `ShaderParameterType::CellSpacing { padding: 1 }`. Its value
is the square cell width in local logical pixels. Implement `prepare_cell`
and call `load_cell` from the image pass. For example, a shader with a cell
spacing parameter named `spacing` can color each cell from its center.
Rust code that exhaustively matches `ShaderParameterType` should map
`CellSpacing { .. }` to the same WGSL `f32` representation as `Float`.

```wgsl
fn prepare_cell(c: vec2<i32>) -> vec4<f32> {
    return sample_input0((vec2<f32>(c) + 0.5) * parameters.spacing);
}
fn effect(p: vec2<f32>) -> vec4<f32> {
    return load_cell(vec2<i32>(floor(p / parameters.spacing)));
}
```

Choose padding to cover the neighbors visited on each axis (zero suffices for
the example). Cell values can use the current uniforms, either image input,
and scene lighting. Define them solely from those inputs and the integer cell
coordinate. Fragment derivatives depend on the invocation and are unsuitable
inside `prepare_cell`. Inside this function, `input0_pixel_size()` measures the
cell center. WGPU can prepare a draw-local, four-channel float texture and
read its texels without filtering or color conversion. Outlying lookups,
unbounded projections and grids that exceed the renderer's limits evaluate
the same function directly. The table shares the tile's effect memory budget.

### Sampling bounds and invalidation

`ShaderEffect.outset` bounds the whole recipe's local sampling displacement
and output expansion. Include the combined support of consecutive passes and
keep it stable during parameter animation. Too small a value clips output or
creates tile seams; too large a value increases memory and work. Output textures
are limited to 256 MiB per physical tile.

Parameter-only changes can reuse source pixels. Pax retains changes to
parameters and source paint outside a tile’s effect domain. When a source
crosses a tile edge or a glow reaches its neighbor, the affected tiles redraw
with their current paint. If a standalone effect and its private sources
stay outside a tile’s sampling area, resizing the effect or changing its
opacity can skip that tile’s redraw. The same applies to changes in the
opacity, lighting and depth order of its private children.
Pax keeps those changes for when the effect comes back into view.
Removing a standalone effect with no children can also skip a redraw on
tiles where it was already invisible. Tiles that showed the effect still
redraw to clear it. A mask or stencil can require a redraw to release its
GPU resources.

When an enclosing group has zero opacity, WGPU can also skip a standalone
effect’s shader passes and private source capture. Its first visible frame
uses the latest parameters. An effect sampled by another shader can still
need its own pass while the group is transparent.

Changes to descendants, clips, lighting, or nested effects may require new
captures. Moving or reshaping a stencil clip updates the covered pixels
even when the drawing inside it stays the same. A standalone procedural
shader can skip a tile when its clip lies entirely outside the sampling
area. The first exposed frame uses the latest parameters. An outer shader
can still sample beyond the tile edge, so a clipped source inside that
shader may need its own pass.

Tiles with matching output format and cell evaluation mode can share
compiled passes on the same GPU device. Each tile retains its own parameters
and textures. When Pax replaces a pass or capture texture, it keeps the old
texture available until the last batch that uses it is submitted or discarded.
Programs live in
compiled Rust; public inputs use ordinary property serialization in both debug
and baked release builds. See the [shader API](api/pax-runtime-api/shader_effect.md)
for pass definitions and validation.

## Read more

See [Animation & Motion](animation-motion.md) for animating shader properties,
[Drawing & Styling](drawing-styling.md#light-scope-and-renderer-support) for
scoped lights, and [2D & 3D](2d-and-3d.md#filters-flatten-depth) for filtering
spatial content. The [shader API](api/pax-runtime-api/shader_effect.md) defines
the complete recipe contract.
