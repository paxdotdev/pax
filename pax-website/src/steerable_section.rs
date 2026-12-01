use crate::{site_theme::ReducedMotion, GetStarted, SiteTheme};
use pax_kit::*;
use snakeskin::Snakeskin;

#[pax]
#[file("steerable_section.pax")]
pub struct SteerableSection {
    pub light_mode: Property<bool>,
    pub reduced_motion: Property<bool>,
    pub skin_visible: Property<bool>,
    pub compact: Property<bool>,
    pub content_height: Property<f64>,
    pub prompt_height: Property<f64>,
    pub _height_bound: Property<bool>,
}

impl SteerableSection {
    pub fn mount(&mut self, ctx: &NodeContext) {
        if let Ok(reduced) = ctx.with_store(|motion: &mut ReducedMotion| motion.0.clone()) {
            let deps = [reduced.untyped()];
            self.reduced_motion
                .replace_with(LocalProperty::computed(move || reduced.get(), &deps));
        }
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
