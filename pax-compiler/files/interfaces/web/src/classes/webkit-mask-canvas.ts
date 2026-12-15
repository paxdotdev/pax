import {nativeMaskRasterBounds, paintNativeMaskCoverage} from './native-mask-raster';
import type {MaskRasterRequest} from './native-mask-raster';

// WebKit retains each named CSS canvas for the document's lifetime. Reuse
// names and clear the actual backing when the corresponding leaf retires.
// Small moving labels need a spare name while their previous coverage is
// still visible. Keep the backing limit independent of the number of names.
const slots = 32;
const maxCropPixels = 768 * 1024;
const maxLivePixels = 3 * 1024 * 1024;
type CanvasDocument = Document & {
    getCSSCanvasContext?(type: '2d', name: string, width: number, height: number): CanvasRenderingContext2D | null;
};
type Pool = {prefix: string; used: number[]};
const pools = new WeakMap<Document, Pool>();

export type WebkitMaskCanvas = {
    name: string;
    context: CanvasRenderingContext2D;
    release(): void;
};

function poolFor(doc: CanvasDocument): Pool | undefined {
    let pool = pools.get(doc);
    if (!pool) {
        if (!doc?.getCSSCanvasContext
            || !doc.defaultView?.CSS?.supports('-webkit-mask-image', '-webkit-canvas(pax-mask)')) return;
        // Separate bundles can mount into the same document.
        pool = {prefix: 'pax-mask-' + Math.random().toString(36).slice(2), used: Array(slots).fill(0)};
        pools.set(doc, pool);
    }
    return pool;
}

function acquire(doc: CanvasDocument, pool: Pool, slot: number, width: number, height: number) {
    const name = pool.prefix + '-' + slot;
    const context = doc.getCSSCanvasContext?.('2d', name, width, height);
    if (!context) return;
    return {
        name, context,
        release() {
            context.canvas.width = context.canvas.height = 0;
            pool.used[slot] = 0;
        },
    };
}

// Paint into a free slot. The currently displayed crop must survive
// allocation failure, exceptions and the fallback's asynchronous handoff.
export function paintWebkitMask(element: HTMLElement, request: MaskRasterRequest) {
    const doc: CanvasDocument = element.ownerDocument;
    const pool = poolFor(doc);
    if (!pool || typeof Path2D !== 'function') return;
    const bounds = nativeMaskRasterBounds(request);
    // Moving completely outside the leaf needs no canvas. Clear the old
    // cutout now, even when all the available slots are occupied.
    if (!bounds) return {surface: undefined, bounds: undefined};
    const slot = pool.used.indexOf(0);
    if (slot < 0) return;
    const width = Math.round((bounds.right - bounds.left) * request.scale);
    const height = Math.round((bounds.bottom - bounds.top) * request.scale);
    if (!(width > 0 && height > 0 && width * height <= maxCropPixels)) return;
    const other = pool.used.reduce((sum, area) => sum + area, 0);
    if (other + width * height > maxLivePixels) return;
    let surface: WebkitMaskCanvas | undefined;
    try {
        surface = acquire(doc, pool, slot, width, height);
        if (!surface) return;
        pool.used[slot] = width * height;
        paintNativeMaskCoverage(surface.context, request, bounds);
        // A 2D context can drop the draw without throwing under memory pressure.
        if (surface.context.isContextLost?.()) {
            surface.release();
            return;
        }
        return {surface, bounds};
    } catch {
        surface?.release();
        return;
    }
}
