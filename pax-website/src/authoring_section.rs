use crate::{hero_outlines::paper_ink::Print, pleated_blind::PleatedBlind, SiteTheme};
use increment_cube::{CubePose, IncrementCube};
use pax_kit::*;

const RETURN_MS: f64 = 1375.;
const IMPACT_MS: f64 = 1040.;
const HANDOFF_MS: f64 = IMPACT_MS + 310.;
const CUBE_MS: f64 = 1850.;
const SWING: f64 = 0.19;
const DROP: f64 = 0.555;
const LAND: f64 = 0.73;
const OPEN_MS: f64 = HANDOFF_MS + CUBE_MS * (1. + (DROP - SWING) + (1. - LAND));
const NAV_CLEARANCE: f64 = 82.;

// Stretch the rod's swing through the cube's turn, then the recovery.
// Blend the speed changes except at floor contact.
fn cube_progress(ms: f64) -> f64 {
    if ms >= OPEN_MS {
        return 1.;
    }
    let t = ((ms - HANDOFF_MS) / CUBE_MS).max(0.);
    let ramp = |delta: f64| {
        let radius = 0.055;
        if delta.abs() < radius {
            (delta + radius).powi(2) / (4. * radius)
        } else {
            delta.max(0.)
        }
    };
    let extra = DROP - SWING;
    t - 0.5 * ramp(t - SWING) + 0.5 * ramp(t - DROP - extra) - 0.5 * (t - LAND - extra).max(0.)
}

#[pax]
#[file("authoring_section.pax")]
pub struct AuthoringSection {
    pub light_mode: Property<bool>,
    pub content_height: Property<f64>,
    pub compact: Property<bool>,
    pub sources: Property<Vec<ExampleSource>>,
    pub selected_source: Property<usize>,
    pub source_open: Property<bool>,
    pub reduced_motion: Property<bool>,
    pub cube_count: Property<u64>,
    pub gpu: Property<bool>,
    pub animate: Property<bool>,
    pub offset: Property<f64>,
    pub sheet_height: Property<f64>,
    pub panel_height: Property<f64>,
    pub source_height: Property<f64>,
    pub margin: Property<f64>,
    pub top: Property<f64>,
    pub subtitle: Property<f64>,
    pub subtitle_size: Property<f64>,
    pub title_size: Property<f64>,
    pub ink: Property<Vec<PathElement>>,
    pub pose: Property<FoldPose>,
}

#[pax]
#[derive(PartialEq)]
pub struct FoldPose {
    pub release: f64,
    pub entrance: f64,
    pub demo_y: f64,
    pub source_x: f64,
    pub source_y: f64,
    pub sliding: bool,
    pub panel_scale: f64,
    pub fold: f64,
    pub pairs: f64,
    pub bar_opacity: f64,
}

#[derive(Clone, Copy)]
struct Sheet {
    width: f64,
    height: f64,
    top: f64,
    panel: f64,
    source: f64,
    trigger: f64,
    reset: f64,
    compact: bool,
}

impl Sheet {
    fn new(width: f64, viewport: f64, bottom: f64, animate: bool) -> Self {
        let compact = width < 900. && width < viewport;
        let top = if animate { 0. } else { bottom + 32. };
        let available = (viewport - NAV_CLEARANCE).max(320.);
        let mut panel = if compact {
            (available / 2.).max(320.)
        } else {
            available
        };
        if animate {
            panel = panel.max(bottom + 24.);
        }
        let source = if compact {
            (available / 2.).max(320.)
        } else {
            panel
        };
        let height = top + panel + if compact { source } else { 0. };
        // Trigger relative to the floating nav.
        // Keep the last line readable even if the visitor has zoomed in.
        let aligned = top - NAV_CLEARANCE;
        let trigger = (aligned - 0.045 * viewport).max(top + bottom + 20. - viewport);
        Self {
            width,
            height,
            top,
            panel,
            source,
            trigger,
            reset: trigger - 0.30 * viewport,
            compact,
        }
    }

    fn is_open(self, offset: f64, was_open: bool) -> bool {
        offset >= self.trigger || (was_open && offset > self.reset)
    }

    fn pose(self, release: f64) -> FoldPose {
        let ms = OPEN_MS * release;
        let segment = |a: f64, b: f64| ((ms - a) / (b - a)).clamp(0., 1.);
        let smooth = |f: f64| f * f * (3. - 2. * f);
        let ease = |a, b| smooth(segment(a, b));
        let width = if self.compact {
            self.width
        } else {
            self.width / 2.
        };
        let stack = IncrementCube::folded_width(width);
        let (span, travel) = if self.compact {
            (self.panel + self.source, self.source)
        } else {
            (self.width, width)
        };

        // Light the ridges before the editor takes up the slack. The
        // pleats keep accelerating while the editor brakes at the split.
        let run = segment(0., IMPACT_MS);
        let pull = run.powi(4) * (1.8 - 0.8 * run);
        let distance = (span - 0.64 * stack) * pull;
        let drive = distance / travel;
        // Stop at the split. Recoil toward the clipped edge when the
        // pleats hit the wall, keeping the outside of the editor covered.
        let brake = ((drive - 0.78) / 0.44).clamp(0., 1.);
        let recoil = 0.025 * (ease(IMPACT_MS - 130., IMPACT_MS) - ease(IMPACT_MS, HANDOFF_MS));
        let push = if drive < 0.78 {
            drive
        } else {
            1. - 0.22 * (1. - brake).powi(2) - recoil
        };
        let editor = span - travel * push;

        // The entire stack compresses, fans back open and rings down to
        // exactly the cuboid's starting thickness with zero final velocity.
        let bounce = segment(IMPACT_MS, HANDOFF_MS);
        let (sin, cos) = (bounce * 2.3 * std::f64::consts::PI).sin_cos();
        let folded = if ms < IMPACT_MS {
            span - distance
        } else {
            stack * (1. + (3.25 * sin - 0.36 * cos) * (1. - bounce).powi(3))
        };
        let progress = cube_progress(ms);
        // Close the gaps once, even as the stack rebounds. Hold the solid
        // silhouette through the handoff so pleats and grain never overlap.
        let closed = ease(IMPACT_MS - 75., IMPACT_MS);
        let steel = CubePose::compression(progress);
        FoldPose {
            release,
            entrance: 1. - progress,
            demo_y: self.top,
            source_x: if self.compact { 0. } else { editor },
            sliding: ms > 0. && ms < HANDOFF_MS,
            source_y: if self.compact { editor } else { 0. },
            panel_scale: folded / span.max(1.),
            fold: ease(0., IMPACT_MS),
            pairs: (span / 108.).round().clamp(7., 20.),
            bar_opacity: closed * (1. - steel),
        }
    }
}

impl AuthoringSection {
    pub fn handle_mount(&mut self, ctx: &NodeContext) {
        if let Ok(reduced) =
            ctx.with_store(|motion: &mut crate::site_theme::ReducedMotion| motion.0.clone())
        {
            let deps = [reduced.untyped()];
            self.reduced_motion
                .replace_with(LocalProperty::computed(move || reduced.get(), &deps));
        }
        let viewport = ctx.viewport.clone();
        let gpu = self.gpu.local();
        let reduced = self.reduced_motion.local();
        let deps = [viewport.untyped(), gpu.untyped(), reduced.untyped()];
        let animate = self.animate.local();
        let compact = self.compact.local();
        let content_height = self.content_height.local();
        let sheet_height = self.sheet_height.local();
        let panel_height = self.panel_height.local();
        let source_height = self.source_height.local();
        let margin = self.margin.local();
        let top = self.top.local();
        let subtitle = self.subtitle.local();
        let subtitle_size = self.subtitle_size.local();
        let title_size = self.title_size.local();
        let ink = self.ink.local();
        let printed_bottom = LocalProperty::new(0.);
        let bottom = printed_bottom.clone();
        let arrange = move || {
            let view = viewport.get();
            let enabled = gpu.get() && !reduced.get();
            let print = Print::layout(view.width, view.height, enabled);
            let sheet = Sheet::new(view.width, view.height, print.bottom, enabled);
            bottom.set_if_neq(print.bottom);
            compact.set_if_neq(sheet.compact);
            animate.set_if_neq(enabled);
            panel_height.set_if_neq(sheet.panel);
            source_height.set_if_neq(sheet.source);
            sheet_height.set_if_neq(sheet.height);
            content_height.set_if_neq(sheet.height.ceil());
            margin.set_if_neq(if view.width < 900. {
                24.
            } else {
                (view.width * 0.06).round()
            });
            top.set_if_neq(print.top);
            subtitle.set_if_neq(print.subtitle);
            subtitle_size.set_if_neq(print.subtitle_size);
            title_size.set_if_neq(print.title_size);
            ink.set(print.ink);
        };
        arrange();
        ctx.subscribe(&deps, arrange);

        let viewport = ctx.viewport.clone();
        let offset = self.offset.local();
        let animate = self.animate.local();
        let deps = [
            viewport.untyped(),
            offset.untyped(),
            animate.untyped(),
            printed_bottom.untyped(),
        ];
        let release = LocalProperty::new(0.0_f64);
        let clock = release.clone();
        let layout = viewport.clone();
        let bottom = printed_bottom.clone();
        let scroll = offset.clone();
        let enabled = animate.clone();
        let open = std::cell::Cell::new(false);
        let update = move || {
            let view = layout.get();
            let active = enabled.get();
            let sheet = Sheet::new(view.width, view.height, bottom.get(), active);
            let y = scroll.get();
            let next = !active || sheet.is_open(y, open.get());
            let changed = open.replace(next) != next;
            let target = if next { 1. } else { 0. };
            if !active || y >= sheet.height || y <= -view.height {
                if changed || clock.get() != target {
                    clock.cancel_transitions();
                    clock.set_if_neq(target);
                }
            } else if changed {
                let ms = if next { OPEN_MS } else { RETURN_MS };
                clock.cancel_transitions();
                clock.ease_to(
                    target,
                    Duration::Milliseconds((ms * (target - clock.get()).abs()).max(1.).into()),
                    EasingCurve::Linear,
                );
            }
        };
        update();
        ctx.subscribe(&deps, update);
        let deps = [
            viewport.untyped(),
            animate.untyped(),
            printed_bottom.untyped(),
            release.untyped(),
        ];
        self.pose.replace_with(LocalProperty::computed_with_cutoff(
            move || {
                let view = viewport.get();
                let sheet =
                    Sheet::new(view.width, view.height, printed_bottom.get(), animate.get());
                sheet.pose(release.get())
            },
            &deps,
            PartialEq::eq,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_scroll_threshold_runs_the_whole_transition_in_place() {
        for (w, h) in [(1280., 760.), (1800., 1000.), (390., 844.), (720., 360.)] {
            let print = Print::layout(w, h, true);
            let sheet = Sheet::new(w, h, print.bottom, true);
            let stage = if sheet.compact {
                sheet.panel + sheet.source
            } else {
                sheet.panel
            };
            assert_eq!(sheet.top + stage, sheet.height);
            if w >= 900. {
                assert_eq!(sheet.height - sheet.top + NAV_CLEARANCE, h);
                assert_eq!(sheet.top - sheet.trigger, NAV_CLEARANCE + 0.045 * h);
            }
            assert!(sheet.panel >= print.bottom);
            assert!(sheet.top + print.bottom - sheet.trigger <= h - 19.);
            assert!(sheet.is_open(sheet.trigger, false));
            assert!(sheet.is_open(sheet.trigger - 0.2 * h, true));
            assert!(!sheet.is_open(sheet.trigger - 0.2 * h, false));
            assert!(!sheet.is_open(sheet.reset, true));
            let at = |ms| sheet.pose(ms / OPEN_MS);
            let before = at(0.);
            let end = at(OPEN_MS);
            assert_eq!(before.demo_y, 0.);
            assert_eq!(before.demo_y, end.demo_y);
            let axis = |pose: FoldPose| {
                if sheet.compact {
                    pose.source_y
                } else {
                    pose.source_x
                }
            };
            let extent = if sheet.compact {
                sheet.panel + sheet.source
            } else {
                w
            };
            assert_eq!(axis(at(0.)), extent);
            assert_eq!(before.panel_scale, 1.);
            assert_eq!(before.entrance, 1.);
            let length = |ms| at(ms).panel_scale * extent;
            // Light the pleats well before most of the panel has moved.
            assert!(length(160.) > length(270.));
            assert!(at(IMPACT_MS / 2.).panel_scale > 0.9);
            assert_eq!(at(IMPACT_MS / 2.).fold, 0.5);
            assert!((length(270.) - axis(at(270.))).abs() < 1e-6);
            assert!(length(520.) - length(620.) > length(320.) - length(420.));
            let split = if sheet.compact { sheet.panel } else { w / 2. };
            for ms in 0..=HANDOFF_MS as u32 {
                assert!(axis(at(ms as f64)) >= split);
            }
            assert!(axis(at(IMPACT_MS)) > axis(at(IMPACT_MS - 130.)));
            assert!(axis(at(IMPACT_MS)) > split);
            let stage_width = if sheet.compact { w } else { w / 2. };
            let stack = IncrementCube::folded_width(stage_width);
            assert!(length(IMPACT_MS) < stack);
            assert!(length(IMPACT_MS + 60.) > 2. * stack);
            assert_eq!(axis(at(HANDOFF_MS)), split);
            assert!((length(HANDOFF_MS) - stack).abs() < 1e-6);
            assert_eq!(at(HANDOFF_MS).entrance, 1.);
            assert_eq!(at(IMPACT_MS - 100.).bar_opacity, 0.);
            let closing = at(IMPACT_MS - 40.).bar_opacity;
            assert!(closing > 0. && closing < 1.);
            for ms in IMPACT_MS as u32..=HANDOFF_MS as u32 + 400 {
                let pose = at(ms as f64);
                assert_eq!(pose.fold, 1.);
                assert_eq!(pose.bar_opacity, 1.);
            }
            // The dark fill recedes in lockstep with the rod's length.
            let length = |pose: &FoldPose| {
                let cube = CubePose::sample(
                    1. - pose.entrance,
                    [0.; 3],
                    (stage_width, sheet.panel),
                    1.,
                    sheet.compact,
                );
                if sheet.compact {
                    cube.width
                } else {
                    cube.height
                }
            };
            let full = length(&at(HANDOFF_MS));
            let crouch = at(HANDOFF_MS + 960.);
            let short = length(&crouch);
            assert_eq!(crouch.bar_opacity, 0.);
            for ms in [500., 675., 900.] {
                let pose = at(HANDOFF_MS + ms);
                let remaining = (length(&pose) - short) / (full - short);
                assert!(0. < remaining && remaining < 1.);
                assert!((pose.bar_opacity - remaining).abs() < 1e-6);
            }
            assert_eq!(at(0.).pairs, at(HANDOFF_MS + 500.).pairs);
            assert_eq!(end.entrance, 0.);
            assert_eq!(end.source_x, w - stage_width);
            assert_eq!(end.source_y, if sheet.compact { sheet.panel } else { 0. });
        }
    }

    #[test]
    fn half_speed_swing_turn_and_recovery_keep_the_drop_at_full_speed() {
        let rate = |ms| (cube_progress(ms + 1.) - cube_progress(ms)) * CUBE_MS;
        let check = |ms, speed: f64| assert!((rate(ms) - speed).abs() < 1e-8);
        check(HANDOFF_MS + 200., 1.);
        check(HANDOFF_MS + 600., 0.5);
        check(HANDOFF_MS + 1200., 0.5);
        check(HANDOFF_MS + 1850., 1.);
        check(OPEN_MS - 500., 0.5);
        for ms in HANDOFF_MS as u32..OPEN_MS as u32 {
            assert!(cube_progress(ms as f64 + 1.) > cube_progress(ms as f64));
        }
        assert_eq!(cube_progress(OPEN_MS), 1.);
    }

    #[test]
    fn without_motion_the_copy_precedes_the_working_demo() {
        let print = Print::layout(390., 844., false);
        assert!(print.ink.is_empty());
        let sheet = Sheet::new(390., 844., print.bottom, false);
        let pose = sheet.pose(1.);
        assert_eq!(pose.entrance, 0.);
        assert!(pose.demo_y > print.bottom);
        assert_eq!(pose.demo_y + sheet.panel + sheet.source, sheet.height);
    }

    #[test]
    fn the_hero_curtain_ends_above_the_themed_language_and_cube_section() {
        let hero = include_str!("hero_section.pax");
        assert_eq!(hero.matches("<HeroCurtain").count(), 1);
        let curtain = hero
            .split_once("<HeroCurtain")
            .unwrap()
            .1
            .split_once("/>")
            .unwrap()
            .0;
        for attribute in ["class=\"hero_sweep\"", "width=100%", "height=100%"] {
            assert!(curtain.contains(attribute));
        }

        let section = include_str!("authoring_section.pax");
        assert!(!section.contains("<Overlay"));
        // A child scroll surface would composite the room over the
        // folding panel, even while the cube itself has zero scale.
        assert!(!section.contains("<Scroller"));
        assert!(!section.contains("<HeroCurtain"));
        assert!(!section.contains("<Impressionist"));
        assert!(!section.contains("<WetPane"));
        assert!(section.contains("<Rectangle class=\"site_ink\""));
        assert!(section.contains("id=authoring_intro"));
        assert!(section.contains("id=cube_stage"));
        assert!(section.contains("<PleatedBlind"));
        assert!(section.contains("<ExampleSourceViewer"));
    }
}
