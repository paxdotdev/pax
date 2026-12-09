# shaders::snakeskin
<!-- summary: API docs for pax-std::shaders::snakeskin. -->
<!-- tags: api, pax-std -->

## Structs
### `Snakeskin`
An orthographic snakeskin panel. Compose a scoped strip or point light to reveal the scales.

#### Properties
##### `base_color`
Type: `Property`<[`Color`](../../../api/pax-runtime-api/color.md#color)>

Body tint and CPU fallback paint. The default is opaque near-black.

##### `scale_pitch`
Type: `Property`<`f64`>

Distance between successive rows along the body, in local logical pixels (20–120).

##### `scale_overlap`
Type: `Property`<`f64`>

How far scale tips cover the next row (0–2, default 0.2). Zero gives edge-to-edge rows.

##### `speed`
Type: `Property`<`f64`>

Travel multiplier (0–16). At 1× a scale pitch passes in four seconds.
Zero holds the current pose while the skin continues to respond to light.

##### `wave_amplitude`
Type: `Property`<`f64`>

Bend amplitude in multiples of the reference wave (0–2). Zero allows straight travel.

##### `wave_frequency`
Type: `Property`<`f64`>

Bend frequency in multiples of the reference wave (0.25–3). Doubles the number of
bends per length and their passage rate at 2× while retaining travel speed.

##### `roughness`
Type: `Property`<`f64`>

Highlight width, from polished (0) to satin (1).

##### `full_resolution`
Type: `Property`<`bool`>

Shade at full backing resolution. The default uses half resolution per axis.

##### `identity`
Type: `Property`<`bool`>

Draw uniform paint through the same pass and lighting dependencies for timing comparisons.

##### `visible`
Type: `Property`<`bool`>
