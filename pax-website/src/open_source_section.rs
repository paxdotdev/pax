use crate::{
    heart_seal::HeartSeal, letter_card::LetterCard, reading_area::ReadingArea,
    site_theme::ReducedMotion, Acrostic, SiteTheme,
};
use pax_kit::math::Point2;
use pax_kit::*;

pub mod aquarium;
mod fish;
mod paper;
pub mod paper_faces;
use crate::open_source_section::aquarium::{AquariumArt, AquariumPart};
use crate::open_source_section::paper_faces::{PaperFaces, Stationery};

pub(crate) const HEIGHT_SOURCE: &str = "letter_card";

#[pax]
#[file("open_source_section.pax")]
pub struct OpenSourceSection {
    pub light_mode: Property<bool>,
    pub content_height: Property<f64>,
    pub panel_height: Property<f64>,
    pub panel_width: Property<f64>,
    pub gpu: Property<bool>,
    pub animated: Property<bool>,
    pub sheet: Property<Stationery>,
    pub playing: Property<bool>,
    pub seconds: Property<f64>,
    #[pax(rust)]
    feeding: LocalProperty<fish::Feeding>,
}

impl OpenSourceSection {
    fn bind_sheet(&mut self, ctx: &NodeContext) {
        let running: LocalProperty<bool> = paxel! {self.playing && self.animated};
        let queue = self.feeding.clone();
        ctx.watch(&running, move |_, active| {
            if !active {
                queue.set(fish::Feeding::default());
            }
        });
        self.seconds.replace_with(playback_seconds(
            ctx.elapsed_millis.clone(),
            running,
            self.panel_height.local(),
        ));

        let feeding = self.feeding.clone();
        let seconds = self.seconds.local();
        let width = self.panel_width.local();
        let height = self.panel_height.local();
        let bounds = ctx.bounds_self.clone();
        let light = self.light_mode.local();
        let animated = self.animated.local();
        let deps = [
            animated.untyped(),
            seconds.untyped(),
            width.untyped(),
            height.untyped(),
            bounds.untyped(),
            light.untyped(),
            feeding.untyped(),
        ];
        self.sheet.replace_with(LocalProperty::computed(
            move || {
                if !animated.get() {
                    return Stationery::default();
                }
                feeding.read(|food| {
                    fish::arrange(
                        food,
                        seconds.get(),
                        bounds.get(),
                        width.get(),
                        height.get(),
                        light.get(),
                    )
                })
            },
            &deps,
        ));
    }

    pub fn feed(&mut self, ctx: &NodeContext, event: Event<Click>) {
        if !self.animated.get() || !self.playing.get() || event.mouse.button != MouseButton::Left {
            return;
        }
        let seconds = self.seconds.get();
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

    pub fn visibility(&mut self, ctx: &NodeContext, event: Event<ViewportProximityChange>) {
        // Only the stationary section triggers playback. Rearm after it leaves.
        let sample = event.current;
        if self.playing.get() && sample.is_in_viewport() {
            return;
        }
        let area = ReadingArea::from_context(ctx);
        if let Some(visible) = area.fraction(sample.bounds.y0, sample.bounds.height()) {
            self.playing
                .set_if_neq(sample.is_in_viewport() && visible >= 0.70);
        }
    }

    pub fn mount(&mut self, ctx: &NodeContext) {
        let reduced = ctx
            .with_store(|motion: &mut ReducedMotion| motion.0.clone())
            .unwrap_or_else(|_| LocalProperty::new(false));
        let animated = self.animated.local();
        let gpu = self.gpu.local();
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
            gpu.untyped(),
            reduced.untyped(),
        ];
        let content_height = self.content_height.local();
        let panel_width = self.panel_width.local();
        let update = move || {
            let section = (bounds.get().0, viewport.get().height);
            let enabled = cfg!(target_arch = "wasm32")
                && gpu.get()
                && !reduced.get()
                && section.1 >= 650.
                && section.0 >= 320.;
            animated.set_if_neq(enabled);
            let (_, _, panel) = mission_layout(section, nav_width.get());
            let (width, height) = letter_layout(panel, section.1, panel_height.get(), enabled);
            panel_width.set_if_neq(width);
            content_height.set_if_neq(height);
        };
        update();
        ctx.subscribe(&deps, update);
        self.bind_sheet(ctx);
    }
}

fn playback_seconds(
    now: LocalProperty<u64>,
    running: LocalProperty<bool>,
    card_height: LocalProperty<f64>,
) -> LocalProperty<f64> {
    let start = std::cell::Cell::new(None);
    LocalProperty::computed_with_optional_inputs_and_cutoff(
        &[running.untyped(), card_height.untyped()],
        [now.untyped()],
        move |[tick]| {
            // A jump can expose the envelope before the text under its mask
            // has mounted. Wait for real dimensions before lifting the flap.
            let active = running.get() && card_height.get() > 0.;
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
    )
}

fn letter_layout(panel: f64, viewport: f64, copy: f64, animated: bool) -> (f64, f64) {
    // Size the stage from the viewport and the measured card, never the swimming paper.
    // Leave room for View Source on short screens and when the copy wraps.
    let stage = viewport - 108.;
    let width = if animated {
        panel.min(stage * 0.75)
    } else {
        panel
    };
    let height = (if animated { stage } else { 0. }).max(copy + 126.);
    (width, height)
}

pub(crate) fn mission_layout((width, height): (f64, f64), nav_width: f64) -> (usize, f64, f64) {
    let field = width.max(0.0);
    let (columns, art) = Acrostic::fit_four_rows(field, height);
    let clear_sides = field * (1.0 - 2.0 / columns as f64);
    // At phone widths reserve a gutter without squeezing the heading.
    let minimum = (field - 40.).clamp(0., 390.);
    let panel = clear_sides.clamp(minimum, 640.0);
    // The source drawer can leave the artwork narrower than the site's nav.
    (columns, art, panel.max(nav_width).min(field))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restored_letter_runs_until_full_exit_then_restarts_without_food() {
        use crate::scroll_story::{proximity_at, with_scroll_context};
        with_scroll_context(|ctx, settle| {
            let mut letter = OpenSourceSection::default();
            letter.animated.local().set(true);
            letter.panel_height.local().set(284.);
            letter.panel_width.local().set(549.);
            letter.bind_sheet(ctx);
            let seconds = letter.seconds.local();
            let area = ReadingArea::from_context(ctx);
            ctx.elapsed_millis.set(1000);
            letter.visibility(ctx, proximity_at(area.bottom - 300., 400.));
            settle();
            assert_eq!(seconds.get(), 0.);
            ctx.elapsed_millis.set(6000);
            settle();
            assert_eq!(seconds.get(), 5.);
            let water = fish::Water::new(ctx.bounds_self.get(), 549., 284.);
            letter
                .feeding
                .update(|food| food.add(5., water, (0.1, 0.1)));
            assert_eq!(letter.sheet.local().get().food.len(), 1);

            letter.visibility(ctx, proximity_at(0., 0.));
            settle();
            assert_eq!(seconds.get(), 5.);
            letter.visibility(ctx, proximity_at(-399., 400.));
            settle();
            assert_eq!(seconds.get(), 5.);
            letter.visibility(ctx, proximity_at(-400., 400.));
            settle();
            assert_eq!(seconds.get(), 0.);
            letter.visibility(ctx, proximity_at(area.top - 140., 400.));
            settle();
            assert!(!letter.playing.get());
            ctx.elapsed_millis.set(8000);
            letter.visibility(ctx, proximity_at(area.top - 120., 400.));
            settle();
            assert!(letter.playing.get());
            assert_eq!(seconds.get(), 0.);
            ctx.elapsed_millis.set(13000);
            settle();
            assert_eq!(seconds.get(), 5.);
            assert!(letter.sheet.local().get().food.is_empty());
            letter.animated.local().set(false);
            settle();
            assert_eq!(seconds.get(), 0.);
        });
    }

    #[test]
    fn playback_waits_for_the_card_and_rearms_after_leaving() {
        let now = LocalProperty::new(100_u64);
        let playing = LocalProperty::new(true);
        let animated = LocalProperty::new(true);
        let height = LocalProperty::new(0.);
        Functions::register_all_functions();
        let running: LocalProperty<bool> = paxel! {playing && animated};
        let time = playback_seconds(now.clone(), running, height.clone());
        assert_eq!(time.get(), 0.);
        now.set(4100);
        assert_eq!(time.get(), 0.);
        height.set(226.);
        assert_eq!(time.get(), 0.);
        now.set(4450);
        assert_eq!(time.get(), 0.35);
        height.set(284.);
        now.set(4600);
        assert_eq!(time.get(), 0.5);

        playing.set(false);
        assert_eq!(time.get(), 0.);
        now.set(8000);
        playing.set(true);
        assert_eq!(time.get(), 0.);
        now.set(8250);
        assert_eq!(time.get(), 0.25);
        animated.set(false);
        assert_eq!(time.get(), 0.);
    }

    #[test]
    fn static_card_needs_only_its_copy_and_source_clearance() {
        assert_eq!(letter_layout(640., 900., 260., false), (640., 386.));
        assert_eq!(letter_layout(350., 400., 300., false), (350., 426.));
    }

    #[test]
    fn animated_stage_fits_the_viewport_and_keeps_tall_copy_readable() {
        assert_eq!(letter_layout(640., 900., 260., true), (594., 792.));
        assert_eq!(letter_layout(350., 650., 480., true), (350., 606.));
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
