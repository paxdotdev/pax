use super::Pellet;
use super::{beat, mix, swim, Swim, NOSE, SWIMMING};
use std::f64::consts::{PI, TAU};

// Input and arrival times live on the same clock as the folds. Only taps
// edit the schedule, so a slow frame cannot delay later bites.
#[derive(Clone, Default, Debug)]
pub(crate) struct Feeding {
    dashes: Vec<Dash>,
}

impl pax_kit::Interpolatable for Feeding {}

#[derive(Clone, Copy, Debug)]
struct Dash {
    drop: (f64, f64),
    dropped: f64,
    start: f64,
    end: f64,
    from: Swim,
    effort: f64,
}

// The letter sits in front of the water. A pellet dropped above it
// settles at the lip instead of disappearing behind the copy.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Water {
    w: f64,
    h: f64,
    top: f64,
    bottom: f64,
    half: f64,
}

impl Water {
    pub(crate) fn new((w, h): (f64, f64), panel: f64, card: f64) -> Self {
        Self {
            w,
            h,
            top: (h - card) / 2.,
            bottom: (h + card) / 2.,
            half: panel * 0.455,
        }
    }

    pub(super) fn card_y(self) -> f64 {
        (self.top + self.bottom) / 2.
    }

    fn over_letter(self, x: f64) -> bool {
        (x - self.w * 0.5).abs() < self.half
    }

    fn idle(self, t: f64) -> Swim {
        swim(t, self.w, self.h, self.top)
    }
}

fn turn(from: f64, to: f64) -> f64 {
    (to - from + PI).rem_euclid(TAU) - PI
}

impl Dash {
    fn target(&self, water: Water, t: f64) -> (f64, f64) {
        let x = (self.drop.0 * water.w).clamp(9., water.w - 9.);
        let y = self.drop.1 * water.h;
        let floor = if water.over_letter(x) && y < water.top {
            water.top - 10.
        } else {
            water.h - 10.
        };
        let fall = (t - self.dropped).max(0.) * (water.h * 0.061).clamp(30., 52.);
        (x, (y + fall).clamp(9., floor.max(9.)))
    }

    fn chase(&self, water: Water, t: f64) -> Swim {
        let a = self.from;
        let (x, y) = self.target(water, self.end);
        let dx = x - a.x;
        let dy = y - a.y;
        let side = if dx.abs() < a.scale * 0.055 {
            a.yaw.cos().signum()
        } else {
            dx.signum()
        };
        let facing = if side < 0. { PI } else { 0. };
        let pitch = side * dy.atan2(dx.abs()).clamp(-1.19, 1.19);
        let u = ((t - self.start) / (self.end - self.start)).clamp(0., 1.);
        let reach = beat(u, 0., 1.);
        let steer = beat(u, 0., 0.55);
        let effort = self.effort * beat(u, 0., 0.25) * (1. - beat(u, 0.53, 1.));
        // Integrate the faster tail beats. Keep the phase continuous at
        // both ends and let the head counter the visible tail sweep.
        let stroke = a.stroke
            + TAU * (1.17 * (t - self.start) + 2.9 * self.effort * (self.end - self.start) * reach);
        let yaw = a.yaw + turn(a.yaw, facing) * steer + 0.29 * effort * stroke.sin();
        let bank = mix(a.bank, pitch, steer) + 0.085 * effort * stroke.cos();
        // Intercept with the projected nose, not the centre of the sheet.
        let radius = NOSE * a.scale * side;
        let mut pose = Swim {
            x: mix(a.x, x - radius * pitch.cos(), reach),
            y: mix(a.y, y - radius * pitch.sin(), reach),
            yaw,
            bank,
            stroke,
            effort,
            ..a
        };
        pose.floor = mix(
            a.floor,
            (pose.y + a.scale * 0.58)
                .max(water.h * 0.86)
                .min(water.h * 0.98),
            reach,
        );
        pose.shadow(water.h, 1. - 0.25 * yaw.sin().powi(2));
        pose
    }

    fn return_to_lap(&self, water: Water, t: f64) -> Swim {
        let a = self.chase(water, self.end);
        let elapsed = t - self.end;
        // Rejoin on the same side, travelling in the direction of the bite.
        let span = (0.49 * water.w - 0.47 * a.scale).max(1.);
        let phase = ((a.x - 0.5 * water.w) / span).clamp(-1., 1.).asin();
        let phase = if a.yaw.cos() < 0. { PI - phase } else { phase };
        let lap = (phase.rem_euclid(TAU) / TAU + 1.) * 12. + 0.48;
        let mut b = water.idle(lap + elapsed);
        let k = beat(elapsed, 0.06, 1.45);
        if k < 1. {
            let cruise_stroke = a.stroke + TAU * 1.17 * elapsed;
            b.stroke = mix(
                cruise_stroke,
                b.stroke + TAU * ((a.stroke - water.idle(lap).stroke) / TAU).round(),
                k,
            );
            b.x = mix(a.x, b.x, k);
            b.y = mix(a.y, b.y, k);
            b.scale = mix(a.scale, b.scale, k);
            b.yaw = a.yaw + turn(a.yaw, b.yaw) * k;
            b.bank = mix(a.bank, b.bank, k);
            b.floor = mix(a.floor, b.floor, k);
            b.diameter = mix(a.diameter, b.diameter, k);
            b.opacity = mix(a.opacity, b.opacity, k);
        }
        b
    }
}

impl Feeding {
    pub(crate) fn add(&mut self, seconds: f64, water: Water, drop: (f64, f64)) {
        let t = seconds - SWIMMING;
        let x = drop.0 * water.w;
        let y = drop.1 * water.h;
        if t < 0.
            || !(0. ..=1.).contains(&drop.0)
            || !(0. ..=1.).contains(&drop.1)
            || water.w < 18.
            || water.h < 18.
            || (water.over_letter(x) && (water.top..=water.bottom).contains(&y))
        {
            return;
        }
        let (start, from) = match self.dashes.last() {
            Some(last) if last.end > t => (last.end, last.chase(water, last.end)),
            Some(last) => (t, last.return_to_lap(water, t)),
            None => (t, water.idle(t)),
        };
        self.dashes.retain(|dash| dash.end > t);
        let mut dash = Dash {
            drop,
            dropped: t,
            start,
            end: start,
            from,
            effort: 0.,
        };
        let (tx, ty) = dash.target(water, start);
        let (mx, my) = from.mouth();
        let lengths = (tx - mx).hypot(ty - my) / (from.scale * 0.65);
        // Duration grows sublinearly: a distant pellet needs a much
        // stronger acceleration than a short nibble.
        dash.end += (0.27 + 0.25 * lengths.sqrt()).min(0.94);
        dash.effort = (lengths / 3.).clamp(0., 1.).sqrt();
        self.dashes.push(dash);
    }

    pub(super) fn sample(&self, water: Water, t: f64) -> (Swim, Vec<Pellet>) {
        if t < 0. || water.w < 18. || water.h < 18. {
            return (water.idle(t), vec![]);
        }
        let next = self.dashes.partition_point(|dash| dash.end <= t);
        let pending = &self.dashes[next..];
        let pose = match pending.first() {
            Some(dash) => dash.chase(water, t),
            None => match self.dashes.last() {
                Some(last) => last.return_to_lap(water, t),
                None => water.idle(t),
            },
        };
        let food = pending
            .iter()
            .map(|dash| {
                let (x, y) = dash.target(water, t);
                Pellet {
                    x,
                    y,
                    ripple: beat(t - dash.dropped, 0., 0.35),
                    size: 1. - beat(t, dash.end - 0.065, dash.end),
                }
            })
            .collect();
        (pose, food)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn water() -> Water {
        Water::new((1280., 732.), 549., 284.)
    }

    #[test]
    fn drops_wait_for_swimming_and_leave_the_card_alone() {
        let mut food = Feeding::default();
        food.add(SWIMMING - 0.01, water(), (0.1, 0.25));
        food.add(SWIMMING, water(), (0.5, 0.32));
        food.add(SWIMMING, water(), (0.5, 0.68));
        assert!(food.dashes.is_empty());
        food.add(SWIMMING, water(), (0.5, 0.28));
        let dash = food.dashes[0];
        assert!(dash.target(water(), 2.).1 < water().top);
        food.add(SWIMMING, water(), (0.5, 0.72));
        assert!(food.dashes[1].target(water(), 2.).1 > water().bottom);
    }

    #[test]
    fn pellets_sink_together_but_only_the_first_one_is_chased() {
        let w = water();
        let mut food = Feeding::default();
        food.add(SWIMMING, w, (0.1, 0.33));
        let single = food.sample(w, 0.31).0;
        food.add(SWIMMING + 0.1, w, (0.92, 0.2));
        food.add(SWIMMING + 0.2, w, (0.49, 0.18));
        let (pose, pellets) = food.sample(w, 0.31);
        assert_eq!(single.mouth(), pose.mouth());
        assert_eq!(pellets.len(), 3);
        for (a, b) in pellets.iter().zip(food.sample(w, 0.41).1) {
            assert!(b.y > a.y && b.x == a.x);
        }
        // Skip straight to each catch, with no intermediate render ticks.
        for (i, dash) in food.dashes.iter().enumerate() {
            let (pose, remaining) = food.sample(w, dash.end);
            let (x, y) = dash.target(w, dash.end);
            let (mx, my) = pose.mouth();
            assert!((mx - x).hypot(my - y) < 1e-8);
            assert_eq!(remaining.len(), 2 - i);
            assert_eq!(food.sample(w, dash.end - 0.001).1.len(), 3 - i);
        }
        let after = food.dashes.last().unwrap().end + 0.45;
        let returning = food.sample(w, after).0;
        food.add(SWIMMING + after, w, (0.18, 0.25));
        assert_eq!(food.dashes.len(), 1);
        let resumed = food.sample(w, after).0;
        assert!((returning.x - resumed.x).hypot(returning.y - resumed.y) < 1e-8);
    }

    #[test]
    fn a_long_dash_beats_faster_and_harder_than_a_nibble() {
        let w = water();
        let (x, y) = w.idle(0.).mouth();
        let dash = |tx| {
            let mut food = Feeding::default();
            food.add(SWIMMING, w, (tx / w.w, y / w.h));
            food.dashes[0]
        };
        let near = dash(x + 25.);
        let far = dash(70.);
        let peak = |d: Dash| d.chase(w, d.end * 0.5);
        let rate = |d: Dash| (peak(d).stroke - d.from.stroke) / (0.5 * d.end);
        assert!(near.end < far.end && far.end < 1.);
        assert!(peak(far).effort > 3. * peak(near).effort);
        assert!(rate(far) > 2. * rate(near));
        assert!(far.chase(w, far.end).yaw.cos() < 0.);
        assert!(near.chase(w, near.end).yaw.cos() > 0.);
    }
}
