use crate::{book_spread::BookSpread, SiteTheme};
use increment_cube::IncrementCube;
use pax_kit::*;

#[pax]
#[has_helpers]
#[file("authoring_section.pax")]
pub struct AuthoringSection {
    pub light_mode: Property<bool>,
    pub content_height: Property<f64>,
    pub reading_margin: Property<f64>,
    pub _height_bound: Property<bool>,
    pub compact: Property<bool>,
    pub sources: Property<Vec<ExampleSource>>,
    pub selected_source: Property<usize>,
    pub source_open: Property<bool>,
    pub scroll_y: Property<f64>,
    pub reduced_motion: Property<bool>,
    pub cube_count: Property<u64>,
}

pub(crate) const HEIGHT_SOURCE: &str = "authoring_content";

#[helpers]
impl AuthoringSection {
    pub fn content_sizes(
        width: f64,
        height: f64,
        animate: bool,
        reading_margin: f64,
    ) -> Vec<Option<Size>> {
        let px = |value: f64| Some(Size::Pixels(value.max(0.0).into()));
        // Only the copy needs intrinsic measurement. Reserve the book's space
        // before its live pages mount, including in the flat presentation.
        vec![
            px(if animate {
                (height * 0.1).clamp(60., 108.)
            } else {
                16.0
            }),
            None,
            px(if animate {
                BookSpread::opening_gap(width, height)
            } else {
                reading_margin - if width < 760.0 { 5.0 } else { 1.0 }
            }),
            px(BookSpread::reading_height(width, height)),
        ]
    }
}

impl AuthoringSection {
    pub fn handle_mount(&mut self, ctx: &NodeContext) {
        self._height_bound.set(false);
        if let Ok(reduced) =
            ctx.with_store(|motion: &mut crate::site_theme::ReducedMotion| motion.0.clone())
        {
            let deps = [reduced.untyped()];
            self.reduced_motion
                .replace_with(LocalProperty::computed(move || reduced.get(), &deps));
        }
        crate::section_layout::bind_compact(ctx, &self.compact, 900.0);
        let bounds = ctx.bounds_self.clone();
        let deps = [bounds.untyped()];
        self.reading_margin
            .replace_with(LocalProperty::computed_with_cutoff(
                move || BookSpread::reading_margin(bounds.get().0),
                &deps,
                PartialEq::eq,
            ));
    }

    pub fn expand_source(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.source_open.set(true);
    }

    pub fn handle_pre_render(&mut self, ctx: &NodeContext) {
        if !self._height_bound.get() {
            self._height_bound
                .set(crate::section_layout::bind_height_with_padding(
                    ctx,
                    HEIGHT_SOURCE,
                    &self.content_height,
                    &self.reading_margin,
                ));
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_hero_curtain_ends_above_the_themed_language_and_cube_section() {
        let hero = include_str!("hero_section.pax");
        assert_eq!(hero.matches("<HeroCurtain").count(), 1);
        let curtain = hero
            .split_once("<HeroCurtain")
            .unwrap()
            .1
            .split_once("/>")
            .unwrap()
            .0;
        for attribute in ["class=\"hero_sweep\"", "width=100%", "height=100%"] {
            assert!(curtain.contains(attribute));
        }

        let section = include_str!("authoring_section.pax");
        assert!(!section.contains("<HeroCurtain"));
        assert!(!section.contains("<Impressionist"));
        assert!(!section.contains("<WetPane"));
        assert!(section.contains("<Rectangle class=\"site_ink\""));
        assert!(section.contains("id=authoring_intro"));
        assert!(section.contains("id=cube_stage"));
        assert!(section.contains("<BookSpread"));
        assert!(section.contains("<ExampleSourceViewer"));
    }
}
