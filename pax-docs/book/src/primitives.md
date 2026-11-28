# Primitives
<!-- summary: Extend Pax with Rust-backed runtime nodes: when to use a primitive, how to register one, and the rendering and lifecycle responsibilities it carries. -->
<!-- tags: primitives, components, runtime, rendering, native, extension -->

A component gives a reusable interface its own template, properties, and
actions. A primitive is a more advanced alternative: it implements a template
element directly in Rust through Pax's runtime interfaces. This gives its
author control over lower-level behavior such as drawing, child expansion,
and integration with a platform surface.

You already use primitives when you place elements such as `Ellipse`,
`Group`, and `Text` in a template. Their standard-library implementations
connect those tags to the renderer and runtime. You can use the same extension
point to build a new kind of element in your own project.

## Components and primitives

From the caller's perspective, both can appear as template tags and expose
`Property<T>` inputs. Their implementations differ:

| Kind | Implementation |
| --- | --- |
| Template-backed component | A `#[pax]` type with `#[file(...)]` or `#[inlined(...)]`; its template composes other nodes. |
| Primitive | A `#[pax]` type with `#[primitive("...")]`; a Rust `InstanceNode` implements its runtime behavior, with no attached `.pax` template. |
| Data type | A `#[pax]` type without a template or primitive declaration; it describes values such as the [`NoteEntry` record](components-composition.md#ranges-and-collections). |

For application UI, begin with [components and composition](components-composition.md).
A reusable illustration can combine `Path` and the existing drawing elements;
a new route presentation can use [a custom route branch](routing.md#custom-route-branches).
A primitive becomes useful when the capability needs runtime hooks those
elements do not expose: a specialized drawing operation, a new container
behavior, or a platform integration.

That additional control comes with responsibility for rendering, lifecycle,
and target-specific behavior. Choose it for the capability you need; changing
a component into a primitive does not automatically improve performance.

This chapter assumes familiarity with Rust, [properties](state-properties.md),
and [component composition](components-composition.md). It starts with a
minimal registration scaffold, then explains the obligations of a working
primitive and points to implementations in the engine and standard library.

## Authoring primitives

### Declare and connect a runtime node

The extension point is available in userland. The compiler generates a
factory that calls your implementation through the import path in
`#[primitive(...)]`; adding a node does not require an enum entry in
`pax-std`.

For a primitive in a reusable library, use its public package-qualified path
(for example, `my_widgets::glow::GlowInstance`) in `#[primitive(...)]`.
The factory is generated in the consuming application, so `crate::` there
refers to that application. If the library also hosts its own runnable root,
`extern crate self as my_widgets;` lets the same path resolve internally.

There are two Rust types to understand:

- The `#[pax]` type declares the properties visible to authors.
- Its `InstanceNode` implementation supplies construction and runtime hooks.
  A shared `BaseInstance` carries the compiler-provided configuration.

The following scaffold establishes that connection. It deliberately has no
drawing or platform side effects yet. Create `src/runtime_marker.rs`:

```rust
use pax_kit::*;
use pax_kit::pax_engine::api::Layer;
use pax_kit::pax_engine::pax_runtime::{
    BaseInstance, ExpandedNode, InstanceFlags, InstanceNode, InstantiationArgs,
};
use std::rc::Rc;

#[pax]
#[primitive("crate::runtime_marker::RuntimeMarkerInstance")]
pub struct RuntimeMarker {
    pub value: Property<f64>,
}

pub struct RuntimeMarkerInstance {
    base: BaseInstance,
}

impl InstanceNode for RuntimeMarkerInstance {
    fn instantiate(args: InstantiationArgs) -> Rc<Self> {
        Rc::new(Self {
            base: BaseInstance::new(args, InstanceFlags {
                invisible_to_slot: false,
                invisible_to_raycasting: true,
                layer: Layer::DontCare,
                is_component: false,
                is_slot: false,
            }),
        })
    }

    fn base(&self) -> &BaseInstance {
        &self.base
    }

    fn resolve_debug(
        &self,
        f: &mut std::fmt::Formatter,
        _expanded_node: Option<&ExpandedNode>,
    ) -> std::fmt::Result {
        f.debug_struct("RuntimeMarker").finish()
    }
}
```

The three methods shown are required by `InstanceNode`. The flags describe a
non-drawing node that does not intercept pointer hit testing. A drawing
primitive would choose `Layer::Canvas` and provide rendering behavior; a
native surface has a different layer and platform-message lifecycle.

In `lib.rs`, add the module and expose its author-facing type:

```rust
pub mod runtime_marker;
pub use runtime_marker::RuntimeMarker;
```

It can now be instantiated in a template:

```pax
<RuntimeMarker value=0.5 />
```

It occupies a runtime node but paints nothing. Use this as a registration
scaffold, then implement the specific hooks your capability needs. The
`crate::...` path above refers to this application's Rust module. A primitive
distributed in a library needs a path accessible from the consuming
application's generated code; the standard library uses paths such as
`pax_std::drawing::ellipse::EllipseInstance`.

### Implement behavior at the right level

An `InstanceNode` can serve several expanded occurrences, for example when
a template node is repeated. Each occurrence has an `ExpandedNode` with its
own properties, geometry, children, and lifecycle state. Keep per-occurrence
state there, or in state captured by an effect attached to that occurrence.
Putting a mutable per-item value directly on the shared instance can make
repeated items interfere with one another.

Runtime hooks receive the expanded node. Access its typed properties with
`expanded_node.with_properties_unwrapped(|properties: &mut RuntimeMarker| {
... })`, and use `transform_and_bounds` for its resolved geometry. This is
lower-level access than a component handler's `NodeContext`; keep ordinary
application actions in [event handlers](event-handling-rust.md).

Inside reactive effects and rendering hooks, read a shared component field
through its local view, for example `properties.fill.local().get()`. Declare
its local dependency with `properties.fill.untyped()`. This resolves a dirty
binding in the current graph settlement; a raw shared `get()` only returns the
latest published snapshot and may precede that binding's evaluation. Local
fields use `LocalProperty` and can be read directly. Typed node-property access
enters the owning graph, including for coverage and hit-shape preparation.

The main implementation responsibilities depend on the capability:

- **Reactive work:** bind an effect in `handle_mount` to the properties and
  geometry it reads. Standard drawing primitives use `changed_listener` to
  mark their retained drawing dirty. Reserve `update` for work that cannot
  be driven by those dependencies; it requires opting in through
  `requires_non_reactive_update`.
- **Canvas drawing:** implement `render` through `RenderContext`. Follow the
  retained-node begin/end protocol, use the correct surface-local transform,
  register the node's opacity scopes, and invalidate drawing when its inputs
  change. `begin_bounded_canvas_node` supplies `paint_opacity`: use that value
  for drawing so a backend that composes subtrees does not apply ancestor
  opacity twice. The current `EllipseInstance` demonstrates
  `begin_bounded_canvas_node` and clearing the dirty flag only after
  `end_node` succeeds. Unbounded geometry needs suitable coverage bounds.
- **Coverage and interaction:** keep coverage paths, coverage opacity, and
  input geometry consistent with the node's intended interaction region. These
  hooks affect masks, native/canvas ordering, and pointer selection. Unusual
  shapes may need [`prepare_hit_shape`](#input-geometry).
- **Lighting resources:** return `true` from `has_scene_lighting()` when the
  primitive implements `resolve_scene_light` or `resolve_scene_ambient_light`.
  This capability stays true even when the resource's `enabled` property is
  false. Existing custom lighting primitives must add this opt-in; resolvers
  alone no longer register a contributor. Follow `LightSourceInstance`'s
  reactive invalidation so changed light values redraw affected canvases.
- **Children and cleanup:** a container must manage child expansion and scope;
  overriding mount behavior also means preserving the needed child setup.
  Release subscriptions, resources, and native surfaces on unmount. Respect
  the [received-versus-projected child model](components-composition.md#slots) for container content.

These runtime interfaces evolve with the engine. Work from the implementation
in the Pax version your project uses and test the capability on each backend
you intend to support. Exercise repeated instances, reactive updates, resize,
transforms, opacity, clipping, and removal—not just the first rendered frame.
Check both debug and release builds.

Clip paths supplied by `resolve_local_clip_path` or `resolve_effect_clip_path`
are retained by the runtime. Layout and placement are tracked automatically;
`property_requires_clip_recompute` declares the remaining property dependencies
and defaults to `property_requires_occlusion_recompute`. Exclude paint-only
properties only when they cannot affect the clip. If a clip reads non-reactive
state or a detached source, call `RuntimeContext::mark_node_clip_dirty` whenever
that source changes. This invalidates the retained path and native coverage.
Clip preparation must be side-effect free; it may run on demand. This is a
change from repeatedly calling clip hooks during mask-plan queries. Retained
clips do not change the logical hit region or alpha-mask semantics.

A primitive whose local occlusion path depends only on its layout bounds and
typed coverage properties can opt into retaining that shape across placement
and common-opacity changes:

```rust
fn local_occlusion_path_is_retained(&self) -> bool { true }
fn local_occlusion_path_is_placement_independent(&self) -> bool { true }
```

Use this only when `resolve_local_occlusion_path` is independent of world
transforms, cameras, ancestor opacity, and scrolling. Declare every typed shape
dependency through `property_requires_occlusion_recompute`; nested paint and
non-reactive edits that change the local shape must call
`RuntimeContext::mark_node_occlusion_dirty`.
The cache belongs to each expanded occurrence and is released on unmount.
An empty local result means no coverage. Custom world-space coverage overrides
should leave this opt-in disabled; their existing callbacks remain live.
The standard `Path` primitive uses this cache to avoid rebuilding stroke
outlines during movement and color or material changes. Its appearance
subscriptions compare whether fills and strokes contribute coverage, plus each
active stroke's width, cap, and join. Changes to those inputs, path elements,
smoothing, or layout bounds rebuild the outline. Partial-alpha changes still
refresh native compositing even when the local outline stays the same.

An `InstanceNode` can also supply the local paint alpha used for native
occlusion. A primitive whose ink always has 40% opacity can return a constant.

```rust
fn local_coverage_alpha(&self, _node: &ExpandedNode) -> Option<f64> {
    Some(0.4)
}
```

Pax retains this value per expanded occurrence and applies the current
inherited opacity when updating native coverage. For reactive paint, call
`node.invalidate_coverage_opacity()` from the paint watcher whenever the local
alpha changes. If the edit also changes the outline, one call to
`RuntimeContext::mark_node_occlusion_dirty` refreshes both. The default
`None` keeps the live `resolve_coverage_opacity` hook available for
view-dependent coverage.

### Retained paint geometry

For local **paint** geometry, the separate opt-in is:

```rust
fn canvas_geometry_is_local(&self) -> bool { true }
```

Use it only when `prepare_canvas_geometry` reads local dimensions and primitive
content, not world placement or camera state. Invalidate every content change
with `RuntimeContext::mark_canvas_node_dirty`; layout dimensions are checked by
the runtime. Each expanded occurrence retains its own result across world-only
movement. Without the opt-in, custom preparation hooks keep their conservative
behavior. This contract is separate from native occlusion and hit geometry.

Standard affine canvas primitives observe
`ExpandedNode::canvas_transform_and_bounds` for paint invalidation rather than
world placement. This value composes placement inside an allocated scroll surface
and retains world-dependent invalidation for unsupported projection/flight cases.
Do not substitute paint coordinates for native placement, input, or world-dependent
effects. Native primitives that support both coordinate modes can use
`ExpandedNode::native_placement`: it returns an optional Scroller owner plus a
matrix in that owner's content coordinates, or an ownerless world/projected
matrix. The chassis must honor that owner and publish coordinate-mode changes
atomically with the transform and any clip path. Standard Text and Frame do this
on web and Apple targets.

Geometry can separately opt into retained affine Scroller charts:

```rust
fn geometry_is_scroller_local(&self) -> bool { true }
```

This promises that hit shapes, local clips, and occlusion coverage depend only on
local dimensions and content, not the host's world pose. Declare their property
dependencies and invalidate non-reactive edits as usual. Input can then retain
bounds across host movement; compositing does so only inside a proven isolated,
clipped surface. World-dependent callbacks and posed meshes must keep the default
`false`. Perspective, detached content, and presentation flights retain conservative
updates. This opt-in does not eliminate container presentation updates or work
caused by changing geometry inside the surface.

### Input geometry

Override `InstanceNode::prepare_hit_shape` when the logical rectangle is not
the intended input area. Return immutable geometry in local layout coordinates:

```rust
fn prepare_hit_shape(&self, node: &ExpandedNode) -> pax_runtime_api::HitShape {
    let (width, height) = node.presentation_transform_and_bounds.get().bounds;
    let path = kurbo::Shape::to_path(
        &kurbo::Ellipse::new((width / 2., height / 2.), (width / 2., height / 2.), 0.),
        0.1,
    );
    pax_runtime_api::HitShape::Path {
        path: std::rc::Rc::new(path),
        tolerance: 0.,
    }
}
```

Preparation may read reactive properties but must not write them, dispatch
events, or query other nodes. Exact queries operate on the prepared value,
without calling the primitive. Paths use nonzero winding; rectangles exclude
their edges. `HitShape::Empty` has no input area. With `3d`, `HitShape::Mesh`
accepts a world-posed convex mesh and tests its camera-clipped surface.
The default prepares a mesh when `resolve_convex_mesh` supplies one, otherwise
the logical rectangle. Paint opacity and shader effects do not define input
geometry. A custom hit region may extend outside layout or painted bounds.

The runtime observes typed properties and presentation changes. Use
`RuntimeContext::mark_node_input_dirty(node.id.to_u32())` after changing
non-reactive shape data. Override `property_requires_input_recompute` only to
exclude properties that cannot affect input geometry or scrolling. Cache entries
retire on unmount; prepared shapes must not own live nodes or subscriptions.

**Primitive API migration:** `InstanceNode::local_hit_test` and `ray_cast_test`
have been replaced by `prepare_hit_shape`; a separate bounds hook is no longer
needed. Move geometric calculations into preparation and return a path or mesh.
Move side effects into event handlers. Direct node `ray_cast_test` calls should
use the runtime query or public `ctx.raycast`; the public raycast API is unchanged.

### Native integration and engine changes

A userland primitive can use the existing rendering and runtime interfaces.
A completely new native widget may also need message types, platform-side
creation/update/deletion handlers, event serialization, and accessibility
behavior. Setting `Layer::Native` alone does not create that support.

That work can span `pax-message`, the web interface, and the Swift interfaces
for macOS, iOS, and iPadOS. New renderer operations or template/control-flow
syntax similarly need engine or compiler support. Keep the supported-target
boundary explicit.

When adding data that must cross the compiler/runtime boundary, update the
release representation and its round-trip tests too. A primitive's normal
property declaration participates in generated descriptors; adding a new
manifest field or value form entails a broader audit. See
[How Pax Runs](how-pax-runs.md) for the execution model and the
[cartridge API reference](api/internal/pax-runtime/cartridge.md) for the current
runtime boundary.

### Source examples to study

Read these alongside the code in your checkout:

- [`Ellipse` / `EllipseInstance`](https://github.com/paxproject/pax/blob/dev/pax-std/src/drawing/ellipse.rs)
  — a bounded canvas primitive: properties, dirty tracking, geometry,
  material-aware drawing, and coverage.
- [`Group` / `GroupInstance`](https://github.com/paxproject/pax/blob/dev/pax-std/src/core/group.rs)
  — child expansion, layout measurement, and conditional native-surface
  integration.
- [`Text` / `TextInstance`](https://github.com/paxproject/pax/blob/dev/pax-std/src/core/text.rs)
  — native create/update/delete messages and text measurement. Follow the
  message to the target interface for the platform half.
- [`InstanceNode`, `BaseInstance`, and `InstantiationArgs`](https://github.com/paxproject/pax/blob/dev/pax-runtime/src/rendering.rs)
  — the runtime contract and default hook implementations.
- [`ComponentInstance`](https://github.com/paxproject/pax/blob/dev/pax-runtime/src/component.rs)
  — the engine implementation behind ordinary template-backed components,
  including scope and slot projection.

The [runtime API reference](api/internal/pax-runtime/rendering.md#instancenode)
is useful for orientation. The source links follow the repository's development
branch; use the corresponding files at your dependency's release when
implementing a primitive.

## Read more

[Components and Composition](components-composition.md) covers reusable
template-backed UI, slots, and shared state. [Drawing and Styling](drawing-styling.md)
introduces the existing drawing elements, and [How Pax Runs](how-pax-runs.md)
explains the runtime and rendering model. For the lower-level interface,
continue with the [runtime API reference](api/internal/pax-runtime/rendering.md#instancenode)
and the source examples above.

## Shader primitives

Enable the `shaders` Cargo feature on `pax-kit` to use or define shader
primitives. A custom primitive library depending on `pax-engine` directly can
enable `pax-engine/shaders` without depending on `pax-std`. The lower-level
`pax-runtime`, `pax-gpu`, and `pax-runtime-api` crates expose the same feature;
enabling it on the engine or runtime propagates it to the required layers.
See [enabling shader containers](compositing-effects.md#experimental-shader-containers)
for the dependency declaration and feature-off behavior.

`InstanceNode::shader_effect` is an experimental extension point for a
GPU-only subtree filter. Return `Some(ShaderEffect)` from a primitive with
`Layer::Canvas`. Keep returning `Some` throughout the node's mounted lifetime;
use an identity pass or parameter value to disable filtering. The renderer replaces the descendants’ GPU presentation with the final pass
output. It captures their pixels when a pass requests a subtree input. The original nodes remain
responsible for native coverage and hit testing.

The standard-library implementations are in `pax-std/src/shaders/gaussian_blur.rs`
and `pax-std/src/shaders/impressionist.rs`, with WGSL alongside them. They use
the same public extension point available to application-defined primitives;
the renderer has no effect-specific implementation or registration.
The default mount hook expands children and calls `bind_shader_effect` to
subscribe the primitive's typed properties, geometry, child list, and opacity.
If you override mount, perform both steps yourself. Shader-only typed
properties should return `false` from
`property_requires_occlusion_recompute`; common geometry and opacity remain
tracked independently.

A `ShaderProgram` is an immutable Rust resource containing 1–8 ordered
`ShaderPass` values. Each pass declares its WGSL source, diagnostic label,
two inputs (the captured subtree, a solid color, or an earlier pass), a resolution divisor
of 1, 2, 4, 8, or 16, and up to 32 typed parameters. Parameters support `Float`, `Uint`,
`Vec2`, and `Vec4`; each occupies an explicit, zero-padded 16-byte uniform slot.
`ShaderEffect.parameters` supplies one matching list of values per pass.
Non-finite floats, mismatched schemas, invalid identifiers, and forward/cyclic
pass references are rejected. WGSL is parsed and validated with the pinned
Naga version, with the source label included in diagnostics.

A shader with a known uniform base can declare it directly in its Rust recipe.
For example, the curtain uses these pass fields:

```rust,ignore
inputs: [ShaderInput::SolidColor([19, 17, 20, 255]); 2],
downsample: 2,
```

The four bytes specify straight RGBA. Sampling returns premultiplied color
inside the primitive’s local layout rectangle, with filtered edges and
transparency outside. A solid input uses the full backing pixel density for
its edge and `input0_pixel_size()`, even when pass output is downsampled.
Passes can mix a color with `ShaderInput::Pass(n)` or `ShaderInput::Subtree`.
If no pass requests `Subtree`, WGPU skips the source texture, rasterization,
and capture attachments. The renderer only uses the inputs declared in the
recipe. Descendants still supply their usual hit and native coverage geometry.
Provide child paint or an authored CPU fallback for a CPU renderer.

Implement this function in each pass:

```wgsl
fn effect(p: vec2<f32>) -> vec4<f32> {
    return sample_input0(p) * parameters.tint;
}
```

Here `tint` would be a declared `Vec4` parameter. Coordinates are local logical
pixels. `sample_input0(p)` and `sample_input1(p)` sample the declared inputs,
returning transparent outside their capture domain. `input0_pixel_size()`
reports the local-axis texel spacing, including transform scale and DPR.
For antialiasing inside `effect`, use this spacing multiplied by the output
resolution divisor when sampling a solid input. The generated entry point
rejects clipped pixels before calling `effect`, so derivative operations such
as `fwidth` can fail WGSL uniform-control-flow validation here.
The engine supplies entry points, bind groups, and attachments. Image passes
use the surface color format and the final output uses premultiplied RGBA.
Custom shader code runs in fragment passes. Compute entry points, history
textures, external bindings, and raw-device callbacks are unsupported.

For effects that revisit a regular grid, declare one positive `Float` value
with schema type `ShaderParameterType::CellSpacing { padding: 1 }`. Its value
is the square cell width in local logical pixels. Implement `prepare_cell`
and call `load_cell` from the image pass. For example, a shader with a cell
spacing parameter named `spacing` can color each cell from its center.
Rust code that exhaustively matches `ShaderParameterType` should map
`CellSpacing { .. }` to the same WGSL `f32` representation as `Float`.

```wgsl
fn prepare_cell(c: vec2<i32>) -> vec4<f32> {
    return sample_input0((vec2<f32>(c) + 0.5) * parameters.spacing);
}
fn effect(p: vec2<f32>) -> vec4<f32> {
    return load_cell(vec2<i32>(floor(p / parameters.spacing)));
}
```

Choose padding to cover the neighbors visited on each axis (zero suffices for
the example). Cell values can use the current uniforms, either image input,
and scene lighting. Define them solely from those inputs and the integer cell
coordinate. Fragment derivatives depend on the invocation and are unsuitable
inside `prepare_cell`. Inside this function, `input0_pixel_size()` measures the
cell center. WGPU can prepare a draw-local, four-channel float texture and
read its texels without filtering or color conversion. Outlying lookups,
unbounded projections and grids that exceed the renderer's limits evaluate
the same function directly. The table shares the tile's effect memory budget.

`ShaderEffect.outset` is the maximum absolute local sampling displacement and output
expansion on either axis for the **whole recipe**. Include support from consecutive passes.
Keep it stable during parameter animation. Underdeclaring it can clip output
or create tile seams; overdeclaring it increases capture memory and work.
Nested support adds along the capture chain. Tile gutters preserve samples
across edges, within the adapter's maximum texture dimensions. Output textures
have a 256 MiB budget per physical tile; exceeding the limit produces a
diagnostic. Visible attachments and source captures add to that output budget.

The renderer caches source pixels separately from final output. Parameter-only
changes reuse source pixels, shader pipelines, and same-sized output textures.
Changes to source pixels, source-side clips, inner opacity, lighting, or nested
output invalidate the relevant captures. Removed effects release their cached
outputs. Lighting changes invalidate a shader source only when its retained
vector draws receive the changed lighting; excluded and unlit sources keep
their cached pixels. `ResourceChurnStats` exposes effect source renders/cache hits, pipeline
compilations, texture allocations/bytes, pass counts, and rendered pixel counts.
These counters measure submitted work and allocations, not GPU execution time.

Recipes live in compiled Rust, while their public inputs use normal property
serialization. No effect program or device handle enters the manifest or baked
program format. User primitives follow the existing generated factory path in
both debug cartridges and baked release cartridges.

Read [shader container composition](compositing-effects.md#experimental-shader-containers)
for clipping, native overlap, and the current target/content restrictions.
