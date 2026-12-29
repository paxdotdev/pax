use super::Pellet;
use super::{beat, mix, swim, Swim, NOSE, SWIMMING};
use std::f64::consts::{PI, TAU};

pub(super) const CRAB_READY: f64 = 5.;
const CRAB_HOME: f64 = 0.68;
// Screen-space reach at the peak of the claw's closing stroke.
const CLAW_HEIGHT: f64 = 0.88;
pub(super) const FLOOR: f64 = 0.90;

// Input and arrival times live on the same clock as the folds. Only taps
// edit the schedule, so a slow frame cannot delay later bites.
#[derive(Clone, Default, Debug)]
pub(crate) struct Feeding {
    races: Vec<Race>,
    next_id: u64,
}

impl pax_kit::Interpolatable for Feeding {}

// Floor coordinates are independent of the viewport. A stride is one
// recovery and one stance, signed so a crab can lead with either side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Walk {
    x: f64,
    depth: f64,
    pub(super) stride: f64,
    pub(super) yaw: f64,
    pub(super) drive: f64,
    pub(super) pinch: f64,
}

impl Walk {
    const HOME: Self = Self {
        x: CRAB_HOME,
        depth: 0.,
        stride: 0.,
        yaw: 0.,
        drive: 0.,
        pinch: 0.,
    };

    pub(super) fn project(self, w: f64, h: f64, radius: f64) -> (f64, f64, f64) {
        let scale = 1. - self.depth * 0.38;
        (
            w * (0.5 + (self.x - 0.5) * scale),
            h * (FLOOR - 0.122 * self.depth),
            radius * scale,
        )
    }

    fn distance(self, water: Water, x: f64, depth: f64) -> (f64, f64) {
        (
            (x - self.x) * water.w,
            (self.depth - depth) * water.h * 0.36,
        )
    }

    // Carry the planted foot back by the distance covered in the tank.
    // The derivative of the cubic ease drives toe lift, roll and claw swing.
    fn step(self, water: Water, to: (f64, f64), elapsed: f64, duration: f64) -> Self {
        let u = (elapsed / duration).clamp(0., 1.);
        let k = beat(u, 0., 1.);
        let (dx, dz) = self.distance(water, to.0, to.1);
        let distance = dx.hypot(dz);
        let side = dx.signum();
        let strides = distance / (1.32 * water.crab_radius()).max(1.);
        let speed = strides * 6. * u * (1. - u) / duration;
        let heading = (side * dz).atan2(dx.abs()).clamp(-1.16, 1.16);
        let turn = beat(u, 0., 0.24);
        Self {
            x: mix(self.x, to.0, k),
            depth: mix(self.depth, to.1, k),
            stride: self.stride + side * strides * k,
            yaw: mix(self.yaw, heading, turn) * (1. - beat(u, 0.77, 1.)),
            drive: mix(self.drive, side * (speed / 2.1).min(1.), beat(u, 0., 0.10)),
            pinch: 0.,
        }
    }

    fn wander(self, water: Water, elapsed: f64) -> Self {
        // Approach the near lane from either catch position. Opposite
        // sides of the circuit cancel the signed steps, so we can seek
        // directly to any lap, even after the tab has been asleep.
        let left = self.x >= 0.5;
        let lane = |x, z| (if left { x } else { 1. - x }, z);
        let a = lane(0.29, 0.12);
        let b = lane(0.44, 0.94);
        let c = lane(0.82, 0.86);
        let d = lane(0.67, 0.04);
        let approach = 1.6 + (self.x - a.0).abs() * 6.;
        let mut pose = self.step(water, a, elapsed, approach);
        if elapsed <= approach {
            return pose;
        }

        let mut t = (elapsed - approach) % 14.;
        for (point, duration) in [(b, 3.), (c, 4.), (d, 2.75), (a, 4.25)] {
            pose = pose.step(water, point, t, duration);
            if t <= duration {
                break;
            }
            t -= duration;
        }
        pose
    }
}

// IDs distinguish repeated taps at the same place in a single frame.
#[derive(Clone, Copy, Debug)]
struct Grain {
    id: u64,
    drop: (f64, f64),
    dropped: f64,
}

#[derive(Clone, Copy, Debug)]
struct Dash {
    food: Grain,
    start: f64,
    end: f64,
    from: Swim,
    effort: f64,
    arrival: f64,
}

#[derive(Clone, Copy, Debug)]
struct Scuttle {
    food: Grain,
    start: f64,
    from: Walk,
    to: (f64, f64),
    arrival: f64,
    bite: f64,
}

#[derive(Clone, Copy, Debug)]
enum Crab {
    Patrol { from: Walk, resume: f64 },
    Chase(Scuttle),
}

// A race ends with exactly one pellet gone. When the targets differ,
// the other motion continues across that boundary with its original clock.
#[derive(Clone, Copy, Debug)]
struct Race {
    fish: Dash,
    crab: Crab,
    caught: Grain,
    end: f64,
    by_crab: bool,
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

    fn sink_speed(self) -> f64 {
        (self.h * 0.061).clamp(30., 52.)
    }

    pub(super) fn crab_radius(self) -> f64 {
        (self.w * 0.05).clamp(22., 44.).min(self.h * 0.062)
    }

    fn idle(self, t: f64) -> Swim {
        swim(t, self.w, self.h, self.top)
    }
}

fn turn(from: f64, to: f64) -> f64 {
    (to - from + PI).rem_euclid(TAU) - PI
}

impl Grain {
    fn on_lip(self, water: Water) -> bool {
        water.over_letter(self.drop.0 * water.w) && self.drop.1 * water.h < water.top
    }

    fn target(&self, water: Water, t: f64) -> (f64, f64) {
        let x = (self.drop.0 * water.w).clamp(9., water.w - 9.);
        let y = self.drop.1 * water.h;
        let floor = if self.on_lip(water) {
            water.top - 10.
        } else if self.dropped >= CRAB_READY {
            water.h * FLOOR
        } else {
            water.h - 10.
        };
        let fall = (t - self.dropped).max(0.) * water.sink_speed();
        (x, (y + fall).clamp(9., floor.max(9.)))
    }

    fn nearest(
        food: &[Self],
        water: Water,
        t: f64,
        from: (f64, f64),
        floor_only: bool,
    ) -> Option<Self> {
        food.iter()
            .copied()
            .filter_map(|grain| {
                let (x, y) = grain.target(water, t);
                if floor_only && grain.on_lip(water) {
                    return None;
                }
                let distance = (x - from.0).powi(2) + (y - from.1).powi(2);
                Some((distance, grain))
            })
            .min_by(|(a, x), (b, y)| a.total_cmp(b).then(x.id.cmp(&y.id)))
            .map(|(_, grain)| grain)
    }
}

impl Crab {
    const HOME: Self = Self::Patrol {
        from: Walk::HOME,
        resume: CRAB_READY,
    };

    fn walk(self, water: Water, t: f64) -> Walk {
        match self {
            Self::Patrol { from, resume } if t <= resume => from,
            Self::Patrol { from, resume } => from.wander(water, t - resume),
            Self::Chase(run) => run.walk(water, t),
        }
    }

    fn seek(self, water: Water, t: f64, food: &[Grain]) -> Self {
        if t < CRAB_READY || matches!(self, Self::Chase(_)) {
            return self;
        }
        let from = self.walk(water, t);
        let (x, y, _) = from.project(water.w, water.h, water.crab_radius());
        let Some(grain) = Grain::nearest(food, water, t, (x, y), true) else {
            return self;
        };
        Self::Chase(Scuttle::new(water, t, from, grain))
    }
}

impl Scuttle {
    // Aim the nearer claw at the pellet and wait for it to sink within reach.
    fn new(water: Water, start: f64, from: Walk, food: Grain) -> Self {
        let (x, y) = food.target(water, start);
        let r = water.crab_radius();
        let inset = (1.90 * r).min(water.w * 0.5);
        let (cx, _, _) = from.project(water.w, water.h, r);
        let to = (x - (x - cx).signum() * 1.37 * r).clamp(inset, water.w - inset);
        let (dx, dz) = from.distance(water, to / water.w, 0.);
        let speed = (water.w * 0.90).clamp(360., 1050.);
        let arrival = start + 0.15 + dx.hypot(dz) / speed;
        let reach = water.h * FLOOR - 1.1 * r;
        let sink = start + (reach - y).max(0.) / water.sink_speed();
        Self {
            food,
            start,
            from,
            to: (to / water.w, 0.),
            arrival,
            bite: arrival.max(sink) + 0.055,
        }
    }

    fn walk(self, water: Water, t: f64) -> Walk {
        let mut pose = self
            .from
            .step(water, self.to, t - self.start, self.arrival - self.start);
        pose.pinch = beat(t, self.bite - 0.18, self.bite - 0.065)
            * (1. - beat(t, self.bite - 0.065, self.bite));
        pose
    }
}

impl Dash {
    fn new(water: Water, start: f64, from: Swim, food: Grain) -> Self {
        let (tx, ty) = food.target(water, start);
        let (mx, my) = from.mouth();
        let lengths = (tx - mx).hypot(ty - my) / (from.scale * 0.65);
        // Duration grows sublinearly so long trips need more acceleration.
        let arrival = start + (0.27 + 0.25 * lengths.sqrt()).min(0.94);
        Self {
            food,
            start,
            from,
            arrival,
            end: arrival,
            effort: (lengths / 3.).clamp(0., 1.).sqrt(),
        }
    }

    fn chase(&self, water: Water, t: f64) -> Swim {
        let a = self.from;
        let (x, y) = self.food.target(water, self.end);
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
        // If the crab wins, ease out short of the claw. This same pose
        // starts the next chase, even when a frame spans several catches.
        let reach = if self.end < self.arrival {
            reach * ((self.end - self.start) / (self.arrival - self.start)).min(0.85)
        } else {
            reach
        };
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

    fn return_to_lap(&self, water: Water, end: f64, t: f64) -> Swim {
        let a = self.chase(water, end);
        let elapsed = t - end;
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

impl Race {
    fn new(mut fish: Dash, mut crab: Crab) -> Self {
        let mut caught = fish.food;
        let mut end = fish.arrival;
        let mut by_crab = false;
        if let Crab::Chase(run) = &mut crab {
            if run.bite < end {
                caught = run.food;
                end = run.bite;
                by_crab = true;
            }
            // For a shared start we can ease the loser to a stop. Joining
            // an ongoing chase must never change the motion already seen.
            if fish.food.id == run.food.id && fish.start == run.start {
                if by_crab {
                    fish.end = end;
                } else if end < run.arrival {
                    let k = beat(end, run.start, run.arrival);
                    run.to = (mix(run.from.x, run.to.0, k), run.from.depth * (1. - k));
                    run.arrival = end;
                }
            }
        }
        Self {
            fish,
            crab,
            caught,
            end,
            by_crab,
        }
    }

    fn next_crab(self, water: Water) -> Crab {
        if let Crab::Chase(run) = self.crab {
            if run.food.id == self.caught.id {
                let mut from = run.walk(water, self.end);
                from.drive = 0.;
                from.pinch = 0.;
                return Crab::Patrol {
                    from,
                    resume: self.end + 0.26,
                };
            }
        }
        self.crab
    }

    fn pellet(self, water: Water, t: f64) -> Pellet {
        let (x, mut y) = self.caught.target(water, t);
        if self.by_crab {
            let claw = water.h * FLOOR - CLAW_HEIGHT * water.crab_radius();
            y = mix(y, claw, beat(t, self.end - 0.14, self.end - 0.065));
        }
        Pellet {
            x,
            y,
            ripple: beat(t - self.caught.dropped, 0., 0.35),
            size: 1. - beat(t, self.end - 0.065, self.end),
        }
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
        // Only a tap replans the future. Preserve both committed targets and
        // keep the sinking clocks of the other pellets, even across a resize.
        let pending = self.pending(t);
        let mut food: Vec<_> = pending.iter().map(|race| race.caught).collect();
        let mut dash = pending.first().map(|race| race.fish);
        let mut crab = self.crab_at(water, t);
        let mut from = self.fish_at(water, t);
        food.push(Grain {
            id: self.next_id,
            drop,
            dropped: t,
        });
        self.next_id += 1;
        self.races.clear();
        let mut start = t;
        while !food.is_empty() {
            let fish = dash.unwrap_or_else(|| {
                let grain = Grain::nearest(&food, water, start, from.mouth(), false).unwrap();
                Dash::new(water, start, from, grain)
            });
            let race = Race::new(fish, crab.seek(water, start, &food));
            food.retain(|grain| grain.id != race.caught.id);
            start = race.end;
            if fish.food.id == race.caught.id {
                from = race.fish.chase(water, start);
                dash = None;
            } else {
                dash = Some(race.fish);
            }
            crab = race.next_crab(water);
            self.races.push(race);
        }
    }

    fn pending(&self, t: f64) -> &[Race] {
        &self.races[self.races.partition_point(|race| race.end <= t)..]
    }

    fn crab_at(&self, water: Water, t: f64) -> Crab {
        match self.pending(t).first() {
            Some(race) => race.crab,
            None => self
                .races
                .last()
                .map_or(Crab::HOME, |last| last.next_crab(water)),
        }
    }

    pub(super) fn crab(&self, water: Water, t: f64) -> Walk {
        self.crab_at(water, t).walk(water, t)
    }

    fn fish_at(&self, water: Water, t: f64) -> Swim {
        match self.pending(t).first() {
            Some(race) => race.fish.chase(water, t),
            None => match self.races.last() {
                Some(last) => last.fish.return_to_lap(water, last.end, t),
                None => water.idle(t),
            },
        }
    }

    pub(super) fn sample(&self, water: Water, t: f64) -> (Swim, Vec<Pellet>) {
        if t < 0. || water.w < 18. || water.h < 18. {
            return (water.idle(t), vec![]);
        }
        let food = self
            .pending(t)
            .iter()
            .map(|race| race.pellet(water, t))
            .collect();
        (self.fish_at(water, t), food)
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
        assert!(food.races.is_empty());
        food.add(SWIMMING, water(), (0.5, 0.28));
        let dash = food.races[0];
        assert!(dash.caught.target(water(), 2.).1 < water().top);
        food.add(SWIMMING, water(), (0.5, 0.72));
        assert!(food.races[1].caught.target(water(), 2.).1 > water().bottom);
    }

    #[test]
    fn fish_finishes_its_chase_then_takes_the_nearest_sinking_pellet() {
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
        assert_eq!(
            food.races
                .iter()
                .map(|race| race.caught.id)
                .collect::<Vec<_>>(),
            [0, 2, 1]
        );
        // Skip straight to each catch, with no intermediate render ticks.
        for (i, dash) in food.races.iter().enumerate() {
            let (pose, remaining) = food.sample(w, dash.end);
            let (x, y) = dash.caught.target(w, dash.end);
            let (mx, my) = pose.mouth();
            assert!((mx - x).hypot(my - y) < 1e-8);
            assert_eq!(remaining.len(), 2 - i);
            assert_eq!(food.sample(w, dash.end - 0.001).1.len(), 3 - i);
        }
        let after = food.races.last().unwrap().end + 0.45;
        let returning = food.sample(w, after).0;
        food.add(SWIMMING + after, w, (0.18, 0.25));
        assert_eq!(food.races.len(), 1);
        let resumed = food.sample(w, after).0;
        assert!((returning.x - resumed.x).hypot(returning.y - resumed.y) < 1e-8);
    }

    #[test]
    fn patrol_steps_follow_floor_travel_and_loop_without_a_jump() {
        for w in [water(), Water::new((390., 736.), 350., 226.)] {
            let food = Feeding::default();
            let pose = |t| food.crab(w, t);
            assert_eq!(pose(CRAB_READY), Walk::HOME);
            let near = CRAB_READY + 1.6 + (CRAB_HOME - 0.29).abs() * 6.;
            let a = pose(near);
            let b = pose(near + 3.);
            let (_, y, r) = a.project(w.w, w.h, w.crab_radius());
            let (_, far_y, far_r) = b.project(w.w, w.h, w.crab_radius());
            assert!(far_y < y - w.h * 0.09 && far_r < r * 0.72);
            assert!(a.drive.abs() < 1e-8 && b.drive.abs() < 1e-8);
            let moving = pose(near + 1.5);
            assert!(moving.drive > 0. && moving.yaw < -0.4);
            let (dx, dz) = a.distance(w, b.x, b.depth);
            assert!(((b.stride - a.stride) * 1.32 * w.crab_radius() - dx.hypot(dz)).abs() < 1e-7);
            let later = pose(near + 14. - 1e-6);
            assert!((later.x - a.x).hypot(later.depth - a.depth) < 1e-6);
            assert!((later.stride - a.stride).abs() < 1e-6);
        }
    }

    #[test]
    fn feeding_interrupts_a_turn_and_resumes_from_the_last_footfall() {
        let w = water();
        let mut food = Feeding::default();
        let mut time = CRAB_READY + 5.4;
        for x in [0.55, 0.91, 0.38] {
            let before = food.crab(w, time);
            food.add(SWIMMING + time, w, (x, FLOOR));
            let dash = food.races[0];
            let at = food.crab(w, dash.fish.start);
            assert!((before.x - at.x).hypot(before.depth - at.depth) < 1e-8);
            assert!((before.stride - at.stride).abs() + (before.yaw - at.yaw).abs() < 1e-8);
            let stop = food.crab(w, dash.end);
            assert_eq!(stop.drive, 0.);
            assert_eq!(stop, food.crab(w, dash.end + 0.2));
            time = dash.end + 1.3;
            assert_ne!(food.crab(w, time).stride, stop.stride);
        }
    }

    #[test]
    fn claws_need_a_live_crab_and_a_pellet_within_reach() {
        for w in [water(), Water::new((390., 736.), 350., 226.)] {
            let race = |t, y| {
                let mut food = Feeding::default();
                food.add(SWIMMING + t, w, (CRAB_HOME + 0.06, y));
                food.races[0]
            };
            let early = race(CRAB_READY - 1., FLOOR);
            assert!(!early.by_crab);
            assert_eq!(early.crab.walk(w, early.end), Walk::HOME);
            let high = race(CRAB_READY + 1., 0.12);
            assert!(!high.by_crab);
            let low = race(CRAB_READY + 1., FLOOR);
            assert!(low.by_crab);
            let (x, y) = low.caught.target(w, low.end);
            assert!((x - low.crab.walk(w, low.end).x * w.w).abs() <= 1.75 * w.crab_radius());
            assert_eq!(y, w.h * FLOOR);
        }
    }

    #[test]
    fn a_shared_target_is_consumed_once_then_both_retarget_without_a_jump() {
        let w = water();
        let mut food = Feeding::default();
        let t = CRAB_READY + 1.;
        food.add(SWIMMING + t, w, (0.74, FLOOR));
        food.add(SWIMMING + t, w, (0.03, 0.15));
        let [first, second] = food.races[..] else {
            unreachable!()
        };
        assert!(first.by_crab);
        assert!(!second.by_crab);
        assert_eq!(second.fish.start, first.end);
        assert_eq!(
            second.crab.walk(w, first.end),
            first.crab.walk(w, first.end)
        );
        assert_eq!(
            second.fish.from.mouth(),
            first.fish.chase(w, first.end).mouth()
        );
        let catch = first.end - 0.065;
        let pinch = food.crab(w, catch).pinch;
        let pellet = &food.sample(w, catch).1[0];
        assert!(pinch > 0.99);
        assert!((pellet.y - (w.h * FLOOR - 0.88 * w.crab_radius())).abs() < 1e-6);
        assert_eq!(food.sample(w, first.end).1.len(), 1);
        let (fish, pellets) = food.sample(w, second.end);
        assert!(pellets.is_empty());
        let (mx, my) = fish.mouth();
        let (x, y) = second.caught.target(w, second.end);
        assert!((mx - x).hypot(my - y) < 1e-8);
        assert!(food.crab(w, second.end).x * w.w >= 1.75 * w.crab_radius());
    }

    #[test]
    fn different_targets_can_be_chased_in_parallel_without_restarting_the_longer_trip() {
        let w = water();
        let at = SWIMMING + CRAB_READY + 1.;
        let mut food = Feeding::default();
        food.add(at, w, (0.74, FLOOR));
        food.add(at + 0.02, w, (0.60, FLOOR));
        food.add(at + 0.04, w, (0.80, 0.42));
        let [first, second, third] = food.races[..] else {
            unreachable!()
        };
        assert!(first.by_crab);
        assert_eq!(first.caught.id, 0);
        let Crab::Chase(run) = second.crab else {
            panic!("the crab should run for the low drop")
        };
        assert_eq!(run.food.id, 1);
        assert_eq!(second.fish.food.id, 2);
        assert_eq!(second.fish.start, first.end);
        assert_eq!(run.start, first.end);
        assert!(second.by_crab);
        assert_eq!(third.fish.start, first.end);
        assert_eq!(third.end, second.fish.arrival);
        assert_eq!(
            second.fish.chase(w, second.end).mouth(),
            food.sample(w, second.end).0.mouth()
        );

        // A late tap while the two animals are separated changes neither route.
        let during = (first.end + second.end) * 0.5;
        let fish = food.sample(w, during).0;
        let crab = food.crab(w, during);
        food.add(SWIMMING + during, w, (0.74, 0.82));
        assert_eq!(fish.mouth(), food.sample(w, during).0.mouth());
        assert_eq!(crab, food.crab(w, during));
        assert_eq!(food.races[0].end, second.end);
        assert_eq!(food.races[0].fish.food.id, 2);
        assert!(food.sample(w, during + 10.).1.is_empty());
    }

    #[test]
    fn identical_taps_have_distinct_bites_and_the_card_lip_is_out_of_reach() {
        let mut food = Feeding::default();
        let w = water();
        for _ in 0..3 {
            food.add(SWIMMING + CRAB_READY, w, (0.5, 0.24));
        }
        assert_eq!(food.races.len(), 3);
        for (i, race) in food.races.iter().enumerate() {
            assert_eq!(race.caught.id, i as u64);
            assert!(matches!(race.crab, Crab::Patrol { .. }));
            assert_eq!(food.sample(w, race.end).1.len(), 2 - i);
        }
    }

    #[test]
    fn a_long_dash_beats_faster_and_harder_than_a_nibble() {
        let w = water();
        // The fish begins behind the card. Wait until its mouth is in open water.
        let t = 1.5;
        let (x, y) = w.idle(t).mouth();
        let dash = |tx| {
            let mut food = Feeding::default();
            food.add(SWIMMING + t, w, (tx / w.w, y / w.h));
            food.races[0].fish
        };
        let near = dash(x + 25.);
        let far = dash(70.);
        let half = |d: Dash| (d.end - d.start) * 0.5;
        let peak = |d: Dash| d.chase(w, d.start + half(d));
        let rate = |d: Dash| (peak(d).stroke - d.from.stroke) / half(d);
        assert!(near.end < far.end && far.end - far.start < 1.);
        assert!(peak(far).effort > 3. * peak(near).effort);
        assert!(rate(far) > 2. * rate(near));
        assert!(far.chase(w, far.end).yaw.cos() < 0.);
        assert!(near.chase(w, near.end).yaw.cos() > 0.);
    }
}
