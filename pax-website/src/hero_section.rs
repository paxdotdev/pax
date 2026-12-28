use crate::scroll_story::{follow_exit, Exit};
use crate::{site_shell::LogoNavigation, GetStarted, GlassAction, HeroCurtain, RotatingHeadline, SiteLogo, SiteTheme};
use pax_kit::*;

#[pax]
#[has_helpers]
#[file("hero_section.pax")]
pub struct HeroSection {
    pub light_mode: Property<bool>,
    pub get_started_height: Property<f64>,
    pub content_height: Property<f64>,
    pub _height_bound: Property<bool>,
    pub compact: Property<bool>,
    pub font_px: Property<f64>,
    pub headline_cap_top: Property<f64>,
    pub logo_width: Property<f64>,
    pub logo_progress: Property<f64>,
    pub radiance_enabled: Property<bool>,
    pub logo_visible: Property<bool>,
    pub playhead_ms: Property<f64>,
    pub intro_light_x: Property<f64>,
    pub intro_light_y: Property<f64>,
    pub light_brightness: Property<f64>,
    pub idle_light_x: Property<f64>,
    pub idle_light_y: Property<f64>,
    pub return_light_x: Property<f64>,
    pub return_light_y: Property<f64>,
    pub return_brightness: Property<f64>,
    pub _light_last_ms: Property<f64>,
    pub _vertical_padding: Property<f64>,
    pub logo_docked: Property<bool>,
    pub _portal_ready: Property<bool>,
    pub portal_departure: Property<f64>,
    pub portal_lift: Property<f64>,
    pub portal_scale: Property<f64>,
    pub _last_ms: Property<f64>,
    pub _last_content_height: Property<f64>,
    pub theme_replay_pending: Property<bool>,
    #[pax(rust)]
    pub last_light_mode: bool,
    #[pax(rust)]
    pub settle: FrameSettle,
    pub _logo_started: Property<bool>,
    pub _logo_was_docked: Property<bool>,
    pub _logo_return_pending: Property<bool>,
    pub scroll_y: Property<f64>,
    pub exit_playhead: Property<f64>,
    pub lift_logo: Property<f64>,
    pub track_heading: Property<f64>,
    pub track_declare: Property<f64>,
    pub track_ship: Property<f64>,
    pub track_website: Property<f64>,
    pub track_start: Property<f64>,
    pub track_github: Property<f64>,
    pub track_snippet: Property<f64>,
    pub lift_heading: Property<f64>,
    pub lift_declare: Property<f64>,
    pub lift_ship: Property<f64>,
    pub lift_website: Property<f64>,
    pub lift_start: Property<f64>,
    pub lift_github: Property<f64>,
    pub lift_snippet: Property<f64>,
    pub reduced_motion: Property<bool>,
}

#[helpers]
impl HeroSection {
    // The snippet is the last child of the centered content stack. Clock 400
    // is its top reaching the viewport edge; earlier beats are in scroll pixels.
    // Stretch only the final beat when the AI tab makes the snippet taller.
    pub fn exit_clock(scroll: f64, viewport: f64, content: f64, snippet: f64) -> f64 {
        if scroll <= 0.0 || content <= 0.0 || snippet <= 0.0 {
            return 0.0;
        }
        let snippet_top = content + (viewport - content).max(0.0) * 0.5
            - HERO_BOTTOM_INSET - snippet;
        let offset = scroll - snippet_top;
        if offset < 0.0 {
            (400.0 + offset).max(0.0)
        } else {
            400.0 + 100.0 * (offset / (snippet - 40.0).max(1.0)).min(1.0)
        }
    }

    pub fn lift(progress: f64, growth_percent: f64) -> Transform2D {
        // Resolve the pivot against the painted element, not the Stacker cell
        // whose intrinsic size may depend on that same element.
        let center = Some([Size::Percent(50.0.into()); 2]);
        let eased = progress * (2.0 - progress);
        Transform2D {
            translate: center,
            anchor: center,
            scale: Some([Size::Percent((100.0 + growth_percent * eased).into()); 2]),
            ..Default::default()
        }
    }
}

impl HeroSection {
    pub fn handle_mount(&mut self, ctx: &NodeContext) {
        let now = ctx.elapsed_time_millis() as f64;
        self._last_ms.set(now);
        self._light_last_ms.set(now);
        self.logo_visible.set(true);
        self._last_content_height.set(self.content_height.get());
        self.last_light_mode = self.light_mode.get();
        self.settle = FrameSettle::default();
        self._height_bound.set(false);
        self.bind_layout(ctx);
        self.bind_departure();
        if let Ok(reduced) = ctx.with_store(|motion: &mut crate::site_theme::ReducedMotion| motion.0.clone()) {
            let deps = [reduced.untyped()];
            self.reduced_motion.replace_with(LocalProperty::computed(move || reduced.get(), &deps));
        }
        let scroll = self.scroll_y.local();
        let viewport = ctx.viewport.clone();
        let content = self.content_height.local();
        let snippet = self.get_started_height.local();
        let deps = [scroll.untyped(), viewport.untyped(), content.untyped(), snippet.untyped()];
        let target = LocalProperty::computed_with_cutoff(
            move || Self::exit_clock(scroll.get(), viewport.get().height, content.get(), snippet.get()),
            &deps,
            f64::eq,
        );
        self.exit_playhead.replace_with(follow_exit(
            ctx.elapsed_millis.clone(), target, self.reduced_motion.local(), Exit::Hero,
        ));
        if let Ok(present) = ctx.with_store(|nav: &mut LogoNavigation| nav.hero_present.clone()) {
            present.local().set(true);
        }
        if let Ok(nav) = ctx.with_store(|nav: &mut LogoNavigation| nav.clone()) {
            let progress = nav.portal_progress.local();
            self.portal_departure.replace_with(LocalProperty::computed(
                move || crate::logo_portal::hero_departure(progress.get()),
                &[nav.portal_progress.untyped()],
            ));
            let width = self.logo_width.local();
            let nav_width = nav.nav_logo_width.clone();
            let deps = [width.untyped(), nav_width.untyped()];
            self.portal_scale.replace_with(LocalProperty::computed(
                move || (nav_width.get() * 1.35 / width.get().max(1.0)).min(1.0),
                &deps,
            ));
        }
    }

    pub fn handle_pre_render(&mut self, ctx: &NodeContext) {
        // The home mount handler runs before all of its descendants and the nav
        // exist. Arm its subscription once the initial tree has been mounted.
        self._portal_ready.set_if_neq(true);
        let previous_height = self._last_content_height.get();
        if !self._height_bound.get() {
            self._height_bound
                .set(crate::section_layout::bind_height_with_padding(
                    ctx,
                    "hero_content",
                    &self.content_height,
                    &self._vertical_padding,
                ));
        }
        let height = self.content_height.get();
        self._last_content_height.set(height);
        let now = ctx.elapsed_time_millis() as f64;
        let elapsed = (now - self._last_ms.get()).max(0.0);
        self._last_ms.set(now);
        let light = self.light_mode.get();
        if light != self.last_light_mode {
            self.last_light_mode = light;
            // A nav or Paxflix switch can happen while this logo is offscreen.
            self.rewind_for_theme();
        }
        self.update_logo_return(ctx, now, elapsed);
        if !self._logo_started.get() {
            let replay = self.theme_replay_pending.get();
            if replay && (!self.logo_visible.get() || self.logo_docked.get() || self.portal_departure.get() > 0.0) {
                // A switch from the nav or Paxflix must not spend the intro offscreen.
                self.settle = FrameSettle::default();
                return;
            }
            let start = if replay {
                LogoStart::ThemeReplay
            } else {
                LogoStart::FirstReveal
            };
            if !self.settle.ready(now, elapsed, height - previous_height, start) {
                return;
            }
            if replay {
                self.theme_replay_pending.set(false);
            }
            self._logo_started.set(true);
            self._light_last_ms.set(now);
        }
    }

    pub fn replay_logo(&mut self, ctx: &NodeContext, _: Event<ButtonClick>) {
        if !self._logo_return_pending.get() && !self.theme_replay_pending.get() {
            self.begin_light_pickup(ctx.elapsed_time_millis() as f64);
            self._logo_started.set(true);
        }
    }

    fn restart_logo_clock(&self, now: f64) {
        self.playhead_ms.set(0.0);
        self._light_last_ms.set(now);
        // A global palette change still gets its settled-frame window.
        if !self.theme_replay_pending.get() {
            self._logo_started.set(true);
        }
    }

    fn rewind_for_theme(&mut self) {
        self.theme_replay_pending.set_if_neq(true);
        self._logo_started.set_if_neq(false);
        if !self._logo_return_pending.get() {
            self.playhead_ms.set_if_neq(0.0);
        }
        self.settle = FrameSettle::default();
    }

    pub fn advance_logo(&mut self, ctx: &NodeContext) {
        if self.theme_replay_pending.get() || self._logo_return_pending.get() {
            return;
        }
        let now = ctx.elapsed_time_millis() as f64;
        let elapsed = (now - self._light_last_ms.get()).max(0.0);
        self._light_last_ms.set(now);
        let millis = self.playhead_ms.get() + elapsed;
        self.playhead_ms.set(millis);
        // The idle sweep starts at the intro's stationary handoff at 2100ms.
        let (x, y) = crate::site_logo::idle_light_position(millis - 2100.0);
        self.idle_light_x.set(x);
        self.idle_light_y.set(y);
    }

    pub fn logo_visibility(&mut self, ctx: &NodeContext, event: Event<ViewportProximityChange>) {
        self.logo_visible.set(event.current.is_in_viewport());
        self._light_last_ms.set(ctx.elapsed_time_millis() as f64);
    }


    fn begin_light_pickup(&self, now: f64) {
        let idle = self.playhead_ms.get() >= 2100.0;
        let (x, y) = if idle {
            (self.idle_light_x.get(), self.idle_light_y.get())
        } else {
            (self.intro_light_x.get(), self.intro_light_y.get())
        };
        self.return_light_x.set(x);
        self.return_light_y.set(y);
        self.return_brightness.set(self.light_brightness.get());
        self.playhead_ms.set(-200.0);
        self._light_last_ms.set(now);
    }

    fn advance_return_light(&self, elapsed: f64) -> bool {
        let next = (self.playhead_ms.get() + elapsed.max(0.0)).min(0.0);
        self.playhead_ms.set_if_neq(next);
        next == 0.0
    }

    fn update_logo_return(&mut self, ctx: &NodeContext, now: f64, elapsed: f64) {
        let docked = self.logo_docked.get();
        let was_docked = self._logo_was_docked.get();
        let pending = self._logo_return_pending.get();
        if docked == was_docked && !pending {
            return;
        }
        let light_ready = !pending || self.advance_return_light(elapsed);
        let hidden = ctx
            .with_store(|nav: &mut LogoNavigation| nav.hidden.get())
            .unwrap_or(false);
        let action = logo_return_action(
            was_docked,
            docked,
            hidden,
            pending,
            self.portal_departure.get(),
        );
        self._logo_was_docked.set_if_neq(docked);
        match action {
            LogoReturnAction::Stage => {
                // Bring the initial pose home before unfurling, so none of the
                // reveal is spent offscreen during the reverse portal trip.
                self._logo_return_pending.set(true);
                self.begin_light_pickup(now);
            }
            LogoReturnAction::Replay if light_ready => {
                self._logo_return_pending.set(false);
                self.restart_logo_clock(now);
            }
            LogoReturnAction::Cancel => {
                // A reversal or source drawer interruption must not launch a
                // new intro while the logo is leaving for the navigation.
                self._logo_return_pending.set(false);
                self.playhead_ms.set(if self.theme_replay_pending.get() { 0.0 } else { 2100.0 });
                self._light_last_ms.set(now);
            }
            LogoReturnAction::Replay | LogoReturnAction::None => {}
        }
    }

    fn bind_departure(&self) {
        // Each exit track holds at its endpoints while neighboring tracks animate.
        // Keep the held subtrees out of the transform and opacity updates.
        for (track, lift) in [
            (&self.track_heading, &self.lift_heading),
            (&self.track_declare, &self.lift_declare),
            (&self.track_ship, &self.lift_ship),
            (&self.track_website, &self.lift_website),
            (&self.track_start, &self.lift_start),
            (&self.track_github, &self.lift_github),
            (&self.track_snippet, &self.lift_snippet),
        ] {
            let input = track.local();
            let deps = [input.untyped()];
            lift.replace_with(LocalProperty::computed_with_cutoff(
                move || input.get(),
                &deps,
                f64::eq,
            ));
        }
    }

    fn bind_layout(&self, ctx: &NodeContext) {
        crate::section_layout::bind_compact(ctx, &self.compact, 900.0);
        let width = ctx.bounds_self.clone();
        let deps = [width.untyped()];
        let font_px = self.font_px.local();
        let headline_cap_top = self.headline_cap_top.local();
        let logo_width = self.logo_width.local();
        let vertical_padding = self._vertical_padding.local();
        let update = move || {
            let width = width.get().0;
            // Match the CTA-to-card gap: stack gutter, CLI tab row, then the card gutter.
            let top_inset = if width < 900.0 { 24.0 } else { 24.0 + 56.0 };
            vertical_padding.set_if_neq(top_inset + HERO_BOTTOM_INSET);
            let text_width = if width < 900.0 {
                width - 48.0
            } else {
                width * 0.88 * 0.66
            };
            // Reserve the widest first line (Build eye-catching) for every word.
            let font_size = (text_width / 10.4).clamp(23.0, 90.0);
            font_px.set_if_neq(font_size);
            let target_logo_width = if width < 900.0 {
                // Reserve View Source's 112px width and a 24px gap on the shared top row.
                ((width - 48.0).min(300.0) * 0.8).min((width - 184.0).max(1.0))
            } else {
                width * 0.88 * 0.28
            };
            logo_width.set_if_neq(target_logo_width);
            // In the stacked layout the logo and its gutter precede the first line.
            let above_heading = if width < 900.0 {
                target_logo_width * 463.95 / 920.72 + 32.0
            } else {
                0.0
            };
            headline_cap_top.set_if_neq(top_inset + above_heading + font_size * 0.28);
        };
        update();
        ctx.subscribe(&deps, update);
    }

    pub fn bind_logo_portal(&mut self, ctx: &NodeContext) {
        // get_node_interface() addresses the containing component; this inline
        // handler needs the home Group itself, whose footprint stays put.
        let Some(home) = ctx.expanded_node.upgrade().map(NodeInterface::from) else {
            return;
        };
        let Ok(nav) = ctx.with_store(|nav: &mut LogoNavigation| nav.clone()) else {
            return;
        };
        let geometry = home.transform_and_bounds();
        let ready = self._portal_ready.local();
        let deps = [geometry.untyped(), ready.untyped()];
        // Measure the reserved home once per layout change. The scaled child
        // must never feed back into either the lift or the docking threshold.
        let home = LocalProperty::computed_with_cutoff(
            move || {
                if !ready.get() {
                    return None;
                }
                let frame = geometry.get();
                let (width, height) = frame.bounds;
                let top = frame
                    .corners()
                    .iter()
                    .map(|p| p.y)
                    .fold(f64::INFINITY, f64::min);
                (width > 0.
                    && height > 0.
                    && width.is_finite()
                    && height.is_finite()
                    && top.is_finite())
                .then_some(LogoHome { top, height })
            },
            &deps,
            PartialEq::eq,
        );

        let anchor = home.clone();
        self.portal_lift
            .replace_with(LocalProperty::computed_with_cutoff(
                move || anchor.get().map_or(0., LogoHome::travel),
                &[home.untyped()],
                PartialEq::eq,
            ));
        let anchor = home.clone();
        let scroll = self.scroll_y.local();
        let reduced = self.reduced_motion.local();
        let depart = self.portal_departure.local();
        let deps = [
            anchor.untyped(),
            scroll.untyped(),
            reduced.untyped(),
            depart.untyped(),
        ];
        self.lift_logo
            .replace_with(LocalProperty::computed_with_cutoff(
                move || {
                    if reduced.get() {
                        0.
                    } else {
                        anchor
                            .get()
                            .map_or(0., |home| home.lift(scroll.get(), depart.get()))
                    }
                },
                &deps,
                PartialEq::eq,
            ));

        let scroll = self.scroll_y.local();
        let hidden = nav.hidden.local();
        let bottom = nav.nav_bottom;
        let deps = [
            home.untyped(),
            scroll.untyped(),
            bottom.untyped(),
            hidden.untyped(),
        ];
        let docking = LocalProperty::computed(
            move || {
                if hidden.get() {
                    Some(false)
                } else {
                    home.get()?.dock_request(scroll.get(), bottom.get())
                }
            },
            &deps,
        );
        let docked = self.logo_docked.local();
        let nav_docked = nav.hero_docked.local();
        ctx.watch(&docking, move |_, request| {
            if let Some(next) = request {
                docked.set_if_neq(next);
                nav_docked.set_if_neq(next);
            }
        });
    }

    pub fn on_unmount(&mut self, ctx: &NodeContext) {
        if let Ok(present) = ctx.with_store(|nav: &mut LogoNavigation| nav.hero_present.clone()) {
            present.local().set(false);
        }
        if let Ok(docked) = ctx.with_store(|nav: &mut LogoNavigation| nav.hero_docked.clone()) {
            docked.local().set(false);
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct FrameSettle {
    started: Option<f64>,
    quiet_ms: f64,
}

enum LogoStart {
    FirstReveal,
    ThemeReplay,
}

impl FrameSettle {
    fn ready(&mut self, now: f64, dt: f64, height_change: f64, start: LogoStart) -> bool {
        let Some(started) = self.started else {
            self.started = Some(now);
            return false; // Only count intervals observed after this intro was armed.
        };
        // A late frame can still have a settled layout. Theme replay also waits
        // for frame times to recover after the palette change.
        let (cadence_ready, max_wait) = match start {
            LogoStart::FirstReveal => (true, 5000.0),
            LogoStart::ThemeReplay => (dt <= 40.0, 900.0),
        };
        self.quiet_ms = if cadence_ready && height_change.abs() < 0.5 {
            self.quiet_ms + dt
        } else {
            0.0
        };
        self.quiet_ms >= 100.0 || now - started >= max_wait
    }
}

const HERO_BOTTOM_INSET: f64 = 26.0 + 28.0 + 8.0;

#[derive(Clone, Copy, Default, PartialEq)]
struct LogoHome {
    top: f64,
    height: f64,
}

impl Interpolatable for LogoHome {}

impl LogoHome {
    // Keep the painted outsets offscreen even on a jump back to zero.
    fn travel(self) -> f64 {
        self.top.max(0.) + self.height * 1.4 + 96.
    }

    fn lift(self, scroll: f64, departure: f64) -> f64 {
        let finish = (self.top + self.height - 40.).max(1.);
        let start = (finish - (self.height * 0.7).clamp(48., 120.)).max(0.);
        let offset = scroll + self.travel() * departure;
        if !offset.is_finite() {
            return 0.;
        }
        ((offset - start) / (finish - start)).clamp(0., 1.)
    }

    fn dock_request(self, scroll: f64, nav_bottom: f64) -> Option<bool> {
        // The compact home can already overlap the future nav at rest.
        let boundary = nav_bottom.min(self.top - 32.);
        let top = self.top - scroll;
        if !top.is_finite() || !nav_bottom.is_finite() {
            None
        } else if top <= boundary {
            Some(true)
        } else if top > boundary + 24. {
            Some(false)
        } else {
            None // Keep the current state in the return band.
        }
    }
}

#[derive(Debug, PartialEq)]
enum LogoReturnAction {
    None,
    Stage,
    Replay,
    Cancel,
}

fn logo_return_action(
    was_docked: bool,
    docked: bool,
    hidden: bool,
    pending: bool,
    departure: f64,
) -> LogoReturnAction {
    if hidden || docked {
        if pending {
            LogoReturnAction::Cancel
        } else {
            LogoReturnAction::None
        }
    } else if was_docked {
        LogoReturnAction::Stage
    } else if pending && departure <= 0.0 {
        LogoReturnAction::Replay
    } else {
        LogoReturnAction::None
    }
}

#[cfg(test)]
mod portal_tests {
    use super::*;
    use crate::scroll_story::rendered;

    #[test]
    fn held_exit_tracks_do_not_invalidate_the_heading_until_reversal() {
        use pax_kit::api::properties::{drain_effects, PropertyGraph};
        use std::{cell::Cell, rc::Rc};

        let graph = PropertyGraph::new(|| {});
        let _entered = graph.enter();
        let hero = HeroSection::default();
        hero.bind_departure();
        let lift = hero.lift_heading.local();
        let deps = [lift.untyped()];
        let reads = Rc::new(Cell::new(0));
        let counted = reads.clone();
        let visual = LocalProperty::computed(
            move || {
                counted.set(counted.get() + 1);
                lift.get()
            },
            &deps,
        );
        let track = hero.track_heading.local();
        for (sample, expected_reads) in [(0., 1), (1., 2), (1., 2), (0.8, 3), (0., 4)] {
            track.set(sample);
            drain_effects(1000);
            assert_eq!(visual.get(), sample);
            assert_eq!(reads.get(), expected_reads);
        }
    }

    #[test]
    fn mounted_exit_uses_the_app_clock_and_leaves_restored_scroll_authoritative() {
        crate::scroll_story::with_scroll_context(|ctx, settle| {
            let mut hero = HeroSection::default();
            let scroll = hero.scroll_y.local();
            scroll.set(280.);
            hero.content_height.local().set(840.);
            hero.get_started_height.local().set(128.);
            hero.handle_mount(ctx);
            let preview = Property::new(0.);
            preview.replace_with(scroll.smooth(Duration::ms(90)));
            settle();
            let exit = |y| HeroSection::exit_clock(y, ctx.viewport.get().height, 840., 128.);
            assert_eq!(hero.exit_playhead.get(), exit(280.));
            assert_eq!(preview.get(), 280.);

            ctx.elapsed_millis.set(10_000);
            scroll.set(400.);
            settle();
            assert_eq!(hero.scroll_y.get(), 400.);
            assert_eq!(preview.get(), 280.);
            assert_eq!(hero.exit_playhead.get(), exit(280.) + 20.);
            ctx.elapsed_millis.set(10_045);
            settle();
            assert!((280.0..400.0).contains(&preview.get()));
            assert!(hero.exit_playhead.get() > exit(280.) + 20.);
            ctx.elapsed_millis.set(10_090);
            settle();
            assert_eq!(preview.get(), 400.);
            assert_eq!(hero.exit_playhead.get(), exit(400.));
            assert_eq!(hero.scroll_y.get(), 400.);
        });
    }

    fn exit_at(start: f64) -> (LocalProperty<u64>, LocalProperty<f64>, LocalProperty<f64>) {
        let clock = LocalProperty::new(0);
        pax_kit::api::properties::register_millis(&clock);
        let target = LocalProperty::new(start);
        let pose = follow_exit(
            clock.clone(), target.clone(), LocalProperty::new(false), Exit::Hero,
        );
        assert_eq!(rendered(&pose), start);
        (clock, target, pose)
    }

    #[test]
    fn coarse_departures_bridge_a_detent_without_delaying_fine_scrubbing() {
        for dt in [8, 16] {
            let (clock, target, pose) = exit_at(60.);
            target.set(71.);
            assert_eq!(rendered(&pose), 71.);
            clock.set(50_000);
            target.set(261.);
            assert_eq!(rendered(&pose), 91.);
            let mut ms = 0;
            while rendered(&pose) < 261. {
                let previous = rendered(&pose);
                ms += dt;
                clock.set(50_000 + ms);
                let current = rendered(&pose);
                assert!(previous < current && current <= 261.);
                assert!(ms < 90 + dt);
            }
            assert!(ms >= 90);
            target.set(500.);
            assert_eq!(rendered(&pose), 500.);
        }
    }

    #[test]
    fn quick_return_respects_the_speed_limit_then_settles_exactly() {
        let (clock, target, pose) = exit_at(500.);
        target.set(0.);
        assert_eq!(rendered(&pose), 500.);
        for frame in 1..=40 {
            let previous = rendered(&pose);
            clock.set(frame * 16);
            assert!((0.0..=20.0 + 1e-10).contains(&(previous - rendered(&pose))));
            if frame < 25 {
                assert!(rendered(&pose) > 0.0);
            }
        }
        assert_eq!(rendered(&pose), 0.0);
        target.set(500.);
        assert_eq!(rendered(&pose), 500.);
        target.set(0.);
        assert_eq!(rendered(&pose), 500.);
        clock.set(2000);
        assert!(rendered(&pose) >= 437.5);
    }

    #[test]
    fn sparse_return_reports_move_on_intervening_frames_without_overshoot() {
        let (clock, target, pose) = exit_at(300.);
        target.set(272.);
        assert_eq!(rendered(&pose), 300.);
        clock.set(16);
        assert!(rendered(&pose) < 300.);
        for next in [272., 272., 272., 244., 244., 244.] {
            let previous = rendered(&pose);
            target.set(next);
            clock.set(clock.get() + 16);
            let current = rendered(&pose);
            assert!(next < current && current < previous);
        }
        target.set(500.);
        assert_eq!(rendered(&pose), 500.);
    }

    #[test]
    fn reversing_a_detent_turns_from_the_painted_pose() {
        let (clock, target, pose) = exit_at(60.);
        target.set(250.);
        assert_eq!(rendered(&pose), 80.);
        clock.set(8);
        let turn = rendered(&pose);
        assert!(turn > 80. && turn < 250.);
        clock.set(16);
        target.set(60.);
        assert_eq!(rendered(&pose), turn);
        for t in (24..=160).step_by(8) {
            let previous = rendered(&pose);
            clock.set(t);
            let current = rendered(&pose);
            assert!((60.0..=previous).contains(&current));
            assert!(previous - current <= 10.0);
            if previous > 60. {
                assert!(current < previous);
            }
        }
        assert_eq!(rendered(&pose), 60.);
    }

    #[test]
    fn a_fine_correction_during_a_fling_does_not_bypass_the_return_limit() {
        let (clock, target, pose) = exit_at(500.);
        target.set(0.);
        assert_eq!(rendered(&pose), 500.);
        clock.set(16);
        let before = rendered(&pose);
        target.set(5.);
        assert_eq!(rendered(&pose), before);
        clock.set(32);
        assert!((before - 20.0..before).contains(&rendered(&pose)));
    }

    #[test]
    fn reduced_motion_cancels_a_hero_return() {
        let clock = LocalProperty::new(0);
        pax_kit::api::properties::register_millis(&clock);
        let target = LocalProperty::new(500.);
        let reduced = LocalProperty::new(false);
        let pose = follow_exit(
            clock.clone(), target.clone(), reduced.clone(), Exit::Hero,
        );
        assert_eq!(rendered(&pose), 500.);
        target.set(0.);
        assert_eq!(rendered(&pose), 500.);
        clock.set(20);
        assert!(rendered(&pose) > 0.);
        reduced.set(true);
        assert_eq!(rendered(&pose), 0.);
        clock.set(30);
        reduced.set(false);
        assert_eq!(rendered(&pose), 0.);
    }

    #[test]
    fn hero_scroll_clock_holds_and_retraces_on_both_layouts() {
        for (viewport, content, snippet) in [(900., 674., 125.), (664., 674., 119.)] {
            let clock = |scroll| HeroSection::exit_clock(scroll, viewport, content, snippet);
            let top = content + (viewport - content).max(0.0) * 0.5 - HERO_BOTTOM_INSET - snippet;
            for (scroll, expected) in [(0., 0.), (top - 280., 120.), (top - 75., 325.),
                (top, 400.), (top + snippet - 40., 500.), (top + snippet, 500.),
                (top - 75., 325.), (0., 0.)] {
                assert_eq!(clock(scroll), expected);
            }
        }
    }

    #[test]
    fn hero_replay_restarts_the_logo_and_light_clock_without_switching_appearance() {
        for light in [false, true] {
            let hero = HeroSection::default();
            hero.light_mode.set(light);
            for elapsed in [2100.0, 600.0] {
                hero.playhead_ms.set(elapsed);
                hero.restart_logo_clock(12345.0);
                assert_eq!(hero.playhead_ms.get(), 0.0);
                assert_eq!(hero._light_last_ms.get(), 12345.0);
                assert!(hero._logo_started.get());
                assert_eq!(hero.light_mode.get(), light);
                assert!(!hero.theme_replay_pending.get());
            }
        }
    }

    #[test]
    fn first_reveal_waits_for_layout_even_with_late_frames() {
        let mut window = FrameSettle::default();
        let mut frame = |now, height_change| {
            window.ready(now, 50.0, height_change, LogoStart::FirstReveal)
        };
        assert!(!frame(1000.0, 0.0));
        assert!(!frame(1050.0, 0.0));
        assert!(!frame(1100.0, 2.0));
        assert!(!frame(1150.0, 0.0));
        assert!(frame(1200.0, 0.0));
    }

    #[test]
    fn replay_waits_for_settled_frames_after_the_switch() {
        let mut window = FrameSettle::default();
        let mut now = 1000.0;
        let mut frame = |dt: f64, reflow: f64| {
            now += dt;
            window.ready(now, dt, reflow, LogoStart::ThemeReplay)
        };
        assert!(!frame(500.0, 0.0)); // the pre-switch interval does not count
        assert!(!frame(35.0, 0.0));
        assert!(!frame(35.0, 0.0));
        assert!(!frame(70.0, 0.0)); // painting the new theme dropped a frame
        assert!(!frame(35.0, 0.0));
        assert!(!frame(35.0, 1.0)); // layout is still settling
        assert!(!frame(35.0, 0.0));
        assert!(!frame(35.0, 0.0));
        assert!(frame(30.0, 0.0));
    }

    #[test]
    fn persistently_slow_frames_do_not_suppress_the_replay() {
        let mut window = FrameSettle::default();
        for i in 0..9 {
            assert!(!window.ready(7000.0 + i as f64 * 100.0, 100.0, 0.0, LogoStart::ThemeReplay));
        }
        assert!(window.ready(7900.0, 100.0, 0.0, LogoStart::ThemeReplay));
    }

    #[test]
    fn compact_home_overlapping_nav_can_depart_and_return() {
        let home = LogoHome {
            top: 24.,
            height: 100.,
        };
        assert_eq!(home.dock_request(0., 64.), Some(false));
        assert_eq!(home.dock_request(32., 64.), Some(true));
        assert_eq!(home.dock_request(16., 64.), None);
        assert_eq!(home.dock_request(8., 64.), None);
        assert_eq!(home.dock_request(7.9, 64.), Some(false));
    }

    #[test]
    fn logo_lift_seeks_independently_of_docking_and_resamples_after_resize() {
        let home = LogoHome {
            top: 100.,
            height: 100.,
        };
        for (offset, lift) in [(125., 0.5), (1000., 1.), (125., 0.5), (0., 0.)] {
            assert_eq!(home.lift(offset, 0.), lift);
        }
        assert_eq!(home.lift(0., 1.), 1.);
        assert_eq!(home.lift(f64::NAN, 0.), 0.);
        let resized = LogoHome { top: 170., ..home };
        assert_eq!(resized.lift(125., 0.), 0.);
        assert_eq!(resized.dock_request(100., 66.), None);
        assert_eq!(resized.dock_request(100., 70.), Some(true));
    }

    #[test]
    fn scroll_return_picks_up_the_active_light_and_holds_at_frame_zero() {
        let hero = HeroSection::default();
        hero.idle_light_x.set(830.0);
        hero.idle_light_y.set(190.0);
        hero.intro_light_x.set(370.0);
        hero.intro_light_y.set(160.0);
        for (elapsed, x, y, brightness) in [(4000.0, 830.0, 190.0, 1.7), (650.0, 370.0, 160.0, 5.0)] {
            hero.playhead_ms.set(elapsed);
            hero.light_brightness.set(brightness);
            hero.begin_light_pickup(5000.0);
            assert_eq!((hero.return_light_x.get(), hero.return_light_y.get()), (x, y));
            assert_eq!(hero.return_brightness.get(), brightness);
            assert_eq!(hero.playhead_ms.get(), -200.0);
            assert!(!hero.advance_return_light(199.0));
            assert!(hero.advance_return_light(1.0));
            assert!(hero.advance_return_light(700.0));
            assert_eq!(hero.playhead_ms.get(), 0.0);
        }
    }

    #[test]
    fn hero_return_stages_then_replays_once_at_home() {
        use LogoReturnAction::*;
        assert_eq!(logo_return_action(false, false, false, false, 0.0), None);
        assert_eq!(logo_return_action(true, false, false, false, 1.0), Stage);
        assert_eq!(logo_return_action(false, false, false, true, 0.4), None);
        assert_eq!(logo_return_action(false, false, false, true, 0.0), Replay);
        assert_eq!(logo_return_action(false, false, false, false, 0.0), None);
    }

    #[test]
    fn nav_departures_and_source_inspection_do_not_replay_the_logo() {
        use LogoReturnAction::*;
        assert_eq!(logo_return_action(false, true, false, false, 0.0), None);
        assert_eq!(logo_return_action(true, true, false, false, 1.0), None);
        assert_eq!(logo_return_action(true, false, true, false, 0.0), None);
        assert_eq!(logo_return_action(false, true, false, true, 0.3), Cancel);
        assert_eq!(logo_return_action(false, false, true, true, 0.0), Cancel);
        assert!(include_str!("hero_section.pax").contains("!self._logo_return_pending"));
        assert!(include_str!("site_shell.pax").contains("progress=1"));
    }
}
