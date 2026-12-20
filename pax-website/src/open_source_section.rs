use crate::{copy_fade, Acrostic, HeroSection, SiteTheme};
use pax_kit::*;

#[pax]
#[file("open_source_section.pax")]
pub struct OpenSourceSection {
    pub light_mode: Property<bool>,
    pub content_height: Property<f64>,
    pub compact: Property<bool>,
    pub panel_height: Property<f64>,
    pub columns: Property<usize>,
    pub artwork_width: Property<f64>,
    pub artwork_scale_x: Property<f64>,
    pub artwork_scale_y: Property<f64>,
    pub artwork_height: Property<f64>,
    pub panel_width: Property<f64>,
    pub copy_target: Property<f64>,
    pub copy_playhead: Property<f64>,
    pub lift_backing: Property<f64>,
    pub lift_heading: Property<f64>,
    pub lift_intro: Property<f64>,
    pub lift_mission: Property<f64>,
    pub lift_link: Property<f64>,
    pub _height_bound: Property<bool>,
}

impl OpenSourceSection {
    pub fn copy_visibility(&mut self, ctx: &NodeContext, event: Event<ViewportProximityChange>) {
        self.copy_target.set_if_neq(copy_fade::target(ctx, event));
    }

    pub fn mount(&mut self, ctx: &NodeContext) {
        copy_fade::bind(ctx, &self.copy_target, &self.copy_playhead);
        crate::section_layout::bind_compact(ctx, &self.compact, 760.0);
        let bounds = ctx.bounds_self.clone();
        let nav_width = ctx.with_store(|nav: &mut crate::site_shell::LogoNavigation| nav.island_width.clone())
            .unwrap_or_else(|_| LocalProperty::new(0.0));
        // Fit against the viewport, never the height we publish to the parent.
        let viewport = ctx.viewport.clone();
        let panel_height = self.panel_height.local();
        let deps = [bounds.untyped(), nav_width.untyped(), viewport.untyped(), panel_height.untyped()];
        let content_height = self.content_height.local();
        let art_scale_y = self.artwork_scale_y.local();
        let columns = self.columns.local();
        let panel_width = self.panel_width.local();
        let art_width = self.artwork_width.local();
        let art_scale_x = self.artwork_scale_x.local();
        let art_height = self.artwork_height.local();
        let update = move || {
            let section = (bounds.get().0, viewport.get().height);
            let (count, width, panel) = mission_layout(section, nav_width.get());
            columns.set_if_neq(count);
            art_width.set_if_neq(width);
            art_scale_x.set_if_neq(if width > 0.0 { 100.0 * section.0 / width } else { 100.0 });
            let height = Acrostic::height(width, count);
            let (scale_y, extent) = mission_height(height, panel_height.get());
            art_height.set_if_neq(height);
            art_scale_y.set_if_neq(scale_y);
            content_height.set_if_neq(extent);
            panel_width.set_if_neq(panel);
        };
        update();
        ctx.subscribe(&deps, update);
    }

    pub fn on_pre_render(&mut self, ctx: &NodeContext) {
        if !self._height_bound.get() {
            self._height_bound.set(crate::section_layout::bind_height_with_padding(
                ctx,
                "open_source_content",
                &self.panel_height,
                &Property::new(0.),
            ));
        }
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

fn mission_layout((width, height): (f64, f64), nav_width: f64) -> (usize, f64, f64) {
    let field = width.max(0.0);
    let (columns, art) = Acrostic::fit_four_rows(field, height);
    let clear_sides = field * (1.0 - 2.0 / columns as f64);
    // A single-line heading plus its insets sets the measure, not the
    // number of acrostic cells behind it.
    let minimum = (field - 32.0).clamp(0.0, 300.0);
    let panel = clear_sides.clamp(minimum, 640.0);
    // The source drawer can leave the artwork narrower than the site's nav.
    (columns, art, panel.max(nav_width).min(field))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!((cols, art, panel), (3, 390., 300.));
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
