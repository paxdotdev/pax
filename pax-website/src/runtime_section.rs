use crate::{DeviceCarousel, SiteTheme};
use pax_kit::*;

const COMPACT_BREAKPOINT_PX: f64 = 760.0;
pub(crate) const HEIGHT_SOURCE: &str = "runtime_content";

#[pax]
#[has_helpers]
#[file("runtime_section.pax")]
pub struct RuntimeSection {
    pub light_mode: Property<bool>,
    pub content_height: Property<f64>,
    pub _height_bound: Property<bool>,
    pub compact: Property<bool>,
    pub stage_height: Property<f64>,
}

fn stage_height(width: f64, viewport: f64) -> f64 {
    if width < COMPACT_BREAKPOINT_PX {
        (width * 1.02).min(500.)
    } else {
        (width * 0.62).min(viewport * 0.76)
    }
}

pub(crate) fn pending_section_height(width: f64, viewport: f64) -> f64 {
    stage_height(width, viewport) + 400.
}

#[helpers]
impl RuntimeSection {
    pub fn cell_sizes(height: f64) -> Vec<Option<Size>> {
        vec![Some(Size::Pixels(height.into())), None]
    }
}

impl RuntimeSection {
    pub fn handle_mount(&mut self, ctx: &NodeContext) {
        crate::section_layout::bind_compact(ctx, &self.compact, COMPACT_BREAKPOINT_PX);
        let bounds = ctx.bounds_self.clone();
        let viewport = ctx.viewport.clone();
        let deps = [bounds.untyped(), viewport.untyped()];
        self.stage_height
            .replace_with(LocalProperty::computed_with_cutoff(
                move || stage_height(bounds.get().0, viewport.get().height),
                &deps,
                PartialEq::eq,
            ));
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
    use super::*;

    #[test]
    fn the_device_row_precedes_the_measured_copy_at_both_widths() {
        for (width, viewport) in [(390., 844.), (1440., 900.)] {
            let height = stage_height(width, viewport);
            assert!(height < viewport);
            assert_eq!(
                RuntimeSection::cell_sizes(height),
                vec![Some(Size::Pixels(height.into())), None]
            );
        }
    }

    #[test]
    fn carousel_uses_the_page_background_and_the_curtain_backs_the_footer_links() {
        let runtime = include_str!("runtime_section.pax");
        let (content, background) = runtime.rsplit_once("</Stacker>").unwrap();
        let (_, intro) = content.split_once("<DeviceCarousel").unwrap();
        assert!(intro.contains(">One codebase, many devices</Text>"));
        for (label, targets) in [
            ("BETA", &["macOS", "iOS", "iPadOS", "WASM"][..]),
            ("ALPHA", &["Windows", "Linux", "Android"][..]),
        ] {
            for target in targets {
                let (_, status) = intro.split_once(&format!("{target} <sup")).unwrap();
                assert!(status.split_once("</sup>").unwrap().0.ends_with(label));
            }
        }
        // The shell already paints the full viewport behind the scroller.
        let shell = include_str!("site_shell.pax");
        assert!(shell.contains("<Rectangle fill={paint: {SiteTheme::ink(self.light_mode)}"));
        assert!(!background.contains("<Rectangle class=\"site_ink\""));
        assert!(!runtime.contains("<BrushedSteel "));
        assert!(!background.contains("backdrop_edge_fade"));
        let footer = include_str!("resource_section.pax");
        let (_, links_panel) = footer.split_once("id=footer_panel ").unwrap();
        assert!(links_panel.contains("id=footer_links"));
        assert_eq!(links_panel.matches("<HeroCurtain ").count(), 1);
        assert!(!runtime.contains("<ModularityRain"));

        let curtain = include_str!("hero_curtain.pax");
        let (_, sateen) = curtain.split_once("<Sateen ").unwrap();
        let (captured, _) = sateen.split_once("</Sateen>").unwrap();
        assert!(captured.contains("<Rectangle"));
        assert!(!captured.contains("<Text"));
        assert!(!captured.contains("slot("));
    }

    #[test]
    fn carousel_has_its_own_row_and_the_live_calculator_keeps_its_own_route() {
        let runtime = include_str!("runtime_section.pax");
        assert_eq!(runtime.matches("<DeviceCarousel").count(), 1);
        assert!(!runtime.contains("<CalculatorPreview"));
        let authoring = include_str!("authoring_section.pax");
        assert!(!authoring.contains("<CalculatorPreview"));
        assert!(include_str!("playground_page.pax").contains("<LedOscilloscope"));
        assert!(!include_str!("resource_section.pax").contains("<LedOscilloscope"));
        assert!(!include_str!("resource_section.pax").contains("<CalculatorPreview"));
        // The homepage uses a recording of the calculator.
        assert!(include_str!("device_carousel.pax").contains("assets/devices/calculator.mp4"));
        assert!(include_str!("calculator_page.pax").contains("<Calculator"));
    }

    #[test]
    fn hero_introduces_rust_in_the_supporting_copy_not_a_third_heading_line() {
        let headline = include_str!("rotating_headline.pax");
        assert!(!headline.contains(">with Rust</Text>"));
        let hero = include_str!("hero_section.pax");
        assert!(hero.contains(">Declare UIs in Pax and write logic in Rust.</Text>"));
        assert!(hero
            .contains(">Ship to native mobile, desktop, and web from a single codebase.</Text>"));
        assert!(hero.contains("self.font_px * 2.52"));
    }
}
