use serde::Serialize;

const DEFAULT_SCROLLER_TARGET_TILE_BACKING_DIMENSION: f64 = 2496.0;
const DEFAULT_MIN_LOGICAL_TILE_SIZE: f64 = 256.0;
const DEFAULT_TILE_OVERSCAN_COLUMNS: i32 = 0;
const DEFAULT_TILE_OVERSCAN_ROWS: i32 = 0;
const DEFAULT_MIN_UNTILED_RENDER_DPR: f64 = 1.0;
const DEFAULT_PREWARM_VIEWPORT_PAD_X_MULTIPLIER: f64 = 1.0;
const DEFAULT_PREWARM_VIEWPORT_PAD_Y_MULTIPLIER: f64 = 1.5;
const DEFAULT_PREWARM_VIEWPORT_PAD_MIN_X: f64 = 512.0;
const DEFAULT_PREWARM_VIEWPORT_PAD_MIN_Y: f64 = 512.0;

#[derive(Clone, Copy, Debug)]
pub struct ScrollerTilingPolicy {
    pub target_tile_backing_dimension: f64,
    /// Optional scrolling-axis cap, in host viewports, rounded up in 256-physical-
    /// pixel buckets. Only the explicit-coverage planner opts into this sizing.
    /// The grid depends on the host viewport, never on its moving ancestor clip.
    pub target_tile_viewports: Option<f64>,
    pub max_tile_backing_width: Option<f64>,
    pub max_tile_backing_height: Option<f64>,
    pub max_tile_backing_area: Option<f64>,
    pub min_logical_tile_size: f64,
    pub tile_overscan_columns: i32,
    pub tile_overscan_rows: i32,
    pub min_untiled_render_dpr: f64,
    pub prewarm_viewport_pad_x_multiplier: f64,
    pub prewarm_viewport_pad_y_multiplier: f64,
    pub prewarm_viewport_pad_min_x: f64,
    pub prewarm_viewport_pad_min_y: f64,
    pub max_surfaces_per_layer: Option<usize>,
}

impl Default for ScrollerTilingPolicy {
    fn default() -> Self {
        Self {
            target_tile_backing_dimension: DEFAULT_SCROLLER_TARGET_TILE_BACKING_DIMENSION,
            target_tile_viewports: None,
            max_tile_backing_width: None,
            max_tile_backing_height: None,
            max_tile_backing_area: None,
            min_logical_tile_size: DEFAULT_MIN_LOGICAL_TILE_SIZE,
            tile_overscan_columns: DEFAULT_TILE_OVERSCAN_COLUMNS,
            tile_overscan_rows: DEFAULT_TILE_OVERSCAN_ROWS,
            min_untiled_render_dpr: DEFAULT_MIN_UNTILED_RENDER_DPR,
            prewarm_viewport_pad_x_multiplier: DEFAULT_PREWARM_VIEWPORT_PAD_X_MULTIPLIER,
            prewarm_viewport_pad_y_multiplier: DEFAULT_PREWARM_VIEWPORT_PAD_Y_MULTIPLIER,
            prewarm_viewport_pad_min_x: DEFAULT_PREWARM_VIEWPORT_PAD_MIN_X,
            prewarm_viewport_pad_min_y: DEFAULT_PREWARM_VIEWPORT_PAD_MIN_Y,
            max_surfaces_per_layer: None,
        }
    }
}

impl ScrollerTilingPolicy {
    // Canvas tiles and native residency share the warm-window policy, without
    // tying user-facing viewport proximity events to platform tiling choices.
    pub(crate) fn prewarm_padding(
        self,
        viewport_width: f64,
        viewport_height: f64,
        horizontal_scrollable: bool,
        vertical_scrollable: bool,
    ) -> (f64, f64) {
        (
            if horizontal_scrollable {
                (viewport_width * self.prewarm_viewport_pad_x_multiplier)
                    .max(self.prewarm_viewport_pad_min_x)
            } else {
                0.0
            },
            if vertical_scrollable {
                (viewport_height * self.prewarm_viewport_pad_y_multiplier)
                    .max(self.prewarm_viewport_pad_min_y)
            } else {
                0.0
            },
        )
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
/// One physical canvas surface used to render a logical Pax layer tile.
pub struct SurfaceCanvasDescriptor {
    pub id: String,
    pub key: String,
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
    pub replay_priority: i32,
    pub surface_signature: String,
    pub transform_signature: String,
    pub host_signature: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
/// Canvas tiling plan for one logical render layer.
pub struct LayerCanvasPlan {
    pub layer_id: usize,
    pub active: bool,
    pub surfaces: Vec<SurfaceCanvasDescriptor>,
}

#[derive(Clone, Copy, Debug)]
struct LogicalTileDimensions {
    width: f64,
    height: f64,
}

/// Build a one-surface plan for layers that do not need tiling.
pub fn single_surface_plan(
    layer_id: usize,
    host_signature: String,
    width: f64,
    height: f64,
) -> LayerCanvasPlan {
    let width = width.max(0.0);
    let height = height.max(0.0);
    LayerCanvasPlan {
        layer_id,
        active: true,
        surfaces: vec![SurfaceCanvasDescriptor {
            id: layer_id.to_string(),
            key: "single".to_string(),
            left: 0.0,
            top: 0.0,
            width,
            height,
            replay_priority: 0,
            surface_signature: format!("single:{width}x{height}@{host_signature}"),
            transform_signature: "0,0".to_string(),
            host_signature,
        }],
    }
}

/// Build a tile window for a scrollable vector layer.
pub fn scroller_canvas_plan(
    layer_id: usize,
    host_signature: String,
    content_width: f64,
    content_height: f64,
    viewport_width: f64,
    viewport_height: f64,
    scroll_x: f64,
    scroll_y: f64,
    device_pixel_ratio: f64,
) -> LayerCanvasPlan {
    scroller_canvas_plan_with_policy(
        layer_id,
        host_signature,
        content_width,
        content_height,
        viewport_width,
        viewport_height,
        scroll_x,
        scroll_y,
        device_pixel_ratio,
        ScrollerTilingPolicy::default(),
    )
}

pub fn scroller_canvas_plan_with_policy(
    layer_id: usize,
    host_signature: String,
    content_width: f64,
    content_height: f64,
    viewport_width: f64,
    viewport_height: f64,
    scroll_x: f64,
    scroll_y: f64,
    device_pixel_ratio: f64,
    policy: ScrollerTilingPolicy,
) -> LayerCanvasPlan {
    let content_width = content_width.max(0.0);
    let content_height = content_height.max(0.0);
    let viewport_width = clamp_dimension(viewport_width, content_width);
    let viewport_height = clamp_dimension(viewport_height, content_height);
    let scroll_x = clamp_offset(scroll_x, content_width, viewport_width);
    let scroll_y = clamp_offset(scroll_y, content_height, viewport_height);
    let dpr = valid_density(device_pixel_ratio);

    if can_render_as_single_surface(content_width, content_height, dpr, policy) {
        return single_surface_plan(layer_id, host_signature, content_width, content_height);
    }

    let horizontal_scrollable = content_width > viewport_width + 0.5;
    let vertical_scrollable = content_height > viewport_height + 0.5;
    let tile_dimensions = compute_logical_tile_dimensions(
        content_width,
        content_height,
        None,
        horizontal_scrollable,
        vertical_scrollable,
        dpr,
        policy,
    );
    if content_width <= tile_dimensions.width && content_height <= tile_dimensions.height {
        return single_surface_plan(layer_id, host_signature, content_width, content_height);
    }

    let max_column = ((content_width / tile_dimensions.width).ceil() as i32 - 1).max(0);
    let max_row = ((content_height / tile_dimensions.height).ceil() as i32 - 1).max(0);
    let (pad_x, pad_y) = policy.prewarm_padding(
        viewport_width,
        viewport_height,
        horizontal_scrollable,
        vertical_scrollable,
    );
    let padded_viewport_width = viewport_width + pad_x * 2.0;
    let padded_viewport_height = viewport_height + pad_y * 2.0;
    let padded_scroll_x = clamp_offset(scroll_x - pad_x, content_width, padded_viewport_width);
    let padded_scroll_y = clamp_offset(scroll_y - pad_y, content_height, padded_viewport_height);
    let overscan_columns = if horizontal_scrollable {
        policy.tile_overscan_columns.max(0)
    } else {
        0
    };
    let overscan_rows = if vertical_scrollable {
        policy.tile_overscan_rows.max(0)
    } else {
        0
    };
    let active_columns = (max_column + 1).min(
        visible_tile_span(padded_viewport_width, tile_dimensions.width, true)
            + overscan_columns * 2,
    );
    let active_rows = (max_row + 1).min(
        visible_tile_span(padded_viewport_height, tile_dimensions.height, true) + overscan_rows * 2,
    );
    let min_active_columns = (max_column + 1).min(visible_tile_span(
        viewport_width,
        tile_dimensions.width,
        true,
    ));
    let min_active_rows = (max_row + 1).min(visible_tile_span(
        viewport_height,
        tile_dimensions.height,
        true,
    ));
    let (active_columns, active_rows) = clamp_active_tile_window(
        active_columns,
        active_rows,
        min_active_columns,
        min_active_rows,
        horizontal_scrollable,
        vertical_scrollable,
        policy.max_surfaces_per_layer,
    );
    let start_column = clamp_window_start(
        (padded_scroll_x / tile_dimensions.width).floor() as i32 - overscan_columns,
        max_column,
        active_columns,
    );
    let start_row = clamp_window_start(
        (padded_scroll_y / tile_dimensions.height).floor() as i32 - overscan_rows,
        max_row,
        active_rows,
    );
    let end_column = max_column.min(start_column + active_columns - 1);
    let end_row = max_row.min(start_row + active_rows - 1);

    let mut surfaces = Vec::new();
    for row in start_row..=end_row {
        for column in start_column..=end_column {
            let slot_column = column.rem_euclid(active_columns);
            let slot_row = row.rem_euclid(active_rows);
            let left = column as f64 * tile_dimensions.width;
            let top = row as f64 * tile_dimensions.height;
            let width = (content_width - left).min(tile_dimensions.width).max(1.0);
            let height = (content_height - top).min(tile_dimensions.height).max(1.0);
            let replay_priority = tile_replay_priority(
                left,
                top,
                width,
                height,
                scroll_x,
                scroll_y,
                viewport_width,
                viewport_height,
                tile_dimensions.width,
                tile_dimensions.height,
            );
            let key = format!("{slot_column}:{slot_row}");
            let id = format!("layer-{layer_id}-tile-{slot_column}-{slot_row}");
            let surface_signature = format!(
                "tile:{slot_column},{slot_row}:{width}x{height}:{viewport_width}x{viewport_height}:{host_signature}"
            );
            let transform_signature = format!("{left},{top}");
            surfaces.push(SurfaceCanvasDescriptor {
                id,
                key,
                left,
                top,
                width,
                height,
                replay_priority,
                surface_signature,
                transform_signature,
                host_signature: host_signature.clone(),
            });
        }
    }
    surfaces.sort_by(|left, right| {
        left.key
            .cmp(&right.key)
            .then_with(|| left.transform_signature.cmp(&right.transform_signature))
    });

    LayerCanvasPlan {
        layer_id,
        active: true,
        surfaces,
    }
}

fn valid_density(value: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        1.0
    }
}

/// Select content-anchored tiles from an already clipped preparation region.
/// Unlike the compatibility planner, this does not add another warm margin or
/// crop tile dimensions to a changing clip. Identity is the absolute grid cell,
/// so adding/removing optional coverage cannot rename surviving visible tiles.
pub fn scroller_canvas_plan_for_coverage(
    layer_id: usize,
    host_signature: String,
    content: [f64; 2],
    viewport: [f64; 2],
    coverage: super::surface_scheduling::CoverageRect,
    device_pixel_ratio: f64,
    policy: ScrollerTilingPolicy,
) -> LayerCanvasPlan {
    scroller_canvas_plan_for_coverage_at_origin(
        layer_id,
        host_signature,
        content,
        [0.0; 2],
        viewport,
        coverage,
        device_pixel_ratio,
        policy,
    )
}

/// Content-anchored tiles for a finite pane whose origin can move independently
/// of its contents. A recenter keeps tile IDs, geometry, and painted pixels stable;
/// only tiles at the finite pane boundaries may be clipped differently.
pub fn scroller_canvas_plan_for_coverage_at_origin(
    layer_id: usize,
    host_signature: String,
    content: [f64; 2],
    origin: [f64; 2],
    viewport: [f64; 2],
    coverage: super::surface_scheduling::CoverageRect,
    device_pixel_ratio: f64,
    policy: ScrollerTilingPolicy,
) -> LayerCanvasPlan {
    let mut plan = LayerCanvasPlan {
        layer_id,
        active: true,
        surfaces: Vec::new(),
    };
    if !coverage.has_area()
        || content.iter().any(|v| !v.is_finite() || *v <= 0.0)
        || origin.iter().any(|v| !v.is_finite())
    {
        return plan;
    }
    let dims = compute_logical_tile_dimensions(
        content[0],
        content[1],
        Some(viewport),
        content[0] > viewport[0] + 0.5,
        content[1] > viewport[1] + 0.5,
        valid_density(device_pixel_ratio),
        policy,
    );
    let end = [origin[0] + content[0], origin[1] + content[1]];
    let start_column = (coverage.left.max(origin[0]) / dims.width).floor() as i64;
    let start_row = (coverage.top.max(origin[1]) / dims.height).floor() as i64;
    let end_column = (coverage.right.min(end[0]) / dims.width).ceil() as i64;
    let end_row = (coverage.bottom.min(end[1]) / dims.height).ceil() as i64;
    for row in start_row..end_row {
        for column in start_column..end_column {
            let cell_left = column as f64 * dims.width;
            let cell_top = row as f64 * dims.height;
            let left = cell_left.max(origin[0]);
            let top = cell_top.max(origin[1]);
            let width = (cell_left + dims.width).min(end[0]) - left;
            let height = (cell_top + dims.height).min(end[1]) - top;
            let key = format!("{column}:{row}");
            plan.surfaces.push(SurfaceCanvasDescriptor {
                id: format!("layer-{layer_id}-cell-{column}-{row}"),
                key,
                left,
                top,
                width,
                height,
                replay_priority: 0,
                surface_signature: format!("cell:{column},{row}:{width}x{height}:{host_signature}"),
                transform_signature: format!("{left},{top}"),
                host_signature: host_signature.clone(),
            });
        }
    }
    plan
}

fn compute_logical_tile_size(device_pixel_ratio: f64, policy: ScrollerTilingPolicy) -> f64 {
    let tile_size = (policy.target_tile_backing_dimension.max(1.0) / device_pixel_ratio).floor();
    tile_size.max(policy.min_logical_tile_size.max(1.0))
}

fn compute_logical_tile_dimensions(
    content_width: f64,
    content_height: f64,
    viewport: Option<[f64; 2]>,
    horizontal_scrollable: bool,
    vertical_scrollable: bool,
    device_pixel_ratio: f64,
    policy: ScrollerTilingPolicy,
) -> LogicalTileDimensions {
    let target_tile_size = compute_logical_tile_size(device_pixel_ratio, policy);
    let max_width = max_logical_tile_width(device_pixel_ratio, policy);
    let max_height = max_logical_tile_height(device_pixel_ratio, policy);
    let mut width = target_tile_size.min(max_width).max(1.0);
    let mut height = target_tile_size.min(max_height).max(1.0);

    if let (Some(viewport), Some(span)) = (viewport, policy.target_tile_viewports) {
        if span.is_finite() && span > 0.0 {
            let cap = |extent: f64| {
                let physical = extent.max(1.0) * device_pixel_ratio * span;
                ((physical / 256.0).ceil().max(1.0) * 256.0 / device_pixel_ratio)
                    .floor()
                    .max(1.0)
            };
            if horizontal_scrollable {
                let limit = if vertical_scrollable {
                    width
                } else {
                    max_width
                };
                width = limit.min(cap(viewport[0]));
            }
            if vertical_scrollable {
                let limit = if horizontal_scrollable {
                    height
                } else {
                    max_height
                };
                height = limit.min(cap(viewport[1]));
            }
        }
    }

    if vertical_scrollable && !horizontal_scrollable {
        width = content_width.max(1.0).min(max_width).max(1.0);
        height = constrain_axis_by_area(height, width, device_pixel_ratio, policy);
    } else if horizontal_scrollable && !vertical_scrollable {
        height = content_height.max(1.0).min(max_height).max(1.0);
        width = constrain_axis_by_area(width, height, device_pixel_ratio, policy);
    } else {
        (width, height) = constrain_tile_area(width, height, device_pixel_ratio, policy);
    }

    LogicalTileDimensions { width, height }
}

fn can_render_as_single_surface(
    content_width: f64,
    content_height: f64,
    desired_dpr: f64,
    policy: ScrollerTilingPolicy,
) -> bool {
    let safe_width = content_width.max(1.0);
    let safe_height = content_height.max(1.0);
    let backing_width = max_tile_backing_width(policy);
    let backing_height = max_tile_backing_height(policy);
    let backing_area = max_tile_backing_area(policy);
    let single_surface_dpr = desired_dpr
        .min(backing_width / safe_width)
        .min(backing_height / safe_height)
        .min((backing_area / (safe_width * safe_height)).sqrt());
    // Tiling is the allocation escape hatch, not reduced visual resolution.
    // A chassis may require a stricter floor, but never less than screen density.
    single_surface_dpr >= desired_dpr.max(policy.min_untiled_render_dpr.max(0.0))
}

fn max_tile_backing_width(policy: ScrollerTilingPolicy) -> f64 {
    finite_positive_or(
        policy.max_tile_backing_width,
        policy.target_tile_backing_dimension,
    )
}

fn max_tile_backing_height(policy: ScrollerTilingPolicy) -> f64 {
    finite_positive_or(
        policy.max_tile_backing_height,
        policy.target_tile_backing_dimension,
    )
}

fn max_tile_backing_area(policy: ScrollerTilingPolicy) -> f64 {
    finite_positive_or(
        policy.max_tile_backing_area,
        max_tile_backing_width(policy) * max_tile_backing_height(policy),
    )
}

fn finite_positive_or(value: Option<f64>, fallback: f64) -> f64 {
    value
        .filter(|value| value.is_finite() && *value > 0.0)
        .unwrap_or(fallback)
        .max(1.0)
}

fn max_logical_tile_width(device_pixel_ratio: f64, policy: ScrollerTilingPolicy) -> f64 {
    (max_tile_backing_width(policy) / valid_density(device_pixel_ratio))
        .floor()
        .max(1.0)
}

fn max_logical_tile_height(device_pixel_ratio: f64, policy: ScrollerTilingPolicy) -> f64 {
    (max_tile_backing_height(policy) / valid_density(device_pixel_ratio))
        .floor()
        .max(1.0)
}

fn backing_extent(logical_extent: f64, device_pixel_ratio: f64) -> f64 {
    (logical_extent.max(1.0) * valid_density(device_pixel_ratio))
        .ceil()
        .max(1.0)
}

fn backing_area(width: f64, height: f64, device_pixel_ratio: f64) -> f64 {
    backing_extent(width, device_pixel_ratio) * backing_extent(height, device_pixel_ratio)
}

fn constrain_axis_by_area(
    axis: f64,
    cross_axis: f64,
    device_pixel_ratio: f64,
    policy: ScrollerTilingPolicy,
) -> f64 {
    let max_area = max_tile_backing_area(policy);
    let cross_backing = backing_extent(cross_axis, device_pixel_ratio);
    let max_axis_pixels = (max_area / cross_backing).floor();
    let max_axis = (max_axis_pixels / valid_density(device_pixel_ratio))
        .floor()
        .max(1.0);
    axis.min(max_axis).max(1.0)
}

fn constrain_tile_area(
    mut width: f64,
    mut height: f64,
    device_pixel_ratio: f64,
    policy: ScrollerTilingPolicy,
) -> (f64, f64) {
    let max_area = max_tile_backing_area(policy);
    let area = backing_area(width, height, device_pixel_ratio);
    if area <= max_area {
        return (width, height);
    }

    let scale = (max_area / area).sqrt().min(1.0);
    width = (width * scale).floor().max(1.0);
    height = (height * scale).floor().max(1.0);
    if backing_area(width, height, device_pixel_ratio) > max_area {
        height = constrain_axis_by_area(height, width, device_pixel_ratio, policy);
    }
    if backing_area(width, height, device_pixel_ratio) > max_area {
        width = constrain_axis_by_area(width, height, device_pixel_ratio, policy);
    }
    (width.max(1.0), height.max(1.0))
}

fn tile_replay_priority(
    tile_left: f64,
    tile_top: f64,
    tile_width: f64,
    tile_height: f64,
    viewport_left: f64,
    viewport_top: f64,
    viewport_width: f64,
    viewport_height: f64,
    tile_step_width: f64,
    tile_step_height: f64,
) -> i32 {
    let tile_right = tile_left + tile_width;
    let tile_bottom = tile_top + tile_height;
    let viewport_right = viewport_left + viewport_width;
    let viewport_bottom = viewport_top + viewport_height;

    let intersects = tile_right >= viewport_left
        && tile_left <= viewport_right
        && tile_bottom >= viewport_top
        && tile_top <= viewport_bottom;
    if intersects {
        return 0;
    }

    let dx = if tile_right < viewport_left {
        viewport_left - tile_right
    } else if tile_left > viewport_right {
        tile_left - viewport_right
    } else {
        0.0
    };
    let dy = if tile_bottom < viewport_top {
        viewport_top - tile_bottom
    } else if tile_top > viewport_bottom {
        tile_top - viewport_bottom
    } else {
        0.0
    };

    let x_priority = if dx > 0.0 {
        (dx / tile_step_width.max(1.0)).ceil() as i32
    } else {
        0
    };
    let y_priority = if dy > 0.0 {
        (dy / tile_step_height.max(1.0)).ceil() as i32
    } else {
        0
    };
    (x_priority.max(y_priority) + 1).max(1)
}

fn clamp_active_tile_window(
    mut active_columns: i32,
    mut active_rows: i32,
    min_active_columns: i32,
    min_active_rows: i32,
    horizontal_scrollable: bool,
    vertical_scrollable: bool,
    max_surfaces: Option<usize>,
) -> (i32, i32) {
    let Some(max_surfaces) = max_surfaces else {
        return (active_columns.max(1), active_rows.max(1));
    };
    let max_surfaces = max_surfaces.max(1) as i32;

    // First trim only the axis that can actually scroll. This preserves visible-axis coverage
    // whenever the platform cap is large enough to fit the viewport tile span.
    while active_columns * active_rows > max_surfaces {
        let can_trim_rows = vertical_scrollable && active_rows > min_active_rows.max(1);
        let can_trim_columns = horizontal_scrollable && active_columns > min_active_columns.max(1);
        if can_trim_rows && (!can_trim_columns || active_rows >= active_columns) {
            active_rows -= 1;
            continue;
        }
        if can_trim_columns {
            active_columns -= 1;
            continue;
        }
        if can_trim_rows {
            active_rows -= 1;
            continue;
        }
        break;
    }

    // A too-small platform cap is a hard constraint. Fall back to shrinking whichever dimension
    // is larger rather than allowing a plan the chassis cannot materialize.
    while active_columns * active_rows > max_surfaces && (active_columns > 1 || active_rows > 1) {
        if active_rows >= active_columns && active_rows > 1 {
            active_rows -= 1;
        } else if active_columns > 1 {
            active_columns -= 1;
        } else {
            active_rows -= 1;
        }
    }

    (active_columns.max(1), active_rows.max(1))
}

fn clamp_dimension(value: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.max(0.0).min(fallback.max(0.0))
    } else {
        fallback.max(0.0)
    }
}

fn clamp_offset(value: f64, content: f64, viewport: f64) -> f64 {
    if content <= viewport {
        return 0.0;
    }
    if !value.is_finite() {
        return 0.0;
    }
    value.max(0.0).min((content - viewport).max(0.0))
}

fn visible_tile_span(viewport_size: f64, tile_size: f64, include_extra_slot: bool) -> i32 {
    let base = (viewport_size.max(0.0) / tile_size).ceil() as i32;
    let extra = if include_extra_slot { 1 } else { 0 };
    (base + extra).max(1)
}

fn clamp_window_start(value: i32, max_index: i32, window_size: i32) -> i32 {
    clamp_index(value, (max_index - window_size + 1).max(0))
}

fn clamp_index(value: i32, max: i32) -> i32 {
    value.max(0).min(max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_grid_aligned_pane_rebase_preserves_tile_identity_and_paint_coordinates() {
        use super::super::surface_scheduling::CoverageRect;
        for dpr in [1.0, 1.25, 2.0, 2.5] {
            for direction in [-1.0, 1.0] {
                let origin = direction * 16082.0;
                let x = if direction > 0.0 { 42000.25 } else { 6000.25 };
                let coverage = CoverageRect {
                    left: x - 2000.0,
                    top: 0.0,
                    right: x + 3800.0,
                    bottom: 534.0,
                };
                let plan = |origin| {
                    scroller_canvas_plan_for_coverage_at_origin(
                        4,
                        "scroller:511".into(),
                        [50046.0, 534.0],
                        [origin, 0.0],
                        [1800.0, 534.0],
                        coverage,
                        dpr,
                        ScrollerTilingPolicy::default(),
                    )
                };
                let before = plan(0.0);
                let after = plan(origin);
                assert!(!before.surfaces.is_empty());
                assert_eq!(before.surfaces.len(), after.surfaces.len());
                for (a, b) in before.surfaces.iter().zip(&after.surfaces) {
                    assert_eq!(
                        (
                            &a.id,
                            &a.key,
                            a.left,
                            a.top,
                            a.width,
                            a.height,
                            &a.surface_signature,
                            &a.transform_signature,
                            &a.host_signature
                        ),
                        (
                            &b.id,
                            &b.key,
                            b.left,
                            b.top,
                            b.width,
                            b.height,
                            &b.surface_signature,
                            &b.transform_signature,
                            &b.host_signature
                        )
                    );
                }
            }
        }
    }

    #[test]
    fn translated_panes_support_negative_cells_and_clip_their_real_boundaries() {
        use super::super::surface_scheduling::CoverageRect;
        let plan = scroller_canvas_plan_for_coverage_at_origin(
            4,
            "host".into(),
            [4000.0, 500.0],
            [-3000.25, 0.0],
            [1800.0, 500.0],
            CoverageRect {
                left: -4000.0,
                top: 0.0,
                right: 2000.0,
                bottom: 500.0,
            },
            2.0,
            ScrollerTilingPolicy::default(),
        );
        assert_eq!(plan.surfaces.first().unwrap().left, -3000.25);
        let last = plan.surfaces.last().unwrap();
        assert_eq!(last.left + last.width, 999.75);
        assert!(plan.surfaces.iter().all(|s| s.width > 0.0));
    }

    #[test]
    fn viewport_sized_cells_are_stable_across_clipping_and_equivalent_scales() {
        use super::super::surface_scheduling::CoverageRect;
        let policy = ScrollerTilingPolicy {
            target_tile_viewports: Some(1.0),
            ..Default::default()
        };
        let plan = |scale: f64, left: f64, right: f64| {
            scroller_canvas_plan_for_coverage(
                4,
                "host".into(),
                [6000.0 * scale, 200.0 * scale],
                [374.0 * scale, 200.0 * scale],
                CoverageRect {
                    left: left * scale,
                    top: 0.0,
                    right: right * scale,
                    bottom: 200.0 * scale,
                },
                2.0 / scale,
                policy,
            )
        };
        let initial = plan(1.0, 0.0, 374.0);
        assert_eq!(initial.surfaces.len(), 1);
        assert_eq!(initial.surfaces[0].width, 384.0);
        let moved = plan(1.0, 100.0, 474.0);
        assert_eq!(moved.surfaces.len(), 2);
        assert_eq!(
            initial.surfaces[0].surface_signature,
            moved.surfaces[0].surface_signature
        );
        assert_eq!(
            initial.surfaces[0].transform_signature,
            moved.surfaces[0].transform_signature
        );
        let doubled = plan(2.0, 0.0, 374.0);
        assert_eq!(doubled.surfaces[0].width, initial.surfaces[0].width * 2.0);
        assert_eq!(plan(1.0, 384.0, 768.0).surfaces.len(), 1);
    }

    #[test]
    fn viewport_sizing_rounds_up_but_preserves_hard_caps_and_default_native_policy() {
        for density in [0.25, 0.5, 1.0, 1.5, 2.0, 2.2, 3.0] {
            let policy = ScrollerTilingPolicy {
                target_tile_viewports: Some(1.0),
                max_tile_backing_area: Some(2048.0 * 2048.0),
                max_tile_backing_width: Some(2048.0),
                max_tile_backing_height: Some(2048.0),
                ..Default::default()
            };
            let dims = compute_logical_tile_dimensions(
                6000.0,
                9000.0,
                Some([374.0, 712.0]),
                true,
                true,
                density,
                policy,
            );
            assert!((dims.width * density).ceil() <= 2048.0);
            assert!((dims.height * density).ceil() <= 2048.0);
            assert!(dims.width >= 374.0 || dims.width * density >= 2048.0 - density);
            assert!(dims.width * density <= (374.0 * density / 256.0).ceil() * 256.0);
        }
        assert!(ScrollerTilingPolicy::default()
            .target_tile_viewports
            .is_none());
    }

    #[test]
    fn a_shallow_strip_spans_its_viewport_under_both_backing_limits() {
        let policy = ScrollerTilingPolicy {
            target_tile_viewports: Some(1.0),
            max_tile_backing_width: Some(8192.0),
            max_tile_backing_height: Some(8192.0),
            max_tile_backing_area: Some(2496.0 * 2496.0),
            ..Default::default()
        };
        let horizontal = compute_logical_tile_dimensions(
            16000.0,
            255.0,
            Some([1440.0, 255.0]),
            true,
            false,
            2.0,
            policy,
        );
        assert_eq!((horizontal.width, horizontal.height), (1536.0, 255.0));
        let vertical = compute_logical_tile_dimensions(
            255.0,
            16000.0,
            Some([255.0, 1440.0]),
            false,
            true,
            2.0,
            policy,
        );
        assert_eq!((vertical.width, vertical.height), (255.0, 1536.0));
        let both = compute_logical_tile_dimensions(
            16000.0,
            16000.0,
            Some([1440.0, 1440.0]),
            true,
            true,
            2.0,
            policy,
        );
        assert_eq!((both.width, both.height), (1248.0, 1248.0));
        // Rounding a fractional density up to backing pixels can exceed the
        // area limit even when the unrounded logical dimensions fit.
        let policy = ScrollerTilingPolicy {
            max_tile_backing_area: Some(2097152.0),
            ..policy
        };
        let narrow = compute_logical_tile_dimensions(
            141.0,
            16000.0,
            Some([141.0, 5000.0]),
            false,
            true,
            2.2,
            policy,
        );
        assert_eq!(narrow.height, 3064.0);
        assert!(backing_area(narrow.width, narrow.height, 2.2) <= 2097152.0);
    }

    #[test]
    fn clipped_coverage_changes_do_not_resize_or_rename_surviving_cells() {
        use super::super::surface_scheduling::CoverageRect;
        let plan = |left, right| {
            scroller_canvas_plan_for_coverage(
                4,
                "host".into(),
                [20000.0, 200.0],
                [1000.0, 200.0],
                CoverageRect {
                    left,
                    top: 0.0,
                    right,
                    bottom: 200.0,
                },
                2.0,
                Default::default(),
            )
        };
        let small = plan(10.0, 100.0);
        let wider = plan(500.0, 3000.0);
        assert_eq!(small.surfaces.len(), 1);
        assert_eq!(small.surfaces[0].id, wider.surfaces[0].id);
        assert_eq!(
            small.surfaces[0].surface_signature,
            wider.surfaces[0].surface_signature
        );
        assert_eq!(
            small.surfaces[0].transform_signature,
            wider.surfaces[0].transform_signature
        );
        assert_eq!(wider.surfaces.len(), 3);
        assert_eq!(
            plan(1248.0, 2496.0).surfaces.len(),
            1,
            "exact edge does not add a redundant cell"
        );
    }

    #[test]
    fn explicit_coverage_respects_backend_limits_even_below_local_one_x() {
        use super::super::surface_scheduling::CoverageRect;
        for density in [0.25, 0.5, 1.0, 2.0, 2.2, 3.0] {
            let policy = ScrollerTilingPolicy {
                max_tile_backing_width: Some(2048.0),
                max_tile_backing_height: Some(2048.0),
                max_tile_backing_area: Some(2048.0 * 2048.0),
                ..Default::default()
            };
            let p = scroller_canvas_plan_for_coverage(
                4,
                "host".into(),
                [20000.0, 20000.0],
                [800.0, 600.0],
                CoverageRect {
                    left: 350.0,
                    top: 350.0,
                    right: 1150.0,
                    bottom: 950.0,
                },
                density,
                policy,
            );
            assert!(!p.surfaces.is_empty());
            for tile in p.surfaces {
                assert!((tile.width * density).ceil() <= 2048.0);
                assert!((tile.height * density).ceil() <= 2048.0);
            }
        }
    }

    #[test]
    fn single_surface_must_fit_at_requested_screen_density() {
        let policy = ScrollerTilingPolicy::default();
        assert!(can_render_as_single_surface(2000.0, 600.0, 1.0, policy));
        assert!(!can_render_as_single_surface(2000.0, 600.0, 2.0, policy));
        assert!(!can_render_as_single_surface(1000.0, 600.0, 3.0, policy));
        assert!(can_render_as_single_surface(1248.0, 600.0, 2.0, policy));
    }

    #[test]
    fn screen_density_tiles_stay_within_physical_budgets_and_cover_the_viewport() {
        for dpr in [0.25, 0.5, 1.0, 1.25, 1.5, 2.0, 3.0] {
            for cap in [2048.0, 2496.0, 4096.0] {
                let mut policy = ScrollerTilingPolicy::default();
                policy.target_tile_backing_dimension = cap;
                policy.max_tile_backing_width = Some(cap);
                policy.max_tile_backing_height = Some(cap);
                policy.max_tile_backing_area = Some(cap * cap);
                for (width, height, viewport_w, viewport_h) in [
                    (20000.0, 534.0, 1322.0, 534.0),
                    (1322.0, 20000.0, 1322.0, 930.0),
                    (20000.0, 20000.0, 390.0, 844.0),
                    (2000.0, 1200.0, 2000.0, 1200.0),
                ] {
                    for fraction in [0.0, 0.5, 1.0] {
                        let x = (width - viewport_w) * fraction;
                        let y = (height - viewport_h) * fraction;
                        let plan = scroller_canvas_plan_with_policy(
                            1,
                            "density-test".into(),
                            width,
                            height,
                            viewport_w,
                            viewport_h,
                            x,
                            y,
                            dpr,
                            policy,
                        );
                        for tile in &plan.surfaces {
                            assert!(backing_extent(tile.width, dpr) <= cap);
                            assert!(backing_extent(tile.height, dpr) <= cap);
                            assert!(backing_area(tile.width, tile.height, dpr) <= cap * cap);
                        }
                        // Sample all four edges and the interior, including after tile turnover.
                        for u in [0.001, 0.25, 0.5, 0.75, 0.999] {
                            for v in [0.001, 0.25, 0.5, 0.75, 0.999] {
                                let px = x + viewport_w * u;
                                let py = y + viewport_h * v;
                                assert!(
                                    plan.surfaces.iter().any(|tile| {
                                        px >= tile.left
                                            && px <= tile.left + tile.width
                                            && py >= tile.top
                                            && py <= tile.top + tile.height
                                    }),
                                    "uncovered ({px}, {py}) at {dpr}x, cap={cap}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn vertical_only_scroller_does_not_add_horizontal_overscan() {
        let mut policy = ScrollerTilingPolicy::default();
        policy.tile_overscan_columns = 3;
        policy.tile_overscan_rows = 0;
        let plan = scroller_canvas_plan_with_policy(
            1,
            "test".to_string(),
            600.0,
            10_000.0,
            600.0,
            600.0,
            0.0,
            0.0,
            1.0,
            policy,
        );

        assert!(plan.surfaces.iter().all(|surface| surface.left == 0.0));
    }

    #[test]
    fn vertical_only_scroller_uses_full_width_tiles_when_cap_allows() {
        let mut policy = ScrollerTilingPolicy::default();
        policy.target_tile_backing_dimension = 4096.0;
        policy.max_tile_backing_width = Some(4096.0);
        policy.max_tile_backing_height = Some(4096.0);
        policy.max_tile_backing_area = Some(4096.0 * 4096.0);
        policy.prewarm_viewport_pad_y_multiplier = 0.5;
        policy.prewarm_viewport_pad_min_y = 384.0;
        let plan = scroller_canvas_plan_with_policy(
            1,
            "test".to_string(),
            1376.0,
            120_000.0,
            1376.0,
            904.0,
            0.0,
            0.0,
            2.0,
            policy,
        );

        assert!(plan.surfaces.iter().all(|surface| surface.left == 0.0));
        assert!(plan.surfaces.iter().all(|surface| surface.width == 1376.0));
        assert!(plan.surfaces.len() <= 3);
    }

    #[test]
    fn non_scrolling_axis_still_splits_when_backing_cap_requires_it() {
        let mut policy = ScrollerTilingPolicy::default();
        policy.target_tile_backing_dimension = 2048.0;
        policy.max_tile_backing_width = Some(2048.0);
        policy.max_tile_backing_height = Some(2048.0);
        policy.max_tile_backing_area = Some(2048.0 * 2048.0);
        let plan = scroller_canvas_plan_with_policy(
            1,
            "test".to_string(),
            3000.0,
            20_000.0,
            3000.0,
            600.0,
            0.0,
            0.0,
            1.0,
            policy,
        );

        assert!(plan.surfaces.iter().any(|surface| surface.left > 0.0));
        assert!(plan.surfaces.iter().all(|surface| surface.width <= 2048.0));
    }

    #[test]
    fn tile_area_cap_reduces_scroll_axis_extent() {
        let mut policy = ScrollerTilingPolicy::default();
        policy.target_tile_backing_dimension = 4096.0;
        policy.max_tile_backing_width = Some(4096.0);
        policy.max_tile_backing_height = Some(4096.0);
        policy.max_tile_backing_area = Some(4_000_000.0);
        let plan = scroller_canvas_plan_with_policy(
            1,
            "test".to_string(),
            3000.0,
            20_000.0,
            3000.0,
            600.0,
            0.0,
            0.0,
            1.0,
            policy,
        );

        assert!(plan
            .surfaces
            .iter()
            .all(|surface| { (surface.width.ceil() * surface.height.ceil()) <= 4_000_000.0 }));
        assert!(plan.surfaces.iter().all(|surface| surface.height <= 1333.0));
    }

    #[test]
    fn vertical_overscan_is_axis_gated() {
        let mut policy = ScrollerTilingPolicy::default();
        policy.tile_overscan_rows = 1;
        let vertical_plan = scroller_canvas_plan_with_policy(
            1,
            "test".to_string(),
            600.0,
            10_000.0,
            600.0,
            600.0,
            0.0,
            0.0,
            1.0,
            policy,
        );
        let horizontal_plan = scroller_canvas_plan_with_policy(
            1,
            "test".to_string(),
            10_000.0,
            600.0,
            600.0,
            600.0,
            0.0,
            0.0,
            1.0,
            policy,
        );

        assert!(vertical_plan.surfaces.len() > horizontal_plan.surfaces.len());
    }

    #[test]
    fn max_surfaces_clamps_requested_tile_window() {
        let mut policy = ScrollerTilingPolicy::default();
        policy.tile_overscan_rows = 2;
        policy.max_surfaces_per_layer = Some(3);
        let plan = scroller_canvas_plan_with_policy(
            1,
            "test".to_string(),
            600.0,
            20_000.0,
            600.0,
            600.0,
            0.0,
            5_000.0,
            1.0,
            policy,
        );

        assert!(plan.surfaces.len() <= 3);
    }

    #[test]
    fn overlapping_vertical_tile_keeps_physical_slot_key() {
        let policy = ScrollerTilingPolicy::default();
        let first = scroller_canvas_plan_with_policy(
            1,
            "test".to_string(),
            600.0,
            20_000.0,
            600.0,
            600.0,
            0.0,
            0.0,
            1.0,
            policy,
        );
        let second = scroller_canvas_plan_with_policy(
            1,
            "test".to_string(),
            600.0,
            20_000.0,
            600.0,
            600.0,
            0.0,
            3_200.0,
            1.0,
            policy,
        );

        let overlapping_surface = first
            .surfaces
            .iter()
            .find(|surface| surface.top > 0.0)
            .expect("first plan should have a second row");
        let matching_surface = second
            .surfaces
            .iter()
            .find(|surface| surface.top == overlapping_surface.top)
            .expect("second plan should keep the overlapping row warm");

        assert_eq!(matching_surface.key, overlapping_surface.key);
        assert_eq!(matching_surface.id, overlapping_surface.id);
    }

    #[test]
    fn replay_priority_prefers_visible_tiles() {
        let policy = ScrollerTilingPolicy::default();
        let plan = scroller_canvas_plan_with_policy(
            1,
            "test".to_string(),
            600.0,
            20_000.0,
            600.0,
            600.0,
            0.0,
            5_000.0,
            1.0,
            policy,
        );

        let visible_tiles = plan
            .surfaces
            .iter()
            .filter(|surface| surface.top + surface.height >= 5_000.0 && surface.top <= 5_600.0)
            .count();
        assert!(visible_tiles > 0);
        assert!(plan
            .surfaces
            .iter()
            .filter(|surface| surface.top + surface.height >= 5_000.0 && surface.top <= 5_600.0)
            .all(|surface| surface.replay_priority == 0));
        assert!(plan
            .surfaces
            .iter()
            .any(|surface| surface.replay_priority > 0));
    }
}
