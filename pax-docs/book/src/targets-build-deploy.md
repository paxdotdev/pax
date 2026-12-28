# Targets, Build, and Deployment
<!-- summary: Choose a target, build a release, and understand web, Apple, and alpha Android, Windows, and Linux packaging. -->
<!-- tags: targets, build, deployment, web, macos, ios, ipados, windows, linux, android, assets, metadata -->

Pax targets web, macOS, iOS, and iPadOS, with alpha support for Android,
Windows, and Linux. This chapter covers building an application, testing its
packaged output, and preparing it for distribution.

Start with [Getting Started](getting-started.md). Commands here run from your
project's directory. To select a project from elsewhere, pass `--path`, for
example `pax-cli build --path ./my-app --target web --release`.

## Optional runtime capabilities

`pax-kit` keeps spatial scene support behind the default-off `3d` Cargo feature:

```toml
[dependencies]
pax-kit = { version = "{{pax-version}}", features = ["3d"] }
```

Enable it for cameras, X/Y rotation, depth positioning, spatial primitives,
and world-space lighting. See [2D and 3D](2d-and-3d.md) for examples and backend
limits. The independent `shaders` feature enables shader effects; ordinary 2D
lighting, materials, masking, and subtree opacity require neither feature.

Feature changes require a rebuild, including during template reload. Cargo
features are additive: a dependency that enables `3d` enables it for the shared
runtime. Applications depending directly on `pax-engine` and `pax-std` should
enable `3d` on both.

## Targets and workstations

The target is where the application runs. The workstation is where you compile it.

| Application target | CLI value | Development workstation | Required target tools |
| --- | --- | --- | --- |
| Web browser | `web` | macOS, Debian/Ubuntu Linux, or Windows | Rust, OS build tools, `wasm32-unknown-unknown`, and `wasm-pack` |
| macOS application | `macos` | macOS | Rust, full Xcode, and the selected Apple Rust targets |
| iPhone application | `ios` | macOS | Rust, full Xcode, iOS SDK/simulator, and the selected Apple Rust target |
| iPad application | `ipados` | macOS | The same Apple toolchain, with an iPad simulator or device |
| Windows desktop (alpha) | `windows` | Windows | Rust MSVC target, Visual Studio C++ tools, Windows SDK, Windows App Runtime 1.8, compatible DX12 GPU |
| Linux desktop (alpha) | `linux` | Linux | Rust GNU target, GTK 4.14+, EGL/Vulkan development/runtime dependencies, compatible GPU/driver |
| Android (alpha) | `android` | macOS or Linux | ARM64 Rust target, Android SDK 36 / build-tools 36.0.0, NDK r28+, JDK 17+, Python 3, Vulkan-capable Android 10+ device or ARM64 emulator |

`ipad` is also accepted as an alias for `ipados`. The alpha desktop
targets require building on the corresponding operating system; their native
packager does not cross-compile from macOS. See [workstation setup](getting-started.md#prepare-your-workstation)
for installation commands and [Apple preparation](#prepare-the-apple-toolchain)
for additional native requirements.

The published CLI includes its web interface bundle. Node.js/npm and Bash are
needed when rebuilding that interface from a Pax checkout; see
[contributor setup](developer-workflow.md#contributing-to-pax).

Target support does not promise identical rendering or controls everywhere.
[How Pax Runs](how-pax-runs.md#rendering-backends) explains backend selection;
feature chapters describe their target-specific limits.

## Entry and mounting

A standalone native application has a UI library and an executable. The library
contains its components and `runnable!` initializer; `src/main.rs` launches it:

```rust,ignore
fn main() -> Result<(), pax_kit::host::Error> {
    pax_kit::init!()?.run()
}
```

`init!` selects the package's UI library and initializes it in the current
process. `init!(my_ui)` selects a separate UI dependency. `run` enters the
platform application loop. Application arguments remain yours to parse.
The generated project makes these two Rust targets explicit:

```toml
[package]
default-run = "my-app"

[lib]
crate-type = ["cdylib", "rlib"]

[dependencies]
pax-kit = { version = "{{pax-version}}" }

[features]
default = ["standalone", "designtime"]
standalone = ["pax-kit/host"]
designtime = ["pax-kit/designtime"]

[[bin]]
name = "my-app"
path = "src/main.rs"
required-features = ["standalone"]
```

`standalone` enables the executable and native host API; `designtime` enables
development inspection and template reload. The CLI starts the development
server. Direct `cargo run` does not. Use `--no-default-features --lib` to build
only the UI library.

Put portable setup and any async executor in the
[typed root initializer](application-lifecycle-async.md#application-setup). Pax creates
no async runtime. Native `main` runs on Apple, Windows, and Linux; web hosts
call `init_web`, and Android's Activity invokes the library initializer.
Do not pass Rust objects or closures across the host/cartridge boundary; use
the [byte-message interface](#data-across-the-cartridge-boundary) for host data.

When a library declares several runnable roots, select one explicitly:

```rust,ignore
let app = pax_kit::init_with!(pax_kit::host::InitOptions {
    entry: Some("crate::ui::App".into()),
    ..Default::default()
})?;
app.run()?;
```

Browser hosts use `Pax.init_web({ element, cartridgeUrl, entry: "crate::ui::App" })`.
Omitting `entry` requires one distinct root. Unknown or ambiguous names fail
before initialization. Web builds export startup functions only for the
selected UI library. You can embed components from another runnable library
without adding its startup code or its loading screen to the Web bootstrap.
To launch that library independently, build it as the selected application.

On macOS, `app.run_with(WindowOptions { ... })` accepts window geometry and a
title. To draw a custom title bar in Pax, opt in before running the standalone
window.

```rust,ignore
let app = pax_kit::init!()?;
#[cfg(target_os = "macos")]
app.set_titlebar_overlay(32.0)?;
app.run_with(pax_kit::host::WindowOptions {
    title: Some("Studio".into()),
    ..Default::default()
})?;
```

The canvas extends to the top of the window. macOS hides the system title text
and keeps the native window buttons. In this example, draw the background
and caption in the top 32 logical pixels and place interactive controls below
that strip. AppKit handles dragging there. Omit the call or use zero for the
standard title bar. Embedded views always use their parent’s bounds.

For a separate workspace UI library, configure
[cartridge selection](components-composition.md#use-a-separate-ui-package).
The UI package supplies components and assets; the host package owns platform
metadata, `public/`, and `.pax/` output. Rebuild the launcher, UI library, and
native host together when updating Pax.

### Mount in an existing application

An Apple host can supply an `NSView`, or a `UIView` and its owning
`UIViewController`; a web host supplies an `HTMLElement`. Pax installs a child
hierarchy with its native controls. The caller retains its parent, window,
and event loop.

On Apple, prepare with `pax_kit::init_with!(my_ui, pax_kit::host::InitOptions::default())`
and call `app.mount(view_host)`. The unsafe `ViewHost::from_raw` constructor
requires valid platform objects on the main thread, with the owner retained
for the mount's lifetime. Swift/Objective-C hosts use `pax-host/include/pax_host.h`;
the [host-embedding fixture](https://github.com/paxdotdev/pax/tree/main/tests/src/host-embedding)
shows containment and callback ownership.

`mount.ready()` observes installation. `mount.close()` removes Pax's child;
`mount.closed()` observes completed cleanup. Drive these futures on the UI
executor without blocking the main thread. Dropping the mount starts close.
Keep its parent/controller alive until the mount is dropped, and do not
reparent a live mount. A native launcher supports one outer mount at a time;
await cleanup before replacing it.

A browser host loads the matching generated interface bundle:

```html
<script src="pax-interface-web.js"></script>
<div id="ui" style="width:100%;height:600px"></div>
<script type="module">
  const cancellation = new AbortController();
  const app = await Pax.init_web({
    element: document.getElementById("ui"),
    cartridgeUrl: new URL("pax-cartridge", document.baseURI).href,
    signal: cancellation.signal,
  });
  // Promise resolution means mounted, not that application data has loaded.
  // On disposal: app.close(); await app.closed;
</script>
```

The generated standalone Web page closes the loader and application when
navigation discards the document, including during startup. The browser’s
back/forward cache keeps the mount for restoration.

The container needs usable dimensions and must belong to the current document.
Pax follows its bounds and clips inside it; CSS transforms on the container or
its ancestors are unsupported. Separate calls create independent regions.
Aborting `signal` cancels startup or closes the mount. Startup failures reject
the Promise and begin cleanup.

`Pax.init_web` defaults to `pageScroll: false` and `documentRouting: false`.
Embedded Scrollers handle their own scrolling within the mounted region.
The generated standalone page and the compatibility entry
`Pax.mount(element, cartridgeUrl)` enable both options. For a custom full-page
host, pass `pageScroll: true` to let an eligible root Scroller use
[document scrolling](scrolling-viewports.md#document-scrolling-on-the-web)
on desktop and mobile browsers.

Without document routing, a bubbling `pax-navigate` event carries `{url, target}`
for the host. Pass `wheelEvents: "cancellable"` only when handlers need to prevent
native wheel scrolling; see [wheel input policy](scrolling-viewports.md#wheel-input-policy).

Hidden or zero-size regions retain state. To pause frame work, use
[suspension](#suspend-an-embedded-web-app); closing ends the instance.
Native controls retain their [platform limits](user-interface-controls.md#current-support).

#### Host a local Web preview

For local development, serve the host app on `http://127.0.0.1` and run a
second Pax project on another port. Bind the guest's preview URL to
`InlineFrame.session`. For example, if the guest runs on port 8081, use

```pax
<Frame width=100% height=100%>
    <InlineFrame session="http://127.0.0.1:8081/" width=100% height=100%/>
</Frame>
```

Only a root URL on a different `http://127.0.0.1` port is accepted. Use a
trusted preview that allows framing. The browser loads it in a sandboxed
iframe with its own origin, scripts and reload connection. The host does
not get access to the guest's scene or files. Popups, downloads and
top-level navigation are disabled.

Set `input_passthrough=true` to route input to the host. Moving, scaling
or changing input ownership keeps the same guest running. Changing the
URL loads a new page. Clearing the session or removing the frame detaches
the guest. To open the app independently, visit the guest URL directly.

Inside a `Scroller`, position the preview in the scrollable content like
any other child. The browser moves the frame with that content, including
when the viewport starts below a toolbar. Leave the viewport offset and
current scroll position out of the frame's `x` and `y` values.

#### Host a macOS development session

A Pax application can host another project's interactive UI in a named viewport:

```pax
<InlineFrame session="project" y=52px width=100% height={100% - 52px} />
```

Register that name in the macOS launcher before entering the event loop:

```rust
let host = pax_kit::init!()?;
if let Some(bundle) = std::env::var_os("PAX_HOSTED_GUEST_APP") {
    host.register_inline_app("project", std::path::Path::new(&bundle))?;
}
host.run()
```

Build the host as a macOS release bundle. From the guest project, run:

```sh
pax-cli run --target macos --host-app "/path/to/Host.app"
```

The CLI builds the guest and opens the host with template reload and inspection.
The host needs access to the guest bundle, CLI session files, and development
server. A local tool for trusted projects can disable its App Sandbox:

```toml
[package.metadata.pax.macos.entitlements]
"com.apple.security.app-sandbox" = false
```

A host can bind `input_passthrough` to place its own input surface over the
running guest. Use this when the same button should activate in a preview
and become selectable in an inspector. The guest keeps its application state
when the binding changes.

```pax
<InlineFrame session="project" input_passthrough={self.inspecting} width=100% height=100%/>
```

In a macOS host, call `pax_kit::host::inspect_mounted_scene` on the UI thread
with the guest's registered runtime ID and a `scene::SceneQuery`. A point
is in logical pixels relative to the guest viewport. The reply identifies the
live occurrence, its owning template, its visible outline, and, when requested,
its property values and authored settings. A nested scope can be inspected in
place or presented on its own. Pass a wheel delta with the point to scroll the
guest under a design overlay while the host handles selection. This API requires a designtime guest with scene
inspection support. Ordinary playback also works with older guests.

A local editor can use the guest's selection to change a setting on a specific
instance in its containing `.pax` template. For example, a numeric control can
preview a literal on the live occurrence while dragging. On release, the
editor sends one edit to the project design server. To bind the amplitude
to a caller property, write `amplitude={outer_amp}` on that instance.
The server checks the revision and source fingerprint, writes the edit, and
delivers the resulting template to compatible connected runtimes. Undo uses
the same checks so concurrent source edits remain recoverable. This workflow
requires template reload and a source file in the open project.

Authors can describe optional inspector controls in their project’s `Cargo.toml`.
The component and property names match the names used in the template.

```toml
[package.metadata.pax.inspector.PoolFloor]
effect = true
applies_to = ["Rectangle", "Ellipse"]

[package.metadata.pax.inspector.PoolFloor.properties]
density = { label = "Wave density", min = 0.25, max = 3.0, step = 0.05, unit = "×" }
view = { label = "View", choices = ["PoolView::Water", "PoolView::Original"] }
```

Declare an effect for a compiled component that renders `slot()` through its
effect. Use `applies_to` to list the element types it supports. Omit this list
for a wrapper that can accept any element, such as a group applying opacity.
GPU subtree shaders require GPU-drawn descendants. A native button can use
the opacity wrapper and still receive clicks. An editor can apply a supported
effect by wrapping the element and preserving its content, bindings and handlers.
To change a default for all instances that inherit it, edit the
[component definition](developer-workflow.md#editing-a-component-definition).

For a host that opens guests after startup, call
`host.allow_inline_session_directory(&directory)?` with a private directory
writable only by the current user. Launch each guest with a unique descriptor
path and keep its stdin pipe open for the guest's lifetime:

```sh
pax-cli run --target macos --path ./my-app --host-session "$GUEST_DIR/preview-1.json"
```

Once the descriptor appears, mount `<InlineFrame session="preview-1" />`.
Frame names accept 1–128 ASCII letters, digits, hyphens, or underscores.
Descriptors must be new paths. Keep each frame mounted with a stable key to
retain state; zero opacity hides its native controls and releases keyboard
focus. Removing the frame closes the instance. Wait for `host-closed` in its
`devSessionDirectory` before closing the CLI pipe and releasing staged files.

A web preview and native guest can share template updates for the same project.
They retain separate state and inspection IDs; use `--session` to target one.
Compiled component/handler descriptors and reload settings must match. See
[optimized development previews](developer-workflow.md#optimized-development-previews)
for coordinated rebuilds.

This integration is experimental and macOS-only. Host and guest share a process;
load only trusted bundles, and expect a guest crash to end that process.

### Data across the cartridge boundary

Pass `startup_data` in native `InitOptions`, or `startupData: Uint8Array` to
`Pax.init_web`. The initializer reads `InitContext::startup_data()` and validates
its encoding. Inputs are copied before initialization and limited to 64 KiB;
empty data is the default.

An initializer can register
`cx.on_host_request(|bytes| -> AppResult<Vec<u8>> { ... })`. A mounted host calls
`mount.request(&bytes)` in Rust or `await app.request(bytes)` on web. Requests
run on the UI owner after activation; copied replies also have a 64 KiB limit.
Keep handlers short. Errors and cancellation are observable, and closing cancels
queued requests. Dropping a Rust reply future does not undo an accepted request.
Native C callbacks arrive on the main thread; copy borrowed replies before returning.

The [Async Workbench fixtures](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/async-workbench#embedding-and-initialization)
demonstrate UTF-8 startup data and request/reply. Send encoded data across this
boundary, never pointers to Rust objects or executors.

## Run, build, and release

On macOS, Cargo can run the native app directly:

```sh
cargo run                  # native application; no development server
cargo build                # compile only; no packaging or server
```

Application arguments follow Cargo's `--`. Windows and Linux use the
[desktop build steps](#build-and-run-a-desktop-package) below.
For serving, template reload, or simulator deployment, use the CLI:

```sh
pax-cli run --target web --port 8080
pax-cli run --target macos
pax-cli run --target ios        # iPhone simulator, on macOS
pax-cli run --target ipados     # iPad simulator, on macOS
```

An explicit occupied web port fails rather than selecting another.
Both `run` and `build` default to debug. To package a release without launching:

```sh
pax-cli build --target web --release
pax-cli build --target macos --release
```

The CLI removes the starter's direct `designtime` default while preserving other
application defaults. It rejects dependencies or feature aliases that re-enable
`designtime` in the runtime. Reusable UI dependencies should use
`default-features = false` and forward development features optionally.

Cargo's `--release` optimizes compilation but does not package an application
or remove its default features. For a direct native build without development
capabilities:

```sh
cargo run --no-default-features --features standalone
cargo build --release --no-default-features --features standalone
```

Add other application features as needed. For only the UI library, use
`cargo build --lib --no-default-features` with the appropriate Rust target.
Raw Wasm still needs JavaScript bindings, the interface bundle, and assets.

`run --release` supports iOS, iPadOS, Android, Windows, and Linux for local
release checks. Web and macOS use `build --release`. Apple distribution adds
signing and delivery steps; the CLI does not submit to the App Store.

Test the release itself: it excludes hot reload and development services.
See [Debug and release](how-pax-runs.md#debug-and-release) for runtime differences
and [Developer Workflow](developer-workflow.md) for reload configuration.

### Where the output goes

Cargo uses `target/debug/` or `target/release/`, with a target-triple directory
inserted when `--target` is specified. Workspace configuration and
`CARGO_TARGET_DIR` can change that location. The CLI's packaged output is
separate, beneath the application's `.pax/` directory:

| Build | Output |
| --- | --- |
| Web debug | `.pax/build/debug/web/` |
| Web release | `.pax/build/release/web/` |
| Web `--profiling` | `.pax/build/profiling/web/` |
| macOS debug | `.pax/build/debug/macos/app/Pax macOS (Development).app` |
| macOS release | `.pax/build/release/macos/app/Pax macOS (Release).app` |
| iOS debug | `.pax/build/debug/ios/app/Pax iOS (Development).app` |
| iPadOS debug | `.pax/build/debug/ipados/app/Pax iOS (Development).app` |
| iOS release | `.pax/build/release/ios/app/Pax iOS (Development).app` |
| iPadOS release | `.pax/build/release/ipados/app/Pax iOS (Development).app` |

iOS and iPadOS share the generated iOS host, including that bundle filename.
The mobile bundle filename retains “Development” even when built with the
Release configuration. The display name inside the app can be configured independently.

`--profiling` is web-only: it produces optimized output with Wasm names retained
for size analysis. It is separate from the normal release directory. See
[How Pax Runs](how-pax-runs.md) for performance investigation.

Build output is replaceable. Keep authored changes in project source, assets,
metadata, or an explicitly customized interface. If you use `pax-cli clean`,
it removes the project's entire `.pax/` directory, including builds and local
development artifacts. Save anything you need before cleaning.

## Build a web release

From the project root:

```sh
pax-cli build --target web --release
```

A successful build prints the output location. A typical directory contains:

```text
.pax/build/release/web/
├── index.html
├── pax-interface-web.js
├── pax-interface-web.css
├── pax-cartridge.js
├── pax-cartridge_bg.wasm
├── snippets/
├── assets/
└── … favicon, public files, and supporting files
```

Keep the directory together. The HTML loads the interface and cartridge, and
the cartridge depends on its matching Wasm and supporting files. Uploading
only `index.html` or only the `.wasm` file is insufficient.

### Preview the release locally

Serve the output over HTTP rather than opening `index.html` as a `file:` URL.
For example, if Python 3 is installed:

```sh
python3 -m http.server 8080 --bind 127.0.0.1 --directory .pax/build/release/web
```

On Windows, `py -3` can replace `python3`. Open
`http://127.0.0.1:8080/`, interact with the app, and inspect the browser console
and network requests. This server is for local review. It does not configure
production HTTPS, caching, or application-route fallback.

To test [scroll-driven video](text-fonts-images.md#embed-video-on-the-web),
use a server with HTTP byte range support. Check for a `206 Partial Content`
response to a range request. A browser can load the entire file from the
simple preview server above and still be unable to seek.

### Initial page background

Set `background_color = "#11110f"` under `[package.metadata.pax.web]` to color
the host from its first HTML paint. It accepts opaque `#RGB` or `#RRGGBB` colors
in debug and release builds. Keep it in sync with the Pax scene's background,
and rebuild after changing metadata.

### Yield initial web mounting

Web builds spread initial mounting over browser tasks by default. Set
`yield_mount = false` under `[package.metadata.pax.web]` for synchronous
initial mounting. Custom hosts can override it with `yieldMount` in
`Pax.init_web`. A standalone application loading screen always uses
incremental mounting. [Deferred panels](components-composition.md#preparing-a-subtree-with-deferred)
and [route preparation](routing.md#preparing-a-destination) can still
finish later. See [resumable startup](how-pax-runs.md#resumable-startup-on-web).

### Suspend an embedded web app

Call `window.Pax.setSuspended(true)` to pause frame updates and drawing without
unmounting; pass `false` to resume. For a same-origin iframe, use
`iframe.contentWindow.Pax` after its `load` event. `?pax_suspended=1` starts
an iframe suspended, including while Wasm loads.

Use `IntersectionObserver` and the host document's `visibilitychange` event to
resume only while the frame is in view and the tab is visible. State remains
mounted, but network requests, timers, and wall-clock time continue. Elapsed-time
animations can advance when frame updates resume.

## Assets and web public files

Use `assets/` for application media. Pax copies those assets into the target's
build. Images and fonts still need suitable source paths and loading behavior;
[Text, Fonts, and Images](text-fonts-images.md) owns those authoring details.
Remote resources remain network dependencies unless explicitly bundled or
vendored by the relevant target build path.

### Web public files

Create `public/` beside `Cargo.toml` for web files that should be served as
ordinary HTTP responses. Relative paths and bytes are preserved:

```text
public/ai.md             → /ai.md
public/robots.txt        → /robots.txt
public/.well-known/pax   → /.well-known/pax
public/guide/index.html  → /guide/
```

Those URLs assume deployment at the site's root. A build copies these files
into its web output. During `pax-cli run`, the server reads the source
`public/` directory directly, so edits, additions, and deletions become visible
after a browser refresh without restarting Pax.

Public files cannot overwrite generated or customized interface files.
`public/index.html` conflicts with the application's entry page; the top-level
`assets`, `snippets`, and `__reloads__` directories are reserved. Symbolic links
are rejected. Review everything placed here: these files are intended to be
public, including dot-prefixed files such as `.well-known` entries.
The hosting server determines response headers and content types; copying a
public file does not configure those policies.

Use `public/` for web-only documents and files such as `robots.txt`. It is not
packaged as an Apple application's asset directory. For titles, descriptions,
and social previews tied to application routes, use
[web route metadata](routing.md#web-route-metadata). The compiler generates
those entry documents from the route declarations. Avoid a public-file path
that conflicts with a generated route entry.

For navigation from Pax to these same-origin documents, declare their paths in
`[package.metadata.pax.web].server_owned_prefixes`. See
[Server-owned web paths](routing.md#server-owned-web-paths) for the complete
navigation and local-server contract. Production hosting must also serve those
paths directly and exclude them from any application fallback.

## Deploy web

A web build needs a static host. It does not need a running Pax CLI on the
server. For a first deployment, serve the app at the root of a domain or
subdomain, such as `https://app.example.com/`.

1. Build and test `.pax/build/release/web/` locally.
2. Publish that directory's **contents** as the site's document root, including
   `snippets/`, assets, and any dot-prefixed public files.
3. Enable HTTPS and correct content types on the host.
4. Open the deployed URL in a fresh browser session. Test interaction, media,
   and any direct route URLs before sharing it.

If a hosting service accepts a prebuilt directory, choose this web output as
its publish directory. Do not upload the project root, `Cargo.toml`, or the
whole `.pax/` directory. If a service builds from source, its build environment
also needs the [web prerequisites](#targets-and-workstations); a generic
JavaScript-only build image is not enough.

### A static-server configuration

For an existing NGINX installation, this is a minimal document-root example.
`/srv/pax/my-app` stands for a directory containing the complete release output;
adjust it and the MIME include path for your server. The enclosing `http` block
and public HTTPS configuration belong to the server administrator.

```nginx
server {
    listen 127.0.0.1:8080;
    server_name localhost;
    root /srv/pax/my-app;
    index index.html;
    include /etc/nginx/mime.types;
    add_header Cache-Control "no-cache";

    location / {
        try_files $uri $uri/ =404;
    }
}
```

Here, an existing file or directory is served; an unknown path returns 404.
Check the configuration with `nginx -t` before applying it. See NGINX's
[static-content guide](https://docs.nginx.com/nginx/admin-guide/web-server/serving-static-content/)
for how `root`, `index`, and `try_files` work. This example is a starting point
for a configured host, not a command to expose a development server publicly.

### Direct links and the base URL

Opening `/teams/42/settings` sends that path to the server before Pax starts.
The server must return entry HTML for application routes, and that HTML must
load its scripts, Wasm, styles, and media from the build directory.

Pax derives the entry documents' base URL from
`[package.metadata.pax.web].site_url`, using `/` when it is absent:

```html
<base href="/">
```

The default bootstrap uses `document.baseURI`, so nested entries load the same
bundle. The [`base` element](https://developer.mozilla.org/en-US/docs/Web/HTML/Reference/Elements/base)
also affects other relative URLs, including fragment links in custom HTML.
See [web route metadata](routing.md#web-route-metadata) for generated route
entries and canonical URLs.

Serve those generated entries first, then fall back within the application's
route space. For example, an NGINX app with routes beneath `/teams/` can add:

```nginx
location /teams/ {
    try_files $uri $uri/ /index.html;
}
```

Preserve the requested URL so Pax can choose its content. Keep public documents
and assets outside application fallback: missing JS, CSS, Wasm, and media must
return 404 instead of HTML. The app chooses its not-found screen; the server
controls HTTP status codes.

A `site_url` ending in `/my-app/` sets the HTML base but does not strip that
prefix from `Router`'s pathname. Subdirectory deployments must align route
definitions, generated entries, canonical URLs, and host mapping. A domain-root
deployment avoids that extra configuration.

### Embedded examples

The default web interface supports an explicit query-backed routing mode for
examples hosted inside another site. Open its entry document with `pax_route=/`
(URL-encoded as `?pax_route=%2F`) to start at the application root. In this mode,
Pax loads bundle resources beside that entry document and stores subsequent
same-tab routes, including their query and fragment, inside `pax_route`.
Back, Forward, and reload keep the physical entry URL intact. The docs use this
mode for both embedded examples and their **Open standalone** links.

Omit the parameter for normal pathname routing. Query-backed examples do not
need a server fallback for each application route, but this is a preview/host
integration mode, not a replacement for the crawler-visible route entries
described above. A custom ejected web interface must preserve the default
bootstrap's embedded-base setup if it uses this mode.

### HTTPS, content types, and caching

Use HTTPS in production: [WebGPU requires a secure context](https://developer.mozilla.org/en-US/docs/Web/API/WebGPU_API).
Automatic renderer selection falls back to Vello CPU when WebGPU initialization
fails. Default CLI builds also require WebAssembly SIMD; see
[web build profiles](developer-workflow.md#web-build-profiles) and
[renderer selection](how-pax-runs.md#rendering-backends).

Serve Wasm as `application/wasm` for
[streaming compilation](https://developer.mozilla.org/en-US/docs/WebAssembly/Reference/JavaScript_interface/instantiateStreaming_static),
and use appropriate JavaScript/CSS content types. Configure transfer compression
on the host. The CLI’s gzip estimate alone leaves the files unchanged.

Main output filenames are stable across builds. `Cache-Control: no-cache`
allows storage with revalidation and is a conservative starting policy.
Reserve long-lived `immutable` caching for versioned or content-addressed URLs;
see [HTTP caching](https://developer.mozilla.org/en-US/docs/Web/HTTP/Guides/Caching).
Deploy matching HTML, JavaScript, Wasm, and assets together, and test upgrades
with an already-open app as well as a fresh load.

### Precompress and verify WebAssembly

For a host that serves precompressed files, use the following release build.

```sh
pax-cli build --target web --release --precompress
```

The CLI keeps `pax-cartridge_bg.wasm` and writes `pax-cartridge_bg.wasm.gz`
and `pax-cartridge_bg.wasm.br` beside it. For [split builds](components-composition.md#loading-code-on-demand)
it does the same for every generated module. These can include a standalone
`split_application.wasm`, numbered `split_pax_*.wasm` entries and shared
`chunk_*.wasm` files. The build checks that every variant decodes to its
original and reports file sizes in bytes.

Deploy the full directory together, including the JavaScript imports and
`pax-modules.json` when present. The module numbers belong to this build.
Use a new versioned directory for each release before enabling immutable
caching. Leave the previous directory available so an open page can still
fetch code for a route it has yet to visit.

The switch applies only to Web release builds. The CLI leaves other assets
alone and fails if a generated name would overwrite a supplied file.

Keep the original files. Browsers still request the `.wasm` URLs. A basic
static server will serve the originals even if you upload the compressed
files. If your host already compresses Wasm on demand, you can skip
`--precompress` and verify the result with the same check below.

For a local example with [Caddy](https://caddyserver.com/docs/caddyfile/directives/file_server),
save this `Caddyfile` in the project root. Run `caddy run` there.

```text
http://127.0.0.1:8080 {
    bind 127.0.0.1
    root * .pax/build/release/web
    file_server {
        precompressed br gzip
    }
}
```

From another terminal in the project root, check the served release.

```sh
pax-cli web verify --dir .pax/build/release/web --base-url http://127.0.0.1:8080/ --require-br
```

For a deployed release, use the final HTTP or HTTPS **directory containing
the modules**, including any version prefix. Use the matching local output.
The check rejects redirects, URL credentials, query strings and fragments.
It downloads each module five times at the same URL, requesting uncompressed
bytes, gzip, Brotli or gzip, gzip with Brotli excluded, then uncompressed
bytes again. Each decoded response must match the local file exactly.
Budget for these downloads in CI. Each request has a 60-second timeout
and a response body limit of twice the local size plus 64 KiB.

A passing check requires HTTP 200, `Content-Type: application/wasm` and
correct content negotiation. Keep cached representations separate. Vary on
`Accept-Encoding` and send `Vary: Accept-Encoding` on all variants.
Send `Content-Encoding: br` or `Content-Encoding: gzip` only for the
matching compressed bytes. Check for an HTML fallback if the MIME type is
wrong. Check the release prefix and caches if the decoded bytes differ.

The command exits unsuccessfully if a required check fails. A working
raw-only site fails the compression check. A gzip-only host can pass
without `--require-br`. With it, the host must also serve Brotli when both
codings are offered. Test page loading and interaction separately. The
command checks the supplied URLs at one endpoint.

<a id="experimental-windows-and-linux-desktop"></a>

## Windows and Linux desktop (alpha)

For authored HTTPS fonts, include the cartridge's `pax-fonts.lock` and
`pax-fonts/` when moving the source tree to a clean build machine.
`pax-cli fonts --path <cartridge-directory>` prepares these inputs for
direct Cargo builds. The desktop distribution carries the selected font
files and notices with the application. See [Fonts on Windows and Linux](text-fonts-images.md#fonts-on-windows-and-linux).

Windows uses WinUI 3 controls; Linux uses GTK 4. Both hosts compose native
controls with GPU-rendered vectors and require compatible GPU hardware.
Neither provides a CPU presentation fallback.

Use the launcher and library from [Entry and mounting](#entry-and-mounting).
The [native desktop fixture](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/native-desktop-smoke)
shows startup data, editing, Rust handlers, scrolling, animation, and bundled
assets. Current checks cover Windows Server 2022 and Ubuntu 24.04 on NVIDIA T4
hardware. Test other systems, drivers, display scales, and input devices before
distributing to them.

For the images and probes Pax maintainers use to test these desktop targets,
see the [native contributor loop](developer-workflow.md#native-contributor-loop).

### Desktop prerequisites

Windows needs the Rust MSVC toolchain, Visual Studio 2022 v143 C++ tools, a
Windows SDK with `mt.exe`, Git, and Windows App Runtime **1.8** registered for
the running account. A newer runtime major version does not replace 1.8.
The first native SDK build downloads its pinned NuGet tool and packages.
Receiving machines also need compatible Visual C++ x64 runtime libraries.
Rendering requires DX12 hardware with D3D11On12/composition support; WARP is
not a fallback.

On Ubuntu 24.04:

```sh
sudo apt install build-essential pkg-config libssl-dev libgtk-4-dev \
  libepoxy-dev libjson-glib-dev libfontconfig1-dev libvulkan1
pkg-config --atleast-version=4.14 gtk4
pkg-config --modversion gtk4 epoxy json-glib-1.0 fontconfig pangoft2
```

GTK 4.14 or newer is required. The driver needs Vulkan DMA-BUF exports,
foreign queue ownership, SYNC_FD synchronization, EGL native fences, DMA-BUF
modifiers, and GLES external images. Use `GSK_RENDERER=ngl`; GTK 4.14's legacy
`gl` renderer has an import failure in this path. `PAX_GPU_DEVICE_UUID` can
select a device by its 32-digit hexadecimal Vulkan UUID.

GTK 4.14.5 consumes vertical wheel input over horizontal-only nested scrollers.
For that layout, use a newer GTK such as the [optional runtime below](#optional-gtk-422-runtime-package).

### Build and run a desktop package

On Windows, from your application directory:

```sh
pax-cli run --target windows
pax-cli build --target windows --release
```

On Linux, use `--target linux`. A managed development run reloads compatible
template edits in the open window and rebuilds and relaunches the preview after
a Rust edit. Use `--bg` for a durable preview or `--fg` for a direct run.
Keep the complete packaged directory at `.pax/build/<profile>/<target>/` together.
For example, a managed Linux preview uses `.pax/build/optimized-dev/linux/`.
The directory contains the launcher, cartridge, host SDK, assets, and `pax-app.json`. Installers, signing,
Windows App Runtime, and Linux system libraries are separate.

Windows release packages omit SDK debug symbols and linker intermediates.
When the launcher and UI share a Cargo package, Cargo may warn that both
targets write the same `.pdb` file. The Pax CLI saves the UI symbols before
building the launcher and keeps the available PDBs separately under
`.pax/build/<mode>/windows-symbols/cartridge/` and `launcher/`.
Add both directories to your debugger; useful line information also requires
a build profile that retains debug information.

`PAX_HOST_SDK_DIR` selects a prebuilt native SDK. Its platform, architecture,
and Debug/Release profile must match. Otherwise the build compiles the bundled
host sources.

For direct Cargo execution, build both targets before launching, using your
binary's name:

```sh
cargo build --lib --bin my-app
```

Launch from Cargo's output directory. `cargo run` alone can leave a stale
cartridge beside a rebuilt launcher, which identity validation rejects.
Direct Cargo does not start template reload.

A Windows executable also needs a manifest declaring Windows 10/11 compatibility,
PerMonitorV2 DPI awareness, and an `assemblyIdentity`. CLI packaging merges
these declarations and checks for conflicts. Direct Cargo builds must embed
a complete manifest themselves; see the fixture's `build.rs` and `app.manifest`.

#### Optional GTK 4.22 runtime package

The repository's `scripts/package-linux-flatpak.py` wraps an existing x86_64
Linux release package in a local Flatpak bundle using GNOME Platform 50.
This supplies GTK 4.22 without replacing the distribution's GTK. Run it on
Linux with Python 3.11+ and Flatpak; it does not rebuild the Rust application.

Install Flatpak and the appropriate desktop portal through your distribution,
then install the runtime:

```sh
flatpak remote-add --user --if-not-exists flathub https://flathub.org/repo/flathub.flatpakrepo
flatpak install --user flathub org.gnome.Platform//50
flatpak info --user --show-commit org.gnome.Platform/x86_64/50
```

Graphics extensions must match the host driver. Review the installed runtime
checksum reported above, then pass it and a fixed Unix timestamp for your build:

```sh
python3 scripts/package-linux-flatpak.py \
  --package examples/fixtures/native-desktop-smoke/.pax/build/release/linux \
  --launcher native-desktop-smoke \
  --app-id org.paxlang.NativeDesktopSmoke \
  --runtime-commit YOUR_REVIEWED_RUNTIME_COMMIT \
  --timestamp YOUR_BUILD_UNIX_TIMESTAMP \
  --output /tmp/pax-flatpak-package
flatpak install --user /tmp/pax-flatpak-package/org.paxlang.NativeDesktopSmoke.flatpak
flatpak run --branch=pilot org.paxlang.NativeDesktopSmoke
```

Replace both placeholders. Use a fresh output directory; the helper records
inputs and checksums and exports the `pilot` branch. It does not install or
publish the bundle. A runtime checksum mismatch stops packaging, but installed
applications follow runtime branch updates and need regression testing.

The wrapper permits GPU, IPC, Wayland, and fallback X11 access, with no network,
home-directory, or general session-bus access. Apps needing more require their
own permissions and portal integration. GPU/driver requirements still apply.
See the [Linux host checks](https://github.com/paxdotdev/pax/blob/main/pax-host/native/linux/README.md#installed-flatpak-packages)
for the tested configurations.

### Current desktop limits

- **Controls and text:** availability varies by host. Check the
  [control catalog](user-interface-controls.md#current-support),
  [desktop fonts](text-fonts-images.md#fonts-on-windows-and-linux), and
  [image-loading limits](text-fonts-images.md#native-images-and-target-boundaries).
- **Scrolling and input:** native editors have their own focus paths. Nested
  scrollers can consume same-axis wheel input at their boundaries; precision
  touchpads, touchscreens, and mixed-DPI monitor transitions need further
  testing. See [keyboard delivery](event-handling-rust.md#keyboard-delivery) and
  [scroll events](scrolling-viewports.md#position-versus-scroll-events).
- **Compositing:** translucent vectors over native controls use approximate
  punch-through blending. See [coverage limits](compositing-effects.md#coverage-has-limits).
  Under prolonged Windows presentation backpressure, scene hit testing can use
  newer geometry than the displayed frame.
- **Lifecycle:** GPU device loss is not recovered automatically. Linux cleanup
  can remain pending if the driver cannot confirm completed work. Validate
  sustained animation, resizing, and shutdown on the intended hardware.
- **Hosting and navigation:** these packages support standalone windows;
  native embedding remains Apple-only. Relative navigation updates the app's
  location, while external URIs use the OS launcher. Native routing does not
  register OS deep links or add browser history; see [native locations](routing.md#native-locations).

<a id="experimental-android"></a>

## Android (alpha)

The `android` target packages ARM64 applications with native controls and WGPU
Vulkan rendering. It requires Android 10 (API 29) or newer and a Vulkan adapter
accepted by WGPU. Current rendering checks use an API 36 ARM64 emulator;
older systems and physical-device GPUs need testing for your application.

Install SDK platform 36, build-tools 36.0.0, platform-tools, NDK r28 or newer,
JDK 17 or newer, and Python 3. Set paths to your installed toolchains:

```sh
rustup target add aarch64-linux-android
export ANDROID_HOME=/path/to/Android/sdk
export ANDROID_NDK_HOME=/path/to/android-ndk
export JAVA_HOME=/path/to/jdk
pax-cli build --target android
pax-cli run --target android
```

Start an ARM64 emulator or connect an `adb` device first. `run` installs and
launches the app; `ANDROID_SERIAL` selects among connected devices. The CLI
uses SDK tools directly, without Gradle, and does not install SDK components
or start an emulator.

| Build | Output under `.pax/build/android/` |
| --- | --- |
| Debug | `debug/app-debug.apk`, signed for local development |
| Release | `release/app-unsigned.apk` |
| Local release run | `release/app-development.apk`, signed with a development key |

Release builds use a baked program and omit development services. Configure
packaging in `Cargo.toml`:

```toml
[package.metadata.pax.android]
application_id = "com.example.myapp"
version_code = 1
min_sdk = 29
target_sdk = 36
compile_sdk = 36
build_tools = "36.0.0"
permissions = ["android.permission.INTERNET"]
icon = "assets/icon.png"
system_bar_icons = "dark"
format = "both"
```

The Cargo version supplies `versionName`; `version_code` must be between 1 and
2100000000. SDK versions must satisfy `29 <= min_sdk <= target_sdk <= compile_sdk`.
The common `title` supplies the application label. Omit `icon` for Android's
default, or provide an existing image. Permissions default to Internet access;
use `[]` for an offline app. `system_bar_icons` selects `dark` or `light` icons
without changing bar backgrounds; omitting it keeps the Android theme default.

`format` accepts `apk` (default), `aab`, or `both`. App Bundles require
`PAX_ANDROID_BUNDLETOOL` pointing to `bundletool-all.jar`. For signed release
output, supply `PAX_ANDROID_KEYSTORE`, `PAX_ANDROID_KEY_ALIAS`,
`PAX_ANDROID_STORE_PASSWORD`, and `PAX_ANDROID_KEY_PASSWORD` in the build
environment. This produces `app-release.apk` and/or `app-release.aab`.
Keep signing secrets outside source control. Local `run` uses its separate
development key; store submission is a separate step.

Configuration recreation retains application state. Backgrounding suspends
display frames; process death requires application-owned persistence.
Debug sessions support [template reload and inspection](developer-workflow.md#target-support-and-restart-boundaries);
Rust changes require rebuilding. Native embedding, video, photo picking, and
Apple glass controls are unsupported. Input methods, accessibility, and
performance still need physical-device testing. See
[Android fonts and assets](text-fonts-images.md#fonts-on-android) and
[compositing limits](compositing-effects.md#coverage-has-limits).

## Build for Apple platforms

### Prepare the Apple toolchain

Install full Xcode and the platform components you need. Command Line Tools
alone are enough for some web prerequisites, but do not provide the complete
native app/simulator workflow. Confirm the active installation:

```sh
xcode-select -p
xcodebuild -version
rustup target list --installed
```

Complete Xcode's initial setup and select the intended Xcode installation if
these commands report only a Command Line Tools directory. Install the Rust
targets needed for the build you plan to run:

| Build destination | Rust target |
| --- | --- |
| macOS on Apple silicon | `aarch64-apple-darwin` |
| macOS on Intel | `x86_64-apple-darwin` |
| iPhone or iPad device | `aarch64-apple-ios` |
| iOS/iPadOS simulator on Apple silicon | `aarch64-apple-ios-sim` |
| iOS/iPadOS simulator on Intel | `x86_64-apple-ios` |

For example, on an Apple-silicon Mac preparing for a macOS release and mobile
simulator/device development:

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
rustup target add aarch64-apple-ios-sim aarch64-apple-ios
```

macOS debug builds select the workstation's architecture. The current macOS
release path builds both Apple-silicon and Intel code, so it needs both targets.
Mobile simulator builds select the host simulator architecture; a physical
device build uses the device target instead.

Apple packaging resolves Cargo's target directory through Cargo metadata,
including workspace output locations and `CARGO_TARGET_DIR`. Packaged output
still goes under the host application's `.pax/` directory.

### macOS

For direct native execution without a development server:

```sh
cargo run
```

For template hot reload or an application bundle:

```sh
pax-cli run --target macos
pax-cli build --target macos
pax-cli build --target macos --release
```

`run` builds and opens the development app. A build also prepares the Xcode
project and Swift packages under `.pax/build/<mode>/macos/`, alongside the
`app/` output. A release `.app` is the input to your distribution process;
it is not evidence that signing, notarization, or store submission is complete.

### iOS and iPadOS development

The CLI assembles and launches the mobile app against an available simulator:

```sh
pax-cli run --target ios
pax-cli run --target ipados
```

Full Xcode and an installed iOS simulator runtime are required. No Cargo runner
configuration is needed. The application's native `main` executes in the iOS
process, independently of the workstation CLI.

The default selector chooses an appropriate phone or tablet simulator. List
available simulators and paired devices with `pax-cli dev targets`, then select
one by name or UDID when needed:

```sh
pax-cli run --target ipados --ios-device "simulator:YOUR_SIMULATOR_UDID"
```

Replace the placeholder with an actual identifier. The `--ios-device` flag
applies to both mobile targets. It accepts `simulator`, `device`, prefixed
names/UDIDs such as `device:…`, or an exact device name/UDID. Specify a device
when several are connected.

For a physical-device development run, connect and trust the device, enable
Developer Mode where required, and configure an Apple development team in
Xcode and the project:

```sh
pax-cli run --target ios --ios-device device --ios-development-team YOUR_TEAM_ID
```

Use your real Team ID. This path may ask Xcode to update provisioning or
register the selected device. The flag overrides the target's
`development_team` metadata. Signing errors need to be resolved through your
Xcode account, app identity, and provisioning configuration.

For optimized mobile previews that share live template changes with Web, Mac
and other devices, use a [project server with optimized development previews](developer-workflow.md#optimized-development-previews).

To build a debug simulator app without launching it, use
`pax-cli build --target ios` or `pax-cli build --target ipados`. Device `run`
and simulator `run` are development workflows; they do not produce a TestFlight
or App Store upload.

### Local release runs

Use the same simulator selection with `--release` to build and launch optimized
code without designtime or hot reload:

```sh
pax-cli run --target ios --release
pax-cli run --target ipados --release --ios-device "simulator:YOUR_SIMULATOR_UDID"
```

Run either command for the target you want. Simulator runs do not require
signing credentials. For a paired physical device with Developer Mode enabled:

```sh
pax-cli run --release --target ipados \
  --ios-device 'device:My iPad' --ios-development-team YOUR_TEAM_ID
```

Use `--target ios` for iPhone and replace the device name and team with your
own. The CLI compiles, uses Xcode's Release configuration with Apple Development
signing, installs, and launches the app. The team can also come from
[project metadata](#project-metadata). Release runs disable both hot-reload
lanes even if a flag, environment variable, or project setting requests them.

`pax-cli build --target ios --release` (or `--target ipados`) builds the
device-target app without launching it. These commands do not archive, export,
or upload an app for TestFlight or the App Store.

## Project metadata

Keep application identity and packaging preferences in `Cargo.toml`. Pax reads
`[package.metadata.pax]` while preparing the target interface:

```toml
[package.metadata.pax]
title = "My App"
icon = "assets/app-icon.png"

[package.metadata.pax.web]
title = "My App on the Web"
favicon = "assets/favicon.png"
background_color = "#11110f"

[package.metadata.pax.ios]
bundle_identifier = "com.example.myapp"
development_team = "YOUR_TEAM_ID"
build_number = "1"

[package.metadata.pax.ios.info_plist]
NSCameraUsageDescription = "Take a photo to attach to a note."

[package.metadata.pax.macos]
bundle_identifier = "com.example.myapp.macos"
```

Use identifiers and a team belonging to your project. Include icon/favicon
keys only when those source files exist. Add permission descriptions that
truthfully describe the capabilities your application uses.

Target-specific values override common values. iPadOS first checks
`[package.metadata.pax.ipados]`, then iOS, then common metadata. File paths are
relative to the project root unless absolute; project-relative paths keep the
configuration portable between workstations.

| Key | Applies to | Meaning |
| --- | --- | --- |
| `title` | Common, web, Apple; common value on Android | Browser title or application label; defaults to the Cargo package name |
| `icon` | Common, web, Apple | Image used for generated icons, including the fallback web favicon |
| `favicon` | Web | Explicit favicon file; takes priority over icon-derived favicon generation |
| `background_color` | Web | Opaque `#RGB` or `#RRGGBB` host background, painted from inline HTML before JavaScript/Wasm loads |
| `yield_mount` | Web | Cooperative initial mounting. Defaults to `true`. Set `false` for synchronous initial mounting without a standalone application loading screen. See [Yield initial web mounting](#yield-initial-web-mounting). |
| `loader_exit` | Web | Choose `"full_mount"` (default) or `"first_viewport"` for a standalone application loading screen. On WebGPU the first viewport can animate while the remaining branches mount. See [Loading-context components](components-composition.md#loading-context-components-experimental). |
| `loader_prep_headroom_ms` | Web | Maximum extra time for nearby mounts after the standalone loader exit with WebGPU and `"first_viewport"`. Defaults to 200 ms. Set to `0` for input handoff at exit completion. See [Loading-context components](components-composition.md#loading-context-components-experimental). |
| `loader_prep_by_route` | Web | Override standalone loader preparation for an exact initial document path with WebGPU and `"first_viewport"`. A positive `before_exit_ms` holds the main animation clock until the loader starts its exit. `after_exit_ms` limits the additional wait for input. See [Loading-context components](components-composition.md#loading-context-components-experimental). |
| `wheel_events` | Web | `"passive"` (default) or `"cancellable"`; controls whether wheel handlers can prevent native scrolling. Applies to the whole mount. See [Wheel input policy](scrolling-viewports.md#wheel-input-policy). |
| `site_name` | Web | Open Graph site name; defaults to the resolved web title |
| `server_owned_prefixes` | Web | Root-relative path prefixes delegated to ordinary browser navigation; defaults to `[]`. See [Server-owned web paths](routing.md#server-owned-web-paths). |
| `site_url` | Web | Absolute public HTTP(S) URL, without query or fragment; required for release builds with indexable concrete routes |
| `social_image` | Web | Default social-preview image: an absolute HTTP(S) URL or a path relative to `site_url` |
| `social_image_alt` | Web | Description of the social image; configure both image fields together |
| `bundle_identifier` | Common, Apple | Application identity for the Apple host |
| `marketing_version` | Common, Apple | User-facing version; defaults to Cargo `package.version` |
| `build_number` | Common, Apple | Apple build number, expressed as a TOML string |
| `development_team` | Common, Apple | Apple development team used during signing |
| `info_plist` | Common, Apple | Typed table of Info.plist entries |
| `info_plist_file` | Common, Apple | Project-owned XML or binary plist with a dictionary root |
| `entitlements` | Apple target only | Typed table of requested signing entitlements |
| `entitlements_file` | Apple target only | Project-owned XML or binary entitlements plist with a dictionary root |

Apple configuration accepts strings, booleans, integers, finite real numbers,
arrays, and dictionaries, including nested dictionaries and arrays of tables.
Reload configuration has its own
[`[package.metadata.pax.dev]` table](developer-workflow.md#configure-a-project-default).

For per-page titles, descriptions, indexing, and social-preview overrides, use
[Web route metadata](routing.md#web-route-metadata). These site-wide settings
supply defaults and public URLs; they do not enumerate parameterized pages.

### Apple property lists and entitlements

Use Apple's exact keys and value types in `info_plist` and `entitlements`.
For macOS network access, for example:

```toml
[package.metadata.pax.macos.entitlements]
"com.apple.security.network.client" = true
"com.apple.security.network.server" = true
```

Quote dotted keys. Client permission allows outgoing connections; server
permission allows listening. Both directions can send and receive once connected.
The generated macOS host enables App Sandbox and user-selected read-only file
access by default. Check permissions in the signed release app; the unsigned
debug host does not exercise the same restrictions.

An iOS app using local service discovery and universal links might declare:

```toml
[package.metadata.pax.ios.entitlements]
"com.apple.developer.associated-domains" = ["applinks:example.com"]

[package.metadata.pax.ios.info_plist]
NSLocalNetworkUsageDescription = "Find and connect to nearby devices."
NSBonjourServices = ["_example._tcp"]
```

Associated domains also need a website association file. macOS networking
entitlements do not apply to iOS. The mobile debug host adds a local-network
usage description for its development connection if the app has none;
release builds do not.

Larger dictionaries, plist dates, and binary data can live in authored files:

```toml
[package.metadata.pax.ios]
info_plist_file = "apple/Info.extra.plist"
entitlements_file = "apple/App.entitlements"

[package.metadata.pax.ios.info_plist]
NSCameraUsageDescription = "Scan the setup code on your device."
```

Files must have dictionary roots and may use XML or binary encoding. Paths
resolve relative to `Cargo.toml`. Rebuild after metadata or file changes.
Pax applies these overlays in order, with later values winning:

1. Native host defaults.
2. Common `info_plist_file`, then common `info_plist`.
3. Target file, then target table. iPadOS applies iOS values before its own.

Overrides replace whole top-level values: arrays are not concatenated and
nested dictionaries are not merged. Empty collections clear inherited ones;
there is no deletion marker. Entitlements belong under `macos`, `ios`, or
`ipados`, not the common table. Use plist files for dates; TOML dates are rejected.

Set identity through `bundle_identifier`, `title`, `marketing_version`, and
`build_number`. Pax rejects direct overrides of their corresponding managed
plist fields. Executable/package fields belong to the host; application/team
identifiers and debugger access belong to Xcode signing.

Permission descriptions do not request runtime authorization or supply missing
native APIs. Restricted entitlements need matching provisioning, and background
modes need native lifecycle support. Privacy manifests are separate resources.
See Apple's [entitlement keys](https://developer.apple.com/documentation/bundleresources/entitlements),
[property-list keys](https://developer.apple.com/documentation/bundleresources/information-property-list),
[local-network privacy](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy),
and [privacy manifests](https://developer.apple.com/documentation/bundleresources/privacy-manifest-files).

Keep authored files outside `.pax`. An ejected Apple interface must connect
its generated `Info.plist` and entitlements file to `INFOPLIST_FILE` and
`CODE_SIGN_ENTITLEMENTS`, with `GENERATE_INFOPLIST_FILE = NO`.

### Application icons

Use a square source image. iOS and iPadOS require an opaque image and generate
a single 1024×1024 `AppIcon` asset. macOS generates its AppIcon size set from
the square source. Without an explicit web favicon, a configured icon produces
a 64×64 PNG favicon. These are build-time transformations; rebuild after
changing the source or metadata.

The bundled iOS/iPadOS interface includes a Pax icon when no custom icon is
configured. An ejected interface retains its own asset catalog unless an icon
override is supplied.

## Apple distribution

Pax builds local macOS, iOS, and iPadOS bundles. Production distribution has
not been validated end to end; the CLI does not archive, upload, or notarize them.

For macOS, complete the signing and distribution steps for your audience:
Developer ID signing and notarization for direct distribution, or the App Store
workflow. For iOS/iPadOS, complete archive/export, distribution signing,
provisioning, and upload. See Apple's
[distribution guide](https://developer.apple.com/documentation/xcode/distributing-your-app-for-beta-testing-and-releases)
and [notarization guide](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution).

The generated mobile project is
`.pax/interface/ios/pax-app-ios/pax-app-ios.xcodeproj`, with shared packages and
cartridge frameworks in `.pax/interface/common/`. Later builds can overwrite
these files; keep authored configuration in project metadata or a customized
interface. Verify distribution separately from a successful local release run.

## Before sharing a build

- Test the release output, including a fresh launch and its primary interaction.
- Check assets and remote dependencies from the deployed location; keep private
  files and credentials out of the build and `public/`.
- Open routed URLs directly, refresh them, and try back/forward navigation.
- Verify the actual target/browser's rendering and native-control behavior.
- Check application title, icon, version, and Apple identity/signing where applicable.
- Keep one complete previous release and a repeatable build procedure.

## Read more

- [Getting Started](getting-started.md): installation and a first successful run.
- [Developer Workflow and Tools](developer-workflow.md): editing, reload, and inspection.
- [Routing](routing.md): URL-driven UI and navigation.
- [Text, Fonts, and Images](text-fonts-images.md): media sources and loading behavior.
- [How Pax Runs](how-pax-runs.md): runtime, rendering backends, and release behavior.
