// Each pair of facets shares a rounded lip. The pressure wave runs from
// the editor's leading edge toward the opposite jamb.
fn effect(p: vec2<f32>) -> vec4<f32> {
    let size = max(domain.local_size.xy, vec2<f32>(1.0));
    if any(p < vec2<f32>(0.0)) || any(p >= size) { return vec4<f32>(0.0); }
    // Work along the compression axis, but keep the captured type upright.
    let vertical = parameters.vertical > 0.5;
    let pos = select(p, p.yx, vertical);
    let extent = select(size, size.yx, vertical);
    let uv = pos / extent;
    let light = parameters.light;
    let sheet = mix(vec3<f32>(0.067, 0.067, 0.059), vec3<f32>(0.988, 0.976, 0.949), light);
    let ink = mix(vec3<f32>(0.988, 0.976, 0.949), vec3<f32>(0.09, 0.09, 0.082), light);
    if parameters.fold == 0.0 {
        return vec4<f32>(mix(sheet, ink, sample_input0(p).a), 1.0);
    }

    let wave = parameters.fold - 0.46 * (1. - uv.x);
    let pressure = smoothstep(0., 0.54, wave);
    let pairs = parameters.pairs;
    // As the wave passes, a small bow travels along the folds. Both the
    // flat sheet and the fully compressed stack have straight edges.
    let bow = pressure * (1. - pressure) * sin(3.141593 * uv.y);
    let phase = fract(uv.x * pairs + 0.62 * bow);
    let ridge = 1. - abs(2. * phase - 1.);
    let depth = (ridge - 0.5) * pressure;
    let facet = 1. - smoothstep(0.485, 0.515, phase);
    let lip = smoothstep(0.88, 1., ridge);
    let groove = 1. - smoothstep(0., 0.3, ridge);

    // Ink on the valleys recedes, and on the peaks advances. Bound the
    // lookup radius in local pixels, independent of the screen's width.
    let shift = vec2<f32>(pressure * 4. * sin(6.283185 * phase),
        depth * (0.5 - uv.y) * 32.);
    let print = p + select(shift, shift.yx, vertical);
    let coverage = sample_input0(print).a * (1. - smoothstep(0.78, 1., parameters.fold));
    let paper = mix(sheet, ink, coverage);
    let shade = mix(0.55, 0.95, facet) + 0.14 * ridge - 0.29 * groove;
    let reflection = (0.032 + 0.16 * facet + 0.24 * lip + 0.65 * bow) * ridge * (1. - 0.74 * light);
    let color = paper * mix(1., shade, pressure) + vec3<f32>(reflection * pressure);
    let edge = min(pos.y, extent.y - pos.y);
    let alpha = smoothstep(-0.5, 0.5, edge - 7. * pressure * (1. - ridge));
    return vec4<f32>(color * alpha, alpha);
}
