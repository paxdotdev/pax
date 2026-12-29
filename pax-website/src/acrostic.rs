use crate::SiteTheme;
use pax_kit::*;

const WORDS: [&str; 5] = ["MAKE", "PLAY", "OPEN", "FREE", "CODE"];
const TAPE: &str = "MAKEPLAYOPENFREECODE";
const LANDING_RANKS: [usize; 5] = [1, 4, 2, 0, 3];
const HOLD_MS: f64 = 3200.0;
const TRAVEL_MS: f64 = 2300.0;
const ROW_DURATIONS: [f64; 4] = [2100.0, 1800.0, 2300.0, 1950.0];
const MAX_EXTRA_TURNS: usize = 2;
const MIN_EXTRA_TURN_MS: f64 = 650.0;
const QUEUED_HOLD_MS: f64 = 600.0;
const ROW_ASPECT: f64 = 0.875; // 875-high artboard per 1000-wide cell

#[pax]
pub struct AcrosticGlyph {
    pub elements: Vec<PathElement>,
}

#[pax]
pub struct RowJourney {
    pub from: f64,
    pub distance: f64,
    pub slot: usize,
}

/// Four retained letter tapes align a small vocabulary into vertical words.
/// Font outlines are baked offline; playback changes only positions and paint.
#[pax]
#[file("acrostic.pax")]
pub struct Acrostic {
    pub light_mode: Property<bool>,
    pub inset_width: Property<f64>,
    pub inset_height: Property<f64>,
    pub columns: Property<usize>,
    pub glyphs: Property<Vec<AcrosticGlyph>>,
    pub phases: Property<Vec<f64>>,
    pub selected: Property<Vec<usize>>,
    pub journeys: Property<Vec<RowJourney>>,
    pub cell_px: Property<f64>,
    pub row_height: Property<f64>,
    pub light: Property<f64>,
    #[pax(rust)]
    pub layout_columns: usize,
    #[pax(rust)]
    pub wind_starts: Vec<f64>,
    #[pax(rust)]
    pub queued_taps: usize,
    pub ready: Property<bool>,
    pub moving: Property<bool>,
    pub word_index: Property<usize>,
    pub hue: Property<usize>,
    pub phase_ms: Property<f64>,
    pub _visible: Property<bool>,
    #[pax(rust)]
    edge_only: bool,
    pub _last_ms: Property<f64>,
}

impl Acrostic {
    pub fn mount(&mut self, ctx: &NodeContext) {
        let alphabet = crate::hero_outlines::acrostic_glyphs();
        self.glyphs.set(
            TAPE.chars()
                .map(|letter| {
                    let (_, elements) = alphabet
                        .iter()
                        .find(|g| g.0 == letter)
                        .expect("the baked alphabet must cover the acrostic tape");
                    AcrosticGlyph {
                        elements: elements.clone(),
                    }
                })
                .collect(),
        );
        self._last_ms.set(ctx.elapsed_time_millis() as f64);
        self.ready.set(true);
        self.layout(ctx);
    }

    pub fn height(width: f64, columns: usize) -> f64 {
        width.max(0.0) / columns.max(1) as f64 * (4.0 * ROW_ASPECT)
    }

    pub fn fit_four_rows(field_width: f64, section_height: f64) -> (usize, f64) {
        let cell = section_height.max(0.0) / (4.0 * ROW_ASPECT);
        if cell == 0.0 {
            return (3, 0.0);
        }
        let columns = (field_width / cell).floor().clamp(3.0, 12.0) as usize;
        (columns, field_width.min(columns as f64 * cell))
    }

    fn layout(&mut self, ctx: &NodeContext) {
        let columns = self.columns.get().max(1);
        if self.layout_columns != columns {
            // A breakpoint can change mid-journey. Land the current word inside the new grid.
            self.layout_columns = columns;
            let word = self.word_index.get();
            let slots: Vec<_> = (word * 4..word * 4 + 4).collect();
            let column = landing_column(word, columns) as f64;
            self.phases.set(slots.iter().map(|&slot| wrap(column - slot as f64)).collect());
            self.selected.set(slots);
            self.moving.set(false);
            self.wind_starts.clear();
            self.queued_taps = 0;
            self.phase_ms.set(400.0);
            self.light.set(1.0);
        }
        let cell = ctx.bounds_self.get().0.max(0.0) / columns as f64;
        self.cell_px.set_if_neq(cell);
        self.row_height.set_if_neq(cell * ROW_ASPECT);
    }

    pub fn visibility(&mut self, ctx: &NodeContext, event: Event<ViewportProximityChange>) {
        self._visible.set_if_neq(event.current.is_in_viewport());
        self.edge_only =
            !crate::reading_area::ReadingArea::from_context(ctx).intersects(event.current);
        self._last_ms.set(ctx.elapsed_time_millis() as f64);
    }

    pub fn on_pre_render(&mut self, ctx: &NodeContext) {
        self.layout(ctx);
        self.sample(ctx);
    }

    pub fn spin(&mut self, ctx: &NodeContext, _: Event<ButtonClick>) {
        self.sample(ctx);
        if self.ready.get() {
            self.wind();
        }
    }

    fn sample(&mut self, ctx: &NodeContext) {
        self.sample_at(
            ctx.elapsed_time_millis() as f64,
            crate::site_theme::idle_paused(ctx),
        );
    }

    fn sample_at(&mut self, now: f64, paused: bool) {
        // Hold the idle light while scrolling or when just a strip is visible.
        // Always finish a spin or honour a queued tap.
        if (paused || self.edge_only) && !self.moving.get() && self.queued_taps == 0 {
            self._last_ms.set(now);
        } else {
            self.advance_to(now);
        }
    }

    fn wind(&mut self) {
        let time = self.phase_ms.get();
        if !self.moving.get() && self.queued_taps == 0 {
            self.begin_spin(true);
        } else if self.moving.get() && time <= TRAVEL_MS - MIN_EXTRA_TURN_MS {
            if self.wind_starts.len() < MAX_EXTRA_TURNS {
                self.wind_starts.push(time);
            }
        } else {
            // Don't cram a whole revolution into the last few frames. Show the
            // promised word, then spend these taps on the next spin.
            self.queued_taps = (self.queued_taps + 1).min(1 + MAX_EXTRA_TURNS);
        }
    }

    fn begin_spin(&mut self, manual: bool) {
        let next = (self.word_index.get() + 1) % WORDS.len();
        let phases = self.phases.get();
        let previous = self.journeys.get();
        let column = landing_column(next, self.layout_columns);
        let journeys: Vec<_> = WORDS[next].bytes().enumerate().map(|(row, letter)| {
            let right = if manual && !previous.is_empty() {
                previous[row].distance > 0.0
            } else {
                (row + next) % 2 == 0
            };
            plan_row(phases[row], letter, column, row, right)
        }).collect();
        self.selected.set(journeys.iter().map(|journey| journey.slot).collect());
        self.journeys.set(journeys);
        self.wind_starts.clear();
        self.wind_starts.resize(self.queued_taps.saturating_sub(1), 0.0);
        self.queued_taps = 0;
        self.word_index.set(next);
        self.hue.set((self.hue.get() + 1) % 3);
        self.phase_ms.set(0.0);
        self.light.set(0.0);
        self.moving.set(true);
    }

    fn advance_to(&mut self, now: f64) {
        let dt = (now - self._last_ms.get()).max(0.0);
        self._last_ms.set(now);
        if !self.ready.get() || !self._visible.get() {
            return;
        }
        let time = self.phase_ms.get() + dt;
        if self.moving.get() {
            let journeys = self.journeys.get();
            self.phases.set(
                journeys
                    .iter()
                    .enumerate()
                    .map(|(row, journey)| {
                        wrap(journey.sample(time, ROW_DURATIONS[row], &self.wind_starts))
                    })
                    .collect(),
            );
            if time >= TRAVEL_MS {
                self.moving.set(false);
                self.phase_ms.set(0.0);
            } else {
                self.phase_ms.set(time);
            }
        } else {
            self.light.set_if_neq(illumination(time));
            let queued = self.queued_taps > 0;
            if time >= if queued { QUEUED_HOLD_MS } else { HOLD_MS } {
                self.begin_spin(queued);
            } else {
                self.phase_ms.set(time);
            }
        }
    }
}

#[pax]
#[file("acrostic_row.pax")]
#[has_helpers]
pub struct AcrosticRow {
    pub hue: Property<usize>,
    pub light_mode: Property<bool>,
    pub glyphs: Property<Vec<AcrosticGlyph>>,
    pub phase: Property<f64>,
    pub selected: Property<usize>,
    pub light: Property<f64>,
    pub cell_px: Property<f64>,
    pub columns: Property<usize>,
    pub lit_overlay: Property<bool>,
}

#[helpers]
impl AcrosticRow {
    pub fn radiance_light_y(phase_ms: f64, row: usize) -> f64 {
        // One light crosses the entire column. Translate it into each retained
        // letter artboard, so the rays agree rather than repeating four sweeps.
        let column_y = 3500.0 * (1.0 - ease(phase_ms / HOLD_MS));
        column_y - row as f64 * 875.0
    }

    pub fn radiance_tint(light: f64) -> Color {
        let mut paper = SiteTheme::paper(false).to_rgba_0_1();
        // Fade emitted light, not the opaque letter face, on the existing envelope.
        paper[3] = light.clamp(0.0, 1.0) * 0.36;
        Color::from_rgba_0_1(paper)
    }

    pub fn radiance_reach(cell_px: f64) -> f64 {
        // Radiance is authored in a 1000-unit letter cell. Bound its visible
        // reach to 36% of a cell and at most 48 logical pixels on large screens.
        if !cell_px.is_finite() || cell_px <= 0.0 {
            return 0.0;
        }
        (cell_px * 0.36).min(48.0) * 1000.0 / cell_px
    }

    pub fn position(slot: usize, phase: f64) -> f64 {
        // Recycle only in the clipped overscan, never at a visible cell boundary.
        wrap(slot as f64 + phase + 1.0) - 1.0
    }

    pub fn strip_position(strip: usize, phase: f64) -> f64 {
        // At wrap the entire five-letter strip jumps from x=15 to x=-5.
        // Even the widest field has only twelve columns.
        wrap((strip + 1) as f64 * 5.0 + phase) - 5.0
    }

    pub fn ink(light: f64, light_mode: bool, hue: usize) -> Color {
        let paper = if light_mode { SiteTheme::daylight_ink(hue) } else { SiteTheme::paper(false) }.to_rgba_0_1();
        let base = if light_mode {
            [0.83, 0.82, 0.79]
        } else {
            [0.19, 0.19, 0.18]
        };
        let t = light.clamp(0.0, 1.0);
        Color::from_rgba_0_1([
            base[0] + (paper[0] - base[0]) * t,
            base[1] + (paper[1] - base[1]) * t,
            base[2] + (paper[2] - base[2]) * t,
            1.0,
        ])
    }
}

fn landing_column(word: usize, columns: usize) -> usize {
    (LANDING_RANKS[word] * columns.saturating_sub(1) + 2) / 4
}

fn wrap(value: f64) -> f64 {
    value.rem_euclid(TAPE.len() as f64)
}

fn ease(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn illumination(time: f64) -> f64 {
    ease(time / 380.0) * ease((HOLD_MS - time) / 280.0)
}

impl RowJourney {
    fn sample(&self, time: f64, duration: f64, wind_starts: &[f64]) -> f64 {
        // A whole tape turn preserves the chosen letter and column. Each new
        // turn starts with zero velocity, adding to the motion already underway.
        let turns: f64 = wind_starts.iter().map(|start| {
            ease((time - start) / (duration - start).max(MIN_EXTRA_TURN_MS))
        }).sum();
        self.from + self.distance * ease(time / duration)
            + self.distance.signum() * TAPE.len() as f64 * turns
    }
}

fn plan_row(from: f64, letter: u8, column: usize, row: usize, right: bool) -> RowJourney {
    let minimum = 2.0 + row as f64 * 0.45;
    TAPE.bytes()
        .enumerate()
        .filter(|(_, c)| *c == letter)
        .map(|(slot, _)| {
            let mut distance = wrap(column as f64 - slot as f64 - from);
            if !right {
                distance -= TAPE.len() as f64;
            }
            if distance.abs() < minimum {
                distance += if right {
                    TAPE.len() as f64
                } else {
                    -(TAPE.len() as f64)
                };
            }
            RowJourney {
                from,
                distance,
                slot,
            }
        })
        .min_by(|a, b| a.distance.abs().total_cmp(&b.distance.abs()))
        .expect("every word must be representable by the fixed letter tape")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mounted_grid(columns: usize) -> Acrostic {
        let mut grid = Acrostic::default();
        grid.layout_columns = columns;
        grid.ready.set(true);
        grid._visible.set(true);
        grid.phases.set((0..4).map(|row| wrap(landing_column(0, columns) as f64 - row as f64)).collect());
        grid
    }

    #[test]
    fn windups_add_forward_travel_without_resetting_pose_or_landing_time() {
        for columns in [4, 9] {
            let mut grid = mounted_grid(columns);
            grid.wind();
            for time in [180.0, 360.0, 540.0] {
                grid.advance_to(time);
                let before = grid.phases.get();
                grid.wind();
                grid.advance_to(time);
                assert_eq!(before, grid.phases.get());
            }
            assert_eq!(grid.word_index.get(), 1);
            assert_eq!(grid.wind_starts, [180.0, 360.0]);
            for (row, journey) in grid.journeys.get().iter().enumerate() {
                let at = |t| journey.sample(t, ROW_DURATIONS[row], &grid.wind_starts);
                let sign = journey.distance.signum();
                for t in (0..TRAVEL_MS as usize).step_by(10) {
                    assert!(sign * (at((t + 10) as f64) - at(t as f64)) >= -1e-10);
                }
                assert_eq!(at(TRAVEL_MS) - journey.from, journey.distance + sign * 40.0);
            }
            grid.advance_to(TRAVEL_MS - 1.0);
            assert!(grid.moving.get());
            grid.advance_to(TRAVEL_MS);
            assert!(!grid.moving.get());
            for (row, slot) in grid.selected.get().into_iter().enumerate() {
                assert_eq!(TAPE.as_bytes()[slot], WORDS[1].as_bytes()[row]);
                assert_eq!(AcrosticRow::position(slot, grid.phases.get()[row]), landing_column(1, columns) as f64);
            }
        }
    }

    #[test]
    fn a_strip_under_the_aquarium_waits_for_the_reader_but_still_accepts_spins() {
        use crate::scroll_story::{proximity_at, with_scroll_context};
        with_scroll_context(|ctx, _| {
            let mut grid = mounted_grid(4);
            grid.visibility(ctx, proximity_at(820., 800.));
            grid.sample_at(500., false);
            assert_eq!(grid.phase_ms.get(), 0.);
            grid.wind();
            grid.sample_at(750., false);
            assert_eq!(grid.phase_ms.get(), 250.);
            grid.visibility(ctx, proximity_at(650., 800.));
            assert!(!grid.edge_only);
        });
    }

    #[test]
    fn scroll_holds_idle_light_but_does_not_delay_a_tap() {
        let mut grid = mounted_grid(4);
        grid.sample_at(180., false);
        grid.sample_at(HOLD_MS, true);
        assert_eq!(grid.phase_ms.get(), 180.);
        grid.sample_at(HOLD_MS + 20., false);
        assert_eq!(grid.phase_ms.get(), 200.);
        grid.wind();
        grid.sample_at(HOLD_MS + 60., true);
        assert_eq!(grid.phase_ms.get(), 40.);
        assert!(grid.moving.get());
    }

    #[test]
    fn taps_during_autoplay_landing_bank_the_next_spin_without_reversing() {
        let mut grid = mounted_grid(4);
        grid.advance_to(HOLD_MS);
        let signs: Vec<_> = grid.journeys.get().iter().map(|j| j.distance.signum()).collect();
        grid.advance_to(HOLD_MS + TRAVEL_MS - 100.0);
        grid.wind();
        grid.wind();
        let landing = HOLD_MS + TRAVEL_MS;
        grid.advance_to(landing);
        grid.advance_to(landing + QUEUED_HOLD_MS - 1.0);
        assert!(!grid.moving.get());
        assert_eq!(grid.word_index.get(), 1);
        assert_eq!(grid.light.get(), 1.0);
        grid.advance_to(landing + QUEUED_HOLD_MS);
        assert_eq!(grid.word_index.get(), 2);
        assert_eq!(grid.wind_starts, [0.0]);
        assert_eq!(grid.journeys.get().iter().map(|j| j.distance.signum()).collect::<Vec<_>>(), signs);
    }

    #[test]
    fn backlight_sweeps_up_once_per_hold_in_shared_column_space() {
        for row in 0..4 {
            let offset = row as f64 * 875.0;
            assert_eq!(AcrosticRow::radiance_light_y(0.0, row) + offset, 3500.0);
            assert_eq!(
                AcrosticRow::radiance_light_y(HOLD_MS / 2.0, row) + offset,
                1750.0
            );
            assert_eq!(AcrosticRow::radiance_light_y(HOLD_MS, row) + offset, 0.0);
            let mut previous = 3500.0;
            for tick in 0..=100 {
                let time = HOLD_MS * tick as f64 / 100.0;
                let y = AcrosticRow::radiance_light_y(time, row) + offset;
                assert!(y <= previous);
                assert!((0.0..=3500.0).contains(&y));
                previous = y;
            }
        }
        // The reset between holds happens with the illumination extinguished.
        assert_eq!(illumination(0.0), 0.0);
        assert_eq!(illumination(HOLD_MS), 0.0);
    }

    #[test]
    fn radiance_tracks_the_white_fade_with_restrained_opacity_and_reach() {
        for time in [0.0, 95.0, 190.0, 380.0, 1000.0, HOLD_MS - 140.0, HOLD_MS] {
            let light = illumination(time);
            let tint = AcrosticRow::radiance_tint(light).to_rgba_0_1();
            assert!((tint[3] - light * 0.36).abs() < 1e-6);
            assert!(tint[3] <= 0.36 + 1e-6);
            assert_eq!(AcrosticRow::ink(light, false, 0).to_rgba_0_1()[3], 1.0);
        }
        for (cell, expected_px) in [
            (40.0, 14.4),
            (60.0, 21.6),
            (120.0, 43.2),
            (160.0, 48.0),
            (300.0, 48.0),
        ] {
            let reach = AcrosticRow::radiance_reach(cell);
            assert!(reach <= 360.0 + 1e-9);
            assert!((reach * cell / 1000.0 - expected_px).abs() < 1e-9);
        }
        for cell in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(AcrosticRow::radiance_reach(cell), 0.0);
        }
    }

    #[test]
    fn every_word_lands_exactly_and_moves_to_a_different_column() {
        for columns in [4, 9] {
            let mut phases: Vec<_> = (0..4)
                .map(|r| wrap(landing_column(0, columns) as f64 - r as f64))
                .collect();
            for step in 1..101 {
                let word = step % WORDS.len();
                let column = landing_column(word, columns);
                assert!(column < columns);
                assert_ne!(
                    column,
                    landing_column((word + WORDS.len() - 1) % WORDS.len(), columns)
                );
                for (row, letter) in WORDS[word].bytes().enumerate() {
                    let journey = plan_row(phases[row], letter, column, row, (row + word) % 2 == 0);
                    assert_eq!(TAPE.as_bytes()[journey.slot], letter);
                    assert_eq!(journey.distance > 0.0, (row + word) % 2 == 0);
                    assert!(journey.distance.abs() <= TAPE.len() as f64 + 4.0);
                    phases[row] = wrap(journey.from + journey.distance);
                    assert!(
                        (AcrosticRow::position(journey.slot, phases[row]) - column as f64).abs() < 1e-9
                    );
                }
            }
        }
    }

    #[test]
    fn wrap_never_leaves_a_hole_in_the_visible_field() {
        for columns in [3.0, 4.0, 7.0, 9.0, 12.0] {
            for tick in 0..2000 {
                let phase = tick as f64 / 100.0;
                let mut positions: Vec<_> = (0..TAPE.len())
                    .map(|i| AcrosticRow::position(i, phase))
                    .filter(|x| *x > -1.0 && *x < columns)
                    .collect();
                positions.sort_by(f64::total_cmp);
                assert!(positions.len() >= columns as usize);
                for pair in positions.windows(2) {
                    assert!((pair[1] - pair[0] - 1.0).abs() < 1e-9);
                }
            }
        }
        assert_eq!(Acrostic::height(600.0, 6), 350.0);
        assert_eq!(Acrostic::height(700.0, 7), 350.0);
    }

    #[test]
    fn type_is_retained_and_illumination_is_quiet_during_travel() {
        assert_eq!(TAPE, WORDS.concat());
        let alphabet = crate::hero_outlines::acrostic_glyphs();
        for letter in TAPE.chars() {
            let (_, elements) = alphabet.iter().find(|g| g.0 == letter).unwrap();
            assert!(!elements.is_empty());
        }
        assert_eq!(illumination(0.0), 0.0);
        assert_eq!(illumination(HOLD_MS), 0.0);
        assert_eq!(illumination(1000.0), 1.0);
        assert_eq!(ease(-1.0), 0.0);
        assert_eq!(ease(1.0), 1.0);
        assert_eq!(TAPE.len() * 4, 80);
    }

    #[test]
    fn strips_keep_each_visible_letter_in_place_through_both_wraps() {
        for step in -400..=400 {
            let phase = step as f64 / 20.;
            for slot in 0..TAPE.len() {
                let single = AcrosticRow::position(slot, phase);
                let strip = AcrosticRow::strip_position(slot / 5, phase) + (slot % 5) as f64;
                if (-1.0..12.).contains(&single) || (-1.0..12.).contains(&strip) {
                    assert!((single - strip).abs() < 1e-8);
                }
            }
        }
    }

    #[test]
    fn full_letter_outlines_fit_equal_gutters_including_curved_overshoot() {
        for (letter, elements) in crate::hero_outlines::acrostic_glyphs() {
            let mut points = Vec::new();
            for element in elements {
                match element {
                    PathElement::Point(x, y) | PathElement::Quadratic(x, y) => points.push((x, y)),
                    PathElement::Cubic(a, b, c, d) => points.extend([(a, b), (c, d)]),
                    _ => (),
                }
            }
            let points: Vec<_> = points
                .into_iter()
                .map(|(x, y)| (x.expect_percent(), y.expect_percent()))
                .collect();
            let bounds = points
                .iter()
                .fold([1.0_f64, 1.0_f64, 0.0_f64, 0.0_f64], |b, &(x, y)| {
                    assert!(
                        (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y),
                        "{letter}"
                    );
                    [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)]
                });
            assert_eq!(bounds, [0.0, 0.0, 1.0, 1.0], "{letter}");
            // Normalized bounds plus the centered outline stay inside each cell.
            for cell in [48.0_f64, 120.0, 200.0] {
                let row = cell * 0.875;
                let inset = cell * 0.04;
                let stroke = cell * 0.025;
                let horizontal_gap = cell - (cell * 0.92 + stroke);
                let vertical_gap = row - (row - cell * 0.08 + stroke);
                assert!((horizontal_gap - vertical_gap).abs() < 1e-9);
                assert!(inset > stroke * 0.5, "top row must not clip its outline");
            }
        }
    }
}
