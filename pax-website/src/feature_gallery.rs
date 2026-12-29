#![allow(unused_imports)]

use crate::scroll_story::{follow_scroll, ScrollTarget, FULL_TRAVEL_MS};
use crate::section_layout::SECTION_EDGE_PX;
use crate::SiteTheme;
use pax_kit::math::Point2;
use pax_kit::*;
use watercolor::{Confluence, Wash};

pub mod paint_demo;
use crate::feature_gallery::paint_demo::FeaturePaintDemo;
pub mod studies;
use crate::feature_gallery::studies::FeatureStudy;
pub mod feature_poster;
pub mod instruments;
pub mod wax_seal;
use crate::feature_gallery::wax_seal::WaxSeal;

const COMPACT_BREAKPOINT_PX: f64 = 760.0;
const DESKTOP_CARD_WIDTH_PX: f64 = 385.0;
const COMPACT_CARD_WIDTH_PX: f64 = 314.6;
const CARD_GAP_PX: f64 = 8.0;
const MARQUEE_SPEED_PX_PER_SECOND: f64 = 34.5;
const SCROLLER_CHROME_PX: f64 = 12.0;
const RAIL_INSET: f64 = 18.0;
const TITLE_GAP: f64 = 24.0;
const DESKTOP_RAIL_HEIGHT: f64 = 483.48 + 2.0 * RAIL_INSET + SCROLLER_CHROME_PX;
const COMPACT_RAIL_HEIGHT: f64 = 507.96 + 2.0 * RAIL_INSET + SCROLLER_CHROME_PX;
const NATIVE_SCROLL_SETTLE_MILLIS: f64 = 600.0;
// The browser needs room for a long uninterrupted gesture independently of
// how many cards we author. Only the visible window needs painted tiles.
const WEB_RUNWAY_PX: f64 = 131_072.0;
const WEB_EDGE_GUARD_PX: f64 = 8_192.0;
const OUTER_SCROLL_SETTLE_MILLIS: f64 = crate::site_theme::SCROLL_SETTLE_MS as f64;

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
    pub light_mode: Property<bool>,
    pub card_width_px: Property<f64>,
    pub gap_px: Property<f64>,
    pub speed_px_per_second: Property<f64>,
    /// Sampled outer-page position; only automatic motion pauses while it changes.
    pub outer_scroll_y: Property<f64>,

    pub _scroll_pos_x: Property<f64>,
    pub _can_march: Property<bool>,
    pub _user_scrolling_x: Property<bool>,
    pub _content_origin_x: Property<f64>,
    pub _scroll_width_px: Property<f64>,
    pub _content_width_px: Property<f64>,
    pub _card_height_px: Property<f64>,
    pub _mounted_cells: Property<Vec<MarqueeCell>>,
    pub _glass_cells: Property<Vec<MarqueeCell>>,
    pub held: Property<bool>,
    pub _last_frame_millis: Property<f64>,
    pub _window_base_virtual_index: Property<i64>,
    pub _last_projected_child_count: Property<usize>,
    pub _last_viewport_width_px: Property<f64>,
    pub _last_stride_px: Property<f64>,
    pub _previous_scroll_x: Property<f64>,
    pub _expected_scroll_x: Property<f64>,
    pub _touch_down: Property<bool>,
    pub _resume_after_millis: Property<f64>,
    #[pax(rust)]
    outer_moved: std::rc::Rc<std::cell::Cell<bool>>,
    #[pax(rust)]
    outer_resume_after_millis: f64,
}

impl Default for MarqueeCarousel {
    fn default() -> Self {
        Self {
            light_mode: Property::new(false),
            card_width_px: Property::new(DESKTOP_CARD_WIDTH_PX),
            gap_px: Property::new(CARD_GAP_PX),
            speed_px_per_second: Property::new(MARQUEE_SPEED_PX_PER_SECOND),
            outer_scroll_y: Property::new(0.0),
            _scroll_pos_x: Property::new(0.0),
            _can_march: Property::new(false),
            _user_scrolling_x: Property::new(false),
            _content_origin_x: Property::new(0.0),
            _scroll_width_px: Property::new(0.0),
            _content_width_px: Property::new(0.0),
            _card_height_px: Property::new(0.0),
            _mounted_cells: Property::new(vec![]),
            _glass_cells: Property::new(vec![]),
            held: Property::new(false),
            _last_frame_millis: Property::new(0.0),
            _window_base_virtual_index: Property::new(0),
            _last_projected_child_count: Property::new(usize::MAX),
            _last_viewport_width_px: Property::new(-1.0),
            _last_stride_px: Property::new(-1.0),
            _previous_scroll_x: Property::new(0.0),
            _expected_scroll_x: Property::new(0.0),
            _touch_down: Property::new(false),
            _resume_after_millis: Property::new(0.0),
            outer_moved: Default::default(),
            outer_resume_after_millis: 0.0,
        }
    }
}

impl MarqueeCarousel {
    // Only the non-web fallback drives positions from application frames.
    fn yield_to_native_scroll(&self, ctx: &NodeContext, touching: bool) {
        if !cfg!(target_arch = "wasm32") {
            self._touch_down.set(touching);
            self._resume_after_millis
                .set(ctx.elapsed_time_millis() as f64 + NATIVE_SCROLL_SETTLE_MILLIS);
        }
    }

    pub fn wheel(&mut self, ctx: &NodeContext, event: Event<Wheel>) {
        if event.delta_x != 0.0 || event.modifiers.iter().any(|key| matches!(key, ModifierKey::Shift)) {
            self.yield_to_native_scroll(ctx, self._touch_down.get());
        }
    }

    pub fn touch_start(&mut self, ctx: &NodeContext, _: Event<TouchStart>) {
        self.yield_to_native_scroll(ctx, true);
    }

    pub fn touch_end(&mut self, ctx: &NodeContext, _: Event<TouchEnd>) {
        self.yield_to_native_scroll(ctx, false);
    }

    pub fn touch_cancel(&mut self, ctx: &NodeContext, _: Event<TouchCancel>) {
        self.yield_to_native_scroll(ctx, false);
    }

    pub fn handle_mount(&mut self, ctx: &NodeContext) {
        let moved = self.outer_moved.clone();
        crate::site_theme::watch_scroll(ctx, &self.outer_scroll_y, move || moved.set(true));
        self._last_frame_millis
            .set(ctx.elapsed_time_millis() as f64);
        self.sync_geometry(ctx, true);
    }

    pub fn handle_pre_render(&mut self, ctx: &NodeContext) {
        let now = ctx.elapsed_time_millis() as f64;
        let outer_scroll_paused = self.outer_scroll_paused(now);
        if !self.sync_geometry(ctx, false) {
            self._can_march.set_if_neq(false);
            self._last_frame_millis.set(now);
            return;
        }

        let content_width = self._content_width_px.get();
        if content_width <= 0.0 || content_width <= self._last_viewport_width_px.get() {
            self._can_march.set_if_neq(false);
            return;
        }

        // Keep the lead card at the start until the rail actually enters view.
        let origin = ctx.local_point(Point2::new(0.0, 0.0));
        let height = ctx.bounds_self.get().1;
        let offscreen =
            -origin.y * height >= ctx.viewport.get().height || (1.0 - origin.y) * height <= 0.0;
        let can_march = !offscreen && !outer_scroll_paused;
        let moved = if cfg!(target_arch = "wasm32") {
            self._can_march.set_if_neq(can_march);
            self.follow_web_marquee()
        } else {
            self.advance_marquee(now, !can_march || self.held.get(), content_width)
        };
        if moved {
            let _ = ctx.with_store(|idle: &mut crate::site_theme::IdleMotion| {
                idle.hold(ctx.elapsed_millis.get());
            });
        }
    }

    fn follow_web_marquee(&mut self) -> bool {
        let x = self._scroll_pos_x.get();
        let origin = self._content_origin_x.get();
        let manual = self._user_scrolling_x.get();
        let moved = manual && x != self._previous_scroll_x.get();
        // Leave native momentum alone unless we're about to hit the hard stop.
        let (next_x, next_origin) = rebase_web_scroll(x, origin, manual);
        if next_x != x {
            self._content_origin_x.set(next_origin);
            self._scroll_pos_x.set_if_neq(next_x);
        }
        self._previous_scroll_x.set_if_neq(next_x);
        self.sync_window_for_scroll(x + origin);
        moved
    }

    // Only measured movement from outside the marquee should pause idle effects.
    fn advance_marquee(&mut self, now: f64, paused: bool, content_width: f64) -> bool {
        let previous = self._last_frame_millis.get();
        self._last_frame_millis.set(now);
        let scroll_x = self._scroll_pos_x.get();
        let expected = self._expected_scroll_x.get();
        // Either request can still be on screen. Safari truncates scrollLeft,
        // while Chrome can round a near-half pixel at single precision.
        let echoed = |x: f64| {
            (scroll_x - x).abs() <= 0.5
                || scroll_x == x.trunc()
                || scroll_x == f64::from((x as f32).round())
        };
        let moved = !echoed(expected) && !echoed(self._previous_scroll_x.get());
        if moved {
            self._resume_after_millis
                .set(now + NATIVE_SCROLL_SETTLE_MILLIS);
        }
        if self._touch_down.get() || now < self._resume_after_millis.get() {
            // Even a visually equivalent loop rebase can interrupt native inertia.
            self._previous_scroll_x.set_if_neq(scroll_x);
            self._expected_scroll_x.set_if_neq(scroll_x);
            self.sync_window_for_scroll(scroll_x + self._content_origin_x.get());
            return moved;
        }

        // Native hosts can echo rounded offsets. Integrate from the full
        // precision position so each echo doesn't discard part of a frame.
        let requested = if paused {
            scroll_x
        } else {
            // Include ordinary missed frames, but don't catch up after suspension.
            let seconds = (now - previous).clamp(0.0, 100.0) / 1000.0;
            expected + self.speed_px_per_second.get().max(0.0) * seconds
        };
        let next_scroll_x = normalize_loop_scroll(requested, content_width);
        self._scroll_pos_x.set_if_neq(next_scroll_x);
        self._previous_scroll_x.set_if_neq(expected);
        self._expected_scroll_x.set_if_neq(next_scroll_x);
        self.sync_window_for_scroll(next_scroll_x + self._content_origin_x.get());
        false
    }

    fn outer_scroll_paused(&mut self, now: f64) -> bool {
        // Start the quiet window on the frame that consumes the movement.
        // A slow frame must not spend the window before the rail sees it.
        if self.outer_moved.replace(false) {
            self.outer_resume_after_millis = now + OUTER_SCROLL_SETTLE_MILLIS;
        }
        now < self.outer_resume_after_millis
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
        let content_x = resized_content_x(
            self._scroll_pos_x.get() + self._content_origin_x.get(),
            previous_content_width,
            content_width,
            viewport_width,
        );
        let (next_scroll_x, travel) = if content_width <= viewport_width {
            (0.0, 0.0)
        } else if cfg!(target_arch = "wasm32") {
            (WEB_RUNWAY_PX, 2.0 * WEB_RUNWAY_PX)
        } else {
            (content_x, 3.0 * content_width)
        };
        self._last_projected_child_count.set_if_neq(count);
        self._last_viewport_width_px.set_if_neq(viewport_width);
        self._last_stride_px.set_if_neq(stride);
        self._content_width_px.set_if_neq(content_width);
        // Resize/content edits are real geometry changes, not equivalent resets.
        self._content_origin_x.set_if_neq(content_x - next_scroll_x);
        self._scroll_width_px.set_if_neq(travel + viewport_width);
        self._scroll_pos_x.set_if_neq(next_scroll_x);
        self._previous_scroll_x.set_if_neq(next_scroll_x);
        self._expected_scroll_x.set_if_neq(next_scroll_x);
        let base = if stride > 0.0 {
            (content_x / stride).floor() as i64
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
        self._glass_cells
            .set_if_neq(glass_cells(count, viewport_width, stride, base));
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

fn rail_window(count: usize, viewport_width: f64, stride: f64) -> (usize, usize, usize) {
    let visible = ((viewport_width / stride).ceil() as usize)
        .saturating_add(1) // the viewport can begin partway through a card
        .min(count);
    // A desktop trackpad fling can advance the native pane by more than
    // 6,000 px before the next placement update. Prepare the same range of
    // glass and foreground. Reserve five slots for reversals at ordinary
    // widths (up to six visible cards), then spend those on wider screens.
    let travel = if viewport_width < COMPACT_BREAKPOINT_PX {
        3_750.
    } else {
        7_000.
    };
    let requested = (travel / stride).ceil() as usize;
    let spare = count - visible;
    let parked = 5usize.saturating_sub(visible.saturating_sub(6));
    let lead = (spare / 3).max(requested.min(spare.saturating_sub(parked) / 2));
    (visible, lead, requested.min(lead))
}

// Glass has no card-specific state. Reuse a bounded strip of lenses across
// the loop, with room for native scrolling to outrun a placement update.
// A stride moves only the trailing lens, entirely outside the viewport.
fn glass_cells(count: usize, viewport_width: f64, stride: f64, base: i64) -> Vec<MarqueeCell> {
    let (visible, _, margin) = rail_window(count, viewport_width, stride);
    let size = visible + 2 * margin;
    let first = if count as f64 * stride > viewport_width {
        base - margin as i64
    } else {
        0
    };
    (0..size)
        .map(|slot_index| {
            let virtual_index = first + (slot_index as i64 - first).rem_euclid(size as i64);
            MarqueeCell {
                slot_index,
                virtual_index,
                x_px: virtual_index as f64 * stride,
            }
        })
        .collect()
}

fn reconcile_cells(
    mut cells: Vec<MarqueeCell>,
    count: usize,
    viewport_width: f64,
    stride: f64,
    base: i64,
) -> Vec<MarqueeCell> {
    // Cells stay in slot order even when their positions wrap.
    cells.truncate(count);
    if count == 0 {
        return cells;
    }
    // Native scrolling can move several screens between geometry updates.
    // Park spare slots for reversals. Preparing positions doesn't enlarge
    // the paint viewport or start clocks on offscreen illustrations.
    let (visible, lead, _) = rail_window(count, viewport_width, stride);
    let first = if count as f64 * stride > viewport_width {
        base - lead as i64
    } else {
        0
    };
    let required = visible + 2 * lead;
    for slot_index in 0..count {
        let offset = (slot_index as i64 - first).rem_euclid(count as i64);
        let virtual_index = first + offset;
        if let Some(cell) = cells.get_mut(slot_index) {
            // A change to the authored count can invalidate even a parked index.
            if offset < required as i64
                || cell.virtual_index.rem_euclid(count as i64) != slot_index as i64
            {
                cell.virtual_index = virtual_index;
            }
            cell.x_px = cell.virtual_index as f64 * stride;
        } else {
            cells.push(MarqueeCell {
                slot_index,
                virtual_index,
                x_px: virtual_index as f64 * stride,
            });
        }
    }
    cells
}

fn resized_content_x(x: f64, old_cycle: f64, cycle: f64, viewport: f64) -> f64 {
    if cycle <= viewport {
        0.0
    } else if old_cycle > 0.0 {
        cycle * (1.0 + x.rem_euclid(old_cycle) / old_cycle)
    } else {
        cycle
    }
}

fn rebase_web_scroll(x: f64, origin: f64, manual: bool) -> (f64, f64) {
    let offset = x - WEB_RUNWAY_PX;
    let limit = if manual {
        WEB_RUNWAY_PX - WEB_EDGE_GUARD_PX
    } else {
        WEB_RUNWAY_PX * 0.5
    };
    if offset.abs() < limit {
        return (x, origin);
    }
    // Transfer whole CSS pixels between the native offset and the host
    // origin. Their sum (the viewport in card space) stays fixed, even
    // when the card stride and the browser's scroll position are fractional.
    let shift = offset.round();
    (x - shift, origin + shift)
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

/// The scroll-driven title and feature carousel on the Pax home page.
#[pax]
#[has_helpers]
#[file("feature_gallery.pax")]
#[custom(Default)]
pub struct FeatureGallery {
    pub light_mode: Property<bool>,
    pub scroll_offset: Property<f64>,
    pub artwork: Property<bool>,
    pub art_top: Property<f64>,
    pub _vertical_padding: Property<f64>,
    pub title_height: Property<f64>,
    pub title_progress: Property<f64>,
    pub rail_height: Property<f64>,
    pub tail_height: Property<f64>,
    pub tail_progress: Property<f64>,
    pub reduced_motion: Property<bool>,
    pub art_height: Property<f64>,
    pub content_height: Property<f64>,
    pub _height_bound: Property<bool>,
    pub outer_scroll_y: Property<f64>,
    pub compact: Property<bool>,
    pub card_width_px: Property<f64>,
    pub editing: Property<bool>,
    pub marquee_hovered: Property<bool>,
}

impl Default for FeatureGallery {
    fn default() -> Self {
        Self {
            light_mode: Property::new(false),
            scroll_offset: Property::new(0.),
            artwork: Property::new(false),
            art_top: Property::new(0.),
            _vertical_padding: Property::new(2. * SECTION_EDGE_PX),
            title_height: Property::new(0.),
            title_progress: Property::new(0.),
            rail_height: Property::new(DESKTOP_RAIL_HEIGHT),
            tail_height: Property::new(0.),
            tail_progress: Property::new(0.),
            reduced_motion: Property::new(false),
            art_height: Property::new(540.),
            content_height: Property::new(0.0),
            _height_bound: Property::new(false),
            outer_scroll_y: Property::new(0.0),
            compact: Property::new(false),
            card_width_px: Property::new(DESKTOP_CARD_WIDTH_PX),
            editing: Property::new(false),
            marquee_hovered: Property::new(false),
        }
    }
}

// Insets of the settled cyan body in the two Confluence artboards, excluding
// stray droplets. Match the gap at the painted left edge, but never add
// more than the usual section padding to compensate for ultrawide screens.
fn wash_top(width: f64, height: f64, portrait: bool) -> f64 {
    let (w, h, left, top) = if portrait {
        (930., 1350., 47., 74.)
    } else {
        (1800., 900., 70., 98.)
    };
    let scale = (width / w).min(height / h);
    let side = (width - w * scale) * 0.5;
    let above = (height - h * scale) * 0.5;
    (side - above + (left - top) * scale).min(SECTION_EDGE_PX)
}

struct GalleryLayout {
    origin: f64,
    art: f64,
    title: f64,
    rail: f64,
}

impl GalleryLayout {
    fn new(width: f64, viewport_height: f64, narrow: bool, artwork: bool) -> Self {
        let ratio = if narrow { 1350. / 930. } else { 0.5 };
        let cap = (viewport_height * 0.9).clamp(380., 880.);
        let art = (width * ratio).min(cap);
        Self {
            origin: if artwork {
                wash_top(width, art, narrow)
            } else {
                SECTION_EDGE_PX
            },
            art,
            title: if artwork {
                art * if narrow { 0.78 } else { 0.63 }
            } else {
                168.
            },
            rail: if narrow {
                COMPACT_RAIL_HEIGHT
            } else {
                DESKTOP_RAIL_HEIGHT
            },
        }
    }
}

const LETTERING_TRAVEL: f64 = 0.70;
const MAX_TITLE_LEAD: f64 = 0.18;

fn wash_timing(
    offset: f64,
    viewport: f64,
    height: f64,
    top: f64,
    title: f64,
    lead: f64,
) -> (f64, f64, f64) {
    let viewport = viewport.max(1.0);
    let start = top + title;
    let length = (height - start).max(0.0);
    // Let each blank canvas enter the viewport before the pigment spreads.
    // Finish the lettering at the top and the last pools at 45% of the viewport.
    let travel = viewport * LETTERING_TRAVEL;
    let t = ((offset + travel + lead - top) / travel).clamp(0., 1.);
    // The shader's bloom radius grows like sqrt(t). Ease into it without
    // delaying the first drop or letting the pen outrun its pigment.
    let lettering = t * (0.5 + 0.5 * t);
    let tail = (offset + viewport * 0.74 - start) / (length + viewport * (0.74 - 0.45));
    (length, lettering, tail.clamp(0., 1.))
}

// A flick can carry the heading through the screen in less than one
// drawing cycle. Start the pen early by the extra distance travelled
// during a sweep. A layout change alone must never start the wash.
#[derive(Default)]
struct TitleApproach {
    last: Option<(f64, u64)>,
    lead: f64,
}

impl TitleApproach {
    fn sample(&mut self, y: f64, now: u64, viewport: f64) -> f64 {
        let Some((previous, at)) = self.last else {
            self.last = Some((y, now));
            return 0.;
        };
        let delta = y - previous;
        // The subscription also fires for layout changes. Restarting the
        // interval there would turn the next slow step into a fast flick.
        if delta != 0. {
            self.last = Some((y, now));
        }
        if delta < 0. {
            self.lead = 0.;
        } else if delta > 0. {
            // Easing out of a fling must not erase already revealed lettering.
            self.lead -= delta;
            if now > at {
                let travel = delta * FULL_TRAVEL_MS as f64 / (now - at) as f64;
                self.lead = self.lead.max(travel - viewport * LETTERING_TRAVEL);
            }
        }
        // A single large wheel event must not spend the sweep offscreen.
        self.lead = self.lead.clamp(0., MAX_TITLE_LEAD * viewport.max(0.));
        self.lead
    }
}

#[helpers]
impl FeatureGallery {
    pub fn section_height(width: f64, viewport: f64, artwork: bool, measured: f64) -> f64 {
        // Reserve the full-width gallery before its stack mounts. Match the
        // stack's rounding and padding, then defer to its actual measurement.
        let height = if measured > 0. {
            measured
        } else {
            let layout =
                GalleryLayout::new(width, viewport, width < COMPACT_BREAKPOINT_PX, artwork);
            (layout.title + TITLE_GAP + layout.rail).ceil() + (SECTION_EDGE_PX + layout.origin)
        };
        height.max(760.).max(viewport)
    }

    pub fn cell_sizes(rail_height: f64) -> Vec<Option<Size>> {
        vec![None, Some(Size::Pixels(rail_height.into()))]
    }

    pub fn card_bottom(rail_height: f64) -> f64 {
        // Local to the trailing sheet, whose origin is just above the rail.
        TITLE_GAP + rail_height - SCROLLER_CHROME_PX - RAIL_INSET
    }
}

impl FeatureGallery {
    pub fn hold_for_edit(&mut self, _: &NodeContext, _: Event<TextboxInput>) {
        self.editing.set_if_neq(true);
    }

    pub fn finish_edit(&mut self, _: &NodeContext, _: Event<TextboxChange>) {
        self.editing.set_if_neq(false);
    }

    pub fn handle_mount(&mut self, ctx: &NodeContext) {
        self._height_bound.set(false);
        crate::section_layout::bind_compact(ctx, &self.compact, COMPACT_BREAKPOINT_PX);
        if let Ok(reduced) =
            ctx.with_store(|motion: &mut crate::site_theme::ReducedMotion| motion.0.clone())
        {
            let deps = [reduced.untyped()];
            self.reduced_motion
                .replace_with(LocalProperty::computed(move || reduced.get(), &deps));
        }
        let bounds = ctx.bounds_self.clone();
        let viewport = ctx.viewport.clone();
        let compact = self.compact.local();
        let artwork = self.artwork.local();
        let deps = [
            bounds.untyped(),
            viewport.untyped(),
            compact.untyped(),
            artwork.untyped(),
        ];
        let top = self.art_top.local();
        let padding = self._vertical_padding.local();
        let art = self.art_height.local();
        let title = self.title_height.local();
        let rail = self.rail_height.local();
        let width = self.card_width_px.local();
        let layout = move || {
            let narrow = compact.get();
            let layout =
                GalleryLayout::new(bounds.get().0, viewport.get().height, narrow, artwork.get());
            top.set_if_neq(layout.origin);
            padding.set_if_neq(SECTION_EDGE_PX + layout.origin);
            art.set_if_neq(layout.art);
            title.set_if_neq(layout.title);
            rail.set_if_neq(layout.rail);
            width.set_if_neq(if narrow {
                COMPACT_CARD_WIDTH_PX
            } else {
                DESKTOP_CARD_WIDTH_PX
            });
        };
        layout();
        ctx.subscribe(&deps, layout);

        let bounds = ctx.bounds_self.clone();
        let viewport = ctx.viewport.clone();
        let offset = self.scroll_offset.local();
        let title = self.title_height.local();
        let top = self.art_top.local();
        let art_height = self.art_height.local();
        let deps = [
            offset.untyped(),
            viewport.untyped(),
            bounds.untyped(),
            title.untyped(),
            top.untyped(),
            art_height.untyped(),
        ];
        let tail_height = self.tail_height.local();
        let reduced = self.reduced_motion.local();
        let artwork = self.artwork.local();
        let animate = LocalProperty::computed_with_cutoff(
            move || artwork.get() && !reduced.get(),
            &[self.artwork.untyped(), self.reduced_motion.untyped()],
            PartialEq::eq,
        );
        let title_target = LocalProperty::new(ScrollTarget::default());
        let tail_target = LocalProperty::new(ScrollTarget::default());
        self.title_progress.replace_with(follow_scroll(
            ctx.elapsed_millis.clone(),
            title_target.clone(),
            animate.clone(),
            "watercolor title",
        ));
        self.tail_progress.replace_with(follow_scroll(
            ctx.elapsed_millis.clone(),
            tail_target.clone(),
            animate,
            "watercolor tail",
        ));
        let clock = ctx.elapsed_millis.clone();
        let scroll = self.outer_scroll_y.local();
        let approach = std::cell::RefCell::new(TitleApproach::default());
        let update = move || {
            let lead =
                approach
                    .borrow_mut()
                    .sample(scroll.get(), clock.get(), viewport.get().height);
            let (length, pen, tail) = wash_timing(
                offset.get(),
                viewport.get().height,
                bounds.get().1,
                top.get(),
                title.get(),
                lead,
            );
            tail_height.set_if_neq(length);
            let sheet = |progress: f64, start: f64, end: f64| ScrollTarget {
                progress,
                visible: offset.get() < end && offset.get() + viewport.get().height > start,
            };
            title_target.set_if_neq(sheet(pen, top.get(), top.get() + art_height.get()));
            tail_target.set_if_neq(sheet(tail, top.get() + title.get(), bounds.get().1));
        };
        update();
        ctx.subscribe(&deps, update);
    }

    pub fn handle_pre_render(&mut self, ctx: &NodeContext) {
        if !self._height_bound.get() {
            self._height_bound
                .set(crate::section_layout::bind_height_with_padding(
                    ctx,
                    HEIGHT_SOURCE,
                    &self.content_height,
                    &self._vertical_padding,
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
    fn gallery_reserves_the_stack_until_measured() {
        let height = FeatureGallery::section_height;
        let desktop = height(1280., 760., true, 0.);
        assert!((desktop - (959. + 80. - 28. * 1280. / 1800.)).abs() < 1e-6);
        let phone = height(440., 796., true, 0.);
        assert!((phone - (1079. + 80. - 27. * 440. / 930.)).abs() < 1e-6);
        assert_eq!(height(1280., 760., false, 0.), 884.);
        assert_eq!(height(1280., 760., true, 929.), 929.);
        assert_eq!(height(1280., 1440., true, 929.), 1440.);
        assert_eq!(height(440., 560., false, 700.), 760.);
    }

    #[test]
    fn web_marquee_keeps_momentum_until_release_except_near_a_hard_stop() {
        let mut rail = MarqueeCarousel::default();
        let x = WEB_EDGE_GUARD_PX + 20.0;
        rail._scroll_pos_x.set(x);
        rail._user_scrolling_x.set(true);
        assert!(rail.follow_web_marquee());
        assert!(!rail.follow_web_marquee());
        assert_eq!(rail._scroll_pos_x.get(), x);
        assert_eq!(rail._content_origin_x.get(), 0.0);
        rail._user_scrolling_x.set(false);
        assert!(!rail.follow_web_marquee());
        assert_eq!(rail._scroll_pos_x.get(), WEB_RUNWAY_PX);
        assert_eq!(rail._content_origin_x.get(), x - WEB_RUNWAY_PX);
    }

    #[test]
    fn web_marquee_resize_keeps_phase_after_crossing_the_origin() {
        let cards = include_str!("feature_gallery.pax").matches("<FeatureCard ").count() as f64;
        let compact = cards * (COMPACT_CARD_WIDTH_PX + CARD_GAP_PX);
        let desktop = cards * (DESKTOP_CARD_WIDTH_PX + CARD_GAP_PX);
        let x = resized_content_x(-0.75 * desktop, desktop, compact, 390.0);
        assert!((x - 1.25 * compact).abs() < 1e-6);
        assert_eq!(resized_content_x(x, compact, 300.0, 390.0), 0.0);
    }

    #[test]
    fn marquee_keeps_its_pace_through_whole_pixel_native_offsets() {
        for quantize in [f64::round, f64::trunc] {
            let mut rail = MarqueeCarousel::default();
            rail._scroll_pos_x.set(PERIOD);
            rail._expected_scroll_x.set(PERIOD);
            for frame in 1..=240 {
                let now = (frame as f64 * 1000.0 / 120.0).round();
                assert!(!rail.advance_marquee(now, false, PERIOD));
                let target = rail._scroll_pos_x.get();
                assert!((target - (PERIOD + 34.5 * now / 1000.0)).abs() < 1e-6);
                rail._scroll_pos_x.set(quantize(target));
            }
            assert_eq!(rail._resume_after_millis.get(), 0.0);
        }
    }

    #[test]
    fn marquee_accepts_browser_rounding_at_a_half_pixel() {
        let mut rail = MarqueeCarousel::default();
        let requested = 21325.499999999996;
        rail._expected_scroll_x.set(requested);
        rail._scroll_pos_x.set(21326.);
        rail.advance_marquee(16., false, PERIOD);
        assert_eq!(rail._resume_after_millis.get(), 0.);
        assert_eq!(rail._scroll_pos_x.get(), requested + 34.5 * 0.016);
    }

    #[test]
    fn marquee_still_yields_to_a_single_pixel_of_native_motion() {
        let mut rail = MarqueeCarousel::default();
        rail._scroll_pos_x.set(PERIOD - 1.);
        rail._expected_scroll_x.set(PERIOD);
        rail._previous_scroll_x.set(PERIOD);
        assert!(rail.advance_marquee(17., false, PERIOD));
        assert_eq!(rail._scroll_pos_x.get(), PERIOD - 1.);
        assert_eq!(
            rail._resume_after_millis.get(),
            17. + NATIVE_SCROLL_SETTLE_MILLIS
        );
    }

    #[test]
    fn marquee_accepts_delayed_feedback_without_pausing_for_a_gesture() {
        let mut rail = MarqueeCarousel::default();
        rail._scroll_pos_x.set(PERIOD);
        rail._expected_scroll_x.set(PERIOD);
        rail.advance_marquee(25.0, false, PERIOD);
        let first = rail._scroll_pos_x.get();
        rail.advance_marquee(67.0, false, PERIOD);
        rail._scroll_pos_x.set(first.trunc());
        rail.advance_marquee(134.0, false, PERIOD);
        assert_eq!(rail._resume_after_millis.get(), 0.0);
        assert!((rail._scroll_pos_x.get() - (PERIOD + 34.5 * 0.134)).abs() < 1e-6);
    }

    #[test]
    fn marquee_resumes_from_the_end_of_momentum_without_catching_up() {
        let mut rail = MarqueeCarousel::default();
        rail._scroll_pos_x.set(PERIOD + 20.0);
        rail.advance_marquee(100.0, false, PERIOD);
        rail._scroll_pos_x.set(PERIOD + 45.0);
        rail.advance_marquee(200.0, false, PERIOD);
        rail.advance_marquee(790.0, false, PERIOD);
        assert_eq!(rail._scroll_pos_x.get(), PERIOD + 45.0);
        rail.advance_marquee(800.0, false, PERIOD);
        assert!((rail._scroll_pos_x.get() - (PERIOD + 45.345)).abs() < 1e-6);
    }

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
        crate::scroll_story::with_scroll_context(|ctx, settle| {
            let mut rail = super::MarqueeCarousel::default();
            rail.handle_mount(ctx);
            settle();
            assert!(!rail.outer_scroll_paused(0.0));
            for (time, position) in [(10.0, 20.0), (50.0, 40.0), (90.0, 30.0), (120.0, 30.01)] {
                rail.outer_scroll_y.set(position);
                settle();
                assert!(rail.outer_scroll_paused(time));
            }
            assert!(rail.outer_scroll_paused(269.0));
            assert!(!rail.outer_scroll_paused(270.0));
            // Resuming or jumping after rest starts a fresh quiet window.
            rail.outer_scroll_y.set(900.0);
            settle();
            assert!(rail.outer_scroll_paused(1000.0));
            assert!(!rail.outer_scroll_paused(1150.0));
        });
    }

    #[test]
    fn outer_scroll_pause_does_not_write_horizontal_position_or_interaction_state() {
        crate::scroll_story::with_scroll_context(|ctx, settle| {
            let mut rail = super::MarqueeCarousel::default();
            rail.handle_mount(ctx);
            rail._scroll_pos_x.set(PERIOD + 123.0);
            rail.held.set(true);
            rail._touch_down.set(true);
            rail.outer_scroll_y.set(20.0);
            settle();
            assert!(rail.outer_scroll_paused(10.0));
            assert_eq!(rail._scroll_pos_x.get(), PERIOD + 123.0);
            assert!(rail.held.get());
            assert!(rail._touch_down.get());
            assert!(!rail.outer_scroll_paused(160.0));
            assert!(rail.held.get());
            assert!(rail._touch_down.get());
        });
    }

    fn assert_unique_window(rail: &MarqueeCarousel, count: usize, expected: usize) {
        let cells = rail._mounted_cells.get();
        assert_eq!(cells.len(), expected);
        assert!(cells.iter().all(|cell| cell.slot_index < count));
        let slots: HashSet<_> = cells.iter().map(|cell| cell.slot_index).collect();
        assert_eq!(slots.len(), cells.len());
    }

    #[test]
    fn watercolor_body_has_matching_top_and_left_gaps() {
        for (width, height, portrait, left, upper) in [
            (856., 428., false, 33., 47.),
            (1800., 880., false, 89., 97.),
            (1800., 868.5, false, 99., 94.5),
            (1920., 880., false, 149., 96.),
            (390., 390. * 1350. / 930., true, 20., 31.),
        ] {
            let inset = wash_top(width, height, portrait) + upper;
            assert!((inset - left).abs() < 1.);
        }
        assert_eq!(wash_top(2560., 880., false), SECTION_EDGE_PX);
    }

    #[test]
    fn gallery_pen_uses_scroll_time_not_layout_notifications() {
        let mut title = TitleApproach::default();
        assert_eq!(title.sample(0., 0, 800.), 0.);
        assert_eq!(title.sample(80., 100, 800.), 0.);
        assert_eq!(title.sample(80., 199, 800.), 0.);
        assert_eq!(title.sample(160., 200, 800.), 0.);
        assert_eq!(title.sample(600., 216, 800.), 144.);
        assert_eq!(title.sample(600., 217, 400.), 72.);
        assert_eq!(title.sample(500., 217, 400.), 0.);
    }

    #[test]
    fn gallery_pen_only_leads_a_fast_descent_and_resets_on_return() {
        let mut title = TitleApproach::default();
        let mut sample =
            |y, t, offset| wash_timing(offset, 800., 1200., 0., 400., title.sample(y, t, 800.)).1;
        assert_eq!(sample(0., 0, -1200.), 0.);
        assert_eq!(sample(0., 20, -900.), 0.);
        assert_eq!(sample(120., 40, -840.), 0., "no pigment offscreen");
        let fast = sample(360., 60, -600.);
        assert!(fast > 0. && fast < 0.2);
        assert_eq!(sample(363., 76, -597.), fast);
        assert_eq!(
            sample(830., 96, -130.),
            1.,
            "finish a brisk entry above the rail"
        );
        assert_eq!(sample(90., 128, -870.), 0.);
        assert_eq!(
            sample(400., 600, -560.),
            wash_timing(-560., 800., 1200., 0., 400., 0.).1
        );
    }

    #[test]
    fn wash_follows_the_rail_to_the_section_edge() {
        for (top, title, rail, viewport) in [
            (-22., 454., DESKTOP_RAIL_HEIGHT, 900.),
            (-11., 442., COMPACT_RAIL_HEIGHT, 844.),
        ] {
            let height = top + title + rail + TITLE_GAP + SECTION_EDGE_PX;
            let sample = |offset| wash_timing(offset, viewport, height, top, title, 0.);
            let (length, pen, tail) = sample(top - 0.70 * viewport);
            assert!((length - (rail + TITLE_GAP + SECTION_EDGE_PX)).abs() < 1e-6);
            assert!(pen.abs() < 1e-6 && tail == 0.);
            assert!(sample(top - 0.69 * viewport).1 > 0.);
            assert!((sample(top - 0.35 * viewport).1 - 0.375).abs() < 1e-6);
            assert_eq!(sample(top + title - 0.75 * viewport).2, 0.);
            assert!(sample(top + title - 0.73 * viewport).2 > 0.);
            let mid = sample(top);
            assert_eq!(mid.1, 1.);
            assert!(mid.2 > 0. && mid.2 < sample(top + 200.).2);
            assert!(sample(height - viewport * 0.60).2 < 1.);
            assert_eq!(sample(height - viewport * 0.44).2, 1.);
            assert_eq!(sample(top), mid);
        }
    }

    #[test]
    fn gallery_starts_with_valid_card_geometry() {
        let gallery = FeatureGallery::default();
        let gap = MarqueeCarousel::default().gap_px.get();
        assert_eq!(gallery.card_width_px.get(), DESKTOP_CARD_WIDTH_PX);
        assert_eq!(
            ready_marquee_stride(DESKTOP_CARD_WIDTH_PX, gap, (1280.0, DESKTOP_RAIL_HEIGHT)),
            Some(393.0)
        );
        assert_eq!(
            ready_marquee_stride(COMPACT_CARD_WIDTH_PX, gap, (390.0, COMPACT_RAIL_HEIGHT)),
            Some(322.6)
        );
    }

    #[test]
    fn glass_reuses_slots_across_strides_reversals_and_jumps() {
        for (width, stride) in [(390., 322.6), (1280., 393.), (1920., 393.)] {
            for base in [-210, -1, 0, 46, 1024] {
                let cards = reconcile_cells(vec![], 47, width, stride, base);
                let panes = glass_cells(47, width, stride, base);
                assert!(panes.len() < cards.len());
                for pane in &panes {
                    assert!(cards.iter().any(|card| card.x_px == pane.x_px));
                }
                for direction in [-1, 1] {
                    let next = glass_cells(47, width, stride, base + direction);
                    assert_eq!(panes.iter().zip(&next).filter(|(a, b)| a != b).count(), 1);
                }
            }
        }
        for count in 0..=4 {
            assert!(
                glass_cells(count, 1920., 393., 47)
                    == reconcile_cells(vec![], count, 1920., 393., 47)
            );
        }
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
    fn fast_native_swipes_have_cards_before_the_next_geometry_update() {
        let count = include_str!("feature_gallery.pax").matches("<FeatureCard ").count();
        for (width, stride) in [
            (390., COMPACT_CARD_WIDTH_PX + CARD_GAP_PX),
            (760., DESKTOP_CARD_WIDTH_PX + CARD_GAP_PX),
            (1280., DESKTOP_CARD_WIDTH_PX + CARD_GAP_PX),
            (1920., DESKTOP_CARD_WIDTH_PX + CARD_GAP_PX),
            (2560., DESKTOP_CARD_WIDTH_PX + CARD_GAP_PX),
            (3840., DESKTOP_CARD_WIDTH_PX + CARD_GAP_PX),
        ] {
            let mut cells = vec![];
            for base in (-80..80).chain((-80..80).rev()) {
                let previous = cells.clone();
                cells = reconcile_cells(cells, count, width, stride, base);
                let panes = glass_cells(count, width, stride, base);
                let travel = if width < COMPACT_BREAKPOINT_PX { 3750. } else { 7000. };
                for dx in [-travel, -3750., 3750., travel] {
                    // Start against the leading edge in either direction.
                    let phase = if dx < 0. { 0. } else { 0.999 };
                    let left = (base as f64 + phase) * stride + dx;
                    let first = (left / stride).floor() as i64;
                    let end = ((left + width) / stride).ceil() as i64;
                    for index in first..end {
                        let slot = index.rem_euclid(count as i64) as usize;
                        assert_eq!(cells[slot].virtual_index, index);
                        assert!(panes.iter().any(|pane| pane.x_px == cells[slot].x_px));
                    }
                }
                let moved = cells.iter().zip(previous).filter(|(a, b)| a.x_px != b.x_px);
                assert!(moved.count() <= 1, "one stride moves at most one slot");
            }
        }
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
            // Five visible slots and a maximum of sixteen ahead on each side
            // leave six parked for reversals in this 43-card fixture.
            let required = base - 16..base + 21;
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
            // Four potentially visible slots and thirteen ahead on each side.
            let needed = (73..103).any(|index| index % 43 == a.slot_index);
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
        let stride = COMPACT_CARD_WIDTH_PX + CARD_GAP_PX;
        let mut origin = 43.0 * stride - WEB_RUNWAY_PX;
        for browser_x in [
            2.0 * WEB_RUNWAY_PX - 500.25,
            2.0 * WEB_RUNWAY_PX - 125.0,
            800.5,
            10.0,
        ] {
            let content_x = browser_x + origin;
            let base = (content_x / stride).floor() as i64;
            let before = reconcile_cells(vec![], 43, 1800.0, stride, base);
            let (next_x, next_origin) = rebase_web_scroll(browser_x, origin, true);
            assert!((next_x - WEB_RUNWAY_PX).abs() <= 0.5);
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
            rebase_web_scroll(WEB_RUNWAY_PX + 0.1, origin, false).1,
            origin
        );
    }
}
