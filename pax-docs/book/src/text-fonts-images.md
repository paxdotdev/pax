<a id="text-fonts--images"></a>
<a id="text-images-and-assets"></a>

# Text, Fonts, and Images
<!-- summary: Give content a readable hierarchy, size and style native text, load fonts and image assets, and choose image fitting behavior. -->
<!-- tags: text, fonts, images, assets, typography, wrapping, video, scrubbing -->

Text and images give an interface most of its content and much of its character. This chapter covers
text sizing, font sources, and image fitting. The examples build on
[Layout & Responsiveness](layout-responsiveness.md) and use `pax_kit::*`.

## Display text

`Text` displays a string through the target's native text system, such as the
browser's DOM. Pax positions and composites it alongside drawings and images.

Use `style` to set the type's appearance. A title and a short description can
share a family and color while differing in size and weight:

```pax
<Group x=24px y=24px width={100% - 48px} height=180px>
    <Text width=100% height=40px class="heading">Field notes</Text>
    <Text y=56px width=100%
        class="body">{"Collect a small observation. Give it a title, " +
            "then leave room for the next idea."}</Text>
</Group>

@settings {
    .heading {
        style: {
            font: {family: "Arial", weight: 700}
            font_size: 28px
            fill: rgb(32, 40, 48)
        }
    }
    .body {
        style: {
            font: "Arial"
            font_size: 18px
            fill: rgb(72, 80, 88)
        }
    }
}
```

`<Text>{self.title}</Text>` reads content from state; `text={self.title}` is
also valid. See [text bodies](template-language.md#text-bodies) for multiline
indentation and raw strings.

`TextStyle` groups font, size, fill, underline, and alignment. Use pixel values
for `font_size` and solid colors for `fill`. Native text reduces a gradient to
its first stop's color and does not support vector fill/stroke stacks.

Apply the intended style to each Text node. For shared typography across
components, use [Imported settings](template-language.md#imported-settings).

## Size and wrap text

A paragraph usually needs a width and an omitted height:

```pax
<Text x=24px y=24px width={100% - 48px}
    style={font: "Arial", font_size: 18px, fill: rgb(32, 40, 48)}>{"A useful note can be one sentence or several. " +
        "Let the available width determine the line breaks."}</Text>
```

`wrap` defaults to `true`. With a width constraint, the native renderer breaks
lines and reports the height it needs. Pax uses that measurement for the
omitted dimension. Supplying both width and height gives Text a fixed box;
it does not reduce the font size to make everything fit.

Wrapping uses the Text's local layout width. Rotating, translating, or scaling
the node or an ancestor transforms that layout without changing its line breaks.
Changing the layout width can reflow the text. Plain Text preserves authored
spaces and newlines even when wrapping is enabled, including intentional
indentation in a raw string or extra indentation in a framed body. Markdown
retains the target renderer's own whitespace rules.

On WebGPU, a late canvas submission can hold a measured Text’s first paint
until the corresponding scene is displayed. A subsequent measurement from an
earlier row can still move the text.

Once the browser reports outstanding intrinsic text sizes, the first scene
that uses them can show a measured title even if it creates text elsewhere.

A label with two resolved pixel dimensions can appear when its font and
placement are ready in the publication that applies its content and transform.
Fixed-size text can appear progressively while measurement feedback is pending.

Measurements can change when the string, width, style, or loaded font changes.
Allow the layout to settle before relying on a measured size. A following
element at a fixed `y` will not move just because the paragraph grew. Use an
autosized container when surrounding content should follow it; see
[Autosize](layout-responsiveness.md#autosize).

For a single-line label, `wrap=false` disables automatic line breaking.
`clip=true` cuts off content outside the Text's bounds. Clipping does not
insert an ellipsis. By default `clip` is false, so text may paint beyond its
box; an ancestor Frame can still clip it.
An unclipped single-line label keeps its horizontal alignment when it overflows:
centered text extends on both sides of the box, and right-aligned text extends
to the left.

```pax
<Text x=24px y=24px width=220px height=28px wrap=false clip=true
    style={font: "Arial", font_size: 18px, fill: rgb(32, 40, 48)}>A long label with more to say than this row can hold</Text>
```

### First presentation on web

New web Text waits for its font and initial layout measurements before appearing.
A slow font can delay its first appearance; a failed load uses the browser's
fallback. Once shown, text stays visible during later edits and layout changes.
Other scene content does not wait for it.

Web builds start loading statically declared font stylesheets early. Fonts
created dynamically load when first requested.

### Align content within its box

Layout positions the Text node. TextStyle aligns the content inside it:

| Setting | Responsibility | Values |
| --- | --- | --- |
| `align_horizontal` | Places the text block horizontally inside the node | `TextAlignHorizontal::Left`, `Center`, `Right` |
| `align_vertical` | Places the text block vertically inside the node | `TextAlignVertical::Top`, `Center`, `Bottom` |
| `align_multiline` | Aligns lines within the text block | `TextAlignHorizontal::Left`, `Center`, `Right` |

For a centered caption, set all three deliberately:

```pax
<Text width=240px height=100px
    style={
        font: "Arial"
        font_size: 20px
        fill: rgb(32, 40, 48)
        align_horizontal: TextAlignHorizontal::Center
        align_vertical: TextAlignVertical::Center
        align_multiline: TextAlignHorizontal::Center
    }>A place to begin, and room to continue.</Text>
```

The default alignments are left, top, and left. Text metrics and line breaks
can differ between platforms even with the same declared size. Check your
longest content and the scripts your application needs on each shipping target.

## Font values

A string names a locally available family: `font: "Arial"`. It selects normal
style and weight, with no font download URL. Availability belongs to the
workstation or device; a missing family falls back through the native renderer.

A named object adds modifiers:

```pax
<Text width=280px height=48px
    style={
        font: {family: "Arial", style: FontStyle::Italic, weight: 700}
        font_size: 22px
        fill: rgb(32, 40, 48)
    }>An observation worth keeping</Text>
```

The fields are `family`, optional `url`, `style`, and `weight`, in any order.
Styles are `FontStyle::Normal`, `Italic`, or `Oblique`. Numeric weights are
100 through 900 in increments of 100; `FontWeight` variants such as
`Normal`, `Medium`, and `Bold` are also accepted. A weight selects a face or
renderer approximation; it does not supply a missing font file. Oblique is
accepted by the API, but the current Apple text path does not apply an oblique
transformation.

Omitting the font uses Roboto. Web and Apple load it through Google Fonts;
Windows, Linux, and Android use packaged normal and italic faces. Bundle a font
when you need predictable offline availability or a specific version.

For reactive font changes, return a complete
`Font::Web(family, url, style, weight)` value. Reactive fields inside the
named-object shorthand currently fail during property resolution. The
[`native-text-style` fixture](https://github.com/paxdotdev/pax/blob/main/examples/fixtures/native-text-style/README.md)
demonstrates switching weight and slant with the explicit form.

Apple targets use the authored font size without Dynamic Type scaling. Browser
zoom changes the page's scale. Windows and Linux respond to native text-size
settings as described below.

### Fonts on Android

The alpha Android host accepts installed families, bundled `.ttf` and
`.otf` files, HTTPS font files, and simple `@font-face` stylesheets. WOFF and
combining CSS Unicode-range subsets are unsupported. Bundle a complete font
for predictable offline and multilingual coverage:

```pax
<Text width=280px height=48px text="A native Android note"
    style={font: {family: "Manrope", url: "assets/fonts/Manrope.ttf"}, font_size: 22px}
/>
```

Put the licensed font at that path and rebuild the APK after changing assets.
See [Android packaging](targets-build-deploy.md#android-alpha).

System family names can resolve to device aliases, such as Arial to Roboto.
An alias does not install the named typeface. Use a bundled font's actual family
and file when the design depends on that face.

<a id="fonts-on-experimental-desktop-hosts"></a>

### Fonts on Windows and Linux

The Windows and Linux hosts accept an empty font URL for a system family, or an
app-relative URL for a bundled font file. Select the file's actual family:

```pax
<Text width=280px height=48px text="A native desktop note"
    style={font: {family: "Manrope", url: "assets/fonts/Manrope.ttf"}, font_size: 22px}
/>
```

Supply the licensed font file in the application's assets. Both hosts also
accept `/assets/fonts/Manrope.ttf` as an asset-root alias. The default Roboto
works offline.

For an HTTPS source, the Windows and Linux packagers collect literal font
declarations from reachable templates, settings, and timelines. A Rust handler
can also select the font at runtime. Declare those sources in the cartridge
package's `Cargo.toml` so the packager knows which files to include.

```toml
[[package.metadata.pax.fonts]]
family = "Source Sans 3"
url = "https://fonts.googleapis.com/css2?family=Source+Sans+3:ital,wght@0,300;1,700&display=swap"
```

This source supplies normal weight 300 and italic weight 700. Pass the same
family and URL to `Font::Web` and select the corresponding style and weight.
For direct HTTPS TTF/OTF files and stylesheets from other providers, add
`license = "licenses/Typeface.txt"` or a direct HTTPS link to the redistribution
notice. For supported Google Fonts families the packager retrieves the
family's OFL notice. Review the license before distributing the app.

Run `pax-cli fonts --path .` to resolve declarations on the build host. A
Windows or Linux CLI build also resolves new declarations. Commit
`pax-fonts.lock` and `pax-fonts/` together. The lock records the face URLs,
styles, weight ranges, Unicode character coverage, and hashes of the font and
license bytes. Direct Cargo builds use these project inputs offline. With
Cargo dependencies already cached, `CARGO_NET_OFFLINE=true pax-cli fonts --path .`
checks them without a download. Use `pax-cli fonts --refresh --path .` to fetch
updated upstream files and review the resulting changes. Rebuild the desktop
application after adding a source or refreshing its bytes so the cartridge
and packaged assets contain the same faces.

Stylesheets must map each selected face to a single complete TTF or OTF.
Static faces and variable weight ranges must agree with the font's own
tables. WOFF/WOFF2, CSS Unicode-range subsets, redirects and ambiguous
overlapping faces produce build errors. A dynamically selected face absent
from the package produces a native host error naming the source, weight and
style. The package includes its fonts and notices for offline execution.

The resolver accepts up to 64 declared sources and 128 packaged faces. Each
font file can be up to 16 MiB, and each stylesheet or license up to 1 MiB.
One resolution pass can download up to 64 MiB total. The packaged fonts and
notices also have a combined 64 MiB limit.

Windows honors the accessibility text-size setting independently of display DPI.
Linux follows GTK's effective font resolution, which depends on the desktop's
settings integration. Both remeasure automatic Text dimensions when native font
metrics change.

Larger text does not enlarge authored Pax widths and heights. Leave paragraph
heights unspecified and use autosized parents when following content should
move. Fixed boxes may overflow or clip enlarged glyphs. Check fresh launches
and live text-size changes on the target desktop.

See [desktop setup and packaging](targets-build-deploy.md#windows-and-linux-desktop-alpha)
for deployment requirements.

<a id="text-styling-on-experimental-desktop-hosts"></a>

### Text styling on Windows and Linux

Both hosts support plain-text font family, size, weight, slant, solid color,
underline, and block/line alignment. Native controls have some differences:

| Capability | Windows | Linux |
| --- | --- | --- |
| Textbox font, color, horizontal alignment | Supported | Supported |
| Textbox underline | Unsupported | Supported |
| Textbox vertical alignment | Control-specific | Native alignment for single-line input; unsupported for multiline input |
| Button, Dropdown, RadioList text | Font, foreground, underline | Font, foreground, underline |
| Markdown | [Supported subset](#markdown-content) | [Supported subset](#markdown-content) |

Windows does not implement `Text editable=true`; use Textbox. Linux supports
editable Text, but its retained editor does not implement vertical block
alignment or `selectable=false`. Neither host supports editable Markdown.

The [`native-text-style` fixture](https://github.com/paxdotdev/pax/blob/main/examples/fixtures/native-text-style/README.md)
compares alignment, reactive styling, and editing. Check native popup surfaces
separately from their closed controls.

### Load a font file on web

For a project-owned web font, put the licensed font file in `assets/fonts/`
and reference it through `url`. For example, with a file named
`NotesRegular.ttf`:

```pax
<Text width=320px height=48px
    style={
        font: {family: "Notes", url: "assets/fonts/NotesRegular.ttf", weight: 400}
        font_size: 24px
        fill: rgb(32, 40, 48)
    }>A typeface for these notes</Text>
```

Here `Notes` is the family name registered with the browser for that file.
Provide the actual font asset before trying the snippet. A direct remote
font-file URL uses the same web loading path, subject to the server's access
rules and the application's network policy.

On web, URLs whose path ends in `.css` and Google Fonts `/css` endpoints are
loaded as font stylesheets. Their relative font-asset URLs resolve against the
stylesheet's URL. Other nonempty URLs are treated as font files. Declare the
stylesheet in the font's `url`; the generated HTML does not load a global font
stylesheet for every application. For example:

```pax
<Text width=280px
    style={font: {family: "Example Sans", url: "/assets/fonts/example.css"}, font_size: 24px}>A stylesheet font</Text>
```

This requires an actual stylesheet declaring the matching family and its font
assets. Generic `.css` source handling is web-only; check the Apple guidance below
when sharing a template across targets.

The browser selects faces using the actual text, including stylesheet
`unicode-range` declarations. Text can use an already-ready face immediately;
a string needing another subset waits for it. Autosized Text also waits for its
current measurement before first presentation. See
[First presentation](#first-presentation-on-web) for loading behavior.

### Bundle fonts for Apple targets

macOS, iOS, and iPadOS register `.ttf` and `.otf` files from the project's
`assets/` directory at startup. Select the font's actual family and weight,
for example `font: {family: "Manrope", weight: 800}`. This works in debug and
release builds. `public/` is web-only.

A shared declaration can include the family and web asset URL: Apple resolves
the registered family while web loads the file. A browser-only family alias
will not work on Apple, and an asset URL will not rescue an incorrectly named
bundled family. Verify that the font supplies the requested weight; arbitrary
variation-axis controls are not exposed.

The Apple loader also accepts direct remote font files and Google Fonts CSS.
Loading is asynchronous, so fallback text can appear first and change size when
the font arrives. Check first-load and unavailable-font cases.

## Selection and editing

Text is selectable and non-editable by default. Use `selectable=false` for
decorative labels that should not start a selection gesture.

On macOS, selection works with either `clip=true` or `clip=false`. Read-only
text forwards wheel scrolling to its containing Scroller; editable text can
scroll within its editing area. On iOS/iPadOS, non-editable text currently
supports interactive selection only with `clip=true`.

Android supports native selection and editing. Editable Markdown exposes its
authored source. Desktop editing restrictions are listed
[above](#text-styling-on-windows-and-linux).

`editable=true` makes Text a native editing surface. Edits update that Text
node's `text` property. Use an explicit two-way binding when the edited value
should belong to the containing component:

```pax
<Text x=24px y=24px width=280px height=40px
    editable=true text=bind:self.title
    style={font: "Arial", font_size: 24px, fill: rgb(32, 40, 48)}
/>
<Text x=24px y=80px width=280px
    style={font: "Arial", font_size: 16px, fill: rgb(72, 80, 88)}>{"Current title: " + self.title}</Text>
```

This uses the `title: Property<String>` on Notes from
[Properties](state-properties.md#reading-and-updating-state). An ordinary
`text={self.title}` is a value binding and does not establish write-through
to the owner's property. See [Inputs and state ownership](components-composition.md#inputs-and-state-ownership)
for that distinction.

For a conventional form field, start with Textbox. Its input/change events
give the application explicit places for validation and committed actions.
See [Events](event-handling-rust.md#use-event-data) and
[User Interface Controls](user-interface-controls.md) for forms, and
[Accessibility](accessibility.md#focus-and-keyboard-interaction) for focus behavior.

### Markdown content

Text defaults to plain text. Set `markdown=true` for authored content with
inline emphasis and other Markdown formatting:

```pax
<Text width=300px markdown=true
    style={font: "Arial", font_size: 18px, fill: rgb(32, 40, 48)}>Keep **one observation** and *one question*.</Text>
```

Formatting support varies by target. Body whitespace normalization happens
before rendering; use a raw string expression for exact indentation or boundary
newlines. The web renderer does not sanitize arbitrary user input. Keep
`markdown=false` for untrusted strings.

On the web, `_style_link` controls the color and typography of Markdown
links separately from the paragraph's `style`. Binding it to a theme updates
already-mounted anchors in place; you don't need to change the Markdown
string or replace the Text node.

- **Web and Apple:** start with inline emphasis and verify richer content on each
  target. Full block-formatting parity is not guaranteed.
- **Windows and Linux:** support emphasis, strikethrough, inline code, paragraphs,
  headings, simple lists, fenced code, and links. Tables, inline images,
  blockquotes, task lists, footnotes, horizontal rules, link titles, and complex
  list items are unsupported. HTML support is limited to basic styled runs and
  Pax's generated source markup. Unsupported constructs fail the desktop session;
  correct the content and restart. Use ordinary Pax elements for richer layouts.
- **Android:** supports CommonMark emphasis, headings, paragraphs, lists,
  blockquotes, links, and code, plus strikethrough. Images show their alternative
  text; use Image for artwork. Arbitrary HTML is displayed literally, apart from
  Pax-generated source markup. Tables, footnotes, and math extensions are disabled.

Desktop links accept relative application routes and `http`, `https`, or
`mailto` URLs. Android links also follow the host's [navigation](routing.md).
Check selection, links, and font coverage on the targets you intend to ship.

## Image sources

Keep project-owned images in the project's `assets/` directory. Pax copies
that directory into the build output. Start with a bundled PNG or JPEG and
an explicit display area:

```pax
<Image x=24px y=24px width=160px height=100px
    source="assets/spaceship.png" fit=ImageFit::Fit
/>
```

For this snippet, copy `spaceship.png` from the canonical
`examples/fixtures/space-game/assets/` directory into your project's `assets/`.
You can substitute your own image and keep the same layout. The path is
relative to the app's asset layout, not the directory containing its `.pax`
template.

On Windows and Linux, `/assets/spaceship.png` is also accepted as a
bundled-asset alias, with the same resolution as `assets/spaceship.png`.

`Image` is drawn through Pax's GPU/canvas rendering path. Its intrinsic pixel
dimensions determine its proportions, but do not automatically size the
node. Set width and height for the area the image should occupy.

Images load asynchronously on most targets. Linux currently decodes local
canvas images on its UI thread, so large files can stall the interface.
Use appropriately sized assets even when their display bounds are small.
On the Web, Pax releases temporary canvas storage after reading an image's
pixels. The decoded pixels can still occupy memory while the image is in use.
On WebGPU, a decoded image stays eligible for drawing if its tile cannot
record the first paint. A later draw can use the decoded pixels.

A string is shorthand for `ImageSource::Url`. `source={self.image_path}`
works the same way when `image_path` is a `Property<String>`; updating the
property changes the requested image. The explicit
`ImageSource::Url("assets/spaceship.png")` is also valid. An omitted source
uses `ImageSource::Empty`.

Use app-relative assets for portable canvas images. Web and Apple canvas
loaders resolve local app resources; Windows and Linux also reject remote image
URLs. Web NativeImage has a separate browser URL path, described below.

Android canvas and native images accept bundled paths and HTTPS URLs. Remote
assets require the `android.permission.INTERNET` permission, enabled by default.
HTTP is unsupported. Downloads are limited to 16 MiB and decoded images to
8192 pixels per axis and 16 megapixels. Use versioned URLs when replacing cached
content. Loading an unbounded sequence of canvas images can grow session memory.

Windows canvas images are limited to 32 MiB of decoded RGBA pixels per image.
This does not bound a gallery's total memory.

For portable Apple bundles, use distinct resource basenames even across
subdirectories. For example, name a large still `stills/film.jpg` and its small
derivative `thumbs/film-thumb.jpg`. Apple's Swift resource processing rejects
two processed resources named `film.jpg`. Reuse each path for repeated image
nodes, and use the smaller derivative when full-resolution pixels are unnecessary.
The `paxflix` example demonstrates this catalog pattern.

### Fit an image into its bounds

Choose whether preserving the whole image, covering the area, or stretching
it matters most:

| `fit` | Result |
| --- | --- |
| `ImageFit::Fit` (default) | Preserves proportions and shows the whole image; may leave unused space |
| `ImageFit::Paint` | Preserves proportions and covers the bounds; crops the excess |
| `ImageFit::Stretch` | Maps the image directly to both dimensions; may distort it |

Image centers the fitted result and clips it to its own rectangular bounds.
Changing `fit` at runtime redraws the image using the pixels already loaded.
With a square source in a wide box, Fit leaves space at the sides, Paint crops
the top and bottom, and Stretch makes the subject wider:

```pax
<Group width=400px height=80px>
    <Image width=128px height=80px
        source="assets/spaceship.png" fit=ImageFit::Fit />
    <Image x=136px width=128px height=80px
        source="assets/spaceship.png" fit=ImageFit::Paint />
    <Image x=272px width=128px height=80px
        source="assets/spaceship.png" fit=ImageFit::Stretch />
</Group>
```

Use a Frame around an Image for rounded clipping; an Image's own fit policy
only defines how pixels occupy its box. Read [Compositing](compositing-effects.md)
for clipping and masks.

Animate `opacity` on the Image or a shared ancestor to fade artwork with the
rest of a component. Source pixel alpha remains part of the composed content;
changing opacity does not reload its source pixels. See
[subtree opacity](compositing-effects.md#opacity-through-a-subtree) for how
overlapping translucent elements compose.


### Raw pixel data

Rust can provide an `ImageSource::Data(width, height, bytes)` for generated
pixels. The bytes are decoded RGBA values, four per pixel, and must contain
exactly `width * height * 4` entries. Compressed PNG/JPEG file bytes are not
that representation.

The same constructor can be demonstrated with two pixels in a template:

```pax
<Image width=240px height=120px fit=ImageFit::Stretch
    source=ImageSource::Data(2, 1, [55, 120, 90, 255, 246, 241, 230, 255])
/>
```

The four values in each group are red, green, blue, and alpha, from 0 to 255.
Supply straight, encoded RGB values: do not linearize them or multiply RGB by
alpha. An opaque pixel `[30, 120, 220, 255]` matches `rgb(30, 120, 220)` on
ordinary 8-bit outputs. An alpha of 128 makes it roughly half opaque.

For substantial images, keep pixel generation or decoding in Rust and bind
the result, instead of embedding a large byte array in the template.

## Native images and target boundaries

`NativeImage` uses a platform image element instead of the canvas image
path. It has a string `url` property rather than an `ImageSource`:

```pax
<NativeImage x=24px y=24px width=160px height=100px
    url="assets/spaceship.png" fit=ImageFit::Fit
/>
```

For user-selected photos, see [Photo selection](user-interface-controls.md#photopicker).
The source path rules differ by target:

| Target | NativeImage sources |
| --- | --- |
| Web | App-relative paths and browser-supported remote URLs |
| macOS, iOS, iPadOS | Local filesystem paths and file URLs; use PhotoPicker handles where appropriate |
| Android | Bundled `assets/` paths and HTTPS URLs, with the limits above |
| Windows | Packaged paths inside an asset root |
| Linux | Packaged paths, local filesystem paths, and file URLs |

Windows and Linux accept `/assets/` as an asset-root alias and do not fetch
HTTP or HTTPS images. Their native loaders support PNG, JPEG, and SVG; Linux
SVG support requires the GdkPixbuf SVG loader. Desktop and Android native image
paths do not provide animated playback.

On web, Windows, and Linux, Pax routes image events through scene hit-testing
and lets native scrollers handle wheel input. Web NativeImage does not provide
browser-native image dragging or image-specific context menus.

Desktop native images load asynchronously. An empty URL clears the image;
missing or unsupported assets report an error. Encoded files and nominal decoded
pixels are limited to 32 MiB per asset. Linux additionally limits retained decoded
pixels for mounted images to 256 MiB and each axis to 16,384 pixels. These limits
do not bound all decoder or GPU memory.

Desktop SVGs are rasterized once; later enlargement can soften them. Windows
also has an unresolved intermittent NativeImage thread error during startup or
early resizing. Include repeated launches and resizing when testing a Windows
image interface.

The fit values are shared with Image. Web, Android, Windows, Linux, and
iOS/iPadOS implement contain, cover, and stretch behavior. The current macOS NativeImage maps Paint to
stretching; use the canvas Image path when proportional fill cropping is
required there.

Format support belongs to the active decoder. Browser image support does not
establish native target support, and loading a format through Image does not
promise animated playback of it. Verify actual assets on each target. The
canvas path uploads decoded pixels; large source images still cost memory
even when their display bounds are small.

Neither current image component exposes a public `alt` property. Keep
important information available as text, and give image-driven actions a
clear control label. A visible caption is useful content, but is not a claim
that an image has an associated screen-reader description. Native rendering
alone does not establish complete accessibility; test the interaction and
reading order with the platform's assistive tools.

## Embed video on the web

`NativeVideo` places an inline browser video in the native layer. It follows
the transforms, clipping and opacity of its Pax parents. Put a movie and a
poster in the app's `assets/` directory. Use a still image on other targets.

```pax
<Frame width=320px height=180px corner_radius=12>
    if @target.web {
        <NativeVideo width=100% height=100% url="assets/demo.mp4"
            poster="assets/demo.jpg" controls=true fit=ImageFit::Paint/>
    } else {
        <NativeImage width=100% height=100% url="assets/demo.jpg" fit=ImageFit::Paint/>
    }
</Frame>
```

The default `ImageFit::Fit` preserves the full frame. `ImageFit::Paint` crops it
to fill the bounds. For a decorative clip use `autoplay=true muted=true looping=true`.
These flags and `controls` default to false. The browser decides which formats
it can decode and whether it will start playback. With controls hidden,
pointer input passes through the video surface.

### Drive a clip from a playhead

Bind `time` in **seconds** to pause playback and seek whenever the value
changes. For a zero-based frame number on a 60 fps timeline, use

```pax
<NativeVideo width=100% height=100% url="assets/demo.mp4"
    muted=true time={self.frame / 60.0}/>
```

You can also use a bound scroll position, for example
`time={self.scroll_y / 300.0}` for one second every 300 pixels.
Moving backwards seeks towards the start. Negative values seek to zero.
For a finite movie the last frame holds past the end. While `time` is set,
the browser controls, autoplay and looping are suspended. Leave it unset or
clear the optional value in Rust to restore browser playback settings.

Seeking is asynchronous. During a fast scrub, Pax lets the current seek
finish and requests the latest position. Intermediate frames can be skipped.
For short previews, encode frequent keyframes and serve the file with byte
range support. Test on the browsers you intend to support. Loading the movie
does not delay the rest of the scene, so supply a poster for the first paint.

## Read more

Continue with [Drawing and Styling](drawing-styling.md) for shapes, fills,
strokes, and visual surfaces. Read [Compositing](compositing-effects.md) for
mixing native and rendered content, and [User Interface Controls](user-interface-controls.md)
for input, selection, and form workflows.

The API references list the remaining details for
[Text and fonts](api/pax-std/core/text.md),
[Image](api/pax-std/media/image.md),
[NativeImage](api/pax-std/media/native_image.md), and
[NativeVideo](api/pax-std/media/native_video.md).
