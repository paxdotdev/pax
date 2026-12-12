use crate::{HeroCluster, HeroLetter, SiteTheme};
use pax_kit::math::Point2;
use pax_kit::*;

const WORDS: [&str; 4] = [
    "creative",
    crate::hero_outlines::WORDS[0],
    crate::hero_outlines::WORDS[1],
    crate::hero_outlines::WORDS[2],
];
pub(crate) const HERO_TIMING_SCALE: f64 = 0.8;
const HOLD_MS: f64 = 4200.0 * HERO_TIMING_SCALE;
const CHANGE_MS: f64 = 900.0 * HERO_TIMING_SCALE;
const CYCLE_MS: f64 = HOLD_MS + CHANGE_MS;
const WRITE_MS: f64 = 1600.0 * HERO_TIMING_SCALE;
const GRADIENT_PERIOD_MS: f64 = 2500.0 * HERO_TIMING_SCALE;
const LETTER_SETTLED_MS: f64 = 2500.0 * HERO_TIMING_SCALE;
const LIGHT_SWEEP_MS: f64 = 1300.0 * HERO_TIMING_SCALE;
const FROST_LIGHT_SWEEP_MS: f64 = 2200.0;

/// A fixed two-line signboard. Creative masks a morphing CMY mesh with Handwriter;
/// its native text equivalent lives outside the mask. Only the current word mounts.
#[pax]
#[file("rotating_headline.pax")]
#[has_helpers]
pub struct RotatingHeadline {
    pub light_mode: Property<bool>,
    pub font_px: Property<f64>,
    pub playing: Property<bool>,
    pub theme_replay_pending: Property<bool>,
    #[pax(rust)]
    pub was_held: bool,
    pub word: Property<String>,
    pub word_x: Property<f64>,
    pub word_y: Property<f64>,
    pub word_scale_x: Property<f64>,
    pub word_scale_y: Property<f64>,
    pub word_rotate: Property<f64>,
    pub word_opacity: Property<f64>,
    pub writing_progress: Property<f64>,
    pub mesh_rows: Property<Vec<Vec<MeshPoint>>>,
    pub clusters: Property<Vec<HeroCluster>>,
    pub vector_ready: Property<bool>,
    pub baseline: Property<f64>,
    pub run_width: Property<f64>,
    pub cap_height: Property<f64>,
    pub word_index: Property<usize>,
    pub letter_ms: Property<f64>,
    pub light_x: Property<f64>,
    pub pigment_phase: Property<f64>,
    pub _light_ms: Property<f64>,
    pub _gradient_ms: Property<f64>,
    pub _creative_ms: Property<f64>,
    pub _elapsed_ms: Property<f64>,
    pub _last_ms: Property<f64>,
}

impl RotatingHeadline {
    pub fn mount(&mut self, ctx: &NodeContext) {
        self._last_ms.set(ctx.elapsed_time_millis() as f64);
        let phase = self._gradient_ms.local();
        let light = self.light_mode.local();
        let deps = [phase.untyped(), light.untyped()];
        self.mesh_rows.replace_with(LocalProperty::computed(
            move || mesh_rows(phase.get(), light.get()), &deps,
        ));
        let runs = crate::hero_outlines::hero_runs();
        self.baseline.set(runs[0].baseline);
        self.cap_height.set(runs[0].cap_height);
        let widths = runs.each_ref().map(|run| run.advance);
        let index = self.word_index.local();
        let deps = [index.untyped()];
        self.run_width.replace_with(LocalProperty::computed(
            move || {
                index
                    .get()
                    .checked_sub(1)
                    .and_then(|i| widths.get(i))
                    .copied()
                    .unwrap_or(0.0)
            },
            &deps,
        ));
        let index = self.word_index.local();
        let deps = [index.untyped()];
        self.clusters.replace_with(LocalProperty::computed(
            move || {
                index
                    .get()
                    .checked_sub(1)
                    .and_then(|i| runs.get(i))
                    .map(|run| run.clusters.clone())
                    .unwrap_or_default()
            },
            &deps,
        ));
        self.vector_ready.set(true);
        self.apply_pose(pose_at(0.0));
    }

    pub fn on_pre_render(&mut self, ctx: &NodeContext) {
        let now = ctx.elapsed_time_millis() as f64;
        let dt = (now - self._last_ms.get()).clamp(0.0, 50.0);
        self._last_ms.set(now);
        if self.theme_replay_pending.get() {
            self.was_held = true;
            return;
        }
        if std::mem::take(&mut self.was_held) {
            self.restart_intro();
            return;
        }
        let origin = ctx.local_point(Point2::new(0.0, 0.0));
        let height = ctx.bounds_self.get().1;
        if -origin.y * height >= ctx.viewport.get().height || (1.0 - origin.y) * height <= 0.0 {
            return;
        }
        if self.playing.get() {
            self._elapsed_ms
                .set((self._elapsed_ms.get() + dt).rem_euclid(CYCLE_MS * WORDS.len() as f64));
        } else {
            // Pausing resolves a half-flipped word to a legible resting pose.
            self._elapsed_ms
                .set_if_neq(rest_time(self._elapsed_ms.get()));
        }
        let pose = pose_at(self._elapsed_ms.get());
        if matches!(pose.index, 1 | 2) && pose.opacity == 1.0 && self.playing.get() {
            // Freeze the painted field during exit so only its cached composite fades.
            self.pigment_phase
                .set(self.pigment_phase.get() + dt * 0.0015);
        }
        let changed = self.word_index.get() != pose.index;
        self.letter_ms.set_if_neq(letter_time(
            self.letter_ms.get(),
            dt,
            changed,
            self.playing.get(),
        ));
        // Keep the paint clock independent of the signboard's legible pose snap on pause.
        let previous_gradient_ms = self._gradient_ms.get();
        let next_gradient_ms = gradient_time(
            previous_gradient_ms,
            dt,
            pose.index == 0,
            self.playing.get(),
        );
        if next_gradient_ms != previous_gradient_ms {
            self._gradient_ms.set(next_gradient_ms);
        }
        self._creative_ms.set_if_neq(creative_time(
            self._creative_ms.get(),
            dt,
            pose.index == 0,
            self.playing.get(),
        ));
        self.writing_progress
            .set_if_neq(writing_progress(self._creative_ms.get()));
        self.apply_pose(pose);
        // A separate light clock freezes on pause instead of following the pose snap.
        let light_ms = light_time(self._light_ms.get(), dt, changed, self.playing.get());
        self._light_ms.set_if_neq(light_ms);
        self.light_x.set_if_neq(if pose.index == 3 {
            frosted_light_position(light_ms, self.run_width.get())
        } else {
            light_position(light_ms, self.run_width.get())
        });
    }

    fn restart_intro(&mut self) {
        self._elapsed_ms.set(0.0);
        self._creative_ms.set(0.0);
        self._gradient_ms.set(0.0);
        self._light_ms.set(0.0);
        self.letter_ms.set(0.0);
        self.pigment_phase.set(0.0);
        self.light_x.set(light_position(0.0, 0.0));
        self.writing_progress.set(0.0);
        self.apply_pose(pose_at(0.0));
    }

    fn apply_pose(&mut self, pose: WordPose) {
        self.word_index.set_if_neq(pose.index);
        self.word.set_if_neq(WORDS[pose.index].to_string());
        self.word_x.set_if_neq(pose.x);
        self.word_y.set_if_neq(pose.y);
        self.word_scale_x.set_if_neq(pose.sx * 100.0);
        self.word_scale_y.set_if_neq(pose.sy * 100.0);
        self.word_rotate.set_if_neq(pose.angle);
        self.word_opacity.set_if_neq(pose.opacity);
    }
}

#[helpers]
impl RotatingHeadline {
    pub fn treatment_kind(word_index: usize) -> usize {
        match word_index {
            1 => 3, // Native: painted field and arc entrance.
            2 => 2, // Portable: Gauguin field and a traveling bounce.
            3 => 4, // Eye-catching: frosted letters and Flashy facet reflections.
            _ => word_index,
        }
    }

    pub fn pigment_x(phase: f64, index: usize) -> f64 {
        0.08 + index as f64 * 0.168 + 0.16 * (phase * 0.8 + index as f64 * 2.1).sin()
    }

    pub fn pigment_y(phase: f64, index: usize) -> f64 {
        0.70 + 0.38 * (phase * 1.1 + index as f64 * 1.7).cos()
    }

    pub fn star_phase(phase: f64, index: usize) -> f64 {
        (phase * (0.11 + (index % 4) as f64 * 0.035) + index as f64 * 0.61803398875).rem_euclid(1.0)
    }

    pub fn star_tail(index: usize) -> f64 {
        0.22 + (index % 4) as f64 * 0.075
    }

    pub fn star_y(index: usize) -> f64 {
        0.24 + (index as f64 * 0.61803398875).fract() * 1.04
    }

    pub fn glint_color(x: f64, width: f64) -> Color {
        // One moving key; violet and coral bridges avoid gray between primaries.
        let stops = ["00D8F4", "7C56FF", "FF279F", "FF6249", "FFD129"];
        let t = (x / width.max(0.01)).clamp(0.0, 1.0) * 4.0;
        let i = (t as usize).min(3);
        let a = Color::from_hex(stops[i]).to_rgba_0_1();
        let b = Color::from_hex(stops[i + 1]).to_rgba_0_1();
        Color::from_rgba_0_1(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * (t - i as f64)))
    }

    pub fn pigment_color(index: usize, alpha: f64, light_mode: bool) -> Color {
        if light_mode {
            let [r, g, b, _] = SiteTheme::daylight_ink(index).to_rgba_0_1();
            return Color::from_rgba_0_1([r, g, b, alpha]);
        }
        let [r, g, b] = match index % 3 {
            0 => [0.0, 0.92, 1.0],
            1 => [1.0, 0.04, 0.80],
            _ => [1.0, 0.91, 0.0],
        };
        Color::from_rgba_0_1([r, g, b, alpha])
    }
}

fn letter_time(previous: f64, dt: f64, changed: bool, playing: bool) -> f64 {
    if !playing {
        LETTER_SETTLED_MS
    } else if changed {
        0.0
    } else {
        (previous + dt).min(LETTER_SETTLED_MS)
    }
}

fn light_time(previous: f64, dt: f64, changed: bool, playing: bool) -> f64 {
    if changed {
        0.0
    } else if playing {
        (previous + dt).min(FROST_LIGHT_SWEEP_MS)
    } else {
        previous
    }
}

fn light_position(time: f64, width: f64) -> f64 {
    let t = (time / LIGHT_SWEEP_MS).clamp(0.0, 1.0);
    -0.8 + (width + 1.6) * (t * t * (3.0 - 2.0 * t))
}

fn frosted_light_position(time: f64, width: f64) -> f64 {
    // Sweep alongside the letter entrance, without parking on the first glints
    // while the remaining letters assemble. Finish during the reading hold.
    let t = (time / FROST_LIGHT_SWEEP_MS).clamp(0.0, 1.0);
    -1.2 + (width + 2.4) * (t * t * (3.0 - 2.0 * t))
}

fn creative_time(previous: f64, dt: f64, creative: bool, playing: bool) -> f64 {
    if !creative {
        0.0
    } else if !playing {
        // Pause completes the handwriting while leaving its current colors intact.
        WRITE_MS
    } else {
        (previous + dt).min(WRITE_MS)
    }
}

fn gradient_time(previous: f64, dt: f64, creative: bool, playing: bool) -> f64 {
    if creative && playing {
        (previous + dt).rem_euclid(GRADIENT_PERIOD_MS)
    } else {
        previous
    }
}

fn mesh_positions(time: f64) -> [[[f64; 2]; 3]; 3] {
    let phase = time.rem_euclid(GRADIENT_PERIOD_MS) / GRADIENT_PERIOD_MS * std::f64::consts::TAU;
    // Only slide boundary anchors along their edges, preserving full coverage.
    // Offsetting their phases from the center shears the field instead of panning it.
    [
        [[0.0, 0.0], [50.0 + 26.0 * phase.sin(), 0.0], [100.0, 0.0]],
        [
            [0.0, 50.0 + 26.0 * phase.cos()],
            [
                50.0 + 30.0 * (phase + std::f64::consts::FRAC_PI_3).sin(),
                50.0 + 30.0 * phase.cos(),
            ],
            [100.0, 50.0 - 26.0 * phase.sin()],
        ],
        [
            [0.0, 100.0],
            [50.0 + 26.0 * phase.cos(), 100.0],
            [100.0, 100.0],
        ],
    ]
}

fn mesh_rows(time: f64, light: bool) -> Vec<Vec<MeshPoint>> {
    let colors = [Color::CYAN, Color::FUCHSIA, Color::YELLOW];
    let daylight = [SiteTheme::daylight_ink(0), Color::from_hex("6649C7"),
        SiteTheme::daylight_ink(1), Color::from_hex("D74A42"), SiteTheme::daylight_ink(2)];
    mesh_positions(time)
        .into_iter()
        .enumerate()
        .map(|(row, points)| {
            points
                .into_iter()
                .enumerate()
                .map(|(column, [x, y])| MeshPoint {
                    position: (Size::Percent(x.into()), Size::Percent(y.into())),
                    color: if light { daylight[row + column].clone() } else { colors[(column + row * 2) % colors.len()].clone() },
                })
                .collect()
        })
        .collect()
}

fn writing_progress(time: f64) -> f64 {
    (time / WRITE_MS).clamp(0.0, 1.0)
}

#[derive(Debug, Clone, Copy)]
struct WordPose {
    index: usize,
    x: f64,
    y: f64,
    sx: f64,
    sy: f64,
    angle: f64,
    opacity: f64,
}

fn rest_time(time: f64) -> f64 {
    pose_at(time).index as f64 * CYCLE_MS
}

fn pose_at(time: f64) -> WordPose {
    let time = time.rem_euclid(CYCLE_MS * WORDS.len() as f64);
    let index = (time / CYCLE_MS).floor() as usize;
    let phase = time % CYCLE_MS;
    let mut pose = WordPose {
        index,
        x: 0.0,
        y: 0.0,
        sx: 1.0,
        sy: 1.0,
        angle: 0.0,
        opacity: 1.0,
    };
    if phase <= HOLD_MS {
        return pose;
    }
    let t = (phase - HOLD_MS) / CHANGE_MS;
    let incoming = t >= 0.5;
    let half = if incoming { (1.0 - t) * 2.0 } else { t * 2.0 };
    let excursion = half * half * (3.0 - 2.0 * half);
    if incoming {
        pose.index = (index + 1) % WORDS.len();
        // Vector entrances own their per-cluster poses. The existing whole-word
        // exits still hide the handoff; creative keeps its handwriting entrance.
        return pose;
    }
    // The outgoing handoff is hidden. Creative writes in instead of fading in.
    pose.opacity = (1.0 - excursion * 1.35).clamp(0.0, 1.0);
    match RotatingHeadline::treatment_kind(index) {
        0 => {
            pose.x = -excursion * 1.65;
        } // Creative slides out; the filtered words retain fixed captures.
        // Keep filtered captures stationary: the cached painted word can fade
        // without resizing its source, shader outputs, or letter mask each frame.
        _ => {}
    }
    pose
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_hold_in_requested_order_and_loop() {
        assert_eq!(WORDS, ["creative", "native", "portable", "eye-catching"]);
        for index in 0..WORDS.len() * 2 {
            let pose = pose_at(index as f64 * CYCLE_MS + HOLD_MS / 2.0);
            assert_eq!(pose.index, index % WORDS.len());
            assert_eq!(
                (pose.x, pose.y, pose.sx, pose.sy, pose.opacity),
                (0.0, 0.0, 1.0, 1.0, 1.0)
            );
        }
    }

    #[test]
    fn handoffs_are_hidden_and_pause_always_is_legible() {
        for ms in (0..(CYCLE_MS * WORDS.len() as f64) as usize).step_by(13) {
            let time = ms as f64;
            let pose = pose_at(time);
            assert!(pose.sx > 0.0 && pose.sy > 0.0);
            assert!((0.0..=1.0).contains(&pose.opacity));
            let rest = pose_at(rest_time(time));
            assert_eq!(rest.index, pose.index);
            assert_eq!(rest.opacity, 1.0);
        }
        for index in 0..WORDS.len() {
            let midpoint = index as f64 * CYCLE_MS + HOLD_MS + CHANGE_MS / 2.0;
            assert_eq!(pose_at(midpoint - 0.01).opacity, 0.0);
            assert_eq!(pose_at(midpoint).opacity, 1.0);
            assert_eq!(letter_time(1000.0, 16.0, true, true), 0.0);
        }
    }

    #[test]
    fn unfiltered_exits_move_and_filtered_exits_only_fade() {
        let poses: Vec<_> = (0..WORDS.len())
            .map(|i| pose_at(i as f64 * CYCLE_MS + HOLD_MS + 225.0))
            .collect();
        assert!(poses[0].x < 0.0 && poses[0].y == 0.0);
        for pose in &poses[1..] {
            assert_eq!(
                (pose.x, pose.y, pose.sx, pose.sy, pose.angle),
                (0.0, 0.0, 1.0, 1.0, 0.0)
            );
            assert!(pose.opacity < 1.0);
        }
    }

    #[test]
    fn theme_replay_rewinds_the_signboard_and_paint_together() {
        let mut headline = RotatingHeadline::default();
        headline._elapsed_ms.set(3.0 * CYCLE_MS);
        headline.apply_pose(pose_at(headline._elapsed_ms.get()));
        headline._gradient_ms.set(560.0);
        headline._light_ms.set(920.0);
        headline._creative_ms.set(WRITE_MS);
        headline.writing_progress.set(1.0);
        headline.restart_intro();
        assert_eq!(headline.word.get(), "creative");
        assert_eq!(headline._elapsed_ms.get(), 0.0);
        assert_eq!(headline._gradient_ms.get(), 0.0);
        assert_eq!(headline._light_ms.get(), 0.0);
        assert_eq!(headline._creative_ms.get(), 0.0);
        assert_eq!(headline.writing_progress.get(), 0.0);
    }

    #[test]
    fn letter_clock_settles_on_pause_and_does_not_replay_on_resume() {
        assert_eq!(letter_time(100.0, 16.0, false, false), LETTER_SETTLED_MS);
        assert_eq!(
            letter_time(LETTER_SETTLED_MS, 16.0, false, true),
            LETTER_SETTLED_MS
        );
        assert_eq!(letter_time(LETTER_SETTLED_MS, 16.0, true, true), 0.0);
        assert_eq!(letter_time(300.0, 0.0, false, true), 300.0);
    }

    #[test]
    fn writing_restarts_each_visit_and_pause_completes_it() {
        assert_eq!(
            writing_progress(creative_time(WRITE_MS, 16.0, false, true)),
            0.0
        );
        assert_eq!(writing_progress(WRITE_MS / 2.0), 0.5);
        assert_eq!(writing_progress(WRITE_MS), 1.0);
        assert_eq!(
            writing_progress(creative_time(200.0, 0.0, true, false)),
            1.0
        );
        assert_eq!(writing_progress(WRITE_MS + 16.0), 1.0);
        let incoming = pose_at(CYCLE_MS * WORDS.len() as f64 - 100.0);
        assert_eq!(incoming.index, 0);
        assert_eq!(
            (incoming.x, incoming.y, incoming.angle, incoming.opacity),
            (0.0, 0.0, 0.0, 1.0)
        );
    }

    #[test]
    fn mesh_morphs_periodically_with_stable_coverage_and_ordered_anchors() {
        assert_eq!(mesh_positions(0.0), mesh_positions(GRADIENT_PERIOD_MS));
        assert_ne!(
            mesh_positions(0.0),
            mesh_positions(GRADIENT_PERIOD_MS / 4.0)
        );
        for ms in (0..GRADIENT_PERIOD_MS as usize).step_by(13) {
            let grid = mesh_positions(ms as f64);
            assert_eq!(grid[0][0], [0.0, 0.0]);
            assert_eq!(grid[0][2], [100.0, 0.0]);
            assert_eq!(grid[2][0], [0.0, 100.0]);
            assert_eq!(grid[2][2], [100.0, 100.0]);
            assert_eq!((grid[0][1][1], grid[2][1][1]), (0.0, 100.0));
            assert_eq!((grid[1][0][0], grid[1][2][0]), (0.0, 100.0));
            for row in 0..2 {
                for column in 0..2 {
                    let quad = [
                        grid[row][column],
                        grid[row][column + 1],
                        grid[row + 1][column + 1],
                        grid[row + 1][column],
                    ];
                    for corner in 0..4 {
                        let [a, b, c] =
                            [quad[corner], quad[(corner + 1) % 4], quad[(corner + 2) % 4]];
                        assert!(
                            (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]) > 0.0
                        );
                    }
                }
            }
        }
        let rows = mesh_rows(0.0, false);
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|row| row.len() == 3));
        assert_eq!(rows[0][0].color, Color::CYAN);
        assert_eq!(rows[0][1].color, Color::FUCHSIA);
        assert_eq!(rows[0][2].color, Color::YELLOW);
    }

    #[test]
    fn gradient_freezes_on_pause_and_other_words_without_a_resume_jump() {
        assert_eq!(gradient_time(1200.0, 16.0, true, false), 1200.0);
        assert_eq!(gradient_time(1200.0, 16.0, false, true), 1200.0);
        assert_eq!(gradient_time(1200.0, 16.0, true, true), 1216.0);
        assert_eq!(
            gradient_time(GRADIENT_PERIOD_MS - 10.0, 16.0, true, true),
            6.0
        );
    }

    #[test]
    fn metal_light_sweeps_the_whole_word_and_freezes_independently_of_letters() {
        assert_eq!(light_time(500.0, 16.0, false, false), 500.0);
        assert_eq!(light_time(500.0, 16.0, false, true), 516.0);
        assert_eq!(light_time(500.0, 16.0, true, true), 0.0);
        for width in [3.115, 8.962] {
            assert!(light_position(0.0, width) < 0.0);
            assert!((light_position(LIGHT_SWEEP_MS / 2.0, width) - width / 2.0).abs() < 1e-9);
            assert!(light_position(LIGHT_SWEEP_MS, width) > width);
            assert_eq!(
                light_position(LIGHT_SWEEP_MS, width),
                light_position(LIGHT_SWEEP_MS + 100.0, width)
            );
        }
    }

    #[test]
    fn frosted_light_moves_during_the_reveal_and_finishes_in_the_reading_hold() {
        let width = 6.521; // Eye-catching's shaped advance in ems.
        assert_eq!(frosted_light_position(0., width), -1.2);
        assert!(frosted_light_position(16., width) > frosted_light_position(0., width));
        // The old 600ms delay parked the light outside the first letter for the
        // entire early reveal. It must already be crossing the word by then.
        assert!(frosted_light_position(600., width) > 0.);
        let midpoint = FROST_LIGHT_SWEEP_MS / 2.;
        assert!((frosted_light_position(midpoint, width) - width / 2.).abs() < 1e-9);
        let end = FROST_LIGHT_SWEEP_MS;
        assert!(end < HOLD_MS);
        assert!((frosted_light_position(end, width) - (width + 1.2)).abs() < 1e-9);
        assert_eq!(
            frosted_light_position(end, width),
            frosted_light_position(HOLD_MS, width)
        );
        assert_eq!(light_time(midpoint, 16., false, false), midpoint);
        assert_eq!(light_time(end, 16., false, true), end);
    }
}

#[pax]
#[file("native_pigment.pax")]
pub struct NativePigment {
    pub light_mode: Property<bool>,
    pub font_px: Property<f64>,
    pub pigment_phase: Property<f64>,
}
