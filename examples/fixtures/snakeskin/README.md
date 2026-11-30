# Snakeskin

An orthographic window onto a continuous flank. Move the pointer or drag a
finger across the panel to light the scales. **Pause** holds the skin so you
can sweep the point light across a stationary crown. Turn the pointer off to
watch the fixed strip catch each bend.

```sh
cargo run -p pax-cli -- run -p examples/fixtures/snakeskin -t web --hot-reload=pax
```

Open `/preview.html` on the printed URL for the visibility-aware host. Append
`?pax_renderer=cpu` to see the flat paint fallback. The speed slider covers
0–16× in eighth steps. At the default 3.125× one row passes every 1.28 seconds. At 1× it takes four seconds. At 16× it
passes in a quarter second. Pausing or changing speed preserves the pose.

## Use in another Pax app

Depend on this crate with `default-features = false`, then import
`snakeskin::Snakeskin` in the Rust module that owns your template. Its
`pax-kit/shaders` dependency enables the shader path. The standalone
fixture’s controls are behind the `demo` feature.

```pax
<LightFrame width=100% height=480px>
    <Snakeskin width=100% height=100% base_color=rgb(16,16,18)
        scale_pitch=43.0 scale_overlap=0.2 speed=3.125
        wave_amplitude=0.2 wave_frequency=1.15 roughness=0.0/>
    <StripLight x={100% + 56px} y=48% anchor=50% width=520px height=1px
        rotate=90deg z=158px radius=1400px intensity=1.65/>
</LightFrame>
```

**Wave amplitude** sets the size of the spinal bend and the excursion of
the ribs, from 0–2×. At zero the scales continue to travel on a straight flank.
**Wave frequency** sets the number of bends along a given length, from
0.25–3×. Doubling it halves their spacing and doubles their passage rate
without changing the number of scales passing per second. The defaults are 0.2× amplitude and 1.15× frequency.
Tight bends limit how far distant ribs swing so adjoining rows keep their order.

The default scale pitch is 43 logical px and accepts 20–120. The panel origin
anchors the pattern as it resizes. **Scale overlap** (`scale_overlap`, 0–2)
adjusts how far each tip covers the next row. At 0 the rows meet edge to edge,
the default of 0.2 produces a shallow overlap, and 2 covers more of the scale underneath.
Row spacing and travel speed stay fixed. Roughness runs from 0 (the polished default) to 1. The host owns all
lighting. The fixture puts the strip inside a LightFrame and the pointer outside
it, at z +95 px with a radius of 640 px and intensity 0.9. Place native copy
and controls as siblings above the background. The shader’s rectangle child
provides the usual overlap geometry.

Two staggered rows suffice to resolve the exposed plate at each pixel.
The moving centerline bends the rib sections. Their transverse distance gives
the two flanks opposite changes in row spacing. The derivative of that same
mapping turns each procedural scale normal into the panel’s tangent frame.
The renderer supplies camera direction, eligible light directions, RGB and
attenuation on the panel plane. The relief influences shading within the panel.

One solid-input pass draws into a reusable output, followed by ordinary
composition. Three 16-byte parameter slots contain color, shape/travel, and wave/overlap settings.
Executed passes rewrite these parameters. Lighting changes update the lighting
buffer, and changes in coordinates can update the domain. All scale geometry and
grain are evaluated in the fragment shader. There are no texture assets or
per-frame mesh or image uploads. Half physical resolution on each axis is the
default. **Full resolution** helps inspect narrow moving highlights.

The clock runs only for visible GPU panels with positive speed. It discards
long time gaps and caps updates at 60 Hz. Use zero speed for a host's
reduced-motion setting. A stationary panel still responds to eligible light
changes. The preview host suspends on a hidden tab. CPU renders the same base
paint, including color edits.

## Web release measurements

Measured November 27, 2026 on an Apple M2 Max in Chrome 158 with WebGPU/Metal.
Each case used three interleaved warmed runs of 65 animation callbacks with
WebGPU timestamps using the original study settings (52 px pitch, overlap 1,
speed 1×, wave amplitude and frequency 1×, roughness 0.35). The strip was on and the pointer inactive. The identity
view uses the same solid input, lighting dependencies and phase updates.
Each timing pair is median / p95 in milliseconds. The GPU frame span covers the
first to last timestamped pass grouped by browser animation callback.

| Panel, CSS px | Output | Scales pass | Identity pass | GPU frame with scales | GPU frame with identity |
| --- | --- | ---: | ---: | ---: | ---: |
| 1200 × 480, DPR 2 | Half | 0.43 / 3.25 | 0.08 / 2.63 | 1.48 / 7.32 | 1.20 / 5.24 |
| 1200 × 480, DPR 2 | Full | 1.41 / 5.16 | 0.22 / 2.64 | 1.45 / 8.91 | 1.02 / 5.46 |
| 390 × 640, DPR 3 | Half | 0.44 / 2.86 | 0.09 / 2.64 | 1.14 / 4.68 | 0.86 / 4.17 |
| 390 × 640, DPR 3 | Full | 1.50 / 5.98 | 0.22 / 2.38 | 2.07 / 9.03 | 0.74 / 4.10 |

The compact panel ran on the same Mac GPU at an emulated display density.
Physical mobile timing remains open. Half resolution shaded 576,000 desktop
pixels and 561,600 compact pixels per update. Plain paint stayed idle. Before the overlap control, two
600 × 480 panels at DPR 2 with a point light scoped to one gave a combined GPU
frame span of 2.21 / 6.86 ms.
The identity pass also had millisecond-scale tails on this workstation.

In four earlier desktop half-resolution runs of 120 callbacks with GPU
timing disabled, median main-thread task time per callback was 0.90 ms for
scales, 1.04 ms for identity and 0.41 ms for plain paint. These measurements
include the fixture, browser work and the sampling harness. The clock issued
about 60 material updates per second on the 120 Hz display.

Each warmed animated pass wrote 48 parameter bytes. Scale overlap occupies
the fourth float of the existing wave uniform. Moving the pointer on a
frozen pose also wrote the 672-byte effect-lighting uniform when the eligible
lighting changed, alongside the renderer's shared scene-light writes. Warm
runs allocated zero new textures or render pipelines. Desktop half output
reserved one 1216 × 480 BGRA8 texture (2.23 MiB). The compact allocation was
608 × 960 (also 2.23 MiB). The solid pass skips source-capture attachments;
the canvas and compositor own additional targets. In the earlier cold-start check,
shader-module diagnostics arrived after 9.2 ms and the first queue fence
covering the skin completed after 122.3 ms from module creation. The latter
includes first-frame setup and other GPU work. Driver compilation time was
not separately observable.

The embedded WGSL source is 6,657 bytes. The complete demo WASM with the
overlap slider is 7,801,611 bytes (2,344,409 at gzip level 6). Before the
overlap control, adding Snakeskin to an optimized two-panel consumer with
shaders enabled added 90,721 raw WASM bytes (23,743 at gzip level 6). First enabling generic
shader support in the paint-only consumer added 965,836 raw WASM bytes (303,752
gzip). The fixture adds no image or normal-map download.

Development and baked release checks covered paused and offscreen pass counts,
mouse/touch lighting, edited body color, slider endpoints, and resize. Resetting
the wave controls or the overlap slider on a held pose reproduced the original
panel pixels. Sweeping overlap from 0 to 2 created zero textures or pipelines.
Varying frequency between its endpoints at zero amplitude also left those pixels
identical. A separate two-panel scope check changed the lit panel while the
other stayed pixel-identical. The visibility-aware host produced zero GPU
submissions in a hidden tab and resumed on return.
