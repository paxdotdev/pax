// Coordinates are local to the shelves. Keep the window still
// while the air moves through it, even when the film is scrubbed backwards.
fn seed(cell: vec2<f32>) -> vec3<f32> {
    let i = bitcast<vec2<u32>>(vec2<i32>(cell));
    var h = (i.x * 1597334677u + i.y * 3812015801u) ^ 0x91e10da5u;
    h = (h ^ (h >> 16u)) * 2246822519u;
    h = (h ^ (h >> 13u)) * 3266489917u;
    h ^= h >> 16u;
    return vec3<f32>(f32(h & 1023u), f32((h >> 10u) & 1023u), f32(h >> 22u)) / 1024.0;
}

fn density(p: vec2<f32>) -> f32 {
    let c = floor(p);
    let f = smoothstep(vec2<f32>(0.0), vec2<f32>(1.0), fract(p));
    return mix(mix(seed(c).x, seed(c + vec2<f32>(1,0)).x, f.x),
               mix(seed(c + vec2<f32>(0,1)).x, seed(c + 1.0).x, f.x), f.y);
}

// Soften the window's crossbars with distance from the opening.
fn pane(y: f32, top: f32, bottom: f32, blur: f32) -> f32 {
    return smoothstep(top - blur, top + blur, y)
         * (1.0 - smoothstep(bottom - blur, bottom + blur, y));
}

// Each drifting cell carries one fleck. Confine its orbit and scattering
// halo to that cell so the pattern never pops across cell boundaries.
fn motes(p: vec2<f32>, t: f32, spacing: f32, radius: f32, pixel: f32) -> f32 {
    let q = p / spacing;
    let r = seed(floor(q));
    let phase = 6.283185 * r.z + t * (0.65 + 0.7 * r.x);
    let center = 0.19 + 0.62 * r.xy + 0.083 * vec2<f32>(sin(phase), cos(phase * 1.37));
    let d = (fract(q) - center) * spacing;
    let size = radius * (0.52 + 0.7 * r.y);
    let variance = size * size + 0.24 * pixel * pixel;
    let spot = exp2(-dot(d,d) / variance);
    let glint = 0.52 + 0.48 * sin(2.3 * phase + r.y * 8.0);
    return spot * size * size / variance * smoothstep(0.25, 0.92, r.z) * glint;
}

fn effect(p: vec2<f32>) -> vec4<f32> {
    let t = parameters.seconds;
    // The site renders the visible strip starting at window_origin.x.
    // The full-width film passes zero. Keep noise and binding indices shelf-local.
    let pos = p + vec2<f32>(parameters.window_origin.x, 145.0 * parameters.shelf);
    // The website crops the row around XII. Move the window to the visible
    // left edge without changing the size or angle of a shaft or dust mote.
    let beam = pos - parameters.window_origin;
    let x = max(0.0, beam.x);
    // A low sun just outside the left edge. Slight divergence separates
    // the bright lower pane from the broken, narrower shafts above it.
    let y = (beam.y - 0.315 * x) / (1.0 + x * 0.00014);
    let blur = 11.0 + x * 0.036;
    let light = 0.49 * pane(y, 35.0, 116.0, blur * 1.4)
              + 0.66 * pane(y, 172.0, 203.0, blur)
              + 1.00 * pane(y, 222.0, 359.0, blur * 1.25)
              + 0.55 * pane(y, 404.0, 436.0, blur)
              + 0.21 * pane(y, 516.0, 600.0, blur * 2.0);
    let streak = density(vec2<f32>(x * 0.00085, y / 18.0));
    let air = pos - vec2<f32>(17.0, -8.0) * t;
    let haze = density(air / 104.0) + 0.45 * density(air / 37.0);
    let falloff = exp2(-x / 690.0) * (1.0 - smoothstep(1030.0, 1900.0, x));
    let shaft = falloff * light * (0.49 + 0.55 * streak + 0.31 * haze);
    let offset = (y - 244.0) / 277.0;
    let halo = exp2(-x / 350.0 - offset * offset);
    if shaft + halo < 0.002 { return vec4<f32>(0.0); }

    // Catch the convex left shoulder of each binding, but leave the
    // recess of volume XII dark after it has been lifted away.
    let spine = (pos.x + 6.0) / 84.0;
    let shoulder = pane(fract(spine), 0.045, 0.25, 0.09);
    let seated = 1.0 - smoothstep(8.0, 18.0, t * 60.0);
    let leather = pane(pos.y, 139.0, 933.0, 6.0) * select(1.0, seated, floor(spine) == 11.0)
                + pane(pos.y, 1019.0, 1813.0, 6.0);
    let reflected = shaft * leather * shoulder;

    // Solid inputs report full backing density even on a reduced output.
    let pixel = light_divisor * input0_pixel_size().x;
    let flecks = 0.67 * motes(air, t, 21.0, 0.80, pixel)
               + 0.87 * motes(pos - vec2<f32>(-10.0, 15.0)*t, t, 57.0, 1.72, pixel)
               + 0.25 * motes(pos - vec2<f32>(32.0, 9.0)*t, t, 127.0, 5.1, pixel);
    let dust = flecks * min(1.0, 2.6 * shaft + 0.51 * halo);
    let mist = 0.34 * shaft + 0.19 * halo + select(0.11, 0.22, warm_window) * reflected;
    let warm = mix(vec3<f32>(1.0, 0.56, 0.16), vec3<f32>(1.0, 0.81, 0.43), halo);
    let rgb = select(vec3<f32>(1.0, 0.985, 0.96), warm, warm_window) * mist
            + select(vec3<f32>(1.0), vec3<f32>(1.0, 0.91, 0.70), warm_window) * dust;
    let alpha = mist + dust;
    let fade = 1.0 - smoothstep(0.79, 1.0, parameters.shelf);
    let light_color = vec4<f32>(rgb, alpha) * (fade / max(1.0, alpha));

    // The top edge clears the beam before the foot. Compensate the rear
    // pass for transmission through the front so the other volumes see
    // exactly the original premultiplied color throughout the lift.
    let lift = t * 60.0 - 8.0 * clamp(p.y / 1080.0, 0.0, 1.0);
    let front = 1.0 - smoothstep(8.0, 28.0, lift);
    if parameters.foreground > 0.5 { return light_color * front; }
    return light_color * ((1.0 - front) / max(0.00001, 1.0 - light_color.a * front));
}
