# mesh3
<!-- summary: Retained indexed triangle geometry for the opt-in spatial renderer. -->
<!-- tags: api, pax-runtime-api -->

Retained indexed triangle geometry for the opt-in spatial renderer.

Mesh topology is immutable. Poses retain projected coverage independently of
GPU resources. Known closed convex shapes use a faster visibility calculation.

## Submodules
- [mesh3::extrusion](mesh3/extrusion.md)
- [mesh3::glb](mesh3/glb.md)
- [mesh3::paint](mesh3/paint.md)
- [mesh3::projection](mesh3/projection.md)

## Structs
### `MeshTopology`
Immutable vertex and index buffers shared across profile changes. Parametric
meshes keep unit outlines here and expose evaluated geometry via [TriangleMesh::vertices].

#### Implementations
##### `baked_section_scales`
<pre><code class="api-signature language-rust ignore">pub fn baked_section_scales(&amp;self) -&gt; Option&lt;&amp;[f32]&gt;</code></pre>

Per-vertex section scale when extrusion positions are already CPU-deformed.

##### `indices`
<pre><code class="api-signature language-rust ignore">pub fn indices(&amp;self) -&gt; &amp;[u32]</code></pre>

Three indices per triangle in draw order.

##### `vertices`
<pre><code class="api-signature language-rust ignore">pub fn vertices(&amp;self) -&gt; &amp;[<a href="../../api/pax-runtime-api/mesh3.md#meshvertex">MeshVertex</a>]</code></pre>

Vertex attributes for the engine's solid vertex stage.

---

### `MeshVertex`
One local-space mesh vertex. Normals are outward-facing; UVs span the surface.

#### Properties
##### `position`
Type: [`f32`; 3]

##### `normal`
Type: [`f32`; 3]

##### `uv`
Type: [`f32`; 2]

---

### `OpaqueMeshDraw`
Settled opaque mesh draw, retaining shared topology across replay and motion.

#### Properties
##### `mesh`
Type: `Rc`<[`TriangleMesh`](../../api/pax-runtime-api/mesh3.md#trianglemesh)>

##### `world`
Type: [`f64`; 16]

Local mesh to unscrolled world, used for lighting.

##### `surface`
Type: [`MeshProjection`](../../api/pax-runtime-api/mesh3/projection.md#meshprojection)

Local mesh to homogeneous canvas-content coordinates, with camera clipping.

##### `paint`
Type: [`OpaqueMeshPaint`](../../api/pax-runtime-api/mesh3/paint.md#opaquemeshpaint)

Opaque base paint sampled before surface lighting. For a uniform color, use
`paint: color.into()` when constructing the draw.

##### `material`
Type: [`ResolvedMaterial`](../../api/pax-runtime-api/drawing.md#resolvedmaterial)

---

### `PosedMesh`
One affine instance of an opaque mesh, in a chosen world/presentation space.

#### Properties
##### `mesh`
Type: `Rc`<[`TriangleMesh`](../../api/pax-runtime-api/mesh3.md#trianglemesh)>

##### `transform`
Type: [`f64`; 16]

#### Implementations
##### `projected`
<pre><code class="api-signature language-rust ignore">pub fn projected(&amp;self, projection: <a href="../../api/pax-runtime-api/mesh3/projection.md#meshprojection">MeshProjection</a>) -&gt; Rc&lt;<a href="../../api/pax-runtime-api/mesh3/projection.md#projectedmesh">ProjectedMesh</a>&gt;</code></pre>

Retains up to four camera/chart projections of this world pose. The
supplied projection includes the world transform and camera clip planes;
coverage is not additionally clipped to a viewport.

##### `coverage_in_front`
<pre><code class="api-signature language-rust ignore">pub fn coverage_in_front(&amp;self, plane: <a href="../../api/pax-runtime-api/rendering.md#depthplane">DepthPlane</a>) -&gt; Vec&lt;[f64; 2]&gt;</code></pre>

Convex envelope of the portion closer than a planar UI surface. Edge/plane crossings
are included, so a panel passing through the volume gets the intersection
contour, not merely a subset of the solid's existing silhouette vertices.
Use projected front contours for exact nonconvex coverage. This helper
returns an uncached envelope. Camera-aware consumers use
[`crate::visibility::Relations`] with the actual clipped projection.

##### `depth_at`
<pre><code class="api-signature language-rust ignore">pub fn depth_at(&amp;self, x: f64, y: f64) -&gt; Option&lt;f64&gt;</code></pre>

Nearest surface depth under orthographic viewing, matching the rendered
triangles rather than a different analytic approximation of the solid.

##### `silhouette`
<pre><code class="api-signature language-rust ignore">pub fn silhouette(&amp;self) -&gt; Vec&lt;[f64; 2]&gt;</code></pre>

Convex envelope of the indexed surface in these x/y coordinates.
Use [ProjectedMesh::coverage_path] for a silhouette that can contain holes.

---

### `TriangleMesh`
Immutable indexed triangles in local coordinates. Visibility preserves holes,
disconnected surfaces and concavities. Built-in convex solids have a cheaper
exact coverage path.

#### Implementations
##### `projected`
<pre><code class="api-signature language-rust ignore">pub fn projected(self: &amp;Rc&lt;Self&gt;, projection: <a href="../../api/pax-runtime-api/mesh3/projection.md#meshprojection">MeshProjection</a>, viewport: Option&lt;Rect&gt;) -&gt; Rc&lt;<a href="../../api/pax-runtime-api/mesh3/projection.md#projectedmesh">ProjectedMesh</a>&gt;</code></pre>

Projects the actual mesh surface, clipping before division. Supplying a
viewport also bounds a canvas chart whose projective horizon crosses it.

##### `baked`
<pre><code class="api-signature language-rust ignore">pub fn baked(self: &amp;Rc&lt;Self&gt;) -&gt; Rc&lt;Self&gt;</code></pre>

A conventional indexed mesh with this revision's deformation applied.
CPU-only mesh consumers can also borrow the evaluated vertex slice directly.

##### `cube`
<pre><code class="api-signature language-rust ignore">pub fn cube() -&gt; Rc&lt;Self&gt;</code></pre>

Unit cube spanning -1 to +1 on every axis. Each face owns its vertices
so lighting retains sharp outward normals instead of smoothing corners.

##### `extrusion_parameters`
<pre><code class="api-signature language-rust ignore">pub fn extrusion_parameters(&amp;self) -&gt; Option&lt;&amp;[[f32; 4]; 8]&gt;</code></pre>

Packed (local Z, scale) pairs for the solid vertex shader, two stops per row.

##### `from_triangles`
<pre><code class="api-signature language-rust ignore">pub fn from_triangles(vertices: Vec&lt;<a href="../../api/pax-runtime-api/mesh3.md#meshvertex">MeshVertex</a>&gt;, indices: Vec&lt;u32&gt;) -&gt; Result&lt;Rc&lt;Self&gt;, &amp;&#39;static str&gt;</code></pre>

Creates opaque, two-sided geometry with measured local bounds. The index
sequence contains three entries per triangle. Geometric faces with zero
area contribute no pixels or hit area.

##### `indices`
<pre><code class="api-signature language-rust ignore">pub fn indices(&amp;self) -&gt; &amp;[u32]</code></pre>

Triangle indices shared by the rendered and CPU-evaluated surface.

##### `local_bounds`
<pre><code class="api-signature language-rust ignore">pub fn local_bounds(&amp;self) -&gt; [[f64; 2]; 3]</code></pre>

Indexed local positions' minimum and maximum on each axis (X, Y, Z).

##### `posed`
<pre><code class="api-signature language-rust ignore">pub fn posed(self: &amp;Rc&lt;Self&gt;, transform: [f64; 16]) -&gt; Option&lt;Rc&lt;<a href="../../api/pax-runtime-api/mesh3.md#posedmesh">PosedMesh</a>&gt;&gt;</code></pre>

Retains a finite, nonsingular affine pose. Matrices are column-major.

##### `sphere`
<pre><code class="api-signature language-rust ignore">pub fn sphere(longitudes: usize, latitudes: usize) -&gt; Rc&lt;Self&gt;</code></pre>

Unit sphere centered at the origin. Ellipsoids scale this shared topology.

##### `topology`
<pre><code class="api-signature language-rust ignore">pub fn topology(&amp;self) -&gt; &amp;Rc&lt;<a href="../../api/pax-runtime-api/mesh3.md#meshtopology">MeshTopology</a>&gt;</code></pre>

The immutable buffer identity used by the GPU across poses and profile revisions.

##### `vertices`
<pre><code class="api-signature language-rust ignore">pub fn vertices(&amp;self) -&gt; &amp;[<a href="../../api/pax-runtime-api/mesh3.md#meshvertex">MeshVertex</a>]</code></pre>

Full local-space vertex attributes for CPU mesh consumers. Each revision
materializes them at most once. Visibility queries need positions only.

## Functions
### `convex_hull`
<pre><code class="api-signature language-rust ignore">pub fn convex_hull(points: Vec&lt;[f64; 2]&gt;) -&gt; Vec&lt;[f64; 2]&gt;</code></pre>

Counterclockwise projected hull. Collinear/duplicate vertices are removed.

## Type Aliases
### `ConvexMesh`
Compatibility name for the original convex mesh API.

---

### `PosedConvexMesh`
Compatibility name for an affine mesh instance.
