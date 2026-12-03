# core::inline_frame
<!-- summary: API docs for pax-std::core::inline_frame. -->
<!-- tags: api, pax-std -->

## Structs
### `InlineFrame`
A bounded viewport for an independently built application registered by the host.
Named guest sessions currently mount on macOS.

#### Properties
##### `session`
Type: `Property`<`String`>

Name registered by the launcher or published in its trusted CLI descriptor directory.

##### `input_passthrough`
Type: `Property`<`bool`>

Let the surrounding macOS app receive stage input while the guest keeps rendering.
