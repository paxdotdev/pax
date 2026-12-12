struct Gradient {
    colors: array<vec4<f32>, 8>,
    stops_set1: vec4<f32>,
    stops_set2: vec4<f32>,
    position: vec2<f32>,
    main_axis: vec2<f32>,
    off_axis: vec2<f32>,
    stop_count: u32,
    type_id: u32,
    weight: f32,
    _pad0: u32,
    focal_point: vec2<f32>,
    _pad: array<vec4<u32>, 3>,
}

// Vector and solid paints share the same search. Fetch the two chosen
// colors directly from their respective storage or uniform buffers.
struct GradientSegment {
    left: u32,
    right: u32,
    weight: f32,
}

fn gradient_stop(a: vec4<f32>, b: vec4<f32>, index: u32) -> f32 {
    return select(a, b, index >= 4u)[index & 3u];
}

fn gradient_segment(a: vec4<f32>, b: vec4<f32>, count: u32, x: f32) -> GradientSegment {
    if x <= a.x { return GradientSegment(0u, 0u, 0.0); }
    let last = count - 1u;
    if x >= gradient_stop(a, b, last) { return GradientSegment(last, last, 0.0); }

    // Strict comparison keeps a hard edge at coincident interior stops.
    var right = 1u;
    for (var i = 1u; i < 8u; i++) {
        if i >= count { break; }
        if x < gradient_stop(a, b, i) {
            right = i;
            break;
        }
    }
    let left = right - 1u;
    let start = gradient_stop(a, b, left);
    let end = gradient_stop(a, b, right);
    return GradientSegment(left, right, (x - start) / (end - start));
}
