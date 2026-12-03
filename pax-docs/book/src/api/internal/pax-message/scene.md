# scene
<!-- summary: On-demand scene inspection for an independently running designtime guest. -->
<!-- tags: api, pax-message -->

On-demand scene inspection for an independently running designtime guest.
Coordinates are logical points relative to the guest viewport. Occurrence IDs
belong to this mounted runtime. Authored identities belong to its manifest.

## Structs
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

##### `preview`
Type: `Option`<`NumericPreview`>

Transient numeric feedback for a literal on this occurrence. Disk edits use the design server.
