use crate::SiteTheme;
use pax_kit::*;

#[pax]
#[file("letter_card.pax")]
pub struct LetterCard {
    pub light_mode: Property<bool>,
    pub compact: Property<bool>,
    pub content_height: Property<f64>,
    pub _height_bound: Property<bool>,
}

impl LetterCard {
    pub fn mount(&mut self, ctx: &NodeContext) {
        crate::section_layout::bind_compact(ctx, &self.compact, 440.);
    }

    pub fn update(&mut self, ctx: &NodeContext) {
        if !self._height_bound.get() {
            self._height_bound
                .set(crate::section_layout::bind_height_with_padding(
                    ctx,
                    "letter_copy",
                    &self.content_height,
                    &Property::new(0.),
                ));
        }
    }
}
