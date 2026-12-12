# engine::pax_gpu_render_context
<!-- summary: API docs for pax-runtime::engine::pax_gpu_render_context. -->
<!-- tags: api, pax-runtime -->

## Structs
### `LayerCreationRequest`
Snapshot of surviving tiles supplied to a chassis factory. Return only missing surfaces;
the runtime keeps survivors ready and validates returned tiles against the current layout.

#### Properties
##### `shared_context`
Type: `Option`<`SharedGpuContext`>

Context shared by this logical layer's surviving tiles, if any.

##### `max_surface_dimension`
Type: `u32`

Adapter limit already established by the surviving tiles.

#### Implementations
##### `needs_surface`
<pre><code class="api-signature language-rust ignore">pub fn needs_surface(&amp;self, key: &amp;str, host_signature: &amp;str) -&gt; bool</code></pre>

Whether the factory must create this key and backing-surface generation.

---

### `LayerRenderer`
Retained renderer bound to one physical surface tile for a logical layer.

#### Implementations
##### `matches_surface`
<pre><code class="api-signature language-rust ignore">pub fn matches_surface(&amp;self, surface: &amp;<a href="../../../../api/internal/pax-runtime/engine/layer_surface.md#layersurfaceentry">LayerSurfaceEntry</a>) -&gt; bool</code></pre>

Whether this renderer belongs to the entry's current physical surface generation.

##### `new`
<pre><code class="api-signature language-rust ignore">pub fn new(key: String, host_signature: String, renderer: <a href="../../../../api/internal/pax-gpu/render_context.md#wgpurenderer">WgpuRenderer</a>&lt;&#39;static&gt;, origin_x: f32, origin_y: f32, logical_width: f32, logical_height: f32, surface_width: u32, surface_height: u32, dpr: [f32; 2]) -&gt; Self</code></pre>

Create a renderer wrapper with its current tile geometry.

##### `publication_revision`
<pre><code class="api-signature language-rust ignore">pub fn publication_revision(&amp;self) -&gt; u64</code></pre>

Submission revision for native offscreen publication. Zero means the
backing has not completed replay for its current origin and dimensions.
Nonzero revisions increase across retargets; they are never reused.

##### `renderer_mut`
<pre><code class="api-signature language-rust ignore">pub fn renderer_mut(&amp;mut self) -&gt; &amp;mut <a href="../../../../api/internal/pax-gpu/render_context.md#wgpurenderer">WgpuRenderer</a>&lt;&#39;static&gt;</code></pre>

Access the underlying retained `pax-gpu` renderer.

##### `sync_layout_metadata`
<pre><code class="api-signature language-rust ignore">pub fn sync_layout_metadata(&amp;mut self, surface: &amp;<a href="../../../../api/internal/pax-runtime/engine/layer_surface.md#layersurfaceentry">LayerSurfaceEntry</a>)</code></pre>

Update the retained layout metadata after the owner has already applied matching backend
surface/view transforms.

---

### `LayerTarget`
Current renderer set for one logical layer.

#### Implementations
##### `new`
<pre><code class="api-signature language-rust ignore">pub fn new(renderers: Vec&lt;<a href="../../../../api/internal/pax-runtime/engine/pax_gpu_render_context.md#layerrenderer">LayerRenderer</a>&gt;, active: bool) -&gt; Self</code></pre>

Create a layer target from physical surface renderers.

##### `renderers_mut`
<pre><code class="api-signature language-rust ignore">pub fn renderers_mut(&amp;mut self) -&gt; &amp;mut [<a href="../../../../api/internal/pax-runtime/engine/pax_gpu_render_context.md#layerrenderer">LayerRenderer</a>]</code></pre>

Mutable access to each physical renderer backing this logical layer.

##### `with_incremental_initialization`
<pre><code class="api-signature language-rust ignore">pub fn with_incremental_initialization(self) -&gt; Self</code></pre>

Publish valid partial surface batches and requeue missing surfaces.
Web uses this to reconsider global priority between GPU creations.
The default remains whole-layer initialization for native chassis.

---

### `PaxGpuRenderer`
Runtime `RenderContext` implementation backed by `pax-gpu`/wgpu.

#### Implementations
##### `new`
<pre><code class="api-signature language-rust ignore">pub fn new(layer_factory: impl Fn(usize, <a href="../../../../api/internal/pax-runtime/engine/pax_gpu_render_context.md#layercreationrequest">LayerCreationRequest</a>) -&gt; Pin&lt;Box&lt;dyn Future&gt;&gt; + &#39;static) -&gt; Self</code></pre>

Create a renderer that lazily asks the chassis for layer backends.

##### `visit_ready_surfaces`
<pre><code class="api-signature language-rust ignore">pub fn visit_ready_surfaces(&amp;self, visit: impl FnMut(usize, &amp;str, &amp;str, u64, &amp;<a href="../../../../api/internal/pax-gpu/render_context.md#wgpurenderer">WgpuRenderer</a>&lt;&#39;static&gt;))</code></pre>

Visits initialized physical surfaces for native export after rendering.

Call on the UI owner between render operations. The callback must not
reenter this renderer. Mutable output textures must be copied on the
same device queue before the next render; a handle is not a snapshot.
A zero revision means replay for the current tile geometry is pending;
the host must not commit that geometry using the previous output.

##### `with_borrowed_surface_scratch_policy`
<pre><code class="api-signature language-rust ignore">pub fn with_borrowed_surface_scratch_policy(self, policy: impl Fn(usize, &amp;str) -&gt; Option&lt;bool&gt; + &#39;static) -&gt; Self</code></pre>

Supplies the current optional-residency decision for a physical tile's layer and cell.
Return `Some(true)` when the backing borrows beyond its ordinary allowance.
A pending host observation returns `None` and preserves the previous decision.

##### `with_early_scratch_release`
<pre><code class="api-signature language-rust ignore">pub fn with_early_scratch_release(self, eligible: fn()) -&gt; Self</code></pre>

Allow a host to reclaim idle working textures once per eligible tile
before the normal two-second threshold. The predicate sees the physical
host signature. This requires a soft attachment budget.

##### `with_idle_surface_scratch_budget`
<pre><code class="api-signature language-rust ignore">pub fn with_idle_surface_scratch_budget(self, bytes: Option&lt;u64&gt;) -&gt; Self</code></pre>

Set a soft byte budget for primary tile attachments. Recently presented
tiles can exceed it. Quiescent tiles keep their displayed pixels and
retained drawings when the renderer releases their private attachments.

##### `with_layer_initialization_priority`
<pre><code class="api-signature language-rust ignore">pub fn with_layer_initialization_priority(self, priority: impl Fn(usize) -&gt; i32 + &#39;static) -&gt; Self</code></pre>

Prioritize queued layer creation using current chassis presentation state.
Lower values start first; equal values retain FIFO order. This does not
preempt in-flight work or increase the initialization concurrency limit.
Return `i32::MAX` while a host has no installed targets; it remains queued
without occupying an initialization slot until a later layout refresh.

##### `with_surface_content_preparation`
<pre><code class="api-signature language-rust ignore">pub fn with_surface_content_preparation(self) -&gt; Self</code></pre>

Opt into bounded cold drawing preparation. The chassis must drive
`PaxEngine::present_settled_surfaces` after ordinary scene updates settle.
Native chassis retain ordinary first drawing unless they opt in explicitly.

## Enums
### `RenderLayerState`
Lifecycle state for a lazily-created render layer.

#### Variants
##### `Pending`
##### `Failed`
##### `Ready`(([`LayerTarget`](../../../../api/internal/pax-runtime/engine/pax_gpu_render_context.md#layertarget), `Pin`<`Box`<`dyn` `Fn`() -> [`LayerSurfaceLayout`](../../../../api/internal/pax-runtime/engine/layer_surface.md#layersurfacelayout)>>))
## Functions
### `convert_kurbo_to_lyon_path`
<pre><code class="api-signature language-rust ignore">pub fn convert_kurbo_to_lyon_path(kurbo_path: &amp;BezPath) -&gt; <a href="../../../../api/pax-std/drawing/path.md#path">Path</a></code></pre>

Convert a kurbo path emitted by primitives into a lyon path consumed by `pax-gpu`.

---

### `to_pax_gpu_color`
<pre><code class="api-signature language-rust ignore">pub fn to_pax_gpu_color(color: &amp;<a href="../../../../api/pax-runtime-api/color.md#color">Color</a>) -&gt; <a href="../../../../api/pax-runtime-api/color.md#color">Color</a></code></pre>

Convert a runtime API color into the `pax-gpu` render-context color.
