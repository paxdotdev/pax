use crate::{copy_fade, DeviceCarousel, HeroSection, SiteTheme};
use pax_kit::*;

const COMPACT_BREAKPOINT_PX: f64 = 760.0;
pub(crate) const HEIGHT_SOURCE: &str = "runtime_content";

#[pax]
#[file("runtime_section.pax")]
pub struct RuntimeSection {
    pub light_mode: Property<bool>,
    pub content_height: Property<f64>,
    pub compact: Property<bool>,
    pub cube_showing: Property<bool>,
    pub stage_top: Property<f64>,
    pub stage_height: Property<f64>,
    pub copy_target: Property<f64>,
    pub copy_playhead: Property<f64>,
    pub lift_heading: Property<f64>,
    pub lift_platforms: Property<f64>,
    pub lift_rendering: Property<f64>,
}

fn stage_height(width: f64, viewport: f64) -> f64 {
    if width < COMPACT_BREAKPOINT_PX {
        (width * 1.02).min(500.)
    } else {
        (width * 0.62).min(viewport * 0.76)
    }
}

// The mobile stack already includes the stage in its gutter. On desktop
// the stage and copy share a row and either one can be taller.
fn section_height(compact: bool, stage: f64, stack: f64) -> f64 {
    let content = if compact {
        stack + 32.
    } else {
        stage.max(stack)
    };
    content.ceil() + crate::section_layout::SECTION_EDGE_PX
}

pub(crate) fn pending_section_height(width: f64, viewport: f64) -> f64 {
    let compact = width < COMPACT_BREAKPOINT_PX;
    let stage = stage_height(width, viewport);
    let stack = if compact { 288. + stage + 18. } else { 500. };
    section_height(compact, stage, stack)
}

impl RuntimeSection {
    pub fn copy_visibility(&mut self, ctx: &NodeContext, event: Event<ViewportProximityChange>) {
        self.copy_target.set_if_neq(copy_fade::target(ctx, event));
    }

    pub fn handle_mount(&mut self, ctx: &NodeContext) {
        copy_fade::bind(ctx, &self.copy_target, &self.copy_playhead);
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

    pub fn measure_heading(&mut self, ctx: &NodeContext) {
        // Follow wrapping, not the heading's animated scale and translation.
        let measured = ctx.measured_size.clone();
        let deps = [measured.untyped()];
        self.stage_top
            .replace_with(LocalProperty::computed_with_cutoff(
                move || {
                    let heading = measured.get().map_or(0., |(_, h)| h);
                    crate::section_layout::SECTION_EDGE_PX + heading + 18.
                },
                &deps,
                PartialEq::eq,
            ));
    }

    pub fn measure_copy(&mut self, ctx: &NodeContext) {
        let copy = ctx.measured_size.clone();
        let stage = self.stage_height.local();
        let compact = self.compact.local();
        let height = self.content_height.local();
        let deps = [copy.untyped(), stage.untyped(), compact.untyped()];
        let update = move || {
            if let Some((_, h)) = copy.get() {
                height.set_if_neq(section_height(compact.get(), stage.get(), h));
            }
        };
        update();
        ctx.subscribe(&deps, update);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_desktop_measures_the_stage_separately() {
        let padding = crate::section_layout::SECTION_EDGE_PX;
        assert_eq!(section_height(false, 684., 500.), 684. + padding);
        assert_eq!(section_height(false, 540., 618.), 618. + padding);
        let stack = 92. + 18. + 398. + 24. + 350.;
        assert_eq!(section_height(true, 398., stack), stack + 32. + padding);
    }

    #[test]
    fn carousel_uses_the_page_background_and_the_curtain_backs_the_footer_links() {
        let runtime = include_str!("runtime_section.pax");
        let (intro, background) = runtime.rsplit_once("</Stacker>").unwrap();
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
    fn one_carousel_shares_the_live_calculator_route_across_layouts() {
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
