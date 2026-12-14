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
    pub ivory_tilt: Property<f64>,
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

// Match the falling dot's OutQuad deceleration through the three contact
// frames, then let the letter take longer to spring back.
fn compression(t: f64, contact: f64, release: f64) -> f64 {
    let u = ((t - contact) / 3.).clamp(0., 1.);
    u * (2. - u) - ease(t, contact + 3., release)
}

// Keep the baseline planted for the crouch and the landing. Only the middle
// of each reaction lifts the whole glyph clear of the baseline.
fn nudge(i: usize, t: f64) -> (f64, f64, f64) {
    let mut sway = 0.;
    let mut height = 1.;
    let mut lift = 0.;
    for (source, hit, force) in [
        (2, 19., 0.72),
        (2, 50., 1.),
        (5, 82., 1.15),
        (6, 99., 1.),
        (2, 124., 0.87),
    ] {
        let offset = i as i32 - source;
        let distance = offset.unsigned_abs() as usize;
        if !(1..=3).contains(&distance) {
            continue;
        }
        let u = t - hit - 2. * (distance - 1) as f64;
        let strength = force * [1., 0.63, 0.31][distance - 1];
        let duck = pulse(u, -2., 2., 5.);
        let leap = pulse(u, 3., 7., 12.);
        let settle = pulse(u, 10., 13., 17.);
        sway += strength * offset.signum() as f64 * (14. * duck + 8. * leap - 5. * settle);
        height += strength * (-0.11 * duck + 0.08 * leap - 0.05 * settle);
        lift += strength * 23. * leap;
    }
    (sway, height, lift)
}

fn unfold(t: f64) -> f64 {
    ease(t, 0., 7.) + 0.21 * pulse(t, 4., 7., 12.) - 0.055 * pulse(t, 10., 13., 17.)
}

fn pose(glyphs: &[BezPath], t: f64) -> Vec<PathElement> {
    let mut out = Vec::new();
    let px = |v: f64| Size::Pixels(v.into());
    // The initial a inherits the preceding shot's position and pulls the n
    // behind it. The other letters have room to open once the a clears them.
    let windup = pulse(t, 0., 3., 7.);
    let skid = pulse(t, 10., 14., 20.);
    let travel = 445.9 * (1. - ease(t, 3., 14.)) + 18. * windup - 19. * skid;
    let catch = |contact: f64| {
        let u = t - contact;
        44. * compression(u, 0., 7.) - 18. * pulse(u, 4., 8., 13.) + 5. * pulse(u, 10., 14., 18.)
    };
    let launch = 75. * pulse(t, 49.75, 52.25, 55.25) - 39. * pulse(t, 53.5, 56., 63.)
        + 9. * pulse(t, 60., 64., 69.);
    let impact = 51. * pulse(t, 98., 100., 104.) - 23. * pulse(t, 101., 105., 110.)
        + 6. * pulse(t, 109., 112., 117.);
    let kick = 59. * compression(t, 79., 86.5) - 33. * pulse(t, 83., 86., 92.)
        + 11. * pulse(t, 89., 93., 98.)
        - 4. * pulse(t, 95., 99., 104.);
    let retract = ease(t, 68., 78.) - ease(t, 88., 94.);

    for (i, glyph) in glyphs.iter().enumerate() {
        let start = [0., 5., 11., 14., 19., 21., 23., 25., 27., 29.][i];
        let exit = t - 153. - 1.4 * (i as f64 - 5.).abs();
        let depart = ease(exit, 5., 13.);
        if (i != 0 && t <= start) || depart >= 1. {
            continue;
        }
        let (mut sway, mut height, mut lift) = nudge(i, t);
        let mut squash = 0.;
        match i {
            0 => {
                let leap = pulse(t, 3., 9., 14.);
                lift += 42. * leap;
                height += 0.12 * leap - 0.16 * windup - 0.14 * skid;
                sway += 19. * leap - 16. * skid;
            }
            1 => {
                lift += 31. * pulse(t, 6., 11., 16.);
                height -= 0.13 * pulse(t, 12., 16., 20.);
            }
            2 => {
                squash = catch(18.) + launch + catch(123.);
                sway += 9. * pulse(t, 41., 46., 50.) - 19. * pulse(t, 46., 52., 55.)
                    + 13. * pulse(t, 53., 56., 63.);
                height *= ease(t, start, 18.);
            }
            3 => height += 0.13 * pulse(t, 20., 27., 33.),
            6 => {
                squash = impact + 36. * pulse(t, 155., 158., 161.);
                sway += 9. * pulse(t, 95., 99., 105.);
            }
            _ => {}
        }
        if i >= 4 {
            height *= unfold(t - start);
        }
        let reach = pulse(exit, 0., 5., 9.);
        height *= (1. + 0.115 * reach) * (1. - depart);
        sway += (5. - i as f64) * 3. * reach;
        let map = |p: Point| {
            let (mut x, mut y) = (p.x, p.y);
            match i {
                0 => x += travel,
                1 => x = 287.7 + travel + (x - 287.7) * ease(t, start, 17.),
                2 | 6 => {
                    let center = if i == 2 { 514. } else { 1210. };
                    x += (x - center) * squash / 240.;
                    y += (701. - y) * squash / 177.62;
                }
                3 => {
                    // The left arch pulls the right one out a few frames later.
                    let dx = x - 573.55;
                    x = 573.55
                        + dx.min(130.) * ease(t, 14., 24.)
                        + (dx - 130.).max(0.) * ease(t, 19., 29.);
                }
                5 => {
                    // Let the post give under the dot as the two ends of the
                    // crossbar bend up. The detached bar is drawn just below.
                    if y <= 528. {
                        y = 481.88 + 45.82 * retract + kick;
                    } else if y <= 567. {
                        y += kick;
                    }
                }
                _ => {}
            }
            x += sway * ((701. - p.y) / 177.62).clamp(0., 1.);
            y = 701. + (y - 701.) * height - lift;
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
        // Release the ends a beat after the post. The bar bows the other way
        // on recoil and survives the exit as the next shot's slider rail.
        let (sway, scale, lift) = nudge(5, t);
        let rail = ease(t, 158., 173.);
        let strike = pulse(t, 173., 175., 177.);
        let lean = 0.18 * pulse(t, 69., 77., 82.) - 0.24 * pulse(t, 82., 86., 92.);
        let y_bar = 547.3 + kick + rail * 302.7 - 18. * pulse(t, 153., 158., 164.) + 16. * strike;
        let x_bar = 1098.94 - rail * 83.94 + sway;
        let half = 60.59 + rail * 244.41;
        let thickness = 19.58 - rail * 17.58;
        let flex = 33. * pulse(t, 79., 82., 86.) - 18. * pulse(t, 84., 87., 92.)
            + 7. * pulse(t, 89., 93., 98.)
            - 25. * pulse(t, 158., 164., 171.)
            + 16. * strike;
        let height = |u: f64| y_bar - lean * u * half - flex * u * u;
        let open = unfold(t - 21.) * scale;
        let y = |v: f64| px(701. + (v - 701.) * open - lift);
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
