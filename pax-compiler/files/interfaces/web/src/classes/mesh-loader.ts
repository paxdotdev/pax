const maxBytes = 32 * 1024 * 1024;
type Complete = (request: number, bytes: Uint8Array, error?: string) => void;

// Rust owns decoded geometry and path sharing. This per-mount reader owns only
// outstanding network requests and delivers the bytes to the requesting chassis.
export class MeshLoader {
    private reads = new Map<number, AbortController>();

    constructor(private cartridgeUrl: string, private complete: Complete) {}

    cancel(request: number) {
        this.reads.get(request)?.abort();
        this.reads.delete(request);
    }

    dispose() {
        for (const read of this.reads.values()) read.abort();
        this.reads.clear();
    }

    async load(request: number, path: string) {
        const controller = new AbortController();
        this.reads.set(request, controller);
        let bytes: Uint8Array = new Uint8Array();
        let error: string | undefined;
        try {
            const url = new URL(path.split('/').map(encodeURIComponent).join('/'), this.cartridgeUrl);
            const response = await fetch(url, {signal: controller.signal});
            if (!response.ok) throw new Error(`HTTP ${response.status}`);
            if (Number(response.headers.get('Content-Length')) > maxBytes) {
                controller.abort();
                throw new Error('GLB exceeds 32 MiB');
            }
            const reader = response.body?.getReader();
            if (!reader) throw new Error('Missing GLB response body');
            const chunks: Uint8Array[] = [];
            let length = 0;
            for (;;) {
                const {value, done} = await reader.read();
                if (done) break;
                length += value.length;
                if (length > maxBytes) {
                    await reader.cancel();
                    throw new Error('GLB exceeds 32 MiB');
                }
                chunks.push(value);
            }
            bytes = new Uint8Array(length);
            let offset = 0;
            for (const chunk of chunks) {
                bytes.set(chunk, offset);
                offset += chunk.length;
            }
        } catch (reason) {
            error = String(reason);
        }
        if (this.reads.get(request) !== controller) return;
        this.reads.delete(request);
        this.complete(request, bytes, error);
    }
}
