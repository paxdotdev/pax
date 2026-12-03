# properties
<!-- summary: API docs for pax-runtime::properties. -->
<!-- tags: api, pax-runtime -->

## Structs
### `ExpandedNodeIdentifier`
Stable runtime identifier assigned to an expanded node.

#### Properties
##### `0`
Type: `u32`

#### Implementations
##### `to_u32`
<pre><code class="api-signature language-rust ignore">pub fn to_u32(&amp;self) -&gt; u32</code></pre>

Convert to the integer id passed across chassis message boundaries.

---

### `ExpressionContext`
Data structure used for dynamic injection of values
into Expressions, maintaining a pointer e.g. to the current
stack frame to enable evaluation of properties & dependencies

#### Properties
##### `stack_frame`
Type: `Rc`<[`RuntimePropertiesStackFrame`](../../../api/internal/pax-runtime/properties.md#runtimepropertiesstackframe)>

---

### `RuntimeContext`
Shared context for properties pass recursion

#### Properties
##### `presentation_held`
Type: `Cell`<`bool`>

A host may prepare this application while another application is visible.
Lifetime and measurement work continue; entry animations wait for publication.

##### `application`
Type: `ApplicationInstance`

##### `property_graph`
Type: `PropertyGraph`

Owner-thread bridge for application properties.

##### `clipboard`
Type: `RefCell`<[`Clipboard`](../../../api/pax-runtime-api/clipboard.md#clipboard)>

Per-engine platform clipboard access, installed by the chassis.

##### `layer_count`
Type: `Cell`<`usize`>

##### `dirty_canvases`
Type: `Rc`<`RefCell`<`Vec`<`bool`>>>

#### Implementations
##### `layer_allows_scroller_surface_culling`
<pre><code class="api-signature language-rust ignore">pub fn layer_allows_scroller_surface_culling(&amp;self, layer: usize) -&gt; bool</code></pre>

Whether a layer's content shares its scroller owner's clip domain.

Surface admission must retain the ordinary plan for layers containing
escaped descendants or mixed presentation domains. Pending structural or
node changes are likewise insufficient evidence for removing surfaces.
Call after property effects have settled, as in the engine tick path.

##### `inspect_projected_heights`
<pre><code class="api-signature language-rust ignore">pub fn inspect_projected_heights(&amp;self) -&gt; Vec&lt;HeightObservation&gt;</code></pre>

Observe registered row height sources at a settled tick without mounting
nodes. A pending native generation leaves the last ordinary layout readable.

##### `register_startup_measurement`
<pre><code class="api-signature language-rust ignore">pub fn register_startup_measurement(&amp;self, node: &amp;ExpandedNode, axes: <a href="../../../api/internal/pax-runtime/engine/startup/plan.md#startupaxes">StartupAxes</a>)</code></pre>

Register axes whose extent is measured from this container's children.
The default planner preserves exact measurement dependencies while allowing
a top-aligned, fixed-width visible prefix to remain partially mounted.

##### `scroller_surface_visibility`
<pre><code class="api-signature language-rust ignore">pub fn scroller_surface_visibility(&amp;self, owner: <a href="../../../api/internal/pax-runtime/properties.md#expandednodeidentifier">ExpandedNodeIdentifier</a>, padding: f64) -&gt; Option&lt;<a href="../../../api/internal/pax-runtime/engine/surface_visibility.md#scrollersurfacevisibility">ScrollerSurfaceVisibility</a>&gt;</code></pre>

Resolve conservative scroller surface admission through all ancestor clips.

Padding is in window pixels. Invalid or collapsed geometry has no resident
surface until the next valid plan; it does not unmount application state.

##### `acquire_mesh_asset`
<pre><code class="api-signature language-rust ignore">pub fn acquire_mesh_asset(&amp;self, path: &amp;str, node: u32) -&gt; Result&lt;Rc&lt;<a href="../../../api/internal/pax-runtime/mesh_assets.md#meshasset">MeshAsset</a>&gt;, &amp;&#39;static str&gt;</code></pre>

Shares a packaged GLB read and decode across all currently mounted users.

##### `release_mesh_asset`
<pre><code class="api-signature language-rust ignore">pub fn release_mesh_asset(&amp;self, asset: &amp;Rc&lt;<a href="../../../api/internal/pax-runtime/mesh_assets.md#meshasset">MeshAsset</a>&gt;, node: u32)</code></pre>

Retires a node's subscription, cancelling an unfinished read when its last user leaves.

##### `mouse_click_target`
<pre><code class="api-signature language-rust ignore">pub fn mouse_click_target(self: &amp;Rc&lt;Self&gt;, button: <a href="../../../api/pax-runtime-api/events.md#mousebutton">MouseButton</a>, ray: Point2&lt;<a href="../../../api/pax-runtime-api/platform.md#window">Window</a>&gt;) -&gt; Option&lt;Rc&lt;ExpandedNode&gt;&gt;</code></pre>

Consume a host click only after a matching press and release on the same live node.

##### `mouse_down_target`
<pre><code class="api-signature language-rust ignore">pub fn mouse_down_target(self: &amp;Rc&lt;Self&gt;, button: <a href="../../../api/pax-runtime-api/events.md#mousebutton">MouseButton</a>, ray: Point2&lt;<a href="../../../api/pax-runtime-api/platform.md#window">Window</a>&gt;) -&gt; Option&lt;Rc&lt;ExpandedNode&gt;&gt;</code></pre>

Start implicit mouse capture at the hit node, independently for each button.

##### `mouse_move_target`
<pre><code class="api-signature language-rust ignore">pub fn mouse_move_target(self: &amp;Rc&lt;Self&gt;, button: <a href="../../../api/pax-runtime-api/events.md#mousebutton">MouseButton</a>, ray: Point2&lt;<a href="../../../api/pax-runtime-api/platform.md#window">Window</a>&gt;) -&gt; Option&lt;Rc&lt;ExpandedNode&gt;&gt;</code></pre>

Route moves to the press target until release; ordinary hover still hit-tests.

##### `mouse_up_target`
<pre><code class="api-signature language-rust ignore">pub fn mouse_up_target(self: &amp;Rc&lt;Self&gt;, button: <a href="../../../api/pax-runtime-api/events.md#mousebutton">MouseButton</a>, ray: Point2&lt;<a href="../../../api/pax-runtime-api/platform.md#window">Window</a>&gt;, cancelled: bool) -&gt; Option&lt;Rc&lt;ExpandedNode&gt;&gt;</code></pre>

Release capture and qualify activation only when the physical release hits the press target.
Cancellation releases capture without qualifying a click.

##### `inspect_node`
<pre><code class="api-signature language-rust ignore">pub fn inspect_node(&amp;self, id: u32) -&gt; Option&lt;<a href="../../../api/internal/pax-runtime/node_inspection.md#nodeinspection">NodeInspection</a>&gt;</code></pre>

Resolve a profiling ID without evaluating reactive properties. Returns
`None` after the node leaves the runtime cache, or for an unknown ID.

##### `begin_work_profile`
<pre><code class="api-signature language-rust ignore">pub fn begin_work_profile(&amp;self) -&gt; bool</code></pre>

Start or reset an explicit capture window. Returns false unless enabled.

##### `enable_work_profiling`
<pre><code class="api-signature language-rust ignore">pub fn enable_work_profiling(&amp;self)</code></pre>

Enable CPU-work capture before mounting to retain complete diagnostic names.
Collection begins only after `begin_work_profile`, in debug or release builds.

##### `profile_node_work`
<pre><code class="api-signature language-rust ignore">pub fn profile_node_work(self: &amp;Rc&lt;Self&gt;, node: u32, name: &amp;&#39;static str) -&gt; Option&lt;<a href="../../../api/internal/pax-runtime/work_profile.md#workprofilescope">WorkProfileScope</a>&gt;</code></pre>

Time a named operation during an explicitly enabled capture. Returns None
without reading the clock when inactive. Scopes must not cross capture windows.

##### `render_work_observer`
<pre><code class="api-signature language-rust ignore">pub fn render_work_observer(self: &amp;Rc&lt;Self&gt;) -&gt; <a href="../../../api/pax-runtime-api/rendering.md#renderworkobserver">RenderWorkObserver</a></code></pre>

A weak diagnostic sink, scoped by begin/take_work_profile. Emission after
the capture or runtime lifetime is harmless and never evaluates geometry.

##### `take_work_profile`
<pre><code class="api-signature language-rust ignore">pub fn take_work_profile(&amp;self) -&gt; Option&lt;<a href="../../../api/internal/pax-runtime/work_profile.md#workprofilereport">WorkProfileReport</a>&gt;</code></pre>

Stop and consume the current capture. Returns None when inactive. Source
inspection does not evaluate geometry; names remain available for another window.

##### `input_query_stats`
<pre><code class="api-signature language-rust ignore">pub fn input_query_stats(&amp;self) -&gt; <a href="../../../api/internal/pax-runtime/scene_geometry.md#inputquerystats">InputQueryStats</a></code></pre>

Work counters for indexed, unbounded-shape and pending-state queries.

##### `mark_node_input_dirty`
<pre><code class="api-signature language-rust ignore">pub fn mark_node_input_dirty(&amp;self, id: u32)</code></pre>

Invalidate conservative input coverage after non-reactive shape changes.
This does not invalidate paint or run input/event callbacks.

##### `add_to_cache`
<pre><code class="api-signature language-rust ignore">pub fn add_to_cache(&amp;self, node: &amp;Rc&lt;ExpandedNode&gt;)</code></pre>

Add a node to runtime lookup caches.

##### `can_present_settled_surfaces`
<pre><code class="api-signature language-rust ignore">pub fn can_present_settled_surfaces(&amp;self) -&gt; bool</code></pre>

Whether a presentation-only pass may inspect cached geometry without evaluating
scene state. Pending geometry, native compositing, and effects block the pass.
Lighting/removals are checked per layer, and content per selected node:
never-rendered cold layers must not block unrelated cached surfaces forever.

##### `canvas_coverage_context`
<pre><code class="api-signature language-rust ignore">pub fn canvas_coverage_context(&amp;self, node: &amp;ExpandedNode, domain: usize) -&gt; <a href="../../../api/pax-runtime-api/visibility.md#coveragecontext">CoverageContext</a></code></pre>

Retained mounted identities and the runtime-wide coverage budget for GPU replay.

##### `canvas_geometry_for_node`
<pre><code class="api-signature language-rust ignore">pub fn canvas_geometry_for_node(&amp;self, node: &amp;ExpandedNode) -&gt; Rc&lt;<a href="../../../api/internal/pax-runtime/scene_geometry.md#preparedcanvasgeometry">PreparedCanvasGeometry</a>&gt;</code></pre>

Obtain the same prepared record used by spatial replay selection.

##### `canvas_mesh_projection_on_layer`
<pre><code class="api-signature language-rust ignore">pub fn canvas_mesh_projection_on_layer(&amp;self, node: &amp;ExpandedNode, layer: usize, transform: [f64; 16]) -&gt; Option&lt;<a href="../../../api/pax-runtime-api/mesh3/projection.md#meshprojection">MeshProjection</a>&gt;</code></pre>

Projects a solid into a specified canvas chart. Detached alpha sources use
their consumer's layer, which can differ from the source's logical layer.

##### `canvas_node_light_mask`
<pre><code class="api-signature language-rust ignore">pub fn canvas_node_light_mask(&amp;self, id: <a href="../../../api/internal/pax-runtime/properties.md#expandednodeidentifier">ExpandedNodeIdentifier</a>) -&gt; u32</code></pre>

Return the direct-light membership mask resolved for a retained canvas node.

##### `canvas_nodes_intersecting`
<pre><code class="api-signature language-rust ignore">pub fn canvas_nodes_intersecting(&amp;self, layer: usize, regions: &amp;[Rect]) -&gt; Option&lt;Vec&lt;u32&gt;&gt;</code></pre>

Select canvas nodes using settled runtime geometry, even before their first draw.
Call after draining scene effects; querying does not advance layout or dispatch events.

##### `canvas_projection_on_layer`
<pre><code class="api-signature language-rust ignore">pub fn canvas_projection_on_layer(&amp;self, node: &amp;ExpandedNode, layer: usize) -&gt; Option&lt;<a href="../../../api/pax-runtime-api/math/projection.md#projectedplane">ProjectedPlane</a>&gt;</code></pre>

Projects a detached source directly into its consuming canvas, preserving
camera clipping before the canvas owner's projective mapping is inverted.

##### `canvas_surface_projection_for_node`
<pre><code class="api-signature language-rust ignore">pub fn canvas_surface_projection_for_node(&amp;self, node: &amp;ExpandedNode) -&gt; Option&lt;<a href="../../../api/pax-runtime-api/math/projection.md#projectedplane">ProjectedPlane</a>&gt;</code></pre>

Projects into the owning canvas's scroll-content chart. The browser
applies the owner's projection and local scroll after this rendering.
Camera clipping remains in the source plane's original coordinates.

##### `canvas_surface_transform_for_node`
<pre><code class="api-signature language-rust ignore">pub fn canvas_surface_transform_for_node(&amp;self, node: &amp;ExpandedNode) -&gt; Affine</code></pre>

Resolve a node's local coordinates into its owning canvas's content space.
Scroller-owned layers use the registered owner's origin; root layers use
window coordinates. Detached mask sources retain their scene transform until
capture projection. Physical tile offsets are applied later by the renderer.
A collapsed surface owner has no drawable area; its descendants receive a
collapsed transform until the owner becomes invertible again.

##### `capture_activation_navigation`
<pre><code class="api-signature language-rust ignore">pub fn capture_activation_navigation&lt;T&gt;(&amp;self, dispatch: impl FnOnce() -&gt; T) -&gt; (T, Vec&lt;<a href="../../../api/internal/pax-message/index.md#nativemessage">NativeMessage</a>&gt;)</code></pre>

Return navigation requested during one synchronous browser activation.
Older requests and scene patches retain their normal delivery order.

##### `capture_startup_input`
<pre><code class="api-signature language-rust ignore">pub fn capture_startup_input(&amp;self, ray: Option&lt;Point2&lt;<a href="../../../api/pax-runtime-api/platform.md#window">Window</a>&gt;&gt;) -&gt; <a href="../../../api/internal/pax-runtime/engine/startup.md#startupinput">StartupInput</a></code></pre>

Capture recipients without dispatching hover events or evaluating pending
structural children. A missing hit stays missing when the event is replayed.

##### `capture_touch_target`
<pre><code class="api-signature language-rust ignore">pub fn capture_touch_target(&amp;self, identifier: i64, target: <a href="../../../api/internal/pax-runtime/properties.md#expandednodeidentifier">ExpandedNodeIdentifier</a>)</code></pre>

Route a touch sequence to the node hit at touch-down, even after the finger moves away.

##### `captured_touch_target`
<pre><code class="api-signature language-rust ignore">pub fn captured_touch_target(&amp;self, identifier: i64) -&gt; Option&lt;Rc&lt;ExpandedNode&gt;&gt;</code></pre>

Resolve the node captured for an active touch sequence.

##### `clear_all_dirty_canvases`
<pre><code class="api-signature language-rust ignore">pub fn clear_all_dirty_canvases(&amp;self)</code></pre>

Mark every canvas layer clean.

##### `clear_layer_scroller_owners`
<pre><code class="api-signature language-rust ignore">pub fn clear_layer_scroller_owners(&amp;self)</code></pre>

Clear render-layer-to-scroller ownership before recomputing occlusion.

##### `clear_root_expanded_node`
<pre><code class="api-signature language-rust ignore">pub fn clear_root_expanded_node(&amp;self)</code></pre>

Clear the registered root expanded node.

##### `clear_visual_viewport_state`
<pre><code class="api-signature language-rust ignore">pub fn clear_visual_viewport_state(&amp;self)</code></pre>

Clear cached visual viewport state.

##### `collect_scene_lighting_for_layer`
<pre><code class="api-signature language-rust ignore">pub fn collect_scene_lighting_for_layer(&amp;self, layer: usize) -&gt; <a href="../../../api/pax-runtime-api/drawing.md#scenelighting">SceneLighting</a></code></pre>

Resolve registered direct/ambient contributors in the target layer's coordinates.

Light values remain live on every render. Structural changes reconcile recipient
layer and LightFrame ancestry once; stable light slots only revisit changed
recipients. Slot/scope changes rebuild masks within the affected layer.
Published contributors can illuminate the layer from outside the viewport.

##### `depth_plane_in_presentation`
<pre><code class="api-signature language-rust ignore">pub fn depth_plane_in_presentation(&amp;self, node: &amp;ExpandedNode, plane: Option&lt;<a href="../../../api/pax-runtime-api/rendering.md#depthplane">DepthPlane</a>&gt;) -&gt; Option&lt;<a href="../../../api/pax-runtime-api/rendering.md#depthplane">DepthPlane</a>&gt;</code></pre>

Attach the node's independent presentation domain to canvas/native depth.

##### `finish_mesh_load`
<pre><code class="api-signature language-rust ignore">pub fn finish_mesh_load(&amp;self, request: u32, bytes: &amp;[u8], error: Option&lt;&amp;str&gt;)</code></pre>

Completes a chassis read. Old requests may finish after a source changes or unmounts.

##### `get_elements_beneath_ray`
<pre><code class="api-signature language-rust ignore">pub fn get_elements_beneath_ray(&amp;self, root: Option&lt;Rc&lt;ExpandedNode&gt;&gt;, ray: Point2&lt;<a href="../../../api/pax-runtime-api/platform.md#window">Window</a>&gt;, limit_one: bool, accum: Vec&lt;Rc&lt;ExpandedNode&gt;&gt;, hit_invisible: bool) -&gt; Vec&lt;Rc&lt;ExpandedNode&gt;&gt;</code></pre>

Simple 2D raycasting: the coordinates of the ray represent a
ray running orthogonally to the view plane, intersecting at
the specified point `ray`.  Areas outside of clipping bounds will
not register a `hit`, nor will elements that suppress input events.

##### `get_expanded_node_by_eid`
<pre><code class="api-signature language-rust ignore">pub fn get_expanded_node_by_eid(&amp;self, id: <a href="../../../api/internal/pax-runtime/properties.md#expandednodeidentifier">ExpandedNodeIdentifier</a>) -&gt; Option&lt;Rc&lt;ExpandedNode&gt;&gt;</code></pre>

Look up an expanded node by runtime id.

##### `get_expanded_nodes_by_global_ids`
<pre><code class="api-signature language-rust ignore">pub fn get_expanded_nodes_by_global_ids(&amp;self, uni: &amp;<a href="../../../api/internal/pax-manifest/index.md#uniquetemplatenodeidentifier">UniqueTemplateNodeIdentifier</a>) -&gt; Vec&lt;Rc&lt;ExpandedNode&gt;&gt;</code></pre>

Finds all ExpandedNodes with corresponding UniqueTemplateNodeIdentifier

##### `get_expanded_nodes_by_id`
<pre><code class="api-signature language-rust ignore">pub fn get_expanded_nodes_by_id(&amp;self, id: &amp;str) -&gt; Vec&lt;Rc&lt;ExpandedNode&gt;&gt;</code></pre>

Finds all ExpandedNodes with the CommonProperty#id matching the provided string

##### `get_layer_scroller_owner`
<pre><code class="api-signature language-rust ignore">pub fn get_layer_scroller_owner(&amp;self, layer_id: usize) -&gt; Option&lt;<a href="../../../api/internal/pax-runtime/properties.md#expandednodeidentifier">ExpandedNodeIdentifier</a>&gt;</code></pre>

Find the scroller that owns a render layer, when one exists.

##### `get_root_scroller_id`
<pre><code class="api-signature language-rust ignore">pub fn get_root_scroller_id(&amp;self) -&gt; Option&lt;u32&gt;</code></pre>

Current page-scroll-backed root scroller id.

##### `get_screenshot_map`
<pre><code class="api-signature language-rust ignore">pub fn get_screenshot_map(&amp;self) -&gt; Rc&lt;RefCell&lt;HashMap&lt;u32, <a href="../../../api/internal/pax-message/index.md#screenshotdata">ScreenshotData</a>&gt;&gt;&gt;</code></pre>

Shared screenshot capture map keyed by request id.

##### `get_scroller_surface_scroll`
<pre><code class="api-signature language-rust ignore">pub fn get_scroller_surface_scroll(&amp;self, id: u32) -&gt; Option&lt;(f64, f64)&gt;</code></pre>

Fetch the presentation scroll offset for a native scroller surface, falling back to the
authoritative scroll position when presentation scroll is unavailable.

##### `get_scroller_surface_state`
<pre><code class="api-signature language-rust ignore">pub fn get_scroller_surface_state(&amp;self, id: u32) -&gt; Option&lt;<a href="../../../api/internal/pax-runtime/properties.md#scrollersurfacestate">ScrollerSurfaceState</a>&gt;</code></pre>

Fetch cached scroller surface state by node id.

##### `get_topmost_element_beneath_ray`
<pre><code class="api-signature language-rust ignore">pub fn get_topmost_element_beneath_ray(self: &amp;Rc&lt;Self&gt;, ray: Point2&lt;<a href="../../../api/pax-runtime-api/platform.md#window">Window</a>&gt;) -&gt; Option&lt;Rc&lt;ExpandedNode&gt;&gt;</code></pre>

Alias for `get_elements_beneath_ray` with `limit_one = true`

##### `get_visual_viewport_state`
<pre><code class="api-signature language-rust ignore">pub fn get_visual_viewport_state(&amp;self) -&gt; Option&lt;<a href="../../../api/internal/pax-runtime/properties.md#visualviewportstate">VisualViewportState</a>&gt;</code></pre>

Return cached browser visual viewport state, if available.

##### `is_canvas_dirty`
<pre><code class="api-signature language-rust ignore">pub fn is_canvas_dirty(&amp;self, id: &amp;usize) -&gt; bool</code></pre>

Check whether a canvas layer needs redraw.

##### `layer_has_canvas_drawables`
<pre><code class="api-signature language-rust ignore">pub fn layer_has_canvas_drawables(&amp;self, layer: usize) -&gt; bool</code></pre>

Return whether a render layer currently has canvas work to paint.

##### `load_screenshot`
<pre><code class="api-signature language-rust ignore">pub fn load_screenshot(&amp;self, id: u32, data: <a href="../../../api/internal/pax-message/index.md#screenshotdata">ScreenshotData</a>) -&gt; bool</code></pre>

Store a screenshot payload delivered by the chassis.

##### `mark_canvas_node_clip_dirty`
<pre><code class="api-signature language-rust ignore">pub fn mark_canvas_node_clip_dirty(&amp;self, node: &amp;ExpandedNode)</code></pre>

Redraw under a changed ancestor clip. Local geometry and paint can be
reused with the new clip unless the primitive depends on its surroundings.

##### `mark_canvas_node_dirty`
<pre><code class="api-signature language-rust ignore">pub fn mark_canvas_node_dirty(&amp;self, id: <a href="../../../api/internal/pax-runtime/properties.md#expandednodeidentifier">ExpandedNodeIdentifier</a>)</code></pre>

Invalidate a registered node's drawing. Unmounted/unknown nodes are ignored;
registering a new or remounted canvas node schedules its initial drawing.

##### `mark_node_occlusion_dirty`
<pre><code class="api-signature language-rust ignore">pub fn mark_node_occlusion_dirty(&amp;self, id: u32)</code></pre>

Invalidate native compositing after a node's paint or coverage changes.
Unmounted nodes (including settings sidecars) do not participate. Mounted
render sources invalidate their capture geometry and owning visible mask.
Mount/unmount notifications separately reconcile scene membership.
This also invalidates any opted-in local occlusion shape cache, including
edits to nested paint properties or non-reactive shape inputs.

##### `mark_scene_lighting_dirty`
<pre><code class="api-signature language-rust ignore">pub fn mark_scene_lighting_dirty(&amp;self)</code></pre>

Schedule lighting resolution without invalidating canvas geometry or contents.
The retained renderer decides which surfaces depend on the changed lights.

##### `native_presentation_matrix_for_node`
<pre><code class="api-signature language-rust ignore">pub fn native_presentation_matrix_for_node(&amp;self, node: &amp;ExpandedNode) -&gt; Vec&lt;f64&gt;</code></pre>

Matrix delivered to a native host whose ancestor scrollers already apply
their own projected scroll motion. Compensates that motion so each plane
receives its world-space scroll displacement before perspective division.

##### `native_presentation_projection_for_node`
<pre><code class="api-signature language-rust ignore">pub fn native_presentation_projection_for_node(&amp;self, node: &amp;ExpandedNode) -&gt; Option&lt;<a href="../../../api/pax-runtime-api/math/projection.md#projectedplane">ProjectedPlane</a>&gt;</code></pre>

Native presentation with camera clipping retained for projected clip paths.

##### `new`
<pre><code class="api-signature language-rust ignore">pub fn new(globals: <a href="../../../api/internal/pax-runtime/engine.md#globals">Globals</a>) -&gt; Self</code></pre>

Create a runtime context for normal app execution.

##### `observe_web_backing_density`
<pre><code class="api-signature language-rust ignore">pub fn observe_web_backing_density(&amp;self, observed: f64) -&gt; f64</code></pre>

Accept a display-density observation without changing the layout viewport.

##### `occlusion_stats`
<pre><code class="api-signature language-rust ignore">pub fn occlusion_stats(&amp;self) -&gt; <a href="../../../api/internal/pax-runtime/engine/occlusion.md#occlusionstats">OcclusionStats</a></code></pre>

Cumulative work performed by native compositing, including conservative rebuilds.

##### `prepare_scene_geometry`
<pre><code class="api-signature language-rust ignore">pub fn prepare_scene_geometry(&amp;self)</code></pre>

Prepare geometry dirtied by scene changes. Surface replay alone does not invalidate it.

##### `presented_projection_for_node`
<pre><code class="api-signature language-rust ignore">pub fn presented_projection_for_node(&amp;self, node: &amp;ExpandedNode) -&gt; Option&lt;<a href="../../../api/pax-runtime-api/math/projection.md#projectedplane">ProjectedPlane</a>&gt;</code></pre>

Projects a node after applying ancestor scrolling in world space.

##### `register_layer_scroller_owner`
<pre><code class="api-signature language-rust ignore">pub fn register_layer_scroller_owner(&amp;self, layer_id: usize, scroller_id: <a href="../../../api/internal/pax-runtime/properties.md#expandednodeidentifier">ExpandedNodeIdentifier</a>)</code></pre>

Record that a render layer is owned by a particular scroller.

##### `register_root_expanded_node`
<pre><code class="api-signature language-rust ignore">pub fn register_root_expanded_node(&amp;self, root: &amp;Rc&lt;ExpandedNode&gt;)</code></pre>

Store the root expanded node after it has been initialized.

##### `release_touch_target`
<pre><code class="api-signature language-rust ignore">pub fn release_touch_target(&amp;self, identifier: i64) -&gt; Option&lt;Rc&lt;ExpandedNode&gt;&gt;</code></pre>

Release and resolve the node captured for a completed touch sequence.

##### `remove_from_cache`
<pre><code class="api-signature language-rust ignore">pub fn remove_from_cache(&amp;self, node: &amp;Rc&lt;ExpandedNode&gt;)</code></pre>

Remove a node from runtime lookup caches.

##### `remove_scroller_surface_state`
<pre><code class="api-signature language-rust ignore">pub fn remove_scroller_surface_state(&amp;self, id: u32)</code></pre>

Remove cached scroller surface state.

##### `request_canvas_replay`
<pre><code class="api-signature language-rust ignore">pub fn request_canvas_replay(&amp;self, update: <a href="../../../api/pax-runtime-api/rendering.md#replaycanvaslayerupdate">ReplayCanvasLayerUpdate</a>)</code></pre>

Select surface replay candidates without invalidating unchanged content. The engine
asks its backend which drawings are reusable before marking cache misses dirty.

##### `resize_canvas_layers_to`
<pre><code class="api-signature language-rust ignore">pub fn resize_canvas_layers_to(&amp;self, id: usize)</code></pre>

Ensure the dirty-canvas table has entries up to the requested layer count.

##### `safe_area_insets`
<pre><code class="api-signature language-rust ignore">pub fn safe_area_insets(&amp;self) -&gt; LocalProperty&lt;<a href="../../../api/internal/pax-message/index.md#safeareainsets">SafeAreaInsets</a>&gt;</code></pre>

Live native safe-area data used by opt-in layout primitives. Defaults to zero.

##### `scene_geometry_stats`
<pre><code class="api-signature language-rust ignore">pub fn scene_geometry_stats(&amp;self) -&gt; <a href="../../../api/internal/pax-runtime/scene_geometry.md#scenegeometrystats">SceneGeometryStats</a></code></pre>

Work counters for geometry preparation and spatial queries.

##### `set_canvas_dirty`
<pre><code class="api-signature language-rust ignore">pub fn set_canvas_dirty(&amp;self, id: usize)</code></pre>

Mark a canvas layer dirty.

##### `set_canvas_drawable_layers`
<pre><code class="api-signature language-rust ignore">pub fn set_canvas_drawable_layers(&amp;self, layers: HashSet&lt;usize&gt;)</code></pre>

Replace the set of render layers that currently contain canvas drawables.

##### `set_occlusion_diagnostics`
<pre><code class="api-signature language-rust ignore">pub fn set_occlusion_diagnostics(&amp;self, enabled: bool)</code></pre>

Enables bounded structural-invalidation origin attribution for profiling.

##### `set_root_scroller_id`
<pre><code class="api-signature language-rust ignore">pub fn set_root_scroller_id(&amp;self, id: Option&lt;u32&gt;)</code></pre>

Mark which node currently delegates root scrolling behavior to the page.

##### `set_safe_area_insets`
<pre><code class="api-signature language-rust ignore">pub fn set_safe_area_insets(&amp;self, insets: <a href="../../../api/internal/pax-message/index.md#safeareainsets">SafeAreaInsets</a>)</code></pre>

Update native safe-area data without changing the viewport or root layout.

##### `set_scroller_surface_state`
<pre><code class="api-signature language-rust ignore">pub fn set_scroller_surface_state(&amp;self, id: u32, state: <a href="../../../api/internal/pax-runtime/properties.md#scrollersurfacestate">ScrollerSurfaceState</a>) -&gt; <a href="../../../api/internal/pax-runtime/properties.md#scrollersurfacestatechange">ScrollerSurfaceStateChange</a></code></pre>

Remember browser-owned scroller state for native compositing and scroll transforms.

##### `set_visual_viewport_state`
<pre><code class="api-signature language-rust ignore">pub fn set_visual_viewport_state(&amp;self, state: <a href="../../../api/internal/pax-runtime/properties.md#visualviewportstate">VisualViewportState</a>)</code></pre>

Cache the browser visual viewport state for root scroller math.

##### `shared_local_outline`
<pre><code class="api-signature language-rust ignore">pub fn shared_local_outline(self: &amp;Rc&lt;Self&gt;, node: <a href="../../../api/internal/pax-runtime/properties.md#expandednodeidentifier">ExpandedNodeIdentifier</a>, path: BezPath, style: <a href="../../../api/internal/pax-runtime/scene_geometry/local_outlines.md#appearancecoverageshape">AppearanceCoverageShape</a>) -&gt; Option&lt;Rc&lt;BezPath&gt;&gt;</code></pre>

Resolves a local painted contour in this engine's bounded CPU geometry cache.

##### `update_scroller_surface_scroll`
<pre><code class="api-signature language-rust ignore">pub fn update_scroller_surface_scroll(&amp;self, id: u32, scroll_x: f64, scroll_y: f64, presentation_scroll_x: f64, presentation_scroll_y: f64) -&gt; <a href="../../../api/internal/pax-runtime/properties.md#scrollersurfacestatechange">ScrollerSurfaceStateChange</a></code></pre>

Update hot scroll offsets for an existing native scroller surface without touching
structural state.

##### `web_backing_density`
<pre><code class="api-signature language-rust ignore">pub fn web_backing_density(&amp;self) -&gt; f64</code></pre>

The accepted CSS-to-device pixel ratio for Web surface plans.

##### `window_to_canvas_mapping`
<pre><code class="api-signature language-rust ignore">pub fn window_to_canvas_mapping(&amp;self, layer: usize) -&gt; Option&lt;<a href="../../../api/pax-runtime-api/math/projection.md#planarprojection">PlanarProjection</a>&gt;</code></pre>

Maps presented window coordinates into a canvas's scroll-content chart.
This also applies to detached sources whose logical layer differs from the consumer.

##### `mark_node_clip_dirty`
<pre><code class="api-signature language-rust ignore">pub fn mark_node_clip_dirty(&amp;self, id: u32)</code></pre>

Invalidate clip geometry stored outside the primitive's property graph,
for example when a detached Mask source changes. Ordinary reactive clip
properties are tracked automatically.

##### `native_layer_may_be_visible`
<pre><code class="api-signature language-rust ignore">pub fn native_layer_may_be_visible(&amp;self, layer: usize) -&gt; bool</code></pre>

Whether a native canvas layer may contribute pixels to the window.
Clipped scroll islands outside the viewport need no backing surfaces.
Unclipped or escaped content remains resident conservatively. This query
uses presentation scroll and ancestor clips without installing observers.

##### `viewport_proximity_stats`
<pre><code class="api-signature language-rust ignore">pub fn viewport_proximity_stats(&amp;self) -&gt; <a href="../../../api/internal/pax-runtime/viewport_proximity.md#viewportproximitystats">ViewportProximityStats</a></code></pre>

Observation counters. With no proximity bindings, no observation records are installed.

---

### `RuntimePropertiesStackFrame`
Data structure for a single frame of our runtime stack, including
a reference to its parent frame and `properties` for
runtime evaluation, e.g. of Expressions.  `RuntimePropertiesStackFrame`s also track
timeline playhead position.

`Component`s push `RuntimePropertiesStackFrame`s before computing properties and pop them after computing, thus providing a
hierarchical store of node-relevant data that can be bound to symbols in expressions.

---

### `ScrollerSurfaceState`
Last-known scroll state for a native or browser-owned scroller surface.

#### Properties
##### `content_origin`
Type: [`f64`; 2]

Origin of the finite native pane in stable content coordinates.

##### `viewport_width`
Type: `f64`

##### `viewport_height`
Type: `f64`

##### `content_width`
Type: `f64`

##### `content_height`
Type: `f64`

##### `scroll_x`
Type: `f64`

##### `scroll_y`
Type: `f64`

##### `presentation_scroll_x`
Type: `f64`

##### `presentation_scroll_y`
Type: `f64`

##### `clip_content`
Type: `bool`

---

### `VisualViewportState`
Browser visual viewport state used when page scrolling participates in root scroller behavior.

#### Properties
##### `width`
Type: `f64`

##### `height`
Type: `f64`

##### `offset_x`
Type: `f64`

##### `offset_y`
Type: `f64`

##### `page_scroll_x`
Type: `f64`

##### `page_scroll_y`
Type: `f64`

## Enums
### `ScrollerSurfaceStateChange`
Coarse classification of changes to a native or browser-owned scroller surface.

#### Variants
##### `Unchanged`
No surface or presentation state changed.

##### `ScrollOnly`
Only the content origin or sampled scroll offsets changed.

##### `Geometry`
Viewport/content extents changed without changing clipping ownership.

##### `Structural`
A surface was introduced or its clipping policy changed.
