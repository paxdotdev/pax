use kurbo::{BezPath, PathEl, Point};
use pax_kit::*;

#[pax]
#[file("kinetic.pax")]
pub struct Kinetic {
    pub frame: Property<f64>,
    pub word: Property<Vec<PathElement>>,
    pub ink_x: Property<f64>,
    pub ink_y: Property<f64>,
    pub ivory_x: Property<f64>,
    pub ivory_y: Property<f64>,
    pub exchange: Property<f64>,
    pub stretch: Property<f64>,
    pub size: Property<f64>,
    pub tilt: Property<f64>,
    pub ivory_size: Property<f64>,
    pub ivory_stretch: Property<f64>,
}

impl Kinetic {
    pub fn mount(&mut self, _: &NodeContext) {
        // CoreText outlines of “animations”, Real Head Pro Bold at 332 logical
        // pixels. Each i has its dot detached for the exchange in the template.
        let glyphs: Vec<_> = include_str!("kinetic_type.path")
            .lines()
            .map(|line| BezPath::from_svg(line).expect("animation glyph"))
            .collect();
        let frame = self.frame.local();
        let deps = [frame.untyped()];
        self.word.replace_with(LocalProperty::computed(
            move || pose(&glyphs, frame.get()),
            &deps,
        ));
    }
}

fn ease(t: f64, a: f64, b: f64) -> f64 {
    let u = ((t - a) / (b - a)).clamp(0., 1.);
    u * u * (3. - 2. * u)
}

fn pulse(t: f64, a: f64, hit: f64, b: f64) -> f64 {
    ease(t, a, hit) - ease(t, hit, b)
}

// The closest neighbor ducks away, springs up, then rocks back. Each
// successive neighbor catches a smaller nudge a few frames later.
fn nudge(i: usize, t: f64) -> (f64, f64) {
    let mut sway = 0.;
    let mut bob = 0.;
    for (source, hit, force) in [
        (2, 20., 0.8),
        (2, 56., 1.),
        (5, 85., 1.1),
        (6, 102., 1.),
        (6, 112., 0.35),
        (2, 137., 1.),
    ] {
        let offset = i as i32 - source;
        let distance = offset.unsigned_abs() as usize;
        if !(1..=3).contains(&distance) {
            continue;
        }
        let u = t - hit - 2.5 * (distance - 1) as f64;
        let strength = force * [1., 0.65, 0.32][distance - 1];
        let duck = pulse(u, -1., 2., 5.);
        let leap = pulse(u, 2., 7., 12.);
        let settle = pulse(u, 9., 12., 17.);
        sway += strength * offset.signum() as f64 * (8. * duck + 4. * leap - 3. * settle);
        bob += strength * (10. * duck - 16. * leap + 4. * settle);
    }
    (sway, bob)
}

fn pose(glyphs: &[BezPath], t: f64) -> Vec<PathElement> {
    let mut out = Vec::new();
    let px = |v: f64| Size::Pixels(v.into());
    let arrive = ease(t, 0., 12.);
    let stem = ease(t, 10., 19.);
    let launch = pulse(t, 41., 56., 61.) * 57. - pulse(t, 57., 62., 69.) * 16.;
    let impact = pulse(t, 96., 102., 109.) * 36. - pulse(t, 104., 109., 115.) * 6.;
    let landing = pulse(t, 134., 137., 143.) * 30. - pulse(t, 139., 143., 149.) * 5.;
    let kick = pulse(t, 77., 86., 90.) * 39. - pulse(t, 86., 90., 97.) * 22.
        + pulse(t, 92., 97., 103.) * 7.
        - pulse(t, 99., 103., 110.) * 3.;
    let lean = pulse(t, 47., 60., 82.) * 0.16 - pulse(t, 84., 90., 99.) * 0.09;
    let lift = ease(t, 157., 174.);
    let (sway, bob) = nudge(5, t);
    let y_bar = 547.3 + kick + lift * 302.7 + bob;
    let x_bar = 1098.94 - lift * 83.94 + sway;
    let half = 60.59 + lift * 244.41;
    let thickness = 19.58 - lift * 17.58;
    let flex = 26. * pulse(t, 79., 86., 90.);
    let height = |u: f64| y_bar - lean * u * half - flex * u * u;

    for (i, glyph) in glyphs.iter().enumerate() {
        let finish = 159. + (i as f64 - 5.).abs();
        let depart = ease(t, finish - 1., finish + 9.);
        let start = [0., 4., 8., 14., 19., 21., 23., 24., 26., 28.][i];
        if (i != 0 && t <= start) || depart >= 1. {
            continue;
        }
        let (sway, bob) = nudge(i, t);
        let grow = ease(t, start, start + 8.);
        let at_rest = |a: f64, b: f64| a + (b - a) * arrive;
        let map = |p: Point| {
            let (mut x, mut y) = (p.x, p.y);
            match i {
                0 => {
                    x = at_rest(623.9 + (x - 178.), x);
                }
                1 => {
                    let edge = at_rest(733.6, 287.7);
                    x = edge + (x - 287.7) * ease(t, 4., 18.);
                }
                2 => {
                    let squash = launch + landing + 28. * pulse(t, 17., 20., 25.)
                        - 9. * pulse(t, 21., 25., 32.);
                    y = 701. + (y - 701.) * stem * (1. - squash / 177.62);
                    x += (x - 514.) * squash / 530.;
                }
                3 => {
                    // The left arch pulls the right one out a few frames later.
                    let dx = x - 573.55;
                    x = 573.55
                        + dx.min(130.) * ease(t, 14., 24.)
                        + (dx - 130.).max(0.) * ease(t, 19., 29.);
                    y -= pulse(t, 21., 28., 35.) * (701. - y) * 0.07;
                }
                5 => {
                    // Let the post give under the dot as the two ends of the
                    // crossbar bend up. The detached bar is drawn just below.
                    if y <= 528. {
                        y = 481.88 + 46. * ease(t, 69., 81.) * (1. - ease(t, 89., 95.)) + kick;
                    } else if y <= 567. {
                        y += kick;
                    }
                    x -= (701. - y) * lean * 0.15;
                }
                6 => {
                    y += (701. - y) * impact / 177.62;
                    x += (x - 1210.) * impact / 530.;
                }
                _ => {}
            }
            if i >= 4 {
                y = 701.
                    + (y - 701.) * (grow + 0.065 * pulse(t, start + 5., start + 8., start + 13.));
            }
            let leverage = ((701. - y) / 154.).clamp(0., 1.1);
            x += sway * leverage;
            y += bob * (0.45 + 0.55 * leverage);
            y = 701. + (y - 701.) * (1. - depart);
            (px(x), px(y))
        };
        // A separate crossbar survives the final compression of the word.
        let point = |p| {
            let (x, y) = map(p);
            PathElement::Point(x, y)
        };
        for (index, el) in glyph.elements().iter().enumerate() {
            if i == 5 && matches!(index, 2..=4 | 13..=15) {
                continue;
            }
            match *el {
                PathEl::MoveTo(p) => out.push(point(p)),
                PathEl::LineTo(p) => out.extend([PathElement::Line, point(p)]),
                PathEl::CurveTo(a, b, p) => {
                    let (ax, ay) = map(a);
                    let (bx, by) = map(b);
                    out.extend([PathElement::Cubic(ax, ay, bx, by), point(p)]);
                }
                PathEl::QuadTo(a, p) => {
                    let (ax, ay) = map(a);
                    out.extend([PathElement::Quadratic(ax, ay), point(p)]);
                }
                PathEl::ClosePath => out.push(PathElement::Close),
            }
        }
    }
    if t > 21. {
        let open = ease(t, 21., 29.) + 0.065 * pulse(t, 26., 29., 34.);
        let y = |v: f64| px(701. + (v - 701.) * open);
        let left = px(x_bar - half);
        let right = px(x_bar + half);
        out.extend([
            PathElement::Point(left, y(height(-1.) - thickness)),
            PathElement::Line,
            PathElement::Point(left, y(height(-1.) + thickness)),
            PathElement::Quadratic(px(x_bar), y(height(0.) + flex + thickness)),
            PathElement::Point(right, y(height(1.) + thickness)),
            PathElement::Line,
            PathElement::Point(right, y(height(1.) - thickness)),
            PathElement::Quadratic(px(x_bar), y(height(0.) + flex - thickness)),
            PathElement::Point(left, y(height(-1.) - thickness)),
            PathElement::Close,
        ]);
    }
    out
}
