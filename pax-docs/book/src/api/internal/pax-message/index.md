# pax-message
<!-- summary: API reference for pax-message. -->
<!-- tags: api, pax-message -->

## Submodules
- [default_authoring](default_authoring.md)
- [http_api](http_api.md)
- [scene](scene.md)
- [authoring](authoring.md)

## Structs
### `AccelInterruptArgs`
Device acceleration payload, in meters per second squared.

#### Properties
##### `x`
Type: `f64`

##### `y`
Type: `f64`

##### `z`
Type: `f64`

---

### `AddedLayerArgs`
Chassis acknowledgement that render layers were added.

#### Properties
##### `num_layers_added`
Type: `u32`

##### `layer_id`
Type: `Option`<`u32`>

---

### `AnyCreatePatch`
Common creation payload shared by native element families.

#### Properties
##### `id`
Type: `u32`

##### `parent_frame`
Type: `Option`<`u32`>

##### `render_layer_id`
Type: `u32`

---

### `AppleLiquidGlassPatch`
Apple-specific native liquid-glass effect payload.

#### Properties
##### `group_id`
Type: `u32`

##### `spacing`
Type: `f64`

##### `interactive`
Type: `bool`

##### `tint`
Type: `Option`<[`ColorMessage`](../../../api/internal/pax-message/index.md#colormessage)>

##### `variant`
Type: `String`

---

### `BrowserConfigInterruptArgs`
Browser capability flags discovered by the web chassis.

#### Properties
##### `allow_scroller_vector_layers`
Type: `bool`

##### `allow_nested_scroller_vector_layers`
Type: `bool`

---

### `ButtonPatch`
Create/update patch for a native button.

#### Properties
##### `id`
Type: `u32`

##### `parent_frame`
Type: `Option`<`Option`<`u32`>>

##### `z_index`
Type: `Option`<`i32`>

##### `hover_color`
Type: `Option`<[`ColorMessage`](../../../api/internal/pax-message/index.md#colormessage)>

##### `outline_stroke_color`
Type: `Option`<[`ColorMessage`](../../../api/internal/pax-message/index.md#colormessage)>

##### `outline_stroke_width`
Type: `Option`<`f64`>

##### `corner_radius`
Type: `Option`<`f64`>

##### `transform`
Type: `Option`<`Vec`<`f64`>>

##### `size_x`
Type: `Option`<`f64`>

##### `size_y`
Type: `Option`<`f64`>

##### `opacity`
Type: `Option`<`f64`>

##### `content`
Type: `Option`<`String`>

##### `color`
Type: `Option`<[`ColorMessage`](../../../api/internal/pax-message/index.md#colormessage)>

##### `style`
Type: `Option`<[`TextStyleMessage`](../../../api/internal/pax-message/index.md#textstylemessage)>

##### `liquid_glass`
Type: `Option`<`Option`<[`AppleLiquidGlassPatch`](../../../api/internal/pax-message/index.md#appleliquidglasspatch)>>

---

### `ChassisResizeRequestArgs`
Chassis response containing measured native control bounds.

#### Properties
##### `id`
Type: `u32`

##### `width`
Type: `f64`

##### `height`
Type: `f64`

---

### `CheckboxPatch`
Create/update patch for a native checkbox.

#### Properties
##### `id`
Type: `u32`

##### `parent_frame`
Type: `Option`<`Option`<`u32`>>

##### `z_index`
Type: `Option`<`i32`>

##### `background`
Type: `Option`<[`ColorMessage`](../../../api/internal/pax-message/index.md#colormessage)>

##### `background_checked`
Type: `Option`<[`ColorMessage`](../../../api/internal/pax-message/index.md#colormessage)>

##### `outline_color`
Type: `Option`<[`ColorMessage`](../../../api/internal/pax-message/index.md#colormessage)>

##### `outline_width`
Type: `Option`<`f64`>

##### `corner_radius`
Type: `Option`<`f64`>

##### `transform`
Type: `Option`<`Vec`<`f64`>>

##### `size_x`
Type: `Option`<`f64`>

##### `size_y`
Type: `Option`<`f64`>

##### `opacity`
Type: `Option`<`f64`>

##### `checked`
Type: `Option`<`bool`>

##### `liquid_glass`
Type: `Option`<`Option`<[`AppleLiquidGlassPatch`](../../../api/internal/pax-message/index.md#appleliquidglasspatch)>>

---

### `CheckboxStyleMessage`
Style payload shared by checkbox-like controls.

---

### `ClickInterruptArgs`
Click interrupt payload.

#### Properties
##### `x`
Type: `f64`

##### `y`
Type: `f64`

##### `button`
Type: [`MouseButtonMessage`](../../../api/internal/pax-message/index.md#mousebuttonmessage)

##### `modifiers`
Type: `Vec`<[`ModifierKeyMessage`](../../../api/internal/pax-message/index.md#modifierkeymessage)>

---

### `CompositorEffectPatch`
Backdrop operations sent together when the visual recipe changes.

#### Properties
##### `blur`
Type: `f32`

##### `saturation`
Type: `f32`

##### `tint`
Type: [`f32`; 4]

##### `edge_light`
Type: `f32`

##### `displacement`
Type: `Option`<`Option`<[`DisplacementMap`](../../../api/internal/pax-message/index.md#displacementmap)>>

---

### `CompositorSurfacePatch`
A non-interactive, rounded backdrop painted before the node's foreground.

#### Properties
##### `id`
Type: `u32`

##### `parent_frame`
Type: `Option`<`Option`<`u32`>>

##### `z_index`
Type: `Option`<`i32`>

##### `transform`
Type: `Option`<`Vec`<`f64`>>

##### `size_x`
Type: `Option`<`f64`>

##### `size_y`
Type: `Option`<`f64`>

##### `opacity`
Type: `Option`<`f64`>

##### `corner_radius`
Type: `Option`<`f64`>

##### `effect`
Type: `Option`<[`CompositorEffectPatch`](../../../api/internal/pax-message/index.md#compositoreffectpatch)>

---

### `ContextMenuInterruptArgs`
Context-menu interrupt payload.

#### Properties
##### `x`
Type: `f64`

##### `y`
Type: `f64`

##### `button`
Type: [`MouseButtonMessage`](../../../api/internal/pax-message/index.md#mousebuttonmessage)

##### `modifiers`
Type: `Vec`<[`ModifierKeyMessage`](../../../api/internal/pax-message/index.md#modifierkeymessage)>

---

### `DisplacementMap`
A normalized offset field sampled over a compositor surface's local bounds.
Each row holds interleaved X and Y bytes, left to right starting at the top.
A channel displaces a sample by `scale * (channel / 255 - 0.5)` logical pixels.

#### Properties
##### `width`
Type: `u32`

##### `height`
Type: `u32`

##### `scale`
Type: `f32`

##### `rg`
Type: `Vec`<`u8`>

---

### `DoubleClickInterruptArgs`
Double-click interrupt payload.

#### Properties
##### `x`
Type: `f64`

##### `y`
Type: `f64`

##### `button`
Type: [`MouseButtonMessage`](../../../api/internal/pax-message/index.md#mousebuttonmessage)

##### `modifiers`
Type: `Vec`<[`ModifierKeyMessage`](../../../api/internal/pax-message/index.md#modifierkeymessage)>

---

### `DropFileArgs`
File-drop interrupt payload.

#### Properties
##### `x`
Type: `f64`

##### `y`
Type: `f64`

##### `name`
Type: `String`

##### `mime_type`
Type: `String`

##### `size`
Type: `u64`

---

### `DropdownPatch`
Create/update patch for a native dropdown/select element.

#### Properties
##### `id`
Type: `u32`

##### `parent_frame`
Type: `Option`<`Option`<`u32`>>

##### `z_index`
Type: `Option`<`i32`>

##### `selected_id`
Type: `Option`<`u32`>

##### `options`
Type: `Option`<`Vec`<`String`>>

##### `transform`
Type: `Option`<`Vec`<`f64`>>

##### `size_x`
Type: `Option`<`f64`>

##### `size_y`
Type: `Option`<`f64`>

##### `opacity`
Type: `Option`<`f64`>

##### `background`
Type: `Option`<[`ColorMessage`](../../../api/internal/pax-message/index.md#colormessage)>

##### `stroke_color`
Type: `Option`<[`ColorMessage`](../../../api/internal/pax-message/index.md#colormessage)>

##### `stroke_width`
Type: `Option`<`f64`>

##### `corner_radius`
Type: `Option`<`f64`>

##### `style`
Type: `Option`<[`TextStyleMessage`](../../../api/internal/pax-message/index.md#textstylemessage)>

##### `liquid_glass`
Type: `Option`<`Option`<[`AppleLiquidGlassPatch`](../../../api/internal/pax-message/index.md#appleliquidglasspatch)>>

---

### `EventBlockerPatch`
Create/update patch for a native hit-test blocker with an optional solid background.

#### Properties
##### `id`
Type: `u32`

##### `parent_frame`
Type: `Option`<`Option`<`u32`>>

##### `z_index`
Type: `Option`<`i32`>

##### `size_x`
Type: `Option`<`f64`>

##### `size_y`
Type: `Option`<`f64`>

##### `transform`
Type: `Option`<`Vec`<`f64`>>

##### `opacity`
Type: `Option`<`f64`>

##### `background`
Type: `Option`<[`ColorMessage`](../../../api/internal/pax-message/index.md#colormessage)>

---

### `FocusInterruptArgs`
Focus interrupt marker payload.

---

### `FormButtonClickArgs`
Native button click payload.

#### Properties
##### `id`
Type: `u32`

---

### `FormCheckboxToggleArgs`
Checkbox state-change interrupt payload.

#### Properties
##### `state`
Type: `bool`

##### `id`
Type: `u32`

---

### `FormDropdownChangeArgs`
Dropdown selection-change payload.

#### Properties
##### `id`
Type: `u32`

##### `selected_id`
Type: `u32`

---

### `FormRadioListChangeArgs`
Radio-list selection-change payload.

#### Properties
##### `id`
Type: `u32`

##### `selected_id`
Type: `u32`

---

### `FormSliderChangeArgs`
Slider value-change payload.

#### Properties
##### `id`
Type: `u32`

##### `value`
Type: `f64`

---

### `FormTextboxChangeArgs`
Textbox committed-value change payload.

#### Properties
##### `text`
Type: `String`

##### `id`
Type: `u32`

---

### `FormTextboxInputArgs`
Textbox in-progress input payload.

#### Properties
##### `edit_revision`
Type: `Option`<`u32`>

Browser edit that an eventual text patch must acknowledge.

##### `text`
Type: `String`

##### `id`
Type: `u32`

---

### `FormTextboxSubmitArgs`
Single-line native Textbox submission, carrying the final value so bindings
are updated before the semantic Submit event is delivered.

#### Properties
##### `text`
Type: `String`

##### `id`
Type: `u32`

---

### `FramePatch`
Create/update patch for a native frame host.

#### Properties
##### `id`
Type: `u32`

##### `inline_session`
Type: `Option`<`String`>

Host-registered guest session for an InlineFrame. An empty name detaches it.

##### `input_passthrough`
Type: `Option`<`bool`>

##### `parent_frame`
Type: `Option`<`Option`<`u32`>>

##### `z_index`
Type: `Option`<`i32`>

##### `clip_content`
Type: `Option`<`bool`>

##### `corner_radius`
Type: `Option`<`f64`>

##### `size_x`
Type: `Option`<`f64`>

##### `size_y`
Type: `Option`<`f64`>

##### `transform`
Type: `Option`<`Vec`<`f64`>>

##### `transform_scroller`
Type: `Option`<`Option`<`u32`>>

Coordinate owner for both `transform` and `clip_path`: a native
Scroller's content chart, or explicit null for world placement.
Omitted means unchanged. Ownership changes co-publish geometry.

##### `clip_path`
Type: `Option`<`String`>

##### `clip_is_rect`
Type: `Option`<`bool`>

The clip is the transformed local box, rounded by `corner_radius`.
False/absent keeps the arbitrary-path fallback; hosts must not infer shape
from a path's bounds. Currently used by the web native-box clipping path.

##### `opacity`
Type: `Option`<`f64`>

##### `presented_bounds`
Type: `Option`<[`f64`; 4]>

##### `presented_clip_bounds`
Type: `Option`<[`f64`; 4]>

---

### `GlassSurfacePatch`
Create/update patch for a materialized native liquid-glass surface.

#### Properties
##### `id`
Type: `u32`

##### `parent_frame`
Type: `Option`<`Option`<`u32`>>

##### `z_index`
Type: `Option`<`i32`>

##### `transform`
Type: `Option`<`Vec`<`f64`>>

##### `size_x`
Type: `Option`<`f64`>

##### `size_y`
Type: `Option`<`f64`>

##### `opacity`
Type: `Option`<`f64`>

##### `corner_radius`
Type: `Option`<`f64`>

##### `liquid_glass`
Type: `Option`<[`AppleLiquidGlassPatch`](../../../api/internal/pax-message/index.md#appleliquidglasspatch)>

---

### `GyroInterruptArgs`
Device orientation payload, in degrees.

#### Properties
##### `x`
Type: `f64`

##### `y`
Type: `f64`

##### `z`
Type: `f64`

---

### `ImageDataArgs`
Image-load payload carrying image metadata without a byte pointer.

#### Properties
##### `id`
Type: `u32`

##### `path`
Type: `String`

##### `width`
Type: `usize`

##### `height`
Type: `usize`

---

### `ImagePatch`
Image-load request sent to the chassis.

#### Properties
##### `id`
Type: `u32`

##### `path`
Type: `Option`<`String`>

---

### `ImagePointerArgs`
Image-load payload carrying a pointer to chassis-owned image bytes.

#### Properties
##### `id`
Type: `u32`

##### `path`
Type: `String`

##### `image_data`
Type: `u64`

##### `image_data_length`
Type: `usize`

##### `width`
Type: `usize`

##### `height`
Type: `usize`

---

### `InterruptBuffer`
Raw FFI buffer containing serialized interrupts.

#### Properties
##### `data_ptr`
Type: *`const` `u8`

##### `length`
Type: `u64`

---

### `KeyDownInterruptArgs`
Key-down interrupt payload.

#### Properties
##### `key`
Type: `String`

##### `modifiers`
Type: `Vec`<[`ModifierKeyMessage`](../../../api/internal/pax-message/index.md#modifierkeymessage)>

##### `is_repeat`
Type: `bool`

---

### `KeyPressInterruptArgs`
Key-press interrupt payload.

#### Properties
##### `key`
Type: `String`

##### `modifiers`
Type: `Vec`<[`ModifierKeyMessage`](../../../api/internal/pax-message/index.md#modifierkeymessage)>

##### `is_repeat`
Type: `bool`

---

### `KeyUpInterruptArgs`
Key-up interrupt payload.

#### Properties
##### `key`
Type: `String`

##### `modifiers`
Type: `Vec`<[`ModifierKeyMessage`](../../../api/internal/pax-message/index.md#modifierkeymessage)>

##### `is_repeat`
Type: `bool`

---

### `LayerSurfaceScreenshotData`
Completed screenshot bytes for one physical surface within a logical canvas layer.

#### Properties
##### `id`
Type: `u32`

##### `key`
Type: `String`

##### `data`
Type: `Vec`<`u8`>

##### `width`
Type: `usize`

##### `height`
Type: `usize`

##### `origin_x`
Type: `f32`

##### `origin_y`
Type: `f32`

##### `logical_width`
Type: `f32`

##### `logical_height`
Type: `f32`

---

### `LinkStyleMessage`
Serializable style payload for link text.

#### Properties
##### `font`
Type: `Option`<[`FontPatch`](../../../api/internal/pax-message/index.md#fontpatch)>

##### `fill`
Type: `Option`<[`ColorMessage`](../../../api/internal/pax-message/index.md#colormessage)>

##### `underline`
Type: `Option`<`bool`>

##### `size`
Type: `Option`<`f64`>

---

### `LocalFontMessage`
Local bundled font payload.

#### Properties
##### `family`
Type: `Option`<`String`>

##### `path`
Type: `Option`<`String`>

##### `style`
Type: `Option`<[`FontStyleMessage`](../../../api/internal/pax-message/index.md#fontstylemessage)>

##### `weight`
Type: `Option`<[`FontWeightMessage`](../../../api/internal/pax-message/index.md#fontweightmessage)>

---

### `MaskPathPatch`
One vector coverage path entry for a native occlusion mask.

#### Properties
##### `path`
Type: `String`

##### `clips`
Type: `Vec`<`String`>

##### `opacity`
Type: `Option`<`f64`>

---

### `MessageQueue`
Serializable batch of native messages emitted for one runtime tick.

#### Properties
##### `messages`
Type: `Vec`<[`NativeMessage`](../../../api/internal/pax-message/index.md#nativemessage)>

---

### `MouseDownInterruptArgs`
Mouse-down interrupt payload.

#### Properties
##### `x`
Type: `f64`

##### `y`
Type: `f64`

##### `button`
Type: [`MouseButtonMessage`](../../../api/internal/pax-message/index.md#mousebuttonmessage)

##### `modifiers`
Type: `Vec`<[`ModifierKeyMessage`](../../../api/internal/pax-message/index.md#modifierkeymessage)>

---

### `MouseMoveInterruptArgs`
Mouse-move interrupt payload.

#### Properties
##### `x`
Type: `f64`

##### `y`
Type: `f64`

##### `button`
Type: [`MouseButtonMessage`](../../../api/internal/pax-message/index.md#mousebuttonmessage)

##### `modifiers`
Type: `Vec`<[`ModifierKeyMessage`](../../../api/internal/pax-message/index.md#modifierkeymessage)>

---

### `MouseOutInterruptArgs`
Mouse-out interrupt payload.

#### Properties
##### `x`
Type: `f64`

##### `y`
Type: `f64`

##### `button`
Type: [`MouseButtonMessage`](../../../api/internal/pax-message/index.md#mousebuttonmessage)

##### `modifiers`
Type: `Vec`<[`ModifierKeyMessage`](../../../api/internal/pax-message/index.md#modifierkeymessage)>

---

### `MouseOverInterruptArgs`
Mouse-over interrupt payload.

#### Properties
##### `x`
Type: `f64`

##### `y`
Type: `f64`

##### `button`
Type: [`MouseButtonMessage`](../../../api/internal/pax-message/index.md#mousebuttonmessage)

##### `modifiers`
Type: `Vec`<[`ModifierKeyMessage`](../../../api/internal/pax-message/index.md#modifierkeymessage)>

---

### `MouseUpInterruptArgs`
Mouse-up interrupt payload.

#### Properties
##### `x`
Type: `f64`

##### `y`
Type: `f64`

##### `button`
Type: [`MouseButtonMessage`](../../../api/internal/pax-message/index.md#mousebuttonmessage)

##### `modifiers`
Type: `Vec`<[`ModifierKeyMessage`](../../../api/internal/pax-message/index.md#modifierkeymessage)>

---

### `NativeCullPatch`
Advisory native-view residency changes from the shared geometry index.
The macOS host retains models and view instances, and may keep a cold view
attached to preserve editing, selection, overflow, or accessibility.

#### Properties
##### `cull`
Type: `Vec`<`u32`>

##### `restore`
Type: `Vec`<`u32`>

---

### `NativeImagePatch`
Create/update patch for a native image element.

#### Properties
##### `id`
Type: `u32`

##### `parent_frame`
Type: `Option`<`Option`<`u32`>>

##### `z_index`
Type: `Option`<`i32`>

##### `transform`
Type: `Option`<`Vec`<`f64`>>

##### `size_x`
Type: `Option`<`f64`>

##### `size_y`
Type: `Option`<`f64`>

##### `opacity`
Type: `Option`<`f64`>

##### `url`
Type: `Option`<`String`>

##### `fit`
Type: `Option`<`String`>

---

### `NativeMaskPatch`
Create/update patch for a native occlusion mask surface.

#### Properties
##### `id`
Type: `u32`

##### `size_x`
Type: `f64`

##### `size_y`
Type: `f64`

##### `entries`
Type: `Vec`<[`MaskPathPatch`](../../../api/internal/pax-message/index.md#maskpathpatch)>

---

### `NativeMessageQueue`
Raw FFI buffer containing serialized native messages.

#### Properties
##### `data_ptr`
Type: *`mut` [`u8`]

##### `length`
Type: `u64`

---

### `NativeVideoPatch`
Changes to a Web video element. A scrub may send just the id and time.

#### Properties
##### `id`
Type: `u32`

##### `parent_frame`
Type: `Option`<`Option`<`u32`>>

##### `z_index`
Type: `Option`<`i32`>

##### `transform`
Type: `Option`<`Vec`<`f64`>>

##### `size_x`
Type: `Option`<`f64`>

##### `size_y`
Type: `Option`<`f64`>

##### `opacity`
Type: `Option`<`f64`>

##### `url`
Type: `Option`<`String`>

##### `poster`
Type: `Option`<`String`>

##### `fit`
Type: `Option`<&'`static` `str`>

##### `autoplay`
Type: `Option`<`bool`>

##### `muted`
Type: `Option`<`bool`>

##### `looping`
Type: `Option`<`bool`>

##### `controls`
Type: `Option`<`bool`>

##### `time`
Type: `Option`<`f64`>

Nonnegative seconds hold a frame. -1 releases playback to the browser.

---

### `NavigationPatch`
Request for the chassis to navigate to a URL.

#### Properties
##### `url`
Type: `String`

##### `target`
Type: `String`

---

### `PhotoPickerAssetArgs`
Selected image metadata and optional copied bytes from a native photo picker.

#### Properties
##### `temp_id`
Type: `String`

##### `file_name`
Type: `Option`<`String`>

##### `mime_type`
Type: `String`

##### `byte_size`
Type: `u64`

##### `width`
Type: `Option`<`u32`>

##### `height`
Type: `Option`<`u32`>

##### `source_kind`
Type: `String`

##### `handle`
Type: `Option`<`String`>

##### `data`
Type: `Vec`<`u8`>

---

### `PhotoPickerInterruptArgs`
Native photo picker completion payload.

#### Properties
##### `id`
Type: `u32`

##### `request_id`
Type: `u64`

##### `status`
Type: `String`

##### `message`
Type: `Option`<`String`>

##### `photos`
Type: `Vec`<[`PhotoPickerAssetArgs`](../../../api/internal/pax-message/index.md#photopickerassetargs)>

---

### `PhotoPickerPatch`
Create/update patch for a transparent native photo picker hit target.

#### Properties
##### `id`
Type: `u32`

##### `parent_frame`
Type: `Option`<`Option`<`u32`>>

##### `z_index`
Type: `Option`<`i32`>

##### `transform`
Type: `Option`<`Vec`<`f64`>>

##### `size_x`
Type: `Option`<`f64`>

##### `size_y`
Type: `Option`<`f64`>

##### `opacity`
Type: `Option`<`f64`>

##### `trigger`
Type: `Option`<`u64`>

##### `source`
Type: `Option`<`String`>

##### `allow_multiple`
Type: `Option`<`bool`>

##### `accept`
Type: `Option`<`String`>

##### `include_bytes`
Type: `Option`<`bool`>

##### `max_bytes_per_photo`
Type: `Option`<`u64`>

---

### `RadioListPatch`
Create/update patch for a native radio list.

#### Properties
##### `id`
Type: `u32`

##### `parent_frame`
Type: `Option`<`Option`<`u32`>>

##### `z_index`
Type: `Option`<`i32`>

##### `selected_id`
Type: `Option`<`u32`>

##### `options`
Type: `Option`<`Vec`<`String`>>

##### `style`
Type: `Option`<[`TextStyleMessage`](../../../api/internal/pax-message/index.md#textstylemessage)>

##### `background_checked`
Type: `Option`<[`ColorMessage`](../../../api/internal/pax-message/index.md#colormessage)>

##### `outline_color`
Type: `Option`<[`ColorMessage`](../../../api/internal/pax-message/index.md#colormessage)>

##### `outline_width`
Type: `Option`<`f64`>

##### `background`
Type: `Option`<[`ColorMessage`](../../../api/internal/pax-message/index.md#colormessage)>

##### `transform`
Type: `Option`<`Vec`<`f64`>>

##### `size_x`
Type: `Option`<`f64`>

##### `size_y`
Type: `Option`<`f64`>

##### `opacity`
Type: `Option`<`f64`>

##### `liquid_glass`
Type: `Option`<`Option`<[`AppleLiquidGlassPatch`](../../../api/internal/pax-message/index.md#appleliquidglasspatch)>>

---

### `RenderSurfaceUpdateArgs`
Browser notification that a retained render surface must be reconfigured.

#### Properties
##### `layer_id`
Type: `Option`<`u32`>

---

### `RouteChangeInterruptArgs`
Canonical route-location payload pushed from chassis state into the runtime.

#### Properties
##### `path_segments`
Type: `Vec`<`String`>

##### `query`
Type: `HashMap`<`String`, `Vec`<`String`>>

##### `fragment`
Type: `Option`<`String`>

---

### `SafeAreaInsets`
Insets of the platform's safe rectangle, in logical window pixels.

Reported by the native iOS/iPadOS host. These are live window data, not
persisted program state, and do not automatically inset any application.

#### Properties
##### `top`
Type: `f64`

##### `right`
Type: `f64`

##### `bottom`
Type: `f64`

##### `left`
Type: `f64`

---

### `ScreenshotData`
Completed screenshot bytes returned by the chassis.

#### Properties
##### `id`
Type: `u32`

##### `data`
Type: `Vec`<`u8`>

##### `width`
Type: `usize`

##### `height`
Type: `usize`

---

### `ScreenshotPatch`
Request to capture a screenshot from the chassis.

#### Properties
##### `id`
Type: `u32`

##### `thumbnail`
Type: `bool`

A best-effort preview of the presented viewport for the project browser.

##### `scale`
Type: `Option`<`f64`>

---

### `ScrollInterruptArgs`
Location-targeted scroll delta payload.

#### Properties
##### `x`
Type: `f64`

##### `y`
Type: `f64`

##### `delta_x`
Type: `f64`

##### `delta_y`
Type: `f64`

---

### `ScrollerPatch`
Create/update patch for a native/browser-owned scroller.

#### Properties
##### `content_origin_x`
Type: `Option`<`f64`>

Internal web-host pane origin. Apply together with authored scroll commands.

##### `content_origin_y`
Type: `Option`<`f64`>

##### `auto_scroll_velocity_x`
Type: `Option`<`f64`>

Internal web-host motion in CSS pixels per second. Zero stops the clock.

##### `id`
Type: `u32`

##### `parent_frame`
Type: `Option`<`Option`<`u32`>>

##### `z_index`
Type: `Option`<`i32`>

##### `transform`
Type: `Option`<`Vec`<`f64`>>

##### `size_x`
Type: `Option`<`f64`>

##### `size_y`
Type: `Option`<`f64`>

##### `opacity`
Type: `Option`<`f64`>

##### `clip_content`
Type: `Option`<`bool`>

##### `corner_radius`
Type: `Option`<`f64`>

##### `size_inner_pane_x`
Type: `Option`<`f64`>

##### `size_inner_pane_y`
Type: `Option`<`f64`>

##### `snap_points_x`
Type: `Option`<`Vec`<`f64`>>

##### `snap_points_y`
Type: `Option`<`Vec`<`f64`>>

##### `scroll_x`
Type: `Option`<`f64`>

Authored position command, not an acknowledgement of native scrolling.

##### `scroll_y`
Type: `Option`<`f64`>

Authored position command, not an acknowledgement of native scrolling.

##### `presentation_scroll_x`
Type: `Option`<`f64`>

##### `presentation_scroll_y`
Type: `Option`<`f64`>

##### `scroll_revision_x`
Type: `Option`<`u32`>

Native input consumed when the engine produced this axis's offset.

##### `scroll_revision_y`
Type: `Option`<`u32`>

##### `scroll_enabled_x`
Type: `Option`<`bool`>

##### `scroll_enabled_y`
Type: `Option`<`bool`>

##### `content_layer_id`
Type: `Option`<`u32`>

##### `presentation_projection`
Type: `Option`<`Vec`<`f64`>>

Homogeneous host plane after ancestor scrolling, including camera depth.
An empty array clears projective presentation when returning to orthographic.

##### `presented_bounds`
Type: `Option`<[`f64`; 4]>

##### `presented_clip_bounds`
Type: `Option`<[`f64`; 4]>

##### `subtree_depth`
Type: `u32`

---

### `ScrollerPositionInterruptArgs`
Native scroller position payload, including optional presentation offsets.

#### Properties
##### `id`
Type: `u32`

##### `scroll_x`
Type: `f64`

##### `scroll_y`
Type: `f64`

##### `presentation_scroll_x`
Type: `Option`<`f64`>

##### `presentation_scroll_y`
Type: `Option`<`f64`>

##### `scroll_revision_x`
Type: `Option`<`u32`>

A stamped axis updates its bound property. Unstamped axes in the same
observation describe the physical pose only. Hosts without revision
support omit revisions and ownership and report both axes.

##### `scroll_revision_y`
Type: `Option`<`u32`>

##### `user_scrolling_x`
Type: `Option`<`bool`>

Manual input or momentum owns the horizontal offset. A host can
report an ownership change without acknowledging either position.

---

### `SelectStartArgs`
Selection-start interrupt marker payload.

---

### `SetCursorPatch`
Request for the chassis to update cursor style.

#### Properties
##### `cursor`
Type: `String`

---

### `SliderPatch`
Create/update patch for a native slider.

#### Properties
##### `id`
Type: `u32`

##### `parent_frame`
Type: `Option`<`Option`<`u32`>>

##### `z_index`
Type: `Option`<`i32`>

##### `value`
Type: `Option`<`f64`>

##### `step`
Type: `Option`<`f64`>

##### `min`
Type: `Option`<`f64`>

##### `max`
Type: `Option`<`f64`>

##### `transform`
Type: `Option`<`Vec`<`f64`>>

##### `size_x`
Type: `Option`<`f64`>

##### `size_y`
Type: `Option`<`f64`>

##### `opacity`
Type: `Option`<`f64`>

##### `accent`
Type: `Option`<[`ColorMessage`](../../../api/internal/pax-message/index.md#colormessage)>

##### `background`
Type: `Option`<[`ColorMessage`](../../../api/internal/pax-message/index.md#colormessage)>

##### `corner_radius`
Type: `Option`<`f64`>

##### `liquid_glass`
Type: `Option`<`Option`<[`AppleLiquidGlassPatch`](../../../api/internal/pax-message/index.md#appleliquidglasspatch)>>

---

### `SystemFontMessage`
System font family payload.

#### Properties
##### `family`
Type: `Option`<`String`>

##### `style`
Type: `Option`<[`FontStyleMessage`](../../../api/internal/pax-message/index.md#fontstylemessage)>

##### `weight`
Type: `Option`<[`FontWeightMessage`](../../../api/internal/pax-message/index.md#fontweightmessage)>

---

### `TapInterruptArgs`
Single-touch tap payload normalized to window coordinates.

#### Properties
##### `x`
Type: `f64`

##### `y`
Type: `f64`

---

### `TextInputArgs`
Raw text input payload delivered by a native text control.

#### Properties
##### `text`
Type: `String`

##### `id`
Type: `u32`

---

### `TextMeasurementInvalidatedArgs`
Native font metrics changed independently of the text's authored properties.

The chassis supplies the most recent measurement generation it received.
The runtime ignores stale invalidations and issues a fresh measurement
request; the chassis must not reuse an already answered response generation.

#### Properties
##### `id`
Type: `u32`

##### `generation`
Type: `u64`

---

### `TextMeasurementResponseArgs`
Chassis response to an engine-authored native text measurement request.

#### Properties
##### `id`
Type: `u32`

##### `generation`
Type: `u64`

##### `width`
Type: `f64`

##### `height`
Type: `f64`

---

### `TextPatch`
Create/update patch for native or browser-managed text.

#### Properties
##### `id`
Type: `u32`

##### `parent_frame`
Type: `Option`<`Option`<`u32`>>

##### `z_index`
Type: `Option`<`i32`>

##### `content`
Type: `Option`<`String`>

##### `editable`
Type: `Option`<`bool`>

##### `selectable`
Type: `Option`<`bool`>

##### `clip`
Type: `Option`<`bool`>

##### `markdown`
Type: `Option`<`bool`>

##### `wrap`
Type: `Option`<`bool`>

##### `transform`
Type: `Option`<`Vec`<`f64`>>

##### `transform_scroller`
Type: `Option`<`Option`<`u32`>>

Coordinate owner for `transform`: a native Scroller's content chart, or
explicit null for world/projected placement. Omitted means unchanged.

##### `size_x`
Type: `Option`<`f64`>

##### `size_y`
Type: `Option`<`f64`>

##### `opacity`
Type: `Option`<`f64`>

##### `style`
Type: `Option`<[`TextStyleMessage`](../../../api/internal/pax-message/index.md#textstylemessage)>

##### `style_link`
Type: `Option`<[`TextStyleMessage`](../../../api/internal/pax-message/index.md#textstylemessage)>

##### `measure_generation`
Type: `Option`<`u64`>

---

### `TextStyleMessage`
Serializable text style payload shared with chassis text renderers.

#### Properties
##### `font`
Type: `Option`<[`FontPatch`](../../../api/internal/pax-message/index.md#fontpatch)>

##### `font_size`
Type: `Option`<`f64`>

##### `fill`
Type: `Option`<[`ColorMessage`](../../../api/internal/pax-message/index.md#colormessage)>

##### `underline`
Type: `Option`<`bool`>

##### `align_multiline`
Type: `Option`<[`TextAlignHorizontalMessage`](../../../api/internal/pax-message/index.md#textalignhorizontalmessage)>

##### `align_vertical`
Type: `Option`<[`TextAlignVerticalMessage`](../../../api/internal/pax-message/index.md#textalignverticalmessage)>

##### `align_horizontal`
Type: `Option`<[`TextAlignHorizontalMessage`](../../../api/internal/pax-message/index.md#textalignhorizontalmessage)>

---

### `TextboxPatch`
Create/update patch for a native textbox.

#### Properties
##### `id`
Type: `u32`

##### `edit_revision`
Type: `Option`<`u32`>

Last browser edit included in this text value.

##### `parent_frame`
Type: `Option`<`Option`<`u32`>>

##### `z_index`
Type: `Option`<`i32`>

##### `transform`
Type: `Option`<`Vec`<`f64`>>

##### `size_x`
Type: `Option`<`f64`>

##### `size_y`
Type: `Option`<`f64`>

##### `opacity`
Type: `Option`<`f64`>

##### `text`
Type: `Option`<`String`>

##### `background`
Type: `Option`<[`ColorMessage`](../../../api/internal/pax-message/index.md#colormessage)>

##### `stroke_color`
Type: `Option`<[`ColorMessage`](../../../api/internal/pax-message/index.md#colormessage)>

##### `stroke_width`
Type: `Option`<`f64`>

##### `corner_radius`
Type: `Option`<`f64`>

##### `style`
Type: `Option`<[`TextStyleMessage`](../../../api/internal/pax-message/index.md#textstylemessage)>

##### `focus_on_mount`
Type: `Option`<`bool`>

##### `placeholder`
Type: `Option`<`String`>

##### `outline_color`
Type: `Option`<[`ColorMessage`](../../../api/internal/pax-message/index.md#colormessage)>

##### `outline_width`
Type: `Option`<`f64`>

##### `is_text_area`
Type: `Option`<`bool`>

##### `liquid_glass`
Type: `Option`<`Option`<[`AppleLiquidGlassPatch`](../../../api/internal/pax-message/index.md#appleliquidglasspatch)>>

---

### `TouchCancelInterruptArgs`
Touch-cancel interrupt payload.

#### Properties
##### `touches`
Type: `Vec`<[`TouchMessage`](../../../api/internal/pax-message/index.md#touchmessage)>

---

### `TouchEndInterruptArgs`
Touch-end interrupt payload.

#### Properties
##### `touches`
Type: `Vec`<[`TouchMessage`](../../../api/internal/pax-message/index.md#touchmessage)>

---

### `TouchMessage`
One touch point in a multi-touch interrupt.

#### Properties
##### `x`
Type: `f64`

##### `y`
Type: `f64`

##### `identifier`
Type: `i64`

##### `delta_x`
Type: `f64`

##### `delta_y`
Type: `f64`

---

### `TouchMoveInterruptArgs`
Touch-move interrupt payload.

#### Properties
##### `touches`
Type: `Vec`<[`TouchMessage`](../../../api/internal/pax-message/index.md#touchmessage)>

---

### `TouchStartInterruptArgs`
Touch-start interrupt payload.

#### Properties
##### `touches`
Type: `Vec`<[`TouchMessage`](../../../api/internal/pax-message/index.md#touchmessage)>

---

### `ViewportResizeArgs`
Layout viewport resize payload for the root app surface.

#### Properties
##### `width`
Type: `f64`

##### `height`
Type: `f64`

---

### `VisualViewportUpdateArgs`
Browser visual viewport payload for page-scroll-backed root scrollers.

#### Properties
##### `width`
Type: `f64`

##### `height`
Type: `f64`

##### `offset_x`
Type: `f64`

##### `offset_y`
Type: `f64`

##### `page_scroll_x`
Type: `f64`

##### `page_scroll_y`
Type: `f64`

---

### `WebFontMessage`
Web font payload, including family and source URL.

#### Properties
##### `family`
Type: `Option`<`String`>

##### `url`
Type: `Option`<`String`>

##### `style`
Type: `Option`<[`FontStyleMessage`](../../../api/internal/pax-message/index.md#fontstylemessage)>

##### `weight`
Type: `Option`<[`FontWeightMessage`](../../../api/internal/pax-message/index.md#fontweightmessage)>

---

### `WheelInterruptArgs`
Wheel interrupt payload.

#### Properties
##### `x`
Type: `f64`

##### `y`
Type: `f64`

##### `delta_x`
Type: `f64`

##### `delta_y`
Type: `f64`

##### `modifiers`
Type: `Vec`<[`ModifierKeyMessage`](../../../api/internal/pax-message/index.md#modifierkeymessage)>

---

### `WheelRegion`
Geometry for one raycastable node within a cancellable wheel scope.

#### Properties
##### `id`
Type: `u32`

##### `parent_frame`
Type: `Option`<`u32`>

##### `z_index`
Type: `i32`

##### `transform`
Type: [`f64`; 6]

##### `size_x`
Type: `f64`

##### `size_y`
Type: `f64`

##### `native`
Type: `bool`

Existing native leaves receive a listener rather than an input overlay.

---

### `WheelRegionsPatch`
Retained web input projections. They do not paint or allocate render surfaces.

#### Properties
##### `upsert`
Type: `Vec`<[`WheelRegion`](../../../api/internal/pax-message/index.md#wheelregion)>

##### `remove`
Type: `Vec`<`u32`>

---

### `YoutubeVideoPatch`
Create/update patch for an embedded YouTube video.

#### Properties
##### `id`
Type: `u32`

##### `parent_frame`
Type: `Option`<`Option`<`u32`>>

##### `z_index`
Type: `Option`<`i32`>

##### `transform`
Type: `Option`<`Vec`<`f64`>>

##### `size_x`
Type: `Option`<`f64`>

##### `size_y`
Type: `Option`<`f64`>

##### `opacity`
Type: `Option`<`f64`>

##### `url`
Type: `Option`<`String`>

## Enums
### `ColorMessage`
Serializable color payload for native/chassis messages.

#### Variants
##### `Rgba`([`f64`; 4])
##### `Rgb`([`f64`; 3])
---

### `FontPatch`
Serializable font selection payload.

#### Variants
##### `System`([`SystemFontMessage`](../../../api/internal/pax-message/index.md#systemfontmessage))
##### `Web`([`WebFontMessage`](../../../api/internal/pax-message/index.md#webfontmessage))
##### `Local`([`LocalFontMessage`](../../../api/internal/pax-message/index.md#localfontmessage))
---

### `FontStyleMessage`
Serializable font-style value.

#### Variants
##### `Normal`
##### `Italic`
##### `Oblique`
---

### `FontWeightMessage`
Serializable font-weight value.

#### Variants
##### `Thin`
##### `ExtraLight`
##### `Light`
##### `Normal`
##### `Medium`
##### `SemiBold`
##### `Bold`
##### `ExtraBold`
##### `Black`
---

### `ImageLoadInterruptArgs`
Image-load response, either by pointer or copied metadata.

#### Variants
##### `Reference`([`ImagePointerArgs`](../../../api/internal/pax-message/index.md#imagepointerargs))
##### `Data`([`ImageDataArgs`](../../../api/internal/pax-message/index.md#imagedataargs))
---

### `ModifierKeyMessage`
Normalized keyboard modifier identifier.

#### Variants
##### `Shift`
##### `Control`
##### `Alt`
##### `Command`
---

### `MouseButtonMessage`
Normalized mouse button identifier.

#### Variants
##### `Left`
##### `Right`
##### `Middle`
##### `Unknown`
---

### `NativeInterrupt`
Events and data packets sent from the chassis back into the Pax runtime.

#### Variants
##### `ChassisResizeRequestCollection`(`Vec`<[`ChassisResizeRequestArgs`](../../../api/internal/pax-message/index.md#chassisresizerequestargs)>)
##### `TextMeasurementResponse`([`TextMeasurementResponseArgs`](../../../api/internal/pax-message/index.md#textmeasurementresponseargs))
##### `TextMeasurementInvalidated`([`TextMeasurementInvalidatedArgs`](../../../api/internal/pax-message/index.md#textmeasurementinvalidatedargs))
##### `SelectStart`([`SelectStartArgs`](../../../api/internal/pax-message/index.md#selectstartargs))
##### `Focus`([`FocusInterruptArgs`](../../../api/internal/pax-message/index.md#focusinterruptargs))
##### `Scroll`([`ScrollInterruptArgs`](../../../api/internal/pax-message/index.md#scrollinterruptargs))
##### `TouchStart`([`TouchStartInterruptArgs`](../../../api/internal/pax-message/index.md#touchstartinterruptargs))
##### `TouchMove`([`TouchMoveInterruptArgs`](../../../api/internal/pax-message/index.md#touchmoveinterruptargs))
##### `TouchEnd`([`TouchEndInterruptArgs`](../../../api/internal/pax-message/index.md#touchendinterruptargs))
##### `TouchCancel`([`TouchCancelInterruptArgs`](../../../api/internal/pax-message/index.md#touchcancelinterruptargs))
##### `KeyDown`([`KeyDownInterruptArgs`](../../../api/internal/pax-message/index.md#keydowninterruptargs))
##### `KeyUp`([`KeyUpInterruptArgs`](../../../api/internal/pax-message/index.md#keyupinterruptargs))
##### `KeyPress`([`KeyPressInterruptArgs`](../../../api/internal/pax-message/index.md#keypressinterruptargs))
##### `Click`([`ClickInterruptArgs`](../../../api/internal/pax-message/index.md#clickinterruptargs))
##### `Tap`([`TapInterruptArgs`](../../../api/internal/pax-message/index.md#tapinterruptargs))
##### `DoubleClick`([`DoubleClickInterruptArgs`](../../../api/internal/pax-message/index.md#doubleclickinterruptargs))
##### `MouseMove`([`MouseMoveInterruptArgs`](../../../api/internal/pax-message/index.md#mousemoveinterruptargs))
##### `Wheel`([`WheelInterruptArgs`](../../../api/internal/pax-message/index.md#wheelinterruptargs))
##### `MouseDown`([`MouseDownInterruptArgs`](../../../api/internal/pax-message/index.md#mousedowninterruptargs))
##### `MouseUp`([`MouseUpInterruptArgs`](../../../api/internal/pax-message/index.md#mouseupinterruptargs))
##### `MouseCancel`([`MouseUpInterruptArgs`](../../../api/internal/pax-message/index.md#mouseupinterruptargs))
##### `ContextMenu`([`ContextMenuInterruptArgs`](../../../api/internal/pax-message/index.md#contextmenuinterruptargs))
##### `Image`([`ImageLoadInterruptArgs`](../../../api/internal/pax-message/index.md#imageloadinterruptargs))
##### `AddedLayer`([`AddedLayerArgs`](../../../api/internal/pax-message/index.md#addedlayerargs))
##### `TextInput`([`TextInputArgs`](../../../api/internal/pax-message/index.md#textinputargs))
##### `FormCheckboxToggle`([`FormCheckboxToggleArgs`](../../../api/internal/pax-message/index.md#formcheckboxtoggleargs))
##### `FormDropdownChange`([`FormDropdownChangeArgs`](../../../api/internal/pax-message/index.md#formdropdownchangeargs))
##### `FormSliderChange`([`FormSliderChangeArgs`](../../../api/internal/pax-message/index.md#formsliderchangeargs))
##### `FormRadioListChange`([`FormRadioListChangeArgs`](../../../api/internal/pax-message/index.md#formradiolistchangeargs))
##### `FormTextboxChange`([`FormTextboxChangeArgs`](../../../api/internal/pax-message/index.md#formtextboxchangeargs))
##### `FormTextboxInput`([`FormTextboxInputArgs`](../../../api/internal/pax-message/index.md#formtextboxinputargs))
##### `FormTextboxSubmit`([`FormTextboxSubmitArgs`](../../../api/internal/pax-message/index.md#formtextboxsubmitargs))
##### `FormButtonClick`([`FormButtonClickArgs`](../../../api/internal/pax-message/index.md#formbuttonclickargs))
##### `PhotoPicker`([`PhotoPickerInterruptArgs`](../../../api/internal/pax-message/index.md#photopickerinterruptargs))
##### `ScrollerPosition`([`ScrollerPositionInterruptArgs`](../../../api/internal/pax-message/index.md#scrollerpositioninterruptargs))
##### `BrowserConfig`([`BrowserConfigInterruptArgs`](../../../api/internal/pax-message/index.md#browserconfiginterruptargs))
##### `RenderSurfaceUpdate`([`RenderSurfaceUpdateArgs`](../../../api/internal/pax-message/index.md#rendersurfaceupdateargs))
##### `ViewportResize`([`ViewportResizeArgs`](../../../api/internal/pax-message/index.md#viewportresizeargs))
##### `SafeAreaInsets`([`SafeAreaInsets`](../../../api/internal/pax-message/index.md#safeareainsets))
##### `RouteChange`([`RouteChangeInterruptArgs`](../../../api/internal/pax-message/index.md#routechangeinterruptargs))
##### `VisualViewportUpdate`([`VisualViewportUpdateArgs`](../../../api/internal/pax-message/index.md#visualviewportupdateargs))
##### `VisualViewportDetached`
The browser no longer owns scrolling for the root scroller.

##### `Gyro`([`GyroInterruptArgs`](../../../api/internal/pax-message/index.md#gyrointerruptargs))
##### `Accel`([`AccelInterruptArgs`](../../../api/internal/pax-message/index.md#accelinterruptargs))
##### `DropFile`([`DropFileArgs`](../../../api/internal/pax-message/index.md#dropfileargs))
##### `Screenshot`([`ImageLoadInterruptArgs`](../../../api/internal/pax-message/index.md#imageloadinterruptargs))
##### `MeshLoaded` `{` `request`: `u32`, `data`: `Vec`<`u8`>, `error`: `Option`<`String`> `}`
---

### `NativeMessage`
Messages emitted by the runtime to create, update, delete, or configure native/chassis resources.

#### Variants
##### `TextMeasure`([`TextPatch`](../../../api/internal/pax-message/index.md#textpatch))
Measure a complete Text snapshot without installing an interactive view.
The result uses the same generation protocol as an ordinary TextUpdate.
A missing generation retires any detached request for this id.

##### `TextCreate`([`AnyCreatePatch`](../../../api/internal/pax-message/index.md#anycreatepatch))
##### `TextUpdate`([`TextPatch`](../../../api/internal/pax-message/index.md#textpatch))
##### `TextDelete`(`u32`)
##### `FrameCreate`([`AnyCreatePatch`](../../../api/internal/pax-message/index.md#anycreatepatch))
##### `FrameUpdate`([`FramePatch`](../../../api/internal/pax-message/index.md#framepatch))
##### `FrameDelete`(`u32`)
##### `EventBlockerCreate`([`AnyCreatePatch`](../../../api/internal/pax-message/index.md#anycreatepatch))
##### `EventBlockerUpdate`([`EventBlockerPatch`](../../../api/internal/pax-message/index.md#eventblockerpatch))
##### `EventBlockerDelete`(`u32`)
##### `CheckboxCreate`([`AnyCreatePatch`](../../../api/internal/pax-message/index.md#anycreatepatch))
##### `CheckboxUpdate`([`CheckboxPatch`](../../../api/internal/pax-message/index.md#checkboxpatch))
##### `CheckboxDelete`(`u32`)
##### `NativeImageCreate`([`AnyCreatePatch`](../../../api/internal/pax-message/index.md#anycreatepatch))
##### `NativeImageUpdate`([`NativeImagePatch`](../../../api/internal/pax-message/index.md#nativeimagepatch))
##### `NativeImageDelete`(`u32`)
##### `NativeVideoCreate`([`AnyCreatePatch`](../../../api/internal/pax-message/index.md#anycreatepatch))
##### `NativeVideoUpdate`([`NativeVideoPatch`](../../../api/internal/pax-message/index.md#nativevideopatch))
##### `NativeVideoDelete`(`u32`)
##### `YoutubeVideoCreate`([`AnyCreatePatch`](../../../api/internal/pax-message/index.md#anycreatepatch))
##### `YoutubeVideoUpdate`([`YoutubeVideoPatch`](../../../api/internal/pax-message/index.md#youtubevideopatch))
##### `YoutubeVideoDelete`(`u32`)
##### `TextboxCreate`([`AnyCreatePatch`](../../../api/internal/pax-message/index.md#anycreatepatch))
##### `TextboxUpdate`([`TextboxPatch`](../../../api/internal/pax-message/index.md#textboxpatch))
##### `TextboxDelete`(`u32`)
##### `SliderCreate`([`AnyCreatePatch`](../../../api/internal/pax-message/index.md#anycreatepatch))
##### `SliderUpdate`([`SliderPatch`](../../../api/internal/pax-message/index.md#sliderpatch))
##### `SliderDelete`(`u32`)
##### `DropdownCreate`([`AnyCreatePatch`](../../../api/internal/pax-message/index.md#anycreatepatch))
##### `DropdownUpdate`([`DropdownPatch`](../../../api/internal/pax-message/index.md#dropdownpatch))
##### `DropdownDelete`(`u32`)
##### `RadioListCreate`([`AnyCreatePatch`](../../../api/internal/pax-message/index.md#anycreatepatch))
##### `RadioListUpdate`([`RadioListPatch`](../../../api/internal/pax-message/index.md#radiolistpatch))
##### `RadioListDelete`(`u32`)
##### `ButtonCreate`([`AnyCreatePatch`](../../../api/internal/pax-message/index.md#anycreatepatch))
##### `ButtonUpdate`([`ButtonPatch`](../../../api/internal/pax-message/index.md#buttonpatch))
##### `ButtonDelete`(`u32`)
##### `PhotoPickerCreate`([`AnyCreatePatch`](../../../api/internal/pax-message/index.md#anycreatepatch))
##### `PhotoPickerUpdate`([`PhotoPickerPatch`](../../../api/internal/pax-message/index.md#photopickerpatch))
##### `PhotoPickerDelete`(`u32`)
##### `GlassSurfaceCreate`([`AnyCreatePatch`](../../../api/internal/pax-message/index.md#anycreatepatch))
##### `GlassSurfaceUpdate`([`GlassSurfacePatch`](../../../api/internal/pax-message/index.md#glasssurfacepatch))
##### `GlassSurfaceDelete`(`u32`)
##### `CompositorSurfaceCreate`([`AnyCreatePatch`](../../../api/internal/pax-message/index.md#anycreatepatch))
##### `CompositorSurfaceUpdate`([`CompositorSurfacePatch`](../../../api/internal/pax-message/index.md#compositorsurfacepatch))
##### `CompositorSurfaceDelete`(`u32`)
##### `ScrollerCreate`([`AnyCreatePatch`](../../../api/internal/pax-message/index.md#anycreatepatch))
##### `ScrollerUpdate`([`ScrollerPatch`](../../../api/internal/pax-message/index.md#scrollerpatch))
##### `ScrollerDelete`(`u32`)
##### `ImageLoad`([`ImagePatch`](../../../api/internal/pax-message/index.md#imagepatch))
##### `ShrinkLayersTo`(`u32`)
##### `NativeMaskUpdate`([`NativeMaskPatch`](../../../api/internal/pax-message/index.md#nativemaskpatch))
##### `NativeCullUpdate`([`NativeCullPatch`](../../../api/internal/pax-message/index.md#nativecullpatch))
##### `WheelRegionsUpdate`([`WheelRegionsPatch`](../../../api/internal/pax-message/index.md#wheelregionspatch))
##### `Navigate`([`NavigationPatch`](../../../api/internal/pax-message/index.md#navigationpatch))
##### `SetCursor`([`SetCursorPatch`](../../../api/internal/pax-message/index.md#setcursorpatch))
##### `Screenshot`([`ScreenshotPatch`](../../../api/internal/pax-message/index.md#screenshotpatch))
##### `MeshLoad` `{` `request`: `u32`, `path`: `String` `}`
##### `MeshCancel`(`u32`)
#### Implementations
##### `surface_id`
<pre><code class="api-signature language-rust ignore">pub fn surface_id(&amp;self) -&gt; Option&lt;u32&gt;</code></pre>

The native surface mutated by this patch. Commands, resource loads and
measurements may proceed even when a surface has yet to be presented.

---

### `TextAlignHorizontalMessage`
Serializable horizontal text alignment.

#### Variants
##### `Left`
##### `Center`
##### `Right`
---

### `TextAlignVerticalMessage`
Serializable vertical text alignment.

#### Variants
##### `Top`
##### `Center`
##### `Bottom`
