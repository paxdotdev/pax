use crate::route_pages::reduced_motion;
use pax_kit::*;

const CARDS: [(&str, &str); 5] = [
    ("Bonjour…", "Hello…"),
    ("Comment ça va ?", "How are you?"),
    ("Très bien !", "Very well!"),
    ("Merci beaucoup", "Thank you so much"),
    ("À bientôt !", "See you soon!"),
];

#[pax]
#[file("redo.pax")]
pub struct Redo {
    pub french: Property<String>,
    pub english: Property<String>,
    pub turn: Property<f64>,
    pub progress: Property<f64>,
    pub zoom: Property<f64>,
    #[pax(rust)]
    card: usize,
    #[pax(rust)]
    reverse: bool,
}

impl Redo {
    pub fn mount(&mut self, ctx: &NodeContext) {
        let bounds = ctx.bounds_self.clone();
        self.zoom.replace_with(LocalProperty::computed(
            move || {
                let (w, h) = bounds.get();
                100. * (w / 390.).min(h / 696.).min(1.25)
            },
            &[ctx.bounds_self.untyped()],
        ));
        self.show_card();
    }

    fn show_card(&mut self) {
        self.turn.local().cancel_transitions();
        self.reverse = false;
        self.turn.set(0.);
        let (front, back) = CARDS[self.card];
        self.french.set(front.into());
        self.english.set(back.into());
        self.progress
            .set(100. * (self.card + 1) as f64 / CARDS.len() as f64);
    }

    pub fn next(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.card = (self.card + 1) % CARDS.len();
        self.show_card();
    }

    pub fn flip(&mut self, ctx: &NodeContext, _: Event<Click>) {
        self.turn_over(ctx);
    }

    pub fn flip_button(&mut self, ctx: &NodeContext, _: Event<ButtonClick>) {
        self.turn_over(ctx);
    }

    fn turn_over(&mut self, ctx: &NodeContext) {
        self.reverse = !self.reverse;
        let target = if self.reverse { 1. } else { 0. };
        let turn = self.turn.local();
        turn.cancel_transitions();
        if reduced_motion(ctx) {
            turn.set(target);
        } else {
            turn.ease_to(
                target,
                Duration::Milliseconds(560.into()),
                EasingCurve::InOutQuad,
            );
        }
    }

    pub fn hover(&mut self, ctx: &NodeContext, _: Event<MouseOver>) {
        ctx.set_cursor(pax_kit::pax_engine::api::cursor::CursorStyle::Pointer);
    }

    pub fn leave(&mut self, ctx: &NodeContext, _: Event<MouseOut>) {
        ctx.set_cursor(pax_kit::pax_engine::api::cursor::CursorStyle::Auto);
    }
}
