# variables
<!-- summary: LocalProperty adapters that expose runtime values to expression scopes. -->
<!-- tags: api, pax-runtime-api -->

LocalProperty adapters that expose runtime values to expression scopes.

## Structs
### `Variable`
Runtime property adapter used by expression scopes.

Scope construction and typed forwarding keep the original property handle.
Clones share the cached `PaxValue` conversion in the original graph and
node scope. `prepare()` initializes the value before lifecycle work
and can defer conversion of built-in values until the first dynamic read.

#### Implementations
##### `get_as_pax_value`
<pre><code class="api-signature language-rust ignore">pub fn get_as_pax_value(&amp;self) -&gt; <a href="../../api/pax-runtime-api/pax_value.md#paxvalue">PaxValue</a></code></pre>

Reads the current value as a `PaxValue`.

##### `new`
<pre><code class="api-signature language-rust ignore">pub fn new&lt;T: <a href="../../api/pax-runtime-api/properties.md#propertyvalue">PropertyValue</a> + <a href="../../api/pax-runtime-api/pax_value.md#topaxvalue">ToPaxValue</a>&gt;(untyped_property: UntypedProperty) -&gt; Self</code></pre>

Wraps an untyped property and exposes it as a `PaxValue`.

##### `new_from_typed_property`
<pre><code class="api-signature language-rust ignore">pub fn new_from_typed_property&lt;T: <a href="../../api/pax-runtime-api/properties.md#propertyvalue">PropertyValue</a> + <a href="../../api/pax-runtime-api/pax_value.md#topaxvalue">ToPaxValue</a>&gt;(property: impl <a href="../../api/pax-runtime-api/properties.md#propertybinding">PropertyBinding</a>&lt;T&gt;) -&gt; Self</code></pre>

Wraps a typed property and exposes it as a `PaxValue`.

##### `prepare`
<pre><code class="api-signature language-rust ignore">pub fn prepare(&amp;self)</code></pre>

Initializes the current value before lifecycle work.

Common properties, `bool`, `f64`, `usize`, `Option<bool>`, `Option<f64>`,
`String`, `Vec<PathElement>`, `PathSmoothing` and `UnitValue` evaluate their
typed value directly. A dynamic read creates the cached `PaxValue` adapter
on demand. Other variables use the normal conversion path to preserve
custom conversions and nested observers. Repeated calls reuse clean
values and subsequent writes remain reactive.

##### `read_pax_value_ref`
<pre><code class="api-signature language-rust ignore">pub fn read_pax_value_ref&lt;V&gt;(&amp;self, f: impl FnOnce(&amp;<a href="../../api/pax-runtime-api/pax_value.md#paxvalue">PaxValue</a>) -&gt; V) -&gt; V</code></pre>

Reads the current `PaxValue` by reference.

##### `try_typed_binding`
<pre><code class="api-signature language-rust ignore">pub fn try_typed_binding&lt;T: <a href="../../api/pax-runtime-api/properties.md#propertyvalue">PropertyValue</a> + CoercionRules&gt;(&amp;self, name: &amp;str) -&gt; Option&lt;LocalProperty&lt;T&gt;&gt;</code></pre>

Creates an independent one-way binding when exact typed forwarding is
safe. Unlike a double binding, writes/easing on the result never mutate
the source. Mismatched types and custom conversions return `None`.

##### `typed_property`
<pre><code class="api-signature language-rust ignore">pub fn typed_property&lt;T: <a href="../../api/pax-runtime-api/properties.md#propertyvalue">PropertyValue</a>&gt;(&amp;self) -&gt; Option&lt;LocalProperty&lt;T&gt;&gt;</code></pre>

Access the original graph-local property when its adapter and storage have the requested type.
