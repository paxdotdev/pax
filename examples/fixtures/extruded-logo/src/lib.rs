use pax_kit::math::{Generic, Transform3};
use pax_kit::*;
pax_kit::runnable! { root: crate::LogoStudy }

// Logical dimensions of the monochrome Pax artwork and its centered relief.
const WIDTH: f64 = 892.72;
const HEIGHT: f64 = 445.39;
const DEPTH: f64 = 58.0;
const SIDE_BY_SIDE: f64 = 740.0;

fn opening_offset(x: f64, y: f64, z: f64) -> [f64; 4] {
    type RotationMatrix = Transform3<Generic>;
    let rotation = RotationMatrix::rotate_z(z.to_radians())
        * RotationMatrix::rotate_y(y.to_radians())
        * RotationMatrix::rotate_x(x.to_radians());
    // The X opening is at (72.8%, 38%) on the face. The button stays level
    // on its own plane as its center follows the projected opening.
    rotation.transform_homogeneous([0.228, -0.12 * HEIGHT / WIDTH, 0.0, 1.0])
}

#[pax]
#[file("lib.pax")]
#[has_helpers]
pub struct LogoStudy {
    pub angle_x: Property<f64>,
    pub angle_y: Property<f64>,
    pub angle_z: Property<f64>,
    pub end_scale: Property<f64>,
    pub logo_clicks: Property<u32>,
    pub button_clicks: Property<u32>,
}

impl LogoStudy {
    pub fn mount(&mut self, _: &NodeContext) {
        self.end_scale.set(1.0);
        self.set_angles(348.0, 336.0, 0.0);
    }

    fn set_angles(&mut self, x: f64, y: f64, z: f64) {
        self.angle_x.set(x);
        self.angle_y.set(y);
        self.angle_z.set(z);
    }

    pub fn turn(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        if Self::face_on(self.angle_x.get(), self.angle_y.get(), self.angle_z.get()) {
            self.set_angles(348.0, 336.0, 0.0);
        } else {
            self.set_angles(0.0, 0.0, 0.0);
        }
    }

    pub fn pick_logo(&mut self, _: &NodeContext, _: Event<Click>) {
        self.logo_clicks.set(self.logo_clicks.get() + 1);
    }

    pub fn pick_button(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.button_clicks.set(self.button_clicks.get() + 1);
    }
}

#[helpers]
impl LogoStudy {
    pub fn degrees(angle: f64) -> String {
        format!("{angle:.0}°")
    }

    pub fn scale_label(scale: f64) -> String {
        format!("{scale:.2}×")
    }

    pub fn opening_x(x: f64, y: f64, z: f64) -> f64 {
        50.0 + 100.0 * opening_offset(x, y, z)[0]
    }

    pub fn opening_y(x: f64, y: f64, z: f64) -> f64 {
        50.0 + 100.0 * opening_offset(x, y, z)[1] * WIDTH / HEIGHT
    }

    pub fn face_on(x: f64, y: f64, z: f64) -> bool {
        [x, y, z].iter().all(|angle| angle % 360.0 == 0.0)
    }

    pub fn wide(w: f64) -> bool {
        w >= SIDE_BY_SIDE
    }

    pub fn page_height(w: f64, h: f64) -> f64 {
        h.max(if Self::wide(w) { 448.0 } else { 620.0 })
    }

    pub fn stage_width(w: f64) -> f64 {
        w * if Self::wide(w) { 0.635 } else { 0.92 }
    }

    pub fn stage_height(w: f64, h: f64) -> f64 {
        Self::page_height(w, h) - if Self::wide(w) { 112.0 } else { 417.0 }
    }

    pub fn controls_y(w: f64, h: f64) -> f64 {
        let stage = Self::stage_height(w, h);
        if Self::wide(w) {
            76.0 + (stage - 332.0) / 2.0
        } else {
            92.0 + stage
        }
    }

    pub fn framing_radius(w: f64, h: f64) -> f64 {
        0.475 * Self::stage_width(w).min(Self::stage_height(w, h))
    }

    pub fn logo_width(w: f64, h: f64) -> f64 {
        let diagonal = WIDTH.hypot(HEIGHT).hypot(DEPTH);
        2.0 * Self::framing_radius(w, h) * WIDTH / diagonal
    }

    pub fn logo_height(w: f64, h: f64) -> f64 {
        Self::logo_width(w, h) * HEIGHT / WIDTH
    }

    pub fn half_depth(w: f64, h: f64) -> f64 {
        Self::logo_width(w, h) * DEPTH / (2.0 * WIDTH)
    }

    pub fn logo_z(w: f64, h: f64) -> f64 {
        // The centered box stays inside this sphere under every rotation.
        Self::framing_radius(w, h) + 12.0
    }
}
