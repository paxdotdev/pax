import { maskOpacity, nativeMaskPathBounds } from './native-mask-raster';
import type { MaskBounds, MaskRasterRequest } from './native-mask-raster';

// Recognize geometry, not its bounding box. In particular, rounded corners,
// skewed rectangles, holes, and unsupported SVG syntax must stay on the raster path.
export function nativeMaskRectangle(path: string): MaskBounds | undefined {
    const token = /[MLCQZ]|[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?/g;
    if (!/^[\s,]*$/.test(path.replace(token, ''))) return;
    const tokens = path.match(token) ?? [];
    const vertices: number[][] = [];
    let index = 0, closed = false;
    while (index < tokens.length) {
        const command = tokens[index++];
        if (command === 'Z') {
            closed = index === tokens.length;
            break;
        }
        const count = command === 'M' || command === 'L' ? 2 : command === 'Q' ? 4 : command === 'C' ? 6 : 0;
        if (!count || index + count > tokens.length) return;
        const points = tokens.slice(index, index + count).map(Number);
        if (!points.every(Number.isFinite)) return;
        index += count;
        const current = vertices[vertices.length - 1];
        if (command === 'M') {
            if (current) return;
            vertices.push(points);
        } else if (!current) {
            return;
        } else if (command === 'L') {
            if (points[0] !== current[0] || points[1] !== current[1]) vertices.push(points);
        } else {
            // Pax emits zero-radius corners as stationary cubic segments.
            // Even collinear but nonstationary curves are deliberately not inferred.
            if (!points.every((value, n) => value === current[n % 2])) return;
        }
    }
    if (!closed || vertices.length < 4) return;
    const first = vertices[0], last = vertices[vertices.length - 1];
    if (last[0] === first[0] && last[1] === first[1]) vertices.pop();
    if (vertices.length !== 4) return;
    const xs = vertices.map(p => p[0]), ys = vertices.map(p => p[1]);
    const bounds = {left: Math.min(...xs), top: Math.min(...ys), right: Math.max(...xs), bottom: Math.max(...ys)};
    if (bounds.left === bounds.right || bounds.top === bounds.bottom) return;
    if (new Set(vertices.map(p => `${p[0]},${p[1]}`)).size !== 4) return;
    for (let n = 0; n < 4; n++) {
        const p = vertices[n], next = vertices[(n + 1) % 4];
        if ((p[0] !== bounds.left && p[0] !== bounds.right)
            || (p[1] !== bounds.top && p[1] !== bounds.bottom)
            || (p[0] !== next[0] && p[1] !== next[1])) return;
    }
    return bounds;
}

function intersect(a: MaskBounds, b: MaskBounds): MaskBounds {
    return {left: Math.max(a.left, b.left), top: Math.max(a.top, b.top),
        right: Math.min(a.right, b.right), bottom: Math.min(a.bottom, b.bottom)};
}

// Full rectangular washes leave a constant fraction of the native content
// visible. Prove coverage for each path and clip before combining their alpha.
export function uniformNativeMaskAlpha(request: MaskRasterRequest): number | undefined {
    const {width, height, scale} = request;
    if (!(width > 0 && height > 0 && scale > 0)
        || !Number.isSafeInteger(width * scale) || !Number.isSafeInteger(height * scale)) return;
    const covers = (path: string) => {
        const box = nativeMaskRectangle(path);
        return box && box.left <= 0 && box.top <= 0 && box.right >= width && box.bottom >= height;
    };
    let alpha: number | undefined = 1;
    for (const entry of request.entries) {
        const opacity = maskOpacity(entry.opacity);
        if (!opacity || (alpha === undefined && opacity < 1)) continue;
        if (!covers(entry.path) || !entry.clips.every(covers)) {
            alpha = undefined;
            continue;
        }
        // An opaque foreground fully covers even a nonuniform contribution.
        if (opacity === 1) return 0;
        if (alpha !== undefined) alpha *= 1 - opacity;
    }
    return alpha;
}

// One opaque rectangle may subsume other occluders (e.g. a panel's lettering).
// Interior contributors cannot change its coverage. Leave an AA-sized margin
// so overlapping edges cannot strengthen fractional coverage at the boundary.
export function nativeMaskCoverage(request: Omit<MaskRasterRequest, 'key'>, scroller: boolean):
    {rectangle?: MaskBounds; contributors: MaskRasterRequest['entries']} {
    const full = {contributors: request.entries};
    if (![request.width, request.height, request.scale].every(v => Number.isFinite(v) && v > 0)) return full;
    const surface = {left: 0, top: 0, right: request.width, bottom: request.height};
    const candidates = request.entries.map(entry => {
        if (maskOpacity(entry.opacity) !== 1) return;
        // A path clipped to itself stays opaque in its interior. Its fractional
        // edges can differ, so it still needs the original raster below.
        if (entry.clips.length && !(scroller && entry.clips.length === 1 && entry.clips[0] === entry.path)) return;
        return nativeMaskRectangle(entry.path);
    });
    if (!candidates.some(Boolean)) return full;
    const bounds = request.entries.map(entry => {
        if (maskOpacity(entry.opacity) === 0) return null;
        let bound = nativeMaskPathBounds(entry.path);
        if (!bound) return undefined;
        for (const clip of entry.clips) {
            const clipBounds = nativeMaskPathBounds(clip);
            if (!clipBounds) return undefined;
            bound = intersect(bound, clipBounds);
        }
        bound = intersect(bound, surface);
        return bound.right > bound.left && bound.bottom > bound.top ? bound : null;
    });
    const margin = 1 / request.scale;
    const inside = (bound: MaskBounds, rect: MaskBounds) =>
        bound.left >= rect.left + margin && bound.right <= rect.right - margin
        && bound.top >= rect.top + margin && bound.bottom <= rect.bottom - margin;
    let largest: MaskBounds | undefined;
    let area = 0;
    for (let n = 0; n < candidates.length; n++) {
        const candidate = candidates[n];
        if (!candidate) continue;
        const size = (candidate.right - candidate.left) * (candidate.bottom - candidate.top);
        if (size > area) {
            largest = candidate;
            area = size;
        }
        if (request.entries[n].clips.length) continue;
        if (!bounds.every((bound, i) => i === n || bound === null || (bound && inside(bound, candidate)))) continue;
        const clipped = intersect(candidate, surface);
        if (clipped.right > clipped.left && clipped.bottom > clipped.top) return {...full, rectangle: clipped};
    }
    // A scroller can have a complex cutout even when only an interior mark moves.
    // Check one opaque panel to keep the extra work linear in the number of entries.
    if (!scroller || !largest) return full;
    const panel = largest;
    return {contributors: request.entries.filter((_, i) => {
        const bound = bounds[i];
        return !bound || candidates[i] === panel || !inside(bound, panel);
    })};
}
