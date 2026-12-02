//! Retained indexed triangle geometry for the opt-in spatial renderer.
//!
//! Mesh topology is immutable. Poses retain projected coverage independently of
//! GPU resources. Known closed convex shapes use a faster visibility calculation.

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

use crate::DepthPlane;

pub mod extrusion;
pub mod glb;
pub mod paint;
pub mod projection;
pub use paint::{OpaqueMeshPaint, SectionLinearGradient};
pub use projection::{MeshProjection, ProjectedConvexMesh, ProjectedMesh};

/// Compatibility name for the original convex mesh API.
pub type ConvexMesh = TriangleMesh;
/// Compatibility name for an affine mesh instance.
pub type PosedConvexMesh = PosedMesh;

/// One local-space mesh vertex. Normals are outward-facing; UVs span the surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeshVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

/// Immutable indexed triangles in local coordinates. Visibility preserves holes,
/// disconnected surfaces and concavities. Built-in convex solids have a cheaper
/// exact coverage path.
#[derive(Debug)]
pub struct TriangleMesh {
    convex: bool,
    bounds: [[f64; 2]; 3],
    topology: Rc<MeshTopology>,
    profile: Option<extrusion::Profile>,
    evaluated: OnceCell<Rc<[MeshVertex]>>,
    baked: OnceCell<Rc<Self>>,
}

/// Immutable vertex and index buffers shared across profile changes. Parametric
/// meshes keep unit outlines here and expose evaluated geometry via [TriangleMesh::vertices].
#[derive(Debug)]
pub struct MeshTopology {
    vertices: Rc<[MeshVertex]>,
    indices: Rc<[u32]>,
    // GPU deformation gets this value from the ring stop; baked vertices need it explicitly.
    baked_section_scales: Option<Box<[f32]>>,
    // UV seams may duplicate positions, but a triangle corner need not be
    // revisited for every incident face when computing surface bounds/hulls.
    surface_vertices: Rc<[u32]>,
    edges: Rc<[[u32; 2]]>,
}

impl MeshTopology {
    /// Per-vertex section scale when extrusion positions are already CPU-deformed.
    pub fn baked_section_scales(&self) -> Option<&[f32]> {
        self.baked_section_scales.as_deref()
    }

    /// Vertex attributes for the engine's solid vertex stage.
    pub fn vertices(&self) -> &[MeshVertex] {
        &self.vertices
    }
    /// Three indices per triangle in draw order.
    pub fn indices(&self) -> &[u32] {
        &self.indices
    }

    fn new(vertices: Vec<MeshVertex>, indices: Vec<u32>) -> Rc<Self> {
        let mut edges = Vec::with_capacity(indices.len());
        for tri in indices.chunks_exact(3) {
            for i in 0..3 {
                let (a, b) = (tri[i], tri[(i + 1) % 3]);
                edges.push([a.min(b), a.max(b)]);
            }
        }
        edges.sort_unstable();
        edges.dedup();
        let mut surface_vertices = indices.clone();
        surface_vertices.sort_unstable();
        surface_vertices.dedup();
        Rc::new(Self {
            vertices: vertices.into(),
            indices: indices.into(),
            baked_section_scales: None,
            surface_vertices: surface_vertices.into(),
            edges: edges.into(),
        })
    }
}

impl TriangleMesh {
    /// Indexed local positions' minimum and maximum on each axis (X, Y, Z).
    pub fn local_bounds(&self) -> [[f64; 2]; 3] {
        self.bounds
    }

    /// Creates opaque, two-sided geometry with measured local bounds. The index
    /// sequence contains three entries per triangle. Geometric faces with zero
    /// area contribute no pixels or hit area.
    pub fn from_triangles(
        vertices: Vec<MeshVertex>,
        indices: Vec<u32>,
    ) -> Result<Rc<Self>, &'static str> {
        if indices.is_empty() || indices.len() % 3 != 0 || indices.len() > u32::MAX as usize {
            return Err("expected a nonempty sequence of triangle indices");
        }
        if indices.iter().any(|&i| i as usize >= vertices.len()) {
            return Err("triangle index outside the vertex array");
        }
        if vertices.iter().any(|v| {
            !v.position
                .iter()
                .chain(&v.normal)
                .chain(&v.uv)
                .all(|x| x.is_finite())
                || v.normal == [0.; 3]
        }) {
            return Err("mesh vertices require finite attributes and nonzero normals");
        }
        Ok(Self::new(vertices, indices, false))
    }

    fn new(vertices: Vec<MeshVertex>, indices: Vec<u32>, convex: bool) -> Rc<Self> {
        let mut bounds = [[f64::INFINITY, f64::NEG_INFINITY]; 3];
        for &i in &indices {
            let v = vertices[i as usize];
            for (bound, x) in bounds.iter_mut().zip(v.position) {
                bound[0] = bound[0].min(f64::from(x));
                bound[1] = bound[1].max(f64::from(x));
            }
        }
        Rc::new(Self {
            topology: MeshTopology::new(vertices, indices),
            convex,
            bounds,
            profile: None,
            evaluated: OnceCell::new(),
            baked: OnceCell::new(),
        })
    }

    /// Unit cube spanning -1 to +1 on every axis. Each face owns its vertices
    /// so lighting retains sharp outward normals instead of smoothing corners.
    pub fn cube() -> Rc<Self> {
        let mut vertices = Vec::with_capacity(24);
        let mut indices = Vec::with_capacity(36);
        for (normal, u, v) in [
            ([0., 0., 1.], [1., 0., 0.], [0., 1., 0.]),
            ([0., 0., -1.], [-1., 0., 0.], [0., 1., 0.]),
            ([1., 0., 0.], [0., 0., -1.], [0., 1., 0.]),
            ([-1., 0., 0.], [0., 0., 1.], [0., 1., 0.]),
            ([0., 1., 0.], [1., 0., 0.], [0., 0., -1.]),
            ([0., -1., 0.], [1., 0., 0.], [0., 0., 1.]),
        ] {
            let base = vertices.len() as u32;
            for (x, y) in [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)] {
                vertices.push(MeshVertex {
                    position: std::array::from_fn(|i| normal[i] + x * u[i] + y * v[i]),
                    normal,
                    uv: [(x + 1.) / 2., (y + 1.) / 2.],
                });
            }
            indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        Self::new(vertices, indices, true)
    }

    /// Unit sphere centered at the origin. Ellipsoids scale this shared topology.
    pub fn sphere(longitudes: usize, latitudes: usize) -> Rc<Self> {
        let longitudes = longitudes.clamp(8, 256);
        let latitudes = latitudes.clamp(4, 128);
        let mut vertices = Vec::with_capacity((longitudes + 1) * (latitudes + 1));
        for y in 0..=latitudes {
            let v = y as f64 / latitudes as f64;
            let phi = v * std::f64::consts::PI;
            for x in 0..=longitudes {
                let u = x as f64 / longitudes as f64;
                let theta = u * std::f64::consts::TAU;
                let p = [
                    (phi.sin() * theta.cos()) as f32,
                    (-phi.cos()) as f32,
                    (phi.sin() * theta.sin()) as f32,
                ];
                vertices.push(MeshVertex {
                    position: p,
                    normal: p,
                    uv: [u as f32, v as f32],
                });
            }
        }
        let mut indices = Vec::with_capacity(longitudes * (latitudes - 1) * 6);
        for y in 0..latitudes {
            for x in 0..longitudes {
                let a = (y * (longitudes + 1) + x) as u32;
                let b = a + longitudes as u32 + 1;
                if y != 0 {
                    indices.extend([a, a + 1, b]);
                }
                if y + 1 != latitudes {
                    indices.extend([a + 1, b + 1, b]);
                }
            }
        }
        Self::new(vertices, indices, true)
    }

    /// Full local-space vertex attributes for CPU mesh consumers. Each revision
    /// materializes them at most once. Visibility queries need positions only.
    pub fn vertices(&self) -> &[MeshVertex] {
        match &self.profile {
            None => self.topology.vertices(),
            Some(profile) => self.evaluated_vertices(profile),
        }
    }

    fn evaluated_vertices(&self, profile: &extrusion::Profile) -> &Rc<[MeshVertex]> {
        self.evaluated.get_or_init(|| {
            self.topology
                .vertices
                .iter()
                .map(|v| profile.evaluate(*v))
                .collect()
        })
    }

    fn local_position(&self, index: usize) -> [f64; 3] {
        if let Some(vertices) = self.evaluated.get() {
            return vertices[index].position.map(f64::from);
        }
        let base = self.topology.vertices[index].position;
        self.profile
            .as_ref()
            .map_or(base, |p| p.position(base))
            .map(f64::from)
    }

    /// Triangle indices shared by the rendered and CPU-evaluated surface.
    pub fn indices(&self) -> &[u32] {
        self.topology.indices()
    }

    /// The immutable buffer identity used by the GPU across poses and profile revisions.
    pub fn topology(&self) -> &Rc<MeshTopology> {
        &self.topology
    }

    /// Packed (local Z, scale) pairs for the solid vertex shader, two stops per row.
    pub fn extrusion_parameters(&self) -> Option<&[[f32; 4]; 8]> {
        self.profile.as_ref().map(|p| &p.parameters)
    }

    /// A conventional indexed mesh with this revision's deformation applied.
    /// CPU-only mesh consumers can also borrow the evaluated vertex slice directly.
    pub fn baked(self: &Rc<Self>) -> Rc<Self> {
        let Some(profile) = &self.profile else {
            return self.clone();
        };
        self.baked
            .get_or_init(|| {
                // A CPU deformation changes attributes only. Share the immutable
                // connectivity and its acceleration data with the parametric mesh.
                let topology = Rc::new(MeshTopology {
                    vertices: self.evaluated_vertices(profile).clone(),
                    baked_section_scales: Some(
                        self.topology
                            .vertices
                            .iter()
                            .map(|v| profile.stop(v.position[2] as usize)[1])
                            .collect(),
                    ),
                    indices: self.topology.indices.clone(),
                    surface_vertices: self.topology.surface_vertices.clone(),
                    edges: self.topology.edges.clone(),
                });
                Rc::new(Self {
                    topology,
                    convex: self.convex,
                    bounds: self.bounds,
                    profile: None,
                    evaluated: OnceCell::new(),
                    baked: OnceCell::new(),
                })
            })
            .clone()
    }

    /// Retains a finite, nonsingular affine pose. Matrices are column-major.
    pub fn posed(self: &Rc<Self>, transform: [f64; 16]) -> Option<Rc<PosedMesh>> {
        if !transform.iter().all(|v| v.is_finite())
            || transform[3] != 0.
            || transform[7] != 0.
            || transform[11] != 0.
            || transform[15] != 1.
        {
            return None;
        }
        let determinant = transform[0]
            * (transform[5] * transform[10] - transform[9] * transform[6])
            - transform[4] * (transform[1] * transform[10] - transform[9] * transform[2])
            + transform[8] * (transform[1] * transform[6] - transform[5] * transform[2]);
        if !determinant.is_finite() || determinant.abs() < 1e-12 {
            return None;
        }
        let vertices = OnceCell::new();
        // A finite matrix may still overflow when applied to a large asset.
        if (0..3).any(|axis| {
            let extent = self
                .bounds
                .iter()
                .enumerate()
                .fold(transform[12 + axis].abs(), |sum, (k, b)| {
                    sum + transform[4 * k + axis].abs() * b[0].abs().max(b[1].abs())
                });
            !extent.is_finite()
        }) {
            let points = self.world_vertices(transform);
            if !points.iter().flatten().all(|v| v.is_finite()) {
                return None;
            }
            let _ = vertices.set(points);
        }
        Some(Rc::new(PosedMesh {
            mesh: self.clone(),
            transform,
            vertices,
            silhouette: OnceCell::new(),
            projections: RefCell::new(Vec::new()),
        }))
    }

    fn world_vertices(&self, transform: [f64; 16]) -> Vec<[f64; 3]> {
        (0..self.topology.vertices.len())
            .map(|index| {
                let [x, y, z] = self.local_position(index);
                std::array::from_fn(|i| {
                    transform[i] * x
                        + transform[4 + i] * y
                        + transform[8 + i] * z
                        + transform[12 + i]
                })
            })
            .collect()
    }
}

/// One affine instance of an opaque mesh, in a chosen world/presentation space.
#[derive(Debug)]
pub struct PosedMesh {
    pub mesh: Rc<TriangleMesh>,
    pub transform: [f64; 16],
    vertices: OnceCell<Vec<[f64; 3]>>,
    silhouette: OnceCell<Vec<[f64; 2]>>,
    // Native siblings, physical tiles, and fade views often ask about the same
    // plane. Bound residency even when a stationary solid meets animated planes.
    // Unscrolled, window, and canvas charts share this mounted world pose.
    projections: RefCell<Vec<Rc<ProjectedMesh>>>,
}

impl PosedMesh {
    pub fn vertices(&self) -> &[[f64; 3]] {
        self.vertices
            .get_or_init(|| self.mesh.world_vertices(self.transform))
    }

    /// Convex envelope of the indexed surface in these x/y coordinates.
    /// Use [ProjectedMesh::coverage_path] for a silhouette that can contain holes.
    pub fn silhouette(&self) -> Vec<[f64; 2]> {
        self.silhouette
            .get_or_init(|| {
                convex_hull(
                    self.mesh
                        .topology
                        .surface_vertices
                        .iter()
                        .map(|&i| {
                            let p = self.vertices()[i as usize];
                            [p[0], p[1]]
                        })
                        .collect(),
                )
            })
            .clone()
    }

    /// Convex envelope of the portion closer than a planar UI surface. Edge/plane crossings
    /// are included, so a panel passing through the volume gets the intersection
    /// contour, not merely a subset of the solid's existing silhouette vertices.
    /// Use projected front contours for exact nonconvex coverage. This helper
    /// returns an uncached envelope. Camera-aware consumers use
    /// [`crate::visibility::Relations`] with the actual clipped projection.
    pub fn coverage_in_front(&self, plane: DepthPlane) -> Vec<[f64; 2]> {
        self.compute_front_coverage(plane)
    }

    fn compute_front_coverage(&self, plane: DepthPlane) -> Vec<[f64; 2]> {
        let distances: Vec<_> = self
            .vertices()
            .iter()
            .map(|p| p[2] - plane.depth_at(p[0], p[1]))
            .collect();
        let surface = &self.mesh.topology.surface_vertices;
        if surface.iter().all(|&i| distances[i as usize] > 1e-7) {
            return self.silhouette();
        }
        if surface.iter().all(|&i| distances[i as usize] <= 1e-7) {
            return Vec::new();
        }
        let mut points: Vec<_> = surface
            .iter()
            .copied()
            .filter(|&i| distances[i as usize] > 1e-7)
            .map(|i| {
                let p = self.vertices()[i as usize];
                [p[0], p[1]]
            })
            .collect();
        for &[a, b] in self.mesh.topology.edges.iter() {
            let (a, b) = (a as usize, b as usize);
            let (da, db) = (distances[a], distances[b]);
            if (da > 1e-7) != (db > 1e-7) {
                let t = da / (da - db);
                let (a, b) = (self.vertices()[a], self.vertices()[b]);
                points.push([a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]);
            }
        }
        convex_hull(points)
    }

    /// Nearest surface depth under orthographic viewing, matching the rendered
    /// triangles rather than a different analytic approximation of the solid.
    pub fn depth_at(&self, x: f64, y: f64) -> Option<f64> {
        let mut depth: Option<f64> = None;
        for triangle in self.mesh.indices().chunks_exact(3) {
            let [a, b, c] = [
                self.vertices()[triangle[0] as usize],
                self.vertices()[triangle[1] as usize],
                self.vertices()[triangle[2] as usize],
            ];
            let det = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            if det.abs() < 1e-12 {
                continue;
            }
            let u = ((x - a[0]) * (c[1] - a[1]) - (y - a[1]) * (c[0] - a[0])) / det;
            let v = ((b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0])) / det;
            if u >= -1e-9 && v >= -1e-9 && u + v <= 1. + 1e-9 {
                let z = a[2] + u * (b[2] - a[2]) + v * (c[2] - a[2]);
                depth = Some(depth.map_or(z, |old| old.max(z)));
            }
        }
        depth
    }
}

/// Counterclockwise projected hull. Collinear/duplicate vertices are removed.
pub fn convex_hull(mut points: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    points.retain(|p| p.iter().all(|v| v.is_finite()));
    // Equal x coordinates, including -0 and +0, must be ordered by y.
    points.sort_unstable_by(|a, b| a.partial_cmp(b).expect("finite coordinates"));
    points.dedup();
    if points.len() < 3 {
        return Vec::new();
    }
    let half = |points: Vec<[f64; 2]>| {
        let mut hull: Vec<[f64; 2]> = Vec::new();
        for p in points {
            while hull.len() >= 2 {
                let a = hull[hull.len() - 2];
                let b = hull[hull.len() - 1];
                // A tiny outward turn between nearly vertical sorted edges can
                // still be an extreme point of a wide polygon. Applying an area
                // cutoff at each turn can remove an entire corner.
                if (b[0] - a[0]) * (p[1] - a[1]) > (b[1] - a[1]) * (p[0] - a[0]) {
                    break;
                }
                hull.pop();
            }
            hull.push(p);
        }
        hull.pop();
        hull
    };
    let mut hull = half(points.clone());
    points.reverse();
    hull.extend(half(points));
    if hull.len() < 3 {
        Vec::new()
    } else {
        hull
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn almost_vertical_edges_keep_the_bottom_corner_of_a_wide_hull() {
        let x = 0.8_f64;
        let next_x = f64::from_bits(x.to_bits() + 1);
        let points = vec![[x, -1.], [next_x, -2.], [next_x, -1.], [2., -2.], [3., 0.]];
        let hull = convex_hull(points);
        assert!(hull.contains(&[next_x, -2.]));
    }

    #[test]
    fn signed_zero_sorts_as_one_vertical_edge() {
        let hull = convex_hull(vec![[-0., -1.], [0., -2.], [0., -1.], [1., 0.]]);
        assert_eq!(hull.len(), 3);
        assert!(hull.contains(&[0., -2.]));
    }

    fn identity() -> [f64; 16] {
        [
            1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
        ]
    }

    #[test]
    fn indexed_mesh_validates_attributes_and_bounds_only_the_drawn_surface() {
        let vertex = |x, y| MeshVertex {
            position: [x, y, 3.],
            normal: [0., 0., 1.],
            uv: [0., 0.],
        };
        let vertices = vec![
            vertex(5., 7.),
            vertex(9., 7.),
            vertex(5., 12.),
            vertex(-80., 60.),
        ];
        for indices in [vec![], vec![0, 1], vec![0, 1, 4]] {
            assert!(TriangleMesh::from_triangles(vertices.clone(), indices).is_err());
        }
        for bad in [
            MeshVertex {
                position: [f32::INFINITY, 0., 0.],
                ..vertices[0]
            },
            MeshVertex {
                normal: [0.; 3],
                ..vertices[0]
            },
            MeshVertex {
                uv: [0., f32::NAN],
                ..vertices[0]
            },
        ] {
            assert!(TriangleMesh::from_triangles(vec![bad; 3], vec![0, 1, 2]).is_err());
        }
        let mesh = TriangleMesh::from_triangles(vertices, vec![0, 1, 2]).unwrap();
        let pose = mesh.posed(identity()).unwrap();
        let projection = pose.projected(MeshProjection::new(identity(), false).unwrap());
        assert_eq!(
            projection.conservative_coverage_bounds(),
            Some(kurbo::Rect::new(5., 7., 9., 12.))
        );
        assert_eq!(
            projection.coverage_bounds(),
            projection.conservative_coverage_bounds()
        );
        assert_eq!(projection.depth_at(6., 8.), Some(3.));
        assert!(projection.depth_at(9., 12.).is_none());
        assert_eq!(pose.silhouette(), projection.silhouette());
        assert!(!pose.silhouette().contains(&[-80., 60.]));
    }

    #[test]
    fn cube_faces_have_sharp_outward_normals_and_exact_volume_coverage() {
        let mesh = ConvexMesh::cube();
        assert_eq!(mesh.vertices().len(), 24);
        assert_eq!(mesh.indices().len(), 36);
        for tri in mesh.indices().chunks_exact(3) {
            let [a, b, c] = <[u32; 3]>::try_from(tri)
                .unwrap()
                .map(|i: u32| mesh.vertices()[i as usize]);
            let u: [f32; 3] = std::array::from_fn(|i| b.position[i] - a.position[i]);
            let v: [f32; 3] = std::array::from_fn(|i| c.position[i] - a.position[i]);
            let n = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            assert!((0..3).map(|i| n[i] * a.normal[i]).sum::<f32>() > 0.);
            assert_eq!(a.normal, b.normal);
            assert_eq!(a.normal, c.normal);
        }
        let mut matrix = identity();
        matrix[0] = -2.; // Reflections must retain coverage, independently of winding.
        matrix[5] = 3.;
        matrix[10] = 4.;
        let pose = mesh.posed(matrix).unwrap();
        assert_eq!(pose.depth_at(0., 0.), Some(4.));
        assert_eq!(pose.depth_at(2.1, 0.), None);
        assert_eq!(
            pose.coverage_in_front(DepthPlane {
                coefficients: [0., 0., 5.],
                ..Default::default()
            }),
            Vec::<[f64; 2]>::new()
        );
        assert_eq!(
            pose.silhouette(),
            vec![[-2., -3.], [2., -3.], [2., 3.], [-2., 3.]]
        );
    }

    #[test]
    fn unprojected_coverage_matches_kernel_without_retaining_the_pose() {
        let mesh = ConvexMesh::sphere(64, 32);
        let pose = mesh.posed(identity()).unwrap();
        for i in 0..96 {
            let plane = DepthPlane {
                presentation_layer: 0,
                coefficients: [0.2, -0.1, i as f64 / 40. - 1.2],
                backface: false,
            };
            let expected = pose.compute_front_coverage(plane);
            assert_eq!(pose.coverage_in_front(plane), expected);
            assert_eq!(pose.coverage_in_front(plane), expected);
        }
        let mut transform = identity();
        transform[14] = 2.;
        let moved = mesh.posed(transform).unwrap();
        let plane = DepthPlane {
            presentation_layer: 0,
            coefficients: [0., 0., 0.8],
            backface: false,
        };
        assert_ne!(
            moved.coverage_in_front(plane),
            pose.coverage_in_front(plane)
        );
        let weak = Rc::downgrade(&pose);
        drop(pose);
        assert!(
            weak.upgrade().is_none(),
            "coverage queries do not retain removed poses"
        );
    }

    #[test]
    fn clipped_convex_coverage_matches_triangle_depth() {
        let mesh = ConvexMesh::sphere(40, 20);
        let mut m = identity();
        m[4] = 0.3;
        m[8] = -0.4;
        m[10] = 1.7;
        let pose = mesh.posed(m).unwrap();
        for plane in [
            DepthPlane::default(),
            DepthPlane {
                presentation_layer: 0,
                coefficients: [0.4, -0.2, 0.7],
                backface: false,
            },
            DepthPlane {
                presentation_layer: 0,
                coefficients: [0., 0., 3.],
                backface: false,
            },
        ] {
            let hull = pose.coverage_in_front(plane);
            for y in -20..=20 {
                for x in -20..=20 {
                    let (x, y) = (x as f64 * 0.06 + 0.001, y as f64 * 0.06 + 0.003);
                    let actual = hull.len() >= 3
                        && (0..hull.len()).all(|i| {
                            let a = hull[i];
                            let b = hull[(i + 1) % hull.len()];
                            (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]) >= -1e-9
                        });
                    let expected = pose
                        .depth_at(x, y)
                        .is_some_and(|z| z > plane.depth_at(x, y) + 1e-7);
                    assert_eq!(actual, expected, "at {x},{y}, plane={plane:?}");
                }
            }
        }
        assert_eq!(mesh.indices().len(), 40 * 19 * 6);
        assert!(mesh.posed([0.; 16]).is_none());
    }
}

/// Settled opaque mesh draw, retaining shared topology across replay and motion.
#[derive(Clone, Debug)]
pub struct OpaqueMeshDraw {
    pub mesh: Rc<TriangleMesh>,
    /// Local mesh to unscrolled world, used for lighting.
    pub world: [f64; 16],
    /// Local mesh to homogeneous canvas-content coordinates, with camera clipping.
    pub surface: MeshProjection,
    /// Opaque base paint sampled before surface lighting. For a uniform color, use
    /// `paint: color.into()` when constructing the draw.
    pub paint: OpaqueMeshPaint,
    pub material: crate::ResolvedMaterial,
}
