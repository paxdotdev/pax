# Pax

**Build user interfaces.**

Pax is a declarative language for interactive graphics. Pax programs blend 2D and 3D graphics, animations, native UI controls, native scrolling, responsive layouts, shaders, (and more,) into coherent, data-driven scenes.

Build native mobile, desktop, and web apps from one Rust codebase. 

Steer AI with visual precision, for fanciful and ambitious ideas. 

[Get started](https://docs.pax.dev/getting-started/) ·
[Read the docs](https://docs.pax.dev/) ·
[Explore examples](examples) ·
[Join Discord](https://discord.com/invite/Eq8KWAUc6b)

## Get started

**(1) Set up your workstation**

Traditional: Follow the [Getting Started](https://docs.pax.dev/getting-started/) chapter in the docs.

AI-assisted: Prompt your coding agent naturally and include the primer URL:

> Build me a spaceship shooter game with https://pax.dev/ai



**(2) Run your first project**

Start with the web target on macOS, Linux, or Windows. With Rust and the
[web prerequisites](pax-docs/book/src/getting-started.md#prepare-your-workstation) installed:

```sh
cargo install pax-cli
pax-cli create my-first-project
cd my-first-project
pax-cli run --target web
```

The CLI scaffolds the project, builds the selected target, and serves the web
app with template hot reload. Open the printed URL. Pax macros compile the UI
without an application `build.rs`.

On macOS, Linux and Windows, [Pax Process Host](pax-docs/book/src/developer-workflow.md#optimized-development-previews)
manages a development server for each project directory. Use `pax-cli run --bg`
to leave a preview running and `pax-cli stop` to stop it. For a direct run in
the terminal, use `pax-cli run --fg`. See [run modes](pax-docs/book/src/getting-started.md#run-it-on-the-web).

```sh
pax-cli run --target web --port 8080
pax-cli run --target macos  # macOS and full Xcode
pax-cli run --target ios    # macOS, Xcode and an iOS simulator
```

On macOS, `cargo run` runs the native app directly without a development server.
`cargo build` compiles without launching. Use `pax-cli build --release --target web`
to package production web output without designtime. For smaller Wasm downloads,
see [precompressing and verifying WebAssembly](pax-docs/book/src/targets-build-deploy.md#precompress-and-verify-webassembly).
Full macOS/iOS App Store delivery is not yet qualified.
From this repository, `cargo run -p increment` or `cargo run --example increment`
runs the native macOS example; `-p` selects the narrower dependency graph.
Use `pax-cli run --path examples/fixtures/increment --target web` for browser development.


## Source example

A Pax component has two layers. A `.pax` template declares the interface tree,
layout, styling, events, and motion; its side-effect-free PAXEL expressions
derive values from application state. Rust owns state changes, event handlers,
platform integration, and other side effects.

This component shows that loop in miniature: PAXEL derives the label and
rotation from `count`, while the click binding routes an event to Rust:

```pax
// src/lib.pax
<Group
    x=50%
    y=50%
    width=240px
    height=140px
    rotate={(count * 4)deg}
    @click=self.increment
>
    <Text id=label text={"Clicks: " + count} />
    <Rectangle
        fill=rgb(100%, 0, 0)
        corner_radii={RectangleCornerRadii::radii(12.0, 12.0, 12.0, 12.0)}
    />
</Group>

@settings {
    #label {
        width: 100%
        height: 100%
        style: {
            font_size: 28px
            fill: WHITE
            align_vertical: TextAlignVertical::Center
            align_horizontal: TextAlignHorizontal::Center
            align_multiline: TextAlignHorizontal::Center
        }
    }
}
```

```rust
// src/lib.rs
use pax_kit::*;

pax_kit::runnable! { root: crate::Counter }

#[pax]
#[file("lib.pax")]
pub struct Counter {
    pub count: Property<usize>,
}

impl Counter {
    pub fn increment(&mut self, _ctx: &NodeContext, _event: Event<Click>) {
        self.count.set(self.count.get() + 1);
    }
}
```

Its native launcher is an ordinary Rust program:

```rust
// src/main.rs
fn main() -> Result<(), pax_kit::host::Error> {
    pax_kit::init!()?.run()
}
```

The generated project manifest declares the UI as an `rlib`/`cdylib` and enables
the launcher through its default `standalone` feature. The UI remains a separate
library that another host can mount. See
[entry and mounting](pax-docs/book/src/targets-build-deploy.md#entry-and-mounting)
for manifest details, other platforms, and embedding.

Pax UI definitions are 100% declarative by grammatical constraint, relegating imperative work to the Rust layer.

In this example, when the handler updates `count`, Pax reactively reevaluates the expressions
that depend on it and updates the running interface. Pax propagates the change
through its reactive dependency graph, invalidating the affected layout and
rendering work, including the minimal set of necessary GPU uploads (when using a default GPU rendering backend).  This model is inspired by the spreadsheet, but instead of updating cells, Pax updates pixels.

Start with the nine [curated examples](examples), explore the
[supporting fixtures](examples/fixtures), or open a live example on the
[Pax website](https://www.pax.dev/) and click the **View Source** button on any of the page sections.

The first-party [website](pax-website/README.md) and [blog](pax-website-blog/README.md)
live in sibling root-level projects, separate from the reusable examples.

## Build your imagination

Pax combines the building blocks of an application: components, reactive state,
routing, events, and responsive layout -- in the same cohesive scene and coordinate space as vector drawing,
paths, gradients, masks, clipping, occlusion, opacity, and animation.

Any property can be animated, with total creative control. Animations can be driven imperatively with a
tweening API, or declaratively with timelines in `.pax` templates. Timelines
can also be bound to fire any time elements enter, leave, or reflow from data-driven lists.

Pax aims to offer a high creative ceiling for artists with a powerful and
accessible technical toolkit. We wish to empower art, to help make computing more human.

## One Rust codebase for native and web

Build for web browsers, macOS, iOS, and iPadOS from the same `.pax` templates
and Rust application logic. Pax uses platform-native text, form controls, and
scrolling where native behavior matters, then composites those elements with
rendered content into one cohesive scene. Native text and controls supply
platform editing and selection. `Image` and `NativeImage` currently have no
alternative-text property. Broader
accessibility work, including reading order, tab order, annotation, and audit
work, remains ongoing.

Rendering remains target-aware: Apple builds use Metal-backed rendering, while
web builds select WebGPU where supported and fall back to Vello CPU where
necessary. Use `@gpu` and `@cpu` in templates to author alternate effects.
Default web builds require WebAssembly SIMD; see the
[web build profiles](pax-docs/book/src/developer-workflow.md#web-build-profiles).

## Prioritizing performance

Performance isn't an accident -- nor is it ever solved. Every new Pax feature
requires attention to its cost across targets.

Pax's reactive graph limits updates to dependent properties and dirty layout
and rendering work. On GPU-backed targets, retained resource caches, targeted
replay, and coverage-based culling reduce redundant mesh and texture uploads
and off-screen rendering. Rust gives the core runtime direct control over
allocation, memory layout, and execution without incurring garbage collector pauses in that
path.

Pax targets high performance across several axes:

- **Frame rate and animation.** In informal testing on an Apple Silicon Mac
  driving a 240 Hz 1080p display, most repository examples have run at 240 fps
  during vector animation and scrolling. Pax does not yet maintain a rigorous
  cross-hardware benchmark suite; building one would be a valuable open-source
  contribution.
- **Memory footprint.** iOS Safari's memory constraints make it a useful stress
  target, and current examples have run there without observed out-of-memory
  failures. Published memory benchmarks are still needed to quantify and
  maintain this behavior.
- **Disk and network footprint.** Representative release Wasm bundles
  currently gzip to approximately 393-503 KB. The longer-term goal is to bring
  minimal applications toward 100-200 KB by modularizing optional runtime
  components.
- **Idle energy footprint.** Pax currently keeps a display-synchronized tick
  running while an application is mounted, so an otherwise idle application
  still performs a small amount of per-frame CPU work. When nothing has dirtied
  the scene, the render path exits before scene traversal, resource uploads,
  command encoding, or GPU submission.
  Further reducing idle CPU remains an area for frame-scheduling work.


## Platform Support

| Area | Current support                                                                                                                                                                                                                                                                 |
| --- |---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| Application targets | Web browsers via WebAssembly, native macOS, iOS, and iPadOS, plus alpha hosts for [Windows and Linux desktop](pax-docs/book/src/targets-build-deploy.md#windows-and-linux-desktop-alpha) and [ARM64 Android](pax-docs/book/src/targets-build-deploy.md#android-alpha), with target-specific GPU/runtime requirements and qualification limits. |
| Development workstations | macOS, Debian/Ubuntu Linux, and Windows for the web install/create/run workflow; Apple targets require macOS and Xcode. Android builds require macOS or Linux and the Android SDK/NDK. Alpha Windows/Linux native builds require the corresponding operating system and [desktop prerequisites](pax-docs/book/src/targets-build-deploy.md#desktop-prerequisites). |
| Template hot reload | `.pax` changes reload in debug CLI sessions on web, macOS, iOS, iPadOS, alpha Android, Windows, and Linux. Direct native Cargo runs do not start the reload server; release build program definitions are immutable. |
| Rust logic hot reload | Rust edits require a rebuild and restart. Managed Web previews refresh every connected tab after a successful rebuild. With `--fg`, refresh the page yourself. `--hot-reload=pax` remains the debug default. `all` migrates to template-only reload and `logic` is rejected. |
| Future plans | Other platforms, such as tvOS, watchOS, and embedded systems, are future possibilities through the platform-specific bindings. Contributions to additional targets are welcome. |

## Development loop

Pax UI definitions are 100% declarative by grammatical constraint.  After you declare the UI in .pax, the reactive runtime propagates changes through dependent properties, updating
only the layout and rendering work that are dependent on dirty state. This model is inspired by a spreadsheet, but instead of updating cells, Pax updates pixels.

The framework and today's developer tooling -- including hot reload, source mapping, runtime inspection,
programmatic screenshots, and manual event-triggering -- all ship open source in this repository.

`pax-cli dev` can capture screenshots, inspect the expanded scene tree, query
selectors and hit targets, read web-session logs, and apply source-aware
template updates against a running debug session.

The same structured, live, inspectable loop is designed for both human and AI authors.

## Project status

**Pax is ready for builders.** The project has been under development since
2021 and now offers a coherent, runnable framework for web browsers, macOS,
iOS, and iPadOS. Pax remains pre-1.0: expect evolving APIs and some
platform-specific differences.

## License

Pax is licensed under either the [MIT license](LICENSE-MIT) or the
[Apache License 2.0](LICENSE-APACHE), at your option.

© PaxCorp Inc.

## Build with Pax

Install the CLI, create a project, and start building:

```sh
cargo install pax-cli
pax-cli create my-first-project
cd my-first-project
pax-cli run --target web
```

**Or Get Started with Codex or Claude Code:**

```sh
Let's build an app with Pax. Read https://www.pax.dev/ai/ to get started.

Make a [...16-beat, 8-voice drum kit loop grid.  Include a waveform visualizer above. Use a Rust audio synthesis library]
```