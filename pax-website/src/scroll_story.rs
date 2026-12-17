use pax_kit::LocalProperty;
use std::{cell::RefCell, collections::VecDeque};

/// Stable chapter geometry and local clocks. Animated children never feed back
/// into these extents; changing scroll direction simply samples an earlier pose.
pub struct OpeningStory {
    pub hero_span: f64,
    pub authoring_span: f64,
    pub runtime_span: f64,
    pub runtime_progress: f64,
    pub gallery_offset: f64,
}

impl OpeningStory {
    pub fn sample(
        scroll: f64,
        viewport: (f64, f64),
        hero: f64,
        authoring: f64,
        runtime: f64,
    ) -> Self {
        let height = viewport.1.max(1.0);
        // Reserve space before staged mounting. Once the language section is
        // measured, its bottom margin determines where the runtime section starts.
        let hero_span = height.max(if hero > 0.0 { hero } else { 580.0 });
        let editorial_floor = 1.5 * height;
        let authoring_span = if authoring > 0.0 {
            authoring
        } else {
            editorial_floor.max(640.0)
        };
        let runtime_span = if runtime > 0.0 {
            runtime.max(400.0)
        } else {
            crate::runtime_section::pending_section_height(viewport.0, height)
        }.max(editorial_floor);
        let scroll = scroll.max(0.0);
        Self {
            hero_span,
            authoring_span,
            runtime_span,
            // Keep travelling past the title until the watercolor clears the rail.
            gallery_offset: scroll - (hero_span + authoring_span + runtime_span),
            runtime_progress: section_progress(
                scroll,
                height,
                hero_span + authoring_span,
                runtime_span,
            ),
        }
    }
}

// The chapter starts with its top 90% down the viewport and ends with
// its bottom 30% down. Both directions use the same viewport coordinates.
fn chapter_travel(viewport_height: f64, height: f64) -> (f64, f64) {
    let viewport = viewport_height.max(1.);
    (0.90 * viewport, height.max(1.) + 0.60 * viewport)
}

/// Map a chapter's approach and departure to a local 0–100 timeline.
pub fn section_progress(scroll: f64, viewport_height: f64, top: f64, height: f64) -> f64 {
    let (entry, distance) = chapter_travel(viewport_height, height);
    ((scroll.max(0.) - top + entry) / distance).clamp(0., 1.) * 100.
}

/// Recover the viewport Y of the chapter's top during its active timeline.
pub(crate) fn section_top(progress: f64, viewport_height: f64, height: f64) -> f64 {
    let (entry, distance) = chapter_travel(viewport_height, height);
    entry - progress * 0.01 * distance
}

// Follow the clock only while catching up, so a settled page stays idle.
pub(crate) fn follow_scroll(
    clock: LocalProperty<u64>,
    target: LocalProperty<f64>,
    animate: LocalProperty<bool>,
    name: &str,
) -> LocalProperty<f64> {
    follow_reveal(clock, target, animate, name, 1.)
}

// A heading can cross the viewport faster than a complete drawing. Bound
// how far it can trail on entry, retaining the full ease on the way back.
pub(crate) fn follow_reveal(
    clock: LocalProperty<u64>,
    target: LocalProperty<f64>,
    animate: LocalProperty<bool>,
    name: &str,
    max_lag: f64,
) -> LocalProperty<f64> {
    let smoother = RefCell::new(ScrollPlayhead::new(target.get()));
    LocalProperty::computed_with_optional_inputs_and_cutoff(
        &[target.untyped(), animate.untyped()],
        [clock.untyped()],
        move |[follow_clock]| {
            let next = target.get();
            let mut smoother = smoother.borrow_mut();
            if !animate.get() {
                follow_clock(false);
                *smoother = ScrollPlayhead::new(1.);
                return 1.;
            }
            if smoother.is_settled_at(next) {
                follow_clock(false);
                return next;
            }
            follow_clock(true);
            let now = clock.get();
            let mut position = smoother.sample(now, next);
            // Compare with the restart position directly. Subtracting it
            // from next can round above max_lag and restart every frame.
            let minimum = next - max_lag;
            if position < minimum {
                // Restart the ease here so a reversal cannot replay the
                // skipped strokes or jump back to the earlier position.
                *smoother = ScrollPlayhead::new(minimum);
                position = smoother.sample(now, next);
            }
            if smoother.is_settled_at(next) {
                follow_clock(false);
            }
            position
        },
        PartialEq::eq,
        name,
    )
}

const SCROLL_EASE_MS: u64 = 90;
pub(crate) const FULL_TRAVEL_MS: u64 = 400;
const MAX_STEP_MS: u64 = 50;

struct ScrollPlayhead {
    sampled_at: Option<u64>,
    target: f64,
    // Each observed change finishes its own ease, even when newer input reverses direction.
    changes: VecDeque<(u64, f64)>,
}

impl ScrollPlayhead {
    fn new(target: f64) -> Self {
        Self {
            sampled_at: None,
            target,
            changes: VecDeque::new(),
        }
    }

    fn is_settled_at(&self, requested: f64) -> bool {
        self.target == requested && self.changes.is_empty()
    }

    fn sample(&mut self, now: u64, requested: f64) -> f64 {
        // Start on input and discard excess elapsed time after a missed frame,
        // so an idle clock or a stall cannot spend the whole animation in one tick.
        let elapsed = now.saturating_sub(self.sampled_at.unwrap_or(now));
        let step = elapsed.min(MAX_STEP_MS) as f64 / FULL_TRAVEL_MS as f64;
        let target = requested.clamp(self.target - step, self.target + step);
        let position = self.blend(now, target);
        self.sampled_at = (!self.is_settled_at(requested)).then_some(now);
        position
    }

    fn blend(&mut self, now: u64, target: f64) -> f64 {
        while self
            .changes
            .front()
            .is_some_and(|&(at, _)| now - at >= SCROLL_EASE_MS)
        {
            self.changes.pop_front();
        }
        let delta = target - self.target;
        if delta != 0. {
            if let Some((_, change)) = self.changes.back_mut().filter(|(at, _)| *at == now) {
                *change += delta;
            } else {
                self.changes.push_back((now, delta));
            }
            self.target = target;
        }
        self.changes
            .iter()
            .fold(target, |position, &(at, delta)| {
                let t = (now - at) as f64 / SCROLL_EASE_MS as f64;
                // Uneased fraction. Both endpoint slopes are zero, and its integral
                // of 1/3 preserves OutQuad's mean delay under constant-speed input.
                position - delta * (1. - t).powi(4) * (1. + 4. * t)
            })
            .clamp(0., 1.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reveal_settles_after_a_fractional_jump() {
        let clock = LocalProperty::new(0_u64);
        let target = LocalProperty::new(0.);
        let reveal = follow_reveal(
            clock.clone(),
            target.clone(),
            LocalProperty::new(true),
            "heading",
            0.2,
        );
        assert_eq!(reveal.get(), 0.);
        target.set(0.85);
        assert_eq!(reveal.get(), 0.85 - 0.2);
        for i in 1..=16 {
            clock.set(i * 16);
            reveal.get();
        }
        assert_eq!(reveal.get(), 0.85);
    }

    #[test]
    fn quick_reveal_keeps_ordinary_easing_and_reverses_from_the_visible_ink() {
        let clock = LocalProperty::new(0_u64);
        let target = LocalProperty::new(0.);
        let animate = LocalProperty::new(true);
        let reveal = follow_reveal(
            clock.clone(),
            target.clone(),
            animate.clone(),
            "heading",
            0.2,
        );
        let ordinary = follow_scroll(clock.clone(), target.clone(), animate.clone(), "ordinary");
        for i in 0..10 {
            clock.set(i * 16);
            target.set(i as f64 * 0.01);
            assert_eq!(reveal.get(), ordinary.get());
        }
        target.set(1.);
        assert_eq!(reveal.get(), 0.8);
        target.set(0.);
        assert_eq!(reveal.get(), 0.8);
        let mut previous = reveal.get();
        for i in 10..42 {
            clock.set(i * 16);
            assert!(reveal.get() <= previous);
            previous = reveal.get();
        }
        assert_eq!(previous, 0.);
        target.set(1.);
        assert_eq!(reveal.get(), 0.8);
        for i in 42..56 {
            clock.set(i * 16);
            assert!(reveal.get() >= 0.8);
        }
        assert_eq!(reveal.get(), 1.);
        animate.set(false);
        target.set(0.);
        assert_eq!(reveal.get(), 1.);
    }

    #[test]
    fn scroll_playback_wakes_on_a_jump_and_reduced_motion_finishes_immediately() {
        let clock = LocalProperty::new(0_u64);
        let target = LocalProperty::new(0.);
        let animate = LocalProperty::new(true);
        let position = follow_scroll(clock.clone(), target.clone(), animate.clone(), "test");
        assert_eq!(position.get(), 0.);
        for (start, end, time) in [(0., 1., 10_000), (1., 0., 20_000)] {
            clock.set(time);
            target.set(end);
            assert_eq!(position.get(), start);
            for elapsed in (25..400).step_by(25) {
                clock.set(time + elapsed);
                let travel = (position.get() - start).abs();
                assert!(travel <= elapsed as f64 / 400. + 1e-12);
                if elapsed == 200 {
                    assert!(travel > 0.25);
                }
            }
            clock.set(time + 400);
            assert_ne!(position.get(), end);
            clock.set(time + 490);
            assert_eq!(position.get(), end);
        }
        animate.set(false);
        assert_eq!(position.get(), 1.);
    }

    #[test]
    fn scroll_reversal_preserves_position_and_velocity_then_settles() {
        let mut playhead = ScrollPlayhead::new(0.2);
        assert!((playhead.blend(0, 0.8) - 0.2).abs() < 1e-14);
        let before = playhead.blend(29, 0.8);
        let turn = playhead.blend(30, 0.8);
        assert!((playhead.blend(30, 0.1) - turn).abs() < 1e-14);
        let after = playhead.blend(31, 0.1);
        let incoming = turn - before;
        let outgoing = after - turn;
        assert!(incoming > 0.01 && (incoming - outgoing).abs() < 0.0015);
        assert!(playhead.blend(70, 0.1) < turn);
        assert_eq!(playhead.blend(120, 0.1), 0.1);
        assert!(playhead.changes.is_empty());
    }

    #[test]
    fn scroll_filter_is_bounded_and_independent_of_tick_spacing() {
        let mut dense = ScrollPlayhead::new(0.);
        let mut sparse = ScrollPlayhead::new(0.);
        let mut previous_time = 0;
        let mut previous_target = 0.;
        for (now, target) in [
            (0, 1.),
            (17, 0.),
            (17, 0.75),
            (43, 1.),
            (110, 0.),
            (540, 0.),
        ] {
            for t in previous_time..now {
                assert!((0.0..=1.0).contains(&dense.blend(t, previous_target)));
            }
            assert_eq!(dense.blend(now, target), sparse.blend(now, target));
            previous_time = now;
            previous_target = target;
        }
        assert_eq!(sparse.blend(541, 0.), 0.);
        assert!(sparse.changes.is_empty());
    }

    #[test]
    fn fast_scroll_gives_full_travel_at_least_four_hundred_ms_in_either_direction() {
        for (start, end) in [(0., 1.), (1., 0.)] {
            let mut playhead = ScrollPlayhead::new(start);
            for now in (0..400).step_by(10) {
                let position = playhead.sample(now, end);
                assert!((position - start).abs() <= now as f64 / 400. + 1e-12);
                assert_ne!(position, end);
            }
            assert_ne!(playhead.sample(400, end), end);
            assert_eq!(playhead.sample(490, end), end);
            assert!(playhead.is_settled_at(end));
        }
    }

    #[test]
    fn a_stall_and_reversal_follow_the_latest_input_without_replaying_the_fling() {
        let mut playhead = ScrollPlayhead::new(0.);
        assert_eq!(playhead.sample(1000, 1.), 0.);
        playhead.sample(2000, 1.);
        assert_eq!(playhead.target, 0.125);
        playhead.sample(2010, 0.);
        assert!(playhead.target < 0.125);
        for t in (2020..=2200).step_by(10) {
            assert!(playhead.sample(t, 0.) <= 0.125);
        }
        assert!(playhead.is_settled_at(0.));
        assert_eq!(playhead.sample(3000, 1.), 0.);
        assert_eq!(playhead.target, 0.);
    }

    #[test]
    fn scroll_never_changes_extents_and_reverse_sampling_is_deterministic() {
        let base = OpeningStory::sample(0.0, (1280.0, 720.0), 800.0, 1000.0, 1400.0);
        for scroll in [-100.0, 400.0, 800.0, 1400.0, 10_000.0, 800.0, 0.0] {
            let scene = OpeningStory::sample(scroll, (1280.0, 720.0), 800.0, 1000.0, 1400.0);
            assert_eq!(scene.hero_span, base.hero_span);
            assert_eq!(scene.authoring_span, base.authoring_span);
            assert_eq!(scene.runtime_span, base.runtime_span);
            assert!((0.0..=100.0).contains(&scene.runtime_progress));
        }
        let arrival = OpeningStory::sample(420.0, (1280.0, 720.0), 800.0, 1000.0, 1400.0);
        assert_eq!(arrival.runtime_progress, 0.0);
        let arrival = OpeningStory::sample(1600.0, (1280.0, 720.0), 800.0, 1000.0, 1400.0);
        assert!(arrival.runtime_progress > 0.0 && arrival.runtime_progress < 50.0);
    }

    #[test]
    fn gallery_title_follows_the_measured_rows_in_both_directions() {
        let sample = |scroll, authoring| {
            OpeningStory::sample(scroll, (1280., 800.), 800., authoring, 1200.).gallery_offset
        };
        assert_eq!(sample(3000., 1000.), 0.);
        assert_eq!(sample(3700., 1000.), 700.);
        assert_eq!(sample(4000., 1300.), 700.);
        assert_eq!(sample(2456., 1000.), -544.);
    }

    #[test]
    fn reserve_known_showcase_height_until_the_live_preview_is_measured() {
        let span = |width, measured| {
            OpeningStory::sample(0., (width, 600.), 600., 640., measured).runtime_span
        };
        assert_eq!(span(1100., 0.), 900.);
        assert_eq!(span(390., 0.), 900.);
        assert_eq!(span(1100., 613.), 900.);
        assert_eq!(span(1100., 1336.), 1336., "wrapped content can exceed the floor");
    }

    #[test]
    fn measured_language_section_fits_its_content_on_a_tall_viewport() {
        let scene = OpeningStory::sample(0.0, (1280.0, 1600.0), 800.0, 1000.0, 1400.0);
        assert_eq!(scene.hero_span, 1600.0);
        assert_eq!(scene.authoring_span, 1000.0);
        assert_eq!(scene.runtime_span, 2400.0);
    }

    #[test]
    fn paxflix_clock_tracks_the_language_sections_reflow() {
        let before = OpeningStory::sample(2300.0, (1280.0, 720.0), 800.0, 1500.0, 1400.0);
        let after = OpeningStory::sample(2700.0, (1280.0, 720.0), 800.0, 1900.0, 1400.0);
        assert_eq!(before.runtime_progress, after.runtime_progress);
        assert_eq!(before.runtime_span, after.runtime_span);
        let minimum = OpeningStory::sample(0.0, (390.0, 844.0), 800.0, 0.0, 1400.0);
        assert_eq!(minimum.authoring_span, 1266.0);
    }

    #[test]
    fn later_chapters_have_independent_clamped_reversible_clocks() {
        let sample = |y| section_progress(y, 800.0, 2000.0, 1200.0);
        assert_eq!(sample(0.0), 0.0);
        assert_eq!(sample(4000.0), 100.0);
        let midway = sample(2100.0);
        assert!((35.0..65.0).contains(&midway));
        assert!(sample(1800.0) < midway);
        assert_eq!(sample(2100.0), midway);
        assert!(section_progress(0.0, 0.0, 0.0, 0.0).is_finite());
    }
}
