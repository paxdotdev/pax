use pax_kit::*;

#[pax]
#[file("hero_curtain.pax")]
pub struct HeroCurtain {
    pub light_mode: Property<bool>,
    /// Run the idle strip sweep locally when no logo is driving its position.
    pub idle_sweep: Property<bool>,
    pub light_x: Property<f64>,
    pub light_y: Property<f64>,
    pub brightness: Property<f64>,
    pub phase: Property<f64>,
    pub visible: Property<bool>,
    pub last_ms: Property<f64>,
}

impl HeroCurtain {
    pub fn mount(&mut self, _: &NodeContext) {
        self.phase.set(Sateen::INITIAL_PHASE);
    }

    pub fn visibility(&mut self, _: &NodeContext, event: Event<ViewportProximityChange>) {
        self.visible.set_if_neq(event.current.is_in_viewport());
    }

    pub fn reset_clock(&mut self, ctx: &NodeContext) {
        self.last_ms.set(ctx.elapsed_time_millis() as f64);
    }

    pub fn animate(&mut self, ctx: &NodeContext) {
        if self.idle_sweep.get() && crate::site_theme::idle_paused(ctx) {
            self.reset_clock(ctx);
            return;
        }
        Sateen::advance_draft(ctx, &self.last_ms, &self.phase, Sateen::DEFAULT_DRAFT_SPEED);
        if self.idle_sweep.get() {
            let (x, y) = crate::site_logo::idle_light_position(crate::site_theme::idle_millis(ctx));
            self.light_x.set_if_neq(x);
            self.light_y.set_if_neq(y);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_curtain_clock_only_mounts_for_visible_gpu_paint() {
        let paint = include_str!("hero_curtain.pax");
        assert!(paint.contains("if @gpu && self.visible {"));
        assert_eq!(paint.matches("@tick=self.animate").count(), 1);
        assert_eq!(paint.matches("<Sateen ").count(), 1);
        assert!(!paint.contains("<Impressionist"));
        assert!(!paint.contains("<Text"));
        assert!(!paint.contains("slot("));
    }
}
