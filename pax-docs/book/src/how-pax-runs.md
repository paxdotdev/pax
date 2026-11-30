# How Pax Runs
<!-- summary: Follow a Pax program from source to a running scene, and understand where update and rendering work happens. -->
<!-- tags: runtime, compiler, cartridge, chassis, rendering, performance, debug, release -->

A Pax application has a reactive scene behind the interface you see. Its
properties carry values, its component instances organize the scene, and its
platform integration brings together drawn content and native controls.
Understanding those pieces helps you explain an update, investigate a slow
interaction, and choose what to measure before shipping.

The same core model runs on web, macOS, iOS, and iPadOS, and underlies the
[Windows/Linux alpha](targets-build-deploy.md#windows-and-linux-desktop-alpha)
and [experimental Android](targets-build-deploy.md#experimental-android) hosts.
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
target: WebAssembly for the browser, or native code for Apple targets. The macros
analyze the Rust source and templates selected by that target's configuration,
then generate program data describing templates, bindings, events, and timelines.
`pax-cli` handles asset packaging, web serving, hot reload, and Apple deployment.
On macOS, ordinary `cargo run` runs the native application directly, without a
preceding CLI build or a development server. `init!` initializes within that
process; it never selects or launches another development target.

Reusable component libraries supply the source configuration selected by their
own compilation, including dependency features and custom `cfg` values. A library
can live in a different Cargo workspace: macro expansion does not resolve or
fetch that workspace's unrelated dependencies. This works with ordinary Cargo
path dependencies and does not require an application `build.rs` or CLI setup.

You may encounter the word **cartridge** in build output or engine code. It
names the application-specific part that connects your program to the shared
runtime. `runnable!` generates this connection during compilation; you do not
maintain a cartridge file by hand. On Apple platforms it remains a separately
linked library, which a Rust launcher or an existing host can mount. See
[entry and mounting](targets-build-deploy.md#entry-and-mounting).
Build for each destination target—there is no single executable
cartridge file that you can interchange between a browser and an iOS app.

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
are useful distinctions when the visible scene contains more—or fewer—nodes
than you expect from counting tags in a file.

Instances share immutable settings definitions and prepared selectors from
their runtime template. Property definitions are prepared on the first selector
match or inline binding, then reused for that template. Unmatched selectors and
unused template bindings do not prepare property columns. Selector matches,
conditional values, and reactive bindings remain specific to each node; imported
expressions still use their provider's scope. This sharing applies to both
development and release builds. Template replacement, including hot reload,
starts with fresh definition caches while
preserving the [settings precedence rules](template-language.md#imported-settings).

Before mounting an ordinary template node, the runtime allocates stable property
slots and binds its settings. For fresh common-property slots, omitted settings
leave the unset defaults in place without a second binding operation. Conditional
settings still receive reactive bindings, even when initially inactive. Later
settings changes or reloads still clear removed values. This optimization applies in
both development and release builds and does not defer lifecycle handlers.

Compiler-created `if`, repeat, slot, and router nodes also allocate their property
slots before binding structural expressions. Initial mounting binds those inputs
once. Imported-settings refresh does not recreate these transport nodes or their
parent-layout bindings; their expressions continue to observe changes in the
containing component. Explicit template replacement still installs new structural
expressions. This applies to both development manifests and release-baked programs.

When imported settings change on an ordinary node, the runtime compares ordered
shared definitions and their provider scopes, then applies a sparse `SettingsPatch`.
Omitted properties keep their existing bindings; removed definitions receive an
explicit reset. An empty Patch avoids rebuilding the node's scope and listeners
or invalidating its layout and drawing. This compares binding definitions, not
current values, so conditions, `@base`, and reactive provider updates remain live.
Full template reloads, custom initialization, store-provider alias changes, and
local-scope timelines retain their existing full binding or recreation paths.
Dynamically assembled timeline-selector definitions are conservatively rebound.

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

When only the renderer subscribes to canvas placement, queued placement work
runs after ordinary layout effects. A synchronous geometry read still resolves
the current pose immediately. An additional reactive subscriber keeps eager
placement notifications.

Native Button and Mask updates, occlusion's private placement and clip
calculations, and placement tracked only for the hit index also wait for
ordinary effects in the current drain. Nested containers can update their
child frames before the button emits its transform, the Mask publishes its
clip, or the runtime checks coverage and hit bounds.
A live raycast during layout still queries the current geometry. Input routed
against a displayed frame uses that frame's hit targets.
Native text measurement can supply a size that affects layout, so it continues
to participate in layout settlement.

Before returning native updates for a frame, the runtime settles geometry and
compositing assignments together. If assigning layers triggers effects that
mount more nodes, it reconciles again without advancing time or repeating
lifecycle handlers or viewport observations. An ordinary settled frame needs
no additional reconciliation. If the scene still changes after 16 compositing
passes, the tick fails instead of publishing an incomplete scene. This can
indicate a reactive cycle or an unusually deep chain of mounts triggered by
compositing; ordinary template nesting does not itself consume these passes.

The consequences depend on what changed. New text can require a native text
update and measurement. A different width can change descendant layout. A
new fill can mark drawn content for rendering. Changing an `if` condition
can alter the mounted tree and its event registrations.

Pax tracks dirty nodes and layers so unchanged drawing can be reused or
skipped. The GPU path retains rendering data, and the runtime can avoid a
canvas rendering pass when there is no canvas work pending. Native elements
receive their own updates through the chassis.

The runtime's GPU renderer admits at most two unfinished application frames per shared
device. Layers, tiles, and cooperative rendering slices of the same frame share
one allowance, retained until its latest submission completes. If both frames
are still running, drawing waits without blocking the host thread
or consuming pending scene changes. Input, application ticks, and native updates
continue. The next admitted frame reads the latest settled scene instead of
replaying a backlog of intermediate animation states. This applies in debug and
release GPU builds; the CPU renderer does not use this GPU limit. It bounds queued
work, not the cost of a shader or the time needed to finish one frame, so an
expensive effect can still reduce the displayed frame rate. Elapsed-time
animations keep their duration even when intermediate visual states are skipped.

The runtime retains scene geometry independently of canvas residency. Paint
bounds and occlusion bounds have separate indexes: a primitive's stable occlusion
shape can exceed the portion it currently paints. Native
occlusion uses those indexes after layer and clip membership have settled;
a structural rebuild constructs each native mask from that completed geometry,
using the same query path as an incremental update. A window resize refreshes
viewport-clipped container bounds even for fixed-size containers. The compositor
retains layer ownership and paint order while the mounted scene and its clipping
structure stay the same. A responsive branch that enters or leaves the scene
triggers the usual structural checks. Ancestor scroll placement
is a reactive value shared by descendants, including native presentation offsets
and page-scroll delegation. Reading it after a property write observes current
placement without waiting for a frame or traversing the ancestor chain again.
Clip owners retain local paths separately from their placement, so moving a Frame
or changing its opacity does not rebuild its local clip shape. Local layout and
local 3D pose are retained separately from ancestor/world pose: rotating a group
composes new world matrices without reevaluating descendant flow measurement or
rebuilding their local spatial matrices. Moving bounds update spatial-index cells
only when their grid membership changes; exact query bounds stay current.

In builds with the `3d` feature, the standard Image, Rectangle, Ellipse, Line, Path,
Ellipsoid, and opaque Cuboid body also separate content effects from inherited
movement. A local pose change schedules its affected subtree once at the settled
geometry boundary. Each render root observes viewport motion directly and
propagates it to its descendants. A child whose own layout changes on resize
also observes its new local pose. Moving a parent therefore preserves unchanged
local paint geometry and avoids rerunning each child's paint-content effect. Components and
control-flow nodes use the same placement notification path; no author-specified
grouping is needed. Local content edits and resizing still invalidate their
respective caches. An Image reuses its loaded pixels when its parent moves or
its fit changes. A synchronous placement read during layout sees the current pose.

The GPU renderer retains local fill and stroke commands for Rectangle, Ellipse,
Line, and Path. When one of these nodes moves, it can replay those commands
with the current placement, clip, lighting, and opacity. A single solid-color
fill or stroke can also reuse its prepared GPU drawing operation. Paint or shape
edits and resizing produce a new local paint revision. These caches apply per
node and per resident drawing. During tile replay, the renderer checks a
bounded drawing's coverage before resolving the placement and depth it needs
to draw. A drawing that moves out of a tile still retires its old pixels.

For opaque convex solids the runtime indexes conservative bounds. Picking and
native masks request exact projected triangles for candidates at their current
pose. When the bounding box crosses a camera clip plane or the projective
horizon, the runtime falls back to clipped geometry. The opaque depth path can
compute the depth range of an unclipped mesh without building its silhouette.

In an orthographic view, opaque Cuboid bodies under a common placement host
can keep a tile index in that host's coordinates. Moving the host changes the
mapping from a canvas tile into that index. Editing a body's own pose or size
updates its entry. On web WGPU, damage includes bodies already drawn on a
resident tile and bodies entering it at the current pose. Evicted tiles record
the latest pose when they return. A nearly edge-on view uses a conservative
scan, and perspective views use projected bounds. Each body keeps its own
geometry for picking and native occlusion.

WGPU stores opaque solid poses and materials in pages of instance records.
Consecutive slots using the same mesh, clip state and depth mapping can share an
indexed draw. Each composition uses an immutable depth mapping. Changing one
solid's depth can change that mapping without uploading its neighbors' poses.
Picking and native masks continue to use the individual projected solids.

Custom primitives opt into placement reuse through
`InstanceNode::supports_retained_motion` and
`ExpandedNode::canvas_placement_dependencies`. Their content dependencies must
cover every input that changes local paint. Primitives whose local and world clip
hooks always return `None` can also return `false` from `may_supply_clip` to
avoid subscribing to clip placement. Dynamic clip providers use the default.
World placement and native coverage still update before rendering.

Ordinary affine canvas content inside an allocated Scroller surface also keeps
its paint placement in that surface's local coordinates. Moving or rotating the
whole surface does not re-record unchanged Rectangle, Ellipse, Line, Path, or
Image drawings or rebuild their local paint bounds. Frame clips inside the
surface use the same boundary. Content edits, local movement, resizing, and
clip changes still invalidate affected drawings. When an affine Scroller owns
its canvas, resizing its viewport or content pane refreshes the visible area
without marking every descendant's drawing dirty. Children whose own dimensions
change still repaint. A Frame whose native clip and canvas share a Scroller
compares the clip in that Scroller's coordinates, including through component
wrappers. It observes the canvas transform separately whenever the clip uses
a different surface or needs projected geometry. Moving between surfaces
updates that dependency even when the transform coefficients stay the same.
Flat lighting follows the surface's world transform without baking that
transform into every drawing.
Camera-controlled or spatial placement, detached captures, and presentation flights keep
world-dependent placement notifications so drawing can resume after a viewport jump.
Shapes using local occlusion coverage inside an isolated Scroller switch to
world-space coverage when their group tilts out of the plane. Flattening the
group restores local coverage even if the compositor rebuilt the scene during the tilt.
While a hit target or occlusion shape uses scroller-local coordinates, its placement
tracks the owning scroller and local transform. An ancestor's world transform can
then change without waking that placement check. Occlusion also observes the
local clip path while this placement is valid. Moving the clip outside the
scroller or tilting it into 3D switches observation to the projected path.
Surface-local paint requires a separately allocated surface. On any surface,
moving an ancestor leaves a node's canvas placement pending if it has no
listener or geometry observer. A direct read resolves the current coordinates
synchronously. Adding the first listener resumes queued updates.

Ordinary affine native Text and Frame clips also retain placement in their nearest Scroller's
content coordinates, independently of canvas surface allocation. Moving that
host does not send a new transform or clip path for every unchanged descendant. Content,
style, and measurement preparation are separate from placement. Native Text uses
local layout bounds for wrapping, and Frame uses them for its clip dimensions.
A primitive can subscribe to `ExpandedNode::presentation_bounds()` for these dimensions.
During an animated transfer the binding follows the size of the presented footprint.
When a Text or Frame needs world placement, its native transform follows the
current world pose and camera. A perspective camera also accounts for ancestor
scroll displacement before projection.
The web and Apple chassis resolve these placements within their existing
native hierarchy, preserving mixed text/control ordering and Frame clips.
Spatial, camera-controlled, detached, and flight placements retain world updates.
Other native controls still receive world placement. Inside an isolated, clipped
Scroller surface, standard local geometry also retains hit bounds and native
occlusion coverage across host-only movement. Pointer queries enter the current
host chart; world-space geometry consumers resolve the current pose on demand.
Internal clip edits, content edits, and resizing still repair affected records.
Outside a scroller-owned canvas, including fixed navigation in an `Overlay`,
moving a vector continues to invalidate its retained paint placement on every
position change, including when it slides into or out of the viewport.
External clipping is enforced at the native host boundary; escaping content,
shared layers, and world-dependent custom primitives remain conservative.
Container presentation and external overlaps can still require work. These optimizations are shared by
debug and release builds; they are not subtree virtualization or a promise of
constant total frame cost.

Mounting an ordinary affine clipping Frame on an existing render layer retains
the surrounding scene's coverage. Its descendants inherit the new clip, and
the engine checks overlapping native masks in the same tick. When attachment
and settings changes can be traced to mounted nodes, structural validation
follows their ancestry and reuses the recorded topology of unaffected siblings.
Changes with unknown origins still require a scene-wide check.
Transfers between existing clipping and presentation domains repair the moved
subtree's layer/container membership and both its former and current overlaps.
Unrelated coverage remains retained. Overlay entry, return, and animation-flight
handoffs preserve the normal camera and clipping rules; reuse does not bypass
invalidation. Container presentation follows native Scroller ancestry
even when that Scroller has no vector clip path. Changes to scroller-layer
allocation, escaping content, or unsupported structural shapes retain the
conservative full reconciliation path.

With `3d` enabled, perspective picking, local-coordinate conversion and native masking also
reuse per-instance projections, inverses and depth planes. The runtime compares
retained world geometry, camera and scroll inputs before projecting. These records
retain the camera's original clipping equations across coordinate changes and
retire when the instance unmounts. Ordinary affine queries do not allocate those
perspective records. Builds without `3d` use affine placement and omit the
spatial projection records. Input eligibility and paint opacity remain
separate policies.

Screen-point queries use a separate input index, including layout-only nodes.
Primitives prepare immutable rectangles, paths, or posed meshes; exact tests
consume those values without live-node callbacks. Unbounded coverage remains a
candidate in the same index. Settled queries visit candidates and their clipping
ancestors, and unchanged queries reuse hit geometry. During startup or pending
reactive work, the facade prepares shapes on demand through an uncached traversal;
it does not drain effects or advance a frame. See
[primitive input geometry](primitives.md#input-geometry) for the author contract.

Affine input bounds are indexed in retained coordinates, grouped by their
enclosing scroller. Scrolling transforms the pointer query into each group's
coordinates rather than rebuilding every descendant's bounds. Standard local
primitives also retain those bounds when the host moves or rotates. Nested scrollers
compose their transforms; exact clipping and hit tests retain their normal
semantics. Layout, shape changes, and reparenting still invalidate the affected
geometry or membership. Perspective input remains projection-aware: scrolling
before projection can change a descendant's screen footprint and requires
refreshing it. This optimization belongs to the shared runtime, not a web-only
input path, and does not change event frequency or cancellation policy.

Native masks retain dependency plans before mapping paths into a control or
serializing SVG. An unchanged plan performs neither operation; an opacity-only
change reuses mapped geometry, although the chassis may still rerasterize the
mask. The existing native-mask message format is unchanged. With `3d` enabled,
2D placements inherit a certified support plane through the render-parent
chain. A local tilt, depth offset, or camera starts a separate support. This lets
several controls on one face share an opaque solid's front coverage without
merging their bounds, clips, opacity, or mounted identity. Geometric relationships
retain the camera's original clipping equations and computational viewport.
Native plans and solid/support coverage have a combined ceiling of 4,096 entries
and 8 MiB of charged retained data, split equally between the two caches. An
oversized result is used without retention; eviction changes work, not coverage.
Fully opaque solid-color canvas compositions resolve planar/solid intersections
with hardware depth testing, retaining topology and updating small pose/depth
parameters. Strictly separated depth intervals can form independent composition
groups, so unrelated translucent page paint does not disable that path. This path performs no GPU readback and does not change native masks
or publication timing. Transparency, gradients, images, masks, effects, and
capture scenes retain the ordered compositor; see
[spatial depth composition](layout-responsiveness.md#rotating-flat-surfaces-in-3d).
In that fallback, GPU solid/plane coverage uses the same runtime-owned relation budget. Tile
charts keep their computational viewports and original camera clipping distinct;
dropping a tile retires its relations. The GPU retains only weak coverage
dependencies beside its stencil resources, so unchanged geometric plans avoid
retessellation during paint and opacity updates. Plane partitioning, stencil
execution, and bounded fade composition remain backend responsibilities.
When a solid occludes part of a planar element, WGPU restricts stencil writes
to the element's paint bounds on each tile. The same projected silhouette
determines occlusion on both sides of a tile boundary. Within a tile, WGPU
checks larger solid masks first. It can skip a second mask when that solid's
projected bounds miss every region where the first mask still lets the element
paint. The check uses the current clipped triangles, including openings that
appear when a camera, mesh, or hard clip moves. Projected faces cut by a tile
share the exact coordinate of that edge, including at corners. The renderer
builds the mask's outer contour beyond both the tile and the projected faces.
The tile attachment clips the result to its actual extent. Together these keep
background pixels covered as a solid rotates across adjoining tiles.
Projected solid bounds and depth ranges are retained with each immutable
projection. For an intact convex solid, the mask in front of a receiving plane
is the convex hull of the front vertices and the mesh edges' intersections with
that plane. Camera or viewport cuts use the surviving surface triangles so
openings stay visible. Small orthographic
ellipsoids can select a lower shared mesh detail level using a bounded geometric
error estimate; see [opaque curved solids](layout-responsiveness.md#opaque-curved-solids).
On web, opacity patches update existing SVG paths and clip groups; Apple reuses
parsed mask geometry while rerasterizing changed pixels. This resource reuse
does not alter the native transparency approximation.

Custom `InstanceNode` implementations can provide conservative local occlusion
bounds through `resolve_local_occlusion_bounds`. The default is unknown, so
custom shapes remain candidates and their exact occlusion hooks still run.
An implementation that supplies bounds must invalidate coverage when its shape
can grow beyond them. Paint bounds and hit shapes do not supply this contract.
The independent `local_occlusion_path_is_retained` opt-in permits retaining the
exact local path until coverage is invalidated. It requires invalidation on
**every** path change, including changes inside unchanged bounds. Standard
Rectangle, Ellipse, Line, and Path implement this contract; other custom hooks
remain live by default. A further `local_occlusion_path_is_placement_independent`
opt-in retains the shape across world-pose and opacity changes. Rectangle,
Ellipse, and Path use it: the broad phase transforms conservative local bounds,
and only native-mask candidates project their exact paths at the current pose.
Nested shape edits, such as rectangle corner radii, invalidate the retained shape.
Repeated stroked Paths can share an immutable CPU outline when their resolved
local curves, fill visibility, and ordered stroke widths, caps, and joins match.
Each instance keeps its own placement, opacity, and hit geometry. Changing one
instance’s shape leaves the other instances’ contours intact.
This reduces CPU preparation without changing canvas/native publication timing
or introducing delayed masks.

The GPU renderer retains independent transforms and opacity values for scenes
with more than 480 transformed drawing operations. It stores transforms and
geometric clips in small uniform-buffer pages that grow with scene demand,
including on the browser's conservative GPU limits. The page size is an
internal batching detail, not a limit on the number of elements you can author.
Moving or fading retained vectors can reuse their geometry; a draw spanning
multiple transform pages is split while preserving paint order. Memory and
rendering cost still grow with the scene, and ordinary visibility culling does
not unmount nodes or release their retained identities. Removing nodes makes
their slots available for reuse. This behavior is shared by debug and release
GPU builds; it does not change the Vello CPU renderer.

Surfaces using the same GPU context share immutable mask and mesh-gradient
pipelines and neutral fallback textures. Each surface still owns its mask
results, gradient pages, and mutable drawing state, so resizing or animating
one surface does not overwrite another's pixels. Creating a new scroll tile
therefore reuses that setup, but still requires its own backing storage and
rendering work before its content is ready.

The GPU backend explicitly releases retired multisampled color and stencil
attachments when a surface is resized, evicted, or shut down. Attachments still
used by encoded commands remain valid until those commands are submitted or
discarded; submitted GPU work does not require a CPU completion wait. Reusable
tiles and capture targets keep their attachments. This policy is shared by
native GPU and WebGPU builds and avoids relying on browser garbage collection
to reclaim retired attachment storage. It is not a cap on total application or
browser memory, nor does it change pixel density, antialiasing, or warm regions.

Low-level renderer integrations receive a `CommandBatch` from
`take_pending_command_buffers()`, rather than a raw command-buffer vector.
Combine batches with `CommandBatch::append`, submit through the renderer, and
perform the existing submission cleanup. The batch carries the attachment
leases with the commands, including when several surfaces share a submission.
Custom runtime backends can implement `RenderContext::begin_render_turn` and
`end_render_turn` to participate in nonblocking admission; the defaults always
admit work. A successful begin must have a matching end, and nested rendering
must share the outer admission. Cooperative slices pass the same application
identity and tick epoch so they can finish all layers of an admitted frame.
Direct `pax-gpu` integrations can check
`GpuContext::render_queue_ready` before encoding and call `finish_render_turn`
after submitting each slice, using the same `RenderFrame` identity for every
slice of that application frame. Standalone low-level submissions
do not automatically acquire a runtime frame budget.

When the last visible surface consumes the remaining budget, the WGPU backend
can finish submission in that same turn. Outstanding initialization, replay,
or visible drawing keeps ordinary rendering pending. The web host waits for
GPU completion before publishing the frame’s canvas pixels, native updates,
and hit geometry together. Custom backends can resume on the next turn to
establish that their visible work has finished.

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

Web uses cooperative rendering by default, placing browser task boundaries
between complete rendering units. It does not split application
ticks, reactive settlement, or individual inseparable drawing units. The shared
runtime owns work selection and correctness; the chassis decides when to resume.
Between application frames, the host observes native scroll movement to refresh
surface demand without publishing reactive scroll state. The next application
frame delivers the latest position before ticking, so preparing pixels does not
itself invoke scroll handlers and invalidate the scene it is about to draw.
See [cooperative Web rendering](scrolling-viewports.md#experimental-cooperative-web-rendering)
for accounting boundaries and limitations.

Keep expensive data processing and repeated no-op state writes out of
per-frame handlers when they are not needed. Use a reactive expression for
a value derived from other properties, and use the motion APIs for the
transitions they describe. Neither choice makes computation free, but it
gives the runtime explicit dependencies to work with. See
[Animation and Motion](animation-motion.md).

<a id="experimental-resumable-startup-on-web"></a>

### Resumable startup on web

Debug and release web cartridges mount incrementally by default. A loader-free
app that needs synchronous initial mounting can set `yield_mount = false`
under `[package.metadata.pax.web]` and rebuild. A custom JavaScript host can
override that setting per app with `init_web({..., yieldMount: false})` or
`true`. A configured loading screen always prepares its application
incrementally. Existing links can drop `pax_mount_yield`. For a project that
previously used `?pax_mount_yield=0`, move that choice to Cargo metadata or
the host option. The web host passes the resolved choice into either cartridge
initializer. Apple targets use their platform mount path.

The web host services mount continuations, reactive effects, and native patches
in regular MessageChannel tasks, sharing a 4 ms soft budget per call. Native
patches retain their order, and each batch drains before the engine produces
another. Ordinary tasks leave opportunities for font downloads and resize events
to deliver feedback during mounting. Browser animation frames publish
completed scene work. A service call does not itself advance the application
frame clock or repeat `@mount`, `@tick`, or `@pre_render` handlers. Wall time still
passes during ordinary initialization, so this does not pause elapsed-time animations.
When a [loading screen](components-composition.md#loading-context-components-experimental)
is configured, the loader and main application instead have independent clocks
and reactive graphs. By default the main clock stays paused and the loader
remains active over the prepared viewport until mounting completes.
`loader_exit = "first_viewport"` under `[package.metadata.pax.web]` starts its
exit as soon as that viewport settles. With WebGPU, the main clock can advance
as the loader exits and the host admits further mounts between foreground
frames. Other renderers keep the prepared entry pose until mounting completes.
Scrolling, application input, and accessibility are released when the loader's
exit finishes. The two rendering scenes are independent while sharing
the runtime's GPU device. Cooperative preparation and rendering share a 4 ms
allowance per animation-frame opportunity across these hosted applications;
an indivisible callback can exceed this soft budget.
The `init_web` Promise waits for mounting and the initial presentation gate;
aborting its signal cancels pending slices and rejects initialization while
cleanup proceeds.

Native patches can reach the browser between calls so hidden text can load fonts
and return measurements. Text responses retain their request-generation checks.
Viewport and initialized native scroll state also continue updating. A newly
created scroller begins reporting browser scroll feedback only after its initial
layout and authored scroll position have been applied. A yield between creation
and that update must not replace a nonzero starting position with the DOM's
temporary `(0, 0)` default. After initialization, normal browser scrolling remains
authoritative. Responsive layout should
derive from reactive bounds rather than copy them in `@pre_render`: startup
feedback does not rerun application lifecycle handlers. Application input is
queued with its existing recipients' mount lifetimes; removed or remounted
recipients are skipped. Browser default actions for queued input are suppressed
at capture time, and clicks on the unpublished background do not later target
new controls. Once input is released, the queue drains in order, one event per
host frame, including during background mounting; consecutive pointer moves may
be coalesced. Replaying input does not advance the paused animation clock.

The first preparation checkpoint prioritizes the initial viewport. Without a
loading screen, this checkpoint permits the first reveal described below. A
configured loading screen additionally waits for the initial visible surfaces
to be submitted before revealing that viewport underneath the active loader.
The rest of the scene mounts cooperatively. With a WebGPU first-viewport
loader, ordinary ticks can run while lower sections are still mounting.
Input waits for loader exit, or full mounting when there is no loader.
Loader exit follows the configured `loader_exit` policy; see its
[publication contract](components-composition.md#loading-context-components-experimental).
A node with a known
outer box entirely outside that viewport can defer its whole subtree; this
coarse heuristic does not search descendants for transformed visual overflow.
Unknown dimensions remain candidates for traversal. Mounted `Overlay`
contributions use their viewport bounds. Their pending
mounts remain tied to their authored owners even though they have no ordinary
render parent. An Overlay beneath an entirely deferred ancestor is discovered
when that ancestor mounts.
Child reconciliation invalidates layout membership at the affected parent;
changes to descendant hull values then propagate through their reactive
dependencies. Overlay and animated-move ordering use a separate viewport-order
signal, so the presence of an Overlay does not make ordinary child reconciliation
invalidate layout listeners throughout the application. The runtime retains
mounted Overlays in authored order across frames. Rotating a scene or reordering
siblings whose subtrees contain no Overlays reuses that list. Mounting, removing,
or reordering an Overlay contribution updates the order seen by the next
synchronous read. Moving content updates its old and new parents and its
projected-content consumers. A deferred child
finishing its mount also notifies its parent explicitly.
Selection continues recursively through visible containers: an autosized outer container does not by itself
require mounting its entire content. A start-aligned Stacker with a fixed cross
axis resolves a visible prefix, accepting native measurements before deciding
whether another child is needed. A child that already covers the viewport can
keep its trailing content deferred. If a following child is needed, the preceding
cell's main-axis extent determines its sibling's placement. When the viewport
starts partway through a stack, earlier intrinsic cells can still need
measurement, including overflow from children that participate in layout.
A fixed pixel entry in `Stacker.sizes` supplies the cell extent directly,
so its offscreen content can stay queued.
Centered, rotated, reversed, or cross-axis-measured flows conservatively require
complete content. Scroller's total scroll extent can grow as deferred content
mounts; it is separate from its viewport and child layout frame.

When a custom container feeds a child's size back into an ancestor, subscribe to
`NodeInterface::measured_size_property()` and wait for `Some(size)`. Layout bounds
can still be provisional and inherited from the parent while the child is
unmeasured. Treating those bounds as content measurements can create a feedback
loop, especially when adding padding. An autosize measurement can grow as more
content mounts; it does not by itself certify that the whole subtree is complete.

Components describe these dependencies through the experimental
`InstanceNode::plan_startup` hook. A `StartupPlan` combines a visible region,
exact measurement axes, and complete-subtree requirements. The scheduler owns
continuations, native measurement checkpoints, and mount-lifetime checks; it does
not identify component types. Mask forwards visibility into its content subtree
and requires its complete detached source subtree before first presentation.
A resolved empty alpha source hides the content rather than exposing it unmasked.

Rust components can register a planner in their mount handler with
`NodeContext::set_startup_planner`. For example, a component whose children must
all be available together can conservatively request them with:

```rust,ignore
use pax_runtime::engine::startup::StartupDemand;

ctx.set_startup_planner(|_node, plan| {
    plan.require_children(StartupDemand::complete());
});
```

More selective planners can forward the inherited request with
`plan.forward_children()` and add requirements for individual children with
`plan.require(child, demand)`. Requirements accumulate, and a complete-subtree
request cannot be weakened by a descendant. Planners describe work; they must
not mount nodes or invoke application handlers. Callbacks are scoped to the
current mount and retained for viewport feedback checkpoints until startup
mounting completes; use weak node references
in captures. This is an experimental runtime API, not a new template property.

A vertical autosizing Stacker can also have a row whose authored pixel height
comes from Rust feedback. For example, a preview host can take its height from
a content stack inside a slotted section. In the component that declares the
row, identify the two template IDs in its mount handler.

```rust,ignore
ctx.declare_projected_height("preview_row", "content_stack")
    .expect("preview_row projects a component with content_stack");
```

Here `preview_row` is the direct flow child, and `content_stack` is the intrinsic
height source inside the component passed into that row. The ordinary binding
publishes the measured height and any padding. On WebGPU with
`loader_exit = "first_viewport"`, later rows lend their current viewport priority
to the selected slot and the work needed to measure its contents. When one content
cell has a known height, express it in `Stacker.sizes` so its descendants can
stay queued while text in other cells wraps. A page can continue using its
reserved height during native feedback. In the browser, fallback-font dimensions
can update provisional layout while the requested native measurement waits for
the current fonts. The source height is exact after those responses pass through
the ordinary layout effects. Registration schedules mount work and preserves
synchronous layout reads.

Before this first reveal, native Text fonts and their latest measurements must
settle, followed by a browser layout opportunity and another readiness check.
Feedback can promote deferred work if layout or viewport size changes. Font
failures permit fallback; slow fonts can delay the first reveal. Native controls
remain measurable behind the visibility gate.

After the first reveal, all remaining branches mount eagerly in bounded slices.
On the WebGPU first-viewport path, those slices initially drain the deferred
mount queue in breadth-first order. The first observed scroll switches the
remaining mounts to spatial priority.
On the web GPU backend, a stationary viewport can also use time left after an
on-time foreground tick when successive presentations reuse an already
completed GPU submission. This lets an idle page finish mounting before the
first scroll. After an interactive scroll, the host can also use spare time on
a later refresh to prepare detached mounts while the GPU finishes a submitted
frame. These refreshes share a two-millisecond preparation allowance until the
next foreground tick. A refresh with enough time left can use the whole
allowance. Pending input takes priority.
Background admission pauses when the queued effects and cutoff propagation reach
an internal threshold. The runtime drains that batch in its existing dependency
order before admitting more mounts, preserving coalescing within the batch. This
keeps background mounting from accumulating the whole page's reactive backlog;
it can perform additional evaluations compared with mounting everything first.
Web layout and asset feedback (including viewport resize and native text
measurement) pauses background admission for a new viewport checkpoint. The
mounted graph settles, the same planners resolve newly required content, and
the host waits for native measurement and visible surface submission before
resuming the parked mounts. Requests coalesce while a checkpoint is pending.
Optional offscreen rendering can remain pending at publication; visible drawing
and its browser submission acknowledgement must both finish. After full startup,
ordinary frames likewise wait for required visible drawing, while optional
offscreen work stays queued without holding the application frame clock.
Renderer allocation acknowledgements do not pause mounting. This prioritizes
settlement over unrelated mounts; it does not isolate a separate reactive graph
for the visible subtree, and required autosize or mask dependencies can still
extend outside the viewport. Reactive work admitted before the feedback also
has to drain. The admission threshold is soft: one mount, resize, or indivisible
handler can enqueue a large amount of work, and the initial required viewport is
not constrained by it. A late resize can therefore still take multiple slices.

With WebGPU and `loader_exit = "first_viewport"`, native elements and canvas
content added after reveal can first appear on different frames, including
inside the same component. A card title can appear while its illustration is
still mounting. Canvas content can likewise appear while text waits for fonts
or a browser measurement. A separate full-card link becomes active when its
hit geometry reaches the displayed scene.

Once an element appears, its placement follows the displayed frame. When a
scroll or layout change needs new canvas pixels, the host holds the associated
native updates and hit geometry until those pixels can be published.

A measured change in a nested scroller's position gives newly exposed branches
viewport priority, including when code sets the scroll position. The host can
keep its existing animation allowance while the order of mount work changes.
On the WebGPU first-viewport path, mount scheduling and optional tile preparation
share the observed viewport and its enclosing scroll clips. While a scroller is
moving, the mount queue looks one additional
viewport beyond its predicted leading edge. This gives approaching components
time to attach children and prepare native content before their first pixels
enter view. Tile allocation and presentation use their existing regions. Within the
visible region, background mounting usually serves a group that is at least
half visible before one that shows only at an edge. The scheduler compares the
visible area of the group's projected bounds with the area that could fit in
the window and its enclosing scrollers. A small button can qualify in full,
as can a large item that fills its scroller. Scrolling or reversing direction
updates the choice for waiting work.

Within each band, groups in different scrollers take turns. To keep edge content
making progress under continuous arrivals, the first attachment in every
eighth grant that serves visible work goes to the oldest runnable edge item
when one exists. Runnable visible work still precedes warm work. A shared
measurement required by two scrollers runs once.

A synchronous read of an `if` node's child list returns the current selection,
including after a condition change. The runtime attaches the selected list
in template order. Children run their mount hooks through ordinary admission.

The final readiness check holds application input and the `init_web` Promise,
without hiding already presented content. These checkpoints do not advance an
application tick for each slice or repeat the initial handlers on existing nodes.
Animations driven by those handlers can remain in their initial pose until
ordinary ticks resume; early presentation does not imply that their entrance
animation has completed.
This is startup prioritization, not ongoing viewport virtualization: every
selected branch eventually mounts and remains subject to ordinary lifecycle.

Individual callbacks, structural dependency groups, scene reconciliation, a
single native patch, and rendering can exceed the soft budget; subsequent
ordinary ticks remain synchronous. Use this to investigate responsiveness, not
as a strict per-frame time bound or a promise of unchanged visible layout under
arbitrary mount-handler side effects. A large required measurement subtree can
still delay the first presentation. Timing-dependent application initialization
can change the amount of work performed between comparison runs.

## One scene, multiple surfaces

Drawn geometry and native elements share Pax layout, transforms, and ordering.
Their presentation is divided across graphics surfaces and platform-owned
elements. The compositor coordinates those pieces, including the places where
clipping, scrolling, and overlap cross surface boundaries.

The runtime retains node-local placement and unprojected world geometry before
deriving the current 2D presentation. Prepared geometry records carry that
world geometry alongside their canvas-space coverage. This keeps plane
inspection independent of surface ownership and opacity scopes. The experimental
orthographic spatial path projects flat surfaces for native presentation and
partitions GPU composition where their geometric depth order changes. Existing
2D trees retain the affine path. See
[Rotating flat surfaces in 3D](layout-responsiveness.md#rotating-flat-surfaces-in-3d)
for authoring and current backend/compositing limits.

For example, a Rectangle can be drawn into a graphics layer while a Textbox
is a browser control or Apple-native view. The runtime sends the native
element its required updates; user input returns through the chassis to the
runtime and application handlers. The platform still handles native concerns
such as editing interactions and input-method behavior.

Native adapters share typed event routing through
`pax_chassis_common::native_interrupt::NativeInterruptDispatcher`. The adapter
owns the platform transport and graphics resources; the dispatcher delivers
decoded input to the engine. Each engine session has its own gesture and scroll
history, so remounting does not inherit a previous session's input state.

On the web, applications using WebGPU present native elements, canvas tiles,
and pointer geometry together after the initial mount. The renderer prepares
changed tiles privately and requests a bitmap of each tile as it submits the
drawing. Each frame records the tiles its viewport requires. When their
bitmaps and the frame's GPU work are ready, the host installs the pixels,
native updates, and hit geometry in one browser turn. A warm tile's bitmap
can arrive later. If scrolling brings that tile into view, its bitmap becomes
part of the new viewport's readiness check. A late frame can leave a button
and its drawn backplate at their previous position for longer. The button still
accepts input at that displayed position.

During resize, a retained tile keeps its displayed size and position until its
replacement bitmap is ready. The browser can clip the old scene to a smaller
viewport while the engine prepares the new layout. When removing a scroller
renumbers the canvas layers, the renderer prepares each tile for its incoming
scroller. The outgoing scroller keeps its displayed pixels and hit targets until
the browser publishes the replacement scene. When a scroller keeps an
installed tile and only its layer number changes, its displayed bitmap stays
in place. A subsequent edit to the tile appears with the native updates and
hit geometry for that frame.

While visible drawing is pending, the host can settle changes raised by drawing
or input at the current animation time. When repeated input changes a scene
whose visible tiles are already initialized, the host can retain a pose's
drawings, native updates, and hit geometry together. Pointer handlers continue
to run and read current property values while the GPU finishes that pose.
Later changes appear in a subsequent presentation. Scrolling or resizing that
reassigns a required tile starts preparation of the new coverage even while
the previous frame awaits its GPU acknowledgment. The host keeps the native
updates in order and publishes them with the replacement pixels and hit
geometry. A scroll reversal that only reorders preparation of the same
visible tiles lets the submitted frame finish. The host admits the next
animation tick after publication.
A responsive branch replacement can include thousands of ordered
native updates. The host keeps the whole change and samples the latest pending
viewport resize at the next admitted tick. Native scrolling still moves clipped
children and supplies their displayed offsets for hit testing. The application
receives the latest sampled scroll position with its next tick. The Vello CPU
fallback presents its raster updates directly through Canvas2D.

An ordinary redraw on a tiled WebGPU layer
submits visible tiles first. An offscreen tile retains its drawing and becomes urgent
if scrolling exposes it. Moving a primitive with a local hit shape can reuse
that shape at its new projected position, including when another branch mounts
in the same frame. The engine checks the new hit order and both parent
relationships when the tree changes. Resizing a primitive or changing its
shape refreshes its hit geometry.

On macOS, native scene updates are applied during the chassis frame cycle,
before that frame's GPU submission. Animated native controls therefore receive
the current geometry without waiting for a later SwiftUI view update.

This division preserves useful native behavior, while making backend and
element type important when choosing an effect. An effect supported on drawn
geometry does not automatically support a native control or every form of
text and image rendering. The detailed boundaries belong in
[Compositing and Effects](compositing-effects.md) and
[Accessibility and Native Controls](accessibility-native-controls.md).

### Rendering backends

On the web, Pax tries WebGPU by default, including on iPhone Safari and in
both iPad Safari browsing modes. **Vello CPU** is the portable software
fallback when WebGPU, its private canvas target, or bitmap presentation is
unavailable, or when adapter/device initialization fails.
Selection finishes before application initialization and template
mounting. CPU rasterizes into reusable pixel buffers; Canvas2D presents the
finished pixels. Native browser text and controls remain native on either path.
GPU startup acquires one adapter and device for the mounted application;
its canvas surfaces share that context. It does not acquire a separate adapter
just to detect support. A pending browser request remains pending rather than
triggering a timed CPU fallback.

Use `?pax_renderer=cpu` to exercise software rendering, `?pax_renderer=gpu` to
require WebGPU, or `?pax_renderer=auto` for normal selection. Explicit GPU
selection rejects startup if initialization fails. The `cpu` Cargo feature
on `pax-kit` also selects CPU by default for web builds; a query override takes
precedence. On iPhone and iPad Safari, the 2048-pixel per-axis limit on nested
canvas backings applies to both renderers. On iPhone Safari, WebGPU targets the
display's pixel density, including 3×. It limits scroll tiles to 2,097,152
backing pixels each, bounds [offscreen preparation](scrolling-viewports.md#rendering-density),
and uses single-sample color and stencil attachments, including for effect
captures. A fixed root viewport that fits the GPU's dimensions does not need
to be subdivided into scroll tiles. These limits reduce extra allocations;
they are not a cap on total GPU or browser memory. Native text and controls
render at the browser's full display density; CSS sizes, input coordinates,
and scroll distances do not change. Tile limits do not cap the dimensions of the
page itself. The former `piet` feature and Piet
adapter have been removed.

`@gpu` and `@cpu` identify this session's selected renderer. There is no live
backend switch after mount; later device loss does not automatically remount
the application on CPU. Check renderer logs when diagnosing startup failures.
CPU scroller tiles use a 2048-pixel backing-dimension budget; the root viewport
surface is sized separately.
CLI web builds enable WebAssembly SIMD and optimize the software rasterizer
for speed; see [web build profiles](developer-workflow.md#web-build-profiles)
for browser requirements and custom compiler flags.

The WebGPU renderer stages ordered buffer updates in pooled, unmapped upload
buffers. Copies stay ordered with their draws, including when several draws
use different versions of one destination buffer in a single submission.
This avoids a Safari validation failure with repeated copies from mapped
staging buffers; it does not provide recovery from graphics-device loss.
Native GPU builds retain their mapped staging-belt upload path.

Recycled WebGPU canvases stay hidden until their new surface owner submits its
first frame. This prevents old pixels from a previous tile appearing during
asynchronous initialization, including on browsers that retain a displayed image
after canvas reset. Already-presented tiles keep their coverage while updating;
this gate adds no GPU wait or extra clear pass, and does not change tile budgets
or the Vello CPU rendering path.

Mesh-paint preparation and alpha-mask rendering allocate a command encoder
only when they record GPU work. Empty mesh inputs and unchanged cached mesh
or mask content do not allocate one. This matters on browsers where dropping
an unused encoder can leave native command resources waiting for JavaScript
garbage collection. Changed content still follows the normal ordered
submission path; this does not change rendering quality or tile budgets.


The Apple-native chassis use Pax's GPU rendering integration alongside native
views. Running a web build in Safari on an iPhone is a different target path
from running a native iOS build on the same phone. Test the destination your
users will actually use.

Native chassis integrations can also render drawn content into a persistent
WGPU texture with `RenderBackend::to_texture`. The integration supplies a
`GpuContext::from_wgpu` context from its existing instance, adapter, device and
queue, so platform export extensions can be negotiated before device creation:

```rust,ignore
let context = GpuContext::from_wgpu(instance, adapter, device, queue.clone())?;
let backend = RenderBackend::to_texture(
    context, wgpu::TextureFormat::Rgba8Unorm,
    RenderConfig::new(false, width, height, [1.0, 1.0]),
)?;
let mut renderer = WgpuRenderer::new(backend);
// Record the scene, then submit its drawing before a copy on the same queue.
renderer.flush();
let output = renderer.output_texture().expect("offscreen output");
```

This output contains premultiplied drawn pixels; native widgets remain owned by
their platform toolkit. The host copies the resolved texture into its own export
allocation and owns synchronization and compositor lifetime. The output is
mutable across frames, so retaining its handle does not freeze its pixels.
Device creation must request at least `GpuContext::required_limits()`; importing
a device with lower limits returns an error before allocating renderer resources.
Resize replaces the backing texture and replays the retained scene; old handles
stay alive for queued copies. RGBA8 and BGRA8 unorm formats are supported; sRGB
attachments are rejected because their encoding after blending would not leave
byte-premultiplied pixels for a direct compositor copy. The host must also match
the renderer's color space to the compositor; the copy performs no conversion.
This low-level rendering API does not itself add a supported platform target.

Graphics effects, surface limits, and rendering costs can differ between
backends. There is no universal frame-rate guarantee for a Pax application.
Scene complexity, assets, device capabilities, and the chosen renderer all
contribute to the result.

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

Debug builds support the development loop, including richer program metadata
and the configured hot-reload lanes. Release builds optimize the compiled
application and bake its declarative program into the artifact. The build
paths differ internally, so a successful debug run is only one part of
checking an application intended for release.

Release applications disable the live `.pax` and application-logic reload
lanes. Hot reload is a development capability; keeping it available does not
require shipping it in the release application. See
[Developer Workflow](developer-workflow.md#hot-reloading) for the current reload choices.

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

Each report includes service time, CPU unit totals, accepted settlement requests,
presented checkpoints, and completed/deferred/stale mount-continuation counts.
Completed mount units are grouped by containing template component and node type.
`phases` breaks node construction and mounting into allocation, property binding,
scope setup, parent binding, projected children, settings discovery/rebinding,
property preparation, lifecycle handlers, and instance mounting. Each phase has
`count`, `total_ms`, `self_ms`, and `max_ms`. Total time includes nested phases;
self time excludes them, so it is useful for finding the work inside a costly
mount without counting child construction twice. These phases also cover root
construction before the first service call.
`reactive` separates queued effects from cutoff initialization, suppressed
propagation, and propagated changes. Category totals include all recorded work;
`top_properties` contains the 64 labels with the most evaluations, with expanded
node IDs where available. `omitted_labels` reports how many labels were
excluded from that list. `<unnamed effect>` and `<unnamed cutoff>` retain counts
for work without diagnostic names. Names are retained for the profiled graph in
release builds too, then released when its capture is consumed, the application
unmounts, or the graph closes.

These counters cover work evaluated by startup's reactive queue. A synchronous
dependency read inside a mount or another evaluator is included in its caller's
time, but is not counted as a separate queued evaluation. `inclusive_ms` measures
wall time inside queued evaluators; it overlaps the unit and service totals.
Do not add those nested timings or phase timings to unit/service totals. Host
scheduling waits, native patch application and measurement, and GPU work are
outside this capture. Cancelled or failed mounts do not produce a completed
capture. Profiling adds overhead and can change slice/checkpoint timing: use a
separate run without the query flag for baseline wall times, and record viewport
readiness separately from full mount and input publication.

### Native render phase timings

For native debug or release builds, launch the app process with
`PAX_RENDER_TIMINGS=1` to emit aggregated `[PaxRender]` diagnostics approximately
once per second. This flag is off by default and has no effect in WebAssembly.
For an installed simulator app, for example:

```sh
SIMCTL_CHILD_PAX_RENDER_TIMINGS=1 xcrun simctl launch --console-pty \
  <simulator-udid> <bundle-id>
```

Each phase reports `count/total_ms/avg_ms/max_ms`. `render` measures the runtime
render call, `lighting` collection, `lighting_upload` delivery to the backend,
and `prepare` retained-node preparation. On the GPU backend, `flush`, `encode`,
`submit`, `cleanup`, `present`, and `layer_init` distinguish drawing and renderer
initialization costs. A render call can collect several layers and flush several
surfaces, so those phase counts and averages are not per-frame counts. Nested
timings overlap: layer initialization can occur inside render or flush, and
encode/submit/present occur inside flush. Do not sum all reported phases.

`[PaxRenderTiles]` reports counters for the same window: renderer creations,
changes to the keyed tile set, matching key/host tiles discarded during those
changes, origin retargets, resizes, retained-scene resets, and reused tiles. A matching discarded
tile identifies potential reuse; it does not prove that its contents or geometry
were unchanged. Incremental additions should not discard matching survivors;
`layer_init` can now represent just a batch of missing tiles. Reuse counts include
survivors moved during set reconciliation, not every unchanged tile on every frame.
`image_texture_uploaded` and `image_texture_upload_bytes` count new image pixel
allocations/uploads observed at tile flush, while `image_texture_reused` counts
new tile bindings that reuse a sibling's resident texture. Repainting a tile with
its existing binding is not a shared-cache hit. These are work/transfer counters,
not current GPU memory usage; image bindings are tile-local even when pixels are
shared. Counts include all logical layers, and startup should be excluded
when investigating scroll-induced churn. These counters are also disabled unless
`PAX_RENDER_TIMINGS` is enabled.

These are CPU wall-clock spans, including any waits inside the measured calls,
not GPU execution timestamps or displayed-frame counts. They exclude the
chassis's tick, native-view update, and surface synchronization costs. Simulator
GPU and presentation timings do not predict performance on physical hardware.
Keep startup separate from interaction captures, and relaunch without the flag
after measuring to disable the instrumentation.

For a Windows/Linux host, also measure the native adapter's work. Linux's
opt-in `PAX_NATIVE_TEST_REPORT=/absolute/path/report.json` report separates
engine tick, surface planning, rendering, GPU import, and native-control updates,
and records selected initialization calls. It includes first-call and cumulative
timings plus callback-thread CPU time. GTK can perform layout/rendering after
the callback, and the detailed report itself has a cost; use a separate CPU
sampling capture to attribute whole-process work. See the
[Linux host measurement guide](https://github.com/paxdotdev/pax/tree/main/pax-host/native/linux)
for the fields and their limits. Windows provides the analogous opt-in
`PAX_WINDOWS_PHASE_TIMINGS=1` for callback phase wall time and thread CPU time;
its CPU counters are coarser than the wall clock. The
[Windows host measurement guide](https://github.com/paxdotdev/pax/tree/main/pax-host/native/windows)
describes the phase boundaries and comparison procedure. Neither callback
intervals nor EC2 remote desktop smoothness establish physical display frame
rate.

On Windows, `PAX_WINDOWS_TIMINGS=1` also breaks down the first three engine ticks
and first 64 GPU backend constructions, alongside the host's startup stages.
These nested spans help distinguish application initialization, first-tick work,
and pipeline creation without changing execution order. A bounded reconciliation
record splits each initial tick's settlement iterations into effects, geometry,
and occlusion work, including the final clean check. The effects span includes
entering the property graph and importing shared values before draining effects;
it is not a measurement of evaluator work alone. For memory investigation,
`PAX_GPU_MEMORY_DIAGNOSTICS=1` adds a cached per-device allocator report to GPU
status, refreshed at most once per second. Compare live allocations with reserved
blocks and sample age; reserved slack alone does not establish a leak. This
report includes a bounded per-block summary of allocation labels and unused
reservation. Check its consistency flags before attributing memory; block
indices are local to each snapshot and do not identify operating-system heaps.
The report excludes native-composition allocations and whole-process private bytes;
an available report does not imply complete driver or GPU-memory coverage.
Both diagnostics are opt-in and add measurement overhead; the Windows host
measurement guide above describes their fields and limits.

The shared GPU renderer also retains CPU geometry to avoid repeating
tessellation. Its history cache budgets the vectors' allocated capacities and
inline entries, including unused reserved space. Evicting an old cache entry
does not discard geometry already held by a visible node, but revisiting that
shape after eviction can require tessellation again. The cache budget excludes
hash-map spare storage and allocator overhead; it is not a bound on total
process or driver memory. Compare sustained animation with a paused interval
and a resumed interval to distinguish cache warm-up from continuing growth.

The separate GPU geometry cache retains reusable buffer allocations. On D3D12,
its budget charge includes each buffer's allocation alignment and wgpu padding;
other backends retain their payload-byte accounting. Upload counters still count
transferred bytes. Eviction releases unused cache entries, while buffers still
referenced by the scene remain alive and can exceed the retention target. This
target excludes allocator heap slack, other GPU resources, and driver storage,
so it does not bound total GPU or process memory. Revisiting evicted geometry
can require another upload.

## Read more

- [State and Properties](state-properties.md) — reactive values and dependency
  management.
- [Compositing and Effects](compositing-effects.md) — graphics layers, native
  elements, and effect boundaries.
- [Scrolling and Viewports](scrolling-viewports.md) — content extents,
  scrolling, and collection costs.
- [Getting Started](getting-started.md) — workstation setup, commands, and
  build output.
- [Developer Workflow and Tools](developer-workflow.md) — hot reload,
  inspection, screenshots, and local reference.
- [Public API reference](api/index.md) — Rust types and methods.


## Shared publication and application lifetime

Application `Property<T>` storage is shared; graph computations, `LocalProperty`,
`ExpandedNode`, layout, and rendering stay on the owning UI thread. A worker
publication coalesces by shared allocation and requests a host wake. The host
validates the current application before entering the engine. The UI imports a
bounded batch of published snapshots before settling local effects; evaluators
never execute on a publishing worker. A raw shared read returns the latest
published snapshot even before a local view has imported it.

Mounted nodes own their local attachment lifetimes. Unmount detaches those
connections; retained raw shared values remain usable as data. The generated cartridge invokes one typed root initializer inside its property
graph. The host adopts that exact root allocation, attaches its wake route and
viewport, then activates staged work. Apple launchers use a real Rust `main`
with a SwiftUI library bridge; web calls `init_web` explicitly.
See [State and Properties](state-properties.md#shared-state-and-local-views) and
[Application setup](event-handling-rust.md#application-setup) for the implemented
APIs and the current limits on scoped async work. See [Entry and mounting](targets-build-deploy.md#entry-and-mounting) for standalone and embedded hosts.
