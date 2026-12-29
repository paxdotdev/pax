// Veiltail Angelfish, after Quentin Trollip (2015).
// Group repeated precreases, squashes and reverses into paired turns
// around a common square base.
use super::paper::{self, beat, turn, xy, Face, Fold, Layer, Point};
use super::paper_faces::{mix, opening, PaperFace, Pellet, Stationery};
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

// After the square base closes, each crease moves an outside packet.
// Keep it on that side of the stack, even at exact contact. The visible
// side of the packet changes only when it passes edge-on.
fn fold_packet(
    sheet: &mut Vec<Face>,
    fold: Fold,
    front: bool,
    layers: impl Fn(&Face) -> bool,
    next: impl FnOnce(&mut Vec<Face>),
) {
    if fold.angle == 0. {
        return;
    }
    let mut moving = Vec::new();
    fold.apply_packet(sheet, layers, |packet| moving = std::mem::take(packet));
    if fold.angle.abs() > FRAC_PI_2 {
        moving.reverse();
    }
    next(&mut moving);
    if front {
        sheet.append(&mut moving);
    } else if !moving.is_empty() {
        moving.append(sheet);
        *sheet = moving;
    }
}

fn fold(p: f64) -> Vec<Face> {
    // Fold the four corners to the centre, then reopen the blintz.
    if p < 0.22 {
        let mut sheet = vec![Face {
            layer: Layer::Back,
            side: 0.,
            leaf: 0.,
            points: vec![xy(0., -1.), xy(1., 0.), xy(0., 1.), xy(-1., 0.)],
        }];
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
    // The front and rear leaves must travel in opposite half-spaces.
    // Both hinges point out from the spine, so the angles have the same sign.
    for s in [-1., 1.] {
        let delay = if s < 0. { 0.014 } else { 0. };
        let fin = |f: &Face| f.layer == Layer::Fin && f.leaf == s;
        let outward = crease(
            xy(0., 0.121),
            xy(s, 0.121 - 0.571),
            xy(0., -0.414),
            -beat(p, 0.53 + delay, 0.633 + delay),
        );
        fold_packet(&mut sheet, outward, s > 0., fin, |_| {});
        let edge = crease(
            xy(0., -0.006),
            xy(s, 0.844),
            xy(s * 0.179, 0.019),
            -beat(p, 0.647, 0.728),
        );
        fold_packet(&mut sheet, edge, s > 0., fin, |_| {});
    }

    // Pleat the tail as the fin edges settle, then open the fork.
    for s in [-1., 1.] {
        let delay = if s < 0. { 0.014 } else { 0. };
        let pleat = crease(
            xy(0., 0.442),
            xy(1., 0.442),
            xy(0., 1.),
            s * beat(p, 0.65, 0.745),
        );
        let fork = crease(
            xy(0., 0.299),
            xy(s, 0.299 - 0.228),
            xy(0., -0.116),
            -beat(p, 0.745 + delay, 0.837 + delay),
        );
        fold_packet(
            &mut sheet,
            pleat,
            s > 0.,
            |f| f.layer == Layer::Tail && f.side == s,
            |tail| fold_packet(tail, fork, s > 0., |_| true, |_| {}),
        );
    }

    for s in [-1., 1.] {
        let tuck = crease(
            xy(s * SHOULDER, SHOULDER),
            xy(s * 0.09, 0.442),
            xy(s * 0.236, 0.431),
            -beat(p, 0.851, 0.92),
        );
        fold_packet(
            &mut sheet,
            tuck,
            s > 0.,
            |f| f.layer == Layer::Tail && f.side == s && f.points.iter().all(|v| v.y < 0.45),
            |_| {},
        );
    }
    sheet
}

#[path = "feeding.rs"]
mod feeding;
pub(super) use feeding::{Feeding, Water};

const UNWRAP: f64 = 1.55;
const FOLD_SECONDS: f64 = 5. / (1.33 * 1.33);
pub(super) const SWIMMING: f64 = UNWRAP + FOLD_SECONDS;
// Offset of the nose from the final camera pivot in folded-sheet units.
const NOSE: f64 = 0.225;
const SHOULDER: f64 = 1. - std::f64::consts::FRAC_1_SQRT_2;

// A turn has a long broadside and a brief head-on phase. Perspective on
// the far pass also moves the fish's footprint up the receding floor.
#[derive(Clone, Copy, Debug)]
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
    effort: f64,
}

impl Swim {
    fn mouth(self) -> (f64, f64) {
        let reach = self.scale * NOSE * self.yaw.cos();
        (
            self.x + reach * self.bank.cos(),
            self.y + reach * self.bank.sin(),
        )
    }

    fn shadow(&mut self, h: f64, width: f64) {
        let lift = ((self.floor - self.y) / h.max(1.)).clamp(0., 1.);
        self.diameter = self.scale * (0.68 + 0.77 * lift) * width;
        self.opacity = 0.68 - 0.47 * lift;
    }
}

fn fold_size(w: f64, h: f64) -> f64 {
    (w * 0.90).min(h * 0.61)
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
    // Stay behind the letter at full scale through the color change.
    let depart = beat(t, 0., 1.35);
    let cruising = (w * 0.47).min(h * 0.415) * (0.72 + 0.28 * near);
    let scale = mix(fold_size(w, h), cruising, depart);
    let span = (0.49 * w - 0.47 * scale).max(0.);
    let floor = h * mix(0.75, 0.87, near);
    let y = top * (0.54 + 0.12 * height) + s * s * (h * 0.17).min(0.15 * w);
    let mut pose = Swim {
        x: w * 0.5 + span * s,
        y: mix(h * 0.5, y, depart),
        scale,
        yaw: (0.35 * s).atan2(c) + 0.095 * stroke.sin(),
        bank: 0.10 * (2. * phase + 1.4).sin() + 0.025 * stroke.cos(),
        floor,
        diameter: 0.,
        opacity: 0.,
        stroke,
        effort: 0.,
    };
    pose.shadow(h, 1. - 0.25 * pose.yaw.sin().powi(2));
    pose
}

// The collapsed base has up to four layers with the same boundary.
// Preserve the complete sheet for the next crease, but paint only the
// outermost copy of each coincident polygon. Compare in model space,
// never in projection, where distinct layers can pass edge-on.
fn surfaces(mut faces: Vec<Face>) -> Vec<Face> {
    let mut visible: Vec<Face> = Vec::with_capacity(faces.len());
    while let Some(face) = faces.pop() {
        if !visible.iter().any(|other| {
            other.layer == face.layer
                && other.points.len() == face.points.len()
                && face.points.iter().all(|a| {
                    other.points.iter().any(|b| {
                        let d = *a - *b;
                        d.dot(d) < 1e-20
                    })
                })
        }) {
            visible.push(face);
        }
    }
    visible.reverse();
    visible
}

fn render_fold(p: f64) -> Vec<Face> {
    if p < 0.53 {
        return fold(p);
    }
    if p < 0.92 {
        return surfaces(fold(p));
    }
    // The sheet is fully folded. Only the fin, tail and spine hinges move.
    static FOLDED: std::sync::OnceLock<Vec<Face>> = std::sync::OnceLock::new();
    FOLDED.get_or_init(|| surfaces(fold(1.))).clone()
}

fn rgb([r, g, b]: [f64; 3], alpha: f64) -> Color {
    Color::from_rgba_0_1([r / 255., g / 255., b / 255., alpha])
}

fn paint(f: &Face, p: f64, light: bool, opened: f64) -> Color {
    let [a, b, c] = [f.points[0], f.points[1], f.points[2]];
    let Some(n) = (b - a).cross(c - a).try_normalize() else {
        return Color::TRANSPARENT;
    };
    let lightness = (n.z * 0.56 - n.x * 0.28 - n.y * 0.46) * n.z.signum();
    // The unfolded sheet is a single color. Its later triangulation has
    // mixed winding, which must not flash through the paper on the handoff.
    let relief = 1. - opened + beat(p, 0.22, 0.30);
    let grain = 0.075 * f.leaf - 0.09 * f.side + 0.08 * n.z;
    let value = (lightness + mix(0.04, grain, relief)).clamp(0., 1.);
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
        Layer::Fin => {
            if f.side == f.leaf {
                [255., 175., 43.]
            } else {
                [249., 113., 18.]
            }
        }
        Layer::Tail => {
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
    let ridge = 0.065 * PI * beat(p, 0.92, 1.);
    let project = |v: Point| {
        let q = cam.project(turn(v, xy(0., 0.), xy(0., 1.), ridge * v.x.signum()));
        (q.x, q.y)
    };
    // Four cubic arcs keep the eye round with fewer animated path elements.
    let mut circle = |x: f64, y: f64, r: f64, color| {
        let point = |dx, dy| project(xy(x + dx * r, y + dy * r));
        let mut path = Vec::with_capacity(13);
        path.push(point(1., 0.).into());
        let k = 0.5522847498;
        for (dx, dy) in [(1., 0.), (0., 1.), (-1., 0.), (0., -1.)] {
            path.push(point(dx - k * dy, dy + k * dx).into());
            path.push(point(-dy + k * dx, dx + k * dy).into());
            path.push(point(-dy, dx).into());
        }
        out.push(PaperFace::new(path, true, rgb(color, alpha)));
    };
    // Pax paints front to back.
    circle(-0.027, 0.086, 0.006, [255.; 3]);
    circle(-0.020, 0.093, 0.016, ink);
    circle(-0.020, 0.093, 0.023, gold);
    circle(-0.020, 0.093, 0.028, ink);
    let mut mark = |pts: &[Point], color, amount| {
        out.push(PaperFace::polygon(
            pts.iter().copied().map(project),
            rgb(color, amount * alpha),
        ));
    };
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
    // The pale flank is a marking, like the bars. Paint it on the folded
    // surface instead of pulling the underlying paper through the fins.
    for side in [-1., 1.] {
        mark(
            &[xy(0., 0.), xy(side * SHOULDER, SHOULDER), xy(0., SHOULDER)],
            pearl,
            0.96,
        );
    }
    // Paired ventral streamers. Each joint trails the previous joint,
    // with the pair folding down from under the belly in the last beat.
    for side in [-1., 1.] {
        let mut a = xy(0.146, 0.159 + side * 0.017);
        // One continuous tapered outline keeps the joints closed as the
        // heading changes, including during a hard turn toward a pellet.
        let mut ribbon = [a; 11];
        for i in 0..5 {
            let t = i as f64 / 5.;
            let angle = PI * (1. - beat(p, 0.88, 0.993))
                + 0.02
                + t * 0.58
                + (0.16 + 0.27 * swim.effort) * (swim.stroke - t * 3. + side * 0.4).sin();
            let (sin, cos) = angle.sin_cos();
            let offset = (xy(-sin, cos) - xy(0., 0.)) * (0.009 * (1. - t));
            ribbon[i] = a + offset * -1.;
            ribbon[10 - i] = a + offset;
            a = a + (xy(cos, sin) - xy(0., 0.)) * (0.063 + side * 0.003);
        }
        ribbon[5] = a;
        mark(&ribbon, if side > 0. { ink } else { gold }, 1.);
    }
}

// A shallow ridge keeps the sheet visible through a turn. The tail and
// fins turn about their own creases with a phase lag down the tail.
fn shape(sheet: &mut Vec<Face>, p: f64, stroke: f64, effort: f64) {
    let k = beat(p, 0.92, 1.);
    if k == 0. {
        return;
    }
    for (axis, delay) in [(0.56, 1.2), (0.446, 0.32)] {
        crease(
            xy(0., axis),
            xy(1., axis),
            xy(0., 0.7),
            (0.17 + 0.15 * effort) * k * (stroke - delay).sin(),
        )
        .apply(sheet, |f| f.layer == Layer::Tail);
    }
    for s in [-1., 1.] {
        crease(
            xy(s * 0.299, 0.),
            xy(s * 0.299, 1.),
            xy(s * 0.46, 0.),
            s * k * (0.085 + (0.05 + 0.055 * effort) * (stroke + s).sin()),
        )
        .apply(sheet, |f| f.layer == Layer::Fin);
    }
    crease(xy(0., 0.), xy(0., 1.), xy(1., 0.), 0.13 * k).apply(sheet, |_| true);
    for pt in sheet.iter_mut().flat_map(|f| &mut f.points) {
        *pt = turn(*pt, xy(0., 0.), xy(0., 1.), -0.065 * PI * k);
    }
}

pub(super) fn arrange(
    feeding: &Feeding,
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
    let water = Water::new((w, h), panel, card);
    let card_y = mix(
        mix(h * 0.57, rim - card / 2. - 8., release),
        water.card_y(),
        opened,
    );
    let (swim, food) = feeding.sample(water, seconds - SWIMMING);
    let mut faces = if q < paper::SQUARE {
        paper::envelope(q, pocket / diagonal)
    } else {
        render_fold(p)
    };
    shape(&mut faces, p, swim.stroke, swim.effort);
    let gather = beat(p, 0.22, 0.50);
    let spread = beat(p, 0.53, 0.83);
    let finish = beat(p, 0.83, 1.);
    let flat = (0.74 * w).min(h * 0.48);
    let size = mix(
        mix(flat, (w * 0.85).min(h * 0.53), gather),
        fold_size(w, h),
        spread,
    );
    let cam = View {
        x: swim.x,
        y: mix(envelope_y, swim.y, opened),
        center: 0.5 * beat(p, 0.22, 0.43) - 0.207 * beat(p, 0.435, 0.54) - (0.293 - NOSE) * spread,
        scale: mix(diagonal / 2., mix(size, swim.scale, finish), opened),
        angle: FRAC_PI_2 * beat(p, 0.54, 0.86),
        yaw: swim.yaw * beat(p, 0.92, 1.),
        bank: swim.bank * finish,
    };
    let pitch = 180. - paper::lid_angle(q).to_degrees();
    let t = (seconds - SWIMMING).max(0.);
    let draw = |start: f64, end: f64| ((t - start) / (end - start)).clamp(0., 1.);
    let crab = feeding.crab(water, t);
    let (crab_x, crab_y, radius) = crab.project(w, h, water.crab_radius());
    let mut sheet = Stationery {
        swimming: seconds >= SWIMMING,
        food,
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
        floor: draw(0., 1.45),
        // Sample the shared water lighting at 12 Hz, independently of the fish.
        wave: (t * 12.).floor() * (0.33 / 12.),
        wall: draw(0.95, 2.55),
        coral: draw(2., 3.4),
        coral_size: w.clamp(360., 840.).min(h * 1.20),
        tank_width: w,
        tank_height: h,
        urchin: draw(3.1, 4.2),
        urchin_size: (w * 0.155).clamp(62., 118.).min(h * 0.18),
        crab: draw(4., feeding::CRAB_READY),
        crab_x,
        crab_y,
        radius,
        stride: crab.stride,
        yaw: crab.yaw,
        drive: crab.drive,
        pinch: crab.pinch,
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
    // Only the open square base has independently tilted facets. Keep
    // packet order through every later contact, including the swim turns.
    if (0.22..0.53).contains(&p) {
        faces.sort_by_cached_key(|f| {
            let z = f.points.iter().map(|v| v.z).sum::<f64>() / f.points.len() as f64;
            (z * 1e6).round() as i64
        });
    }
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
        pass.push(PaperFace::polygon(
            f.points.iter().map(|pt| (pt.x, pt.y)),
            paint(&f, p, light, opened),
        ));
    }
    sheet
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn envelope_draws_each_face_once_through_both_layer_changes() {
        for (bounds, panel, card) in [((390., 736.), 350., 226.), ((1280., 732.), 549., 284.)] {
            let pose = |t| arrange(&Feeding::default(), t, bounds, panel, card, false);
            for (t, front) in [(0., 4), (0.38, 3), (1.20, 0)] {
                let sheet = pose(t);
                assert_eq!(sheet.front.len(), front);
                assert_eq!(sheet.back.len(), 5 - front);
                assert!(sheet
                    .back
                    .iter()
                    .chain(&sheet.front)
                    .all(|face| !face.outline.is_empty()));
            }
            assert!(pose(UNWRAP)
                .back
                .iter()
                .all(|face| !face.outline.is_empty()));
        }
    }

    #[test]
    fn square_preserves_its_area_through_shaping_and_swimming() {
        for i in 0..=1200 {
            let p = (i as f64 / 1000.).min(1.);
            let mut sheet = fold(p);
            shape(&mut sheet, p, i as f64 * 0.11, (i as f64 / 1200.).powi(2));
            let area = sheet.iter().map(paper::area).sum::<f64>();
            assert!((area - 2.).abs() < 1e-9, "sample {i} has area {area}");
            assert!(
                sheet.iter().all(|f| paper::area(f) > 1e-12),
                "degenerate face at {i}"
            );
        }
    }

    #[test]
    fn fold_gives_way_to_a_loop_behind_the_card() {
        let pose = |t| arrange(&Feeding::default(), t, (1280., 732.), 549., 284., false);
        let flat = pose(UNWRAP);
        assert_eq!(flat.card_y, 732. / 2.);
        assert!(flat.front.is_empty());
        assert_eq!(flat.shadow_opacity, 0.);
        let start = UNWRAP + FOLD_SECONDS;
        assert!(!pose(start - 0.001).swimming);
        let first = pose(start);
        assert!(first.swimming);
        let right = pose(start + 3.);
        let far = pose(start + 6.);
        let left = pose(start + 9.);
        assert!(first.shadow_x < right.shadow_x && first.shadow_x > left.shadow_x);
        assert!(first.shadow_y > far.shadow_y && first.shadow_size > far.shadow_size);
        for sample in [first, right, far, left] {
            assert_eq!(sample.card_y, flat.card_y);
            assert!(sample.front.is_empty() && sample.shadow_opacity > 0.);
        }
    }

    #[test]
    fn the_fish_leaves_center_before_the_reef_comes_alive() {
        for (w, h) in [(1280., 732.), (390., 756.)] {
            let formed = swim(0., w, h, 230.);
            assert_eq!((formed.x, formed.y), (w / 2., h / 2.));
            assert!(formed.scale > swim(1.35, w, h, 230.).scale);
            let at = |t| arrange(&Feeding::default(), SWIMMING + t, (w, h), 350., 260., false);
            assert_eq!(at(0.).floor, 0.);
            assert!(at(0.6).floor > 0. && at(0.6).wall == 0.);
            let reef = at(3.6);
            assert_eq!((reef.floor, reef.wall, reef.coral), (1., 1., 1.));
            assert!(reef.urchin > 0. && reef.crab == 0.);
            assert_eq!(at(feeding::CRAB_READY).crab, 1.);
        }
    }

    // A proper crossing cuts the interior of both faces along a common
    // interval. Coplanar stacks and contact along a hinge are intentional.
    fn crosses(a: &Face, b: &Face) -> bool {
        let normal = |f: &Face| (f.points[1] - f.points[0]).cross(f.points[2] - f.points[0]);
        let Some(axis) = normal(a).cross(normal(b)).try_normalize() else {
            return false;
        };
        let cut = |face: &Face, plane: &Face| {
            let n = normal(plane).try_normalize()?;
            let distance = |v: Point| n.dot(v - plane.points[0]);
            let mut below = false;
            let mut above = false;
            let mut lo = f64::INFINITY;
            let mut hi = f64::NEG_INFINITY;
            let mut prev = *face.points.last().unwrap();
            for &point in &face.points {
                let (d, last) = (distance(point), distance(prev));
                below |= d < -1e-8;
                above |= d > 1e-8;
                if d * last < 0. || d.abs() < 1e-10 {
                    let hit = if d.abs() < 1e-10 {
                        point
                    } else {
                        point + (prev - point) * (d / (d - last))
                    };
                    let t = (hit - xy(0., 0.)).dot(axis);
                    lo = lo.min(t);
                    hi = hi.max(t);
                }
                prev = point;
            }
            (below && above).then_some((lo, hi))
        };
        let (Some((a0, a1)), Some((b0, b1))) = (cut(a, b), cut(b, a)) else {
            return false;
        };
        a1.min(b1) - a0.max(b0) > 1e-7
    }

    #[test]
    fn fins_and_tail_clear_one_another_during_each_turn() {
        for step in 530..=920 {
            let sheet = fold(step as f64 / 1000.);
            for (i, a) in sheet.iter().enumerate() {
                for b in &sheet[..i] {
                    assert!(!crosses(a, b), "crossing at {step}/1000: {a:?} and {b:?}");
                }
            }
        }
    }

    #[test]
    fn flat_sheet_handoff_preserves_paper_color_in_both_themes() {
        for light in [false, true] {
            let flat = paint(&fold(0.219)[0], 0.219, light, 1.);
            for face in fold(0.22) {
                let color = paint(&face, 0.22, light, 1.).to_rgba_0_1();
                for (a, b) in flat.to_rgba_0_1().into_iter().zip(color) {
                    assert!((a - b).abs() < 1e-8);
                }
            }
        }
    }

    #[test]
    fn swimming_uses_only_the_outer_copy_of_each_packet() {
        let mut sheet = fold(1.);
        let mut visible = render_fold(1.);
        shape(&mut sheet, 1., 1.5, 0.8);
        shape(&mut visible, 1., 1.5, 0.8);
        assert!(visible.len() < sheet.len() / 2);
        assert_eq!(surfaces(sheet), visible);
    }
}
