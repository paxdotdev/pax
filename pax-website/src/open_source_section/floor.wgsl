
fn effect(p: vec2<f32>) -> vec4<f32> {
    let size = domain.local_size.xy;
    let uv = p / size;
    let t = parameters.progress;
    let depth = 0.50 + 0.50 * uv.y;
    let plane = vec2<f32>((p.x - 0.5 * size.x) / depth, 2.0 * p.y / depth);
    let wash = smoothstep(0.66, 1., t - 0.12 * (uv.y - 1.));
    var pencil = vec4<f32>(0.);
    if wash < 1. {
        // Trace the crests of successive ripples into the foreground.
        let grain = fract(52.982 * fract(dot(p, vec2<f32>(0.06711, 0.00584))));
        let x = plane.x * 0.026;
        let crest = plane.y + 11. * sin(x + uv.y * 13.) + 4. * sin(2.7 * x - uv.y * 8.);
        let d = abs(fract(crest / 55. + 0.5) - 0.5) * 55. * depth * depth;
        let reveal = smoothstep(0., 0.05, t - 0.42 * uv.y - 0.17 * uv.x);
        let line = (1. - smoothstep(0., 2. + grain, d)) * (0.48 + 0.52 * grain);
        pencil = vec4<f32>(vec3<f32>(1. - parameters.light), 1.) * line * reveal;
    }
    if wash == 0. { return pencil; }
    let base = mix(vec3<f32>(0.026, 0.25, 0.40), vec3<f32>(0.22, 0.66, 0.77), parameters.light);
    let caustics = pool_color(plane, base);
    let distance = smoothstep(0., 0.86, uv.y);
    let clarity = 1. - 0.70 * abs(uv.x - 0.5) * (1. - distance);
    var color = mix(base, caustics, clarity * vec3<f32>(0.36, 0.73, 0.94)) * (0.44 + 0.54 * distance);
    if uv.y < 0.22 {
        let wall = vec2<f32>(size.x, size.y * (74. / 26.) + 1.);
        let ray = shaft_angle(vec2<f32>(p.x, wall.y), wall);
        let haze = water_color(1., shafts(ray, 1., parameters.wave.x));
        color = mix(haze, color, smoothstep(0., 0.22, uv.y));
    }
    return mix(pencil, vec4<f32>(color, 1.), wash);
}
