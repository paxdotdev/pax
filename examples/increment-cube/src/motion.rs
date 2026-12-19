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

// Project the three half-edges onto screen Y. Their absolute sum is the
// distance from the cube's center to its lowest corner, even on a reversal.
fn foot([x, y, z]: [f64; 3]) -> f64 {
    let (sx, cx) = x.to_radians().sin_cos();
    let (sy, cy) = y.to_radians().sin_cos();
    let (sz, cz) = z.to_radians().sin_cos();
    105.0 * ((sz * cy).abs() + (sz * sy * sx + cz * cx).abs() + (sz * sy * cx - cz * sx).abs())
}

impl crate::CubePose {
    /// The host can sample the same pose in either direction, without a clock
    /// or accumulated simulation state. The click-driven roll owns the rest pose.
    pub fn sample(progress: f64, [x, y, z]: [f64; 3]) -> Self {
        let t = progress.clamp(0.39, 1.0);
        let ease = |a: f64, b: f64| {
            let f = ((t - a) / (b - a)).clamp(0.0, 1.0);
            f * f * (3.0 - 2.0 * f)
        };
        let launch = ease(0.39, 0.60);
        let fall = ((t - 0.60) / 0.20).clamp(0.0, 1.0);
        let level = ease(0.80, 0.90);
        let hover = ease(0.90, 1.0);
        // A close pass toward the viewer, then fall back to the true size
        // before the first edge touches down. Keep the steel rigid.
        let scale = launch * (1.30 - 0.30 * ease(0.60, 0.80));
        let yaw = y - 78.0 * (1.0 - launch)
            + (180.0 - INVITATION[1] + 32.0 - 15.0 * ease(0.60, 0.80)) * (1.0 - level);
        // At touchdown the pitch cancels the vertical tilt of one bottom
        // edge after yaw and bank, letting the cube rock on that edge.
        let pitch = x + 48.0 * (1.0 - ease(0.39, 0.80)) + (5.1 - INVITATION[0]) * (1.0 - level);
        let bank = z + 112.0 * (1.0 - ease(0.39, 0.80)) - 17.0 * (1.0 - level)
            + 3.0 * (ease(0.87, 0.90) - ease(0.90, 0.94));
        let angles = [pitch, yaw, bank];
        let ground = 145.0 - foot(angles);
        let air = -36.0 * launch;
        let center = air + (ground - air) * fall * fall;

        // A taut pendulum swings in the plane of the face. Counter-rotate
        // against the bank so gravity is vertical, then damp after impact.
        let phase = (t - 0.39) / 0.41 * std::f64::consts::PI;
        let recoil = (t - 0.80).max(0.0);
        let decay = (-16.0 * recoil).exp() * (1.0 - ease(0.95, 1.0));
        let swing = 68.0 * (2.0 * phase + 19.0 * recoil).cos() * decay - (bank - z);
        // The steel face stops inward travel. The eyelet and cord share
        // one hinge, so the paper bounces without stretching the string.
        let tag_pitch = 34.0 * (phase + 24.0 * recoil).sin().abs() * decay;

        Self {
            pitch,
            yaw,
            bank,
            visible: facing(angles)
                .map(|nz| if nz > f64::EPSILON { 1.0 } else { 0.0 })
                .to_vec(),
            scale,
            x: 18.0 * (std::f64::consts::PI * ((t - 0.39) / 0.41)).sin() * (1.0 - level),
            y: center + (-30.0 - center) * hover,
            hover,
            contact: fall * fall * (1.0 - hover),
            shadow: ease(0.47, 0.70),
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
    pub fn invitation() -> Self {
        Self {
            from: INVITATION,
            to: INVITATION,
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
        let invitation = Roll::invitation().sample(0.);
        let sample = |p| crate::CubePose::sample(p, invitation);
        close(sample(0.39).scale, 0.0);
        close(sample(0.60).scale, 1.30);
        close(sample(0.39).x, 0.);
        close(sample(0.80).x, 0.);
        close(sample(0.80).tag_pitch, 0.0);
        assert!(sample(0.83).tag_pitch > 0.0);
        for step in (390..=1000).rev() {
            let pose = sample(step as f64 / 1000.0);
            assert!(pose.tag_pitch >= 0.0);
            assert_eq!(pose.visible[1], 1.0);
            if (800..=900).contains(&step) {
                close(pose.y + foot([pose.pitch, pose.yaw, pose.bank]), 145.0);
            }
        }
        for angles in REST_POSES.into_iter().chain([invitation]) {
            let pose = crate::CubePose::sample(1.0, angles);
            assert_eq!([pose.pitch, pose.yaw, pose.bank], angles);
            close(pose.scale, 1.0);
            close(pose.y, -30.0);
            close(pose.swing, 0.0);
            close(pose.tag_pitch, 0.0);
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
