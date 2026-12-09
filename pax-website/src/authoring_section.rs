use crate::SiteTheme;
use increment_cube::IncrementCube;
use pax_kit::*;

#[pax]
#[has_helpers]
#[file("authoring_section.pax")]
pub struct AuthoringSection {
    pub light_mode: Property<bool>,
    pub content_height: Property<f64>,
    pub _height_bound: Property<bool>,
    pub compact: Property<bool>,
    pub sources: Property<Vec<ExampleSource>>,
    pub selected_source: Property<usize>,
    pub source_open: Property<bool>,
    pub demo_open: Property<bool>,
    pub cube_count: Property<u64>,
}

pub(crate) const HEIGHT_SOURCE: &str = "authoring_content";

fn demo_heights(compact: bool) -> &'static [i64] {
    if compact {
        // The compact branch stacks the cube, source viewer, and expand button.
        &[360, 330, 44]
    } else {
        &[520]
    }
}

#[helpers]
impl AuthoringSection {
    pub fn content_sizes(compact: bool) -> Vec<Option<Size>> {
        let demo_height: i64 = demo_heights(compact).iter().sum();
        vec![None, Some(Size::Pixels(demo_height.into()))]
    }

    pub fn demo_sizes(compact: bool) -> Vec<Option<Size>> {
        demo_heights(compact)
            .iter()
            .map(|&height| Some(Size::Pixels(height.into())))
            .collect()
    }
}

impl AuthoringSection {
    pub fn handle_mount(&mut self, ctx: &NodeContext) {
        self._height_bound.set(false);
        crate::analytics::watch_drawer(ctx, &self.demo_open, "cube");
        crate::section_layout::bind_compact(ctx, &self.compact, 900.0);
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
                    &Property::new(crate::section_layout::SECTION_EDGE_PX),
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
        let curtain = hero.split_once("<HeroCurtain").unwrap().1.split_once("/>").unwrap().0;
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
        assert!(section.contains("<ExampleHost"));
        assert!(section.contains("<ExampleSourceViewer"));
    }
}
