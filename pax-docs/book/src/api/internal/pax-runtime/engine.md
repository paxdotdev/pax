# engine
<!-- summary: API docs for pax-runtime::engine. -->
<!-- tags: api, pax-runtime -->

## Submodules
- [engine::layer_surface](engine/layer_surface.md)
- [engine::layer_tiling](engine/layer_tiling.md)
- [engine::node_interface](engine/node_interface.md)
- [engine::occlusion](engine/occlusion.md)
- [engine::startup](engine/startup.md)
- [engine::surface_metrics](engine/surface_metrics.md)
- [engine::surface_preparation](engine/surface_preparation.md)
- [engine::surface_scheduling](engine/surface_scheduling.md)
- [engine::surface_visibility](engine/surface_visibility.md)
- [engine::surface_work](engine/surface_work.md)
- [engine::pax_gpu_render_context](engine/pax_gpu_render_context.md)
- [engine::vello_render_context](engine/vello_render_context.md)

## Structs
### `Globals`
Engine-wide reactive globals exposed to every component frame.

#### Properties
##### `elapsed_frames`
Type: `LocalProperty`<`u64`>

##### `elapsed_millis`
Type: `LocalProperty`<`u64`>

##### `viewport`
Type: `LocalProperty`<[`TransformAndBounds`](../../../api/internal/pax-runtime/layout.md#transformandbounds)<[`NodeLocal`](../../../api/internal/pax-runtime/engine/node_interface.md#nodelocal), [`Window`](../../../api/pax-runtime-api/platform.md#window)>>

##### `gyro`
Type: `LocalProperty`<[`Gyro`](../../../api/pax-runtime-api/platform.md#gyro)>

##### `accel`
Type: `LocalProperty`<[`Accel`](../../../api/pax-runtime-api/platform.md#accel)>

##### `route_location`
Type: `LocalProperty`<[`RouteLocation`](../../../api/internal/pax-runtime/router.md#routelocation)>

##### `browser_allows_scroller_vector_layers`
Type: `LocalProperty`<`bool`>

##### `browser_allows_nested_scroller_vector_layers`
Type: `LocalProperty`<`bool`>

##### `platform`
Type: [`Platform`](../../../api/pax-runtime-api/platform.md#platform)

##### `os`
Type: [`OS`](../../../api/pax-runtime-api/platform.md#os)

##### `target`
Type: [`TargetInfo`](../../../api/pax-runtime-api/platform.md#targetinfo)

##### `renderer_is_gpu`
Type: `bool`

Selected renderer, fixed before mounting the root component.

##### `get_elapsed_millis`
Type: `Rc`<`dyn` `Fn`() -> `u128`>

#### Implementations
##### `stack_frame`
<pre><code class="api-signature language-rust ignore">pub fn stack_frame(&amp;self) -&gt; Rc&lt;<a href="../../../api/internal/pax-runtime/properties.md#runtimepropertiesstackframe">RuntimePropertiesStackFrame</a>&gt;</code></pre>

Build the root stack frame containing built-in globals plus internal engine state.

---

### `Handler`
Runtime event handler thunk generated from template bindings.

#### Properties
##### `function`
Type: `fn`()

##### `location`
Type: [`HandlerLocation`](../../../api/internal/pax-runtime/engine.md#handlerlocation)

#### Implementations
##### `new_component_handler`
<pre><code class="api-signature language-rust ignore">pub fn new_component_handler(function: fn()) -&gt; Self</code></pre>

Build a handler whose `self` and context both belong to the target component.

##### `new_inline_handler`
<pre><code class="api-signature language-rust ignore">pub fn new_inline_handler(function: fn()) -&gt; Self</code></pre>

Build a handler whose `self` is the component that authored the inline binding.
The context still describes the primitive or child component receiving the call.

---

### `HandlerRegistry`
Map from event key to one or more handlers registered on an instance node.

#### Properties
##### `handlers`
Type: `HashMap`<`String`, `Vec`<[`Handler`](../../../api/internal/pax-runtime/engine.md#handler)>>

---

### `PaxEngine`
One application scene and its reactive/runtime state. Rendering services are supplied by the host.

#### Properties
##### `runtime_context`
Type: `Rc`<[`RuntimeContext`](../../../api/internal/pax-runtime/properties.md#runtimecontext)>

##### `root_expanded_node`
Type: `Option`<`Rc`<`ExpandedNode`>>

##### `scroller_tiling_policy`
Type: [`ScrollerTilingPolicy`](../../../api/internal/pax-runtime/engine/layer_tiling.md#scrollertilingpolicy)

#### Implementations
##### `service_render_work`
<pre><code class="api-signature language-rust ignore">pub fn service_render_work(&amp;mut self, rcs: &amp;mut dyn <a href="../../../api/pax-runtime-api/rendering.md#rendercontext">RenderContext</a>, state: &amp;mut <a href="../../../api/internal/pax-runtime/engine/surface_work.md#renderworkstate">RenderWorkState</a>, budget: &amp;mut <a href="../../../api/internal/pax-runtime/engine/surface_work.md#surfaceworkbudget">SurfaceWorkBudget</a>, slice_ms: f64, now_ms: impl Fn() -&gt; f64) -&gt; <a href="../../../api/internal/pax-runtime/engine/surface_work.md#renderworkreport">RenderWorkReport</a></code></pre>

Service complete rendering units from the current settled scene. No node
list, render pass or property-graph guard survives this call. A chassis may
drain synchronously or resume in a later host task, but must call
`RenderWorkState::begin` after each ordinary tick before resuming drawing.
Unsupported/unclippable paths remain one explicit atomic fallback.

##### `observe_mount_hosts_with_policy`
<pre><code class="api-signature language-rust ignore">pub fn observe_mount_hosts_with_policy(&amp;self, now: f64, viewport: [f64; 4], hosts: &amp;BTreeMap&lt;u32, <a href="../../../api/internal/pax-runtime/engine/surface_preparation.md#preparationhost">PreparationHost</a>&gt;, observed: &amp;[(u32, [f64; 2])], policy: <a href="../../../api/internal/pax-runtime/engine/surface_preparation.md#preparationpolicy">PreparationPolicy</a>) -&gt; Option&lt;Rc&lt;ViewportDemand&gt;&gt;</code></pre>

Rank pending mounts with the policy used to prepare surfaces for this observation.

##### `accept_startup_measurements`
<pre><code class="api-signature language-rust ignore">pub fn accept_startup_measurements(&amp;mut self) -&gt; bool</code></pre>

Accept the host's quiet font/native-measurement checkpoint before the
next reveal. A flow can now admit its next visible child using resolved
preceding geometry. Returns false when that adds work to service first.

##### `admission_rank_stats`
<pre><code class="api-signature language-rust ignore">pub fn admission_rank_stats(&amp;self) -&gt; RankStats</code></pre>

Snapshot cumulative selection work without disturbing queue order.

##### `begin_background_mounting`
<pre><code class="api-signature language-rust ignore">pub fn begin_background_mounting(&amp;mut self) -&gt; bool</code></pre>

Transfer the remaining mount identities to the ordinary frame loop after
the host has acknowledged the first viewport. Pending nodes stay detached.

##### `configure_admission_resumption`
<pre><code class="api-signature language-rust ignore">pub fn configure_admission_resumption(&amp;self, mode: u8, measure: bool)</code></pre>

Select the cold, retained, or checked priority path in the startup experiment.

##### `enable_resumable_startup`
<pre><code class="api-signature language-rust ignore">pub fn enable_resumable_startup(&amp;mut self)</code></pre>

Enable the experimental initial-mount continuation before mounting a root.
The host must service it to completion before calling ordinary `tick`.
This changes scheduling only; every initially selected node still mounts.

##### `enable_startup_profiling`
<pre><code class="api-signature language-rust ignore">pub fn enable_startup_profiling(&amp;mut self)</code></pre>

Enable queue and mount attribution after enabling resumable startup and
before mounting the root. Profiling adds overhead and retains diagnostic
names in both debug and release; it never changes the scheduling budget.

##### `has_runnable_background_mount`
<pre><code class="api-signature language-rust ignore">pub fn has_runnable_background_mount(&amp;self) -&gt; bool</code></pre>

Diagnostic existence witness. Stops at the first attached parent whose queued child is legal.

##### `prepare_startup_presentation`
<pre><code class="api-signature language-rust ignore">pub fn prepare_startup_presentation(&amp;mut self) -&gt; bool</code></pre>

Validate the next publication boundary. Browser measurements can arrive
after the final service call but before rAF; settle those without replaying
the first tick's handlers or proximity notifications.

##### `request_startup_settlement`
<pre><code class="api-signature language-rust ignore">pub fn request_startup_settlement(&amp;mut self)</code></pre>

Prioritize a new viewport checkpoint after host layout/asset feedback.
Park background admission, settle the mounted graph and its required
dependencies, then let the host measure and present before resuming.
Requests coalesce until that checkpoint is acknowledged. This does not
advance application time or replay already-dispatched lifecycle handlers.

##### `resume_startup_after_presentation`
<pre><code class="api-signature language-rust ignore">pub fn resume_startup_after_presentation(&amp;mut self)</code></pre>

Acknowledge a rendered startup checkpoint and eagerly start the next
deferred subtrees. Ordinary ticks remain held until all work ends; the host
can release input separately once its loading screen has exited.
The first acknowledgement must follow the host's font/measurement gate.

##### `retain_startup_scroller_layers`
<pre><code class="api-signature language-rust ignore">pub fn retain_startup_scroller_layers(&amp;self)</code></pre>

Keep existing physical layers when a new isolated scroller mounts
earlier in WebGPU traversal. For hosts with local stacking inside each
scroller. Call after enabling resumable startup, before mounting.

##### `service_background_mounts`
<pre><code class="api-signature language-rust ignore">pub fn service_background_mounts(&amp;mut self, budget_ms: f64, now_ms: impl FnMut() -&gt; f64) -&gt; bool</code></pre>

Admit a batch before an ordinary tick. That tick settles its effects and
runs lifecycle handlers on the mounted tree. Return whether more work exists.
During recent scroll input a grant may yield with distant mounts still pending.

##### `service_loader_mounts`
<pre><code class="api-signature language-rust ignore">pub fn service_loader_mounts(&amp;mut self, budget_ms: f64, nearby_only: bool, now_ms: impl FnMut() -&gt; f64) -&gt; bool</code></pre>

During the authored loader exit, use ordinary priority so mounting a distant
ancestor can discover nearby descendants. During extra headroom, service only
nearby work. Returns whether nearby mounting or its classification is pending.

##### `service_startup`
<pre><code class="api-signature language-rust ignore">pub fn service_startup(&amp;mut self, budget_ms: f64, now_ms: impl FnMut() -&gt; f64) -&gt; <a href="../../../api/internal/pax-runtime/engine/startup.md#startupreport">StartupReport</a></code></pre>

Service part of the first logical tick without advancing it once per host
slice. Native patches may be drained between calls for measurement, but
rendering waits for `prepare_startup_presentation`. A ready checkpoint can
still have deferred work; the host resumes it after presenting the scene.

##### `take_startup_profile`
<pre><code class="api-signature language-rust ignore">pub fn take_startup_profile(&amp;mut self) -&gt; Option&lt;StartupProfileReport&gt;</code></pre>

Consume the completed capture and release diagnostic names. Returns None
while mounting remains pending, when disabled, or after the capture was taken.

Central instance of the PaxEngine and runtime, intended to be created by a particular chassis.
Contains all rendering and runtime logic.

##### `activate_application`
<pre><code class="api-signature language-rust ignore">pub fn activate_application(&amp;self)</code></pre>

Activates the mounted application exactly once. Candidate hosts defer this
until their revision is committed.

##### `begin_presentation_exit`
<pre><code class="api-signature language-rust ignore">pub fn begin_presentation_exit(&amp;mut self)</code></pre>

Start the root's authored exit transitions at the current presentation
time without advancing a frame or destroying the root's lifetime.

##### `hold_presentation`
<pre><code class="api-signature language-rust ignore">pub fn hold_presentation(&amp;mut self)</code></pre>

Keep entry animations at their initial state while this application prepares.
Hosts must separately gate its canvas/native presentation and user input;
a revealed viewport may accept input while the animation clock stays held.

##### `mount_root_component`
<pre><code class="api-signature language-rust ignore">pub fn mount_root_component(&amp;mut self, main_component_instance: Rc&lt;<a href="../../../api/internal/pax-runtime/component.md#componentinstance">ComponentInstance</a>&gt;) -&gt; Rc&lt;ExpandedNode&gt;</code></pre>

Mount a root component tree into an existing runtime kernel.

##### `present_settled_surfaces`
<pre><code class="api-signature language-rust ignore">pub fn present_settled_surfaces(&amp;self, rcs: &amp;mut dyn <a href="../../../api/pax-runtime-api/rendering.md#rendercontext">RenderContext</a>, budget: &amp;mut <a href="../../../api/internal/pax-runtime/engine/surface_work.md#surfaceworkbudget">SurfaceWorkBudget</a>, now_ms: impl Fn() -&gt; f64) -&gt; <a href="../../../api/internal/pax-runtime/engine/surface_work.md#surfaceworkreport">SurfaceWorkReport</a></code></pre>

Prepare surfaces from settled scene state without advancing a tick or
invoking lifecycle handlers. Supporting backends capture missing primitive
drawings in bounded units before atomically submitting a complete tile.
Capture reads current properties and inherited rendering hooks; cached
replay needs no component callbacks. Reselect after each submission while
the allowance permits. Blocked layers wait until the next pass without
preventing eligible siblings from using the remaining allowance.

##### `presentation_exit_complete`
<pre><code class="api-signature language-rust ignore">pub fn presentation_exit_complete(&amp;self) -&gt; bool</code></pre>

Whether every authored exit in the mounted root has completed.

##### `publish_presentation`
<pre><code class="api-signature language-rust ignore">pub fn publish_presentation(&amp;mut self)</code></pre>

Start this application's entry transitions at its publication boundary.
The host's clock must remain paused until this call.

##### `render_with_surface_preparation`
<pre><code class="api-signature language-rust ignore">pub fn render_with_surface_preparation(&amp;mut self, rcs: &amp;mut dyn <a href="../../../api/pax-runtime-api/rendering.md#rendercontext">RenderContext</a>, budget: &amp;mut <a href="../../../api/internal/pax-runtime/engine/surface_work.md#surfaceworkbudget">SurfaceWorkBudget</a>, now_ms: impl Fn() -&gt; f64, observe: &amp;mut dyn FnMut(&amp;&#39;static str)) -&gt; (<a href="../../../api/internal/pax-runtime/engine/surface_work.md#surfaceworkreport">SurfaceWorkReport</a>, <a href="../../../api/internal/pax-runtime/engine/surface_work.md#surfaceworkreport">SurfaceWorkReport</a>)</code></pre>

Service newly visible surfaces after current scene setup, before ordinary
drawing. Supporting backends also finish visible dirty layers before
unrelated drawing, preserving filtered ancestor hooks. Unclippable or
unresolved paths retain the full-tree fallback. Preparation uses the same
settled-scene guards and cooperative allowance as completion-driven work;
a dirty layer is never replayed before its whole ordinary draw completes.
The observer marks successive CPU phase boundaries, not GPU presentation.
Chassis opting in should replace their automatic preparation pass with this
opportunity, not add another per-frame allowance. Unused preparation time
services remaining work after ordinary drawing; both phases share one
allowance. Returns the visible and remaining phase reports separately.

##### `set_viewport_size`
<pre><code class="api-signature language-rust ignore">pub fn set_viewport_size(&amp;mut self, new_viewport_size: (f64, f64))</code></pre>

Called by chassis when viewport size changes, e.g. with native window resizes

##### `shutdown`
<pre><code class="api-signature language-rust ignore">pub fn shutdown(&amp;mut self, reason: <a href="../../../api/pax-runtime-api/application.md#stopreason">StopReason</a>)</code></pre>

Stops new application work, unmounts, then begins retained resource cleanup.

##### `tick`
<pre><code class="api-signature language-rust ignore">pub fn tick(&amp;mut self) -&gt; Vec&lt;<a href="../../../api/internal/pax-message/index.md#nativemessage">NativeMessage</a>&gt;</code></pre>

Advances the scene once and returns its pending native updates.

Runs lifecycle handlers, advances the clock, and dispatches viewport
observations once. Before publishing updates, settles reactive effects,
geometry, and compositing assignments, including nodes mounted by effects
of those assignments. Reconciliation repeats only while compositing is
dirty; it does not repeat handlers, time, or viewport observations.
Drawing is performed separately by the render path.

# Panics

Panics if compositing remains dirty after 16 reconciliation passes. This
can indicate a reactive cycle or a deeper chain of mounts triggered by
compositing; no partially settled update batch is returned in that case.

##### `tick_with_phase_observer`
<pre><code class="api-signature language-rust ignore">pub fn tick_with_phase_observer(&amp;mut self, completed: impl FnMut(&amp;&#39;static str)) -&gt; Vec&lt;<a href="../../../api/internal/pax-message/index.md#nativemessage">NativeMessage</a>&gt;</code></pre>

Run the ordinary tick, reporting completed phase boundaries for opt-in
host timing. Observation does not change lifecycle or clock advancement.
The observer must not mutate the application or re-enter the engine.

##### `unmount`
<pre><code class="api-signature language-rust ignore">pub fn unmount(&amp;mut self)</code></pre>

Detach the mounted root component tree, leaving the runtime kernel empty.

## Enums
### `HandlerLocation`
Selects the Rust state owner independently of the handler's target `NodeContext`.

#### Variants
##### `Inline`
A binding on a template element: use the component that authored the element.

##### `Component`
A component's own settings or conventional method: use the target component.
