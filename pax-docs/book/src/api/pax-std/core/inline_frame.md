# core::inline_frame
<!-- summary: API docs for pax-std::core::inline_frame. -->
<!-- tags: api, pax-std -->

## Structs
### `InlineFrame`
A bounded viewport for a macOS guest or a separate local Web preview.

#### Properties
##### `session`
Type: `Property`<`String`>

On macOS, a name registered by the launcher or published in its trusted CLI descriptor directory.
A Web host on http://127.0.0.1 uses a preview URL on a different loopback port.
An empty session detaches the guest.

##### `input_passthrough`
Type: `Property`<`bool`>

Let the surrounding app receive stage input while the guest keeps rendering.
