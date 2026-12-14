use kurbo::{Affine, CubicBez, ParamCurve, ParamCurveArclen, Point};
use pax_kit::{PathElement, Size};

mod strokes;

pub(super) const PEN_STARTS: [f64; 3] = [0.22, 0.415, 0.705];

// Each pair describes the opposite edges of a pointed pen. Advancing the
// two curves together preserves a calligrapher's pressure changes, including
// a hairline crossing its own downstroke without revealing the whole loop.
type Pair = [i16; 4];
type Stroke = &'static [Pair];

struct Segment {
    a: CubicBez,
    b: CubicBez,
    length: f64,
}

struct Word {
    strokes: Vec<Vec<Segment>>,
    length: f64,
}

impl Word {
    fn new(data: &[Stroke]) -> Self {
        let mut length = 0.;
        let strokes = data
            .iter()
            .map(|stroke| {
                assert_eq!(stroke.len() % 3, 1);
                stroke
                    .windows(4)
                    .step_by(3)
                    .map(|points| {
                        let edge = |i: usize| {
                            let pair = |p: &Pair| Point::new(p[i] as f64, p[i + 1] as f64);
                            CubicBez::new(
                                pair(&points[0]),
                                pair(&points[1]),
                                pair(&points[2]),
                                pair(&points[3]),
                            )
                        };
                        let a = edge(0);
                        let b = edge(2);
                        let distance = (a.arclen(0.5) + b.arclen(0.5)) * 0.5;
                        length += distance;
                        Segment {
                            a,
                            b,
                            length: distance,
                        }
                    })
                    .collect()
            })
            .collect();
        Self { strokes, length }
    }

    fn draw(&self, out: &mut Vec<PathElement>, progress: f64, map: impl Fn(Point) -> (Size, Size)) {
        let mut remaining = self.length * progress.clamp(0., 1.);
        let point = |p| {
            let (x, y) = map(p);
            PathElement::Point(x, y)
        };
        let curve = |a, b| {
            let (x0, y0) = map(a);
            let (x1, y1) = map(b);
            PathElement::Cubic(x0, y0, x1, y1)
        };
        for stroke in &self.strokes {
            if remaining <= 0.0001 {
                break;
            }
            out.push(point(stroke[0].a.p0));
            let mut tip = 0;
            let mut far = stroke[0].b;
            for (index, segment) in stroke.iter().enumerate() {
                tip = index;
                let fraction = (remaining / segment.length).min(1.);
                let near = segment.a.subsegment(0.0..fraction);
                far = segment.b.subsegment(0.0..fraction);
                out.push(curve(near.p1, near.p2));
                out.push(point(near.p3));
                remaining -= segment.length;
                if remaining <= 0.0001 {
                    break;
                }
            }
            out.push(PathElement::Line);
            out.push(point(far.p3));
            out.push(curve(far.p2, far.p1));
            out.push(point(far.p0));
            for segment in stroke[..tip].iter().rev() {
                out.push(curve(segment.b.p2, segment.b.p1));
                out.push(point(segment.b.p0));
            }
            out.push(PathElement::Close);
        }
    }
}

pub(super) struct Pen {
    intro: Word,
    creative: Word,
    toolkit: Word,
    toolkit_portrait: Word,
}

impl Pen {
    pub fn new() -> Self {
        Self {
            intro: Word::new(strokes::INTRO),
            creative: Word::new(strokes::CREATIVE),
            toolkit: Word::new(strokes::TOOLKIT),
            toolkit_portrait: Word::new(strokes::TOOLKIT_PORTRAIT),
        }
    }

    pub fn draw(&self, t: f64, portrait: bool, (w, h): (f64, f64)) -> Vec<PathElement> {
        let mut out = Vec::new();
        if t <= PEN_STARTS[0] || w <= 0. || h <= 0. {
            return out;
        }
        let fit = if portrait {
            (w / 930.).min(h / 1350.)
        } else {
            (w / 1800.).min(h / 900.)
        };
        let mut draw = |word: &Word, start: f64, end: f64, placement: Affine| {
            word.draw(&mut out, (t - start) / (end - start), |p| {
                let Point { x, y } = placement * p;
                (
                    Size::Pixels((w * 0.5 + fit * x).into()),
                    Size::Pixels((h * 0.5 + fit * y).into()),
                )
            });
        };
        let (intro, creative, toolkit, last_word) = if portrait {
            let line = |cx: f64, cy: f64, y, scale| {
                Affine::translate((0., y)) * Affine::scale(scale) * Affine::translate((-cx, -cy))
            };
            (
                line(545., 378., -339., 1.26),
                line(455., 497., -85., 0.82),
                line(1252., 500., 186., 0.83),
                &self.toolkit_portrait,
            )
        } else {
            // The T's crossbar sits in the overlap of the violet and rose
            // deposits in wash.wgsl. Leave paint above it when moving this line.
            let main = Affine::translate((0., -177.))
                * Affine::scale_non_uniform(0.81, 0.865)
                * Affine::translate((-850., -390.));
            // Keep the M joined to the loop of the C while scaling only the main line.
            let join = main * Point::new(344., 372.);
            let intro = Affine::translate(join.to_vec2())
                * Affine::scale_non_uniform(0.89, 0.95)
                * Affine::translate((-333., -390.));
            (intro, main, main, &self.toolkit)
        };
        draw(&self.intro, PEN_STARTS[0], 0.405, intro);
        draw(&self.creative, PEN_STARTS[1], 0.695, creative);
        draw(last_word, PEN_STARTS[2], 0.977, toolkit);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::{Line, ParamCurveArea};

    #[test]
    fn overlapping_strokes_have_the_same_winding() {
        // Opposite winding would put the paint back at a crossing, especially
        // where the initial flourish of the M meets the loop of the C.
        let pen = Pen::new();
        for word in [pen.intro, pen.creative, pen.toolkit, pen.toolkit_portrait] {
            for stroke in word.strokes {
                let start = stroke.first().unwrap();
                let end = stroke.last().unwrap();
                let edges: f64 = stroke
                    .iter()
                    .map(|s| s.a.signed_area() - s.b.signed_area())
                    .sum();
                let caps = Line::new(end.a.p3, end.b.p3).signed_area()
                    + Line::new(start.b.p0, start.a.p0).signed_area();
                assert!(edges + caps > 0., "stroke starting at {:?}", start.a.p0);
            }
        }
    }

    #[test]
    fn seeking_across_pen_lifts_reconstructs_the_same_drawing() {
        let pen = Pen::new();
        for (portrait, bounds) in [(false, (1440., 720.)), (true, (390., 566.))] {
            let draw = |t| pen.draw(t, portrait, bounds);
            assert!(draw(0.22).is_empty());
            let half = draw(0.56);
            let intro = draw(0.41);
            let creative = draw(0.70);
            let flourish = draw(0.95);
            let all = draw(1.);
            assert!(!intro.is_empty());
            assert!(half.starts_with(&intro));
            assert!(creative.len() > half.len());
            assert!(flourish.starts_with(&creative));
            assert_ne!(flourish, all);
            assert_eq!(draw(0.95), flourish);
            assert!(all.starts_with(&creative));
            assert_eq!(draw(0.56), half);
            assert_eq!(draw(1.2), all);
            assert_eq!(draw(0.), Vec::new());
        }
    }

    #[test]
    fn the_pen_always_leaves_closed_ribbons() {
        let pen = Pen::new();
        let mut previous = 0;
        for frame in 0..=300 {
            let elements = pen.draw(frame as f64 / 300., false, (1800., 900.));
            let strokes = elements
                .iter()
                .filter(|e| matches!(e, PathElement::Close))
                .count();
            let tips = elements
                .iter()
                .filter(|e| matches!(e, PathElement::Line))
                .count();
            assert_eq!(strokes, tips);
            assert!(strokes >= previous);
            previous = strokes;
        }
        assert_eq!(
            previous,
            strokes::INTRO.len() + strokes::CREATIVE.len() + strokes::TOOLKIT.len()
        );
    }
}
