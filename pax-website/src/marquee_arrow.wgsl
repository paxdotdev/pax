// A hollow outline, nine columns from the tail to the point.
fn socket(cell: vec2<f32>) -> bool {
    let row = abs(cell.y);
    if cell.x == 0. { return row <= 1.; }
    if cell.x == 5. { return row >= 1. && row <= 3.; }
    if cell.x > 5. { return row == 8. - cell.x; }
    return cell.x > 0. && row == 1.;
}

fn heat(cell: vec2<f32>) -> f32 {
    if !socket(cell) { return 0.; }
    let front = parameters.columns;
    let power = select(saturate(front - cell.x), -front, front < 0.);
    let age = parameters.outage;
    if age <= 0. { return power; }
    if age >= 0.4 { return 0.; }

    // Individual filaments flutter on a sagging supply. All sockets
    // still have power until the shared cutoff above, including the halos.
    let seed = fract(dot(cell, vec2<f32>(0.38197, 0.75488)) + 0.17 * cell.y * cell.y);
    let phase = fract(age * (4.5 + 5.0 * seed) + seed * 7.31);
    let flicker = smoothstep(0.12, 0.39, abs(phase - 0.5));
    let voltage = 1. - 0.40 * smoothstep(0.065, 0.38, age);
    let surge = mix(power, 1., smoothstep(0., 0.04, age));
    return mix(surge, voltage * mix(0.36, 1., flicker), smoothstep(0.04, 0.08, age));
}

// Compact radial falloff. At most four bulbs can cast light into a gap.
fn spill(delta: vec2<f32>, strength: f32) -> f32 {
    let k = saturate(1. - dot(delta, delta));
    return k * k * k * strength;
}

fn bulb(q: vec2<f32>, r: f32, hot: f32, aa: f32) -> vec3<f32> {
    let brass = vec3<f32>(1., 0.71, 0.42);
    let amber = vec3<f32>(1., 0.39, 0.055);
    let key = dot(q, vec2<f32>(-0.52, -0.85));
    let metal = 0.13 + 0.24 * abs(key) + 0.16 * key;
    let lip = 1. - smoothstep(0.02, 0.06 + aa, abs(r - 0.92));
    let socket_ring = brass * (0.047 + metal * lip) + hot * amber * (0.33 + 0.32 * lip);

    // Smoked glass with an upper softbox, a pinpoint reflection and
    // a warm reflection along the opposite side of the sphere.
    let edge = smoothstep(0.45, 0.83, r);
    let arch = smoothstep(0.24, 0.60, key) * (1. - smoothstep(0.03, 0.14 + aa, abs(r - 0.64)));
    let spot = (q - vec2<f32>(-0.34, -0.44)) * vec2<f32>(5.5, 7.);
    let glint = exp2(-dot(spot, spot));
    let bounce = smoothstep(0.35, 0.64, -key) * edge;
    let room = vec3<f32>(0.15, 0.13, 0.11) + vec3<f32>(0.09 * key);
    let reflection = vec3<f32>(0.86, 0.94, 1.) * (0.47 * arch + 0.76 * glint)
        + brass * (0.49 * bounce + 0.12 * edge);

    // Two stems meet a coiled tungsten loop. Its core reaches white first.
    let stem = max(abs(abs(q.x) - 0.25), 0.10 - q.y);
    let loop_y = 0.12 - 0.23 * (1. - abs(abs(q.x) * 8. - 1.));
    let wire = max(abs(q.y - loop_y) * 0.5, abs(q.x) - 0.25);
    let filament = 1. - smoothstep(0.026, 0.057 + aa, min(stem, wire));
    let cold = mix(room, brass * 0.52, filament);
    let center = 1. - smoothstep(0.14, 0.91, r);
    let light = vec3<f32>(1.32, 0.56, 0.05) * hot
        + vec3<f32>(0.6, 0.48, 0.75) * center * hot * hot
        + vec3<f32>(hot * (0.30 * filament + 0.11 * center));
    let glass = cold * (1. - hot) + light + reflection;
    return mix(glass, socket_ring, smoothstep(0.80 - aa, 0.80 + aa, r));
}

fn effect(p: vec2<f32>) -> vec4<f32> {
    let size = domain.local_size.xy;
    let vertical = parameters.vertical > 0.5;
    let extent = select(size, size.yx, vertical);
    let pitch = max(1., min(extent.x / 10., extent.y / 8.));
    let offset = (p - 0.5 * size) / pitch;
    let grid = select(offset, offset.yx, vertical) + vec2<f32>(4., 0.);
    let cell = floor(grid + 0.5);
    let delta = grid - cell;
    let dir = select(vec2<f32>(-1.), vec2<f32>(1.), delta >= vec2<f32>(0.));
    let along = vec2<f32>(dir.x, 0.);
    let across = vec2<f32>(0., dir.y);
    let hot = heat(cell);
    let glow = spill(delta, hot)
        + spill(delta - along, heat(cell + along))
        + spill(delta - across, heat(cell + across))
        + spill(delta - dir, heat(cell + dir));
    let halo = vec4<f32>(1., 0.51, 0.105, 1.) * (glow * 0.68);
    if !socket(cell) { return halo; }

    // Turn the grid but keep the studio reflections and stems upright.
    let q = select(delta, delta.yx, vertical) / 0.445;
    let r = length(q);
    let aa = 0.6 * input0_pixel_size().x / (pitch * 0.445);
    let shade = 0.4 * (1. - smoothstep(0.84, 1.18, length(q - vec2<f32>(0., 0.08))));
    let base = halo + vec4<f32>(0., 0., 0., shade * (1. - halo.a));
    if r > 1. + aa { return base; }
    let face = bulb(q, r, hot, aa);
    return mix(vec4<f32>(saturate(face), 1.), base, smoothstep(1. - aa, 1. + aa, r));
}
