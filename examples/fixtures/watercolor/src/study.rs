use pax_kit::*;

#[pax]
#[file("study.pax")]
pub struct Study {
    pub progress: Property<f64>,
    pub light: Property<bool>,
    pub stage: Property<usize>,
    pub playing: Property<bool>,
    pub last_ms: Property<f64>,
    pub cues: Property<Vec<f64>>,
    #[pax(rust)]
    pub dragging: bool,
    #[pax(rust)]
    pub finger: Option<i64>,
}

impl Study {
    pub fn mount(&mut self, _: &NodeContext) {
        self.stage.set(2);
        self.cues.set(crate::lettering::PEN_STARTS.to_vec());
        self.playing.set(true);
    }

    pub fn start(&mut self, ctx: &NodeContext) {
        self.last_ms.set(ctx.elapsed_time_millis() as f64);
    }

    fn duration_ms(&self) -> f64 {
        if self.stage.get() == 0 {
            4500.
        } else {
            8000.
        }
    }

    pub fn advance(&mut self, ctx: &NodeContext) {
        if !self.playing.get() {
            return;
        }
        let now = ctx.elapsed_time_millis() as f64;
        let delta = (now - self.last_ms.get()).clamp(0., 100.);
        self.last_ms.set(now);
        let progress = (self.progress.get() + delta / self.duration_ms()).min(1.);
        self.progress.set(progress);
        if progress >= 1. {
            self.playing.set(false);
        }
    }

    pub fn playback(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        if self.progress.get() >= 1. {
            self.progress.set(0.);
        }
        self.playing.set(!self.playing.get());
    }

    fn seek(&mut self, t: f64) {
        self.playing.set(false);
        self.progress.set(t.clamp(0., 1.));
    }

    fn point(&mut self, ctx: &NodeContext, x: f64, y: f64) {
        self.seek(ctx.local_point(pax_kit::math::Point2::new(x, y)).x);
    }

    pub fn press(&mut self, ctx: &NodeContext, event: Event<MouseDown>) {
        if event.mouse.button == MouseButton::Left {
            self.dragging = true;
            self.point(ctx, event.mouse.x, event.mouse.y);
        }
    }

    pub fn drag(&mut self, ctx: &NodeContext, event: Event<MouseMove>) {
        if self.dragging {
            self.point(ctx, event.mouse.x, event.mouse.y);
        }
    }

    pub fn release(&mut self, ctx: &NodeContext, event: Event<MouseUp>) {
        if self.dragging && event.mouse.button == MouseButton::Left {
            self.point(ctx, event.mouse.x, event.mouse.y);
            self.dragging = false;
        }
    }

    pub fn cancel(&mut self, _: &NodeContext, _: Event<MouseCancel>) {
        self.dragging = false;
    }

    pub fn touch(&mut self, ctx: &NodeContext, event: Event<TouchStart>) {
        if self.finger.is_none() {
            if let Some(p) = event.touches.first() {
                self.finger = Some(p.identifier);
                self.point(ctx, p.x, p.y);
            }
        }
    }

    pub fn slide(&mut self, ctx: &NodeContext, event: Event<TouchMove>) {
        if let Some(p) = event
            .touches
            .iter()
            .find(|p| Some(p.identifier) == self.finger)
        {
            self.point(ctx, p.x, p.y);
            event.prevent_default();
        }
    }

    pub fn lift(&mut self, ctx: &NodeContext, event: Event<TouchEnd>) {
        if let Some(p) = event
            .touches
            .iter()
            .find(|p| Some(p.identifier) == self.finger)
        {
            self.point(ctx, p.x, p.y);
            self.finger = None;
            event.prevent_default();
        }
    }

    pub fn interrupt(&mut self, _: &NodeContext, _: Event<TouchCancel>) {
        self.finger = None;
    }

    pub fn step(&mut self, _: &NodeContext, event: Event<KeyDown>) {
        let step = 1000. / (30. * self.duration_ms());
        match event.keyboard.key.as_str() {
            "Home" => self.seek(0.),
            "End" => self.seek(1.),
            "ArrowLeft" => self.seek(self.progress.get() - step),
            "ArrowRight" => self.seek(self.progress.get() + step),
            _ => return,
        }
        event.prevent_default();
    }

    pub fn theme(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.light.set(!self.light.get());
    }

    fn select(&mut self, stage: usize) {
        self.stage.set(stage);
        self.progress.set(0.);
        self.playing.set(true);
    }

    pub fn bloom(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.select(0);
    }

    pub fn blend(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.select(1);
    }

    pub fn lettering(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.select(2);
    }
}
