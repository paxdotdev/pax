# reference::example_host
<!-- summary: API docs for pax-std::reference::example_host. -->
<!-- tags: api, pax-std -->

## Structs
### `ExampleHost`
A display wrapper for documentation/demo examples.

`ExampleHost` renders every projected child with `slot()` and offers an
optional source drawer driven by an explicit `sources` manifest.
The desktop drawer slides over the preview, then reserves its width after
the opening motion finishes. Closing restores the preview width before
sliding away. A tab follows the drawer's leading edge and shows × while open.
The code pane offers Solarized Light (default) and Dark through a moon/sun switch.
Theme state is local to the host unless `source_light_mode` is explicitly bound.
Set `inline_source_viewer=false` to present a separately mounted
[`ExampleSourceViewer`], binding its open, selection, and theme properties.

#### Properties
##### `title`
Type: `Property`<`String`>

Title shown in the source drawer.

##### `sources`
Type: `Property`<`Vec`<[`ExampleSource`](../../../api/pax-std/reference/example_host.md#examplesource)>>

Explicit source files related to the projected example subtree.

##### `selected_source`
Type: `Property`<`usize`>

Selected source index for the drawer tabs.

##### `drawer_open`
Type: `Property`<`bool`>

Whether the source drawer is visible.

##### `drawer_width`
Type: `Property`<[`Size`](../../../api/pax-runtime-api/layout.md#size)>

Preferred desktop drawer width (default 430px). Percentages resolve against
the host width. Dragging the divider sets this to the chosen pixel width.

##### `source_light_mode`
Type: `Property`<`bool`>

Use Solarized Light (default) instead of Dark inside the code pane only.
The moon/sun switch edits this value; use `bind:` to share it deliberately.

##### `show_theme_toggle`
Type: `Property`<`bool`>

Show the built-in palette switch (default true). Hide when the app owns the theme.

##### `show_expand`
Type: `Property`<`bool`>

Show a fixed expand button (default false). The owner presents the full-screen viewer.

##### `expanded`
Type: `Property`<`bool`>

The expand button sets this to true. Bind to the owner's full-screen open state.

##### `chrome_light_mode`
Type: `Property`<`bool`>

Light drawer chrome, file tabs and edge handle. Independent of the code palette; default false.

##### `source_tab_rim`
Type: `Property`<`bool`>

Light the source tab contour with scoped direct lights (GPU, shaders feature). Defaults to false.

##### `source_tab_cloud_density`
Type: `Property`<`Option`<`f64`>>

Optional cloud surface for the tab, independent of the rim (GPU, shaders feature).

##### `source_tab_pool_density`
Type: `Property`<`Option`<`f64`>>

Optional pool-wave density, independent of the rim. The tab fill supplies the floor color.

##### `source_tab_fill`
Type: `Property`<`Option`<[`Fill`](../../../api/pax-runtime-api/drawing.md#fill)>>

Optional painted face for the source tab. None keeps the contrasting chrome color.

##### `source_tab_glass_tint`
Type: `Property`<`Option`<[`Color`](../../../api/pax-runtime-api/color.md#color)>>

Tint for a clear Liquid Glass tab on GPU with the `shaders` feature.
Glass draws over any explicit `source_tab_fill` and replaces the rim and textures.
Defaults to None.

##### `inline_source_viewer`
Type: `Property`<`bool`>

Present the source viewer beside the preview (default true).
When false, View Source still toggles `drawer_open`, but the caller must
mount an `ExampleSourceViewer` elsewhere, such as above a page Scroller.

#### Implementations
##### `on_pre_render`
<pre><code class="api-signature language-rust ignore">pub fn on_pre_render(&amp;mut self, ctx: &amp;<a href="../../../api/internal/pax-runtime/api.md#nodecontext">NodeContext</a>)</code></pre>

Keeps the preview layout synchronized with drawer motion and external state writes.

##### `on_resize_mouse_cancel`
<pre><code class="api-signature language-rust ignore">pub fn on_resize_mouse_cancel(&amp;mut self, ctx: &amp;<a href="../../../api/internal/pax-runtime/api.md#nodecontext">NodeContext</a>, event: <a href="../../../api/pax-runtime-api/events.md#event">Event</a>&lt;<a href="../../../api/pax-runtime-api/events.md#mousecancel">MouseCancel</a>&gt;)</code></pre>

Cancels the gesture without applying an unpresented pointer request.

##### `on_resize_mouse_down`
<pre><code class="api-signature language-rust ignore">pub fn on_resize_mouse_down(&amp;mut self, ctx: &amp;<a href="../../../api/internal/pax-runtime/api.md#nodecontext">NodeContext</a>, event: <a href="../../../api/pax-runtime-api/events.md#event">Event</a>&lt;<a href="../../../api/pax-runtime-api/events.md#mousedown">MouseDown</a>&gt;)</code></pre>

Starts dragging the source divider when pressed near the handle.

##### `on_resize_mouse_move`
<pre><code class="api-signature language-rust ignore">pub fn on_resize_mouse_move(&amp;mut self, ctx: &amp;<a href="../../../api/internal/pax-runtime/api.md#nodecontext">NodeContext</a>, event: <a href="../../../api/pax-runtime-api/events.md#event">Event</a>&lt;<a href="../../../api/pax-runtime-api/events.md#mousemove">MouseMove</a>&gt;)</code></pre>

Updates the fixed-sum preview/source split while dragging.

##### `on_resize_mouse_out`
<pre><code class="api-signature language-rust ignore">pub fn on_resize_mouse_out(&amp;mut self, ctx: &amp;<a href="../../../api/internal/pax-runtime/api.md#nodecontext">NodeContext</a>, _event: <a href="../../../api/pax-runtime-api/events.md#event">Event</a>&lt;<a href="../../../api/pax-runtime-api/events.md#mouseout">MouseOut</a>&gt;)</code></pre>

Restores the cursor after leaving the source divider.

##### `on_resize_mouse_over`
<pre><code class="api-signature language-rust ignore">pub fn on_resize_mouse_over(&amp;mut self, ctx: &amp;<a href="../../../api/internal/pax-runtime/api.md#nodecontext">NodeContext</a>, _event: <a href="../../../api/pax-runtime-api/events.md#event">Event</a>&lt;<a href="../../../api/pax-runtime-api/events.md#mouseover">MouseOver</a>&gt;)</code></pre>

Shows the platform resize cursor over the source divider.

##### `on_resize_mouse_up`
<pre><code class="api-signature language-rust ignore">pub fn on_resize_mouse_up(&amp;mut self, ctx: &amp;<a href="../../../api/internal/pax-runtime/api.md#nodecontext">NodeContext</a>, event: <a href="../../../api/pax-runtime-api/events.md#event">Event</a>&lt;<a href="../../../api/pax-runtime-api/events.md#mouseup">MouseUp</a>&gt;)</code></pre>

Ends source divider dragging.

##### `on_select_start`
<pre><code class="api-signature language-rust ignore">pub fn on_select_start(&amp;mut self, _ctx: &amp;<a href="../../../api/internal/pax-runtime/api.md#nodecontext">NodeContext</a>, event: <a href="../../../api/pax-runtime-api/events.md#event">Event</a>&lt;<a href="../../../api/pax-runtime-api/events.md#selectstart">SelectStart</a>&gt;)</code></pre>

Preserve ordinary text selection except while this divider owns a drag.

##### `on_split_mouse_down`
<pre><code class="api-signature language-rust ignore">pub fn on_split_mouse_down(&amp;mut self, ctx: &amp;<a href="../../../api/internal/pax-runtime/api.md#nodecontext">NodeContext</a>, event: <a href="../../../api/pax-runtime-api/events.md#event">Event</a>&lt;<a href="../../../api/pax-runtime-api/events.md#mousedown">MouseDown</a>&gt;)</code></pre>

Starts dragging from the explicit source divider hit target.

##### `toggle_drawer`
<pre><code class="api-signature language-rust ignore">pub fn toggle_drawer(&amp;mut self, _ctx: &amp;<a href="../../../api/internal/pax-runtime/api.md#nodecontext">NodeContext</a>, _event: <a href="../../../api/pax-runtime-api/events.md#event">Event</a>&lt;<a href="../../../api/pax-runtime-api/events.md#click">Click</a>&gt;)</code></pre>

Toggles the source drawer.

---

### `ExampleSource`
One source file shown by `ExampleHost`.

#### Properties
##### `label`
Type: `String`

File label shown in drawer tabs.

##### `language`
Type: `String`

Language label shown in the drawer.

##### `code`
Type: `String`

Source code contents.

---

### `ExampleSourceToggle`
A page-edge source tab, bound to the owning viewer's open state.

Place at `x=100%`, with 112px width when closed and 28px when open, and 34px
height. Its native button remains keyboard-operable in either state.
The tab morphs its convex left-pointing tip into a concave notch on
opening. The shape stays within its bounds, with a fixed leftmost edge.

#### Properties
##### `chrome_light_mode`
Type: `Property`<`bool`>

Draw a dark handle for use on light page surfaces (default false).

##### `source_tab_rim`
Type: `Property`<`bool`>

Light the source tab contour with scoped direct lights (GPU, shaders feature). Defaults to false.

##### `source_tab_cloud_density`
Type: `Property`<`Option`<`f64`>>

Optional cloud surface for the tab, independent of the rim (GPU, shaders feature).

##### `source_tab_pool_density`
Type: `Property`<`Option`<`f64`>>

Optional pool-wave density, independent of the rim. The tab fill supplies the floor color.

##### `source_tab_fill`
Type: `Property`<`Option`<[`Fill`](../../../api/pax-runtime-api/drawing.md#fill)>>

Optional painted face for the source tab. None keeps the contrasting chrome color.

##### `source_tab_glass_tint`
Type: `Property`<`Option`<[`Color`](../../../api/pax-runtime-api/color.md#color)>>

Tint for a clear Liquid Glass tab on GPU with the `shaders` feature.
Glass draws over any explicit `source_tab_fill` and replaces the rim and textures.
Defaults to None.

##### `open`
Type: `Property`<`bool`>

Two-way bind to the owning source viewer's open state.

---

### `ExampleSourceViewer`
Reusable source panel with independently configurable chrome and a Solarized code pane.

It fills the bounds supplied by its caller, not the global viewport. For a
full-screen presentation, mount it above (outside) the page Scroller and bind
`open`, `selected_source`, and `source_light_mode` to the owning state. The
caller controls mounting; the page-edge close tab sets `open=false`.

#### Properties
##### `title`
Type: `Property`<`String`>

Title occupying one file-tab width at the start of the horizontally scrollable strip.

##### `sources`
Type: `Property`<`Vec`<[`ExampleSource`](../../../api/pax-std/reference/example_host.md#examplesource)>>

Source files offered by this viewer.

##### `selected_source`
Type: `Property`<`usize`>

Selected source index; bind to preserve it across viewer remounts.

##### `open`
Type: `Property`<`bool`>

Close control writes false; the caller decides how to dismiss the viewer.

##### `source_light_mode`
Type: `Property`<`bool`>

True (default) selects Solarized Light; false selects Dark.

##### `show_theme_toggle`
Type: `Property`<`bool`>

Show the built-in palette switch (default true). Hide when the app owns the theme.

##### `show_expand`
Type: `Property`<`bool`>

Show a fixed expand button (default false). The owner presents the full-screen viewer.

##### `expanded`
Type: `Property`<`bool`>

The expand button sets this to true. Bind to the owner's full-screen open state.

##### `chrome_light_mode`
Type: `Property`<`bool`>

Light drawer chrome, file tabs and edge handle. Independent of the code palette; default false.

##### `source_tab_rim`
Type: `Property`<`bool`>

Light the source tab contour with scoped direct lights (GPU, shaders feature). Defaults to false.

##### `source_tab_cloud_density`
Type: `Property`<`Option`<`f64`>>

Optional cloud surface for the tab, independent of the rim (GPU, shaders feature).

##### `source_tab_pool_density`
Type: `Property`<`Option`<`f64`>>

Optional pool-wave density, independent of the rim. The tab fill supplies the floor color.

##### `source_tab_fill`
Type: `Property`<`Option`<[`Fill`](../../../api/pax-runtime-api/drawing.md#fill)>>

Optional painted face for the source tab. None keeps the contrasting chrome color.

##### `source_tab_glass_tint`
Type: `Property`<`Option`<[`Color`](../../../api/pax-runtime-api/color.md#color)>>

Tint for a clear Liquid Glass tab on GPU with the `shaders` feature.
Glass draws over any explicit `source_tab_fill` and replaces the rim and textures.
Defaults to None.

##### `show_close_tab`
Type: `Property`<`bool`>

Show the page-edge close tab (default true). Set false when the caller
already supplies a persistent `ExampleSourceToggle`, as `ExampleHost` does.

#### Implementations
##### `source_background`
<pre><code class="api-signature language-rust ignore">pub fn source_background(light: bool) -&gt; <a href="../../../api/pax-runtime-api/color.md#color">Color</a></code></pre>

Code-pane background for a Solarized mode.

##### `source_foreground`
<pre><code class="api-signature language-rust ignore">pub fn source_foreground(light: bool) -&gt; <a href="../../../api/pax-runtime-api/color.md#color">Color</a></code></pre>

Code-pane body text for a Solarized mode.
