# shaders::sateen
<!-- summary: API docs for pax-std::shaders::sateen. -->
<!-- tags: api, pax-std -->

## Structs
### `Sateen`
A panel of gathered cloth. The shader supplies its uniform body colour.
The host supplies a cyclic phase and scoped Pax lights.

#### Properties
##### `body_color`
Type: `Property`<[`Color`](../../../api/pax-runtime-api/color.md#color)>

Opaque cloth tint, independent of the lights. Defaults to black sateen.

##### `phase`
Type: `Property`<`f64`>

##### `spacing`
Type: `Property`<`f64`>

Average fold pitch in logical pixels.

##### `depth`
Type: `Property`<`f64`>

##### `sheen`
Type: `Property`<`f64`>

##### `roughness`
Type: `Property`<`f64`>

##### `half_resolution`
Type: `Property`<`bool`>

##### `identity`
Type: `Property`<`bool`>

#### Implementations
###### `DEFAULT_DRAFT_SPEED`
Playback speed used by the fixture and website for the passive side draft.

###### `INITIAL_PHASE`
The tuned starting pose, in turns of the draft cycle.

##### `advance_draft`
<pre><code class="api-signature language-rust ignore">pub fn advance_draft(ctx: &amp;<a href="../../../api/internal/pax-runtime/api.md#nodecontext">NodeContext</a>, last_ms: &amp;Property&lt;f64&gt;, phase: &amp;Property&lt;f64&gt;, speed: f64)</code></pre>

Advance the cyclic cloth phase at the fixture’s desktop or compact cadence.
Initialize `last_ms` when the visible clock mounts to resume the held pose.
