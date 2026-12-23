//! Rigid paper in model space. The crane uses a unit half-diagonal, +Y down
//! and +Z toward the reader. Each sample starts from the unfolded sheet.
use pax_kit::math::Point3;
use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2, FRAC_PI_4, PI};

pub(super) type Point = Point3;

pub(super) fn xy(x: f64, y: f64) -> Point {
    Point::new(x, y, 0.)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Layer {
    Back,
    Pocket,
    Flap,
    Body,
    Wing,
    Leg,
    Claw,
    Shell,
    Foot,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Face {
    pub points: Vec<Point>,
    pub layer: Layer,
    // Half of the base, and which side of its stack this leaf belongs to.
    pub side: f64,
    pub leaf: f64,
}

pub(super) fn beat(p: f64, start: f64, end: f64) -> f64 {
    let t = ((p - start) / (end - start)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

// Signed right-hand rotation about an oriented crease. A positive turn
// brings the left half-plane toward the reader.
pub(super) fn turn(point: Point, a: Point, b: Point, radians: f64) -> Point {
    let axis = (b - a).try_normalize().expect("distinct crease endpoints");
    let v = point - a;
    let (sin, cos) = radians.sin_cos();
    a + v * cos + axis.cross(v) * sin + axis * (axis.dot(v) * (1. - cos))
}

pub(super) struct Fold {
    pub(super) a: Point,
    pub(super) b: Point,
    pub(super) moving: Point,
    pub(super) angle: f64,
}

impl Fold {
    // The incoming packet is flat. Split *every* moving layer on the same
    // line before rotating it, including pieces left by earlier folds.
    pub(super) fn apply(&self, faces: &mut Vec<Face>, layers: impl Fn(&Face) -> bool) {
        self.hinge(faces, layers, None);
    }

    // Only the turned layers participate in the next crease of a pleat.
    pub(super) fn apply_packet(
        &self,
        faces: &mut Vec<Face>,
        layers: impl Fn(&Face) -> bool,
        next: impl FnOnce(&mut Vec<Face>),
    ) {
        let mut packet = Vec::new();
        self.hinge(faces, layers, Some(&mut packet));
        if !packet.is_empty() {
            next(&mut packet);
            faces.extend(packet);
        }
    }

    fn hinge(
        &self,
        faces: &mut Vec<Face>,
        layers: impl Fn(&Face) -> bool,
        mut packet: Option<&mut Vec<Face>>,
    ) {
        if self.angle == 0. {
            return;
        }
        let distance = |p: Point| (self.b - self.a).cross(p - self.a).z;
        let sign = distance(self.moving).signum();
        let mut i = 0;
        let mut end = faces.len();
        while i < end {
            if !layers(&faces[i]) {
                i += 1;
                continue;
            }
            let face = &mut faces[i];
            let mut fixed = Vec::new();
            let mut hinged = Vec::new();
            let mut prev = *face.points.last().unwrap();
            for &pt in &face.points {
                let d = sign * distance(pt);
                let last = sign * distance(prev);
                const EPS: f64 = 1e-10;
                if (last < -EPS && d > EPS) || (last > EPS && d < -EPS) {
                    let seam = prev + (pt - prev) * (last / (last - d));
                    fixed.push(seam);
                    hinged.push(seam);
                }
                if d <= EPS {
                    fixed.push(pt);
                }
                if d >= -EPS {
                    hinged.push(pt);
                }
                prev = pt;
            }
            if hinged.len() < 3 {
                i += 1;
                continue;
            }
            for p in &mut hinged {
                *p = turn(*p, self.a, self.b, self.angle);
            }
            if fixed.len() < 3 {
                face.points = hinged;
                if let Some(packet) = packet.as_mut() {
                    packet.push(faces.remove(i));
                    end -= 1;
                    continue;
                }
            } else {
                face.points = fixed;
                let moving = Face {
                    points: hinged,
                    ..*face
                };
                if let Some(packet) = packet.as_mut() {
                    packet.push(moving);
                } else {
                    faces.push(moving);
                }
            }
            i += 1;
        }
    }
}

pub(super) const SQUARE: f64 = 0.40;
pub(super) const RELEASE: f64 = 0.24;

pub(super) fn lid_angle(p: f64) -> f64 {
    PI * (1. - beat(p, 0.01, 0.135))
}

pub(super) fn envelope(p: f64, b: f64) -> Vec<Face> {
    // The rectangle's four corners lie on the edges of the same diamond.
    let a = 1. - b;
    let mut paper = Vec::with_capacity(5);
    let mut add = |layer, side, points| {
        paper.push(Face {
            layer,
            points,
            side,
            leaf: 0.,
        });
    };
    add(
        Layer::Back,
        0.,
        vec![xy(-a, -b), xy(a, -b), xy(a, b), xy(-a, b)],
    );
    let sides = PI * (1. - beat(p, 0.295, SQUARE));
    for s in [-1., 1.] {
        let (u, v) = (xy(s * a, -b), xy(s * a, b));
        add(
            Layer::Pocket,
            s,
            vec![u, turn(xy(s, 0.), u, v, -s * sides), v],
        );
    }
    let (l, r) = (xy(-a, b), xy(a, b));
    let bottom = PI * (1. - beat(p, RELEASE, 0.34));
    add(
        Layer::Pocket,
        0.,
        vec![l, r, turn(xy(0., 1.), l, r, bottom)],
    );
    let (l, r) = (xy(-a, -b), xy(a, -b));
    add(
        Layer::Flap,
        0.,
        vec![l, turn(xy(0., -1.), l, r, -lid_angle(p)), r],
    );
    paper
}

// Traditional crane, Origami-Fun steps 1–7. The diagonals are valleys
// and the two bisectors are mountains when seen from the colored face.
// Collapse all four corners about the common spine, then close the pages.
pub(super) fn base(p: f64) -> Vec<Face> {
    let (h, r) = (FRAC_PI_2 * beat(p, 0.425, 0.535)).sin_cos();
    // Each midpoint is half a diagonal from its two corners and the center.
    // Solve those constraints together so neighboring triangles never separate.
    let m = (r + 2_f64.sqrt() * h * h) / (2. * (1. + h * h));
    let y = h * (1. - FRAC_1_SQRT_2 * r) / (1. + h * h);
    let (depth, spread) = (FRAC_PI_4 * (1. - beat(p, 0.535, 0.585))).sin_cos();
    let origin = xy(0., 0.);
    let mut paper = Vec::with_capacity(32);
    for side in [-1., 1.] {
        let leg = xy(side * r, h);
        for leaf in [-1., 1.] {
            let wing = Point::new(0., h, leaf * r);
            let mut edge = Point::new(
                side * m * 2_f64.sqrt() * spread,
                y,
                leaf * m * 2_f64.sqrt() * depth,
            );
            let shoulder = origin + (edge - origin) * (2. - 2_f64.sqrt());
            let heel = origin + (leg - origin) * (1. - FRAC_1_SQRT_2);
            let hinge = origin + (wing - origin) * (1. - FRAC_1_SQRT_2);
            let mut tip = wing;
            if p >= 0.585 {
                // Petal fold. Both layers share the outer edge. Its free end
                // lies on the dihedral bisector, one fixed distance from each tip.
                let a = 1. - FRAC_1_SQRT_2;
                let angle = PI
                    * if leaf > 0. {
                        beat(p, 0.585, 0.645)
                    } else {
                        beat(p, 0.605, 0.665)
                    };
                tip = turn(wing, hinge, shoulder, side * leaf * angle);
                let (sin, cos) = (angle / 2.).sin_cos();
                let d = FRAC_1_SQRT_2 * cos;
                let k = 2. * a * d / (a * a + d * d);
                edge = Point::new(side * k * d, a + k * a * cos, leaf * k * a * sin);
            }
            let mut add = |layer, a, b, c| {
                paper.push(Face {
                    points: vec![a, b, c],
                    layer,
                    side,
                    leaf,
                })
            };
            add(Layer::Body, origin, heel, shoulder);
            add(Layer::Leg, heel, shoulder, leg);
            add(Layer::Leg, leg, shoulder, edge);
            add(Layer::Body, origin, hinge, shoulder);
            add(Layer::Wing, hinge, shoulder, tip);
            add(Layer::Wing, tip, shoulder, edge);
        }
    }
    // Turn the entire sheet from plan to elevation during collapse.
    let pitch = -FRAC_PI_2 * (1. - beat(p, 0.425, 0.555));
    if pitch != 0. {
        for pt in paper.iter_mut().flat_map(|face| &mut face.points) {
            *pt = turn(*pt, origin, xy(1., 0.), pitch);
        }
    }
    paper
}

const LEG_HINGE: f64 = 0.325;
const TAIL_SLOPE: f64 = 0.58;

// The tail crease meets the outside edge of the narrowed leg here.
pub(super) fn right_foot() -> Point {
    let t = (PI / 16.).tan();
    let x = (1. - LEG_HINGE) * t / (1. + TAIL_SLOPE * t);
    xy(x, LEG_HINGE + TAIL_SLOPE * x)
}

pub(super) fn pose(p: f64, pocket: f64) -> Vec<Face> {
    if p <= SQUARE {
        return envelope(p, pocket);
    }
    let mut paper = base(p);
    // Steps 8–9. Bisect each lower point, turning the front and back
    // packets in opposite directions toward the spine.
    for side in [-1., 1.] {
        for leaf in [-1., 1.] {
            Fold {
                a: xy(0., 1.),
                b: xy(side * (PI / 16.).tan(), 0.),
                moving: xy(side, 0.),
                angle: leaf * side * PI * beat(p, 0.665, 0.725),
            }
            .apply(&mut paper, |f| f.side == side && f.leaf == leaf);
        }
    }
    // Steps 10–11. Turn the flattened packets at different angles to
    // distinguish the higher neck from the lower tail.
    for (side, slope, start, end) in [(-1., 0.415, 0.725, 0.805), (1., TAIL_SLOPE, 0.75, 0.83)] {
        Fold {
            a: xy(0., LEG_HINGE),
            b: xy(side, LEG_HINGE + slope),
            moving: xy(0., 1.),
            angle: PI * beat(p, start, end),
        }
        .apply(&mut paper, |f| f.side == side && f.layer == Layer::Leg);
    }
    // Step 12. Tuck the head, then spread the wings from the two leaves.
    Fold {
        a: xy(-0.36, -0.043),
        b: xy(-0.16, -0.021),
        moving: xy(-0.5, -0.2),
        angle: -PI * beat(p, 0.83, 0.885),
    }
    .apply(&mut paper, |f| f.layer == Layer::Leg && f.side < 0.);
    for leaf in [-1., 1.] {
        Fold {
            a: xy(-1., 0.16),
            b: xy(1., 0.16),
            moving: xy(0., -1.),
            angle: -leaf * 1.24 * beat(p, 0.885, 0.97),
        }
        .apply(&mut paper, |f| f.layer == Layer::Wing && f.leaf == leaf);
    }
    paper
}

#[cfg(test)]
pub(super) fn area(face: &Face) -> f64 {
    let anchor = face.points[0];
    face.points[1..]
        .windows(2)
        .map(|pair| {
            let n = (pair[0] - anchor).cross(pair[1] - anchor);
            n.dot(n).sqrt() * 0.5
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arbitrary_seeks_reproduce_the_sheet_and_preserve_its_area() {
        for pocket in [0.36, 0.42] {
            let sample = |n: i32| pose(n as f64 / 1000., pocket);
            let forward: Vec<_> = (0..=1000).map(sample).collect();
            for n in (0..=1000).rev() {
                let sheet = sample(n);
                assert_eq!(sheet, forward[n as usize]);
                let total: f64 = sheet.iter().map(area).sum();
                assert!((total - 2.).abs() < 1e-10, "sample {n} has area {total}");
                assert!(sheet.iter().all(|f| area(f) > 0.));
            }
        }
    }

    #[test]
    fn square_collapse_and_petals_keep_every_triangle_rigid() {
        let edges = |p| {
            base(p)
                .into_iter()
                .flat_map(|f| {
                    let [a, b, c] = [f.points[0], f.points[1], f.points[2]];
                    [a - b, b - c, c - a].map(|v| v.dot(v))
                })
                .collect::<Vec<_>>()
        };
        let flat = edges(SQUARE);
        for i in 400..=665 {
            let sample = edges(i as f64 / 1000.);
            assert_eq!(flat.len(), sample.len());
            for (a, b) in flat.iter().zip(sample) {
                assert!((a - b).abs() < 1e-10, "edge stretched at {i}");
            }
        }
    }

    #[test]
    fn all_four_corners_meet_before_the_petals_separate() {
        for (p, expected) in [(0.585, 1.), (0.665, 1. - 2. * FRAC_1_SQRT_2)] {
            for f in base(p) {
                if f.layer == Layer::Body {
                    continue;
                }
                let y = if f.layer == Layer::Leg { 1. } else { expected };
                assert!(f.points.iter().any(|pt| {
                    let v = *pt - xy(0., y);
                    v.dot(v) < 1e-12
                }));
            }
        }
    }
}
