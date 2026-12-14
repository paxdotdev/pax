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

// A flick leaves discrete beads on impact. Each bead wicks a short way into
// the paper independently, ahead of the wash that may eventually overtake it.
fn spray(local: vec2<f32>, t: f32, step_size: f32) -> f32 {
    let grid = local / step_size;
    let cell = floor(grid);
    let rnd = hash_cell(cell);
    let drop = hash_cell(cell + 37.0);
    let age = saturate((t - 0.023 - 0.018*drop.y)*13.0);
    let radius = step_size * (0.05 + 0.165*pow(abs(drop.x), 4.0)) * sqrt(age);
    let offset = fract(grid) - 0.5 - rnd*0.31;
    let center = (cell + 0.5 + rnd*0.31) * step_size;
    if age == 0.0 || drop.x + rnd.y < 0.03 || length(center / vec2<f32>(168,145)) > 0.56 + 0.55*drop.y {
        return 0.0;
    }
    let r = length(offset * vec2<f32>(0.95+0.18*rnd.y,1.22)) * step_size;
    return (1.0 - smoothstep(radius-0.8, radius+0.8, r)) * (0.8 + drop.y*0.2);
}

// Follow the axis of each throw. The capillary tail thins and breaks
// into drops, then the surrounding pulp takes up a little of its color.
fn trail(v: vec2<f32>, axis: vec2<f32>, width: f32, t: f32, fiber: f32) -> f32 {
    let u = max(0.0, dot(v, axis) / dot(axis, axis));
    let age = saturate(16.0*t - u);
    if u > 1.1 || age <= 0.0 { return 0.0; }
    let cross = length(v - axis * u);
    let jitter = noise(vec2<f32>(u * 9.0,width));
    let spread = width * (0.75 - u + 0.45*jitter.x - 0.17*jitter.y);
    let wick = age*(0.5+fiber) + width * 0.15*jitter.y;
    return 1.0-smoothstep(-0.8,0.85, cross - spread*sqrt(age) - wick);
}

fn flick(local: vec2<f32>, t: f32, color: vec3<f32>, sheet: Paper) -> vec4<f32> {
    if t <= 0.0 || any(abs(local) > vec2<f32>(220,230)) { return vec4<f32>(0); }
    let axis = mat2x2<f32>(0.8,-0.6,0.6,0.8) * local;
    let beads = max(spray(axis, t, 42.0), spray(axis+27.0, t, 17.0)*0.82);
    let v = local + sheet.cloud * 3.0;
    let a = trail(v, vec2<f32>(-178,-125), 13.6, t, sheet.tooth);
    let b = trail(v, vec2<f32>(-101,-188), 9.3, t-0.019, sheet.tooth);
    let c = trail(v, vec2<f32>(-187,-38), 7.6, t-0.012, sheet.tooth);
    let impact = 32.0 * sqrt(saturate(12.0*t)) - length(v + sheet.cloud*7.0 + sheet.tooth);
    let pool = smoothstep(-1.6,1.6,impact);
    let mist = max(max(a,b), max(c,pool));
    let body = 0.93 + sheet.cloud.x*0.18 + 0.09*sheet.tooth - 0.23*exp(-abs(impact)*0.3);
    return vec4<f32>(saturate(color * body), max(beads,mist));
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

fn confluence(pt: vec2<f32>, sheet: Paper, t: f32, portrait: bool) -> vec4<f32> {
    let cyan = vec3<f32>(0.08,0.95,0.97);
    let teal = vec3<f32>(0.0,0.34,0.49);
    let blue = vec3<f32>(0.08,0.68,1.0);
    let ink = vec3<f32>(0.02,0.04,0.72);
    let violet = vec3<f32>(0.81,0.44,0.98);
    let plum = vec3<f32>(0.37,0.06,0.52);
    let rose = vec3<f32>(1.0,0.25,0.55);
    let berry = vec3<f32>(0.71,0.0,0.25);
    let coral = vec3<f32>(1.0,0.40,0.34);
    let red = vec3<f32>(0.86,0.0,0.077);
    let honey = vec3<f32>(1.0,0.90,0.22);
    let amber = vec3<f32>(1.0,0.45,0.0);
    var field: WashField;
    // The smaller, dilute deposits below the lettering keep spreading as the
    // main colors settle. The tall composition restages the collision vertically.
    if portrait {
        deposit(&field,sheet,vec2<f32>(-105,-365),vec2<f32>(282,222),t/0.44,cyan,teal,1.0);
        deposit(&field,sheet,vec2<f32>(150,-289),vec2<f32>(236,239),(t-0.06)/0.48,blue,ink,1.0);
        deposit(&field,sheet,vec2<f32>(-125,-98),vec2<f32>(278,208),(t-0.12)/0.52,blue,ink,1.0);
        deposit(&field,sheet,vec2<f32>(143,-6),vec2<f32>(245,252),(t-0.19)/0.52,violet,plum,1.0);
        deposit(&field,sheet,vec2<f32>(-124,150),vec2<f32>(268,239),(t-0.24)/0.50,rose,berry,1.0);
        deposit(&field,sheet,vec2<f32>(132,220),vec2<f32>(233,195),(t-0.31)/0.51,coral,red,1.0);
        deposit(&field,sheet,vec2<f32>(279,287),vec2<f32>(101,97),(t-0.41)/0.39,honey,amber,1.0);
        deposit(&field,sheet,vec2<f32>(-41,385),vec2<f32>(274,219),(t-0.40)/0.60,rose,plum,0.52);
    } else {
        deposit(&field,sheet,vec2<f32>(-551,-106),vec2<f32>(302,211),t/0.49,cyan,teal,1.0);
        deposit(&field,sheet,vec2<f32>(-280,-118),vec2<f32>(280,207),(t-0.055)/0.46,blue,ink,1.0);
        // Keep the violet and rose fronts joined above the T's crossbar.
        deposit(&field,sheet,vec2<f32>(-12,-94),vec2<f32>(283,245),(t-0.14)/0.47,violet,plum,1.0);
        deposit(&field,sheet,vec2<f32>(302,-73),vec2<f32>(302,257),(t-0.21)/0.55,rose,berry,1.0);
        deposit(&field,sheet,vec2<f32>(596,-48),vec2<f32>(248,221),(t-0.28)/0.51,coral,red,1.0);
        deposit(&field,sheet,vec2<f32>(678,-217),vec2<f32>(105,93),(t-0.36)/0.42,honey,amber,1.0);
        deposit(&field,sheet,vec2<f32>(-463,68),vec2<f32>(255,173),(t-0.16)/0.62,cyan,teal,0.60);
        deposit(&field,sheet,vec2<f32>(-82,123),vec2<f32>(340,223),(t-0.28)/0.66,blue,plum,0.44);
        deposit(&field,sheet,vec2<f32>(359,144),vec2<f32>(303,226),(t-0.37)/0.63,rose,berry,0.46);
    }
    let left = select(vec2<f32>(-690,-210),vec2<f32>(-224,-438),portrait);
    let right = select(vec2<f32>(687,101),vec2<f32>(220,286),portrait);
    let drops = flick(pt-left,t,cyan,sheet);
    let spray_right = flick(right-pt,t-0.43,select(coral,amber,portrait),sheet);
    if drops.a > field.coverage { return drops; }
    if spray_right.a > field.coverage { return spray_right; }
    let color = field.pigment / max(0.0001, field.load);
    return vec4<f32>(color, field.coverage);
}

// Continue the dilute pools into the space below the pen. Parameterize the
// deposits by the sheet, but sample the paper isotropically in local pixels.
// This keeps the grain fixed as the front travels down a tall, narrow rail.
fn runoff(p: vec2<f32>, size: vec2<f32>, t: f32) -> vec4<f32> {
    if t <= 0.0 { return vec4<f32>(0); }
    let uv = p / size;
    let tall = parameters.portrait > 0.5;
    let scale = select(1.35, 2.1, tall);
    let pos = p * scale + vec2<f32>(71, 329);
    var sheet = paper(pos);
    let distortion = (sheet.wet - pos) / (size * scale);
    sheet.wet = (uv + distortion) * 1000.0;
    let teal = vec3<f32>(0.01,0.81,0.86);
    let navy = vec3<f32>(0.0,0.09,0.24);
    let blue = vec3<f32>(0.11,0.41,0.99);
    let plum = vec3<f32>(0.22,0.02,0.40);
    let violet = vec3<f32>(0.68,0.26,0.98);
    let rose = vec3<f32>(1.0,0.15,0.45);
    let wine = vec3<f32>(0.45,0.0,0.16);
    let coral = vec3<f32>(1.0,0.39,0.26);
    var field: WashField;
    // Three broad, dark tongues wick down from the lettering. The portrait
    // arrangement picks up the rose and violet directly below "Toolkit".
    deposit(&field,sheet,vec2<f32>(266,86),vec2<f32>(246,346),t/0.48,
            select(teal,violet,tall),navy,0.89);
    deposit(&field,sheet,vec2<f32>(481,124),vec2<f32>(226,389),(t-0.04)/0.56,
            select(blue,rose,tall),plum,0.92);
    deposit(&field,sheet,vec2<f32>(729,161),vec2<f32>(266,385),(t-0.12)/0.56,
            select(rose,coral,tall),wine,0.93);
    deposit(&field,sheet,vec2<f32>(153,456),vec2<f32>(204,331),(t-0.23)/0.51,teal,navy,0.88);
    deposit(&field,sheet,vec2<f32>(429,528),vec2<f32>(295,354),(t-0.31)/0.55,blue,plum,0.94);
    deposit(&field,sheet,vec2<f32>(682,493),vec2<f32>(218,335),(t-0.38)/0.46,violet,wine,0.93);
    deposit(&field,sheet,vec2<f32>(850,615),vec2<f32>(218,307),(t-0.46)/0.46,rose,wine,0.96);
    // The last reservoirs cross the lower trim. Keep their centers offset so
    // the lighter color breaks through at different heights across the page.
    deposit(&field,sheet,vec2<f32>(206,875),vec2<f32>(292,378),(t-0.55)/0.45,teal,navy,0.98);
    deposit(&field,sheet,vec2<f32>(414,1019),vec2<f32>(207,356),(t-0.63)/0.37,blue,plum,1.0);
    deposit(&field,sheet,vec2<f32>(631,927),vec2<f32>(227,301),(t-0.60)/0.40,rose,plum,1.0);
    deposit(&field,sheet,vec2<f32>(881,1078),vec2<f32>(186,316),(t-0.69)/0.31,coral,wine,0.99);

    let dye = field.pigment / max(0.0001, field.load);
    let fringe = p.y + distortion.y*size.y;
    let enter = smoothstep(0.0, 65.0, p.y) * smoothstep(-32.0, 56.0, fringe);
    let clear = smoothstep(-18.0, 89.0, fringe - parameters.clear_at);
    let light = parameters.light;
    let color = dye * mix(0.61 + 0.39*clear, 0.93, light);
    let a = field.coverage * enter * mix(0.68 + 0.26*clear, 0.34 + 0.22*clear, light);
    return vec4<f32>(color*a, a);
}

fn effect(p: vec2<f32>) -> vec4<f32> {
    let size = parameters.extent;
    if parameters.clear_at > 0.0 { return runoff(p, size, parameters.progress); }
    let solo = parameters.single > 0.5;
    let portrait = parameters.portrait > 0.5;
    let format = select(vec2<f32>(1800,900),vec2<f32>(930,1350),portrait);
    let canvas = select(format, vec2<f32>(1000,800), solo);
    let scale = max(0.001,min(size.x/canvas.x, size.y/canvas.y));
    let pt = (p - size*0.5) / scale;
    if any(abs(pt) > 0.5*canvas) || parameters.progress <= 0.0 { return vec4<f32>(0); }
    let sheet = paper(pt);
    var paint: vec4<f32>;
    if solo {
        paint = bloom(sheet, vec2<f32>(0), vec2<f32>(357,268), parameters.progress,
                      vec3<f32>(0.08,0.93,1.0), vec3<f32>(0.0,0.18,0.52));
        let beads = flick(pt + vec2<f32>(215,136), parameters.progress, vec3<f32>(0.1,0.76,0.92),sheet);
        if beads.a > paint.a { paint = beads; }
    } else {
        paint = confluence(pt, sheet, parameters.progress, portrait);
    }
    // Keep more dye in the lettering band on pale paper. Leave the outer
    // fringes dilute and let the actual substrate show through every stroke.
    let band = abs(pt.y + select(50.0,75.0,portrait));
    let dense = 1.0 - smoothstep(0.75,1.13,band / select(225.0,470.0,portrait));
    let dye = paint.rgb * (1.0 - parameters.light*(0.06+0.28*dense));
    let alpha = paint.a * mix(1.0, 0.46+0.32*dense, parameters.light) * (1.0 - sample_input0(p).a);
    return vec4<f32>(dye * alpha, alpha);
}
