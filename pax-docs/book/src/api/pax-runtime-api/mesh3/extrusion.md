# mesh3::extrusion
<!-- summary: API docs for pax-runtime-api::mesh3::extrusion. -->
<!-- tags: api, pax-runtime-api -->

## Structs
### `SectionEdge`
A directed boundary edge of a filled section, with the fill on its left.

#### Properties
##### `ends`
Type: [`u32`; 2]

Indices of the two ends in the cap's point array.

##### `normals`
Type: [[`f32`; 2]; 2]

Outward unit XY normals at those ends, in the same coordinates as the points.

---

### `TriangulatedSection`
A tessellated cross-section with holes or islands. Points are relative to the scale pivot.
The cap tessellation and boundary tangents survive changes to the number or values of stops.

#### Implementations
##### `extrude`
<pre><code class="api-signature language-rust ignore">pub fn extrude(&amp;self, stops: &amp;[[f32; 2]]) -&gt; Result&lt;Rc&lt;<a href="../../../api/pax-runtime-api/mesh3.md#trianglemesh">TriangleMesh</a>&gt;, &amp;&#39;static str&gt;</code></pre>

Sweeps every contour about the same pivot. Equal stop counts reuse the ring buffers.
Returns an error before allocating the ring buffers if the sweep would generate
more than 262,144 vertices or 262,144 triangles, including both caps.

##### `new`
<pre><code class="api-signature language-rust ignore">pub fn new(points: Vec&lt;[f32; 2]&gt;, faces: Vec&lt;[u32; 3]&gt;, edges: Vec&lt;<a href="../../../api/pax-runtime-api/mesh3/extrusion.md#sectionedge">SectionEdge</a>&gt;) -&gt; Result&lt;Self, &amp;&#39;static str&gt;</code></pre>

Takes counterclockwise cap triangles and the directed edges on the fill boundary.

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

---

### `validate_profile`
<pre><code class="api-signature language-rust ignore">pub fn validate_profile(stops: &amp;[[f32; 2]]) -&gt; Result&lt;(), &amp;&#39;static str&gt;</code></pre>

Checks the spatial stop sequence used by an extrusion.
