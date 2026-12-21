# Pax 0.40.0 (Preview)

*Changes since Pax 0.38.3 (October 2024), including the 0.39.x releases through 0.39.4.*

[Drawing](#drawing-and-effects) · [Rendering](#rendering-and-compositing) · [Platforms](#platform-support) · [Templates](#templates-and-layout) · [Animation](#animation) · [Scrolling](#scrolling-and-overlays) · [3D](#3d) · [Rust apps](#rust-apps-and-state) · [Controls](#input-and-controls) · [Routing](#routes-and-web-publishing) · [Tools](#developer-tools) · [Fixes](#fixes)

## Drawing and effects

[![The LED Oscilloscope spells 0.40 over cyan, magenta and yellow waves.](pax-website-blog/content/pax-0-40-0/led-oscilloscope.webp)](https://docs.pax.dev/0.39.4/drawing-styling.html#a-discrete-display-inside-a-scene)

[LED Oscilloscope](https://docs.pax.dev/0.39.4/drawing-styling.html#a-discrete-display-inside-a-scene) · Type a message or draw one by hand. A GPU shader makes the bulbs glow.

- 🎨 **[Layered paints](https://docs.pax.dev/0.39.4/drawing-styling.html#paint-layers)** · Stack fills and strokes on one shape. Each layer has its own paint, opacity and material.
- 🌈 **[Gradients](https://docs.pax.dev/0.39.4/drawing-styling.html#gradients)** · Use `@gradient` for linear or radial color blends on fills and outlines.
- 🕸️ **[Mesh gradients](https://docs.pax.dev/0.39.4/drawing-styling.html#mesh-gradients)** · Animate individual colors and their positions on a grid. The CPU renderer uses a single average color.
- 🖋️ **[Stroke reveals](https://docs.pax.dev/0.39.4/drawing-styling.html#reveal-a-stroke)** · Animate `draw_start` and `draw_end` to trace an outline or send a highlight along it.
- ✍️ **[Handwriter](https://docs.pax.dev/0.39.4/api/pax-std/drawing/handwriter.html#handwriter)** · Turn text into single-stroke paths, then animate the lettering with the same draw range.
- 📐 **[SVG paths](https://docs.pax.dev/0.39.4/drawing-styling.html#bring-in-an-svg)** · Import supported SVG paths as editable Pax geometry.

[![A gradient writes out “creative” as a curved stroke grows below it in the same colors.](pax-website-blog/content/pax-0-40-0/mesh-gradients.jpg)](pax-website-blog/content/pax-0-40-0/mesh-gradients.mp4)

[Handwriter](https://docs.pax.dev/0.39.4/drawing-styling.html#mesh-gradients) · The lettering and the curve below share a shifting gradient.

[![A point light casts a bright spot on copper Cindral and a softer sheen on gold Aurevene.](pax-website-blog/content/pax-0-40-0/materials.webp)](https://docs.pax.dev/0.39.4/compositing-effects.html#lighting-and-other-effects)

[Materials](https://docs.pax.dev/0.39.4/compositing-effects.html#lighting-and-other-effects) · Scroll to move the light across two different finishes.

### Light and materials

- 💡 **[Surface lighting](https://docs.pax.dev/0.39.4/drawing-styling.html#lighting-and-materials)** · Point and strip lights bring out highlights on GPU-rendered shapes. Fills and strokes start unlit.
- 🔦 **[Local lights](https://docs.pax.dev/0.39.4/drawing-styling.html#light-scope-and-renderer-support)** · Keep direct light inside a `LightFrame`. Each canvas layer supports up to eight direct lights across its frames.

### Shaders

- ✨ **[GPU effects](https://docs.pax.dev/0.39.4/shaders-gpu-effects.html#enable-shader-containers)** · Enable `shaders` to filter drawings and images. Native text and controls stay outside the effect.
- 🪄 **[Built-in filters](https://docs.pax.dev/0.39.4/shaders-gpu-effects.html#built-in-effects)** · Animate blur, glow, brushed steel and impressionist brushwork with bindings or timelines.
- 💻 **[Custom shaders](https://docs.pax.dev/0.39.4/shaders-gpu-effects.html#writing-a-custom-shader)** · Write a WGSL filter and expose its parameters as ordinary Pax properties.

[![Teal, violet and red washes spread across the paper as “Meet your Creative Toolkit” appears in white script.](pax-website-blog/content/pax-0-40-0/watercolor.jpg)](pax-website-blog/content/pax-0-40-0/watercolor.mp4)

[Watercolor](https://docs.pax.dev/0.39.4/shaders-gpu-effects.html#writing-a-custom-shader) · A custom shader lifts pigment along each stroke, revealing the paper underneath.

## Rendering and compositing

- 🖥️ **[Web renderers](https://docs.pax.dev/0.39.4/how-pax-runs.html#rendering-backends)** · Web apps try WebGPU at startup and fall back to Vello CPU if GPU setup or canvas presentation fails.
- 🔋 **[Software rendering](https://docs.pax.dev/0.39.4/compositing-effects.html#cpu-effect-fallbacks)** · Vello draws layered paints, radial gradients and soft masks. It skips shader filters and treats materials as unlit.
- 🧰 **[Renderer selection](https://docs.pax.dev/0.39.4/how-pax-runs.html#rendering-backends)** · Compare a scene with `?pax_renderer=gpu` and `?pax_renderer=cpu`. Use `@gpu` and `@cpu` to supply alternatives.

### Text and images

- 🔤 **[Font families](https://docs.pax.dev/0.39.4/text-fonts-images.html#font-values)** · Name a local font with a string or specify its family, style and weight together.
- 🅰️ **[Web text](https://docs.pax.dev/0.39.4/text-fonts-images.html#first-presentation-on-web)** · Text waits for its font and first measurements before appearing. Other content can draw immediately.
- 🌄 **[Image sources](https://docs.pax.dev/0.39.4/text-fonts-images.html#image-sources)** · Pass an asset path directly to `source` or bind a string property to change the image.

### Masks and opacity

- ✂️ **[Geometric masks](https://docs.pax.dev/0.39.4/compositing-effects.html#shape-content-with-a-mask)** · Clip native controls and drawings together with a path or the combined geometry of a subtree.
- 🪶 **[Painted masks](https://docs.pax.dev/0.39.4/compositing-effects.html#painted-alpha-masks)** · Use `Mask alpha=true` to reveal canvas pixels through strokes, gradients or feathered edges. Hit testing stays unchanged.
- 🌓 **[Group opacity](https://docs.pax.dev/0.39.4/compositing-effects.html#opacity-through-a-subtree)** · Fade a composed group to 50% and overlapping opaque shapes stay at 50% across the overlap.

[![Two rings reveal the colored layer of a grayscale quilt under the Pax logo.](pax-website-blog/content/pax-0-40-0/living-quilt.webp)](https://docs.pax.dev/0.39.4/compositing-effects.html#living-quilt)

[Living Quilt](https://docs.pax.dev/0.39.4/compositing-effects.html#living-quilt) · Tap to send rings of color through the grayscale tiles. The lighting effect requires a GPU.

[![A translucent console with a text field, menu and slider floats beside overlapping shapes and a star-shaped mask.](pax-website-blog/content/pax-0-40-0/neon-opacity.webp)](https://docs.pax.dev/0.39.4/compositing-effects.html#compositing-and-effects)

[Neon Opacity](https://docs.pax.dev/0.39.4/compositing-effects.html#compositing-and-effects) · Drag the BEAM slider to fade the controls and artwork together.

### Startup and frame updates

- 🚦 **[Staged startup](https://docs.pax.dev/0.39.4/how-pax-runs.html#resumable-startup-on-web)** · Web apps prioritize the first viewport and yield to the browser between batches of work.
- ⏱️ **[Loading screens](https://docs.pax.dev/0.39.4/components-composition.html#loading-screens)** · Experimental web loaders support progress, retry and a custom exit animation. Split builds need extra tooling and both Wasm modules.
- 🧱 **[Scroll tiles](https://docs.pax.dev/0.39.4/scrolling-viewports.html#large-collections-and-practical-checks)** · Prepare nearby tiles before they scroll into view. Fast scrolling can still outpace drawing.
- ♻️ **[Frame reuse](https://docs.pax.dev/0.39.4/how-pax-runs.html#from-a-property-change-to-the-screen)** · Reuse unchanged surfaces and geometry. Scrolling the document can also reuse hit regions.
- 🧮 **[Larger scenes](https://docs.pax.dev/0.39.4/how-pax-runs.html#viewports-and-large-collections)** · The GPU renderer can now handle more than 480 transforms. Culling offscreen drawings still leaves repeated components mounted.
- 🖱️ **[Input during rendering](https://docs.pax.dev/0.39.4/how-pax-runs.html#one-scene-multiple-surfaces)** · WebGPU publishes pixels, native control positions and hit regions together so a moving button accepts clicks where it appears.

<a id="tools-and-platforms"></a>

## Platform support

- 💻 **[Web builds](https://docs.pax.dev/0.39.4/targets-build-deploy.html#targets-and-workstations)** · Build on macOS, Linux or Windows. The published CLI includes its web interface, so starter projects build without Node.js.
- 🍎 **[Apple apps](https://docs.pax.dev/0.39.4/targets-build-deploy.html#build-for-apple-platforms)** · Build for macOS, iPhone and iPad with Xcode. Native apps use Metal alongside AppKit or UIKit controls.
- 📲 **[Device selection](https://docs.pax.dev/0.39.4/targets-build-deploy.html#ios-and-ipados-development)** · Choose a simulator or paired device for an iOS or iPadOS preview.
- 🪪 **[App identity](https://docs.pax.dev/0.39.4/targets-build-deploy.html#project-metadata)** · Set the app name, bundle identifier, icons, permissions and entitlements in Cargo metadata.

### Alpha targets

- 🪟 **[Windows](https://docs.pax.dev/0.39.4/targets-build-deploy.html#windows-and-linux-desktop-alpha)** · Build a native WinUI app on Windows with a DirectX 12 GPU.
- 🐧 **[Linux](https://docs.pax.dev/0.39.4/targets-build-deploy.html#desktop-prerequisites)** · Build on Linux with GTK 4 and Vulkan. Desktop controls and hardware support vary by platform.
- 🤖 **[Android](https://docs.pax.dev/0.39.4/targets-build-deploy.html#android-alpha)** · Build on macOS or Linux for ARM64 devices and emulators with Vulkan and Android 10 or newer.
- 🔤 **[Desktop fonts](https://docs.pax.dev/0.39.4/text-fonts-images.html#fonts-on-windows-and-linux)** · Resolve web fonts and licenses with `pax-cli fonts`. Keep the lockfile and font files together for offline builds.

## Templates and layout

### Text and expressions

- 💬 **[Text bodies](https://docs.pax.dev/0.39.4/template-language.html#text-bodies)** · Write `<Button>Save</Button>` or put a single expression between the tags.
- 📝 **[Raw strings](https://docs.pax.dev/0.39.4/template-language.html#exact-text-with-raw-strings)** · Preserve whitespace, backslashes and literal markup in text or attributes.
- 🏷️ **[Component text](https://docs.pax.dev/0.39.4/components-composition.html#receiving-text-content)** · Mark a property with `#[pax(content)]` so your component can accept text between its tags.
- 🔀 **[Conditional values](https://docs.pax.dev/0.39.4/data-binding-expressions.html#choosing-values)** · Choose with `condition ? yes : no` or supply a fallback with `title ?? "Untitled"`.
- 🌿 **[Branches](https://docs.pax.dev/0.39.4/components-composition.html#conditional-content)** · Use `else if` and `else` to choose which elements appear in a template.
- 📍 **[Built-in globals](https://docs.pax.dev/0.39.4/data-binding-expressions.html#built-in-globals)** · Read the window size with `@viewport`, the platform with `@target` and the renderer with `@gpu` or `@cpu`.

### Component defaults

- 🎚️ **[Property defaults](https://docs.pax.dev/0.39.4/state-properties.html#initial-values)** · Set literals or formulas in `@defaults`. Here, passing `density=4` sets `amplitude` to 2.

```pax
@defaults {
    density: 1
    amplitude: {density * 0.5}
}
```

- 🧩 **[Field defaults](https://docs.pax.dev/0.39.4/primitives.html#field-defaults)** · Primitives and SVG-backed components can declare the same defaults on Rust fields with `#[pax_default(...)]`.
- 🗂️ **[Slots](https://docs.pax.dev/0.39.4/components-composition.html#slots)** · Project the first child with `slot(0)`, then place all remaining children in order with `slot()`.

[![A green circuit board flips from labeled components and animated traces to solder joints and a Greek inscription, then back.](pax-website-blog/content/pax-0-40-0/circuit-board.jpg)](pax-website-blog/content/pax-0-40-0/circuit-board.mp4)

[Circuit Board](https://docs.pax.dev/0.39.4/2d-and-3d.html#turn-a-circuit-board-over) · Each chip represents part of the board’s own template. Flip it to see the solder joints.

### Styles and themes

- 🎭 **[Reactive classes](https://docs.pax.dev/0.39.4/template-language.html#multiple-and-reactive-classes)** · Bind a class to a string or an ordered list of names.
- 🖌️ **[Shared styles](https://docs.pax.dev/0.39.4/template-language.html#imported-settings)** · Use `ImportSettings` to share rules across components. Changes to the provider update its consumers.
- 🪜 **[Layered settings](https://docs.pax.dev/0.39.4/data-binding-expressions.html#base)** · Build on an earlier setting with `@base`, for example `width={@base + 24px}`.
- 📲 **[Responsive layouts](https://docs.pax.dev/0.39.4/template-language.html#conditional-settings)** · Branch inside `@settings` to rearrange existing controls when the window size or orientation changes.

### Sizing and placement

- 📏 **[Autosizing](https://docs.pax.dev/0.39.4/layout-responsiveness.html#autosize)** · Group, Frame, Stacker and Scroller can fit their children independently on each axis, including padding.
- 🎈 **[Floating content](https://docs.pax.dev/0.39.4/layout-responsiveness.html#layout-role)** · Keep a badge or floating panel out of its parent’s measurements with `LayoutRole::Breakout`.
- 📌 **[Axis shorthands](https://docs.pax.dev/0.39.4/layout-responsiveness.html#multi-axis-common-properties)** · Set both axes together with `position`, `anchor`, `scale` or `skew`. Position also accepts a third value for depth.
- 🔲 **[Rounded corners](https://docs.pax.dev/0.39.4/drawing-styling.html#corner-radii)** · Give a rectangle one radius or specify up to four values clockwise from the top left.

<a id="motion-and-3d"></a>

## Animation

- ⏱️ **[Declarative Timelines](https://docs.pax.dev/0.39.4/animation-motion.html#timelines)** · Put keyframes on a property or coordinate several elements by ID or class on a named timeline.
- ⏳ **[Timing](https://docs.pax.dev/0.39.4/animation-motion.html#markers-duration-and-loops)** · Set durations in seconds, milliseconds or frames. Mix percentage and time markers within a sequence.
- 🎛️ **[Shared playheads](https://docs.pax.dev/0.39.4/animation-motion.html#share-a-playhead)** · Bind one playhead to a slider to scrub several tracks together.
- 🌗 **[Theme transitions](https://docs.pax.dev/0.39.4/animation-motion.html#automatic-settings-transitions)** · Ease between themes with `ImportSettings`. Switch again mid-transition and the next change starts from the current appearance.

[![A puppet waves as the slider moves right. With Court Bow selected, it bows as the slider moves back.](pax-website-blog/content/pax-0-40-0/marionette.jpg)](pax-website-blog/content/pax-0-40-0/marionette.mp4)

[Marionette Studio](https://docs.pax.dev/0.39.4/animation-motion.html#share-a-playhead) · One slider moves the puppet’s head, torso and limbs together.

### Changing lists

- 🔑 **[Stable keys](https://docs.pax.dev/0.39.4/components-composition.html#keyed-lists)** · Key a loop so each item keeps its state when the list changes order.
- 🚪 **[Entrances and exits](https://docs.pax.dev/0.39.4/animation-motion.html#enter-and-exit-transitions)** · Attach `@in` and `@out` timelines to elements or components. A departing item can finish its exit.
- ↩️ **[Interrupted transitions](https://docs.pax.dev/0.39.4/animation-motion.html#retention-and-interrupted-motion)** · Bring an item back during its exit and it can reverse from its current pose.
- ↕️ **[Animated layout](https://docs.pax.dev/0.39.4/animation-motion.html#container-owned-motion)** · Stacker can close a gap while the old item fades or reserve its space until the exit finishes.

[![Five tiles reverse order. Tile 7 fades out, Tile 8 enters and Tile 6 keeps its count through both reversals.](pax-website-blog/content/pax-0-40-0/transition-grid.jpg)](pax-website-blog/content/pax-0-40-0/transition-grid.mp4)

[Transition Grid](https://docs.pax.dev/0.39.4/animation-motion.html#try-it-transition-grid) · Watch Tile 6 keep its four taps as the list reverses.

## Scrolling and overlays

- ↔️ **[Nested scrollers](https://docs.pax.dev/0.39.4/scrolling-viewports.html#read-and-set-the-scroll-position)** · Scroll on either axis. Bind the offsets to read the position or change it from Rust.
- 🧲 **[Snapping](https://docs.pax.dev/0.39.4/scrolling-viewports.html#horizontal-regions-and-snapping)** · Set horizontal or vertical stopping points on web, Apple, Windows and Linux. Linux snaps after momentum settles.
- 🌐 **[Document scrolling](https://docs.pax.dev/0.39.4/scrolling-viewports.html#document-scrolling-on-the-web)** · Eligible full-window vertical scrollers use the browser’s own scrollbar. Nested panels keep their own offsets.
- 🎞️ **[Scroll-driven motion](https://docs.pax.dev/0.39.4/scrolling-viewports.html#scroll-driven-motion)** · Bind a timeline to scroll position. Scrolling back rewinds the sequence.

### Visibility and overlays

- 🔭 **[Viewport proximity](https://docs.pax.dev/0.39.4/scrolling-viewports.html#observe-viewport-proximity)** · Fetch a photo as its card approaches, animate it into view and release resources when it leaves.
- 📍 **[Fixed overlays](https://docs.pax.dev/0.39.4/compositing-effects.html#fixed-overlays)** · Pin a toolbar above scrolling content, outside its ancestors’ clipping and transforms.
- 🚚 **[Moving live controls](https://docs.pax.dev/0.39.4/event-handling-rust.html#find-and-move-existing-nodes)** · Move a mounted node into an overlay and back without losing its state.

[![The Pax logo and text field move into the navigation bar. The note changes to “Still here!” and the counter rises from two to four. Both changes survive the return trip.](pax-website-blog/content/pax-0-40-0/overlay-transfer.jpg)](pax-website-blog/content/pax-0-40-0/overlay-transfer.mp4)

[Overlay Transfer](https://docs.pax.dev/0.39.4/event-handling-rust.html#find-and-move-existing-nodes) · Edit the note in the fixed header. Scroll back up and the edit comes with it.

## 3D

- 🧭 **[Spatial transforms](https://docs.pax.dev/0.39.4/2d-and-3d.html#add-depth-to-a-flat-interface)** · Enable `3d` to tilt a group with `rotate_x` or `rotate_y` and place it in depth with `z`.
- 🎲 **[Live faces](https://docs.pax.dev/0.39.4/2d-and-3d.html#3d-primitives)** · Put interactive components on a Cuboid. Its controls turn with the face they occupy.
- 🪐 **[Curved solids](https://docs.pax.dev/0.39.4/2d-and-3d.html#opaque-curved-solids)** · Use Ellipsoid for spheres and stretched solids. The GPU uses their shape for depth and input.
- 🍪 **[Extrusion](https://docs.pax.dev/0.39.4/2d-and-3d.html#extruder)** · Give a filled shape depth with Extruder. Holes stay open so you can tap controls behind them.

[![A brushed steel counter rolls to one, then spins through four more taps and settles on five.](pax-website-blog/content/pax-0-40-0/increment-cube.jpg)](pax-website-blog/content/pax-0-40-0/increment-cube.mp4)

[Increment Cube](https://docs.pax.dev/0.39.4/animation-motion.html#wind-up-a-roll) · Tap once to roll to one, then four more times to land on five.

[![The logo and button counters each increase once before the sign turns to show the depth of the X cutout.](pax-website-blog/content/pax-0-40-0/extruded-logo.jpg)](pax-website-blog/content/pax-0-40-0/extruded-logo.mp4)

[Extruded Logo](https://docs.pax.dev/0.39.4/2d-and-3d.html#extruding-a-logo-or-cutout) · Tap through the X to reach the button behind the logo.

### Cameras and depth

- 📦 **[GLB meshes](https://docs.pax.dev/0.39.4/2d-and-3d.html#loading-a-glb-mesh)** · Load a packaged, static, opaque triangle mesh with `Mesh3D` on web and macOS GPUs.
- 🎥 **[Scene cameras](https://docs.pax.dev/0.39.4/2d-and-3d.html#controlling-the-root-camera)** · Pan and zoom the scene with a root `@camera`. Orthographic projection is the default.
- 🔭 **[Perspective](https://docs.pax.dev/0.39.4/2d-and-3d.html#experimental-perspective)** · Available on GPU-backed web, macOS and iOS. On web, content can disappear, clip unexpectedly or miss scroll triggers.
- 🧱 **[Depth limits](https://docs.pax.dev/0.39.4/2d-and-3d.html#platform-and-renderer-limits)** · GPU depth works within a canvas layer. CPU rendering omits Ellipsoid and Extruder and draws flat surfaces in document order.

## Rust apps and state

- 🚀 **[App entry points](https://docs.pax.dev/0.39.4/components-composition.html#declare-a-runnable-ui)** · Choose your root component and an optional initializer with `pax_kit::runnable!`. Keep configuration and clients in Rust.
- 🪟 **[Embedded apps](https://docs.pax.dev/0.39.4/targets-build-deploy.html#mount-in-an-existing-application)** · Mount Pax inside a browser element, an AppKit view or a UIKit view.
- ⏸️ **[Pausing a web app](https://docs.pax.dev/0.39.4/targets-build-deploy.html#suspend-an-embedded-web-app)** · Suspend a hidden embedded app, then resume the same instance when it returns to view.

### Shared state

- 🌳 **[Scoped stores](https://docs.pax.dev/0.39.4/components-composition.html#provide-and-borrow-a-store)** · Share typed state with descendants. Two copies of a panel can each own an independent store of the same type.
- 🧵 **[Shared properties](https://docs.pax.dev/0.39.4/state-properties.html#shared-state-and-local-views)** · Publish values from native worker threads with `Property`. Keep UI-thread computations in `LocalProperty`.
- 🛑 **[Propagation cutoffs](https://docs.pax.dev/0.39.4/state-properties.html#propagation-cutoffs)** · Skip downstream updates when a computed result stays within a tolerance you define.

### Handlers and async work

- 🪝 **[Lifecycle hooks](https://docs.pax.dev/0.39.4/event-handling-rust.html#component-lifecycle)** · Pax binds methods such as `on_mount` automatically. Explicit bindings take precedence.
- 🛠️ **[Rust helpers](https://docs.pax.dev/0.39.4/data-binding-expressions.html#a-small-rust-helper)** · Expose public Rust functions to template expressions with `#[helpers]` and `#[has_helpers]`.
- 🧶 **[Async tasks](https://docs.pax.dev/0.39.4/application-lifecycle-async.html#asynchronous-work)** · Tie native Tokio tasks or browser futures to an app or mounted node with `pax-tokio` and `pax-web-async`.
- 🔄 **[Replaceable requests](https://docs.pax.dev/0.39.4/application-lifecycle-async.html#load-retry-replace-and-cancel-a-request)** · Start a new search and cancel the previous request so a late response can’t overwrite newer results.

## Input and controls

- 👆 **[Click or tap](https://docs.pax.dev/0.39.4/event-handling-rust.html#buttons-and-custom-activation)** · On custom controls, either `@click` or `@tap` alone handles mouse and touch. Bind both to distinguish them.
- 🎯 **[Outside clicks](https://docs.pax.dev/0.39.4/event-handling-rust.html#dismiss-a-panel-with-an-outside-click)** · Dismiss a menu with `@click_outside` while the control you tapped still receives its click.
- 📨 **[Form submission](https://docs.pax.dev/0.39.4/event-handling-rust.html#submit-an-action)** · Share one `@submit` handler between a button and single-line Return on web and Apple. Use explicit submission on Windows, Linux and Android.
- 📋 **[Clipboard](https://docs.pax.dev/0.39.4/event-handling-rust.html#copy-text-to-the-clipboard)** · Copy plain text from a user gesture on a secure web origin. The callback reports whether the write succeeded.

### Pickers and device input

- 🎨 **[Color controls](https://docs.pax.dev/0.39.4/user-interface-controls.html#picking-a-color)** · Bind a color to a full `ColorPicker` or a compact `ColorPickerSwatch`.
- 📷 **[Photo selection](https://docs.pax.dev/0.39.4/user-interface-controls.html#photopicker)** · Open the system picker on web and Apple devices. Web can return image bytes. Apple returns metadata and handles.
- 🫧 **[Liquid Glass](https://docs.pax.dev/0.39.4/compositing-effects.html#apple-liquid-glass)** · Apply Apple’s glass treatment to supported native controls on compatible OS versions.
- 📱 **[Safe areas](https://docs.pax.dev/0.39.4/layout-responsiveness.html#opt-into-native-safe-area-spacing)** · Reserve room for system bars and cutouts with `DynamicIslandSpacer` on iOS, iPadOS and Android.
- 🧭 **[Motion sensors](https://docs.pax.dev/0.39.4/data-binding-expressions.html#built-in-globals)** · Read orientation and acceleration with `@gyro` and `@accel`. Mobile WebKit requires a permission request from a user gesture.

[![The background changes from pink through blue to mint as the hue slider and palette marker move. The RGBA fields update with each change.](pax-website-blog/content/pax-0-40-0/color-picker.jpg)](pax-website-blog/content/pax-0-40-0/color-picker.mp4)

[Color Picker](https://docs.pax.dev/0.39.4/user-interface-controls.html#picking-a-color) · The background and RGBA fields follow the selected color as you drag.

[![A spaceship breaks an asteroid into four pieces and the score reaches one.](pax-website-blog/content/pax-0-40-0/space-game.webp)](https://docs.pax.dev/0.39.4/event-handling-rust.html#events-and-rust)

[Space Game](https://docs.pax.dev/0.39.4/event-handling-rust.html#events-and-rust) · Use the keyboard or touch to steer and fire at asteroids.

<a id="apps-and-navigation"></a>

## Routes and web publishing

- 🗺️ **[Route matching](https://docs.pax.dev/0.39.4/routing.html#matching-paths)** · Match literal paths, capture parameters like `:team_id` and provide catch-all or default screens.
- 🪆 **[Nested routers](https://docs.pax.dev/0.39.4/routing.html#nested-routers)** · Keep a team workspace mounted while a child router switches between its members and settings.
- 🔗 **[Navigation history](https://docs.pax.dev/0.39.4/routing.html#routes-and-history)** · Web routes follow the browser URL and Back button. Native apps track the current location in memory.
- 🗃️ **[Cards and modals](https://docs.pax.dev/0.39.4/routing.html#route-branch-kinds)** · Open a `RouteCard` or `RouteModal` over the previous screen and keep that screen mounted underneath.
- 🧊 **[Cuboid routes](https://docs.pax.dev/0.39.4/routing.html#cuboid-route-transitions)** · Turn between live screens with `RouteCuboid`. Requires GPU rendering, the `3d` feature and the default orthographic camera.

[![Three screens turn left, up and right in sequence. Each screen carries its own text field, slider and interactive cube.](pax-website-blog/content/pax-0-40-0/cuboid-router.jpg)](pax-website-blog/content/pax-0-40-0/cuboid-router.mp4)

[Cuboid Router](https://docs.pax.dev/0.39.4/routing.html#cuboid-route-transitions) · Each quarter turn brings a new route and its controls into view.

[![The team inspector shows the design team’s route parameters above Ada’s member details.](pax-website-blog/content/pax-0-40-0/router-playground.webp)](https://docs.pax.dev/0.39.4/routing.html#example)

[Router Playground](https://docs.pax.dev/0.39.4/routing.html#example) · The team route reads “design” and passes “members/ada” to the next router.

### Web pages and media

- 🌍 **[Link previews](https://docs.pax.dev/0.39.4/routing.html#web-route-metadata)** · Give each declared page a title, description, canonical URL and social preview. Navigation updates the document head.
- 📖 **[Reader HTML](https://docs.pax.dev/0.39.4/accessibility.html#reading-static-web-content)** · Expose known headings, text and links before the app starts. Dynamic content still requires the running app.
- 📄 **[Markdown pages](https://docs.pax.dev/0.39.4/routing.html#standalone-markdown-pages)** · Publish a Markdown route as standalone HTML that opens without downloading the app’s WebAssembly.
- 🗂️ **[Server-owned paths](https://docs.pax.dev/0.39.4/routing.html#server-owned-web-paths)** · Reserve paths like `/blog` for your server with `server_owned_prefixes`. The browser keeps the query and fragment.
- 📁 **[Public files](https://docs.pax.dev/0.39.4/targets-build-deploy.html#web-public-files)** · Copy files from `public/` into the web build at their original paths.
- 🎬 **[Browser video](https://docs.pax.dev/0.39.4/text-fonts-images.html#embed-video-on-the-web)** · Place `NativeVideo` inside a Pax layout. Bind its time in seconds to scrub with a slider or scroll position.

## Developer tools

- 🌱 **[Starter projects](https://docs.pax.dev/0.39.4/developer-workflow.html#create-from-a-bundled-example)** · `pax-cli create` starts with an animated Pax logo. Choose Living Quilt, Ink & Light or Increment for a different starting point.
- 📚 **[Offline docs](https://docs.pax.dev/0.39.4/developer-workflow.html#read-docs-and-example-source-locally)** · Search guides, API references and example source with `pax-cli docs`.
- 🗺️ **[Interactive examples](https://docs.pax.dev/0.39.4/how-pax-runs.html#architecture-schematic)** · Explore a running example next to its source. The architecture diagram links compiler and runtime components to their guides.

[![The Pax and Rust inspector links the compiler’s inputs to guides on templates and project setup.](pax-website-blog/content/pax-0-40-0/architecture-diagram.webp)](https://docs.pax.dev/0.39.4/how-pax-runs.html#architecture-schematic)

[Architecture schematic](https://docs.pax.dev/0.39.4/how-pax-runs.html#architecture-schematic) · Select a component to trace its connections and open the relevant guides.

### The edit loop

- 🖥️ **[Managed previews](https://docs.pax.dev/0.39.4/developer-workflow.html#optimized-development-previews)** · Pax Process Host manages a server per project. Start with `pax-cli run --bg`, stop with `pax-cli stop` or run directly with `--fg`.
- ⚡ **[Template reload](https://docs.pax.dev/0.39.4/developer-workflow.html#hot-reloading)** · Save a compatible `.pax` edit to update a running debug app on any target. Matched scrollers can keep their offsets.
- 🔨 **[Rust rebuilds](https://docs.pax.dev/0.39.4/developer-workflow.html#target-support-and-restart-boundaries)** · Managed web previews keep the last successful build available while Rust recompiles. Connected tabs refresh when the build succeeds.

### Inspect and debug

- 🔍 **[Live inspection](https://docs.pax.dev/0.39.4/developer-workflow.html#which-targets-expose-the-tools)** · Query the tree, find elements and test hit targets on web, macOS, Android and managed Windows and Linux previews.
- 📸 **[Frame capture](https://docs.pax.dev/0.39.4/developer-workflow.html#capture-a-frame-or-a-sequence)** · Save a screenshot or sequence with `pax-cli dev look` on web, macOS or Android debug builds.
- ✏️ **[Source edits](https://docs.pax.dev/0.39.4/developer-workflow.html#source-edits-through-developer-tools)** · Use `pax-cli dev touch` to replace a template node or a component’s source on disk.
- 📊 **[Web profiler](https://docs.pax.dev/0.39.4/developer-workflow.html#profile-a-web-scene)** · Trace a tile from the first request through drawing to display. Inspect CPU work in debug or release builds.

### Builds and CLI settings

- 🧹 **[Formatting](https://docs.pax.dev/0.39.4/developer-workflow.html#format-pax-source)** · Format standalone templates and templates embedded in Rust. Run `pax-cli fmt --check` in CI.
- ⚙️ **[Compilation](https://docs.pax.dev/0.39.4/how-pax-runs.html#compiler-runtime-and-chassis)** · Pax analyzes Rust source directly, removing the separate parser executable.
- 📦 **[Release builds](https://docs.pax.dev/0.39.4/how-pax-runs.html#debug-and-release)** · Pax bakes the declarative program into the application and disables hot reload.
- 🗜️ **[Web build profiles](https://docs.pax.dev/0.39.4/developer-workflow.html#web-build-profiles)** · CLI web builds enable WebAssembly SIMD by default. Use `--profiling` to retain names for size analysis.
- 🔐 **[CLI telemetry](https://docs.pax.dev/0.39.4/getting-started.html#install-the-pax-cli)** · The first public command shows a notice without sending data. Later commands report usage by default. Opt out with `pax-cli telemetry off`.

<a id="rendering-and-fixes"></a>

## Fixes

### Expressions and input

- 🧮 **[Formula evaluation](https://docs.pax.dev/0.39.4/data-binding-expressions.html#operators)** · Boolean operators now short-circuit. Mixed arithmetic, comparison and boolean expressions follow corrected precedence rules.
- 🔢 **[Reactive indexing](https://docs.pax.dev/0.39.4/data-binding-expressions.html#structured-values)** · Changing just the index now updates `items[index]`, including nested lookups.
- 📝 **[Web text editing](https://docs.pax.dev/0.39.4/user-interface-controls.html#bindings-and-events)** · A delayed Textbox update no longer overwrites an edit in progress.
- ⌨️ **[Apple keyboards](https://docs.pax.dev/0.39.4/event-handling-rust.html#keyboard-delivery)** · Fixed keyboard event routing between focused native controls and Pax on macOS and iOS.
- 🖐️ **[Touch cancellation](https://docs.pax.dev/0.39.4/event-handling-rust.html#touches-inside-a-scroller)** · Starting a scroll cancels the pending tap so lifting your finger doesn’t activate the row.

### Drawing and navigation

- 🧵 **[Tile boundaries](https://docs.pax.dev/0.39.4/scrolling-viewports.html#rendering-density)** · Fixed seams between adjacent tiles and artwork that could disappear after a quick scroll reversal in Firefox.
- 🖼️ **[Image updates](https://docs.pax.dev/0.39.4/text-fonts-images.html#image-sources)** · Fixed flashes of stale artwork when a bound image changed.
- 🎭 **[Masks and opacity](https://docs.pax.dev/0.39.4/compositing-effects.html#painted-alpha-masks)** · Fixed mask flicker and corrected mask orientation and partial opacity on iOS.
- 📜 **[Nested scrolling](https://docs.pax.dev/0.39.4/scrolling-viewports.html#nested-viewports-and-native-content)** · Fixed black backgrounds in nested scrollers and misplaced touch targets inside scrolled content on iOS.
- 🗃️ **[Route changes](https://docs.pax.dev/0.39.4/compositing-effects.html#scroller-islands-and-modal-underlays)** · Fixed stalls during rapid route changes and drawing errors behind modal screens.

### Runtime and tools

- 🧠 **[Memory use](https://docs.pax.dev/0.39.4/how-pax-runs.html#one-scene-multiple-surfaces)** · Fixed a leak when decoding FlexBuffers messages and skipped GPU draws with empty buffers.
- 🧰 **[Session selection](https://docs.pax.dev/0.39.4/developer-workflow.html#choose-the-intended-session)** · Developer tools now honor the project you select when several sessions are running.
- 📖 **[Starter docs](https://docs.pax.dev/0.39.4/developer-workflow.html#read-docs-and-example-source-locally)** · Corrected chapter commands in generated project instructions.
- 🔗 **[Embedded examples](https://docs.pax.dev/0.39.4/targets-build-deploy.html#embedded-examples)** · Example scripts now resolve relative to the example inside versioned docs. Increment Cube also loads its bundled font from the correct path.
