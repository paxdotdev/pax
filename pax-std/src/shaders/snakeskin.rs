#[allow(unused_imports)] // Referenced by the template.
use super::scale_surface::ScaleSurface;
#[allow(unused_imports)]
use crate::{Group, Rectangle};
use pax_engine::*;
use pax_runtime::api::*;

/// Motion state sampled together by the scales and their lighting normals.
#[doc(hidden)]
#[pax]
#[engine_import_path("pax_engine")]
pub struct SkinPose {
    pub travel: f64,
    pub wave_turns: f64,
}

/// An orthographic snakeskin panel. Compose a scoped strip or point light to reveal the scales.
#[pax]
#[engine_import_path("pax_engine")]
#[custom(Default)]
#[file("shaders/skin.pax")]
pub struct Snakeskin {
    /// Body tint and CPU fallback paint. The default is opaque near-black.
    pub base_color: Property<Color>,
    /// Distance between successive rows along the body, in local logical pixels (20–120).
    pub scale_pitch: Property<f64>,
    /// How far scale tips cover the next row (0–2, default 0.2). Zero gives edge-to-edge rows.
    pub scale_overlap: Property<f64>,
    /// Travel multiplier (0–16). At 1× a scale pitch passes in four seconds.
    /// Zero holds the current pose while the skin continues to respond to light.
    pub speed: Property<f64>,
    /// Bend amplitude in multiples of the reference wave (0–2). Zero allows straight travel.
    pub wave_amplitude: Property<f64>,
    /// Bend frequency in multiples of the reference wave (0.25–3). Doubles the number of
    /// bends per length and their passage rate at 2× while retaining travel speed.
    pub wave_frequency: Property<f64>,
    /// Highlight width, from polished (0) to satin (1).
    pub roughness: Property<f64>,
    /// Shade at full backing resolution. The default uses half resolution per axis.
    pub full_resolution: Property<bool>,
    /// Draw uniform paint through the same pass and lighting dependencies for timing comparisons.
    pub identity: Property<bool>,
    pub visible: Property<bool>,
    #[doc(hidden)]
    pub pose: Property<SkinPose>,
    #[pax(rust)]
    last_ms: f64,
}
impl Default for Snakeskin {
    fn default() -> Self {
        Self {
            base_color: Property::new(Color::from_hex("101012")),
            scale_pitch: Property::new(43.),
            scale_overlap: Property::new(0.2),
            speed: Property::new(3.125),
            wave_amplitude: Property::new(0.2),
            wave_frequency: Property::new(1.15),
            roughness: Property::new(0.),
            full_resolution: Property::new(false),
            identity: Property::new(false),
            visible: Property::new(false),
            pose: Property::default(),
            last_ms: 0.,
        }
    }
}
impl Snakeskin {
    pub fn visibility(&mut self, _: &NodeContext, event: Event<ViewportProximityChange>) {
        self.visible.set_if_neq(event.current.is_in_viewport());
    }
    pub fn reset_clock(&mut self, ctx: &NodeContext) {
        self.last_ms = ctx.elapsed_time_millis() as f64;
    }
    pub fn advance(&mut self, ctx: &NodeContext) {
        let now = ctx.elapsed_time_millis() as f64;
        let dt = now - self.last_ms;
        if !(0.0..100.).contains(&dt) {
            self.last_ms = now;
            return;
        }
        if (now * 0.06).floor() == (self.last_ms * 0.06).floor() {
            return;
        }
        self.last_ms = now;
        let step = dt * self.speed.get().clamp(0., 16.) / 4000.;
        let pose = self.pose.get();
        // Integrate the wave separately so editing frequency never rephases the
        // elapsed travel. The seed lattice repeats every 256 rows.
        self.pose.set(SkinPose {
            travel: (pose.travel + step).rem_euclid(256.),
            wave_turns: (pose.wave_turns + step * self.wave_frequency.get().clamp(0.25, 3.) / 8.)
                .rem_euclid(1.),
        });
    }
}
