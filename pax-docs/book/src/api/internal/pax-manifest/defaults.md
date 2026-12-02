# defaults
<!-- summary: Component-owned input defaults and their original source coordinates. -->
<!-- tags: api, pax-manifest -->

Component-owned input defaults and their original source coordinates.

## Structs
### `DefaultSource`
Byte ranges in the unformatted UTF-8 source. A source fingerprint guards Rust
spans because cfg expansion can select differently named paths to the same type.

#### Properties
##### `path`
Type: `String`

##### `owner`
Type: `DefaultOwner`

##### `fields`
Type: `BTreeMap`<`String`, `FieldSource`>

##### `tags`
Type: `BTreeMap`<`String`, [`TypeId`](../../../api/internal/pax-manifest/index.md#typeid)>

Template spellings resolved in the declaring Rust module, including re-exports.

---

### `PropertyDefault`
A component-owned literal or formula, applied per instance below caller settings.

#### Properties
##### `name`
Type: `String`

##### `value`
Type: [`ValueDefinition`](../../../api/internal/pax-manifest/index.md#valuedefinition)

#### Implementations
##### `siblings`
<pre><code class="api-signature language-rust ignore">pub fn siblings(&amp;self) -&gt; Vec&lt;&amp;str&gt;</code></pre>

Public input names referenced by this validated declaration.
