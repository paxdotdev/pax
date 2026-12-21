use pax_kit::*;
use rand::Rng;
extern crate self as increment_cube;
pub mod input;
pub mod motion;
pub use input::Pressable;

pax_kit::runnable! { root: crate::Example }

#[pax]
#[file("example.pax")]
pub struct Example {}

#[pax]
#[file("invitation_tag.pax")]
pub struct InvitationTag {
    pub swing: Property<f64>,
    pub pitch: Property<f64>,
}

#[pax]
#[file("room.pax")]
pub struct Room {
    pub dark_mode: Property<bool>,
    pub side: Property<f64>,
}

impl Room {
    pub fn mount(&mut self, ctx: &NodeContext) {
        let bounds = ctx.bounds_self.clone();
        let deps = [bounds.untyped()];
        self.side.replace_with(LocalProperty::computed(
            move || {
                let (width, height) = bounds.get();
                // At 45° the floor's diagonal must cover both the depth
                // foreshortened by the 8° tilt and the lateral reach to
                // the far corner (half the room plus a sliding pane).
                let depth = height * 0.5 / 8_f64.to_radians().sin();
                ((depth + 1.5 * width) / std::f64::consts::SQRT_2).ceil() + 2.
            },
            &deps,
        ));
    }
}

#[pax]

pub struct CubeFace {
    pub side: CuboidSide,
    pub label: String,
}

#[pax]
#[derive(PartialEq)]
pub struct CubePose {
    pub pitch: f64,
    pub yaw: f64,
    pub bank: f64,
    pub visible: Vec<f64>,
    pub swing: f64,
    pub tag_pitch: f64,
}

/// A floating counter with a click-driven roll.
#[pax]
#[file("lib.pax")]
pub struct IncrementCube {
    pub count: Property<u64>,
    /// Use the charcoal room instead of the default ivory room.
    pub dark_mode: Property<bool>,
    pub pose: Property<CubePose>,
    pub count_font_size: Property<f64>,
    pub faces: Property<Vec<CubeFace>>,
    pub tag_attached: Property<bool>,
    pub rolling: Property<bool>,
    pub stage_scale: Property<f64>,
    pub lift: Property<f64>,
    pub reduced_motion: Property<bool>,
    #[pax(rust)]
    pub motion: motion::Roll,
    #[pax(rust)]
    pub history: motion::History,
}

impl IncrementCube {
    pub fn scale_to_fit((width, height): (f64, f64)) -> f64 {
        (width / 400.).min(height / 480.).min(1.25)
    }

    pub fn mount(&mut self, ctx: &NodeContext) {
        let count = self.count.clone();
        let deps = [count.untyped()];
        self.count_font_size.replace_with(LocalProperty::computed(
            move || (270.0 / count.get().to_string().len() as f64).min(106.0),
            &deps,
        ));
        self.history = motion::History::new(self.count.get());
        self.publish_faces();
        let bounds = ctx.bounds_self.clone();
        let deps = [bounds.untyped()];
        self.stage_scale.replace_with(LocalProperty::computed(
            move || Self::scale_to_fit(bounds.get()),
            &deps,
        ));
        // Start on the invitation opposite 1, so the first click is a real roll too.
        self.motion = if self.count.get() == 0 {
            motion::Roll::invitation(0., 0.)
        } else {
            motion::Roll::at_face(0)
        };
        self.pose.set(CubePose::new(self.motion.sample(0.)));
        self.tick(ctx);
    }

    pub fn roll(&mut self, ctx: &NodeContext, event: Event<Submit>) {
        event.stop_propagation();
        let Some(count) = self.count.get().checked_add(1) else {
            return;
        };
        self.count.set(count);
        let mut rng = rand::thread_rng();
        let face = self.history.record(count);
        self.publish_faces();
        self.motion
            .wind(ctx.elapsed_time_millis() as f64, face, rng.gen());
        self.rolling.set(true);
        self.tick(ctx);
    }

    pub fn tick(&mut self, ctx: &NodeContext) {
        let now = ctx.elapsed_time_millis() as f64;
        let phase = if self.reduced_motion.get() {
            0.
        } else {
            std::f64::consts::TAU * now / 4000.
        };
        self.lift.set_if_neq(phase.sin());
        if self.count.get() == 0 {
            // Start the first roll at the angle the user actually pressed.
            self.motion =
                motion::Roll::invitation(phase, if self.reduced_motion.get() { 0. } else { 1. });
        } else if !self.rolling.get() {
            return;
        }
        self.pose.set_if_neq(CubePose::new(self.motion.sample(now)));
        self.rolling.set_if_neq(!self.motion.finished(now));
    }

    fn publish_faces(&mut self) {
        let count = self.count.get();
        self.tag_attached.set_if_neq(count < 2);
        self.faces.set(self.history.faces(count));
    }
}

impl motion::History {
    pub fn faces(&self, count: u64) -> Vec<CubeFace> {
        // The invitation covers the 2 until that face rolls back into view.
        let tagged = count < 2;
        [
            CuboidSide::Front,
            CuboidSide::Back,
            CuboidSide::Right,
            CuboidSide::Left,
            CuboidSide::Top,
            CuboidSide::Bottom,
        ]
        .into_iter()
        .zip(self.numbers)
        .map(|(side, number)| CubeFace {
            label: if count == 0 || (tagged && matches!(side, CuboidSide::Back)) {
                String::new()
            } else {
                number.map(|n| n.to_string()).unwrap_or_default()
            },
            side,
        })
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_invitation_covers_the_second_number_until_its_turn() {
        let mut cube = IncrementCube::default();
        cube.history = motion::History::new(0);
        cube.publish_faces();
        assert!(cube.tag_attached.get());
        assert!(cube.faces.get().iter().all(|face| face.label.is_empty()));

        cube.count.set(1);
        cube.publish_faces();
        assert!(cube.tag_attached.get());
        assert_eq!(cube.faces.get()[0].label, "1");
        assert!(cube.faces.get()[1].label.is_empty());

        cube.count.set(2);
        cube.publish_faces();
        assert!(!cube.tag_attached.get());
        assert_eq!(cube.faces.get()[1].label, "2");
    }
}

/// Complete authored source for the website's source viewer.
pub fn sources() -> Vec<ExampleSource> {
    [
        ("lib.pax", "pax", include_str!("lib.pax")),
        ("lib.rs", "rust", include_str!("lib.rs")),
        ("room.pax", "pax", include_str!("room.pax")),
        (
            "invitation_tag.pax",
            "pax",
            include_str!("invitation_tag.pax"),
        ),
        ("motion.rs", "rust", include_str!("motion.rs")),
        ("input.pax", "pax", include_str!("input.pax")),
        ("input.rs", "rust", include_str!("input.rs")),
        ("example.pax", "pax", include_str!("example.pax")),
        ("Cargo.toml", "toml", include_str!("../Cargo.toml")),
    ]
    .into_iter()
    .map(|(label, language, code)| ExampleSource {
        label: label.into(),
        language: language.into(),
        code: code.into(),
    })
    .collect()
}
