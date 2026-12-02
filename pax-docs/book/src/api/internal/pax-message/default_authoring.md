# default_authoring
<!-- summary: Source transactions for the active component or primitive definition. -->
<!-- tags: api, pax-message -->

Source transactions for the active component or primitive definition.

## Structs
### `Field`
Source information for one eligible public input. Byte ranges are half-open
offsets into the original UTF-8 file at the returned source version.

#### Properties
##### `property_type`
Type: `String`

##### `read_only_reason`
Type: `Option`<`String`>

##### `origin`
Type: [`Origin`](../../../api/internal/pax-message/default_authoring.md#origin)

##### `rhs`
Type: `Option`<`String`>

Authored Pax text, including expression braces. Rust-only defaults have no RHS.

##### `value_range`
Type: `Option`<`Range`<`usize`>>

##### `declaration_range`
Type: `Option`<`Range`<`usize`>>

---

### `LocalGrant`
Local project identity and bearer credential published by the development server.

#### Properties
##### `project`
Type: `PathBuf`

##### `secret`
Type: `String`

---

### `SourceStamp`
Logic revision and template version against which the editor read a definition.

#### Properties
##### `logic`
Type: `String`

##### `version`
Type: `u64`

## Enums
### `Activation`
How the saved source becomes visible to the running development instance.

#### Variants
##### `TemplateReload`
##### `Rebuild`
##### `RestartRequired`
##### `Unchanged`
---

### `Change`
#### Variants
##### `Set`(`String`)
Exact Pax RHS, including the braces of a formula.

##### `Remove`
---

### `Origin`
How the component supplies this input in the absence of a caller assignment.

#### Variants
##### `Rust`
##### `Literal`
##### `Formula`
---

### `Reply`
Definition metadata or the result of a revision-checked source transaction.

#### Variants
##### `Described` { `owner`: `String`, `path`: `String`, `form`: `String`, `stamp`: [`SourceStamp`](../../../api/internal/pax-message/default_authoring.md#sourcestamp), `source_version`: `String`, `read_only_reason`: `Option`<`String`>, `properties`: `BTreeMap`<`String`, [`Field`](../../../api/internal/pax-message/default_authoring.md#field)> }
##### `Saved` { `edit`: `Option`<`String`>, `source_version`: `String`, `activation`: [`Activation`](../../../api/internal/pax-message/default_authoring.md#activation) }
##### `Failed` { `message`: `String` }
---

### `Request`
Read or change a declaring type by its canonical manifest identity.

#### Variants
##### `Describe` { `owner`: `String` }
##### `Commit` { `id`: `String`, `owner`: `String`, `stamp`: [`SourceStamp`](../../../api/internal/pax-message/default_authoring.md#sourcestamp), `source_version`: `String`, `property`: `String`, `change`: [`Change`](../../../api/internal/pax-message/default_authoring.md#change) }
##### `Undo` { `id`: `String`, `edit`: `String` }
## Functions
### `credential_file`
<pre><code class="api-signature language-rust ignore">pub fn credential_file(dev_registry: &amp;<a href="../../../api/pax-std/drawing/path.md#path">Path</a>, port: u16) -&gt; PathBuf</code></pre>

Registry file readable by local tools authorized to edit the owning project.

## Constants
### `ENDPOINT`
Loopback project design-server route for definition-level edits.
