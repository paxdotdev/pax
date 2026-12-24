use crate::{core::render_source, Ellipse, Group, Path, Rectangle};
use pax_engine::{
    api::{Depth, Fill, Layer, LocalProperty, Paint, Property, RenderContext, ResolvedMaterial},
    pax,
};
use pax_runtime::{
    api as pax_runtime_api, BaseInstance, ExpandedNode, InstanceFlags, InstanceNode,
    InstantiationArgs, RuntimeContext,
};
use pax_runtime_api::mesh3::TriangleMesh;
use pax_runtime_api::{
    math::{Generic, Transform3, Vector3},
    mesh3::{
        extrusion::{extrude, validate_profile, ExtrusionSection},
        OpaqueMeshPaint, PosedMesh, SectionLinearGradient,
    },
    use_RefCell,
};
use std::{
    cell::Cell,
    collections::HashMap,
    rc::{Rc, Weak},
};

mod body;
mod path;
use body::ExtrudedBody;
use path::PathSection;
use_RefCell!();

/// A sample along an extrusion's length. Scale is a positive multiplier around
/// each source leaf's center. Neighboring samples interpolate linearly.
#[pax]
#[engine_import_path("pax_engine")]
#[custom(Interpolatable)]
pub struct ExtrusionStop {
    /// Spatial progress from the start (0) to the end (1).
    pub t: f64,
    /// Uniform in-plane scale. The source outline has scale 1.
    pub scale: f64,
}

impl pax_runtime_api::Interpolatable for ExtrusionStop {
    fn interpolate(&self, other: &Self, t: f64) -> Self {
        Self {
            t: self.t.interpolate(&other.t, t),
            scale: self.scale.interpolate(&other.scale, t),
        }
    }
}

/// Sweeps opaque, filled cross-sections along local Z and closes both ends.
/// A filled ellipse makes a cylinder by default. Change the scale at successive
/// distances to make a column or a closed ceramic silhouette. An opaque solid color
/// or linear gradient covers the caps and continues down the walls. The paint scales
/// with each section before lighting. A single compound `Path` can supply cutouts,
/// islands and concave edges. Its contours scale together about the leaf layout center.
/// Bind its `elements` property. A path sweep can generate up to 262,144 vertices
/// and 262,144 triangles. Simplify the path or use fewer stops if it exceeds either limit.
/// Requires the GPU renderer and the 3d feature.
#[pax]
#[custom(Default)]
#[engine_import_path("pax_engine")]
#[primitive("pax_std::drawing::extruder::ExtruderInstance")]
#[pax_document(children)]
pub struct Extruder {
    /// Signed offset of the first section along local Z. Defaults to 0px.
    pub start: Property<Depth>,
    /// Signed offset of the last section along local Z. Defaults to 100px.
    pub end: Property<Depth>,
    /// Two to sixteen strictly increasing stops from t=0 to t=1. Defaults to scale 1 throughout.
    pub profile: Property<Vec<ExtrusionStop>>,
}

impl Default for Extruder {
    fn default() -> Self {
        Self {
            start: Property::new(Depth::from(0.)),
            end: Property::new(Depth::from(100.)),
            profile: Property::new(vec![
                ExtrusionStop { t: 0., scale: 1. },
                ExtrusionStop { t: 1., scale: 1. },
            ]),
        }
    }
}

type Matrix = Transform3<Generic>;
type SourceResult<T> = Result<T, &'static str>;

#[derive(Clone)]
enum SectionKind {
    Primitive(ExtrusionSection),
    Path(Rc<PathSection>),
}

impl PartialEq for SectionKind {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Primitive(a), Self::Primitive(b)) => a == b,
            (Self::Path(a), Self::Path(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }
}

#[derive(Clone, PartialEq)]
struct Section {
    source: u32,
    kind: SectionKind,
    placement: Matrix,
    paint: OpaqueMeshPaint,
    material: ResolvedMaterial,
}

fn appearance(
    fills: &[Fill],
    strokes: bool,
    bounds: (f64, f64),
    paint_offset: [f64; 2],
) -> SourceResult<(OpaqueMeshPaint, ResolvedMaterial)> {
    if strokes {
        return Err("source strokes are unsupported");
    }
    let [fill] = fills else {
        return Err("source requires exactly one fill");
    };
    if fill.opacity.local().get().to_float_0_1() != 1. {
        return Err("source fill opacity must be one");
    }
    let paint = match fill.paint.local().get() {
        Paint::Solid(color) if color.to_rgba_0_1()[3] == 1. => color.into(),
        Paint::LinearGradient(g) => OpaqueMeshPaint::LinearGradient(Rc::new(
            SectionLinearGradient::resolve_with_offset(&g, bounds, paint_offset)
                .ok_or("source linear gradient requires a finite axis and at least two ordered opaque stops")?,
        )),
        _ => return Err("source requires an opaque solid color or linear gradient"),
    };
    Ok((paint, fill.material.local().get().resolve_in_graph()))
}

fn collect_sections(
    node: &ExpandedNode,
    parent: Matrix,
    previous_path: Option<(u32, &Rc<PathSection>)>,
    sections: &mut Vec<Section>,
) -> SourceResult<()> {
    let local = node.local_spatial_geometry().get();
    let transform = local.world_transform();
    if transform.try_as_2d().is_none() {
        return Err("source transforms must stay in the local XY plane");
    }
    let local_opacity = node.common_properties.borrow().borrow().opacity.get();
    if local_opacity.is_some_and(|o| o.to_float_0_1() != 1.) {
        return Err("source opacity must be one; fade the assembled Extruder instead");
    }
    let placement = parent * Matrix::new(transform.coeffs());
    if node
        .try_with_properties_unwrapped(|_: &mut Group| ())
        .is_some()
        || node
            .try_with_properties_unwrapped(
                |_: &mut pax_runtime::conditional::ConditionalProperties| (),
            )
            .is_some()
        || node
            .try_with_properties_unwrapped(|_: &mut pax_runtime::repeat::RepeatProperties| ())
            .is_some()
    {
        for child in node.children.get() {
            collect_sections(&child, placement, previous_path, sections)?;
        }
        return Ok(());
    }
    if !node
        .instance_node
        .borrow()
        .base()
        .get_instance_children()
        .borrow()
        .is_empty()
    {
        return Err("each source shape must be a leaf; place several shapes inside a Group");
    }
    let (w, h) = local.bounds;
    if ![w, h].iter().all(|v| v.is_finite() && *v > 0.) {
        return Err("source width and height must be finite and positive");
    }
    let mut bounds = kurbo::Rect::new(0., 0., w, h);
    let (kind, (paint, material)) = if let Some(result) =
        node.try_with_properties_unwrapped(|p: &mut Ellipse| {
            appearance(
                &p.fill.local().get(),
                !p.stroke.local().get().is_empty(),
                local.bounds,
                [0.; 2],
            )
        }) {
        (SectionKind::Primitive(ExtrusionSection::Ellipse), result?)
    } else if let Some(result) = node.try_with_properties_unwrapped(|p: &mut Rectangle| {
        let r = p.corner_radius.local().get().resolve_in_graph();
        if [r.top_left, r.top_right, r.bottom_left, r.bottom_right]
            .iter()
            .any(|&v| v != 0.)
        {
            return Err("source rectangles require square corners");
        }
        appearance(
            &p.fill.local().get(),
            !p.stroke.local().get().is_empty(),
            local.bounds,
            [0.; 2],
        )
    }) {
        (SectionKind::Primitive(ExtrusionSection::Rectangle), result?)
    } else if let Some(result) =
        node.try_with_properties_unwrapped(|p: &mut Path| -> SourceResult<_> {
            let previous = previous_path
                .filter(|(id, _)| *id == node.id.to_u32())
                .map(|(_, p)| p);
            let path = PathSection::resolve(p, local.bounds, previous)?;
            bounds = path.bounds;
            let paint = appearance(
                &p.fill.local().get(),
                !p.stroke.local().get().is_empty(),
                (bounds.width(), bounds.height()),
                path.paint_offset,
            )?;
            Ok((SectionKind::Path(path), paint))
        })
    {
        result?
    } else {
        return Err(
            "use filled Ellipse, Rectangle or Path leaves; place live controls beside the Extruder",
        );
    };
    let unit_to_leaf = Matrix::translate(Vector3::new(w * 0.5, h * 0.5, 0.))
        * Matrix::scale(Vector3::new(
            bounds.width() * 0.5,
            bounds.height() * 0.5,
            1.,
        ));
    sections.push(Section {
        source: node.id.to_u32(),
        kind,
        placement: placement * unit_to_leaf,
        paint,
        material,
    });
    Ok(())
}

struct Body {
    section: Section,
    local: Matrix,
    mesh: Rc<TriangleMesh>,
    pose: RefCell<Option<Rc<PosedMesh>>>,
}

impl Body {
    fn posed(&self, owner: &ExpandedNode) -> Option<Rc<PosedMesh>> {
        let world =
            Matrix::new(owner.spatial_geometry().get().world_transform().coeffs()) * self.local;
        if let Some(old) = self
            .pose
            .borrow()
            .as_ref()
            .filter(|p| p.transform == world.coeffs())
        {
            return Some(old.clone());
        }
        let current = self.mesh.posed(world.coeffs());
        self.pose.replace(current.clone());
        current
    }
}

fn validate_separation(sections: &[Section], scale: f64) -> SourceResult<()> {
    if sections.len() < 2 {
        return Ok(());
    }
    // A positive homothety of a convex centered section is nested in every
    // larger sample. Its largest ring therefore decides contact anywhere in the sweep.
    let outlines: Vec<_> = sections
        .iter()
        .map(|section| {
            let SectionKind::Primitive(kind) = section.kind else {
                return Err("use one compound Path per Extruder");
            };
            let polygon: Vec<_> = kind
                .outline()
                .map(|[x, y]| {
                    let [x, y, _, _] = section.placement.transform_homogeneous([
                        f64::from(x) * scale,
                        f64::from(y) * scale,
                        0.,
                        1.,
                    ]);
                    kurbo::Point::new(x, y)
                })
                .collect();
            let bounds = polygon
                .iter()
                .skip(1)
                .fold(kurbo::Rect::from_points(polygon[0], polygon[0]), |r, &p| {
                    r.union_pt(p)
                });
            Ok((polygon, bounds))
        })
        .collect::<SourceResult<_>>()?;
    let separated = outlines.iter().enumerate().all(|(i, (a, ar))| {
        outlines[..i].iter().all(|(b, br)| {
            if ar.x1 < br.x0 || br.x1 < ar.x0 || ar.y1 < br.y0 || br.y1 < ar.y0 {
                return true;
            }
            let separated = |p: &[kurbo::Point], q: &[kurbo::Point]| {
                p.iter().zip(p.iter().cycle().skip(1)).any(|(&u, &v)| {
                    let edge = v - u;
                    let axis = kurbo::Vec2::new(-edge.y, edge.x);
                    let support = |points: &[kurbo::Point]| {
                        points
                            .iter()
                            .map(|&x| (x - u).dot(axis))
                            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), d| {
                                (lo.min(d), hi.max(d))
                            })
                    };
                    let (l, r) = support(p);
                    let (x, y) = support(q);
                    r < x || y < l
                })
            };
            separated(a, b) || separated(b, a)
        })
    });
    separated
        .then_some(())
        .ok_or("source bodies must have a gap at every profile stop")
}

struct DrawChild {
    node: Rc<ExpandedNode>,
    body: Rc<RefCell<Rc<Body>>>,
}

#[derive(Default)]
struct Assembly {
    gpu: bool,
    stops: RefCell<Vec<[f32; 2]>>,
    // A dense outline can fit at two stops and exceed the budget at sixteen.
    // Keep its tessellation across that edit even while it has no drawable body.
    path_section: Cell<Option<(u32, Rc<PathSection>)>>,
    bodies: RefCell<Vec<Rc<Body>>>,
    children: RefCell<HashMap<u32, DrawChild>>,
    diagnostic: Cell<Option<&'static str>>,
}

impl Assembly {
    fn update(&self, node: &ExpandedNode) -> SourceResult<()> {
        let cached_path = self.path_section.take();
        if !self.gpu {
            return Err("requires the GPU renderer");
        }
        if !node.permits_opaque_mesh_content() {
            return Err("alpha masks on extruded content are unsupported");
        }
        let (start, end, mut stops) = node.with_properties_unwrapped(|p: &mut Extruder| {
            let profile = p.profile.local().get();
            if profile.first().is_none_or(|s| s.t != 0.) || profile.last().is_none_or(|s| s.t != 1.)
            {
                return Err("profile endpoints must be exactly t=0 and t=1");
            }
            Ok((
                p.start.local().get().to_float(),
                p.end.local().get().to_float(),
                profile
                    .iter()
                    .map(|s| [s.t as f32, s.scale as f32])
                    .collect::<Vec<_>>(),
            ))
        })?;
        if !(start as f32).is_finite() || !(end as f32).is_finite() || start == end {
            return Err("start and end must be distinct finite distances");
        }
        if start > end {
            stops.reverse();
            for s in &mut stops {
                s[0] = 1. - s[0];
            }
        }
        validate_profile(&stops)?;
        let old = self.bodies.borrow();
        let previous_path = cached_path.as_ref().map(|(id, path)| (*id, path));
        let mut sections = Vec::new();
        for child in node.sidecar_children.borrow().iter() {
            collect_sections(child, Matrix::identity(), previous_path, &mut sections)?;
        }
        if let [Section {
            source,
            kind: SectionKind::Path(path),
            ..
        }] = sections.as_slice()
        {
            self.path_section.set(Some((*source, path.clone())));
        }
        let depth = Matrix::new([
            1.,
            0.,
            0.,
            0.,
            0.,
            1.,
            0.,
            0.,
            0.,
            0.,
            (end / 2. - start / 2.).abs(),
            0.,
            0.,
            0.,
            start / 2. + end / 2.,
            1.,
        ]);
        let same_profile = *self.stops.borrow() == stops;
        let same_geometry = same_profile
            && old.len() == sections.len()
            && old.iter().zip(&sections).all(|(old, s)| {
                old.section.source == s.source
                    && old.section.kind == s.kind
                    && old.local == s.placement * depth
            });
        if same_geometry
            && old
                .iter()
                .zip(&sections)
                .all(|(b, s)| b.section.paint == s.paint && b.section.material == s.material)
        {
            return Ok(());
        }
        let widest = stops.iter().map(|s| f64::from(s[1])).fold(0., f64::max);
        if !same_geometry {
            validate_separation(&sections, widest)?;
        }
        let mut new = Vec::with_capacity(sections.len());
        let by_source: HashMap<_, _> = old.iter().map(|b| (b.section.source, b)).collect();
        let mut meshes = HashMap::new();
        if same_profile {
            for b in old.iter() {
                if let SectionKind::Primitive(kind) = b.section.kind {
                    meshes.insert(kind, b.mesh.clone());
                }
            }
        }
        for section in sections {
            let local = section.placement * depth;
            let mesh = match &section.kind {
                SectionKind::Path(path) => match by_source.get(&section.source) {
                    Some(b) if same_profile && b.section.kind == section.kind => b.mesh.clone(),
                    _ => path.geometry.extrude(&stops)?,
                },
                SectionKind::Primitive(kind) => match meshes.entry(*kind) {
                    std::collections::hash_map::Entry::Occupied(e) => e.get().clone(),
                    std::collections::hash_map::Entry::Vacant(e) => {
                        e.insert(extrude(*kind, &stops)?).clone()
                    }
                },
            };
            let previous = by_source
                .get(&section.source)
                .copied()
                .filter(|b| b.local == local && Rc::ptr_eq(&b.mesh, &mesh));
            if let Some(b) = previous.filter(|b| b.section == section) {
                new.push(b.clone());
                continue;
            }
            let pose = RefCell::new(previous.and_then(|b| b.pose.borrow().clone()));
            let body = Rc::new(Body {
                section,
                local,
                mesh,
                pose,
            });
            if body.posed(node).is_none() {
                return Err("singular or nonfinite source or Extruder placement");
            }
            new.push(body);
        }
        drop(old);
        self.stops.replace(stops);
        self.bodies.replace(new);
        Ok(())
    }

    fn refresh(&self, node: &ExpandedNode) {
        if let Err(message) = self.update(node) {
            self.bodies.borrow_mut().clear();
            if self.diagnostic.replace(Some(message)) != Some(message) {
                log::warn!("Extruder {}: {message}", node.id.to_u32());
            }
        } else {
            self.diagnostic.set(None);
        }
    }

    fn reconcile(self: &Rc<Self>, node: &Rc<ExpandedNode>, ctx: &Rc<RuntimeContext>) {
        self.refresh(node);
        let mut previous = std::mem::take(&mut *self.children.borrow_mut());
        let bodies = self.bodies.borrow().clone();
        let mut children = Vec::with_capacity(bodies.len());
        let mut dirty = Vec::new();
        let mut retained = HashMap::new();
        for body in bodies {
            let id = body.section.source;
            let child = if let Some(child) = previous.remove(&id) {
                if !Rc::ptr_eq(&child.body.borrow(), &body) {
                    let old = child.body.replace(body.clone());
                    let moved = old.local != body.local || !Rc::ptr_eq(&old.mesh, &body.mesh);
                    dirty.push((child.node.clone(), moved));
                }
                child
            } else {
                let body = Rc::new(RefCell::new(body));
                let instance: Rc<dyn InstanceNode> =
                    ExtrudedBody::new(body.clone(), Rc::downgrade(node));
                let node = node
                    .create_children_detached(
                        [(instance, node.stack.clone())],
                        ctx,
                        &Rc::downgrade(node),
                    )
                    .pop()
                    .unwrap();
                DrawChild { node, body }
            };
            children.push(child.node.clone());
            retained.insert(id, child);
        }
        self.children.replace(retained);
        let current = node.children.get();
        if current.len() != children.len()
            || !current.iter().zip(&children).all(|(a, b)| Rc::ptr_eq(a, b))
        {
            let attached = node.attach_children(children.clone(), ctx, &node.parent_frame);
            node.children.set(attached);
        }
        for (child, moved) in dirty {
            ctx.mark_canvas_node_dirty(child.id);
            if moved {
                ctx.mark_node_occlusion_dirty(child.id.to_u32());
            }
            ctx.set_canvas_dirty(child.occlusion.get().render_layer_id);
        }
        ctx.mark_node_input_dirty(node.id.to_u32());
    }
}

pub struct ExtruderInstance {
    base: BaseInstance,
    assemblies: RefCell<HashMap<u32, Rc<Assembly>>>,
}

impl InstanceNode for ExtruderInstance {
    fn layout_measurement_uses_bounds(&self) -> bool {
        true
    }
    fn may_supply_clip(&self) -> bool {
        false
    }
    fn supports_alpha_source_render(&self) -> bool {
        true
    }
    fn instantiate(args: InstantiationArgs) -> Rc<Self> {
        Rc::new(Self {
            // Only the authored source sidecars can introduce settings imports.
            // Reconciliation generates only childless, import-free ExtrudedBody draws.
            base: BaseInstance::with_authored_children(
                args,
                InstanceFlags {
                    invisible_to_slot: false,
                    invisible_to_raycasting: false,
                    layer: Layer::DontCare,
                    is_component: false,
                    is_slot: false,
                },
            ),
            assemblies: Default::default(),
        })
    }
    fn resolve_debug(
        &self,
        f: &mut std::fmt::Formatter,
        _: Option<&ExpandedNode>,
    ) -> std::fmt::Result {
        f.debug_struct("Extruder").finish()
    }
    fn base(&self) -> &BaseInstance {
        &self.base
    }

    fn plan_startup(
        &self,
        node: &ExpandedNode,
        plan: &mut pax_runtime::engine::startup::StartupPlan<'_>,
    ) {
        plan.forward_children();
        for source in node.sidecar_children.borrow().iter() {
            plan.require(
                source,
                pax_runtime::engine::startup::StartupDemand::complete(),
            );
        }
    }
    fn handle_mount(self: Rc<Self>, node: &Rc<ExpandedNode>, ctx: &Rc<RuntimeContext>) {
        let assembly = Rc::new(Assembly {
            gpu: ctx.globals().renderer_is_gpu,
            ..Default::default()
        });
        self.assemblies
            .borrow_mut()
            .insert(node.id.to_u32(), assembly.clone());
        let children = self.base.get_instance_children().borrow().clone();
        let roots = node.create_children_detached(
            children
                .into_iter()
                .map(|child| (child, node.stack.clone())),
            ctx,
            &Rc::downgrade(node),
        );
        for root in node.attach_sidecar_children(roots, ctx, &node.parent_frame) {
            root.mount_as_geometry_source(node, ctx);
            render_source::sync_layout(&root, ctx);
            let watcher = render_source::watch(node, &root, ctx, |n, ctx| {
                ctx.mark_node_input_dirty(n.id.to_u32())
            });
            node.subscriptions.borrow_mut().push(watcher);
        }
        assembly.reconcile(node, ctx);
        let mut deps = node.with_properties_unwrapped(|p: &mut Extruder| {
            vec![
                p.start.local().untyped(),
                p.end.local().untyped(),
                p.profile.local().untyped(),
            ]
        });
        deps.push(node.opaque_mesh_content_allowed().untyped());
        let weak = Rc::downgrade(node);
        let ctx = ctx.clone();
        node.changed_listener.replace_with(LocalProperty::computed(
            move || {
                let Some(node) = weak.upgrade() else { return };
                for root in node.sidecar_children.borrow().iter() {
                    render_source::sync_layout(root, &ctx);
                }
                assembly.reconcile(&node, &ctx);
            },
            &deps,
        ));
    }
    fn handle_unmount(&self, node: &Rc<ExpandedNode>, ctx: &Rc<RuntimeContext>) {
        self.assemblies.borrow_mut().remove(&node.id.to_u32());
        let roots = std::mem::take(&mut *node.sidecar_children.borrow_mut());
        for root in roots {
            root.recurse_unmount(ctx);
        }
        node.changed_listener.replace_with(LocalProperty::default());
    }

    fn prepare_hit_shape(&self, node: &ExpandedNode) -> pax_runtime_api::HitShape {
        let Some(assembly) = self.assemblies.borrow().get(&node.id.to_u32()).cloned() else {
            return Default::default();
        };
        // Input can be queried after a property write, before the next paint.
        assembly.refresh(node);
        let meshes: Vec<_> = assembly
            .bodies
            .borrow()
            .iter()
            .filter_map(|b| b.posed(node))
            .collect();
        match meshes.as_slice() {
            [] => pax_runtime_api::HitShape::Empty,
            [one] => pax_runtime_api::HitShape::Mesh(one.clone()),
            _ => pax_runtime_api::HitShape::Meshes(meshes.into()),
        }
    }
}

#[cfg(test)]
mod tests;
