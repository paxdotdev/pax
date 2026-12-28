# loading
<!-- summary: Read-only progress and actions scoped to a loader and its descendants. -->
<!-- tags: api, pax-runtime-api -->

Read-only progress and actions scoped to a loader and its descendants.

## Structs
### `LoaderContext`
Loader-scoped, UI-thread handle returned by `NodeContext::loader()`.
It does not retain the host or expose its writable state property.

#### Implementations
##### `cancel`
<pre><code class="api-signature language-rust ignore">pub fn cancel(&amp;self) -&gt; bool</code></pre>

Request cancellation without re-entering the host from an event handler.

##### `observe`
<pre><code class="api-signature language-rust ignore">pub fn observe(&amp;self) -&gt; LocalProperty&lt;Option&lt;<a href="../../api/pax-runtime-api/loading.md#loaderstate">LoaderState</a>&gt;&gt;</code></pre>

Observe state through a one-way property suitable for `ctx.watch`.
Writes to the returned property never mutate the host's loading state.
The observation becomes `None` when the host closes the experience.

##### `retry`
<pre><code class="api-signature language-rust ignore">pub fn retry(&amp;self) -&gt; bool</code></pre>

Request a supported retry. Returns false after close, when unsupported,
or while another action is already queued. The host services it later.

##### `snapshot`
<pre><code class="api-signature language-rust ignore">pub fn snapshot(&amp;self) -&gt; Option&lt;<a href="../../api/pax-runtime-api/loading.md#loaderstate">LoaderState</a>&gt;</code></pre>

Read the current snapshot; `None` means the loading experience has closed.

---

### `LoaderDownload`
Web module transfer counters for the current boundary. Unknown totals remain `None`.

#### Properties
##### `received_bytes`
Type: `u64`

Decoded bytes received during the current attempt.

##### `total_bytes`
Type: `Option`<`u64`>

Expected decoded size, when the build manifest or transport provides it.

#### Implementations
##### `percent`
<pre><code class="api-signature language-rust ignore">pub fn percent(&amp;self) -&gt; Option&lt;<a href="../../api/pax-runtime-api/color.md#percent">Percent</a>&gt;</code></pre>

Decoded byte progress in 0%..=100%, or `None` without a positive total.

---

### `LoaderMount`
Preparation of the initial presentation, excluding independent background work.

#### Properties
##### `percent`
Type: `Option`<[`Percent`](../../api/pax-runtime-api/color.md#percent)>

Estimate from discovered work. Unknown while the denominator is unavailable.

---

### `LoaderState`
One loader snapshot. Editing a snapshot never changes the host.

#### Properties
##### `kind`
Type: [`LoaderKind`](../../api/pax-runtime-api/loading.md#loaderkind)

What is being prepared.

##### `stage`
Type: [`LoaderStage`](../../api/pax-runtime-api/loading.md#loaderstage)

Current loading stage.

##### `attempt`
Type: `u64`

Zero-based attempt number. A retry starts a new attempt.

##### `percent`
Type: `Option`<[`Percent`](../../api/pax-runtime-api/color.md#percent)>

Monotonic estimate for this attempt. Only readiness can report 100%.

##### `elapsed_ms`
Type: `u64`

Milliseconds since this attempt began.

##### `stage_elapsed_ms`
Type: `u64`

Milliseconds since the current stage began.

##### `download`
Type: [`LoaderDownload`](../../api/pax-runtime-api/loading.md#loaderdownload)

Decoded download counters, independent of presentation readiness.

##### `mount`
Type: [`LoaderMount`](../../api/pax-runtime-api/loading.md#loadermount)

Progress toward the first usable presentation.

##### `error`
Type: `Option`<`String`>

Human-readable failure information, when available.

##### `can_retry`
Type: `bool`

Whether the owner can safely retry.

##### `can_cancel`
Type: `bool`

Whether the owner currently accepts cancellation.

## Enums
### `LoaderKind`
The owner whose first presentation this loader accompanies.

#### Variants
##### `Application`
Initial application startup.

##### `Route`
A deferred route, including its first presentation on a deep link.

##### `Deferred`
A live Deferred boundary.

#### Implementations
##### `as_str`
<pre><code class="api-signature language-rust ignore">pub fn as_str(self) -&gt; &amp;&#39;static str</code></pre>

Stable lowercase spelling exposed as `@loader.kind`.

---

### `LoaderStage`
Current stage of one loading attempt.

#### Variants
##### `Downloading`
Fetching and compiling the required Web modules.

##### `Preparing`
Mounting, measuring and preparing the visible content.

##### `Ready`
The first presentation is ready, including any requested preflight.

##### `Revealing`
The loader is exiting. Input in the new subtree waits for its exit.

##### `Active`
The content has been presented and activated.

##### `Failed`
Loading failed. Consult the error and retry capability.

##### `Cancelled`
This attempt was cancelled.

#### Implementations
##### `as_str`
<pre><code class="api-signature language-rust ignore">pub fn as_str(self) -&gt; &amp;&#39;static str</code></pre>

Stable lowercase spelling exposed as `@loader.stage` in Pax.
