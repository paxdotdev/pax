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

One repeated element in a template can produce many nodes in that tree. A
conditional can mount or remove a branch as its condition changes. Slots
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
and [application setup](event-handling-rust.md#application-setup) for ownership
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

A loader-free app that needs synchronous mounting can set `yield_mount = false`
under `[package.metadata.pax.web]`. An embedded host can override it with the
`yieldMount` option to `init_web`. The former `pax_mount_yield` query switch is
no longer read. A configured loading screen always uses incremental mounting.

With a [loading screen](components-composition.md#loading-context-components-experimental),
the loader and main application have separate clocks and reactive graphs.
By default, the main clock stays paused until mounting completes.
`loader_exit = "first_viewport"` starts the loader's exit once the initial
viewport is ready. On WebGPU, the main application can then advance while
remaining content mounts; input is released when the loader's exit finishes.
Without a loader, input waits for full mounting. The `init_web` Promise waits
for mounting and initial presentation; aborting its signal cancels initialization.

Layout can change as text measurements, fonts, and deferred children become
available. Derive responsive sizes from reactive bounds rather than copying
them in per-frame handlers. Startup slices do not repeat `@mount`, `@tick`, or
`@pre_render` on existing nodes. Custom measurement code should use
`NodeInterface::measured_size_property()` and wait for `Some(size)`, rather than
treating provisional layout bounds as measured content.

On the WebGPU first-viewport path, newly added native text and canvas artwork
can appear on different frames while a component is mounting. Once presented,
placement and hit geometry follow the displayed scene. Slow fonts, required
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

On WebGPU, the browser publishes updated canvas pixels, native elements, and
hit geometry together once the required drawing is ready. A slow frame can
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
[shader effects](compositing-effects.md#experimental-shader-containers) for GPU-only behavior.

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

Debug builds include richer program metadata and support `.pax` hot reload.
Release builds optimize the compiled application and bake its declarative
program into the artifact, with hot reload disabled. Rust application-logic
changes require rebuilding in either mode. See
[Developer Workflow](developer-workflow.md#hot-reloading) for the development loop.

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

## Measure the question you have

Separate startup, interaction, continuous motion, and resting-state work.
They can have different causes and require different checks:

- For a slow initial load, inspect resource requests and decoding, executable
  size, and scene initialization. Compare a cold load with a warm one.
- For an expensive interaction, reproduce one action and inspect the state,
  layout, and mounted-node changes it causes. Use the browser's performance
  tools or the target's native profiler to measure where time is spent.
- For motion or scrolling, test realistic content, nested surfaces, and
  representative devices. Note the target, renderer, viewport, and build mode
  alongside the result.
- For unexpected activity after the interface settles, look for active
  transitions, clock-dependent expressions, and per-frame handlers. Distinguish
  ordinary frame scheduling from repeated application or rendering work.

Screenshots and event driving are useful for repeatable behavior checks.
They do not establish frame rate, memory use, or accessibility. Keep those
measurements separate, and compare the same workload before and after a
change.

### Web startup attribution

For a slow incremental mount, reload with `?pax_startup_profile=1`.
This opt-in capture works in debug and release web builds with resumable startup.
A configured loading screen already enables resumable mounting. The flag does
not change the work budget, publication gates, or lifecycle ordering.

After mounting completes, inspect `window.paxStartupProfiles` in the browser's
developer console. Loader and main applications have separate entries; the
latest eight completed captures are retained across mounts and retries. For
example, export them from Chrome DevTools with:

```js
copy(JSON.stringify(window.paxStartupProfiles, null, 2))
```

Reports group mount work by template component and node type, and separate
construction, binding, lifecycle handlers, and reactive work. Use phase
`self_ms` to examine a phase without counting its children twice. Nested
phase and evaluator timings overlap service totals; do not add them together.

These captures measure startup CPU work, excluding host scheduling waits,
native measurement, and GPU execution. Failed or cancelled mounts do not
produce completed reports. Profiling adds overhead, so compare against a run
without the flag and distinguish first visible content from full mounting
and input readiness.

### Native render phase timings

For native debug or release builds, launch the app process with
`PAX_RENDER_TIMINGS=1` to emit aggregated `[PaxRender]` diagnostics approximately
once per second. This flag is off by default and has no effect in WebAssembly.
For an installed simulator app, for example:

```sh
SIMCTL_CHILD_PAX_RENDER_TIMINGS=1 xcrun simctl launch --console-pty \
  <simulator-udid> <bundle-id>
```

The report separates runtime rendering, lighting, preparation, GPU encoding,
submission, and presentation calls. Each phase reports
`count/total_ms/avg_ms/max_ms`. Nested timings overlap, and one render call can
flush several surfaces; phase counts are not displayed-frame counts.
`[PaxRenderTiles]` adds tile reuse and image-upload counters.

These are CPU wall-clock spans, including waits inside the measured calls.
They do not measure GPU execution or physical display timing, and exclude
chassis work such as native-view updates. Simulator results do not establish
performance on a physical device. Relaunch without the flag after measuring.

Windows and Linux have additional adapter diagnostics for startup, callback
work, and graphics resources. Consult the
[Windows host guide](https://github.com/paxdotdev/pax/tree/main/pax-host/native/windows)
or [Linux host guide](https://github.com/paxdotdev/pax/tree/main/pax-host/native/linux)
for their options and measurement limits.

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
