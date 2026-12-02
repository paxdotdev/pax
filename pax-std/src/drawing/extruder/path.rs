use super::SourceResult;
use crate::drawing::path::{build_local_bez_path, Path};
use kurbo::{Affine, BezPath, Rect, Shape};
use lyon_tessellation::{
    geometry_builder::{BuffersBuilder, VertexBuffers},
    path::math::Point,
    FillOptions, FillRule, FillTessellator,
};
use pax_runtime::{
    api::{
        drawing::path_smoothing::smooth_bez_path,
        mesh3::extrusion::{SectionEdge, TriangulatedSection},
        LocalProperty,
    },
    engine::pax_gpu_render_context::convert_kurbo_to_lyon_path,
};
use std::{
    collections::{BTreeSet, HashMap},
    rc::Rc,
};

mod curves;
use curves::WallCurves;

/// Local source pixels, before the leaf or its ancestors are transformed.
const CURVE_TOLERANCE: f32 = 0.1;

pub(super) struct PathSection {
    layout: (f64, f64),
    outline_binding: LocalProperty<Option<Rc<BezPath>>>,
    outline: Rc<BezPath>,
    pub bounds: Rect,
    pub geometry: TriangulatedSection,
    pub paint_offset: [f64; 2],
}

impl PathSection {
    pub fn resolve(
        path: &Path,
        layout: (f64, f64),
        previous: Option<&Rc<Self>>,
    ) -> SourceResult<Rc<Self>> {
        let previous = previous.filter(|old| old.layout == layout);
        let outline_binding = if let Some(old) = previous {
            old.outline_binding.clone()
        } else {
            let elements = path.elements.local();
            let smoothing = path.smoothing.local();
            let deps = [elements.untyped(), smoothing.untyped()];
            LocalProperty::computed(
                move || {
                    let outline =
                        elements.read(|commands| build_local_bez_path(commands, layout))?;
                    outline
                        .is_finite()
                        .then(|| Rc::new(smooth_bez_path(&outline, smoothing.get())))
                },
                &deps,
            )
        };
        let outline = outline_binding.get().ok_or("invalid Path commands")?;
        if let Some(old) = previous.filter(|old| Rc::ptr_eq(&old.outline, &outline)) {
            return Ok(old.clone());
        }
        let bounds = outline.bounding_box();
        // The paint is measured in the outline's bounds, while profile rings
        // scale about the layout center, including for overflowing coordinates.
        let paint_offset = [
            (2. * bounds.center().x - layout.0) / bounds.width(),
            (2. * bounds.center().y - layout.1) / bounds.height(),
        ];
        Ok(Rc::new(Self {
            geometry: tessellate(&outline, bounds, paint_offset)?,
            paint_offset,
            bounds,
            layout,
            outline_binding,
            outline,
        }))
    }
}

fn tessellate(path: &BezPath, bounds: Rect, offset: [f64; 2]) -> SourceResult<TriangulatedSection> {
    if !path.is_finite() || !(bounds.width() > 0. && bounds.height() > 0.) {
        return Err("Path requires a finite filled area");
    }
    // Center in f64 before Lyon converts to f32. Keep the original paint bounds
    // so pixel stops and percentages agree with a flat Path, including overflow.
    let centered = Affine::translate(-bounds.center().to_vec2()) * path;
    let controls = centered.control_box();
    if ![controls.x0, controls.y0, controls.x1, controls.y1]
        .iter()
        .all(|n| (*n as f32).is_finite())
    {
        return Err("Path coordinates exceed mesh precision");
    }
    let path = convert_kurbo_to_lyon_path(&centered);
    let mut curves = WallCurves::new(&path);
    let mut cap = VertexBuffers::<_, u32>::new();
    FillTessellator::new()
        .tessellate_with_ids(
            path.id_iter(),
            &path,
            None,
            &FillOptions::tolerance(CURVE_TOLERANCE).with_fill_rule(FillRule::NonZero),
            &mut BuffersBuilder::new(&mut cap, &mut curves),
        )
        .map_err(|_| "could not tessellate the filled Path")?;

    let points: Vec<_> = cap
        .vertices
        .iter()
        .map(|p| {
            [
                (2. * f64::from(p.position.x) / bounds.width() + offset[0]) as f32,
                (2. * f64::from(p.position.y) / bounds.height() + offset[1]) as f32,
            ]
        })
        .collect();
    let faces = conforming_caps(&cap);
    if faces.is_empty() {
        return Err("Path has no filled area");
    }
    let mut boundary = BTreeSet::new();
    for &[a, b, c] in &faces {
        // Interior edges occur once in each direction. The remaining directed
        // edges have material on the left, including the rims of through-holes.
        for (u, v) in [(a, b), (b, c), (c, a)] {
            if !boundary.remove(&(v, u)) {
                boundary.insert((u, v));
            }
        }
    }
    let mut edges = Vec::with_capacity(boundary.len());
    for (a, b) in boundary {
        let ends = [a, b].map(|i| &cap.vertices[i as usize]);
        let [p, q] = ends.map(|end| end.position.to_f64());
        let dx = (q.x - p.x) / bounds.width();
        let dy = (q.y - p.y) / bounds.height();
        let length = dx.hypot(dy);
        if length == 0. {
            continue;
        }
        let normal = [(dy / length) as f32, (-dx / length) as f32, 0.];
        let normals = curves.normals(ends, bounds, normal).map(|[x, y, _]| [x, y]);
        edges.push(SectionEdge {
            ends: [a, b],
            normals,
        });
    }
    TriangulatedSection::new(points, faces, edges)
}

struct CapPoint {
    position: Point,
    sources: std::ops::Range<usize>,
}

// Lyon can connect a long edge to two shorter edges with a flat triangle.
// Rounding the middle vertex can even fold this sliver over its neighbor.
// Split the neighbor at that vertex so the real rim has one wall all along it.
fn conforming_caps(cap: &VertexBuffers<CapPoint, u32>) -> Vec<[u32; 3]> {
    let edge = |a: u32, b: u32| (a.min(b), a.max(b));
    let points = &cap.vertices;
    let mut splits = HashMap::new();
    let mut pending = Vec::new();
    let triangles = cap.indices.chunks_exact(3).map(|tri| {
        let ids = [tri[0], tri[1], tri[2]];
        let [p, q, r] = ids.map(|i| points[i as usize].position.to_f64());
        (ids, (q - p).cross(r - p))
    });
    let positive_winding = triangles
        .clone()
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .is_some_and(|(_, area)| area > 0.);
    for ([a, b, c], area) in triangles {
        if area != 0. && (area > 0.) == positive_winding {
            pending.push(if positive_winding {
                [a, b, c]
            } else {
                [a, c, b]
            });
            continue;
        }
        // Sort along the line. More than one bridge can request a split of
        // the same edge, so keep all of its interior vertices.
        let mut ids = [a, b, c];
        let [p, q, r] = ids.map(|i| points[i as usize].position);
        let span_x = p.x.max(q.x).max(r.x) - p.x.min(q.x).min(r.x);
        let span_y = p.y.max(q.y).max(r.y) - p.y.min(q.y).min(r.y);
        let axis = usize::from(span_y > span_x);
        let coord = |i: u32| points[i as usize].position.to_array()[axis];
        ids.sort_unstable_by(|&i, &j| coord(i).total_cmp(&coord(j)));
        let [mut lo, mid, mut hi] = ids;
        if coord(lo) == coord(mid) || coord(mid) == coord(hi) {
            continue;
        }
        while let Some(&old) = splits.get(&edge(lo, hi)) {
            if coord(mid) == coord(old) {
                break;
            }
            if coord(mid) < coord(old) {
                hi = old;
            } else {
                lo = old;
            }
        }
        splits.entry(edge(lo, hi)).or_insert(mid);
    }
    if splits.is_empty() {
        return pending;
    }
    let mut faces = Vec::with_capacity(pending.len());
    while let Some([a, b, c]) = pending.pop() {
        if let Some((u, v, w, mid)) = [(a, b, c), (b, c, a), (c, a, b)]
            .into_iter()
            .find_map(|(u, v, w)| splits.get(&edge(u, v)).map(|&mid| (u, v, w, mid)))
        {
            pending.extend([[u, mid, w], [mid, v, w]]);
        } else {
            faces.push([a, b, c]);
        }
    }
    faces
}

#[cfg(test)]
mod tests;
