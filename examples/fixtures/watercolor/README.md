# Confluence

Run the watercolor study from the repository root with a WebGPU browser.

```sh
pax-cli run --bg --path examples/fixtures/watercolor --target web
```

Choose **Bloom** to follow one deposit, **Wash** to see the colors meet, or
**Lettering** to watch the pen cut through the wash. Drag the playhead to
hold any frame. The three marks indicate the starts of “Meet your”,
“Creative” and “Toolkit”. Left and right arrows step by 1/30 second. Home
and End jump to the first and last frames. Switch between light and dark
paper at the same position. Narrow the window below 760 logical pixels to
see the three-line composition.

## How the drawing works

[Confluence](src/confluence.pax) accepts a normalized `progress` value and
owns no clock. The study lets you play or scrub the drawing. The homepage
plays it once when the gallery reaches the middle of the reading area and
resets it after the entire section leaves the viewport. Both callers can
seek to any frame. At zero progress, the shader draws a transparent 1 × 1 logical
pixel area inside the full artboard. This keeps the pass available without
reserving a full-size mask for blank paper. Any positive progress draws
at the artboard’s full resolution.

The [fragment shader](src/wash.wgsl) approximates absorption on a fixed
field of paper grain. Each deposit has its own arrival time, center and
spread. Water advances fastest at first, gathers pigment at the edge, then
pushes a second line through the interior. Overlapping deposits mix according
to local coverage and distance from their centers. This is an analytic
effect without a fluid simulation or frame history.

The [pen](src/lettering.rs) walks [paired cubic Bézier curves](src/lettering/strokes.rs)
in writing order. Each pair defines both sides of a changing stroke. The T
in “Toolkit” sweeps left under “Creative” on a wide canvas. In the three-line
layout it curls right instead, keeping the figure eight centered. The final
stroke crosses the T’s tail to finish the flourish. The shader subtracts the
resulting Path's alpha from the paint, so the substrate shows through even
when its color changes.

The artwork needs the WGPU renderer and the `shaders` feature enabled by this
package. Use a separate native heading for accessible text and CPU rendering.
The [website gallery](../../../pax-website/src/feature_gallery.pax)
does both and holds the finished GPU drawing for reduced motion.
