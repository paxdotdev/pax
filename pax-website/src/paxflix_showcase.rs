use crate::{
    site_theme::{IdleMotion, ReducedMotion},
    DeviceFrame, SiteTheme,
};
use pax_kit::*;
use paxflix::Paxflix;

/// Four recorded screens orbit the live tablet. Compact layouts link to the app.
#[pax]
#[file("paxflix_showcase.pax")]
pub struct PaxflixShowcase {
    pub light_mode: Property<bool>,
    pub compact: Property<bool>,
    pub stage_scale: Property<f64>,
    pub active: Property<bool>,
    pub progress: Property<f64>,
    pub animate: Property<bool>,
    pub frame: Property<f64>,
    pub recording_time: Property<f64>,
    pub orbit_zoom: Property<f64>,
    pub landing_zoom: Property<f64>,
    pub landing: Property<f64>,
    pub tablet_zoom: Property<f64>,
    pub catalog_scroll_y: Property<f64>,
}

// The four 30 fps captures share the film's 60 fps playhead. The last
// recorded frame starts at 110/30, one frame before the end of the files.
fn recording_time(frame: f64) -> f64 {
    (frame * 0.5).round().clamp(0., 110.) / 30.
}

impl PaxflixShowcase {
    pub fn mount(&mut self, ctx: &NodeContext) {
        // The page stays put while the tablet consumes vertical scrolling.
        // Let its incoming posters share the page's decorative motion pause.
        if let Ok(idle) = ctx.with_store(|idle: &mut IdleMotion| idle.clone()) {
            idle.observe_scroll(ctx, &self.catalog_scroll_y);
        }
        let web = ctx.platform.is_web();
        let reduced = ctx
            .with_store(|motion: &mut ReducedMotion| motion.0.clone())
            .unwrap_or_else(|_| LocalProperty::new(false));
        let deps = [reduced.untyped()];
        self.animate.replace_with(LocalProperty::computed(
            move || web && !reduced.get(),
            &deps,
        ));
        // Sample both directions from the current document position. The
        // timeline itself supplies easing, so there's no catch-up after a jump.
        let progress = self.progress.local();
        let animate = self.animate.local();
        let deps = [progress.untyped(), animate.untyped()];
        self.frame.replace_with(LocalProperty::computed_with_cutoff(
            move || {
                if animate.get() {
                    progress.get() * 222.
                } else {
                    222.
                }
            },
            &deps,
            PartialEq::eq,
        ));
        let frame = self.frame.local();
        let deps = [frame.untyped()];
        self.recording_time
            .replace_with(LocalProperty::computed_with_cutoff(
                move || recording_time(frame.get()),
                &deps,
                PartialEq::eq,
            ));
        let orbit = self.orbit_zoom.local();
        let target = self.landing_zoom.local();
        let landing = self.landing.local();
        let deps = [orbit.untyped(), target.untyped(), landing.untyped()];
        self.tablet_zoom.replace_with(LocalProperty::computed(
            move || orbit.get() + (target.get() - orbit.get()) * landing.get(),
            &deps,
        ));
    }

    pub fn launch(&mut self, ctx: &NodeContext, _: Event<ButtonClick>) {
        ctx.navigate_to("/paxflix/", NavigationTarget::Current);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_live_tablet_and_compact_capture_keep_their_launch_actions() {
        let template = include_str!("paxflix_showcase.pax");
        let (tablet, recordings) = template.split_once("if self.active").unwrap();
        assert_eq!(tablet.matches("<Paxflix ").count(), 1);
        assert!(tablet.contains("embedded=true disable_keyboard=true disable_card_entrances=true"));
        assert!(tablet.contains("inherit_pointer_light=true"));
        assert!(tablet.contains("shelf_limit=21"));
        assert!(tablet.contains("window_cards={@target.web}"));
        assert!(tablet.contains("scroll_y=bind:self.catalog_scroll_y"));
        let demo = include_str!("paxflix_page.pax");
        assert!(demo.contains("<Paxflix "));
        assert!(!demo.contains("shelf_limit"));
        assert!(demo.contains("window_cards={@target.web && @target.iphone}"));
        assert!(tablet.contains("assets/paxflix/tablet-light.jpg"));
        assert!(tablet.contains("assets/paxflix/tablet.jpg"));
        assert!(tablet.contains("url=\"/paxflix/\""));
        assert_eq!(tablet.matches("@button_click=self.launch").count(), 2);
        assert!(!recordings.contains("<Paxflix "));
    }

    #[test]
    fn all_four_recordings_follow_the_same_non_looping_film_clock() {
        let template = include_str!("paxflix_showcase.pax");
        assert_eq!(
            template.matches("<NativeVideo class=\"recording\"").count(),
            4
        );
        for name in ["art", "calculator", "redo", "scope"] {
            assert!(template.contains(&format!("url=\"assets/devices/{name}.mp4\"")));
            assert!(template.contains(&format!("poster=\"assets/devices/{name}.jpg\"")));
        }
        assert!(template.contains("time: {self.recording_time}"));
        assert!(template.contains("if self.active && self.animate {"));
        for frame in [0., 61.75, 221., 222., 132., 132.5, 0.] {
            let time = super::recording_time(frame);
            assert!((time * 30.).fract().abs() < 1e-9);
            assert!(time <= 110. / 30.);
            assert!((time - f64::min(frame, 221.) / 60.).abs() <= 1. / 60. + 1e-9);
        }
        assert!(template.contains("playhead: {self.frame}"));
        assert!(template.contains("loop: false"));
        assert_eq!(template.matches("rotate:").count(), 4);
    }
}
