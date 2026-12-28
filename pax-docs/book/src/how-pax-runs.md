# How Pax Runs
<!-- summary: Follow a Pax program from source to a running scene, and understand where update and rendering work happens. -->
<!-- tags: runtime, compiler, cartridge, chassis, rendering, performance, debug, release -->

A Pax application has a reactive scene behind the interface you see. Its
properties carry values, its component instances organize the scene, and its
platform integration brings together drawn content and native controls.
Understanding those pieces helps you explain an update, investigate a slow
interaction, and choose what to measure before shipping.

The same core model runs on web, macOS, iOS, and iPadOS, and underlies the alpha
[Windows/Linux](targets-build-deploy.md#windows-and-linux-desktop-alpha)
and [Android](targets-build-deploy.md#android-alpha) hosts.
This chapter follows it from source to the screen. It builds on [Properties](state-properties.md),
[Events](event-handling-rust.md), and [Layout](layout-responsiveness.md);
[What is Pax?](what-is-pax.md) introduces the authoring model.

## Compiler, runtime, and chassis

Three parts work together to run your application:

| Part | Responsibility |
| --- | --- |
| Compiler | Analyzes the application and its templates, prepares the declarative program, and generates the connections to Rust component types and handlers |
| Runtime | Instantiates the scene, maintains reactive relationships, handles events, computes layout, and coordinates rendering and native-element updates |
| Chassis | Connects the runtime to a target's window or browser, graphics surfaces, input, native elements, and platform services |

Cargo compiles Rust application logic and expands Pax's macros for the selected
target: WebAssembly for the browser, or native code. The macros analyze the Rust
components and templates, generating program data for bindings, events, and
timelines. `pax-cli` manages builds, assets, development previews, and deployment.
Reusable component libraries enter this process through ordinary Cargo dependencies.

You may encounter the word **cartridge** in build output or engine code. It
names the application-specific part that connects your program to the shared
runtime. `runnable!` generates this connection during compilation; you do not
maintain a cartridge file by hand. On Apple platforms it remains a separately
linked library, which a Rust launcher or an existing host can mount. See
[entry and mounting](targets-build-deploy.md#entry-and-mounting).
Build for each destination target. A browser cartridge and an iOS cartridge
are different compiled artifacts.

At a high level:

```text
 .pax templates + Rust application + asset references
                         │
                   compiler / build
                         │
          target application + packaged assets
                         │
             runtime mounts the main component
                         │
             reactive scene + platform chassis
                         │
             drawn surfaces + native elements
```

Local assets are included in the target's output as appropriate; external
URLs may still be loaded at runtime. An image or font referenced by the
program is not necessarily embedded inside its Wasm or native executable.

### Architecture schematic

Explore how the compiler, scene graph, reactive runtime, rendering engine and
platform chassis connect. Select a part for its role, connections and related
docs; select a connection in the inspector to follow it to another part.
Use **+ / −** to zoom and **Fit** to restore the overview. **Open standalone**
gives the drawing more room, and **Exit sheet view** restores its controls.

For an offline overview, [download the full-sheet PNG](images/pax-architecture.png).

<pax-example
  path="architecture-diagram"
  title="Pax architecture"
  height="760"
  source="false"
  files="src/lib.pax,src/lib.rs,src/layout.rs,src/routing.rs">
</pax-example>

## From templates to running instances

A template is a definition. The runtime creates instances from it: component
state, element properties, and nodes with resolved layout and parent-child
relationships. This running structure is called the **expanded tree** in
inspection and runtime code.

One repeated element in a template can produce many nodes in that tree.
When building a component tree, Pax can reuse settings, bindings and the
node definitions inside a component. For example, a gallery can use the
same artwork component on many cards. Each card resolves its bindings in
its own scope and keeps its own state, event handlers and local theme.
Components that accept slots or receive children keep separate definitions
for each call site so Pax can track projected content during layout.

A conditional can mount or remove a branch as its condition changes. Slots
connect supplied content to the place where a component presents it. These
are useful distinctions when the visible scene contains a different number of
nodes than you expect from counting tags in a file.

The tree and property graph answer different questions. The tree says where
an instance belongs; the graph records which values depend on which inputs.
A child's width can depend on its parent's bounds, while its text depends
on application state shared from elsewhere. Those dependencies do not have
to follow the same shape as the tree.

State also has a lifetime. Removing and recreating a component can recreate
its local state. Keep state that must outlive a particular view in an
appropriate owner, and persist it explicitly when it must survive an
application restart. A `Property` is a reactive value, not persistent storage.
See [Components and Composition](components-composition.md) for ownership and
shared state.

## Shared publication and application lifetime

`Property<T>` storage can be shared across threads. Graph computations,
`LocalProperty`, scene nodes, layout, and rendering stay on the owning UI thread.
A worker publishes values and requests a host wake; the UI thread imports them
before settling local effects. Publishing a value does not run its dependent
expressions on the worker.

Unmounting detaches a node's local connections. Retained shared values can
outlive the view as data. See
[shared state and local views](state-properties.md#shared-state-and-local-views)
and [application setup](application-lifecycle-async.md#application-setup) for ownership
and asynchronous work, or [entry and mounting](targets-build-deploy.md#entry-and-mounting)
for standalone and embedded hosts.

## From a property change to the screen

Consider a handler that increments a counter used in a Text element. The
handler sets the source property. Pax marks dependent values **dirty**:
their cached values may no longer be current. When a dependent computed
value is needed, the graph evaluates it using the current inputs.

The runtime also drains registered reactive effects that need to push an
update into the scene. Multiple writes can settle into one downstream
evaluation when that value has not been read or its effect drained between
the writes. This does not make a sequence of arbitrary property writes an
atomic transaction.

The consequences depend on what changed. New text can require a native text
update and measurement. A different width can change descendant layout. A
new fill can mark drawn content for rendering. Changing an `if` condition
can alter the mounted tree and its event registrations.

Pax tracks dirty nodes and layers so unchanged drawing can be reused or
skipped. The GPU path retains rendering data, and the runtime can avoid a
canvas rendering pass when there is no canvas work pending. Native elements
receive their own updates through the chassis.

The GPU renderer also limits queued frames. If it is still busy,
later drawing waits while input and application state can
continue updating. The next admitted frame uses the latest settled scene rather
than replaying every intermediate state. Elapsed-time animations keep their
duration even when intermediate visual states are skipped.

Moving an element can reuse its local geometry, while changing its shape or size
requires new drawing data. Layout, clipping, hit testing, and native overlap must
still reflect the new pose. An expensive effect or a large scene can therefore
remain costly even when much of its geometry is retained.

The amount of work is therefore related to the dependencies and surfaces
affected by a change. A single property write can still have a broad effect:
resizing a container, removing an overlapping element, or changing a clip
can require work beyond the element you edited. Dirty tracking does not
guarantee that every update redraws only the smallest possible pixel region.

[Properties](state-properties.md) covers computed values, subscriptions, and
avoiding unnecessary writes. [Layout](layout-responsiveness.md) explains the
bounds and transforms that these updates can affect.

### Work that continues between interactions

The runtime advances clocks and invokes registered lifecycle handlers such
as `@tick` and `@pre_render`. A running transition or timeline produces new
values as time advances. These are legitimate sources of work even when
the person using the application is not touching anything.

The current web chassis continues to schedule animation-frame callbacks
while running. Dirty tracking reduces work inside those callbacks; it does
not establish zero CPU usage at rest or suspend the frame loop altogether.
An otherwise static page can still have clock, lifecycle, or platform work.

Web uses cooperative rendering, yielding between complete drawing units to
allow browser tasks to run. This does not split application callbacks or make
an expensive drawing unit cheap. See
[cooperative Web rendering](scrolling-viewports.md#cooperative-web-rendering)
for its limits.

Keep expensive data processing and repeated no-op state writes out of
per-frame handlers when they are not needed. Use a reactive expression for
a value derived from other properties, and use the motion APIs for the
transitions they describe. Neither choice makes computation free, but it
gives the runtime explicit dependencies to work with. See
[Animation and Motion](animation-motion.md).

<a id="experimental-resumable-startup-on-web"></a>

### Resumable startup on web

Debug and release web cartridges mount incrementally by default, giving the
browser opportunities to process work while the scene is being prepared.
The initial viewport takes priority; remaining branches continue mounting
in bounded slices. This is startup prioritization, not ongoing virtualization:
every selected branch eventually mounts.

For synchronous initial mounting, set `yield_mount = false`
under `[package.metadata.pax.web]`. An embedded host can override it with the
`yieldMount` option to `init_web`. The former `pax_mount_yield` query switch is
no longer read. A standalone application loading screen always uses
incremental mounting. Deferred panels and routes have their own schedules.

With a [standalone application screen](components-composition.md#loading-the-web-application),
the loader and main application have separate clocks and reactive graphs.
By default, the main clock stays paused until mounting completes.
`loader_exit = "first_viewport"` lets the main WebGPU application advance
once the initial viewport is ready. If a route reserves time with
`before_exit_ms`, nearby mounting proceeds while the main clock stays at
zero until the loader starts its exit. Mounting can continue for up to `loader_prep_headroom_ms`
(default 200 ms) after the exit before input opens. A document can
[choose preparation time before and after the exit by route](components-composition.md#loading-context-components-experimental).
Before the first scroll, the scheduler uses the revealed viewport to
[prioritize nearby content](scrolling-viewports.md#large-collections-and-practical-checks) that a single gesture
could expose. An on-time frame can lend spare time to mounting. A late
refresh can use the remainder of its 8.33 ms interval. Pending input takes priority.
Without a standalone screen the initial application mount includes the
ordinary root and its controls. A [route indicator](routing.md#preparing-a-destination)
can then accompany the first destination inside its outlet while the rest
of the app accepts input. The `init_web` Promise waits for the application's
initial mount and presentation. A deferred panel or route can finish later.
Aborting the signal cancels initialization.

When a Web mount recovers from zero width or height, the host accepts its
restored size immediately so drawing can resume.

Layout can change as text measurements, fonts, and deferred children become
available. Derive responsive sizes from reactive bounds rather than copying
them in per-frame handlers. Startup slices do not repeat `@mount`, `@tick`, or
`@pre_render` on existing nodes. Custom measurement code should use
`NodeInterface::measured_size_property()` and wait for `Some(size)`, rather than
treating provisional layout bounds as measured content.

A vertical autosizing Stacker can use measured content to place later rows
during first-viewport mounting. In the parent’s mount handler, use
`ctx.declare_row_height("authoring_row", "authoring_content")` for a row
and measuring stack in the same template, or
`ctx.declare_projected_height("preview_row", "content_stack")` when the
measuring stack belongs to a slotted component. Keep the ordinary height
binding and padding. Known row sizes in `Stacker.sizes` let the scheduler
leave their unrelated descendants queued while measuring earlier rows.

On the WebGPU first-viewport path, newly added native text and canvas artwork
can appear on different frames while a component is mounting. Once presented,
placement and hit geometry follow the displayed scene. Wrap a card in one `Link`
to let clicks on a displayed child bubble to it. Once the visible tiles are
ready, offscreen redraws can wait until after publication. For example, when a
strip light moves across a shelf, the WebGPU renderer updates tiles whose
materials respond to the change. A tile entering view uses the current lighting
even if the light moved while the tile was offscreen. An ordinary frame can
publish as soon as its required pixels, native updates, and hit geometry are
ready. After publishing a late frame, the host gives the browser a chance to
paint it before publishing its successor. Slow fonts, required
measurement subtrees, and expensive mount handlers can still delay readiness.
Incremental mounting is not a strict frame-time guarantee.

Custom containers can describe startup dependencies through the experimental
[startup planner API](api/internal/pax-runtime/engine/startup/plan.md).
See [loading context components](components-composition.md#loading-context-components-experimental)
for loader configuration and its presentation contract.

## One scene, multiple surfaces

Drawn geometry and native elements share Pax layout, transforms, and ordering.
Their presentation is divided across graphics surfaces and platform-owned
elements. The compositor coordinates those pieces, including the places where
clipping, scrolling, and overlap cross surface boundaries.

Flat and 3D elements share this scene. The runtime projects spatial geometry
for drawing, native placement, and input. See [2D and 3D](2d-and-3d.md) for
authoring and current composition limits.

For example, a Rectangle can be drawn into a graphics layer while a Textbox
is a browser control or Apple-native view. The runtime sends the native
element its required updates; user input returns through the chassis to the
runtime and application handlers. The platform still handles native concerns
such as editing interactions and input-method behavior.

On WebGPU, Pax requests GPU completion as it submits the batch, before
requesting each tile bitmap. The browser publishes updated canvas pixels, native elements, and
hit geometry together once the required drawing is ready. A layer wholly outside
the viewport can still be waiting for its first surface. A tile that scrolls
into view becomes part of the next viewport’s readiness check. A slow frame can
leave a button and its drawn backplate at their previous position longer;
the button still accepts input at that displayed position. Handlers can read
newer application state while the GPU finishes the displayed update.
Native scrolling continues to move the content, and Pax receives the latest
sampled position on its next application tick.

The Vello CPU fallback presents raster updates through Canvas2D. On macOS,
native view updates are applied during the chassis frame cycle before GPU
submission. Presentation details differ by target even though the scene and
reactive model are shared.

This division preserves useful native behavior, while making backend and
element type important when choosing an effect. An effect supported on drawn
geometry does not automatically support a native control or every form of
text and image rendering. The detailed boundaries belong in
[Compositing and Effects](compositing-effects.md) and
[User Interface Controls](user-interface-controls.md).

### Rendering backends

Web builds try **WebGPU** by default. **Vello CPU** is the software fallback
when GPU initialization or the required canvas presentation is unavailable.
Renderer selection finishes before application mounting. Native browser text
and controls remain native on either path.

Use these URL options to test a backend:

| Option | Behavior |
| --- | --- |
| `?pax_renderer=auto` | Normal selection, with CPU fallback |
| `?pax_renderer=gpu` | Require WebGPU; initialization failure rejects startup |
| `?pax_renderer=cpu` | Use software rendering |

The `cpu` feature on `pax-kit` selects CPU by default for web builds; a URL
override takes precedence. `@gpu` and `@cpu` identify the selected renderer in
templates. Selection lasts for the session: a later device loss does not
automatically remount the app on CPU. Check renderer logs for startup failures.

Web vector surfaces target the display's pixel density at their presented scale.
Large scroll panes use bounded tiles; see
[rendering density](scrolling-viewports.md#rendering-density). CLI web builds
also enable WebAssembly SIMD; [web build profiles](developer-workflow.md#web-build-profiles)
covers browser requirements and custom compiler flags. The former `piet`
feature and adapter have been removed.

Apple-native targets use GPU rendering alongside native views. A web build in
Safari and a native iOS build take different platform paths, even on the same
phone. Test the destination your users will use. Effects, surface limits, and
rendering costs differ by backend; see
[shader effects](shaders-gpu-effects.md#enable-shader-containers) for GPU-only behavior.

Low-level hosts can render into a persistent GPU texture through
[`RenderBackend::to_texture`](api/internal/pax-gpu/render_backend.md#to_texture).
That texture contains drawn content; native widgets remain platform-owned.
The host owns synchronization and composition. This API alone does not provide
a complete platform target.

### Viewports and large collections

Clipping and culling can reduce the drawing submitted for content outside a
viewport. Scroller surfaces can also be tiled to limit the backing surfaces
needed for a large scrollable area. These are rendering optimizations.

The repeated component instances, properties, and application data still
have their own cost. Putting a large `for` loop inside a Scroller does not
automatically turn it into a virtualized list. Check node count and state
work as well as what is visible. [Scrolling and Viewports](scrolling-viewports.md)
covers content measurement and practical collection limits.

## Debug and release

The CLI embeds an editable JSON manifest in debug and `--optimized-dev`
cartridges so the runtime can apply `.pax` edits. Release builds embed a compact
binary manifest. At startup the cartridge decodes it into the same component
definitions, bindings and timelines. No separate manifest download is needed.

On the Web, an optional [standalone screen](components-composition.md#loading-the-web-application)
and the application each carry their own manifest. Both use the same build mode.
In release and profiling builds the compiler can also partition component
definitions at [split panels and routes](components-composition.md#loading-code-on-demand).
The application installs them into its existing runtime as needed.
Web `build --profiling` uses the release representation. Release builds disable
hot reload. Changes to Rust application logic require rebuilding in either mode.
See [Developer Workflow](developer-workflow.md#hot-reloading) for the development loop.

From your project directory, build the web release with:

```sh
pax-cli build --target web --release
```

Test the resulting application in addition to the debug session. Use the
release output when measuring shipping performance or download size. The
CLI reports bundle statistics, but those figures do not describe every
asset or network request your application may load. Include images, fonts,
scripts, and other resources when assessing the complete experience.

For investigating Wasm size, the CLI also offers `build --profiling` on web,
which produces an optimized build with Wasm names retained for size analysis.
This is a size-investigation mode, not a runtime frame profiler. Measure the
ordinary release build for the shipping comparison.

## Inspect an update in a working example

The repository's `examples/fixtures/increment` app has a useful pair of behaviors:
clicking its rounded rectangle changes the count and starts a rotation, while
a `@pre_render` handler continuously changes the rectangle's color.

From a Pax repository checkout, start it with:

```sh
pax-cli run --path examples/fixtures/increment --target web
```

With that session running, use another terminal in the same checkout:

```sh
pax-cli dev inspect tree --path examples/fixtures/increment --max-depth 3
pax-cli dev logs --path examples/fixtures/increment --limit 50
```

The tree shows the running instances behind the template. The log command
reads messages captured by the development session; a quiet session can
return no entries. To include renderer selection, add `?pax_log=info` to the
local application's URL and reload it, then run the log command again.
The default debug logging level includes warnings and errors. You can also
read these diagnostics in the browser console. These commands help establish
what is running; they do not measure the time spent inside each part of a frame.

Open `src/lib.pax` and `src/lib.rs` inside the example and follow a click:

1. The Group binds `@click` to `increment`.
2. The handler updates `num_clicks`, which feeds the Text's expression.
3. It starts an eased transition on `current_rotation`, which feeds the
   Group's `rotate` property.
4. The rotation settles, but `handle_pre_render` keeps updating `ticks`.
   The Rectangle's fill depends on that value, so its color keeps changing.

This app intentionally remains animated. To understand activity after an
interaction in your own application, follow the same trail: event handler,
property dependencies, active motion, and per-frame handlers.

## Read more

- [State and Properties](state-properties.md): reactive values and dependency
  management.
- [Compositing and Effects](compositing-effects.md): graphics layers, native
  elements, and effect boundaries.
- [Scrolling and Viewports](scrolling-viewports.md): content extents,
  scrolling, and collection costs.
- [Getting Started](getting-started.md): workstation setup, commands, and
  build output.
- [Developer Workflow and Tools](developer-workflow.md): hot reload,
  inspection, screenshots, and local reference.
- [Public API reference](api/index.md): Rust types and methods.
