# shader_effect
<!-- summary: Renderer-owned subtree and backdrop filters for userland primitives. -->
<!-- tags: api, pax-runtime-api -->

Renderer-owned subtree and backdrop filters for userland primitives.

Programs are Rust resources, not template values. Expose ordinary `Property<T>` inputs on
a primitive and resolve them into an instance through `InstanceNode::shader_effect`.
Available with the opt-in `shaders` Cargo feature, normally enabled on
`pax-kit` or `pax-engine` to include the corresponding renderer support.

## Structs
### `CompositorEffect`
A rounded backdrop the platform compositor can sample across render surfaces.
With `shaders`, a primitive in an Overlay or Scroller can return this from
`InstanceNode::compositor_effect`. Web supports blur, saturation, tint and edge lighting.
A host without displacement support keeps the other operations.

#### Properties
##### `corner_radius`
Type: `f64`

Corner radius in local logical pixels.

##### `blur`
Type: `f32`

Blur radius in logical pixels. Zero leaves the backdrop sharp.

##### `saturation`
Type: `f32`

Saturation multiplier. One preserves the original saturation.

##### `tint`
Type: [`f32`; 4]

Straight RGBA channels in 0–1, blended over the filtered backdrop.

##### `edge_light`
Type: `f32`

Strength of a narrow reflection at the edge of the filtered surface,
from 0 to 1. The tint thins there to let backdrop colors through.
Defaults to zero for a uniform tint.

##### `displacement`
Type: `Option`<[`DisplacementMap`](../../api/internal/pax-message/index.md#displacementmap)>

Optional interleaved X/Y bytes, sampled over the local rectangle
after blur and before saturation. Each shift is `scale * (byte / 255 - 0.5)` logical pixels.

---

### `ShaderEffect`
Current instance parameters and its conservative sampling/output support.

#### Properties
##### `program`
Type: &'`static` [`ShaderProgram`](../../api/pax-runtime-api/shader_effect.md#shaderprogram)

Immutable recipe shared across mounted instances.

##### `lighting`
Type: `Option`<[`ShaderLighting`](../../api/pax-runtime-api/shader_effect.md#shaderlighting)>

`Some(Default::default())` requests this node's scoped scene lights and camera.
Use `scene_light_mask()` and `scene_incident_light(p, slot)` to shade eligible lights
individually, with `scene_view_direction(p)` pointing toward the camera in world space.
`scene_specular(p, tangent_normal, shininess)` sums reflected light and `scene_ambient()`
returns ambient illumination. `None` supplies no illumination and creates no light dependency.

##### `parameters`
Type: `Vec`<`Vec`<[`ShaderValue`](../../api/pax-runtime-api/shader_effect.md#shadervalue)>>

One ordered value list per pass, matching that pass's schema.

##### `outset`
Type: `f64`

Maximum absolute sampling displacement/output expansion on either local axis, in logical pixels.
Keep this envelope stable during animation to reuse captures and attachments.

#### Implementations
##### `encode_parameters`
<pre><code class="api-signature language-rust ignore">pub fn encode_parameters(&amp;self) -&gt; Result&lt;Vec&lt;Vec&lt;u8&gt;&gt;, String&gt;</code></pre>

Validate the recipe and encode its parameters. Shader syntax is checked by the GPU backend.

---

### `ShaderLighting`
Opt-in scene lighting for an effect's container plane. The runtime resolves the
world frame and scoped light mask; low-level renderer callers supply them directly.
Captured children retain their own material geometry; shader lighting samples this
one plane, not a depth or normal map of the subtree.

#### Properties
##### `surface`
Type: [`LightingSurface`](../../api/pax-runtime-api/rendering.md#lightingsurface)

##### `light_mask`
Type: `u32`

---

### `ShaderParameter`
A named field in the generated WGSL `parameters` uniform.

#### Properties
##### `name`
Type: &'`static` `str`

ASCII WGSL identifier used as `parameters.name`.

##### `ty`
Type: [`ShaderParameterType`](../../api/pax-runtime-api/shader_effect.md#shaderparametertype)

Uniform member type; values must match exactly.

---

### `ShaderPass`
A WGSL fragment pass. Implement `fn effect(p: vec2<f32>) -> vec4<f32>`.
`p` and `sample_input0/1(p)` use effect-local logical pixels; output is premultiplied RGBA.
The engine supplies entry points, texture bindings, transparent-outside sampling and uniforms.

#### Properties
##### `label`
Type: &'`static` `str`

Asset/source name included in shader diagnostics.

##### `source`
Type: &'`static` `str`

WGSL function definitions, typically packaged with `include_str!`.

##### `parameters`
Type: &'`static` [[`ShaderParameter`](../../api/pax-runtime-api/shader_effect.md#shaderparameter)]

Ordered schema for the generated `parameters` uniform.

##### `inputs`
Type: [[`ShaderInput`](../../api/pax-runtime-api/shader_effect.md#shaderinput); 2]

Sources of `sample_input0` and `sample_input1`; repeat one source when only one is needed.

##### `downsample`
Type: `u32`

Resolution divisor: 1 is full resolution; 2, 4, 8 and 16 are supported.

---

### `ShaderProgram`
Immutable userland pass recipe. At most eight passes and 32 parameters per pass.

#### Properties
##### `label`
Type: &'`static` `str`

Human-readable name included in renderer diagnostics.

##### `passes`
Type: &'`static` [[`ShaderPass`](../../api/pax-runtime-api/shader_effect.md#shaderpass)]

Ordered passes; the last pass supplies the premultiplied output.

#### Implementations
##### `samples_backdrop`
<pre><code class="api-signature language-rust ignore">pub fn samples_backdrop(&amp;self) -&gt; bool</code></pre>

Whether any pass samples earlier draws on the same canvas.

##### `samples_subtree`
<pre><code class="api-signature language-rust ignore">pub fn samples_subtree(&amp;self) -&gt; bool</code></pre>

Whether any pass needs the rasterized GPU descendants.

## Enums
### `ShaderInput`
Image input to a pass. Earlier outputs share the capture's logical coordinate domain.

#### Variants
##### `Subtree`
The rendered descendants before this effect.

##### `Backdrop`
Earlier GPU draws in this canvas, within the effect bounds plus its sampling outset.
Use on a leaf draw with no captured children. Native elements and separate canvas
layers (including independently scrolling layers) are outside this image.
A program can sample either a backdrop or its subtree, never both.

##### `SolidColor`([`u8`; 4])
A uniform rectangle over the primitive’s local layout bounds, in straight RGBA8.
Sampling returns premultiplied color, with transparency outside the rectangle.
A program with no `Subtree` input runs without rasterizing descendants.

##### `Pass`(`usize`)
Zero-based index of an earlier pass in this program.

---

### `ShaderParameterType`
One host/shader parameter type. Every member occupies a 16-byte uniform slot.

#### Variants
##### `Float`
##### `CellSpacing` `{` `padding`: `u32` `}`
Positive float spacing of a square grid in effect-local pixels. A pass may declare
one grid. Implement `prepare_cell(cell: vec2<i32>) -> vec4<f32>` and use
`load_cell(cell)` in `effect`. Padding is the maximum lookup radius in cells
around the output's cell. Outlying lookups are evaluated directly.

##### `Uint`
##### `Vec2`
##### `Vec4`
---

### `ShaderValue`
A resolved value, encoded explicitly rather than casting Rust structs into GPU memory.

#### Variants
##### `Float`(`f32`)
##### `Uint`(`u32`)
##### `Vec2`([`f32`; 2])
##### `Vec4`([`f32`; 4])
#### Implementations
##### `encode`
<pre><code class="api-signature language-rust ignore">pub fn encode(self) -&gt; Result&lt;[u8; 16], String&gt;</code></pre>

Encode one little-endian, zero-padded uniform slot; reject non-finite floats.

##### `ty`
<pre><code class="api-signature language-rust ignore">pub fn ty(self) -&gt; <a href="../../api/pax-runtime-api/shader_effect.md#shaderparametertype">ShaderParameterType</a></code></pre>

The uniform schema type represented by this value.
