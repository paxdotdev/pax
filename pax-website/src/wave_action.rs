use crate::SiteTheme;
use pax_kit::*;

/// A link or native button with a solid white or theme-tinted glass face.
/// The native button's click bubbles to the caller.
#[pax]
#[file("wave_action.pax")]
pub struct WaveAction {
    pub url: Property<String>,
    pub button_label: Property<String>,
    pub button_style: Property<TextStyle>,
    pub light_mode: Property<bool>,
    pub glass_face: Property<bool>,
    // While drawing a new button there is no interactive target yet.
    pub face_only: Property<bool>,
    pub face_inset: Property<f64>,
    pub face_radius: Property<f64>,
    pub face_strokes: Property<Vec<Stroke>>,
    pub fallback_fill: Property<Option<Fill>>,
    pub strength: Property<f64>,
    pub touching: Property<bool>,
}

impl WaveAction {
    fn respond(&mut self, _ctx: &NodeContext, active: bool) {
        let target = if active { 1.0 } else { 0.0 };
        #[cfg(feature = "app")]
        if !_ctx
            .with_store(|s: &mut crate::site_theme::ReducedMotion| s.0.get())
            .unwrap_or(false)
        {
            self.strength.local().ease_to(
                target,
                Duration::Milliseconds((if active { 110 } else { 200 }).into()),
                EasingCurve::OutQuad,
            );
            return;
        }
        self.strength.set(target);
    }

    pub fn hover(&mut self, ctx: &NodeContext, _: Event<MouseOver>) {
        if !self.touching.get() {
            self.respond(ctx, true);
        }
    }
    pub fn leave(&mut self, ctx: &NodeContext, _: Event<MouseOut>) {
        if !self.touching.get() {
            self.respond(ctx, false);
        }
    }
    pub fn press(&mut self, ctx: &NodeContext, _: Event<TouchStart>) {
        self.touching.set(true);
        self.respond(ctx, true);
    }
    pub fn release(&mut self, ctx: &NodeContext, _: Event<TouchEnd>) {
        self.touching.set(false);
        self.respond(ctx, false);
    }
    pub fn cancel(&mut self, ctx: &NodeContext, _: Event<TouchCancel>) {
        self.touching.set(false);
        self.respond(ctx, false);
    }
}
