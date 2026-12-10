#![allow(unused_imports)]

use crate::{FrameworkSection, GetStarted, GlassAction, HeroCurtain, SiteTheme};
use pax_kit::*;

const COMPACT_BREAKPOINT_PX: f64 = 1000.0;

#[pax]
#[file("resource_section.pax")]
pub struct ResourceSection {
    pub light_mode: Property<bool>,
    pub compact: Property<bool>,
    pub content_height: Property<f64>,
    pub get_started_height: Property<f64>,
    pub oscilloscope_height: Property<f64>,
    pub _height_bound: Property<bool>,
}

impl ResourceSection {
    pub fn toggle_appearance(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.light_mode.set(!self.light_mode.get());
    }

    pub fn handle_mount(&mut self, ctx: &NodeContext) {
        self._height_bound.set(false);
        crate::section_layout::bind_compact(ctx, &self.compact, COMPACT_BREAKPOINT_PX);
    }

    pub fn handle_pre_render(&mut self, ctx: &NodeContext) {
        if !self._height_bound.get() {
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
