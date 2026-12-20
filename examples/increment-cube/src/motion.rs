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

impl crate::CubePose {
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
        let ease = |a: f64, b: f64| {
            let f = ((t - a) / (b - a)).clamp(0., 1.);
            f * f * (3. - 2. * f)
        };
        // Both hinges must join exactly the same dimensions at u = 1.
        let mix = |a: f64, b: f64, u: f64| (1. - u) * a + u * b;

        // Ease off the hinge once, slowly at first. Most of the swing
        // happens just before the bar turns broadside to the viewer.
        let unit = scale.max(0.001);
        let (w, h) = (bounds.0 / unit, bounds.1 / unit);
        let edge = crate::IncrementCube::folded_width(bounds.0) / unit;
        let pivot = (t / 0.505).min(1.);
        let tip = pivot.powi(5) * (6. - 5. * pivot);
        let free = ease(0.32, 0.59);
        let formed = ease(0.365, 0.58);
        let landing = 0.73;
        let fall = ((t - 0.555) / (landing - 0.555)).clamp(0., 1.);
        // Let the desktop turn coast at its peak, then gather speed on
        // the way home. Braking only at the end avoids a second kick.
        let settle = |start: f64| {
            let u = ((t - start) / (0.99 - start)).clamp(0., 1.);
            u.powi(3) * (4. - 3. * u)
        };
        let level = if from_top {
            ease(landing, 0.815)
        } else {
            settle(landing)
        };
        let hover = ease(0.835, 1.);

        // Shorten the free end as it swings. The close pass stretches
        // toward the viewer, then the steel squashes against the floor.
        let approach = ((w.min(h) - 400.) * 0.36).clamp(0., 36.);
        let side = 210. + approach * (ease(0.37, 0.58) - ease(0.58, landing));
        let squash = 0.105 * (ease(landing, 0.766) - ease(0.766, 0.824))
            - 0.04 * (ease(0.79, 0.836) - ease(0.836, 0.914));
        let wide = side * (1. + squash * 0.5);
        let tall = side * (1. - squash);
        let (width, height) = if from_top {
            (mix(w, wide, ease(0.26, 0.50)), mix(edge, tall, formed))
        } else {
            (mix(edge, wide, formed), mix(h, tall, ease(0.26, 0.58)))
        };
        let depth = mix(edge * 0.72, wide, formed);

        // Overlap the tumble with the end of the swing. The tag comes
        // into view as the cube turns back towards its landing.
        let nearest = |angle: f64| (angle + 180.).rem_euclid(360.) - 180.;
        let pitch = (nearest(x) + 5.1 - INVITATION[0]) * free
            + 16. * (ease(0.32, 0.53) - ease(0.53, landing))
            + (INVITATION[0] - 5.1) * level;
        let turn_start = if from_top { 0.355 } else { 0.295 };
        let unwind = if from_top { level } else { settle(0.625) };
        let yaw = (180. + nearest(y - 180.)) * ease(turn_start, 0.625)
            + (180. - INVITATION[1] + 17.) * (free - unwind);
        let rebound = if from_top {
            5. * (ease(0.784, 0.83) - ease(0.83, 0.916))
        } else {
            0.
        };
        let bank =
            66. * tip - 83. * ease(0.477, landing) + 17. * level + rebound + nearest(z) * free;
        let angles = [pitch, yaw, bank];

        let (sin, cos) = bank.to_radians().sin_cos();
        let hinge_x = (width * cos + height * sin - w) * 0.5;
        let hinge_y = (h - height * cos - width * sin) * if from_top { -0.5 } else { 0.5 };
        // Leave a margin above even the longest projection of the turning
        // cube: a corner is half the space diagonal from the center.
        let radius = (210. + approach) * 3.0_f64.sqrt() * 0.5;
        let apex = -(0.5 * h - radius - 18.).clamp(0., 92.);
        let sweep = (0.10 * (w - 350.)).clamp(6., 45.);
        let center_x = mix(hinge_x, 0., free) + sweep * (ease(0.415, 0.60) - ease(0.60, 0.805));
        let air = mix(hinge_y, apex, ease(0.32, 0.565));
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

        Self {
            pitch,
            yaw,
            bank,
            visible: normals
                .map(|nz| if nz > f64::EPSILON { 1.0 } else { 0.0 })
                .to_vec(),
            width,
            height,
            depth,
            reveal: ease(0.505, 0.59),
            x: center_x,
            y: mix(center_y, -30., hover),
            hover,
            contact: fall * fall * (1. - hover),
            shadow: ease(0.36, 0.575),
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
        assert!(sample(0.2).bank < 3.);
        for step in 1..=470 {
            let t = step as f64 / 1000.;
            assert!(sample(t).bank > sample(t - 0.001).bank);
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
    fn ceiling_stack_pivots_down_then_joins_the_same_landing() {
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
        assert_eq!(at(0.625, true), at(0.625, false));
        assert_eq!(at(1., true), at(1., false));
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
    fn the_close_pass_clears_the_top_rail() {
        for (w, h) in [(640., 658.), (900., 898.), (390., 552.), (460., 480.)] {
            let scale = (w / 400.0_f64).min(h / 480.).min(1.25);
            for step in 580..=730 {
                let pose = crate::CubePose::sample(
                    step as f64 / 1000.,
                    INVITATION,
                    (w, h),
                    scale,
                    w == 390.,
                );
                let extent = foot(
                    down([pose.pitch, pose.yaw, pose.bank]),
                    pose.width,
                    pose.height,
                    pose.depth,
                );
                assert!(h / 2. + scale * (pose.y - extent) >= 15.);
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
