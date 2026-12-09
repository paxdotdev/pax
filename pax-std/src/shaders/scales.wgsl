// A joint turns a whole rib section. Distance from the spine gives the inner
// and outer flanks opposite axial strain; bounded leverage keeps row order.
const along = vec2<f32>(0.91381, -0.40614);
const across = vec2<f32>(0.40614, 0.91381);
struct Flank {
    uv: vec2<f32>,
    du: vec2<f32>,
    dv: vec2<f32>,
    body_slope: vec2<f32>,
}
fn flank(p: vec2<f32>, pitch: f32, travel: f32) -> Flank {
    let x = dot(p, along) / pitch;
    let y = dot(p, across) / pitch - 5.3;
    let amplitude = parameters.wave.x;
    let frequency = parameters.wave.y;
    let phase = 6.28318531*parameters.wave.z;
    let ka = 0.43*frequency;
    let kb = 0.23*frequency;
    let a = ka*x + 2.0*phase + 0.68;
    let b = kb*x + phase - 1.03;
    let center = amplitude*(0.64*sin(a) + 0.29*sin(b));
    let tangent = amplitude*(0.64*ka*cos(a) + 0.29*kb*cos(b));
    let curvature = -amplitude*(0.64*ka*ka*sin(a) + 0.29*kb*kb*sin(b));
    let offset = y-center;
    // Short, deep bends need a shorter rib lever: bound axial strain before
    // it can reverse overlapping rows at the slider extremes.
    let peak_curvature = amplitude*(0.64*ka*ka + 0.29*kb*kb);
    let reach = min(2.5,0.38/max(peak_curvature,0.001));
    let inv = 1.0/(1.0+abs(offset)/reach);
    let arm = offset*inv;
    let arm_rate = inv*inv;
    let axial = x + arm*tangent;
    let du = vec2<f32>(1.0+arm*curvature-arm_rate*tangent*tangent, arm_rate*tangent);
    // Oblique ribs rotate with each joint. The broad roll also changes the
    // orientation seen by a stationary light between successive scale crowns.
    let sweep = 0.18*min(amplitude,1.0/frequency);
    let side = offset+sweep*sin(a);
    let dv = vec2<f32>(-tangent+sweep*ka*cos(a), 1.0)/0.81;
    let body_slope = amplitude*vec2<f32>(0.12*cos(a)-0.045*arm*sin(b), 0.20*cos(b)*arm_rate)
        - vec2<f32>(0.0,0.052*arm);
    return Flank(vec2<f32>(axial-travel, side/0.81), du, dv, body_slope);
}

fn seeds(row: i32, col: i32) -> vec3<f32> {
    // Periodic only along travel, so wrapping the small host clock is seamless.
    var bits = ((u32(row) & 255u)*1597334677u) ^ (bitcast<u32>(col)*3812015801u);
    bits = (bits ^ (bits >> 16u))*2246822519u;
    bits ^= bits >> 13u;
    return vec3<f32>(f32(bits & 1023u), f32((bits >> 10u) & 1023u),
                     f32((bits >> 20u) & 1023u))/1023.0;
}

struct Plate {
    tip: f32,
    side: f32,
    slope: vec2<f32>,
    tone: f32,
}
fn plate(uv: vec2<f32>, row: f32, aa: f32) -> Plate {
    let i = i32(row);
    let offset = f32(i & 1)*0.5 + 0.12*(seeds(i, -17).x-0.5);
    let u = uv.x-row;
    let skew = 0.10*(seeds(i, -17).z-0.5);
    let v = uv.y-offset + skew*u;
    let col = floor(v);
    let seed = seeds(i, i32(col));
    let t = fract(v)-0.5;
    // Bend the crown axis gently while preserving shared side boundaries.
    let bow = 0.38*(seed.x-0.5);
    let q = 2.0*t + bow*(1.0-4.0*t*t);
    let dq = 2.0-8.0*bow*t;
    let width = 0.45+0.32*seed.z;
    let profile = sqrt(q*q+0.045);
    let depth = parameters.wave.w;
    let natural = 0.13 + width*(1.023-profile) + 0.16*(seed.x-0.5);
    // Scale the ratio of covered to exposed pitch. Even the deepest tip
    // stays inside the adjacent row, so two candidates still suffice.
    let inv = 1.0/(1.0+(depth-1.0)*natural);
    let overhang = depth*natural*inv;
    let tip = 1.0 + overhang - u;
    let tip_gradient = vec2<f32>(-1.0, -depth*inv*inv*width*q*dq/profile);
    let side = 0.5-abs(t);
    let ridge = exp(-3.4*q*q);
    // Shallow longitudinal striae follow the individual shield into its tip.
    let lines = 21.0 + 9.0*seed.z;
    let grain_phase = q*lines + 1.5*sin(2.5*u+4.0*seed.x);
    let resolved = 1.0-smoothstep(0.6,3.0,abs(dq)*lines*aa);
    let grain = resolved*sin(grain_phase)*cos(0.37*grain_phase+seed.y*9.0);
    let slope_t = -(0.19+0.08*seed.x)*q*dq - 0.15*q*dq*ridge;
    // The free end rolls away from its root. Adjacent crowns tilt by
    // different amounts, breaking the grazing reflection across the flank.
    let slope_u = 0.13 - (0.27+0.32*seed.y)*u + 0.28*(seed.z-0.5)
        + 0.080*cos(4.7*u+3.3*q+4.0*seed.y)*ridge;
    let bevel = 0.085;
    let lip = clamp(1.0-max(tip,0.0)/bevel,0.0,1.0);
    let slope = vec2<f32>(slope_u+skew*slope_t,slope_t+0.047*grain+0.085*sin(2.6*u+5.0*seed.x)) + 1.30*lip*lip*tip_gradient;
    let tone = (0.70+0.30*seed.z+0.11*ridge+0.033*grain)*(0.85+0.15*smoothstep(0.0,0.13,side));
    return Plate(tip,side,slope,tone);
}
fn effect(p: vec2<f32>) -> vec4<f32> {
    let pitch = parameters.shape.x;
    let rough = parameters.shape.y;
    let skin = flank(p,pitch,parameters.shape.z);
    // Keep both neighbors available across the antialiased lip even at zero overlap.
    let row = floor(skin.uv.x + 0.45*max(1.0-parameters.wave.w,0.0));
    // Solid inputs report the backing density even for a downsampled pass.
    let pixel = input0_pixel_size()*parameters.shape.w/pitch;
    let aa = max(max(pixel.x,pixel.y)*max(length(skin.du),length(skin.dv)),0.001);
    let upper = plate(skin.uv,row-1.0,aa);
    let lower = plate(skin.uv,row,aa);
    let covered = smoothstep(-0.5*aa,0.5*aa,upper.tip);
    let slopes = mix(lower.slope,upper.slope,covered);
    let local = skin.body_slope + skin.du*slopes.x + skin.dv*slopes.y;
    let n = scene_world_normal(vec3<f32>(-(along*local.x+across*local.y),1.0));
    let view = scene_view_direction(p);
    let plane = scene_world_normal(vec3<f32>(0.0,0.0,1.0));
    let edge = mix(lower.side,upper.side,covered);
    let side_cover = smoothstep(0.0,0.013+0.55*aa,edge);
    let seam = smoothstep(-0.028-aa,-0.002,-abs(upper.tip));
    let face = side_cover*(1.0-0.88*seam);
    let body = parameters.body;
    let tone = mix(lower.tone,upper.tone,covered);
    var diffuse = 0.24*scene_ambient();
    var reflected = vec3<f32>(0.0);
    let power = mix(150.0,18.0,rough);
    var lights = scene_light_mask();
    while lights != 0u {
        let lamp = scene_incident_light(p,firstTrailingBit(lights));
        lights &= lights-1u;
        let half_sum = view+lamp.direction;
        let h = half_sum/max(length(half_sum),0.0001);
        let facing = max(dot(n,lamp.direction),0.0);
        let front = smoothstep(0.0,0.08,dot(plane,lamp.direction));
        let energy = lamp.rgb*front;
        diffuse += energy*(0.19*facing);
        let nh = max(dot(n,h),0.0);
        let lobe = 0.83*pow(nh,power) + 0.09*pow(nh,14.0);
        reflected += energy*(lobe*smoothstep(0.0,0.1,facing));
    }
    let base = body.rgb*tone*(0.40+0.60*face)*(0.82+diffuse);
    let sheen = (1.0-exp(-1.25*reflected))*0.66*face*body.a;
    return vec4<f32>(base+sheen,body.a)*sample_input0(p).a;
}
