# loading_screen
<!-- summary: Standard loading experience, authored with the same context as custom loaders. -->
<!-- tags: api, pax-std -->

Standard loading experience, authored with the same context as custom loaders.

## Structs
### `LoaderBasic`
A centered 184 × 5 loading bar. Requires the inherited `@loader` scope.

Place directly in a Deferred, Router or Route, or inside a custom Loader.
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

Place directly in a Deferred, Router or Route, or inside a custom Loader.
Select the matching Web startup screen with
`[package.metadata.pax] loader = true`. The startup preview reserves
the first 15% of the bar. The logo can emit `@replay` in an application
preview without restarting the download.
