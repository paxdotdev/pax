# loading_screen
<!-- summary: Standard loading experience, authored with the same context as custom loaders. -->
<!-- tags: api, pax-std -->

Standard loading experience, authored with the same context as custom loaders.

## Structs
### `LoaderBasic`
A centered 184 × 5 loading bar. Requires the inherited `@loader` scope.

Use directly in a Deferred, Router or Route, or inside a custom Loader.
A runnable can also use `<LoaderBasic/>` with its default settings.
Set `background=TRANSPARENT` to show artwork behind the bar. An
indeterminate stage shows activity. The 250 ms exit fills the remaining
width and fades the surface. Retry is shown only when supported.

#### Properties
##### `background`
Type: `Property`<[`Color`](../../api/pax-runtime-api/color.md#color)>

Solid surface behind the bar. Defaults to black.

##### `display_fraction`
Type: `Property`<`f64`>

Visual fill before the authored exit.

---

### `LoaderPax`
The standard Pax logo and loading bar on black.

Use directly in a Deferred, Router, Route or runnable template, or inside
a custom Loader. For standalone Web startup and unambiguous full-page
routes, the generated HTML can show the first 15% before Pax draws.
The logo can emit `@replay` in a preview without restarting the download.
