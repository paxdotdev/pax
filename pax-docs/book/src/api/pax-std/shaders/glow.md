# shaders::glow
<!-- summary: API docs for pax-std::shaders::glow. -->
<!-- tags: api, pax-std -->

## Structs
### `Glow`
A small colored halo underneath the original, crisp artwork. Requires WGPU.

#### Properties
##### `radius`
Type: `Property`<`f64`>

Halo sampling radius in local logical pixels (0–48). Defaults to 8.

##### `strength`
Type: `Property`<`f64`>

Halo opacity, clamped to 0–1. Zero preserves the source image.

---

### `NeonTube`
A luminous vector stroke with a white core and a colored glass edge.
WGPU adds a diffuse halo with `Glow`. CPU renderers retain the layered strokes.
Use a parent opacity for flicker, or animate `draw_end` to trace the path.

#### Properties
##### `elements`
Type: `Property`<`Vec`<[`PathElement`](../../../api/pax-runtime-api/drawing.md#pathelement)>>

Centerline in local coordinates, using the same commands as `Path`.

##### `color`
Type: `Property`<[`Color`](../../../api/pax-runtime-api/color.md#color)>

Color of the glass and its halo. Defaults to hot pink.

##### `diameter`
Type: `Property`<`f64`>

Tube diameter in logical pixels, excluding the halo. Defaults to 5.

##### `draw_end`
Type: `Property`<[`UnitValue`](../../../api/pax-runtime-api/unit_value.md#unitvalue)>

Fraction of the path to illuminate from its start, from 0 to 1. Defaults to 1.
