use crate::Snakeskin;
use pax_kit::*;

#[pax]
#[custom(Default)]
#[file("demo.pax")]
pub struct Example {
    pub base_color: Property<Color>,
    pub scale_pitch: Property<f64>,
    pub scale_overlap: Property<f64>,
    pub speed: Property<f64>,
    pub roughness: Property<f64>,
    pub wave_amplitude: Property<f64>,
    pub wave_frequency: Property<f64>,
    pub full_resolution: Property<bool>,
    pub playing: Property<bool>,
    pub strip_on: Property<bool>,
    pub pointer_on: Property<bool>,
    pub pointer_active: Property<bool>,
    pub lamp_x: Property<f64>,
    pub lamp_y: Property<f64>,
    pub mode: Property<usize>,
}
impl Default for Example {
    fn default() -> Self {
        let skin = Snakeskin::default();
        Self {
            base_color: skin.base_color,
            scale_pitch: skin.scale_pitch,
            scale_overlap: skin.scale_overlap,
            roughness: skin.roughness,
            speed: skin.speed,
            wave_amplitude: skin.wave_amplitude,
            wave_frequency: skin.wave_frequency,
            full_resolution: skin.full_resolution,
            playing: Property::new(true),
            strip_on: Property::new(true),
            pointer_on: Property::new(true),
            pointer_active: Property::new(false),
            lamp_x: Property::default(),
            lamp_y: Property::default(),
            mode: Property::new(0),
        }
    }
}
impl Example {
    pub fn playback(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.playing.set(!self.playing.get());
    }
    pub fn strip(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.strip_on.set(!self.strip_on.get());
    }
    pub fn pointer_toggle(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.pointer_on.set(!self.pointer_on.get());
    }
    pub fn quality(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.full_resolution.set(!self.full_resolution.get());
    }
    pub fn compare(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.mode.set((self.mode.get() + 1) % 3);
    }

    fn place(&mut self, ctx: &NodeContext, x: f64, y: f64) {
        if self.pointer_on.get() {
            let p = ctx.local_point(math::Point2::new(x, y));
            self.lamp_x.set_if_neq(p.x.clamp(0., 1.) * 100.);
            self.lamp_y.set_if_neq(p.y.clamp(0., 1.) * 100.);
            self.pointer_active.set_if_neq(true);
        }
    }
    pub fn mouse(&mut self, ctx: &NodeContext, event: Event<MouseMove>) {
        self.place(ctx, event.mouse.x, event.mouse.y);
    }
    pub fn touch(&mut self, ctx: &NodeContext, event: Event<TouchStart>) {
        if let Some(t) = event.touches.first() {
            self.place(ctx, t.x, t.y);
        }
    }
    pub fn drag(&mut self, ctx: &NodeContext, event: Event<TouchMove>) {
        if let Some(t) = event.touches.first() {
            self.place(ctx, t.x, t.y);
        }
    }
}
