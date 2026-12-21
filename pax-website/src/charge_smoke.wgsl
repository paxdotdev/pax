// Value and analytic slope of one lattice octave. Four corners in parallel;
// the slope supplies relief lighting without a second traversal of the field.
fn dust_noise(p: vec2<f32>) -> vec3<f32> {
    let cell = bitcast<vec2<u32>>(vec2<i32>(floor(p)));
    let a = 0x8da6b343u;
    let b = 0xd8163841u;
    var h = vec4<u32>(cell.x * a + cell.y * b) + vec4<u32>(0u, a, b, a + b);
    h = (h ^ (h >> vec4<u32>(16u))) * 0x7feb352du;
    h = (h ^ (h >> vec4<u32>(15u))) * 0x846ca68bu;
    let n = vec4<f32>(h >> vec4<u32>(8u)) * (2.0 / 16777216.0) - 1.0;
    let f = fract(p);
    let w = f * f * (3.0 - 2.0 * f);
    let rows = mix(n.xz, n.yw, vec2<f32>(w.x));
    let slope = 6.0 * f * (1.0 - f) * vec2<f32>(
        mix(n.y - n.x, n.w - n.z, w.y), rows.y - rows.x);
    return vec3<f32>(mix(rows.x, rows.y, w.y), slope);
}

// The charge stays anchored along the seam. After the impulse, its center
// coasts away from the seam with the dust instead of feeding a steady jet.
fn puff(q: vec2<f32>, age: f32, reach: f32, spread: f32, lean: f32) -> f32 {
    let growth = 1.0 - exp2(-3.45 * max(age, 0.0));
    let d = q.x / (0.045 + reach * growth);
    let across = (q.y - lean * d * growth) / (0.025 + spread * growth);
    let along = d - 0.20 - 0.42 * smoothstep(0.18, 1.75, age);
    let body = 2.85 * across * across + 2.45 * along * along;
    return smoothstep(0.0, 0.115, age) * exp2(-body) * (1.0 - smoothstep(0.69, 1.26, d));
}

fn effect(p: vec2<f32>) -> vec4<f32> {
    let size = max(domain.local_size.xy, vec2<f32>(1.0));
    let t = parameters.time;
    if t <= 0.0 || t >= 2.0 || any(p < vec2<f32>(0.0)) || any(p >= size) {
        return vec4<f32>(0.0);
    }
    let mobile = parameters.vertical > 0.5;
    let extent = select(size, size.yx, mobile);
    let uv = select(p, p.yx, mobile) / extent;
    let depth = 1.0 - uv.x;
    let expansion = 1.0 - exp2(-3.45 * t);
    if depth > min(0.99, 0.10 + 1.58 * expansion) { return vec4<f32>(0.0); }

    // Turbulence expands with the pressure front. Counter-rotating octaves
    // keep the curls turning without moving the sources along the seam.
    let aspect = extent.y / extent.x;
    let q = vec2<f32>(depth, (uv.y - 0.5) * aspect);
    let drift = vec2<f32>(0.14 * expansion + 0.17 * t, 0.0);
    let field = (q - drift) / vec2<f32>(0.72 + 0.38 * expansion, 1.0);
    let turn = mat2x2<f32>(vec2<f32>(0.8, 0.6), vec2<f32>(-0.6, 0.8));
    let large = dust_noise(2.45 * field + vec2<f32>(8.2, 3.4 - t * 0.32));
    // Bend the smaller currents around the broad ones as the plume opens.
    let eddy = vec2<f32>(-large.z, large.y);
    let folded = field + (0.045 * t) * eddy;
    let curls = dust_noise(5.86 * (turn * folded) + vec2<f32>(2.1 + t * 0.35, 7.7));
    let warp = 0.128 * vec2<f32>(large.x, curls.x) + 0.048 * eddy;
    let jet = vec2<f32>(depth, 5.0 * uv.y) + warp * expansion * vec2<f32>(1.48, 1.48);
    let pressure =
          puff(jet - vec2<f32>(0.0, 0.41), t - 0.070, 0.61, 0.52,  0.07)
        + puff(jet - vec2<f32>(0.0, 1.33), t - 0.012, 0.93, 0.69, -0.14)
        + puff(jet - vec2<f32>(0.0, 2.54), t - 0.094, 0.70, 0.49, -0.11)
        + puff(jet - vec2<f32>(0.0, 3.35), t,         0.98, 0.72,  0.10)
        + puff(jet - vec2<f32>(0.0, 4.59), t - 0.048, 0.65, 0.55, -0.15);
    if pressure < 0.002 { return vec4<f32>(0.0); }

    // Fold the noise into rounded billows with narrow shaded creases. Keep
    // the sun at screen upper right even when the plume axes transpose.
    var sun = select(vec2<f32>(-0.71, -0.70), vec2<f32>(0.70, 0.71), mobile);
    var pos = 4.72 * (folded + 0.44 * warp);
    var height = 0.0;
    var shade = 0.0;
    var pockets = 0.0;
    var weight = 0.43;
    for (var i = 0; i < 4; i++) {
        let billow = dust_noise(pos);
        let ridge = sqrt(billow.x * billow.x + 0.032);
        pockets += weight * billow.x;
        height += weight * ridge;
        shade -= weight * dot(sun, billow.yz) * billow.x / ridge;
        pos = 2.07 * (turn * pos) + vec2<f32>(4.5 + 0.23 * t, 9.1 - 0.26 * t);
        sun = turn * sun;
        weight *= 0.66;
    }
    // The signed field opens gaps between lit ridges. Thin wakes clear
    // first; the last suspended knots unravel independently by two seconds.
    let shelter = 0.36 * large.x + 0.41 * curls.x + pockets + 0.24 * (pressure - 0.5);
    let lifetime = 0.46 + 1.17 * smoothstep(-0.88, 0.88, shelter);
    let remaining = 1.0 - smoothstep(lifetime - 0.37, lifetime + 0.37, t);
    if remaining <= 0.0 { return vec4<f32>(0.0); }

    let grain = dust_noise(0.80 * (p + 4.0 * t * warp)).x;
    let mass = 0.56 + 1.25 * (height - 0.34) + 0.34 * curls.x + 0.20 * large.x;
    let dilution = 1.0 + 1.55 * smoothstep(0.18, 1.72, t);
    let density = pressure * max(0.0, mass + 0.16 * grain) * remaining / dilution;
    let inner = 1.0 - smoothstep(0.69, 0.98, depth);
    let alpha = 0.64 * (1.0 - exp2(-1.67 * density)) * inner;
    let light = smoothstep(-1.42, 1.4, 0.62 * shade + 0.92 * (height - 0.34) + 0.20 * large.x);
    let shadow = mix(vec3<f32>(0.42, 0.47, 0.53), vec3<f32>(0.20, 0.22, 0.28), parameters.light);
    let sunlit = mix(vec3<f32>(1.0, 0.95, 0.88), vec3<f32>(0.80, 0.78, 0.74), parameters.light);
    return vec4<f32>(mix(shadow, sunlit, light) * alpha, alpha);
}
