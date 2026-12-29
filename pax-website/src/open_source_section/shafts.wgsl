// Same diverging rays in wall, floor and coral coordinates. The wave
// clock is shared with the caustics. Only the sharper bands break up.
fn shaft_angle(p: vec2<f32>, size: vec2<f32>) -> f32 {
    let q = (p - vec2<f32>(0.5 * size.x, 0.)) / size.y;
    return (q.x + 0.24 * q.y) / (1. + 0.48 * q.y);
}

fn shafts(ray: f32, y: f32, time: f32) -> f32 {
    let bend = sin(7. * ray + 1.2 * time);
    let ripple = sin(31. * ray - 2.1 * time + 1.1 * bend);
    let swell = sin(52. * ray + 9. * y + 1.8 * ripple - 2.4 * time);
    let broad = 0.5 + 0.5 * cos(15. * ray + 1.2 * bend + 0.24 * ripple + 0.14 * swell);
    let fine = 0.5 + 0.5 * sin(72. * ray + 1.65 * ripple + 1.35 * time + 0.78 * swell);
    return 0.26 * broad + (0.08 + 0.35 * broad) * fine * fine;
}

fn water_color(y: f32, beams: f32) -> vec3<f32> {
    let deep = mix(vec3<f32>(0.008, 0.038, 0.14), vec3<f32>(0.10, 0.37, 0.58), parameters.light);
    let sun = mix(vec3<f32>(0.025, 0.37, 0.73), vec3<f32>(0.61, 0.92, 0.98), parameters.light);
    let lift = 1. - y;
    return mix(deep, sun, 0.39 * lift * lift + beams * (0.16 + 0.71 * lift));
}
