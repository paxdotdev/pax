# media::native_video
<!-- summary: API docs for pax-std::media::native_video. -->
<!-- tags: api, pax-std -->

## Structs
### `NativeVideo`
A Web-only video rendered by a browser `<video>` element in Pax's native layer.

Leave `time` unset for browser playback, or bind it to a number of seconds
to scrub a paused video. Seeking is asynchronous and depends on the media
format and server. Video loading does not block the rest of the scene.

#### Properties
##### `url`
Type: `Property`<`String`>

Browser-readable video URL or asset path. An empty string clears the source.

##### `poster`
Type: `Property`<`String`>

Image URL to display before playback. Empty by default.

##### `fit`
Type: `Property`<[`ImageFit`](../../../api/pax-std/media/image.md#imagefit)>

How to size the video. Defaults to `ImageFit::Fit`. Use `ImageFit::Paint` to cover.

##### `autoplay`
Type: `Property`<`bool`>

Request playback as soon as the browser allows it. Defaults to false.

##### `muted`
Type: `Property`<`bool`>

Silence the audio track. Defaults to false. Muting can help browsers allow autoplay.

##### `looping`
Type: `Property`<`bool`>

Restart playback when the video ends. Defaults to false.

##### `controls`
Type: `Property`<`bool`>

Show the browser's playback controls when `time` is unset. Defaults to false.

##### `time`
Type: `Property`<`Option`<`f64`>>

Pause and seek to this many seconds. Negative or non-finite values seek
to the start. Clear the value to restore browser playback and controls.
