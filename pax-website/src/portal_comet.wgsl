// Match the upright, round-joined star in the vector fallback.
fn star_distance(p: vec2<f32>) -> f32 {
    let points = array<vec2<f32>, 10>(
        vec2<f32>(0.50, 0.00), vec2<f32>(0.64, 0.34), vec2<f32>(1.00, 0.38),
        vec2<f32>(0.72, 0.62), vec2<f32>(0.80, 1.00), vec2<f32>(0.50, 0.79),
        vec2<f32>(0.20, 1.00), vec2<f32>(0.28, 0.62), vec2<f32>(0.00, 0.38),
        vec2<f32>(0.36, 0.34));
    var a = (points[9] - 0.5) * 21.0;
    var d = 1000.0;
    var inside = false;
    for (var i = 0; i < 10; i++) {
        let b = (points[i] - 0.5) * 21.0;
        let e = b - a;
        let v = p - a;
        let nearest = v - e * clamp(dot(e, v) / dot(e, e), 0.0, 1.0);
        d = min(d, dot(nearest, nearest));
        if (a.y > p.y) != (b.y > p.y) {
            if v.x < e.x * v.y / e.y { inside = !inside; }
        }
        a = b;
    }
    return select(1.0, -1.0, inside) * sqrt(d);
}

fn orbit(t: f32) -> vec2<f32> {
    return vec2<f32>(112.0 * cos(t), 44.0 * sin(t) - 19.0 * cos(t));
}

fn effect(p: vec2<f32>) -> vec4<f32> {
    let q = p - vec2<f32>(130.0, 65.0);
    let aa = input0_pixel_size().x * 0.6;
    // The right half of the pill hides the orbit. Its left half passes behind it.
    let pill = length(vec2<f32>(max(0.0, q.x - 63.25), q.y)) - 25.3;
    let visible = smoothstep(-aa, aa, max(pill, -q.x));
    if visible == 0.0 { return vec4<f32>(0.0); }
    let pink = vec4<f32>(1.0, 83.0 / 255.0, 167.0 / 255.0, 1.0);
    let star = q - orbit(parameters.angle);
    var head = vec4<f32>(0.0);
    if max(abs(star.x), abs(star.y)) < 13.0 {
        let d = star_distance(star);
        head = mix(parameters.ink, pink, smoothstep(-1.25 - aa, -1.25 + aa, d))
             * (1.0 - smoothstep(1.25 - aa, 1.25 + aa, d));
    }
    // Invert the tilted ellipse to index the tail directly. Even at the
    // tightest turn, only the nearest dot and its two neighbors can overlap.
    let u = vec2<f32>(q.x / 112.0, (q.y + 19.0 * q.x / 112.0) / 44.0);
    if abs(length(u) - 1.0) > 0.10 { return head * visible; }
    let turn = (parameters.angle - atan2(u.y, u.x)) / 6.2831853;
    let index = i32(round((fract(turn + 0.25) - 0.25) * (6.2831853 / 0.05)));
    var tail = 0.0;
    for (var i = max(0, index - 1); i <= min(29, index + 1); i++) {
        let k = f32(i);
        let d = length(q - orbit(parameters.angle - 0.05 * k)) - (3.0 - 0.075 * k);
        tail += (1.0 - tail) * (1.0 - 0.03 * k) * (1.0 - smoothstep(-aa, aa, d));
    }
    return (head + pink * tail * (1.0 - head.a)) * visible;
}
