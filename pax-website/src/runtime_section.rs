#![allow(unused_imports)]

use crate::{
    site_shell::{DESKTOP_NAV_GAP, DESKTOP_NAV_HEIGHT},
    PaxflixShowcase, SiteTheme,
};
use pax_kit::*;

const COMPACT_BREAKPOINT_PX: f64 = 760.0;
const BOTTOM_INSET: f64 = 24.0;

#[pax]
#[has_helpers]
#[file("runtime_section.pax")]
pub struct RuntimeSection {
    pub light_mode: Property<bool>,
    pub content_height: Property<f64>,
    pub _height_bound: Property<bool>,
    pub compact: Property<bool>,
    pub showcase_scale: Property<f64>,
    pub scene_progress: Property<f64>,
    pub device_progress: Property<f64>,
    pub _recordings_near: Property<bool>,
}

// The section allocates the stage and its Stacker row from the same width.
fn showcase_scale(section_width: f64, compact: bool) -> f64 {
    if !section_width.is_finite() {
        return 0.0;
    }
    let width = if compact {
        section_width - 48.0
    } else {
        section_width * 0.88
    };
    width.max(0.0) / 1280.0
}

pub(crate) const HEIGHT_SOURCE: &str = "runtime_content";

// The copy above the devices wraps independently of the stage. Start the
// sweep as its center enters the viewport and land the tablet in the middle.
fn device_progress(
    progress: f64,
    viewport: f64,
    row_height: f64,
    content_height: f64,
    stage_height: f64,
) -> f64 {
    if content_height <= 0. || viewport <= 0. {
        return 0.;
    }
    let top = crate::scroll_story::section_top(progress, viewport, row_height);
    let center = top + (row_height + content_height - stage_height) / 2. - BOTTOM_INSET;
    ((viewport - center) / (0.5 * viewport)).clamp(0., 1.)
}

#[helpers]
impl RuntimeSection {
    // Keep the nav's outer gap below it too, and mirror the entire inset at the foot.
    pub fn tablet_zoom(scale: f64, compact: bool, viewport: f64) -> f64 {
        if compact || scale <= 0. {
            return 76.;
        }
        let inset = DESKTOP_NAV_HEIGHT + 2. * DESKTOP_NAV_GAP;
        let height = (viewport - 2. * inset).max(1.);
        100. * (height / (812. * scale)).min(1280. / 1048.)
    }

    pub fn stage_height(scale: f64, compact: bool, viewport: f64) -> f64 {
        let orbit = scale * 729.;
        if compact {
            return orbit + 52.;
        }
        let tablet = 812. * scale * Self::tablet_zoom(scale, compact, viewport) / 100.;
        orbit.max(tablet + 2. * BOTTOM_INSET)
    }

    pub fn cell_sizes(scale: f64, compact: bool, viewport: f64) -> Vec<Option<Size>> {
        let height = Self::stage_height(scale, compact, viewport);
        vec![None, Some(Size::Pixels(height.into()))]
    }

    pub fn copy_inset(compact: bool) -> f64 {
        if compact {
            56.0
        } else {
            80.0
        }
    }
}

// The demo and editorial insets have an intrinsic height before any native
// text is measured. The live content measurement takes over at the actual
// preview width, including when a drawer changes the available space.
pub(crate) fn pending_section_height(width: f64, viewport: f64) -> f64 {
    let compact = width < COMPACT_BREAKPOINT_PX;
    let scale = showcase_scale(width, compact);
    (RuntimeSection::stage_height(scale, compact, viewport)
        + 2.0 * RuntimeSection::copy_inset(compact)
        + BOTTOM_INSET)
        .ceil()
        .max(400.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tablet_lands_at_center_after_copy_reflow_in_either_direction() {
        for (width, viewport, content) in [
            (1280., 720., 1360.),
            (390., 844., 980.),
            (900., 1440., 1140.),
        ] {
            let compact = width < COMPACT_BREAKPOINT_PX;
            let stage =
                RuntimeSection::stage_height(showcase_scale(width, compact), compact, viewport);
            let row = f64::max(1.5 * viewport, content);
            let section_top = 2400.;
            let center = section_top + (row + content - stage) / 2. - BOTTOM_INSET;
            for (at, expected) in [(1.1, 0.), (0.75, 0.5), (0.5, 1.), (0.75, 0.5), (1., 0.)] {
                let chapter = crate::scroll_story::section_progress(
                    center - at * viewport,
                    viewport,
                    section_top,
                    row,
                );
                assert!(
                    (device_progress(chapter, viewport, row, content, stage) - expected).abs()
                        < 1e-9
                );
            }
        }
    }

    #[test]
    fn desktop_tablet_fits_the_gutters_and_mirrors_the_navigation_inset() {
        for (width, height) in [(1800., 1043.), (1280., 850.), (900., 1200.), (2560., 900.)] {
            let scale = showcase_scale(width, false);
            let zoom = RuntimeSection::tablet_zoom(scale, false, height) * scale / 100.;
            let tablet = zoom * 812.;
            assert!((tablet - (height - 160.).min(width * 0.88 * 812. / 1048.)).abs() < 1e-6);
            assert!(RuntimeSection::stage_height(scale, false, height) >= tablet + 47.99);
        }
    }

    #[test]
    fn stage_and_row_share_the_allocated_width_across_the_breakpoint() {
        for width in [0.0, 47.0, 48.0, f64::NAN, f64::INFINITY] {
            assert_eq!(showcase_scale(width, true), 0.0);
        }
        for width in [272.0, 759.0, 760.0, 1126.0, 2560.0] {
            let compact = width < COMPACT_BREAKPOINT_PX;
            let expected_width = if compact { width - 48.0 } else { width * 0.88 };
            assert!((showcase_scale(width, compact) * 1280.0 - expected_width).abs() < 0.001);
        }
    }

    #[test]
    fn paxflix_uses_the_page_background_and_the_curtain_backs_the_footer_links() {
        let runtime = include_str!("runtime_section.pax");
        let (content, background) = runtime.rsplit_once("</Stacker>").unwrap();
        let (intro, _) = content.split_once("<PaxflixShowcase").unwrap();
        assert!(intro.contains(">Native to the metal</Text>"));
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
    fn paxflix_has_its_own_row_and_the_live_calculator_keeps_its_own_route() {
        let runtime = include_str!("runtime_section.pax");
        assert_eq!(runtime.matches("<PaxflixShowcase").count(), 1);
        assert!(runtime.contains("@viewport_proximity_change=self.prepare_recordings"));
        assert!(runtime.contains("self.compact ? (self.scene_progress > 0 && self.scene_progress < 100) : self._recordings_near"));
        assert!(!runtime.contains("<CalculatorPreview"));
        let authoring = include_str!("authoring_section.pax");
        assert!(!authoring.contains("<CalculatorPreview"));
        assert!(include_str!("playground_page.pax").contains("<LedOscilloscope"));
        assert!(!include_str!("resource_section.pax").contains("<LedOscilloscope"));
        assert!(!include_str!("resource_section.pax").contains("<CalculatorPreview"));
        // The homepage uses a recording of the calculator.
        assert!(include_str!("paxflix_showcase.pax").contains("assets/devices/calculator.mp4"));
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

impl RuntimeSection {
    // Give the browser time to load the posters before the first seek.
    // The section stays in place while the devices move within it.
    pub fn prepare_recordings(&mut self, _: &NodeContext, event: Event<ViewportProximityChange>) {
        self._recordings_near.set_if_neq(event.current.in_proximity);
    }

    pub fn handle_mount(&mut self, ctx: &NodeContext) {
        self._height_bound.set(false);
        let bounds = ctx.bounds_self.clone();
        let deps = [bounds.untyped()];
        let compact_bounds = bounds.clone();
        self.compact
            .replace_with(LocalProperty::computed_with_cutoff(
                move || compact_bounds.get().0 < COMPACT_BREAKPOINT_PX,
                &deps,
                PartialEq::eq,
            ));
        let compact = self.compact.local();
        let deps = [bounds.untyped(), compact.untyped()];
        self.showcase_scale.replace_with(LocalProperty::computed(
            move || showcase_scale(bounds.get().0, compact.get()),
            &deps,
        ));

        let viewport = ctx.viewport.clone();
        let row = ctx.bounds_self.clone();
        let content = self.content_height.local();
        let chapter = self.scene_progress.local();
        let scale = self.showcase_scale.local();
        let compact = self.compact.local();
        let deps = [
            viewport.untyped(),
            row.untyped(),
            content.untyped(),
            chapter.untyped(),
            scale.untyped(),
            compact.untyped(),
        ];
        self.device_progress
            .replace_with(LocalProperty::computed_with_cutoff(
                move || {
                    device_progress(
                        chapter.get(),
                        viewport.get().height,
                        row.get().1,
                        content.get(),
                        Self::stage_height(scale.get(), compact.get(), viewport.get().height),
                    )
                },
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
                    &Property::new(BOTTOM_INSET),
                ));
        }
    }
}
