# mesh3::glb
<!-- summary: Static triangle geometry from a self-contained glTF 2.0 binary. -->
<!-- tags: api, pax-runtime-api -->

Static triangle geometry from a self-contained glTF 2.0 binary.

## Functions
### `decode_glb`
<pre><code class="api-signature language-rust ignore">pub fn decode_glb(bytes: &amp;[u8]) -&gt; Result&lt;Rc&lt;<a href="../../../api/pax-runtime-api/mesh3.md#trianglemesh">TriangleMesh</a>&gt;, String&gt;</code></pre>

Reads one static, opaque triangle primitive in the selected scene. Positions
retain glTF meter units and the scene origin. Node transforms are baked
before converting from glTF Y-up to Pax Y-down, including normal and winding
correction. Appearance comes from the Pax instance. Missing normals are flat.

## Constants
### `MAX_GLB_BYTES`
Maximum size of one packaged mesh, including any unused embedded images.
