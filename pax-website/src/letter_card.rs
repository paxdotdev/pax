use crate::SiteTheme;
use pax_kit::*;

#[pax]
#[has_helpers]
#[file("letter_card.pax")]
pub struct LetterCard {
    pub light_mode: Property<bool>,
    pub ink: Property<f64>,
    pub compact: Property<bool>,
    pub content_height: Property<f64>,
    pub _height_bound: Property<bool>,
}

#[helpers]
impl LetterCard {
    pub fn vellum(light_mode: bool) -> Material {
        // Frost catches the point light even on black. Keep alpha in the
        // paint so the illuminated letterforms still show through the sheet.
        Material::custom(MaterialParams {
            ambient: Property::new(1.),
            diffuse: Property::new(0.02),
            specular: Property::new(if light_mode { 0.14 } else { 0. }),
            roughness: Property::new(0.92),
            frosted: Property::new(0.22),
            ..Default::default()
        })
    }

    // Keep the pen strokes legible outside the light's radius. Leave a
    // little more room for the highlight on silver than on white stock.
    pub fn foil(light_mode: bool) -> Material {
        Material::custom(MaterialParams {
            ambient: Property::new(0.94),
            diffuse: Property::new(0.16),
            specular: Property::new(if light_mode { 0.36 } else { 0.58 }),
            roughness: Property::new(0.38),
            ..Default::default()
        })
    }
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
