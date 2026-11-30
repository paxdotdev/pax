# scene_geometry::local_outlines
<!-- summary: Retained CPU contours for paths that resolve to the same local painted shape. -->
<!-- tags: api, pax-runtime -->

Retained CPU contours for paths that resolve to the same local painted shape.

## Structs
### `AppearanceCoverageShape`
Paint inputs that change the union of a fill and its expanded stroke contours.

#### Implementations
##### `new`
<pre><code class="api-signature language-rust ignore">pub fn new(fills: &amp;[<a href="../../../../api/pax-runtime-api/drawing.md#fill">Fill</a>], strokes: &amp;[<a href="../../../../api/pax-runtime-api/drawing.md#stroke">Stroke</a>]) -&gt; Self</code></pre>

Captures the active fill and ordered, visible stroke geometry in the current property graph.

##### `outline`
<pre><code class="api-signature language-rust ignore">pub fn outline(&amp;self, path: &amp;BezPath) -&gt; BezPath</code></pre>

Builds exact local coverage without consulting retained geometry.
