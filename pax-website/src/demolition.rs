use increment_cube::{
    motion::{down, facing, History, Roll, INVITATION},
    CubeFace, IncrementCube, InvitationTag, Room,
};
use pax_kit::*;

pub fn folded_width(width: f64) -> f64 {
    (width * 0.09).clamp(28., 68.)
}

// The blind is a prop, not an interactive counter. Match the example's
// current number and idle phase so the swap at the end is invisible.
#[pax]
#[file("demolition.pax")]
pub struct Demolition {
    pub count: Property<u64>,
    pub dark_mode: Property<bool>,
    pub sheet_color: Property<Color>,
    pub entrance: Property<f64>,
    pub from_top: Property<bool>,
    pub pose: Property<RodPose>,
    pub faces: Property<Vec<CubeFace>>,
    pub count_font_size: Property<f64>,
    pub stage_scale: Property<f64>,
    pub lift: Property<f64>,
    pub phase: Property<f64>,
}

impl Demolition {
    pub fn mount(&mut self, ctx: &NodeContext) {
        let count = self.count.get();
        self.faces.set(History::new(count).faces(count));
        self.count_font_size
            .set((270. / count.to_string().len() as f64).min(106.));
        let bounds = ctx.bounds_self.clone();
        let deps = [bounds.untyped()];
        self.stage_scale.replace_with(LocalProperty::computed(
            move || IncrementCube::scale_to_fit(bounds.get()),
            &deps,
        ));
        let remaining = self.entrance.local();
        let top = self.from_top.local();
        let phase = self.phase.local();
        let bounds = ctx.bounds_self.clone();
        let deps = [
            remaining.untyped(),
            top.untyped(),
            phase.untyped(),
            bounds.untyped(),
        ];
        self.pose.replace_with(LocalProperty::computed_with_cutoff(
            move || {
                let t = 1. - remaining.get();
                let angles = if count == 0 {
                    Roll::invitation(phase.get(), RodPose::hover(t)).sample(0.)
                } else {
                    [0.; 3]
                };
                let size = bounds.get();
                RodPose::sample(
                    t,
                    angles,
                    size,
                    IncrementCube::scale_to_fit(size),
                    top.get(),
                )
            },
            &deps,
            PartialEq::eq,
        ));
    }

    pub fn tick(&mut self, ctx: &NodeContext) {
        if self.entrance.get() < 1. - 0.835 {
            let phase = std::f64::consts::TAU * ctx.elapsed_time_millis() as f64 / 4000.;
            self.phase.set_if_neq(phase);
            self.lift.set_if_neq(phase.sin());
        }
    }
}

#[pax]
#[derive(PartialEq)]
pub struct RodPose {
    pub pitch: f64,
    pub yaw: f64,
    pub bank: f64,
    pub front_ink: f64,
    pub flank_ink: f64,
    pub visible: Vec<f64>,
    pub outline: Vec<PathElement>,
    pub flank_outline: Vec<PathElement>,
    pub width: f64,
    pub height: f64,
    pub depth: f64,
    pub reveal: f64,
    pub x: f64,
    pub y: f64,
    pub hover: f64,
    pub contact: f64,
    pub shadow: f64,
    pub swing: f64,
    pub tag_pitch: f64,
}

// The projected half-edges sum to the height of the lowest corner.
fn foot([x, y, z]: [f64; 3], width: f64, height: f64, depth: f64) -> f64 {
    0.5 * (width * x.abs() + height * y.abs() + depth * z.abs())
}

const REAR_INSET: f64 = 0.09;

// Measure length from the planted end: bottom on desktop, left on mobile.
fn barrel_outline(coil: f64, wave: f64, from_top: bool, flank: bool) -> Vec<pax_kit::PathElement> {
    use pax_kit::{PathElement::*, Size};
    let xy = |x: f64, y: f64| {
        let p = |v: f64| Size::Percent(v.into());
        if from_top {
            (p(y), p(x))
        } else {
            (p(x), p(100. - y))
        }
    };
    let point = |x, y| {
        let (x, y) = xy(x, y);
        Point(x, y)
    };
    let edge = |x| {
        if coil == 0. {
            return Line;
        }
        let (x, y) = xy(x, 30. + 40. * wave);
        Quadratic(x, y)
    };
    // With the control point one geometric mean outside the edge, the
    // curve just touches it. Trade the end widths as the weight rolls forward.
    let rear = 100. * (REAR_INSET + (0.25 - REAR_INSET) * wave) * coil;
    let front = 100. * (0.25 - (0.25 - REAR_INSET) * wave) * coil;
    let bow = (rear * front).sqrt();
    // The two faces meet along a straight ridge. Bend only their outer
    // edges, sharing the original silhouette between the two faces.
    let outer = |inset| {
        if from_top == flank {
            2. * inset
        } else {
            100. - 2. * inset
        }
    };
    let seam = if from_top == flank { 100. } else { 0. };
    vec![
        point(outer(rear), 0.),
        Line,
        point(seam, 0.),
        Line,
        point(seam, 100.),
        Line,
        point(outer(front), 100.),
        edge(outer(-bow)),
        point(outer(rear), 0.),
        Close,
    ]
}

// A baton stroke is still at either beat, with its speed concentrated
// in the middle. The quintic also brings acceleration to zero at each end.
fn stroke(u: f64) -> f64 {
    u * u * u * (10. + u * (6. * u - 15.))
}

// Skew the stroke toward the pickup without snapping out of the hold.
fn leading_stroke(u: f64) -> f64 {
    stroke(u + 0.55 * u * (1. - u))
}

impl RodPose {
    fn hover(t: f64) -> f64 {
        let u = ((t - 0.835) / (1. - 0.835)).clamp(0., 1.);
        u * u * (3. - 2. * u)
    }
    const STRIKE: f64 = 0.266;
    const REBOUND: f64 = 0.278;
    /// First fully compressed pose. Hosts can cut straight to LAUNCH here.
    pub const LOADED: f64 = 0.385;
    /// Last frame of the stationary pose before the leap.
    pub const LAUNCH: f64 = 0.417;
    const STRAIGHT: f64 = 0.505;

    /// Fraction of the rod's shortening completed at `progress = 1 - entrance`.
    /// Hosts can fade the front-face artwork in sync with the change of shape.
    pub fn compression(progress: f64) -> f64 {
        let u = ((progress - Self::REBOUND) / (Self::LOADED - Self::REBOUND)).clamp(0., 1.);
        // Keep the rod long on the upswing. Most of the weight gathers
        // in the last third, braking just before the anticipation hold.
        u.powi(5) * (6. - 5. * u)
    }

    /// The host can sample the same pose in either direction, without a clock
    /// or accumulated simulation state. The click-driven roll owns the rest pose.
    pub fn sample(
        progress: f64,
        [x, y, z]: [f64; 3],
        bounds: (f64, f64),
        scale: f64,
        from_top: bool,
    ) -> Self {
        let t = progress.clamp(0., 1.);
        let ramp = |a: f64, b: f64| ((t - a) / (b - a)).clamp(0., 1.);
        let ease = |a: f64, b: f64| {
            let f = ramp(a, b);
            f * f * (3. - 2. * f)
        };
        // Both hinges must join exactly the same dimensions at u = 1.
        let mix = |a: f64, b: f64, u: f64| (1. - u) * a + u * b;

        let unit = scale.max(0.001);
        let (w, h) = (bounds.0 / unit, bounds.1 / unit);
        let edge = folded_width(bounds.0) / unit;
        // Blend a gravity drop with a steeper finish. The quarter turn
        // follows the fall and hits the floor at full speed.
        let drop = ramp(0., Self::STRIKE).powi(2);
        let swing = 0.5 * (drop + drop * drop);
        let twirl = 1. - swing;
        // Recoil half the turn after impact. Hold the ridge through
        // the wind-up, then unwind it into the cube's turn.
        let rock = ease(Self::REBOUND, 0.351);
        let twist = -90. * twirl - 45. * rock * (1. - stroke(ramp(Self::LAUNCH, Self::STRAIGHT)));
        // Take the hit immediately, then hold the squash until the rock.
        let crush = 1. - (1. - ramp(Self::STRIKE, Self::REBOUND)).powi(3);
        let impact = crush - ease(Self::REBOUND, 0.301);
        // The free end springs off the floor and coasts against gravity.
        // As it hangs, the second impulse pulls it into the crouch.
        let lift = 1. - (1. - ramp(Self::REBOUND, 0.338)).powi(2);
        let tuck = stroke(ramp(0.334, Self::LOADED));
        let tip = 90. * swing + 31. * lift + 19. * tuck;
        let launch = Self::LAUNCH;
        let gather = Self::compression(t);
        // Throw the bulge forward, and keep it there until the two
        // bowed faces give way to the rotating cube.
        let wave = stroke(ramp(launch, 0.457));
        let coil = gather * (1. - stroke(ramp(0.477, Self::STRAIGHT)));
        let peak = 0.625;
        // The wave leads the pounce. Get clear of the corner before
        // the prism opens out, then draw the turn through the apex.
        let flight = ramp(launch, peak);
        let leap = stroke(flight);
        let travel = leading_stroke(flight);
        let formed = stroke(ramp(0.445, 0.54));
        let landing = 0.73;
        let fall = ramp(peak, landing);
        // The same impulse carries position and rotation past the rest pose.
        // Coast at the peak, then gather speed on the way back.
        let u = ramp(peak, 0.99);
        let settle = u.powi(3) * (4. - 3. * u);
        let overshoot = leap - settle;
        let hover = Self::hover(t);

        // The close pass stretches toward the viewer, then the steel
        // squashes against the floor.
        let approach = ((w.min(h) - 400.) * 0.36).clamp(0., 36.);
        let side = 210. + approach * (ease(0.37, 0.58) - ease(0.58, landing));
        let squash = 0.105 * (ease(landing, 0.766) - ease(0.766, 0.824))
            - 0.04 * (ease(0.79, 0.836) - ease(0.836, 0.914));
        let wide = side * (1. + squash * 0.5);
        let tall = side * (1. - squash);
        let (sin, cos) = tip.to_radians().sin_cos();
        let cos = cos.abs();
        let (run, cross) = if from_top { (w, h) } else { (h, w) };
        // Keep the longest rod the frame can accommodate. Include the far
        // corner's thickness as it sweeps past the opposite edge.
        let strike_length = run.min(cross);
        // Even in a short landscape viewport the coiled rod should be
        // longer than the diagonal of its square cross-section.
        let loaded_length = 178.;
        let loaded_width = (1.5 * edge).min(0.54 * loaded_length);
        let thickness = mix(edge * (1. - 0.14 * impact), loaded_width, gather);
        // The square section rolls from a side face to the front. Allow
        // room for its diagonal so neither edge cuts through the floor.
        let (st, ct) = twist.to_radians().sin_cos();
        let breadth = thickness * (st.abs() + ct);
        let reach = if t < Self::STRIKE { run } else { strike_length };
        let length = mix(reach, loaded_length, gather)
            .min((run - breadth * sin) / cos.max(1e-6))
            .min((cross - breadth * cos) / sin.max(1e-6));
        let (bar_w, bar_h) = if from_top {
            (length, thickness)
        } else {
            (thickness, length)
        };
        let width = mix(bar_w, wide, formed);
        let height = mix(bar_h, tall, formed);
        let depth = mix(thickness, wide, formed);

        // The cube takes over the rotation once the rod straightens.
        let nearest = |angle: f64| (angle + 180.).rem_euclid(360.) - 180.;
        let turn = ease(Self::STRAIGHT, peak);
        // Roll about the rod's own long axis before applying the screen-space bank.
        let (roll_x, roll_y) = if from_top { (twist, 0.) } else { (0., twist) };
        let pitch = roll_x
            + nearest(x) * turn
            + (5.1 - INVITATION[0]) * (turn - settle)
            + 16. * (ease(Self::STRAIGHT, 0.56) - ease(0.56, landing));
        let yaw = roll_y
            + (180. + nearest(y - 180.)) * turn
            + (180. - INVITATION[1] + 17.) * (turn - settle);
        let lean = if from_top { -17. } else { 17. };
        // Point the launch end down at first so the clockwise swing can
        // continue through the strike and still land the artwork upright.
        let bank = mix(tip - 180., nearest(z), leap) + lean * overshoot;
        let angles = [pitch, yaw, bank];

        // Pin the end cap, not the belly. After takeoff the center follows
        // the arc from that last planted pose, independent of the traveling wave.
        // Project each half of the cap separately: the flank bears on
        // the wall, the front on the floor. Freeze the footprint at takeoff.
        let planted_roll = if t > launch { -45. } else { twist };
        let (s, c) = planted_roll.to_radians().sin_cos();
        let span = |face: f64| thickness * (s.abs() + c - 4. * REAR_INSET * gather * face);
        let (wall, floor) = if from_top {
            ((length, span(s.abs())), (length, span(c)))
        } else {
            ((span(s.abs()), length), (span(c), length))
        };
        let dx = (w - wall.0 * cos - wall.1 * sin) * 0.5;
        let dy = (h - floor.1 * cos - floor.0 * sin) * 0.5;
        // In a long room let the foot slide just enough for the other
        // end to reach the corner. Once flat, that end takes the weight.
        let slide = (cross - strike_length) * swing;
        let pivot = |gap: f64| {
            if t < Self::STRIKE {
                (slide - gap).min(gap)
            } else {
                gap
            }
        };
        let (hinge_x, hinge_y) = if from_top {
            (-dx, pivot(dy))
        } else {
            (pivot(dx), dy)
        };
        // Leave a margin above even the longest projection of the turning
        // cube: a corner is half the space diagonal from the center.
        let radius = (210. + approach) * 3.0_f64.sqrt() * 0.5;
        let apex = -(0.5 * h - radius - 18.).clamp(0., 92.);
        let sweep = (0.10 * (w - 350.)).clamp(6., 45.);
        let sweep = if from_top { sweep } else { -sweep };
        let center_x = mix(hinge_x, 0., travel) + sweep * overshoot;
        let air = mix(hinge_y, apex, travel);
        let gravity = down(angles);
        let center_y = mix(air, 145. - foot(gravity, width, height, depth), fall * fall);

        // The tag lies against the steel as its face rounds the corner.
        // Let the string swing free a beat later, then damp after contact.
        let recoil = (t - landing).max(0.);
        let phase = (t - landing) * 8. + recoil * 7.;
        let amplitude = ease(0.52, 0.625) * (-10. * recoil).exp() * (1. - ease(0.91, 1.));
        let mut swing = (39. * (2. * phase).cos() - bank) * amplitude;
        let mut tag_pitch = 29. * (phase + 5. * recoil).sin().abs() * amplitude;
        let normals = facing(angles);
        if hover > 0. && normals[1] > f64::EPSILON {
            // The rear mount reverses X and Z. The cord hangs along gravity
            // unless that would take it through the steel, where it lies flat.
            let [gx, gy, gz] = gravity;
            swing += hover * gx.atan2(gy).to_degrees();
            tag_pitch += hover * (-gz).max(0.).atan2(gx.hypot(gy)).to_degrees();
        }

        let reveal = ease(Self::STRAIGHT, 0.59);
        Self {
            pitch,
            yaw,
            bank,
            // Let a little of the lit flank show as the rod turns.
            front_ink: 1. - gather,
            flank_ink: (1. - 0.18 * ct) * (1. - gather),
            outline: if reveal < 1. {
                barrel_outline(coil, wave, from_top, false)
            } else {
                vec![]
            },
            flank_outline: if reveal < 1. {
                barrel_outline(coil, wave, from_top, true)
            } else {
                vec![]
            },
            visible: normals
                .map(|nz| if nz > f64::EPSILON { 1.0 } else { 0.0 })
                .to_vec(),
            width,
            height,
            depth,
            reveal,
            x: center_x,
            y: mix(center_y, -30., hover),
            hover,
            contact: fall * fall * (1. - hover),
            shadow: ease(launch, 0.575),
            swing,
            tag_pitch,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use increment_cube::motion::REST_POSES;

    const LOADED: usize = (RodPose::LOADED * 1000.) as usize;
    const LAUNCH: usize = (RodPose::LAUNCH * 1000.) as usize;
    const STRAIGHT: usize = (RodPose::STRAIGHT * 1000.) as usize;

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-7, "{a} != {b}");
    }

    #[test]
    fn entrance_has_a_fixed_floor_and_hands_off_to_the_interactive_pose() {
        let invitation = INVITATION;
        let sample = |p| RodPose::sample(p, invitation, (640., 678.), 1.25, false);
        let initial = sample(0.);
        close(initial.x - initial.width / 2., -320. / 1.25);
        close(initial.y, 0.);
        close(initial.height, 678. / 1.25);
        close(initial.width * 1.25, folded_width(640.));
        assert_eq!(initial.visible[1], 0.);
        close(sample(0.49).reveal, 0.);
        close(sample(0.52).swing, 0.);
        close(sample(0.73).tag_pitch, 0.);
        assert!(sample(0.76).tag_pitch > 0.);
        assert!(sample(0.766).height < 195.);
        assert!(sample(0.836).height > 210.);
        for step in 730..=835 {
            let pose = sample(step as f64 / 1000.);
            assert_eq!(pose.visible[1], 1.);
            let extent = foot(
                down([pose.pitch, pose.yaw, pose.bank]),
                pose.width,
                pose.height,
                pose.depth,
            );
            close(pose.y + extent, 145.);
        }
        for angles in REST_POSES.into_iter().chain([invitation]) {
            let pose = RodPose::sample(1., angles, (390., 480.), 0.975, false);
            for (a, b) in [pose.pitch, pose.yaw, pose.bank].into_iter().zip(angles) {
                close((a - b).to_radians().cos(), 1.);
            }
            close(pose.width, 210.);
            close(pose.height, 210.);
            close(pose.depth, 210.);
            close(pose.reveal, 1.);
            close(pose.y, -30.0);
            close(pose.swing, 0.0);
            close(
                pose.tag_pitch,
                if angles == invitation {
                    INVITATION[0]
                } else {
                    0.
                },
            );
        }
    }

    #[test]
    fn the_rigid_rod_twirls_then_rocks_over_the_striking_end_before_launch() {
        for top in [false, true] {
            let bounds = if top { (390., 552.) } else { (900., 640.) };
            let at = |t| RodPose::sample(t, INVITATION, bounds, 1., top);
            let length = |t| if top { at(t).width } else { at(t).height };
            let twist = |t| if top { at(t).pitch } else { at(t).yaw };
            close(twist(0.), -90.);
            close(twist(0.266), 0.);
            close(twist(0.278), 0.);
            assert!(twist(0.31) < 0. && twist(0.31) > -45.);
            close(twist(0.351), -45.);
            close(twist(RodPose::LAUNCH), -45.);
            close(twist(RodPose::STRAIGHT), 0.);
            close(at(0.).bank, -180.);
            for i in 1..=278 {
                let t = i as f64 / 1000.;
                assert!(at(t).bank >= at((i - 1) as f64 / 1000.).bank);
                assert!(twist(t) >= twist((i - 1) as f64 / 1000.));
                assert_eq!(at(t).visible[1], 0.);
                assert!(length(t) >= 0.98 * length(0.));
            }
            let strike = at(0.278);
            close(at(0.266).bank, -90.);
            close(strike.bank, -90.);
            // Most of the squash lands in the first half of the contact beat.
            let flat = at(0.266);
            assert!(at(0.272).depth < 0.9 * flat.depth);
            assert!(strike.depth < at(0.272).depth);
            close(length(0.278), length(0.));
            let before = at(0.266 - 1e-8);
            assert!((flat.x - before.x).hypot(flat.y - before.y) < 0.001);
            if top {
                close(strike.y + strike.width / 2., bounds.1 / 2.);
                close(strike.x - strike.height / 2., -bounds.0 / 2.);
            } else {
                close(strike.x + strike.height / 2., bounds.0 / 2.);
                close(strike.y + strike.width / 2., bounds.1 / 2.);
            }
            for i in 279..=LOADED {
                let t = i as f64 / 1000.;
                let prev = (i - 1) as f64 / 1000.;
                assert!(at(t).bank > at(prev).bank);
                assert!(length(t) <= length(prev));
            }
            close(at(RodPose::LOADED).bank, -40.);
            close(length(RodPose::LOADED), 178.);
            assert_eq!(at(0.386), at(0.416));
            assert_eq!(at(RodPose::LOADED), at(RodPose::LAUNCH));
        }
    }

    #[test]
    fn the_fall_accelerates_then_the_rod_bounces_floats_and_tucks() {
        for top in [false, true] {
            let bounds = if top { (390., 552.) } else { (900., 640.) };
            let at = |t| RodPose::sample(t, INVITATION, bounds, 1., top);
            let arc = |a, b| at(b).bank - at(a).bank;
            let stride = |a, b| (at(b).x - at(a).x).hypot(at(b).y - at(a).y);
            let step = RodPose::STRIKE / 10.;
            let mut last = 0.;
            for i in 1..=10 {
                let sweep = arc((i - 1) as f64 * step, i as f64 * step);
                assert!(sweep > last);
                last = sweep;
            }
            // More than a quarter of the arc happens in the last tenth.
            assert!(last > 22.5);
            let lift = arc(0.278, 0.298);
            let float = arc(0.321, 0.341);
            let tuck = arc(0.347, 0.367);
            assert!(lift > 4. * float && tuck > 2. * float);
            assert!(RodPose::compression(0.33) < 0.12);
            assert!(RodPose::compression(0.375) > 0.88);
            let leap = stride(0.47, 0.52);
            assert!(
                leap > 1.5
                    * stride(RodPose::LAUNCH, RodPose::LAUNCH + 0.05).max(stride(0.575, 0.625))
            );
        }
    }

    fn cap_inset(pose: &RodPose, top: bool, index: usize) -> f64 {
        let pax_kit::PathElement::Point(a, b) = &pose.outline[index] else {
            panic!("expected a point on the end cap")
        };
        let pax_kit::Size::Percent(inset) = (if top { b } else { a }) else {
            panic!("expected a relative inset")
        };
        (if top {
            100. - inset.to_float()
        } else {
            inset.to_float()
        }) / 2.
    }

    #[test]
    fn the_bend_travels_from_rear_to_front_before_the_turn() {
        for top in [false, true] {
            let pose = |t| RodPose::sample(t, INVITATION, (600., 640.), 1., top);
            let straight = pose(0.278);
            let launch = pose(RodPose::LAUNCH);
            close(cap_inset(&launch, top, 0), 9.);
            close(cap_inset(&launch, top, 6), 25.);
            let release = pose(0.475);
            close(cap_inset(&release, top, 0), 25.);
            close(cap_inset(&release, top, 6), 9.);
            assert!(cap_inset(&pose(0.49), top, 0) > 10.);
            for i in 0..=1000 {
                let p = pose(i as f64 / 1000.);
                if i > 278 && i < STRAIGHT {
                    let arcs = p
                        .outline
                        .iter()
                        .filter(|e| matches!(e, pax_kit::PathElement::Quadratic(..)));
                    assert_eq!(arcs.count(), 1);
                    assert!(matches!(
                        p.flank_outline[7],
                        pax_kit::PathElement::Quadratic(..)
                    ));
                    assert_eq!(p.visible[0], 1.);
                    assert_eq!(p.visible[if top { 4 } else { 2 }], 1.);
                    assert_eq!(p.visible.iter().sum::<f64>(), 2.);
                } else if p.reveal < 1. {
                    assert_eq!(p.outline, straight.outline);
                } else {
                    assert!(p.outline.is_empty());
                }
            }
        }
    }

    #[test]
    fn the_far_end_plants_in_the_corner_and_launches_toward_the_center() {
        for (bounds, scale, top) in [((900., 928.), 1.25, false), ((390., 371.), 0.77, true)] {
            let at = |t| RodPose::sample(t, INVITATION, bounds, scale, top);
            let start = at(0.);
            let crouch = at(0.4);
            let leap = at(0.575);
            assert!(crouch.depth > start.depth * 1.3);
            assert!(crouch.width.max(crouch.height) < 0.5 * start.width.max(start.height));
            let direction = if top { 1. } else { -1. };
            for step in 0..=LAUNCH {
                let p = at(step as f64 / 1000.);
                let cap = 1. - cap_inset(&p, top, 0) / 50.;
                let extent = |z, flank| {
                    let frac = 2. * cap - 1.;
                    let (w, h, d) = if flank {
                        (p.width, p.height, p.depth * frac)
                    } else if top {
                        (p.width, p.height * frac, p.depth)
                    } else {
                        (p.width * frac, p.height, p.depth)
                    };
                    foot(down([p.pitch, p.yaw, z]), w, h, d)
                };
                let dx = bounds.0 / (2. * scale) - extent(p.bank + 90., true);
                let dy = bounds.1 / (2. * scale) - extent(p.bank, false);
                if step < 266 {
                    close(p.x, -dx);
                    close(p.y, if top { -dy } else { dy });
                } else {
                    close(p.x, -direction * dx);
                    close(p.y, dy);
                }
            }
            assert!(direction * (leap.x - crouch.x) > 100.);
            assert!(crouch.y - leap.y > 80.);
            assert_eq!(crouch.visible[1], 0.);
            assert_eq!(leap.visible[1], 1.);
        }
    }

    #[test]
    fn ceiling_stack_pivots_down_then_lands_at_the_same_rest_pose() {
        let at = |t, top| RodPose::sample(t, INVITATION, (390., 371.), 0.77, top);
        let initial = at(0., true);
        close(initial.width * 0.77, 390.);
        close(initial.height * 0.77, folded_width(390.));
        close(initial.x, 0.);
        close((initial.y - initial.height / 2.) * 0.77, -371. / 2.);
        let tip = at(0.19, true);
        assert!(tip.y > initial.y && tip.bank > initial.bank);
        assert_eq!(at(1., true), at(1., false));
    }

    #[test]
    fn the_leap_carries_the_turn_past_center_then_rocks_back() {
        for (bounds, scale, top) in [((900., 928.), 1.25, false), ((390., 371.), 0.77, true)] {
            let at = |t| RodPose::sample(t, INVITATION, bounds, scale, top);
            let direction = if top { 1. } else { -1. };
            let peak = at(0.625);
            assert!(peak.x * direction > 0. && peak.yaw > 180. && peak.bank * direction < 0.);
            let mut prev = at(RodPose::LAUNCH);
            for i in LAUNCH + 1..=1000 {
                let p = at(i as f64 / 1000.);
                if i <= 625 {
                    assert!(direction * (p.x - prev.x) > 0. && p.bank >= prev.bank);
                    if i <= STRAIGHT {
                        if top {
                            assert!(p.pitch > prev.pitch);
                            close(p.yaw, 0.);
                        } else {
                            assert!(p.yaw > prev.yaw);
                            close(p.pitch, 0.);
                        }
                    } else {
                        assert!(p.yaw > prev.yaw);
                    }
                    assert!(p.y < prev.y);
                } else {
                    assert!(p.x.abs() <= prev.x.abs() && p.x * direction >= 0.);
                    assert!(p.yaw <= prev.yaw && p.yaw >= INVITATION[1]);
                    assert!(p.bank.abs() <= prev.bank.abs());
                }
                prev = p;
            }
        }
    }

    #[test]
    fn desktop_turn_settles_once_without_counter_rolling() {
        let at = |t| RodPose::sample(t, INVITATION, (720., 720.), 1.25, false);
        let peak = at(0.625);
        assert!(peak.yaw > 180.);
        assert!(peak.yaw - at(0.725).yaw < at(0.725).yaw - at(0.825).yaw);
        let mut previous = peak;
        for step in 626..=1000 {
            let pose = at(step as f64 / 1000.);
            assert!(pose.yaw <= previous.yaw && pose.yaw >= INVITATION[1]);
            if step > 730 {
                assert!(pose.bank <= previous.bank && pose.bank >= 0.);
            }
            previous = pose;
        }
    }

    #[test]
    fn the_pounce_clears_the_frame_as_the_bar_expands() {
        for (w, h, top) in [
            (640., 658., false),
            (900., 898., false),
            (460., 480., false),
            (390., 552., true),
            (390., 371., true),
            (320., 320., true),
        ] {
            let scale = (w / 400.0_f64).min(h / 480.).min(1.25);
            for step in LAUNCH..=730 {
                let pose = RodPose::sample(step as f64 / 1000., INVITATION, (w, h), scale, top);
                // The inset cap stays near the corner during the slow pickup.
                // Until takeoff clears it, bound the actual curve by its control
                // points, not the transparent corners of its rectangular mask.
                if step < STRAIGHT {
                    use pax_kit::{PathElement::*, Size::Percent};
                    let (s, c) = pose.bank.to_radians().sin_cos();
                    let (sx, cx) = pose.pitch.to_radians().sin_cos();
                    let (sy, cy) = pose.yaw.to_radians().sin_cos();
                    for (flank, outline) in [(false, &pose.outline), (true, &pose.flank_outline)] {
                        for point in outline {
                            if let Point(Percent(x), Percent(y))
                            | Quadratic(Percent(x), Percent(y)) = point
                            {
                                let u = x.to_float() / 100. - 0.5;
                                let v = y.to_float() / 100. - 0.5;
                                let (x, y, z) = if !flank {
                                    (pose.width * u, pose.height * v, pose.depth / 2.)
                                } else if top {
                                    (pose.width * u, -pose.height / 2., pose.depth * v)
                                } else {
                                    (pose.width / 2., pose.height * v, -pose.depth * u)
                                };
                                let (x, y) = (cy * x + sy * z, cx * y - sx * z);
                                assert!(
                                    scale * (pose.x + c * x - s * y).abs() <= w / 2. + 1e-6,
                                    "x {step} {top} {w}"
                                );
                                assert!(
                                    scale * (pose.y + s * x + c * y).abs() <= h / 2. + 1e-6,
                                    "y {step} {top} {w}"
                                );
                            }
                        }
                    }
                    continue;
                }
                let extent = |bank| {
                    foot(
                        down([pose.pitch, pose.yaw, bank]),
                        pose.width,
                        pose.height,
                        pose.depth,
                    )
                };
                let above = h / 2. + scale * (pose.y - extent(pose.bank));
                assert!(above >= if step >= 580 { 15. } else { -1e-6 });
                assert!(scale * (pose.x.abs() + extent(pose.bank + 90.)) <= w / 2. + 1e-6);
            }
        }
    }
}
