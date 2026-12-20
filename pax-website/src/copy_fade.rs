use crate::{hero_section::follow_exit_clock, site_theme::ReducedMotion};
use pax_kit::*;
use std::cell::Cell;

// 0 = below the viewport, 500 = reading, 1000 = above. Measure only
// the stationary parent; the children's painted scale must not feed back.
pub(crate) fn target(ctx: &NodeContext, event: Event<ViewportProximityChange>) -> f64 {
    let bounds = event.current.bounds;
    position(bounds.y0, bounds.height(), ctx.viewport.get().height)
}

fn position(top: f64, height: f64, viewport: f64) -> f64 {
    if height <= 0. || viewport <= 0. {
        return 0.;
    }
    // End the exit beneath the floating navigation. On short screens reserve
    // a reading interval even if the copy is taller than the viewport.
    let header = (viewport * 0.2).min(96.);
    let travel = height.min((viewport - header) * 0.8);
    let entering = ((viewport - top) / travel).clamp(0., 1.);
    let leaving = (1. - (top + height - header) / travel).clamp(0., 1.);
    (entering + leaving) * 500.
}

// Track departure directly. Only ease the return, just like the hero, and
// stop listening to frame time as soon as the copy has caught up.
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
            let returning = (previous < 500. && previous < requested && requested <= 500.)
                || (previous > 500. && previous > requested && requested >= 500.);
            if !returning || reduced.get() {
                tick(false);
                last.set((requested, None));
                return requested;
            }
            tick(true);
            let now = clock.get();
            let elapsed = now.saturating_sub(at.unwrap_or(now)) as f64;
            let distance = follow_exit_clock(
                (previous - 500.).abs(),
                (requested - 500.).abs(),
                elapsed,
            );
            let next = 500. + (previous - 500.).signum() * distance;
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
    fn copy_has_a_reading_interval_even_when_taller_than_the_screen() {
        for (height, viewport) in [(340., 800.), (680., 380.)] {
            assert_eq!(position(viewport, height, viewport), 0.);
            assert_eq!(position(-height, height, viewport), 1000.);
            let center = (viewport - height + (viewport * 0.2_f64).min(96.)) / 2.;
            for delta in [-24., 0., 24.] {
                assert_eq!(position(center + delta, height, viewport), 500.);
            }
        }
    }

    #[test]
    fn both_edges_follow_the_hero_and_reduced_motion_bypasses_the_lift() {
        let clock = LocalProperty::new(0);
        let target = LocalProperty::new(0.);
        let reduced = LocalProperty::new(false);
        let playhead = follow(clock.clone(), target.clone(), reduced.clone());
        assert_eq!(playhead.get(), 0.);
        target.set(500.);
        assert_eq!(playhead.get(), 0.);
        clock.set(16);
        assert_eq!(playhead.get(), 20.);
        target.set(5.);
        assert_eq!(playhead.get(), 5.);
        target.set(1000.);
        assert_eq!(playhead.get(), 1000.);
        target.set(500.);
        assert_eq!(playhead.get(), 1000.);
        clock.set(32);
        assert_eq!(playhead.get(), 980.);
        reduced.set(true);
        target.set(0.);
        assert_eq!(playhead.get(), 500.);
        reduced.set(false);
        assert_eq!(playhead.get(), 0.);
    }
}
