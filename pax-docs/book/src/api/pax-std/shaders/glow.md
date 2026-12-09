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
