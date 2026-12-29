# core::liquid_glass
<!-- summary: API docs for pax-std::core::liquid_glass. -->
<!-- tags: api, pax-std -->

## Structs
### `LiquidGlass`
Styles descendant surfaces with the nearest glass scope.

Native Apple hosts use the system material. Elsewhere, the `shaders` feature
on WGPU gives each Group a rounded glass backing. On Web a flat Group in
a viewport Overlay or Scroller can filter the browser backdrop, including
scrolling artwork and text. Keep the lens outside intervening Frames,
Masks and subtree filters. Other Groups sample earlier GPU artwork on
the same canvas.
Keep foreground controls above the backing and outside the glass scope.
CPU rendering and builds without shaders keep the ordinary Group layout.

#### Properties
##### `enabled`
Type: `Property`<`bool`>

Whether this liquid-glass scope is active. When false, descendants opt out.

##### `spacing`
Type: `Property`<[`Size`](../../../api/pax-runtime-api/layout.md#size)>

Desired spacing between grouped native Apple glass surfaces, in Pax units.

##### `interactive`
Type: `Property`<`bool`>

Whether supported Apple glass surfaces should use the interactive effect.

##### `tint`
Type: `Property`<`Option`<[`Color`](../../../api/pax-runtime-api/color.md#color)>>

Optional tint for the glass material.

##### `variant`
Type: `Property`<[`LiquidGlassVariant`](../../../api/pax-runtime-api/platform.md#liquidglassvariant)>

Glass style. Defaults to `LiquidGlassVariant::Regular`. Use
`LiquidGlassVariant::Clear` to see more of the backdrop.
