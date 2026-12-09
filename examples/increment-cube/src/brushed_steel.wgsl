// Long, irregular machining marks in face-local coordinates; no animation clock.
fn steel_hash(cell: vec2<f32>) -> f32 {
    let v = fract(cell.xyx * 0.1031);
    let q = v + dot(v, v.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

fn steel_grain(p: vec2<f32>) -> f32 {
    let c = floor(p);
    let f = smoothstep(vec2<f32>(0.0), vec2<f32>(1.0), fract(p));
    return mix(mix(steel_hash(c), steel_hash(c + vec2<f32>(1,0)), f.x),
               mix(steel_hash(c + vec2<f32>(0,1)), steel_hash(c + vec2<f32>(1,1)), f.x), f.y) - 0.5;
}

fn effect(p: vec2<f32>) -> vec4<f32> {
    let coverage = sample_input0(p).a;
    let grain = steel_grain(p / vec2<f32>(46.0, 1.7)) * 0.0475
              + steel_grain(p / vec2<f32>(88.0, 4.3)) * 0.0225;
    let n = scene_world_normal(vec3<f32>(0,0,1));
    let x = scene_world_normal(vec3<f32>(1,0,0));
    let y = scene_world_normal(vec3<f32>(0,1,0));
    let view = scene_view_direction(p);
    var reflection = vec3<f32>(0.0);
    var mask = scene_light_mask();
    while mask != 0u {
        let slot = firstTrailingBit(mask);
        mask &= mask - 1u;
        let light = scene_incident_light(p, slot);
        let half_vector = light.direction + view;
        let h = half_vector / max(length(half_vector), 0.0001);
        let hx = dot(h, x);
        let hy = dot(h, y);
        // Even a round light casts an elongated reflection along the brushing.
        let lobe = exp(-10.0 * hx * hx - 72.0 * hy * hy);
        reflection += light.rgb * max(0.0, dot(n, light.direction)) * (0.13 + 0.96 * lobe);
    }
    let silver = vec3<f32>(0.64, 0.66, 0.68) + grain;
    let ambient = clamp(scene_ambient(), vec3<f32>(0), vec3<f32>(1));
    let energy = reflection / (vec3<f32>(1.0) + reflection);
    let result = silver * (0.82 + 0.16 * ambient) + (1.0 - silver) * energy;
    return vec4<f32>(result * coverage, coverage);
}
