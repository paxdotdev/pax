use crate::{hero_section::follow_exit_clock, site_theme::ReducedMotion};
use pax_kit::*;
use std::cell::Cell;

// Measure against the space a reader actually sees, independent of the
// animated nav's current pose. Leave the same breathing room at both ends.
#[derive(Clone, Copy)]
pub(crate) struct ReadingArea {
    pub top: f64,
    pub bottom: f64,
}

impl ReadingArea {
    pub fn from_context(ctx: &NodeContext) -> Self {
        let (nav, bottom) = ctx
            .with_store(|nav: &mut crate::site_shell::LogoNavigation| {
                (nav.nav_bottom.get(), nav.safe_bottom.get())
            })
            .unwrap_or_default();
        Self::new(ctx.viewport.get().height, nav, bottom)
    }

    pub fn new(viewport: f64, nav: f64, safe_bottom: f64) -> Self {
        let available = (viewport - nav - safe_bottom).max(0.);
        let gap = (available * 0.04).min(32.);
        Self {
            top: nav + gap,
            bottom: nav + available - gap,
        }
    }

    pub fn height(self) -> f64 {
        self.bottom - self.top
    }

    // Measure the stationary frame, not the animated paper or hardware.
    // On short screens use the most that can fit as the full extent.
    pub fn fraction(self, top: f64, height: f64) -> Option<f64> {
        let available = self.height();
        if !top.is_finite()
            || !height.is_finite()
            || !available.is_finite()
            || height <= 0.
            || available <= 0.
        {
            return None;
        }
        let visible = (top + height).min(self.bottom) - top.max(self.top);
        Some((visible / height.min(available)).clamp(0., 1.))
    }
}

// 0 = below the viewport, 500 = reading, 1000 = above. Measure only
// the stationary parent; the children's painted scale must not feed back.
pub(crate) fn target(ctx: &NodeContext, event: Event<ViewportProximityChange>) -> f64 {
    let bounds = event.current.bounds;
    position(bounds.y0, bounds.height(), ReadingArea::from_context(ctx))
}

fn position(top: f64, height: f64, area: ReadingArea) -> f64 {
    if height <= 0. || area.height() <= 0. {
        return 0.;
    }
    // Reserve a reading interval even if the copy is taller than the screen.
    let travel = height.min(area.height() * 0.8);
    let entering = ((area.bottom - top) / travel).clamp(0., 1.);
    let leaving = (1. - (top + height - area.top) / travel).clamp(0., 1.);
    (entering + leaving) * 500.
}

// Ease departures at either edge. On approach the measured position sets
// the minimum visibility, even on the first sample after an idle interval.
pub(crate) fn bind(ctx: &NodeContext, target: &Property<f64>, playhead: &Property<f64>) {
    let reduced = ctx
        .with_store(|motion: &mut ReducedMotion| motion.0.clone())
        .unwrap_or_else(|_| LocalProperty::new(false));
    playhead.replace_with(follow(ctx.elapsed_millis.clone(), target.local(), reduced));
}

fn follow(
    clock: LocalProperty<u64>,
    target: LocalProperty<f64>,
    reduced: LocalProperty<bool>,
) -> LocalProperty<f64> {
    let last = Cell::new((0.0_f64, None::<u64>));
    LocalProperty::computed_with_optional_inputs_and_cutoff(
        &[target.untyped(), reduced.untyped()],
        [clock.untyped()],
        move |[tick]| {
            let (previous, at) = last.get();
            let requested = if reduced.get() { 500. } else { target.get() };
            let from = previous - 500.;
            let to = requested - 500.;
            // Only ease motion farther from the reading pose on the same side.
            // A jump across the reading interval or offscreen must settle too.
            if to.abs() <= from.abs() || from * to < 0. || to.abs() >= 500. {
                tick(false);
                last.set((requested, None));
                return requested;
            }
            tick(true);
            let now = clock.get();
            let elapsed = now.saturating_sub(at.unwrap_or(now)) as f64;
            let distance = follow_exit_clock(from.abs(), to.abs(), elapsed);
            let next = if from < 0. || to < 0. {
                500. - distance
            } else {
                500. + distance
            };
            let settled = (next - requested).abs() < 0.001;
            if settled {
                tick(false);
                last.set((requested, None));
                requested
            } else {
                last.set((next, Some(now)));
                next
            }
        },
        PartialEq::eq,
        "section copy fade",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reading_area_measures_both_edges_and_waits_for_valid_layout() {
        let area = ReadingArea {
            top: 80.,
            bottom: 680.,
        };
        for height in [240_f64, 400., 800.] {
            let extent = height.min(area.height());
            for from_top in [true, false] {
                let at = |fraction| {
                    let visible = fraction * extent;
                    let top = if from_top {
                        area.top + visible - height
                    } else {
                        area.bottom - visible
                    };
                    area.fraction(top, height).unwrap()
                };
                assert_eq!(at(-0.1), 0.);
                assert_eq!(at(0.50), 0.50);
                assert_eq!(at(0.70), 0.70);
                assert_eq!(at(1.), 1.);
            }
        }
        assert_eq!(area.fraction(80., 0.), None);
        assert_eq!(area.fraction(f64::NAN, 240.), None);
        assert_eq!(area.fraction(0., f64::INFINITY), None);
        assert_eq!(ReadingArea::new(0., 56., 0.).fraction(0., 240.), None);
    }

    #[test]
    fn copy_has_a_reading_interval_even_when_taller_than_the_screen() {
        for (height, viewport) in [(340., 800.), (680., 380.)] {
            let area = ReadingArea::new(viewport, 66., 12.);
            assert_eq!(position(viewport, height, area), 0.);
            assert_eq!(position(-height, height, area), 1000.);
            let center = (area.top + area.bottom - height) / 2.;
            for delta in [-24., 0., 24.] {
                assert_eq!(position(center + delta, height, area), 500.);
            }
            for distance in [20., 80., 160.] {
                let below = position(area.bottom - distance, height, area);
                let above = position(area.top + distance - height, height, area);
                assert!((below + above - 1000.).abs() < 1e-8);
            }
        }
    }

    #[test]
    fn coarse_steps_start_fresh_on_either_edge_and_reverse_without_a_queue() {
        for side in [-1., 1.] {
            let clock = LocalProperty::new(0);
            let target = LocalProperty::new(500.);
            let reduced = LocalProperty::new(true);
            let playhead = follow(clock.clone(), target.clone(), reduced.clone());
            assert_eq!(playhead.get(), 500.);
            reduced.set(false);
            assert_eq!(playhead.get(), 500.);
            clock.set(50_000);
            target.set(500. + side * 190.);
            assert_eq!(playhead.get(), 500. + side * 20.);
            clock.set(50_008);
            let midway = (playhead.get() - 500.) * side;
            assert!(20. < midway && midway < 190.);
            target.set(500. + side * 10.);
            assert_eq!(playhead.get(), target.get());
            clock.set(50_016);
            assert_eq!(playhead.get(), target.get());
            target.set(500. + side * 500.);
            assert_eq!(playhead.get(), target.get());
            clock.set(90_000);
            target.set(500.);
            assert_eq!(playhead.get(), 500.);
        }
    }

    #[test]
    fn approach_tracks_partial_and_full_visibility_without_waiting_for_a_tick() {
        let clock = LocalProperty::new(0);
        let target = LocalProperty::new(0.);
        let playhead = follow(clock.clone(), target.clone(), LocalProperty::new(false));
        for pose in [0., 120., 315., 500., 1000., 880., 685., 500.] {
            target.set(pose);
            assert_eq!(playhead.get(), pose);
        }
        clock.set(16);
        assert_eq!(playhead.get(), 500.);
    }

    #[test]
    fn skipped_reading_interval_and_reduced_motion_settle_immediately() {
        let clock = LocalProperty::new(0);
        let target = LocalProperty::new(400.);
        let reduced = LocalProperty::new(false);
        let playhead = follow(clock.clone(), target.clone(), reduced.clone());
        assert_eq!(playhead.get(), 400.);
        target.set(800.);
        assert_eq!(playhead.get(), 800.);
        target.set(950.);
        assert_eq!(playhead.get(), 820.);
        reduced.set(true);
        assert_eq!(playhead.get(), 500.);
        clock.set(16);
        target.set(0.);
        assert_eq!(playhead.get(), 500.);
        reduced.set(false);
        assert_eq!(playhead.get(), 0.);
    }
}
