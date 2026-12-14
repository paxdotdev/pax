use pax_kit::*;
extern crate self as pax_film;

mod art;
mod book;
mod close;
mod compose;
mod devices;
mod ink_dot;
mod kinetic;
mod opening;
mod panel;
mod playback;

pub use art::*;
pub use book::*;
pub use close::Close;
pub use compose::*;
pub use devices::*;
pub use ink_dot::InkDot;
pub use kinetic::Kinetic;
pub use opening::Opening;
pub use panel::*;
use playback::Playback;

pax_kit::runnable! { root: crate::Film }

#[pax]
#[has_helpers]
#[file("lib.pax")]
pub struct Film {
    pub scene: Property<String>,
    pub frame: Property<f64>,
    pub capture_frame: Property<f64>,
    pub ticking: Property<bool>,
    pub scroll_y: Property<f64>,
    pub scroll_travel: Property<f64>,
    #[pax(rust)]
    pub playback: Playback,
}

impl Film {
    fn publish(&self) {
        let (scene, frame) = self.playback.current_scene();
        if self.scene.read(|active| active != scene) {
            self.scene.set(scene.into());
        }
        self.frame.local().set_if_neq(frame.into());
        self.capture_frame
            .local()
            .set_if_neq(self.playback.capture_frame().map_or(-1.0, f64::from));
        self.ticking.local().set_if_neq(self.playback.ticking());
    }

    pub fn mount(&mut self, ctx: &NodeContext) {
        self.playback = Playback::start(ctx.elapsed_time_millis());
        if let Some(start) = self.playback.scroll_start() {
            self.capture_frame.set(-1.0);
            self.scroll_y.set(start);
            self.scroll_travel.set(playback::SCROLL_TRAVEL);
        } else {
            self.publish();
        }
    }

    pub fn tick(&mut self, ctx: &NodeContext) {
        self.playback.advance(ctx.elapsed_time_millis());
        self.publish();
    }

    pub fn replay(&mut self, ctx: &NodeContext, _: Event<Click>) {
        if self.playback.replay(ctx.elapsed_time_millis()) {
            self.publish();
        }
    }

    pub fn key(&mut self, ctx: &NodeContext, event: Event<KeyDown>) {
        if self
            .playback
            .key(&event.keyboard.key, ctx.elapsed_time_millis())
        {
            self.publish();
            event.prevent_default();
        }
    }
}

#[helpers]
impl Film {
    pub fn scroll_scene(y: f64) -> String {
        Playback::scroll_scene(y).0.to_owned()
    }

    pub fn scroll_frame(y: f64) -> f64 {
        Playback::scroll_scene(y).1.into()
    }
}

#[pax]
#[file("film_stage.pax")]
pub struct FilmStage {
    pub scene: Property<String>,
    pub frame: Property<f64>,
}
