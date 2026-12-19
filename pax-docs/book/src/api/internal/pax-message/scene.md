# scene
<!-- summary: On-demand scene inspection for an independently running designtime guest. -->
<!-- tags: api, pax-message -->

On-demand scene inspection for an independently running designtime guest.
Coordinates are logical points relative to the guest viewport. Occurrence IDs
belong to this mounted runtime. Authored identities belong to its manifest.

## Structs
### `SceneGeometry`
Geometry for editing the selected occurrence in its parent's layout space.
Lengths carry both components as [pixels, percent] with 100 meaning 100%.

#### Properties
##### `quad`
Type: [`SceneQuad`](../../../api/internal/pax-message/scene.md#scenequad)

##### `parent_quad`
Type: [`SceneQuad`](../../../api/internal/pax-message/scene.md#scenequad)

Parent after ancestor scrolling, padding and any container-assigned frame.

##### `bounds`
Type: [`f64`; 2]

##### `parent_bounds`
Type: [`f64`; 2]

##### `x`
Type: `Option`<[`f64`; 2]>

##### `y`
Type: `Option`<[`f64`; 2]>

##### `width`
Type: `Option`<[`f64`; 2]>

##### `height`
Type: `Option`<[`f64`; 2]>

##### `anchor_x`
Type: `Option`<[`f64`; 2]>

##### `anchor_y`
Type: `Option`<[`f64`; 2]>

##### `percent`
Type: [`bool`; 4]

Preserve the units of zero-valued x, y, width and height.

##### `rotate`
Type: `f64`

##### `rotate_unit`
Type: `String`

---

### `SceneHitTest`
Runtime flags for one mounted occurrence, independent of its projected bounds.

#### Properties
##### `is_component`
Type: `bool`

The occurrence is a component whose implementation has its own subtree.

##### `invisible_to_raycasting`
Type: `bool`

The instance itself is transparent to raycasting.

##### `raycastable_override`
Type: `Option`<`bool`>

Current value of the optional `_raycastable` property.

---

### `SceneNode`
#### Properties
##### `component`
Type: `String`

Canonical identity of this node's own component definition.

---

### `SceneQuery`
#### Properties
##### `scope`
Type: `Option`<`u32`>

Root when omitted. A nested scope addresses one live component occurrence.

##### `scope_path`
Type: `Vec`<[`SceneNode`](../../../api/internal/pax-message/scene.md#scenenode)>

Authored path from the root to the current component, used to recover after remount.

##### `effect_types`
Type: `Vec`<`String`>

Project-declared slotted effects remain inspectable when rendering a fallback.

##### `present_scope`
Type: `bool`

Isolate this scope in the live guest, or restore the full scene at root.
Passive inspection leaves the current presentation alone.

##### `scroll_delta`
Type: `Option`<[`f64`; 2]>

Navigate the scrollers under this viewport point while the host owns pointer input.

##### `selected_anchor`
Type: `Option`<[`SceneNode`](../../../api/internal/pax-message/scene.md#scenenode)>

Authored identities allow a unique occurrence to be recovered after reload.

##### `properties`
Type: `bool`

Request the typed inspector rows as well as the current outlines.

##### `hierarchy`
Type: `bool`

Include the active component's mounted template hierarchy.

##### `include_geometry`
Type: `bool`

Include projected corners and hit-test metadata for each row. Implies `hierarchy`.

##### `transform_preview`
Type: `Option`<[`TransformPreview`](../../../api/internal/pax-message/scene.md#transformpreview)>

Temporary layout for one pointer gesture. Omit on the next query to restore.

##### `preview`
Type: `Option`<`NumericPreview`>

Transient numeric feedback for a literal on this occurrence. Disk edits use the design server.

---

### `SceneRow`
#### Properties
##### `quad`
Type: `Option`<[`SceneQuad`](../../../api/internal/pax-message/scene.md#scenequad)>

Viewport corners when geometry was requested and projection succeeded.

##### `hit_test`
Type: `Option`<[`SceneHitTest`](../../../api/internal/pax-message/scene.md#scenehittest)>

Present on geometry queries, including rows without a usable projection.

---

### `TransformPreview`
#### Properties
##### `settings`
Type: `Vec`<(`String`, `String`)>

The same length and angle literals that will be sent to the design server.

## Type Aliases
### `SceneQuad`
Viewport corners in local top-left, top-right, bottom-right, bottom-left order.
