# authoring
<!-- summary: Project design-server transactions for authored template instances. -->
<!-- tags: api, pax-message -->

Project design-server transactions for authored template instances.

## Structs
### `ComponentHints`
#### Properties
##### `applies_to`
Type: `Vec`<`String`>

Optional source element types this effect accepts in its slot.

---

### `LocalGrant`
Local project identity and bearer credential published by the development server.

#### Properties
##### `project`
Type: `PathBuf`

##### `secret`
Type: `String`

---

### `PropertyHint`
#### Properties
##### `choices`
Type: `Vec`<`String`>

Zero-argument Pax enum literals offered in the popup.

---

### `SourceStamp`
Logic revision and template version against which the editor read a definition.

#### Properties
##### `logic`
Type: `String`

##### `version`
Type: `u64`

---

### `Target`
An authored element identified within one mounted template revision.
Repeated occurrences of the same tag share this identity.

#### Properties
##### `owner`
Type: `String`

Component that owns the template.

##### `node`
Type: `usize`

Template-local node ID, distinct from a runtime occurrence ID.

##### `kind`
Type: `String`

Expected component name at the authored location.

##### `stamp`
Type: [`SourceStamp`](../../../api/internal/pax-message/authoring.md#sourcestamp)

Logic and template versions observed when resolving this target.

## Enums
### `Change`
#### Variants
##### `Set` `{` `property`: `String`, `entry`: `String` `}`
A Pax literal or an expression prefixed with the inspector's equals sign.

##### `Remove` `{` `property`: `String` `}`
Remove the inline assignment and inherit the next applicable setting.

##### `Wrap` `{` `effect`: `String` `}`
Wrap the selected source range with a declared effect component.

##### `Transform` `{` `settings`: `BTreeMap`<`String`, `String`>, `duplicate`: `bool` `}`
Apply one gesture to x, y, width, height or rotate using Pax literals.
With duplicate set, edit a new sibling above the original. An empty
set of settings then makes an in-place copy of the complete subtree.
Wait for the revision in the returned selection to mount before
selecting the edited instance or its copy.

##### `Mask` `{` `mask`: [`Target`](../../../api/internal/pax-message/authoring.md#target) `}`
Wrap two adjacent siblings in a full-size geometric `Mask`. The commit
target supplies the content and `mask` supplies the second child,
independent of their original stacking order. Both targets must be
distinct and share the same template owner and source stamp.

Requires the compiled standard Mask and a pair separated only by
whitespace at the template root or within standard Groups and Frames
with explicit inline width and height.

---

### `Reply`
Source transaction result. A successful save can precede activation in
the guest. Wait for the returned stamp before restoring a selection.

#### Variants
##### `Checkpoint` `{` `ticket`: `String`, `path`: `String` `}`
Opaque single-use ticket and canonical absolute path of its template.

##### `Described` `{` `source_version`: `String`, `inline_settings`: `BTreeMap`<`String`, `String`>, `body_property`: `Option`<`String`>, `hints`: `BTreeMap`<`String`, [`PropertyHint`](../../../api/internal/pax-message/authoring.md#propertyhint)>, `declared_effects`: `Vec`<`String`>, `effects`: `Vec`<`String`> `}`
##### `Saved` `{` `edit`: `Option`<`String`>, `selection`: `Option`<[`Target`](../../../api/internal/pax-message/authoring.md#target)>, `restored`: `Option`<[`SourceStamp`](../../../api/internal/pax-message/authoring.md#sourcestamp)> `}`
A changed file yields an edit ID for undo. After a structural edit
`selection` identifies the result. After undo, `restored` identifies
the revision in which the prior selection can be recovered.

##### `Failed` `{` `message`: `String` `}`
---

### `Request`
Describe the target to obtain its file version, then commit against that
version. Give each new operation a fresh ID and reuse it only for retries.

#### Variants
##### `Describe` `{` `target`: [`Target`](../../../api/internal/pax-message/authoring.md#target) `}`
##### `Commit` `{` `id`: `String`, `target`: [`Target`](../../../api/internal/pax-message/authoring.md#target), `source_version`: `String`, `change`: [`Change`](../../../api/internal/pax-message/authoring.md#change) `}`
##### `Undo` `{` `id`: `String`, `edit`: `String` `}`
##### `Checkpoint` `{` `owner`: `String`, `stamp`: [`SourceStamp`](../../../api/internal/pax-message/authoring.md#sourcestamp) `}`
Before an external edit, retain a short-lived snapshot of the component's
project-owned .pax source. The owner can identify an empty template.

##### `RecordExternal` `{` `id`: `String`, `ticket`: `String`, `before`: `String`, `after`: `String` `}`
Register undo for one external edit after its source reloads. Supply
the full Git blob SHA-1 IDs reported before and after the same edit.
This request never writes the file or triggers another reload.

## Functions
### `credential_file`
<pre><code class="api-signature language-rust ignore">pub fn credential_file(dev_registry: &amp;<a href="../../../api/pax-std/drawing/path.md#path">Path</a>, port: u16) -&gt; PathBuf</code></pre>

Local authoring grants live in the workstation registry, outside served project files.
