# mesh_assets
<!-- summary: Per-application residency and in-flight requests for shared, packaged mesh assets. -->
<!-- tags: api, pax-runtime -->

Per-application residency and in-flight requests for shared, packaged mesh assets.

## Structs
### `MeshAsset`
A shared mesh revision. Pending and failed reads have no geometry.

#### Implementations
##### `mesh`
<pre><code class="api-signature language-rust ignore">pub fn mesh(&amp;self) -&gt; Option&lt;&amp;Rc&lt;<a href="../../../api/pax-runtime-api/mesh3.md#trianglemesh">TriangleMesh</a>&gt;&gt;</code></pre>

Returns geometry once the host read and validation have succeeded.
