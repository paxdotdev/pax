# Pax website

The first-party Pax application lives at root-level `pax-website/`, beside the
static Zola site in [`pax-website-blog/`](../pax-website-blog/README.md). It is not a reusable CLI
example or a publishable crate. The monorepo explicitly excludes it from its
Cargo workspace so the site's standalone profiles remain effective: development
dependencies use optimization level 1; the website application uses level 0.

[The root Router](src/lib.pax) selects `LoaderPax` for both direct links and
in-app navigation. Web releases load the selected page and shared modules
on demand. Install the [Web splitter tools](../pax-docs/book/src/components-composition.md#web-splitter-tools)
before building a release. Debug previews keep page code together.

## Local development

From the monorepo root on this workstation:

```sh
source ~/.zshrc
nvm use
./pax-website/pax run --target web
```

The launcher builds this checkout's CLI, selects the website by its own location
(not the invoking working directory), and uses `--libdev`. The equivalent direct
command is:

```sh
cargo run -p pax-cli -- run --path pax-website --target web --libdev
```

Keep this debug session running for visual iteration: `.pax` edits hot-reload
by default (`--hot-reload=pax`), including changes to existing layout and effect
components. On restart, managed previews can reuse the Wasm after editing
an application template such as `src/not_found_page.pax`. Editing the hero
also changes the text embedded in its source viewer, so that edit rebuilds. Edits
to `public/ai.md` refresh both versions of the guide. Shipping release builds
disable hot reload.

For an optimized Web build ready for packaging, keep the originals and
generate Brotli and gzip variants of every Wasm module.

```sh
./pax-website/pax build --target web --release --precompress
```

### Publish the website to staging

From the root of a Pax checkout or linked worktree with the repository's
Node version active, build and publish to **staging.pax.dev** in one command.

```sh
./pax-website/deploy.staging.sh --publish
```

### Publish the website to production

To build the current checkout and publish directly to **www.pax.dev**, run
the production launcher from the same location.

```sh
./pax-website/deploy.prod.sh --publish
```

Production runs its own release build using the worktree's Cargo cache.
It never reads staging state or checks for a staging deployment.

### How both launchers work

With no arguments or `--dry-run`, either launcher validates the existing
`pax-website/.pax/build/release/web/` offline. To select an existing build
explicitly, use `--web-dir`. With `--publish`, this option skips the website
build and deploys the selected files.

```sh
./pax-website/deploy.prod.sh --dry-run
./pax-website/deploy.staging.sh --publish --web-dir /path/to/release/web
```

A normal `--publish` builds the checkout's `pax-cli`, checks for Brotli
verification support and uses that CLI to build a Web release with
`--precompress`. A failed build stops the deployment. The launcher honors
`PAX_WASM_BINDGEN` or looks for the website's resolved version on `PATH` and
in versioned wasm-pack installation directories. Node checks the compressed
files against the originals before any upload.

Keep the private `pax-infra` checkout beside the **main** Pax checkout.
All linked worktrees share that location. Initialize Terraform and make the
selected site's state available to `pax-infra/with-site`. Configure the AWS
CLI's `pax` profile. Set `PAX_INFRA_DIR` for another infrastructure checkout
or `PAX_CLI` for a compatible CLI to use for both building and verification.

Setting the selected distribution ID bypasses infrastructure discovery.
Each bucket defaults to its site's hostname. The publisher checks that the
distribution serves the expected hostname from the selected S3 website
origin before writing.

| Launcher | Private helper argument | Distribution ID | Optional bucket |
| --- | --- | --- | --- |
| `deploy.staging.sh` | `staging` | `PAX_STAGING_CLOUDFRONT_DISTRIBUTION_ID` | `PAX_STAGING_S3_BUCKET` |
| `deploy.prod.sh` | `production` | `PAX_WEBSITE_CLOUDFRONT_DISTRIBUTION_ID` | `PAX_WEBSITE_S3_BUCKET` |

Each Pax route links its stylesheet, script and cartridge to the same
`/_pax/releases/v2/<content-hash>/` directory. The publisher uploads this
runtime first, including `pax-modules.json`, the Wasm modules, their
compressed variants and JS imports. It runs `pax-cli web verify --require-br`
against that HTTPS prefix before uploading public assets and route HTML.
A failed verification leaves the existing pages in place.

The homepage goes last. The publisher waits for CloudFront to invalidate
mutable paths and directory aliases, then checks the selected site's
existing blog index, header script and Wasm over HTTPS. A blog check failure
occurs after the website is live. Neither launcher deletes old releases or
uploads the independently published `blog/` and `apps/rust/` trees.

Keep the stylesheet link after the inline loader and reader article, just
before the interface script. This lets the logo and bar paint while the
stylesheet downloads. To test an upgrade, reload an existing tab normally
and check that the hero paints. A fresh tab or hero text in the DOM alone
can miss a stale stylesheet.

### Production package and Wasm delivery

To inspect an existing release **without deploying**, choose a new output
directory and run these commands. Pass `--web-dir /path/to/release/web` to
`prepare_production.py` to select output from a different directory.

```sh
python3 pax-website/tools/prepare_production.py /path/to/new-website-package
python3 pax-website/tools/publish_runtime.py /path/to/new-website-package
```

The second command prints the runtime upload plan offline. The release hash
covers the runtime files, their variants and import paths. It excludes HTML
and public assets. Missing, stale or corrupt variants fail packaging.

With Playwright and Chrome available, check the packaged exports, both edge
events, the five HTTP requests per module and the early paint on the homepage
and Paxflix. These tests use only the local package.

```sh
export PAX_TEST_SITE=/path/to/new-website-package
export PAX_CLI="$PWD/target/debug/pax-cli"
node --test pax-website/tests/wasm-delivery.test.cjs pax-website/tests/loader-paint-smoke.cjs
```

To compare a deep link with an in-app visit, serve this package locally,
set `PAX_SITE_URL` to its root URL and run the following test. It holds
Oscilloscope's module on both paths, checks the logo and bar, then releases
the request and checks for live controls and module reuse. A second test
changes the URL to Paxflix while the bootstrap downloads and verifies that
the Router opens the latest destination.

```sh
node --test pax-website/tests/route-loader-smoke.cjs
```

For split builds, the target's CloudFront function must recognize page
modules such as `split_pax_0.wasm` and shared files such as `chunk_11.wasm`.
An older function that matches only the bootstrap and application will
serve those files without compression.

Manage CloudFront in the private `pax-infra` repository. Each environment
pins its own copy of [wasm.js](infra/wasm.js). Changing this file alone
does not deploy it. Test the staging copy before promoting it to production.
Use the existing website origin for `/_pax/releases/v2/*.wasm` and keep
the behavior ahead of broader rules.
Retain the existing viewer and security settings. Disable automatic compression
and the cache policy's gzip and Brotli normalization for this behavior.
Associate [wasm.js](infra/wasm.js) as a CloudFront Function (JavaScript
runtime 2.0) on **viewer request** and **viewer response**. Leave legacy
releases, the blog and all other paths on their existing behaviors.

The request function selects the original, `.br` or `.gz` object before cache
lookup. All three representations of each module use `application/wasm` and
immutable caching.
The publisher sets `Content-Encoding` only on encoded objects. The response
function adds `Vary: Accept-Encoding` for downstream caches. The browser
always requests the original `.wasm` URL.

For a runtime-only production upload, `publish_runtime.py --publish` uses
`PAX_WEBSITE_CLOUDFRONT_DISTRIBUTION_ID` and the optional
`PAX_WEBSITE_S3_BUCKET`. It uploads and verifies only the immutable runtime.
Use `deploy.prod.sh --publish` for the complete website. Avoid a recursive
copy of the full package, which can overwrite Wasm encoding metadata.

### Website and blog analytics

Both packagers include the shared GA4 tag in each top-level website
document, including the static AI guide. The Zola blog includes it in its own
published documents. Local previews and embedded frames do not initialize it.

Analytics starts on page load at **https://www.pax.dev** and
**https://staging.pax.dev**. Stream `G-MG3GLRDHYR` receives one automatic
pageview per document. The configuration strips queries and fragments and disables
advertising and Google Signals.

To test a staging cut, open **View Source** or copy the install command. In GA4
[DebugView](https://support.google.com/analytics/answer/7201382),
look for the staging `page_view` and `view_source` or `copy_install`. Staging
sets `debug_mode: true` on the tag; production omits it. This flag alone does
not exclude staging traffic from regular reports. To keep developer traffic
out of those reports but visible in DebugView, test and then activate GA4’s
[Developer Traffic exclusion filter](https://support.google.com/analytics/answer/13296662).
The publisher does not change GA settings or publish the independently owned blog.

| Website event | When it fires | `placement` |
| --- | --- | --- |
| `copy_install` | CLI commands copied successfully | `hero` or `footer` |
| `copy_ai_prompt` | AI prompt copied successfully | `hero`, `steerable` or `footer` |
| `view_source` | A source drawer or the compact cube source sheet opened | Section identifier |

No clipboard contents, prompts, deep links, or per-frame/scroll events are passed
by the app. **Before the first analytics-enabled staging or production cut**, in GA Admin → Data streams,
turn off Enhanced Measurement (especially outbound clicks, form interactions,
and history-based pageviews) so it does not add events or capture link URLs
outside this list. Register `placement` as an event-scoped custom dimension if
you want to break down reports by hero/footer/section. Verify a homepage → demo → blog visit in DebugView and expect three pageviews.

Offline acceptance: build the production blog (`python3 pax-website-blog/blog.py build`),
then run `PAX_TEST_SITE=/path/to/new-website-package node --test pax-website/tests/analytics-smoke.cjs`
with Playwright and Chrome available. It serves the actual packaged documents
to Chrome by request interception; test visits never reach Google or production.

To preview the same hero on Apple targets, run one of these commands:

```sh
./pax-website/pax run --target macos
./pax-website/pax run --target ios --ios-device simulator
./pax-website/pax run --target ipados --ios-device simulator
```

Stop the previous CLI preview before switching targets: one project shares its
generated cartridge and interface staging directory across targets.

## Native desktop robustness workload

The complete website is the application-level acceptance workload for the alpha
Windows and Linux hosts. Build on the corresponding operating system:

```sh
pax-cli build --path pax-website --target linux --release
pax-cli build --path pax-website --target windows --release
```

Use this checkout's CLI and keep each complete `.pax/build/release/<target>/`
directory together. The optional `standalone` feature enables `bin/native.rs`,
which initializes the website directly through `pax-kit`. Native CLI builds
select this binary; Cargo's default `run` binary remains the development wrapper.
A successful build is not full-site acceptance. Qualification
includes the rotating hero and native text, wide/narrow resizing, every page
section, source drawers and selection, calculator controls, device recordings,
standalone Paxflix, gallery motion, and independent parent/nested scrolling. Source drawers
require selectable styled code; replacing them with plain text would not qualify
the intended experience. The desktop cartridge normalizes that markup into styled
runs for the native host; both parts of the package must support the
[desktop rich-text subset](../pax-docs/book/src/text-fonts-images.md#markdown-content).

The website and its runnable calculator/Paxflix dependencies use automatic
[package-qualified native exports](../pax-docs/book/src/targets-build-deploy.md#entry-and-mounting).
The embedded examples remain in the workload; native packaging selects the
website's entry points without changing those libraries.

Measure process startup separately from compilation, then stationary animation,
first traversal and repeat traversal at a recorded viewport size. Paxflix retains
visited rows, and the gallery retains its largest valid projection window, so
first-visit allocation growth needs a repeat traversal before interpreting it as
a leak. Record CPU time, host timing, memory and normal shutdown independently;
remote-desktop stream FPS is not application presentation FPS. The
[Linux probe](../tests/src/native-platform-probes/linux/README.md#website-application-workload)
records this initial baseline. The focused native-control, IME and snapping
fixtures remain necessary: the website's gallery cards illustrate some features
without exercising their underlying platform integration.

Debug and release outputs live in `.pax/build/debug/web/` and
`.pax/build/release/web/` beneath this directory. Generated `.pax/`, `target/`,
`Cargo.lock`, AI-primer HTML, and staged blog previews stay untracked.

The hero uses `AnimatedPaxLogo` from `pax-std` through the `pax_kit` re-export.
Its website-local `SiteLogo` wrapper carries the new radiance treatment and fits
the artwork into its hero home or the navigation's smaller container. View Source
includes the site logo wrapper and the animated logo template.
The navigation uses a fixed `Group` with an opaque vertical slide instead of
group opacity. A centered, island-sized Scroller with no scroll range clips the
slide at the island’s top edge and keeps the logo, pill-shaped Get Started action,
and links together. The page stays visible and interactive in the gutters.
Only the top safe-area inset receives a separate native backplate for Safari’s status icons.
The hero and nav each keep a `SiteLogo` mounted in their own rendering contexts.
The full transition between them takes 360 ms. Reversing midway retraces
the same motion from the current pose. The hidden clip is parked
outside the viewport so it cannot intercept clicks. The homepage
includes the parked navigation in its initial mount so its links and Get Started
action are ready for the first scroll. Native buttons mount only as the
bar slides into view, keeping them out of the tab order while the bar is hidden.
Below 760px of available width the logo and Get Started flank a folding menu
button. Docs, GitHub, and Follow stack below the island. Closing the menu, tapping
outside it, pressing Escape or crossing back into desktop layout removes the rows.
Only a full-screen source sheet hides the nav, including during its exit animation.
With an inline drawer open, the nav still appears as the hero scrolls away.
The homepage starts without a reserved nav gap;
other routes keep their nav-sized inset and static logo.

## Homepage content

The page opens with the two-line heading “Build creative/native/portable/eye-catching
user interfaces,” followed by the Pax/Rust introduction and the install snippet.
The Get started section lists individual targets. Windows, Linux, and Android carry inline “(alpha)”
labels; the other targets are unmarked. As platform support evolves,
check the release's target availability before publishing. The shared CLI-first
snippet appears in both the hero and closing CTA, with AI onboarding in a
secondary tab.

“A declarative language for interactive graphics” follows the hero, pairing a real
template with its live result and explaining the Rust/Pax boundary. The
[device carousel](#device-carousel) accompanies “One codebase, many devices” and
brings each of seven devices to the foreground in turn. The toolkit
carousel precedes the reusable-component section.
“A love letter to the pixel” introduces the project's open-source mission.
The acrostic frames the closing CTA with setup instructions and links to the docs,
GitHub, blog, community and platform support.

The [black sateen curtain](../examples/fixtures/curtain-panel/README.md) fills
the hero behind the logo, headline, actions and install snippet, down to the
bottom rule. The space below the install snippet matches the 62px gap from
the CTA buttons to the top of the snippet box. The hero's `LightFrame` contains
the cloth and the buttons.
A neutral strip light follows the logo's reveal and idle sweep across the hero.
The 900px strip sits 340px above the stage with a 2300px falloff radius so
several cloth folds catch it at once. The View Source tab is solid white
in dark mode and pale glass in light mode.
The `.hero_sweep` settings bind the same artwork-space position and brightness
to both components. The curtain maps that position onto its own width and height,
while the logo uses it directly for its `Radiance` projection. The GPU cloth pass
runs at half resolution and samples its declared solid color. Its clock pauses
when less than 20% of the curtain's viewable height remains and resumes from
the held pose at 25%. This keeps the faded hem from repainting the page while
the cube animates. CPU rendering uses the plain cloth color.
Only the curtain’s bottom edge fades; the hero copy and controls sit above it.

The language introduction and Increment Cube share the page theme and gutters.
See [Increment Cube and language section](#increment-cube-and-language-section)
for the folding panel and compact layout.
“Exquisitely steerable” follows the toolkit carousel. One timed sequence edits the
canvas while the heading or prompt area is in view. Eight handles select the
target before each edit. The message field stays between the two paragraphs
and the starter, leaving the heading and color picker accessible on phones.
The layout reserves room for the enlarged heading and its subtitle so the
paragraphs and controls stay in place as the letters appear and grow.
The field grows upward as its text wraps, keeping the arrow at the bottom
and the same line breaks as the blue bubble lifts away. The heading grows,
takes on the hero’s Signac pigment and catches a gold foil reflection. Between heading
edits the canvas gains a snakeskin background and a Japanese subtitle. GPU rendering
also adds a wave of depth behind the letter faces. The heading’s visible left
edge lines up with the starter label at both sizes. Its upper-left ink corner
stays fixed through each material change. An overhead strip light shades the front
faces and sidewalls of the gold letters. The subtitle and adjacent tint swatch acquire the
same handles as soon as they appear. Opening the picker pauses the sequence while
you edit the material. “Back to the original.” restores the ink, size, background
and near-black tint and removes both added elements. The heading stays selectable through
every material change. The layout reserves the enlarged heading and a double
paragraph gap for the Japanese subtitle and picker, so the copy stays still.
The message field reserves room for the sent bubble and has a 34px gap to
the starter. The page scrolls freely.
Software rendering and reduced motion show the finished canvas with stationary
foil, the sent picker command and an operable picker. On CPU the swatch changes
the solid canvas color instead of the snakeskin shader.

The “Coming soon: Pax Portal” announcement types its heading into an empty
selection centered over the button. The heading stays centered as the selection expands and
“Turn it neon” lights two hand-drawn runs of tubing and traces the underline.
The paragraph and its selection grow from the same centerline. At the column
width the selection grows downward and each wrapped line stays centered.
The layout reserves all three rows from the start. Once the paragraph is
complete, the white button begins drawing from its upper-left corner. The label appears letter by letter.
On GPU, “Add some glass bricks and lights.” reveals the
[glass-bricks fixture](../examples/fixtures/glass-bricks/README.md) with dim
roaming backlights. “Encourage engagement” fades away with the composer.
Peeking eyes, a ringing bell and an orbiting comet keep cycling around the
fixed, tappable button. The comet crosses its upper-left edge and passes
behind its lower-right edge. A single GPU pass draws the star, fading trail
and pill cutout. On CPU the plain heading, paragraph and working button
appear immediately, without the editing sequence or moving accents.
The entrance runs once and motion pauses out
of view or while the dialog is open. Reduced motion shows the completed
scene with stationary lights and no composer or moving accents.

GET NOTIFIED and the navigation’s Follow action open
**Stay in the loop** with Blog, YouTube, Discord and GitHub. The embedded blog header opens the dialog on
the main site at `/?updates`. Close dismisses it. Keyboard focus management is deferred.

“One codebase, many devices” leaves the page shell visible behind the carousel
in both themes. Keep the section transparent so an empty area can clear
without copying another full tile.
The footer links reuse the hero’s sateen curtain and idle strip
light.

The `ModularityRain` backdrop is available for reuse but is not mounted.

The pink button triggers the language demo. The outer native scroller resets it
on departure and drives the toolkit reveal.
`scroll_story.rs` accounts for the measured heights of earlier sections,
including reflow when the source drawer opens. The device ring turns on
its own clock and never changes the measured chapter height.

On GPU the hero and setup panel pair a solid white button with a glass
button. Dark mode puts blue-black glass under GitHub. Light mode puts
pale glass under the primary action and the navigation’s Get Started
button, with dark labels and icons. GET NOTIFIED stays solid white.
The solid face uses an opaque gradient with a shaded lower edge.
Hovering or holding a touch darkens light faces and brightens dark ones.
The labels and GitHub icon pass pointer hits to the link in `WaveAction`.
CPU rendering and the embedded blog header keep the painted fallback.

View Source uses the same white fill or pale `source_tab_glass_tint`.
The pointed edge folds into a notch when the viewer opens. The native
button owns the label, keyboard focus and activation.

The sticky logo's 12-second light sweep samples a 30 Hz clock.
During page scrolling, a manual swipe through the feature gallery or
active iPhone device-carousel animation, the sticky logo light, animated
gallery studies, acrostic's idle light and footer curtain hold their current
phase. They resume 150 ms after motion stops. The gallery's automatic
movement does not pause them. Reduced motion freezes the sticky logo
light while the pointer light can still move.
The GitHub icon's official source is
recorded alongside the asset in `assets/branding/`.
On the Web GPU path the navigation island, language and device cards,
love letter and Get Started panel all use clear glass. Light mode pairs
a warm ivory tint with dark text, including the prompt and code snippets.
In dark mode the navigation island uses half the charcoal tint of the cards
so more of the page shows through.
The cards compensate for the shader’s reserved share of transmitted light.
The glass sits in an island-sized, non-scrolling pane above the page. The
foreground pane keeps the logo and links out of the browser’s backdrop filter.
The cards fit the rounded Frame. At the rim a narrow reflection lets
more of the backdrop color through the tint, as it does on dark buttons.
Living Quilt remains independently runnable in `examples/living-quilt/`; neither
it nor the `pax-logo` harness is a website dependency. Cargo dependency paths
and favicon paths are relative to this manifest; Rust `include_str!` paths are
relative to their source file.

The navigation sits above scrolling content inside the homepage route so the
Router loader covers it during navigation. As the logo's
reserved home reaches the nav boundary, the hero logo shrinks and rocks upward
offscreen. The nav slides down, and its finished-logo twin enters from the left,
rocking level and shrinking to nav size. The two edge crossings overlap slightly;
scrolling back reverses the same choreography. `logo_portal.rs` defines the shared
phase ranges. No node or shader capture transfers between canvas contexts.
The [hero](src/hero_section.rs) uses the stationary home to measure how
far the logo needs to travel. A separate `ctx.watch` docks
the logo when its home reaches the nav boundary. Returning requires more
than 24px of clearance, so a small reversal keeps the logo docked.
If the compact home already overlaps the future nav, departure waits for 32px of
scroll. Animated transforms leave the reserved home and section layout unchanged.

The centered island measures 474 × 52px on desktop, 14px below the safe top.
The space between the logo and Docs matches the other link labels; Get Started
stays inset 6px from the right edge. Below 760px, the island shows just the
logo, menu button, and Get Started in at most 232 × 48px, with an 8px top gap and at
least 10px on either side. Pages without a hero show the static `NavLogo`.
On first reveal, the logo starts unfurling
after its layout height has been stable for 100 ms, including on slower displays.
If the layout keeps changing, the intro starts after five seconds.
The hero logo replays on a scroll
return from the nav. A return holds the intro's initial pose during the portal
trip, then replays the full unfurl and lighting sequence once the hero home is
reached. Departures into the nav and hiding it for a full-screen source sheet do not trigger the
intro; reversing an unfinished return cancels it. Clicking or tapping the hero logo
replays only the unfurl and light sweep. Switching appearance keeps the page in place
and rewinds the hero logo. After 100 ms of stable frames
(or 900 ms on a persistently slow device), the logo unfurls, the curtain light sweeps, and
the headline writes “creative” again. A switch from the footer or standalone Paxflix
waits until the hero is back in view; repeated switches queue only one replay. The nav twin uses the completed logo and the
same slow 12-second Radiance sweep as the hero, without replaying its intro.
Its light follows the site's idle clock independently of the offscreen hero.
On GPU, it updates only while the nav twin is entering, docked or leaving.
Hidden navigation and CPU rendering do not run this light tick.
This is a website
motion-design workaround, not a fix for the deferred foreground-compositing
limitation in PAX-1041.

The HTML background uses `package.metadata.pax.web.background_color` to match
the loader's black backdrop, including under translucent mobile browser chrome.
The document stays black through the Router's handoff on direct visits and
later navigations, even with a saved light theme. Once the document outlet
reports `active`, the background follows the site's charcoal or ivory canvas.
This keeps Safari's collapsing toolbar from exposing a strip of another color.

The inline Pax logo and bar can paint on a literal page URL while the
bootstrap loads. The live `LoaderPax` takes over when its first frame is
ready. `<Router split=true preflight=120ms>` keeps the real website root,
state and loader available while the browser fetches the matched page.
For instance, opening `/oscilloscope/` skips the Home and Paxflix modules.
Modules shared across demos install once per runtime. The source drawer
uses the current page's source.

The `/` route allows up to 1,280 ms of nearby preflight after the visible
layout is ready. Paxflix allows 640 ms. Other routes inherit up to 120 ms.
These are ceilings on useful work for every visit. Preparation can finish
early and a single step can overrun the allowance. Controls in the new
page start accepting input after the 250 ms exit. Keep any future change
to these settings in the [Router template](src/lib.pax).
See [loading a route](../pax-docs/book/src/routing.md#preparing-a-destination).

The single-threaded Web build of the full site grows its Wasm heap in
1 MiB increments. This reduces repeated memory growth while the loader and
application create their initial trees. If an allocation fails, the allocator
retries with 64 KiB increments and keeps that smaller setting. The heap grows
on demand and retains its high-water mark for the life of the instance.
Native builds and embedded components built without the `app` feature keep
their usual allocators.

Resize and native measurement feedback temporarily pause background mounting
to settle and present the current viewport, then resume the remaining queue.
This uses the same autosize and Mask requirements as the first reveal, so those
dependencies can require work beyond the visible box. Already-admitted reactive
work still drains through the shared graph. Background admission pauses at an
internal queue threshold and drains a batch before mounting more content, reducing
the backlog inherited by late feedback. This is a soft limit: a single subtree or
resize can still enqueue enough work to delay presentation across several slices.

To compare synchronous initial mounting, remove `<LoaderPax/>`, change the
Router to `split=false`, set `yield_mount = false` under
`[package.metadata.pax.web]`, and rebuild. Changing only `yield_mount` leaves
route preparation and on-demand downloads in place. With yielded startup
and no indicator, native text can appear before artwork. Keep these settings
and viewport dimensions the same when comparing measurements. The
standalone Paxflix desktop route mounts the full 84-shelf catalogue.
The homepage uses a recording and mounts no Paxflix shelves.
Opening an example's route mounts a
single example without the homepage. See
[resumable startup](../pax-docs/book/src/how-pax-runs.md#resumable-startup-on-web).

Ordinary URLs use cooperative rendering, passive wheel input, and feature-detected
CSS box clipping for rectangular Frames. No scrolling query switches are required.
`pax_surface_trace` / `pax_scroll_perf` remain opt-in diagnostics, not rendering
policy. Native chassis retain their own scheduling; cross-platform integration
qualification is separate from this website's web smoke tests.

**Meet your Creative Toolkit** uses the [Confluence watercolor study](../examples/fixtures/watercolor/README.md).
On WGPU, the heading follows the page scroll in both directions. Pigment
travels from upper left to lower right and the first pen strokes start while
the outer washes are still spreading. The lettering reveals the theme's
background through the paint. The top gap matches the left edge of the
main cyan wash, excluding scattered droplets. The gap stays small when
the height limit leaves extra space at the sides. Below 760px the title
wraps onto three lines and the washes stack vertically.

The title and trailing wash each start with a transparent 1 × 1 logical
pixel pass at zero progress. Their first visible pigment uses the full
artboard resolution. The heading and card layout stay in place as the
paint changes size.

A second wash follows the scroll behind the cards, brightens below them
and runs to the section edge. Only the title captures the lettering mask.
The trailing wash uses solid shader inputs so WebGPU can skip allocating
and drawing an empty mask on each tile. During a slow descent, the title
wash starts when its top reaches 70% of the viewport height and the trailing
wash starts at 74%. The title eases into the first bloom. A quick flick
can start the pen up to 18% of a viewport early. While visible, each wash
takes at least 600 ms for a full sweep in either direction. Once the entire
sheet leaves the viewport, it settles to its scroll position. Returning to
the sheet starts from that position without replaying the missed strokes.
The trailing wash finishes when the bottom of the section reaches 45%
of the viewport height. Reduced motion shows the finished
artwork immediately. Card backgrounds are 80% opaque in both themes.
The 8px gap between cards matches the inset of each opaque illustration
frame. Its 7px top corners share centers with the card’s 15px corners.
The native heading remains available for selection and reader text, and
is visible on the CPU renderer.

The hero and footer each reserve 128 px for the tabs, padding and three
command lines until the snippet reports its height.
The measured height takes over as the text wraps, the visitor switches
tabs or a status message appears.

The home page reserves space for the gallery title, rail and padding before
the gallery mounts. Once its stack reports a height, the measurement takes
precedence. The gallery uses its own native-scroller-backed marquee. Card geometry
has a valid initial value and is published through the local property view before
descendants mount. All 47 authored cards are projected at startup, with one keyed
slot each, rather than mounting on first encounter during horizontal scrolling.
The shared yielded-startup scheduler handles their initialization. Each card
remains mounted until the gallery or that authored child is removed. Looping,
scroll reversal, and viewport resizing reposition the same card rather than
recycling its slot into another card. Cards keep their positions outside
the requested window; they wrap only when another occurrence is needed near
the viewport. Leaving overscan does not immediately move a trailing card to the
far end of the loop, avoiding needless geometry churn on quick reversals.
The desktop rail prepares glass and cards for up to 7,000 px of native
scrolling in either direction before the next layout update. Compact
layouts retain a 3,750 px margin to limit the number of glass surfaces.
On web, a loop recenter changes the finite native pane's origin and scroll
position together; the content-space viewport, cards, and painted tile coordinates
stay put. This avoids replacing the whole visible band at a loop boundary.
The marquee requests 34.5px/s or zero. The gallery decides when to pause
(hover, editing, reduced motion, visibility and outer-page scrolling).
On web, the host integrates that velocity at browser refresh time, preserving
fractional progress even when the browser reports whole pixels. Horizontal
wheel input or a touch anywhere on the rail, including a gutter, takes
priority. The host reports manual ownership alongside the measured offset
so the gallery can defer recentering. The Web rail starts with 131,072 CSS px
of native travel on either side, independent of card count. After release
and 600ms without further input or momentum, it recenters if at least half
that travel has been used. Only the last 8,192px at either end force a reset
during a gesture, which can interrupt native momentum. Automatic motion
resumes if the request is still nonzero. Other targets use the `@pre_render` fallback.
The internal `ScrollerHost` origin and velocity integration is web-only, not a public
cross-platform infinite-scroller API. Resize and authored content changes remain
real layout changes and may require repainting.
This preserves local demo state. The animated gallery studies mount their
clock only while visible and motion is enabled. Their illustrations stay
mounted when the clock stops. This is a bounded gallery policy, not a general-purpose
virtualization or memory-eviction policy.

With `PAX_SITE_URL` set to a local homepage preview, Playwright available
and Chrome installed, run this WebGPU check from the repository root.

```sh
node --test --test-name-pattern='the i(Phone|Pad) WebGPU policy' pax-website/tests/feature-gallery-smoke.cjs
```

Chrome emulates iPhone and iPad and counts how often successive gallery
tiles reuse a private canvas. To check Safari itself, scroll sideways quickly
in one direction on an iPhone or iPad through several repeats of the gallery, then
reverse. Check that the tab stays open and the illustrations match their
titles when you stop.

The gallery opens with a paper theater. Local perspective projection makes
the curtain travel farther than the hillside or moon without moving the site's
root camera. Next, a passenger tag swings an editable native name field through
perspective (an in-plane tilt on CPU). Editing holds the carousel until the
field commits. A moon carries a mesh anchor across a postcard (a linear sky
on CPU), and a cuckoo clock uses mount and exit timelines to send out its bird.

Tap or click the envelope to stamp a wax seal. The illustration maps the
pointer to local coordinates as the card moves and scales. On the envelope
and the passenger tag, only the area below the artwork links to documentation.

A sailboat and a quay clock borrow one reactive tide level from a component
store. Three typewriter keys share a playhead but return on Linear, OutQuad
and OutBack curves. Moving a visible artboard doesn't restart its clock;
returning from offscreen starts a fresh time interval. The animated studies
hold a still pose for reduced motion.

Two clock hands sweep through the same angle around different anchors;
paired film mounts show the same photograph with `ImageFit::Fit` and
`ImageFit::Paint`. Three coat-check tickets reorder in a keyed loop; the punched
ticket keeps its local state. A projector uses `slot(index)` to display three
caller-supplied slides. A terminal sign illustrates 3D router transitions with two
live cuboid faces (a flat slide on CPU). Its route label is local: the demo never
navigates the site. The stopwatch moves between two illustrated docks without
losing a beat. Two trains diagram request replacement without starting timers
or network requests.

The scrolling study moves exactly one tile to illustrate snapping. Three keyed
books reflow on a shelf, the race plate switches ordered classes, and a deli
receipt sizes its paper around its order. The pinball table illustrates a
template edit without restarting the game. The coins and jeweler’s trays use
unlit paint to illustrate material and light response without lighting the rail.
The locket, windmill source drawer, mixing desk and map are illustrations:
they neither open a picker nor take over the visitor’s pointer or touch.
The routing dollhouse changes its illustrated address without navigating the
site. The letterpress prints the same two text samples using the site's bundled
Manrope and IBM Plex Mono fonts. Both use the visible study's existing clock.

The paperclip proof uses editable geometry ejected from `assets/gallery/paperclip.svg`.
The moon finder binds one `Image.source` to three local plates; the shop sign
rings a silent bell through a property subscription. The duck pond and ticket
punch are illustrations: they neither call the scene inspector nor modify
browser history.

Card allocation waits for positive, finite card and viewport dimensions. The
mounted set changes only when authored children change, not when scrolling.
To absorb fast swipes between layout updates, the rail positions a third of
its spare cards ahead of the viewport in each direction. The remaining cards
keep their positions until needed, so reversing direction rarely moves a slot.
This changes placement, not how many cards mount or animate. Rails shorter
than the viewport display once without looping or projecting the same child into
multiple slots. Eager mounting does not eagerly rasterize the entire rail:
offscreen drawing and surface preparation remain the renderer's responsibility.

The gallery and idle effects [watch the page position](src/site_theme.rs).
Mounting at a restored offset leaves them running. Movement, including
momentum, pauses the automatic march until 150 ms after the last change.
Hover, touch, and manual-scroll pauses still apply independently.
Editing the passenger tag holds the rail until the change is committed.
Reduced motion disables the automatic march.
Manual horizontal scrolling stays available while the page moves, and resuming
the march does not catch up for time spent paused.

Carousel vector fills and outlines explicitly use `Material::unlit()`; empty
hit surfaces have no paint. The material and scoped-lighting cards are labeled
illustrations, using authored gradients (silver and sea-glass tones on paper) and a moving position marker
instead of live lights. This avoids lighting-dependent tile invalidation from
the shell's strip/pointer lights and removes the cards' local light emitters;
it does not eliminate the rail's animation, layout, or compositing work.

The full-bleed rail fades into the page ink over twice each content gutter (12% on
desktop, 48px below 760px). Two non-interactive `NativeImage` overlays use
`assets/branding/carousel-edge-fade.svg` or its light variant, mirrored on
the right, outside the horizontal scroll host. Their vertical masks taper
into the wash above and below the cards. On web this preserves per-pixel alpha over both native
text and rendered scroller content; a canvas gradient's native coverage estimate
would flatten that fade. The image follows `SiteTheme::ink(light_mode)` in both palettes; keep the
asset aligned if the page background changes. These decorations do not change
scroll capture, card hit targets, or the marquee's mounting policy.

The favicon, square logo and wide social preview use the current signboard artwork from
`pax-std/src/drawing/pax_logo/pax-logo.svg`, in the site's paper-on-ink palette.
Their checked-in exports live in `assets/branding/`; the ICO contains 16, 32,
48, and 64px sizes. Regenerate the icons with ImageMagick and the 1200 × 630px
link preview with Playwright and Chrome after changing the logo, palette or type:

```sh
bash pax-website/tools/render-brand-icons.sh
node pax-website/tools/render-social-card.cjs
```

Ordinary website builds need no image conversion tools. The favicon is emitted
as `/pax-favicon.ico`, independently of the legacy macOS app icon.

## Website and blog boundary

`SiteHeader` in `src/site_header.{rs,pax}` owns the shared navigation visuals
and links. `SiteShell` retains the homepage's portal-logo twin and
scroll-driven positioning around it. The static blog's separate
`pax-website-blog/header` runnable imports this exact component through a local Cargo
dependency on the website; there is no copied Pax header or separate component
library. Its dependency disables the default `app` feature, excluding the website
runnable, route loader, non-header modules, optional demo dependencies, and
`pax-kit/shaders`. Default website builds still enable all of those. Keep
header-only dependencies in `SiteHeader`, `NavLogo`, and `SiteTheme`; new
website-only modules and dependencies belong behind `app`. Rebuild both bundles after
shared-header source changes. The blog uses
an ordinary HTML article with an independently mounted header and HTML navigation
fallback; see the [blog workflow](../pax-website-blog/README.md#shared-pax-header).

The website declares `/blog`, `/ai`, `/ai.md`, `/apps/rust`, `/calculator`,
`/art`, `/circuit-board`, `/redo`, and `/living-quilt` as `server_owned_prefixes`.
Navigating to these paths loads a server document instead of a Pax client route.
The blog and the [scrollable Rust app](../pax-film/README.md#web-release)
are published separately. The literal `/ai` route in `src/lib.pax`
renders `public/ai.md` into the packaged `ai/index.html`. If an older checkout
still has the generated `public/ai/index.html`, remove that generated copy
before building.
The Markdown is the canonical AI onboarding guide. Its HTML version uses
semantic headings, links, lists, and code blocks, works without JavaScript,
and links to the raw `/ai.md` source. Keep commands and target caveats aligned
with the version-matched CLI documentation; do not duplicate a separate guide
in the website component.

The hero, Exquisitely steerable and bottom Get started sections share the
`GetStarted` card. The hero and footer default to CLI commands and offer a
**With AI** tab. Exquisitely steerable shows the AI prompt directly.

Each card draws one of 25 app ideas from `ai_prompt.rs` on mount. Resizing,
scrolling and switching tabs preserve that choice. **New Idea** replaces the
current idea with a different one. The adjacent clipboard button copies the
full prompt for use in Codex, Claude Code or another coding agent. Both the
prompt and the bottom section link to the production guide at `/ai/`.

The clipboard button shows a tooltip on hover or touch. Both tabs use
`NodeContext::write_clipboard_text` and report success only after confirmation.
The text remains selectable if the browser blocks clipboard access.

To check the separate blog locally, follow its setup instructions, start the
website, and use the website's printed port:

```sh
python3 pax-website-blog/blog.py stage --port <website-port>
```

This is a draft preview, generated into `pax-website/public/blog/`. It is not
production output. Remove it before a website release intended for publication:

```sh
python3 pax-website-blog/blog.py unstage
python3 pax-website-blog/blog.py build
```

The second command independently builds production blog files, excluding drafts,
into `pax-website-blog/public/`. Neither command deploys anything. Website publication
must exclude `blog` and `blog/*` from root uploads, including deletion, while blog
uploads remain scoped to `s3://www.pax.dev/blog/`. The publisher and production
acceptance are still pending; see the [hosting handoff](../pax-website-blog/infra/README.md).

The website's source is inspected in the running site, not through the CLI's
bundled `examples/` catalog. After moving or changing reusable examples, refresh
that separate snapshot with `python3 scripts/sync-docs-examples.py`.

<a id="paxflix-showcase"></a>

## Device carousel

On desktop the [device carousel](src/device_carousel.pax) fills the right
75% of the section. The text occupies a third of the width starting at the
page gutter. Its [glass panel](src/charcoal_panel.pax) extends 2% of the
section width past the text on each side. The left and right fades cover 30% and 8.5% of the stage,
respectively, in front of the full sweep of the laptop decks. The fades
and step buttons stay fixed to the stage as the devices scroll. The fades
use `LayoutRole::Breakout` to keep the gallery at the same scroll position
when the carousel mounts and unmounts.

On mobile the heading and paragraphs sit directly on the page background,
with the full-width device stage between them. The text follows the page
theme. While the pink Demo button's example is open, the mobile stage keeps
tracking proximity but releases its devices and video players even if they
were already entering or leaving.

The devices descend in a randomly staggered order over 960 ms and rise
out over 580 ms. Reversing partway retraces their motion. On mobile the
descent starts when 45% of the stage is visible and reverses below 32%.
The first tablet enters just right of center so the previous device can
drop alongside it. On desktop the devices enter through a top fade at
70% visibility in the reading area and leave below 50%. The first 96 ms
run before the Scroller, devices and players mount, so a quick pass can
skip that work.

Autoplay starts after landing with 70% of the stage in the reading area.
On mobile it also waits for 150 ms of quiet after vertical page scrolling.
Playback pauses below 50%. The [carousel](src/device_carousel.rs) watches
the visible fraction of the stationary stage, measured against the height
that fits below the nav and above the bottom inset. A first sample at 75%
starts the entrance. At 60% the stage keeps its previous state, initially
closed on desktop. Leaving the viewport releases the entire rail.

Swipe horizontally on a screen or in a gap, or use a trackpad. The
[carousel clock](src/device_carousel.rs) normally brings a device through
center every 3.76 seconds. Horizontal travel speeds it up in either
direction to at most 7.5× that rate, about 0.50 seconds per device.
The browser handles momentum after release. Half the native travel
contributes to the device motion, smoothed with a 65 ms time constant.
The speed limit discards excess travel. As native deltas taper off, the
carousel eases back to autoplay in place without snapping. Hovering keeps
the same cadence and vertical swipes scroll the page.

The native input rail carries the front-facing screen link and a transparent
hit area for the gaps. Tap the screen to open the live example in the same
tab. The devices and recordings render on a separate, stationary surface
so the browser can move the rail without pulling the artwork along with it.

On desktop, device centers are half a stage width apart. On mobile they
are 82% of the stage width apart so a folding laptop clears the next
device without shrinking the featured screen or changing the cadence.
The ring mounts at most three enclosures on desktop and two on mobile.
The incoming hardware mounts just beyond the edge before it comes into view.
The [hardware](src/showcase_device.pax) uses beveled path extrusions on
WebGPU and flat silhouettes on CPU. The laptop decks hinge independently
of the displays. Each screen shares its enclosure's three-axis rotation
but stays parallel to the viewport for the middle of its pass. The center of
this face-on interval falls at 58% of the stage width on desktop and 54.5%
on mobile, giving the longer fade behind the desktop copy more room.

Each keyboard, hinge and palm rest is drawn as one transparent texture on
the moving deck. To update the artwork, run
`node pax-website/tools/render-device-decks.cjs` from the repository root
with Playwright, Chrome and ImageMagick available. The generated
`assets/branding/deck-*.png` files are prefiltered for the shallow viewing
angle; stretch each across the full deck.

Paxflix and CircuitBoard run edge to edge in matching 4:3 tablet frames.
CircuitBoard fits the narrower recording against its own background color.
The Windows laptop has a 16:10 display: its wide instrument fills the
app window on the [desktop](assets/branding/windows-desktop.svg), not the
entire display. The Linux laptop frames Living Quilt below a
[GNOME-style header](assets/branding/linux-header.svg). Posters and videos
use the same bounds.

The homepage never mounts the live Paxflix catalog. The cinema tablet
opens the interactive `/paxflix/` route. On iPhone
Web that route uses `window_cards=true` to mount only the visible and nearby
columns in each of its 84 rows. Each row retains its own scroll position.

The incoming player mounts behind the device before it turns toward the
viewer. Only a front-facing screen plays. The outgoing player pauses and
hides as it turns away, then unmounts after the next screen faces forward
(about 450 ms later during autoplay). At most two players exist at once. All players
unmount when the slide-out finishes or the stage leaves the viewport.
Paxflix and CircuitBoard load only the current theme’s recording and
matching poster. CPU rendering, reduced motion and non-Web targets use a
single linked JPEG. Here swipes track travel directly and the arrows step
through all seven examples without requesting the carousel videos.

| Recording | Device | Live example |
| --- | --- | --- |
| Paxflix | iPadOS tablet | `/paxflix/` |
| Calculator | iOS phone | `/calculator/` |
| Let software be art | macOS notebook | `/art/` |
| CircuitBoard | Full-screen WebAssembly app on tablet | `/circuit-board/` |
| Oscilloscope | Windows laptop | `/oscilloscope/` |
| Redo | Android phone | `/redo/` |
| Living Quilt | Linux laptop | `/living-quilt/` |

The [recordings](assets/devices/) have no audio tracks. To refresh the
tablet and Circuit Board, use Chrome, Playwright and FFmpeg with libx264.
Start local Web previews of the website and `examples/fixtures/circuit-board`.
From the repo root, use a fresh output directory for each command:

```sh
node pax-website/tools/capture_device_loops.cjs tablet "$PAX_SITE_URL" /tmp/pax-tablet
node pax-website/tools/capture_device_loops.cjs circuit-light "$CIRCUIT_URL" /tmp/pax-board-light
```

For the dark recording, change just the backdrop rectangle in the
[fixture root](../examples/fixtures/circuit-board/src/lib.pax) to `fill=BLACK`.
Keep the board's own lighting the same so the traces remain readable.
After the preview updates, run the following command and restore the light
backdrop. The circuit targets select output names, not the fixture's colors.

```sh
node pax-website/tools/capture_device_loops.cjs circuit "$CIRCUIT_URL" /tmp/pax-board
```

The [capture tool](tools/capture_device_loops.cjs) excludes the standalone
demo toolbar from the tablet recording and samples 30 frames per
second of animation, waiting for two matching paints at each step. The
catalog scrolls 1,520 pixels down, opens the Paper Moons detail panel,
dismisses it and returns to the top. Both eight-second loops exclude the
route header. Playwright advances the GPU board’s clock through one
ten-second rock (±24°). A repeated board frame stops the capture instead of
padding a missed deadline. Check the posters, motion and seams
before copying the MP4/JPEG pairs to `pax-website/assets/devices/`.

The Linux laptop uses a five-second 960×600 capture of
[`examples/living-quilt`](../examples/living-quilt/). Start with a ripple
already in motion and use the first frame for `quilt.jpg`. The tile choices
are random, so the clip is not a seamless loop if the pointer slows the pass.

The four remaining screens share their posters with [the film](../pax-film/README.md).
For linear playback the site does not need the film's frequent keyframes.
After updating the film, encode these copies to a fresh directory, review,
and replace only the website MP4s:

```sh
clips=$(mktemp -d)
for screen in art calculator redo scope; do
    ffmpeg -n -i "pax-film/assets/devices/$screen.mp4" -map 0:v:0 -an \
        -c:v libx264 -threads 2 -preset slow -crf 22 -pix_fmt yuv420p \
        -movflags +faststart "$clips/$screen.mp4"
done
```

### Measuring the homepage device turn

From the repository root, set `PAX_SITE_URL` to the local homepage preview.
With Playwright available to Node and Chrome installed, run each command
separately against the same build.

```sh
node pax-website/tools/profile_device_carousel.cjs
node pax-website/tools/profile_device_carousel.cjs --freeze-video
node pax-website/tools/profile_device_carousel.cjs --settled
node pax-website/tools/profile_device_carousel.cjs --settled --freeze-video
node pax-website/tools/profile_device_carousel.cjs --settled --headed
node pax-website/tools/profile_device_carousel.cjs --settled --headed --tiles
```

The profiler holds the page still for four 1.75-second samples. Headless
Chrome uses 1800 × 1043 at 2× display scale. Use `--headed` to test the
display's refresh rate in a visible window. Keep that window in front and
the pointer outside the carousel. The report includes the actual viewport,
display scale, elapsed time, animation callback intervals in milliseconds,
device or screen transform changes (`poses`), video frame counts (`videoFrames`), and
Chrome trace counts for `DrawFrame` and `DroppedFrame`. `--freeze-video` pauses
playback without removing the video layers or stopping the carousel.
The default run waits for first playback, which can overlap
with background mounting. `--settled` holds the same starting position until
the loader reports `active`. Compare runs at the same loading stage and
window mode. Divide `poses` by `screenMs / 1000` to count distinct position
updates per second while a player can be tracked across callbacks. This
does not measure frames presented by the display.

Use `--tiles` to check how much of the page redraws during the turn.
Each sample adds `tileSubmissions` for all layers, grouped by surface host,
tile ID and backing dimensions in physical pixels. For a settled sample
with a tracked screen throughout and at least one pose change, sum
`width × height × draws` for the carousel host and divide by `poses`.
Compare this estimate of submitted pixels per position update with the
visible stage area at the same display scale. Transparent clears are
counted separately. Submissions can include offscreen neighbors and
do not imply a displayed frame.

The generated `/paxflix/index.html` is a document entry into the website's
demo route. A direct link and a carousel visit use the same `LoaderPax`
and destination module. From the carousel, Paxflix and Oscilloscope open
in the same document. Input on the old screen stops during preparation.
Browser Back before handoff cancels the pending route and restores the old
screen. After handoff each new demo session starts fresh.

The full-window demo sets `disable_card_entrances=true`. Each card shows
its poster at full opacity and its captions in their final positions from the first draw.
This embed leaves pointer lighting to its host with
`inherit_pointer_light=true`. The full-window route supplies no pointer light,
so passing under a stationary pointer can trigger card hover without relighting
the surrounding artwork. On this route, desktop Firefox with WebGPU
waits for 100 ms of continuous hover before showing the badge and outline.
Cards remain clickable immediately.

The Paxflix route can use its 640 ms preflight allowance for nearby shelves
before the loader starts to fade. Posters can still arrive late if scrolling
outruns mounting or drawing.

### Benchmarking first poster exposure

From the repository root, point the benchmark at a served release build of this website.
It requires `uv`, installed Google Chrome, and hardware graphics. Use a fresh output directory for each run.

```sh
uv run --python 3.13 pax-website/tools/benchmark_paxflix_scroll.py http://127.0.0.1:8080 --output /tmp/paxflix-sweep-01 --card-entrances off
```

The benchmark launches a fresh hardware Google Chrome session at 1280 × 760 with device scale factor 2. Once at least fourteen shelf hosts exist, it films a fast vertical wheel sweep and an immediate return to an earlier shelf. A narrow ruler identifies the scroll position in Chrome’s sampled compositor frames. The recorder hides the fixed surface-inspector control so its label cannot obscure the artwork. Programmatic tile tracing stays active.

New recordings require a **120 Hz compositor clock** by default. On macOS, the runner requests a background window in a separate Chrome instance with a temporary profile. Chrome can briefly take focus. Use `--cadence native` for windowless diagnostics and record a matching headless reference set. Check the assigned compositor interval before comparing results. Other platforms use headless Chrome and must pass the same clock check when requesting 120 Hz.

The recorder traces Chrome’s renderer compositor between the first wheel dispatch and the final scroll position. In `run.json`, `cadence.intervalUs` counts the periods Chrome assigned, `beginFrames` counts distinct frame times, and `maxObservationGapMs` gives the longest unsampled interval. Qualification requires at least two frame times, all assigned periods within 8.25–8.42 ms, and no observation gap over 150 ms. A failed clock check saves the film and timing data and exits before scoring. A qualified clock establishes the frame opportunities available to the renderer. The delivered screencast frames are a separate sample of the artwork.

Use `--gesture compound` to stress first exposure and repeated high-speed reversals.
By default the compound and sustained gestures request extended Web tracing
(16,384 events and 4,096 coverage observations). A complete run requires a trace
that spans the film, with no overflow or dropped admission events. Offline
rescoring enforces the original 120 Hz requirement when requested.
By default the driver waits for all 84 shelf hosts, briefly scrolls at slow, medium and fast speeds,
then sends 22 very-fast forward inputs. It reverses at the same speed and makes two
back-and-forth trips. Each leg starts fast, eases into a glide, then accelerates
into the next turn. With a 640 px scrolling viewport, the fastest wheel deltas
are ±576 CSS px at 36 ms intervals. This route keeps the original turns
at 13,836 and 2,052 CSS px and reaches shelf 41.

```sh
uv run --python 3.13 pax-website/tools/benchmark_paxflix_scroll.py http://127.0.0.1:8080 --output /tmp/paxflix-compound-01 --gesture compound --card-entrances off
```

If Chrome’s screencast skips positions where only the bottom 12 CSS px or less
of a shelf remain visible at the top edge, try `--gesture compound-coverage`.
It shifts those targets up by one wheel unit (12 CSS px here). On the
84-shelf layout this changes nine of 172 targets. The timing, turns, visible shelves
and scoreable shelves stay the same. Individual wheel deltas and crop positions
change, so compare runs using the same gesture. Both variants require the same
entry and reversal coverage. A sample at a shifted position cannot establish what
appeared at the original position.

In the compound report, `phases` gives measured signed viewport heights per second from the first to last distinct filmed step in each phase, sampled and planned step counts, shelf-entry coverage, and the first frame with a poster mismatch. `coverage.reversals` lists the incoming and outgoing wheel deltas and frame coverage at each turn. `visits` tracks a shelf across speed changes and across a turn if it stays visible. For repeated visits in either direction, `seenBeforeExit` identifies posters recognized before their shelf was filmed fully outside the viewport between visits.

An entry score requires samples at the first scoreable step and its predecessor within two input intervals. A missed or ambiguous entry has a null score. An individual crop with too little reference texture also scores null. An incomplete report retains the observed crop scores in `film.json`. A complete report can contain visible failures. Review full frames for clipped edges, captions, and small patches of missing artwork that can leave a poster recognizable.

Use `--gesture sustained` to check scrolling while Chrome keeps delivering input
between the usual wheel steps. It sends one synthetic mouse scroll per phase
along the compound route. Each phase uses its average speed, including the
glide. There can be a short pause between commands. This is a separate
diagnostic for sustained motion. Use the same gesture for both sides of a
comparison and check the turns on a physical trackpad as well.

```sh
uv run --python 3.13 pax-website/tools/benchmark_paxflix_scroll.py http://127.0.0.1:8080 --output /tmp/paxflix-sustained-01 --gesture sustained --card-entrances off
```

Use `--gesture sustained-full` to reach all 84 shelves. It extends only the
very-fast portions of the same 16 phases. The four reversals alternate
between 28,812 and 2,052 CSS px. This plans 392 visits instead of the
shorter route's 177. Compare like gestures and start modes. The longer
recording can overflow the bounded surface trace. Use `--visual-only`
for a first look at poster visibility without surface tracing.

```sh
uv run --python 3.13 pax-website/tools/benchmark_paxflix_scroll.py http://127.0.0.1:8080 --output /tmp/paxflix-full-01 --gesture sustained-full --visual-only --card-entrances off
```

For any sustained gesture, add `--pointer card` to move the mouse once
and scroll where posters pass under it. Use `--pointer gutter` to
move the mouse without hovering over a card. Each phase uses the same
point, recorded in `run.json` and `report.json` under `pointer`. At 1280 × 760
these points are (805, 380) and (28, 380) in CSS pixels. Both modes require
`--references` from a run with the default `--pointer none`, which scrolls at
(28, 380) without moving the mouse. This keeps hover effects
out of the settled reference crops. Match pointer modes when comparing builds.

In a sustained report, `coverage.badShelfSamples` counts filmed shelf appearances
with at least one mismatched poster. A shelf counts once for each sample in
which all plausible ruler positions agree on all four crop scores. Ambiguous
samples are listed separately. Each visit uses its first sampled crop, which
may be later than the first displayed frame. A scored visit's `entryTravelPx`
gives the minimum and maximum CSS pixels traveled along the route from the
first scoreable crop to that sample. For example, `[120, 122]` leaves at
least 120 pixels of motion unchecked, even if the sample matches. This
excludes the clipped edge before enough artwork is visible to score.
Unscored entries have a null range. `coverage.maxEntryTravelPx` reports the
largest upper bound separately for first entries and revisits.

Check `coverage.blackScrollEdgeFrames` for a different kind of blank. It
counts samples with a black band across the top or bottom of the scroller,
including the position ruler. The check looks for 12 consecutive CSS pixels
of near-black rows starting 4 CSS pixels inside the clip. A narrow band can
hide incoming artwork while the rest of the ruler still gives a usable
position. The poster checks still count that miss. A sample with both
edges black counts once. `coverage.unreadableBlackScrollEdgeFrames` counts
the subset with no usable ruler position. Inspect `blackScrollEdges` in
`film.json` to find the samples. The check cannot identify a cause or
recover a missing position. Unreadable frames still make the run incomplete.

A return in `priorCorrectReturn`
requires an earlier four-poster match and a filmed full exit. Check the
unscored entries, `reversals` and `maxMotionSampleGapMs` even when no samples
failed. A `diagnostic` report can miss an exact turn. It requires both route
endpoints and at least two interior samples showing unambiguous movement in
each phase. A missing endpoint, insufficient motion, unreadable frame,
unsampled visit or incomplete trace makes the report `incomplete`.

To see whether Pax surface tracing changes the result, repeat the same
sustained gesture with `--visual-only`. This keeps Chrome's clock check, the
screencast, the reference comparison and the same motion and visit checks.
It omits Pax surface tracing, so a usable report has status `visual-only`,
`coverage.traceComplete` set to false and no tile receipts. Keep visual
controls separate from traced runs. A dropped trace still fails a normal
run. Offline rescoring reads the recorded mode automatically.

```sh
uv run --python 3.13 pax-website/tools/benchmark_paxflix_scroll.py http://127.0.0.1:8080 --output /tmp/paxflix-visual-01 --gesture sustained --visual-only --card-entrances off --references /tmp/paxflix-sustained-01/references
```

The first run collects settled reference views after filming. Each shelf’s four poster interiors come from a view that covers their scoreable area. Neighboring shelves can share a view. Inspect those reference images before using them as the expected artwork. To skip the settling waits and screenshots on subsequent runs, supply that run’s reference directory.

```sh
uv run --python 3.13 pax-website/tools/benchmark_paxflix_scroll.py http://127.0.0.1:8080 --output /tmp/paxflix-sweep-02 --card-entrances off --references /tmp/paxflix-sweep-01/references
```

Use the checkout that produced the served site. Reuse checks the local Paxflix source and thumbnail fingerprints, measured layout, capture settings, Chrome mode and version, and GPU. Collect a fresh set when the intended appearance changes, including changes to rendering outside the fingerprinted files. Each run keeps its own copy for offline analysis. The scorer aligns settled shelf crops with the ruler position at each sampled pose. Older runs with per-position reference images still support `--rescore`.

To test the first scroll while shelves are still mounting, add `--start reveal`
to a compound or sustained gesture. First collect a complete 84-shelf reference
set with the default `--start shelves` and inspect the settled artwork.
Saved 42-shelf films still support `--rescore`. New recordings require fresh
references for the larger catalog.

```sh
uv run --python 3.13 pax-website/tools/benchmark_paxflix_scroll.py http://127.0.0.1:8080 --output /tmp/paxflix-reveal-01 --gesture sustained-full --start reveal --visual-only --card-entrances off --references /tmp/paxflix-full-01/references
```

Use `--gesture sustained-eager` to start scrolling quickly without the slow
lead-in. Chrome sends three bursts down, two up and two down. Each burst
steps from 6,000 to 3,000 to 1,000 CSS pixels per second in the standard
640-pixel viewport. This synthetic route covers the first 10,368 pixels.
With `--start reveal`, this gesture can begin as soon as Chrome is delivering
frames and the loader has handed off input. Other reveal gestures keep
their 140 ms screencast warmup, which can overlap the loader exit.
Compare the same route with `--start drained` to isolate mounting delays.
Keep the full route for very fast motion and reversals across the catalog.

```sh
uv run --python 3.13 pax-website/tools/benchmark_paxflix_scroll.py http://127.0.0.1:8080 --output /tmp/paxflix-eager-01 --gesture sustained-eager --start reveal --visual-only --card-entrances off --references /tmp/paxflix-full-01/references
```

With `--start reveal`, the recorder sets up the screencast as the loader
begins its exit. If the page is already active, setup starts immediately.
The recorder waits for the Router to mark `#mount > .pax-mount` as
`data-pax-loading=active` (or the standalone app overlay to hide on older
builds) before moving the optional pointer, measuring the live shelves
and dispatching the first wheel. It samples the wall
clock and page clock together at gesture start and discards frames timestamped
before the handoff. `run.json` records that count in `reveal.beforeOverlayFrames`.
A frame captured under the loader cannot establish the initial scroll position.

In `report.json`, `coverage.reveal.firstWheelAfterRevealMs` measures the delay
from observing the handoff to dispatching the first wheel, including
any remaining setup. `mountedShelves` counts the shelf hosts measured just
before dispatch. Compare runs with similar delays and mount counts. This
timing does not measure presentation.

The recorder plans the route from the cached layout and checks the live shelves
against it. It requires a partial set of at least two shelves including the initial
viewport. After filming it allows up to 60 seconds to verify all 84 positions
and check that each initial owner stayed at its original shelf. Missing or
changed geometry invalidates the run.
`run.json` retains the measurements in `reveal` for offline verification.

The default `--start shelves` can still overlap card mounting. To isolate
scrolling after mounting, use `--start drained` with either compound or
sustained gesture. The driver waits for the full-window app's mount promise
and checks both the startup queues and any deferred mount groups for
unfinished work. It checks that the counts stay unchanged through screencast
setup and saves both samples in `coverage.mounts`. This
does not guarantee that offscreen tiles have finished drawing.

```sh
uv run --python 3.13 pax-website/tools/benchmark_paxflix_scroll.py http://127.0.0.1:8080 --output /tmp/paxflix-mounted-01 --gesture sustained --start drained --card-entrances off --references /tmp/paxflix-sustained-01/references
```

Compare runs with the same start mode. All three modes use the same poster,
visit, reversal and clock checks.

Use `--card-entrances off` for the current full-window website route, or `on` when testing a build with entrances enabled. The option labels the capture. Omitting it records `unknown`.

The scorer considers a poster recognizable when its interior has more than 0.80 correlation with the settled crop and more than 30% of its settled contrast. The same criteria apply on first entry and return. The default fast sweep reports the following fields in `report.json`.

| Field | Reading |
| --- | --- |
| `exposures` | Each shelf’s recognizable poster count on its first sampled frame and at any time during that visit. Each poster records milliseconds from filmed entry to first recognition. Zero means visible on entry, and null means it missed the entire sampled visit. |
| `previouslySeenOnReturn` | Of the returning posters actually seen on the forward sweep, how many appeared immediately and how many had appeared by the end. Per-poster `seenForward` and recovery times are in the return exposure. |
| `missingAreaTimePercent` | Percentage of sampled poster-interior area × time missing in each direction. A clipped shelf contributes only its scored crop. Each frame contributes until the next sample. The existing `forwardMissingPercent` weights each scored poster equally. |
| `motionSampleGaps` | Count of intervals above the 120 Hz budget (8.33 ms) and p95 interval between recorded frames during the gesture. These measure screencast cadence. They do not measure display refresh rate or prove a missed presentation. |
| `coverage` | Decoded versus sampled frames, and shelf entries sampled at the expected first pose versus planned entries in each direction. A missing pose or unreadable ruler leaves an incomplete report with coverage and exits unsuccessfully. |

The report also retains the time from reverse wheel input until all returning posters appear. Tile submission and publication times are joined by surface ID, generation, content revision, and submission serial relative to filmed shelf exposure. These receipts identify work on a tile. The poster crops show whether its artwork reached the recording.

To recompute the frame scores and report from saved images without opening Chrome, run:

```sh
uv run --python 3.13 pax-website/tools/benchmark_paxflix_scroll.py --rescore /tmp/paxflix-sweep-01
```

The raw film, reference images, timestamps and surface trace can be reused across scorer changes. Captures made before the entrance label was introduced report `unknown`. Compare multiple runs on the same hardware, browser version and entrance setting. Include incomplete recordings alongside scores.

## Fast homepage scroll check

Serve an optimized website locally. From the repository root with Playwright
and Chrome available, use a fresh output directory for each run.

```sh
NODE_PATH=pax-film/node_modules node pax-website/tools/home-scroll.cjs http://127.0.0.1:8080/ /tmp/pax-home-pass 1200 --return --capture
NODE_PATH=pax-film/node_modules node pax-website/tools/home-scroll.cjs http://127.0.0.1:8080/ /tmp/pax-home-smooth --smooth-steps=3 --return
node --test pax-website/tests/home-scroll.test.cjs
```

The runner opens a fresh phone-sized Chrome context (440×796 at 3×), waits
for reveal and drives three consecutive decelerating flicks over 1200 ms.
It samples the end for 650 ms. Leave off `--return` to stop there. Leave off
`--capture` to measure without recording. This approximates phone geometry
and scroll offsets. It does not exercise iOS momentum or Safari's compositor.

For browser-driven smooth scrolling, replace the duration with
`--smooth-steps=N` (1–7 waypoints per leg). The browser controls travel
time. The probe requests the next waypoint when less than 12% of one
step remains. It uses the latest document height for each new goal.
With `--return` it observes the bottom for at least one animation callback,
then reverses and observes the top for 400 ms. Each leg times out after
4,750 ms. Try three and four steps on the same device.

Add `--trace` to save the engine's surface assignments, snapshot receipts,
publication waits and repairs in `trace.json` during the gesture.
See [Developer Workflow & Tools](../pax-docs/book/src/developer-workflow.md)
for how to follow a submission across batches. Tracing can run alongside
`--capture`. The runner saves the report and exits with a failure status
for an incomplete or sparse run, a truncated trace or a page error.
A successful run can still have visible gaps.

For Safari, inject [home-scroll.js](tools/home-scroll.js) in the test page,
then run `await homeScroll({duration: 1200, reverse: true})` at reveal.
Use `await homeScroll({smoothSteps: 3, reverse: true})` for the browser-driven
pass. Omit `duration` and `manual` in this mode. Set `settle` in milliseconds
to override both endpoint pauses.
For the same diagnostic events, load the page with `?pax_surface_trace=1`,
pass `trace: true` and save the returned `trace` alongside the other fields.
Use `await homeScroll({manual: true, duration: 5000})` for an actual top-to-bottom
swipe. The probe writes no scroll positions in manual mode.

For a single down-and-back gesture in Safari, start at the top and run
`await homeScroll({manual: true, reverse: true, duration: 10000, trace: true})`
on a page loaded with `?pax_surface_trace=1`. Swipe to the bottom and back
to the top within a single ten-second window. Hold still for the final
`settle` interval. Repeat on the same page after it has settled. For timing,
reload without `?pax_surface_trace=1` and omit `trace`.

The manual round trip reports `reverse: true`. The highest observed offset
ends `first` and starts `return`. Both summaries include that boundary sample,
which appears once in `samples`. A pause at the turn belongs to the return.
`top` covers the final settling interval. A missed endpoint or an extra
reversal of at least two CSS pixels makes the trip incomplete. A moving
observation gap of 100 ms or more makes it sparse. Inspect both directions
separately and repeat incomplete or sparse trips.

In `report.json`, inspect `complete`, `sparse` and each phase separately.
Compare the same `mode` (`timed`, `smooth` or `manual`) and `smoothSteps`.
The requested `duration` is `null` for smooth runs. Each phase's `durationMs`
measures elapsed time from its first DOM observation through its last.
The smooth probe also flags a pass as sparse if the page moves between
observations at least 100 ms apart.
An incomplete pass or a jump of a viewport or more leaves gaps in the evidence.
`uncovered` counts callbacks where the main canvas layer did not cover the
vertical centerline. `maxFullWidthPx` measures the largest gap spanning the
whole viewport width. `emptyViewportSamples` counts observations with no
main tile in view. `fullWidthMissingFraction` averages the fraction of viewport
height missing across the full width, weighted by scroll distance between
samples.

A gap in canvas coverage can be intentional. A fully transparent tile has
no displayed canvas after Pax clears it. Before counting a gap as an
uninitialized tile, check the trace for a `tile-cleared` event with the
same surface ID and generation, then compare the region with its settled
appearance.

Use `missingFraction` to compare layouts with different tile widths. Each
sample measures the fraction of the viewport outside all displayed main-layer
canvas rectangles, counting overlapping tiles once. For example, if the right
quarter alone is missing, `missingFraction` is 0.25 even though the centerline
and full-width checks both report no gap. Each phase weights this area by
distance traveled. Both phase fractions are `null` without movement. With
`--capture`, the runner looks for settled references for centerline gaps
first, then for side gaps larger in area than a one-CSS-pixel row across
the viewport. The report still includes smaller gaps.

Both `ms` (animation frame timestamp) and `sampledMs` (DOM observation
time) are relative to `startTime`. Use the latter to compare a sample with
a tile submission or publication in a trace.
Subtract `trace.metadata.timeOrigin` from `report.startTime + sample.sampledMs`
to get the time on the trace clock. Check `traceComplete` before matching
events. To check whether a tile was ready when the engine first needed it,
use the matching scroller's `scroll-sample` event at the entering offset.
The DOM observation can come one callback later. A gap can also fill in
a later callback with the same animation timestamp. Use these readings
to locate delays. Confirm the visible result separately, since neither
a submission nor an animation callback records a display refresh.

With a complete trace, each sample reports `sincePublicationMs`, the time
since the last recorded Pax publication, or `null` before the first one.
Tied timestamps count as published. A rounded browser clock can hide
which happened first within the same millisecond.
Compare this value on covered and uncovered samples to see whether gaps
coincide with long waits.

Each phase reports `publication` for events after its first DOM sample
through its last sample. A publication between phases still resets the
next sample’s age but belongs to neither phase’s count. Compare
`batches` with the phase’s animation callbacks to spot a busy page that
rarely publishes. Several tiles can appear in one batch. `tiles` counts
published tiles across all layers, including offscreen work and excluding
cleared tiles. `reopened`
counts batches sent back for repair. `longestPauseMs` includes the waits
at both ends of the observed interval and equals `durationMs` if nothing
published. An idle scene can legitimately have a long pause.
`maxReadyWaitMs` measures the longest wait from snapshot readiness to tile
publication, even if the snapshot was ready in an earlier phase. It is
`null` without a matching pair of events.

Inspect the corresponding images and same-offset settled
references for visible defects. Animated content can legitimately differ,
and a present tile can still be stale or transparent. The check excludes nested
carousels. Capture cadence and callback intervals do not measure display FPS.

## Desktop Chrome wheel comparison

Serve the website from this checkout on loopback. Use Chrome with hardware
WebGPU and make Playwright with `routeWebSocket` available to Node.
Run one fixture and speed per invocation from the repository root.

```sh
export PAX_SITE_URL=http://127.0.0.1:8080/
node pax-website/tools/wheel-scroll.cjs home extreme
node pax-website/tools/wheel-scroll.cjs gallery moderate
node pax-website/tools/wheel-scroll.cjs paxflix extreme
node pax-website/tools/wheel-scroll.cjs paxflix extreme --settled
node --test pax-website/tests/wheel-scroll.test.cjs
```

Each run opens a fresh 1040×888 headless Chrome page at 1× and approaches
the fixture once the loader releases input. For the gallery, use
`--eager` to cross the opening sections in one burst, then align the target using
the usual landmarks. This can expose late cards on first entry. Use
`--settled` for three seconds of idle time at the target before the sweep.
Offscreen mounting can still be in progress. Compare `startMs` (navigation
to first sample), `loadingAtStart` and `nativeLeavesAtStart` across runs.
Landmarks can appear at different times. Match `approachDeltas` (requested
vertical wheel steps before the sweep) and `releaseToWheelMs` (observed input
release to first trusted wheel event in the sweep) when comparing cold runs.
`home` scrolls the document, `gallery` travels 8,200 CSS px across the feature
cards, and `paxflix` opens the full 84-shelf catalog at `/paxflix/`.

Check the artwork separately. Full canvas coverage and all three titles
can still coincide with blank posters.

Playwright sends wheel steps of up to 70 CSS px for `moderate` or 205 for
`extreme` and immediately reverses. Paxflix turns half a step before
the bottom and reserves a step at the top to avoid passing wheel input to
the outer page. Compare measured `pxPerSecond` and `wheelEventsPerSecond`
in both directions on the same machine and build profile. The latter counts
trusted input events delivered to the page. The browser may combine steps.
`wheelTurnMs` measures the gap between the last forward and first reverse
wheel events. `motionTurnMs` measures the gap from the first sample at the
turn to the first sample moving back. Check both for pauses at the reversal.

The tool prints JSON to stdout and exits nonzero for an incomplete gesture,
a jump across the whole scoring region, a skipped title band, a page error,
or movement of the outer page by more than two CSS px during a nested sweep.
The homepage sweep must reach the bottom even if the page grows on return.
A valid run can still reveal gaps. Check `first` and `return` separately.
`missingFraction` averages
the target's uncovered canvas area by distance traveled. Native leaf counts
include offscreen elements. Each leg reports its starting view separately
in `cards.initialUnready` or `shelves.initialUncovered` and
`shelves.initialMissingTitles`. The return leg starts at the turn.

In the gallery, `cards.entries` counts card centers entering the area between
the two 12% edge fades. The tool reads the expected title order from
`src/feature_gallery.pax`. At entry, `missingTitles` counts absent
or hidden titles and `misplacedTitles` counts titles displaced horizontally
by more than two CSS px. `unreadyObservations` counts either problem across
all moving samples, including after entry. A correctly placed title cannot
establish whether the illustration or other card content has painted.

In Paxflix, `shelves` uses the final row layout to identify absent shelves.
It assumes ten cards with 16 px gaps per shelf and three full columns in
view. Each crop covers the middle 70% of a poster's width, from 12 px below
its top to 86 px above its bottom. The tool excludes gutters and the partial
fourth column. `uncoveredEntries` counts a row once if any crop lacks canvas
coverage when at least 26 CSS px of its height first appear.

`titleEntries` counts rows as their title band clears the viewport edges. Each full column needs a visible catalog title centered
inside its crop horizontally and its title band vertically. `incompleteTitles`
counts entries with a missing column, and `missingTitles` totals the missing
titles at entry. `incompleteTitleObservations` counts affected rows across
all moving samples. These DOM checks cannot verify the film assigned to
each column, poster pixels, transparency, stale artwork or display FPS.

## Homepage composition and standalone calculator

The homepage flows from the hero to the declarative-language introduction, cube,
and **One codebase, many devices** with its device carousel and Paxflix.
**Meet your Creative Toolkit** and the feature carousel precede **Exquisitely steerable**,
then the “Coming soon: Pax Portal” announcement and the open-source letter.
**Get started** contains the shared CLI-first tabbed snippet followed by the hero's Get Started and GitHub
buttons, then the footer links. The section follows the measured height of its contents.

The carousel shows a recording of the calculator. For the live example, open
`/calculator/`. It uses a generated document entry with
server-owned navigation. The full-screen layout respects the safe area and
includes a Back to Pax link. Each new demo session starts with fresh calculator state.
Application logic remains in the canonical `examples/calculator` Cargo dependency.
See the [device carousel](#device-carousel) for recording and poster refresh instructions.

## Live creative example

The laptop in the device carousel shows a recording. To play the instrument
or read its source, visit the standalone example.

`/oscilloscope/` supports direct visits and in-app navigation from the
carousel. It mounts only the oscilloscope,
provides View Source, and has a Back to Pax link.
Space Game is no longer included in the website's routes, assets, or Cargo
dependencies; its canonical standalone fixture remains in `examples/fixtures/space-game`.

All seven device examples and the [print-room poster](src/feature_gallery/feature_poster.pax)
share a [safe-area frame](src/demo_page.pax) with an `ExampleHost`. Open
**View Source** to read the running example's templates, Rust and supporting
files. The drawer uses the current site theme. Run
`pax-website/tests/standalone-source-smoke.cjs` against a built website
to check the source tabs on each route.

- `/circuit-board/` hosts the [live board](../examples/fixtures/circuit-board/README.md).
  Drag sideways to inspect the back on GPU. The CPU view is static.
- `/art/` replays the watercolor lettering from the [film](../pax-film/README.md).
  The GPU scene starts on its last frame with reduced motion. CPU uses the recorded clip.
- `/redo/` is a five-card French lesson based on the film’s phone. Tap the card
  or press **Flip** to switch languages. **Next card** advances the deck.
- `/living-quilt/` hosts [Living Quilt](../examples/living-quilt/). Tap the
  patchwork to send a ripple through the tiles.

All seven routed examples share the website's Wasm bundle. The homepage recordings
remove the live catalog’s nodes, timers and nested scrollers; they do **not**
split the initial Wasm download. Independent example
bundles would be a separate packaging improvement. Returning to the homepage
does not retain the abandoned example's application state, except where the
browser itself restores a document from its back/forward cache.

## Typography

The website, calculator controls, and `ExampleHost` UI use bundled
Manrope. The source viewer uses 14px monospace, and the setup commands use
IBM Plex Mono Regular. The calculator LCD retains its Courier-family lettering. Paxflix keeps its system Arial UI
and Georgia titles, which require no downloads. The website makes no Google Fonts
requests for these families. Manrope is also bundled in `pax-std/assets/fonts/`
for standalone ExampleHost and demo use; the identical website asset merges into
one output file. Keep these copies and their license aligned.

## Appearance

The footer link row offers a keyboard-operable **Light mode** or **Dark mode**
action, named for the appearance it switches to. The floating nav has no theme
control, and the hero logo only replays its animation. Dark is the initial appearance.
A root-owned Boolean drives the page’s `SiteTheme` settings imports, both hero
materials, source drawers, and the live Paxflix profile switch (in either direction).
On web, the same-origin preference is restored on reload and on the blog and demo routes.
A new browser profile starts dark even if the operating system uses light mode;
returning to the same local preview also restores a previously chosen appearance.
Paxflix and CircuitBoard swap between light and dark captures. Movie photography,
the other five device recordings and the standalone oscilloscope keep their original colors.

With a local build running and Playwright available, run
`PAX_SITE_URL=http://127.0.0.1:<port> node --test pax-website/tests/theme-smoke.cjs`
from the repository root to exercise hero replay, the footer link, the drawer, Paxflix, and preference persistence.
Run `pax-website/tests/paxflix-showcase-smoke.cjs` the same way to check
autonomous rotation, single-player handoff, device links, offscreen release and
the tablet in both themes with reduced motion. Serve the MP4s with HTTP byte
range support. If the devices stay on the first frame, check that a range
request for `/assets/devices/art.mp4` returns `206 Partial Content`.
With WebGPU available, run `pax-website/tests/button-rim-smoke.cjs` the same
way to check the hero CTA’s pill silhouette and the neutral edges of the
CTA and View Source tab at both wide and narrow widths.
Run `pax-website/tests/portal-smoke.cjs` to check the announcement’s prompts, spacing,
reduced motion and native button on a phone-sized viewport.

Website hosts omit their own moon/sun switch (`show_theme_toggle=false`).
Both the Solarized code palette and the source chrome follow the page. Other
ExampleHost consumers still default to light code, dark chrome and a visible switch.
Source selections and open states remain independent. Syntax accent colors stay consistent across modes.
On desktop the opaque drawer slides over a stationary preview. The preview
and its clip resize together once the drawer lands, and return to full width
before it slides closed.
The bold title takes one tab width in a 48px horizontally scrollable strip with the source files.
Hover or tap a clipped label to read through to the end; leave or tap again
to rewind. The fixed expand button opens the source over the page. Closing
it returns to the same drawer with the selected file still active.
The homepage and live examples open on a template and its Rust file, for
example `lib.pax` and `lib.rs` for Increment Cube. In `sources!`, list paired
file stems in brackets, then individual supporting files such as shaders.
The tabs use the actual filenames. “One codebase, many
devices” opens on the carousel, its motion and device geometry. Paxflix
itself is only in the standalone app’s drawer. The analytics placements are
`devices` for the carousel and `paxflix` for the app.

Below 600 logical pixels, HomePage mounts the shared `ExampleSourceViewer`
above the page Scroller at full viewport size, rather than inheriting a section's
height. `MobileSourceSheet` uses lifecycle timelines to slide it up from the
bottom in 350ms and back down in 300ms. Its opaque background moves with the
panel; a separate transparent input blocker leaves the page visible underneath.
The page and its scroll position remain mounted. Fixed navigation stays hidden
and the input blocker stays mounted through the retained exit, not just until
the open flag changes. Each section explicitly
binds its open, source-index, and theme state to both presentations, so resizing
or closing/reopening does not reset the selection or palette.
Only the selected file is syntax-highlighted; opening the viewer does not
prepare every hidden tab's source. This remains local UI state, not a URL or
browser-history entry.

Content and visual design history are archived in
[PAX-869](https://linear.app/paxdev/issue/PAX-869).

## Increment Cube and language section

On WebGPU the language section shares one redraw surface between the
introduction and the demo. The no-travel Scroller contains both the blind
and room, preserving their stacking order and keeping animated redraws off
the surrounding page tiles. The stage and its margins fit one desktop
viewport unless the copy needs more room. On narrow portrait displays
the source sits below the cube. The whole section travels with the page.
The glass card, [marquee arrow](src/marquee_arrow.wgsl) and pink button
form a row on desktop and stack in portrait, with the arrow pointing down.
With reduced motion or CPU rendering the card precedes the already-open
demo and the arrow and button are omitted.

The marquee draws all the bulbs in a single shader pass per layer.
In light mode the blind carries clear glass, fine metal rims and unlit
filaments. The live layer adds the traveling glow. In dark mode the bulbs
use smoked glass.
The [chase](src/marquee_arrow.rs) lights the nine outline columns, one every 160 ms, holds
the completed arrow for 840 ms, then lets the filaments cool together
and rests dark for 640 ms. It stops ticking offscreen. At activation,
individual bulbs flicker as the power sags. All go dark together after 400 ms.
Their sockets and the card fold with the printed headings.

[AuthoringSection](src/authoring_section.rs) stays on the introduction until
the visitor activates the pink button. Pressing only lowers the cap. Releasing
on the button or activating it from the keyboard jolts the printed panel
along the fold axis for 414 ms. The impulse starts at 8.4px amplitude
sideways on desktop and 4.8px vertically in portrait. The button also vents
[dust](src/charge_smoke.wgsl) from five fixed points along the right edge
(the bottom edge in portrait). The plumes expand into eddies. Thin pockets
clear first and the last dense wisps disperse by two seconds.
A narrow foreground Scroller lets the plumes
drift over the native source text. The surface stays mounted through the
handoff, but its width collapses to zero outside the effect so its native
scroll area cannot intercept heading selection or source controls.
The dust has a 420 ms head start
before the 4.56-second fold and turn. A cancelled press or swipe lets the
cap spring back without starting any of these effects.
The transparent native button provides the accessible name **Demo**
and handles activation, including keyboard input.
The [painted button](src/arcade_button.wgsl) uses the global pointer light
on its dished face and rounded lip. It samples [the DEMO outlines](src/demo_ink.pax)
as a texture bowed to the dish, beneath the gloss. The pink bezel, cap and
reflections fold with the headings, outside the cube's local lighting scope.

The ridges catch the light before the editor accelerates and drives
the pleats into the left wall. In a narrow portrait layout the editor rises
from below, gathering the panel into a bar that swings down from the
ceiling. After 1,350 ms of folding the editor and its clip stop moving.
The [shader](src/pleated_blind.wgsl) folds the ink
and paper together. The cube and scrollable source are outside the shader.
The heading and subtitle share layout coordinates with their printed
outlines so the selectable text stays aligned with the artwork.
The editor stops at the split and rebounds toward the clipped edge, keeping
its outer edge covered. The room extends under the editor throughout its
entrance, with charcoal walls in dark mode and ivory in light mode. Edit
the two headings in [the template](src/authoring_section.pax) and
[regenerate the printed outlines](#offline-outline-extraction) together.

The site owns the [rod artwork](src/demolition.pax) and [its motion](src/demolition.rs).
It matches the [Increment Cube example](../examples/increment-cube)'s count,
lighting and idle phase before handing off to the standalone counter.
During the last 75 ms of compression, the pleats close into a solid bar
that keeps the sheet’s color: ivory in light mode, charcoal in dark mode.
At impact the fold shader stops. The bar compresses to 82% of its
resting thickness, then grows back once against the wall. Still rigid,
it rolls a quarter turn around its long axis as it accelerates
into impact over just under a second. On desktop
it swings clockwise onto the floor. The right end takes the weight, the
left end rises, and the bar coils and springs up to the left. In portrait
the bar swings down the left wall, plants its far end at bottom left and
springs up to the right. In both layouts the bar rolls an eighth turn back
after impact and holds that angle as it crouches and turns to brushed steel.
The free end kicks up and hangs briefly before the bar pulls into a
crouch. At full compression it immediately leaps, throwing the bulge
from the planted end to the tip. The sides stay bowed until the turn into the cube.
The pounce takes 590 ms to reach the apex, followed by a full-speed drop
and a half-speed landing. The desktop
turn holds its overshoot briefly, then unwinds once through landing. The cube
squashes on landing and floats up again. The motion continues even if scrolling stops.
When only 20% of the section remains visible in either direction, the flat
sheet and pink button fade back in over 320 ms without rewinding the fold.
Once fully offscreen, the section resets immediately so the button is
ready on return. Click or tap the settled cube to roll it.
The viewer shows the actual example source, shares the site's Solarized
theme and keeps the selected file when expanded. Scroll over the source
to read it or over the cube to move through the page.

## Hero lettering

The three Manrope words in `RotatingHeadline` use checked-in Bézier outlines at
weight 800 of the [bundled font](assets/fonts/README.md). `HeroLetter` animates
one path per shaped cluster. Each path pivots around the center of its cap height.
Native assembles along short arcs, and portable presses and rebounds.
On CPU the first word is fully drawn and stays in place.
The static “Build” and “user interfaces” lines sit above the animated artwork
so its effect bounds can cross their line boxes without masking the text.
Native and portable freeze their
painted fields and fade in place on exit, reusing the assembled pixels rather
than resizing shader captures. Letter poses derive reactively from the word, ordinal, and clock, including
the retained native → portable handoff; they do not wait for a per-letter
pre-render callback. Creative keeps its EMSLeague handwriting and CMY
mesh treatment, with boundary control points moving up to 26 percentage points
and the center up to 30, while keeping the cells convex. The mesh loops every
two seconds, twice the previous morph speed.
Its stroke width is `max(1.6, font_px * 0.038) + 1.5` logical pixels.
The source drawer focuses on the headline, letter animation and logo, omitting generated outlines.
The selectable “Build” prefix occupies only its 2.75em slot, leaving the
transparent native text over the animated word available for direct selection.

Eye-catching composes frosted gradient letters with the reusable `Flashy` shader. On dark, a neutral key lights cool glass at frost strength 0.8. On light, the same key sweeps from cyan through magenta to gold over blue-violet glass at strength 0.42. The hero and docked logo use Radiance’s CMY prism in light mode. One scoped scene `LightSource` drives
both the material sheen and the shader’s narrow facet reflections; the long
starburst rays retain a shared orientation. Light depth and radius scale with
font size because scene lights measure those distances in world pixels. The facet phase stays zero, so the moving light alone triggers the
effect. The light begins moving with the letter entrance and crosses the word
in 2.2 seconds, finishing during the reading hold. Its clock freezes on pause
and while offscreen.
One 100px/em word artboard keeps spacing and capture padding proportional to
type size. Its 10px reflector spacing and seed 40 define a stable facet field;
`flare=5.0` extends the atmospheric rays and haze around those glints.
Recheck the full sweep when changing the font, word, or light path.
Native selection text stays outside the effect. The source drawer
shows the lettering that uses Flashy. This is a frosted surface treatment without
backdrop sampling or refraction. CPU retains the unlit gradient letters.
Portable uses `ImpressionistMode::Gauguin` on a field of 18 white star
trails sweeping diagonally upward. Staggered speeds, lengths, and thicknesses
create bright heads and long translucent tails; overlapping trails accumulate
alpha over a 33%-alpha white ground. The smaller brush scale preserves the
streaks, while the outer mask keeps each letter crisp.

Native uses the built-in `ImpressionistMode::Signac` treatment on six moving
radial-gradient dots (two each of cyan, magenta, and yellow) over a paper-colored
ground. The animated letter paths provide an outer alpha mask, so the filtered
colors move inside crisp letter contours. The shader is the Mask's content;
the letter group is its separate source. Brush scale follows the font size.
Both native and portable use this crisp outer letter mask. One phase drives
their paint and source motion while either word enters or holds; it stops for
the exit fade. The native selection Text stays outside both the shader and mask.

The website enables `pax-kit/shaders`, including the generic effect runtime and
WGSL validator in Wasm. This is separate from the offline font tracing; no
runtime font outlining dependency has returned. These effects require WGPU and
use one color-field capture per word, rather than one per letter. Native's radial
centers move inside fixed rectangles; portable's gradient endpoints travel
through fixed diagonal strips. Each trail clears the strip before its phase
wraps. This keeps capture dimensions stable while their source pixels change.
Letter outlines remain pretraced path geometry.

Hero timings are 80% of the original durations: 3.36-second holds, 0.72-second
handoffs, 1.28-second creative writing, and proportionally shorter letter
entrances/staggers and logo reveal. Creative's mesh uses the faster two-second
period described above. The word's clipping Frame has
`layout_role=LayoutRole::Breakout`: animated descendant bounds cannot change
the ancestor Stacker's measured height. The fixed two-line signboard and its
normal Text nodes determine the paragraph's position.

Only the hero headline and supporting text fade with page scroll. The
CLI/AI snippet anchors the timing of the staggered lines. The buttons
and snippet stay at full opacity, and the logo moves into the navigation
on its own timeline.

The hero and both watercolor washes use the same
[90 ms display filter](src/scroll_story.rs). Native scroll offsets, layout
and trigger thresholds stay exact. The hero limits a full return to
at least 400 ms. Fine outward steps remain direct and a coarse wheel notch
moves the first 20 playhead units immediately. Offscreen departures settle
immediately. Reduced motion leaves the foreground at rest.

The language introduction and “One codebase, many devices” keep their
text at full size and opacity even at the viewport edges. The device
carousel and fish still use the [visible reading area](src/reading_area.rs)
to trigger their own animations.

## Free and open source / kinetic acrostic

`OpenSourceSection` follows the Pax Portal announcement and precedes the final CTA.
It connects Pax's free-and-open-source identity with the project's
creative mission and closes with a link to the Pax repository.
Open View Source on the letter to inspect the card, seal, paper, fish and aquarium.
The Get started source includes the acrostic.

The [angelfish](src/open_source_section/fish.rs) plays on the Web.
It needs GPU rendering, motion enabled, a section at least 320px wide and
a viewport at least 650px tall. The acrostic frames the Get started panel,
which uses the original letter’s width and adapts to the selected setup
mode. Only the exposed tapes respond to taps.
The Portal animation above the aquarium and the acrostic’s idle animation
below it hold their poses when only the margins outside the reading area
are visible. A tap can still start a spin, and a spin already in progress
continues while any part of the grid is in view.

When 70% of the letter enters the reading area, the envelope opens and the card
slides out. Centered behind the card, the sheet folds into a fish in about
2.83 seconds. The fish takes on color and shrinks to swimming size as it
leaves the card. Over the next five seconds the [aquarium](src/open_source_section/aquarium.rs)
draws itself in white pencil (black in light mode). Each sketch fills with
color in turn. The floor uses the pool shader in perspective. The moving
[shafts of light](src/open_source_section/shafts.wgsl) cross the water and
backlight the coral on the same 12 Hz wave clock. The urchin stays still.

Click or tap the water once the fish swims to drop a sinking pellet.
After a catch, the fish and crab each choose the nearest remaining pellet
from their own position. They can split up or race for the same pellet.
New taps leave an active chase alone. The crab ignores food caught on the
card's upper edge. The fish beats its tail harder for longer dashes.
The crab walks sideways across the floor, turning as it moves between
the foreground and the back of the tank. Its stride follows distance
traveled. It can beat the fish to low pellets, then resumes walking from
the end of the chase. The section clips the fish and its shadow at the edges
so a dive keeps the page still. A swipe scrolls the page. Leaving the section
completely clears the pellets and returning replays the opening.
The [section](src/open_source_section.rs) shares the same
`paxel!{self.playing && self.animated}` result between the clock and the
watch that clears the food. Playback waits for the letter card to report a
positive height. The clock stops listening to frame time when the card has
no height or the shared result is false.

The model adapts Quentin Trollip’s *Veiltail Angelfish* (2015), grouping the repeated
folds and adding the eye, bars and trailing pelvic fins as separate details.

The [paper geometry](src/open_source_section/paper.rs) uses a square base
adapted from [Origami-Fun’s first seven folds](https://www.911memorial.org/sites/default/files/inline-files/origami-crane_0.pdf).
[PaperFaces](src/open_source_section/paper_faces.rs) draws the pocket with one
retained vector node per side of the masked card. The swimming fish reuses
the rear node, keeping its creases and color without a binding per face.
The heading and body use selectable Manrope text over
the same tinted glass as the Get started panel.

Reduced motion, CPU rendering, smaller viewports and native targets show
the complete card immediately. In every layout the acrostic stays
behind Get started. Run `node --test pax-website/tests/letter-smoke.cjs`
with `PAX_SITE_URL` set to the Web preview to check the grid placement,
the native GitHub link and the fallback layouts.

`Acrostic` uses four retained cyclic tapes containing MAKE, PLAY, OPEN, FREE,
and CODE. A deterministic solver chooses matching letter occurrences for each
row's direction, then aligns the word vertically at one of five horizontal
columns. Rows ease independently over at most 2.3 seconds. The aligned word
brightens to warm white during a 3.2-second reading hold and dims before travel.
Scrolling pauses the hold. A tap still starts a spin immediately, and
scrolling through an active spin lets the rows finish moving.
The field sizes its four rows against the viewport height, then fits as many
whole columns as it can across the section (five at 1440×900, up to twelve on
wide screens). The lettering stretches horizontally to absorb any remaining
width, so the row tapes reach both edges. The centered Get started panel uses a
640px desktop measure. It is at least as wide as the floating nav unless its
own pane is narrower.
If even three full-height columns would overflow, the field fits three to the
width. The section hugs the resulting grid with a full letter gutter above and
below. If the copy needs more space, the rows grow vertically together.
Each tape has four strips of five retained Path letters. A strip wraps only
after all five letters leave the clip. Letter geometry stays fixed during playback.

The graphic pauses its clock offscreen. There is no visible vocabulary legend
or playback control; these are decorative outlines, not selectable vector text
or a complete accessibility audit.
System reduced-motion integration remains tracked separately in PAX-1048.
In light mode, successive words cycle through cyan, magenta, and amber. The colored face is retained on CPU; on GPU a single column-sized instance of the standard two-pass `Glow` softens a brighter rim during each hold. No Radiance pass runs in this mode.

In dark mode, the grayscale-to-white, unlit paints work on GPU and CPU. On GPU, the four
selected letters also receive a restrained `Radiance` treatment: emitted-light
opacity follows the same illumination envelope with a 36% strength multiplier
(the actual rays are dimmer after attenuation), with a reach of 36% of a cell
and at most 48 logical pixels. Linear falloff keeps the outer light legible.
During each illuminated hold, one backlight eases from the bottom of the column
to the top, translated into each letter's local coordinates. It resets only
while the light is off; the existing offscreen clock pause applies to the sweep.
Transmission and polish are disabled
so the letter faces remain unchanged. Four small, normalized letter artboards
keep the effect captures local; they sit outside the tape's clipping Frame so
the first and last rows can cast light beyond its edges. The selected tape paths
remain retained but hidden while those artboards draw them, avoiding doubled
edges. During travel only the ordinary tape paths draw; CPU retains the same
letter/color choreography without the shader.

The uppercase alphabet uses the same Manrope 800 font and offline extraction as
the hero (800 is the font's maximum supported weight). The decorative grid fits
each outline's full control bounds into equal ink boxes, including rounded-letter
overshoot above cap height. A matching 0.025-cell outline adds weight; after that
stroke, both horizontal and vertical gutters are 0.055 cells. This optical grid
treatment is separate from the hero's unmodified, proportionally shaped letters.
The commands below also regenerate/check `src/acrostic_outlines_data.rs`;
commit that generated source when changing the alphabet. The tape and word list
are website-local constants in `src/acrostic.rs`, not a general text-rendering API.

## Offline outline extraction

The private offline extractor in `tools/trace-hero` uses HarfRust + Skrifa to
shape each complete phrase before splitting it into clusters. It is a standalone
tool, outside the library workspace and the website's dependency graph (including
tests). Ordinary website builds run no tracing step; the generated outline data
contains paths, not font bytes. Native text still uses the
[bundled font assets](assets/fonts/README.md).

From the monorepo root, explicitly regenerate after changing the font, weight,
or the phrase list in `tools/trace-hero/src/main.rs`:

```sh
cargo run --manifest-path pax-website/tools/trace-hero/Cargo.toml
cargo run --manifest-path pax-website/tools/trace-hero/Cargo.toml -- --check
cargo test --manifest-path pax-website/tools/trace-hero/Cargo.toml
```

The same commands update or check `src/paper_ink_data.rs`, the printed ink
for the language section. The extractor uses Manrope 800 for the title and
700 for the Rust subheading, retaining word advances for wrapping.
It expects plain Latin text.

Commit `src/hero_outlines_data.rs` with the source change. It records the font
checksum, weight, and shaping versions, shares 19 unique cluster outlines
across the four phrases, and retains source ranges, glyph IDs, advances and
baseline metrics. `--check` compares the entire generated source, including every
coordinate and cluster placement, against fresh extraction. No manual curve
fitting or raster tracing is involved.

This is fixed, single-line Latin LTR copy, with no runtime wrapping, bidi layout,
font fallback or arbitrary text API. `hero_outlines::hero_runs()` expands the
baked data into the same `HeroCluster`/`PathElement` values once at mount.
Coordinates stay in em units; resizing changes bounds, and playback changes
scalar transforms without reshaping or replacing path elements.

Reusable runtime text and `TextGpu` API design are deferred to
[PAX-1036](https://linear.app/paxdev/issue/PAX-1036/design-textgpu-api-with-zack-and-resume-runtime-text-outlining),
starting with Zack-led API design. The full unpublished `pax-text` experiment is
preserved at `79a522edbc29614cf39aae70d30fba680f3c4b86`; it is not part of the launch
library. Neither a `TextGpu` component nor a `Text` rendering flag is implemented.

At that snapshot, the optimized web build measured 1,758,864 bytes with gzip
level 9, versus 2,208,106 bytes for the runtime-shaped predecessor: about 439 KiB
recovered.
Brotli level 11 recovered about 329 KiB. These are whole-Wasm measurements,
including the source drawer, and exclude the separate native font asset; they
do not establish the production server's compression settings.

Each vector word has one clipped native Text counterpart with transparent ink and
the same packaged font. Its selection rectangles follow the resting layout, not
the animated letters. Select during the reading hold for the closest alignment; copying
uses the actual phrase. This is approximate selection, not a complete accessibility
implementation or a public replacement for `Text`. The font remains a separate
asset for native text and selection; it is no longer embedded in the cartridge
for shaping.
Creative also has a clipped, transparent-ink Manrope counterpart outside its
handwriting mask. Its selection is approximate because the visible strokes use
EMS League. Keep the Text node itself opaque so the native selection highlight
remains visible; hide only its ink.
All website Manrope styles use the same `assets/fonts/Manrope.ttf` source and
actual family name. Web loads the file by URL; Apple registers the bundled file
at startup, without downloading another Manrope face. The existing Apple
font resolver selects its ExtraBold named instance (weight 800).
The selection box is clipped to enable the existing iOS/iPadOS text-view path;
the independently animated glyphs retain their original clipping behavior.

Headline motion stops while offscreen. The logo plays once on mount and
replays when it returns home from the nav.
The hero owns one playhead for the 1440ms reveal and Radiance lighting, including
the return replay. At 2100ms the light returns to (28, 233) in the
920.72 × 463.95 artwork and dims to 1.70. Its 12-second idle sweep reaches
(952, 177) halfway through the cycle. The nav twin follows the same path and
brightness on the site's idle clock. It can resume its sweep after scrolling
while the hero remains paused offscreen. Each logo keeps its own Radiance
capture through the transition, with the light volume scaling alongside it.
Set `HeroSection.radiance_enabled=false` for the plain logo;
CPU also renders the plain children.

The manifest pins the website's Pest parser family to 2.8.7. A fresh resolution
to Pest 2.9.3 introduced `stacker`/`psm` into the development Wasm and left an
unresolved `env.rust_psm_stack_pointer` import, preventing browser startup. Keep
the pin until that upstream Wasm path has been verified with Pax.

The website owns its `assets/` directory. Paxflix media entries remain symlinks
to the example assets, so adding website fonts does not modify that example.

Apple builds also pin `libc` to 0.2.189: `backtrace` 0.3.76 still imports dyld
bindings that 0.2.190 restricts to macOS, breaking iOS simulator compilation.
Remove the pin after verifying the upstream combination on Apple mobile targets.

The site shell uses `DynamicIslandSpacer` insets on Apple mobile targets so the
header and scrolling content avoid the status bar, cutout, and home indicator,
while the background remains edge to edge.

The runtime-shaped predecessor was checked in debug builds on an Apple Silicon
Mac and in the iPhone 17 Pro and iPad Pro 11-inch simulators, including iPad rotation.
The paused native word can be selected and copied on macOS; iPhone selection
shows the platform's handles and Copy menu. These checks do not cover physical
devices or optimized Apple apps. The full macOS release build was stopped during
lengthy LLVM optimization of the application crate, which includes this baseline's
large generated Rust manifest. That release runtime check remains open. The
pre-traced replacement passes exact geometry/placement comparisons, an optimized
web build, and desktop/mobile browser checks including paused selection and
copying. The updated Apple application has not been rerun.

The web build also extracts source-known copy and links into each concrete route's
HTML as a semantic article for assistive technology and browser reading modes.
There is no visible reading-mode button. Reader availability is browser-dependent;
the article is also exposed for printing, without JavaScript, and on link focus.
Website
`///@reader.h1`–`///@reader.h3` comments declare heading levels; `///@reader.ignore` excludes interactive
demos and source overlays. The gallery's document contract visits its authored
cards once, retaining descriptions and documentation links without initializing
its live carousel. Check `Static document [...]` build diagnostics for unresolved
copy before publishing. See the [template guide](../pax-docs/book/src/template-language.md#static-page-text-on-the-web).
