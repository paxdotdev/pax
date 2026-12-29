fn effect(p: vec2<f32>) -> vec4<f32> {
    let size = domain.local_size.xy;
    let uv = p / size;
    let t = parameters.progress;
    let wash = smoothstep(0.53, 1., t + 0.18 * (1. - uv.y));
    let grain = fract(52.982 * fract(dot(p, vec2<f32>(0.06711, 0.00584))));
    let ray = shaft_angle(p, size);
    var pencil = vec4<f32>(0.);
    if wash < 1. {
        let draw = smoothstep(0., 0.065, t - 0.28 * uv.y - 0.14 * uv.x);
        let d = abs(sin(10. * ray + 0.6 * sin(7. * ray))) * size.y;
        let ink = (1. - smoothstep(2., 22., d)) * draw * (0.25 + 0.42 * grain);
        pencil = vec4<f32>(vec3<f32>(1. - parameters.light), 1.) * ink;
    }
    if wash == 0. { return pencil; }
    let color = water_color(uv.y, shafts(ray, uv.y, parameters.wave)) + (grain - 0.5) * 0.012;
    return mix(pencil, vec4<f32>(color, 1.), wash);
}
