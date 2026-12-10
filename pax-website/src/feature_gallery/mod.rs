#![allow(unused_imports)]

use crate::SiteTheme;
use pax_kit::math::Point2;
use pax_kit::*;

pub mod paint_demo;
use crate::feature_gallery::paint_demo::FeaturePaintDemo;
pub mod studies;
use crate::feature_gallery::studies::FeatureStudy;
pub mod instruments;

const COMPACT_BREAKPOINT_PX: f64 = 760.0;
const DESKTOP_CARD_WIDTH_PX: f64 = 385.0;
const COMPACT_CARD_WIDTH_PX: f64 = 314.6;
const CARD_GAP_PX: f64 = 14.0;
const MARQUEE_SPEED_PX_PER_SECOND: f64 = 30.0;
const OVERSCAN_CARDS: i64 = 2;
const SCROLLER_CHROME_PX: f64 = 12.0;
const NATIVE_SCROLL_SETTLE_MILLIS: f64 = 600.0;
const OUTER_SCROLL_SETTLE_MILLIS: f64 = 150.0;

// Nearby artboards receive geometry samples as the rail moves. Only crossing
// the visibility boundary starts a fresh clock interval.
fn sync_clock_visibility(
    visible: &Property<bool>,
    last_ms: &Property<f64>,
    in_view: bool,
    now: impl FnOnce() -> f64,
) {
    if visible.set_if_neq(in_view) {
        last_ms.set(now());
    }
}

/// A single gallery card. Its media area is projected content so a card
/// can contain Pax-native artwork today and richer image/video/example content
/// later without changing a content schema.
#[pax]
#[file("feature_gallery/card.pax")]
pub struct FeatureCard {
    pub light_mode: Property<bool>,
    pub editable_art: Property<bool>,
    /// Hit plane above a passive spatial illustration; flat cards use the default zero.
    pub art_hit_z: Property<f64>,
    pub art_scale: Property<f64>,
    pub category: Property<String>,
    pub title: Property<String>,
    pub summary: Property<String>,
    pub docs_label: Property<String>,
    pub docs_url: Property<String>,
    pub marquee_hovered: Property<bool>,
    pub marquee_touch_active: Property<bool>,
}

impl FeatureCard {
    pub fn on_mount(&mut self, ctx: &NodeContext) {
        let bounds = ctx.bounds_self.clone();
        let deps = [bounds.untyped()];
        self.art_scale.replace_with(LocalProperty::computed(
            move || artboard_scale(bounds.get().0),
            &deps,
        ));
    }

    pub fn pause_marquee_for_mouse(&mut self, _ctx: &NodeContext, _event: Event<MouseOver>) {
        self.marquee_hovered.set(true);
    }

    pub fn resume_marquee_for_mouse(&mut self, _ctx: &NodeContext, _event: Event<MouseOut>) {
        self.marquee_hovered.set(false);
    }

    pub fn pause_marquee_for_touch(&mut self, _ctx: &NodeContext, _event: Event<TouchStart>) {
        self.marquee_touch_active.set(true);
    }

    pub fn resume_marquee_for_touch(&mut self, _ctx: &NodeContext, _event: Event<TouchEnd>) {
        self.marquee_touch_active.set(false);
    }

    pub fn cancel_marquee_touch(&mut self, _ctx: &NodeContext, _event: Event<TouchCancel>) {
        self.marquee_touch_active.set(false);
    }
}

fn artboard_scale(card_width: f64) -> f64 {
    ((card_width - 48.0) / 288.0).clamp(0.0, 1.0)
}

/// One authored card, retained at a stable slot identity as it moves around the loop.
#[derive(PartialEq)]
#[pax]
#[custom(Defaults)]
pub struct MarqueeCell {
    pub virtual_index: i64,
    pub slot_index: usize,
    pub x_px: f64,
}

/// A continuously scrolling horizontal card rail with eagerly projected cards.
///
/// Every authored card gets one keyed slot at startup, so first encounters do
/// not synchronously mount a subtree during a native scroll. A card keeps that
/// slot across reversal and resize.
/// Its position stays put until another loop occurrence is needed near the
/// viewport; it is never recycled into another card.
/// `ScrollerHost` keeps these slot sites in this component's projection scope.
#[pax]
#[file("feature_gallery/marquee.pax")]
#[custom(Default)]
#[pax_document(children)]
pub struct MarqueeCarousel {
    pub card_width_px: Property<f64>,
    pub gap_px: Property<f64>,
    pub speed_px_per_second: Property<f64>,
    /// Sampled outer-page position; only automatic motion pauses while it changes.
    pub outer_scroll_y: Property<f64>,

    pub _scroll_pos_x: Property<f64>,
    pub _content_origin_x: Property<f64>,
    pub _scroll_width_px: Property<f64>,
    pub _content_width_px: Property<f64>,
    pub _card_height_px: Property<f64>,
    pub _mounted_cells: Property<Vec<MarqueeCell>>,
    pub hover_paused: Property<bool>,
    pub touch_paused: Property<bool>,
    pub held: Property<bool>,
    pub _last_frame_millis: Property<f64>,
    pub _window_base_virtual_index: Property<i64>,
    pub _last_projected_child_count: Property<usize>,
    pub _last_viewport_width_px: Property<f64>,
    pub _last_stride_px: Property<f64>,
    pub _expected_scroll_x: Property<f64>,
    pub _touch_down: Property<bool>,
    pub _resume_after_millis: Property<f64>,
    pub _last_outer_scroll_y: Property<f64>,
    pub _outer_resume_after_millis: Property<f64>,
}

impl Default for MarqueeCarousel {
    fn default() -> Self {
        Self {
            card_width_px: Property::new(DESKTOP_CARD_WIDTH_PX),
            gap_px: Property::new(CARD_GAP_PX),
            speed_px_per_second: Property::new(MARQUEE_SPEED_PX_PER_SECOND),
            outer_scroll_y: Property::new(0.0),
            _scroll_pos_x: Property::new(0.0),
            _content_origin_x: Property::new(0.0),
            _scroll_width_px: Property::new(0.0),
            _content_width_px: Property::new(0.0),
            _card_height_px: Property::new(0.0),
            _mounted_cells: Property::new(vec![]),
            hover_paused: Property::new(false),
            touch_paused: Property::new(false),
            held: Property::new(false),
            _last_frame_millis: Property::new(0.0),
            _window_base_virtual_index: Property::new(0),
            _last_projected_child_count: Property::new(usize::MAX),
            _last_viewport_width_px: Property::new(-1.0),
            _last_stride_px: Property::new(-1.0),
            _expected_scroll_x: Property::new(0.0),
            _touch_down: Property::new(false),
            _resume_after_millis: Property::new(0.0),
            _last_outer_scroll_y: Property::new(0.0),
            _outer_resume_after_millis: Property::new(0.0),
        }
    }
}

impl MarqueeCarousel {
    fn yield_to_native_scroll(&self, ctx: &NodeContext) {
        self._resume_after_millis
            .set(ctx.elapsed_time_millis() as f64 + NATIVE_SCROLL_SETTLE_MILLIS);
    }

    pub fn wheel(&mut self, ctx: &NodeContext, event: Event<Wheel>) {
        // The native default will move the rail after this event. Do not wait
        // for its position to round-trip through the two-way binding.
        if event.delta_x != 0.0 || event.modifiers.iter().any(|key| matches!(key, ModifierKey::Shift)) {
            self.yield_to_native_scroll(ctx);
        }
    }

    pub fn touch_start(&mut self, ctx: &NodeContext, _: Event<TouchStart>) {
        self._touch_down.set(true);
        self.yield_to_native_scroll(ctx);
    }

    pub fn touch_end(&mut self, ctx: &NodeContext, _: Event<TouchEnd>) {
        self._touch_down.set(false);
        self.yield_to_native_scroll(ctx);
    }

    pub fn touch_cancel(&mut self, ctx: &NodeContext, _: Event<TouchCancel>) {
        self._touch_down.set(false);
        self.yield_to_native_scroll(ctx);
    }

    pub fn handle_mount(&mut self, ctx: &NodeContext) {
        self._last_outer_scroll_y.set(self.outer_scroll_y.get());
        self._last_frame_millis
            .set(ctx.elapsed_time_millis() as f64);
        self.sync_geometry(ctx, true);
    }

    pub fn handle_pre_render(&mut self, ctx: &NodeContext) {
        let now = ctx.elapsed_time_millis() as f64;
        let outer_scroll_paused = self.outer_scroll_paused(now);
        if !self.sync_geometry(ctx, false) {
            self._last_frame_millis.set(now);
            return;
        }

        let content_width = self._content_width_px.get();
        if content_width <= 0.0 || content_width <= self._last_viewport_width_px.get() {
            return;
        }

        let scroll_x = self._scroll_pos_x.get();
        let expected_scroll_x = self._expected_scroll_x.get();
        if (scroll_x - expected_scroll_x).abs() > 0.5 {
            self._resume_after_millis
                .set(now + NATIVE_SCROLL_SETTLE_MILLIS);
            self._expected_scroll_x.set(scroll_x);
        }

        if self._touch_down.get() || now < self._resume_after_millis.get() {
            // Even a visually equivalent loop rebase is a native scroll command
            // and can interrupt inertia. Window the cards without moving the rail.
            self.sync_window_for_scroll(scroll_x + self._content_origin_x.get());
            self._last_frame_millis.set(now);
            return;
        }

        let (normalized_scroll_x, origin) =
            rebase_loop_scroll(scroll_x, self._content_origin_x.get(), content_width);
        if (normalized_scroll_x - self._scroll_pos_x.get()).abs() > 0.01 {
            // Native chassis retain the previous finite-loop behavior until the
            // web-origin integration is explicitly ported to their scroll hosts.
            self._content_origin_x.set(if cfg!(target_arch = "wasm32") {
                origin
            } else {
                0.0
            });
            self._scroll_pos_x.set(normalized_scroll_x);
            self._expected_scroll_x.set(normalized_scroll_x);
        }
        self.sync_window_for_scroll(normalized_scroll_x + self._content_origin_x.get());

        let previous = self._last_frame_millis.get();
        self._last_frame_millis.set(now);
        // Keep the lead card at the start until the rail actually enters view.
        let origin = ctx.local_point(Point2::new(0.0, 0.0));
        let height = ctx.bounds_self.get().1;
        let offscreen =
            -origin.y * height >= ctx.viewport.get().height || (1.0 - origin.y) * height <= 0.0;
        let paused = offscreen
            || self.held.get()
            || outer_scroll_paused
            || self.hover_paused.get()
            || self.touch_paused.get();
        if paused {
            return;
        }

        let delta_seconds = ((now - previous).max(0.0).min(50.0)) / 1000.0;
        let requested =
            normalized_scroll_x + self.speed_px_per_second.get().max(0.0) * delta_seconds;
        let (next_scroll_x, origin) =
            rebase_loop_scroll(requested, self._content_origin_x.get(), content_width);
        self._content_origin_x
            .set_if_neq(if cfg!(target_arch = "wasm32") {
                origin
            } else {
                0.0
            });
        self._scroll_pos_x.set_if_neq(next_scroll_x);
        self._expected_scroll_x.set_if_neq(next_scroll_x);
        self.sync_window_for_scroll(next_scroll_x + self._content_origin_x.get());
    }

    fn outer_scroll_paused(&mut self, now: f64) -> bool {
        let position = self.outer_scroll_y.get();
        if position != self._last_outer_scroll_y.get() {
            self._last_outer_scroll_y.set(position);
            // Position sampling covers native momentum and programmatic scrolling,
            // without intercepting input. A short quiet window bridges sparse samples.
            self._outer_resume_after_millis
                .set(now + OUTER_SCROLL_SETTLE_MILLIS);
        }
        now < self._outer_resume_after_millis.get()
    }

    fn sync_geometry(&mut self, ctx: &NodeContext, force: bool) -> bool {
        let count = ctx.projected_children_count.get();
        let (viewport_width, viewport_height) = ctx.bounds_self.get();
        let Some(stride) = ready_marquee_stride(
            self.card_width_px.local().get(),
            self.gap_px.local().get(),
            (viewport_width, viewport_height),
        ) else {
            // Bound inputs can still be settling at mount. Wait for real
            // dimensions before positioning the eagerly projected cards.
            return false;
        };
        let previous_stride = self._last_stride_px.get();
        let previous_content_width = self._content_width_px.get();
        let geometry_changed = count != self._last_projected_child_count.get()
            || (viewport_width - self._last_viewport_width_px.get()).abs() > 0.01
            || (stride - previous_stride).abs() > 0.01;

        self._card_height_px
            .set_if_neq((viewport_height - SCROLLER_CHROME_PX).max(0.0));
        if !force && !geometry_changed {
            return true;
        }

        let content_width = count as f64 * stride;
        let next_scroll_x = if content_width <= viewport_width {
            0.0
        } else if previous_content_width > 0.0 {
            let phase = self._scroll_pos_x.get().rem_euclid(previous_content_width)
                / previous_content_width;
            content_width * (1.0 + phase)
        } else {
            content_width
        };
        self._last_projected_child_count.set_if_neq(count);
        self._last_viewport_width_px.set_if_neq(viewport_width);
        self._last_stride_px.set_if_neq(stride);
        self._content_width_px.set_if_neq(content_width);
        // Resize/content edits are real geometry changes, not equivalent resets.
        self._content_origin_x.set_if_neq(0.0);
        self._scroll_width_px
            .set_if_neq(if content_width > viewport_width {
                content_width * 3.0 + viewport_width
            } else {
                viewport_width
            });
        self._scroll_pos_x.set_if_neq(next_scroll_x);
        self._expected_scroll_x.set_if_neq(next_scroll_x);
        let base = if stride > 0.0 {
            (next_scroll_x / stride).floor() as i64
        } else {
            0
        };
        self._window_base_virtual_index.set_if_neq(base);
        self.reconcile_window(count, viewport_width, stride, base);
        true
    }

    fn reconcile_window(&mut self, count: usize, viewport_width: f64, stride: f64, base: i64) {
        let cells = reconcile_cells(
            self._mounted_cells.get(),
            count,
            viewport_width,
            stride,
            base,
        );
        self._mounted_cells.set_if_neq(cells);
    }

    fn sync_window_for_scroll(&mut self, scroll_x: f64) {
        let stride = self._last_stride_px.get();
        if stride <= 0.0 {
            return;
        }

        let base = (scroll_x / stride).floor() as i64;
        if base == self._window_base_virtual_index.get() {
            return;
        }

        self._window_base_virtual_index.set(base);
        self.reconcile_window(
            self._last_projected_child_count.get(),
            self._last_viewport_width_px.get(),
            stride,
            base,
        );
    }
}

fn ready_marquee_stride(card_width: f64, gap: f64, viewport: (f64, f64)) -> Option<f64> {
    if !card_width.is_finite()
        || card_width <= 0.0
        || !gap.is_finite()
        || !viewport.0.is_finite()
        || viewport.0 <= 0.0
        || !viewport.1.is_finite()
        || viewport.1 <= 0.0
    {
        return None;
    }
    let stride = card_width + gap.max(0.0);
    stride.is_finite().then_some(stride)
}

fn reconcile_cells(
    mut cells: Vec<MarqueeCell>,
    count: usize,
    viewport_width: f64,
    stride: f64,
    base: i64,
) -> Vec<MarqueeCell> {
    // Only an actual change to the authored children can remove a retained card.
    cells.retain(|cell| cell.slot_index < count);
    if count == 0 {
        return cells;
    }
    let looping = count as f64 * stride > viewport_width;
    let first = if looping { base - OVERSCAN_CARDS } else { 0 };
    // Project every authored child once. The shared startup scheduler owns
    // mounting; scrolling only chooses which loop occurrence occupies its slot.
    for slot_index in 0..count {
        if !cells.iter().any(|cell| cell.slot_index == slot_index) {
            cells.push(MarqueeCell {
                slot_index,
                virtual_index: first + (slot_index as i64 - first).rem_euclid(count as i64),
                x_px: 0.0,
            });
        }
    }
    let required = ((viewport_width / stride).ceil() as usize)
        .saturating_add((OVERSCAN_CARDS * 2 + 2) as usize)
        .min(count);
    for offset in 0..required {
        let virtual_index = first + offset as i64;
        let slot_index = virtual_index.rem_euclid(count as i64) as usize;
        if let Some(cell) = cells.iter_mut().find(|cell| cell.slot_index == slot_index) {
            cell.virtual_index = virtual_index;
        }
    }
    for cell in &mut cells {
        // Keep trailing cards in place for reversals. Only the requested window
        // above needs to wrap; moving every offscreen card invalidates useful
        // rendered regions. A changed authored count can invalidate an old index.
        if cell.virtual_index.rem_euclid(count as i64) as usize != cell.slot_index {
            cell.virtual_index = first + (cell.slot_index as i64 - first).rem_euclid(count as i64);
        }
        cell.x_px = cell.virtual_index as f64 * stride;
    }
    cells
}

fn rebase_loop_scroll(scroll_x: f64, origin: f64, content_width: f64) -> (f64, f64) {
    let normalized = normalize_loop_scroll(scroll_x, content_width);
    // Preserve content-space position, including subpixel phase. Do not rewrite
    // the origin on ordinary motion (or accumulate roundoff on every idle tick).
    (
        normalized,
        if normalized == scroll_x {
            origin
        } else {
            origin + (scroll_x - normalized)
        },
    )
}

fn normalize_loop_scroll(scroll_x: f64, content_width: f64) -> f64 {
    if content_width <= 0.0 || !scroll_x.is_finite() {
        return 0.0;
    }
    if scroll_x < content_width * 0.5 || scroll_x > content_width * 2.5 {
        content_width + scroll_x.rem_euclid(content_width)
    } else {
        scroll_x
    }
}

pub(crate) const HEIGHT_SOURCE: &str = "gallery_content";

/// The content-authored feature heap used on the Pax home page.
#[pax]
#[file("feature_gallery/gallery.pax")]
#[custom(Default)]
pub struct FeatureGallery {
    pub light_mode: Property<bool>,
    pub content_height: Property<f64>,
    pub _height_bound: Property<bool>,
    pub outer_scroll_y: Property<f64>,
    pub compact: Property<bool>,
    pub card_width_px: Property<f64>,
    pub held: Property<bool>,
    pub marquee_hovered: Property<bool>,
    pub marquee_touch_active: Property<bool>,
}

impl Default for FeatureGallery {
    fn default() -> Self {
        Self {
            light_mode: Property::new(false),
            content_height: Property::new(0.0),
            _height_bound: Property::new(false),
            outer_scroll_y: Property::new(0.0),
            compact: Property::new(false),
            card_width_px: Property::new(DESKTOP_CARD_WIDTH_PX),
            held: Property::new(false),
            marquee_hovered: Property::new(false),
            marquee_touch_active: Property::new(false),
        }
    }
}

impl FeatureGallery {
    pub fn hold_for_edit(&mut self, _: &NodeContext, _: Event<TextboxInput>) {
        self.held.set_if_neq(true);
    }

    pub fn toggle_march(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.held.set(!self.held.get());
    }
    pub fn handle_mount(&mut self, ctx: &NodeContext) {
        self._height_bound.set(false);
        crate::section_layout::bind_compact(ctx, &self.compact, COMPACT_BREAKPOINT_PX);
        let compact = self.compact.local();
        let deps = [compact.untyped()];
        self.card_width_px.replace_with(LocalProperty::computed(
            move || {
                if compact.get() {
                    COMPACT_CARD_WIDTH_PX
                } else {
                    DESKTOP_CARD_WIDTH_PX
                }
            },
            &deps,
        ));
    }

    pub fn handle_pre_render(&mut self, ctx: &NodeContext) {
        if !self._height_bound.get() {
            self._height_bound.set(crate::section_layout::bind_height(
                ctx,
                HEIGHT_SOURCE,
                &self.content_height,
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    const PERIOD: f64 = 14_924.0;

    #[test]
    fn moving_the_visible_artboard_does_not_restart_its_clock() {
        let visible = Property::new(false);
        let last_ms = Property::new(0.0);
        sync_clock_visibility(&visible, &last_ms, true, || 100.0);
        for _ in 0..6 {
            sync_clock_visibility(&visible, &last_ms, true, || panic!("still in view"));
        }
        assert_eq!(last_ms.get(), 100.0);
        sync_clock_visibility(&visible, &last_ms, false, || 200.0);
        sync_clock_visibility(&visible, &last_ms, false, || panic!("still parked"));
        sync_clock_visibility(&visible, &last_ms, true, || 1200.0);
        assert_eq!(last_ms.get(), 1200.0);
    }

    #[test]
    fn outer_scroll_pauses_until_position_has_settled_in_either_direction() {
        let mut rail = super::MarqueeCarousel::default();
        assert!(!rail.outer_scroll_paused(0.0));
        for (time, position) in [(10.0, 20.0), (50.0, 40.0), (90.0, 30.0), (120.0, 30.01)] {
            rail.outer_scroll_y.set(position);
            assert!(rail.outer_scroll_paused(time));
        }
        assert!(rail.outer_scroll_paused(269.0));
        assert!(!rail.outer_scroll_paused(270.0));
        // Resuming or jumping after rest starts a fresh quiet window.
        rail.outer_scroll_y.set(900.0);
        assert!(rail.outer_scroll_paused(1000.0));
        assert!(!rail.outer_scroll_paused(1150.0));
    }

    #[test]
    fn outer_scroll_pause_does_not_write_horizontal_position_or_interaction_state() {
        let mut rail = super::MarqueeCarousel::default();
        rail._scroll_pos_x.set(PERIOD + 123.0);
        rail.hover_paused.set(true);
        rail.touch_paused.set(true);
        rail.outer_scroll_y.set(20.0);
        assert!(rail.outer_scroll_paused(10.0));
        assert_eq!(rail._scroll_pos_x.get(), PERIOD + 123.0);
        assert!(rail.hover_paused.get());
        assert!(rail.touch_paused.get());
        assert!(!rail.outer_scroll_paused(160.0));
        assert!(rail.hover_paused.get());
        assert!(rail.touch_paused.get());
    }

    fn assert_unique_window(rail: &MarqueeCarousel, count: usize, expected: usize) {
        let cells = rail._mounted_cells.get();
        assert_eq!(cells.len(), expected);
        assert!(cells.iter().all(|cell| cell.slot_index < count));
        let slots: HashSet<_> = cells.iter().map(|cell| cell.slot_index).collect();
        assert_eq!(slots.len(), cells.len());
    }

    #[test]
    fn gallery_starts_with_valid_card_geometry() {
        let gallery = FeatureGallery::default();
        assert_eq!(gallery.card_width_px.get(), DESKTOP_CARD_WIDTH_PX);
        assert_eq!(
            ready_marquee_stride(DESKTOP_CARD_WIDTH_PX, 24.0, (1280.0, 616.8)),
            Some(409.0)
        );
        assert_eq!(
            ready_marquee_stride(COMPACT_CARD_WIDTH_PX, 24.0, (390.0, 645.6)),
            Some(338.6)
        );
    }

    #[test]
    fn unready_or_nonfinite_geometry_does_not_allocate_a_window() {
        for width in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(ready_marquee_stride(width, 24.0, (1280.0, 522.0)), None);
            assert_eq!(ready_marquee_stride(350.0, 24.0, (width, 522.0)), None);
            assert_eq!(ready_marquee_stride(350.0, 24.0, (1280.0, width)), None);
        }
        assert_eq!(ready_marquee_stride(350.0, f64::NAN, (1280.0, 522.0)), None);
        assert_eq!(
            ready_marquee_stride(f64::MAX, f64::MAX, (1280.0, 522.0)),
            None
        );
    }

    #[test]
    fn startup_projects_every_card_once_at_desktop_and_mobile_sizes() {
        let mut rail = MarqueeCarousel::default();
        rail.reconcile_window(43, 1280.0, 374.0, 43);
        assert_unique_window(&rail, 43, 43);

        let mut mobile = MarqueeCarousel::default();
        mobile.reconcile_window(43, 390.0, 310.0, 43);
        assert_unique_window(&mobile, 43, 43);
    }

    #[test]
    fn resizing_preserves_the_full_authored_set() {
        let mut rail = MarqueeCarousel::default();
        for (width, stride) in [(390.0, 310.0), (1280.0, 374.0), (390.0, 310.0)] {
            rail.reconcile_window(43, width, stride, 43);
            assert_unique_window(&rail, 43, 43);
        }
        rail.reconcile_window(43, 100_000.0, 374.0, 43);
        assert_unique_window(&rail, 43, 43);
    }

    #[test]
    fn short_or_changing_content_never_reuses_a_projected_child() {
        let mut rail = MarqueeCarousel::default();
        for count in [43, 3, 1, 0, 43] {
            rail.reconcile_window(count, 1280.0, 374.0, count as i64);
            assert_unique_window(&rail, count, count);
        }
    }

    #[test]
    fn unset_or_nonfinite_geometry_cannot_allocate_cards() {
        for card_width in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                ready_marquee_stride(card_width, 24.0, (1440.0, 522.0)),
                None
            );
        }
        assert_eq!(ready_marquee_stride(350.0, 24.0, (0.0, 522.0)), None);
        assert_eq!(ready_marquee_stride(350.0, 24.0, (1440.0, 0.0)), None);
        assert_eq!(ready_marquee_stride(350.0, f64::NAN, (1440.0, 522.0)), None);
        for (width, card) in [(720.0, 286.0), (1440.0, 350.0), (1920.0, 350.0)] {
            let stride = ready_marquee_stride(card, 24.0, (width, 522.0)).unwrap();
            let cells = reconcile_cells(vec![], 43, width, stride, 43);
            assert_eq!(cells.len(), 43);
        }
    }

    #[test]
    fn looping_and_reversal_preserve_visited_cards_without_duplicate_slots() {
        let mut cells = vec![];
        let mut visited = HashSet::new();
        for base in (21..150).chain((0..150).rev()) {
            cells = reconcile_cells(cells, 43, 1440.0, 374.0, base);
            let slots: HashSet<_> = cells.iter().map(|c| c.slot_index).collect();
            assert_eq!(slots.len(), cells.len());
            assert!(
                visited.is_subset(&slots),
                "scrolling cannot evict a visited card"
            );
            for visible in base..base + 5 {
                assert!(cells.iter().any(|c| c.virtual_index == visible));
            }
            for cell in &cells {
                assert_eq!(cell.virtual_index.rem_euclid(43) as usize, cell.slot_index);
                assert_eq!(cell.x_px, cell.virtual_index as f64 * 374.0);
            }
            visited = slots;
        }
        assert_eq!(cells.len(), 43);
    }

    #[test]
    fn leaving_overscan_and_reversing_preserve_visited_card_positions() {
        let mut cells = reconcile_cells(vec![], 43, 1280.0, 374.0, 43);
        let original: Vec<_> = cells.iter().map(|c| (c.slot_index, c.x_px)).collect();
        for base in [44, 45, 48, 45, 43, 48, 43] {
            let before = cells.clone();
            cells = reconcile_cells(cells, 43, 1280.0, 374.0, base);
            for &(slot, x) in &original {
                assert_eq!(
                    cells.iter().find(|c| c.slot_index == slot).unwrap().x_px,
                    x,
                    "visited card {slot} moved during a local reversal at {base}"
                );
            }
            if cells.len() == before.len() {
                assert!(
                    cells == before,
                    "a local revisit must not invalidate the repeat"
                );
            }
        }
        assert_eq!(cells.len(), 43, "scrolling never adds cards");
    }

    #[test]
    fn large_jumps_only_reposition_cards_needed_at_another_loop_occurrence() {
        let mut cells = reconcile_cells(vec![], 43, 1280.0, 374.0, 43);
        for base in [85, 41, 107, 25, 100, 42, 86, 43] {
            let before = cells.clone();
            cells = reconcile_cells(cells, 43, 1280.0, 374.0, base);
            let required = base - OVERSCAN_CARDS..base - OVERSCAN_CARDS + 10;
            for index in required.clone() {
                assert!(cells.iter().any(|c| c.virtual_index == index));
            }
            for old in before {
                let current = cells
                    .iter()
                    .find(|c| c.slot_index == old.slot_index)
                    .unwrap();
                if current.virtual_index != old.virtual_index {
                    assert!(
                        required.contains(&current.virtual_index),
                        "a card outside the requested window was needlessly relocated"
                    );
                }
            }
            let slots: HashSet<_> = cells.iter().map(|c| c.slot_index).collect();
            assert_eq!(slots.len(), cells.len());
            assert!(cells.len() <= 43);
        }
    }

    #[test]
    fn resize_and_loop_recentering_preserve_card_identity() {
        let cells = reconcile_cells(vec![], 43, 1920.0, 374.0, 43);
        let slots: Vec<_> = cells.iter().map(|c| c.slot_index).collect();
        let narrow = reconcile_cells(cells, 43, 720.0, 310.0, 43);
        assert_eq!(
            narrow.iter().map(|c| c.slot_index).collect::<Vec<_>>(),
            slots
        );
        let recentered = reconcile_cells(narrow.clone(), 43, 720.0, 310.0, 86);
        assert_eq!(recentered.len(), narrow.len());
        for (a, b) in narrow.iter().zip(&recentered) {
            assert_eq!(a.slot_index, b.slot_index);
            // Only the nine cards required by the narrow viewport need the
            // new loop occurrence; previously visited offscreen cards stay put.
            let needed = (84..93).any(|index| index % 43 == a.slot_index);
            assert_eq!(b.x_px - a.x_px, if needed { 43.0 * 310.0 } else { 0.0 });
        }
    }

    #[test]
    fn authored_count_changes_keep_retained_indices_consistent() {
        let mut cells = vec![];
        for (count, base) in [(43, 43), (43, 65), (41, 41), (47, 47), (0, 0)] {
            cells = reconcile_cells(cells, count, 1280.0, 374.0, base);
            let slots: HashSet<_> = cells.iter().map(|c| c.slot_index).collect();
            assert_eq!(slots.len(), cells.len());
            for cell in &cells {
                assert!(cell.slot_index < count);
                assert_eq!(
                    cell.virtual_index.rem_euclid(count as i64) as usize,
                    cell.slot_index
                );
                assert_eq!(cell.x_px, cell.virtual_index as f64 * 374.0);
            }
        }
        assert!(cells.is_empty());
    }

    #[test]
    fn short_rails_and_authored_removal_never_duplicate_slots() {
        let cells = reconcile_cells(vec![], 43, 1440.0, 374.0, 43);
        let short = reconcile_cells(cells, 2, 1440.0, 374.0, 43);
        assert_eq!(short.len(), 2);
        for cell in &short {
            assert_eq!(cell.virtual_index, cell.slot_index as i64);
            assert_eq!(cell.x_px, cell.slot_index as f64 * 374.0);
        }
        assert!(reconcile_cells(short, 0, 1440.0, 374.0, 0).is_empty());
    }

    #[test]
    fn artboards_fit_both_card_sizes_with_stroke_bleed() {
        for width in [COMPACT_CARD_WIDTH_PX, DESKTOP_CARD_WIDTH_PX] {
            let scale = super::artboard_scale(width);
            assert!(288.0 * scale <= width - 48.0);
            assert!(144.0 * scale <= 144.0);
            assert!(scale > 0.8);
        }
    }

    #[test]
    fn loop_scroll_stays_native_inside_the_middle_cycles() {
        assert_eq!(normalize_loop_scroll(PERIOD, PERIOD), PERIOD);
        assert_eq!(normalize_loop_scroll(PERIOD * 2.25, PERIOD), PERIOD * 2.25);
    }

    #[test]
    fn loop_scroll_recenters_without_changing_its_visual_phase() {
        assert_eq!(normalize_loop_scroll(PERIOD * 2.75, PERIOD), PERIOD * 1.75);
        assert_eq!(normalize_loop_scroll(PERIOD * 0.25, PERIOD), PERIOD * 1.25);
    }

    #[test]
    fn pane_recentering_does_not_reposition_or_remount_cards() {
        let stride: f64 = 374.0;
        let cycle = 43.0 * stride;
        let mut origin = 0.0;
        for browser_x in [
            cycle * 2.75 + 0.25,
            cycle * 0.25 + 0.5,
            cycle * 0.25,
            cycle * 2.75,
        ] {
            let content_x = browser_x + origin;
            let base = (content_x / stride).floor() as i64;
            let before = reconcile_cells(vec![], 43, 1800.0, stride, base);
            let (next_x, next_origin) = super::rebase_loop_scroll(browser_x, origin, cycle);
            assert_eq!(next_x + next_origin, content_x);
            let after = reconcile_cells(
                before.clone(),
                43,
                1800.0,
                stride,
                ((next_x + next_origin) / stride).floor() as i64,
            );
            assert!(before == after);
            origin = next_origin;
        }
        assert_eq!(
            super::rebase_loop_scroll(cycle + 0.1, origin, cycle).1,
            origin
        );
    }
}
