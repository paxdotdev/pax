# drawing::mesh_paint
<!-- summary: API docs for pax-std::drawing::mesh_paint. -->
<!-- tags: api, pax-std -->

## Structs
### `MeshPaint`
Local paint revisions already track nested material edits. A rigid pose can
reuse the resolved values while its projection and depth plane move.

#### Implementations
##### `remove`
<pre><code class="api-signature language-rust ignore">pub fn remove(&amp;self, id: u32)</code></pre>

Releases an expanded node's paint on unmount.

##### `render`
<pre><code class="api-signature language-rust ignore">pub fn render&lt;P: Into&lt;<a href="../../../api/pax-runtime-api/mesh3/paint.md#opaquemeshpaint">OpaqueMeshPaint</a>&gt;&gt;(&amp;self, node: &amp;ExpandedNode, ctx: &amp;<a href="../../../api/internal/pax-runtime/properties.md#runtimecontext">RuntimeContext</a>, rc: &amp;mut dyn <a href="../../../api/pax-runtime-api/rendering.md#rendercontext">RenderContext</a>, opaque_paint: impl FnOnce() -&gt; Option&lt;P&gt;, resolve_material: impl FnOnce() -&gt; <a href="../../../api/pax-runtime-api/drawing.md#resolvedmaterial">ResolvedMaterial</a>, warn_unsupported: impl FnOnce())</code></pre>

Draws this node's prepared opaque mesh using its ordinary depth, lighting,
clipping and opacity scopes. Material resolution is cached per paint revision.
