# Pax for Rust

This Pax project renders a silent 16:9 film. The Web preview and capture use the same templates, camera and 60 fps timeline. Use a WebGPU-capable browser for the library light, Sateen and Radiance.

The film and the website’s `/art/` example share the [Art scene](art/src/lib.pax). Its frame input drives both the pen and the watercolor wash. Keeping it in a separate crate lets the website render the scene without packaging the film’s device recordings.

## Scrollable app

[pax.dev/apps/rust](https://pax.dev/apps/rust) opens in scroll mode with the opening mark already visible at frame 84. Scroll up to see the flag unfurl. In portrait the app adds a chapter label and a **Sideways** button for a larger view without changing the device orientation. Turning the device preserves the scroll position. **Explore Pax** stays available throughout, and the large **Visit pax.dev** on the last screen also leads to the main site.

The small closing credit reads “This video is a recording of a Pax app:  pax.dev/apps/rust” and links back to the scrollable app. Use `?play=through` to play the film without the navigation overlay.

## Preview

Activate FF Real Head Pro Regular and Bold on the preview and capture machine. Titles use the installed family `Real Head Pro` at weight 400. Some of the dimensional lettering uses Bold. The film includes no FF Real font files or webfont kit. A browser without the faces may substitute another font. Opening capture checks Chrome's rendered face for `RealHeadPro-Regular` and stops on substitution.

From the monorepo root, with the repository's Node version active, use the local CLI.

```sh
cargo build -p pax-cli
target/debug/pax-cli run --bg --path pax-film
```

Open the printed local URL with `?play=through` to watch all six scenes in order (54.5 seconds). The preview cuts directly between scenes. Use `?scene=art&play=through` to pick up after Compose and watch the last 11 seconds.

Use `?play=scroll` to scrub the full film with a wheel, trackpad, touch gesture or the browser scrollbar. Add a scene and local frame to choose a starting point, for example `?play=scroll&scene=book&frame=320`. You can still scroll back to the opening. Try clicking the cube, selecting the word “text” or editing the survey field. The film leaves keyboard input to the browser and controls in this mode.

The stage uses an `Overlay` that shares the capture camera. A second `Overlay` with `screen_space=true` keeps navigation, chapter labels and the scroll hint independent of that camera. The empty full-window `Scroller` supplies the travel. The browser document has five logical pixels of travel per frame, or 300 pixels per second of film. The viewport height is added to the pane height so resizing preserves the playhead. The preview maps the bound position directly to a frame, including during momentum and reverse scrolling. An `EventBlocker` covers only the Paxflix tablet so its lists follow the recorded gestures while your scrolling continues to drive the film.

With Chrome and Playwright installed as described under [Capture](#capture), run `node pax-film/check-scroll.cjs URL` against the preview to check text selection, form editing, wheel input, phone rotation, navigation and seeking in both directions.

For individual review, use the queries below. The opening is the default. Each scene starts at its own frame zero and stops on its last frame. Click the stage to replay and give it keyboard focus. Space pauses or resumes. The left and right arrows step one frame and pause. Home and End select the first and last frame of the requested range.

| Scene | Query | Frames | Seconds |
| --- | --- | ---: | ---: |
| Pax for Rust | `?scene=opening` | 210 | 3.5 |
| UI in Pax, Logic in Rust | `?scene=book` | 420 | 7 |
| One codebase. | `?scene=devices` | 480 | 8 |
| Compose | `?scene=compose` | 1500 | 25 |
| Let software be art | `?scene=art` | 330 | 5.5 |
| Visit pax.dev | `?scene=close` | 330 | 5.5 |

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

### Device recordings

The four background screens are silent 30 fps H.264 recordings with a keyframe every five frames. The computer shows the Art chapter starting at frame 60. The phones show Calculator and the Redo card flip, and the wide display shows the LED Oscilloscope. The device frames, camera and foreground Paxflix tablet stay live. Each `NativeVideo` seeks to the device scene's local frame divided by 60, in seconds. Capture waits for those seeks. In a browser a quick scroll can skip intermediate frames as the decoder catches up. The four clips unmount at frame 222.

To refresh these assets, run the following with a local preview and an empty output directory. Review the clips before replacing the existing MP4s and posters. The homepage [shares the posters and uses playback-optimized copies of the clips](../pax-website/README.md#paxflix-showcase). Refresh those copies too when changing the recordings.

```sh
source ~/.zshrc
nvm use
node pax-film/capture-screens.cjs URL /tmp/film-screens
```

## Web release

Build and prepare a local package from the checkout root. Choose a new output directory each time.

```sh
target/debug/pax-cli build --path pax-film --target web --libdev --release
python3 -B pax-film/publish.py /tmp/film-site
```

Serve the output directory with HTTP byte ranges enabled and check `/apps/rust/` with `check-scroll.cjs`. The public build uses bundled Manrope for live titles in place of the locally installed capture face. For an authorized production release, set `PAX_WEBSITE_CLOUDFRONT_DISTRIBUTION_ID` from the private website infrastructure configuration. `PAX_WEBSITE_S3_BUCKET` defaults to the production hostname. Run the same packaging command with a fresh directory and `--publish` to use the `pax` AWS profile. It uploads versioned assets under `www.pax.dev/apps/rust/`, switches the index last and refreshes only the app entry URLs. The homepage deploys separately.

## Artwork

The animated Pax mark, Radiance and Sateen come from `pax-std`.

The book uses the circuit-board fixture's Pax mark and the full Great Vibes face in `assets/book/`. On the GPU, `LibraryLight` casts warm light across the shelf and draws drifting dust from the local film frame. Compare book frames 0, 20 and 36 to see volume XII emerge from the beam. The two code blocks show the NumberCube binding and the increment handler with its parameters folded. The timeline stages the taps and count changes so the viewer can seek.

The tablet shows six shelves from the Paxflix catalog. At frames 226 and 311, native Pax Scrollers replay vertical and horizontal scroll positions sampled from Chrome touch flicks, including momentum after release. The samples are retimed to whole frames and scaled to land on the chosen shelf and film.

Compose uses selectable text alongside an animated selection highlight. The questionnaire stages changes to a Textbox, Dropdown, Checkbox and Button. Its save confirmation is part of the film. The generator's sliders set the frequencies of two sine waves in a one-second plot. The buttons switch the output between their sum and difference. The same signal sets the terrain profile, with the contour fills and legend sharing a ten-color scale.

In Compose, the dots exchange places over “animations” before “modular,” moves from the generator into the terrain title. In the final scene, the period from “Art.” lands in the web address. The recording credit appears underneath at frame 132.

The masks and extrusions use fixed outlines. To regenerate them on macOS, activate the two FF Real faces and the macOS fonts named in `trace.swift`. Run from the checkout root and compare the output before replacing artwork. The kinetic animation depends on the contour order of the letters.

```sh
for path in pax-film/art/src/art_type.path pax-film/src/{studio,kinetic}_type.path; do
    title=$(basename "$path" _type.path)
    swift pax-film/trace.swift "$title" > "/tmp/${title}_type.path" &&
        cmp "$path" "/tmp/${title}_type.path"
done
```

[Rust logo](https://github.com/rust-lang/rust-artwork/tree/main/logo) by the Rust Project, [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The SVG from Rust's bundled documentation uses ivory ink here and a scalable viewBox. Rust and the Rust logo are trademarks of the Rust Foundation.
