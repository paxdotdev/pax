// Veiltail Angelfish, after Quentin Trollip (2015).
// A five-second interpretation. The repeated precreases, squashes and
// reverses are grouped into paired turns around a common square base.
use super::crane::{mix, opening, outline, PaperFace, Stationery};
use super::paper::{self, beat, turn, xy, Face, Fold, Layer, Point};
use pax_kit::*;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

fn crease(a: Point, b: Point, moving: Point, amount: f64) -> Fold {
    Fold {
        a,
        b,
        moving,
        angle: PI * amount,
    }
}

fn fold(p: f64) -> Vec<Face> {
    // Fold the four corners to the centre, then reopen the blintz.
    if p < 0.22 {
        let mut sheet = paper::base(0.425);
        for s in [-1., 1.] {
            let bend = beat(p, 0., 0.095) - beat(p, 0.115, 0.215);
            crease(xy(s * 0.5, 0.), xy(s * 0.5, 1.), xy(s, 0.), -s * bend)
                .apply(&mut sheet, |_| true);
            crease(xy(0., s * 0.5), xy(1., s * 0.5), xy(0., s), s * bend)
                .apply(&mut sheet, |_| true);
        }
        return sheet;
    }
    // Bring all four tips together. Open the two opposing pockets, keeping
    // their shared edges pinned to the bisectors throughout the collapse.
    let mut sheet = paper::base(0.425 + 0.24 * ((p - 0.22) / 0.31).clamp(0., 1.));
    if p <= 0.53 {
        return sheet;
    }
    for s in [-1., 1.] {
        let delay = if s < 0. { 0.022 } else { 0. };
        // The two outside points form the dorsal and anal fins.
        crease(
            xy(0., 0.121),
            xy(s, 0.121 - 0.571),
            xy(0., -0.414),
            s * beat(p, 0.53 + delay, 0.655 + delay),
        )
        .apply(&mut sheet, |f| f.layer == Layer::Wing && f.leaf == s);
        // Fold the leading edge of the fin back under the body.
        crease(
            xy(0., -0.006),
            xy(s, 0.844),
            xy(s * 0.179, 0.019),
            -s * beat(p, 0.68, 0.8),
        )
        .apply(&mut sheet, |f| f.layer == Layer::Wing && f.leaf == s);
        // Shorten the two inner points with a pleat. Turn them back on
        // different diagonals to open the fork between the tail lobes.
        crease(
            xy(0., 0.442),
            xy(1., 0.442),
            xy(0., 1.),
            s * beat(p, 0.60, 0.705),
        )
        .apply_packet(
            &mut sheet,
            |f| f.layer == Layer::Leg && f.side == s,
            |flap| {
                crease(
                    xy(0., 0.299),
                    xy(s, 0.299 - 0.228),
                    xy(0., -0.116),
                    -s * beat(p, 0.705 + delay, 0.807 + delay),
                )
                .apply(flap, |_| true);
            },
        );
    }
    for s in [-1., 1.] {
        // Narrow the root of the tail without touching the central diamond.
        crease(
            xy(s * 0.293, 0.293),
            xy(s * 0.09, 0.442),
            xy(s * 0.236, 0.431),
            s * beat(p, 0.83, 0.92),
        )
        .apply(&mut sheet, |f| {
            f.layer == Layer::Leg && f.side == s && f.points.iter().all(|v| v.y < 0.45)
        });
    }
    sheet
}

const UNWRAP: f64 = 1.55;
const FOLD_SECONDS: f64 = 5.;

// A turn has a long broadside and a brief head-on phase. Perspective on
// the far pass also moves the fish's footprint up the receding floor.
struct Swim {
    x: f64,
    y: f64,
    scale: f64,
    yaw: f64,
    bank: f64,
    floor: f64,
    diameter: f64,
    opacity: f64,
    stroke: f64,
}

fn swim(seconds: f64, w: f64, h: f64, top: f64) -> Swim {
    let t = seconds.max(0.);
    // Ease out of the last fold before settling into a twelve-second lap.
    let distance = t - 0.48 * (1. - (-t / 0.48).exp());
    let phase = TAU * distance / 12.;
    let (s, c) = phase.sin_cos();
    let near = (c + 1.) * 0.5;
    let height = 0.5 + 0.5 * (phase * 2. + 0.8).sin();
    let stroke = TAU * (1.17 * t + 0.06 * (2. * phase).sin());
    let scale = (w * 0.47).min((top - 20.).max(130.) * 0.94) * (0.72 + 0.28 * near);
    let span = (0.49 * w - 0.47 * scale).max(0.);
    let floor = h * mix(0.53, 0.87, near);
    let y = top * (0.45 + 0.13 * height) + s * s * (h * 0.17).min(0.15 * w);
    let lift = ((floor - y) / h.max(1.)).clamp(0., 1.);
    Swim {
        x: w * 0.5 + span * s,
        y,
        scale,
        yaw: (0.35 * s).atan2(c) + 0.095 * stroke.sin(),
        bank: 0.10 * (2. * phase + 1.4).sin() + 0.025 * stroke.cos(),
        floor,
        diameter: scale * (0.68 + 0.77 * lift) * (1. - 0.25 * s * s),
        opacity: 0.68 - 0.47 * lift,
        stroke,
    }
}

fn rgb([r, g, b]: [f64; 3], alpha: f64) -> Color {
    Color::from_rgba_0_1([r / 255., g / 255., b / 255., alpha])
}

fn paint(f: &Face, p: f64, light: bool) -> Color {
    let [a, b, c] = [f.points[0], f.points[1], f.points[2]];
    let Some(n) = (b - a).cross(c - a).try_normalize() else {
        return Color::TRANSPARENT;
    };
    let lightness = (n.z * 0.56 - n.x * 0.28 - n.y * 0.46) * n.z.signum();
    let value = (lightness + 0.075 * f.leaf - 0.09 * f.side + 0.08 * n.z).clamp(0., 1.);
    let grey = if light {
        157. + 88. * value
    } else {
        43. + 100. * value
    };
    let paper = if light {
        [grey + 7., grey, grey - 13.]
    } else {
        [grey, grey + 4., grey + 11.]
    };
    let pigment = match f.layer {
        Layer::Wing => {
            if f.side == f.leaf {
                [255., 175., 43.]
            } else {
                [249., 113., 18.]
            }
        }
        Layer::Leg => {
            if f.leaf > 0. {
                [253., 158., 29.]
            } else {
                [245., 195., 62.]
            }
        }
        _ => [255., 247., 215.],
    };
    let color = beat(p, 0.825, 1.);
    let shade = (0.76 + 0.29 * value).min(1.);
    rgb(
        std::array::from_fn(|i| mix(paper[i], pigment[i] * shade, color)),
        1.,
    )
}

// Model x runs down the fins and y runs from nose to tail. Paint the
// markings in this frame so they turn with the paper, including the eye.
struct View {
    x: f64,
    y: f64,
    scale: f64,
    angle: f64,
    yaw: f64,
    bank: f64,
    center: f64,
}
impl View {
    fn project(&self, v: Point) -> Point {
        let (s, c) = self.angle.sin_cos();
        let x = c * v.x - s * (v.y - self.center);
        let y = s * v.x + c * (v.y - self.center);
        let (s, c) = self.yaw.sin_cos();
        let z = v.z * c - x * s;
        let x = x * c + v.z * s;
        let (s, c) = self.bank.sin_cos();
        Point::new(
            self.x + self.scale * (x * c - y * s),
            self.y + self.scale * (x * s + y * c),
            z * self.scale,
        )
    }
}

fn details(out: &mut Vec<PaperFace>, cam: &View, p: f64, swim: &Swim) {
    let alpha = beat(p, 0.895, 1.);
    if alpha == 0. {
        return;
    }
    let ink = [25., 31., 46.];
    let gold = [255., 171., 30.];
    let pearl = [255., 245., 210.];
    let mut mark = |pts: &[Point], color, amount| {
        let path = outline(pts.iter().map(|v| {
            let ridge = 0.065 * PI * beat(p, 0.92, 1.);
            let q = cam.project(turn(*v, xy(0., 0.), xy(0., 1.), ridge * v.x.signum()));
            (q.x, q.y)
        }));
        out.push(PaperFace::new(path, rgb(color, amount * alpha)));
    };
    let mut circle = |x, y, r: f64, color| {
        let pts: Vec<_> = (0..16)
            .map(|k| {
                let a = TAU * k as f64 / 16.;
                xy(x + r * a.cos(), y + r * a.sin())
            })
            .collect();
        mark(&pts, color, 1.);
    };
    // Pax paints front to back.
    circle(-0.027, 0.086, 0.006, [255.; 3]);
    circle(-0.020, 0.093, 0.016, ink);
    circle(-0.020, 0.093, 0.023, gold);
    circle(-0.020, 0.093, 0.028, ink);
    mark(&[xy(0., 0.), xy(-0.064, 0.064), xy(0.06, 0.060)], gold, 1.);
    mark(
        &[
            xy(-0.128, 0.128),
            xy(-0.085, 0.085),
            xy(0., 0.059),
            xy(0.074, 0.074),
            xy(0.106, 0.106),
            xy(-0.015, 0.114),
        ],
        ink,
        1.,
    );
    mark(
        &[
            xy(-0.19, 0.190),
            xy(-0.128, 0.128),
            xy(-0.015, 0.114),
            xy(0.106, 0.106),
            xy(0.144, 0.144),
            xy(0., 0.134),
        ],
        gold,
        0.9,
    );
    // Taper the flank bars towards the belly.
    mark(
        &[
            xy(-0.24, 0.24),
            xy(-0.186, 0.186),
            xy(-0.056, 0.166),
            xy(0.12, 0.162),
            xy(0.18, 0.18),
            xy(0.08, 0.207),
            xy(-0.08, 0.218),
        ],
        ink,
        0.96,
    );
    mark(
        &[
            xy(-0.29, 0.29),
            xy(-0.2, 0.259),
            xy(-0.048, 0.248),
            xy(0.126, 0.259),
            xy(0.27, 0.284),
            xy(0.293, 0.293),
            xy(0.218, 0.347),
            xy(0.041, 0.311),
            xy(-0.183, 0.325),
        ],
        ink,
        1.,
    );
    mark(
        &[
            xy(-0.15, 0.34),
            xy(0., 0.322),
            xy(0.14, 0.346),
            xy(0.08, 0.418),
            xy(-0.08, 0.418),
        ],
        pearl,
        0.84,
    );
    mark(
        &[
            xy(-0.096, 0.413),
            xy(0.096, 0.413),
            xy(0.09, 0.442),
            xy(-0.09, 0.442),
        ],
        ink,
        0.9,
    );
    // Paired ventral streamers. Each joint trails the previous joint,
    // with the pair folding down from under the belly in the last beat.
    for side in [-1., 1.] {
        let mut a = xy(0.146, 0.159 + side * 0.017);
        for i in 0..5 {
            let t = i as f64 / 5.;
            let angle = PI * (1. - beat(p, 0.88, 0.993))
                + 0.02
                + t * 0.58
                + 0.16 * (swim.stroke - t * 3. + side * 0.4).sin();
            let b = a + (xy(angle.cos(), angle.sin()) - xy(0., 0.)) * (0.063 + side * 0.003);
            let offset = (xy(-angle.sin(), angle.cos()) - xy(0., 0.)) * 0.009;
            mark(
                &[
                    a + offset * (t - 1.),
                    b + offset * (t - 0.8),
                    b + offset * (0.8 - t),
                    a + offset * (1. - t),
                ],
                if side > 0. { ink } else { gold },
                1.,
            );
            a = b;
        }
    }
}

// A shallow ridge keeps the sheet visible through a turn. The tail and
// fins turn about their own creases with a phase lag down the tail.
fn shape(sheet: &mut Vec<Face>, p: f64, stroke: f64) {
    let k = beat(p, 0.92, 1.);
    if k == 0. {
        return;
    }
    for (axis, delay) in [(0.56, 1.2), (0.446, 0.32)] {
        crease(
            xy(0., axis),
            xy(1., axis),
            xy(0., 0.7),
            0.17 * k * (stroke - delay).sin(),
        )
        .apply(sheet, |f| f.layer == Layer::Leg);
    }
    for s in [-1., 1.] {
        crease(
            xy(s * 0.299, 0.),
            xy(s * 0.299, 1.),
            xy(s * 0.46, 0.),
            s * k * (0.085 + 0.05 * (stroke + s).sin()),
        )
        .apply(sheet, |f| f.layer == Layer::Wing);
    }
    crease(xy(0., 0.), xy(0., 1.), xy(1., 0.), 0.13 * k).apply(sheet, |_| true);
    for pt in sheet.iter_mut().flat_map(|f| &mut f.points) {
        *pt = turn(*pt, xy(0., 0.), xy(0., 1.), -0.065 * PI * k);
    }
}

pub(super) fn arrange(
    seconds: f64,
    (w, h): (f64, f64),
    panel: f64,
    card: f64,
    light: bool,
) -> Stationery {
    let p = ((seconds - UNWRAP) / FOLD_SECONDS).clamp(0., 1.);
    let q = paper::SQUARE * (seconds / UNWRAP).clamp(0., 1.);
    let pocket = (panel * 0.56).max(card + 12.);
    let diagonal = panel + pocket;
    let release = beat(q, 0.11, paper::RELEASE);
    let opened = beat(q, paper::RELEASE, paper::SQUARE);
    let rim = (h - pocket - 12.).max(card + 24.);
    let envelope_y = mix(h * 0.57, rim + pocket / 2., release);
    let card_y = mix(
        mix(h * 0.57, rim - card / 2. - 8., release),
        h * 0.66,
        opened,
    );
    let top = card_y - card * 0.5;
    let swim = swim(seconds - UNWRAP - FOLD_SECONDS, w, h, top);
    let mut faces = if q < paper::SQUARE {
        paper::envelope(q, pocket / diagonal)
    } else if p >= 1. {
        // Only the fin, tail and spine hinges change while swimming.
        static FOLDED: std::sync::OnceLock<Vec<Face>> = std::sync::OnceLock::new();
        FOLDED.get_or_init(|| fold(1.)).clone()
    } else {
        fold(p)
    };
    shape(&mut faces, p, swim.stroke);
    let gather = beat(p, 0.22, 0.50);
    let spread = beat(p, 0.53, 0.83);
    let finish = beat(p, 0.83, 1.);
    let flat = (0.42 * w).min(h * 0.285);
    let size = mix(
        mix(flat, (w * 0.59).min(h * 0.35), gather),
        (w * 0.49).min(h * 0.415),
        spread,
    );
    let cam = View {
        x: swim.x,
        y: mix(envelope_y, mix(h * 0.316, swim.y, finish), opened),
        center: 0.5 * beat(p, 0.22, 0.43) - 0.207 * beat(p, 0.435, 0.54) - 0.068 * spread,
        scale: mix(diagonal / 2., mix(size, swim.scale, finish), opened),
        angle: FRAC_PI_2 * beat(p, 0.54, 0.86),
        yaw: swim.yaw * finish,
        bank: swim.bank * finish,
    };
    let pitch = 180. - paper::lid_angle(q).to_degrees();
    let mut sheet = Stationery {
        front: Vec::new(),
        back: Vec::new(),
        card_y,
        // Keep the type hidden through the narrow gap under the lifting flap.
        opening: opening(
            if pitch < 90. { 0. } else { q },
            w,
            h,
            panel,
            pocket,
            envelope_y,
        ),
        ink: beat(q, 0.14, 0.335),
        seal_y: envelope_y - pocket / 2. - panel * 0.41 * paper::lid_angle(q).cos(),
        seal_pitch: pitch,
        shadow_x: swim.x,
        shadow_y: swim.floor,
        shadow_size: swim.diameter,
        shadow_opacity: swim.opacity * finish * if light { 0.56 } else { 1.35 },
    };
    details(&mut sheet.back, &cam, p, &swim);
    for v in faces.iter_mut().flat_map(|f| &mut f.points) {
        *v = cam.project(*v);
    }
    faces.sort_by_key(|f| {
        let z = f.points.iter().map(|v| v.z).sum::<f64>() / f.points.len() as f64;
        let stack = match f.layer {
            Layer::Body => 0.5,
            Layer::Leg => 0.22,
            _ => 0.,
        };
        ((z + cam.scale * stack * beat(p, 0.78, 0.92)) * 1e6).round() as i64
    });
    for f in faces.into_iter().rev() {
        let front = match f.layer {
            Layer::Pocket => q < paper::RELEASE,
            Layer::Flap => pitch < 90.,
            _ => false,
        };
        let pass = if front {
            &mut sheet.front
        } else {
            &mut sheet.back
        };
        let path = outline(f.points.iter().map(|pt| (pt.x, pt.y)));
        pass.push(PaperFace::new(path, paint(&f, p, light)));
    }
    sheet
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn square_preserves_its_area_through_shaping_and_swimming() {
        for i in 0..=1200 {
            let p = (i as f64 / 1000.).min(1.);
            let mut sheet = fold(p);
            shape(&mut sheet, p, i as f64 * 0.11);
            let area = sheet.iter().map(paper::area).sum::<f64>();
            assert!((area - 2.).abs() < 1e-9, "sample {i} has area {area}");
            assert!(
                sheet.iter().all(|f| paper::area(f) > 1e-12),
                "degenerate face at {i}"
            );
        }
    }

    #[test]
    fn five_second_fold_gives_way_to_a_loop_behind_the_written_card() {
        let pose = |t| arrange(t, (1280., 732.), 549., 284., false);
        let flat = pose(UNWRAP);
        assert!(flat.front.is_empty());
        assert_eq!(flat.ink, 1.);
        assert_eq!(flat.shadow_opacity, 0.);
        let start = UNWRAP + FOLD_SECONDS;
        let first = pose(start);
        let right = pose(start + 3.);
        let far = pose(start + 6.);
        let left = pose(start + 9.);
        assert!(first.shadow_x < right.shadow_x && first.shadow_x > left.shadow_x);
        assert!(first.shadow_y > far.shadow_y && first.shadow_size > far.shadow_size);
        for sample in [first, right, far, left] {
            assert_eq!(sample.card_y, flat.card_y);
            assert_eq!(sample.ink, 1.);
            assert!(sample.front.is_empty() && sample.shadow_opacity > 0.);
        }
    }
}
