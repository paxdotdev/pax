use kurbo::{BezPath, CubicBez, ParamCurve, ParamCurveArclen, PathEl, Point, Shape};
use pax_kit::pax_engine::pax_runtime::{
    BaseInstance, ExpandedNode, InstanceFlags, InstanceNode, InstantiationArgs,
};
use pax_kit::*;
use std::rc::Rc;

#[pax]
#[file("art.pax")]
pub struct Art {
    pub frame: Property<f64>,
    pub flourish: Property<f64>,
    pub stop: Property<f64>,
    pub type_mask: Property<Vec<PathElement>>,
    pub pen: Property<Vec<PathElement>>,
}

impl Art {
    pub fn mount(&mut self, _: &NodeContext) {
        let mut letters = Vec::new();
        for line in include_str!("art_type.path").lines() {
            append(
                &mut letters,
                &BezPath::from_svg(line).expect("traced title"),
            );
        }
        self.type_mask.set(letters);

        let frame = self.frame.local();
        let flourish = self.flourish.local();
        let deps = [frame.untyped(), flourish.untyped()];
        let pen = script();
        self.pen.replace_with(LocalProperty::computed(
            move || {
                let mut mask = Vec::new();
                for stroke in &pen {
                    stroke.draw(&mut mask, frame.get(), flourish.get());
                }
                mask
            },
            &deps,
        ));
    }
}

fn append(out: &mut Vec<PathElement>, path: &BezPath) {
    let x = |p: Point| Size::Percent((p.x * 100.0 / 1672.).into());
    let y = |p: Point| Size::Percent((p.y * 100.0 / 940.).into());
    let point = |p| PathElement::Point(x(p), y(p));
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => out.push(point(p)),
            PathEl::LineTo(p) => out.extend([PathElement::Line, point(p)]),
            PathEl::QuadTo(a, p) => out.extend([PathElement::Quadratic(x(a), y(a)), point(p)]),
            PathEl::CurveTo(a, b, p) => {
                out.extend([PathElement::Cubic(x(a), y(a), x(b), y(b)), point(p)])
            }
            PathEl::ClosePath => out.push(PathElement::Close),
        }
    }
}

// Use the website's paired pen-edge construction to taper every stroke. Drawing
// a prefix of both curves keeps the nib closed even at a self-intersection.
struct Stroke {
    start: f64,
    end: f64,
    edges: Vec<(CubicBez, CubicBez, f64)>,
    scrub: bool,
}

impl Stroke {
    fn new(start: f64, end: f64, points: &[[i16; 4]]) -> Self {
        assert_eq!(points.len() % 3, 1);
        let edges = points
            .windows(4)
            .step_by(3)
            .map(|p| {
                let side = |i: usize| {
                    let point = |j: usize| Point::new(p[j][i] as f64, p[j][i + 1] as f64);
                    CubicBez::new(point(0), point(1), point(2), point(3))
                };
                let a = side(0);
                let b = side(2);
                (a, b, (a.arclen(0.3) + b.arclen(0.3)) / 2.)
            })
            .collect();
        Self {
            start,
            end,
            edges,
            scrub: false,
        }
    }

    fn draw(&self, out: &mut Vec<PathElement>, frame: f64, flourish: f64) {
        let time = ((frame - self.start) / (self.end - self.start)).clamp(0., 1.);
        let mut length = self.edges.iter().map(|(_, _, d)| d).sum::<f64>() * time;
        if self.scrub {
            length *= flourish.clamp(0., 1.);
        }
        if length <= 0. {
            return;
        }
        let mut path = BezPath::new();
        path.move_to(self.edges[0].0.p0);
        for (i, (near, far, distance)) in self.edges.iter().enumerate() {
            let t = (length / distance).min(1.);
            let a = near.subsegment(0.0..t);
            path.curve_to(a.p1, a.p2, a.p3);
            length -= distance;
            if length <= 1e-6 || i + 1 == self.edges.len() {
                let b = far.subsegment(0.0..t);
                path.line_to(b.p3);
                path.curve_to(b.p2, b.p1, b.p0);
                for (_, b, _) in self.edges[..i].iter().rev() {
                    path.curve_to(b.p2, b.p1, b.p0);
                }
                path.close_path();
                break;
            }
        }
        if path.area() < 0. {
            path = path.reverse_subpaths();
        }
        append(out, &path);
    }
}

#[rustfmt::skip]
fn script() -> Vec<Stroke> {
    vec![
        // A, first upstroke from its left loop.
        Stroke::new(65., 105., &[
            [531,637,531,636],
            [598,609,586,610],[540,535,524,541],[396,558,399,561],
            [177,589,208,613],[135,839,143,834],[349,834,345,831],
            [604,829,541,831],[674,491,700,477],[911,377,910,376],
        ]),
        // The swelled stem and rising exit.
        Stroke::new(98., 123., &[
            [1023,345,1023,346],
            [883,319,930,332],[702,682,765,653],[796,682,830,653],
            [842,682,854,653],[932,568,916,582],[969,518,965,516],
        ]),
        Stroke::new(102., 132., &[
            [632,612,632,613],
            [455,763,465,772],[277,618,282,617],[466,498,464,491],
            [616,414,608,403],[808,617,823,606],[905,523,904,522],
        ]),
        // r
        Stroke::new(122., 148., &[
            [972,478,971,477],
            [956,478,987,474],[935,516,982,492],[973,526,974,504],
            [1001,533,966,525],[986,554,1030,511],[966,584,1012,559],
            [902,661,1000,587],[963,726,908,752],[1078,544,1078,537],
        ]),
        // t and its crossbar
        Stroke::new(139., 158., &[
            [1143,418,1182,402],
            [1109,470,1145,474],[1017,611,1068,603],[1058,647,1092,626],
            [1092,678,1112,645],[1155,629,1160,604],[1184,570,1181,568],
        ]),
        Stroke::new(155., 166., &[
            [1040,498,1040,498],
            [1096,442,1083,460],[1223,492,1220,508],[1254,445,1254,445],
        ]),
        // A's final hairline is the only part controlled by the closing rail.
        Stroke { scrub: true, ..Stroke::new(155., 194., &[
            [335,834,335,834],
            [557,900,550,903],[990,651,990,657],[1340,654,1340,660],
            [1565,655,1561,661],[1541,799,1536,797],[1430,813,1430,813],
        ]) },
    ]
}

// Pigment uses the Confluence fixture's paper and bloom equations. Each
// reservoir has its own absorption window, independent of pen travel.
#[pax]
#[primitive("pax_film::art::FilmWashInstance")]
pub struct FilmWash {
    pub frame: Property<f64>,
}

static PROGRAM: ShaderProgram = ShaderProgram {
    label: "FilmWash",
    passes: &[ShaderPass {
        label: "Pigment",
        source: include_str!("art_wash.wgsl"),
        parameters: &[
            ShaderParameter {
                name: "extent",
                ty: ShaderParameterType::Vec2,
            },
            ShaderParameter {
                name: "frame",
                ty: ShaderParameterType::Float,
            },
        ],
        inputs: [ShaderInput::Subtree; 2],
        downsample: 1,
    }],
};

pub struct FilmWashInstance {
    base: BaseInstance,
}

impl InstanceNode for FilmWashInstance {
    fn instantiate(args: InstantiationArgs) -> Rc<Self> {
        Rc::new(Self {
            base: BaseInstance::new(
                args,
                InstanceFlags {
                    invisible_to_slot: false,
                    invisible_to_raycasting: true,
                    layer: Layer::Canvas,
                    is_component: false,
                    is_slot: false,
                },
            ),
        })
    }
    fn base(&self) -> &BaseInstance {
        &self.base
    }
    fn resolve_debug(
        &self,
        f: &mut std::fmt::Formatter,
        _: Option<&ExpandedNode>,
    ) -> std::fmt::Result {
        f.debug_struct("FilmWash").finish()
    }
    fn shader_effect(&self, node: &ExpandedNode) -> Option<ShaderEffect> {
        let (w, h) = node.presentation_transform_and_bounds.get().bounds;
        let frame = node.with_properties_unwrapped(|p: &mut FilmWash| p.frame.get());
        Some(ShaderEffect {
            program: &PROGRAM,
            parameters: vec![vec![
                ShaderValue::Vec2([w as f32, h as f32]),
                ShaderValue::Float(frame as f32),
            ]],
            outset: 0.,
            lighting: None,
        })
    }
    fn property_requires_occlusion_recompute(&self, _: &str) -> bool {
        false
    }
}
