# render_context
<!-- summary: API docs for pax-gpu::render_context. -->
<!-- tags: api, pax-gpu -->

## Structs
### `AlphaMaskPaint`
Vector paint used to construct a surface-local alpha mask.

#### Properties
##### `path`
Type: [`Path`](../../../api/pax-std/drawing/path.md#path)

##### `transform`
Type: [`Transform2D`](../../../api/pax-runtime-api/transform.md#transform2d)

##### `fill`
Type: [`Fill`](../../../api/pax-runtime-api/drawing.md#fill)

##### `opacity`
Type: `f32`

##### `composition`
Type: `Option`<(`u32`, `f32`)>

---

### `Color`
Linear RGBA color used by the low-level renderer.

#### Implementations
##### `hlca`
<pre><code class="api-signature language-rust ignore">pub fn hlca(h: f32, l: f32, c: f32, a: f32) -&gt; Self</code></pre>

Construct a color from HLC/Lab-style components plus alpha.

##### `hsva`
<pre><code class="api-signature language-rust ignore">pub fn hsva(h: f32, s: f32, v: f32, a: f32) -&gt; Self</code></pre>

Construct a color from HSV plus alpha, with hue normalized to 0.0-1.0.

##### `rgba`
<pre><code class="api-signature language-rust ignore">pub fn rgba(r: f32, g: f32, b: f32, a: f32) -&gt; Self</code></pre>

Construct a color from linear RGBA channels in the range 0.0-1.0.

---

### `DrawRange`
Normalized visible range for a stroked vector path.

#### Properties
##### `start`
Type: `f32`

##### `end`
Type: `f32`

##### `enabled`
Type: `bool`

---

### `GradientStop`
One color stop in a GPU gradient fill.

#### Properties
##### `color`
Type: [`Color`](../../../api/pax-runtime-api/color.md#color)

##### `stop`
Type: `f32`

---

### `Material`
Light-reactive material coefficients for a tessellated vector path.
Defaults to unlit; use an explicit material to opt into scene lighting.

#### Properties
##### `frosted`
Type: `f32`

Strength of the grain-modulated broad sheen, clamped to 0–1.

##### `coefficients`
Type: [`f32`; 4]

##### `emissive`
Type: [`f32`; 4]

##### `unlit`
Type: `bool`

#### Implementations
##### `with_frosted`
<pre><code class="api-signature language-rust ignore">pub fn with_frosted(self, strength: f32) -&gt; Self</code></pre>

Adds a frosted sheen without changing the underlying paint alpha.

---

### `ResourceChurnStats`
Resource churn counters for renderer profiling.
Effect counters are available with the opt-in `shaders` Cargo feature.

#### Properties
##### `effect_source_renders`
Type: `u64`

##### `effect_source_cache_hits`
Type: `u64`

##### `effect_pipeline_compilations`
Type: `u64`

##### `effect_texture_allocations`
Type: `u64`

##### `effect_texture_bytes`
Type: `u64`

##### `effect_cache_hits`
Type: `u64`

##### `effect_passes`
Type: `u64`

##### `effect_pixels`
Type: `u64`

##### `mesh_texture_allocations`
Type: `u64`

##### `mesh_texture_bytes`
Type: `u64`

Bytes allocated for mesh textures during this sample (not current residency).

##### `mesh_coefficient_upload_bytes`
Type: `u64`

##### `mesh_raster_passes`
Type: `u64`

##### `mesh_cache_hits`
Type: `u64`

##### `mesh_topology_allocations`
Type: `u64`

##### `solid_geometry_upload_bytes`
Type: `u64`

##### `solid_uniform_updates`
Type: `u64`

##### `opaque_depth_draws`
Type: `u64`

Opaque planar draws resolved by hardware depth instead of CPU fragments.

##### `opaque_depth_upload_bytes`
Type: `u64`

Bytes uploaded for retained planar depth equations (16 per changed draw).

##### `solid_clip_preparations`
Type: `u64`

Solid/plane stencil plans rebuilt after geometric dependency changes.

##### `solid_clip_reuses`
Type: `u64`

Solid/plane stencils reused without contour conversion or tessellation.

##### `spatial_fade_renders`
Type: `u64`

Exact presence/absence views rendered for spatial group fades.

##### `spatial_fade_cache_hits`
Type: `u64`

##### `spatial_fade_overflows`
Type: `u64`

Components exceeding the exact spatial fade state budget.

##### `flushes`
Type: `u64`

##### `opacity_group_renders`
Type: `u64`

##### `opacity_group_cache_hits`
Type: `u64`

##### `alpha_source_renders`
Type: `u64`

##### `alpha_source_cache_hits`
Type: `u64`

##### `retained_scene_resets`
Type: `u64`

##### `vector_batch_flushes`
Type: `u64`

##### `vector_buffer_rebuilds`
Type: `u64`

##### `vector_geometry_rebuilds`
Type: `u64`

##### `vector_geometry_cache_hits`
Type: `u64`

##### `vector_geometry_cache_misses`
Type: `u64`

##### `vector_geometry_cache_evictions`
Type: `u64`

##### `vector_geometry_cache_bytes`
Type: `u64`

##### `tessellated_vertices`
Type: `u64`

##### `tessellated_indices`
Type: `u64`

##### `cached_vertices_reused`
Type: `u64`

##### `cached_indices_reused`
Type: `u64`

##### `vector_resource_creates`
Type: `u64`

##### `vector_resource_updates`
Type: `u64`

##### `vector_resource_recreates`
Type: `u64`

##### `vector_resource_create_bytes`
Type: `u64`

##### `vector_resource_update_bytes`
Type: `u64`

##### `vector_resource_cache_hits`
Type: `u64`

##### `vector_resource_cache_misses`
Type: `u64`

##### `vector_resource_cache_evictions`
Type: `u64`

##### `vector_resource_cache_bytes`
Type: `u64`

##### `texture_creates`
Type: `u64`

##### `image_draw_creates`
Type: `u64`

##### `texture_upload_bytes`
Type: `u64`

##### `texture_cache_hits`
Type: `u64`

Tile-local bindings created using an already resident sibling image texture.

##### `retained_nodes_considered`
Type: `u64`

##### `retained_nodes_visible`
Type: `u64`

##### `retained_draw_batches`
Type: `u64`

##### `retained_draws`
Type: `u64`

##### `spatial_fragments`
Type: `u64`

Surface fragments painted by spatial composition in this sample.

##### `spatial_clip_fragments`
Type: `u64`

Fragments requiring an additional stencil clip after a plane split.

##### `spatial_paint_passes`
Type: `u64`

Color passes used by the spatial fragment painter, including screenshot mirrors.
Excludes frame clears, separate stencil syncs, and the group-opacity region path.

##### `retained_vector_draws`
Type: `u64`

##### `retained_image_draws`
Type: `u64`

---

### `SceneLight`
A resolved scene light for the low-level renderer.

#### Properties
##### `shape`
Type: [`LightShape`](../../../api/pax-runtime-api/drawing.md#lightshape)

##### `position`
Type: [`f32`; 3]

##### `half_extent`
Type: [`f32`; 3]

Vector from a strip's center to one endpoint; ignored for other shapes.

##### `direction`
Type: [`f32`; 3]

##### `color`
Type: [`Color`](../../../api/pax-runtime-api/color.md#color)

##### `intensity`
Type: `f32`

##### `radius`
Type: `f32`

---

### `SceneLighting`
Resolved lighting state for one retained vector scene.

#### Properties
##### `surface_to_world`
Type: [`f32`; 6]

Logical canvas-content to unscrolled world coordinates, in affine coefficient order.
The renderer compensates its physical tile's base transform internally.

##### `view`
Type: [`f32`; 4]

World eye position (w=1), or direction toward the viewer (w=0).

##### `active`
Type: `bool`

##### `ambient_is_authored`
Type: `bool`

##### `ambient_color`
Type: [`Color`](../../../api/pax-runtime-api/color.md#color)

##### `ambient_intensity`
Type: `f32`

##### `lights`
Type: `Vec`<[`SceneLight`](../../../api/pax-runtime-api/drawing.md#scenelight)>

---

### `Stroke`
Stroke style for a tessellated vector path.

#### Properties
##### `fill`
Type: [`Fill`](../../../api/pax-runtime-api/drawing.md#fill)

##### `weight`
Type: `f32`

##### `cap`
Type: [`StrokeCap`](../../../api/pax-runtime-api/drawing.md#strokecap)

##### `join`
Type: [`StrokeJoin`](../../../api/pax-runtime-api/drawing.md#strokejoin)

---

### `VectorCacheMemorySnapshot`
Point-in-time cache accounting for explicit renderer diagnostics.

Bytes use each cache's existing budget charge, not process RSS or driver residency.
Resource ownership describes Rust `Rc` owners outside the cache; it does not count
references retained internally by wgpu or in-flight GPU work. Sibling surface tiles
share these caches, so snapshots with the same cache identity must not be summed.

#### Properties
##### `geometry_cache_id`
Type: `usize`

Opaque identities valid only during this process and these caches' lifetimes.

##### `resource_cache_id`
Type: `usize`

##### `geometry_entries`
Type: `usize`

##### `geometry_bytes`
Type: `usize`

##### `geometry_max_bytes`
Type: `usize`

##### `resource_entries`
Type: `usize`

##### `resource_bytes`
Type: `usize`

##### `resource_max_bytes`
Type: `usize`

Eviction can exceed this target while entries have external Rust owners.

##### `resource_cache_only_entries`
Type: `usize`

##### `resource_cache_only_bytes`
Type: `usize`

##### `resource_externally_held_entries`
Type: `usize`

##### `resource_externally_held_bytes`
Type: `usize`

---

### `WgpuRenderer`
Retained scene renderer that records Pax vector/image commands and flushes them through wgpu.

Transform and clip identities remain stable until their owning node releases them.
GPU uniform pages grow with scene demand; the 160-entry page size is not a scene
limit. Moving or fading retained geometry updates transform pages without
retessellating or uploading vertex/index buffers.

#### Implementations
##### `begin_projected_shader_effect`
<pre><code class="api-signature language-rust ignore">pub fn begin_projected_shader_effect(&amp;mut self, id: u32, z: i32, effect: &amp;<a href="../../../api/pax-runtime-api/shader_effect.md#shadereffect">ShaderEffect</a>, projection: <a href="../../../api/pax-runtime-api/math/projection.md#projectedplane">ProjectedPlane</a>, size: (f64, f64), scopes: &amp;[<a href="../../../api/pax-runtime-api/rendering.md#opacityscope">OpacityScope</a>], children: &amp;[u32]) -&gt; bool</code></pre>

Starts an effect whose local sampling coordinates follow a camera projection.

##### `begin_shader_effect`
<pre><code class="api-signature language-rust ignore">pub fn begin_shader_effect(&amp;mut self, id: u32, z: i32, effect: &amp;<a href="../../../api/pax-runtime-api/shader_effect.md#shadereffect">ShaderEffect</a>, transform: <a href="../../../api/pax-runtime-api/transform.md#transform2d">Transform2D</a>, size: (f64, f64), scopes: &amp;[<a href="../../../api/pax-runtime-api/rendering.md#opacityscope">OpacityScope</a>], children: &amp;[u32]) -&gt; bool</code></pre>

Start a GPU-only filter boundary. A true return requests an initial source replay.
Use an empty child list for a backdrop sampling the preceding canvas draws.
Available with the opt-in `shaders` Cargo feature.

##### `end_shader_effect`
<pre><code class="api-signature language-rust ignore">pub fn end_shader_effect(&amp;mut self)</code></pre>

Finish the GPU-only filter boundary. Requires the `shaders` Cargo feature.

##### `draw_convex_mesh`
<pre><code class="api-signature language-rust ignore">pub fn draw_convex_mesh(&amp;mut self, draw: &amp;<a href="../../../api/pax-runtime-api/mesh3.md#opaquemeshdraw">OpaqueMeshDraw</a>, color: <a href="../../../api/pax-runtime-api/color.md#color">Color</a>, material: <a href="../../../api/pax-runtime-api/drawing.md#material">Material</a>)</code></pre>

Retains immutable topology; pose/material changes update only uniforms.

##### `set_node_coverage_context`
<pre><code class="api-signature language-rust ignore">pub fn set_node_coverage_context(&amp;mut self, id: u32, context: <a href="../../../api/pax-runtime-api/visibility.md#coveragecontext">CoverageContext</a>)</code></pre>

Connects retained GPU paint to the same bounded coverage owner as native masks.

##### `begin_alpha_source`
<pre><code class="api-signature language-rust ignore">pub fn begin_alpha_source(&amp;mut self, mapping: <a href="../../../api/pax-runtime-api/transform.md#transform2d">Transform2D</a>, feather: f32)</code></pre>

Records a detached source in the current mask owner's surface coordinates. Source clips and
opacity are independent of the consuming content; its enclosing mask is applied afterward.
Detached alpha captures that reference the same retained drawing ID share
its current geometry and paint. Use distinct IDs for independent drawings.

##### `end_alpha_source`
<pre><code class="api-signature language-rust ignore">pub fn end_alpha_source(&amp;mut self)</code></pre>

Restores the consumer and installs a reference to the source's retained alpha texture.

##### `set_node_depth_plane`
<pre><code class="api-signature language-rust ignore">pub fn set_node_depth_plane(&amp;mut self, node_id: u32, plane: Option&lt;<a href="../../../api/pax-runtime-api/rendering.md#depthplane">DepthPlane</a>&gt;)</code></pre>

Updates an orthographic plane independently of retained paint resources.

##### `begin_node`
<pre><code class="api-signature language-rust ignore">pub fn begin_node(&amp;mut self, node_id: u32, z_index: i32, light_mask: u32) -&gt; bool</code></pre>

Begins recording a retained drawing. Editing a detached drawing outside its
capture updates it in place. Remove the ID before reusing it for ordinary paint.

##### `clip_alpha`
<pre><code class="api-signature language-rust ignore">pub fn clip_alpha(&amp;mut self, paints: Vec&lt;<a href="../../../api/pax-runtime-api/rendering.md#alphamaskpaint">AlphaMaskPaint</a>&gt;, feather: f32)</code></pre>

Installs a painted alpha mask in the current save/restore scope.

##### `collect_retained_nodes`
<pre><code class="api-signature language-rust ignore">pub fn collect_retained_nodes(&amp;self, moved: &amp;HashSet&lt;u32&gt;, previous: &amp;mut HashSet&lt;u32&gt;)</code></pre>

Collect moved nodes whose previous drawing still belongs to this physical surface.

##### `current_transform`
<pre><code class="api-signature language-rust ignore">pub fn current_transform(&amp;self) -&gt; <a href="../../../api/pax-runtime-api/transform.md#transform2d">Transform2D</a></code></pre>

Current transform at the top of the render-state stack.

##### `draw_image`
<pre><code class="api-signature language-rust ignore">pub fn draw_image(&amp;mut self, image_key: &amp;str, image_version: u64, image: &amp;<a href="../../../api/pax-std/media/image.md#image">Image</a>, rect: <a href="../../../api/internal/pax-gpu/index.md#box2d">Box2D</a>)</code></pre>

Image identity and version must identify the same pixels across renderers sharing a GPU
context. Change the version when replacing image content.

##### `draw_image_with_opacity`
<pre><code class="api-signature language-rust ignore">pub fn draw_image_with_opacity(&amp;mut self, image_key: &amp;str, image_version: u64, image: &amp;<a href="../../../api/pax-std/media/image.md#image">Image</a>, rect: <a href="../../../api/internal/pax-gpu/index.md#box2d">Box2D</a>, opacity: f32)</code></pre>

Multiplies source pixel alpha by `opacity` without reuploading the texture.
Sibling tiles share resident image pixels, but keep their own draw bindings.
Identity/version follows the same contract as [`Self::draw_image`].

##### `draw_local_paint`
<pre><code class="api-signature language-rust ignore">pub fn draw_local_paint(&amp;mut self, revision: u64, opacity: f64, draw: impl FnOnce(&amp;mut Self))</code></pre>

Replay a node-local fill/stroke program under the current placement.
The caller owns the revision and must change it when any local command
changes. The callback must emit a solid-color fill or stroke at the
existing transform, projection and clip, without changing renderer state.

##### `fill_path`
<pre><code class="api-signature language-rust ignore">pub fn fill_path(&amp;mut self, path: <a href="../../../api/pax-std/drawing/path.md#path">Path</a>, fill: <a href="../../../api/pax-runtime-api/drawing.md#fill">Fill</a>)</code></pre>

Queue a filled vector path into the current retained node.

##### `fill_path_with_material_and_opacity`
<pre><code class="api-signature language-rust ignore">pub fn fill_path_with_material_and_opacity(&amp;mut self, path: <a href="../../../api/pax-std/drawing/path.md#path">Path</a>, fill: <a href="../../../api/pax-runtime-api/drawing.md#fill">Fill</a>, material: <a href="../../../api/pax-runtime-api/drawing.md#material">Material</a>, opacity: f32)</code></pre>

Queue a filled vector path with material response and an extra opacity multiplier.

##### `fill_path_with_material_and_opacity_and_smoothing`
<pre><code class="api-signature language-rust ignore">pub fn fill_path_with_material_and_opacity_and_smoothing(&amp;mut self, path: <a href="../../../api/pax-std/drawing/path.md#path">Path</a>, fill: <a href="../../../api/pax-runtime-api/drawing.md#fill">Fill</a>, material: <a href="../../../api/pax-runtime-api/drawing.md#material">Material</a>, opacity: f32, smoothing: <a href="../../../api/pax-runtime-api/drawing.md#pathsmoothing">PathSmoothing</a>)</code></pre>

Queue a filled vector path with material response, opacity, and optional smoothing.

##### `fill_path_with_opacity`
<pre><code class="api-signature language-rust ignore">pub fn fill_path_with_opacity(&amp;mut self, path: <a href="../../../api/pax-std/drawing/path.md#path">Path</a>, fill: <a href="../../../api/pax-runtime-api/drawing.md#fill">Fill</a>, opacity: f32)</code></pre>

Queue a filled vector path with an extra opacity multiplier.

##### `needs_screenshot_submission`
<pre><code class="api-signature language-rust ignore">pub fn needs_screenshot_submission(&amp;self) -&gt; bool</code></pre>

True until the next GPU submission records a requested screenshot.

##### `new`
<pre><code class="api-signature language-rust ignore">pub fn new(render_backend: <a href="../../../api/internal/pax-gpu/render_backend.md#renderbackend">RenderBackend</a>&lt;&#39;w&gt;) -&gt; Self</code></pre>

Create a retained renderer around a low-level `RenderBackend`.

##### `output_revision`
<pre><code class="api-signature language-rust ignore">pub fn output_revision(&amp;self) -&gt; u64</code></pre>

Revision of the last submitted root output, including an offscreen texture.
A flush that reuses the retained output preserves its revision.

##### `output_texture`
<pre><code class="api-signature language-rust ignore">pub fn output_texture(&amp;self) -&gt; Option&lt;Texture&gt;</code></pre>

Returns the current offscreen output, when using `RenderBackend::to_texture`.

Call after `flush`, then submit a copy on the shared device's queue before
drawing the next frame. This is a mutable retained target, not an immutable
compositor lease. A resize replaces the texture without invalidating old
handles retained by queued copies.

##### `paint_transform`
<pre><code class="api-signature language-rust ignore">pub fn paint_transform(&amp;self) -&gt; <a href="../../../api/pax-runtime-api/transform.md#transform2d">Transform2D</a></code></pre>

Paint coordinates remain local under perspective; the shader interpolates
them with the same homogeneous w as the surface.

##### `project`
<pre><code class="api-signature language-rust ignore">pub fn project(&amp;mut self, plane: <a href="../../../api/pax-runtime-api/math/projection.md#projectedplane">ProjectedPlane</a>)</code></pre>

Applies homogeneous geometry after the current affine tile/capture mapping.

##### `remove_node`
<pre><code class="api-signature language-rust ignore">pub fn remove_node(&amp;mut self, node_id: u32) -&gt; bool</code></pre>

Removes the drawing and every detached capture's reference to this ID.

##### `reset_drawing_state`
<pre><code class="api-signature language-rust ignore">pub fn reset_drawing_state(&amp;mut self)</code></pre>

Return to the surface's base transform between independent logical drawing programs.
Retained nodes, resources, and the tile's pixels remain intact.

##### `reset_retained_scene`
<pre><code class="api-signature language-rust ignore">pub fn reset_retained_scene(&amp;mut self)</code></pre>

Drop retained scene state for a surface that has been rebound to a new tile origin.

##### `set_node_lighting_surface`
<pre><code class="api-signature language-rust ignore">pub fn set_node_lighting_surface(&amp;mut self, node_id: u32, surface: Option&lt;<a href="../../../api/pax-runtime-api/rendering.md#lightingsurface">LightingSurface</a>&gt;)</code></pre>

Set the current draw's unprojected frame without changing retained path geometry.

##### `set_node_opacity_scopes`
<pre><code class="api-signature language-rust ignore">pub fn set_node_opacity_scopes(&amp;mut self, node_id: u32, scopes: &amp;[<a href="../../../api/pax-runtime-api/rendering.md#opacityscope">OpacityScope</a>])</code></pre>

Updates group presentation without changing a node's paint or image resources.

##### `set_render_work_observer`
<pre><code class="api-signature language-rust ignore">pub fn set_render_work_observer(&amp;mut self, observer: Option&lt;<a href="../../../api/pax-runtime-api/rendering.md#renderworkobserver">RenderWorkObserver</a>&gt;)</code></pre>

Observe work only during an explicit diagnostic window. Installing or
removing a sink does not invalidate retained contents.

##### `set_scene_lighting`
<pre><code class="api-signature language-rust ignore">pub fn set_scene_lighting(&amp;mut self, lighting: <a href="../../../api/pax-runtime-api/drawing.md#scenelighting">SceneLighting</a>) -&gt; bool</code></pre>

Upload changed surface-local lighting, returning whether retained pixels need redraw.
Only lights used by this surface's lit vector draws invalidate its contents.
Repeating the same value does not upload a uniform or dirty the scene.
Each new renderer receives its own initial upload, even for default lighting.

##### `set_surface_transform`
<pre><code class="api-signature language-rust ignore">pub fn set_surface_transform(&amp;mut self, transform: <a href="../../../api/pax-runtime-api/transform.md#transform2d">Transform2D</a>)</code></pre>

Set the base transform for the physical surface tile being rendered.

##### `share_vector_caches_from`
<pre><code class="api-signature language-rust ignore">pub fn share_vector_caches_from(&amp;mut self, other: &amp;Self)</code></pre>

Share vector resource caches with another renderer for the same logical layer.

##### `shared_gpu_context`
<pre><code class="api-signature language-rust ignore">pub fn shared_gpu_context(&amp;self) -&gt; SharedGpuContext</code></pre>

Reuse this logical layer's GPU context when creating another physical tile.
The returned handle keeps the device and pipelines alive, not this tile's surface or scene.

##### `stroke_path`
<pre><code class="api-signature language-rust ignore">pub fn stroke_path(&amp;mut self, path: <a href="../../../api/pax-std/drawing/path.md#path">Path</a>, stroke: <a href="../../../api/pax-runtime-api/drawing.md#stroke">Stroke</a>)</code></pre>

Queue a stroked vector path into the current retained node.

##### `stroke_path_with_draw_range_and_material_and_opacity`
<pre><code class="api-signature language-rust ignore">pub fn stroke_path_with_draw_range_and_material_and_opacity(&amp;mut self, path: <a href="../../../api/pax-std/drawing/path.md#path">Path</a>, stroke: <a href="../../../api/pax-runtime-api/drawing.md#stroke">Stroke</a>, material: <a href="../../../api/pax-runtime-api/drawing.md#material">Material</a>, opacity: f32, draw_range: <a href="../../../api/internal/pax-gpu/render_context.md#drawrange">DrawRange</a>)</code></pre>

Queue a draw-ranged stroked vector path with material response and an extra opacity multiplier.

##### `stroke_path_with_draw_range_and_material_and_opacity_and_smoothing`
<pre><code class="api-signature language-rust ignore">pub fn stroke_path_with_draw_range_and_material_and_opacity_and_smoothing(&amp;mut self, path: <a href="../../../api/pax-std/drawing/path.md#path">Path</a>, stroke: <a href="../../../api/pax-runtime-api/drawing.md#stroke">Stroke</a>, material: <a href="../../../api/pax-runtime-api/drawing.md#material">Material</a>, opacity: f32, draw_range: <a href="../../../api/internal/pax-gpu/render_context.md#drawrange">DrawRange</a>, smoothing: <a href="../../../api/pax-runtime-api/drawing.md#pathsmoothing">PathSmoothing</a>)</code></pre>

Queue a draw-ranged stroked vector path with material response, opacity, and optional smoothing.

##### `stroke_path_with_material_and_opacity`
<pre><code class="api-signature language-rust ignore">pub fn stroke_path_with_material_and_opacity(&amp;mut self, path: <a href="../../../api/pax-std/drawing/path.md#path">Path</a>, stroke: <a href="../../../api/pax-runtime-api/drawing.md#stroke">Stroke</a>, material: <a href="../../../api/pax-runtime-api/drawing.md#material">Material</a>, opacity: f32)</code></pre>

Queue a stroked vector path with material response and an extra opacity multiplier.

##### `stroke_path_with_material_and_opacity_and_smoothing`
<pre><code class="api-signature language-rust ignore">pub fn stroke_path_with_material_and_opacity_and_smoothing(&amp;mut self, path: <a href="../../../api/pax-std/drawing/path.md#path">Path</a>, stroke: <a href="../../../api/pax-runtime-api/drawing.md#stroke">Stroke</a>, material: <a href="../../../api/pax-runtime-api/drawing.md#material">Material</a>, opacity: f32, smoothing: <a href="../../../api/pax-runtime-api/drawing.md#pathsmoothing">PathSmoothing</a>)</code></pre>

Queue a stroked vector path with material response, opacity, and optional smoothing.

##### `stroke_path_with_opacity`
<pre><code class="api-signature language-rust ignore">pub fn stroke_path_with_opacity(&amp;mut self, path: <a href="../../../api/pax-std/drawing/path.md#path">Path</a>, stroke: <a href="../../../api/pax-runtime-api/drawing.md#stroke">Stroke</a>, opacity: f32)</code></pre>

Queue a stroked vector path with an extra opacity multiplier.

##### `submit_command_buffers`
<pre><code class="api-signature language-rust ignore">pub fn submit_command_buffers(&amp;self, command_buffers: CommandBatch)</code></pre>

Submit a batch from this GPU context, then release its retired attachments.

##### `surface_scratch_bytes`
<pre><code class="api-signature language-rust ignore">pub fn surface_scratch_bytes(&amp;self) -&gt; u64</code></pre>

Nominal bytes in this tile's primary color samples and depth/stencil attachment.
Tiles sharing an attachment divide its bytes equally for residency estimates.
A displayed image and retained scene can survive release of these attachments.

##### `surface_size`
<pre><code class="api-signature language-rust ignore">pub fn surface_size(&amp;self) -&gt; (u32, u32)</code></pre>

Current physical backing dimensions after device-limit clamping.
Unlike [`Self::size`], this does not change with the logical viewport or DPR uniforms.

##### `take_pending_command_buffers`
<pre><code class="api-signature language-rust ignore">pub fn take_pending_command_buffers(&amp;mut self) -&gt; CommandBatch</code></pre>

Detach encoded work together with the attachment leases needed to submit it.

##### `take_resource_churn_stats`
<pre><code class="api-signature language-rust ignore">pub fn take_resource_churn_stats(&amp;mut self) -&gt; <a href="../../../api/internal/pax-gpu/render_context.md#resourcechurnstats">ResourceChurnStats</a></code></pre>

Return and reset accumulated resource churn counters.

##### `trace_image_pending`
<pre><code class="api-signature language-rust ignore">pub fn trace_image_pending(&amp;mut self, node: u32, path: &amp;str)</code></pre>

Report a missing CPU image dependency to opt-in backend diagnostics.

##### `try_release_surface_scratch`
<pre><code class="api-signature language-rust ignore">pub fn try_release_surface_scratch(&amp;mut self) -&gt; <a href="../../../api/internal/pax-gpu/render_backend.md#surfacescratchrelease">SurfaceScratchRelease</a></code></pre>

Release a quiescent tile's primary color samples and depth/stencil storage.

Its resolved output, retained drawings and shared resources remain available.
A clean flush keeps the previous front. A changed scene, screenshot or resize
replays the tile from a clear before publishing fresh pixels.

##### `update_node_orders`
<pre><code class="api-signature language-rust ignore">pub fn update_node_orders(&amp;mut self, orders: &amp;[(u32, i32)]) -&gt; bool</code></pre>

Apply a complete order batch without replacing retained geometry or images.
Returns whether the relative order of retained draws actually changed.

##### `vector_cache_memory_snapshot`
<pre><code class="api-signature language-rust ignore">pub fn vector_cache_memory_snapshot(&amp;self) -&gt; <a href="../../../api/internal/pax-gpu/render_context.md#vectorcachememorysnapshot">VectorCacheMemorySnapshot</a></code></pre>

Inspect current cache charges and Rust ownership without changing LRU order.

This explicitly requested snapshot scans resource entries without allocating or
cloning their owners. Normal rendering does not call it; opt-in native memory
diagnostics call it only at their reporting cadence. It is not GPU residency.

## Enums
### `Fill`
Fill style for a tessellated vector path.

#### Variants
##### `Mesh` `{` `rows`: `Vec`<`Vec`<([`f32`; 2], [`Color`](../../../api/internal/pax-gpu/render_context.md#color))>>, `pos`: [`Point2D`](../../../api/internal/pax-gpu/index.md#point2d), `main_axis`: [`Vector2D`](../../../api/internal/pax-gpu/index.md#vector2d), `off_axis`: [`Vector2D`](../../../api/internal/pax-gpu/index.md#vector2d) `}`
Row-connected mesh in normalized paint coordinates. The axes map that domain to scene
coordinates; row order fixes connectivity independently of each anchor's x/y position.

##### `Blend`(`Vec`<([`Fill`](../../../api/internal/pax-gpu/render_context.md#fill), `f32`)>)
Weighted premultiplied paint mixture, sampled before compositing.

##### `Solid`([`Color`](../../../api/internal/pax-gpu/render_context.md#color))
##### `Gradient` `{` `gradient_type`: [`GradientType`](../../../api/internal/pax-gpu/render_context.md#gradienttype), `pos`: [`Point2D`](../../../api/internal/pax-gpu/index.md#point2d), `main_axis`: [`Vector2D`](../../../api/internal/pax-gpu/index.md#vector2d), `off_axis`: [`Vector2D`](../../../api/internal/pax-gpu/index.md#vector2d), `stops`: `Vec`<[`GradientStop`](../../../api/internal/pax-gpu/render_context.md#gradientstop)> `}`
---

### `GradientType`
Shape of a GPU gradient fill.

#### Variants
##### `Linear`
##### `Radial` `{` `focal_point`: [`Point2D`](../../../api/internal/pax-gpu/index.md#point2d) `}`
Unit outer circle centered at `pos`, mapped by `main_axis`/`off_axis`.
Stops are normalized (0..1); the focal point is in that unit circle's space.

---

### `LightShape`
Shape of a scene light.

#### Variants
##### `Point`
##### `Directional`
##### `Strip`
---

### `StrokeCap`
Stroke end-cap style.

#### Variants
##### `Butt`
##### `Round`
##### `Square`
---

### `StrokeJoin`
Stroke join style.

#### Variants
##### `Miter`
##### `Round`
##### `Bevel`
