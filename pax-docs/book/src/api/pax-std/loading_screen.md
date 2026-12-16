# loading_screen
<!-- summary: Standard loading experience, authored with the same context as custom loaders. -->
<!-- tags: api, pax-std -->

Standard loading experience, authored with the same context as custom loaders.

## Structs
### `DefaultLoadingScreen`
A still Pax logo and an unlabeled progress bar on a black background.

Requires a loading scope supplying `@loading`. The first 15% is reserved
for the built-in Web page's static preview. Decoded download progress
advances the fill from 15% to 67%. When the download size is unknown
or the application is preparing, the fill advances to show activity
and leaves room for the next phase.
A 250 ms exit transition fills the remaining bar while fading the screen
over the prepared application. Retrying starts a new progress cycle.
Failure/cancellation offers retry only when supported.
The optional `@replay` custom event is intended for loader previews; clicking
the logo never restarts an application download on its own.

Select this screen on Web with `[package.metadata.pax] loader = true`.
Startup packaging is experimental (PAX-962). An ordinary component
invocation outside a loading scope does not create a startup coordinator.

#### Properties
##### `display_fraction`
Type: `Property`<`f64`>

Visual fill before the exit timeline; maintained by the loading screen.
This is not an overall measured loading percentage.
