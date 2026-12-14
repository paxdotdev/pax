# Pax for Rust

This Pax project renders a silent 16:9 film. The Web preview and capture use the same templates, camera and 60 fps timeline. Use a WebGPU-capable browser for Sateen and Radiance.

## Preview

Activate FF Real Head Pro Regular and Bold on the preview and capture machine. Titles use the installed family `Real Head Pro` at weight 400. Some of the dimensional lettering uses Bold. The film includes no FF Real font files or webfont kit. A browser without the faces may substitute another font. Opening capture checks Chrome's rendered face for `RealHeadPro-Regular` and stops on substitution.

From the monorepo root, with the repository's Node version active, use the local CLI.

```sh
cargo build -p pax-cli
target/debug/pax-cli run --bg --path pax-film
```

Open the printed local URL with `?play=through` to watch all six scenes in order (57.5 seconds). The preview cuts directly between scenes. Use `?scene=art&play=through` to pick up after Compose and watch the last 14 seconds.

Use `?play=scroll` to scrub the full film with a wheel or trackpad. Add a scene and local frame to choose a starting point, for example `?play=scroll&scene=book&frame=320`. You can still scroll back to the opening. Clicking the cube changes its value without restarting the film. The film leaves keyboard input to the browser and controls in this mode.

The stage stays in a fixed `Overlay`. A separate full-window `Scroller` supplies five logical pixels of travel per frame, or 300 pixels per second of film. The viewport height is added to the pane height so resizing preserves the playhead. The preview maps the bound position directly to a frame, including during momentum and reverse scrolling. On desktop Chrome the scroll container can intercept input intended for a native control or selectable text. Use the individual scene previews to review those elements.

For individual review, use the queries below. The opening is the default. Each scene starts at its own frame zero and stops on its last frame. Click the stage to replay and give it keyboard focus. Space pauses or resumes. The left and right arrows step one frame and pause. Home and End select the first and last frame of the requested range.

| Scene | Query | Frames | Seconds |
| --- | --- | ---: | ---: |
| Pax for Rust | `?scene=opening` | 210 | 3.5 |
| UI in Pax, Logic in Rust | `?scene=book` | 420 | 7 |
| One codebase. | `?scene=devices` | 480 | 8 |
| Compose | `?scene=compose` | 1500 | 25 |
| Let software be art | `?scene=art` | 330 | 5.5 |
| Made in Pax | `?scene=close` | 510 | 8.5 |

Use `?scene=compose&frame=495` to start paused at the layout adjustment. The pen places anchors at frames 24, 48 and 72. Jump to 108 for the extrusion, 189 for native text, 660 for the two control styles, 870 for the stacked words, 1080 for the bouncing dots and 1260 for the modular terrain display.

The stage is 1920 × 1080 logical pixels and scales to fit. The root owns the camera. The Rust player maps the master frame to a local frame within each scene's half-open range. Bind timelines and shader phases to that local frame so a seek renders the same pose as sequential playback. Real-time preview can skip frames to keep pace.

## Capture

Use Chrome, Playwright for Node, and FFmpeg with libx264. Capture always samples just the requested scene and ignores the `play` option. Run these commands from the monorepo root with the managed Web preview running. Substitute its address for `URL`.

```sh
npm install --prefix pax-film --no-save --no-package-lock playwright@1.66.0
node pax-film/capture.cjs URL /tmp/opening.mp4
node pax-film/capture.cjs "URL?scene=compose" /tmp/compose.mp4 1080
node pax-film/capture.cjs URL /tmp/frame.png 2160 90
node pax-film/capture.cjs URL /tmp/excerpt.mp4 1080 60 120
```

The arguments after the destination are output height (2160 or 1080), first frame, and exclusive end frame. A PNG takes just the first requested frame. Use a new destination for each capture. Set `PAX_VERIFY_ALL=1` to sample every frame in reverse before encoding and compare the lossless frames by SHA-256 during forward capture.

The script requests WebGPU and advances the playhead only between samples. It sets the viewport to the output size at device scale 1. A transparent native label confirms that Pax has published the requested frame with its GPU tiles. Chrome rasterizes native text and images on the CPU to keep glyph edges consistent across seeks, then captures the full composite.

Capture warms the scene with two samples. By default it checks reproducibility at the beginning, midpoint and end of the requested range, and pipes PNGs to the encoder without a frame directory. Avoid editing the running app during capture.

Any seek mismatch fails verification. For a diagnostic clip, set `PAX_REVIEW=1` instead of `PAX_VERIFY_ALL`. This retains up to three reference PNGs in memory, reports the differing pixel count and peak RGB channel difference, finishes encoding and still exits with an error on a mismatch. Use the default or full check for exact comparison.

## Artwork

The animated Pax mark, Radiance and Sateen come from `pax-std`.

The book uses the circuit-board fixture's Pax mark and the Increment Cube's Great Vibes face. The template shows its NumberCube binding and the increment handler with its parameters folded. The timeline stages the taps and count changes so the viewer can seek.

Devices embeds Book and Calculator and uses the LED Oscilloscope display model and knobs. The card flip adapts Redo's cosine turn. The tablet shows six shelves from the Paxflix catalog. At frames 226 and 311, native Pax Scrollers replay vertical and horizontal scroll positions sampled from Chrome touch flicks, including momentum after release. The samples are retimed to whole frames and scaled to land on the chosen shelf and film.

Compose uses selectable text alongside an animated selection highlight. The questionnaire stages changes to a Textbox, Dropdown, Checkbox and Button. Its save confirmation is part of the film. The generator's sliders set the frequencies of two sine waves in a one-second plot. The buttons switch the output between their sum and difference. The same signal sets the terrain profile, with the contour fills and legend sharing a ten-color scale.

The masks and extrusions use fixed outlines. To regenerate them on macOS, activate the two FF Real faces and the macOS fonts named in `trace.swift`. Run from the checkout root and compare the output before replacing artwork. The kinetic animation depends on the contour order of the letters.

```sh
for title in art studio kinetic; do
    swift pax-film/trace.swift "$title" > "/tmp/${title}_type.path" &&
        cmp "pax-film/src/${title}_type.path" "/tmp/${title}_type.path"
done
```

[Rust logo](https://github.com/rust-lang/rust-artwork/tree/main/logo) by the Rust Project, [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The SVG from Rust's bundled documentation uses ivory ink here and a scalable viewBox. Rust and the Rust logo are trademarks of the Rust Foundation.
