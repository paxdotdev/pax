# Fixtures and supporting examples

These packages preserve focused learning material, platform integration probes,
regression cases, and historical experiments. For the main starting points, see
[the curated examples](../README.md). “Fixture” describes their place in this
collection; many are useful teaching examples.

Run from the repository root:

```sh
pax-cli run --path examples/fixtures/auto-sized-containers --target web
cargo run -p auto-sized-containers           # native macOS
cargo run --example auto-sized-containers   # native macOS
pax-cli docs examples auto-sized-containers
```

The move from `examples/<name>` to `examples/fixtures/<name>` changes filesystem
paths and CLI `--path` arguments. Cargo package names, Cargo example names, CLI
docs short names, and hosted example URLs stay the same. The docs command also
accepts `fixtures/<name>` and `examples/fixtures/<name>`.

## Teaching studies

| Example | Purpose |
| --- | --- |
| [adaptive-cards](adaptive-cards) | Target/viewport responsive composition study |
| [auto-sized-containers](auto-sized-containers) | Intrinsic sizing and nested Scroller/Stacker teaching example |
| [breakout](breakout) | Stateful game and collision simulation |
| [deferred-mount](deferred-mount) | Deferred sizing, route handoff, cancellable requests and retry |
| [color-picker](color-picker) | Standard ColorPicker with a two-way bound preview |
| [example-host](example-host) | Projected content and source drawer teaching example |
| [extruded-logo](extruded-logo) | Compound Pax logo with a gradient on both caps and walls, an adjustable taper, three rotation sliders, and a native button behind the X |
| [extrusion](extrusion) | Profiled cylinders, gradient-painted columns, ceramic solids, disjoint sections, and packaged Blender, Cesium and Microsoft GLB meshes alongside live controls |
| [fireworks](fireworks) | Scroll-driven procedural motion; dependency of legacy examples |
| [flashy](flashy) | Seeded sequin glints, atmospheric flares, vector lettering, and a fabric surface |
| [increment](increment) | Minimal template-to-Rust click counter; still available as a CLI starter |
| [game-of-life](game-of-life) | Editable grid and Rust simulation state |
| [glass-bricks](glass-bricks) | Pressed glass with a reflective pointer light and three roaming rear lights |
| [glow-buttons](glow-buttons) | Scoped lighting regression/study |
| [rim-refraction](rim-refraction) | Light-thresholded CMY glints on linked buttons, a cutout path and a projected solid |
| [loading-screen](loading-screen) | Custom startup component, cancellation, and coordinated native/canvas reveal |
| [logo-corona](logo-corona) | Monochrome corona, animated logo stencil, and plain/treated comparison |
| [logo-radiance](logo-radiance) | Moving point-light projection through the animated logo, with crisp source edges |
| [marionette](marionette) | Jointed puppet and nested declarative timelines |
| [mesh-gradients](mesh-gradients) | Gradient control points and reactive binding study |
| [mouse-animation](mouse-animation) | Pointer-driven transform teaching example |
| [particles](particles) | Repeated animated content/performance example |
| [path-drawing](path-drawing) | SVG import, path stroking and drawing studies |
| [pick-up-sticks](pick-up-sticks) | Interactive game with vector animation |
| [curtain-panel](curtain-panel) | Top-gathered black sateen under a movable strip light, with fold, motion and sheen controls |
| [pool-floor](pool-floor) | Orthographic sunlit water with adjustable waves, floor paint, and reflections from scoped lights |
| [rain-pane](rain-pane) | Passive raindrop impacts and pooling with adjustable arrival frequency under drifting CMY Pax lights |
| [route-card](route-card) | Route transitions and modal/card integration example |
| [light-space](light-space) | World-space materials, transformed lights, and live UI on a moving solid |
| [circuit-board](circuit-board) | An interactive PCB assembled from lit cuboids, solder joints, and routed signals; drag horizontally to turn it over |
| [cuboid-router](cuboid-router) | Live Cuboid faces and directional quarter-turn route transitions |
| [router-playground](router-playground) | Nested routing and navigation teaching example |
| [runtime-settings-themes](runtime-settings-themes) | Dynamic theme providers and transitions teaching example |
| [scroll-garden](scroll-garden) | Scroll-driven kinetic composition study |
| [scroll-swatch](scroll-swatch) | Nested two-axis scroll interaction study |
| [snakeskin](snakeskin) | Moving flank scales, a grazing strip light, and a cursor-controlled point light |
| [shader-studio](shader-studio) | Interactive Gaussian blur and impressionist shader study |
| [space-game](space-game) | Sprites, keyboard and touch controls teaching example |
| [timeline-playground](timeline-playground) | Declarative timeline units and hierarchy study |
| [transition-grid](transition-grid) | Transitions, exit handling and reflow teaching example |
| [watercolor](watercolor) | Scrubbable watercolor blooms and hand-drawn lettering cut through a shader with animated Bézier paths |

## Architecture, platform and regression fixtures

| Example | Purpose |
| --- | --- |
| [text-bodies](text-bodies) | Scalar body, raw-string, formatter, hot reload and native text regression |
| [solid-intersection](solid-intersection) | Intersecting solids, live panels, group fades, and a scroll-driven 3D page |
| [spatial-workbench](spatial-workbench) | Orthographic 3D with rotating native controls, intersecting planes, clipping and depth |
| [architecture-diagram](architecture-diagram) | Engine architecture reference and diagram export tool |
| [async-workbench](async-workbench) | Async ownership, cancellation, startup and embedding probe |
| [native-text-layout](native-text-layout) | Native text measurement, wrapping, autosized parents, and accessibility text-size probe |
| [native-font-sources](native-font-sources) | Rust-selected normal/light and bold/italic faces from one Cargo-declared stylesheet |
| [native-text-style](native-text-style) | Text block/line alignment, underline, reactive typography, native editor and form surfaces |
| [native-navigation](native-navigation) | Native route resolution, declarative links, packaged default fonts, and receiving-package probe |
| [accessibility-form](accessibility-form) | Keyboard traversal, VoiceOver, and a native control moving between clipping and overlay layers |
| [staged-navigation](staged-navigation) | Web keyboard and screen-reader navigation while a middle section waits for its first image |
| [native-controls](native-controls) | Native selection/range bindings, dynamic options, and standalone rounded Scroller probe |
| [group-compositing](group-compositing) | Mixed native/canvas group opacity acceptance fixture |
| [gyro-helper](gyro-helper) | Device sensor integration probe |
| [mask-strokes](mask-strokes) | Paint layers and live component masks regression fixture |
| [native-desktop-smoke](native-desktop-smoke) | Windows/Linux application, cartridge, native input and packaged resource acceptance |
| [native-text-compatibility](native-text-compatibility) | macOS text/control/accessibility regression fixture |
| [native-scroll-snap](native-scroll-snap) | Native snap-point replacement, removal, viewport resizing and off-anchor input |
| [native-wheel](native-wheel) | Physical wheel input, Rust handler bubbling/cancellation, nested Scroller and rounded/overlay ownership |
| [neon-opacity](neon-opacity) | Opacity, masks and compositing study |
| [overlay-transfer](overlay-transfer) | Additive fixed Overlays, scroll-driven live transfer, native state, and borrower teardown/recovery |
| [occlusion](occlusion) | Native/canvas occlusion and masking acceptance fixture |
| [photo-picker](photo-picker) | Library/camera and platform permission integration probe |
| [responsive-helpers](responsive-helpers) | Target, viewport, motion and time globals probe |
| [rounded-scroller-tiles](rounded-scroller-tiles) | Rounded native/canvas clipping regression fixture |
| [scroll-cull-stress](scroll-cull-stress) | Heavy scene/culling performance probe |
| [scroll-matrix](scroll-matrix) | Nested/axis-locked/transformed Scroller correctness matrix |
| [slot-particles](slot-particles) | Slot expansion stress case; known GPU transform-limit follow-up |
| [slot-projection-resolver](slot-projection-resolver) | Slot projection/remainder/identity correctness fixture |
| [store-ownership](store-ownership) | Owner scopes and shared state integration fixture |

## Historical experiments

| Example | Purpose |
| --- | --- |
| [dynamic-linking-lab](dynamic-linking-lab) | Historical Rust reload experiment; label unsupported reload controls clearly |
| [starter-project](starter-project) | Legacy composite starter; preserve without suggesting current default |

## Support notes

- Liquid Glass, Materials, and Viewport Proximity remain in the curated list.
- Slot Particles has a known WebGPU scene-transform limit; renderer work is tracked separately.
- Dynamic Linking Lab preserves the old editor experiment. Rust logic replacement
  is unsupported; Rust changes require rebuilding and restarting. Template reload
  remains available through debug CLI sessions.
- Starter Project is a legacy composite, not the project produced by `pax-cli create`.
- Native macOS/iOS fixtures require an Apple workstation and the appropriate SDK;
  some platform controls have different behavior or fallback rendering on web.

For new supporting examples, use `examples/create-example.sh <name>` from the
repository root. Keep this index, Cargo registration, and the docs source snapshot
in sync. `scripts/clean-temp-files.sh` removes ignored `target` and `.pax` build
artifacts at both example levels; use `--dry-run` to inspect its scope.
