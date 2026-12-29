use super::paper;
use pax_kit::pax_engine::pax_runtime::{
    scene_geometry::CanvasGeometry, BaseInstance, ExpandedNode, InstanceFlags, InstanceNode,
    InstantiationArgs, RuntimeContext,
};
use pax_kit::pax_std::common::begin_bounded_canvas_node;
use pax_kit::*;
use std::rc::Rc;

#[pax]
#[derive(PartialEq)]
pub struct PaperVertex {
    pub x: f64,
    pub y: f64,
}

impl From<(f64, f64)> for PaperVertex {
    fn from((x, y): (f64, f64)) -> Self {
        Self { x, y }
    }
}

impl PaperVertex {
    fn point(&self) -> kurbo::Point {
        kurbo::Point::new(self.x, self.y)
    }
}

#[pax]
#[derive(PartialEq)]
pub struct PaperFace {
    pub outline: Vec<PaperVertex>,
    pub cubic: bool,
    pub fill: Color,
    pub edge: Color,
}

impl PaperFace {
    pub(super) fn polygon(points: impl IntoIterator<Item = (f64, f64)>, fill: Color) -> Self {
        Self::new(
            points.into_iter().map(PaperVertex::from).collect(),
            false,
            fill,
        )
    }

    pub(super) fn new(outline: Vec<PaperVertex>, cubic: bool, fill: Color) -> Self {
        let [r, g, b, a] = fill.to_rgba_0_1();
        let edge = Color::from_rgba_0_1([r * 0.955, g * 0.955, b * 0.955, a]);
        Self {
            outline,
            cubic,
            fill,
            edge,
        }
    }

    fn path(&self) -> kurbo::BezPath {
        let mut path = kurbo::BezPath::new();
        if let Some((start, rest)) = self.outline.split_first() {
            path.move_to(start.point());
            if self.cubic {
                // Eye contours store two controls and an endpoint per arc.
                for arc in rest.chunks_exact(3) {
                    path.curve_to(arc[0].point(), arc[1].point(), arc[2].point());
                }
            } else {
                for vertex in rest {
                    path.line_to(vertex.point());
                }
            }
            path.close_path();
        }
        path
    }
}

#[pax]
#[derive(PartialEq)]
pub struct Pellet {
    pub x: f64,
    pub y: f64,
    pub ripple: f64,
    pub size: f64,
}

#[pax]
#[derive(PartialEq)]
pub struct Stationery {
    pub swimming: bool,
    pub food: Vec<Pellet>,
    pub front: Vec<PaperFace>,
    pub back: Vec<PaperFace>,
    pub opening: Vec<PathElement>,
    pub seal_y: f64,
    pub seal_pitch: f64,
    pub card_y: f64,
    pub shadow_x: f64,
    pub shadow_y: f64,
    pub shadow_size: f64,
    pub shadow_opacity: f64,
    pub floor: f64,
    pub wave: f64,
    pub wall: f64,
    pub coral: f64,
    pub coral_size: f64,
    pub tank_width: f64,
    pub tank_height: f64,
    pub urchin: f64,
    pub urchin_size: f64,
    pub crab: f64,
    pub crab_x: f64,
    pub crab_y: f64,
    pub radius: f64,
    pub stride: f64,
    pub yaw: f64,
    pub drive: f64,
    pub pinch: f64,
}

// A fold changes every face at once. Keep one retained drawing on each
// side of the masked card, even as the number of visible panels changes.
#[pax]
#[primitive("pax_website::open_source_section::paper_faces::PaperFacesInstance")]
pub struct PaperFaces {
    pub faces: Property<Vec<PaperFace>>,
}

const SEAM: f64 = 0.65;

pub struct PaperFacesInstance {
    base: BaseInstance,
}

impl InstanceNode for PaperFacesInstance {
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
        f.debug_struct("PaperFaces").finish()
    }

    fn handle_mount(self: Rc<Self>, node: &Rc<ExpandedNode>, ctx: &Rc<RuntimeContext>) {
        let mut deps = node.canvas_placement_dependencies();
        deps.extend([
            node.with_properties_unwrapped(|p: &mut PaperFaces| p.faces.local().untyped()),
            node.computed_opacity.untyped(),
            node.computed_opacity_scopes.untyped(),
        ]);
        let node_ref = Rc::downgrade(node);
        let ctx = Rc::downgrade(ctx);
        node.changed_listener.replace_with(LocalProperty::computed(
            move || {
                if let (Some(node), Some(ctx)) = (node_ref.upgrade(), ctx.upgrade()) {
                    ctx.mark_canvas_node_dirty(node.id);
                    ctx.set_canvas_dirty(node.occlusion.get().render_layer_id);
                }
            },
            &deps,
        ));
    }

    fn geometry_is_scroller_local(&self) -> bool {
        true
    }

    fn canvas_geometry_is_local(&self) -> bool {
        true
    }

    fn may_supply_clip(&self) -> bool {
        false
    }

    fn property_requires_input_recompute(&self, _: &str) -> bool {
        false
    }

    // The pocket mask already clips the card and native text to the opening.
    fn property_requires_occlusion_recompute(&self, _: &str) -> bool {
        false
    }

    fn prepare_canvas_geometry(&self, node: &ExpandedNode) -> CanvasGeometry {
        let bounds = node.with_properties_unwrapped(|p: &mut PaperFaces| {
            p.faces.local().read(|faces| {
                faces
                    .iter()
                    .flat_map(|face| &face.outline)
                    .map(PaperVertex::point)
                    .map(|pt| kurbo::Rect::from_points(pt, pt))
                    .reduce(|a, b| a.union(b))
                    .map(|r| r.inflate(SEAM, SEAM))
                    .unwrap_or(kurbo::Rect::ZERO)
            })
        });
        CanvasGeometry {
            local_bounds: Some(bounds),
            path: None,
        }
    }

    fn render(&self, node: &ExpandedNode, ctx: &Rc<RuntimeContext>, rc: &mut dyn RenderContext) {
        if !ctx.is_canvas_node_dirty(&node.id) {
            return;
        }
        let Some(scope) = begin_bounded_canvas_node(rc, node, ctx) else {
            return;
        };
        let layer = scope.layer_id;
        rc.save(layer);
        scope.apply_transform(rc);
        node.with_properties_unwrapped(|p: &mut PaperFaces| {
            p.faces.local().read(|faces| {
                // Faces are authored nearest first, like siblings in a template.
                for face in faces.iter().rev() {
                    let path = face.path();
                    let stroke = ResolvedStroke {
                        paint: Paint::Solid(face.edge.clone()),
                        material: ResolvedMaterial::Unlit,
                        width: Size::Pixels(SEAM.into()),
                        opacity: Default::default(),
                        cap: StrokeCap::default(),
                        join: StrokeJoin::Round,
                    };
                    rc.fill_with_material_and_opacity(
                        layer,
                        path.clone(),
                        &Paint::Solid(face.fill.clone()),
                        &ResolvedMaterial::Unlit,
                        scope.paint_opacity,
                    );
                    rc.stroke_with_material_and_opacity(
                        layer,
                        path,
                        &stroke,
                        &stroke.material,
                        scope.paint_opacity,
                    );
                }
            });
        });
        rc.restore(layer);
        if rc.end_node(layer, scope.node_id) {
            ctx.clear_canvas_node_dirty(&node.id);
        }
    }
}

pub(super) fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

fn outline(points: impl IntoIterator<Item = (f64, f64)>) -> Vec<PathElement> {
    let mut path = Vec::new();
    for (x, y) in points {
        if !path.is_empty() {
            path.push(PathElement::Line);
        }
        path.push(PathElement::Point(
            Size::Pixels(x.into()),
            Size::Pixels(y.into()),
        ));
    }
    path.push(PathElement::Close);
    path
}

// The card and its text must clear the same pocket. Trace the upper edges of
// the two gussets and bottom flap, then clip against the turning lid.
pub(super) fn opening(
    p: f64,
    w: f64,
    h: f64,
    panel: f64,
    pocket: f64,
    envelope_y: f64,
) -> Vec<PathElement> {
    if p >= paper::RELEASE {
        return outline([(0., 0.), (w, 0.), (w, h), (0., h)]);
    }
    if p <= 0.01 {
        return outline([(0., 0.), (1., 0.), (1., 1.), (0., 1.)]);
    }
    let half = panel / 2.;
    let mid = w / 2.;
    let top = envelope_y - pocket / 2.;
    let seam = (panel - pocket).max(0.) / 2.;
    let lid = -paper::lid_angle(p).cos();
    let upper = |x: f64| {
        if lid > 0. {
            top + lid * (half - x.abs())
        } else {
            0.
        }
    };
    let tip = top + pocket - half;
    let cross = (half - pocket / (1. + lid.max(0.))).max(0.);
    outline([
        (mid - half, upper(half)),
        (mid, upper(0.)),
        (mid + half, upper(half)),
        (mid + half, top),
        (mid + seam, tip + seam),
        (mid + cross, tip + cross),
        (mid, tip.max(upper(0.))),
        (mid - cross, tip + cross),
        (mid - seam, tip + seam),
        (mid - half, top),
    ])
}
