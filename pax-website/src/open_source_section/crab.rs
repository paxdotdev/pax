//! Jun Maekawa’s √2 Manju Crab (2007), based on the supplied diagrams,
//! pp. 62–65. Units are one quarter of the long edge, with +y down.
//! Later pocket collapses and reverse folds are grouped into paired pleats.
//! Each sample reconstructs the same turns from the flat sheet.
use super::crane::{mix, outline, PaperFace, Stationery};
use super::paper::{beat, turn, xy, Face, Fold, Layer, Point};
use pax_kit::*;
use std::f64::consts::{PI, SQRT_2 as R};

const T: f64 = R - 1.;
const RELEASE: f64 = 0.17;
const FLAT: f64 = 0.32;

fn patch(layer: Layer, side: f64, leaf: f64, points: Vec<Point>) -> Face {
    Face {
        layer,
        side,
        leaf,
        points,
    }
}

fn lid_angle(p: f64) -> f64 {
    PI * (1. - beat(p, 0.005, 0.093))
}

// The letter wrapper is a rectangular letterfold. The side hems fold
// first, then the corners of the lid tuck under its two sloping edges.
fn envelope(p: f64, a: f64, b: f64) -> Vec<Face> {
    let mut sheet = Vec::new();
    for (y0, y1, layer) in [
        (-b, b, Layer::Back),
        (b, R, Layer::Pocket),
        (-R, -b, Layer::Flap),
    ] {
        for (x0, x1, side) in [(-a, a, 0.), (-2., -a, -1.), (a, 2., 1.)] {
            let layer = if layer == Layer::Back && side != 0. {
                Layer::Pocket
            } else {
                layer
            };
            sheet.push(patch(
                layer,
                side,
                0.,
                vec![xy(x0, y0), xy(x1, y0), xy(x1, y1), xy(x0, y1)],
            ));
        }
    }
    for side in [-1., 1.] {
        let x = side * a;
        Fold {
            a: xy(x, 0.),
            b: xy(x, 1.),
            moving: xy(2. * side, 0.),
            angle: -side * PI * (1. - beat(p, 0.255, FLAT)),
        }
        .apply(&mut sheet, |_| true);
        Fold {
            a: xy(0., -R),
            b: xy(x, -b),
            moving: xy(x, -R),
            angle: -side * PI * (1. - beat(p, 0.212, 0.255)),
        }
        .apply(&mut sheet, |f| f.layer == Layer::Flap);
    }
    Fold {
        a: xy(-a, b),
        b: xy(a, b),
        moving: xy(0., R),
        angle: PI * (1. - beat(p, RELEASE, 0.24)),
    }
    .apply(&mut sheet, |f| f.layer == Layer::Pocket);
    Fold {
        a: xy(-a, -b),
        b: xy(a, -b),
        moving: xy(0., -R),
        angle: -lid_angle(p),
    }
    .apply(&mut sheet, |f| f.layer == Layer::Flap);
    sheet
}

// Build a quadrant in the folded gate's frame. The six triangles tile
// two strips of the sheet. The edge at x=1 and the E corner are shared.
fn quarter(p: f64, side: f64, leaf: f64) -> Vec<Face> {
    let c = xy(0., 0.);
    let d = xy(1., 1.);
    let e = xy(1., 0.);
    let a = xy(0., R);
    let b = xy(1., R);
    let mut q = Vec::new();
    // 2–3. Fold the ends to the center, then bring the upper half down.
    for outer in [false, true] {
        let layer = if !outer {
            Layer::Shell
        } else if leaf > 0. {
            Layer::Claw
        } else {
            Layer::Foot
        };
        let map = |pt: Point| {
            let mut v = pt;
            if p < 0.41 && outer {
                v = turn(v, e, d, -PI * (1. - beat(p, 0.36, 0.41)));
            }
            if p < 0.41 && leaf < 0. {
                v.y = -v.y;
            } else if p < 0.45 && leaf < 0. {
                v = turn(v, c, e, -PI * (1. - beat(p, 0.41, 0.45)));
            }
            v
        };
        // 4–6. Close the two roof corners around their common diagonal.
        let top = turn(map(e), c, d, -PI * beat(p, 0.45, 0.48));
        q.push(patch(Layer::Leg, side, leaf, vec![map(c), top, map(d)]));
        // 7. The reflected B lands exactly on CD, so the outer leaf
        // can swing out without tearing its attachment to the inside.
        let bottom = turn(map(b), a, d, leaf * PI * beat(p, 0.48, 0.505));
        let tip = if outer {
            turn(map(a), c, d, leaf * PI * beat(p, 0.505, 0.54))
        } else {
            map(a)
        };
        q.push(patch(layer, side, leaf, vec![map(c), map(d), tip]));
        q.push(patch(layer, side, leaf, vec![tip, map(d), bottom]));
    }
    let fold = |q: &mut Vec<Face>, layer: Option<Layer>, a, b, moving, amount| {
        Fold {
            a,
            b,
            moving,
            angle: PI * amount,
        }
        .apply(q, |f| layer.is_none() || Some(f.layer) == layer);
    };
    // 8–12. Raise the lower band, open the pleat and close again.
    let lift = beat(p, 0.54, 0.56) - beat(p, 0.567, 0.58) + beat(p, 0.58, 0.60);
    fold(&mut q, Some(Layer::Shell), xy(0., 1.), d, a, -leaf * lift);
    // 13–19. Turn out the points and establish the paired bisectors.
    let limb = if leaf > 0. { Layer::Claw } else { Layer::Foot };
    let open = beat(p, 0.60, 0.625);
    fold(&mut q, Some(limb), c, d, xy(R, 0.), -leaf * open);
    let pinch = beat(p, 0.625, 0.65) - beat(p, 0.65, 0.67);
    fold(
        &mut q,
        Some(limb),
        c,
        xy((PI / 16.).tan(), 1.),
        a,
        leaf * pinch,
    );
    if leaf > 0. {
        fold(&mut q, Some(limb), c, d, a, leaf * beat(p, 0.67, 0.695));
    }
    // 20–25. Swing both stacks in, then pleat just the turned layers.
    Fold {
        a: xy(2. * T, 0.),
        b: xy(T, 1.),
        moving: d,
        angle: PI * beat(p, 0.695, 0.735),
    }
    .apply_packet(
        &mut q,
        |_| true,
        |packet| {
            let h = xy(0.39, 2. * T / R);
            fold(
                packet,
                None,
                h,
                xy(h.x + 0.34, h.y - 1.),
                c,
                -beat(p, 0.735, 0.765),
            );
        },
    );
    // 26–30. Fan out the legs beneath the shell.
    fold(
        &mut q,
        Some(Layer::Foot),
        c,
        xy(0.456, 1.),
        a,
        -beat(p, 0.765, 0.80),
    );
    fold(
        &mut q,
        Some(Layer::Leg),
        c,
        xy(0.75, 1.),
        a,
        beat(p, 0.80, 0.83),
    );
    // 31–38. Turn the top band under and lift the claw tips out of it.
    let strap = Fold {
        a: xy(0., 0.185),
        b: xy(1., 0.185),
        moving: c,
        angle: -PI * beat(p, 0.83, 0.865),
    };
    strap.apply_packet(
        &mut q,
        |_| true,
        |top| {
            Fold {
                a: xy(0., 0.37),
                b: xy(0.875, 0.185),
                moving: a,
                angle: PI * beat(p, 0.865, 0.89),
            }
            .apply_packet(
                top,
                |f| f.layer == Layer::Claw,
                |tips| {
                    if p >= 0.89 && !tips.is_empty() {
                        let inner = *tips
                            .iter()
                            .flat_map(|f| &f.points)
                            .filter(|v| v.x > 0.1)
                            .max_by(|a, b| a.y.total_cmp(&b.y))
                            .unwrap();
                        let apex = *tips
                            .iter()
                            .flat_map(|f| &f.points)
                            .min_by(|a, b| a.y.total_cmp(&b.y))
                            .unwrap();
                        Fold {
                            a: inner,
                            b: apex,
                            moving: xy(0.4, 0.),
                            angle: -PI * beat(p, 0.89, 0.92),
                        }
                        .apply(tips, |f| f.points.iter().all(|v| v.x > 0.1));
                    }
                },
            );
        },
    );

    // 39–47. Shape the pincers, splay the feet and raise the claws.
    fold(
        &mut q,
        Some(Layer::Claw),
        xy(0.72, -0.156),
        xy(0.90, 0.12),
        xy(1., -0.30),
        -beat(p, 0.92, 0.95),
    );
    fold(
        &mut q,
        Some(Layer::Foot),
        xy(0.4, 0.93),
        xy(1.09, 0.93),
        a,
        -beat(p, 0.92, 0.95),
    );
    fold(
        &mut q,
        Some(Layer::Leg),
        xy(0.96, 0.28),
        xy(0.706, 0.824),
        xy(1., 1.),
        beat(p, 0.93, 0.96),
    );
    fold(
        &mut q,
        Some(Layer::Claw),
        xy(0.56, 0.),
        xy(0.71, 0.83),
        xy(0.9, 0.45),
        -0.165 * beat(p, 0.95, 0.985),
    );

    // Only bend the toes part way so each foot can stand on an edge.
    fold(
        &mut q,
        Some(Layer::Foot),
        xy(0.704, 0.824),
        xy(0.80, 1.024),
        xy(1.068, 0.927),
        -0.35 * beat(p, 0.95, 0.985),
    );
    for f in &mut q {
        for pt in &mut f.points {
            pt.x *= side;
        }
    }
    q
}
fn model(p: f64) -> Vec<Face> {
    let mut sheet = Vec::new();
    for side in [-1., 1.] {
        for leaf in [-1., 1.] {
            sheet.extend(quarter(p, side, leaf));
        }
    }
    // 1. Establish the center crease, then unfold before closing the gates.
    let half = beat(p, 0.329, 0.345) - beat(p, 0.345, 0.36);
    if half > 0. {
        for f in &mut sheet {
            if f.side < 0. {
                for v in &mut f.points {
                    *v = turn(*v, xy(0., 0.), xy(0., 1.), PI * half);
                }
            }
        }
    }
    sheet
}

// Keep the sheet in its own coordinate system until layout. The camera
// follows the packet, never the scroll container that drives the pose.
fn view(pt: Point, center: f64, tilt: f64, angle: f64) -> Point {
    let (s, c) = tilt.sin_cos();
    let y = (pt.y - center) * c - pt.z * s;
    let z = (pt.y - center) * s + pt.z * c;
    let (s, c) = angle.sin_cos();
    Point::new(pt.x * c - y * s, pt.x * s + y * c, z)
}

fn tint(f: &Face, p: f64, light: bool) -> Color {
    let a = f.points[0];
    let n = (f.points[1] - a).cross(f.points[2] - a);
    let Some(n) = n.try_normalize() else {
        return Color::TRANSPARENT;
    };
    let lit = (n.z * 0.42 + n.x * 0.35 - n.y * 0.52) * n.z.signum();
    let tone = match f.layer {
        Layer::Back => -0.28,
        Layer::Pocket if f.side == 0. => -0.02,
        Layer::Pocket => -0.17,
        Layer::Flap => 0.14,
        Layer::Shell => 0.21,
        Layer::Claw => 0.20,
        Layer::Foot => -0.02,
        Layer::Leg => -0.08,
        _ => 0.,
    };
    let visible = 1. - beat(p, 0.245, FLAT) + beat(p, 0.36, 0.46);
    let k = (lit + visible * (tone - 0.082 * f.side + 0.065 * f.leaf + 0.07 * n.z)).clamp(0., 1.);
    let (r, g, b) = if light {
        (162. + 92. * k, 151. + 99. * k, 127. + 111. * k)
    } else {
        (47. + 115. * k, 47. + 123. * k, 51. + 134. * k)
    };
    Color::rgb((r as i32).into(), (g as i32).into(), (b as i32).into())
}

pub(super) fn arrange(
    p: f64,
    (w, h): (f64, f64),
    panel: f64,
    card: f64,
    light: bool,
) -> Stationery {
    let pocket = (panel * 0.57).max(card + 12.);
    let unit = (panel / 2.16).max(pocket / 1.29).max(1.);
    let a = panel / (2. * unit);
    let b = pocket / (2. * unit);
    let release = beat(p, 0.08, RELEASE);
    let open = beat(p, RELEASE, FLAT);
    let half = beat(p, 0.41, 0.45);
    let show = beat(p, 0.735, 0.9);
    let land = beat(p, 0.94, 1.);
    // On a short screen allow the empty pocket to drop below the stage
    // so the card always clears it before the paper moves behind the text.
    let rim = (h - pocket - 12.).max(card + 24.);
    let envelope_y = mix(h * 0.6, rim + 0.5 * pocket, release);
    let card_y = mix(mix(h * 0.6, rim - card / 2. - 8., release), h * 0.65, open);
    let card_top = card_y - card / 2.;
    let room = (h * 0.65 - card / 2. - 30.).max(20.);
    let flat = (w * 0.222).min(room / (2. * R));
    let base = (w * 0.307).min(room / 1.66);
    let mut scale = mix(unit, flat, open);
    scale = mix(scale, base, half);
    scale = mix(scale, (w * 0.386).min(room / 1.57), show);
    let mut faces = if p < FLAT {
        envelope(p, a, b)
    } else {
        model(p)
    };
    let center = half * (R / 2. - 0.20 * beat(p, 0.695, 0.735) - 0.045 * show);
    let tilt = 0.16 * beat(p, 0.36, 0.49) - 0.38 * beat(p, 0.87, 0.978);
    let angle = 0.26 * beat(p, 0.905, 1.);
    let mut bottom = xy(0., 0.);
    let mut right: f64 = 0.;
    for pt in faces.iter_mut().flat_map(|f| &mut f.points) {
        *pt = view(*pt, center, tilt, angle);
        right = right.max(pt.x);
        if pt.y > bottom.y {
            bottom = *pt;
        }
    }
    scale = mix(scale, (panel * 0.247).min(h * 0.183), land);
    let corner = w * 0.5 + panel * 0.455 - 10.;
    let target = (corner - bottom.x * scale).min(w - 7. - right * scale);
    let x = mix(w * 0.5, target, land);
    let y = mix(
        mix(envelope_y, room * 0.5 + 12., open),
        card_top + 1.5 - bottom.y * scale,
        land,
    );

    let pitch = 180. - lid_angle(p).to_degrees();
    let lip = envelope_y - pocket * 0.5;
    // The side hems run up to the rim. Clip native text as well as the
    // card surface, including when the closed flap sits in front of it.
    let clip = if p < RELEASE { lip } else { h };
    let mut sheet = Stationery {
        front: Vec::new(),
        back: Vec::new(),
        card_y,
        ink: beat(p, 0.105, 0.245),
        seal_y: lip - (R - b) * unit * 0.87 * lid_angle(p).cos(),
        seal_pitch: pitch,
        opening: outline([(0., 0.), (w, 0.), (w, clip), (0., clip)]),
        ..Default::default()
    };
    // Keep the shell over the stacked limbs at contact. Quantize the
    // depth key so the two sides agree even at a flat half-turn.
    faces.sort_by_key(|f| {
        let z = f.points.iter().map(|v| v.z).sum::<f64>() / f.points.len() as f64;
        let stack = match f.layer {
            Layer::Shell => 0.63,
            Layer::Claw => 0.14,
            Layer::Leg => 0.05,
            _ => 0.,
        };
        ((z + stack * beat(p, 0.81, 0.94)) * 1e6).round() as i64
    });
    for f in faces.into_iter().rev() {
        let front = match f.layer {
            Layer::Flap => pitch < 90.,
            Layer::Pocket => p < RELEASE,
            _ => false,
        };
        let pass = if front {
            &mut sheet.front
        } else {
            &mut sheet.back
        };
        pass.push(PaperFace::new(
            outline(f.points.iter().map(|v| (x + scale * v.x, y + scale * v.y))),
            tint(&f, p, light),
        ));
    }
    sheet
}

#[cfg(test)]
mod tests {
    use super::super::paper::area;
    use super::*;

    #[test]
    fn the_open_envelope_and_the_first_crease_share_a_landscape_sheet() {
        for sheet in [envelope(FLAT, 1.08, 0.62), model(FLAT)] {
            let vertices = || sheet.iter().flat_map(|face| &face.points);
            assert!(vertices()
                .all(|v| v.x.abs() <= 2. + 1e-10 && v.y.abs() <= R + 1e-10 && v.z.abs() < 1e-10));
            for x in [-2., 2.] {
                for y in [-R, R] {
                    assert!(vertices().any(|v| (*v - xy(x, y)).dot(*v - xy(x, y)) < 1e-12));
                }
            }
        }
        for (p, width, height) in [(0.41, 2., 2. * R), (0.45, 2., R), (0.54, 2. * R, R)] {
            let sheet = model(p);
            let mut extent = (0_f64, 0_f64, 0_f64);
            for v in sheet.iter().flat_map(|f| &f.points) {
                extent = (
                    extent.0.max(v.x.abs()),
                    extent.1.min(v.y),
                    extent.2.max(v.y),
                );
            }
            assert!(
                (2. * extent.0 - width).abs() < 1e-10
                    && (extent.2 - extent.1 - height).abs() < 1e-10,
                "{p}: {extent:?}"
            );
        }
    }

    #[test]
    fn reversing_keeps_the_same_faces_and_area_through_every_pleat() {
        let sample = |n: usize| {
            let p = n as f64 / 1000.;
            if p < FLAT {
                envelope(p, 1.08, 0.62)
            } else {
                model(p)
            }
        };
        let forward: Vec<_> = (0..=1000).map(sample).collect();
        for n in (0..=1000).rev() {
            let sheet = sample(n);
            assert_eq!(sheet, forward[n]);
            let total: f64 = sheet.iter().map(area).sum();
            assert!((total - 8. * R).abs() < 1e-9, "sample {n} has area {total}");
            assert!(sheet.iter().all(|f| area(f) > 0.), "degenerate face at {n}");
        }
    }

    #[test]
    fn the_sealed_card_is_hidden_until_it_clears_the_rim() {
        for (w, h, panel, card) in [
            (1280., 732., 549., 284.),
            (390., 736., 350., 225.),
            (760., 542., 406., 285.),
        ] {
            let sealed = arrange(0., (w, h), panel, card, false);
            let top = sealed.card_y - card / 2.;
            for point in sealed.opening {
                if let PathElement::Point(_, Size::Pixels(y)) = point {
                    assert!(y.to_float() <= top);
                }
            }
            let released = arrange(RELEASE, (w, h), panel, card, false);
            assert!(released.card_y - card / 2. >= 15.);
            assert!(released.front.is_empty());
        }
    }

    #[test]
    fn foot_on_the_card_corner_keeps_both_claws_in_frame() {
        for (w, h, panel, card) in [
            (1280., 732., 549., 284.),
            (390., 736., 350., 225.),
            (320., 612., 280., 242.),
        ] {
            let sheet = arrange(1., (w, h), panel, card, false);
            let mut bottom = (0., 0.);
            for pt in sheet.back.iter().flat_map(|f| &f.outline) {
                if let PathElement::Point(Size::Pixels(x), Size::Pixels(y)) = pt {
                    let (x, y) = (x.to_float(), y.to_float());
                    assert!(x >= 6. && x <= w - 6. && y > 0., "{w} x {h}: ({x},{y})");
                    if y > bottom.1 {
                        bottom = (x, y);
                    }
                }
            }
            assert!((bottom.1 - (sheet.card_y - 0.5 * card)).abs() < 2.);
            assert!(
                (bottom.0 - (w / 2. + panel * 0.455)).abs() < 24.,
                "foot at {bottom:?}"
            );
        }
    }
}
