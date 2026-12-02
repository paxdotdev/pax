use super::{MeshTopology, MeshVertex, TriangleMesh};
use std::{
    cell::{OnceCell, RefCell},
    collections::HashMap,
    rc::{Rc, Weak},
};

/// Unit cross-section centered on the extrusion axis. Width and height are supplied by the pose.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ExtrusionSection {
    Ellipse,
    Rectangle,
}

impl ExtrusionSection {
    fn sides(self) -> usize {
        match self {
            Self::Ellipse => 64,
            Self::Rectangle => 4,
        }
    }

    fn point(self, i: usize) -> [f32; 2] {
        let i = i % self.sides();
        match self {
            Self::Ellipse => {
                let (y, x) = (std::f64::consts::TAU * i as f64 / self.sides() as f64).sin_cos();
                [x as f32, y as f32]
            }
            Self::Rectangle => [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]][i],
        }
    }

    /// The closed section's ordered perimeter, without a repeated final point.
    pub fn outline(self) -> impl Iterator<Item = [f32; 2]> {
        (0..self.sides()).map(move |i| self.point(i))
    }

    fn normal(self, edge: usize, vertex: usize) -> [f32; 2] {
        match self {
            Self::Ellipse => self.point(vertex),
            Self::Rectangle => [[0., -1.], [1., 0.], [0., 1.], [-1., 0.]][edge],
        }
    }
}

#[derive(Debug)]
pub(super) struct Profile {
    pub(super) parameters: [[f32; 4]; 8],
}

impl Profile {
    fn new(stops: &[[f32; 2]]) -> Self {
        let mut parameters = [[0.; 4]; 8];
        for (i, &[t, scale]) in stops.iter().enumerate() {
            let offset = 2 * (i % 2);
            parameters[i / 2][offset..offset + 2].copy_from_slice(&[2. * t - 1., scale]);
        }
        Self { parameters }
    }

    pub(super) fn stop(&self, ring: usize) -> [f32; 2] {
        let pair = self.parameters[ring / 2];
        let i = (ring % 2) * 2;
        [pair[i], pair[i + 1]]
    }

    pub(super) fn position(&self, [x, y, ring]: [f32; 3]) -> [f32; 3] {
        let [z, s] = self.stop(ring as usize);
        [x * s, y * s, z]
    }

    pub(super) fn evaluate(&self, v: MeshVertex) -> MeshVertex {
        let position = self.position(v.position);
        let mut normal = v.normal;
        let mut uv = v.uv;
        if normal[2] == 0. {
            let span = v.uv[1] as usize;
            let [a, sa] = self.stop(span);
            let [b, sb] = self.stop(span + 1);
            let dz = f64::from(b) - f64::from(a);
            let ds = f64::from(sb) - f64::from(sa);
            // The wall tangent along the sweep is (x * ds, y * ds, dz).
            // Its normal depends on which side of the pivot this boundary faces.
            let support = f64::from(normal[0]) * f64::from(v.position[0])
                + f64::from(normal[1]) * f64::from(v.position[1]);
            let rise = ds * support;
            let len = dz.hypot(rise);
            normal = [
                (dz / len * f64::from(normal[0])) as f32,
                (dz / len * f64::from(normal[1])) as f32,
                (-rise / len) as f32,
            ];
            uv[1] = (position[2] + 1.) / 2.;
        }
        MeshVertex {
            position,
            normal,
            uv,
        }
    }
}

fn build_topology(section: ExtrusionSection, rings: usize) -> Rc<MeshTopology> {
    let sides = section.sides();
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for span in 0..rings - 1 {
        for edge in 0..sides {
            // Ellipse neighbors share a vertex pair. Rectangle corners and profile
            // creases have separate normals on either side.
            let mut add_pair = |i| {
                let [x, y] = section.point(i);
                let [nx, ny] = section.normal(edge, i);
                for ring in [span, span + 1] {
                    vertices.push(MeshVertex {
                        position: [x, y, ring as f32],
                        normal: [nx, ny, 0.],
                        uv: [i as f32 / sides as f32, span as f32],
                    });
                }
            };
            if edge == 0 || section == ExtrusionSection::Rectangle {
                add_pair(edge);
            }
            add_pair(edge + 1);
            let a = vertices.len() as u32 - 4;
            indices.extend([a, a + 2, a + 3, a, a + 3, a + 1]);
        }
    }
    for (ring, facing) in [(0, -1.), (rings - 1, 1.)] {
        let center = vertices.len() as u32;
        let normal = [0., 0., facing];
        vertices.push(MeshVertex {
            position: [0., 0., ring as f32],
            normal,
            uv: [0.5, 0.5],
        });
        for i in 0..sides {
            let [x, y] = section.point(i);
            vertices.push(MeshVertex {
                position: [x, y, ring as f32],
                normal,
                uv: [(x + 1.) / 2., (y + 1.) / 2.],
            });
            let a = center + 1 + i as u32;
            let b = center + 1 + ((i + 1) % sides) as u32;
            indices.extend(if facing > 0. {
                [center, a, b]
            } else {
                [center, b, a]
            });
        }
    }
    MeshTopology::new(vertices, indices)
}

/// A directed boundary edge of a filled section, with the fill on its left.
pub struct SectionEdge {
    /// Indices of the two ends in the cap's point array.
    pub ends: [u32; 2],
    /// Outward unit XY normals at those ends, in the same coordinates as the points.
    pub normals: [[f32; 2]; 2],
}

/// A tessellated cross-section with holes or islands. Points are relative to the scale pivot.
/// The cap tessellation and boundary tangents survive changes to the number or values of stops.
pub struct TriangulatedSection {
    points: Vec<[f32; 2]>,
    faces: Vec<[u32; 3]>,
    edges: Vec<SectionEdge>,
    bounds: [[f32; 2]; 2],
    rings: RefCell<Option<(usize, Weak<MeshTopology>)>>,
}

impl TriangulatedSection {
    /// Takes counterclockwise cap triangles and the directed edges on the fill boundary.
    pub fn new(
        points: Vec<[f32; 2]>,
        faces: Vec<[u32; 3]>,
        edges: Vec<SectionEdge>,
    ) -> Result<Self, &'static str> {
        if faces.is_empty() || edges.is_empty() || points.iter().flatten().any(|v| !v.is_finite()) {
            return Err("section needs a finite filled outline");
        }
        let mut bounds = [[f32::INFINITY, f32::NEG_INFINITY]; 2];
        for &i in faces
            .iter()
            .flatten()
            .chain(edges.iter().flat_map(|edge| &edge.ends))
        {
            let point = points
                .get(i as usize)
                .ok_or("section index outside point array")?;
            for (bound, &coord) in bounds.iter_mut().zip(point) {
                bound[0] = bound[0].min(coord);
                bound[1] = bound[1].max(coord);
            }
        }
        if edges
            .iter()
            .flat_map(|edge| edge.normals)
            .any(|[x, y]| !x.is_finite() || !y.is_finite() || (x.hypot(y) - 1.).abs() > 1e-4)
        {
            return Err("section edges require finite unit normals");
        }
        Ok(Self {
            points,
            faces,
            edges,
            bounds,
            rings: RefCell::default(),
        })
    }

    /// Sweeps every contour about the same pivot. Equal stop counts reuse the ring buffers.
    /// Returns an error before allocating the ring buffers if the sweep would generate
    /// more than 262,144 vertices or 262,144 triangles, including both caps.
    pub fn extrude(&self, stops: &[[f32; 2]]) -> Result<Rc<TriangleMesh>, &'static str> {
        validate_profile(stops)?;
        let rings = stops.len();
        let mut bounds = [[-1., 1.]; 3];
        for (axis, [min, max]) in self.bounds.into_iter().enumerate() {
            let lo = stops
                .iter()
                .map(|s| min * s[1])
                .fold(f32::INFINITY, f32::min);
            let hi = stops
                .iter()
                .map(|s| max * s[1])
                .fold(f32::NEG_INFINITY, f32::max);
            if !lo.is_finite() || !hi.is_finite() {
                return Err("scaled outline exceeds mesh precision");
            }
            bounds[axis] = [f64::from(lo), f64::from(hi)];
        }
        let mut cache = self.rings.borrow_mut();
        let topology = match cache
            .as_ref()
            .filter(|(count, _)| *count == rings)
            .and_then(|(_, t)| t.upgrade())
        {
            Some(topology) => topology,
            None => {
                let topology = self.build_topology(rings)?;
                *cache = Some((rings, Rc::downgrade(&topology)));
                topology
            }
        };
        Ok(Rc::new(TriangleMesh {
            topology,
            bounds,
            convex: false,
            profile: Some(Profile::new(stops)),
            evaluated: OnceCell::new(),
            baked: OnceCell::new(),
        }))
    }

    fn build_topology(&self, rings: usize) -> Result<Rc<MeshTopology>, &'static str> {
        let (vertex_count, index_count) = sweep_counts(
            self.points.len(),
            self.faces.len(),
            self.edges.len(),
            rings - 1,
        )?;
        let mut vertices = Vec::with_capacity(vertex_count);
        let mut indices = Vec::with_capacity(index_count);
        for (ring, facing) in [(0, -1.), (rings - 1, 1.)] {
            let offset = vertices.len() as u32;
            vertices.extend(self.points.iter().map(|&[x, y]| MeshVertex {
                position: [x, y, ring as f32],
                normal: [0., 0., facing],
                uv: [(x + 1.) * 0.5, (y + 1.) * 0.5],
            }));
            for &[a, b, c] in &self.faces {
                indices
                    .extend((if facing > 0. { [a, b, c] } else { [c, b, a] }).map(|i| offset + i));
            }
        }
        for span in 0..rings - 1 {
            for edge in &self.edges {
                let base = vertices.len() as u32;
                for (end, ring) in [(0, span), (1, span), (1, span + 1), (0, span + 1)] {
                    let [x, y] = self.points[edge.ends[end] as usize];
                    let [nx, ny] = edge.normals[end];
                    vertices.push(MeshVertex {
                        position: [x, y, ring as f32],
                        normal: [nx, ny, 0.],
                        uv: [end as f32, span as f32],
                    });
                }
                indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
            }
        }
        Ok(MeshTopology::new(vertices, indices))
    }
}

// Two cap copies plus four vertices and two triangles per wall panel. Bound both
// the GPU uploads (8 MiB of vertices, 3 MiB of indices) and the CPU connectivity
// derived from those indices. Saturate before comparing, including on wasm32.
fn sweep_counts(
    points: usize,
    faces: usize,
    edges: usize,
    spans: usize,
) -> Result<(usize, usize), &'static str> {
    let panels = edges.saturating_mul(spans);
    let vertices = points
        .saturating_mul(2)
        .saturating_add(panels.saturating_mul(4));
    let triangles = faces.saturating_add(panels).saturating_mul(2);
    if vertices > 262_144 || triangles > 262_144 {
        return Err("Path extrusion exceeds 262,144 vertices or 262,144 triangles; simplify the outline or use fewer profile stops");
    }
    Ok((vertices, 3 * triangles))
}

/// Checks the spatial stop sequence used by an extrusion.
pub fn validate_profile(stops: &[[f32; 2]]) -> Result<(), &'static str> {
    if !(2..=16).contains(&stops.len())
        || stops[0][0] != 0.
        || stops.last().unwrap()[0] != 1.
        || stops
            .iter()
            .any(|&[t, s]| !t.is_finite() || !s.is_finite() || s <= 0.)
        || stops
            .windows(2)
            .any(|p| 2. * p[0][0] - 1. >= 2. * p[1][0] - 1.)
    {
        return Err("profile requires 2–16 distinct increasing stops from t=0 to t=1 with finite positive scales");
    }
    Ok(())
}

/// Sweeps a closed section over positive scale stops and caps both ends.
/// The immutable ring topology is shared. Each revision owns its profile,
/// measured bounds and lazily evaluated CPU vertices.
pub fn extrude(
    section: ExtrusionSection,
    stops: &[[f32; 2]],
) -> Result<Rc<TriangleMesh>, &'static str> {
    validate_profile(stops)?;
    let profile = Profile::new(stops);
    let radius = stops.iter().map(|s| s[1]).fold(0., f32::max);
    // A positive homothetic sweep is convex exactly when its radius is concave.
    let slope = |i| {
        let [a, sa] = profile.stop(i);
        let [b, sb] = profile.stop(i + 1);
        (f64::from(sb) - f64::from(sa)) / (f64::from(b) - f64::from(a))
    };
    let convex = (1..stops.len() - 1).all(|i| slope(i - 1) >= slope(i));
    thread_local! {
        static TOPOLOGIES: RefCell<HashMap<(ExtrusionSection,usize),Weak<MeshTopology>>> = RefCell::new(HashMap::new());
    }
    let key = (section, stops.len());
    let topology = TOPOLOGIES.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(topology) = cache.get(&key).and_then(Weak::upgrade) {
            return topology;
        }
        let topology = build_topology(key.0, key.1);
        cache.insert(key, Rc::downgrade(&topology));
        topology
    });
    let r = f64::from(radius);
    Ok(Rc::new(TriangleMesh {
        topology,
        convex,
        bounds: [[-r, r], [-r, r], [-1., 1.]],
        profile: Some(profile),
        evaluated: OnceCell::new(),
        baked: OnceCell::new(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        math::{Generic, Transform3},
        mesh3::MeshProjection,
        DepthPlane,
    };
    use kurbo::Shape;

    #[test]
    fn compound_mesh_budget_counts_caps_and_every_wall_span_before_allocation() {
        // 4,000 boundary edges across 15 spans yield 60,000 wall panels.
        assert_eq!(
            sweep_counts(11_072, 71_072, 4_000, 15),
            Ok((262_144, 786_432))
        );
        assert!(sweep_counts(11_073, 71_072, 4_000, 15).is_err());
        assert!(sweep_counts(11_072, 71_073, 4_000, 15).is_err());
        assert!(sweep_counts(11_072, 71_072, 4_001, 15).is_err());
        assert!(sweep_counts(usize::MAX, 1, 1, 1).is_err());
        assert!(sweep_counts(1, usize::MAX, 1, 1).is_err());
        assert!(sweep_counts(1, 1, usize::MAX, 15).is_err());
    }

    #[test]
    fn profile_owns_bounds_and_reuses_ring_buffers() {
        let stops = [[0., 0.6], [0.35, 1.4], [1., 0.75]];
        let mesh = extrude(ExtrusionSection::Ellipse, &stops).unwrap();
        assert!(mesh.convex);
        assert!(mesh.evaluated.get().is_none());
        let projection =
            MeshProjection::new(Transform3::<Generic>::identity().coeffs(), false).unwrap();
        let bounds = mesh
            .projected(projection, None)
            .conservative_coverage_bounds()
            .unwrap();
        assert_eq!(bounds.x1, f64::from(1.4_f32));
        assert_eq!(bounds.y0, -bounds.x1);
        assert!(
            mesh.evaluated.get().is_none(),
            "broad culling evaluates no vertices"
        );
        let edited = extrude(ExtrusionSection::Ellipse, &[[0., 1.], [0.6, 0.3], [1., 1.]]).unwrap();
        assert!(Rc::ptr_eq(mesh.topology(), edited.topology()));
        assert!(!edited.convex);
        let another = extrude(ExtrusionSection::Ellipse, &[[0., 1.], [1., 1.]]).unwrap();
        assert!(!Rc::ptr_eq(mesh.topology(), another.topology()));
        for invalid in [
            vec![],
            vec![[0., 1.]],
            vec![[0., 1.], [0., 0.5], [1., 1.]],
            vec![[0., 1.], [1., 0.]],
            vec![[0., 1.], [1., -1.]],
            vec![[0.1, 1.], [1., 1.]],
            vec![[0., 1.], [1., f32::NAN]],
            vec![[0., 1.]; 17],
        ] {
            assert!(extrude(ExtrusionSection::Ellipse, &invalid).is_err());
        }
    }

    #[test]
    fn visibility_uses_positions_and_releases_the_cached_cpu_mesh() {
        let stops: Vec<_> = (0..15)
            .map(|i| [i as f32 / 14., 0.8 + (i % 3) as f32 * 0.1])
            .collect();
        let mesh = extrude(ExtrusionSection::Ellipse, &stops).unwrap();
        let view = mesh.projected(
            MeshProjection::new(Transform3::<Generic>::identity().coeffs(), false).unwrap(),
            None,
        );
        assert_eq!(view.depth_bounds(), Some([-1., 1.]));
        assert_eq!(view.depth_at(0.1, 0.2), Some(1.));
        assert!(view.coverage_path().contains((0.2, 0.2).into()));
        assert!(!view.front_contours(DepthPlane::default()).is_empty());
        assert!(
            mesh.evaluated.get().is_none(),
            "visibility must not allocate deformed lighting attributes"
        );
        let baked = mesh.baked();
        assert!(Rc::ptr_eq(&baked, &mesh.baked()));
        assert!(std::ptr::eq(baked.vertices(), mesh.vertices()));
        assert!(std::ptr::eq(baked.indices(), mesh.indices()));
        let base = Rc::downgrade(mesh.topology());
        let cpu = Rc::downgrade(&baked);
        drop(view);
        drop(mesh);
        drop(baked);
        assert!(base.upgrade().is_none() && cpu.upgrade().is_none());
    }

    #[test]
    fn winding_and_normals_face_outward_at_caps_corners_and_profile_creases() {
        for section in [ExtrusionSection::Ellipse, ExtrusionSection::Rectangle] {
            let mesh = extrude(section, &[[0., 1.], [0.5, 0.45], [1., 1.1]]).unwrap();
            let verts = mesh.vertices();
            for indices in mesh.indices().chunks_exact(3) {
                let [a, b, c] = [indices[0], indices[1], indices[2]].map(|i| verts[i as usize]);
                let sub =
                    |v: [f32; 3], w: [f32; 3]| -> [f32; 3] { std::array::from_fn(|i| v[i] - w[i]) };
                let [x, y, z] = sub(b.position, a.position);
                let [u, v, w] = sub(c.position, a.position);
                let face = [y * w - z * v, z * u - x * w, x * v - y * u];
                for vertex in [a, b, c] {
                    assert!(
                        face.iter()
                            .zip(vertex.normal)
                            .map(|(a, b)| a * b)
                            .sum::<f32>()
                            > 0.
                    );
                    assert!((vertex.normal.iter().map(|n| n * n).sum::<f32>() - 1.).abs() < 1e-5);
                }
            }
            assert_eq!(
                verts.iter().filter(|v| v.normal == [0., 0., 1.]).count(),
                section.sides() + 1
            );
            let wall: Vec<_> = verts
                .iter()
                .filter(|v| v.position[2] == 0. && v.normal[2] != 0.)
                .collect();
            assert!(wall.iter().any(|v| v.normal[2] > 0.) && wall.iter().any(|v| v.normal[2] < 0.));
        }
    }

    #[test]
    fn neck_depth_and_receiver_coverage_agree_after_projection_and_camera_cut() {
        let mesh = extrude(
            ExtrusionSection::Ellipse,
            &[[0., 0.8], [0.3, 1.2], [0.75, 0.32], [1., 0.7]],
        )
        .unwrap();
        for (perspective, cut) in [(0., false), (0.14, false), (0.14, true)] {
            // Looking across the sweep exposes the neck. The near plane slices through its side.
            let matrix = [
                1.,
                0.,
                0.,
                0.,
                0.,
                0.12,
                0.68,
                perspective,
                0.,
                1.,
                0.,
                0.,
                0.,
                0.,
                0.4,
                1.,
            ];
            let projected = mesh.projected(MeshProjection::new(matrix, cut).unwrap(), None);
            let full = projected.coverage_path();
            let receiver = DepthPlane {
                presentation_layer: 0,
                backface: false,
                coefficients: [0.05, 0.12, 0.35],
            };
            let front = projected.front_contours(receiver);
            let mut covered = kurbo::BezPath::new();
            for poly in front {
                covered.move_to((poly[0][0], poly[0][1]));
                for p in &poly[1..] {
                    covered.line_to((p[0], p[1]));
                }
                covered.close_path();
            }
            for i in -12..13 {
                for j in -10..11 {
                    let p = kurbo::Point::new(i as f64 * 0.093 + 0.013, j as f64 * 0.096 + 0.021);
                    let depth = projected.depth_at(p.x, p.y);
                    assert_eq!(full.contains(p), depth.is_some());
                    assert_eq!(
                        covered.contains(p),
                        depth.is_some_and(|z| z > receiver.depth_at(p.x, p.y) + 1e-7)
                    );
                }
            }
            assert!(
                !full.contains((0.88, 0.53).into()),
                "neck gap filled by a hull"
            );
        }
    }
}
