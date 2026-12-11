# shaders::brushed_steel
<!-- summary: API docs for pax-std::shaders::brushed_steel. -->
<!-- tags: api, pax-std -->

## Structs
### `BrushedSteel`
Opaque brushed steel with fine directional grain and a narrow, bright scene-lit reflection.
Painted children supply the silhouette by default.

#### Properties
##### `base_color`
Type: `Property`<[`Color`](../../../api/pax-runtime-api/color.md#color)>

Opaque metal tint.

##### `grain_strength`
Type: `Property`<`f64`>

Directional grain contrast (0–2). One is the original steel; zero is smooth.

##### `rectangular_coverage`
Type: `Property`<`bool`>

Fill the local layout rectangle on WGPU, skipping the child alpha capture. Defaults to false.
