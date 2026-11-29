use crate::{GetStarted, SiteTheme};
use pax_kit::*;

#[pax]
#[file("steerable_section.pax")]
pub struct SteerableSection {
    pub light_mode: Property<bool>,
    pub compact: Property<bool>,
    pub content_height: Property<f64>,
    pub prompt_height: Property<f64>,
    pub _height_bound: Property<bool>,
}

impl SteerableSection {
    pub fn mount(&mut self, ctx: &NodeContext) {
        crate::section_layout::bind_compact(ctx, &self.compact, 760.0);
    }

    pub fn measure(&mut self, ctx: &NodeContext) {
        if !self._height_bound.get() {
            self._height_bound.set(crate::section_layout::bind_height(
                ctx,
                "steerable_content",
                &self.content_height,
            ));
        }
    }
}
