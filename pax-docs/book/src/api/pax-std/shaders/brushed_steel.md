# shaders::brushed_steel
<!-- summary: API docs for pax-std::shaders::brushed_steel. -->
<!-- tags: api, pax-std -->

## Structs
### `BrushedSteel`
Opaque brushed steel with fine directional grain and a narrow, bright scene-lit reflection.
The painted children supply the silhouette, not the metal's color or texture.

#### Properties
##### `base_color`
Type: `Property`<[`Color`](../../../api/pax-runtime-api/color.md#color)>

Opaque metal tint; the painted children supply alpha coverage.

##### `grain_strength`
Type: `Property`<`f64`>

Directional grain contrast (0–2). One is the original steel; zero is smooth.
