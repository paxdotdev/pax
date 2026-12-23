#![allow(unused_imports)]

use crate::{Acrostic, GetStarted, GlassAction, HeroCurtain, SiteTheme};
use pax_kit::*;

const COMPACT_BREAKPOINT_PX: f64 = 1000.0;

#[pax]
#[file("resource_section.pax")]
pub struct ResourceSection {
    pub light_mode: Property<bool>,
    pub study: Property<bool>,
    pub panel_width: Property<f64>,
    pub grid_height: Property<f64>,
    pub margin: Property<f64>,
    pub copy_height: Property<f64>,
    pub columns: Property<usize>,
    pub art_height: Property<f64>,
    pub compact: Property<bool>,
    pub content_height: Property<f64>,
    pub get_started_height: Property<f64>,
    pub _height_bound: Property<bool>,
}

// A letter is inset 40 units on either side. Its 25-unit stroke
// consumes 12.5 of each inset, leaving 55 between adjacent columns.
fn grid_layout(width: f64, viewport: f64, copy: f64, nav: f64) -> (usize, f64, f64, f64) {
    let (count, art, panel) = crate::open_source_section::mission_layout((width, viewport), nav);
    let cell = width.max(1.) / count as f64;
    let gutter = 0.055 * cell;
    // Keep part of the tapes visible above and below even the taller AI prompt.
    let reveal = if width < 760. { 0.26 * cell } else { gutter };
    let height = Acrostic::height(art, count).max(copy + 2. * reveal).max(1.);
    // The glyph already contributes half a gutter at the top and bottom,
    // scaled vertically with the art. Add only the remaining distance.
    let edge = (gutter - height * 27.5 / 3500.).max(0.);
    (count, panel, height, 0.5 * (height - copy) + edge)
}

impl ResourceSection {
    pub fn toggle_appearance(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.light_mode.set(!self.light_mode.get());
    }

    pub fn handle_mount(&mut self, ctx: &NodeContext) {
        self._height_bound.set(false);
        let bounds = ctx.bounds_self.clone();
        let measured = self.copy_height.local();
        let columns = self.columns.local();
        let art = self.art_height.local();
        let panel = self.panel_width.local();
        let grid = self.grid_height.local();
        let margin = self.margin.local();
        let study = self.study.local();
        let nav = ctx
            .with_store(|nav: &mut crate::site_shell::LogoNavigation| nav.island_width.clone())
            .unwrap_or_else(|_| LocalProperty::new(0.));
        let viewport = ctx.viewport.clone();
        let deps = [
            bounds.untyped(),
            measured.untyped(),
            viewport.untyped(),
            nav.untyped(),
            study.untyped(),
        ];
        let layout = move || {
            if !study.get() {
                margin.set_if_neq(crate::section_layout::SECTION_EDGE_PX);
                return;
            }
            let width = bounds.get().0;
            let (count, width_px, height, edge) =
                grid_layout(width, viewport.get().height, measured.get(), nav.get());
            panel.set_if_neq(width_px);
            columns.set_if_neq(count);
            art.set_if_neq(Acrostic::height(width, count).max(1.));
            grid.set_if_neq(height);
            margin.set_if_neq(edge);
        };
        layout();
        ctx.subscribe(&deps, layout);
        crate::section_layout::bind_compact(ctx, &self.compact, COMPACT_BREAKPOINT_PX);
    }

    pub fn handle_pre_render(&mut self, ctx: &NodeContext) {
        if !self._height_bound.get() {
            if !crate::section_layout::bind_height_with_padding(
                ctx,
                "closing_copy",
                &self.copy_height,
                &Property::new(0.),
            ) {
                return;
            }
            self._height_bound
                .set(crate::section_layout::bind_height_with_padding(
                    ctx,
                    "footer_content",
                    &self.content_height,
                    &self.margin,
                ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_setup_modes_keep_the_letter_panel_width_and_one_gutter() {
        for (width, viewport, nav) in [
            (390., 844., 216.),
            (1024., 900., 480.),
            (1280., 840., 542.),
            (1920., 1080., 542.),
        ] {
            let (_, _, letter) = crate::open_source_section::mission_layout((width, viewport), nav);
            for copy in [420., 745.] {
                let (columns, panel, height, margin) = grid_layout(width, viewport, copy, nav);
                assert_eq!(panel, letter);
                assert!(height > copy);
                let gap = margin - 0.5 * (height - copy) + height * 27.5 / 3500.;
                assert!((gap - 0.055 * width / columns as f64).abs() < 1e-8);
            }
        }
    }
}
