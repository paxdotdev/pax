// Both sketches use a 100-unit square. The third component of each
// joint is its radius. The two steps visit opposite sides of the limb
// on a continuous walk around the colony, starting at the root.
struct Limb {
    joint: vec3<f32>,
    parent: i32,
    steps: vec2<f32>,
};

fn coral(p: vec2<f32>, aa: f32, pen: f32, sun: f32) -> vec4<f32> {
    let tree = array<Limb, 25>(
        Limb(vec3<f32>(49., 78., 7.9), -1, vec2<f32>(0., 48.)),
        Limb(vec3<f32>(48., 66., 6.4), 0, vec2<f32>(0., 45.)),
        Limb(vec3<f32>(28., 60., 5.2), 1, vec2<f32>(1., 12.)),
        Limb(vec3<f32>(13., 47., 3.6), 2, vec2<f32>(2., 5.)),
        Limb(vec3<f32>(8., 33., 2.5), 3, vec2<f32>(3., 4.)),
        Limb(vec3<f32>(28., 43., 3.9), 2, vec2<f32>(6., 11.)),
        Limb(vec3<f32>(22., 31., 2.6), 5, vec2<f32>(7., 8.)),
        Limb(vec3<f32>(32., 36., 2.4), 5, vec2<f32>(9., 10.)),
        Limb(vec3<f32>(50., 47., 5.7), 1, vec2<f32>(13., 32.)),
        Limb(vec3<f32>(43., 30., 4.4), 8, vec2<f32>(14., 23.)),
        Limb(vec3<f32>(32., 22., 3.3), 9, vec2<f32>(15., 18.)),
        Limb(vec3<f32>(30., 13., 2.3), 10, vec2<f32>(16., 17.)),
        Limb(vec3<f32>(46., 10., 3.4), 9, vec2<f32>(19., 20.)),
        Limb(vec3<f32>(54., 21., 2.3), 9, vec2<f32>(21., 22.)),
        Limb(vec3<f32>(67., 34., 4.4), 8, vec2<f32>(24., 31.)),
        Limb(vec3<f32>(65., 16., 3.), 14, vec2<f32>(25., 26.)),
        Limb(vec3<f32>(74., 26., 2.7), 14, vec2<f32>(27., 28.)),
        Limb(vec3<f32>(81., 33., 2.5), 14, vec2<f32>(29., 30.)),
        Limb(vec3<f32>(62., 64., 5.3), 1, vec2<f32>(33., 44.)),
        Limb(vec3<f32>(75., 55., 4.5), 18, vec2<f32>(34., 43.)),
        Limb(vec3<f32>(68., 46., 2.7), 19, vec2<f32>(35., 36.)),
        Limb(vec3<f32>(88., 49., 3.9), 19, vec2<f32>(37., 40.)),
        Limb(vec3<f32>(91., 37., 2.4), 21, vec2<f32>(38., 39.)),
        Limb(vec3<f32>(80., 66., 3.), 19, vec2<f32>(41., 42.)),
        Limb(vec3<f32>(57.5, 81.5, 3.7), 0, vec2<f32>(46., 47.))
    );
    var d = 100.;
    var normal = vec2<f32>(0.);
    var arrival = 0.;
    for (var i = 1; i < 25; i++) {
        let limb = tree[i];
        let a = tree[limb.parent].joint;
        let axis = limb.joint - a;
        let u = saturate(dot(p - a.xy, axis.xy) / dot(axis.xy, axis.xy));
        let q = p - (a.xy + axis.xy * u);
        let radius = a.z + axis.z * u;
        let edge = length(q) - radius;
        // Fillet the crotch of each fork without flattening the lit faces.
        let h = saturate(0.5 + 0.25 * (d - edge));
        normal = mix(normal, q / radius, h);
        if edge < d {
            let left = dot(q, vec2<f32>(-axis.y, axis.x)) < 0.;
            arrival = select(limb.steps.y + 1. - u, limb.steps.x + u, left) / 48.;
        }
        d = mix(d, edge, h) - 2. * h * (1. - h);
    }
    // Spread the trunk into a shallow, scalloped holdfast on the floor.
    // Keep its outline in the same distance field for ink and contact shade.
    let root = p - vec2<f32>(49., 84.);
    var footing = 0.;
    if p.y > 71. {
        let flute = root.x / max(0.35, 1. + root.y * 0.075);
        let folds = sin(flute * 0.72) + 0.47 * sin(flute * 1.53 + 0.4);
        let q = vec2<f32>(root.x / 15.5, (root.y + 0.43 * folds - 0.045 * root.x) / 3.9);
        let edge = (length(q) - 1.) * 3.9;
        let h = saturate(0.5 + (d - edge) / 9.);
        normal = mix(normal, q, h);
        footing = smoothstep(72., 85., p.y);
        normal.x += 0.12 * folds * footing;
        d = mix(d, edge, h) - 4.5 * h * (1. - h);
        if pen < 1. && h > 0.5 {
            arrival = 0.94 + 0.055 * saturate(0.5 - 0.5 * q.x);
        }
    }
    if pen < 1. {
        let line = 1. - smoothstep(0., 2.5 * aa, abs(d));
        return vec4<f32>(line * smoothstep(arrival - 0.02, arrival, pen));
    }
    // A short shadow follows the contact edge. The higher branches cast
    // a softer pool down and left, away from the light behind the coral.
    var shade = vec4<f32>(0.);
    if p.y > 74. {
        let offset = (root + vec2<f32>(4., -3.)) / vec2<f32>(21., 5.6);
        let soft = 0.48 * max(0., exp2(-dot(offset, offset)) - 0.04) * smoothstep(74., 84., p.y);
        // The flattened footprint compresses distance along its sides.
        // Keep the seam tight there and let light reach the back edge.
        let falloff = 1.65 + 2.6 * smoothstep(9., 16., abs(root.x));
        let contact = 0.87 * smoothstep(80., 86., p.y) * exp2(-falloff * max(0., d));
        shade = vec4<f32>(0.01, 0.023, 0.066, 1.) * mix(soft, 1., contact);
    }
    if d > aa { return shade; }
    // Translucent tips and the upper edges catch a high, rear light.
    // Keep the shaded face cool even where a shaft crosses the branch.
    let z = sqrt(saturate(1. - dot(normal, normal)));
    let key = saturate(dot(vec3<f32>(normal, z), vec3<f32>(0.17, -0.92, -0.35)));
    let rim = (1. - z) * saturate(0.64 - 0.50 * normal.y + 0.18 * normal.x);
    let height = saturate(1. - p.y * 0.011);
    let tint = saturate(0.145 + 0.44 * height - normal.y * 0.31 + 0.46 * sun);
    let shadow = vec3<f32>(0.15, 0.045, 0.22);
    let red = mix(shadow, vec3<f32>(0.94, 0.19, 0.25), tint);
    let light = saturate((0.11 * height + 0.72 * key + 0.62 * rim) * (0.79 + 1.34 * sun));
    var paint = mix(red, vec3<f32>(1., 0.77, 0.52), light);
    paint += vec3<f32>(0.22, 0.35, 0.52) * rim * (0.44 + sun);
    // Tiny cupped polyps in staggered rows.
    let cell = p * vec2<f32>(0.59, 0.68) + normal * 0.70 + 0.23 * sin(p.yx * 0.84);
    let pore = fract(cell + vec2<f32>(0.5 * floor(cell.y), 0.)) - 0.5;
    paint += vec3<f32>((1. - smoothstep(0.05, 0.29, length(pore))) * (pore.y - 0.03) * (0.42 + light));
    // Cool reflected light grazes the foot, fading out in its crevice.
    paint = mix(paint, paint * vec3<f32>(0.61, 0.65, 0.88)
        + vec3<f32>(0.01, 0.075, 0.14) * (0.65 + sun), footing);
    paint *= 1. - 0.65 * smoothstep(80., 86., p.y) * smoothstep(-1.1, 0., d);
    return mix(vec4<f32>(paint, 1.), shade, smoothstep(-aa, aa, d));
}

fn urchin(p: vec2<f32>, aa: f32, pen: f32) -> vec4<f32> {
    // Fan the needles around a dome. Below the equator the tips spread
    // across the sand. Only the nearest needle per row can cover p.
    let q = (p - vec2<f32>(50., 56.)) * vec2<f32>(1., select(0.97, 1.42, p.y > 56.));
    let r = length(q);
    let turn = fract(0.5 + atan2(q.x, q.y + 0.0001) / 6.2831853);
    var color = vec4<f32>(0.);
    for (var i = 0; i < 3; i++) {
        let row = f32(i);
        let count = 35. - row * 8.;
        let angle = turn * count + row * 0.39 + r * (0.012 - 0.009 * row);
        let index = floor(angle);
        let seed = fract(index * 0.618 + row * 0.4);
        let tip = 37. + seed * 10. - row * 11.;
        let base = 14. - row * 6.;
        let u = saturate((r - base) / (tip - base));
        let side = (fract(angle) - 0.5) * r * 6.2831853 / count;
        let d = max(r - tip, abs(side) - mix(2.45, 0.10, u));
        let mask = 1. - smoothstep(-aa, aa, d);
        let key = saturate(0.46 - q.y * 0.012 - side * 0.25 + 0.21 * seed);
        let violet = mix(vec3<f32>(0.115, 0.056, 0.26), vec3<f32>(0.57, 0.32, 0.93), key);
        let shine = smoothstep(0.74, 1., u) * (0.48 + 0.46 * seed);
        let paint = mix(violet * (0.58 + 0.48 * u), vec3<f32>(0.89, 0.82, 1.), shine);
        let sketch = 1. - smoothstep(0.44 - aa, 0.44 + aa, abs(d));
        let stroke = smoothstep(0., 0.02, pen - (row + (index + u) / count) * 0.32);
        let needle = select(vec4<f32>(sketch * stroke), vec4<f32>(paint, 1.) * mask, pen >= 1.);
        color = needle + color * (1. - needle.a);
    }
    return color;
}

fn effect(p: vec2<f32>) -> vec4<f32> {
    let scale = 100. / max(1., domain.local_size.x);
    let aa = max(0.08, 0.63 * input0_pixel_size().x * scale);
    let uv = p * scale;
    let t = parameters.progress;
    if t <= 0. { return vec4<f32>(0.); }
    let grain = fract(52.982 * fract(dot(p, vec2<f32>(0.06711, 0.00584))));
    let fill = smoothstep(0.7, 1., t);
    let life = smoothstep(0., 0.3, fill * 1.3 - (1. - uv.y * 0.01));
    let pen = select(min(t / 0.68, 0.999), 1., life > grain);
    let pos = uv + (grain - 0.5) * select(0.58, 0.09, pen >= 1.) * min(1., scale * 3.);
    var art: vec4<f32>;
    if parameters.reef.w > 0.5 {
        art = urchin(pos, aa, pen);
    } else {
        let wall = vec2<f32>(parameters.reef.y, parameters.reef.z * 0.74 + 1.);
        let at = p - domain.local_size.xy * vec2<f32>(0.5, 0.86)
            + parameters.reef.yz * vec2<f32>(0.15, 0.85);
        let sun = shafts(shaft_angle(at, wall), at.y / wall.y, parameters.reef.x);
        art = coral(pos, aa, pen, sun);
    }
    if pen < 1. {
        art *= vec4<f32>(vec3<f32>(1. - parameters.light), 1.) * (0.58 + 0.42 * grain);
    }
    if parameters.reef.w < 0.5 { return art; }
    let q = (uv - vec2<f32>(51., 86.)) / vec2<f32>(23., 4.3);
    let shadow = 0.66 * fill * exp2(-dot(q, q));
    return art + vec4<f32>(0.01, 0.025, 0.095, 1.) * shadow * (1. - art.a);
}
