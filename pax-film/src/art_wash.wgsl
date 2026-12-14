// All irregularity is attached to the sheet. A seek changes the wet front and
// the amount of pigment deposited behind it, never the grain of the paper.
fn hash_cell(cell: vec2<f32>) -> vec2<f32> {
    let ij = bitcast<vec2<u32>>(vec2<i32>(cell));
    var h = ij.x * 1597334677u + ij.y * 3812015801u;
    h = (h ^ (h >> 16u)) * 2246822519u;
    h = (h ^ (h >> 13u)) * 3266489917u;
    h ^= h >> 16u;
    return vec2<f32>(f32(h & 65535u), f32(h >> 16u)) / 32768.0 - 1.0;
}

fn noise(p: vec2<f32>) -> vec2<f32> {
    let c = floor(p);
    let f = fract(p);
    let s = f*f*(3.0 - 2.0*f);
    return mix(mix(hash_cell(c), hash_cell(c + vec2<f32>(1,0)), s.x),
               mix(hash_cell(c + vec2<f32>(0,1)), hash_cell(c + 1.0), s.x), s.y);
}

struct Paper {
    wet: vec2<f32>,
    cloud: vec2<f32>,
    grain: f32,
    tooth: f32,
}

fn paper(p: vec2<f32>) -> Paper {
    let rot = mat2x2<f32>(0.8, 0.6, -0.6, 0.8);
    let damp = smoothstep(-0.6, 0.5, noise(rot*p/88.0).y);
    let grain = hash_cell(floor(p * 1.6)).x;
    let tooth = noise(rot * p / 2.3);
    let fiber = noise((p + tooth*1.3) / vec2<f32>(6.3, 3.7));
    let fine = p + (0.15 + damp*1.2)*(3.6*fiber + 2.0*tooth + 0.85*grain);
    let m = noise(rot * fine / 13.0);
    let lace = fine + (1.7 + damp*7.0)*m;
    let small = noise(lace / 27.0);
    let mid = noise(rot * (lace + small*12.0) / 54.0);
    let coarse = noise((lace + 14.0*small + 24.0*mid) / 108.0);
    let wet = lace + (6.0 + 7.0*damp)*small + 21.0*mid + 51.0*coarse;
    return Paper(wet, coarse + mid*0.49 + small*0.32 + m*0.21 + fiber*0.12,
                 grain, tooth.y + fiber.y*0.65);
}

// The initial puddle runs quickly into open fibers. Slower outer fringes
// accumulate a concentrated rim. A later backrun displaces pigment inside.
fn bloom(p: Paper, origin: vec2<f32>, radii: vec2<f32>, time: f32,
         pigment: vec3<f32>, deep: vec3<f32>) -> vec4<f32> {
    let t = saturate(time);
    let reach = sqrt(t * (2.0-t));
    let q = (p.wet - origin) / radii;
    let dist = length(q + (1.0-reach) * vec2<f32>(0.32, 0.21));
    // Longer capillary fingers are concentrated in patches where the
    // paper is very wet, interrupted by smooth edges on the dry side.
    let fringe = smoothstep(-0.15,0.55,p.cloud.y) * (p.tooth*0.012 + p.cloud.x*0.05);
    let depth = reach - dist + fringe * reach;
    if depth < -0.06 || t <= 0.0 { return vec4<f32>(0); }
    let front = depth * min(radii.x, radii.y);
    let alpha = smoothstep(-2.2, 2.4, front) * (0.8 + 0.2*smoothstep(0.0,0.13,depth));
    let rim = exp(-abs(front-1.5)*0.58) + 0.24*exp(-abs(front)*0.055);
    let tide = length(q - vec2<f32>(0.25,0.19) + p.cloud*0.075) - 0.63*sqrt(max(0.0, t-0.15));
    let backrun = exp(-abs(tide)*62.0) - 0.47*smoothstep(0.0,0.17,-tide);
    let stain = p.cloud.x*0.7 - p.cloud.y*0.9 + q.y;
    let dry = smoothstep(0.04,0.28,depth);
    let pool = 0.26 + 0.33*p.cloud.x + 0.26*p.cloud.y + 0.42*backrun
             + 1.07*rim + 0.13*(1.0-dry) + dry*0.14*exp(-abs(stain-0.4)*18.0);
    let grit = (0.15*p.grain + 0.175*p.tooth)*(0.7+0.3*t);
    let color = mix(pigment, deep, saturate(pool+grit)) +
                0.45*clamp(0.32-pool,0.0,0.72) + grit*0.38;
    return vec4<f32>(saturate(color), alpha);
}

// Weight the overlapping pigments by proximity to their reservoirs. A ridge
// passing through an already wet patch mixes into it instead of covering it.
struct WashField {
    pigment: vec3<f32>,
    load: f32,
    coverage: f32,
}

fn deposit(field: ptr<function, WashField>, sheet: Paper, center: vec2<f32>, radii: vec2<f32>,
           t: f32, hue: vec3<f32>, deep: vec3<f32>, strength: f32) {
    let q = (sheet.wet-center)/radii;
    if t <= 0.0 || dot(q,q) > 1.2 { return; }
    let paint = bloom(sheet, center, radii, t, hue, deep);
    let density = select(1.0 - 0.61*dot(q,q), 1.0, strength >= 1.0);
    let a = paint.a * strength * density;
    let w = a * exp(-4.1 * dot(q,q));
    (*field).pigment += paint.rgb * w;
    (*field).load += w;
    (*field).coverage = max((*field).coverage, a);
}

// Three fluorescent reservoirs. The second charge of each pigment travels
// longer, tracing the downward sweep of the pen into the bottom of the sheet.
fn effect(p: vec2<f32>) -> vec4<f32> {
    let t = parameters.frame;
    let pos = p * vec2<f32>(1672,940) / parameters.extent;
    let sheet = paper(pos);
    let cyan = vec3<f32>(0.0,0.96,1.0);
    let blue = vec3<f32>(0.0,0.31,0.91);
    let pink = vec3<f32>(1.0,0.04,0.60);
    let raspberry = vec3<f32>(0.74,0.0,0.41);
    let yellow = vec3<f32>(1.0,1.0,0.02);
    let amber = vec3<f32>(1.0,0.66,0.0);
    var field: WashField;
    deposit(&field,sheet,vec2<f32>(362,300),vec2<f32>(274,242),(t+3.0)/130.0,cyan,blue,1.0);
    deposit(&field,sheet,vec2<f32>(578,265),vec2<f32>(307,205),(t-8.0)/152.0,cyan,blue,1.0);
    deposit(&field,sheet,vec2<f32>(861,230),vec2<f32>(338,213),(t-17.0)/133.0,pink,raspberry,1.0);
    deposit(&field,sheet,vec2<f32>(1164,247),vec2<f32>(322,217),(t-29.0)/152.0,pink,raspberry,1.0);
    deposit(&field,sheet,vec2<f32>(1316,413),vec2<f32>(271,236),(t-44.0)/194.0,pink,amber,1.0);
    deposit(&field,sheet,vec2<f32>(1475,530),vec2<f32>(148,277),(t-57.0)/210.0,yellow,amber,1.0);
    deposit(&field,sheet,vec2<f32>(348,554),vec2<f32>(289,222),(t-28.0)/223.0,cyan,blue,1.0);
    deposit(&field,sheet,vec2<f32>(455,700),vec2<f32>(363,206),(t-47.0)/183.0,cyan,blue,1.0);
    deposit(&field,sheet,vec2<f32>(349,771),vec2<f32>(177,118),(t-55.0)/146.0,cyan,blue,1.0);
    deposit(&field,sheet,vec2<f32>(714,573),vec2<f32>(290,246),(t-31.0)/209.0,pink,raspberry,1.0);
    deposit(&field,sheet,vec2<f32>(962,480),vec2<f32>(332,257),(t-33.0)/183.0,pink,raspberry,1.0);
    deposit(&field,sheet,vec2<f32>(813,738),vec2<f32>(373,169),(t-62.0)/233.0,pink,raspberry,1.0);
    deposit(&field,sheet,vec2<f32>(1151,708),vec2<f32>(252,174),(t-57.0)/243.0,yellow,amber,1.0);
    deposit(&field,sheet,vec2<f32>(1366,683),vec2<f32>(228,200),(t-66.0)/206.0,yellow,amber,1.0);
    // The last drops continue wicking while the flourish is being scrubbed.
    deposit(&field,sheet,vec2<f32>(188,380),vec2<f32>(150,204),(t-103.0)/322.0,cyan,blue,0.84);
    deposit(&field,sheet,vec2<f32>(614,727),vec2<f32>(195,202),(t-117.0)/314.0,pink,raspberry,0.86);
    deposit(&field,sheet,vec2<f32>(1440,333),vec2<f32>(166,195),(t-158.0)/264.0,yellow,amber,0.87);
    let edge = min(pos, vec2<f32>(1672,940)-pos);
    let feather = smoothstep(0.0,55.0,min(edge.x,edge.y) + sheet.cloud.x*12.0);
    let alpha = field.coverage * feather * (1.0 - sample_input0(p).a);
    let color = field.pigment / max(0.0001, field.load);
    return vec4<f32>(color * alpha, alpha);
}
