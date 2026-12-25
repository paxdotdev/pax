use crate::demolition::{folded_width, Demolition, RodPose};
use crate::{
    arcade_button::{ArcadeButton, DemoInk},
    charge_smoke::ChargeSmoke,
    copy_fade,
    hero_outlines::paper_ink::Print,
    pleated_blind::PleatedBlind,
    HeroSection, SiteTheme,
};
use increment_cube::IncrementCube;
use pax_kit::*;

const HOLD_MS: f64 = 420.;
const RETURN_MS: f64 = 320.;
const IMPACT_MS: f64 = 1040.;
const HANDOFF_MS: f64 = IMPACT_MS + 310.;
const CUBE_MS: f64 = 1850.;
const DROP: f64 = 0.555;
const LAND: f64 = 0.73;
// Splice the identical end poses of the rod's anticipation beat.
const WINDUP_MS: f64 = 2. * CUBE_MS * RodPose::LOADED;
const LAUNCH_MS: f64 = 2. * CUBE_MS * RodPose::LAUNCH;
// The pounce runs from RodPose's launch to the apex, crossing the speed ramp.
const FLIGHT_TRIM_MS: f64 = 50.;
const APEX_MS: f64 = CUBE_MS * (0.625 + DROP) - FLIGHT_TRIM_MS;
const OPEN_MS: f64 =
    HANDOFF_MS + WINDUP_MS + CUBE_MS * (1. + DROP + (1. - LAND)) - LAUNCH_MS - FLIGHT_TRIM_MS;
const NAV_CLEARANCE: f64 = 82.;

// A short impulse along the fold axis. The plate settles before the pleats start.
fn tremor(age: f64, compact: bool) -> f64 {
    let amplitude = if compact { 4. } else { 7. };
    let t = (age / 0.36).clamp(0., 1.);
    amplitude * (1. - t).powi(2) * (std::f64::consts::TAU * (3.8 - t) * t).sin()
}

// Run the falling rod at half speed. Borrow time only from the middle
// of the pounce so the pickup and the full-speed drop retain their rates.
fn cube_progress(ms: f64) -> f64 {
    if ms >= OPEN_MS {
        return 1.;
    }
    let elapsed = (ms - HANDOFF_MS).max(0.);
    if elapsed < WINDUP_MS {
        return elapsed / (2. * CUBE_MS);
    }
    let elapsed = LAUNCH_MS + (elapsed - WINDUP_MS);
    let flight = ((elapsed - LAUNCH_MS) / (APEX_MS - LAUNCH_MS)).clamp(0., 1.);
    let t = (elapsed + FLIGHT_TRIM_MS * flight * flight * (3. - 2. * flight)) / CUBE_MS;
    let ramp = |delta: f64| {
        let radius = 0.055;
        if delta.abs() < radius {
            (delta + radius).powi(2) / (4. * radius)
        } else {
            delta.max(0.)
        }
    };
    0.5 * t + 0.5 * ramp(t - 2. * DROP) - 0.5 * (t - LAND - DROP).max(0.)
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
    pub title_width: Property<f64>,
    pub title_height: Property<f64>,
    pub subtitle_height: Property<f64>,
    pub title_ink: Property<Vec<PathElement>>,
    pub subtitle_ink: Property<Vec<PathElement>>,
    pub copy_target: Property<f64>,
    pub copy_playhead: Property<f64>,
    pub lift_heading: Property<f64>,
    pub lift_subtitle: Property<f64>,
    pub button_size: Property<f64>,
    pub button_y: Property<f64>,
    pub depression: Property<f64>,
    pub smoke_age: Property<f64>,
    pub shake: Property<f64>,
    pub showing: Property<bool>,
    pub progress: Property<f64>,
    pub recovery: Property<f64>,
    pub pose: Property<FoldPose>,
    pub editor: Property<EditorPose>,
}

#[pax]
#[derive(PartialEq)]
pub struct EditorPose {
    pub intro: bool,
    pub demo_y: f64,
    pub source_x: f64,
    pub source_y: f64,
    pub sliding: bool,
}

#[pax]
#[derive(PartialEq)]
pub struct FoldPose {
    pub editor: EditorPose,
    pub entrance: f64,
    pub sheet_opacity: f64,
    pub panel_scale: f64,
    pub fold: f64,
    pub pairs: f64,
    pub bar_opacity: f64,
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Sheet {
    width: f64,
    height: f64,
    top: f64,
    panel: f64,
    source: f64,
    compact: bool,
}

impl Interpolatable for Sheet {}

impl Sheet {
    fn compact(width: f64, viewport: f64) -> bool {
        width < 900. && width < viewport
    }

    fn available_height(width: f64, viewport: f64) -> f64 {
        let minimum = if Self::compact(width, viewport) {
            640.
        } else {
            320.
        };
        (viewport - NAV_CLEARANCE).max(minimum)
    }

    fn new(width: f64, viewport: f64, bottom: f64, animate: bool) -> Self {
        let compact = Self::compact(width, viewport);
        let top = if animate { 0. } else { bottom + 32. };
        // In portrait the closed blind spans both the cube and editor rows.
        let mut stage = Self::available_height(width, viewport);
        if animate {
            stage = stage.max(bottom + 24.);
        }
        let panel = if compact { stage / 2. } else { stage };
        Self {
            width,
            height: top + stage,
            top,
            panel,
            source: panel,
            compact,
        }
    }

    fn visible_fraction(self, offset: f64, viewport: f64) -> f64 {
        let overlap = self.height.min(offset + viewport) - offset.max(0.);
        (overlap / self.height.min(viewport).max(1.)).clamp(0., 1.)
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
        let stack = folded_width(width);
        let (span, travel) = if self.compact {
            (self.panel + self.source, self.source)
        } else {
            (self.width, width)
        };

        // Light the ridges before the editor takes up the slack. The
        // pleats keep accelerating while the editor brakes at the split.
        let run = segment(0., IMPACT_MS);
        let pull = run.powi(4) * (1.8 - 0.8 * run);
        let compressed = 0.82 * stack;
        let distance = (span - compressed) * pull;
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

        // Keep the hinge planted. Recover the lost thickness once, braking
        // to a stop at the exact width of the rod that takes over.
        let folded = if ms < IMPACT_MS {
            span - distance
        } else {
            stack - (stack - compressed) * (1. - segment(IMPACT_MS, HANDOFF_MS)).powi(3)
        };
        let progress = cube_progress(ms);
        // Close the gaps once, even as the stack relaxes. Hold the solid
        // silhouette through the handoff so pleats and grain never overlap.
        let closed = ease(IMPACT_MS - 75., IMPACT_MS);
        let steel = RodPose::compression(progress);
        FoldPose {
            editor: EditorPose {
                intro: release == 0.,
                demo_y: self.top,
                source_x: if self.compact { 0. } else { editor },
                sliding: ms > 0. && ms < HANDOFF_MS,
                source_y: if self.compact { editor } else { 0. },
            },
            entrance: 1. - progress,
            sheet_opacity: if progress == 0. { 1. } else { 0. },
            panel_scale: folded / span.max(1.),
            fold: ease(0., IMPACT_MS),
            pairs: (span / 108.).round().clamp(7., 20.),
            bar_opacity: closed * (1. - steel),
        }
    }
}

impl AuthoringSection {
    // Only the native button can qualify a click, tap or keyboard activation.
    // Until then the cap is the only thing that moves.
    pub fn show_example(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        if !self.animate.get() || self.showing.get() || !self.editor.get().intro {
            return;
        }
        self.showing.set(true);
        // Dust and tremor share a clock, independent of the fold.
        self.smoke_age
            .local()
            .ease_to(2., Duration::Seconds(2.into()), EasingCurve::Linear);
        let progress = self.progress.local();
        progress.ease_to(
            0.,
            Duration::Milliseconds(HOLD_MS.into()),
            EasingCurve::Linear,
        );
        progress.ease_to_later(
            1.,
            Duration::Milliseconds(OPEN_MS.into()),
            EasingCurve::Linear,
        );
    }

    fn depress(&self) {
        self.depression.local().ease_to(
            1.,
            Duration::Milliseconds(76.into()),
            EasingCurve::OutQuad,
        );
    }

    fn spring_back(&self) {
        // Even a tap shorter than one frame should visibly bottom out.
        self.depression.local().ease_to_later(
            0.,
            Duration::Milliseconds(162.into()),
            EasingCurve::OutBack,
        );
    }

    pub fn press(&mut self, _: &NodeContext, event: Event<MouseDown>) {
        if event.mouse.button == MouseButton::Left {
            self.depress();
        }
    }

    pub fn release(&mut self, _: &NodeContext, event: Event<MouseUp>) {
        if event.mouse.button == MouseButton::Left {
            self.spring_back();
        }
    }

    pub fn cancel(&mut self, _: &NodeContext, _: Event<MouseCancel>) {
        self.spring_back();
    }

    pub fn touch_start(&mut self, _: &NodeContext, _: Event<TouchStart>) {
        self.depress();
    }

    pub fn touch_end(&mut self, _: &NodeContext, _: Event<TouchEnd>) {
        self.spring_back();
    }

    pub fn touch_cancel(&mut self, _: &NodeContext, _: Event<TouchCancel>) {
        self.spring_back();
    }

    pub fn copy_visibility(&mut self, ctx: &NodeContext, event: Event<ViewportProximityChange>) {
        self.copy_target.set_if_neq(copy_fade::target(ctx, event));
    }

    pub fn handle_mount(&mut self, ctx: &NodeContext) {
        copy_fade::bind(ctx, &self.copy_target, &self.copy_playhead);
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
        let age = self.smoke_age.local();
        let portrait = compact.clone();
        let shake_deps = [age.untyped(), portrait.untyped()];
        self.shake.replace_with(LocalProperty::computed_with_cutoff(
            move || tremor(age.get(), portrait.get()),
            &shake_deps,
            PartialEq::eq,
        ));
        let content_height = self.content_height.local();
        let sheet_height = self.sheet_height.local();
        let panel_height = self.panel_height.local();
        let source_height = self.source_height.local();
        let margin = self.margin.local();
        let top = self.top.local();
        let subtitle = self.subtitle.local();
        let subtitle_size = self.subtitle_size.local();
        let title_size = self.title_size.local();
        let title_width = self.title_width.local();
        let title_height = self.title_height.local();
        let subtitle_height = self.subtitle_height.local();
        let title_ink = self.title_ink.local();
        let subtitle_ink = self.subtitle_ink.local();
        let button_size = self.button_size.local();
        let button_y = self.button_y.local();
        let layout = LocalProperty::new(Sheet::default());
        let measured = layout.clone();
        let arrange = move || {
            let view = viewport.get();
            let enabled = gpu.get() && !reduced.get();
            let stage = Sheet::available_height(view.width, view.height);
            let print = Print::layout(view.width, stage, enabled);
            let sheet = Sheet::new(view.width, view.height, print.bottom, enabled);
            measured.set_if_neq(sheet);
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
            title_width.set_if_neq(print.title_width);
            title_height.set_if_neq(print.title_height);
            subtitle_height.set_if_neq(print.subtitle_height);
            title_ink.set(print.title_ink);
            subtitle_ink.set(print.subtitle_ink);
            button_size.set_if_neq(print.button_size);
            button_y.set_if_neq(print.button_y);
        };
        arrange();
        ctx.subscribe(&deps, arrange);

        let viewport = ctx.viewport.clone();
        let offset = self.offset.local();
        let animate = self.animate.local();
        let sheet = layout.clone();
        let deps = [
            viewport.untyped(),
            offset.untyped(),
            animate.untyped(),
            sheet.untyped(),
        ];
        let exposure = LocalProperty::computed(
            move || {
                let active = animate.get();
                let visible = if active {
                    sheet
                        .get()
                        .visible_fraction(offset.get(), viewport.get().height)
                } else {
                    0.
                };
                (active, visible)
            },
            &deps,
        );
        let release = self.progress.local();
        let recovery = self.recovery.local();
        let fade = recovery.clone();
        let reset = release.clone();
        ctx.watch(&paxel! {self.recovery >= 1}, move |_, finished: bool| {
            if finished {
                reset.set(0.);
                fade.set(0.);
            }
        });
        let fade = recovery.clone();
        let clock = release.clone();
        let showing = self.showing.local();
        let depression = self.depression.local();
        let smoke_age = self.smoke_age.local();
        // Visibility can only rearm the demo. The native button owns activation.
        ctx.watch(&exposure, move |previous, (active, visible)| {
            let changed_mode = previous.is_none_or(|(was_active, _)| was_active != active);
            if !active || changed_mode || visible == 0. {
                fade.cancel_transitions();
                fade.set_if_neq(0.);
                let target = if active { 0. } else { 1. };
                if showing.get() || clock.get() != target {
                    clock.cancel_transitions();
                    clock.set_if_neq(target);
                    showing.set_if_neq(false);
                }
                depression.cancel_transitions();
                depression.set_if_neq(0.);
                smoke_age.cancel_transitions();
                smoke_age.set_if_neq(0.);
            } else if visible <= 0.2 && showing.get() {
                // Freeze the demo beneath the returning print. During the
                // initial charge delay the print is already flat and visible.
                showing.set(false);
                smoke_age.cancel_transitions();
                smoke_age.set_if_neq(0.);
                clock.cancel_transitions();
                if clock.get() > 0. {
                    fade.ease_to(
                        1.,
                        Duration::Milliseconds(RETURN_MS.into()),
                        EasingCurve::OutQuad,
                    );
                }
            }
        });
        let deps = [layout.untyped(), release.untyped(), recovery.untyped()];
        self.pose.replace_with(LocalProperty::computed_with_cutoff(
            move || layout.get().pose(release.get()).recover(recovery.get()),
            &deps,
            PartialEq::eq,
        ));
        // Once the editor lands, only the cube should invalidate paint.
        let pose = self.pose.local();
        let deps = [pose.untyped()];
        self.editor
            .replace_with(LocalProperty::computed_with_cutoff(
                move || pose.get().editor,
                &deps,
                PartialEq::eq,
            ));
    }
}

impl FoldPose {
    fn recover(mut self, opacity: f64) -> Self {
        if opacity > 0. {
            self.panel_scale = 1.;
            self.fold = 0.;
            self.sheet_opacity = opacity;
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scroll_only_rearms_the_native_demo_and_static_mode_skips_the_intro() {
        crate::scroll_story::with_scroll_context(|ctx, settle| {
            let mut demo = AuthoringSection::default();
            demo.gpu.local().set(true);
            demo.handle_mount(ctx);
            settle();
            let height = demo.sheet_height.get();
            let span = height.min(ctx.viewport.get().height);
            let position = demo.offset.local();
            let progress = demo.progress.local();
            let fade = demo.recovery.local();
            for from_top in [true, false] {
                let scroll = |fraction: f64| {
                    position.set(if from_top {
                        height - fraction * span
                    } else {
                        fraction * span - ctx.viewport.get().height
                    });
                    settle();
                };
                scroll(0.);
                scroll(0.75);
                assert!(!demo.showing.get());
                assert_eq!(progress.get(), 0.);
                demo.show_example(ctx, Event::new(ButtonClick {}));
                assert!(demo.showing.get());
                progress.cancel_transitions();
                progress.set(0.4);
                scroll(0.21);
                assert!(demo.showing.get());
                scroll(0.19);
                assert!(!demo.showing.get());
                assert_eq!(progress.get(), 0.4);
                fade.cancel_transitions();
                fade.set(1.);
                settle();
                assert_eq!((progress.get(), fade.get()), (0., 0.));
                scroll(1.);
                demo.show_example(ctx, Event::new(ButtonClick {}));
                assert!(demo.showing.get());
                scroll(0.);
                assert!(!demo.showing.get());
                assert_eq!((progress.get(), fade.get()), (0., 0.));
            }
            position.set(0.);
            demo.reduced_motion.local().set(true);
            settle();
            assert_eq!(progress.get(), 1.);
            demo.reduced_motion.local().set(false);
            settle();
            assert_eq!(progress.get(), 0.);
            demo.gpu.local().set(false);
            settle();
            assert_eq!(progress.get(), 1.);
        });
    }

    #[test]
    fn tremor_settles_before_the_fold_on_both_axes() {
        for compact in [false, true] {
            assert_eq!(tremor(0., compact), 0.);
            assert!(tremor(0.024, compact) > 3.);
            assert!(tremor(0.077, compact) < -2.);
            assert_eq!(tremor(HOLD_MS / 1000., compact), 0.);
            assert_eq!(tremor(2., compact), 0.);
        }
    }

    #[test]
    fn the_example_opens_in_place_on_both_axes() {
        for (w, h) in [(1280., 760.), (1800., 1000.), (390., 844.), (720., 360.)] {
            let print = Print::layout(w, Sheet::available_height(w, h), true);
            let sheet = Sheet::new(w, h, print.bottom, true);
            let stage = if sheet.compact {
                sheet.panel + sheet.source
            } else {
                sheet.panel
            };
            assert_eq!(sheet.top + stage, sheet.height);
            if w >= 900. {
                assert_eq!(sheet.height - sheet.top + NAV_CLEARANCE, h);
            }
            assert!(stage >= print.bottom);
            assert_eq!(sheet.visible_fraction(0., h), 1.);
            assert_eq!(sheet.visible_fraction(-h, h), 0.);
            assert_eq!(sheet.visible_fraction(stage, h), 0.);
            let sliver = 0.15 * stage.min(h);
            for offset in [sliver - h, stage - sliver] {
                assert!((sheet.visible_fraction(offset, h) - 0.15).abs() < 1e-6);
            }
            let at = |ms| sheet.pose(ms / OPEN_MS);
            let before = at(0.);
            let end = at(OPEN_MS);
            assert_eq!(before.editor.demo_y, 0.);
            assert_eq!(before.editor.demo_y, end.editor.demo_y);
            let axis = |pose: FoldPose| {
                if sheet.compact {
                    pose.editor.source_y
                } else {
                    pose.editor.source_x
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
            let stack = folded_width(stage_width);
            let mut previous = length(IMPACT_MS);
            assert!(previous > 0.8 * stack && previous < stack);
            for ms in IMPACT_MS as u32 + 1..=HANDOFF_MS as u32 {
                let width = length(ms as f64);
                assert!(width >= previous && width <= stack + 1e-6);
                previous = width;
            }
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
            // Fitting the rod to the floor does not expose steel. The sheet
            // fill recedes with the shortening that happens on the rebound.
            let length = |pose: &FoldPose| {
                let cube = RodPose::sample(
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
            let full = stage_width.min(sheet.panel);
            assert_eq!(at(HANDOFF_MS + 1020.).bar_opacity, 1.);
            let crouch = at(HANDOFF_MS + 1450.);
            let short = length(&crouch);
            assert_eq!(crouch.bar_opacity, 0.);
            for ms in [1100., 1250., 1400.] {
                let pose = at(HANDOFF_MS + ms);
                let remaining = (length(&pose) - short) / (full - short);
                assert!(0. < remaining && remaining < 1.);
                assert!((pose.bar_opacity - remaining).abs() < 1e-6);
            }
            assert_eq!(at(0.).pairs, at(HANDOFF_MS + 500.).pairs);
            assert_eq!(end.entrance, 0.);
            assert!(at(HANDOFF_MS + 1.).editor == end.editor);
            assert_eq!(end.editor.source_x, w - stage_width);
            assert_eq!(
                end.editor.source_y,
                if sheet.compact { sheet.panel } else { 0. }
            );
        }
    }

    #[test]
    fn the_print_returns_in_place_over_a_stationary_demo() {
        for (w, h) in [(1280., 800.), (390., 844.)] {
            let sheet = Sheet::new(w, h, 0., true);
            for progress in [0.18, 0.65, 1.] {
                let frozen = sheet.pose(progress);
                for opacity in [0.1, 0.5, 0.9] {
                    let pose = sheet.pose(progress).recover(opacity);
                    assert!(pose.editor == frozen.editor);
                    assert_eq!(pose.entrance, frozen.entrance);
                    assert_eq!(pose.panel_scale, 1.);
                    assert_eq!(pose.fold, 0.);
                    assert_eq!(pose.sheet_opacity, opacity);
                }
            }
        }
    }

    #[test]
    fn half_speed_swing_turn_and_recovery_keep_the_drop_at_full_speed() {
        let rate = |ms| (cube_progress(ms + 1.) - cube_progress(ms)) * CUBE_MS;
        let check = |ms, speed: f64| assert!((rate(ms) - speed).abs() < 1e-8);
        check(HANDOFF_MS + 200., 0.5);
        check(HANDOFF_MS + 600., 0.5);
        check(HANDOFF_MS + 1200., 0.5);
        let launch = HANDOFF_MS + WINDUP_MS;
        for (bounds, portrait) in [((720., 820.), false), ((390., 360.), true)] {
            let pose = |t| RodPose::sample(t, [0.; 3], bounds, 1., portrait);
            assert!(pose(RodPose::LOADED) == pose(RodPose::LAUNCH));
            assert!(pose(cube_progress(launch - 8.)) != pose(RodPose::LOADED));
            assert!(pose(cube_progress(launch + 8.)) != pose(RodPose::LAUNCH));
        }
        assert!(cube_progress(launch - 1.) < RodPose::LOADED);
        assert!((cube_progress(launch) - RodPose::LAUNCH).abs() < 1e-8);
        assert!(cube_progress(launch + 1.) > RodPose::LAUNCH);
        assert!((cube_progress(launch + 590.1) - 0.625).abs() < 1e-8);
        assert!((OPEN_MS - 4557.85).abs() < 1e-8);
        check(launch + 657.1, 1.);
        check(OPEN_MS - 500., 0.5);
        for ms in HANDOFF_MS as u32..OPEN_MS as u32 {
            let ms = ms as f64;
            assert!(cube_progress(ms + 1.) > cube_progress(ms));
        }
        assert_eq!(cube_progress(OPEN_MS), 1.);
    }

    #[test]
    fn without_motion_the_copy_precedes_the_working_demo() {
        let print = Print::layout(390., Sheet::available_height(390., 844.), false);
        assert!(print.title_ink.is_empty() && print.subtitle_ink.is_empty());
        let sheet = Sheet::new(390., 844., print.bottom, false);
        let pose = sheet.pose(1.);
        assert_eq!(pose.entrance, 0.);
        assert!(pose.editor.demo_y > print.bottom);
        assert_eq!(
            pose.editor.demo_y + sheet.panel + sheet.source,
            sheet.height
        );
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
        // Only the dust needs its own foreground surface. A scroll surface
        // around the room would composite it over the folding panel.
        let (foreground, stage) = section.split_once("<Frame id=cube_stage").unwrap();
        assert!(foreground.contains("<Scroller id=charge_strip"));
        assert!(!stage.contains("<Scroller"));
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
