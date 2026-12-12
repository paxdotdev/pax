struct Globals {
    resolution: vec2<f32>, dpr: vec2<f32>, origin: vec2<f32>, _padding: vec2<f32>,
}
struct Solid {
    world: mat4x4<f32>,
    surface: mat4x4<f32>,
    camera_z: vec4<f32>,
    camera_w: vec4<f32>,
    normal: mat3x3<f32>,
    color: vec4<f32>,
    material: Material,
    lights: vec4<u32>,
    profile: array<vec4<f32>, 8>,
}
@group(0) @binding(0) var<uniform> globals: Globals;
@group(0) @binding(1) var<uniform> scene_lighting: SceneLighting;
@group(0) @binding(2) var<uniform> solids: array<Solid, 32>;
@group(0) @binding(3) var<uniform> section_gradients: array<Gradient, 32>;
@group(1) @binding(0) var<uniform> depth_range: vec4<f32>;

struct Vertex {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) section: vec2<f32>,
}
struct Output {
    @builtin(position) position: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) camera_clip: vec2<f32>,
    @location(3) local: vec3<f32>,
    @location(4) @interpolate(flat) instance: u32,
    @location(5) section_scale: f32,
}
// Ring and span indices are vertex attributes of the reusable extrusion topology.
fn profile_stop(instance: u32, ring: u32) -> vec2<f32> {
    let pair = solids[instance].profile[ring / 2u];
    return select(pair.xy, pair.zw, (ring & 1u) != 0u);
}
@vertex fn vs_main(vertex: Vertex, @builtin(instance_index) instance: u32) -> Output {
    let solid = solids[instance];
    var position = vertex.position;
    var normal = vertex.normal;
    var section_scale = vertex.section.y;
    if (solid.lights.z != 0u) {
        let stop = profile_stop(instance, u32(position.z));
        section_scale = stop.y;
        position = vec3<f32>(position.xy * stop.y, stop.x);
        if (normal.z == 0.0) {
            let span = u32(vertex.section.x);
            let d = profile_stop(instance, span + 1u) - profile_stop(instance, span);
            let slope = d / max(d.x, abs(d.y));
            normal = normalize(vec3<f32>(normal.xy * slope.x, -slope.y * dot(normal.xy, vertex.position.xy)));
        }
    }
    let local = vec4<f32>(position, 1.0);
    let world = solid.world * local;
    let surface = solid.surface * local;
    let xy = ((surface.xy - globals.origin * surface.w) / globals.resolution) * 2.0 - vec2<f32>(surface.w);
    var out: Output;
    out.position = vec4<f32>(xy.x, -xy.y, (depth_range.y * surface.w - surface.z) * depth_range.z, surface.w);
    out.world = world.xyz;
    out.local = position;
    out.instance = instance;
    out.section_scale = section_scale;
    out.normal = solid.normal * normal;
    out.camera_clip = vec2<f32>(dot(solid.camera_z, local), dot(solid.camera_w, local));
    return out;
}
@fragment fn fs_main(in: Output) -> @location(0) vec4<f32> {
    let solid = solids[in.instance];
    let grain_size = max(0.7, max(length(dpdx(in.local)), length(dpdy(in.local))));
    if (solid.lights.y != 0u && (in.camera_clip.y <= 0.0 || in.camera_clip.x < 0.0 || in.camera_clip.x > in.camera_clip.y)) { discard; }
    var color = solid.color;
    if solid.lights.w != 0u {
        let paint = section_gradients[in.instance];
        // A tapered wall is a trapezoid. Undo the interpolated section scale
        // here so its two triangles agree on the original cross-section.
        let source = in.local.xy / in.section_scale;
        let segment = gradient_segment(paint.stops_set1, paint.stops_set2, paint.stop_count,
                                       dot(source - paint.position, paint.main_axis));
        color = mix(section_gradients[in.instance].colors[segment.left],
                    section_gradients[in.instance].colors[segment.right], segment.weight);
    }
    return apply_lighting(color, solid.material, in.world, normalize(in.normal), solid.lights.x, in.local / grain_size);
}
