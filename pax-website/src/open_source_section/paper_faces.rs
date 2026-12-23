use super::paper;
use pax_kit::*;

#[pax]
#[derive(PartialEq)]
pub struct PaperFace {
    pub outline: Vec<PathElement>,
    pub fill: Color,
    pub edge: Color,
}

impl PaperFace {
    pub(super) fn new(outline: Vec<PathElement>, fill: Color) -> Self {
        let [r, g, b, a] = fill.to_rgba_0_1();
        let edge = Color::from_rgba_0_1([r * 0.955, g * 0.955, b * 0.955, a]);
        Self {
            outline,
            fill,
            edge,
        }
    }
}

#[pax]
#[derive(PartialEq)]
pub struct Pellet {
    pub x: f64,
    pub y: f64,
    pub ripple: f64,
    pub size: f64,
}

#[pax]
#[derive(PartialEq)]
pub struct Stationery {
    pub swimming: bool,
    pub food: Vec<Pellet>,
    pub front: Vec<PaperFace>,
    pub back: Vec<PaperFace>,
    pub opening: Vec<PathElement>,
    pub seal_y: f64,
    pub seal_pitch: f64,
    pub card_y: f64,
    pub ink: f64,
    pub shadow_x: f64,
    pub shadow_y: f64,
    pub shadow_size: f64,
    pub shadow_opacity: f64,
}

#[pax]
#[file("paper_faces.pax")]
pub struct PaperFaces {
    pub faces: Property<Vec<PaperFace>>,
}

pub(super) fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

pub(super) fn outline(points: impl IntoIterator<Item = (f64, f64)>) -> Vec<PathElement> {
    let mut path = Vec::new();
    for (x, y) in points {
        if !path.is_empty() {
            path.push(PathElement::Line);
        }
        path.push(PathElement::Point(
            Size::Pixels(x.into()),
            Size::Pixels(y.into()),
        ));
    }
    path.push(PathElement::Close);
    path
}

// Native copy and ink must clear the same pocket. Trace the upper edges of
// the two gussets and bottom flap, then clip against the turning lid.
pub(super) fn opening(
    p: f64,
    w: f64,
    h: f64,
    panel: f64,
    pocket: f64,
    envelope_y: f64,
) -> Vec<PathElement> {
    if p >= paper::RELEASE {
        return outline([(0., 0.), (w, 0.), (w, h), (0., h)]);
    }
    if p <= 0.01 {
        return outline([(0., 0.), (1., 0.), (1., 1.), (0., 1.)]);
    }
    let half = panel / 2.;
    let mid = w / 2.;
    let top = envelope_y - pocket / 2.;
    let seam = (panel - pocket).max(0.) / 2.;
    let lid = -paper::lid_angle(p).cos();
    let upper = |x: f64| {
        if lid > 0. {
            top + lid * (half - x.abs())
        } else {
            0.
        }
    };
    let tip = top + pocket - half;
    let cross = (half - pocket / (1. + lid.max(0.))).max(0.);
    outline([
        (mid - half, upper(half)),
        (mid, upper(0.)),
        (mid + half, upper(half)),
        (mid + half, top),
        (mid + seam, tip + seam),
        (mid + cross, tip + cross),
        (mid, tip.max(upper(0.))),
        (mid - cross, tip + cross),
        (mid - seam, tip + seam),
        (mid - half, top),
    ])
}
