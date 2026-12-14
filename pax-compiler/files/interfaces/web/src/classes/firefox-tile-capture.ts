/// <reference types="@webgpu/types" />

export type GpuTileImage = {
    element: HTMLCanvasElement;
    close: () => void;
};

// A detached canvas keeps the exact submitted pixels until the native and
// input parts of their revision can be published in the same foreground turn.
export class FirefoxTileCapture {
    private pending = new Map<GPUQueue, number>();
    private frame?: number;
    private wakeTimer?: number;

    static forDocument(doc?: Document, mountingScroll?: () => boolean) {
        const ua = doc?.defaultView?.navigator.userAgent ?? '';
        if (doc && /Firefox\//.test(ua) && !/Android|Mobile|Tablet/.test(ua)
            && typeof GPUCanvasContext !== 'undefined' && typeof GPUCanvasContext.prototype.getConfiguration === 'function') {
            return new FirefoxTileCapture(doc, mountingScroll);
        }
    }

    private constructor(private doc: Document, private mountingScroll?: () => boolean) {}

    capture(source: OffscreenCanvas): Promise<GpuTileImage> | undefined {
        const input = source.getContext('webgpu');
        if (!(input instanceof GPUCanvasContext)) return;
        const config = input.getConfiguration();
        if (!config || !(config.usage & GPUTextureUsage.COPY_SRC)) return;

        const element = this.doc.createElement('canvas');
        element.width = source.width;
        element.height = source.height;
        const output = element.getContext('webgpu');
        if (!(output instanceof GPUCanvasContext)) return;
        try {
            output.configure({...config, usage: GPUTextureUsage.COPY_DST | GPUTextureUsage.RENDER_ATTACHMENT});
            const {device} = config;
            const encoder = device.createCommandEncoder();
            encoder.copyTextureToTexture({texture: input.getCurrentTexture()}, {texture: output.getCurrentTexture()},
                [element.width, element.height]);
            device.queue.submit([encoder.finish()]);
            return this.waitForCopy(device.queue).then(() => ({element, close: () => output.unconfigure()}),
                error => { output.unconfigure(); throw error; });
        } catch (error) {
            output.unconfigure();
            throw error;
        }
    }

    private waitForCopy(queue: GPUQueue) {
        const completion = queue.onSubmittedWorkDone();
        this.pending.set(queue, (this.pending.get(queue) ?? 0) + 1);
        if (this.frame === undefined) this.frame = this.doc.defaultView!.requestAnimationFrame(this.poll);
        return completion.finally(() => {
            const count = this.pending.get(queue);
            if (count === undefined) return;
            if (count === 1) this.pending.delete(queue);
            else this.pending.set(queue, count - 1);
            if (!this.pending.size) this.stopPolling();
        });
    }

    // Firefox can deliver queue completion on a ~100 ms timer (Mozilla bug
    // 1870699). A submission wakes its GPU service. Only the original copy
    // fence can release the image.
    private poll = () => {
        if (!this.doc.hidden) {
            this.wakeQueues();
            // A copy can finish just after the refresh poll while the foreground
            // competes with mounting. Share one wake halfway to the next 120 Hz
            // refresh. Continuing after mounting can delay scroll repairs.
            if (this.wakeTimer === undefined && this.mountingScroll?.()) {
                this.wakeTimer = this.doc.defaultView!.setTimeout(() => {
                    this.wakeTimer = undefined;
                    if (!this.doc.hidden && this.mountingScroll?.()) this.wakeQueues();
                }, 4);
            }
        }
        this.frame = this.doc.defaultView!.requestAnimationFrame(this.poll);
    };

    private wakeQueues() {
        for (const queue of this.pending.keys()) queue.submit([]);
    }

    private stopPolling() {
        if (this.frame !== undefined) this.doc.defaultView!.cancelAnimationFrame(this.frame);
        if (this.wakeTimer !== undefined) this.doc.defaultView!.clearTimeout(this.wakeTimer);
        this.frame = undefined;
        this.wakeTimer = undefined;
    }

    dispose() {
        this.pending.clear();
        this.stopPolling();
    }
}
