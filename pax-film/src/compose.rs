use kurbo::{BezPath, PathEl, Point};
use pax_kit::*;

#[pax]
#[file("compose.pax")]
pub struct Compose {
    pub divide: Property<f64>,
    pub caption: Property<f64>,
    pub frame: Property<f64>,
}

#[pax]
#[file("drawing.pax")]
pub struct Drawing {
    pub frame: Property<f64>,
    pub two: Property<Vec<PathElement>>,
    pub three: Property<Vec<PathElement>>,
    pub bowl: Property<Vec<PathElement>>,
    pub letter: Property<Vec<PathElement>>,
    pub trace: Property<f64>,
    pub pull: Property<f64>,
    pub guide: Property<f64>,
    pub slot: Property<f64>,
    pub tilt: Property<f64>,
    pub depth: Property<f64>,
    pub swing: Property<f64>,
    pub aim: Property<f64>,
    pub pen_x: Property<f64>,
    pub pen_y: Property<f64>,
    pub first: Property<f64>,
    pub last: Property<f64>,
}

impl Drawing {
    pub fn mount(&mut self, _: &NodeContext) {
        self.two.set(outline("M13 212 C13 92 104 6 247 6 C399 6 480 86 480 196 C480 288 411 347 315 411 L202 484 L487 484 L487 588 L12 588 L12 487 L251 311 C315 264 350 235 350 189 C350 142 312 111 247 111 C182 111 144 146 144 212 Z"));
        self.three.set(outline("M14 174 C29 63 119 6 248 6 C385 6 472 67 472 167 C472 226 438 271 380 291 C453 305 492 351 492 423 C492 527 394 595 249 595 C105 595 19 540 5 415 L141 415 C146 461 182 489 247 489 C317 489 357 463 357 413 C357 368 319 344 246 344 L190 344 L190 245 L249 245 C307 245 342 221 342 178 C342 136 310 111 247 111 C190 111 154 132 145 174 Z"));
        let outer = "M0 588 L0 13 L227 13 C421 13 522 125 522 300.5 C522 476 421 588 227 588 Z";
        self.bowl.set(outline(outer));
        self.letter.set(outline(&format!(
            "{outer} M137 479 C303 479 380 424 380 300.5 C380 177 303 122 137 122 Z"
        )));
    }
}

#[pax]
#[file("effects.pax")]
pub struct Effects {
    pub frame: Property<f64>,
    pub water: Property<Vec<PathElement>>,
    pub foil: Property<Vec<PathElement>>,
    pub beam: Property<Vec<PathElement>>,
    pub lead: Property<Vec<PathElement>>,
    pub sweep: Property<f64>,
}

impl Effects {
    pub fn mount(&mut self, _: &NodeContext) {
        let mut lines = include_str!("studio_type.path").lines().map(outline);
        self.water.set(lines.next().unwrap());
        self.foil.set(lines.next().unwrap());
        self.beam.set(lines.next().unwrap());
        self.lead.set(lines.next().unwrap());
    }
}

// Studio artwork uses stage pixels so tangents, type and camera marks share a grid.
fn outline(data: &str) -> Vec<PathElement> {
    let size = |v: f64| Size::Pixels(v.into());
    let point = |p: Point| PathElement::Point(size(p.x), size(p.y));
    let mut out = Vec::new();
    for e in BezPath::from_svg(data).expect("studio vector").elements() {
        match *e {
            PathEl::MoveTo(p) => out.push(point(p)),
            PathEl::LineTo(p) => out.extend([PathElement::Line, point(p)]),
            PathEl::QuadTo(a, p) => {
                out.extend([PathElement::Quadratic(size(a.x), size(a.y)), point(p)])
            }
            PathEl::CurveTo(a, b, p) => out.extend([
                PathElement::Cubic(size(a.x), size(a.y), size(b.x), size(b.y)),
                point(p),
            ]),
            PathEl::ClosePath => out.push(PathElement::Close),
        }
    }
    out
}

#[pax]
#[file("type_specimen.pax")]
pub struct TypeSpecimen {
    pub frame: Property<f64>,
    pub select: Property<f64>,
    pub spread: Property<f64>,
    pub kanji: Property<f64>,
    pub rtl: Property<f64>,
    pub globe: Property<f64>,
    pub pointer: Property<f64>,
    pub voice: Property<f64>,
    pub accent: Property<f64>,
    pub web: Property<f64>,
}

#[pax]
#[file("survey.pax")]
pub struct Survey {
    pub frame: Property<f64>,
    pub ring: Property<f64>,
}
