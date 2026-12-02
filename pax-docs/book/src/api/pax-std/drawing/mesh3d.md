# drawing::mesh3d
<!-- summary: API docs for pax-std::drawing::mesh3d. -->
<!-- tags: api, pax-std -->

## Structs
### `Mesh3D`
A static opaque triangle mesh loaded from a packaged glTF 2.0 binary.
The transformed geometry is centered at local Z=0 and fitted uniformly
inside width and height. The Pax color and material apply to its surfaces.
Requires the 3D feature and GPU rendering. See the 2D & 3D guide for supported files.

#### Properties
##### `source`
Type: `Property`<`String`>

Application-relative GLB path such as `assets/models/ring.glb`. May be bound.

##### `color`
Type: `Property`<[`Color`](../../../api/pax-runtime-api/color.md#color)>

Opaque surface color, white by default.

##### `material`
Type: `Property`<[`Material`](../../../api/pax-runtime-api/drawing.md#material)>

Surface response to Pax lights, unlit by default.
