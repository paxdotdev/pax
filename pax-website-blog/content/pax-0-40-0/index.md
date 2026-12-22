+++
title = "Pax 0.40.0 (Preview)"
description = "Changes since Pax 0.38.3 (October 2024), including the 0.39.x releases through 0.39.4."
date = 2026-12-21
authors = ["Pax"]
slug = "pax-0-40-0"
draft = false
[taxonomies]
tags = ["Releases"]
+++

*Changes since Pax 0.38.3 (October 2024), including the 0.39.x releases through 0.39.4.*

<nav id="topics" class="release-sections" aria-label="Changelog sections">
  <a href="#drawing-and-effects">Drawing</a>
  <a href="#rendering-and-compositing">Rendering</a>
  <a href="#platform-support">Platforms</a>
  <a href="#templates-and-layout">Templates</a>
  <a href="#animation">Animation</a>
  <a href="#scrolling-and-overlays">Scrolling</a>
  <a href="#3d">3D</a>
  <a href="#rust-apps-and-state">Rust apps</a>
  <a href="#input-and-controls">Controls</a>
  <a href="#routes-and-web-publishing">Routing</a>
  <a href="#developer-tools">Tools</a>
  <a href="#fixes">Fixes</a>
</nav>

## Drawing and effects <a href="#topics" aria-label="Back to changelog topics">↑ Topics</a> {#drawing-and-effects}

<div class="release-examples">
  <figure>
    <a class="release-demo" href="https://docs.pax.dev/0.39.4/drawing-styling.html#a-discrete-display-inside-a-scene"><img src="led-oscilloscope.webp" width="1520" height="418" alt="The LED Oscilloscope spells 0.40 over cyan, magenta and yellow waves."></a>
    <figcaption><a href="https://docs.pax.dev/0.39.4/drawing-styling.html#a-discrete-display-inside-a-scene">LED Oscilloscope</a> · Type a message or draw one by hand. A GPU shader makes the bulbs glow.</figcaption>
  </figure>
</div>

- <span aria-hidden="true">🎨</span> **[Layered paints](https://docs.pax.dev/0.39.4/drawing-styling.html#paint-layers)** · Stack fills and strokes on one shape. Each layer has its own paint, opacity and material.
- <span aria-hidden="true">🌈</span> **[Gradients](https://docs.pax.dev/0.39.4/drawing-styling.html#gradients)** · Use `@gradient` for linear or radial color blends on fills and outlines.
- <span aria-hidden="true">🕸️</span> **[Mesh gradients](https://docs.pax.dev/0.39.4/drawing-styling.html#mesh-gradients)** · Animate individual colors and their positions on a grid. The CPU renderer uses a single average color.
- <span aria-hidden="true">🖋️</span> **[Stroke reveals](https://docs.pax.dev/0.39.4/drawing-styling.html#reveal-a-stroke)** · Animate `draw_start` and `draw_end` to trace an outline or send a highlight along it.
- <span aria-hidden="true">✍️</span> **[Handwriter](https://docs.pax.dev/0.39.4/api/pax-std/drawing/handwriter.html#handwriter)** · Turn text into single-stroke paths, then animate the lettering with the same draw range.
- <span aria-hidden="true">📐</span> **[SVG paths](https://docs.pax.dev/0.39.4/drawing-styling.html#bring-in-an-svg)** · Import supported SVG paths as editable Pax geometry.

<div class="release-examples">
  <figure>
    <video class="release-demo" controls playsinline preload="none" loading="lazy" width="760" height="560" poster="mesh-gradients.jpg" src="mesh-gradients.mp4" aria-label="A gradient writes out “creative” as a curved stroke grows below it in the same colors.">
      <a href="mesh-gradients.mp4">Watch Handwriter</a>
    </video>
    <figcaption><a href="https://docs.pax.dev/0.39.4/drawing-styling.html#mesh-gradients">Handwriter</a> · The lettering and the curve below share a shifting gradient.</figcaption>
  </figure>
  <figure>
    <a class="release-demo" href="https://docs.pax.dev/0.39.4/compositing-effects.html#lighting-and-other-effects"><img src="materials.webp" loading="lazy" width="1368" height="1008" alt="A point light casts a bright spot on copper Cindral and a softer sheen on gold Aurevene."></a>
    <figcaption><a href="https://docs.pax.dev/0.39.4/compositing-effects.html#lighting-and-other-effects">Materials</a> · Scroll to move the light across two different finishes.</figcaption>
  </figure>
</div>

### Light and materials

- <span aria-hidden="true">💡</span> **[Surface lighting](https://docs.pax.dev/0.39.4/drawing-styling.html#lighting-and-materials)** · Point and strip lights bring out highlights on GPU-rendered shapes. Fills and strokes start unlit.
- <span aria-hidden="true">🔦</span> **[Local lights](https://docs.pax.dev/0.39.4/drawing-styling.html#light-scope-and-renderer-support)** · Keep direct light inside a `LightFrame`. Each canvas layer supports up to eight direct lights across its frames.

### Shaders

- <span aria-hidden="true">✨</span> **[GPU effects](https://docs.pax.dev/0.39.4/shaders-gpu-effects.html#enable-shader-containers)** · Enable `shaders` to filter drawings and images. Native text and controls stay outside the effect.
- <span aria-hidden="true">🪄</span> **[Built-in filters](https://docs.pax.dev/0.39.4/shaders-gpu-effects.html#built-in-effects)** · Animate blur, glow, brushed steel and impressionist brushwork with bindings or timelines.
- <span aria-hidden="true">💻</span> **[Custom shaders](https://docs.pax.dev/0.39.4/shaders-gpu-effects.html#writing-a-custom-shader)** · Write a WGSL filter and expose its parameters as ordinary Pax properties.

<div class="release-examples">
  <figure>
    <video class="release-demo" controls playsinline preload="none" loading="lazy" width="940" height="404" poster="watercolor.jpg" src="watercolor.mp4" aria-label="Teal, violet and red washes spread across the paper as “Meet your Creative Toolkit” appears in white script.">
      <a href="watercolor.mp4">Watch Watercolor</a>
    </video>
    <figcaption><a href="https://docs.pax.dev/0.39.4/shaders-gpu-effects.html#writing-a-custom-shader">Watercolor</a> · A custom shader lifts pigment along each stroke, revealing the paper underneath.</figcaption>
  </figure>
</div>

## Rendering and compositing <a href="#topics" aria-label="Back to changelog topics">↑ Topics</a> {#rendering-and-compositing}

- <span aria-hidden="true">🖥️</span> **[Web renderers](https://docs.pax.dev/0.39.4/how-pax-runs.html#rendering-backends)** · Web apps try WebGPU at startup and fall back to Vello CPU if GPU setup or canvas presentation fails.
- <span aria-hidden="true">🔋</span> **[Software rendering](https://docs.pax.dev/0.39.4/compositing-effects.html#cpu-effect-fallbacks)** · Vello draws layered paints, radial gradients and soft masks. It skips shader filters and treats materials as unlit.
- <span aria-hidden="true">🧰</span> **[Renderer selection](https://docs.pax.dev/0.39.4/how-pax-runs.html#rendering-backends)** · Compare a scene with `?pax_renderer=gpu` and `?pax_renderer=cpu`. Use `@gpu` and `@cpu` to supply alternatives.

### Text and images

- <span aria-hidden="true">🔤</span> **[Font families](https://docs.pax.dev/0.39.4/text-fonts-images.html#font-values)** · Name a local font with a string or specify its family, style and weight together.
- <span aria-hidden="true">🅰️</span> **[Web text](https://docs.pax.dev/0.39.4/text-fonts-images.html#first-presentation-on-web)** · Text waits for its font and first measurements before appearing. Other content can draw immediately.
- <span aria-hidden="true">🌄</span> **[Image sources](https://docs.pax.dev/0.39.4/text-fonts-images.html#image-sources)** · Pass an asset path directly to `source` or bind a string property to change the image.

### Masks and opacity

- <span aria-hidden="true">✂️</span> **[Geometric masks](https://docs.pax.dev/0.39.4/compositing-effects.html#shape-content-with-a-mask)** · Clip native controls and drawings together with a path or the combined geometry of a subtree.
- <span aria-hidden="true">🪶</span> **[Painted masks](https://docs.pax.dev/0.39.4/compositing-effects.html#painted-alpha-masks)** · Use `Mask alpha=true` to reveal canvas pixels through strokes, gradients or feathered edges. Hit testing stays unchanged.
- <span aria-hidden="true">🌓</span> **[Group opacity](https://docs.pax.dev/0.39.4/compositing-effects.html#opacity-through-a-subtree)** · Fade a composed group to 50% and overlapping opaque shapes stay at 50% across the overlap.

<div class="release-examples">
  <figure>
    <a class="release-demo" href="https://docs.pax.dev/0.39.4/compositing-effects.html#living-quilt"><img src="living-quilt.webp" loading="lazy" width="1520" height="704" alt="Two rings reveal the colored layer of a grayscale quilt under the Pax logo."></a>
    <figcaption><a href="https://docs.pax.dev/0.39.4/compositing-effects.html#living-quilt">Living Quilt</a> · Tap to send rings of color through the grayscale tiles. The lighting effect requires a GPU.</figcaption>
  </figure>
  <figure>
    <a class="release-demo" href="https://docs.pax.dev/0.39.4/compositing-effects.html#compositing-and-effects"><img src="neon-opacity.webp" loading="lazy" width="1674" height="1329" alt="A translucent console with a text field, menu and slider floats beside overlapping shapes and a star-shaped mask."></a>
    <figcaption><a href="https://docs.pax.dev/0.39.4/compositing-effects.html#compositing-and-effects">Neon Opacity</a> · Drag the BEAM slider to fade the controls and artwork together.</figcaption>
  </figure>
</div>

### Startup and frame updates

- <span aria-hidden="true">🚦</span> **[Staged startup](https://docs.pax.dev/0.39.4/how-pax-runs.html#resumable-startup-on-web)** · Web apps prioritize the first viewport and yield to the browser between batches of work.
- <span aria-hidden="true">⏱️</span> **[Loading screens](https://docs.pax.dev/0.39.4/components-composition.html#loading-screens)** · Experimental web loaders support progress, retry and a custom exit animation. Split builds need extra tooling and both Wasm modules.
- <span aria-hidden="true">🧱</span> **[Scroll tiles](https://docs.pax.dev/0.39.4/scrolling-viewports.html#large-collections-and-practical-checks)** · Prepare nearby tiles before they scroll into view. Fast scrolling can still outpace drawing.
- <span aria-hidden="true">♻️</span> **[Frame reuse](https://docs.pax.dev/0.39.4/how-pax-runs.html#from-a-property-change-to-the-screen)** · Reuse unchanged surfaces and geometry. Scrolling the document can also reuse hit regions.
- <span aria-hidden="true">🧮</span> **[Larger scenes](https://docs.pax.dev/0.39.4/how-pax-runs.html#viewports-and-large-collections)** · The GPU renderer can now handle more than 480 transforms. Culling offscreen drawings still leaves repeated components mounted.
- <span aria-hidden="true">🖱️</span> **[Input during rendering](https://docs.pax.dev/0.39.4/how-pax-runs.html#one-scene-multiple-surfaces)** · WebGPU publishes pixels, native control positions and hit regions together so a moving button accepts clicks where it appears.

<a id="tools-and-platforms"></a>

## Platform support <a href="#topics" aria-label="Back to changelog topics">↑ Topics</a> {#platform-support}

- <span aria-hidden="true">💻</span> **[Web builds](https://docs.pax.dev/0.39.4/targets-build-deploy.html#targets-and-workstations)** · Build on macOS, Linux or Windows. The published CLI includes its web interface, so starter projects build without Node.js.
- <span aria-hidden="true">🍎</span> **[Apple apps](https://docs.pax.dev/0.39.4/targets-build-deploy.html#build-for-apple-platforms)** · Build for macOS, iPhone and iPad with Xcode. Native apps use Metal alongside AppKit or UIKit controls.
- <span aria-hidden="true">📲</span> **[Device selection](https://docs.pax.dev/0.39.4/targets-build-deploy.html#ios-and-ipados-development)** · Choose a simulator or paired device for an iOS or iPadOS preview.
- <span aria-hidden="true">🪪</span> **[App identity](https://docs.pax.dev/0.39.4/targets-build-deploy.html#project-metadata)** · Set the app name, bundle identifier, icons, permissions and entitlements in Cargo metadata.

### Alpha targets

- <span aria-hidden="true">🪟</span> **[Windows](https://docs.pax.dev/0.39.4/targets-build-deploy.html#windows-and-linux-desktop-alpha)** · Build a native WinUI app on Windows with a DirectX 12 GPU.
- <span aria-hidden="true">🐧</span> **[Linux](https://docs.pax.dev/0.39.4/targets-build-deploy.html#desktop-prerequisites)** · Build on Linux with GTK 4 and Vulkan. Desktop controls and hardware support vary by platform.
- <span aria-hidden="true">🤖</span> **[Android](https://docs.pax.dev/0.39.4/targets-build-deploy.html#android-alpha)** · Build on macOS or Linux for ARM64 devices and emulators with Vulkan and Android 10 or newer.
- <span aria-hidden="true">🔤</span> **[Desktop fonts](https://docs.pax.dev/0.39.4/text-fonts-images.html#fonts-on-windows-and-linux)** · Resolve web fonts and licenses with `pax-cli fonts`. Keep the lockfile and font files together for offline builds.

## Templates and layout <a href="#topics" aria-label="Back to changelog topics">↑ Topics</a> {#templates-and-layout}

### Text and expressions

- <span aria-hidden="true">💬</span> **[Text bodies](https://docs.pax.dev/0.39.4/template-language.html#text-bodies)** · Write `<Button>Save</Button>` or put a single expression between the tags.
- <span aria-hidden="true">📝</span> **[Raw strings](https://docs.pax.dev/0.39.4/template-language.html#exact-text-with-raw-strings)** · Preserve whitespace, backslashes and literal markup in text or attributes.
- <span aria-hidden="true">🏷️</span> **[Component text](https://docs.pax.dev/0.39.4/components-composition.html#receiving-text-content)** · Mark a property with `#[pax(content)]` so your component can accept text between its tags.
- <span aria-hidden="true">🔀</span> **[Conditional values](https://docs.pax.dev/0.39.4/data-binding-expressions.html#choosing-values)** · Choose with `condition ? yes : no` or supply a fallback with `title ?? "Untitled"`.
- <span aria-hidden="true">🌿</span> **[Branches](https://docs.pax.dev/0.39.4/components-composition.html#conditional-content)** · Use `else if` and `else` to choose which elements appear in a template.
- <span aria-hidden="true">📍</span> **[Built-in globals](https://docs.pax.dev/0.39.4/data-binding-expressions.html#built-in-globals)** · Read the window size with `@viewport`, the platform with `@target` and the renderer with `@gpu` or `@cpu`.

### Component defaults

- <span aria-hidden="true">🎚️</span> **[Property defaults](https://docs.pax.dev/0.39.4/state-properties.html#initial-values)** · Set literals or formulas in `@defaults`. Here, passing `density=4` sets `amplitude` to 2.

<pre class="z-code"><code data-lang="pax">@defaults {
    density: 1
    amplitude: {density * 0.5}
}</code></pre>

- <span aria-hidden="true">🧩</span> **[Field defaults](https://docs.pax.dev/0.39.4/primitives.html#field-defaults)** · Primitives and SVG-backed components can declare the same defaults on Rust fields with `#[pax_default(...)]`.
- <span aria-hidden="true">🗂️</span> **[Slots](https://docs.pax.dev/0.39.4/components-composition.html#slots)** · Project the first child with `slot(0)`, then place all remaining children in order with `slot()`.

<div class="release-examples">
  <figure>
    <video class="release-demo" controls playsinline preload="none" loading="lazy" width="760" height="500" poster="circuit-board.jpg" src="circuit-board.mp4" aria-label="A green circuit board flips from labeled components and animated traces to solder joints and a Greek inscription, then back.">
      <a href="circuit-board.mp4">Watch Circuit Board</a>
    </video>
    <figcaption><a href="https://docs.pax.dev/0.39.4/2d-and-3d.html#turn-a-circuit-board-over">Circuit Board</a> · Each chip represents part of the board’s own template. Flip it to see the solder joints.</figcaption>
  </figure>
</div>

### Styles and themes

- <span aria-hidden="true">🎭</span> **[Reactive classes](https://docs.pax.dev/0.39.4/template-language.html#multiple-and-reactive-classes)** · Bind a class to a string or an ordered list of names.
- <span aria-hidden="true">🖌️</span> **[Shared styles](https://docs.pax.dev/0.39.4/template-language.html#imported-settings)** · Use `ImportSettings` to share rules across components. Changes to the provider update its consumers.
- <span aria-hidden="true">🪜</span> **[Layered settings](https://docs.pax.dev/0.39.4/data-binding-expressions.html#base)** · Build on an earlier setting with `@base`, for example `width={@base + 24px}`.
- <span aria-hidden="true">📲</span> **[Responsive layouts](https://docs.pax.dev/0.39.4/template-language.html#conditional-settings)** · Branch inside `@settings` to rearrange existing controls when the window size or orientation changes.

### Sizing and placement

- <span aria-hidden="true">📏</span> **[Autosizing](https://docs.pax.dev/0.39.4/layout-responsiveness.html#autosize)** · Group, Frame, Stacker and Scroller can fit their children independently on each axis, including padding.
- <span aria-hidden="true">🎈</span> **[Floating content](https://docs.pax.dev/0.39.4/layout-responsiveness.html#layout-role)** · Keep a badge or floating panel out of its parent’s measurements with `LayoutRole::Breakout`.
- <span aria-hidden="true">📌</span> **[Axis shorthands](https://docs.pax.dev/0.39.4/layout-responsiveness.html#multi-axis-common-properties)** · Set both axes together with `position`, `anchor`, `scale` or `skew`. Position also accepts a third value for depth.
- <span aria-hidden="true">🔲</span> **[Rounded corners](https://docs.pax.dev/0.39.4/drawing-styling.html#corner-radii)** · Give a rectangle one radius or specify up to four values clockwise from the top left.

<a id="motion-and-3d"></a>

## Animation <a href="#topics" aria-label="Back to changelog topics">↑ Topics</a> {#animation}

- <span aria-hidden="true">⏱️</span> **[Declarative Timelines](https://docs.pax.dev/0.39.4/animation-motion.html#timelines)** · Put keyframes on a property or coordinate several elements by ID or class on a named timeline.
- <span aria-hidden="true">⏳</span> **[Timing](https://docs.pax.dev/0.39.4/animation-motion.html#markers-duration-and-loops)** · Set durations in seconds, milliseconds or frames. Mix percentage and time markers within a sequence.
- <span aria-hidden="true">🎛️</span> **[Shared playheads](https://docs.pax.dev/0.39.4/animation-motion.html#share-a-playhead)** · Bind one playhead to a slider to scrub several tracks together.
- <span aria-hidden="true">🌗</span> **[Theme transitions](https://docs.pax.dev/0.39.4/animation-motion.html#automatic-settings-transitions)** · Ease between themes with `ImportSettings`. Switch again mid-transition and the next change starts from the current appearance.

<div class="release-examples">
  <figure>
    <video class="release-demo" controls playsinline preload="none" loading="lazy" width="980" height="860" poster="marionette.jpg" src="marionette.mp4" aria-label="A puppet waves as the slider moves right. With Court Bow selected, it bows as the slider moves back.">
      <a href="marionette.mp4">Watch Marionette Studio</a>
    </video>
    <figcaption><a href="https://docs.pax.dev/0.39.4/animation-motion.html#share-a-playhead">Marionette Studio</a> · One slider moves the puppet’s head, torso and limbs together.</figcaption>
  </figure>
</div>

### Changing lists

- <span aria-hidden="true">🔑</span> **[Stable keys](https://docs.pax.dev/0.39.4/components-composition.html#keyed-lists)** · Key a loop so each item keeps its state when the list changes order.
- <span aria-hidden="true">🚪</span> **[Entrances and exits](https://docs.pax.dev/0.39.4/animation-motion.html#enter-and-exit-transitions)** · Attach `@in` and `@out` timelines to elements or components. A departing item can finish its exit.
- <span aria-hidden="true">↩️</span> **[Interrupted transitions](https://docs.pax.dev/0.39.4/animation-motion.html#retention-and-interrupted-motion)** · Bring an item back during its exit and it can reverse from its current pose.
- <span aria-hidden="true">↕️</span> **[Animated layout](https://docs.pax.dev/0.39.4/animation-motion.html#container-owned-motion)** · Stacker can close a gap while the old item fades or reserve its space until the exit finishes.

<div class="release-examples">
  <figure>
    <video class="release-demo" controls playsinline preload="none" loading="lazy" width="760" height="570" poster="transition-grid.jpg" src="transition-grid.mp4" aria-label="Five tiles reverse order. Tile 7 fades out, Tile 8 enters and Tile 6 keeps its count through both reversals.">
      <a href="transition-grid.mp4">Watch Transition Grid</a>
    </video>
    <figcaption><a href="https://docs.pax.dev/0.39.4/animation-motion.html#try-it-transition-grid">Transition Grid</a> · Watch Tile 6 keep its four taps as the list reverses.</figcaption>
  </figure>
</div>

## Scrolling and overlays <a href="#topics" aria-label="Back to changelog topics">↑ Topics</a> {#scrolling-and-overlays}

- <span aria-hidden="true">↔️</span> **[Nested scrollers](https://docs.pax.dev/0.39.4/scrolling-viewports.html#read-and-set-the-scroll-position)** · Scroll on either axis. Bind the offsets to read the position or change it from Rust.
- <span aria-hidden="true">🧲</span> **[Snapping](https://docs.pax.dev/0.39.4/scrolling-viewports.html#horizontal-regions-and-snapping)** · Set horizontal or vertical stopping points on web, Apple, Windows and Linux. Linux snaps after momentum settles.
- <span aria-hidden="true">🌐</span> **[Document scrolling](https://docs.pax.dev/0.39.4/scrolling-viewports.html#document-scrolling-on-the-web)** · Eligible full-window vertical scrollers use the browser’s own scrollbar. Nested panels keep their own offsets.
- <span aria-hidden="true">🎞️</span> **[Scroll-driven motion](https://docs.pax.dev/0.39.4/scrolling-viewports.html#scroll-driven-motion)** · Bind a timeline to scroll position. Scrolling back rewinds the sequence.

### Visibility and overlays

- <span aria-hidden="true">🔭</span> **[Viewport proximity](https://docs.pax.dev/0.39.4/scrolling-viewports.html#observe-viewport-proximity)** · Fetch a photo as its card approaches, animate it into view and release resources when it leaves.
- <span aria-hidden="true">📍</span> **[Fixed overlays](https://docs.pax.dev/0.39.4/compositing-effects.html#fixed-overlays)** · Pin a toolbar above scrolling content, outside its ancestors’ clipping and transforms.
- <span aria-hidden="true">🚚</span> **[Moving live controls](https://docs.pax.dev/0.39.4/event-handling-rust.html#find-and-move-existing-nodes)** · Move a mounted node into an overlay and back without losing its state.

<div class="release-examples">
  <figure>
    <video class="release-demo" controls playsinline preload="none" loading="lazy" width="768" height="640" poster="overlay-transfer.jpg" src="overlay-transfer.mp4" aria-label="The Pax logo and text field move into the navigation bar. The note changes to “Still here!” and the counter rises from two to four. Both changes survive the return trip.">
      <a href="overlay-transfer.mp4">Watch Overlay Transfer</a>
    </video>
    <figcaption><a href="https://docs.pax.dev/0.39.4/event-handling-rust.html#find-and-move-existing-nodes">Overlay Transfer</a> · Edit the note in the fixed header. Scroll back up and the edit comes with it.</figcaption>
  </figure>
</div>

## 3D <a href="#topics" aria-label="Back to changelog topics">↑ Topics</a> {#3d}

- <span aria-hidden="true">🧭</span> **[Spatial transforms](https://docs.pax.dev/0.39.4/2d-and-3d.html#add-depth-to-a-flat-interface)** · Enable `3d` to tilt a group with `rotate_x` or `rotate_y` and place it in depth with `z`.
- <span aria-hidden="true">🎲</span> **[Live faces](https://docs.pax.dev/0.39.4/2d-and-3d.html#3d-primitives)** · Put interactive components on a Cuboid. Its controls turn with the face they occupy.
- <span aria-hidden="true">🪐</span> **[Curved solids](https://docs.pax.dev/0.39.4/2d-and-3d.html#opaque-curved-solids)** · Use Ellipsoid for spheres and stretched solids. The GPU uses their shape for depth and input.
- <span aria-hidden="true">🍪</span> **[Extrusion](https://docs.pax.dev/0.39.4/2d-and-3d.html#extruder)** · Give a filled shape depth with Extruder. Holes stay open so you can tap controls behind them.

<div class="release-examples">
  <figure>
    <video class="release-demo" controls playsinline preload="none" loading="lazy" width="760" height="456" poster="increment-cube.jpg" src="increment-cube.mp4" aria-label="A brushed steel counter rolls to one, then spins through four more taps and settles on five.">
      <a href="increment-cube.mp4">Watch Increment Cube</a>
    </video>
    <figcaption><a href="https://docs.pax.dev/0.39.4/animation-motion.html#wind-up-a-roll">Increment Cube</a> · Tap once to roll to one, then four more times to land on five.</figcaption>
  </figure>
  <figure>
    <video class="release-demo" controls playsinline preload="none" loading="lazy" width="912" height="684" poster="extruded-logo.jpg" src="extruded-logo.mp4" aria-label="The logo and button counters each increase once before the sign turns to show the depth of the X cutout.">
      <a href="extruded-logo.mp4">Watch Extruded Logo</a>
    </video>
    <figcaption><a href="https://docs.pax.dev/0.39.4/2d-and-3d.html#extruding-a-logo-or-cutout">Extruded Logo</a> · Tap through the X to reach the button behind the logo.</figcaption>
  </figure>
</div>

### Cameras and depth

- <span aria-hidden="true">📦</span> **[GLB meshes](https://docs.pax.dev/0.39.4/2d-and-3d.html#loading-a-glb-mesh)** · Load a packaged, static, opaque triangle mesh with `Mesh3D` on web and macOS GPUs.
- <span aria-hidden="true">🎥</span> **[Scene cameras](https://docs.pax.dev/0.39.4/2d-and-3d.html#controlling-the-root-camera)** · Pan and zoom the scene with a root `@camera`. Orthographic projection is the default.
- <span aria-hidden="true">🔭</span> **[Perspective](https://docs.pax.dev/0.39.4/2d-and-3d.html#experimental-perspective)** · Available on GPU-backed web, macOS and iOS. On web, content can disappear, clip unexpectedly or miss scroll triggers.
- <span aria-hidden="true">🧱</span> **[Depth limits](https://docs.pax.dev/0.39.4/2d-and-3d.html#platform-and-renderer-limits)** · GPU depth works within a canvas layer. CPU rendering omits Ellipsoid and Extruder and draws flat surfaces in document order.

## Rust apps and state <a href="#topics" aria-label="Back to changelog topics">↑ Topics</a> {#rust-apps-and-state}

- <span aria-hidden="true">🚀</span> **[App entry points](https://docs.pax.dev/0.39.4/components-composition.html#declare-a-runnable-ui)** · Choose your root component and an optional initializer with `pax_kit::runnable!`. Keep configuration and clients in Rust.
- <span aria-hidden="true">🪟</span> **[Embedded apps](https://docs.pax.dev/0.39.4/targets-build-deploy.html#mount-in-an-existing-application)** · Mount Pax inside a browser element, an AppKit view or a UIKit view.
- <span aria-hidden="true">⏸️</span> **[Pausing a web app](https://docs.pax.dev/0.39.4/targets-build-deploy.html#suspend-an-embedded-web-app)** · Suspend a hidden embedded app, then resume the same instance when it returns to view.

### Shared state

- <span aria-hidden="true">🌳</span> **[Scoped stores](https://docs.pax.dev/0.39.4/components-composition.html#provide-and-borrow-a-store)** · Share typed state with descendants. Two copies of a panel can each own an independent store of the same type.
- <span aria-hidden="true">🧵</span> **[Shared properties](https://docs.pax.dev/0.39.4/state-properties.html#shared-state-and-local-views)** · Publish values from native worker threads with `Property`. Keep UI-thread computations in `LocalProperty`.
- <span aria-hidden="true">🛑</span> **[Propagation cutoffs](https://docs.pax.dev/0.39.4/state-properties.html#propagation-cutoffs)** · Skip downstream updates when a computed result stays within a tolerance you define.

### Handlers and async work

- <span aria-hidden="true">🪝</span> **[Lifecycle hooks](https://docs.pax.dev/0.39.4/event-handling-rust.html#component-lifecycle)** · Pax binds methods such as `on_mount` automatically. Explicit bindings take precedence.
- <span aria-hidden="true">🛠️</span> **[Rust helpers](https://docs.pax.dev/0.39.4/data-binding-expressions.html#a-small-rust-helper)** · Expose public Rust functions to template expressions with `#[helpers]` and `#[has_helpers]`.
- <span aria-hidden="true">🧶</span> **[Async tasks](https://docs.pax.dev/0.39.4/application-lifecycle-async.html#asynchronous-work)** · Tie native Tokio tasks or browser futures to an app or mounted node with `pax-tokio` and `pax-web-async`.
- <span aria-hidden="true">🔄</span> **[Replaceable requests](https://docs.pax.dev/0.39.4/application-lifecycle-async.html#load-retry-replace-and-cancel-a-request)** · Start a new search and cancel the previous request so a late response can’t overwrite newer results.

## Input and controls <a href="#topics" aria-label="Back to changelog topics">↑ Topics</a> {#input-and-controls}

- <span aria-hidden="true">👆</span> **[Click or tap](https://docs.pax.dev/0.39.4/event-handling-rust.html#buttons-and-custom-activation)** · On custom controls, either `@click` or `@tap` alone handles mouse and touch. Bind both to distinguish them.
- <span aria-hidden="true">🎯</span> **[Outside clicks](https://docs.pax.dev/0.39.4/event-handling-rust.html#dismiss-a-panel-with-an-outside-click)** · Dismiss a menu with `@click_outside` while the control you tapped still receives its click.
- <span aria-hidden="true">📨</span> **[Form submission](https://docs.pax.dev/0.39.4/event-handling-rust.html#submit-an-action)** · Share one `@submit` handler between a button and single-line Return on web and Apple. Use explicit submission on Windows, Linux and Android.
- <span aria-hidden="true">📋</span> **[Clipboard](https://docs.pax.dev/0.39.4/event-handling-rust.html#copy-text-to-the-clipboard)** · Copy plain text from a user gesture on a secure web origin. The callback reports whether the write succeeded.

### Pickers and device input

- <span aria-hidden="true">🎨</span> **[Color controls](https://docs.pax.dev/0.39.4/user-interface-controls.html#picking-a-color)** · Bind a color to a full `ColorPicker` or a compact `ColorPickerSwatch`.
- <span aria-hidden="true">📷</span> **[Photo selection](https://docs.pax.dev/0.39.4/user-interface-controls.html#photopicker)** · Open the system picker on web and Apple devices. Web can return image bytes. Apple returns metadata and handles.
- <span aria-hidden="true">🫧</span> **[Liquid Glass](https://docs.pax.dev/0.39.4/compositing-effects.html#apple-liquid-glass)** · Apply Apple’s glass treatment to supported native controls on compatible OS versions.
- <span aria-hidden="true">📱</span> **[Safe areas](https://docs.pax.dev/0.39.4/layout-responsiveness.html#opt-into-native-safe-area-spacing)** · Reserve room for system bars and cutouts with `DynamicIslandSpacer` on iOS, iPadOS and Android.
- <span aria-hidden="true">🧭</span> **[Motion sensors](https://docs.pax.dev/0.39.4/data-binding-expressions.html#built-in-globals)** · Read orientation and acceleration with `@gyro` and `@accel`. Mobile WebKit requires a permission request from a user gesture.

<div class="release-examples">
  <figure>
    <video class="release-demo" controls playsinline preload="none" loading="lazy" width="656" height="492" poster="color-picker.jpg" src="color-picker.mp4" aria-label="The background changes from pink through blue to mint as the hue slider and palette marker move. The RGBA fields update with each change.">
      <a href="color-picker.mp4">Watch Color Picker</a>
    </video>
    <figcaption><a href="https://docs.pax.dev/0.39.4/user-interface-controls.html#picking-a-color">Color Picker</a> · The background and RGBA fields follow the selected color as you drag.</figcaption>
  </figure>
  <figure>
    <a class="release-demo" href="https://docs.pax.dev/0.39.4/event-handling-rust.html#events-and-rust"><img src="space-game.webp" loading="lazy" width="1200" height="900" alt="A spaceship breaks an asteroid into four pieces and the score reaches one."></a>
    <figcaption><a href="https://docs.pax.dev/0.39.4/event-handling-rust.html#events-and-rust">Space Game</a> · Use the keyboard or touch to steer and fire at asteroids.</figcaption>
  </figure>
</div>

<a id="apps-and-navigation"></a>

## Routes and web publishing <a href="#topics" aria-label="Back to changelog topics">↑ Topics</a> {#routes-and-web-publishing}

- <span aria-hidden="true">🗺️</span> **[Route matching](https://docs.pax.dev/0.39.4/routing.html#matching-paths)** · Match literal paths, capture parameters like `:team_id` and provide catch-all or default screens.
- <span aria-hidden="true">🪆</span> **[Nested routers](https://docs.pax.dev/0.39.4/routing.html#nested-routers)** · Keep a team workspace mounted while a child router switches between its members and settings.
- <span aria-hidden="true">🔗</span> **[Navigation history](https://docs.pax.dev/0.39.4/routing.html#routes-and-history)** · Web routes follow the browser URL and Back button. Native apps track the current location in memory.
- <span aria-hidden="true">🗃️</span> **[Cards and modals](https://docs.pax.dev/0.39.4/routing.html#route-branch-kinds)** · Open a `RouteCard` or `RouteModal` over the previous screen and keep that screen mounted underneath.
- <span aria-hidden="true">🧊</span> **[Cuboid routes](https://docs.pax.dev/0.39.4/routing.html#cuboid-route-transitions)** · Turn between live screens with `RouteCuboid`. Requires GPU rendering, the `3d` feature and the default orthographic camera.

<div class="release-examples">
  <figure>
    <video class="release-demo" controls playsinline preload="none" loading="lazy" width="912" height="684" poster="cuboid-router.jpg" src="cuboid-router.mp4" aria-label="Three screens turn left, up and right in sequence. Each screen carries its own text field, slider and interactive cube.">
      <a href="cuboid-router.mp4">Watch Cuboid Router</a>
    </video>
    <figcaption><a href="https://docs.pax.dev/0.39.4/routing.html#cuboid-route-transitions">Cuboid Router</a> · Each quarter turn brings a new route and its controls into view.</figcaption>
  </figure>
  <figure>
    <a class="release-demo" href="https://docs.pax.dev/0.39.4/routing.html#example"><img src="router-playground.webp" loading="lazy" width="1532" height="1152" alt="The team inspector shows the design team’s route parameters above Ada’s member details."></a>
    <figcaption><a href="https://docs.pax.dev/0.39.4/routing.html#example">Router Playground</a> · The team route reads “design” and passes “members/ada” to the next router.</figcaption>
  </figure>
</div>

### Web pages and media

- <span aria-hidden="true">🌍</span> **[Link previews](https://docs.pax.dev/0.39.4/routing.html#web-route-metadata)** · Give each declared page a title, description, canonical URL and social preview. Navigation updates the document head.
- <span aria-hidden="true">📖</span> **[Reader HTML](https://docs.pax.dev/0.39.4/accessibility.html#reading-static-web-content)** · Expose known headings, text and links before the app starts. Dynamic content still requires the running app.
- <span aria-hidden="true">📄</span> **[Markdown pages](https://docs.pax.dev/0.39.4/routing.html#standalone-markdown-pages)** · Publish a Markdown route as standalone HTML that opens without downloading the app’s WebAssembly.
- <span aria-hidden="true">🗂️</span> **[Server-owned paths](https://docs.pax.dev/0.39.4/routing.html#server-owned-web-paths)** · Reserve paths like `/blog` for your server with `server_owned_prefixes`. The browser keeps the query and fragment.
- <span aria-hidden="true">📁</span> **[Public files](https://docs.pax.dev/0.39.4/targets-build-deploy.html#web-public-files)** · Copy files from `public/` into the web build at their original paths.
- <span aria-hidden="true">🎬</span> **[Browser video](https://docs.pax.dev/0.39.4/text-fonts-images.html#embed-video-on-the-web)** · Place `NativeVideo` inside a Pax layout. Bind its time in seconds to scrub with a slider or scroll position.

## Developer tools <a href="#topics" aria-label="Back to changelog topics">↑ Topics</a> {#developer-tools}

- <span aria-hidden="true">🌱</span> **[Starter projects](https://docs.pax.dev/0.39.4/developer-workflow.html#create-from-a-bundled-example)** · `pax-cli create` starts with an animated Pax logo. Choose Living Quilt, Ink & Light or Increment for a different starting point.
- <span aria-hidden="true">📚</span> **[Offline docs](https://docs.pax.dev/0.39.4/developer-workflow.html#read-docs-and-example-source-locally)** · Search guides, API references and example source with `pax-cli docs`.
- <span aria-hidden="true">🗺️</span> **[Interactive examples](https://docs.pax.dev/0.39.4/how-pax-runs.html#architecture-schematic)** · Explore a running example next to its source. The architecture diagram links compiler and runtime components to their guides.

<div class="release-examples">
  <figure>
    <a class="release-demo" href="https://docs.pax.dev/0.39.4/how-pax-runs.html#architecture-schematic"><img src="architecture-diagram.webp" loading="lazy" width="1920" height="1384" alt="The Pax and Rust inspector links the compiler’s inputs to guides on templates and project setup."></a>
    <figcaption><a href="https://docs.pax.dev/0.39.4/how-pax-runs.html#architecture-schematic">Architecture schematic</a> · Select a component to trace its connections and open the relevant guides.</figcaption>
  </figure>
</div>

### The edit loop

- <span aria-hidden="true">🖥️</span> **[Managed previews](https://docs.pax.dev/0.39.4/developer-workflow.html#optimized-development-previews)** · Pax Process Host manages a server per project. Start with `pax-cli run --bg`, stop with `pax-cli stop` or run directly with `--fg`.
- <span aria-hidden="true">⚡</span> **[Template reload](https://docs.pax.dev/0.39.4/developer-workflow.html#hot-reloading)** · Save a compatible `.pax` edit to update a running debug app on any target. Matched scrollers can keep their offsets.
- <span aria-hidden="true">🔨</span> **[Rust rebuilds](https://docs.pax.dev/0.39.4/developer-workflow.html#target-support-and-restart-boundaries)** · Managed web previews keep the last successful build available while Rust recompiles. Connected tabs refresh when the build succeeds.

### Inspect and debug

- <span aria-hidden="true">🔍</span> **[Live inspection](https://docs.pax.dev/0.39.4/developer-workflow.html#which-targets-expose-the-tools)** · Query the tree, find elements and test hit targets on web, macOS, Android and managed Windows and Linux previews.
- <span aria-hidden="true">📸</span> **[Frame capture](https://docs.pax.dev/0.39.4/developer-workflow.html#capture-a-frame-or-a-sequence)** · Save a screenshot or sequence with `pax-cli dev look` on web, macOS or Android debug builds.
- <span aria-hidden="true">✏️</span> **[Source edits](https://docs.pax.dev/0.39.4/developer-workflow.html#source-edits-through-developer-tools)** · Use `pax-cli dev touch` to replace a template node or a component’s source on disk.
- <span aria-hidden="true">📊</span> **[Web profiler](https://docs.pax.dev/0.39.4/developer-workflow.html#profile-a-web-scene)** · Trace a tile from the first request through drawing to display. Inspect CPU work in debug or release builds.

### Builds and CLI settings

- <span aria-hidden="true">🧹</span> **[Formatting](https://docs.pax.dev/0.39.4/developer-workflow.html#format-pax-source)** · Format standalone templates and templates embedded in Rust. Run `pax-cli fmt --check` in CI.
- <span aria-hidden="true">⚙️</span> **[Compilation](https://docs.pax.dev/0.39.4/how-pax-runs.html#compiler-runtime-and-chassis)** · Pax analyzes Rust source directly, removing the separate parser executable.
- <span aria-hidden="true">📦</span> **[Release builds](https://docs.pax.dev/0.39.4/how-pax-runs.html#debug-and-release)** · Pax bakes the declarative program into the application and disables hot reload.
- <span aria-hidden="true">🗜️</span> **[Web build profiles](https://docs.pax.dev/0.39.4/developer-workflow.html#web-build-profiles)** · CLI web builds enable WebAssembly SIMD by default. Use `--profiling` to retain names for size analysis.
- <span aria-hidden="true">🔐</span> **[CLI telemetry](https://docs.pax.dev/0.39.4/getting-started.html#install-the-pax-cli)** · The first public command shows a notice without sending data. Later commands report usage by default. Opt out with `pax-cli telemetry off`.

<a id="rendering-and-fixes"></a>

## Fixes <a href="#topics" aria-label="Back to changelog topics">↑ Topics</a> {#fixes}

### Expressions and input

- <span aria-hidden="true">🧮</span> **[Formula evaluation](https://docs.pax.dev/0.39.4/data-binding-expressions.html#operators)** · Boolean operators now short-circuit. Mixed arithmetic, comparison and boolean expressions follow corrected precedence rules.
- <span aria-hidden="true">🔢</span> **[Reactive indexing](https://docs.pax.dev/0.39.4/data-binding-expressions.html#structured-values)** · Changing just the index now updates `items[index]`, including nested lookups.
- <span aria-hidden="true">📝</span> **[Web text editing](https://docs.pax.dev/0.39.4/user-interface-controls.html#bindings-and-events)** · A delayed Textbox update no longer overwrites an edit in progress.
- <span aria-hidden="true">⌨️</span> **[Apple keyboards](https://docs.pax.dev/0.39.4/event-handling-rust.html#keyboard-delivery)** · Fixed keyboard event routing between focused native controls and Pax on macOS and iOS.
- <span aria-hidden="true">🖐️</span> **[Touch cancellation](https://docs.pax.dev/0.39.4/event-handling-rust.html#touches-inside-a-scroller)** · Starting a scroll cancels the pending tap so lifting your finger doesn’t activate the row.

### Drawing and navigation

- <span aria-hidden="true">🧵</span> **[Tile boundaries](https://docs.pax.dev/0.39.4/scrolling-viewports.html#rendering-density)** · Fixed seams between adjacent tiles and artwork that could disappear after a quick scroll reversal in Firefox.
- <span aria-hidden="true">🖼️</span> **[Image updates](https://docs.pax.dev/0.39.4/text-fonts-images.html#image-sources)** · Fixed flashes of stale artwork when a bound image changed.
- <span aria-hidden="true">🎭</span> **[Masks and opacity](https://docs.pax.dev/0.39.4/compositing-effects.html#painted-alpha-masks)** · Fixed mask flicker and corrected mask orientation and partial opacity on iOS.
- <span aria-hidden="true">📜</span> **[Nested scrolling](https://docs.pax.dev/0.39.4/scrolling-viewports.html#nested-viewports-and-native-content)** · Fixed black backgrounds in nested scrollers and misplaced touch targets inside scrolled content on iOS.
- <span aria-hidden="true">🗃️</span> **[Route changes](https://docs.pax.dev/0.39.4/compositing-effects.html#scroller-islands-and-modal-underlays)** · Fixed stalls during rapid route changes and drawing errors behind modal screens.

### Runtime and tools

- <span aria-hidden="true">🧠</span> **[Memory use](https://docs.pax.dev/0.39.4/how-pax-runs.html#one-scene-multiple-surfaces)** · Fixed a leak when decoding FlexBuffers messages and skipped GPU draws with empty buffers.
- <span aria-hidden="true">🧰</span> **[Session selection](https://docs.pax.dev/0.39.4/developer-workflow.html#choose-the-intended-session)** · Developer tools now honor the project you select when several sessions are running.
- <span aria-hidden="true">📖</span> **[Starter docs](https://docs.pax.dev/0.39.4/developer-workflow.html#read-docs-and-example-source-locally)** · Corrected chapter commands in generated project instructions.
- <span aria-hidden="true">🔗</span> **[Embedded examples](https://docs.pax.dev/0.39.4/targets-build-deploy.html#embedded-examples)** · Example scripts now resolve relative to the example inside versioned docs. Increment Cube also loads its bundled font from the correct path.
