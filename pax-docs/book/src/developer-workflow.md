# Developer Workflow and Tools
<!-- summary: Build a reliable edit, reload, inspect, and capture loop with the Pax CLI. -->
<!-- tags: workflow, cli, hot-reload, inspection, screenshots, logs, formatting, debugging -->

Once your project is running, most interface work follows a short loop: change
the source, see the result, try an interaction, and inspect anything you cannot
explain from the screen alone. Pax's development tools let you move between
the running interface and the source that produced it.

Start with a project from [Getting Started](getting-started.md). Commands in
this chapter run from that project's directory unless stated otherwise. The
web examples need an open browser tab connected to the running application.

## Editing a component definition

A tool editing the active component with an empty stage selection targets the
declaring type and a public property. An assignment on a selected child belongs
to that child's node in the containing template. For example, changing a
`WaveSample` declaration affects callers that inherit it. Changing
`<WaveSample amplitude=9/>` affects that use. See
[default precedence](state-properties.md#precedence-and-reset).

On macOS, drag **Pax Portal** from its disk image into **Applications**. Open
it from Spotlight and choose a project from **Projects**, or use **Open
Project…** to pick a folder containing `Cargo.toml`. From a terminal,
`pax-cli portal .` opens the current project in the same app. Portal shows
the current step and elapsed time while it opens the native preview. Choose
**Show build output** to follow a cold build or read a failed attempt.

If a managed Web rebuild fails, the last successful preview can keep serving.
Choose **Log** on the project row for the compiler output. After correcting
the cause, choose **Retry Web** to rebuild on the same server. **Stop** ends
the managed session and **Resume** starts it again.

**Projects** lists sessions by their most recent run, successful build, or live
template edit. Older dev servers report live edits through connected previews.
Opening a browser tab or reading the log keeps the order stable.
A managed `pax-cli run --bg` appears here automatically. **Find servers** can
attach a separately launched Pax dev server. A static HTTP server serving a
release build has no Pax development session to discover.

Each project in **Projects** shows its last captured preview. While the desktop app is running, Portal
can take a small frame from a visible Mac preview in **Play**, or from a visible
Web preview built with thumbnail support. Opening a preview or applying an
edit makes it eligible for capture. Portal refreshes the thumbnail at most
once every three minutes per project. The image stays on the project row
after you stop the server or reopen Portal. A project with no capture shows
its initial. Browsing these images reads the local cache.

Choose **Design** in the project tab. Source editing uses the project's
designtime build and design server. If **Layers** shows **Preview update
needed**, Portal asks the managed server to check the project's dependencies.
An older runtime may still provide selection outlines and properties.
If it lacks support for Layers or cannot provide geometry for marquee
selection and transform handles, update the project's Pax dependencies
and rebuild. Portal uses the versions the project selects. If the server
itself predates these checks, update its CLI and restart that session once.

You can keep working in the last successful Mac preview during a rebuild.
Choose **Show build output** to follow it. On success, the guest app starts
with fresh state in the same tab. Portal keeps **Play** or **Design** active
and tries to restore the component and selection from the template.

The breadcrumb shows the active component. With nothing selected, **Component
defaults** edits that component’s top-level `@defaults`. Double-click a component
to enter its definition. In a property cell, enter a literal such as `0.40` or
a formula such as `=self.density * 0.5`. **Reset** removes the declaration and
reveals the Rust default. A caller that sets its own amplitude keeps that value.

Select an element to edit the assignment in the containing template. Entering
`=outer_amp` on a selected instance writes `amplitude={outer_amp}` on that
tag. **Reset** (↺) removes the assignment so the instance inherits its value again.
Both editors support **Undo**. A saved file-backed Pax template reloads in
connected development previews. Changes to an inline template or a primitive’s
Rust property declaration take effect after a rebuild.

**Moving and resizing in Design mode**

With the Design canvas focused, press Tab to hide the project tabs, tools,
selection outlines and bottom bar. Press Tab again to restore the same
workspace. The top toolbar stays visible. Use **Hide UI** and **Show UI**
there when the running app or a text field handles Tab.

On Mac, hold Space and drag to pan the canvas, or scroll with two fingers
over the stage. Use ⌘+ and ⌘− to zoom around the center. Press ⌘0 to fit
the whole stage between Layers and Properties. To zoom into a region,
hold Z and drag a box at least 50 pixels wide and tall. Release to fit it
or press Escape to cancel. Click the zoom percentage to recenter at 100%.

These controls leave the project layout, selection and undo history alone.
**Play** shows the app at its normal scale. Return to **Design** to resume
the same view. To scroll inside the project while designing, hold Option
as you scroll.

Click an element on the canvas or in **Layers**. The tree shows mounted
elements in the active component. Expand a parent to reach an element hidden
behind another. Double-click a component to enter it, or use **Back** to return.
Toggle **Layers** to make more room for the canvas.

The inspector pairs X and Y under **Position** and width and height under
**Layout** when there is room. Click a value to edit it across the full
row. Use **ƒx** beside the value for a formula or click a color swatch
for the picker. **More properties** reveals additional transform, sizing
and input settings. The available controls depend on the element and its
source.

In a Mac editor with **Commands**, hold Shift and click to add or remove an
element on the canvas or in Layers. The inspector shows the last element
selected. Switching to Play and back remembers the selection and component
when the preview can still identify them. **Undo** (⌘Z) steps through
selection changes and edits saved in Design. Undoing a selection leaves
the files alone.

Open **Commands** with the button or ⌘K. From Play this also enters Design.
Search for **Duplicate** to copy one selected element. Choose **Color Picker**
for an element with one editable, unbound `Color` property or a shape with
an inline color such as `fill=rgb(22, 133, 145)`. Check the label, adjust
the color and choose **Apply Color** to save an RGB or RGBA literal. Cancel
or close the picker to discard the draft. Reopen it if the selection changes.
Edit gradients, formulas and explicit [fill lists](drawing-styling.md)
directly in the template.

To make a
[geometric mask](compositing-effects.md#shape-content-with-a-mask), select
the content first and the shape second. For example, select a rectangle,
then Shift-click a star path. Choose **Mask Selection**, check the two roles
and swap them if needed. **Apply Mask** wraps both elements in one full-size
`Mask` and selects the wrapper after the preview reloads. **Undo** restores
the original source and selection if the file still matches the saved edit.

This operation needs a development build that already includes the standard
`Mask` component. Choose two separately authored siblings with only whitespace
between them in the template. They can be at the template root or nested
inside standard Groups and Frames with explicit inline width and height.
For auto layouts, repeated items or more complex subtrees, edit the template
directly.

For an editor that writes a template directly, the development server can
record one external change for **Undo**. Take a
[`Checkpoint`](api/internal/pax-message/authoring.md) for the component and
its current source stamp first. After one compatible reload, send
`RecordExternal` with the ticket and the full Git blob IDs reported by the
editing tool for the original and updated contents. This records an inverse
without writing the file a second time. If either version differs, the
ticket expires, or another edit intervenes, review the source directly.
The server keeps up to four checkpoints for four minutes each, for
project-owned `.pax` files of up to 1 MiB. It does not lock out other writers.

In the GPU preview of Increment Cube, click the cube once in **Play** and
switch to **Design**. Double-click the cube to enter `IncrementCube`. Clicking
the number selects the face's `Text` element. Choose `#cube` in **Layers** to
resize the whole cuboid. When the cube faces away from you, dragging its
right handle still keeps the left edge in place. This example also embeds
`increment.pax` in Rust for the website's source viewer, so saving an edit
triggers a [rebuild](#hot-reloading) and can reset the counter.

| Gesture | Result |
| --- | --- |
| Drag an element | Move it. Hold Shift to lock the dominant axis. |
| Drag a square handle | Resize an edge or corner. Hold Shift to keep the aspect ratio. |
| Drag the round handle | Rotate around the Pax anchor. Hold Shift for 45° steps. |
| Option-drag an element | Leave the original in place and preview a copy as an outline. |
| Option-drag a resize handle | Resize around the element’s anchor. |
| Command-click an element | Duplicate the element and its children. |
| Hold Command while dragging | Temporarily disable alignment snapping. |
| Press Escape during a drag | Cancel without writing to disk. |

Guides show alignments with nearby edges and centers, including the edges
of a rectangle with `_raycastable=false`.
Releasing the pointer saves one edit in the containing template. **Undo**
reverses the whole gesture.
For example, dragging a rectangle with `x=50%` and `y=20px` keeps the
horizontal position in percent and the vertical position in pixels. An
omitted position usually becomes a percentage. A full-size child without an
explicit anchor uses pixels so it can move.

Command-click normally offsets the copy slightly. If a formula controls
either position, Portal keeps the binding and the copy can cover the
original. Use **Layers** to select between them.

Drag handles and property cells edit one template element at a time.
Use the property cell to change a formula. A drag leaves the binding intact.
If the file changes during a drag, Portal cancels the gesture so you can
retry against the updated preview.
Moving within a Stacker keeps the element in its current cell. Use the
inspector for elements with an additional `transform` chain or perspective.

A repeated element shares its authored settings with every occurrence.
After a reload, if Portal cannot identify the occurrence you entered, it
returns to the containing component. Double-click the row in **Layers**
to enter it again.

The local design server accepts JSON `POST` requests at
`/_pax/authoring/defaults`. A local client reads the server's grant from
`authoring/server-<port>.json` in the Pax development registry, checks the
project path, and sends the secret as a Bearer token. The request forms are
defined in `pax_message::default_authoring`.

| Action | Request | Result |
| --- | --- | --- |
| `describe` | `owner`, the canonical type ID | Declaring file, source form, eligible fields with types, exact authored RHS and UTF-8 byte ranges, editability, active revision stamp and source version |
| `commit` | Unique `id`, `owner`, `property`, returned `stamp` and `source_version`, and `change` | Saved version, activation and undo ID for a change |
| `undo` | New `id` and the saved `edit` ID | Restore the previous bytes if the file still matches the edit |

For example, send `{"action":"describe","owner":"crate::WaveSample"}`. Use
`{"set":"{ self.density * 0.25 }"}` as the commit's `change` to set a formula,
or `"remove"` to remove its declaration. A field with origin `rust` has no
authored RHS. A dependency's canonical definition can be inspected from its
consumer and edited in its owning project. Invalid edits and stale stamps
return HTTP 409. Re-describe after a conflict. Retrying an identical completed
transaction ID returns its result while it remains in the server's recent
history. After a successful save, `activation` indicates template reload,
rebuild, required restart, or an unchanged document. Reopen Rust-backed
definitions after rebuilding.

## Hot reloading

Development `pax-cli run` sessions reload `.pax` templates by default. Rust
changes, including inline templates in `.rs` files, require a rebuild.

Open the same managed Web preview in two tabs. Save a compatible layout
edit in a `.pax` file and both tabs update in place, each keeping its own
runtime state. If you add a handler that needs compilation, the tabs keep
showing the last successful build until the new Web build succeeds. Each
connected tab then reloads the page, starts with fresh runtime state and
resumes receiving template edits.

Pax Process Host also rebuilds active native previews after Rust saves.
With `--fg`, rebuild and restart the native app yourself, or refresh the
browser after rebuilding a Web app.
Direct native `cargo run` does not start the template-reload server.

| Mode | Saved `.pax` changes |
| --- | --- |
| `pax` (default) | Reload the mounted interface |
| `off` | Apply on the next build and restart |

```sh
pax-cli run --target web --hot-reload=pax
pax-cli run --target web --hot-reload=off
```

Legacy `all` maps to `pax` with a migration notice; `logic` reports an error.
Rust logic replacement is no longer supported.

### Target support and restart boundaries

Template reload is available in development on every supported target,
including alpha Windows, Linux, and Android. A new component type or event
handler may need compiled information missing from the running app; follow
the reload diagnostic and rebuild.

On Android, `pax-cli run --target android` supplies the development connection;
keep the CLI running. Rust and bundled asset changes require rebuilding and
relaunching. Use `adb logcat -s Pax` for native logs. For presentation counters,
launch the Activity with:

```sh
adb shell am start -n your.package/dev.pax.PaxActivity --ez pax.diagnostics true
```

The counters include pending updates, GPU surfaces, asset loading, and frame
durations. Emulator results do not establish physical-device performance.

Template reload preserves the initialized root and its dependencies. Affected
nodes can still unmount and remount, revoking their scopes and recreating local
stores. When a template remounts a `Scroller`, Pax preserves its horizontal and
vertical pixel offsets if it can uniquely match the scroller before and after the
edit. For example, you can scroll down to a heading, edit its copy, and see the
change there without scrolling back. An explicit `id` on a scroller helps keep
its identity stable when inserting siblings. Changing an axis's starting offset
takes precedence on that axis. New, removed, or ambiguous scrollers do not
inherit another scroller's position.

This preserves a position, not an anchor to a particular paragraph: edits above
the viewport can move content, and shorter content can clamp the offset. It
doesn't apply to a page refresh or app restart. Focus and arbitrary node-local
state need not survive a template edit.
Connecting to a server with the same template keeps the mounted scene. If the
server has newer template content, initial synchronization applies it through
reload. See [provider lifetime rules](components-composition.md#lifetime-and-lookup-errors).
Disabling reload preserves development inspection. Release builds disable
both reload and this inspection workflow.

### Configure a project default

```toml
[package.metadata.pax.dev]
hot_reload = "pax"
```

Selection precedence is the `--hot-reload` flag, then `PAX_HOT_RELOAD`, then Cargo
metadata, then the `pax` debug default. The same migration rules apply to every
source of the setting. The CLI owns development orchestration. Both `init!` and
`init_with!` initialize in the current native process; enabling `designtime`
does not change this or start a server.

## Profile a web scene

To follow a blank region through mounting, drawing, and publication, enable the
`profiling` Cargo feature on the application's existing `pax-kit` dependency.
Keep its current version or path and add `"profiling"` to its features. Build
with `pax-cli build --target web --release`, open the WebGPU page with
`?pax_surface_trace=1`, and choose **Capture 20 seconds** in **Surface trace
snapshot**. Reproduce the scroll and choose **Stop / save capture**. The
ordinary release supports the surface inspector too. Its
`metadata.admissionProfiling` field is false and it omits the Rust admission
timeline. Tools that previously called the Web chassis selection replay or
projected-height override directly also need the `profiling` build.

For automated comparisons, use the same controls on the app's mount element.
Choose the relevant mount if the page hosts multiple Pax applications.

```js
const mount = document.querySelector('[data-pax-private-tiles]');
mount.paxCapture.start();
// Perform the interaction, then run this in the same page.
const capture = mount.paxCapture.stop();
```

For a long scroll that fills the Web trace, use `mount.paxCapture.start({extended: true})`
for that recording. This raises the limits from 8,192 events and 2,048 coverage
observations to 16,384 and 4,096. A longer history can use more memory.
The 20-second cutoff and Rust admission limits stay the same.

In the saved report, `admission.events` records enqueue, selection, and
completed attachment. A blocked job gets an `eligible` event when its parent
installs a child list that makes it runnable. A job already queued when
recording started has an `existing-ready` or `existing-blocked` observation.
Its earlier history is unknown. Those initial observations carry frame zero;
`metadata.startFrame` gives the host frame at capture start when available.
Use `arrival` to follow the job, `grant` to find the turn and allowance
in `admission.grants`, and `node` to look up
the element in `admission.nodes`. Names are resolved when the capture stops,
so retired elements can have only their IDs and lifetime epochs. Events and
grants each hold up to 32,768 records. Check `admission.dropped` and the Web
rings' `overwritten` counts before interpreting a gap.

Each `planned-coverage` observation clips a tile to the visible part of its
owner's content. For a horizontal shelf inside a scrolling page, the reported
rectangle uses shelf coordinates even as the shelf moves up the screen.
Compare areas within the same layer and owner.

For an Image, follow its node and asset path to `image-draw-ready`, then its
tile ID, generation, and content revision to `tile-submitted`. The
capture-local `submission` number identifies the exact `tile-published` or
`tile-cleared` receipt even if the tile was redrawn at the same revision.
A tile submitted before capture can publish without a submission number.
Publication records the update to the displayed canvas. Use a screen recording
to measure the first frame in which the visitor actually sees the image, and
repeat the interaction with capture off for frame timings.

If a tile was submitted on time but appeared late, start a Web recording
with `mount.paxCapture.start({extended: true, publication: true})`. This adds
events to the same bounded ring. Follow a `submission` to
`tile-snapshot-ready` when the presenter receives the image or clear, then
look for it in the `submissions` of a `publication` event with phase `sealed`
or `retained-submit`. Compare its tile ID with the batch's `required` IDs.
An already displayed tile can be required without a new submission.

Follow the `batch` number through `waiting-fence`, `waiting-snapshot`,
`coverage-changed` or `lost-snapshot` to see what held up publication.
A probe can report changed coverage without discarding the batch.
`reopened` means the presenter started a repair. A new batch can reuse
the same submission and fence. `published` records the handoff of the
batch and input geometry. These timestamps mark main-thread checks.
They cannot time GPU completion or display refresh directly. A batch
sealed before recording began has no capture-local number.

For the repository's Paxflix benchmark, use `--gesture sustained` for the
original route or `--gesture sustained-full` to reach all 84 shelves. To check
eager scrolling just after the loader disappears, use `--gesture sustained-eager`
with `--start reveal` and a saved reference set from the same layout. Each burst
starts at 6,000 CSS pixels per second in the standard benchmark viewport and
slows to a glide. With saved references, add `--pointer card` to keep the
pointer over the artwork as shelves pass under it. Compare with
`--pointer gutter` to move the mouse without hovering over a card.
The full-window route keeps hover controls active without a pointer light.
By default the benchmark sends no pointer move. Repeat the same gesture with
`--visual-only` to check whether surface tracing affects poster
visibility. This keeps Chrome's clock check and the filmed poster comparison
but omits tile receipts. Check `coverage.maxEntryTravelPx` for how far a
shelf could move between the first scoreable crop and its first recorded
sample. Screencast sample intervals cannot tell you the
display frame rate. See `pax-website/README.md` for the recording commands.

Open a GPU example with `?pax_scroll_perf&pax_surface_trace` and expand
**Surface trace snapshot**. **Profile 2 seconds** observes the current workload
without changing controls or scrolling. Compare the same scene, viewport,
device-pixel ratio, and build configuration.

For callback attribution, add `&pax_work_profile=1` before loading the page,
then choose **Profile CPU work 2 seconds**. It reports reactive effects and
lifecycle handlers by node and template location. WGPU captures also report
rendering work by surface and node, including geometry changes, source
rasterization, and reuse. Both debug and release web builds support profiling.

Use **Engine node ID** / **Inspect node** to connect a trace entry to its
component, template node, and source location. IDs can change after reload;
release builds omit source paths, so locate the template by component name.

These are CPU timings and callback intervals. Nested timings overlap, and a
node can appear on several tiles; do not sum them as unique elements or total
frame time. They do not measure GPU execution or physical display timing.
Profiling adds overhead, so use it to locate work, then compare an
uninstrumented run. Platform profilers cover GPU and presentation analysis.

The panel's **Probe down/up** controls generate scrolling, while ordinary
profiling adds no input. For mixed 2D/3D comparisons, try the
[Surface / Solid fixture](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/solid-intersection),
which includes animation controls and a scroll-driven study.

## Format Pax source

`pax-cli fmt` formats `.pax` files and Pax templates embedded in Rust source.
It accepts a file or directory and recursively visits directories, skipping
generated and dependency folders such as `.pax`, `target`, and `node_modules`.

```sh
pax-cli fmt src
pax-cli fmt --check src
```

The first command writes formatting changes. The second checks without writing
and exits unsuccessfully if files would change, which makes it suitable for
a CI check. With no path, the command starts in the current directory.
`pax-cli format` is the full spelling; `fmt` is its alias.

Use `cargo fmt` for ordinary Rust formatting. Review formatting diffs as you
would other source changes; neither formatter verifies the interface's behavior.

## Choose the intended session

List the live sessions on your machine, then inspect the selected one:

```sh
pax-cli dev list
pax-cli dev status
```

Status reports the session ID, target platform, project location, and connection
details. Check these before using tools, particularly when several projects,
worktrees, or browser tabs are open.

To find a running Web development server before a browser connects, use

```sh
pax-cli dev servers --path examples/fixtures/increment
```

The result lists live servers even before a browser connects. Omit `--path`
to list servers across projects. Each browser tab has its own runtime ID,
inspection mailbox, and application state.

Most `dev` commands accept `--path` for a project or `--session` for an exact
runtime. For example, from a repository checkout:

```sh
pax-cli dev status --path examples/fixtures/increment
pax-cli dev look --path examples/fixtures/increment
```

| Selection | Behavior |
| --- | --- |
| `--path .` | Require the current project's active session; never fall back to another project |
| `--session <id>` | Select that exact live runtime |
| Both flags | Select the runtime and verify that it belongs to the project |
| Neither flag | Try the current project's active session, then the sole live session on the machine |

With multiple runtimes and no designated active session, select an ID from
`dev list`. Session IDs can change after restarting; read them again instead
of hardcoding them into scripts. An explicit project path that has no live
runtime produces an error.

<a id="optimized-web-and-mac-development"></a>

### Optimized development previews

The CLI installs Pax Process Host on the first managed run. It owns a server for each project directory and lets several clients attach. For example, on Linux you can keep a Web preview running while you try the native app in another terminal.

```sh
pax-cli run --bg --target web
pax-cli run --target linux
```

Use `--target windows` on Windows or `--target macos` on Mac. The commands print the Web URL or the connected native runtime ID. Closing the native terminal closes its preview when its last owner disconnects. The background Web preview stays available at the same URL. Run `pax-cli stop` in the project directory to stop both.

On macOS, a Process Host upgrade waits for launchd to release the old service
before registering its replacement. Running project servers keep their URLs.

Projects in the same Cargo workspace share build outputs. If you put Cargo's
target or intermediate build directory outside the workspace, managed runs
use a `pax-workspaces/<id>/` subdirectory there for
each workspace. This keeps two worktrees with the same application name from
launching each other’s code. The first build in each directory can be cold.
The build log shows the exact cache path. After stopping the workspace’s
managed runs, you can remove its cache subdirectory to reclaim the space.
[Cargo build directories](https://doc.rust-lang.org/cargo/reference/build-cache.html).

| Workstation | Where the host runs |
| --- | --- |
| macOS | A per-user launch agent. Find **Pax Process Host** in **System Settings → General → Login Items & Extensions**. |
| Linux | The `pax-process-host.service` systemd user unit owns the host. Each worker runs in its own user unit. Inspect the host with `systemctl --user status pax-process-host.service`. |
| Windows | The host runs under your signed-in account. Look for **Pax Process Host** in Task Scheduler. Each worker and its descendants belong to a Windows Job Object. |

A background run survives closing the terminal. Native windows need a graphical desktop session. On Linux, managed runs require a running systemd user manager. On Windows they require a signed-in user and Task Scheduler. Use `--fg` for direct runs in environments without these services. The CLI installs the host without administrator privileges.

On Windows, if the host itself exits, Windows closes its worker processes.
If you force-quit the host, the next managed `pax-cli run` or the next sign-in
starts the host. It relaunches background projects on their saved ports.
A relaunched native preview starts with fresh application state.

Managed previews use the optimized development profile. You can also select
`--optimized-dev` on equivalent builds or direct runs. It optimizes runtime
code while retaining development checks, template reload and inspection.
Output goes under `.pax/build/optimized-dev/`. Use `--release` for a shipping build with a baked program.

The managed server rebuilds after Rust saves, including changes in local
Cargo path dependencies. It also watches package and workspace manifests
and lockfiles. For example, if a project uses a local `pax-kit`, updating
that checkout's `pax-runtime` sources can refresh the running previews even
when the crate version stays the same. Updating the CLI itself still requires
restarting the server. Failed builds leave the last good preview available.

When you start Web first and add a native target, a compatible Web rebuild
can go live while the native build is still running. In the project log,
**Staged** means the server has prepared the files. **Published web preview**
means the managed URL serves that generation. If compiled components or
handlers change, Web can wait for native builds to finish before switching.
Another Rust save supersedes unfinished work. The server lets the current
build finish, skips any remaining targets for the obsolete generation, and
rebuilds from the latest sources.

Compatible template saves reach connected runtimes
without a Rust rebuild and preserve each runtime's state within the
[reload boundaries](#target-support-and-restart-boundaries).
A native preview launched separately with `--fg` needs relaunching after a
Rust rebuild.

When you restart a managed Web or macOS preview after editing a template,
Pax can reuse the previous Wasm or Mac bundle and mount the updated template
on the first frame. For example, stop the `pool-floor` fixture, edit its
density binding in `src/lib.pax`, and reopen it in Portal. The project log
reports reuse or the reason for rebuilding. The first run with this capability
builds each target and records its inputs. When you refresh a browser tab on a
running managed Web server, a compatible template snapshot is applied before
the scene mounts. The browser reports which revision it mounted. If it is
still current, the server confirms the revision and starts streaming edits.
If a template changed while the page was opening, the server sends the
current snapshot first. Older previews still receive a full snapshot on join.

Pax discovers file-backed templates in the project and its local dependencies
automatically. If Rust also embeds a template with `include_str!` or
`include_bytes!`, changing it requires a build. Warm restarts also check files
embedded from outside the project and its local dependencies. For example, if
`src/lib.rs` uses `include_str!("../../shared/banner.txt")`, editing the banner
while the server is stopped triggers a build on reopening the preview.

Changes to Rust, packaged assets, compiled component or handler requirements, or Web routes
take the build path. A text edit can refresh the static HTML for an existing
route while reusing the Wasm. Projects with an unrecognized local build
script or procedural macro use Cargo for validation. Web previews with a
custom loading screen can reuse both Wasm files after an application template edit.
Edits to the loader or a template shared with the loader require a build.
Editing the source of a [Markdown route](routing.md#standalone-markdown-pages)
refreshes its raw file and HTML with the existing Wasm, unless Rust also embeds the source. This optimization applies
to managed development runs with template reload enabled.

For iPhone or iPad, use `pax-cli dev targets` to list simulators and paired
devices, then select one with `--target ios` or `--target ipados` and
`--ios-device`. Physical devices also need signing and access to the
workstation; see [iOS and iPadOS development](targets-build-deploy.md#ios-and-ipados-development).
For custom preview supervisors, `pax-cli run --help` describes the
`--project-server` and `--targets-file` options.

### Which targets expose the tools?

Use `dev inspect tree`, `dev selector`, and `dev ray-cast` with Web, macOS,
alpha Android, and managed native Windows and Linux previews. To inspect a
specific Windows or Linux window, pass the runtime ID printed by
`pax-cli run` with `--session <ID>`. Use your workstation's screen capture
tool for images of those windows. `dev look` captures Web, macOS, and alpha
Android debug apps. `dev logs` reads Web sessions.

iOS and iPadOS template hot reload is a separate capability; it does not imply
that these local CLI session tools are available on a simulator or device.
Use the native app/simulator and platform debugging tools for those checks.
Release applications do not expose this development workflow.

## Inspect the running tree

Start with a shallow view:

```sh
pax-cli dev inspect tree --max-depth 3
```

The result is JSON describing the expanded application tree. It includes
instance types, parent/child relationships, layout bounds and transforms,
layer and hit-testing flags, and available source/template identifiers.
`--max-depth 0` shows only the root; omit the option when you need the full tree.

A template node can have multiple running instances, particularly inside a
loop. `engine_id` identifies a running instance; the containing component,
`template_node_id`, and source path connect it back to the template. Those
identifiers serve different purposes, and runtime IDs can change as the
interface is rebuilt. [How Pax Runs](how-pax-runs.md#from-templates-to-running-instances)
explains the expanded-tree model.

### Find an element by selector

To narrow the output to Text nodes:

```sh
pax-cli dev selector 'Text'
```

Selectors can use a type name, an ID such as `#text`, or a class such as
`.card`. Quote them so the shell passes the selector unchanged. An ID lookup
can still return multiple instances when its template is repeated. An empty
result may mean a conditional branch is not mounted or that you selected a
different session.

On the repository's Increment example, `pax-cli dev selector '#text'` finds
the count label. Its response includes both the resolved native element and
the path to `src/lib.pax`.

### Find what occupies a screen point

Capture the app at the default scale, choose a point in that image, and query
the hit stack. For a point at `(640, 360)`:

```sh
pax-cli dev ray-cast --x 640 --y 360
```

Use coordinates from the app capture, not from the whole desktop or browser
window including its toolbar. The command uses default-scale `dev look`
coordinates; avoid taking them from a resized image. It returns the nodes
under the point in z order without clicking them. `--hit-invisible` also
includes nodes normally omitted from hit testing.

This is useful when a visible element does not receive input. Check the hit
stack, the element's bounds, and anything layered above it. Earlier Pax
siblings appear in front; [Layout](layout-responsiveness.md) covers that order
and the coordinate system.

## Capture a frame or a sequence

Capture the current application:

```sh
pax-cli dev look
```

The response lists the image path, dimensions, and capture timestamp. By
default, files are written into a request-specific capture directory inside
the selected development session. You can choose an output directory:

```sh
pax-cli dev look --output-dir captures/before
```

Capture files use sequential names such as `0000.png`. Use a different output
directory for each observation you want to keep: reusing the same directory
can overwrite earlier captures.

For a five-second observation with a nominal half-second interval:

```sh
pax-cli dev look --period-ms 500 --duration-ms 5000 --output-dir captures/motion
```

Start the observation, then perform the interaction in the app. Both timing
options are required for a sequence. Capture work and application scheduling
affect when samples arrive, so use the returned timestamps and do not assume
a fixed image count. This is useful for inspecting states through an animation;
it is not a video recording or a frame-rate measurement.

`--scale 0.5` requests smaller images. PNG is the default; `--format jpeg`
selects JPEG and accepts an optional `--quality` value from `0.0` to `1.0`.
Scaling the capture does not resize the application's viewport.

Use `pax-cli dev look --thumbnail --format jpeg` to capture a visible Web or
macOS project at up to 320 pixels on its longest edge. Web thumbnails sample
the displayed canvases and approximate native text and controls. For detailed
inspection of native overlays, use `pax-cli dev look` in a visible tab. When a
Mac guest is embedded in Portal, switch to **Play** to capture the guest viewport. Use
`--path` and `--session` to select a particular connected preview.

Web capture combines rendered layers and native content inside the Pax mount.
An unpainted background can remain transparent. Background tabs use fallback
paths for some native text and controls, so compare the image with the live
foreground app when inspecting fine rendering or platform-widget details.
Screenshots do not replace keyboard, assistive-technology, or real-device checks.

## Read logs and diagnose a reload

For a running web session:

```sh
pax-cli dev logs --limit 50
pax-cli dev logs --follow
```

`--follow` continues until interrupted. The log reader reports browser messages
captured by the development session; compiler/build errors remain in the
terminal that runs the app. A quiet session may return no entries.

Rust logging on the web defaults to warnings in debug and errors in release.
For more detail during development, add `?pax_log=info` to the app's local URL
and reload it. If the URL already has a query, add `&pax_log=info` instead.
The supported levels are `error`, `warn`, `info`, `debug`, and `trace`.

At `info`, renderer diagnostics identify WebGPU or Vello CPU and related graphics
configuration. GPU startup also logs adapter and device requests so a blank
page can be distinguished from a stalled browser graphics request. Before
the chassis mounts, inspect these messages in the browser console; the CLI's
live development session is not connected yet.
Verbose output can be noisy, and captured logs are bounded recent history;
collect the relevant messages while reproducing the problem.

## Drive events and check the result

Exercise the interface through its userland input path: click or tap a control,
type into a native field, scroll its viewport, or use the keyboard. For
repeatable browser tests, a browser automation tool can perform those same
actions while Pax's inspector and captures help verify the result. Canvas
geometry often needs a coordinate-based action; native controls may expose
semantic browser targets.

`pax-cli dev` currently has no command to inject clicks, taps, or key events.
`ray-cast` observes hit targets, and `dev touch` edits source. Use the actual
interface or browser automation to exercise platform input.

Use [Event Handling](event-handling-rust.md) to understand event binding,
propagation, and handler behavior. `NodeContext::dispatch_event` delivers named
application events; it does not emulate a platform input gesture.

## Source edits through developer tools

For normal authoring, edit files in your editor and let the chosen reload
policy apply. Two `dev touch` operations also expose source changes to tools:

- `apply-component-source` replaces a component's entire `.pax` source file.
- `replace-node` replaces a template node with a Pax subtemplate and reports
  the affected source and reload scope.

Both are mutations of the project, not temporary changes to pixels. Review
the working-tree diff and target the intended session before using them.
Replacing a repeated template node can affect all of its instances. An empty
replacement subtemplate deletes the targeted node.

To replace a component named `Example`, prepare the complete replacement file,
then use `apply-component-source` with `--component Example` and `--source-file`.
Supply the runtime ID verified by `dev status`. The command parses before
writing and rejects ambiguous component names. Referenced types still need to
exist in the compiled application.

Use `pax-cli dev touch --help` and the selected subcommand's `--help` for exact
arguments. After a successful write, check the working-tree diff and running
interface; a disabled reload mode still requires a restart.

## Web build profiles

Web builds enable WebAssembly SIMD and optimize the software rasterizer in
both debug and release. A browser with SIMD support is required by default.
If you supply `RUSTFLAGS`, `CARGO_ENCODED_RUSTFLAGS`, or target-specific flags,
include `-Ctarget-feature=+simd128` to retain that acceleration. Explicit
`RUSTFLAGS='-Ctarget-feature=-simd128'` builds the slower scalar renderer.

Debug and `--optimized-dev` builds skip bundle-size reporting. Use `--release`
for shipping measurements, or `--profiling` for an optimized Wasm build with
names retained for size analysis. The gzip estimates do not change served files.

## Read docs and example source locally

The installed CLI contains a documentation and example-source snapshot:

```sh
pax-cli docs
pax-cli docs search 'hot reload | Scroller' --limit 5
pax-cli docs open template-language
pax-cli docs examples --list
pax-cli docs examples increment
```

`docs` lists the available articles and references. Search uses `|` for
alternatives; quote the query so your shell does not treat it as a pipeline.
`open` accepts a slug, path, or title and displays the article in a terminal
pager. Example lookup prints the included source files.

These reads use the CLI's bundled snapshot, not a live fetch of the latest
website. Check `pax-cli --version` when comparing instructions across releases.
Viewing source through `docs examples` does not create a project or install
its assets. To create a runnable project from the curated bundled set, use
[`create --example`](#create-from-a-bundled-example) below.

Interactive examples in the HTML docs run while visible and suspend frame
updates and drawing when offscreen or in a hidden tab. Returning preserves
state; **Restart** starts over, and **Open standalone** runs the app independently.
Suspension does not stop network requests or external work, and elapsed-time
animations can advance when resumed.

### Create from a bundled example

The CLI includes complete project templates for a curated subset of examples:

| Example | Starting point |
| --- | --- |
| `pax-logo` (default) | Animated logo with playback and lighting controls |
| `living-quilt` | Interactive tapestry with responsive components, motion, and masks |
| `ink-and-light` | A responsive postcard with handwriting, local assets, and Rust interaction |
| `increment` | A minimal counter for exploring the reactive update loop |

```sh
pax-cli create my-app
pax-cli create my-quilt --example=living-quilt
pax-cli create my-postcard --example=ink-and-light
pax-cli create my-counter --example=increment
```

Choose one, enter its directory, and run `pax-cli run --target web`. These
projects include the source and assets needed to build; they require no Pax
repository checkout. An unknown example name reports the available choices
without creating a partial project. The curated create set is smaller than
the source-reading catalog in `docs examples`.

## Contributing to Pax

### Develop Pax from a checkout

For changes to Pax itself, use the CLI built from the same checkout as the
application's Pax dependencies. The repository examples already use Cargo path
dependencies. After installing the [workstation prerequisites](getting-started.md#prepare-your-workstation),
run these commands from the monorepo root:

```sh
cargo build -p pax-cli
cargo run -p pax-cli -- run --libdev --path examples/fixtures/fireworks --target web
```

Web interface builds need the Node version recorded in `.nvmrc`, npm, and Bash
on `PATH`, including on Windows. `cargo run -p pax-cli -- ...` checks whether the
local CLI needs rebuilding before invoking it. An independently installed
`pax-cli` can contain a different compiler, example bundle, and native SDK.
The repository does not check in `Cargo.lock`; generate the initial lockfile
before using `--locked` for repeat builds. Retain that lockfile when comparing
builds so dependency updates do not change the experiment.

For `run` and `build`, `--libdev` enables contributor behavior such as rebuilding
the checked-out web interface when its inputs change. It does **not** redirect
an existing project's registry dependencies to the checkout. Prefer developing
from the monorepo examples, whose Pax dependencies already point locally.
Inspect `cargo metadata --format-version 1` from the application directory;
the relevant Pax packages should have `source: null` and `manifest_path` values
inside the intended checkout. Check transitive packages such as `pax-runtime`
and `pax-std`, as well as `pax-kit`.

Automatic libdev selection covers the checkout's `examples/` and `tests/src/`
trees. Use explicit `--libdev` for the root `pax-website` and external projects;
the website's existing Cargo paths select local Rust crates independently of
whether its JavaScript interface is rebuilt.

To create a separate application for testing the library, use the local CLI:

```sh
cargo run -p pax-cli -- create --libdev ../pax-libdev-example --example increment
cargo run -p pax-cli -- run --libdev --path ../pax-libdev-example --target web
```

`create --libdev` writes absolute Pax dependency paths to the checkout used to
build the CLI. Update those paths if the checkout moves. Existing projects
are not rewritten; change their Pax dependencies to local paths or create a
new fixture. Creation without `--libdev` uses published dependencies.

In a checkout, curated apps live at `examples/<name>` and focused studies live
at `examples/fixtures/<name>`. Start with the
[curated example index](https://github.com/paxdotdev/pax/tree/main/examples#readme).
From the repository root:

```sh
cargo run -p increment              # direct native execution on macOS
pax-cli run --path examples/fixtures/increment --target web
pax-cli docs examples auto-sized-containers
```

Each example is an ordinary Cargo package. `cargo run -p <name>` builds that
package's dependencies; `cargo run --example <name>` also includes the root
package's shared development dependencies. Source lookup accepts a short name
or canonical example path.

#### Native contributor loop

Maintainers test rendering, desktop input and packaged builds on private
Windows Server 2022 and Ubuntu 24.04 development images with NVIDIA T4 GPUs.
The runbook lists the promoted AMIs and explains how to stage a checkout and
verify a build. Guest disks and Cargo caches stay in AWS.
[Approved Windows and Linux test images](https://github.com/paxdotdev/pax/blob/HEAD/scripts/native-gpu-lab/SESSIONS.md#approved-windows-and-linux-test-images)

Install the [desktop prerequisites](targets-build-deploy.md#desktop-prerequisites).
On Windows, use:

```sh
cargo run -p pax-cli -- run --libdev --path examples/fixtures/native-desktop-smoke --target windows
cargo run -p pax-cli -- build --libdev --path examples/fixtures/native-desktop-smoke --target windows --release
```

On Linux, substitute `--target linux` and set `GSK_RENDERER=ngl` as described in
the prerequisites. A managed run reloads template edits in the open window.
After a Rust change it builds a new package and reopens the native preview.
A direct `--fg` run requires a manual restart. Test Release separately to exercise
the baked program with template reload disabled. Direct Cargo execution does not
start the reload server; see the [desktop packaging instructions](targets-build-deploy.md#build-and-run-a-desktop-package).

Rebuild the local CLI before validating native host changes so its packaged
sources and ABI headers match the checkout. If `PAX_HOST_SDK_DIR` selects a
prebuilt SDK, rebuild it separately and match the target, architecture, and
Debug/Release profile. Unset the override to test the ordinary SDK build path.
Keep the complete packaged output directory together when running the result.

### Rebuild docs and bundled examples

For contributors, `pax-cli docs build` regenerates documentation assets,
including API pages, example bundles, and search content. It is not needed to
browse installed docs; review its output carefully during documentation edits.

Contributors maintain the source apps and select the create set in
`examples/bundled-cli-examples.toml`. Release tooling runs
`scripts/sync-cli-examples.py` to update the packaged templates.

### Benchmark web builds

To measure compilation and packaging without deleting your development cache,
run this from the repository root with an already-built CLI:

```sh
python3 scripts/benchmark-cargo-web.py \
  --pax-cli /absolute/path/to/pax-cli \
  --target-dir /tmp/pax-build-benchmark-target \
  --logs /tmp/pax-build-benchmark-logs
```

The script builds `pax-logo` once with an empty Rust target directory and twice
unchanged. Dependencies and tools must already be cached; resolution is offline.
It retains `.pax` output and external tool caches, so these timings exclude
workstation setup and downloads. Use fresh target and log directories for each
trial; `--package <name>` selects another example.

### Test the Pax repository

From a monorepo checkout on macOS with the native build prerequisites installed,
run `cargo test --workspace`. No extra feature flags are required: the root
package's development dependencies align the web chassis with the designtime
runtime used by the examples. This test configuration does not change published
crate defaults or enable hot reload in release applications.

For changes to the web chassis, also run `cargo test -p pax-chassis-web --lib`
and `cargo test -p pax-chassis-web --lib --features designtime` to cover both
feature configurations. Workspace feature unification alone cannot exercise
both configurations in one invocation.

## Read more

- [Getting Started](getting-started.md): installation and the first run.
- [Templates](template-language.md): the source structure behind the scene.
- [Event Handling](event-handling-rust.md): input and application logic.
- [Animation and Motion](animation-motion.md): declarative transitions and timelines.
- [How Pax Runs](how-pax-runs.md): runtime structure and performance reasoning.
