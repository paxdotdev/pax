use pax_kit::*;
use rand::Rng;
extern crate self as increment_cube;
mod input;
mod motion;

pax_kit::runnable! { root: crate::Example }

#[pax]
#[file("lib.pax")]
pub struct Example {}

#[pax]
#[file("invitation_tag.pax")]
pub struct InvitationTag {}

#[pax]
#[file("room.pax")]
pub struct Room {
    pub side: Property<f64>,
}

impl Room {
    pub fn mount(&mut self, ctx: &NodeContext) {
        let bounds = ctx.bounds_self.clone();
        let deps = [bounds.untyped()];
        self.side.replace_with(LocalProperty::computed(
            move || {
                let (width, height) = bounds.get();
                // At an 8° viewing angle, the floor must extend far enough
                // in depth to cover the bottom corners of the viewport.
                3.0 * width.max(height)
            },
            &deps,
        ));
    }
}

#[pax]
pub struct CubeFace {
    pub side: CuboidSide,
    pub label: String,
    pub opacity: f64,
}

/// A floating counter with a click-driven roll.
#[pax]
#[file("increment.pax")]
pub struct IncrementCube {
    pub count: Property<u64>,
    pub count_font_size: Property<f64>,
    pub faces: Property<Vec<CubeFace>>,
    pub rolling: Property<bool>,
    pub stage_scale: Property<f64>,
    pub pulse: Property<f64>,
    pub lift: Property<f64>,
    pub visible: Property<bool>,
    pub reduced_motion: Property<bool>,
    pub rotation_x: Property<f64>,
    pub rotation_y: Property<f64>,
    pub rotation_z: Property<f64>,
    #[pax(rust)]
    pub motion: motion::Roll,
    #[pax(rust)]
    pub history: motion::History,
    #[pax(rust)]
    pub poke: input::Poke,
}

impl IncrementCube {
    pub fn mount(&mut self, ctx: &NodeContext) {
        let count = self.count.clone();
        let deps = [count.untyped()];
        self.count_font_size.replace_with(LocalProperty::computed(
            move || (270.0 / count.get().to_string().len() as f64).min(106.0),
            &deps,
        ));
        self.pulse.set(1.0);
        self.history = motion::History::new(self.count.get());
        self.publish_faces();
        let bounds = ctx.bounds_self.clone();
        let deps = [bounds.untyped()];
        self.stage_scale.replace_with(LocalProperty::computed(
            move || {
                let (width, height) = bounds.get();
                (width / 400.0).min(height / 480.0).min(1.25)
            },
            &deps,
        ));
        // Start on the invitation opposite 1, so the first click is a real roll too.
        self.motion = motion::Roll::at_face(if self.count.get() == 0 { 1 } else { 0 });
        self.pose(self.motion.sample(0.0));
    }

    fn roll(&mut self, ctx: &NodeContext) {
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

    pub fn visibility(&mut self, _: &NodeContext, event: Event<ViewportProximityChange>) {
        self.visible.set_if_neq(event.current.is_in_viewport());
    }

    pub fn tick(&mut self, ctx: &NodeContext) {
        let now = ctx.elapsed_time_millis() as f64;
        if self.visible.get() && !self.reduced_motion.get() {
            // One four-second wave drives both the cube and its shadow.
            self.lift.set((std::f64::consts::TAU * now / 4000.0).sin());
        }
        if self.rolling.get() {
            self.pose(self.motion.sample(now));
            self.rolling.set(!self.motion.finished(now));
        }
    }

    fn pose(&mut self, angles: [f64; 3]) {
        self.rotation_x.set_if_neq(angles[0].rem_euclid(360.0));
        self.rotation_y.set_if_neq(angles[1].rem_euclid(360.0));
        self.rotation_z.set_if_neq(angles[2].rem_euclid(360.0));
        let facing = motion::facing(angles);
        // The cube is opaque. Hide the entire rear face without unmounting captured input.
        self.faces.update(|faces| {
            for (face, z) in faces.iter_mut().zip(facing) {
                face.opacity = if z > f64::EPSILON { 1.0 } else { 0.0 };
            }
        });
    }

    fn publish_faces(&mut self) {
        self.faces.set(
            [
                CuboidSide::Front,
                CuboidSide::Back,
                CuboidSide::Right,
                CuboidSide::Left,
                CuboidSide::Top,
                CuboidSide::Bottom,
            ]
            .into_iter()
            .zip(self.history.numbers)
            .map(|(side, number)| CubeFace {
                side,
                label: number.map(|n| n.to_string()).unwrap_or_default(),
                opacity: 1.0,
            })
            .collect(),
        );
    }

    pub fn hover(&mut self, ctx: &NodeContext, _: Event<MouseOver>) {
        ctx.set_cursor(cursor::CursorStyle::Pointer);
    }

    pub fn leave(&mut self, ctx: &NodeContext, _: Event<MouseOut>) {
        ctx.set_cursor(cursor::CursorStyle::Auto);
    }

    pub fn down(&mut self, _: &NodeContext, event: Event<MouseDown>) {
        if matches!(event.mouse.button, MouseButton::Left) {
            self.press(None, event.mouse.x, event.mouse.y);
        }
    }

    pub fn up(&mut self, ctx: &NodeContext, event: Event<MouseUp>) {
        if matches!(event.mouse.button, MouseButton::Left) {
            self.end_press(ctx, None, event.mouse.x, event.mouse.y);
        }
    }

    pub fn mouse_move(&mut self, _: &NodeContext, event: Event<MouseMove>) {
        if self.poke.moved(None, event.mouse.x, event.mouse.y) {
            self.relax();
        }
    }
    pub fn mouse_cancel(&mut self, _: &NodeContext, event: Event<MouseCancel>) {
        if event.mouse.button == MouseButton::Left && self.poke.cancel(None) {
            self.relax();
        }
    }
    pub fn touch_start(&mut self, _: &NodeContext, event: Event<TouchStart>) {
        if let Some(touch) = event.touches.first() {
            self.press(Some(touch.identifier), touch.x, touch.y);
        }
    }
    pub fn touch_move(&mut self, _: &NodeContext, event: Event<TouchMove>) {
        for touch in &event.touches {
            if self.poke.moved(Some(touch.identifier), touch.x, touch.y) {
                self.relax();
            }
        }
    }
    pub fn touch_end(&mut self, ctx: &NodeContext, event: Event<TouchEnd>) {
        for touch in &event.touches {
            if self.end_press(ctx, Some(touch.identifier), touch.x, touch.y) {
                // A handled tap must not generate a second, compatibility mouse poke.
                event.prevent_default();
            }
        }
    }
    pub fn touch_cancel(&mut self, _: &NodeContext, event: Event<TouchCancel>) {
        for touch in &event.touches {
            if self.poke.cancel(Some(touch.identifier)) {
                self.relax();
            }
        }
    }

    fn press(&mut self, id: Option<i64>, x: f64, y: f64) {
        if self.poke.begin(id, x, y) {
            self.compress();
        }
    }

    fn end_press(&mut self, ctx: &NodeContext, id: Option<i64>, x: f64, y: f64) -> bool {
        if !self.poke.owns(id) {
            return false;
        }
        let activated = self.poke.end(id, x, y);
        if activated {
            self.release();
            self.roll(ctx);
        } else {
            self.relax();
        }
        activated
    }

    fn compress(&mut self) {
        self.pulse.local().ease_to(
            0.88,
            Duration::Milliseconds(90.into()),
            EasingCurve::OutQuad,
        );
    }

    fn release(&mut self) {
        self.pulse.local().ease_to(
            1.10,
            Duration::Milliseconds(130.into()),
            EasingCurve::OutQuad,
        );
        self.pulse.local().ease_to_later(
            1.0,
            Duration::Milliseconds(230.into()),
            EasingCurve::InOutQuad,
        );
    }

    fn relax(&mut self) {
        self.pulse.local().ease_to(
            1.0,
            Duration::Milliseconds(160.into()),
            EasingCurve::OutQuad,
        );
    }
}

/// Complete authored source for the website's source viewer.
pub fn sources() -> Vec<ExampleSource> {
    [
        ("increment.pax", "pax", include_str!("increment.pax")),
        (
            "invitation_tag.pax",
            "pax",
            include_str!("invitation_tag.pax"),
        ),
        ("lib.rs", "rust", include_str!("lib.rs")),
        ("motion.rs", "rust", include_str!("motion.rs")),
        ("room.pax", "pax", include_str!("room.pax")),
        ("input.rs", "rust", include_str!("input.rs")),
        ("lib.pax", "pax", include_str!("lib.pax")),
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
