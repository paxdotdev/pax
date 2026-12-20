// q is measured in radii about the center of the bezel or the moving cap.
fn enamel(p: vec2<f32>, q: vec2<f32>, cap: bool) -> vec3<f32> {
    let r = length(q);
    // The shallow dish turns up toward the lip, then rolls out into the side wall.
    let lip = (r - 0.81) / 0.19;
    let dish = -0.35 * r * (1.0 - smoothstep(-0.65, 0.27, lip));
    let roll = dish + 1.48 * pow(max(lip, 0.0), 1.45);
    let ring = 1.52 * sin(clamp((r - 0.918) / 0.082, -1.0, 1.0) * 1.57);
    let angle = select(ring, roll, cap);
    let n = vec3<f32>(q * (sin(angle) / max(r, 0.0001)), cos(angle));

    // Soft studio reflections keep the shape legible beyond the pointer light's radius.
    let key = max(dot(n, vec3<f32>(-0.32, -0.51, 0.8)), 0.0);
    let sky = max(dot(n, vec3<f32>(-0.18, -0.35, 0.92)), 0.0);
    let fill = max(dot(n, vec3<f32>(0.13, 0.43, 0.893)), 0.0);
    let band = select((r - 0.936) / 0.011, (r - 0.883) / 0.014, cap);
    let arc = max(dot(q, vec2<f32>(0.39, -0.92)), 0.0);
    let rim = exp(-band * band) * pow(arc, 5.0);
    var shine = 0.78 * pow(sky, 85.0) + 0.5 * pow(fill, 120.0) + 1.2 * rim;
    var red = 0.13 + 0.66 * key + 0.21 * n.z - 0.15 * q.y;
    var coating = 1.0;
    var pigment = smoothstep(0.807, 0.865, r) * (1.0 - 0.3 * smoothstep(0.954, 1.0, r));
    if cap {
        let bounce = (q - vec2<f32>(0.14, 0.64)) * vec2<f32>(1.73, 6.63);
        shine += 0.27 * exp(-dot(bounce, bounce));
        red += (1.0 - smoothstep(0.69, 0.84, r)) * (0.57 * q.y - 0.14 * r * r - 0.03);
        pigment = 1.0 - 0.23 * smoothstep(0.94, 1.0, r);
        // The dish spreads the reflection, while the rolled lip catches a hard glint.
        coating = 0.32 + 0.68 * smoothstep(0.53, 0.67, r * r);
    }
    let glint = scene_specular(p, n, 128.0 * coating);
    let gloss = vec3<f32>(shine) + 2.6 * coating * glint;
    let color = vec3<f32>(0.84, 0.024, 0.043) * red + vec3<f32>(0.60, 0.77, 0.71) * gloss;
    return clamp(vec3<f32>(0.135, 0.0, 0.012) + pigment * color, vec3<f32>(0.), vec3<f32>(1.));
}

fn effect(p: vec2<f32>) -> vec4<f32> {
    let radius = max(domain.local_size.x * 0.5, 1.0);
    let q = p / radius - vec2<f32>(1.0);
    let r = length(q);
    let aa = 0.65 * max(input0_pixel_size().x, input0_pixel_size().y) / radius;
    let shadow = length(q - vec2<f32>(0.0, 0.065));
    let base = vec4<f32>(0.0, 0.0, 0.0, 0.44 * (1.0 - smoothstep(0.87, 1.22, shadow)));
    if r >= 1.0 + aa { return base; }

    // A fixed socket and an exposed stem keep the press from looking like a scale change.
    let lift = vec2<f32>(0.0, 0.092 - 0.064 * parameters.press);
    let cap = (q + lift) / 0.824;
    let edge = (length(cap) - 1.0) * 0.824;
    var color = vec3<f32>(0.28 + 0.16 * abs(q.x), 0.006, 0.015);
    if r > 0.824 - aa && edge > -aa {
        color = mix(color, enamel(p, q, false), smoothstep(0.824 - aa, 0.824 + aa, r));
    }
    if edge < aa {
        color = mix(enamel(p, cap, true), color, smoothstep(-aa, aa, edge));
    }
    return mix(vec4<f32>(color, 1.0), base, smoothstep(1.0 - aa, 1.0 + aa, r));
}
