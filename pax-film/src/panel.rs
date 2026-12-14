use pax_kit::*;

#[pax]
#[has_helpers]
#[file("panel.pax")]
pub struct Panel {
    pub frame: Property<f64>,
    pub split: Property<f64>,
    pub gap: Property<f64>,
    pub narrow: Property<f64>,
    pub guides: Property<f64>,
    pub hover: Property<f64>,
    pub level: Property<f64>,
    pub secondary: Property<f64>,
    pub difference: Property<f64>,
    pub pulse: Property<f64>,
    pub yellow: Property<f64>,
    pub build_panel: Property<f64>,
    pub pullback: Property<f64>,
    pub expose: Property<f64>,
    pub rail: Property<f64>,
    pub word_x: Property<f64>,
    pub word_y: Property<f64>,
    pub word_size: Property<f64>,
    pub caption: Property<f64>,
}

#[pax]
#[file("panel_cell.pax")]
pub struct PanelCell {}

// Slider positions cover one through four full cycles of the one-second plot.
fn hz(knob: f64) -> f64 {
    1. + 3. * knob
}

fn signal(t: f64, a: f64, b: f64, difference: f64, channel: usize) -> f64 {
    let phase = std::f64::consts::TAU * t;
    let first = (phase * hz(a)).sin();
    let second = (phase * hz(b)).sin();
    match channel {
        0 => first,
        1 => second,
        _ => first + (1. - 2. * difference) * second,
    }
}

// The signal sets the longitudinal ridge height. The lateral extent of each
// contour is the intersection of a parabolic hillside and an altitude plane.
fn ridge(t: f64, a: f64, b: f64, difference: f64) -> f64 {
    let window = (t.min(1. - t) * 19.).clamp(0., 1.);
    let detail = 0.028 * (75. * t).sin() + 0.017 * (113. * t).cos() + 0.009 * (231. * t).sin();
    let taper = 1. - 1.08 * (t - 0.5).powi(2);
    (0.50 + 0.225 * signal(t, a, b, difference, 2) + detail) * window * taper
}

fn valley(t: f64) -> f64 {
    0.21 * (17. * t).sin() + 0.14 * (29. * t).cos() + 0.035 * (181. * t).sin()
}

fn project(t: f64, z: f64, h: f64) -> (f64, f64) {
    let distance = 1. + 0.10 * z;
    let x = 858. + (t - 0.5) * 1325. * distance + z * 15.;
    let y = 867. + 96. * z - 202. * h - 35. * (t - 0.5);
    (x, y)
}

fn point((x, y): (f64, f64)) -> PathElement {
    PathElement::Point(Size::Pixels(x.into()), Size::Pixels(y.into()))
}

fn summit(a: f64, b: f64, difference: f64) -> (f64, f64) {
    (0..=256)
        .map(|i| {
            let t = i as f64 / 256.;
            (t, ridge(t, a, b, difference))
        })
        .max_by(|l, r| l.1.total_cmp(&r.1))
        .unwrap()
}

// Intersect the height field with an altitude plane and project the back
// and front rims of each terrace. The fascia follows the exact same front
// rim down to the altitude of the next terrace.
fn terrace(a: f64, b: f64, difference: f64, index: usize, wall: bool) -> Vec<PathElement> {
    let altitude = 0.925 - 0.10 * index as f64;
    let mut path = Vec::with_capacity(1050);
    let mut reverse = Vec::with_capacity(257);
    let mut previous = 0.;
    for i in 1..=256 {
        let t = i as f64 / 256.;
        let h = ridge(t, a, b, difference);
        if (previous > altitude) != (h > altitude) {
            // Both rims meet at the same sub-sample position. Without this
            // interpolation each end cap pops by one sample as pitch changes.
            let edge = t - (h - altitude) / ((h - previous) * 256.);
            append(
                &mut path,
                reverse.len(),
                point(project(edge, valley(edge), altitude)),
            );
            if wall {
                reverse.push(point(project(edge, valley(edge), altitude - 0.1)));
            }
            if h <= altitude {
                for vertex in reverse.drain(..).rev() {
                    append(&mut path, 1, vertex);
                }
                path.push(PathElement::Close);
            }
        }
        if h > altitude {
            let span = (1. - altitude / h).sqrt();
            let margin = span * (0.87 + 0.08 * (39. * t + altitude).cos() + 0.06 * (96. * t).sin());
            let middle = valley(t);
            let near = middle + margin;
            let far = middle - margin;
            path.extend([
                PathElement::Line,
                point(project(t, if wall { near } else { far }, altitude)),
            ]);
            reverse.push(point(project(
                t,
                near,
                if wall { altitude - 0.1 } else { altitude },
            )));
        }
        previous = h;
    }
    path
}

fn append(points: &mut Vec<PathElement>, i: usize, point: PathElement) {
    if i > 0 {
        points.push(PathElement::Line);
    }
    points.push(point);
}

const BANDS: [(i32, i32, i32); 10] = [
    (255, 192, 57),
    (241, 136, 46),
    (213, 104, 43),
    (176, 102, 66),
    (150, 112, 92),
    (125, 122, 113),
    (97, 112, 124),
    (77, 95, 113),
    (64, 78, 100),
    (48, 57, 78),
];

#[helpers]
impl Panel {
    pub fn split_sizes(split: f64) -> Vec<Option<Size>> {
        vec![Some(Size::Pixels(split.into())), None]
    }

    pub fn frequency(knob: f64) -> String {
        format!("{:.2} Hz", hz(knob))
    }

    pub fn trace(a: f64, b: f64, difference: f64, channel: usize) -> Vec<PathElement> {
        let mut out = Vec::with_capacity(481);
        for i in 0..=240 {
            let t = i as f64 / 240.;
            let y = 50. - 23.5 * signal(t, a, b, difference, channel);
            append(
                &mut out,
                i,
                PathElement::Point(Size::Percent((100. * t).into()), Size::Percent(y.into())),
            );
        }
        out
    }

    pub fn band(index: usize) -> Color {
        let (r, g, b) = BANDS[index];
        Color::rgba(r.into(), g.into(), b.into(), 191.into())
    }

    pub fn side(index: usize) -> Color {
        let (r, g, b) = BANDS[index];
        Color::rgba(
            (r * 45 / 100).into(),
            (g * 42 / 100).into(),
            (b * 48 / 100).into(),
            239.into(),
        )
    }

    pub fn peak(a: f64, b: f64, difference: f64) -> String {
        format!("{:.0} m", summit(a, b, difference).1 * 2000.)
    }

    pub fn probe(a: f64, b: f64, difference: f64, horizontal: bool) -> f64 {
        let (t, h) = summit(a, b, difference);
        let (x, y) = project(t, valley(t), h);
        if horizontal {
            x
        } else {
            y
        }
    }

    pub fn contour(a: f64, b: f64, difference: f64, index: usize) -> Vec<PathElement> {
        terrace(a, b, difference, index, false)
    }

    pub fn wall(a: f64, b: f64, difference: f64, index: usize) -> Vec<PathElement> {
        terrace(a, b, difference, index, true)
    }

    pub fn survey() -> Vec<PathElement> {
        let mut grid = Vec::with_capacity(2600);
        let mut dash = |x: f64, y: f64, dx: f64, dy: f64| {
            grid.extend([point((x, y)), PathElement::Line, point((x + dx, y + dy))]);
        };
        for row in 0..5 {
            for i in 0..92 {
                dash(76. + i as f64 * 17., 640. + row as f64 * 90., 5., 0.);
            }
        }
        for col in 0..12 {
            for i in 0..23 {
                dash(108. + col as f64 * 136., 623. + i as f64 * 17., 0., 5.);
            }
        }
        grid
    }

    pub fn measure(gap: f64) -> String {
        format!("{gap:.0}")
    }

    pub fn guides(hatch: bool) -> Vec<PathElement> {
        let mut out = Vec::new();
        let p =
            |x: f64, y: f64| PathElement::Point(Size::Percent(x.into()), Size::Percent(y.into()));
        if hatch {
            for i in 0..=38 {
                let x = i as f64 * 2.55;
                out.extend([p(x, 100.), PathElement::Line, p(x + 2.1, 0.)]);
            }
        } else {
            for i in 0..=24 {
                let x = i as f64 * 100. / 24.;
                out.extend([p(x, 0.), PathElement::Line, p(x, 100.)]);
            }
            for j in 0..=10 {
                let y = j as f64 * 10.;
                out.extend([p(0., y), PathElement::Line, p(100., y)]);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching_generators_cancel_in_difference_and_reinforce_in_sum() {
        for i in 0..=240 {
            let t = i as f64 / 240.;
            assert_eq!(signal(t, 0.5, 0.5, 1., 2), 0.);
            assert_eq!(signal(t, 0.5, 0.5, 0., 2), 2. * signal(t, 0.5, 0.5, 0., 0));
        }
        assert!(Panel::contour(0.5, 0.5, 1., 0).is_empty());
        assert!(!Panel::contour(0.5, 0.5, 0., 0).is_empty());
    }
}
