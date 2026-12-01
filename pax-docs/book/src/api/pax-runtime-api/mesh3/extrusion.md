# mesh3::extrusion
<!-- summary: API docs for pax-runtime-api::mesh3::extrusion. -->
<!-- tags: api, pax-runtime-api -->

## Enums
### `ExtrusionSection`
Unit cross-section centered on the extrusion axis. Width and height are supplied by the pose.

#### Variants
##### `Ellipse`
##### `Rectangle`
#### Implementations
##### `outline`
<pre><code class="api-signature language-rust ignore">pub fn outline(self) -&gt; impl Iterator</code></pre>

The closed section's ordered perimeter, without a repeated final point.

## Functions
### `extrude`
<pre><code class="api-signature language-rust ignore">pub fn extrude(section: <a href="../../../api/pax-runtime-api/mesh3/extrusion.md#extrusionsection">ExtrusionSection</a>, stops: &amp;[[f32; 2]]) -&gt; Result&lt;Rc&lt;<a href="../../../api/pax-runtime-api/mesh3.md#trianglemesh">TriangleMesh</a>&gt;, &amp;&#39;static str&gt;</code></pre>

Sweeps a closed section over positive scale stops and caps both ends.
The immutable ring topology is shared. Each revision owns its profile,
measured bounds and lazily evaluated CPU vertices.
