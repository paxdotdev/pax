use super::instruments::InstrumentInk;
use pax_kit::math::Point2;
use pax_kit::pax_engine::api::cursor::CursorStyle;
use pax_kit::*;

/// A pocket-sized version of Ink & Light's movable wax seal.
#[pax]
#[file("feature_gallery/wax_seal.pax")]
pub struct WaxSeal {
    pub reduced_motion: Property<bool>,
    pub seal_x: Property<f64>,
    pub seal_y: Property<f64>,
    pub lift: Property<f64>,
    pub impression: Property<usize>,
}

impl WaxSeal {
    pub fn mount(&mut self, _: &NodeContext) {
        self.seal_x.set(50.);
        self.seal_y.set(56.);
    }

    pub fn stamp(&mut self, ctx: &NodeContext, event: Event<Click>) {
        if event.mouse.button != MouseButton::Left {
            return;
        }
        let point = ctx.local_point(Point2::new(event.mouse.x, event.mouse.y));
        // Leave room for the wax rim and the postmark at the top of the flap.
        self.seal_x.set((point.x * 100.).clamp(20., 80.));
        self.seal_y.set((point.y * 100.).clamp(41., 70.));
        self.impression.set(self.impression.get() + 1);

        let lift = self.lift.local();
        lift.cancel_transitions();
        if self.reduced_motion.get() {
            lift.set(0.);
        } else {
            lift.set(1.);
            lift.ease_to(0., Duration::Milliseconds(340.into()), EasingCurve::OutBack);
        }
    }

    pub fn hover(&mut self, ctx: &NodeContext, _: Event<MouseOver>) {
        ctx.set_cursor(CursorStyle::Crosshair);
    }

    pub fn leave(&mut self, ctx: &NodeContext, _: Event<MouseOut>) {
        ctx.set_cursor(CursorStyle::Auto);
    }
}
