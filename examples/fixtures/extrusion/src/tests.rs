use kurbo::Shape;
use pax_kit::{mesh3::glb::decode_glb, DepthPlane};

#[test]
fn backdrop_covers_the_visible_part_of_a_scrolled_panel_during_a_cut() {
    use super::Example;
    use pax_kit::{
        camera::{Camera, CameraProjection},
        math::{Point3, Transform3, Vector3},
    };

    for (width, height) in [(980., 940.), (390., 844.), (844., 390.)] {
        let distance = Example::camera_distance(height);
        let projection = CameraProjection::perspective(
            (width, height),
            60_f64.to_radians(),
            distance - 12.,
            10_000.,
        )
        .unwrap();
        let view = Transform3::translate(Vector3::new(-width / 2., -height / 2., -distance));
        let camera: Camera = Camera::new(view, projection).unwrap();
        let dx = Example::backdrop_bleed(width, height) / 2.;
        let dy = Example::backdrop_bleed(height, height) / 2.;
        let z = Example::backdrop_z();

        // Full page, a panel scrolled past the top, and one entering from below.
        for (left, top, right, bottom) in [
            (0., 0., width, height),
            (width * 0.04, -180., width * 0.96, 64.),
            (width * 0.04, height - 84., width * 0.96, height + 160.),
        ] {
            let first = camera
                .project(Point3::new(left - dx, top - dy, z))
                .unwrap()
                .position;
            let last = camera
                .project(Point3::new(right + dx, bottom + dy, z))
                .unwrap()
                .position;
            assert!(first.x <= left + 1e-8 && first.y <= top.max(0.) + 1e-8);
            assert!(last.x >= right - 1e-8 && last.y >= bottom.min(height) - 1e-8);
        }
    }
}

#[test]
fn blender_torus_preserves_the_aperture_through_camera_and_receiver_cuts() {
    let mesh = decode_glb(include_bytes!("../assets/models/torus.glb")).unwrap();
    assert_eq!(
        (mesh.vertices().len(), mesh.indices().len() / 3),
        (384, 768)
    );
    for (perspective, cut) in [(0., false), (0.14, false), (0.14, true)] {
        let matrix = [
            1.,
            0.,
            0.,
            0.,
            0.,
            0.87,
            0.5,
            perspective,
            0.,
            -0.5,
            0.87,
            0.,
            0.,
            0.,
            0.85,
            1.,
        ];
        let projection = mesh.projected(
            pax_kit::mesh3::MeshProjection::new(matrix, cut).unwrap(),
            None,
        );
        let coverage = projection.coverage_path();
        assert!(!coverage.contains((0., 0.).into()));
        assert!(coverage.contains((0.72, 0.).into()));
        let plane = DepthPlane {
            coefficients: [0.02, 0.08, 0.91],
            ..Default::default()
        };
        let mut front = kurbo::BezPath::new();
        for poly in projection.front_contours(plane) {
            front.move_to((poly[0][0], poly[0][1]));
            for p in &poly[1..] {
                front.line_to((p[0], p[1]));
            }
            front.close_path();
        }
        for i in -12..=12 {
            for j in -12..=12 {
                let p = kurbo::Point::new(i as f64 * 0.083 + 0.013, j as f64 * 0.082 + 0.011);
                let depth = projection.depth_at(p.x, p.y);
                assert_eq!(coverage.contains(p), depth.is_some());
                assert_eq!(
                    front.contains(p),
                    depth.is_some_and(|z| z > plane.depth_at(p.x, p.y) + 1e-7)
                );
            }
        }
    }
}

#[test]
fn cesium_interleaved_box_retains_bounds_and_distinct_face_normals() {
    let mesh = decode_glb(include_bytes!("../assets/models/BoxInterleaved.glb")).unwrap();
    assert_eq!(mesh.vertices().len(), 24);
    assert_eq!(mesh.indices().len(), 36);
    assert_eq!(mesh.local_bounds(), [[-0.5, 0.5]; 3]);
    let mut normals = Vec::new();
    for vertex in mesh.vertices() {
        if !normals.contains(&vertex.normal) {
            normals.push(vertex.normal);
        }
    }
    assert_eq!(normals.len(), 6);
}
