# drawing::extruder
<!-- summary: API docs for pax-std::drawing::extruder. -->
<!-- tags: api, pax-std -->

## Structs
### `Extruder`
Sweeps opaque, filled cross-sections along local Z and closes both ends.
A filled ellipse makes a cylinder by default. Change the scale at successive
distances to make a column or a closed ceramic silhouette. An opaque solid color
or linear gradient covers the caps and continues down the walls. The paint scales
with each section before lighting. A single compound `Path` can supply cutouts,
islands and concave edges. Its contours scale together about the leaf layout center.
Bind its `elements` property. A path sweep can generate up to 262,144 vertices
and 262,144 triangles. Simplify the path or use fewer stops if it exceeds either limit.
Requires the GPU renderer and the 3d feature.

#### Properties
##### `start`
Type: `Property`<[`Depth`](../../../api/pax-runtime-api/drawing.md#depth)>

Signed offset of the first section along local Z. Defaults to 0px.

##### `end`
Type: `Property`<[`Depth`](../../../api/pax-runtime-api/drawing.md#depth)>

Signed offset of the last section along local Z. Defaults to 100px.

##### `profile`
Type: `Property`<`Vec`<[`ExtrusionStop`](../../../api/pax-std/drawing/extruder.md#extrusionstop)>>

Two to sixteen strictly increasing stops from t=0 to t=1. Defaults to scale 1 throughout.

---

### `ExtrusionStop`
A sample along an extrusion's length. Scale is a positive multiplier around
each source leaf's center. Neighboring samples interpolate linearly.

#### Properties
##### `t`
Type: `f64`

Spatial progress from the start (0) to the end (1).

##### `scale`
Type: `f64`

Uniform in-plane scale. The source outline has scale 1.
