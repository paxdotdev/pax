//! Static triangle geometry from a self-contained glTF 2.0 binary.
use super::{MeshVertex, TriangleMesh};
use crate::math::{Generic, Transform3, Vector3};
use gltf::accessor::{DataType, Dimensions};
use gltf::{Accessor, Semantic};
use std::collections::HashSet;
use std::rc::Rc;

/// Maximum size of one packaged mesh, including any unused embedded images.
pub const MAX_GLB_BYTES: usize = 32 * 1024 * 1024;
const MAX_VERTICES: usize = 262_144;
const MAX_TRIANGLES: usize = 262_144;
type Matrix = Transform3<Generic>;
type Vector = Vector3<Generic>;

/// Reads one static, opaque triangle primitive in the selected scene. Positions
/// retain glTF meter units and the scene origin. Node transforms are baked
/// before converting from glTF Y-up to Pax Y-down, including normal and winding
/// correction. Appearance comes from the Pax instance. Missing normals are flat.
pub fn decode_glb(bytes: &[u8]) -> Result<Rc<TriangleMesh>, String> {
    if bytes.len() > MAX_GLB_BYTES || bytes.len() < 12 {
        return Err("expected a GLB of at most 32 MiB".into());
    }
    let declared = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    if declared != bytes.len() {
        return Err("GLB file length does not match its header".into());
    }
    let glb = gltf::binary::Glb::from_slice(bytes).map_err(|e| e.to_string())?;
    let root: gltf::json::Root =
        gltf::json::deserialize::from_slice(&glb.json).map_err(|e| format!("glTF JSON: {e}"))?;
    if root.asset.version != "2.0"
        || root
            .asset
            .min_version
            .as_deref()
            .is_some_and(|v| v != "2.0")
    {
        return Err("expected glTF 2.0".into());
    }
    // gltf-json validates POSITION bounds by indexing the accessor directly.
    // Check this reference first so an invalid file can be omitted safely.
    let position = gltf::json::validation::Checked::Valid(Semantic::Positions);
    for primitive in root.meshes.iter().flat_map(|mesh| &mesh.primitives) {
        if primitive
            .attributes
            .get(&position)
            .is_some_and(|i| i.value() >= root.accessors.len())
        {
            return Err("POSITION refers to a missing accessor".into());
        }
    }
    let doc = gltf::Document::from_json(root).map_err(|e| e.to_string())?;
    if doc.animations().len() != 0 || doc.extensions_required().next().is_some() {
        return Err("expected static core glTF without animation or required extensions".into());
    }
    let mut buffers = doc.buffers();
    let buffer = buffers.next().ok_or("missing geometry buffer")?;
    if buffers.next().is_some() || !matches!(buffer.source(), gltf::buffer::Source::Bin) {
        return Err("expected one embedded geometry buffer".into());
    }
    let blob = glb.bin.as_deref().ok_or("missing GLB BIN chunk")?;
    let bin = blob.get(..buffer.length()).ok_or("truncated GLB buffer")?;
    let scene = doc
        .default_scene()
        .or_else(|| (doc.scenes().len() == 1).then(|| doc.scenes().next().unwrap()))
        .ok_or("expected a default scene or a single scene")?;
    let basis = Matrix::scale(Vector::new(1., -1., 1.));
    let mut nodes: Vec<_> = scene.nodes().map(|node| (node, basis)).collect();
    let mut visited = HashSet::new();
    let mut selected = None;
    while let Some((node, parent)) = nodes.pop() {
        if !visited.insert(node.index()) {
            return Err("scene node has multiple parents or a cycle".into());
        }
        let matrix = node.transform().matrix();
        let m = std::array::from_fn(|i| f64::from(matrix[i / 4][i % 4]));
        if !m.iter().all(|v| v.is_finite()) || [m[3], m[7], m[11], m[15]] != [0., 0., 0., 1.] {
            return Err("expected a finite affine node transform".into());
        }
        let world = parent * Matrix::new(m);
        if let Some(mesh) = node.mesh() {
            if selected.is_some() || mesh.primitives().len() != 1 || node.skin().is_some() {
                return Err("expected one mesh instance with one unskinned primitive".into());
            }
            selected = Some((mesh.primitives().next().unwrap(), world));
        }
        nodes.extend(node.children().map(|child| (child, world)));
    }
    let (primitive, world) = selected.ok_or("selected scene has no mesh")?;
    if primitive.mode() != gltf::mesh::Mode::Triangles
        || primitive.morph_targets().len() != 0
        || primitive.material().alpha_mode() != gltf::material::AlphaMode::Opaque
    {
        return Err("expected opaque TRIANGLES without morph targets".into());
    }
    read_primitive(primitive, world, bin)
}

// Validate the last strided element against the declared view and logical BIN
// length before indexing or reserving output. GLB padding is outside that span.
struct Elements<'a> {
    data: &'a [u8],
    stride: usize,
    size: usize,
    count: usize,
}
impl<'a> Elements<'a> {
    fn new(a: &Accessor<'_>, bin: &'a [u8], limit: usize) -> Result<Self, String> {
        if a.sparse().is_some() || a.normalized() || a.count() == 0 || a.count() > limit {
            return Err("unsupported sparse, normalized, empty or oversized mesh accessor".into());
        }
        let view = a.view().ok_or("mesh accessor requires a buffer view")?;
        let size = a.size();
        let stride = view.stride().unwrap_or(size);
        let component_size = a.data_type().size();
        let aligned = view
            .offset()
            .checked_add(a.offset())
            .is_some_and(|o| o % component_size == 0);
        if stride < size
            || stride % component_size != 0
            || !aligned
            || a.offset() % component_size != 0
        {
            return Err("invalid accessor stride or alignment".into());
        }
        let bytes = bin
            .get(view.offset()..)
            .and_then(|b| b.get(..view.length()))
            .and_then(|b| b.get(a.offset()..))
            .ok_or("accessor view outside embedded buffer")?;
        let end = (a.count() - 1)
            .checked_mul(stride)
            .and_then(|v| v.checked_add(size))
            .ok_or("accessor length overflow")?;
        if end > bytes.len() {
            return Err("accessor extends beyond its view".into());
        }
        Ok(Self {
            data: bytes,
            stride,
            size,
            count: a.count(),
        })
    }
    fn get(&self, i: usize) -> &[u8] {
        let start = i * self.stride;
        &self.data[start..start + self.size]
    }
    fn vec3(&self, i: usize) -> [f64; 3] {
        let b = self.get(i);
        std::array::from_fn(|c| {
            f64::from(f32::from_le_bytes(b[4 * c..4 * c + 4].try_into().unwrap()))
        })
    }
}
fn vector_accessor<'a>(a: Accessor<'_>, bin: &'a [u8]) -> Result<Elements<'a>, String> {
    if a.data_type() != DataType::F32 || a.dimensions() != Dimensions::Vec3 {
        return Err("expected a FLOAT VEC3 position or normal".into());
    }
    Elements::new(&a, bin, MAX_VERTICES)
}
fn unit(v: Vector) -> Option<[f32; 3]> {
    let l = v.x.hypot(v.y).hypot(v.z);
    (l.is_finite() && l > 0.).then(|| [(v.x / l) as f32, (v.y / l) as f32, (v.z / l) as f32])
}
fn triangle_indices(
    accessor: Option<Accessor<'_>>,
    vertex_count: usize,
    bin: &[u8],
) -> Result<Vec<u32>, String> {
    let indices: Vec<u32> = if let Some(a) = accessor {
        let ty = a.data_type();
        if a.dimensions() != Dimensions::Scalar
            || !matches!(ty, DataType::U8 | DataType::U16 | DataType::U32)
            || a.view().and_then(|v| v.stride()).is_some()
        {
            return Err("expected packed unsigned triangle indices".into());
        }
        let ix = Elements::new(&a, bin, 3 * MAX_TRIANGLES)?;
        (0..ix.count)
            .map(|i| {
                let b = ix.get(i);
                match ty {
                    DataType::U8 => u32::from(b[0]),
                    DataType::U16 => u32::from(u16::from_le_bytes(b.try_into().unwrap())),
                    _ => u32::from_le_bytes(b.try_into().unwrap()),
                }
            })
            .collect()
    } else {
        (0..vertex_count as u32).collect()
    };
    if indices.len() % 3 != 0 || indices.iter().any(|&i| i as usize >= vertex_count) {
        return Err("invalid triangle index list".into());
    }
    Ok(indices)
}

fn read_primitive(
    p: gltf::Primitive<'_>,
    world: Matrix,
    bin: &[u8],
) -> Result<Rc<TriangleMesh>, String> {
    let pos = vector_accessor(p.get(&Semantic::Positions).ok_or("missing POSITION")?, bin)?;
    let normal = p
        .get(&Semantic::Normals)
        .map(|a| vector_accessor(a, bin))
        .transpose()?;
    if normal.as_ref().is_some_and(|n| n.count != pos.count) {
        return Err("NORMAL count differs from POSITION".into());
    }
    let mut indices = triangle_indices(p.indices(), pos.count, bin)?;
    let inverse = world
        .try_inverse()
        .ok_or("singular or nonfinite mesh transform")?
        .coeffs();
    let m = world.coeffs();
    let axis = |c| Vector::new(m[c], m[c + 1], m[c + 2]);
    // Reflections, including the basis change, reverse the geometric winding.
    if axis(0).cross(axis(4)).dot(axis(8)) < 0. {
        for t in indices.chunks_exact_mut(3) {
            t.swap(1, 2);
        }
    }
    let mut vertices = Vec::with_capacity(pos.count);
    for i in 0..pos.count {
        let [x, y, z] = pos.vec3(i);
        let [x, y, z, _] = world.transform_homogeneous([x, y, z, 1.]);
        let position = [x as f32, y as f32, z as f32];
        if !position.iter().all(|c| c.is_finite()) {
            return Err("nonfinite transformed position".into());
        }
        let n = if let Some(normals) = &normal {
            let [x, y, z] = normals.vec3(i);
            // Normals transform by the inverse transpose of the linear part.
            let d = |c| inverse[c] * x + inverse[c + 1] * y + inverse[c + 2] * z;
            unit(Vector::new(d(0), d(4), d(8))).ok_or("invalid vertex normal")?
        } else {
            [0.; 3]
        };
        vertices.push(MeshVertex {
            position,
            normal: n,
            uv: [0.; 2],
        });
    }
    if normal.is_none() {
        let mut flat = Vec::with_capacity(indices.len());
        for tri in indices.chunks_exact(3) {
            let face = [
                vertices[tri[0] as usize],
                vertices[tri[1] as usize],
                vertices[tri[2] as usize],
            ];
            let [a, b, c] = face.map(|v| {
                let [x, y, z] = v.position.map(f64::from);
                Vector::new(x, y, z)
            });
            let ab = Vector::new(b.x - a.x, b.y - a.y, b.z - a.z);
            let ac = Vector::new(c.x - a.x, c.y - a.y, c.z - a.z);
            if let Some(normal) = unit(ab.cross(ac)) {
                flat.extend(face.map(|v| MeshVertex { normal, ..v }));
            }
        }
        indices = (0..flat.len() as u32).collect();
        vertices = flat;
    }
    TriangleMesh::from_triangles(vertices, indices).map_err(str::to_owned)
}

#[cfg(test)]
mod tests;
