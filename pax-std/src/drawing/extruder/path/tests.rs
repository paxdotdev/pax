use super::*;
use pax_runtime::api::mesh3::{MeshVertex, TriangleMesh};

fn prism(path: &BezPath, bounds: Rect) -> SourceResult<Rc<TriangleMesh>> {
    tessellate(path, bounds, [0.; 2])?.extrude(&[[0., 1.], [1., 1.]])
}
use kurbo::Point;
use std::collections::BTreeMap;

#[test]
fn walls_follow_only_the_nonzero_boundary_and_caps_preserve_islands_and_holes() {
    for d in [
        // Hole, an island inside it, and a same-winding fully covered contour.
        "M0 0H100V80H0Z M20 20V60H80V20Z M40 30H60V50H40Z M4 4H12V12H4Z",
        // Overlap on two collinear edges, including an edge that ends mid-span.
        "M0 0H60V40H0Z M30 0H90V40H30Z M40 40H80V60H40Z",
        // Opposite winding on an overlap cancels that material.
        "M0 0H60V50H0Z M30 10V70H90V10Z",
        // A crossing makes two lobes that touch along a vertical edge.
        "M0 0L80 60L0 60L80 0Z",
        // The fill implicitly closes the last contour.
        "M0 0H70V60H0Z M15 12V45H55V12",
    ] {
        let path = BezPath::from_svg(d).unwrap();
        let bounds = path.bounding_box();
        let mesh = prism(&path, bounds).unwrap();
        let position = |v: MeshVertex| {
            Point::new(
                bounds.center().x + f64::from(v.position[0]) * bounds.width() / 2.,
                bounds.center().y + f64::from(v.position[1]) * bounds.height() / 2.,
            )
        };
        let mut edges = BTreeMap::new();
        let mut area = 0.;
        for tri in mesh.indices().chunks_exact(3) {
            let v = [tri[0], tri[1], tri[2]].map(|i| mesh.vertices()[i as usize]);
            let [a, b, c] = v.map(position);
            if v[0].normal[2] == 1. {
                let twice_area = (b - a).cross(c - a);
                assert!(twice_area > 0.);
                area += twice_area / 2.;
            } else if v[0].normal[2] == -1. {
                assert!((b - a).cross(c - a) < 0.);
            } else {
                // Inverse-transpose the unit mesh normal into source pixels.
                let n = kurbo::Vec2::new(
                    f64::from(v[0].normal[0]) / bounds.width(),
                    f64::from(v[0].normal[1]) / bounds.height(),
                )
                .normalize()
                    * 0.01;
                let mid = if a == b { a.midpoint(c) } else { a.midpoint(b) };
                assert!(
                    path.contains(mid - n) && !path.contains(mid + n),
                    "interior or reversed wall at {mid:?} in {d}"
                );
            }
            for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                let bits =
                    |v: MeshVertex| v.position.map(|f| if f == 0. { 0 } else { f.to_bits() });
                let (a, b) = (bits(v[a]), bits(v[b]));
                *edges.entry((a.min(b), a.max(b))).or_insert(0_i32) += if a < b { 1 } else { -1 };
            }
        }
        assert!(
            edges.values().all(|&balance| balance == 0),
            "unpaired face edges in {d}"
        );
        let p = mesh
            .posed(super::super::Matrix::identity().coeffs())
            .unwrap();
        let mut filled = 0;
        for y in 0..bounds.height() as usize {
            for x in 0..bounds.width() as usize {
                let q = Point::new(x as f64 + 0.37, y as f64 + 0.51);
                let inside = path.contains(q);
                let hit = p.depth_at(
                    2. * q.x / bounds.width() - 1.,
                    2. * q.y / bounds.height() - 1.,
                );
                assert_eq!(inside, hit.is_some(), "at {q:?} in {d}");
                if inside {
                    filled += 1;
                }
            }
        }
        assert!(
            (area - filled as f64).abs() < 1e-3,
            "cap area {area} vs {filled} in {d}"
        );
    }
}

#[test]
fn empty_and_cancelled_fills_have_no_solid() {
    for d in ["M0 0L20 20", "M0 0H20V20H0Z M0 0V20H20V0Z"] {
        let p = BezPath::from_svg(d).unwrap();
        assert!(prism(&p, p.bounding_box()).is_err());
    }
}

#[test]
fn curve_tangents_light_the_outer_wall_and_the_inside_of_a_round_hole() {
    use kurbo::{Circle, Shape};
    let ring = Circle::new((0., 0.), 40.).to_path(0.01);
    let hole = Circle::new((0., 0.), 20.).to_path(0.01).reverse_subpaths();
    let mut path = ring;
    path.extend(hole.elements().iter().copied());
    // Make the authored shape non-square to check the normal's coordinate space.
    let path = Affine::scale_non_uniform(2., 1.) * path;
    let mesh = prism(&path, path.bounding_box()).unwrap();
    let mut outer = 0;
    let mut inner = 0;
    for v in mesh.vertices().iter().filter(|v| v.normal[2] == 0.) {
        let [x, y, _] = v.position;
        let r = x.hypot(y);
        let sign = if r > 0.75 {
            outer += 1;
            1.
        } else {
            inner += 1;
            -1.
        };
        let expected = [sign * x / r, sign * y / r];
        assert!(
            (v.normal[0] - expected[0]).hypot(v.normal[1] - expected[1]) < 0.005,
            "wrong curve normal at {:?}: {:?} vs {expected:?}",
            v.position,
            v.normal
        );
    }
    assert!(outer > 40 && inner > 40);
    // Closing a single open quadratic produces a straight base with hard corners.
    let arch = BezPath::from_svg("M0 0 Q50 100 100 0 Z").unwrap();
    let mesh = prism(&arch, arch.bounding_box()).unwrap();
    let mut base = 0;
    let mut curved = 0;
    for v in mesh.vertices().iter().filter(|v| v.normal[2] == 0.) {
        if v.position[1] == -1. && v.normal == [0., -1., 0.] {
            base += 1;
        } else {
            // In centered unit coordinates the arc is y = 1 - 2x².
            let slope = 4. * v.position[0];
            let length = slope.hypot(1.);
            assert!((v.normal[0] - slope / length).hypot(v.normal[1] - 1. / length) < 0.001);
            curved += 1;
        }
    }
    assert!(base >= 4 && curved > 12);
}

#[test]
fn a_folded_cap_sliver_has_one_continuous_rim() {
    // The sweep connected B-C to B-D-C. Rounding D one f32 step inward
    // reverses the tiny bridge's signed area. Extruding its three edges
    // would put opposite-facing, nearly coplanar walls on the sloping rim.
    let d = f32::from_bits(1_f32.to_bits() - 1);
    let vertices = [(0., 0.), (2., 0.), (0., 2.), (1., d)]
        .map(|(x, y)| CapPoint {
            position: lyon_tessellation::path::math::point(x, y),
            sources: 0..0,
        })
        .into();
    let cap = VertexBuffers {
        vertices,
        indices: vec![0, 2, 1, 1, 2, 3],
    };
    let faces = conforming_caps(&cap);
    let mut edges = BTreeSet::new();
    for [a, b, c] in faces {
        for (u, v) in [(a, b), (b, c), (c, a)] {
            if !edges.remove(&(v, u)) {
                edges.insert((u, v));
            }
        }
    }
    assert_eq!(edges, BTreeSet::from([(0, 1), (1, 3), (3, 2), (2, 0)]));
}

#[test]
fn compound_profile_reuses_rings_and_lights_sloping_inner_and_outer_walls() {
    // All material lies to the right of the pivot in unit-section coordinates.
    // The wall facing left at the hole and the one facing left on the outside
    // have different slopes, even though their original normals are the same.
    let path = BezPath::from_svg("M0 0H100V100H0Z M25 25V75H75V25Z").unwrap();
    let section = tessellate(&path, path.bounding_box(), [2., 0.]).unwrap();
    let stops = [[0., 1.], [0.25, 0.5], [1., 1.5]];
    let mesh = section.extrude(&stops).unwrap();
    assert_eq!(mesh.local_bounds(), [[0.5, 4.5], [-1.5, 1.5], [-1., 1.]]);
    let edited = section
        .extrude(&[[0., 1.], [0.75, 0.9], [1., 0.2]])
        .unwrap();
    assert!(Rc::ptr_eq(mesh.topology(), edited.topology()));
    let fewer = section.extrude(&[[0., 1.], [1., 0.5]]).unwrap();
    assert!(!Rc::ptr_eq(mesh.topology(), fewer.topology()));

    let baked = mesh.baked();
    let scales = baked.topology().baked_section_scales().unwrap();
    let raw = mesh.topology().vertices();
    for (i, vertex) in baked.vertices().iter().enumerate() {
        let v = raw[i];
        let ring = v.position[2] as usize;
        assert_eq!(scales[i], stops[ring][1]);
        for axis in 0..2 {
            assert_eq!(vertex.position[axis], v.position[axis] * scales[i]);
        }
    }
    // Rectilinear edges have exact planar normals. Include both triangles of
    // every wall span and check each corner on the duplicated crease rings.
    for tri in mesh.indices().chunks_exact(3) {
        let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| baked.vertices()[i as usize]);
        let sub = |p: [f32; 3], q: [f32; 3]| -> [f32; 3] { std::array::from_fn(|i| p[i] - q[i]) };
        let [x, y, z] = sub(b.position, a.position);
        let [u, v, w] = sub(c.position, a.position);
        let face = [y * w - z * v, z * u - x * w, x * v - y * u];
        let len = face[0].hypot(face[1]).hypot(face[2]);
        for vertex in [a, b, c] {
            for axis in 0..3 {
                assert!((vertex.normal[axis] - face[axis] / len).abs() < 1e-5);
            }
        }
    }
}
