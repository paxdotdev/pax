use crate::{
    copy_fade::ReadingArea, heart_seal::HeartSeal, letter_card::LetterCard,
    site_theme::ReducedMotion, Acrostic, SiteTheme,
};
use pax_kit::math::Point2;
use pax_kit::*;

mod crab;
pub mod crane;
mod fish;
mod paper;
use crate::open_source_section::crane::{Crane, Stationery};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Study {
    Crane,
    Crab,
    Fish,
}

pub(crate) fn study_requested() -> Option<Study> {
    #[cfg(all(target_arch = "wasm32", debug_assertions))]
    {
        web_sys::window()
            .and_then(|window| window.location().search().ok())
            .and_then(|search| web_sys::UrlSearchParams::new_with_str(&search).ok())
            .and_then(|params| {
                if params.has("fish") {
                    Some(Study::Fish)
                } else if params.has("crab") {
                    Some(Study::Crab)
                } else {
                    params.has("crane").then_some(Study::Crane)
                }
            })
    }
    #[cfg(not(all(target_arch = "wasm32", debug_assertions)))]
    None
}

fn progress(top: f64, area: ReadingArea, travel: f64) -> f64 {
    if travel > 0. && top.is_finite() {
        ((area.top - top) / travel).clamp(0., 1.)
    } else {
        0.
    }
}

#[pax]
#[file("envelope_pocket.pax")]
pub struct EnvelopePocket {
    pub light_mode: Property<bool>,
}

#[pax]
#[has_helpers]
#[file("open_source_section.pax")]
pub struct OpenSourceSection {
    pub light_mode: Property<bool>,
    pub content_height: Property<f64>,
    pub panel_height: Property<f64>,
    pub columns: Property<usize>,
    pub artwork_width: Property<f64>,
    pub artwork_scale_x: Property<f64>,
    pub artwork_scale_y: Property<f64>,
    pub artwork_height: Property<f64>,
    pub panel_width: Property<f64>,
    pub pocket_height: Property<f64>,
    pub gpu: Property<bool>,
    pub reading: Property<bool>,
    pub study: Property<bool>,
    pub sheet: Property<Stationery>,
    pub travel: Property<f64>,
    pub progress: Property<f64>,
    pub playing: Property<bool>,
    #[pax(rust)]
    pub timed: bool,
    #[pax(rust)]
    feeding: LocalProperty<fish::Feeding>,
    pub playhead: Property<f64>,
    pub flap: Property<f64>,
    pub lift: Property<f64>,
    pub drop: Property<f64>,
    pub seal: Property<f64>,
    pub ink: Property<f64>,
    pub envelope: Property<f64>,
}

#[helpers]
impl OpenSourceSection {
    // The mask and inner flap use projected height. Recover the hinge angle
    // so the wax keeps its depth as the outer face turns edge-on.
    pub fn hinge_degrees(flap: f64) -> f64 {
        (flap / 100.).clamp(-1., 1.).acos().to_degrees()
    }
}

// The card rises 34% of the pocket height while the envelope drops 68%.
// Reserve the moving silhouette and keep the script below View Source.
fn stationery_height(pocket: f64) -> f64 {
    (2.36 * pocket).max(1.68 * pocket + 126.)
}

impl OpenSourceSection {
    fn bind_sheet(&mut self, ctx: &NodeContext, model: Study) {
        self.timed = model == Study::Fish;
        if self.timed {
            let playing = self.playing.local();
            let enabled = self.study.local();
            let queue = self.feeding.clone();
            let active = playing.clone();
            let study = enabled.clone();
            ctx.subscribe(&[active.untyped(), study.untyped()], move || {
                if !active.get() || !study.get() {
                    queue.set(fish::Feeding::default());
                }
            });
            let now = ctx.elapsed_millis.clone();
            let start = std::cell::Cell::new(None);
            self.progress
                .replace_with(LocalProperty::computed_with_optional_inputs_and_cutoff(
                    &[playing.untyped(), enabled.untyped()],
                    [now.untyped()],
                    move |[tick]| {
                        let active = playing.get() && enabled.get();
                        tick(active);
                        if !active {
                            start.set(None);
                            return 0.;
                        }
                        let ms = now.get();
                        let first = start.get().unwrap_or(ms);
                        start.set(Some(first));
                        ms.saturating_sub(first) as f64 / 1000.
                    },
                    PartialEq::eq,
                    "angelfish playback",
                ));
        }
        let feeding = self.feeding.clone();
        let progress = self.progress.local();
        let width = self.panel_width.local();
        let height = self.panel_height.local();
        let bounds = ctx.bounds_self.clone();
        let travel = self.travel.local();
        let light = self.light_mode.local();
        let deps = [
            progress.untyped(),
            width.untyped(),
            height.untyped(),
            bounds.untyped(),
            travel.untyped(),
            light.untyped(),
            feeding.untyped(),
        ];
        self.sheet.replace_with(LocalProperty::computed(
            move || {
                let (w, h) = bounds.get();
                let bounds = (w, h - travel.get());
                let (t, panel, card, light) =
                    (progress.get(), width.get(), height.get(), light.get());
                match model {
                    Study::Fish => {
                        feeding.read(|food| fish::arrange(food, t, bounds, panel, card, light))
                    }
                    Study::Crane => crane::arrange(t, bounds, panel, card, light),
                    Study::Crab => crab::arrange(t, bounds, panel, card, light),
                }
            },
            &deps,
        ));
    }

    pub fn feed(&mut self, ctx: &NodeContext, event: Event<Click>) {
        if !self.timed
            || !self.study.get()
            || !self.playing.get()
            || event.mouse.button != MouseButton::Left
        {
            return;
        }
        let seconds = self.progress.get();
        if seconds < fish::SWIMMING {
            return;
        }
        let point = ctx.local_point(Point2::new(event.mouse.x, event.mouse.y));
        let water = fish::Water::new(
            ctx.bounds_self.get(),
            self.panel_width.get(),
            self.panel_height.get(),
        );
        self.feeding
            .update(|food| food.add(seconds, water, (point.x, point.y)));
    }

    pub fn scrub(&mut self, ctx: &NodeContext, event: Event<ViewportProximityChange>) {
        // Only observe the stationary section. A moving sheet cannot drive itself.
        if self.timed {
            // Trigger once at the reading threshold. Rearm only after the
            // entire section leaves, so scrolling cannot seek or restart it.
            let sample = event.current;
            self.playing.set_if_neq(
                sample.is_in_viewport()
                    && (self.playing.get()
                        || ReadingArea::from_context(ctx).engaged(
                            sample.bounds.y0,
                            sample.bounds.height(),
                            false,
                        )),
            );
            return;
        }
        self.progress.set_if_neq(progress(
            event.current.bounds.y0,
            ReadingArea::from_context(ctx),
            self.travel.get(),
        ));
    }

    pub fn visibility(&mut self, ctx: &NodeContext, event: Event<ViewportProximityChange>) {
        if self.study.get() {
            return;
        }
        let sample = event.current;
        self.reading.set_if_neq(
            sample.is_in_viewport()
                && ReadingArea::from_context(ctx).engaged(
                    sample.bounds.y0,
                    sample.bounds.height(),
                    self.reading.get(),
                ),
        );
    }

    pub fn mount(&mut self, ctx: &NodeContext) {
        let reduced = ctx
            .with_store(|motion: &mut ReducedMotion| motion.0.clone())
            .unwrap_or_else(|_| LocalProperty::new(false));
        let requested = study_requested();
        if let Some(model) = requested {
            self.bind_sheet(ctx, model);
        }
        let study = self.study.local();
        let travel = self.travel.local();
        let gpu = self.gpu.local();
        let study_gpu = gpu.clone();
        let study_reduced = reduced.clone();
        let reading = self.reading.local();
        let playhead = self.playhead.local();
        let ink = self.ink.local();
        let deps = [gpu.untyped(), reduced.untyped(), reading.untyped()];
        let animate = move || {
            playhead.cancel_transitions();
            ink.cancel_transitions();
            if !gpu.get() || reduced.get() {
                playhead.set_if_neq(1000.);
                ink.set_if_neq(1.);
                return;
            }
            let t = playhead.get();
            if reading.get() {
                // Only erase the ink when the flap completely covers the card.
                // Otherwise a reversal can blank a line that is still visible.
                if t <= 70. {
                    ink.set(0.);
                }
                if t < 390. && ink.get() == 0. {
                    ink.ease_to(
                        0.,
                        Duration::Milliseconds((390. - t).into()),
                        EasingCurve::Linear,
                    );
                }
                if ink.get() < 1. {
                    ink.ease_to_later(
                        1.,
                        Duration::Milliseconds((1500. * (1. - ink.get())).into()),
                        EasingCurve::Linear,
                    );
                }
                playhead.ease_to(
                    1000.,
                    Duration::Milliseconds((1000. - t).max(1.).into()),
                    EasingCurve::Linear,
                );
            } else {
                // Leave the ink on the card as it slips back inside.
                playhead.ease_to(
                    0.,
                    Duration::Milliseconds((t * 0.78).max(1.).into()),
                    EasingCurve::Linear,
                );
            }
        };
        animate();
        ctx.subscribe(&deps, animate);
        let bounds = ctx.bounds_self.clone();
        let nav_width = ctx
            .with_store(|nav: &mut crate::site_shell::LogoNavigation| nav.island_width.clone())
            .unwrap_or_else(|_| LocalProperty::new(0.0));
        // Fit against the viewport, never the height we publish to the parent.
        let viewport = ctx.viewport.clone();
        let panel_height = self.panel_height.local();
        let deps = [
            bounds.untyped(),
            nav_width.untyped(),
            viewport.untyped(),
            panel_height.untyped(),
            study_gpu.untyped(),
            study_reduced.untyped(),
        ];
        let content_height = self.content_height.local();
        let art_scale_y = self.artwork_scale_y.local();
        let columns = self.columns.local();
        let panel_width = self.panel_width.local();
        let pocket_height = self.pocket_height.local();
        let art_width = self.artwork_width.local();
        let art_scale_x = self.artwork_scale_x.local();
        let art_height = self.artwork_height.local();
        let update = move || {
            let section = (bounds.get().0, viewport.get().height);
            let enabled = requested.is_some()
                && study_gpu.get()
                && !study_reduced.get()
                && section.1 >= 650.
                && section.0 >= 320.;
            study.set_if_neq(enabled);
            let (count, width, mut panel) = mission_layout(section, nav_width.get());
            if enabled {
                panel = panel.min((section.1 - 108.) * 0.75);
            }
            columns.set_if_neq(count);
            art_width.set_if_neq(width);
            art_scale_x.set_if_neq(if width > 0.0 {
                100.0 * section.0 / width
            } else {
                100.0
            });
            let height = Acrostic::height(width, count);
            let pocket = panel_height.get() + 12.;
            pocket_height.set_if_neq(pocket);
            let (scale_y, extent) = mission_height(height, stationery_height(pocket));
            let (scale_y, extent) = if enabled {
                let stage = section.1 - 108.;
                let screens = if requested == Some(Study::Fish) {
                    0.
                } else if requested == Some(Study::Crane) {
                    1.5
                } else {
                    2.6
                };
                travel.set_if_neq(stage * screens);
                (100. * stage / height.max(1.), stage + travel.get())
            } else {
                travel.set_if_neq(0.);
                (scale_y, extent)
            };
            art_height.set_if_neq(height);
            art_scale_y.set_if_neq(scale_y);
            content_height.set_if_neq(extent);
            panel_width.set_if_neq(panel);
        };
        update();
        ctx.subscribe(&deps, update);
    }
}

fn mission_height(art: f64, panel: f64) -> (f64, f64) {
    // A 40-unit inset less half the 25-unit stroke leaves half a gutter
    // inside each outside edge. Add the other half above and below.
    const GUTTER: f64 = 55. / 3500.;
    let height = art.max(panel / (1. - GUTTER));
    let scale = if art > 0. { 100. * height / art } else { 100. };
    (scale, height * (1. + GUTTER))
}

pub(crate) fn mission_layout((width, height): (f64, f64), nav_width: f64) -> (usize, f64, f64) {
    let field = width.max(0.0);
    let (columns, art) = Acrostic::fit_four_rows(field, height);
    let clear_sides = field * (1.0 - 2.0 / columns as f64);
    // At phone widths reserve a gutter without squeezing the script.
    let minimum = (field - 40.).clamp(0., 390.);
    let panel = clear_sides.clamp(minimum, 640.0);
    // The source drawer can leave the artwork narrower than the site's nav.
    (columns, art, panel.max(nav_width).min(field))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_uses_the_presented_section_top_and_clamps_both_ends() {
        let area = ReadingArea::new(900., 66., 12.);
        for (offset, expected) in [(-1., 0.), (0., 0.), (180., 0.25), (720., 1.), (800., 1.)] {
            assert_eq!(progress(area.top - offset, area, 720.), expected);
        }
        assert_eq!(progress(area.top - 100., area, 0.), 0.);
        assert_eq!(progress(f64::NAN, area, 720.), 0.);
    }

    #[test]
    fn letter_has_room_to_clear_the_envelope_and_source_tab() {
        for pocket in [180., 222., 294.] {
            let half = stationery_height(pocket) / 2.;
            assert!(half - 0.84 * pocket >= 63.);
            assert!(half >= 1.18 * pocket);
        }
    }

    #[test]
    fn vertical_margins_match_the_gutter_even_with_tall_copy() {
        for (art, panel) in [(455., 320.), (900., 440.), (350., 415.)] {
            let (scale, extent) = mission_height(art, panel);
            let cell = art * scale / 350.;
            let edge = (extent - cell * 3.5) / 2. + cell * 0.0275;
            assert!((edge - cell * 0.055).abs() < 1e-8);
            assert!(extent - 2. * edge >= panel - 1e-8);
        }
        assert_eq!(mission_height(455., 320.).0, 100.);
    }

    #[test]
    fn four_rows_fit_the_section_without_squeezing_the_copy() {
        let (cols, art, panel) = mission_layout((1440., 900.), 542.);
        assert_eq!(cols, 5);
        assert!((Acrostic::height(art, cols) - 900.).abs() < 1e-8);
        assert!(panel >= 300. && panel <= 1440. - 2. * 1440. / cols as f64);
        let (cols, art, panel) = mission_layout((390., 844.), 216.);
        assert_eq!((cols, art, panel), (3, 390., 350.));
        assert_eq!(Acrostic::height(art, cols), 455.);
        let (cols, art, _) = mission_layout((1920., 500.), 542.);
        assert_eq!(cols, 12);
        assert_eq!(Acrostic::height(art, cols), 500.);
    }

    #[test]
    fn card_respects_live_nav_minimum_without_overflowing_its_pane() {
        assert_eq!(mission_layout((900., 900.), 542.).2, 542.);
        assert_eq!(mission_layout((1440., 900.), 542.).2, 640.);
        assert_eq!(mission_layout((1619., 837.), 542.).2, 640.);
        assert_eq!(mission_layout((480., 900.), 542.).2, 480.);
    }

    #[test]
    fn full_height_columns_fit_whole_up_to_the_cap() {
        for (field, expected) in [(299., 3), (300., 3), (399., 3), (400., 4), (1700., 12)] {
            let (cols, art) = Acrostic::fit_four_rows(field, 350.);
            assert_eq!(cols, expected);
            assert_eq!(art, field.min(100. * cols as f64));
            let expected_height = if field < 300. { field * 3.5 / 3. } else { 350. };
            assert!((Acrostic::height(art, cols) - expected_height).abs() < 1e-8);
        }
        assert_eq!(Acrostic::fit_four_rows(700., 0.), (3, 0.));
    }
}
