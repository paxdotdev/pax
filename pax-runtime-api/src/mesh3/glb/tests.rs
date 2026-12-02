use super::decode_glb;
use serde_json::{json, Value};

fn triangle() -> (Value, Vec<u8>) {
    let positions = [[0f32, 0., 0.], [1., 0., 0.], [0., 1., 1.]];
    let bin = positions
        .into_iter()
        .flatten()
        .flat_map(f32::to_le_bytes)
        .collect();
    let scene = json!({
        "asset":{"version":"2.0"}, "scene":0, "scenes":[{"nodes":[0]}],
        "nodes":[{"children":[1],"translation":[7,11,13]}, {"mesh":0,"scale":[2,3,4]}],
        "buffers":[{"byteLength":36}],
        "bufferViews":[{"buffer":0,"byteLength":36}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3",
                     "min":[0,0,0],"max":[1,1,1]}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}]
    });
    (scene, bin)
}

fn pack(scene: &Value, bin: &[u8]) -> Vec<u8> {
    let mut json = serde_json::to_vec(scene).unwrap();
    json.resize(json.len().next_multiple_of(4), b' ');
    let mut data = bin.to_vec();
    data.resize(data.len().next_multiple_of(4), 0);
    let len = (28 + json.len() + data.len()) as u32;
    let mut bytes = b"glTF".to_vec();
    for word in [2, len, json.len() as u32] {
        bytes.extend(word.to_le_bytes());
    }
    bytes.extend(b"JSON");
    bytes.extend(json);
    bytes.extend((data.len() as u32).to_le_bytes());
    bytes.extend(b"BIN\0");
    bytes.extend(data);
    bytes
}

#[test]
fn unindexed_affine_scene_preserves_face_orientation_and_builds_flat_normals() {
    let (scene, bin) = triangle();
    let mesh = decode_glb(&pack(&scene, &bin)).unwrap();
    assert_eq!(mesh.local_bounds(), [[7., 9.], [-14., -11.], [13., 17.]]);
    // The Y reflection reverses triangle order. Both the original glTF face
    // normal (0,-1,1) and the reconstructed unit normal face positive Y and Z.
    assert_eq!(
        mesh.vertices()
            .iter()
            .map(|v| v.position)
            .collect::<Vec<_>>(),
        [[7., -11., 13.], [7., -14., 17.], [9., -11., 13.]]
    );
    for vertex in mesh.vertices() {
        assert_eq!(vertex.normal, [0., 0.8, 0.6]);
    }
    assert_eq!(mesh.indices(), &[0, 1, 2]);
}

#[test]
fn authored_normals_use_the_inverse_transpose_and_mirrored_nodes_fix_winding() {
    let (mut scene, mut bin) = triangle();
    scene["nodes"][1]["scale"] = json!([-2, 3, 4]);
    let component = 1.0 / 2f32.sqrt();
    for _ in 0..3 {
        for float in [0., -component, component] {
            bin.extend(float.to_le_bytes());
        }
    }
    scene["buffers"][0]["byteLength"] = json!(72);
    scene["bufferViews"]
        .as_array_mut()
        .unwrap()
        .push(json!({"buffer":0,"byteOffset":36,"byteLength":36}));
    scene["accessors"]
        .as_array_mut()
        .unwrap()
        .push(json!({"bufferView":1,"componentType":5126,"count":3,"type":"VEC3"}));
    scene["meshes"][0]["primitives"][0]["attributes"]["NORMAL"] = json!(1);
    let mesh = decode_glb(&pack(&scene, &bin)).unwrap();
    assert_eq!(mesh.indices(), &[0, 1, 2]);
    assert_eq!(mesh.local_bounds(), [[5., 7.], [-14., -11.], [13., 17.]]);
    for vertex in mesh.vertices() {
        assert_eq!(vertex.normal, [0., 0.8, 0.6]);
    }
}

#[test]
fn unsigned_indices_skip_padding_and_validate_references() {
    for (ty, width) in [(5121, 1), (5123, 2), (5125, 4)] {
        let (mut scene, mut bin) = triangle();
        scene["meshes"][0]["primitives"][0]["indices"] = json!(1);
        scene["bufferViews"]
            .as_array_mut()
            .unwrap()
            .push(json!({"buffer":0,"byteOffset":36,"byteLength":3*width}));
        scene["accessors"]
            .as_array_mut()
            .unwrap()
            .push(json!({"bufferView":1,"componentType":ty,"count":3,"type":"SCALAR"}));
        for index in [0u32, 1, 2] {
            bin.extend(&index.to_le_bytes()[..width]);
        }
        scene["buffers"][0]["byteLength"] = json!(bin.len());
        assert_eq!(decode_glb(&pack(&scene, &bin)).unwrap().indices().len(), 3);
        bin[36] = 4;
        assert!(decode_glb(&pack(&scene, &bin)).is_err());
    }
}

#[test]
fn unsupported_or_malformed_files_do_not_produce_partial_geometry() {
    let (source, bin) = triangle();
    for (location, replacement) in [
        ("/asset/version", json!("1.0")),
        ("/scenes/0/nodes", json!([0, 1])),
        ("/nodes/1", json!({"mesh":0,"children":[0]})),
        ("/nodes/1/scale", json!([1, 0, 1])),
        ("/meshes/0/primitives/0/attributes/POSITION", json!(16)),
        (
            "/meshes/0/primitives/0",
            json!({"attributes":{"POSITION":0},"mode":1}),
        ),
        (
            "/meshes/0/primitives/0",
            json!({"attributes":{"POSITION":0},"targets":[{"POSITION":0}]}),
        ),
        (
            "/meshes/0/primitives",
            json!([{"attributes":{"POSITION":0}},{"attributes":{"POSITION":0}}]),
        ),
        ("/buffers/0", json!({"byteLength":36,"uri":"external.bin"})),
        (
            "/bufferViews/0",
            json!({"buffer":0,"byteOffset":4,"byteLength":36}),
        ),
        (
            "/bufferViews/0",
            json!({"buffer":0,"byteLength":36,"byteStride":8}),
        ),
        ("/buffers/0/byteLength", json!(4096)),
        ("/accessors/0/count", json!(262145)),
        ("/accessors/0/count", json!(2)),
    ] {
        let mut scene = source.clone();
        *scene.pointer_mut(location).unwrap() = replacement;
        assert!(
            decode_glb(&pack(&scene, &bin)).is_err(),
            "{location}: {scene}"
        );
    }

    let mut skinned = source.clone();
    skinned["skins"] = json!([{"joints":[0]}]);
    skinned["nodes"][1]["skin"] = json!(0);
    assert!(decode_glb(&pack(&skinned, &bin)).is_err());

    let mut sparse = source.clone();
    sparse["accessors"][0]["sparse"] = json!({
        "count":1, "indices":{"bufferView":0,"componentType":5121}, "values":{"bufferView":0}
    });
    assert!(decode_glb(&pack(&sparse, &bin)).is_err());

    let mut animated = source.clone();
    animated["animations"] = json!([{"channels":[],"samplers":[]}]);
    assert!(decode_glb(&pack(&animated, &bin)).is_err());

    let mut extended = source.clone();
    extended["extensionsRequired"] = json!(["KHR_draco_mesh_compression"]);
    assert!(decode_glb(&pack(&extended, &bin)).is_err());

    for mode in ["BLEND", "MASK"] {
        let mut scene = source.clone();
        scene["materials"] = json!([{"alphaMode":mode}]);
        scene["meshes"][0]["primitives"][0]["material"] = json!(0);
        assert!(decode_glb(&pack(&scene, &bin)).is_err());
    }
    let mut bytes = pack(&source, &bin);
    bytes.pop();
    assert!(decode_glb(&bytes).is_err());
    let mut bin = bin;
    bin[..4].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(decode_glb(&pack(&source, &bin)).is_err());
}
