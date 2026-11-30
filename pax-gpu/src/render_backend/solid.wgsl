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
}
@group(0) @binding(0) var<uniform> globals: Globals;
@group(0) @binding(1) var<uniform> scene_lighting: SceneLighting;
@group(0) @binding(2) var<uniform> solids: array<Solid, 32>;
@group(1) @binding(0) var<uniform> depth_range: vec4<f32>;

struct Vertex {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
}
struct Output {
    @builtin(position) position: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) camera_clip: vec2<f32>,
    @location(3) local: vec3<f32>,
    @location(4) @interpolate(flat) instance: u32,
}
@vertex fn vs_main(vertex: Vertex, @builtin(instance_index) instance: u32) -> Output {
    let solid = solids[instance];
    let local = vec4<f32>(vertex.position, 1.0);
    let world = solid.world * local;
    let surface = solid.surface * local;
    let xy = ((surface.xy - globals.origin * surface.w) / globals.resolution) * 2.0 - vec2<f32>(surface.w);
    var out: Output;
    out.position = vec4<f32>(xy.x, -xy.y, (depth_range.y * surface.w - surface.z) * depth_range.z, surface.w);
    out.world = world.xyz;
    out.local = vertex.position;
    out.instance = instance;
    out.normal = solid.normal * vertex.normal;
    out.camera_clip = vec2<f32>(dot(solid.camera_z, local), dot(solid.camera_w, local));
    return out;
}
@fragment fn fs_main(in: Output) -> @location(0) vec4<f32> {
    let solid = solids[in.instance];
    let grain_size = max(0.7, max(length(dpdx(in.local)), length(dpdy(in.local))));
    if (solid.lights.y != 0u && (in.camera_clip.y <= 0.0 || in.camera_clip.x < 0.0 || in.camera_clip.x > in.camera_clip.y)) { discard; }
    return apply_lighting(solid.color, solid.material, in.world, normalize(in.normal), solid.lights.x, in.local / grain_size);
}
