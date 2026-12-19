// Vertices alternate between ridges and valleys, at uneven heights. Wrap
// the column index to share a crease across the atan2 seam.
fn vertex_height(cell: vec2<f32>) -> f32 {
    let column = cell.x - 24.0 * floor(cell.x / 24.0);
    let seed = fract(vec3<f32>(column, cell.y, column) * vec3<f32>(0.1031, 0.1137, 0.1079));
    let h = seed + dot(seed, seed.yzx + 33.33);
    let variance = fract((h.x + h.y) * h.z);
    return fract(cell.x * 0.5) * 1.40 + 1.15 * (variance - 0.5);
}

// Piecewise-planar paper in unrolled polar coordinates. Return the height
// and both slopes analytically; no texture for normals or neighbor reads.
fn pleat(uv: vec2<f32>) -> vec3<f32> {
    let cell = floor(uv);
    let f = fract(uv);
    let a = vertex_height(cell);
    let b = vertex_height(cell + vec2<f32>(1, 0));
    let c = vertex_height(cell + vec2<f32>(0, 1));
    let d = vertex_height(cell + 1.0);
    let diagonal = f.x + f.y - 1.0;
    let slope = vec2<f32>(b - a, c - a);
    let bend = a + d - b - c;
    let h = a + dot(slope, f) + bend * max(0.0, diagonal);
    return vec3<f32>(h, slope + bend * smoothstep(-0.022, 0.022, diagonal));
}

fn grain_noise(p: vec2<f32>) -> f32 {
    let s = fract(vec3<f32>(p, p.y) * vec3<f32>(0.1197, 0.1146, 0.1095));
    let h = s + dot(s, s.xyz + 28.17);
    return fract((h.x + h.y) * h.z) - 0.5;
}

fn effect(p: vec2<f32>) -> vec4<f32> {
    let size = max(domain.local_size.xy, vec2<f32>(1.0));
    // The sampling halo should never extend the paper outside the section.
    if any(p < vec2<f32>(0.0)) || any(p >= size) { return vec4<f32>(0.0); }

    let t = parameters.progress;
    let unit = min(size.x, size.y);
    let q = (p - size * parameters.focus) / unit;
    let r = max(length(q), 0.00001);
    let tension = smoothstep(0.015, 0.45, t) * (1.0 - smoothstep(0.59, 0.88, t));
    let radius = 0.14 + 1.32 * tension * tension;
    let depth = smoothstep(0.02, 0.23, t) * (1.0 - smoothstep(0.57, 0.86, t));
    let fold = depth * (1.0 - smoothstep(radius * 0.10, radius, r));
    var print_pos = p;
    var shade = 0.0;
    var cavity = 0.0;
    if fold > 0.0 {
        let radial = select(q / r, vec2<f32>(1.0, 0.0), r <= 0.00001);
        let tangent = vec2<f32>(-radial.y, radial.x);
        let twist = tension * (0.80 + 0.4 * smoothstep(0.31, 0.56, t)) / (1.0 + 7.0 * r);
        let angle = atan2(radial.y, radial.x);
        // Larger, broader facets near the page edges, tightening and
        // twisting clockwise into the recess. Stagger neighboring ridges.
        let v = 1.64 * log2(1.0 + r * 10.0) + 1.83 * radial.x * radial.y + 0.36 * sin(angle * 3.0);
        let u = angle * (24.0 / 6.2831853) - 5.4 * twist
            + 0.66 * radial.x - 0.74 * radial.y * radial.y
            + 0.29 * sin(angle * 4.0 + v) + 0.27 * abs(fract(v) * 2.0 - 1.0);
        let face = pleat(vec2<f32>(u, v));
        let h = face.x - 0.34;
        let slope = tangent * face.y + radial * (1.2 * face.z + 0.85 * twist);
        let key = dot(slope, vec2<f32>(0.54, 0.84)) * inverseSqrt(1.0 + dot(slope, slope));
        let valley = 1.0 - smoothstep(-0.25, 0.36, h);
        shade = fold * (0.28 * key + 0.17 * h - 0.08 * valley);
        cavity = fold * tension * (0.82 * exp2(-r * 15.0) + 0.33 * exp2(-r * 5.4));

        // Inverse map: ink is pulled inward, and pinched along the same
        // ridges that catch the light. Bound the lookup even at high DPR.
        let torque = 1.4 * twist + 0.16 * h;
        let pull = vec2<f32>(0.91 + 0.13 * h, -torque);
        let displacement = radial * pull.x + tangent * pull.y;
        let reach = parameters.reach * fold * tension * r / (r + 0.033);
        print_pos += displacement * (reach * inverseSqrt(max(1.0, dot(displacement, displacement))));
    }
    // The folds turn over to expose their ivory underside from the inside out.
    let light = max(parameters.light, smoothstep(0.53, 0.68, t - 0.15 * min(1.0, r) + 0.07 * shade));
    let grain = grain_noise(print_pos);
    let ivory = vec3<f32>(0.962, 0.936, 0.90) + vec3<f32>(0.82, 0.90, 0.96) * (shade - 0.54 * max(0.0, shade));
    let charcoal = vec3<f32>(0.125, 0.12, 0.123) + (0.35 + 0.90 * max(0.0, shade)) * shade;
    var paper = mix(charcoal, ivory, light) + 0.034 * grain;
    if t < 0.58 {
        let alpha = sample_input0(print_pos).a;
        let ink = mix(vec3<f32>(0.988, 0.976, 0.949), vec3<f32>(0.073, 0.070, 0.064), parameters.light);
        let drawn_in = smoothstep(0.45, 0.58, t + 0.09 * min(r, 1.0));
        paper = mix(paper, ink * (1.0 + 0.55 * shade), alpha * (1.0 - drawn_in));
    }
    return vec4<f32>(paper * (1.0 - 0.94 * cavity), 1.0);
}
