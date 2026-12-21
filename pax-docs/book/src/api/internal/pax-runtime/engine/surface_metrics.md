# engine::surface_metrics
<!-- summary: Canonical logical-to-physical backing contract for both planning and allocation. -->
<!-- tags: api, pax-runtime -->

Canonical logical-to-physical backing contract for both planning and allocation.

## Structs
### `RasterDensityTracker`
Grow immediately at display-quality density, but wait for a stable scale
before shrinking (normally 500 ms, up to 750 ms during scroll preparation).
Logarithmic upward quantization bounds extra density to
about 4.5% and makes rotation/floating-point noise allocation-inert.

#### Implementations
##### `release_excess_density`
<pre><code class="api-signature language-rust ignore">pub fn release_excess_density(&amp;mut self) -&gt; bool</code></pre>

Discard shrink hysteresis when excess retained density prevents visible
coverage from fitting. The current quantized target still supplies full
display quality; only density kept for allocation reuse is released.

## Functions
### `installed_surface_metrics`
<pre><code class="api-signature language-rust ignore">pub fn installed_surface_metrics(width: f64, height: f64, backing: [u32; 2], density_clamped: bool) -&gt; SurfaceMetrics</code></pre>

Allocation consumes the already planned physical size; it must not apply
display scale a second time or reconstruct it from a different snapshot.

---

### `projected_surface_metrics`
<pre><code class="api-signature language-rust ignore">pub fn projected_surface_metrics(width: f64, height: f64, density: [f64; 2], limit: u32) -&gt; SurfaceMetrics</code></pre>

Size a backing at the projected display density, including densities below
one for minified content. Only a backend hard limit may reduce that density.
