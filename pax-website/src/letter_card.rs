use crate::SiteTheme;
use pax_kit::math::Point2;
use pax_kit::*;

#[derive(Default)]
pub(crate) struct ReadingPointer(pub Option<(f64, f64)>);
impl Store for ReadingPointer {}

#[pax]
#[has_helpers]
#[file("letter_card.pax")]
pub struct LetterCard {
    pub light_mode: Property<bool>,
    pub ink: Property<f64>,
    pub compact: Property<bool>,
    pub content_height: Property<f64>,
    pub _height_bound: Property<bool>,
    pub follow_pointer: Property<bool>,
    pub pitch: Property<f64>,
    pub yaw: Property<f64>,
    pub clearance: Property<f64>,
    #[pax(rust)]
    last_frame: u64,
    #[pax(rust)]
    reduced: Option<LocalProperty<bool>>,
}

// Measure from the flat reading rectangle, never from a moving edge.
fn aim(dx: f64, dy: f64, width: f64, height: f64) -> (f64, f64) {
    const MAX_AXIS_DEG: f64 = 10.;
    let gap_x = (dx.abs() - width * 0.5).max(0.);
    let gap_y = (dy.abs() - height * 0.5).max(0.);
    let t = (gap_x.hypot(gap_y) / 135.).min(1.);
    if t == 0. || !dx.is_finite() || !dy.is_finite() {
        return (0., 0.);
    }
    // Scale both axes together to preserve the aim. A diagonal can reach
    // the full angle on both axes instead of sharing one angular budget.
    let limit = MAX_AXIS_DEG * t * t * (3. - 2. * t);
    let longest = dx.abs().max(dy.abs());
    (-dy / longest * limit, dx / longest * limit)
}

fn approach(current: f64, target: f64, fraction: f64) -> f64 {
    if (target - current).abs() < 0.01 {
        target
    } else {
        current + fraction * (target - current)
    }
}

#[helpers]
impl LetterCard {
    pub fn vellum(light_mode: bool) -> Material {
        // Frost catches the point light even on black. Keep alpha in the
        // paint so the illuminated letterforms still show through the sheet.
        Material::custom(MaterialParams {
            ambient: Property::new(1.),
            diffuse: Property::new(0.02),
            specular: Property::new(if light_mode { 0.14 } else { 0. }),
            roughness: Property::new(0.92),
            frosted: Property::new(0.22),
            ..Default::default()
        })
    }

    // Keep the pen strokes legible outside the light's radius. Leave a
    // little more room for the highlight on silver than on white stock.
    pub fn foil(light_mode: bool) -> Material {
        Material::custom(MaterialParams {
            ambient: Property::new(0.94),
            diffuse: Property::new(0.16),
            specular: Property::new(if light_mode { 0.36 } else { 0.58 }),
            roughness: Property::new(0.38),
            ..Default::default()
        })
    }
}

impl LetterCard {
    pub fn mount(&mut self, ctx: &NodeContext) {
        crate::section_layout::bind_compact(ctx, &self.compact, 440.);
        self.reduced = ctx
            .with_store(|motion: &mut crate::site_theme::ReducedMotion| motion.0.clone())
            .ok();
    }

    pub fn update(&mut self, ctx: &NodeContext) {
        if !self._height_bound.get() {
            self._height_bound
                .set(crate::section_layout::bind_height_with_padding(
                    ctx,
                    "letter_copy",
                    &self.content_height,
                    &Property::new(0.),
                ));
        }

        if self.reduced.as_ref().is_some_and(|motion| motion.get()) {
            self.pitch.set_if_neq(0.);
            self.yaw.set_if_neq(0.);
            self.clearance.set_if_neq(0.);
            return;
        }
        let follow = self.follow_pointer.get();
        if !follow && self.pitch.get() == 0. && self.yaw.get() == 0. {
            self.last_frame = 0;
            return;
        }
        let (pitch, yaw) = match ctx.with_store(|pointer: &mut ReadingPointer| pointer.0) {
            Ok(Some((x, y))) if follow => {
                let p = ctx.local_point(Point2::new(x, y));
                let (w, h) = ctx.bounds_self.get();
                aim((p.x - 0.5) * w, (p.y - 0.5) * h, w, h)
            }
            _ => (0., 0.),
        };
        let now = ctx.elapsed_time_millis() as u64;
        let dt = now.saturating_sub(self.last_frame).min(32) as f64;
        self.last_frame = now;
        let tau = if pitch == 0. && yaw == 0. { 50. } else { 90. };
        let fraction = 1. - (-dt / tau).exp();
        let pitch = approach(self.pitch.get(), pitch, fraction);
        let yaw = approach(self.yaw.get(), yaw, fraction);
        self.pitch.set_if_neq(pitch);
        self.yaw.set_if_neq(yaw);
        // Keep the far edge in front of the acrostic throughout the turn.
        let (w, h) = ctx.bounds_self.get();
        self.clearance
            .set_if_neq(0.5 * (w * yaw.abs() + h * pitch.abs()).to_radians());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_tracks_only_outside_the_reading_area_and_limits_each_axis() {
        let tilt = |x, y| aim(x, y, 600., 300.);
        assert_eq!(tilt(0., 0.), (0., 0.));
        assert_eq!(tilt(-300., 150.), (0., 0.));
        assert_eq!(tilt(f64::NAN, 420.), (0., 0.));
        assert!(tilt(301., 0.).1 < 0.01);
        assert_eq!(tilt(500., 0.), (0., 10.));
        assert_eq!(tilt(0., -500.), (10., 0.));
        assert_eq!(tilt(-500., 500.), (-10., -10.));
        assert_eq!(tilt(500., -500.), (10., 10.));
        assert_eq!(tilt(-480., 640.), (-10., -7.5));
    }
}
