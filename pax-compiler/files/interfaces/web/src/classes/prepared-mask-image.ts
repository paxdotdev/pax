import type { NativeMaskEntry } from './messages/native-mask-update-patch';
import { prepareNativeMaskRaster } from './native-mask-raster';
import type { MaskBounds, MaskPreparation, MaskRasterRequest, PreparedMask } from './native-mask-raster';
import { paintWebkitMask } from './webkit-mask-canvas';
import type { WebkitMaskCanvas } from './webkit-mask-canvas';
import { nativeMaskCoverage, uniformNativeMaskAlpha } from './rectangular-native-mask';

// One displayed mask, at most one bitmap job, and the latest requested geometry.
// Ready coverage is not discarded until its replacement can be presented.
export class PreparedMaskImage {
    private desired?: MaskRasterRequest;
    private applied?: MaskRasterRequest;
    private failedKey?: string;
    private retained?: MaskPreparation;
    private pending?: MaskPreparation;
    private canvas?: WebkitMaskCanvas;
    private disposed = false;

    constructor(private element: HTMLElement, private createPreparation = prepareNativeMaskRaster,
        private scroller = false) {}

    update(entries: NativeMaskEntry[], width: number, height: number, scale: number) {
        if (this.disposed) return;
        // Patch objects are pooled; an asynchronous job owns its snapshot.
        const snapshot = entries.map(entry => ({...entry, clips: [...entry.clips]}));
        const request = {entries: snapshot, width, height, scale};
        const {rectangle, contributors} = nativeMaskCoverage(request, this.scroller);
        // The key describes coverage at this scale. Keep the full geometry for
        // the rasterizer and for a later pixel ratio with a different edge inset.
        this.desired = {...request, key: JSON.stringify([width, height, scale, contributors])};
        if (contributors.length < snapshot.length && this.applied?.key === this.desired.key
            && !this.canvas?.context.isContextLost?.()) {
            this.pending?.dispose();
            this.pending = undefined;
            return;
        }
        // A delegated scroller's cutout moves relative to its repeated base.
        const alpha = rectangle || this.scroller ? undefined : uniformNativeMaskAlpha(this.desired);
        const live = rectangle || alpha !== undefined ? undefined : paintWebkitMask(this.element, this.desired);
        if (rectangle || alpha !== undefined || live) {
            // Move coverage with the occluder in this update. No completion
            // for an earlier pose may subsequently overwrite it.
            const obsolete = this.pending;
            this.pending = undefined;
            obsolete?.dispose();
            const image = rectangle ? 'linear-gradient(white, white)'
                : live?.surface ? `-webkit-canvas(${live.surface.name})` : undefined;
            this.applyCoverage(image, live?.bounds ?? rectangle, this.desired, alpha);
            this.releaseCanvas();
            this.canvas = live?.surface;
            this.applied = this.desired;
            this.failedKey = undefined;
            this.retained?.dispose();
            this.retained = undefined;
            return;
        }
        this.prepare();
    }

    setPixelRatio(scale: number) {
        const request = this.desired;
        if (request && request.scale !== scale) this.update(request.entries, request.width, request.height, scale);
    }

    snapshotCanvas() {
        const surface = this.canvas;
        if (!surface) return;
        try {
            const url = surface.context.canvas.toDataURL('image/png');
            if (url.startsWith('data:image/png;')) return ['-webkit-canvas(' + surface.name + ')', `url("${url}")`] as const;
        } catch {
            // A failed readback must not cancel capture of the rest of the overlay.
        }
    }

    dispose() {
        this.disposed = true;
        this.desired = this.applied = undefined;
        this.failedKey = undefined;
        this.pending?.dispose();
        this.retained?.dispose();
        this.pending = this.retained = undefined;
        this.releaseCanvas();
    }

    private releaseCanvas() {
        this.canvas?.release();
        this.canvas = undefined;
    }

    private prepare() {
        const request = this.desired;
        if (this.disposed || this.pending || !request
            || request.key === this.applied?.key || request.key === this.failedKey) return;
        const job = this.createPreparation(request);
        this.pending = job;
        void this.present(job, request);
    }

    private async present(job: MaskPreparation, request: MaskRasterRequest) {
        try {
            const ready = await job.ready;
            if (this.disposed || this.pending !== job) return;
            // A reversal can return to already-applied geometry while another
            // job is pending. Do not replace it with that obsolete result.
            if (this.desired?.key !== this.applied?.key) {
                this.apply(ready, request);
                this.releaseCanvas();
                this.applied = request;
                this.retained?.dispose();
                this.retained = job;
            }
            this.failedKey = undefined;
        } catch {
            if (!this.disposed && this.pending === job) this.failedKey = request.key;
        } finally {
            if (this.retained !== job) job.dispose();
            if (this.pending === job) this.pending = undefined;
            // Publish completed work before preparing the latest request;
            // continuous animation must not starve presentation.
            this.prepare();
        }
    }

    private apply(ready: PreparedMask, request: MaskRasterRequest) {
        this.applyCoverage(ready.url ? `url("${ready.url}")` : undefined, ready.bounds, request);
    }

    private applyCoverage(image: string | undefined, bounds: MaskBounds | undefined, request: MaskRasterRequest, alpha = 1) {
        const style = this.element.style;
        const cropped = image && bounds;
        const color = alpha === 1 ? 'white' : `rgba(255,255,255,${alpha})`;
        style.webkitMaskImage = `linear-gradient(${color}, ${color})` + (cropped ? `, ${image}` : '');
        // A delegated vertical scroller paints in document space, but its
        // occluders are reported in viewport space. Tile the solid base, not
        // the cutout; neither mask image has to be rendered at document size.
        style.webkitMaskRepeat = this.scroller ? 'var(--pax-mask-base-repeat, no-repeat), no-repeat' : 'no-repeat';
        const cropPosition = !cropped ? '' : this.scroller
            ? `, ${bounds.left}px calc(${bounds.top}px + var(--pax-page-y, 0px))`
            : `, ${bounds.left}px ${bounds.top}px`;
        style.webkitMaskPosition = '0px 0px' + cropPosition;
        style.webkitMaskSize = `${request.width}px ${request.height}px`
            + (cropped ? `, ${bounds.right - bounds.left}px ${bounds.bottom - bounds.top}px` : '');
        // White is the source, cropped occluder alpha is the destination. Both
        // the CSS rectangle and raster fallback preserve coverage outside it.
        (style as any).webkitMaskComposite = 'source-out';
        style.maskComposite = 'subtract';
        style.maskMode = 'alpha';
    }
}
