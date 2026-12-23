use crate::device_carousel::DevicePose;
use circuit_board::circuit_logo::CircuitLogo;
use pax_kit::*;

#[pax]
#[has_helpers]
#[file("showcase_device.pax")]
pub struct ShowcaseDevice {
    pub pose: Property<DevicePose>,
    pub model: Property<String>,
    pub inset: Property<f64>,
    pub radius: Property<f64>,
    pub depth: Property<f64>,
    pub route: Property<String>,
    pub deck: Property<String>,
    pub video: Property<String>,
    pub poster: Property<String>,
    pub contain: Property<bool>,
    pub matte: Property<Color>,
    pub animate: Property<bool>,
    pub playing: Property<bool>,
}

#[helpers]
impl ShowcaseDevice {
    // Use one closed contour so the extrusion produces continuous beveled
    // sidewalls. Keep the radius in local pixels on all four corners.
    pub fn outline(radius: f64) -> Vec<PathElement> {
        use PathElement::{Close, Cubic, Line, Point};
        let near = |n: f64| Size::Pixels(n.into());
        let far = |n: f64| Size::Combined((-n).into(), 100.into());
        let (a, b, r, s) = (near(0.), far(0.), near(radius), far(radius));
        let (u, v) = (near(radius * 0.447715), far(radius * 0.447715));
        vec![
            Point(r, a),
            Line,
            Point(s, a),
            Cubic(v, a, b, u),
            Point(b, r),
            Line,
            Point(b, s),
            Cubic(b, v, v, b),
            Point(s, b),
            Line,
            Point(r, b),
            Cubic(u, b, a, v),
            Point(a, s),
            Line,
            Point(a, r),
            Cubic(a, u, u, a),
            Point(r, a),
            Close,
        ]
    }
}
