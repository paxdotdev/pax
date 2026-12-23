use super::paper::{self, beat, Face, Layer, Point};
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
#[file("crane.pax")]
pub struct Crane {
    pub faces: Property<Vec<PaperFace>>,
}

pub(super) fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

fn project(pt: Point, p: f64) -> Point {
    let view = beat(p, 0.83, 0.99);
    let (sx, cx) = (0.40 * view).sin_cos();
    let (sy, cy) = (0.59 * view).sin_cos();
    let x = pt.x * cy + pt.z * sy;
    let z = pt.z * cy - pt.x * sy;
    let y = pt.y * cx - z * sx;
    let (roll, level) = (-0.27 * beat(p, 0.90, 1.)).sin_cos();
    Point::new(
        x * level - y * roll,
        x * roll + y * level,
        pt.y * sx + z * cx,
    )
}

fn paint(face: &Face, light: bool, p: f64) -> Color {
    let [a, b, c] = [face.points[0], face.points[1], face.points[2]];
    let Some(normal) = (b - a).cross(c - a).try_normalize() else {
        return Color::TRANSPARENT;
    };
    let shade = if normal.z < 0. { -1. } else { 1. };
    let lit = shade * (0.5 * normal.z - 0.25 * normal.x - 0.4 * normal.y);
    let tone = match face.layer {
        Layer::Back => -0.36,
        Layer::Flap => 0.30,
        Layer::Pocket if face.side == 0. => 0.12,
        Layer::Pocket => -0.08,
        Layer::Body | Layer::Shell => 0.04,
        Layer::Leg | Layer::Foot => -0.12,
        Layer::Wing | Layer::Claw => 0.30,
    };
    let crease = 1. - beat(p, 0.34, 0.40) + beat(p, 0.425, 0.54);
    let k = (lit + crease * (tone + 0.10 * face.side + 0.07 * face.leaf)).clamp(0., 1.);
    let channel = |dark, ivory| {
        if light {
            mix(ivory, 255., k)
        } else {
            mix(dark, 99., k)
        }
    };
    Color::rgb(
        (channel(19., 174.) as i32).into(),
        (channel(20., 168.) as i32).into(),
        ((channel(24., 150.) - if light { 5. } else { 0. }) as i32).into(),
    )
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

pub(super) fn arrange(
    p: f64,
    (w, h): (f64, f64),
    panel: f64,
    card: f64,
    light: bool,
) -> Stationery {
    let pocket = (panel * 0.56).max(card + 12.);
    let diagonal = panel + pocket;
    let mut faces = paper::pose(p, pocket / diagonal);
    for pt in faces.iter_mut().flat_map(|f| &mut f.points) {
        *pt = project(*pt, p);
    }
    let release = beat(p, 0.11, paper::RELEASE);
    let open = beat(p, paper::RELEASE, paper::SQUARE);
    let collapse = beat(p, 0.425, 0.58);
    let lift = beat(p, 0.58, 0.665);
    let legs = beat(p, 0.725, 0.83);
    let land = beat(p, 0.88, 1.);
    let envelope_y = mix(h * 0.615, h - pocket / 2. - 12., release);
    let card_y = mix(
        mix(h * 0.615, h - pocket - card / 2. - 20., release),
        h * 0.64,
        open,
    );
    let flat = (w * 0.46).min(h * 0.39);
    let mut scale = mix(diagonal / 2., flat, open);
    scale = mix(scale, (w * 0.77).min(h * 0.43), collapse);
    scale = mix(scale, (w * 0.68).min(h * 0.48), legs);
    // Keep the foot on the rounded corner. At phone widths the tail has
    // only the outer gutter to spare, so fit the overhang, not the body.
    let corner = panel * 0.455 - 9.;
    let foot = project(paper::right_foot(), p);
    let tail = faces
        .iter()
        .flat_map(|f| &f.points)
        .map(|pt| pt.x - foot.x)
        .fold(0.001, f64::max);
    let fit = (w / 2. - corner - 7.).max(0.) / tail;
    scale = mix(scale, (panel * 0.5).min(h * 0.30).min(fit), land);
    let center = 0.5 * collapse - 0.2 * lift - 0.2 * legs;
    let x = w / 2. + (corner - foot.x * scale) * land;
    let lowest = faces
        .iter()
        .flat_map(|f| &f.points)
        .map(|pt| pt.y)
        .fold(0., f64::max);
    let y = mix(
        envelope_y,
        h * (0.435 - 0.15 * collapse) - scale * center,
        open,
    );
    let y = mix(y, card_y - card / 2. - scale * lowest + 2., land);
    let mut sheet = Stationery {
        opening: opening(p, w, h, panel, pocket, envelope_y),
        front: Vec::new(),
        back: Vec::new(),
        card_y,
        ink: beat(p, 0.14, 0.335),
        seal_y: envelope_y - pocket / 2. - panel * 0.41 * paper::lid_angle(p).cos(),
        seal_pitch: 180. - paper::lid_angle(p).to_degrees(),
        ..Default::default()
    };
    // Keep authored layer order at contact, even with floating point
    // round-off at a half turn. The first Pax element paints on top.
    let depth = |face: &Face| {
        let mean = face.points.iter().map(|pt| pt.z).sum::<f64>() / face.points.len() as f64;
        (mean * 1e6).round() as i64
    };
    faces.sort_by_key(depth);
    for f in faces.into_iter().rev() {
        let outline = outline(
            f.points
                .iter()
                .map(|pt| (x + pt.x * scale, y + pt.y * scale)),
        );
        let front = match f.layer {
            Layer::Pocket => p < paper::RELEASE,
            Layer::Flap => sheet.seal_pitch < 90.,
            _ => false,
        };
        let pass = if front {
            &mut sheet.front
        } else {
            &mut sheet.back
        };
        pass.push(PaperFace::new(outline, paint(&f, light, p)));
    }
    sheet
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn angled_bird_touches_top_corner_and_keeps_its_tail_in_frame() {
        for (w, h, panel, card) in [
            (1280., 732., 549., 284.),
            (390., 736., 350., 225.),
            (320., 612., 280., 242.),
        ] {
            let sheet = arrange(1., (w, h), panel, card, false);
            let mut right: f64 = 0.;
            let mut bottom = (0., 0.);
            for face in sheet.back {
                for pt in face.outline {
                    if let PathElement::Point(Size::Pixels(x), Size::Pixels(y)) = pt {
                        let (x, y) = (x.to_float(), y.to_float());
                        right = right.max(x);
                        if y > bottom.1 {
                            bottom = (x, y);
                        }
                    }
                }
            }
            assert!(right <= w - 6.);
            assert!((bottom.1 - (sheet.card_y - card * 0.5)).abs() < 3.);
            assert!(
                (bottom.0 - (w / 2. + panel * 0.455 - 9.)).abs() < 1.,
                "foot at {bottom:?}"
            );
        }
    }
}
