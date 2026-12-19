// The same gathered shoulders as the hero curtain, evaluated in curved
// material coordinates. The strip reflection follows the changing yarn.
fn shoulder(d: f32, w: f32) -> vec2<f32> {
    let h = exp(-d * d / (w * w));
    return vec2<f32>(h, -2.0 * d * h / (w * w));
}

fn satin(uv: vec2<f32>, phase: f32) -> vec2<f32> {
    let spread = 0.84 + 0.28 * uv.y;
    let nearest = floor(uv.x / spread + 0.5);
    var cloth = vec2<f32>(0.);
    for (var j = -1; j <= 1; j++) {
        let i = nearest + f32(j);
        let seed = sin(i * 2.37 + 0.38);
        let bend = sin(i * 1.73 + 0.60);
        let swing = (0.17 + 0.14 * bend) * sin(phase + 0.76 * seed - 2.2 * uv.y);
        let center = (i + 0.18 * seed) * spread + 0.44 * bend * uv.y * (2.0 - uv.y)
            + uv.y * uv.y * swing;
        let w = 0.19 + 0.04 * seed + 0.14 * uv.y;
        let dx = uv.x - center;
        cloth += (0.31 + 0.07 * bend) * (shoulder(dx, w) - 0.33 * shoulder(dx - 1.06*w, 0.48*w));
    }
    return cloth;
}

fn effect(p: vec2<f32>) -> vec4<f32> {
    let size = max(domain.local_size.xy, vec2<f32>(1.0));
    if any(p < vec2<f32>(0.0)) || any(p >= size) { return vec4<f32>(0.0); }

    let t = smoothstep(0.06, 1.0, parameters.progress);
    let pop = parameters.release;
    let tight = smoothstep(0.0, 0.12, pop);
    let unit = min(size.x, size.y);
    let dest = vec2<f32>(size.x * parameters.focus.x, parameters.focus.y);
    let focus = mix(size * vec2<f32>(0.54, 0.24), dest, t)
        + vec2<f32>(0.055 * unit * sin(6.2831853 * t), 0.0);
    let q = (p - focus) / unit;
    let r = max(length(q), 0.0002);
    let dir = q / r;
    let side = vec2<f32>(-dir.y, dir.x);
    let bias = 0.24 * dir.y + 0.14 * dir.x * dir.y + 0.075 * sin(4.0*q.x + 2.5*q.y);
    // Tension propagates along the grain before the hem moves. Outside
    // the wavefront both the surface and the printed ink stay at rest.
    let front = 1.32 * t * length(size) / unit - r * (1.0 + bias);
    let crease = smoothstep(0.0, 0.38, front);
    let pull = t * crease;
    let torque = (4.9 * pull + 0.55 * tight) * (1.0 + bias) / (1.0 + 6.8 * r);
    let warp = dir * cos(torque) - side * sin(torque);
    // Long ribbons enter from the top, tightening into a small silver knot.
    let gather = smoothstep(0.21, 1.0, t);
    let radius = mix(1.12 * length(size) / unit, 0.059 - 0.027 * tight, gather);
    // The upper hem lags behind the pull. Trace it in the rotating material
    // coordinates so the last loose corner winds around the knot.
    let lag = smoothstep(0.30, 0.81, gather) * (1.0 - smoothstep(0.90, 1.0, gather));
    let hem = max(0.0, dot(warp, vec2<f32>(-0.97, -0.24)));
    let rim = radius * (1.0 + gather * (0.54 * warp.x * warp.y - 0.18 * warp.x + 0.06 * warp.y))
        + lag * (0.85 * hem * hem * hem * hem - 0.28 * radius);
    let edge = (r - rim) * unit;
    if edge > 2.0 { return vec4<f32>(0.0); }
    let squeeze = 1.0 + 0.73 * pull / (0.18 + r) + 3.0 * tight;
    let material = focus + warp * r * unit * squeeze;
    let pitch = clamp(unit * 0.144, 75.0, 210.0);
    let uv = vec2<f32>((material.x - 0.58 * size.x) / pitch, clamp(material.y / size.y, 0.0, 1.0));
    let broad = 0.5 + 0.5 * sin(7.5 * p.x / size.x + 1.7 * p.y / size.y);
    let rest = mix(vec3<f32>(0.061, 0.060, 0.066) + 0.027 * broad,
        vec3<f32>(0.978, 0.972, 0.956) - 0.034 * broad, parameters.light);
    let ink = mix(vec3<f32>(0.988, 0.976, 0.949), vec3<f32>(0.073, 0.070, 0.064), parameters.light);
    if crease == 0.0 {
        return vec4<f32>(mix(rest, ink, sample_input0(p).a), 1.0);
    }
    let cloth = satin(uv, 0.35 + 3.2 * t);
    let slope = cloth.y * (0.84 + 0.48 * t);
    let light = parameters.light;
    let valley = smoothstep(-0.10, 0.33, cloth.x);
    let strip = slope + 0.64 * cos(torque + 0.48) - 0.18;
    let sheen = exp(-strip * strip * 12.0) * mix(0.13, 0.40, t) * (0.4 + 0.6 * valley);
    let dark = vec3<f32>(0.073, 0.067, 0.078) * mix(0.46, 1.16, valley);
    let pale = vec3<f32>(0.97, 0.956, 0.929) * mix(0.87 - 0.25*t, 1.0, valley);
    var color = mix(dark, pale, light) + vec3<f32>(sheen * (1.0 - 0.78 * light));
    color = mix(rest, color, crease);

    // A procedural fold can travel the whole page, but each tile samples
    // only nearby ink. Let the print slip under the leading lip of a fold.
    if t < 0.8 {
        let drift = warp * (0.6 + 0.17 * cloth.x) - side * (0.48 + 0.08 * slope) - vec2<f32>(0., 0.55);
        let reach = parameters.reach * smoothstep(0., 0.64, pull) / (1.0 + 1.2 * r);
        let print = p + drift * reach * inverseSqrt(max(1.0, dot(drift, drift)));
        let buried = smoothstep(0.35, 0.78, pull + 0.13 * r - 0.05 * valley);
        color = mix(color, ink * (1.0 - 0.28 * pull * (1.0 - valley)), sample_input0(print).a * (1.0 - buried));
    }
    let pinch = t * exp(-r * 12.0);
    color *= 1.0 - 0.88 * pinch;
    let steel = smoothstep(0.92, 1.0, t);
    let glint = exp(-abs(warp.x - 0.16) * 8.0);
    color = mix(color, vec3<f32>(0.46, 0.48, 0.5) * (0.4 + valley) + vec3<f32>(glint * 0.7), steel);
    let alpha = (1.0 - smoothstep(-1.6, 0.0, edge)) * (1.0 - smoothstep(0.15, 0.24, pop));
    return vec4<f32>(color * alpha, alpha);
}
