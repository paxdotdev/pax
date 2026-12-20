const SETTLE_MS: f64 = 1000.0;
const TURN: f64 = 360.0;
const BANK_DEG: f64 = 22.0;
const QUICK_CLICK_MS: f64 = 400.0;

// Show the top and a sliver of the side until the first roll. Numbered
// faces still land square to the viewer.
const INVITATION: [f64; 3] = [10.0, 162.0, 0.0];

// Inverse face transforms: each numbered face ends upright toward the viewer.
// Order matches CuboidSide: front, back, right, left, top, bottom.
pub const REST_POSES: [[f64; 3]; 6] = [
    [0.0, 0.0, 0.0],
    [0.0, 180.0, 0.0],
    [0.0, -90.0, 0.0],
    [0.0, 90.0, 0.0],
    [-90.0, 0.0, 0.0],
    [90.0, 0.0, 0.0],
];

// Z components of the six outward normals after X/Y/Z rotation. Z rotation
// leaves these components unchanged in an orthographic view.
pub fn facing([x, y, _]: [f64; 3]) -> [f64; 6] {
    let (sx, cx) = x.to_radians().sin_cos();
    let (sy, cy) = y.to_radians().sin_cos();
    [cx * cy, -cx * cy, -sy, sy, -sx * cy, sx * cy]
}

// World down in the cube's frame: the Y row of its rotation matrix.
fn down([x, y, z]: [f64; 3]) -> [f64; 3] {
    let (sx, cx) = x.to_radians().sin_cos();
    let (sy, cy) = y.to_radians().sin_cos();
    let (sz, cz) = z.to_radians().sin_cos();
    [sz * cy, sz * sy * sx + cz * cx, sz * sy * cx - cz * sx]
}

// The projected half-edges sum to the height of the lowest corner.
fn foot([x, y, z]: [f64; 3], width: f64, height: f64, depth: f64) -> f64 {
    0.5 * (width * x.abs() + height * y.abs() + depth * z.abs())
}

const REAR_INSET: f64 = 0.09;

// Measure length from the planted end: bottom on desktop, left on mobile.
fn barrel_outline(coil: f64, from_top: bool) -> Vec<pax_kit::PathElement> {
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
        let (x, y) = xy(x, 30.);
        Quadratic(x, y)
    };
    // With the control point one geometric mean outside the edge, the
    // curve just touches it. The wider rear carries the weight of the bend.
    let rear = 100. * REAR_INSET * coil;
    let front = 25. * coil;
    let bow = (rear * front).sqrt();
    vec![
        point(rear, 0.),
        Line,
        point(100. - rear, 0.),
        edge(100. + bow),
        point(100. - front, 100.),
        Line,
        point(front, 100.),
        edge(-bow),
        point(rear, 0.),
        Close,
    ]
}

impl crate::CubePose {
    const LOADED: f64 = 0.353;

    /// Fraction of the rod's shortening completed at `progress = 1 - entrance`.
    /// Hosts can fade the front-face artwork in sync with the change of shape.
    pub fn compression(progress: f64) -> f64 {
        let start = 0.205;
        let u = ((progress - start) / (Self::LOADED - start)).clamp(0., 1.);
        u * u * (3. - 2. * u)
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
        let edge = crate::IncrementCube::folded_width(bounds.0) / unit;
        // Let the full-length rod tip before it shortens. The bend catches
        // up as the spring loads, then holds until the launch.
        let release = 0.382;
        let launch = 0.405;
        let gather = Self::compression(t);
        let bend = ramp(0.23, Self::LOADED);
        let coil = 1. - (1. - bend).powi(3) * (1. + 3. * bend) - ramp(release, launch).powi(3);
        let tip = |time: f64| {
            let pivot = (time / Self::LOADED).min(1.);
            let kick = ((time - release) / (0.477 - release)).clamp(0., 1.);
            40. * pivot.powi(5) * (6. - 5. * pivot) + 26. * kick * kick * (3. - 2. * kick)
        };
        let peak = 0.625;
        let leap = ease(launch, peak);
        // The loaded spring launches at speed, clearing the corner before
        // the growing prism turns broadside. Travel and turn brake together.
        let flight = ramp(launch, peak);
        let travel = 1. - (1. - flight).powi(3);
        let formed = ease(launch, 0.55);
        let landing = 0.73;
        let fall = ramp(peak, landing);
        // The same impulse carries position and rotation past the rest pose.
        // Coast at the peak, then gather speed on the way back.
        let u = ramp(peak, 0.99);
        let settle = u.powi(3) * (4. - 3. * u);
        let overshoot = leap - settle;
        let hover = ease(0.835, 1.);

        // The close pass stretches toward the viewer, then the steel
        // squashes against the floor.
        let approach = ((w.min(h) - 400.) * 0.36).clamp(0., 36.);
        let side = 210. + approach * (ease(0.37, 0.58) - ease(0.58, landing));
        let squash = 0.105 * (ease(landing, 0.766) - ease(0.766, 0.824))
            - 0.04 * (ease(0.79, 0.836) - ease(0.836, 0.914));
        let wide = side * (1. + squash * 0.5);
        let tall = side * (1. - squash);
        let length = mix(if from_top { w } else { h }, 178., gather);
        let thickness = edge * (1. + 0.38 * gather + 0.30 * coil);
        let (bar_w, bar_h) = if from_top {
            (length, thickness)
        } else {
            (thickness, length)
        };
        let width = mix(bar_w, wide, formed);
        let height = mix(bar_h, tall, formed);
        let depth = mix(thickness * 0.72, wide, formed);

        // Overlap the tumble with the end of the swing. The tag comes
        // into view as the cube turns back towards its landing.
        let nearest = |angle: f64| (angle + 180.).rem_euclid(360.) - 180.;
        let pitch = nearest(x) * leap
            + (5.1 - INVITATION[0]) * overshoot
            + 16. * (ease(launch, 0.53) - ease(0.53, landing));
        let yaw = (180. + nearest(y - 180.)) * leap + (180. - INVITATION[1] + 17.) * overshoot;
        // Lean into the same diagonal as the launch: down-right from
        // the ceiling, up-right from the floor.
        let lean = if from_top { 17. } else { -17. };
        let bank = tip(t) + (lean - 66.) * ease(0.477, peak) - lean * settle + nearest(z) * leap;
        let angles = [pitch, yaw, bank];

        // Once airborne, tumbling about the center cannot steer the flight.
        let (sin, cos) = tip(t.min(launch)).to_radians().sin_cos();
        // Pin the corner of the end cap, not the wider belly of the bend.
        let cap = 1. - 2. * REAR_INSET * coil;
        let (cw, ch) = if from_top {
            (bar_w, bar_h * cap)
        } else {
            (bar_w * cap, bar_h)
        };
        let hinge_x = (cw * cos + ch * sin - w) * 0.5;
        let hinge_y = (h - ch * cos - cw * sin) * if from_top { -0.5 } else { 0.5 };
        // Leave a margin above even the longest projection of the turning
        // cube: a corner is half the space diagonal from the center.
        let radius = (210. + approach) * 3.0_f64.sqrt() * 0.5;
        let apex = -(0.5 * h - radius - 18.).clamp(0., 92.);
        let sweep = (0.10 * (w - 350.)).clamp(6., 45.);
        let center_x = mix(hinge_x, 0., travel) + sweep * overshoot;
        let air = mix(hinge_y, if from_top { -14. } else { apex }, travel);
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

        let reveal = ease(0.505, 0.59);
        Self {
            pitch,
            yaw,
            bank,
            outline: if reveal < 1. {
                barrel_outline(coil, from_top)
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

#[derive(Clone, Debug, Default)]
pub struct History {
    pub numbers: [Option<u64>; 6],
}

impl History {
    pub fn new(count: u64) -> Self {
        let count = count.max(1);
        let mut numbers = if count <= 6 {
            [1, 2, 3, 4, 5, 6].map(Some)
        } else {
            std::array::from_fn(|i| Some(count - i as u64))
        };
        // A responsive remount resets the pose, so keep the current count in front.
        if count <= 6 {
            numbers.swap(0, count as usize - 1);
        }
        Self { numbers }
    }

    pub fn record(&mut self, count: u64) -> usize {
        // The first six values are already printed; roll to them without repainting.
        if let Some(face) = self
            .numbers
            .iter()
            .position(|&number| number == Some(count))
        {
            return face;
        }
        let face = (0..6).min_by_key(|&i| self.numbers[i]).unwrap();
        self.numbers[face] = Some(count);
        face
    }
}

/// A direct turn toward the next face, with a shallow arc on the other axis.
#[derive(Clone, Debug, Default)]
pub struct Roll {
    from: [f64; 3],
    to: [f64; 3],
    bank: [f64; 3],
    tangent: [f64; 3],
    started_ms: f64,
}

impl Roll {
    pub fn invitation(phase: f64, hover: f64) -> Self {
        // Let pitch lead the bob, with slower yaw and bank. Keep the same
        // three faces in view, even at the extremes of the drift.
        let angles = [
            INVITATION[0] + hover * 4.0 * (phase * 0.8).cos(),
            INVITATION[1] + hover * 6.5 * (phase * 0.625).sin(),
            INVITATION[2] + hover * 2.2 * (phase * 0.5 + 0.6).sin(),
        ];
        Self {
            from: angles,
            to: angles,
            ..Self::default()
        }
    }

    pub fn at_face(face: usize) -> Self {
        Self {
            from: REST_POSES[face],
            to: REST_POSES[face],
            ..Self::default()
        }
    }

    pub fn sample(&self, now_ms: f64) -> [f64; 3] {
        let t = ((now_ms - self.started_ms) / SETTLE_MS).clamp(0.0, 1.0);
        let u = t * t * (3.0 - 2.0 * t);
        let arc = 4.0 * u * (1.0 - u);
        std::array::from_fn(|i| {
            self.from[i]
                + (self.to[i] - self.from[i]) * u
                + self.bank[i] * arc
                + self.tangent[i] * t * (1.0 - t).powi(2)
        })
    }

    pub fn wind(&mut self, now_ms: f64, face: usize, clockwise: bool) {
        let t = ((now_ms - self.started_ms) / SETTLE_MS).clamp(0.0, 1.0);
        let u = t * t * (3.0 - 2.0 * t);
        let quick = !self.finished(now_ms) && now_ms - self.started_ms < QUICK_CLICK_MS;
        let incoming: [f64; 3] = std::array::from_fn(|i| {
            (self.to[i] - self.from[i] + self.bank[i] * 4.0 * (1.0 - 2.0 * u)) * 6.0 * t * (1.0 - t)
                + self.tangent[i] * (1.0 - t) * (1.0 - 3.0 * t)
        });
        self.from = self.sample(now_ms);
        let mut delta: [f64; 3] = std::array::from_fn(|i| {
            let d = (REST_POSES[face][i] - self.from[i] + 180.0).rem_euclid(TURN) - 180.0;
            if d == -180.0 && clockwise {
                180.0
            } else {
                d
            }
        });
        if quick {
            // Wind the dominant axis forward to an equivalent upright landing. Cap the
            // remaining spin at two turns no matter how many taps arrive in a burst.
            let pending = [self.to[0] - self.from[0], self.to[1] - self.from[1]];
            let axis = usize::from(pending[1].abs() > pending[0].abs());
            let dir = pending[axis].signum();
            let direct = (delta[axis] * dir).rem_euclid(TURN);
            let desired = (pending[axis].abs() + 180.0).max(TURN);
            let turns = ((desired - direct) / TURN)
                .round()
                .clamp(0.0, ((2.0 * TURN - direct) / TURN).floor());
            delta[axis] = dir * (direct + turns * TURN);
        }
        // Carry velocity into the new arc, limited to a monotone ease on each base angle.
        self.tangent = std::array::from_fn(|i| {
            delta[i].signum() * (incoming[i] * delta[i].signum()).clamp(0.0, 3.0 * delta[i].abs())
        });
        self.to = std::array::from_fn(|i| self.from[i] + delta[i]);
        // Bank perpendicular to the turn. Short redirects get proportionally less tilt.
        let gain = BANK_DEG / delta[0].hypot(delta[1]).max(90.0);
        let gain = if clockwise { gain } else { -gain };
        self.bank = [-delta[1] * gain, delta[0] * gain, 0.0];
        self.started_ms = now_ms;
    }

    pub fn finished(&self, now_ms: f64) -> bool {
        self.from == self.to || now_ms >= self.started_ms + SETTLE_MS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-7, "{a} != {b}");
    }

    #[test]
    fn entrance_has_a_fixed_floor_and_hands_off_to_the_interactive_pose() {
        let invitation = Roll::invitation(0., 0.).sample(0.);
        let sample = |p| crate::CubePose::sample(p, invitation, (640., 678.), 1.25, false);
        let initial = sample(0.);
        close(initial.x - initial.width / 2., -320. / 1.25);
        close(initial.y, 0.);
        close(initial.height, 678. / 1.25);
        close(
            initial.width * 1.25,
            crate::IncrementCube::folded_width(640.),
        );
        assert_eq!(initial.visible[1], 0.);
        assert!(sample(0.1).bank < 1.);
        for step in 1..=470 {
            let t = step as f64 / 1000.;
            assert!(sample(t).bank >= sample(t - 0.001).bank);
        }
        assert!(sample(0.49).bank > 60.);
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
            let pose = crate::CubePose::sample(1., angles, (390., 480.), 0.975, false);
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
    fn drifting_invitation_stays_legible_and_rolls_from_its_current_pose() {
        let mut excursion = [0_f64; 3];
        for frame in 0..960 {
            let now = frame as f64 * 1000. / 120.;
            let phase = std::f64::consts::TAU * now / 4000.;
            assert_eq!(Roll::invitation(phase, 0.).sample(now), INVITATION);
            let mut roll = Roll::invitation(phase, 1.);
            let angles = roll.sample(now);
            let pose = crate::CubePose::sample(1., angles, (640., 658.), 1.25, false);
            let (ss, cs) = pose.swing.to_radians().sin_cos();
            let (sp, cp) = pose.tag_pitch.to_radians().sin_cos();
            let [gx, gy, gz] = down(angles);
            close(ss * cp, gx);
            close(cs * cp, gy);
            close(-sp, gz);
            assert!(facing(angles)[1] > 0.88);
            assert!(angles[2].abs() <= 2.2);
            for i in 0..3 {
                excursion[i] = excursion[i].max((angles[i] - INVITATION[i]).abs());
            }
            roll.wind(now, 0, true);
            assert_eq!(roll.sample(now), angles);
            for angle in roll.sample(now + SETTLE_MS) {
                close(angle, 0.);
            }
        }
        assert!(excursion.iter().all(|&angle| angle > 1.));
        let flush = crate::CubePose::sample(1., [-12., 180., 4.], (640., 658.), 1.25, false);
        close(flush.tag_pitch, 0.);
    }

    #[test]
    fn the_crouch_brakes_holds_then_launches_at_speed() {
        for top in [false, true] {
            let at = |t| crate::CubePose::sample(t, INVITATION, (600., 640.), 1., top);
            let length = |t| if top { at(t).width } else { at(t).height };
            close(length(0.205), length(0.));
            assert!(at(0.205).bank > 8.);
            assert!(length(0.23) > 0.9 * length(0.));
            assert!(length(0.26) - length(0.30) > length(0.30) - length(0.34));
            assert_eq!(at(0.353), at(0.382));
            assert!(at(0.405).bank > at(0.382).bank);
            let stride = |a, b| (at(b).x - at(a).x).hypot(at(b).y - at(a).y);
            assert!(stride(0.405, 0.455) > 1.5 * stride(0.455, 0.505));
        }
    }

    #[test]
    fn barrel_is_confined_to_the_face_on_windup() {
        for top in [false, true] {
            let pose = |t| crate::CubePose::sample(t, INVITATION, (600., 640.), 1., top);
            let full = pose(0.37);
            let straight = pose(0.405);
            let arcs = full
                .outline
                .iter()
                .filter(|e| matches!(e, pax_kit::PathElement::Quadratic(..)));
            assert_eq!(arcs.count(), 2);
            assert!(full.width.min(full.height) > straight.width.min(straight.height) * 1.2);
            for i in 0..=1000 {
                let p = pose(i as f64 / 1000.);
                if i > 230 && i < 405 {
                    assert_ne!(p.outline, straight.outline);
                    assert_eq!(p.visible, [1., 0., 0., 0., 0., 0.]);
                } else if p.reveal < 1. {
                    assert_eq!(p.outline, straight.outline);
                } else {
                    assert!(p.outline.is_empty());
                }
            }
        }
    }

    #[test]
    fn the_bar_gathers_against_its_hinge_then_pounces_into_the_turn() {
        for (bounds, scale, top) in [((900., 928.), 1.25, false), ((390., 371.), 0.77, true)] {
            let at = |t| crate::CubePose::sample(t, INVITATION, bounds, scale, top);
            let start = at(0.);
            let crouch = at(0.4);
            let leap = at(0.55);
            assert!(crouch.depth > start.depth * 1.3);
            assert!(crouch.width.max(crouch.height) < 0.5 * start.width.max(start.height));
            let direction = if top { -1. } else { 1. };
            for step in 0..=405 {
                let p = at(step as f64 / 1000.);
                let (s, c) = p.bank.to_radians().sin_cos();
                let pax_kit::PathElement::Point(a, b) = &p.outline[0] else {
                    panic!()
                };
                let pax_kit::Size::Percent(inset) = (if top { b } else { a }) else {
                    panic!()
                };
                let cap = 1. - inset.to_float() / 50.;
                let (w, h) = if top {
                    (p.width, p.height * cap)
                } else {
                    (p.width * cap, p.height)
                };
                close(p.x - 0.5 * (c * w + s * h), -bounds.0 / (2. * scale));
                close(
                    direction * p.y + 0.5 * (c * h + s * w),
                    bounds.1 / (2. * scale),
                );
            }
            assert!(leap.x > crouch.x + 100.);
            assert!(direction * (crouch.y - leap.y) > 80.);
            assert_eq!(crouch.visible[1], 0.);
            assert_eq!(leap.visible[1], 1.);
        }
    }

    #[test]
    fn ceiling_stack_pivots_down_then_lands_at_the_same_rest_pose() {
        let at = |t, top| crate::CubePose::sample(t, INVITATION, (390., 371.), 0.77, top);
        let initial = at(0., true);
        close(initial.width * 0.77, 390.);
        close(
            initial.height * 0.77,
            crate::IncrementCube::folded_width(390.),
        );
        close(initial.x, 0.);
        close((initial.y - initial.height / 2.) * 0.77, -371. / 2.);
        let tip = at(0.19, true);
        assert!(tip.y > initial.y && tip.bank > 0.);
        assert_eq!(at(1., true), at(1., false));
    }

    #[test]
    fn the_leap_carries_the_turn_past_center_then_rocks_back() {
        for (bounds, scale, top) in [((900., 928.), 1.25, false), ((390., 371.), 0.77, true)] {
            let at = |t| crate::CubePose::sample(t, INVITATION, bounds, scale, top);
            let direction = if top { 1. } else { -1. };
            let peak = at(0.625);
            assert!(peak.x > 0. && peak.yaw > 180. && peak.bank * direction > 0.);
            let mut prev = at(0.405);
            for i in 406..=1000 {
                let p = at(i as f64 / 1000.);
                if i <= 625 {
                    assert!(p.x > prev.x && p.yaw > prev.yaw);
                    assert!(direction * (p.y - prev.y) > 0.);
                } else {
                    assert!(p.x <= prev.x && p.x >= 0.);
                    assert!(p.yaw <= prev.yaw && p.yaw >= INVITATION[1]);
                    assert!(p.bank.abs() <= prev.bank.abs());
                }
                prev = p;
            }
        }
    }

    #[test]
    fn desktop_turn_settles_once_without_counter_rolling() {
        let at = |t| crate::CubePose::sample(t, INVITATION, (720., 720.), 1.25, false);
        let peak = at(0.625);
        assert!(peak.yaw > 180.);
        assert!(peak.yaw - at(0.725).yaw < at(0.725).yaw - at(0.825).yaw);
        let mut previous = peak;
        for step in 626..=1000 {
            let pose = at(step as f64 / 1000.);
            assert!(pose.yaw <= previous.yaw && pose.yaw >= INVITATION[1]);
            if step > 730 {
                assert!(pose.bank >= previous.bank && pose.bank <= 0.);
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
            for step in 405..=730 {
                let pose =
                    crate::CubePose::sample(step as f64 / 1000., INVITATION, (w, h), scale, top);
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

    #[test]
    fn history_uses_distinct_faces_then_replaces_only_the_oldest() {
        for initial_count in [1, 2, 5, 6, 100] {
            let mut history = History::new(initial_count);
            let mut previous = 0;
            for count in initial_count + 1..=initial_count + 100 {
                let before = history.numbers;
                let face = history.record(count);
                assert_ne!(face, previous);
                for i in 0..6 {
                    if i != face {
                        assert_eq!(before[i], history.numbers[i]);
                    }
                }
                let mut values: Vec<_> = history.numbers.into_iter().flatten().collect();
                values.sort();
                assert_eq!(
                    values,
                    (count.max(6) - 5..=count.max(6)).collect::<Vec<_>>()
                );
                previous = face;
            }
        }
        assert_eq!(
            History::new(100).numbers,
            [100, 99, 98, 97, 96, 95].map(Some)
        );
    }

    #[test]
    fn first_activation_spins_to_one_then_reuses_the_prefilled_faces() {
        let mut history = History::new(0);
        let initial = [1, 2, 3, 4, 5, 6].map(Some);
        assert_eq!(history.numbers, initial);
        let mut roll = Roll::at_face(1);
        let first = history.record(1);
        roll.wind(0.0, first, false);
        let [bank, yaw, z] = roll.sample(SETTLE_MS / 2.0);
        close(bank.abs(), BANK_DEG);
        close(yaw, 90.0);
        close(z, 0.0);
        assert_eq!(roll.sample(SETTLE_MS), REST_POSES[first]);
        assert_eq!(history.numbers[first], Some(1));
        for count in 2..=6 {
            let face = history.record(count);
            assert_eq!(history.numbers[face], Some(count));
            assert_eq!(history.numbers, initial);
        }
        assert_eq!(history.record(7), 0);
        assert_eq!(history.numbers, [7, 2, 3, 4, 5, 6].map(Some));
    }

    #[test]
    fn remounts_show_the_current_count_without_losing_prefilled_faces() {
        for count in [0, 1, 2, 3, 4, 5, 6, 7, 100, u64::MAX] {
            let history = History::new(count);
            assert_eq!(history.numbers[0], Some(count.max(1)));
            let mut values = history.numbers;
            values.sort();
            let newest = count.max(6);
            assert_eq!(values, std::array::from_fn(|i| Some(newest - 5 + i as u64)));
        }
    }

    #[test]
    fn every_face_lands_at_its_upright_pose_and_exact_deadline() {
        for start in 0..6 {
            for face in (0..6).filter(|&f| f != start) {
                for clockwise in [false, true] {
                    let mut roll = Roll::at_face(start);
                    roll.wind(0.0, face, clockwise);
                    let delta: [f64; 3] = std::array::from_fn(|i| roll.to[i] - roll.from[i]);
                    assert!(delta.iter().all(|d| d.abs() <= 180.0));
                    let mut previous = 0.0;
                    for frame in 0..=60 {
                        let pose = roll.sample(SETTLE_MS * frame as f64 / 60.0);
                        let dx = pose[0] - roll.from[0];
                        let dy = pose[1] - roll.from[1];
                        let forward = dx * delta[0] + dy * delta[1];
                        assert!(forward >= previous - 1e-7, "turn reversed");
                        previous = forward;
                        let bank = (dx * delta[1] - dy * delta[0]) / delta[0].hypot(delta[1]);
                        assert!(bank.abs() <= BANK_DEG + 1e-7);
                        close(pose[2], 0.0);
                    }
                    for (actual, target) in roll.sample(SETTLE_MS).into_iter().zip(REST_POSES[face])
                    {
                        close((actual - target + 180.0).rem_euclid(TURN) - 180.0, 0.0);
                    }
                    assert!(!roll.finished(SETTLE_MS - 1.0));
                    assert!(roll.finished(SETTLE_MS));
                }
            }
        }
    }

    #[test]
    fn resting_faces_are_square_on_with_upright_text() {
        let normals = [
            [0., 0., 1.],
            [0., 0., -1.],
            [1., 0., 0.],
            [-1., 0., 0.],
            [0., -1., 0.],
            [0., 1., 0.],
        ];
        let up = [
            [0., -1., 0.],
            [0., -1., 0.],
            [0., -1., 0.],
            [0., -1., 0.],
            [0., 0., -1.],
            [0., 0., 1.],
        ];
        // Pax applies X, then Y, then Z rotation to each face's world basis.
        let rotate = |[x, y, z]: [f64; 3], pose: [f64; 3]| {
            let [rx, ry, rz] = pose.map(f64::to_radians);
            let (sx, cx) = rx.sin_cos();
            let (sy, cy) = ry.sin_cos();
            let (sz, cz) = rz.sin_cos();
            let (y, z) = (cx * y - sx * z, sx * y + cx * z);
            let (x, z) = (cy * x + sy * z, -sy * x + cy * z);
            [cz * x - sz * y, sz * x + cz * y, z]
        };
        for face in 0..6 {
            for (actual, expected) in rotate(normals[face], REST_POSES[face])
                .into_iter()
                .zip([0., 0., 1.])
            {
                close(actual, expected);
            }
            for (actual, expected) in rotate(up[face], REST_POSES[face])
                .into_iter()
                .zip([0., -1., 0.])
            {
                close(actual, expected);
            }
        }
    }

    #[test]
    fn rapid_clicks_wind_up_in_place_without_an_unbounded_backlog() {
        let mut roll = Roll::at_face(1);
        for (face, now) in [0.0, 110.0, 110.0, 150.0, 500.0, 900.0]
            .into_iter()
            .enumerate()
        {
            let before = roll.sample(now);
            roll.wind(now, face, true);
            assert_eq!(roll.sample(now), before);
            let yaw = roll.to[1] - before[1];
            if face == 1 {
                assert!(yaw > 180.0);
                assert!(roll.tangent[1] > 0.0);
            }
            assert!(yaw.abs() <= if face == 5 { 180.0 } else { 2.0 * TURN });
            close(facing(roll.sample(now + SETTLE_MS))[face], 1.0);
        }
    }
}
