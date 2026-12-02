# mesh3::paint
<!-- summary: Opaque base paints for triangle meshes and source-space gradients on extrusions. -->
<!-- tags: api, pax-runtime-api -->

Opaque base paints for triangle meshes and source-space gradients on extrusions.

## Structs
### `SectionLinearGradient`
A linear gradient resolved in the source leaf's unscaled logical bounds.

#### Properties
##### `origin`
Type: [`f32`; 2]

Gradient origin relative to the scale pivot, in half-width and half-height units.

##### `axis`
Type: [`f32`; 2]

Dotting the displacement from the origin with this vector gives the distance
along the gradient in logical pixels, including on non-square sections.

#### Implementations
##### `resolve`
<pre><code class="api-signature language-rust ignore">pub fn resolve(gradient: &amp;<a href="../../../api/pax-runtime-api/drawing.md#lineargradient">LinearGradient</a>, bounds: (f64, f64)) -&gt; Option&lt;Self&gt;</code></pre>

Resolves an opaque gradient with ordered stops. The GPU samples the first eight
stops, matching vector paint. Coincident stops preserve a hard color boundary.

##### `resolve_with_offset`
<pre><code class="api-signature language-rust ignore">pub fn resolve_with_offset(gradient: &amp;<a href="../../../api/pax-runtime-api/drawing.md#lineargradient">LinearGradient</a>, bounds: (f64, f64), offset: [f64; 2]) -&gt; Option&lt;Self&gt;</code></pre>

Resolves an opaque gradient for a section whose paint bounds are offset from the pivot.
The offset locates the center of the paint bounds in half-width and half-height units.

##### `stops`
<pre><code class="api-signature language-rust ignore">pub fn stops(&amp;self) -&gt; &amp;[(f32, <a href="../../../api/pax-runtime-api/color.md#color">Color</a>)]</code></pre>

Ordered distances along the source gradient and their opaque colors.

## Enums
### `OpaqueMeshPaint`
Base paint for an opaque solid. A section gradient follows the source leaf through its sweep.

#### Variants
##### `Solid`([`Color`](../../../api/pax-runtime-api/color.md#color))
One color for every triangle.

##### `LinearGradient`(`Rc`<[`SectionLinearGradient`](../../../api/pax-runtime-api/mesh3/paint.md#sectionlineargradient)>)
Paint in the original cross-section, shared by both caps and all walls.
