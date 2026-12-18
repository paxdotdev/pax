use crate::route_pages::reduced_motion;
use pax_film_art::Art;
use pax_kit::*;

#[pax]
#[file("art_study.pax")]
pub struct ArtStudy {
    pub frame: Property<f64>,
    pub zoom: Property<f64>,
}

impl ArtStudy {
    pub fn mount(&mut self, ctx: &NodeContext) {
        let bounds = ctx.bounds_self.clone();
        self.zoom.replace_with(LocalProperty::computed(
            move || {
                let (w, h) = bounds.get();
                100. * (w / 1920.).min((h - 64.).max(0.) / 1080.)
            },
            &[ctx.bounds_self.untyped()],
        ));
        if reduced_motion(ctx) {
            self.frame.set(329.);
        } else {
            self.play();
        }
    }

    pub fn replay(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.play();
    }

    fn play(&mut self) {
        // Finish on the last painted frame, before the film's next scene takes the period.
        let frame = self.frame.local();
        frame.cancel_transitions();
        frame.set(0.);
        frame.ease_to(
            329.,
            Duration::Milliseconds(5500.into()),
            EasingCurve::Linear,
        );
    }
}
