# authoring
<!-- summary: Project design-server transactions for settings authored on a template instance. -->
<!-- tags: api, pax-message -->

Project design-server transactions for settings authored on a template instance.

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

## Enums
### `Change`
#### Variants
##### `Set` { `property`: `String`, `entry`: `String` }
A Pax literal or an expression prefixed with the inspector's equals sign.

##### `Remove` { `property`: `String` }
Remove the inline assignment and inherit the next applicable setting.

##### `Wrap` { `effect`: `String` }
Wrap the selected source range with a declared effect component.

##### `Transform` { `settings`: `BTreeMap`<`String`, `String`>, `duplicate`: `bool` }
Apply one gesture to x, y, width, height or rotate using Pax literals.
With duplicate set, edit a new sibling above the original. An empty
set of settings then makes an in-place copy of the complete subtree.
Wait for the revision in the returned selection to mount before
selecting the edited instance or its copy.

## Functions
### `credential_file`
<pre><code class="api-signature language-rust ignore">pub fn credential_file(dev_registry: &amp;<a href="../../../api/pax-std/drawing/path.md#path">Path</a>, port: u16) -&gt; PathBuf</code></pre>

Local authoring grants live in the workstation registry, outside served project files.
