// One small tile. Project all joints from the same floor space and keep
// the nearest facet at a pixel, so legs and claws can pass behind the body.
struct Ink {
    color: vec4<f32>,
    depth: f32,
}

const ember = vec3<f32>(0.59, 0.086, 0.047);
const vermilion = vec3<f32>(0.92, 0.20, 0.042);
const orange = vec3<f32>(1., 0.40, 0.065);
const gold = vec3<f32>(1., 0.66, 0.17);
const ivory = vec3<f32>(1., 0.88, 0.62);
const navy = vec3<f32>(0.066, 0.090, 0.16);

fn view(v: vec3<f32>) -> vec3<f32> {
    let c = parameters.rig.x;
    let s = parameters.rig.y;
    let z = s * v.x + c * v.z;
    return vec3<f32>(c * v.x - s * v.z, 0.94 * v.y + 0.34 * z, 0.94 * z - 0.34 * v.y);
}

fn coat(old: Ink, d: f32, depth: f32, color: vec3<f32>, trace: f32, aa: f32) -> Ink {
    if depth < old.depth || d > aa * 2. { return old; }
    var alpha = 1. - smoothstep(-aa, aa, d);
    var pigment = color;
    if parameters.progress < 1. {
        let pen = 1. - smoothstep(0., aa * 2., abs(d));
        let wash = smoothstep(0.73, 0.95, parameters.progress - trace * 0.075);
        alpha = mix(pen, alpha, wash) * smoothstep(trace, trace + 0.045, parameters.progress);
        pigment = mix(vec3<f32>(1. - parameters.light), color, wash);
    }
    let next = vec4<f32>(pigment, 1.) * alpha + old.color * (1. - alpha);
    return Ink(next, select(old.depth, depth, alpha > 0.5));
}

fn cross2(a: vec2<f32>, b: vec2<f32>) -> f32 {
    return a.x * b.y - a.y * b.x;
}

fn facet(old: Ink, p: vec2<f32>, a: vec3<f32>, b: vec3<f32>, c: vec3<f32>,
        color: vec3<f32>, trace: f32, aa: f32) -> Ink {
    let ab = b.xy - a.xy;
    let ac = c.xy - a.xy;
    let bc = c.xy - b.xy;
    let area = cross2(ab, ac);
    if abs(area) < 0.0001 { return old; }
    let u = cross2(p - a.xy, ac) / area;
    let v = cross2(ab, p - a.xy) / area;
    let w = 1. - u - v;
    if min(min(u, v), w) < -0.18 { return old; }
    let dist = min(min(u / length(ac), v / length(ab)), w / length(bc)) * abs(area);
    return coat(old, -dist - aa * 0.44, a.z * w + b.z * u + c.z * v, color, trace, aa);
}

// Two planes meet along the length of each tapered leg segment.
fn link(old: Ink, p: vec2<f32>, a: vec3<f32>, b: vec3<f32>, r: vec2<f32>,
        color: vec3<f32>, trace: f32, aa: f32) -> Ink {
    let axis = b.xy - a.xy;
    let t = saturate(dot(p - a.xy, axis) / max(dot(axis, axis), 0.00001));
    let offset = p - mix(a.xy, b.xy, t);
    let width = mix(r.x, r.y, t);
    let d = length(offset) - width;
    if d > 2. * aa { return old; }
    let lit = offset.y + 0.31 * offset.x < -0.20 * width;
    let paint = select(color * vec3<f32>(0.84, 0.59, 0.71), mix(color, gold, 0.40), lit);
    return coat(old, d, mix(a.z, b.z, t) + width, paint, trace + 0.045 * t, aa);
}

fn effect(p: vec2<f32>) -> vec4<f32> {
    if parameters.progress <= 0. { return vec4<f32>(0.); }
    let size = domain.local_size.xy;
    let radius = max(1., size.x / 4.8);
    let point = (p - size * 0.5) / radius;
    let aa = 0.65 * input0_pixel_size().x / radius;
    let phase = parameters.rig.z;
    let speed = abs(parameters.rig.w);
    let pinch = parameters.pinch;
    let swing = sin(6.2831853 * phase) * speed;
    let heave = 0.047 * abs(swing) + 0.044 * pinch;
    let center = vec3<f32>(0., -0.061 - heave, 0.);
    let shadow = point * vec2<f32>(0.73, 2.7) - vec2<f32>(0., 1.88);
    let shade = 0.58 * exp2(-dot(shadow, shadow)) * smoothstep(0.74, 1., parameters.progress);
    var ink = Ink(vec4<f32>(0.005, 0.018, 0.06, 1.) * shade, -8.);

    for (var hand = -1; hand <= 1; hand += 2) {
        let s = f32(hand);
        let roll = vec3<f32>(0., s * (swing * 0.036 - 0.052 * parameters.rig.w), 0.);
        let body = center + roll;
        let start = 0.15 + 0.09 * s;
        if point.y > -0.99 {
            // Opposing pairs support the body. During stance the toe
            // counters the shell's travel. Only the recovery arc lifts it.
            for (var i = 0; i < 4; i++) {
                let n = f32(i);
                let step = fract(phase + 0.5 * n + 0.25 * s);
                let u = saturate((step - 0.58) / 0.42);
                let lift = 4. * u * (1. - u) * speed;
                let stride = 1.32 * (0.29 - step + smoothstep(0., 1., u));
                let z = -0.96 + 0.59 * n;
                let reach = 1.87 - 0.25 * z * z - 0.036 * n;
                let hip = view(body + vec3<f32>(s * 0.58, 0.28, z * 0.42));
                let knee = view(body + vec3<f32>(s * (reach - 0.56) + 0.27 * stride,
                    0.13 - 0.14 * lift + n * 0.037, z * 0.79));
                let ankle = view(vec3<f32>(s * (reach - 0.23) + 0.67 * stride,
                    0.37 - 0.24 * lift, z * 1.06));
                let tip = view(vec3<f32>(s * reach + stride, 0.76 - 0.24 * lift, z * 1.31));
                let trace = 0.34 + 0.061 * n + 0.031 * s;
                let rust = mix(ember, orange, 0.22 + 0.20 * n);
                ink = link(ink, point, hip, knee, vec2<f32>(0.117, 0.083), rust, trace, aa);
                ink = link(ink, point, knee, ankle, vec2<f32>(0.088, 0.054), rust, trace + 0.025, aa);
                ink = link(ink, point, ankle, tip, vec2<f32>(0.065, 0.004), orange, trace + 0.05, aa);
            }
        }

        if dot(point, point) < 1.48 {
            // Faceted carapace with a toothed lateral margin, folded
            // under into a pale ventral plate.
            let crown = view(center + vec3<f32>(0., -0.57, -0.08));
            let back = view(center + vec3<f32>(0., -0.28, -0.73));
            let rear = view(body + vec3<f32>(0.65 * s, -0.23, -0.63));
            let edge = view(body + vec3<f32>(1.04 * s, -0.05, -0.03));
            let ridge = view(body + vec3<f32>(0.55 * s, -0.40, 0.21));
            let cheek = view(body + vec3<f32>(0.72 * s, 0.17, 0.52));
            let eye_base = view(body + vec3<f32>(0.43 * s, -0.20, 0.67));
            let nose = view(center + vec3<f32>(0., -0.14, 0.77));
            let chin = view(center + vec3<f32>(0., 0.23, 0.68));
            let jaw = view(body + vec3<f32>(0.38 * s, 0.37, 0.47));
            let belly = view(center + vec3<f32>(0., 0.437, 0.31));
            let top = mix(orange, gold, 0.58 + 0.21 * s);
            ink = facet(ink, point, back, rear, crown, gold, start, aa);
            ink = facet(ink, point, rear, edge, ridge, top, start, aa);
            ink = facet(ink, point, rear, ridge, crown, orange, start, aa);
            ink = facet(ink, point, crown, ridge, nose, top, start, aa);
            ink = facet(ink, point, ridge, eye_base, nose, orange, start, aa);
            ink = facet(ink, point, ridge, cheek, eye_base, vermilion, start, aa);
            ink = facet(ink, point, ridge, edge, cheek, orange, start, aa);
            ink = facet(ink, point, nose, cheek, eye_base, vermilion, start, aa);
            ink = facet(ink, point, cheek, nose, chin, mix(orange, vermilion, 0.58), start, aa);
            ink = facet(ink, point, cheek, jaw, chin, ember, start, aa);
            ink = facet(ink, point, jaw, chin, belly, gold, start, aa);
            ink = facet(ink, point, edge, cheek, jaw, ember, start, aa);
            for (var i = 0; i < 3; i++) {
                let n = f32(i);
                let a = mix(rear, edge, 0.30 * n);
                let b = mix(rear, edge, 0.30 * n + 0.33);
                let tooth = mix(a, b, 0.55) + view(vec3<f32>(0.115 * s, -0.078, -0.10));
                ink = facet(ink, point, a, b, tooth, top, start, aa);
            }
            let jaw_tip = view(center + vec3<f32>(s * 0.062, 0.156, 0.77));
            let mandible = view(body + vec3<f32>(s * 0.150, 0.066, 0.77));
            ink = facet(ink, point, nose, jaw_tip, mandible, ember, 0.50, aa);
            ink = facet(ink, point, jaw_tip, mandible, chin, gold, 0.52, aa);

            let eye = view(body + vec3<f32>(0.50 * s + 0.034 * parameters.rig.w, -0.60, 0.62));
            ink = link(ink, point, eye_base, eye, vec2<f32>(0.128, 0.074), orange, 0.56, aa);
            let offset = point - eye.xy;
            let iris = length(offset);
            let glint = length(offset - vec2<f32>(0.035, -0.046));
            let pupil = mix(navy, gold, smoothstep(0.106 - aa, 0.106 + aa, iris));
            let bead = mix(vec3<f32>(1.), pupil, smoothstep(0.035 - aa, 0.035 + aa, glint));
            ink = coat(ink, iris - 0.137, eye.z + 0.14, bead, 0.63 + 0.032 * s, aa);
        }

        // The palms rotate with the shoulders. The tips converge just
        // above the target while the joint at the elbow stays low.
        let wrist = body + vec3<f32>(s * (1.37 + 0.06 * pinch),
            -0.53 - 0.112 * swing * s - 0.13 * pinch, 0.89);
        let elbow = view(body + vec3<f32>(1.12 * s, 0.21, 0.72));

        let base = view(wrist + vec3<f32>(-0.05 * s, 0.36, -0.08));
        let outer = view(wrist + vec3<f32>(0.31 * s, -0.10, -0.12));
        let inner = view(wrist + vec3<f32>(-0.27 * s, -0.06, 0.12));
        let hinge = view(wrist + vec3<f32>(-0.042 * s, -0.25, 0.07));
        let fixed = view(wrist + vec3<f32>(0.24 * s, -0.53, -0.12));
        let tip = view(wrist + vec3<f32>(s * (0.051 - 0.096 * pinch), -0.74, 0.02));
        let finger = view(wrist + vec3<f32>(s * (-0.38 + 0.23 * pinch), -0.44, 0.11));
        let nail = view(wrist + vec3<f32>(s * (-0.30 + 0.26 * pinch), -0.62, 0.041));
        let trace = 0.23 + 0.05 * s;
        // Opposite bevels keep the palm solid as it turns edge-on.
        let pad = view(wrist + vec3<f32>(0., 0., 0.19));
        let knuckle = view(wrist + vec3<f32>(0., -0.12, -0.21));
        ink = facet(ink, point, base, knuckle, inner, ember, trace, aa);
        ink = facet(ink, point, base, knuckle, outer, vermilion, trace, aa);
        ink = facet(ink, point, knuckle, fixed, outer, orange, trace, aa);
        ink = facet(ink, point, knuckle, fixed, hinge, ember, trace, aa);
        ink = facet(ink, point, inner, knuckle, hinge, vermilion, trace, aa);

        ink = link(ink, point, view(body + vec3<f32>(s * 0.56, 0.21, 0.34)), elbow,
            vec2<f32>(0.19, 0.126), ember, trace, aa);
        ink = link(ink, point, elbow, base, vec2<f32>(0.138, 0.118), orange, trace, aa);
        ink = facet(ink, point, base, outer, pad, ember, trace, aa);
        ink = facet(ink, point, base, inner, pad, vermilion, trace, aa);
        ink = facet(ink, point, outer, hinge, pad, orange, trace, aa);
        ink = facet(ink, point, inner, hinge, pad, gold, trace, aa);
        ink = facet(ink, point, outer, hinge, fixed, vermilion, trace + 0.044, aa);
        ink = facet(ink, point, fixed, tip, mix(hinge, fixed, 0.43), ivory, trace + 0.081, aa);
        ink = facet(ink, point, inner, hinge, finger, orange, trace + 0.044, aa);
        ink = facet(ink, point, finger, nail, mix(hinge, finger, 0.43), ivory, trace + 0.081, aa);
    }
    return ink.color;
}
