pub mod default_authoring;
pub mod http_api;
pub mod reflection;
pub mod scene;
pub mod authoring;

//FUTURE: feature-flag, only for Web builds
#[allow(unused_imports)]
use wasm_bindgen::prelude::*;

pub mod refcell_debug;
pub use serde;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Serialize)]
/// Messages emitted by the runtime to create, update, delete, or configure native/chassis resources.
pub enum NativeMessage {
    /// Measure a complete Text snapshot without installing an interactive view.
    /// The result uses the same generation protocol as an ordinary TextUpdate.
    /// A missing generation retires any detached request for this id.
    TextMeasure(TextPatch),
    TextCreate(AnyCreatePatch),
    TextUpdate(TextPatch),
    TextDelete(u32),
    FrameCreate(AnyCreatePatch),
    FrameUpdate(FramePatch),
    FrameDelete(u32),
    EventBlockerCreate(AnyCreatePatch),
    EventBlockerUpdate(EventBlockerPatch),
    EventBlockerDelete(u32),
    CheckboxCreate(AnyCreatePatch),
    CheckboxUpdate(CheckboxPatch),
    CheckboxDelete(u32),
    NativeImageCreate(AnyCreatePatch),
    NativeImageUpdate(NativeImagePatch),
    NativeImageDelete(u32),
    NativeVideoCreate(AnyCreatePatch),
    NativeVideoUpdate(NativeVideoPatch),
    NativeVideoDelete(u32),
    YoutubeVideoCreate(AnyCreatePatch),
    YoutubeVideoUpdate(YoutubeVideoPatch),
    YoutubeVideoDelete(u32),
    TextboxCreate(AnyCreatePatch),
    TextboxUpdate(TextboxPatch),
    TextboxDelete(u32),
    SliderCreate(AnyCreatePatch),
    SliderUpdate(SliderPatch),
    SliderDelete(u32),
    DropdownCreate(AnyCreatePatch),
    DropdownUpdate(DropdownPatch),
    DropdownDelete(u32),
    RadioListCreate(AnyCreatePatch),
    RadioListUpdate(RadioListPatch),
    RadioListDelete(u32),
    ButtonCreate(AnyCreatePatch),
    ButtonUpdate(ButtonPatch),
    ButtonDelete(u32),
    PhotoPickerCreate(AnyCreatePatch),
    PhotoPickerUpdate(PhotoPickerPatch),
    PhotoPickerDelete(u32),
    GlassSurfaceCreate(AnyCreatePatch),
    GlassSurfaceUpdate(GlassSurfacePatch),
    GlassSurfaceDelete(u32),
    CompositorSurfaceCreate(AnyCreatePatch),
    CompositorSurfaceUpdate(CompositorSurfacePatch),
    CompositorSurfaceDelete(u32),
    ScrollerCreate(AnyCreatePatch),
    ScrollerUpdate(ScrollerPatch),
    ScrollerDelete(u32),
    ImageLoad(ImagePatch),
    ShrinkLayersTo(u32),
    NativeMaskUpdate(NativeMaskPatch),
    NativeCullUpdate(NativeCullPatch),
    WheelRegionsUpdate(WheelRegionsPatch),
    Navigate(NavigationPatch),
    SetCursor(SetCursorPatch),
    Screenshot(ScreenshotPatch),
    MeshLoad { request: u32, path: String },
    MeshCancel(u32),
}

impl NativeMessage {
    /// The native surface mutated by this patch. Commands, resource loads and
    /// measurements may proceed even when a surface has yet to be presented.
    pub fn surface_id(&self) -> Option<u32> {
        Some(match self {
            Self::TextCreate(p)
            | Self::FrameCreate(p)
            | Self::EventBlockerCreate(p)
            | Self::CheckboxCreate(p)
            | Self::NativeImageCreate(p)
            | Self::NativeVideoCreate(p)
            | Self::YoutubeVideoCreate(p)
            | Self::TextboxCreate(p)
            | Self::SliderCreate(p)
            | Self::DropdownCreate(p)
            | Self::RadioListCreate(p)
            | Self::ButtonCreate(p)
            | Self::PhotoPickerCreate(p)
            | Self::GlassSurfaceCreate(p)
            | Self::CompositorSurfaceCreate(p)
            | Self::ScrollerCreate(p) => p.id,
            Self::TextDelete(id)
            | Self::FrameDelete(id)
            | Self::EventBlockerDelete(id)
            | Self::CheckboxDelete(id)
            | Self::NativeImageDelete(id)
            | Self::NativeVideoDelete(id)
            | Self::YoutubeVideoDelete(id)
            | Self::TextboxDelete(id)
            | Self::SliderDelete(id)
            | Self::DropdownDelete(id)
            | Self::RadioListDelete(id)
            | Self::ButtonDelete(id)
            | Self::PhotoPickerDelete(id)
            | Self::GlassSurfaceDelete(id)
            | Self::CompositorSurfaceDelete(id)
            | Self::ScrollerDelete(id) => *id,
            Self::TextUpdate(p) => p.id,
            Self::FrameUpdate(p) => p.id,
            Self::EventBlockerUpdate(p) => p.id,
            Self::CheckboxUpdate(p) => p.id,
            Self::NativeImageUpdate(p) => p.id,
            Self::NativeVideoUpdate(p) => p.id,
            Self::YoutubeVideoUpdate(p) => p.id,
            Self::TextboxUpdate(p) => p.id,
            Self::SliderUpdate(p) => p.id,
            Self::DropdownUpdate(p) => p.id,
            Self::RadioListUpdate(p) => p.id,
            Self::ButtonUpdate(p) => p.id,
            Self::PhotoPickerUpdate(p) => p.id,
            Self::GlassSurfaceUpdate(p) => p.id,
            Self::CompositorSurfaceUpdate(p) => p.id,
            Self::ScrollerUpdate(p) => p.id,
            Self::NativeMaskUpdate(p) => p.id,
            Self::ImageLoad(_)
            | Self::TextMeasure(_)
            | Self::ShrinkLayersTo(_)
            | Self::NativeCullUpdate(_)
            | Self::WheelRegionsUpdate(_)
            | Self::Navigate(_)
            | Self::SetCursor(_)
            | Self::Screenshot(_)
            | Self::MeshLoad { .. }
            | Self::MeshCancel(_) => return None,
        })
    }
}

/// Retained web input projections. They do not paint or allocate render surfaces.
#[derive(Serialize, Default)]
#[cfg_attr(debug_assertions, derive(Debug))]
pub struct WheelRegionsPatch {
    pub upsert: Vec<WheelRegion>,
    pub remove: Vec<u32>,
}

/// Geometry for one raycastable node within a cancellable wheel scope.
#[derive(Clone, PartialEq, Serialize)]
#[cfg_attr(debug_assertions, derive(Debug))]
pub struct WheelRegion {
    pub id: u32,
    pub parent_frame: Option<u32>,
    pub z_index: i32,
    pub transform: [f64; 6],
    pub size_x: f64,
    pub size_y: f64,
    /// Existing native leaves receive a listener rather than an input overlay.
    pub native: bool,
}

#[derive(Deserialize)]
#[repr(C)]
/// Events and data packets sent from the chassis back into the Pax runtime.
pub enum NativeInterrupt {
    ChassisResizeRequestCollection(Vec<ChassisResizeRequestArgs>),
    TextMeasurementResponse(TextMeasurementResponseArgs),
    TextMeasurementInvalidated(TextMeasurementInvalidatedArgs),
    SelectStart(SelectStartArgs),
    Focus(FocusInterruptArgs),
    Scroll(ScrollInterruptArgs),
    TouchStart(TouchStartInterruptArgs),
    TouchMove(TouchMoveInterruptArgs),
    TouchEnd(TouchEndInterruptArgs),
    TouchCancel(TouchCancelInterruptArgs),
    KeyDown(KeyDownInterruptArgs),
    KeyUp(KeyUpInterruptArgs),
    KeyPress(KeyPressInterruptArgs),
    Click(ClickInterruptArgs),
    Tap(TapInterruptArgs),
    DoubleClick(DoubleClickInterruptArgs),
    MouseMove(MouseMoveInterruptArgs),
    Wheel(WheelInterruptArgs),
    MouseDown(MouseDownInterruptArgs),
    MouseUp(MouseUpInterruptArgs),
    MouseCancel(MouseUpInterruptArgs),
    ContextMenu(ContextMenuInterruptArgs),
    Image(ImageLoadInterruptArgs),
    AddedLayer(AddedLayerArgs),
    TextInput(TextInputArgs),
    FormCheckboxToggle(FormCheckboxToggleArgs),
    FormDropdownChange(FormDropdownChangeArgs),
    FormSliderChange(FormSliderChangeArgs),
    FormRadioListChange(FormRadioListChangeArgs),
    FormTextboxChange(FormTextboxChangeArgs),
    FormTextboxInput(FormTextboxInputArgs),
    FormTextboxSubmit(FormTextboxSubmitArgs),
    FormButtonClick(FormButtonClickArgs),
    PhotoPicker(PhotoPickerInterruptArgs),
    // TODO: remove alias once all persisted/older web chassis payloads use `ScrollerPosition`.
    #[serde(alias = "Scrollbar")]
    ScrollerPosition(ScrollerPositionInterruptArgs),
    BrowserConfig(BrowserConfigInterruptArgs),
    RenderSurfaceUpdate(RenderSurfaceUpdateArgs),
    ViewportResize(ViewportResizeArgs),
    SafeAreaInsets(SafeAreaInsets),
    RouteChange(RouteChangeInterruptArgs),
    VisualViewportUpdate(VisualViewportUpdateArgs),
    /// The browser no longer owns scrolling for the root scroller.
    VisualViewportDetached,
    Gyro(GyroInterruptArgs),
    Accel(AccelInterruptArgs),
    DropFile(DropFileArgs),
    Screenshot(ImageLoadInterruptArgs),
    MeshLoaded {
        request: u32,
        #[serde(default, with = "serde_bytes")]
        data: Vec<u8>,
        #[serde(default)]
        error: Option<String>,
    },
}

#[derive(Deserialize)]
#[repr(C)]
/// Chassis response containing measured native control bounds.
pub struct ChassisResizeRequestArgs {
    pub id: u32,
    pub width: f64,
    pub height: f64,
}

#[derive(Deserialize)]
#[repr(C)]
/// Chassis response to an engine-authored native text measurement request.
pub struct TextMeasurementResponseArgs {
    pub id: u32,
    pub generation: u64,
    pub width: f64,
    pub height: f64,
}

#[derive(Deserialize)]
#[repr(C)]
/// Native font metrics changed independently of the text's authored properties.
///
/// The chassis supplies the most recent measurement generation it received.
/// The runtime ignores stale invalidations and issues a fresh measurement
/// request; the chassis must not reuse an already answered response generation.
pub struct TextMeasurementInvalidatedArgs {
    pub id: u32,
    pub generation: u64,
}

#[derive(Deserialize)]
#[repr(C)]
/// Checkbox state-change interrupt payload.
pub struct FormCheckboxToggleArgs {
    pub state: bool,
    pub id: u32,
}

#[derive(Deserialize)]
#[repr(C)]
/// Focus interrupt marker payload.
pub struct FocusInterruptArgs {}

#[derive(Deserialize)]
#[repr(C)]
/// Selection-start interrupt marker payload.
pub struct SelectStartArgs {}

#[derive(Deserialize)]
#[repr(C)]
/// Textbox committed-value change payload.
pub struct FormTextboxChangeArgs {
    pub text: String,
    pub id: u32,
}

#[derive(Deserialize)]
#[repr(C)]
/// Dropdown selection-change payload.
pub struct FormDropdownChangeArgs {
    pub id: u32,
    pub selected_id: u32,
}

#[derive(Deserialize)]
#[repr(C)]
/// Slider value-change payload.
pub struct FormSliderChangeArgs {
    pub id: u32,
    pub value: f64,
}

#[derive(Deserialize)]
#[repr(C)]
/// Radio-list selection-change payload.
pub struct FormRadioListChangeArgs {
    pub id: u32,
    pub selected_id: u32,
}

#[derive(Deserialize)]
#[repr(C)]
/// Raw text input payload delivered by a native text control.
pub struct TextInputArgs {
    pub text: String,
    pub id: u32,
}

#[derive(Deserialize)]
#[repr(C)]
/// Textbox in-progress input payload.
pub struct FormTextboxInputArgs {
    /// Browser edit that an eventual text patch must acknowledge.
    pub edit_revision: Option<u32>,
    pub text: String,
    pub id: u32,
}

/// Single-line native Textbox submission, carrying the final value so bindings
/// are updated before the semantic Submit event is delivered.
#[derive(Deserialize)]
#[repr(C)]
pub struct FormTextboxSubmitArgs {
    pub text: String,
    pub id: u32,
}

#[derive(Deserialize)]
#[repr(C)]
/// Native button click payload.
pub struct FormButtonClickArgs {
    pub id: u32,
}

#[derive(Deserialize, Clone)]
#[repr(C)]
/// Selected image metadata and optional copied bytes from a native photo picker.
pub struct PhotoPickerAssetArgs {
    pub temp_id: String,
    pub file_name: Option<String>,
    pub mime_type: String,
    pub byte_size: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub source_kind: String,
    pub handle: Option<String>,
    #[serde(default)]
    pub data: Vec<u8>,
}

#[derive(Deserialize, Clone)]
#[repr(C)]
/// Native photo picker completion payload.
pub struct PhotoPickerInterruptArgs {
    pub id: u32,
    pub request_id: u64,
    pub status: String,
    pub message: Option<String>,
    #[serde(default)]
    pub photos: Vec<PhotoPickerAssetArgs>,
}

#[derive(Deserialize)]
#[repr(C)]
/// Single-touch tap payload normalized to window coordinates.
pub struct TapInterruptArgs {
    pub x: f64,
    pub y: f64,
}

#[derive(Deserialize)]
#[repr(C)]
/// Location-targeted scroll delta payload.
pub struct ScrollInterruptArgs {
    pub x: f64,
    pub y: f64,
    pub delta_x: f64,
    pub delta_y: f64,
}

#[derive(Deserialize)]
#[repr(C)]
/// Native scroller position payload, including optional presentation offsets.
pub struct ScrollerPositionInterruptArgs {
    pub id: u32,
    pub scroll_x: f64,
    pub scroll_y: f64,
    pub presentation_scroll_x: Option<f64>,
    pub presentation_scroll_y: Option<f64>,
    /// A stamped axis updates its bound property. Unstamped axes in the same
    /// observation describe the physical pose only. Hosts without revision
    /// support omit revisions and ownership and report both axes.
    pub scroll_revision_x: Option<u32>,
    pub scroll_revision_y: Option<u32>,
    /// Manual input or momentum owns the horizontal offset. A host can
    /// report an ownership change without acknowledging either position.
    pub user_scrolling_x: Option<bool>,
}

#[derive(Deserialize)]
#[repr(C)]
/// Browser capability flags discovered by the web chassis.
pub struct BrowserConfigInterruptArgs {
    pub allow_scroller_vector_layers: bool,
    pub allow_nested_scroller_vector_layers: bool,
}

#[derive(Deserialize)]
#[repr(C)]
/// Browser notification that a retained render surface must be reconfigured.
pub struct RenderSurfaceUpdateArgs {
    #[serde(default)]
    pub layer_id: Option<u32>,
}

#[derive(Deserialize)]
#[repr(C)]
/// Layout viewport resize payload for the root app surface.
pub struct ViewportResizeArgs {
    pub width: f64,
    pub height: f64,
}

/// Insets of the platform's safe rectangle, in logical window pixels.
///
/// Reported by the native iOS/iPadOS host. These are live window data, not
/// persisted program state, and do not automatically inset any application.
#[derive(Deserialize, Default, Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct SafeAreaInsets {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
}

#[derive(Deserialize)]
#[repr(C)]
/// Canonical route-location payload pushed from chassis state into the runtime.
pub struct RouteChangeInterruptArgs {
    pub path_segments: Vec<String>,
    pub query: HashMap<String, Vec<String>>,
    pub fragment: Option<String>,
}

#[derive(Deserialize)]
#[repr(C)]
/// Browser visual viewport payload for page-scroll-backed root scrollers.
pub struct VisualViewportUpdateArgs {
    pub width: f64,
    pub height: f64,
    pub offset_x: f64,
    pub offset_y: f64,
    pub page_scroll_x: f64,
    pub page_scroll_y: f64,
}

#[derive(Deserialize)]
#[repr(C)]
/// Device orientation payload, in degrees.
pub struct GyroInterruptArgs {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

#[derive(Deserialize)]
#[repr(C)]
/// Device acceleration payload, in meters per second squared.
pub struct AccelInterruptArgs {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

#[derive(Deserialize)]
#[repr(C)]
/// One touch point in a multi-touch interrupt.
pub struct TouchMessage {
    pub x: f64,
    pub y: f64,
    pub identifier: i64,
    pub delta_x: f64,
    pub delta_y: f64,
}

#[derive(Deserialize)]
#[repr(C)]
/// Touch-start interrupt payload.
pub struct TouchStartInterruptArgs {
    pub touches: Vec<TouchMessage>,
}

#[derive(Deserialize)]
#[repr(C)]
/// Touch-move interrupt payload.
pub struct TouchMoveInterruptArgs {
    pub touches: Vec<TouchMessage>,
}

#[derive(Deserialize)]
#[repr(C)]
/// Touch-end interrupt payload.
pub struct TouchEndInterruptArgs {
    pub touches: Vec<TouchMessage>,
}

#[derive(Deserialize)]
#[repr(C)]
/// Touch-cancel interrupt payload.
pub struct TouchCancelInterruptArgs {
    pub touches: Vec<TouchMessage>,
}

#[derive(Deserialize)]
#[repr(C)]
/// File-drop interrupt payload.
pub struct DropFileArgs {
    pub x: f64,
    pub y: f64,
    pub name: String,
    pub mime_type: String,
    pub size: u64,
}

#[derive(Deserialize, Clone)]
#[repr(C)]
/// Normalized mouse button identifier.
pub enum MouseButtonMessage {
    Left,
    Right,
    Middle,
    Unknown,
}

#[derive(Deserialize)]
#[repr(C)]
/// Normalized keyboard modifier identifier.
pub enum ModifierKeyMessage {
    Shift,
    Control,
    Alt,
    Command,
}

#[derive(Deserialize)]
#[repr(C)]
/// Key-down interrupt payload.
pub struct KeyDownInterruptArgs {
    pub key: String,
    pub modifiers: Vec<ModifierKeyMessage>,
    pub is_repeat: bool,
}

#[derive(Deserialize)]
#[repr(C)]
/// Key-up interrupt payload.
pub struct KeyUpInterruptArgs {
    pub key: String,
    pub modifiers: Vec<ModifierKeyMessage>,
    pub is_repeat: bool,
}

#[derive(Deserialize)]
#[repr(C)]
/// Key-press interrupt payload.
pub struct KeyPressInterruptArgs {
    pub key: String,
    pub modifiers: Vec<ModifierKeyMessage>,
    pub is_repeat: bool,
}

#[derive(Deserialize)]
#[repr(C)]
/// Click interrupt payload.
pub struct ClickInterruptArgs {
    pub x: f64,
    pub y: f64,
    pub button: MouseButtonMessage,
    pub modifiers: Vec<ModifierKeyMessage>,
}

#[derive(Deserialize)]
#[repr(C)]
/// Double-click interrupt payload.
pub struct DoubleClickInterruptArgs {
    pub x: f64,
    pub y: f64,
    pub button: MouseButtonMessage,
    pub modifiers: Vec<ModifierKeyMessage>,
}

#[derive(Deserialize)]
#[repr(C)]
/// Mouse-move interrupt payload.
pub struct MouseMoveInterruptArgs {
    pub x: f64,
    pub y: f64,
    pub button: MouseButtonMessage,
    pub modifiers: Vec<ModifierKeyMessage>,
}

#[derive(Deserialize)]
#[repr(C)]
/// Wheel interrupt payload.
pub struct WheelInterruptArgs {
    pub x: f64,
    pub y: f64,
    pub delta_x: f64,
    pub delta_y: f64,
    pub modifiers: Vec<ModifierKeyMessage>,
}

#[derive(Deserialize)]
#[repr(C)]
/// Mouse-down interrupt payload.
pub struct MouseDownInterruptArgs {
    pub x: f64,
    pub y: f64,
    pub button: MouseButtonMessage,
    pub modifiers: Vec<ModifierKeyMessage>,
}

#[derive(Deserialize)]
#[repr(C)]
/// Mouse-up interrupt payload.
pub struct MouseUpInterruptArgs {
    pub x: f64,
    pub y: f64,
    pub button: MouseButtonMessage,
    pub modifiers: Vec<ModifierKeyMessage>,
}

#[derive(Deserialize)]
#[repr(C)]
/// Mouse-over interrupt payload.
pub struct MouseOverInterruptArgs {
    pub x: f64,
    pub y: f64,
    pub button: MouseButtonMessage,
    pub modifiers: Vec<ModifierKeyMessage>,
}

#[derive(Deserialize)]
#[repr(C)]
/// Mouse-out interrupt payload.
pub struct MouseOutInterruptArgs {
    pub x: f64,
    pub y: f64,
    pub button: MouseButtonMessage,
    pub modifiers: Vec<ModifierKeyMessage>,
}

#[derive(Deserialize)]
#[repr(C)]
/// Context-menu interrupt payload.
pub struct ContextMenuInterruptArgs {
    pub x: f64,
    pub y: f64,
    pub button: MouseButtonMessage,
    pub modifiers: Vec<ModifierKeyMessage>,
}

#[derive(Deserialize)]
#[repr(C)]
/// Image-load response, either by pointer or copied metadata.
pub enum ImageLoadInterruptArgs {
    Reference(ImagePointerArgs),
    Data(ImageDataArgs),
}
#[derive(Deserialize)]
#[repr(C)]
/// Image-load payload carrying a pointer to chassis-owned image bytes.
pub struct ImagePointerArgs {
    pub id: u32,
    pub path: String,
    pub image_data: u64,
    pub image_data_length: usize,
    pub width: usize,
    pub height: usize,
}

#[derive(Deserialize)]
#[repr(C)]
/// Image-load payload carrying image metadata without a byte pointer.
pub struct ImageDataArgs {
    pub id: u32,
    pub path: String,
    pub width: usize,
    pub height: usize,
}

#[repr(C)]
/// Raw FFI buffer containing serialized interrupts.
pub struct InterruptBuffer {
    pub data_ptr: *const u8,
    pub length: u64,
}

#[repr(C)]
/// Raw FFI buffer containing serialized native messages.
pub struct NativeMessageQueue {
    pub data_ptr: *mut [u8],
    pub length: u64,
}

#[derive(Serialize)]
/// Serializable batch of native messages emitted for one runtime tick.
pub struct MessageQueue {
    pub messages: Vec<NativeMessage>,
}

#[derive(Deserialize)]
#[repr(C)]
/// Chassis acknowledgement that render layers were added.
pub struct AddedLayerArgs {
    pub num_layers_added: u32,
    #[serde(default)]
    pub layer_id: Option<u32>,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Default, Serialize)]
#[repr(C)]
/// Create/update patch for a native frame host.
pub struct FramePatch {
    pub id: u32,
    /// Host-registered guest session for an InlineFrame. An empty name detaches it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inline_session: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_passthrough: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_frame: Option<Option<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub z_index: Option<i32>,
    pub clip_content: Option<bool>,
    pub corner_radius: Option<f64>,
    pub size_x: Option<f64>,
    pub size_y: Option<f64>,
    pub transform: Option<Vec<f64>>,
    /// Coordinate owner for both `transform` and `clip_path`: a native
    /// Scroller's content chart, or explicit null for world placement.
    /// Omitted means unchanged. Ownership changes co-publish geometry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transform_scroller: Option<Option<u32>>,
    pub clip_path: Option<String>,
    /// The clip is the transformed local box, rounded by `corner_radius`.
    /// False/absent keeps the arbitrary-path fallback; hosts must not infer shape
    /// from a path's bounds. Currently used by the web native-box clipping path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip_is_rect: Option<bool>,
    pub opacity: Option<f64>,
    pub presented_bounds: Option<[f64; 4]>,
    pub presented_clip_bounds: Option<[f64; 4]>,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Default, Serialize, Clone, PartialEq)]
#[repr(C)]
/// Apple-specific native liquid-glass effect payload.
pub struct AppleLiquidGlassPatch {
    pub group_id: u32,
    pub spacing: f64,
    pub interactive: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tint: Option<ColorMessage>,
    pub variant: String,
}

/// A normalized offset field sampled over a compositor surface's local bounds.
/// Each row holds interleaved X and Y bytes, left to right starting at the top.
/// A channel displaces a sample by `scale * (channel / 255 - 0.5)` logical pixels.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DisplacementMap {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    #[serde(with = "serde_bytes")]
    pub rg: Vec<u8>,
}

/// Backdrop operations sent together when the visual recipe changes.
#[derive(Debug, Serialize)]
pub struct CompositorEffectPatch {
    pub blur: f32,
    pub saturation: f32,
    pub tint: [f32; 4],
    pub edge_light: f32,
    // Absent reuses the previous field. Explicit null removes it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub displacement: Option<Option<DisplacementMap>>,
}

/// A non-interactive, rounded backdrop painted before the node's foreground.
#[derive(Default, Debug, Serialize)]
pub struct CompositorSurfacePatch {
    pub id: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_frame: Option<Option<u32>>,
    pub z_index: Option<i32>,
    pub transform: Option<Vec<f64>>,
    pub size_x: Option<f64>,
    pub size_y: Option<f64>,
    pub opacity: Option<f64>,
    pub corner_radius: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effect: Option<CompositorEffectPatch>,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Default, Serialize)]
#[repr(C)]
/// Create/update patch for a materialized native liquid-glass surface.
pub struct GlassSurfacePatch {
    pub id: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_frame: Option<Option<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub z_index: Option<i32>,
    pub transform: Option<Vec<f64>>,
    pub size_x: Option<f64>,
    pub size_y: Option<f64>,
    pub opacity: Option<f64>,
    pub corner_radius: Option<f64>,
    pub liquid_glass: Option<AppleLiquidGlassPatch>,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Default, Serialize, Clone)]
#[repr(C)]
/// One vector coverage path entry for a native occlusion mask.
pub struct MaskPathPatch {
    pub path: String,
    pub clips: Vec<String>,
    pub opacity: Option<f64>,
}

impl PartialEq for MaskPathPatch {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path
            && self.clips == other.clips
            && self.opacity.map(f64::to_bits) == other.opacity.map(f64::to_bits)
    }
}

impl Eq for MaskPathPatch {}

impl std::hash::Hash for MaskPathPatch {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.path.hash(state);
        self.clips.hash(state);
        self.opacity.map(f64::to_bits).hash(state);
    }
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Default, Serialize, Clone, PartialEq)]
#[repr(C)]
/// Create/update patch for a native occlusion mask surface.
pub struct NativeMaskPatch {
    pub id: u32,
    pub size_x: f64,
    pub size_y: f64,
    pub entries: Vec<MaskPathPatch>,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Default, Serialize)]
/// Advisory native-view residency changes from the shared geometry index.
/// The macOS host retains models and view instances, and may keep a cold view
/// attached to preserve editing, selection, overflow, or accessibility.
pub struct NativeCullPatch {
    pub cull: Vec<u32>,
    pub restore: Vec<u32>,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Default, Serialize)]
#[repr(C)]
/// Create/update patch for a native hit-test blocker with an optional solid background.
pub struct EventBlockerPatch {
    pub id: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_frame: Option<Option<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub z_index: Option<i32>,
    pub size_x: Option<f64>,
    pub size_y: Option<f64>,
    pub transform: Option<Vec<f64>>,
    pub opacity: Option<f64>,
    pub background: Option<ColorMessage>,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Default, Serialize, Clone)]
#[repr(C)]
/// Create/update patch for a native checkbox.
pub struct CheckboxPatch {
    pub id: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_frame: Option<Option<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub z_index: Option<i32>,
    pub background: Option<ColorMessage>,
    pub background_checked: Option<ColorMessage>,
    pub outline_color: Option<ColorMessage>,
    pub outline_width: Option<f64>,
    pub corner_radius: Option<f64>,
    pub transform: Option<Vec<f64>>,
    pub size_x: Option<f64>,
    pub size_y: Option<f64>,
    pub opacity: Option<f64>,
    pub checked: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub liquid_glass: Option<Option<AppleLiquidGlassPatch>>,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Default, Serialize, Clone)]
#[repr(C)]
/// Create/update patch for a native image element.
pub struct NativeImagePatch {
    pub id: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_frame: Option<Option<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub z_index: Option<i32>,
    pub transform: Option<Vec<f64>>,
    pub size_x: Option<f64>,
    pub size_y: Option<f64>,
    pub opacity: Option<f64>,
    pub url: Option<String>,
    pub fit: Option<String>,
}

/// Changes to a Web video element. A scrub may send just the id and time.
#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Default, Serialize, Clone)]
#[repr(C)]
pub struct NativeVideoPatch {
    pub id: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_frame: Option<Option<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub z_index: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transform: Option<Vec<f64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_x: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_y: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub poster: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fit: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub autoplay: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub muted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub looping: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub controls: Option<bool>,
    /// Nonnegative seconds hold a frame. -1 releases playback to the browser.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time: Option<f64>,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Default, Serialize, Clone)]
#[repr(C)]
/// Create/update patch for an embedded YouTube video.
pub struct YoutubeVideoPatch {
    pub id: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_frame: Option<Option<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub z_index: Option<i32>,
    pub transform: Option<Vec<f64>>,
    pub size_x: Option<f64>,
    pub size_y: Option<f64>,
    pub opacity: Option<f64>,
    pub url: Option<String>,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Default, Serialize, Clone)]
#[repr(C)]
/// Create/update patch for a native dropdown/select element.
pub struct DropdownPatch {
    pub id: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_frame: Option<Option<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub z_index: Option<i32>,
    pub selected_id: Option<u32>,
    pub options: Option<Vec<String>>,
    pub transform: Option<Vec<f64>>,
    pub size_x: Option<f64>,
    pub size_y: Option<f64>,
    pub opacity: Option<f64>,
    pub background: Option<ColorMessage>,
    pub stroke_color: Option<ColorMessage>,
    pub stroke_width: Option<f64>,
    pub corner_radius: Option<f64>,
    pub style: Option<TextStyleMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub liquid_glass: Option<Option<AppleLiquidGlassPatch>>,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Default, Serialize, Clone)]
#[repr(C)]
/// Create/update patch for a native radio list.
pub struct RadioListPatch {
    pub id: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_frame: Option<Option<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub z_index: Option<i32>,
    pub selected_id: Option<u32>,
    pub options: Option<Vec<String>>,
    pub style: Option<TextStyleMessage>,
    pub background_checked: Option<ColorMessage>,
    pub outline_color: Option<ColorMessage>,
    pub outline_width: Option<f64>,
    pub background: Option<ColorMessage>,
    pub transform: Option<Vec<f64>>,
    pub size_x: Option<f64>,
    pub size_y: Option<f64>,
    pub opacity: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub liquid_glass: Option<Option<AppleLiquidGlassPatch>>,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Default, Serialize, Clone)]
#[repr(C)]
/// Create/update patch for a native slider.
pub struct SliderPatch {
    pub id: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_frame: Option<Option<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub z_index: Option<i32>,
    pub value: Option<f64>,
    pub step: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub transform: Option<Vec<f64>>,
    pub size_x: Option<f64>,
    pub size_y: Option<f64>,
    pub opacity: Option<f64>,
    pub accent: Option<ColorMessage>,
    pub background: Option<ColorMessage>,
    pub corner_radius: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub liquid_glass: Option<Option<AppleLiquidGlassPatch>>,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Default, Serialize, Clone)]
#[repr(C)]
/// Create/update patch for a native textbox.
pub struct TextboxPatch {
    pub id: u32,
    /// Last browser edit included in this text value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit_revision: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_frame: Option<Option<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub z_index: Option<i32>,
    pub transform: Option<Vec<f64>>,
    pub size_x: Option<f64>,
    pub size_y: Option<f64>,
    pub opacity: Option<f64>,
    pub text: Option<String>,
    pub background: Option<ColorMessage>,
    pub stroke_color: Option<ColorMessage>,
    pub stroke_width: Option<f64>,
    pub corner_radius: Option<f64>,
    pub style: Option<TextStyleMessage>,
    pub focus_on_mount: Option<bool>,
    pub placeholder: Option<String>,
    pub outline_color: Option<ColorMessage>,
    pub outline_width: Option<f64>,
    pub is_text_area: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub liquid_glass: Option<Option<AppleLiquidGlassPatch>>,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Default, Serialize)]
#[repr(C)]
/// Create/update patch for a native button.
pub struct ButtonPatch {
    pub id: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_frame: Option<Option<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub z_index: Option<i32>,
    pub hover_color: Option<ColorMessage>,
    pub outline_stroke_color: Option<ColorMessage>,
    pub outline_stroke_width: Option<f64>,
    pub corner_radius: Option<f64>,
    pub transform: Option<Vec<f64>>,
    pub size_x: Option<f64>,
    pub size_y: Option<f64>,
    pub opacity: Option<f64>,
    pub content: Option<String>,
    pub color: Option<ColorMessage>,
    pub style: Option<TextStyleMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub liquid_glass: Option<Option<AppleLiquidGlassPatch>>,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Default, Serialize, Clone)]
#[repr(C)]
/// Create/update patch for a transparent native photo picker hit target.
pub struct PhotoPickerPatch {
    pub id: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_frame: Option<Option<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub z_index: Option<i32>,
    pub transform: Option<Vec<f64>>,
    pub size_x: Option<f64>,
    pub size_y: Option<f64>,
    pub opacity: Option<f64>,
    pub trigger: Option<u64>,
    pub source: Option<String>,
    pub allow_multiple: Option<bool>,
    pub accept: Option<String>,
    pub include_bytes: Option<bool>,
    pub max_bytes_per_photo: Option<u64>,
}

#[derive(Default, Serialize)]
#[repr(C)]
/// Style payload shared by checkbox-like controls.
pub struct CheckboxStyleMessage {
    //pub fill: Option<ColorMessage>,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Default, Serialize)]
#[repr(C)]
/// Request for the chassis to navigate to a URL.
pub struct NavigationPatch {
    pub url: String,
    pub target: String,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Default, Serialize)]
#[repr(C)]
/// Request for the chassis to update cursor style.
pub struct SetCursorPatch {
    pub cursor: String,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Default, Serialize, Clone)]
#[repr(C)]
/// Create/update patch for native or browser-managed text.
pub struct TextPatch {
    pub id: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_frame: Option<Option<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub z_index: Option<i32>,
    pub content: Option<String>,
    pub editable: Option<bool>,
    pub selectable: Option<bool>,
    pub clip: Option<bool>,
    pub markdown: Option<bool>,
    pub wrap: Option<bool>,
    pub transform: Option<Vec<f64>>,
    /// Coordinate owner for `transform`: a native Scroller's content chart, or
    /// explicit null for world/projected placement. Omitted means unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transform_scroller: Option<Option<u32>>,
    pub size_x: Option<f64>,
    pub size_y: Option<f64>,
    pub opacity: Option<f64>,
    pub style: Option<TextStyleMessage>,
    pub style_link: Option<TextStyleMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub measure_generation: Option<u64>,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Default, Serialize, Clone, PartialEq)]
#[repr(C)]
/// Serializable text style payload shared with chassis text renderers.
pub struct TextStyleMessage {
    pub font: Option<FontPatch>,
    pub font_size: Option<f64>,
    pub fill: Option<ColorMessage>,
    pub underline: Option<bool>,
    pub align_multiline: Option<TextAlignHorizontalMessage>,
    pub align_vertical: Option<TextAlignVerticalMessage>,
    pub align_horizontal: Option<TextAlignHorizontalMessage>,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Default, Serialize)]
#[repr(C)]
/// Image-load request sent to the chassis.
pub struct ImagePatch {
    pub id: u32,
    pub path: Option<String>,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Serialize, Clone, PartialEq)]
#[repr(C)]
/// Serializable color payload for native/chassis messages.
pub enum ColorMessage {
    Rgba([f64; 4]),
    Rgb([f64; 3]),
}

impl Default for ColorMessage {
    fn default() -> Self {
        ColorMessage::Rgba([1.0, 0.5, 0.0, 1.0])
    }
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Default, Serialize, Clone, PartialEq)]
#[repr(C)]
/// Serializable horizontal text alignment.
pub enum TextAlignHorizontalMessage {
    #[default]
    Left,
    Center,
    Right,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Default, Serialize, Clone, PartialEq)]
#[repr(C)]
/// Serializable vertical text alignment.
pub enum TextAlignVerticalMessage {
    #[default]
    Top,
    Center,
    Bottom,
}

#[derive(Serialize)]
#[repr(C)]
/// Serializable style payload for link text.
pub struct LinkStyleMessage {
    pub font: Option<FontPatch>,
    pub fill: Option<ColorMessage>,
    pub underline: Option<bool>,
    pub size: Option<f64>,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Default, Serialize)]
#[repr(C)]
/// Create/update patch for a native/browser-owned scroller.
pub struct ScrollerPatch {
    /// Internal web-host pane origin. Apply together with authored scroll commands.
    pub content_origin_x: Option<f64>,
    pub content_origin_y: Option<f64>,
    /// Internal web-host motion in CSS pixels per second. Zero stops the clock.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_scroll_velocity_x: Option<f64>,
    pub id: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_frame: Option<Option<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub z_index: Option<i32>,
    pub transform: Option<Vec<f64>>,
    pub size_x: Option<f64>,
    pub size_y: Option<f64>,
    pub opacity: Option<f64>,
    pub clip_content: Option<bool>,
    pub corner_radius: Option<f64>,
    pub size_inner_pane_x: Option<f64>,
    pub size_inner_pane_y: Option<f64>,
    pub snap_points_x: Option<Vec<f64>>,
    pub snap_points_y: Option<Vec<f64>>,
    /// Authored position command, not an acknowledgement of native scrolling.
    pub scroll_x: Option<f64>,
    /// Authored position command, not an acknowledgement of native scrolling.
    pub scroll_y: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presentation_scroll_x: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presentation_scroll_y: Option<f64>,
    /// Native input consumed when the engine produced this axis's offset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scroll_revision_x: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scroll_revision_y: Option<u32>,
    pub scroll_enabled_x: Option<bool>,
    pub scroll_enabled_y: Option<bool>,
    pub content_layer_id: Option<u32>,
    /// Homogeneous host plane after ancestor scrolling, including camera depth.
    /// An empty array clears projective presentation when returning to orthographic.
    pub presentation_projection: Option<Vec<f64>>,
    pub presented_bounds: Option<[f64; 4]>,
    pub presented_clip_bounds: Option<[f64; 4]>,
    pub subtree_depth: u32,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Serialize)]
#[repr(C)]
/// Common creation payload shared by native element families.
pub struct AnyCreatePatch {
    pub id: u32,
    pub parent_frame: Option<u32>,
    pub render_layer_id: u32,
}

// Possible approach to heterogeneous rich text:
// #[repr(C)]
// pub struct TextCommand {
//     pub set_font: Option<String>,
//     pub set_weight: Option<String>,
//     pub set_fill_color: Option<String>,
//     pub set_stroke_color: Option<String>,
//     pub set_decoration: Option<String>,
// }

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Serialize, Clone, PartialEq)]
#[repr(C)]
/// Serializable font selection payload.
pub enum FontPatch {
    System(SystemFontMessage),
    Web(WebFontMessage),
    Local(LocalFontMessage),
}

impl Default for FontPatch {
    fn default() -> Self {
        Self::System(SystemFontMessage::default())
    }
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Serialize, Clone, PartialEq)]
#[repr(C)]
/// System font family payload.
pub struct SystemFontMessage {
    pub family: Option<String>,
    pub style: Option<FontStyleMessage>,
    pub weight: Option<FontWeightMessage>,
}

impl Default for SystemFontMessage {
    fn default() -> Self {
        Self {
            family: Some("Brush Script MT".to_string()),
            style: Some(FontStyleMessage::Normal),
            weight: Some(FontWeightMessage::Normal),
        }
    }
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Serialize, Clone, PartialEq)]
#[repr(C)]
/// Web font payload, including family and source URL.
pub struct WebFontMessage {
    pub family: Option<String>,
    pub url: Option<String>,
    pub style: Option<FontStyleMessage>,
    pub weight: Option<FontWeightMessage>,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Serialize, Clone, PartialEq)]
#[repr(C)]
/// Local bundled font payload.
pub struct LocalFontMessage {
    pub family: Option<String>,
    pub path: Option<String>,
    pub style: Option<FontStyleMessage>,
    pub weight: Option<FontWeightMessage>,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Clone, Serialize, PartialEq)]
#[repr(C)]
/// Serializable font-style value.
pub enum FontStyleMessage {
    Normal,
    Italic,
    Oblique,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Clone, Serialize, PartialEq)]
#[repr(C)]
/// Serializable font-weight value.
pub enum FontWeightMessage {
    Thin,
    ExtraLight,
    Light,
    Normal,
    Medium,
    SemiBold,
    Bold,
    ExtraBold,
    Black,
}

#[cfg_attr(debug_assertions, derive(Debug))]
#[derive(Default, Serialize)]
#[repr(C)]
/// Request to capture a screenshot from the chassis.
pub struct ScreenshotPatch {
    pub id: u32,
    /// A best-effort preview of the presented viewport for the project browser.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub thumbnail: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
}

#[derive(Serialize, Deserialize)]
/// Completed screenshot bytes returned by the chassis.
pub struct ScreenshotData {
    pub id: u32,
    pub data: Vec<u8>,
    pub width: usize,
    pub height: usize,
}

#[derive(Serialize, Deserialize)]
/// Completed screenshot bytes for one physical surface within a logical canvas layer.
pub struct LayerSurfaceScreenshotData {
    pub id: u32,
    pub key: String,
    pub data: Vec<u8>,
    pub width: usize,
    pub height: usize,
    pub origin_x: f32,
    pub origin_y: f32,
    pub logical_width: f32,
    pub logical_height: f32,
}

#[cfg(test)]
mod native_placement_tests {
    use super::*;

    #[test]
    fn video_scrub_omits_unchanged_playback_and_placement_fields() {
        for time in [0., 1.25, -1.] {
            let message = NativeMessage::NativeVideoUpdate(NativeVideoPatch {
                id: 42,
                time: Some(time),
                ..Default::default()
            });
            assert_eq!(
                serde_json::to_value(message).unwrap(),
                serde_json::json!({"NativeVideoUpdate": {"id": 42, "time": time}})
            );
        }
    }

    #[test]
    fn text_owner_distinguishes_unchanged_world_and_scroller() {
        let mut patch = TextPatch::default();
        assert!(serde_json::to_value(&patch)
            .unwrap()
            .get("transform_scroller")
            .is_none());
        patch.transform_scroller = Some(None);
        assert!(serde_json::to_value(&patch).unwrap()["transform_scroller"].is_null());
        patch.transform_scroller = Some(Some(42));
        assert_eq!(
            serde_json::to_value(&patch).unwrap()["transform_scroller"],
            42
        );
    }

    #[test]
    fn frame_owner_distinguishes_unchanged_world_and_scroller() {
        let mut patch = FramePatch::default();
        assert!(serde_json::to_value(&patch)
            .unwrap()
            .get("transform_scroller")
            .is_none());
        patch.transform_scroller = Some(None);
        assert!(serde_json::to_value(&patch).unwrap()["transform_scroller"].is_null());
        patch.transform_scroller = Some(Some(42));
        assert_eq!(
            serde_json::to_value(&patch).unwrap()["transform_scroller"],
            42
        );
    }
}
