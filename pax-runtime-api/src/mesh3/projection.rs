//! Camera projection and clipped surface coverage for opaque triangle meshes.
use super::{convex_hull, PosedMesh, TriangleMesh};
use crate::{
    math::{Generic, PlanarProjection, Transform3},
    DepthPlane,
};
use kurbo::Rect;
use std::cell::OnceCell;
use std::rc::Rc;

/// Compatibility name for the original projected convex mesh.
pub type ProjectedConvexMesh = ProjectedMesh;

type Point = [f64; 3];
type Triangle = [Point; 3];
const BARYCENTRIC_EPSILON: f64 = 1e-9;
const LEFT: u8 = 1;
const RIGHT: u8 = 2;
const TOP: u8 = 4;
const BOTTOM: u8 = 8;

#[derive(Clone, Copy)]
struct ClipVertex {
    position: Point,
    // A cut on a tile edge must project back to that exact chart coordinate.
    edges: u8,
}

/// Homogeneous solid projection. Camera clip equations stay in mesh coordinates
/// when a projected scroller rebases x/y/w into its own canvas chart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeshProjection {
    matrix: [f64; 16],
    clip_rows: [[f64; 4]; 2],
    clip_depth: bool,
}

impl MeshProjection {
    /// Retains a finite column-major pixel-homogeneous matrix. Larger z/w is
    /// nearer; `clip_depth` limits the original camera depth to 0..=w.
    pub fn new(matrix: [f64; 16], clip_depth: bool) -> Option<Self> {
        matrix.iter().all(|v| v.is_finite()).then_some(Self {
            matrix,
            clip_rows: [row(matrix, 2), row(matrix, 3)],
            clip_depth,
        })
    }

    /// Mesh-local to destination-chart coordinates, before division by w.
    pub fn matrix(self) -> [f64; 16] {
        self.matrix
    }
    /// Original camera z and w equations in mesh-local coordinates.
    pub fn camera_clip_rows(self) -> [[f64; 4]; 2] {
        self.clip_rows
    }
    /// Whether the camera's near/far interval clips this surface.
    pub fn clips_depth(self) -> bool {
        self.clip_depth
    }

    /// Changes the destination chart without changing the camera's clip interval.
    pub fn post_mapping(self, mapping: PlanarProjection) -> Self {
        let mut matrix = self.matrix;
        for col in 0..4 {
            for (i, output) in [0, 1, 3].into_iter().enumerate() {
                matrix[col * 4 + output] = mapping.0[i] * self.matrix[col * 4]
                    + mapping.0[3 + i] * self.matrix[col * 4 + 1]
                    + mapping.0[6 + i] * self.matrix[col * 4 + 3];
            }
        }
        Self { matrix, ..self }
    }

    /// Composes mesh-local geometry before both projection and camera clipping.
    pub fn pre_transform(self, transform: [f64; 16]) -> Self {
        let matrix = (Transform3::<Generic>::new(self.matrix)
            * Transform3::<Generic>::new(transform))
        .coeffs();
        let clip_rows = self.clip_rows.map(|r| {
            std::array::from_fn(|col| (0..4).map(|i| r[i] * transform[col * 4 + i]).sum())
        });
        Self {
            matrix,
            clip_rows,
            ..self
        }
    }

    fn planes(self, viewport: Option<Rect>) -> Vec<([f64; 4], u8)> {
        let w = row(self.matrix, 3);
        let mut planes = vec![(w, 0)];
        if self.clip_depth {
            let [z, camera_w] = self.clip_rows;
            planes.extend([(camera_w, 0), (z, 0), (subtract(camera_w, z), 0)]);
        }
        if let Some(r) = viewport {
            let x = row(self.matrix, 0);
            let y = row(self.matrix, 1);
            planes.extend([
                (subtract(x, w.map(|v| v * r.x0)), LEFT),
                (subtract(w.map(|v| v * r.x1), x), RIGHT),
                (subtract(y, w.map(|v| v * r.y0)), TOP),
                (subtract(w.map(|v| v * r.y1), y), BOTTOM),
            ]);
        }
        planes
    }

    fn project(self, p: Point) -> Option<Point> {
        let w = evaluate(row(self.matrix, 3), p);
        if w <= 0. {
            return None;
        }
        let result = std::array::from_fn(|axis| evaluate(row(self.matrix, axis), p) / w);
        result.iter().all(|v| v.is_finite()).then_some(result)
    }
}

/// Camera-clipped surface triangles used by culling, picking and occlusion.
/// GPU topology remains shared and immutable; these are CPU coverage records.
#[derive(Debug)]
pub struct ProjectedMesh {
    pub mesh: Rc<TriangleMesh>,
    pub projection: MeshProjection,
    viewport: Option<Rect>,
    surface: OnceCell<ProjectedSurface>,
    local_box: OnceCell<Option<Rect>>,
    depth: OnceCell<Option<[f64; 2]>>,
    silhouette: OnceCell<Vec<[f64; 2]>>,
    coverage: OnceCell<Rc<kurbo::BezPath>>,
    bounds: OnceCell<Option<(Point, Point)>>,
}

#[derive(Debug)]
struct ProjectedSurface {
    vertices: Vec<Point>,
    clipped: Option<Vec<Triangle>>,
    unbounded: bool,
}

impl TriangleMesh {
    /// Projects the actual mesh surface, clipping before division. Supplying a
    /// viewport also bounds a canvas chart whose projective horizon crosses it.
    pub fn projected(
        self: &Rc<Self>,
        projection: MeshProjection,
        viewport: Option<Rect>,
    ) -> Rc<ProjectedMesh> {
        Rc::new(ProjectedMesh {
            mesh: self.clone(),
            projection,
            viewport,
            surface: OnceCell::new(),
            local_box: OnceCell::new(),
            depth: OnceCell::new(),
            silhouette: OnceCell::new(),
            coverage: OnceCell::new(),
            bounds: OnceCell::new(),
        })
    }

    fn project_surface(
        &self,
        projection: MeshProjection,
        viewport: Option<Rect>,
    ) -> ProjectedSurface {
        let mut planes = projection.planes(viewport);
        let eye = planes[0].0;
        // Remove only planes with
        // strict interior clearance. An on-edge vertex needs its tile-edge tag,
        // including after interpolation against another plane.
        planes.retain(|&(plane, _)| {
            let offset = plane[3];
            let mut clearance = offset;
            let mut magnitude = offset.abs();
            for (normal, [min, max]) in plane.into_iter().zip(self.bounds) {
                clearance += (normal * min).min(normal * max);
                magnitude += normal.abs() * min.abs().max(max.abs());
            }
            // Leave room for roundoff through the sequence of at most eight clips.
            !(clearance > 64. * f64::EPSILON * magnitude)
        });
        if !planes.is_empty()
            && self.topology.surface_vertices.iter().any(|&i| {
                let p = self.local_position(i as usize);
                evaluate(eye, p) <= 0. || planes.iter().any(|(plane, _)| evaluate(*plane, p) < 0.)
            })
        {
            return self.clip_surface(projection, viewport, &planes);
        }
        let vertices = (0..self.topology.vertices.len())
            .map(|i| {
                projection
                    .project(self.local_position(i))
                    .unwrap_or([0.; 3])
            })
            .collect();
        ProjectedSurface {
            vertices,
            clipped: None,
            unbounded: false,
        }
    }

    fn clip_surface(
        &self,
        projection: MeshProjection,
        viewport: Option<Rect>,
        planes: &[([f64; 4], u8)],
    ) -> ProjectedSurface {
        let mut unbounded = false;
        let mut triangles = Vec::new();
        // Clipping adjacent faces reuses the same two polygon buffers.
        let mut polygon = Vec::new();
        let mut scratch = Vec::new();
        'faces: for indices in self.indices().chunks_exact(3) {
            polygon.clear();
            polygon.extend(indices.iter().map(|i| ClipVertex {
                position: self.local_position(*i as usize),
                edges: 0,
            }));
            for &(plane, edge) in planes {
                clip_polygon(
                    &polygon,
                    &mut scratch,
                    |v| evaluate(plane, v.position),
                    |a, b, t| ClipVertex {
                        position: interpolate(a.position, b.position, t),
                        // A new corner also lies on any edge shared by the segment.
                        edges: (a.edges & b.edges) | edge,
                    },
                );
                std::mem::swap(&mut polygon, &mut scratch);
                if polygon.len() < 3 {
                    break;
                }
            }
            if polygon.len() < 3 {
                continue;
            }
            for vertex in &mut polygon {
                let Some(mut projected) = projection.project(vertex.position) else {
                    unbounded = true;
                    continue 'faces;
                };
                if let Some(r) = viewport {
                    for (axis, edge, coord) in [
                        (0, LEFT, r.x0),
                        (0, RIGHT, r.x1),
                        (1, TOP, r.y0),
                        (1, BOTTOM, r.y1),
                    ] {
                        if vertex.edges & edge != 0 {
                            projected[axis] = coord;
                        }
                    }
                }
                vertex.position = projected;
            }
            for i in 1..polygon.len() - 1 {
                triangles.push([
                    polygon[0].position,
                    polygon[i].position,
                    polygon[i + 1].position,
                ]);
            }
        }
        ProjectedSurface {
            vertices: Vec::new(),
            clipped: Some(triangles),
            unbounded,
        }
    }
}

impl PosedMesh {
    /// Retains up to four camera/chart projections of this world pose. The
    /// supplied projection includes the world transform and camera clip planes;
    /// coverage is not additionally clipped to a viewport.
    pub fn projected(&self, projection: MeshProjection) -> Rc<ProjectedMesh> {
        let mut cache = self.projections.borrow_mut();
        if let Some(index) = cache.iter().position(|p| p.projection == projection) {
            let result = cache.remove(index);
            cache.push(result.clone());
            return result;
        }
        let result = self.mesh.projected(projection, None);
        if cache.len() == 4 {
            cache.remove(0);
        }
        cache.push(result.clone());
        result
    }
}

impl ProjectedMesh {
    fn surface(&self) -> &ProjectedSurface {
        self.surface
            .get_or_init(|| self.mesh.project_surface(self.projection, self.viewport))
    }

    /// Broad-phase bounds for culling and candidate selection. Exact clipped
    /// triangles are prepared on demand when the box touches a camera plane or
    /// projective horizon. An unbounded projection returns `None`.
    pub fn conservative_coverage_bounds(&self) -> Option<Rect> {
        match self.projected_local_box() {
            Some(bounds) => Some(self.viewport.map_or(bounds, |view| bounds.intersect(view))),
            None => self.coverage_bounds(),
        }
    }

    fn projected_local_box(&self) -> Option<Rect> {
        *self.local_box.get_or_init(|| self.compute_local_box())
    }

    fn compute_local_box(&self) -> Option<Rect> {
        // A linear fractional coordinate with positive w takes its extrema
        // at corners of the measured local bounding box.
        let mut bounds: Option<Rect> = None;
        for x in self.mesh.bounds[0] {
            for y in self.mesh.bounds[1] {
                for z in self.mesh.bounds[2] {
                    let p = [x, y, z];
                    if self.projection.clip_depth {
                        let [depth, w] = self.projection.clip_rows.map(|r| evaluate(r, p));
                        if !(depth >= 0. && depth <= w) {
                            return None;
                        }
                    }
                    let Some([x, y, _]) = self.projection.project(p) else {
                        return None;
                    };
                    let point = kurbo::Point::new(x, y);
                    bounds =
                        Some(bounds.map_or(Rect::from_points(point, point), |r| r.union_pt(point)));
                }
            }
        }
        bounds
    }

    fn surface_points(&self) -> impl Iterator<Item = Point> + '_ {
        let surface = self.surface();
        let indices = if surface.clipped.is_none() {
            self.mesh.topology.surface_vertices.as_ref()
        } else {
            &[]
        };
        surface
            .clipped
            .iter()
            .flat_map(|triangles| triangles.iter().flatten().copied())
            .chain(indices.iter().map(|i| surface.vertices[*i as usize]))
    }

    fn bounds(&self) -> Option<(Point, Point)> {
        *self.bounds.get_or_init(|| {
            let mut points = self.surface_points();
            let first = points.next()?;
            Some(points.fold((first, first), |(min, max), p| {
                (
                    std::array::from_fn(|i| min[i].min(p[i])),
                    std::array::from_fn(|i| max[i].max(p[i])),
                )
            }))
        })
    }

    /// Computational clipping domain used when this surface was projected.
    /// Equal matrices alone do not imply equal clipped coverage.
    pub fn projection_viewport(&self) -> Option<Rect> {
        self.viewport
    }
    /// Actual surviving surface triangles in destination coordinates.
    pub fn triangles(&self) -> impl Iterator<Item = Triangle> + '_ {
        let surface = self.surface();
        let count = surface
            .clipped
            .as_ref()
            .map_or(self.mesh.indices().len() / 3, Vec::len);
        (0..count).map(|i| match &surface.clipped {
            Some(triangles) => triangles[i],
            None => {
                std::array::from_fn(|j| surface.vertices[self.mesh.indices()[i * 3 + j] as usize])
            }
        })
    }

    /// Conservative convex envelope. Use `front_contours` for exact occlusion
    /// because a clipped surface can leave openings within this envelope.
    pub fn silhouette(&self) -> Vec<[f64; 2]> {
        self.silhouette
            .get_or_init(|| convex_hull(self.surface_points().map(|p| [p[0], p[1]]).collect()))
            .clone()
    }

    /// Exact projected coverage as a nonzero-winding path. A camera cut, a
    /// hole or a disconnected component can leave gaps inside its convex hull.
    pub fn coverage_path(&self) -> Rc<kurbo::BezPath> {
        self.coverage
            .get_or_init(|| {
                let contours = if self.mesh.convex && self.surface().clipped.is_none() {
                    vec![self.silhouette()]
                } else {
                    self.triangle_contours(None)
                };
                let mut path = kurbo::BezPath::new();
                for contour in contours {
                    if let Some((first, rest)) = contour.split_first() {
                        path.move_to((first[0], first[1]));
                        for p in rest {
                            path.line_to((p[0], p[1]));
                        }
                        path.close_path();
                    }
                }
                Rc::new(path)
            })
            .clone()
    }

    /// `None` is conservatively unbounded; an empty clipped mesh has zero coverage.
    pub fn coverage_bounds(&self) -> Option<Rect> {
        if self.surface().unbounded {
            return None;
        }
        Some(self.bounds().map_or(Rect::ZERO, |(min, max)| {
            Rect::new(min[0], min[1], max[0], max[1])
        }))
    }

    /// Retained minimum and maximum z/w of the surviving surface vertices.
    /// Empty surfaces return `None`; clipped surfaces exclude discarded vertices.
    pub fn depth_bounds(&self) -> Option<[f64; 2]> {
        *self.depth.get_or_init(|| {
            if self.surface.get().is_none()
                && self.projected_local_box().is_some_and(|bounds| {
                    self.viewport
                        .is_none_or(|viewport| viewport.contains_rect(bounds))
                })
            {
                // The entire mesh survived clipping. Depth normalization needs
                // only the z/w of indexed vertices, not projected x/y or hulls.
                let z = row(self.projection.matrix, 2);
                let w = row(self.projection.matrix, 3);
                let mut range = [f64::INFINITY, f64::NEG_INFINITY];
                for &index in self.mesh.topology.surface_vertices.iter() {
                    let p = self.mesh.local_position(index as usize);
                    let depth = evaluate(z, p) / evaluate(w, p);
                    range[0] = range[0].min(depth);
                    range[1] = range[1].max(depth);
                }
                return Some(range);
            }
            self.bounds().map(|(min, max)| [min[2], max[2]])
        })
    }

    /// Closest rendered triangle depth; camera-clipped caps are not invented.
    pub fn depth_at(&self, x: f64, y: f64) -> Option<f64> {
        if let Some(b) = self.projected_local_box() {
            // At most two barycentric weights can be negative. Preserve the
            // edge tolerance of the triangle test on every side of the box.
            let pad = 2. * BARYCENTRIC_EPSILON * b.width().max(b.height());
            if x < b.x0 - pad || x > b.x1 + pad || y < b.y0 - pad || y > b.y1 + pad {
                return None;
            }
        }
        self.triangle_depth_at(x, y)
    }

    fn triangle_depth_at(&self, x: f64, y: f64) -> Option<f64> {
        self.triangles()
            .filter_map(|[a, b, c]| {
                let det = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
                if det.abs() < 1e-12 {
                    return None;
                }
                let u = ((x - a[0]) * (c[1] - a[1]) - (y - a[1]) * (c[0] - a[0])) / det;
                let v = ((b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0])) / det;
                (u >= -BARYCENTRIC_EPSILON
                    && v >= -BARYCENTRIC_EPSILON
                    && u + v <= 1. + BARYCENTRIC_EPSILON)
                    .then(|| a[2] + u * (b[2] - a[2]) + v * (c[2] - a[2]))
            })
            .max_by(f64::total_cmp)
    }

    /// Positive-winding contours whose nonzero union covers rendered surfaces
    /// closer than a plane. Clipped solids can have holes; never convexify them.
    /// This pure operation does not cache; retained consumers share the bounded
    /// [`crate::visibility::Relations`] service instead of per-pose history.
    pub fn front_contours(&self, plane: DepthPlane) -> Vec<Vec<[f64; 2]>> {
        self.compute_front_contours(plane)
    }

    /// Computes exact front contours without retaining a per-mesh cache entry.
    /// Runtime visibility uses this when it owns a shared, byte-bounded cache.
    pub fn compute_front_contours(&self, plane: DepthPlane) -> Vec<Vec<[f64; 2]>> {
        let [a, b, c] = plane.coefficients;
        let front = [-a, -b, 1., -c - 1e-7];
        let surface = self.surface();
        if self.mesh.convex && surface.clipped.is_none() {
            let vertices = &surface.vertices;
            if vertices.iter().all(|p| evaluate(front, *p) > 0.) {
                let hull = self.silhouette();
                return if hull.len() < 3 { vec![] } else { vec![hull] };
            }
            if vertices.iter().all(|p| evaluate(front, *p) < 0.) {
                return vec![];
            }
            // Intersecting an intact convex solid with one half-space creates
            // vertices only on its original edges. Shared triangle edges need
            // one intersection. Vertices on the plane already supply endpoints.
            let distances: Vec<_> = vertices.iter().map(|p| evaluate(front, *p)).collect();
            let mut points = Vec::new();
            for &index in self.mesh.topology.surface_vertices.iter() {
                let i = index as usize;
                if distances[i] >= 0. {
                    points.push([vertices[i][0], vertices[i][1]]);
                }
            }
            for &[a, b] in self.mesh.topology.edges.iter() {
                let (a, b) = (a as usize, b as usize);
                let (da, db) = (distances[a], distances[b]);
                if (da < 0. && db > 0.) || (da > 0. && db < 0.) {
                    let [x, y, _] = interpolate(vertices[a], vertices[b], da / (da - db));
                    points.push([x, y]);
                }
            }
            let hull = convex_hull(points);
            return if hull.len() < 3 { vec![] } else { vec![hull] };
        }
        self.triangle_contours(Some(front))
    }

    fn triangle_contours(&self, plane: Option<[f64; 4]>) -> Vec<Vec<[f64; 2]>> {
        let mut clipped = Vec::new();
        self.triangles()
            .filter_map(|triangle| {
                let points = if let Some(plane) = plane {
                    clip_into(&triangle, plane, &mut clipped);
                    clipped.as_slice()
                } else {
                    triangle.as_slice()
                };
                let mut polygon: Vec<_> = points.iter().map(|p| [p[0], p[1]]).collect();
                if polygon.len() < 3 {
                    return None;
                }
                let area: f64 = (0..polygon.len())
                    .map(|i| {
                        let p = polygon[i];
                        let q = polygon[(i + 1) % polygon.len()];
                        p[0] * q[1] - q[0] * p[1]
                    })
                    .sum();
                if area.abs() < 1e-12 {
                    return None;
                }
                if area < 0. {
                    polygon.reverse();
                }
                Some(polygon)
            })
            .collect()
    }
}

fn row(m: [f64; 16], axis: usize) -> [f64; 4] {
    std::array::from_fn(|i| m[i * 4 + axis])
}
fn evaluate(row: [f64; 4], p: Point) -> f64 {
    row[0] * p[0] + row[1] * p[1] + row[2] * p[2] + row[3]
}
fn subtract(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    std::array::from_fn(|i| a[i] - b[i])
}
fn clip_into(points: &[Point], plane: [f64; 4], result: &mut Vec<Point>) {
    clip_polygon(points, result, |p| evaluate(plane, p), interpolate);
}

fn interpolate(a: Point, b: Point, t: f64) -> Point {
    std::array::from_fn(|i| a[i] + t * (b[i] - a[i]))
}

fn clip_polygon<T: Copy>(
    points: &[T],
    result: &mut Vec<T>,
    distance: impl Fn(T) -> f64,
    cut: impl Fn(T, T, f64) -> T,
) {
    result.clear();
    let Some(&last) = points.last() else {
        return;
    };
    let mut previous = last;
    let mut before = distance(previous);
    for &point in points {
        let after = distance(point);
        if (before < 0. && after > 0.) || (before > 0. && after < 0.) {
            // Two faces traverse a shared edge in opposite directions.
            // Start at the closer endpoint (outside on ties) so the two
            // intersections round to exactly the same point.
            if before.abs() < after.abs() || (before.abs() == after.abs() && before < 0.) {
                result.push(cut(previous, point, before / (before - after)));
            } else {
                result.push(cut(point, previous, after / (after - before)));
            }
        }
        if after == 0. {
            // An existing vertex on this plane must inherit the same constraint as a crossing.
            result.push(cut(point, point, 0.));
        } else if after > 0. {
            result.push(point);
        }
        previous = point;
        before = after;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipped_faces_share_the_same_boundary_in_both_directions() {
        let a = [0.1, 0., -1.];
        let mut left = Vec::new();
        let mut right = Vec::new();
        let plane = [0., 0., 1., 0.];
        for depth in [0.25, 1., 2.] {
            let b = [1.1, 0., depth];
            clip_into(&[a, b, [0., 1., -1.]], plane, &mut left);
            clip_into(&[b, a, [0., -1., -1.]], plane, &mut right);
            assert_eq!(left[1], b);
            assert_eq!(right[1], b);
            assert_eq!(left[0].map(f64::to_bits), right[2].map(f64::to_bits));
        }
    }

    #[test]
    fn intact_front_hull_matches_individually_clipped_triangles() {
        for mesh in [TriangleMesh::cube(), TriangleMesh::sphere(16, 8)] {
            for tilt in [-0.7_f64, 0., 1.1] {
                let (s, c) = tilt.sin_cos();
                for perspective in [0., 0.15] {
                    let matrix = [
                        c,
                        0.,
                        s,
                        perspective,
                        0.,
                        1.,
                        0.,
                        0.,
                        -s,
                        0.,
                        c,
                        0.,
                        2.,
                        -1.,
                        0.,
                        1.,
                    ];
                    let surface = mesh.projected(MeshProjection::new(matrix, false).unwrap(), None);
                    assert!(surface.surface().clipped.is_none());
                    for [a, b, z] in [
                        [0., 0., -1.],
                        [0., 0., 0.],
                        [0., 0., 1.],
                        [0.3, -0.4, 0.2],
                        [0., 0., 10.],
                        [0., 0., -10.],
                    ] {
                        let plane = DepthPlane {
                            presentation_layer: 0,
                            coefficients: [a, b, z - 1e-7],
                            backface: false,
                        };
                        let front = [-a, -b, 1., -plane.coefficients[2] - 1e-7];
                        let mut clipped = Vec::new();
                        let mut points = Vec::new();
                        for triangle in surface.triangles() {
                            clip_into(&triangle, front, &mut clipped);
                            points.extend(clipped.iter().map(|p| [p[0], p[1]]));
                        }
                        let reference = convex_hull(points);
                        let actual = surface.front_contours(plane).pop().unwrap_or_default();
                        assert_eq!(actual.is_empty(), reference.is_empty());
                        // Convex polygons agree when their support agrees along every
                        // edge normal from both polygons, including collinear splits.
                        for hull in [&reference, &actual] {
                            for (p, q) in hull.iter().zip(hull.iter().cycle().skip(1)) {
                                let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
                                let support = |vertices: &[[f64; 2]]| {
                                    vertices
                                        .iter()
                                        .map(|v| dy * v[0] - dx * v[1])
                                        .fold(f64::NEG_INFINITY, f64::max)
                                };
                                let difference = (support(&actual) - support(&reference)).abs();
                                assert!(difference <= 1e-9 * dx.hypot(dy),
                                    "support differs at tilt {tilt}, perspective {perspective}, depth {z}");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn whole_mesh_clip_decisions_match_vertex_tests_at_camera_and_tile_edges() {
        for mesh in [TriangleMesh::cube(), TriangleMesh::sphere(16, 8)] {
            for turn in [-0.93_f64, 0., 0.34, 1.78] {
                let (s, c) = turn.sin_cos();
                for w in [0., 0.5, 1., 1.000000000000001, 2.] {
                    let matrix = [c, 0., s, 1., 0., 1., 0., 0., -s, 0., c, 0., 0., 0., 0.5, w];
                    for depth in [false, true] {
                        let projection = MeshProjection::new(matrix, depth).unwrap();
                        for viewport in [
                            None,
                            Some(Rect::new(-1., -1., 1., 1.)),
                            Some(Rect::new(1., -1., 2., 1.)),
                        ] {
                            let planes = projection.planes(viewport);
                            let cut = mesh.vertices().iter().any(|v| {
                                let p = v.position.map(f64::from);
                                evaluate(planes[0].0, p) <= 0.
                                    || planes.iter().any(|(plane, _)| evaluate(*plane, p) < 0.)
                            });
                            let pruned = mesh.project_surface(projection, viewport);
                            assert_eq!(pruned.clipped.is_some(), cut);
                            if cut {
                                let full = mesh.clip_surface(projection, viewport, &planes);
                                assert_eq!(pruned.clipped, full.clipped);
                                assert_eq!(pruned.unbounded, full.unbounded);
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn broad_phase_and_unclipped_depth_leave_exact_surface_lazy() {
        let mesh = TriangleMesh::sphere(24, 12);
        let transform = [
            2., 0.2, 0.5, 0., 0.4, 3., -0.3, 0., 0.8, 0.1, 4., 0., 20., -7., 3., 1.,
        ];
        let posed = mesh.posed(transform).unwrap();
        let projected = posed.projected(MeshProjection::new(transform, false).unwrap());
        let broad = projected.conservative_coverage_bounds().unwrap();
        let depth = projected.depth_bounds().unwrap();
        assert!(posed.vertices.get().is_none());
        assert!(projected.surface.get().is_none());
        let exact = projected.coverage_bounds().unwrap();
        assert!(broad.contains_rect(exact));
        let (lo, hi) = projected.bounds().unwrap();
        assert_eq!(depth, [lo[2], hi[2]]);
        assert!(projected.depth_at(20., -7.).is_some());
    }

    #[test]
    fn broad_phase_picking_preserves_exact_triangle_hits() {
        let identity = Transform3::<Generic>::identity().coeffs();
        let mut tilted = identity;
        tilted[3] = 0.25;
        tilted[7] = -0.125;
        tilted[4] = 0.3;
        let mut crossing = tilted;
        crossing[3] = 1.5;
        for mesh in [TriangleMesh::cube(), TriangleMesh::sphere(16, 8)] {
            for (matrix, clips, viewport) in [
                (identity, false, None),
                (tilted, false, None),
                (tilted, true, Some(Rect::new(-0.8, -0.5, 0.9, 1.))),
                (crossing, true, Some(Rect::new(-2., -2., 2., 2.))),
            ] {
                let projected =
                    mesh.projected(MeshProjection::new(matrix, clips).unwrap(), viewport);
                for x in -12..=12 {
                    for y in -12..=12 {
                        let (x, y) = (x as f64 / 7., y as f64 / 7.);
                        assert_eq!(projected.depth_at(x, y), projected.triangle_depth_at(x, y));
                    }
                }
            }
        }
        let cube =
            TriangleMesh::cube().projected(MeshProjection::new(identity, false).unwrap(), None);
        assert_eq!(cube.depth_at(2., 0.), None);
        assert!(
            cube.surface.get().is_none(),
            "a clear miss needs no projected triangles"
        );
        for x in [-1., 1.] {
            let edge = x * (1. + BARYCENTRIC_EPSILON);
            assert!(cube.depth_at(edge, 0.).is_some());
            assert_eq!(cube.depth_at(edge, 0.), cube.triangle_depth_at(edge, 0.));
        }
    }

    #[test]
    fn retained_bounds_and_hulls_match_surviving_triangles() {
        let sphere = TriangleMesh::sphere(24, 12);
        // Bounds must describe indexed surface geometry, even if a vertex is
        // unused. This also guards the UV seam/pole vertices of sphere meshes.
        let unused = super::super::MeshVertex {
            position: [100., 100., 100.],
            normal: [0., 0., 1.],
            uv: [0., 0.],
        };
        let mut vertices = sphere.vertices().to_vec();
        vertices.push(unused);
        let mesh = TriangleMesh::new(vertices, sphere.indices().to_vec(), true);
        let identity = Transform3::<Generic>::identity().coeffs();
        let affine = [
            2., 0.2, 0.5, 0., 0.4, 3., -0.3, 0., 0.8, 0.1, 4., 0., 20., -7., 3., 1.,
        ];
        let perspective = [
            2., 0., 0., 0., 0., 2., 0., 0., 0., 0., 1., 0.5, 0., 0., 0.5, 1.,
        ];
        for (matrix, camera_clip, viewport) in [
            (identity, false, None),
            (affine, false, None),
            (identity, true, None),
            (perspective, true, None),
            (identity, false, Some(Rect::new(-0.25, -0.4, 0.7, 0.6))),
            (identity, false, Some(Rect::new(4., 4., 5., 5.))),
        ] {
            let projected =
                mesh.projected(MeshProjection::new(matrix, camera_clip).unwrap(), viewport);
            let points: Vec<_> = projected.triangles().flatten().collect();
            let expected_hull = convex_hull(points.iter().map(|p| [p[0], p[1]]).collect());
            let expected_depth = points.first().map(|first| {
                points.iter().fold([first[2], first[2]], |[lo, hi], p| {
                    [lo.min(p[2]), hi.max(p[2])]
                })
            });
            let expected_bounds = (!projected.surface().unbounded).then(|| {
                points.first().map_or(Rect::ZERO, |first| {
                    points
                        .iter()
                        .fold(Rect::new(first[0], first[1], first[0], first[1]), |r, p| {
                            r.union_pt((p[0], p[1]))
                        })
                })
            });
            for _ in 0..2 {
                assert_eq!(projected.silhouette(), expected_hull);
                assert_eq!(projected.depth_bounds(), expected_depth);
                assert_eq!(projected.coverage_bounds(), expected_bounds);
            }
        }
    }

    #[test]
    fn retained_projections_and_contours_are_bounded_and_follow_camera_clipping() {
        let mesh = TriangleMesh::sphere(24, 12);
        let identity = Transform3::<Generic>::identity().coeffs();
        let pose = mesh.posed(identity).unwrap();
        let full = MeshProjection::new(identity, false).unwrap();
        let cut = MeshProjection::new(identity, true).unwrap();
        let a = pose.projected(full);
        assert!(Rc::ptr_eq(&a, &pose.projected(full)));
        let b = pose.projected(cut);
        assert!(!Rc::ptr_eq(&a, &b));
        assert!(b.surface().clipped.is_some());
        assert!(b.triangles().flatten().all(|p| p[2] >= 0.));
        for projected in [&a, &b] {
            for i in 0..64 {
                let plane = DepthPlane {
                    presentation_layer: 0,
                    coefficients: [0.2, -0.1, i as f64 / 30. - 1.],
                    backface: false,
                };
                let expected = projected.compute_front_contours(plane);
                assert_eq!(projected.front_contours(plane), expected);
                assert_eq!(projected.front_contours(plane), expected);
            }
        }
        let weak = Rc::downgrade(&a);
        drop(a);
        for x in 1..16 {
            let translated = full.post_mapping(kurbo::Affine::translate((x as f64, 0.)).into());
            pose.projected(translated);
            assert!(pose.projections.borrow().len() <= 4);
        }
        assert!(
            weak.upgrade().is_none(),
            "evicted camera records must retire"
        );
        let last = pose.projected(full);
        let weak = Rc::downgrade(&last);
        drop(last);
        drop(pose);
        assert!(
            weak.upgrade().is_none(),
            "unmounted poses must retire their projections"
        );
    }
}
