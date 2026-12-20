use pax_kit::*;
use rand::Rng;
extern crate self as increment_cube;
mod input;
mod motion;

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
    pub outline: Vec<PathElement>,
    pub width: f64,
    pub height: f64,
    pub depth: f64,
    pub reveal: f64,
    pub x: f64,
    pub y: f64,
    pub hover: f64,
    pub contact: f64,
    pub shadow: f64,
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
    /// Remaining fraction of a host-driven entrance. Zero shows the interactive demo.
    pub entrance: Property<f64>,
    /// Start the entrance at the ceiling rather than the left wall.
    pub from_top: Property<bool>,
    pub pose: Property<CubePose>,
    pub count_font_size: Property<f64>,
    pub faces: Property<Vec<CubeFace>>,
    pub tag_attached: Property<bool>,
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
    /// Width of the folded starting pose in host pixels.
    pub fn folded_width(width: f64) -> f64 {
        (width * 0.09).clamp(28., 68.)
    }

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
        self.motion = if self.count.get() == 0 {
            motion::Roll::invitation(0., 0.)
        } else {
            motion::Roll::at_face(0)
        };
        self.rotate(self.motion.sample(0.0));

        // The host's playhead is computed in this graph. Reading its published
        // snapshot here would leave the cube one frame behind the host.
        let remaining = self.entrance.local();
        let from_top = self.from_top.local();
        let x = self.rotation_x.local();
        let y = self.rotation_y.local();
        let z = self.rotation_z.local();
        let bounds = ctx.bounds_self.clone();
        let scale = self.stage_scale.local();
        let deps = [
            remaining.untyped(),
            from_top.untyped(),
            x.untyped(),
            y.untyped(),
            z.untyped(),
            bounds.untyped(),
            scale.untyped(),
        ];
        self.pose.replace_with(LocalProperty::computed_with_cutoff(
            move || {
                CubePose::sample(
                    1.0 - remaining.get(),
                    [x.get(), y.get(), z.get()],
                    bounds.get(),
                    scale.get(),
                    from_top.get(),
                )
            },
            &deps,
            PartialEq::eq,
        ));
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
        if self.visible.get() {
            let hover = if self.reduced_motion.get() {
                0.
            } else {
                self.pose.get().hover
            };
            let phase = if hover > 0. {
                std::f64::consts::TAU * now / 4000.
            } else {
                0.
            };
            self.lift.set_if_neq(phase.sin());
            if self.count.get() == 0 {
                // Keep the first roll's starting pose in step with the visible tag.
                self.motion = motion::Roll::invitation(phase, hover);
                self.rotate(self.motion.sample(now));
            }
        }
        if self.rolling.get() {
            self.rotate(self.motion.sample(now));
            self.rolling.set(!self.motion.finished(now));
        }
    }

    fn rotate(&mut self, angles: [f64; 3]) {
        self.rotation_x.set_if_neq(angles[0].rem_euclid(360.0));
        self.rotation_y.set_if_neq(angles[1].rem_euclid(360.0));
        self.rotation_z.set_if_neq(angles[2].rem_euclid(360.0));
    }

    fn publish_faces(&mut self) {
        // The invitation covers the 2 until that face rolls back into view.
        let count = self.count.get();
        let tagged = count < 2;
        self.tag_attached.set_if_neq(tagged);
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
                label: if count == 0 || (tagged && matches!(side, CuboidSide::Back)) {
                    String::new()
                } else {
                    number.map(|n| n.to_string()).unwrap_or_default()
                },
                side,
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
        if self.entrance.get() <= 0.0 && self.poke.begin(id, x, y) {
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
