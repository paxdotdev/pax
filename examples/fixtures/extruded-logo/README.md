# Pax logo in relief

One gradient-filled Pax `Path` supplies the logo's five contours. Its X cuts
through the sign, and the P and A each contain a separate circular island.
Both caps and all exposed walls sample the same gold-to-plum gradient.

```sh
pax-cli run --path examples/fixtures/extruded-logo --target web
```

Use the GPU renderer (`?pax_renderer=gpu` on the web). Choose **Face on** and drag **Far-end scale**
from 1.00× to 0.20×. The starting face stays full size as the opposite cap,
its gradient and its X shrink toward the artwork's center. Rotate the logo
from 0° to 360° around each axis to see into the opening. Click the painted face to count a logo hit, or click **Tap** through
the X to count a native button hit. Turn the logo edge-on to see the source
colors continue through its depth.

The editable percentage commands in [the template](src/lib.pax) come from
the [monochrome Pax SVG](../../../pax-std/src/drawing/pax_logo/pax-logo.svg).
They retain its contour directions and share one two-stop scale profile. The layout reserves room for a full rotation about the artwork's
center. [Extruding a logo or cutout](../../../pax-docs/book/src/2d-and-3d.md#extruding-a-logo-or-cutout)
