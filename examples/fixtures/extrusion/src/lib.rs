use pax_kit::*;
#[cfg(test)]
mod tests;
pax_kit::runnable! { root: crate::Example }

#[pax]
#[file("lib.pax")]
#[has_helpers]
pub struct Example {
    pub column_view: Property<usize>,
    pub belly: Property<f64>,
    pub depth: Property<f64>,
    pub motion: Property<usize>,
    pub angle: Property<f64>,
    pub square: Property<bool>,
    pub pair: Property<bool>,
    pub cut: Property<bool>,
    pub perspective: Property<bool>,
    pub show_native: Property<bool>,
    pub mesh_choice: Property<usize>,
    pub solid_presses: Property<u64>,
    pub native_presses: Property<u64>,
}

impl Example {
    pub fn turn_column(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.column_view.set((self.column_view.get() + 1) % 3);
    }
    pub fn mount(&mut self, _: &NodeContext) {
        self.belly.set(1.);
        self.depth.set(-120.);
        self.show_native.set(true);
        self.square.set(true);
        self.pair.set(true);
    }

    pub fn tick(&mut self, ctx: &NodeContext) {
        let seconds = ctx.elapsed_millis.get() as f64 / 1000.;
        match self.motion.get() {
            1 => self.belly.set(1.0 + 0.22 * (seconds * 1.4).sin()),
            2 => self.angle.set(24. * seconds.sin()),
            3 => {
                self.square.set_if_neq(ctx.elapsed_frames.get() % 2 == 0);
            }
            _ => {}
        }
    }

    pub fn play(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.motion.set((self.motion.get() + 1) % 4);
        self.square.set(true);
        self.angle.set(0.);
    }
    pub fn switch_mesh(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.mesh_choice.set((self.mesh_choice.get() + 1) % 3);
    }
    pub fn add_section(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.pair.set(!self.pair.get());
    }
    pub fn clip(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.cut.set(!self.cut.get());
    }
    pub fn camera(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.perspective
            .set(!(self.perspective.get() || self.cut.get()));
        self.cut.set(false);
    }
    pub fn controls(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.show_native.set(!self.show_native.get());
    }
    pub fn touch_solid(&mut self, _: &NodeContext, _: Event<Click>) {
        self.solid_presses.set(self.solid_presses.get() + 1);
    }
    pub fn touch_native(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.native_presses.set(self.native_presses.get() + 1);
    }
}

#[helpers]
impl Example {
    pub fn camera_distance(viewport_height: f64) -> f64 {
        // A 60-degree vertical field of view keeps Z=0 at layout size.
        viewport_height * 0.5 / (30_f64.to_radians()).tan()
    }

    pub fn backdrop_z() -> f64 {
        // Keep the backdrop behind the receiver at the end of its -180px travel.
        -200.0
    }

    pub fn backdrop_bleed(viewport_span: f64, viewport_height: f64) -> f64 {
        // The two edge rays spread this much farther apart at the backdrop.
        // Expanding a clipped panel by that span also covers it when scrolled.
        -Self::backdrop_z() * viewport_span / Self::camera_distance(viewport_height).max(1.0)
    }
}
