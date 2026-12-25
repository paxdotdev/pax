//! Native hosts measure detached controls. Until a surface joins the scene,
//! there is no recipient for intermediate positions, focus or media commands.
use pax_message::NativeMessage;

// Each batch belongs to a single surface. Keep structural messages in order
// and fold successive deltas into the view that the host will create. Match
// every field so a new patch member cannot silently disappear during staging.
pub(super) fn push(batch: &mut Vec<NativeMessage>, message: NativeMessage) {
    use NativeMessage::*;
    macro_rules! updates {
        ($($variant:ident($patch:ident) { $($field:ident),+ $(; $required:ident)? })+) => {
            match (batch.last_mut(), message) {
                $((Some($variant(previous)), $variant(next)) => {
                    let pax_message::$patch { id: _, $($field,)+ $($required,)? } = next;
                    // Some(None) clears a parent or transform owner.
                    $(if $field.is_some() { previous.$field = $field; })+
                    $(previous.$required = $required;)?
                })+
                (Some(NativeMaskUpdate(previous)), NativeMaskUpdate(next)) => *previous = next,
                (_, message) => batch.push(message),
            }
        }
    }
    updates! {
        TextUpdate(TextPatch) {
            parent_frame, z_index, content, editable, selectable, clip, markdown, wrap,
            transform, transform_scroller, size_x, size_y, opacity, style, style_link,
            measure_generation
        }
        FrameUpdate(FramePatch) {
            inline_session, input_passthrough, parent_frame, z_index, clip_content,
            corner_radius, size_x, size_y, transform, transform_scroller, clip_path,
            clip_is_rect, opacity, presented_bounds, presented_clip_bounds
        }
        EventBlockerUpdate(EventBlockerPatch) {
            parent_frame, z_index, size_x, size_y, transform, opacity, background
        }
        CheckboxUpdate(CheckboxPatch) {
            parent_frame, z_index, background, background_checked, outline_color,
            outline_width, corner_radius, transform, size_x, size_y, opacity, checked,
            liquid_glass
        }
        NativeImageUpdate(NativeImagePatch) {
            parent_frame, z_index, transform, size_x, size_y, opacity, url, fit
        }
        NativeVideoUpdate(NativeVideoPatch) {
            parent_frame, z_index, transform, size_x, size_y, opacity, url, poster, fit,
            autoplay, muted, looping, controls, time
        }
        YoutubeVideoUpdate(YoutubeVideoPatch) {
            parent_frame, z_index, transform, size_x, size_y, opacity, url
        }
        TextboxUpdate(TextboxPatch) {
            edit_revision, parent_frame, z_index, transform, size_x, size_y, opacity, text,
            background, stroke_color, stroke_width, corner_radius, style, focus_on_mount,
            placeholder, outline_color, outline_width, is_text_area, liquid_glass
        }
        SliderUpdate(SliderPatch) {
            parent_frame, z_index, value, step, min, max, transform, size_x, size_y, opacity,
            accent, background, corner_radius, liquid_glass
        }
        DropdownUpdate(DropdownPatch) {
            parent_frame, z_index, selected_id, options, transform, size_x, size_y, opacity,
            background, stroke_color, stroke_width, corner_radius, style, liquid_glass
        }
        RadioListUpdate(RadioListPatch) {
            parent_frame, z_index, selected_id, options, style, background_checked,
            outline_color, outline_width, background, transform, size_x, size_y, opacity,
            liquid_glass
        }
        ButtonUpdate(ButtonPatch) {
            parent_frame, z_index, hover_color, outline_stroke_color, outline_stroke_width,
            corner_radius, transform, size_x, size_y, opacity, content, color, style,
            liquid_glass
        }
        PhotoPickerUpdate(PhotoPickerPatch) {
            parent_frame, z_index, transform, size_x, size_y, opacity, trigger, source,
            allow_multiple, accept, include_bytes, max_bytes_per_photo
        }
        GlassSurfaceUpdate(GlassSurfacePatch) {
            parent_frame, z_index, transform, size_x, size_y, opacity, corner_radius,
            liquid_glass
        }
        ScrollerUpdate(ScrollerPatch) {
            content_origin_x, content_origin_y, auto_scroll_velocity_x, parent_frame, z_index,
            transform, size_x, size_y, opacity, clip_content, corner_radius, size_inner_pane_x,
            size_inner_pane_y, snap_points_x, snap_points_y, scroll_x, scroll_y,
            presentation_scroll_x, presentation_scroll_y, scroll_revision_x, scroll_revision_y,
            scroll_enabled_x, scroll_enabled_y, content_layer_id, presentation_projection,
            presented_bounds, presented_clip_bounds; subtree_depth
        }
    }
}
