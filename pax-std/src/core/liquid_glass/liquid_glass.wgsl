fn effect(p: vec2<f32>) -> vec4<f32> {
    let half_size = domain.local_size.xy * 0.5;
    let extent = min(half_size.x, half_size.y);
    if extent <= 0.0 { return vec4<f32>(0.0); }
    let r = min(parameters.radius, extent);
    let center = p - half_size;
    let q = abs(center) - half_size + r;
    let dist = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;

    // The reflection starts turning before the visible corner. The
    // wider normal field avoids a cusp where the arc meets the flat edge.
    let shoulder = min(22.0, min(max(r, 4.0), extent * 0.46));
    let turn = min(extent - r, max(shoulder - r, 0.55 * shoulder));
    let axis = max(q + turn, vec2<f32>(0.0));
    let n = sign(center) * axis * inverseSqrt(max(dot(axis, axis), 1e-8));
    let aa = max(length(n * input0_pixel_size()), 0.001);
    let coverage = saturate(0.5 - dist / aa);
    if coverage == 0.0 { return vec4<f32>(0.0); }

    // Fit the refracted ray's inward travel directly. The square root
    // gives the grazing rim its steep bend, and the squared falloff
    // joins the flat face with zero slope. Match sample_lens in backdrop.rs.
    let depth = saturate(-dist / shoulder);
    let rim = 1.0 - depth;
    let travel = shoulder * rim * rim * (2.45 - 1.82 * sqrt(depth));
    let lens = p - n * travel;
    let sharp = sample_input0(lens);
    let blurred = sample_input1(lens);
    let frost = parameters.frost;
    // Favor the blurred sample at grazing angles to suppress aliasing.
    let detail = mix(0.08, 0.025, frost) + mix(0.52, 0.24, frost) * rim * depth;
    let through = mix(blurred, sharp, detail);

    // If the image underneath lives on another layer, keep a translucent
    // shell. Do not turn the empty pixels of this canvas into an opaque fill.
    let transmission = smoothstep(0.18, 1.0, through.a);
    let color = through.rgb / max(through.a, 0.001);
    let luma = dot(color, vec3<f32>(0.2126, 0.7152, 0.0722));
    // Regular compresses neutral values more than chroma. Preserve the
    // separation of colored artwork even under the dark material.
    let smoke = vec3<f32>(0.12);
    let regular = smoke + 0.55 * color - vec3<f32>(0.33 * luma);
    let clear = 0.94 * color + vec3<f32>(0.07 + 0.13 * luma);
    let body = mix(clear, regular, frost);
    let fallback = mix(vec3<f32>(0.96), smoke, frost);
    let tint = parameters.tint;
    let dyed = tint.rgb * mix(0.68, 1.18, luma);
    // The last logical pixel exposes more of the same bent ray. The thin
    // film picks up the scene color even under a strongly tinted face.
    let band = 1.0 - smoothstep(0.90 - 0.5 * aa, 0.90 + 0.5 * aa, -dist);
    let incidence = dot(n, vec2<f32>(-0.48, -0.877));
    let light = parameters.edge_light * band;
    let reflection = light * (0.64 + 0.30 * incidence * incidence + 0.06 * incidence);
    let dye = tint.a * 0.80 * (1.0 - 1.65 * light);
    let surface = mix(mix(fallback, body, transmission), dyed, dye);
    let glass = mix(surface, vec3<f32>(1.0), reflection);
    let veil = saturate(0.13 + 0.24 * frost + 0.60 * dye + reflection);
    let alpha = mix(veil, 1.0, transmission) * coverage;
    return vec4<f32>(saturate(glass) * alpha, alpha);
}
