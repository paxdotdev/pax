use crate::{Acrostic, SiteTheme};
use pax_kit::*;

#[pax]
#[file("open_source_section.pax")]
pub struct OpenSourceSection {
    pub light_mode: Property<bool>,
    pub content_height: Property<f64>,
    pub compact: Property<bool>,
    pub columns: Property<usize>,
    pub artwork_width: Property<f64>,
    pub artwork_scale_x: Property<f64>,
    pub artwork_height: Property<f64>,
    pub panel_width: Property<f64>,
    pub _height_bound: Property<bool>,
}

impl OpenSourceSection {
    pub fn mount(&mut self, ctx: &NodeContext) {
        crate::section_layout::bind_compact(ctx, &self.compact, 760.0);
        let bounds = ctx.bounds_self.clone();
        let nav_width = ctx.with_store(|nav: &mut crate::site_shell::LogoNavigation| nav.island_width.clone())
            .unwrap_or_else(|_| LocalProperty::new(0.0));
        let deps = [bounds.untyped(), nav_width.untyped()];
        let columns = self.columns.local();
        let panel_width = self.panel_width.local();
        let art_width = self.artwork_width.local();
        let art_scale_x = self.artwork_scale_x.local();
        let art_height = self.artwork_height.local();
        let update = move || {
            let section = bounds.get();
            let (count, width, panel) = mission_layout(section, nav_width.get());
            columns.set_if_neq(count);
            art_width.set_if_neq(width);
            art_scale_x.set_if_neq(if width > 0.0 { 100.0 * section.0 / width } else { 100.0 });
            art_height.set_if_neq(Acrostic::height(width, count));
            panel_width.set_if_neq(panel);
        };
        update();
        ctx.subscribe(&deps, update);
    }

    pub fn on_pre_render(&mut self, ctx: &NodeContext) {
        if !self._height_bound.get() {
            self._height_bound.set(crate::section_layout::bind_height(
                ctx,
                "open_source_content",
                &self.content_height,
            ));
        }
    }
}

fn mission_layout((width, height): (f64, f64), nav_width: f64) -> (usize, f64, f64) {
    let field = width.max(0.0);
    let (columns, art) = Acrostic::fit_four_rows(field, height);
    let clear_sides = field * (1.0 - 2.0 / columns as f64);
    let panel = if clear_sides > 640.0 {
        // Expand into the cells already behind the copy, stopping just inside
        // their far edges without covering another column.
        let cell = field / columns as f64;
        let free_columns = ((field - 640.0) / (2.0 * cell)).floor();
        (field - 2.0 * cell * (free_columns + 0.04)).max(640.0)
    } else {
        clear_sides.max((field - 32.0).clamp(0.0, 300.0))
    };
    // The source drawer can leave the artwork narrower than the site's nav.
    (columns, art, panel.max(nav_width).min(field))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(mission_layout((1440., 900.), 542.).2 > 542.);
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
