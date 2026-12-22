#![allow(unused_imports)]

use crate::{Acrostic, GetStarted, GlassAction, HeroCurtain, SiteTheme};
use pax_kit::*;

const COMPACT_BREAKPOINT_PX: f64 = 1000.0;

#[pax]
#[file("resource_section.pax")]
pub struct ResourceSection {
    pub light_mode: Property<bool>,
    pub study: Property<bool>,
    pub copy_width: Property<f64>,
    pub copy_height: Property<f64>,
    pub columns: Property<usize>,
    pub art_height: Property<f64>,
    pub compact: Property<bool>,
    pub content_height: Property<f64>,
    pub get_started_height: Property<f64>,
    pub _height_bound: Property<bool>,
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
        let copy_width = self.copy_width.local();
        let deps = [bounds.untyped(), measured.untyped()];
        let layout = move || {
            let width = bounds.get().0;
            copy_width.set_if_neq((width - 48.).clamp(0., 610.));
            let (count, _) = Acrostic::fit_four_rows(width, measured.get());
            columns.set_if_neq(count);
            art.set_if_neq(Acrostic::height(width, count).max(1.));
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
                    &Property::new(crate::section_layout::SECTION_EDGE_PX),
                ));
        }
    }
}
