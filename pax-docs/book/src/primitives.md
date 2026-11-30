# Primitives
<!-- summary: Extend Pax with Rust-backed runtime nodes: when to use a primitive, how to register one, and the rendering and lifecycle responsibilities it carries. -->
<!-- tags: primitives, components, runtime, rendering, native, extension -->

A primitive implements a template element directly in Rust through Pax's
runtime interfaces. Use one for custom drawing, container behavior, or
platform integration that existing elements cannot provide.

`Ellipse`, `Group`, and `Text` are standard-library primitives. The same
extension point is available in your own project.

## Components and primitives

From the caller's perspective, both can appear as template tags and expose
`Property<T>` inputs. Their implementations differ:

| Kind | Implementation |
| --- | --- |
| Template-backed component | A `#[pax]` type with `#[file(...)]` or `#[inlined(...)]`; its template composes other nodes. |
| Primitive | A `#[pax]` type with `#[primitive("...")]`; a Rust `InstanceNode` implements its runtime behavior, with no attached `.pax` template. |
| Data type | A `#[pax]` type without a template or primitive declaration; it describes values such as the [`NoteEntry` record](components-composition.md#ranges-and-collections). |

Start with [components](components-composition.md) for application UI.
Existing drawing elements can form a reusable illustration, and
[custom route branches](routing.md#custom-route-branches) can define new route
presentations. A primitive is useful when you need additional runtime hooks;
it does not automatically improve performance.

This chapter assumes familiarity with Rust, [properties](state-properties.md),
and [component composition](components-composition.md).

## Authoring primitives

### Declare and connect a runtime node

`#[primitive(...)]` supplies the import path to your `InstanceNode`
implementation. The compiler generates its factory.

For a primitive in a reusable library, use its public package-qualified path
(for example, `my_widgets::glow::GlowInstance`) in `#[primitive(...)]`.
The factory is generated in the consuming application, so `crate::` there
refers to that application. If the library also hosts its own runnable root,
`extern crate self as my_widgets;` lets the same path resolve internally.

There are two Rust types to understand:

- The `#[pax]` type declares the properties visible to authors.
- Its `InstanceNode` implementation supplies construction and runtime hooks.
  A shared `BaseInstance` carries the compiler-provided configuration.

Create `src/runtime_marker.rs` with this minimal, non-drawing primitive:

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

These three methods are required by `InstanceNode`. The flags make this a
non-drawing node that does not intercept pointer input. Canvas primitives use
`Layer::Canvas` and implement rendering hooks.

In `lib.rs`, add the module and expose its author-facing type:

```rust
pub mod runtime_marker;
pub use runtime_marker::RuntimeMarker;
```

It can now be instantiated in a template:

```pax
<RuntimeMarker value=0.5 />
```

This creates a runtime node that paints nothing. Add the hooks your
capability needs.

### Implement behavior at the right level

An `InstanceNode` is shared by repeated occurrences of a template node.
Each occurrence has its own `ExpandedNode`(s), properties, geometry, and lifecycle. Broadly, there will be 0 or more `ExpandedNode`s per `InstanceNode` as a function of control flow -- zero `ExpandedNode`s if an element is disabled by an `if`-false branch, or multiple `ExpandedNode`s when repeated by a `for` loop.

Keep per-occurrence mutable state on the expanded node or in its attached
effects so repeated items remain independent.

Runtime hooks receive the expanded node. Access its typed properties with
`expanded_node.with_properties_unwrapped(|properties: &mut RuntimeMarker| {
... })`, and use `transform_and_bounds` for its resolved geometry. This is
lower-level access than a component handler's `NodeContext`; keep ordinary
application actions in [event handlers](event-handling-rust.md).

In reactive effects and rendering hooks, read shared properties through their
local views, such as `properties.fill.local().get()`, and declare dependencies
with `properties.fill.untyped()`. This resolves dirty bindings before reading;
a shared `get()` returns the latest published snapshot. `LocalProperty` fields
can be read directly.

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
- **Lighting resources:** return `true` from `has_scene_lighting()` when
  implementing `resolve_scene_light` or `resolve_scene_ambient_light`, even
  while the resource is disabled. Follow `LightSourceInstance` for reactive
  invalidation.
- **Children and cleanup:** a container must manage child expansion and scope;
  overriding mount behavior also means preserving the needed child setup.
  Release subscriptions, resources, and native surfaces on unmount. Respect
  the [received-versus-projected child model](components-composition.md#slots) for container content.

Test repeated instances, reactive updates, resize, transforms, opacity,
clipping, and removal on each supported backend, in debug and release.
Use the implementation from your project's Pax version; these interfaces evolve.

The runtime retains paths from `resolve_local_clip_path` and
`resolve_effect_clip_path`. It tracks layout and placement automatically.
Declare other dependencies through `property_requires_clip_recompute`, which
defaults to `property_requires_occlusion_recompute`. For non-reactive or detached
sources, call `RuntimeContext::mark_node_clip_dirty` when they change.
Clip preparation must be side-effect free. Clips do not define the hit region.

A primitive whose local occlusion path depends only on its layout bounds and
typed coverage properties can opt into retaining that shape across placement
and common-opacity changes:

```rust
fn local_occlusion_path_is_retained(&self) -> bool { true }
fn local_occlusion_path_is_placement_independent(&self) -> bool { true }
```

Use this only when `resolve_local_occlusion_path` depends on local bounds and
content, independently of world transforms, cameras, ancestor opacity, and
scrolling. Declare shape dependencies through `property_requires_occlusion_recompute`.
Nested or non-reactive changes to the shape must call
`RuntimeContext::mark_node_occlusion_dirty`, even when its bounds are unchanged.
An empty result means no coverage. Leave this disabled for world-space overrides.
The standard `Path` primitive demonstrates this cache.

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

This promises that `prepare_canvas_geometry` depends only on local dimensions
and content. Call `RuntimeContext::mark_canvas_node_dirty` for every content
change; the runtime tracks dimensions. Each occurrence can then reuse its
geometry across world-only movement.

For paint invalidation, standard affine primitives observe
`ExpandedNode::canvas_transform_and_bounds`. Use those surface-local coordinates
for painting, not for input or native placement. Native primitives use
`ExpandedNode::native_placement`, which returns a Scroller-relative or world
transform. The chassis must update its coordinate mode, transform, and clip
together; Text and Frame provide examples.

To retain local geometry as its Scroller moves, opt in with:

```rust
fn geometry_is_scroller_local(&self) -> bool { true }
```

Opt in only when hit shapes, local clips, and occlusion coverage depend on
local dimensions and content rather than the Scroller's world pose. Declare
property dependencies and invalidate non-reactive changes. World-dependent
callbacks and posed meshes must keep the default `false`. Perspective, detached
content, and presentation flights still require conservative updates.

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
events, or query other nodes. Paths use nonzero winding; rectangles exclude
their edges. `HitShape::Empty` has no input area. With `3d`, `HitShape::Mesh`
accepts a world-posed convex mesh.

The default uses `resolve_convex_mesh` when available, otherwise the logical
rectangle. Paint opacity and shader effects do not define the hit region,
which may extend outside layout or painted bounds.

Typed properties and presentation changes trigger updates. After changing
non-reactive shape data, call `RuntimeContext::mark_node_input_dirty(node.id.to_u32())`.
Use `property_requires_input_recompute` to exclude properties only when they
cannot affect input geometry or scrolling. Prepared shapes must not own live
nodes or subscriptions. Use `ctx.raycast` to query input geometry.

### Native integration and engine changes

A userland primitive can use the existing rendering and runtime interfaces.
A completely new native widget may also need message types, platform-side
creation/update/deletion handlers, event serialization, and accessibility
behavior. Setting `Layer::Native` alone does not create that support.

Native integration can span `pax-message` and each target's interface.
New rendering operations or template syntax may also require engine or
compiler changes. State which targets your primitive supports.

When adding data that must cross the compiler/runtime boundary, update the
release representation and its round-trip tests too. A primitive's normal
property declaration participates in generated descriptors; adding a new
manifest field or value form entails a broader audit. See
[How Pax Runs](how-pax-runs.md) for the execution model and the
[cartridge API reference](api/internal/pax-runtime/cartridge.md) for the current
runtime boundary.

### Source examples to study

Read these alongside the code in your checkout:

- [`Ellipse` / `EllipseInstance`](https://github.com/paxdotdev/pax/blob/main/pax-std/src/drawing/ellipse.rs):
  a bounded canvas primitive with properties, dirty tracking, geometry,
  material-aware drawing, and coverage.
- [`Group` / `GroupInstance`](https://github.com/paxdotdev/pax/blob/main/pax-std/src/core/group.rs):
  child expansion, layout measurement, and conditional native-surface
  integration.
- [`Text` / `TextInstance`](https://github.com/paxdotdev/pax/blob/main/pax-std/src/core/text.rs):
  native create/update/delete messages and text measurement. Follow the
  message to the target interface for the platform half.
- [`InstanceNode`, `BaseInstance`, and `InstantiationArgs`](https://github.com/paxdotdev/pax/blob/main/pax-runtime/src/rendering.rs):
  the runtime contract and default hook implementations.
- [`ComponentInstance`](https://github.com/paxdotdev/pax/blob/main/pax-runtime/src/component.rs):
  the engine implementation behind ordinary template-backed components,
  including scope and slot projection.

The [runtime API reference](api/internal/pax-runtime/rendering.md#instancenode)
describes the hooks. These source links follow `main`; use the corresponding
files at your dependency's version when implementing a primitive.

## Read more

See [Drawing & Styling](drawing-styling.md) for existing drawing elements and
[How Pax Runs](how-pax-runs.md) for the runtime and rendering model.

## Shader primitives

Enable `pax-kit/shaders`, or `pax-engine/shaders` for a primitive library that
depends directly on the engine. See [Shader containers](compositing-effects.md#experimental-shader-containers)
for dependency setup and target restrictions.

`InstanceNode::shader_effect` is an experimental extension point for a
GPU-only subtree filter. Return `Some(ShaderEffect)` from a primitive with
`Layer::Canvas`. Keep returning `Some` throughout the node's mounted lifetime;
use an identity pass or parameter value to disable filtering. The renderer replaces the descendants’ GPU presentation with the final pass
output. It captures their pixels when a pass requests a subtree input. The original nodes remain
responsible for native coverage and hit testing.

Start with `pax-std/src/shaders/gaussian_blur.rs` or `impressionist.rs` and their
WGSL files. The default mount hook expands children and calls
`bind_shader_effect` to subscribe to inputs. If you override mount, preserve
both steps. Exclude shader-only properties from
`property_requires_occlusion_recompute`; common geometry and opacity remain
tracked independently.

A `ShaderProgram` contains 1–8 ordered passes. Each declares WGSL source,
a diagnostic label, two inputs (the subtree, a solid color, or an earlier pass), a resolution
divisor of 1, 2, 4, 8, or 16, and up to 32 parameters.
`ShaderEffect.parameters` supplies matching values for each pass. Supported
types are `Float`, `Uint`, `Vec2`, and `Vec4`; floats must be finite.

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

`ShaderEffect.outset` bounds the whole recipe's local sampling displacement
and output expansion. Include the combined support of consecutive passes and
keep it stable during parameter animation. Too small a value clips output or
creates tile seams; too large a value increases memory and work. Output textures
are limited to 256 MiB per physical tile.

Parameter-only changes can reuse source pixels. Changes to descendants,
clips, lighting, or nested effects may require new captures. Programs live in
compiled Rust; public inputs use ordinary property serialization in both debug
and baked release builds. See the [shader API](api/pax-runtime-api/shader_effect.md)
for pass definitions and validation.

Read [shader container composition](compositing-effects.md#experimental-shader-containers)
for clipping, native overlap, and the current target/content restrictions.
