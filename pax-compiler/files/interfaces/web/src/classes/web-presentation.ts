import type {PaxChassisWeb} from '../types/pax-chassis-web';
import type {AdmissionGroups} from './admission-groups';
import type {NativeElementPool} from './native-element-pool';
import type {PresentationCoverage} from './surface-coordinator';
import type {SurfaceCanvasDescriptor} from './surface-host-policy';
import {FirefoxTileCapture, type GpuTileImage} from './firefox-tile-capture';
import {demandState, planCoverage, planSnapshot, reviewScene} from './presentation-plan';
import {SCROLLER_CONTAINER} from '../utils/constants';
import {sharedWorkBudget} from '../utils/shared-work-budget';

type CanvasImage = GpuTileImage & {lost?: () => boolean};
type TileImage = ImageBitmap | CanvasImage;

type Tile = {
    canvas: HTMLCanvasElement;
    // undefined awaits capture. null acknowledges a submitted transparent clear.
    image?: TileImage | null;
    gpuCopy?: boolean;
    firstDraw?: {parent: HTMLElement; placement: string; pose: number};
    observedDraw?: Tile['firstDraw'];
    error?: Error;
    discarded?: boolean;
    id: string;
    generation: string;
    content: string;
};

export type TileObserver = (event: 'tile-submitted' | 'tile-published' | 'tile-cleared',
    tile: Pick<Tile, 'id' | 'generation' | 'content'>) => void;

type Revision = {
    tiles: Map<HTMLCanvasElement, Tile>;
    messages: any[];
    scrollObservations: Map<string, any>;
    scrollCommands?: Map<number, Set<any>>;
    contentSizes?: Map<number, {width?: number; height?: number}>;
};

// One tick can replace an arbitrarily large branch. Above this watermark
// pace further feedback against GPU progress before calling its producer.
const feedbackMessageWatermark = 2048;
const immediate = new Set(['MeshLoad', 'MeshCancel', 'ImageLoad', 'Navigate', 'SetCursor', 'Screenshot']);

function revision(): Revision {
    return {tiles: new Map(), messages: [], scrollObservations: new Map()};
}

// Only the trailing run of observations can be replaced. Everything before
// the last ordering barrier is ready to pass directly to the native pool.
function flushObservations(batch: Revision) {
    for (const message of batch.scrollObservations.values()) batch.messages.push(message);
    batch.scrollObservations.clear();
}

// These two producers report sampled presentation state. Authored scroll
// commands and structural patches must retain their order, including a move
// to the root (an explicitly null parent_frame).
const observationFields = new Set(['id', 'subtree_depth', 'presentation_scroll_x', 'presentation_scroll_y',
    'scroll_revision_x', 'scroll_revision_y', 'presentation_projection', 'presented_bounds', 'presented_clip_bounds']);
function scrollObservationKey(patch: any): string | undefined {
    if (!patch || patch.id == null || 'parent_frame' in patch || patch.subtree_depth !== 0) return;
    if (Object.keys(patch).some(k => patch[k] != null && !observationFields.has(k))) return;
    if (patch.presented_bounds && patch.presented_clip_bounds && patch.presentation_projection
        && patch.presentation_scroll_x == null && patch.presentation_scroll_y == null) return 'geometry/' + patch.id;
    if ((patch.presentation_scroll_x != null || patch.presentation_scroll_y != null)
        && patch.presentation_projection == null
        && patch.presented_bounds == null && patch.presented_clip_bounds == null) return 'offset/' + patch.id;
}

function sameRevision(tile: Tile) {
    const data = tile.canvas.dataset;
    return data.surfaceGeneration === tile.generation && data.surfaceContentRevision === tile.content;
}

function current(tile: Tile) {
    return tile.canvas.isConnected && tile.canvas.id === tile.id && sameRevision(tile);
}

function discard(tile: Tile) {
    tile.discarded = true;
    tile.image?.close();
}

function captured(tile: Tile) {
    if (tile.error) throw tile.error;
    return tile.image !== undefined;
}

// A restored context reports healthy again, but its pixels are gone.
function lostSnapshot(tile: Tile) {
    const image = tile.image;
    return image && 'element' in image && image.lost?.();
}

type DisplayedTile = {
    element: HTMLCanvasElement;
    bitmap?: ImageBitmapRenderingContext;
    gpu?: GpuTileImage;
    content?: string;
    placement?: string;
    cell?: string;
};

type ScreenshotTile = Readonly<{
    element: HTMLCanvasElement;
    hasSource: boolean;
    canReadSource: () => boolean;
}>;

function removeFront(front: DisplayedTile) {
    front.element.remove();
    front.gpu?.close();
}

// Each lease has its own drawing buffer. The DOM canvas can be reassigned
// while an earlier bitmap request still reads its original private source.
function releaseDrawingBuffer(source: OffscreenCanvas): boolean {
    const context = source.getContext('webgpu');
    if (context && 'unconfigure' in context && typeof context.unconfigure === 'function') {
        context.unconfigure();
        return true;
    }
    return false;
}

// On Chrome a resolved bitmap is independent of the GPU source. Count every
// request, including superseded submissions that can resolve out of order.
const bitmapSources = new WeakMap<OffscreenCanvas, {pending: number; released: boolean}>();

function trackBitmapSource(canvas: HTMLCanvasElement, source: OffscreenCanvas, snapshot?: Promise<TileImage | null>) {
    let state = bitmapSources.get(source);
    if (!state) {
        const lease = {pending: 0, released: false};
        bitmapSources.set(source, lease);
        canvas.addEventListener('pax-surface-released', event => {
            if (event.target !== canvas || canvas.dataset.paxSurfaceOwners !== '0') return;
            lease.released = true;
            if (!lease.pending) releaseDrawingBuffer(source);
        }, {once: true});
        state = lease;
    }
    if (!snapshot) return;
    const lease = state;
    lease.pending++;
    const finish = () => {
        if (--lease.pending === 0 && lease.released) releaseDrawingBuffer(source);
    };
    snapshot.then(finish, finish);
}

// Safari finishes every 2D read before the lease releases its source.
// Leave the lifetime of any fallback bitmap source to the browser.
const privateSources = new WeakMap<OffscreenCanvas, 'detached' | 'async'>();

function trackCanvasSource(canvas: HTMLCanvasElement, source: OffscreenCanvas, detached: boolean) {
    if (!detached) {
        privateSources.set(source, 'async');
        return;
    }
    if (privateSources.has(source)) return;
    privateSources.set(source, 'detached');
    canvas.addEventListener('pax-surface-released', event => {
        if (event.target !== canvas || canvas.dataset.paxSurfaceOwners !== '0'
            || privateSources.get(source) !== 'detached') return;
        if (!releaseDrawingBuffer(source)) return;
        privateSources.delete(source);
        if (canvas.dataset.paxBitmapFront === 'recycle' || canvas.dataset.paxBitmapFront === 'defer') {
            // BrowserCanvasLease takes this once, before configuring the next
            // surface. Only the unconfigured source follows the pooled slot.
            (canvas as HTMLCanvasElement & {paxReusableSource?: OffscreenCanvas}).paxReusableSource = source;
        }
    }, {once: true});
}

// A fresh 2D canvas captures this submission before the source is reused.
// On Safari this avoids long stalls acquiring subsequent WebGPU contexts.
// Keep the same publication and retirement rules as other detached images.
function canvasSnapshot(doc: Document, source: OffscreenCanvas): Promise<CanvasImage> | undefined {
    const element = doc.createElement('canvas');
    element.width = source.width;
    element.height = source.height;
    const close = () => { element.width = 1; element.height = 1; };
    try {
        const context = element.getContext('2d');
        if (context) {
            context.drawImage(source, 0, 0);
            // A lost 2D context can silently ignore a draw.
            if (!context.isContextLost?.()) {
                let lost = false;
                element.addEventListener?.('contextlost', () => { lost = true; }, {once: true});
                return Promise.resolve({element, close, lost: () => lost || !!context.isContextLost?.()});
            }
        }
    } catch {
        // This source may still support the browser's bitmap snapshot.
    }
    close();
}

function queueCompletion(source: OffscreenCanvas) {
    try {
        const context = source.getContext('webgpu');
        if (typeof GPUCanvasContext === 'undefined' || !(context instanceof GPUCanvasContext)) return;
        const queue = context.getConfiguration?.()?.device.queue;
        if (!queue?.onSubmittedWorkDone) return;
        return queue.onSubmittedWorkDone();
    } catch {
        // Use the immediate copy if the browser cannot provide a completion.
        return;
    }
}

// A fast iPad scroll can replace the visible rows before a full scene
// publishes. Allow a burst of adjacent draws only when observed travel
// outruns roughly one viewport per slow publication.
const scrollBatchMs = 160;
const resumeRepaintsMs = 600;

// A read can only wait while the renderer still owns this exact buffer.
// Its deadline fires synchronously before another write, resize or release.
function deferredSnapshot(doc: Document, source: OffscreenCanvas, tile: Tile, deadline: AbortSignal,
    batch: Array<() => void> | undefined, capture?: NativeElementPool['publicationCapture']) {
    if (deadline.aborted) return Promise.reject(new Error('Submitted canvas already reused'));
    const done = batch ? undefined : queueCompletion(source);
    if (!batch && !done) return;
    return new Promise<TileImage | null>((resolve, reject) => {
        let pending = true;
        const snapshot = () => {
            const start = capture ? performance.now() : 0;
            const copy = canvasSnapshot(doc, source);
            if (!copy) trackCanvasSource(tile.canvas, source, false);
            const image = copy ?? createImageBitmap(source);
            if (capture) {
                const at = performance.now();
                capture.event(at, 'tile-snapshot-read', {submission: capture.submissionOf(tile),
                    trigger: deadline.aborted ? 'reuse' : batch ? 'batch' : 'queue',
                    method: copy ? 'canvas-2d' : 'bitmap',
                    elapsedMs: at - start});
            }
            return image;
        };
        const read = () => {
            if (!pending) return;
            pending = false;
            deadline.removeEventListener('abort', read);
            // Retirement removes the revision before the renderer releases
            // its buffer. A replacement gets a new stamp even on the same
            // canvas. Detachment alone can be temporary.
            if (!tile.discarded && !sameRevision(tile)) discard(tile);
            if (tile.discarded) { resolve(null); return; }
            try {
                // Forced and batched reads run within the render allowance.
                // Only a later queue callback needs to charge its own time.
                resolve(batch || deadline.aborted ? snapshot() : sharedWorkBudget.run(0, snapshot));
            } catch (error) {
                reject(error);
            }
        };
        deadline.addEventListener('abort', read, {once: true});
        if (batch) batch.push(read);
        else done?.then(read, error => {
            if (!pending) return;
            pending = false;
            deadline.removeEventListener('abort', read);
            reject(error);
        });
    });
}

// A 2D front cannot accept a bitmaprenderer context. Stage the fallback
// offscreen so a failed transfer leaves the displayed image and input intact.
function detachedBitmap(doc: Document, image: ImageBitmap): GpuTileImage {
    const element = doc.createElement('canvas');
    const close = () => { element.width = 1; element.height = 1; };
    try {
        element.width = image.width;
        element.height = image.height;
        const context = element.getContext('bitmaprenderer');
        if (!context) throw new Error('Missing bitmap presentation context');
        context.transferFromImageBitmap(image);
        return {element, close};
    } catch (error) {
        close();
        image.close();
        throw error;
    }
}

// Capture the placement of the bitmap that actually reached the display. The
// private source may already describe an unpublished resize when it retires.
function scrollerTilePlacement(source: HTMLCanvasElement): string | undefined {
    const d = source.dataset;
    if (!d.hostSignature?.startsWith('scroller:') || !d.tileKey || !d.surfaceSignature
        || !d.transformSignature) return;
    return JSON.stringify([d.hostSignature, d.tileKey, d.surfaceSignature, d.transformSignature,
        d.tileOriginX, d.tileOriginY, d.logicalWidth, d.logicalHeight, d.densityClamped, source.style.zIndex]);
}

// The ordinary renderer determines which tiles need new pixels. An image is
// requested from its private drawing buffer at submission, before another turn
// can overwrite it. Sealing detaches the ordered native prefix and input view.
export class WebPresentation {
    observeTile?: TileObserver;
    private readonly capture?: FirefoxTileCapture;
    private readonly canvasSnapshots: boolean;
    private readonly batchSnapshots: boolean;
    private readonly batchPageTiles: boolean;
    private repaintAfter?: number;
    private readBatch?: {reads?: Array<() => void>; incoming: boolean};
    private motion?: {id: number; height: number; at: number; excess: number; until: number};
    private pageMoved = false;
    private readonly pageFills: boolean;
    private pageTravel?: {id: number; low: number; high: number; returning: boolean};
    private pose = 0;
    private readonly retireBitmapSources: boolean;
    private working = revision();
    private sealed?: {batch: Revision; retained: boolean; fence?: bigint; coverage: PresentationCoverage;
        hidden?: ReturnType<AdmissionGroups['snapshot']>; textFeedbackRevision?: number; waitingCopy?: Tile};
    private settledTextFeedbackRevision?: number;
    // A render continuation can publish before the next foreground turn.
    // Keep its fence until that turn accounts for admission and advances the clock.
    private publishedFence?: bigint;
    private publishedInTurn = false;
    private repairingSubmission = false;
    private armed = false;
    private disposed = false;
    private fronts = new Map<HTMLCanvasElement, DisplayedTile>();
    private retired = new Set<DisplayedTile>();
    // The engine gives a scroller one content layer. Its slot in draw order
    // can move while the scroller and cell stay mounted.
    private cells = new Map<string, Set<DisplayedTile>>();
    private selectedCells = new Map<HTMLCanvasElement, string>();

    // A completed transparent clear has no front canvas, but it also counts
    // as a publication of this exact assignment.
    private published = new WeakMap<HTMLCanvasElement, {generation: string; content: string}>();
    hasPublished(source: HTMLCanvasElement): boolean {
        const receipt = this.published.get(source);
        return !!receipt && receipt.generation === source.dataset.surfaceGeneration
            && receipt.content === source.dataset.surfaceContentRevision;
    }

    displayedCell(host: HTMLElement, surface: SurfaceCanvasDescriptor, submitted: boolean): HTMLCanvasElement | undefined {
        if (submitted && !this.retired.size) return;
        const cells = this.cells.get(surface.hostSignature + '/' + surface.key);
        if (cells?.size !== 1) return;
        const front = cells.values().next().value!;
        if (front.element.parentElement !== host || !host.isConnected
            || surface.hostSignature !== 'scroller:' + host.dataset.scrollerId
            || front.element.width !== surface.backingWidth || front.element.height !== surface.backingHeight) return;
        // A scroller’s private canvas occupies z-index 0 inside its own host.
        const placement = JSON.stringify([surface.hostSignature, surface.key, surface.surfaceSignature, surface.transformSignature,
            String(surface.left), String(surface.top), String(surface.width), String(surface.height),
            String(!!surface.densityClamped), '0']);
        if (front.placement === placement) return front.element;
    }

    selectDisplayedCells(cells: Map<HTMLCanvasElement, string>) {
        this.selectedCells = cells;
    }

    // A front can outlive its lease. Follow a replacement display element, but
    // only read GPU pixels from the assignment published at request time.
    displayedTileReferences(): ReadonlyMap<HTMLCanvasElement, ScreenshotTile> {
        const tiles = new Map<HTMLCanvasElement, ScreenshotTile>();
        const track = (front: DisplayedTile, source?: HTMLCanvasElement) => {
            const host = front.element.parentElement;
            const {paxDisplayedTile: id, layerId, tileKey} = front.element.dataset;
            const signature = source?.dataset.hostSignature;
            const receipt = source && this.published.get(source);
            const lease = source && id && receipt ? {canvas: source, id, ...receipt} : undefined;
            tiles.set(front.element, {
                get element() { return front.element; },
                hasSource: !!source && source.dataset.layerId === layerId && source.dataset.tileKey === tileKey,
                canReadSource: () => !!lease && current(lease)
                    && this.fronts.get(lease.canvas) === front && front.content === lease.content
                    && lease.canvas.parentElement === host && front.element.parentElement === host
                    && lease.canvas.dataset.layerId === layerId && lease.canvas.dataset.tileKey === tileKey
                    && lease.canvas.dataset.hostSignature === signature
                    && (layerId === '0' ? host === this.root && signature === 'root'
                        : host?.dataset.scrollerId != null && signature === 'scroller:' + host.dataset.scrollerId),
            });
        };
        this.fronts.forEach((front, source) => track(front, source));
        for (const front of this.retired) track(front);
        return tiles;
    }

    private forgetCell(front: DisplayedTile) {
        if (front.cell === undefined) return;
        const bucket = this.cells.get(front.cell)!;
        bucket.delete(front);
        if (!bucket.size) this.cells.delete(front.cell);
        front.cell = undefined;
        this.selectedCells.delete(front.element);
    }

    private dropFront(source: HTMLCanvasElement, front: DisplayedTile) {
        source.removeEventListener('pax-tile-retirement', this.retire);
        this.fronts.delete(source);
        this.forgetCell(front);
        removeFront(front);
    }

    // Restoration cannot recover a 2D snapshot's pixels. Identify the exact
    // displayed element, since multiple submissions can share one revision.
    private snapshotLost = (event: Event) => {
        const element = event.target;
        for (const [source, front] of this.fronts) {
            if (front.element !== element) continue;
            this.dropFront(source, front);
            if (!source.isConnected || front.content !== source.dataset.surfaceContentRevision
                || source.id !== front.element.dataset.paxDisplayedTile
                || !this.hasPublished(source)) return;
            this.published.delete(source);
            // A replacement already awaiting its fence still owns this lease.
            for (const batch of [this.working, this.sealed?.batch]) {
                const tile = batch?.tiles.get(source);
                if (tile && current(tile) && !tile.error && !tile.discarded) return;
            }
            this.native?.requeueLostSurface(source);
            return;
        }
        for (const front of this.retired) {
            if (front.element !== element) continue;
            this.retired.delete(front);
            this.forgetCell(front);
            removeFront(front);
            return;
        }
    };

    // The GPU renders offscreen. Keep the displayed bitmap independent from
    // its recyclable submission endpoint so a layer can change owners while
    // the browser is still showing the previous scene.
    private display(tile: Tile, image: TileImage | null) {
        const source = tile.canvas;
        let front = this.fronts.get(source);
        if (image === null) {
            if (front) this.dropFront(source, front);
            this.recordPublication(tile);
            this.observeTile?.('tile-cleared', tile);
            return;
        }
        if (!front) {
            const element = 'element' in image ? image.element : source.ownerDocument.createElement('canvas');
            element.className = source.className;
            element.style.position = 'absolute';
            element.style.pointerEvents = 'none';
            element.style.zIndex = source.style.zIndex;
            source.after(element);
            front = {element};
            this.bindFront(source, front);
        }
        const gpu = 'element' in image ? image : undefined;
        if ((gpu && front.element !== gpu.element) || (!gpu && front.gpu)) {
            const previous = front.element;
            const next = gpu?.element ?? source.ownerDocument.createElement('canvas');
            next.className = previous.className;
            next.style.cssText = previous.style.cssText;
            Object.assign(next.dataset, previous.dataset);
            const selection = this.selectedCells.get(previous);
            if (selection !== undefined) {
                this.selectedCells.delete(previous);
                this.selectedCells.set(next, selection);
            }
            previous.replaceWith(next);
            front.gpu?.close();
            front.element = next;
            front.bitmap = undefined;
        }
        front.gpu = gpu;
        const {element} = front;
        if (front.content !== tile.content) {
            const {tileOriginX, tileOriginY, logicalWidth, logicalHeight} = source.dataset;
            element.style.left = tileOriginX + 'px';
            element.style.top = tileOriginY + 'px';
            element.style.width = logicalWidth + 'px';
            element.style.height = logicalHeight + 'px';
            front.content = tile.content;
            front.placement = scrollerTilePlacement(source);
            const cell = front.placement ? source.dataset.hostSignature + '/' + source.dataset.tileKey : undefined;
            if (cell !== front.cell) {
                this.forgetCell(front);
                if (cell !== undefined) {
                    const bucket = this.cells.get(cell) ?? new Set<DisplayedTile>();
                    bucket.add(front);
                    this.cells.set(cell, bucket);
                    front.cell = cell;
                }
            }
        }
        if (!('element' in image)) {
            front.bitmap ??= element.getContext('bitmaprenderer') ?? undefined;
            if (!front.bitmap) throw new Error('Missing bitmap presentation context');
            if (element.width !== image.width) element.width = image.width;
            if (element.height !== image.height) element.height = image.height;
            front.bitmap.transferFromImageBitmap(image);
        }
        this.recordPublication(tile);
        this.observeTile?.('tile-published', tile);
    }

    private recordPublication({canvas, generation, content}: Tile) {
        if (!this.hasPublished(canvas)) this.published.set(canvas, {generation, content});
    }

    private bindFront(source: HTMLCanvasElement, front: DisplayedTile) {
        const d = front.element.dataset;
        d.paxDisplayedTile = source.id;
        d.layerId = source.dataset.layerId;
        d.tileKey = source.dataset.tileKey;
        // A native delete can disconnect the host before its lease retires.
        source.addEventListener('pax-tile-retirement', this.retire, {once: true});
        this.fronts.set(source, front);
    }

    private retiredDestination(front: DisplayedTile): HTMLCanvasElement | 'bitmap-only' | undefined {
        const {element, placement} = front;
        const host = element.parentElement;
        if (!placement || !host?.isConnected || host.dataset.role !== 'scroller-canvas-host') return;
        let source: HTMLCanvasElement | undefined;
        for (const child of Array.from(host.children)) {
            if (!(child instanceof HTMLCanvasElement) || child.dataset.paxBitmapFront === undefined
                || child.dataset.tileKey !== element.dataset.tileKey) continue;
            if (source) return;
            source = child;
        }
        const selected = this.selectedCells.get(element);
        if (!source && selected && element.closest('[data-pax-private-tiles]') === this.root
            && front.cell === 'scroller:' + host.dataset.scrollerId + '/' + element.dataset.tileKey) return 'bitmap-only';
        if (source && (source.dataset.layerId !== element.dataset.layerId || selected === source.id)
            && !this.fronts.has(source)
            && source.closest('[data-pax-private-tiles]') === this.root
            && source.dataset.hostSignature === 'scroller:' + host.dataset.scrollerId
            && Number(source.dataset.expectedBackingWidth) === element.width
            && Number(source.dataset.expectedBackingHeight) === element.height
            && scrollerTilePlacement(source) === placement) return source;
    }

    private retire = (event: Event) => {
        const source = event.target as HTMLCanvasElement;
        const front = this.fronts.get(source);
        if (!front) return;
        this.fronts.delete(source);
        if (this.armed) this.retired.add(front);
        else {
            this.forgetCell(front);
            removeFront(front);
        }
    };

    constructor(private root: Element, private chassis: PaxChassisWeb,
        private apply: (messages: any[]) => void, private coverage: () => PresentationCoverage | undefined,
        readScroll: () => [number, number, number][], private groups?: AdmissionGroups,
        private native?: Pick<NativeElementPool, 'textFeedbackRevision' | 'publishInitialText' | 'coherentInitialText'
            | 'invalidateSurfaceHostObservation' | 'synchronousFrameMasks' | 'requeueLostSurface' | 'publicationCapture'
            | 'requiredPageTileOwner' | 'presentationDemand'>,
        private scrollPhase?: () => 'mounting' | 'mounted' | undefined, private retryAfterCopy?: () => void) {
        this.capture = FirefoxTileCapture.forDocument(root.ownerDocument, () => this.scrollPhase?.() === 'mounting');
        this.canvasSnapshots = chassis.prefer_canvas_snapshots?.() === true;
        this.pageFills = this.canvasSnapshots && chassis.supports_early_first_publication?.() === true;
        this.retireBitmapSources = chassis.retire_bitmap_sources?.() === true;
        const recycle = this.canvasSnapshots && chassis.reuse_canvas_sources?.();
        const experimental = this.canvasSnapshots && new URLSearchParams(root.ownerDocument.defaultView?.location?.search)
            .get('pax_defer_tile_snapshots') === '1';
        this.batchSnapshots = experimental && chassis.batch_canvas_repaints?.() === true;
        // Only iPad supports both same-service batching and reusable sources.
        this.batchPageTiles = this.batchSnapshots && recycle === true;
        const defer = recycle && (this.batchSnapshots || (this.pageFills && experimental));
        root.setAttribute('data-pax-private-tiles', this.capture ? 'gpu-copy' : defer ? 'defer'
            : this.batchSnapshots ? 'batch' : recycle ? 'recycle' : '');
        root.addEventListener('pax-tile-submission', this.submitted);
        // Context loss does not bubble. Detached snapshots are checked before publication.
        if (this.canvasSnapshots) root.addEventListener('contextlost', this.snapshotLost, true);
        chassis.set_displayed_scroll_reader(readScroll);
    }

    // Let adjacent submissions reach the GPU before a blocking 2D read.
    // Stationary iPad repaints finish inside the service. Fast iPad draws
    // and stationary Mac repaints can wait until the GPU queue completes.
    renderBatch<T>(render: () => T, incoming = false): T {
        if (!this.batchSnapshots || !this.armed || this.readBatch) return render();
        if (!incoming) {
            if (this.pageMoved) return render();
            const now = performance.now();
            this.repaintAfter ??= now + resumeRepaintsMs;
            if (now < this.repaintAfter) return render();
        }
        const reads: Array<() => void> | undefined = this.batchPageTiles && !incoming ? [] : undefined;
        this.readBatch = {reads, incoming};
        try {
            return render();
        } finally {
            this.readBatch = undefined;
            if (reads) for (const read of reads) read();
        }
    }

    // An individual canvas can still fall back to a bitmap snapshot.
    get supportsGpuTileCopies() { return this.capture !== undefined; }

    // A pause at a turn is not necessarily the end of a gesture.
    observeScrollMotion() {
        if (this.batchSnapshots) this.repaintAfter = performance.now() + resumeRepaintsMs;
    }

    get batchIncoming() {
        return this.armed && !!this.motion && performance.now() < this.motion.until;
    }

    // The observed range is a scheduling hint only. It neither retains
    // tiles nor proves that a row is current.
    observePageScroll(id: number, from: number, to: number, height?: number) {
        this.pageMoved = true;
        this.observeScrollMotion();
        if (!Number.isFinite(from) || !Number.isFinite(to)) {
            this.motion = undefined;
            return;
        }
        if (this.batchPageTiles) {
            if (height === undefined || !Number.isFinite(height) || height <= 0) {
                this.motion = undefined;
                return;
            }
            const at = performance.now();
            if (this.motion?.id !== id || this.motion.height !== height) {
                this.motion = {id, height, at, excess: 0, until: 0};
            }
            // Accumulate distance in viewports. A pause drains the burst,
            // while a reversal still exposes cells that may need a first draw.
            const motion = this.motion;
            const remaining = Math.max(0, motion.excess - (at - motion.at) / scrollBatchMs);
            motion.excess = Math.min(0.5, remaining + Math.abs(to - from) / height);
            motion.at = at;
            if (motion.excess >= 0.5) motion.until = at + scrollBatchMs;
        }
        if (!this.pageFills) return;
        if (this.pageTravel?.id !== id) {
            this.pageTravel = {id, low: from, high: from, returning: false};
        }
        const range = this.pageTravel;
        range.returning = to >= range.low && to <= range.high;
        range.low = Math.min(range.low, to);
        range.high = Math.max(range.high, to);
    }

    private mayDeferSnapshot(canvas: HTMLCanvasElement) {
        // The iPhone experiment offers a deadline directly on each submission.
        if (!this.batchSnapshots) return true;
        if (!this.readBatch) return false;
        if (this.readBatch.incoming) return true;
        if (!this.hasPublished(canvas)) return false;
        // A delayed read can cost an extra refresh for the whole page.
        // Keep repaints identified as required page tiles synchronous.
        return this.native?.requiredPageTileOwner?.(canvas) == null;
    }

    private submitted = (event: Event) => {
        if (this.disposed) return;
        const canvas = event.target;
        if (!(canvas instanceof HTMLCanvasElement) || canvas.closest('[data-pax-private-tiles]') !== this.root) return;
        const tile: Tile = {canvas, id: canvas.id,
            generation: canvas.dataset.surfaceGeneration!, content: canvas.dataset.surfaceContentRevision!};
        const batch = this.sealed && this.sealed.fence === undefined ? this.sealed.batch : this.working;
        if (this.pageTravel?.returning && this.armed && !this.sealed && !batch.messages.length
            && canvas.parentElement && canvas.dataset.hostSignature === 'scroller:' + this.pageTravel.id
            && !this.fronts.has(canvas)) {
            const placement = scrollerTilePlacement(canvas);
            if (placement) tile.firstDraw = {parent: canvas.parentElement, placement, pose: this.pose};
        }
        // A diagnostic on the first descent must never arm a real revisit fill.
        if (this.pageFills && this.native?.publicationCapture && canvas.parentElement && !this.hasDisplayedContent(canvas)) {
            const placement = scrollerTilePlacement(canvas);
            if (placement) tile.observedDraw = {parent: canvas.parentElement, placement, pose: this.pose};
        }
        const previous = batch.tiles.get(canvas);
        if (previous) discard(previous);
        batch.tiles.set(canvas, tile);
        this.observeTile?.('tile-submitted', tile);
        // A synchronous WebGPU swap chain transfer can return the preceding
        // tile on WebKit, even when display waits for the queue. Take a
        // snapshot while this submission still owns the drawing buffer.
        const fail = (cause: unknown) => {
            if (tile.discarded) return;
            tile.image?.close();
            tile.image = undefined;
            tile.error = new Error(`Could not present Pax tile ${tile.id} (${tile.content}): ${cause}`);
            // An optional failure may never become a visible publication error.
            if (current(tile)) console.warn(tile.error);
        };
        try {
            const submission = event as CustomEvent<OffscreenCanvas> & {
                paxTransparentClear?: boolean;
                paxReadDeadline?: AbortSignal;
            };
            const clear = submission.paxTransparentClear === true;
            const copy = clear ? undefined : this.capture?.capture(submission.detail);
            tile.gpuCopy = copy !== undefined;
            const useCanvas = this.canvasSnapshots && !clear && !copy;
            const deferred = useCanvas && submission.paxReadDeadline && this.mayDeferSnapshot(canvas)
                ? deferredSnapshot(this.root.ownerDocument, submission.detail, tile, submission.paxReadDeadline,
                    this.readBatch?.reads, this.native?.publicationCapture) : undefined;
            const detached = deferred ?? (useCanvas ? canvasSnapshot(this.root.ownerDocument, submission.detail) : undefined);
            if (this.canvasSnapshots) trackCanvasSource(canvas, submission.detail, clear || !!detached);
            const snapshot = clear ? Promise.resolve(null) : copy ?? detached ?? createImageBitmap(submission.detail);
            // A canvas copy can spend most of the host turn before the promise exists.
            this.native?.publicationCapture?.tile('tile-snapshot-requested', tile, undefined,
                clear ? 'clear' : copy ? 'gpu-copy' : deferred ? 'deferred-2d' : detached ? 'canvas-2d' : 'bitmap');
            if (this.retireBitmapSources) trackBitmapSource(canvas, submission.detail, clear ? undefined : snapshot);
            snapshot.then(image => {
                if (tile.discarded) { image?.close(); return; }
                if (this.canvasSnapshots && image && !('element' in image)) {
                    image = detachedBitmap(canvas.ownerDocument, image);
                }
                tile.image = image;
                this.native?.publicationCapture?.tile('tile-snapshot-ready', tile);
                // Firefox can deliver the render fence one task before its canvas copy.
                // Only a blocked revision can request another normal coverage check.
                if (this.sealed?.waitingCopy === tile && current(tile)) {
                    this.sealed.waitingCopy = undefined;
                    this.retryAfterCopy?.();
                }
                if (!this.armed) {
                    if (this.canvasSnapshots && lostSnapshot(tile)) {
                        this.rejectSnapshot(batch, tile);
                        return;
                    }
                    if (current(tile)) this.display(tile, image);
                    else image?.close();
                    batch.tiles.delete(canvas);
                }
            }).catch(fail);
        } catch (cause) {
            fail(cause);
        }
    };

    // A held loader can reveal before steady-state frame publication is armed.
    bootstrapTilesReady(coverage?: PresentationCoverage) {
        if (this.armed) return true;
        coverage ??= this.coverage();
        if (!coverage) return false;
        for (const tile of this.working.tiles.values()) {
            if (coverage.required.has(tile.id) && current(tile) && !captured(tile)) return false;
        }
        return true;
    }

    receive(messages: any[]) {
        if (this.disposed) return;
        if (!this.armed) {
            const hidden = this.groups?.snapshot(messages);
            this.apply(messages);
            if (hidden) this.groups?.publish(hidden);
            return;
        }
        for (const message of messages) {
            if (immediate.has(Object.keys(message)[0])) {
                // Resource requests can unblock a future frame. Navigation and
                // cursor changes belong to the originating interaction.
                this.apply([message]);
                continue;
            }
            const patch = message.ScrollerUpdate;
            // Plan the incoming tiles against the extent that will accompany
            // them. Applying the patch now would resize the displayed scroller
            // and could clamp a live gesture before publication.
            if (patch && (patch.size_inner_pane_x != null || patch.size_inner_pane_y != null)) {
                const sizes = this.working.contentSizes ??= new Map();
                const size = sizes.get(patch.id) ?? {};
                if (patch.size_inner_pane_x != null) size.width = patch.size_inner_pane_x;
                if (patch.size_inner_pane_y != null) size.height = patch.size_inner_pane_y;
                sizes.set(patch.id, size);
                this.native?.invalidateSurfaceHostObservation?.();
            }
            if (patch && !('parent_frame' in patch) && (patch.scroll_x != null || patch.scroll_y != null)) {
                const byId = this.working.scrollCommands ??= new Map();
                let commands = byId.get(patch.id);
                if (!commands) byId.set(patch.id, commands = new Set());
                commands.add(patch);
            }
            const key = scrollObservationKey(patch);
            const observations = this.working.scrollObservations;
            if (key === undefined) {
                if (observations.size) flushObservations(this.working);
                this.working.messages.push(message);
                continue;
            }
            const previous = observations.get(key)?.ScrollerUpdate;
            if (previous) {
                if (previous.presentation_scroll_x != null && message.ScrollerUpdate.presentation_scroll_x == null) {
                    message.ScrollerUpdate.presentation_scroll_x = previous.presentation_scroll_x;
                    if (previous.scroll_revision_x != null) message.ScrollerUpdate.scroll_revision_x = previous.scroll_revision_x;
                }
                if (previous.presentation_scroll_y != null && message.ScrollerUpdate.presentation_scroll_y == null) {
                    message.ScrollerUpdate.presentation_scroll_y = previous.presentation_scroll_y;
                    if (previous.scroll_revision_y != null) message.ScrollerUpdate.scroll_revision_y = previous.scroll_revision_y;
                }
                observations.delete(key);
            }
            observations.set(key, message);
        }
    }

    incomingContentSize(id: number) {
        return (this.sealed?.batch ?? this.working).contentSizes?.get(id);
    }

    get hasQueuedScrollCommands() {
        return !!(this.working.scrollCommands?.size || this.sealed?.batch.scrollCommands?.size);
    }

    // User input is newer than a movement command waiting for bitmap publication.
    // Keep structural positioning (especially a loop rebase) atomic with its layout.
    nativeScrollIntent(id: number, x: boolean, y: boolean) {
        for (const batch of [this.working, this.sealed?.batch]) {
            const commands = batch?.scrollCommands?.get(id);
            if (!commands) continue;
            for (const p of commands) {
                if (x && p.content_origin_x == null && p.size_inner_pane_x == null && p.size_x == null && p.snap_points_x == null)
                    delete p.scroll_x;
                if (y && p.content_origin_y == null && p.size_inner_pane_y == null && p.size_y == null && p.snap_points_y == null)
                    delete p.scroll_y;
                if (p.scroll_x == null && p.scroll_y == null) commands.delete(p);
            }
            if (!commands.size) batch!.scrollCommands!.delete(id);
        }
    }

    canSettleFeedback() {
        if (this.working.messages.length + this.working.scrollObservations.size < feedbackMessageWatermark) return true;
        const fence = this.chassis.web_submission_fence();
        return fence !== undefined && this.chassis.web_submission_complete(fence);
    }

    get hasPendingFrame() { return !!this.sealed || this.publishedFence !== undefined; }
    get hasRetainedFrame() { return this.sealed?.retained ?? false; }
    get awaitingFence() { return this.pendingFence !== undefined; }
    get pendingFence() { return this.sealed?.fence ?? this.publishedFence; }
    get canRetryBeforePaint() { return !this.publishedInTurn && this.sealed?.fence !== undefined; }
    get awaitingPaint() { return this.publishedFence !== undefined; }
    get hasUnsealedTiles() { return this.working.tiles.size !== 0; }
    get hasPendingPageFill() {
        return this.pageTravel?.returning && this.hasUnsealedTiles && !this.working.messages.length;
    }
    get tracksGroups() { return !!this.groups; }

    private hasDisplayedContent(canvas: HTMLCanvasElement) {
        // A new lease may still have its predecessor's displayed bitmap.
        const d = canvas.dataset;
        return this.hasPublished(canvas) || this.fronts.has(canvas)
            || this.cells.has(d.hostSignature + '/' + d.tileKey);
    }

    private overlapsReplacement(canvas: HTMLCanvasElement, peer: HTMLCanvasElement) {
        if (!this.hasDisplayedContent(peer)) return false;
        // Keep a continuous page drawing together, including work spanning
        // adjacent rows. A nested canvas can change independently only if
        // both its displayed and incoming pixels are clear of this row.
        const d = canvas.dataset;
        if (peer.dataset.hostSignature === d.hostSignature) return true;
        const front = this.fronts.get(peer);
        if (!front?.placement || !front.element.isConnected || front.element.parentElement !== peer.parentElement
            || front.placement !== scrollerTilePlacement(peer)) return true;
        // A fixed sibling can cross this row on the very next scroll. Require
        // a clipped child of the same page and compare its entire viewport,
        // since the child can also scroll before the replacement publishes.
        const host = canvas.parentElement!;
        const selector = '.' + SCROLLER_CONTAINER;
        const parent = host.closest(selector);
        const child = peer.closest<HTMLElement>(selector);
        if (!parent || !child || child.parentElement?.closest(selector) !== parent
            || !['auto', 'hidden', 'scroll', 'clip'].includes(child.style.overflowY)) return true;
        // Only the unscaled, viewport-aligned page can delegate scrolling.
        // Its private source is display:none, so measure the common host.
        const page = host.getBoundingClientRect();
        const bounds = child.getBoundingClientRect();
        const top = page.top + Number(d.tileOriginY);
        const bottom = top + Number(d.logicalHeight);
        return !(bounds.height > 0 && Math.abs(page.height - host.offsetHeight) < 1
            && (bottom + 1 < bounds.top || top - 1 > bounds.bottom));
    }

    // A newly exposed cell can fill a hole in the displayed page while a
    // different surface is still drawing. Leave the native and input revision
    // intact. Only the browser's own scroll offset may differ from that view.
    publishFirstPageTiles() {
        const batch = this.working;
        if (!this.hasPendingPageFill || !this.native || this.disposed || this.hasPendingFrame || this.publishedInTurn
            || batch.scrollCommands?.size || batch.scrollObservations.size > 1
            || this.settledTextFeedbackRevision !== this.native.textFeedbackRevision) return;
        let fenceChecked = false;
        candidate: for (const [canvas, tile] of batch.tiles) {
            const first = tile.firstDraw;
            if (!first || first.pose !== this.pose || !tile.image || tile.gpuCopy || tile.error || tile.discarded
                || !current(tile) || this.hasDisplayedContent(canvas) || lostSnapshot(tile)) continue;
            const page = this.native.requiredPageTileOwner(canvas);
            const d = canvas.dataset;
            if (page == null || page !== this.pageTravel?.id || !d.tileKey || first.parent !== canvas.parentElement
                || first.placement !== scrollerTilePlacement(canvas)
                || d.surfaceConfiguredGeneration !== tile.generation || d.surfaceSubmittedRevision !== tile.content) continue;
            if (!fenceChecked) {
                if (batch.scrollObservations.size && !batch.scrollObservations.has('offset/' + page)) return;
                const fence = this.chassis.web_submission_fence();
                if (fence === undefined || !this.chassis.web_submission_complete(fence)) return;
                fenceChecked = true;
            }
            for (const peer of batch.tiles.keys()) {
                if (this.overlapsReplacement(canvas, peer)) continue candidate;
            }
            if (!this.chassis.can_publish_page_tile?.(page, d.tileKey)) continue;
            batch.tiles.delete(canvas);
            this.display(tile, tile.image);
        }
    }

    // An approaching tile can spend the whole grant on its first draw.
    // If it has since entered the viewport, ask the engine to finish visible
    // work before another speculative draw. Only settled() can seal the pose.
    requestFirstPublication(): boolean {
        if (!this.canvasSnapshots || !this.armed || this.disposed || this.hasPendingFrame
            || this.publishedInTurn || !this.working.tiles.size) return false;
        let live: PresentationCoverage | undefined;
        for (const tile of this.working.tiles.values()) {
            if (tile.image == null || tile.discarded || tile.error || tile.gpuCopy || !current(tile)
                || this.hasPublished(tile.canvas) || lostSnapshot(tile)) continue;
            live ??= this.coverage();
            if (!live) return false;
            if (!live.required.has(tile.id)) continue;
            const fence = this.chassis.web_submission_fence();
            return fence !== undefined && this.chassis.web_submission_complete(fence)
                && this.chassis.request_publication_boundary(false, true);
        }
        return false;
    }

    finishTurn() { this.publishedInTurn = false; }

    advanceGroups(releasedText?: ReadonlySet<number>) {
        const batches = this.sealed ? [this.working.messages, this.sealed.batch.messages] : [this.working.messages];
        this.groups?.advance(batches, releasedText);
    }

    receiveSettled(messages: any[]) {
        this.pose++;
        this.receive(messages);
        // Settlement can make the last attachment eligible. Include its native
        // patches in the readiness check before recording artwork or hit geometry.
        if (this.armed && !this.hasPendingFrame && !this.disposed && this.groups?.advance([this.working.messages])) {
            this.receive(this.chassis.settle_render_feedback());
        }
        this.settledTextFeedbackRevision = this.native?.textFeedbackRevision;
    }

    // Detach native messages and hit geometry while the retained tile scenes
    // still describe that pose. New input remains live during GPU submission.
    retain(): boolean {
        if (!this.armed || this.hasPendingFrame || this.disposed) return false;
        const coverage = this.coverage();
        if (coverage === undefined || !this.chassis.retain_visible_frame()) return false;
        this.seal(coverage);
        return true;
    }

    private seal(coverage: PresentationCoverage, fence?: bigint) {
        this.sealed = {batch: this.working, retained: fence === undefined, fence, coverage,
            hidden: this.groups?.snapshot(this.working.messages), textFeedbackRevision: this.settledTextFeedbackRevision};
        this.native?.publicationCapture?.publication('sealed', this.sealed);
        this.working = revision();
    }

    // During bootstrap native work still applies directly. Once armed, admit
    // another animation sample only after this revision reaches the display.
    settled(allowImmediate = true): boolean {
        if (this.hasPendingFrame || this.disposed) return false;
        const coverage = this.coverage();
        if (coverage === undefined) return !this.armed;
        if (!this.armed) {
            if (!this.bootstrapTilesReady(coverage)) return false;
            if (this.chassis.prepare_displayed_input()) {
                this.chassis.publish_displayed_input();
                this.armed = true;
                // Startup patches can yield between a Frame and its children.
                // Only a sealed batch can restore their masks as the Frame opens.
                if (this.native?.synchronousFrameMasks) this.chassis.set_synchronous_frame_masks(true);
                if (this.native) this.native.coherentInitialText = true;
            }
            return true;
        }
        const fence = this.chassis.web_submission_fence();
        if (fence === undefined || !this.chassis.prepare_displayed_input()) return false;
        this.seal(coverage, fence);
        // A foreground turn can publish a late pose, tick, then seal its successor.
        // Give the browser a chance to paint the first pose before replacing it.
        if (allowImmediate && !this.publishedInTurn && this.publishReady()) this.publishedFence = fence;
        return this.hasPendingFrame;
    }

    publish(submitRetained?: () => boolean) {
        if (this.publishedFence !== undefined) {
            this.publishedFence = undefined;
            return true;
        }
        return this.publishReady(submitRetained);
    }

    // A failed probe leaves the sealed revision intact for normal layout and
    // repair. Never start a retained submission on this path.
    tryPublishSubmitted() {
        return this.publishedFence === undefined && this.sealed?.fence !== undefined
            && !this.sealed.retained && this.publishReady(undefined, false);
    }

    private rejectSnapshot(batch: Revision, tile: Tile) {
        batch.tiles.delete(tile.canvas);
        discard(tile);
        if (!current(tile)) return;
        // Another draw of the same assignment may already be waiting in the
        // next batch. Leave its receipt and the last good front alone.
        const next = this.working.tiles.get(tile.canvas);
        if (next && current(next) && !next.discarded && !next.error) return;
        this.published.delete(tile.canvas);
        this.native?.requeueLostSurface(tile.canvas);
    }

    private reopenForRepair(sealed: NonNullable<WebPresentation['sealed']>) {
        this.native?.publicationCapture?.publication('reopened', sealed);
        this.repairingSubmission = !sealed.retained;
        const later = this.working;
        this.sealed = undefined;
        this.working = sealed.batch;
        flushObservations(later);
        this.receive(later.messages);
        for (const [canvas, tile] of sealed.batch.tiles) {
            if (!current(tile) || later.tiles.has(canvas)) {
                discard(tile);
                sealed.batch.tiles.delete(canvas);
            }
        }
        for (const [canvas, tile] of later.tiles) this.working.tiles.set(canvas, tile);
    }

    // Test the existing empty-cell proof without the return-trip scheduling
    // hint. Neither the native prefix nor prepared input can advance on a fill.
    private reviewFill(sealed: NonNullable<WebPresentation['sealed']>, tile: Tile, complete: boolean) {
        const canvas = tile.canvas;
        if (this.hasDisplayedContent(canvas)) return 'occupied';
        if (!complete) return 'fence';
        if (!this.pageFills || !this.native || tile.gpuCopy) return 'unsupported';
        const page = this.native.requiredPageTileOwner(canvas);
        if (page == null || !canvas.dataset.tileKey) return 'owner';
        const first = tile.observedDraw;
        if (!first || first.pose !== this.pose || first.parent !== canvas.parentElement
            || first.placement !== scrollerTilePlacement(canvas)) return 'placement';
        if (this.publishedInTurn || sealed.textFeedbackRevision !== this.native.textFeedbackRevision) return 'feedback';
        for (const batch of [sealed.batch, this.working]) {
            if (batch.messages.length || batch.scrollCommands?.size || batch.scrollObservations.size > 1
                || (batch.scrollObservations.size && !batch.scrollObservations.has('offset/' + page))) return 'native';
            for (const peer of batch.tiles.keys()) {
                if (this.overlapsReplacement(canvas, peer)) return 'shared-paint';
            }
        }
        if (this.chassis.web_submission_fence() !== sealed.fence) return 'newer-fence';
        return this.chassis.review_sealed_page_tile?.(page, canvas.dataset.tileKey) ?? 'unknown';
    }

    private reviewCoverage(sealed: NonNullable<WebPresentation['sealed']>, stale: boolean) {
        const capture = this.native?.publicationCapture;
        const required = this.native?.presentationDemand?.();
        if (!capture || !required) return;
        const fence = sealed.fence === undefined ? 'absent'
            : this.chassis.web_submission_complete(sealed.fence) ? 'complete' : 'pending';
        const demand = required.map(({id, canvas}) => {
            const tile = canvas && sealed.batch.tiles.get(canvas);
            const d = canvas?.dataset;
            const lease = canvas?.isConnected && canvas.id === id && d?.surfaceGeneration && d.surfaceContentRevision
                ? {configured: d.surfaceConfiguredGeneration === d.surfaceGeneration,
                    submitted: d.surfaceSubmittedRevision === d.surfaceContentRevision,
                    displayed: this.hasPublished(canvas), newer: this.working.tiles.has(canvas)}
                : undefined;
            const state = demandState(lease, tile && {
                current: !tile.discarded && current(tile), lost: !!lostSnapshot(tile), failed: !!tile.error,
                image: tile.image === undefined ? (tile.gpuCopy ? 'copy' : 'pending') : tile.image ? 'image' : 'clear',
            });
            return {id, state, submission: tile && capture.submissionOf(tile),
                fill: tile && state === 'image' ? this.reviewFill(sealed, tile, fence === 'complete') : undefined};
        });
        return {fence, demand, scene: reviewScene(fence, demand, stale || !!this.working.messages.length)};
    }

    private publishReady(submitRetained?: () => boolean, allowRepair = true) {
        const sealed = this.sealed;
        if (!sealed) return false;
        if (sealed.fence === undefined && this.coverage()?.signature === sealed.coverage.signature) {
            if (!submitRetained?.()) return false;
            sealed.fence = this.chassis.web_submission_fence();
            this.native?.publicationCapture?.publication('retained-submit', sealed);
        }
        // Browser scrolling can change demand while the GPU is busy. Start the
        // replacement with the original native prefix and keep the display intact.
        const required = sealed.coverage.required;
        const live = sealed.fence === undefined ? undefined : this.coverage();
        const stale = live?.signature === sealed.coverage.signature
            && [...sealed.batch.tiles.values()].some(tile => required.has(tile.id) && !current(tile));
        const decision = planCoverage(sealed.coverage.signature, live?.signature, stale, allowRepair);
        if (decision !== 'check-fence') {
            this.native?.publicationCapture?.publication('coverage-changed', sealed, undefined,
                this.reviewCoverage(sealed, stale));
            if (decision === 'hold') return false;
            // A pan can invalidate coverage faster than Firefox completes GPU
            // copies. Seal the next visible set before adding more offscreen
            // work to the queue. The new fence and all tile checks still apply.
            if (this.repairingSubmission && !sealed.retained && sealed.fence !== undefined) {
                const copies = this.capture && this.scrollPhase?.() === 'mounted' &&
                    [...sealed.batch.tiles.values()].some(tile => tile.gpuCopy && current(tile));
                if (copies || (!this.capture && this.chassis.web_submission_complete(sealed.fence))) {
                    // A complete bitmap can be stranded behind another optional
                    // draw just as scrolling makes it mandatory. Coverage checks
                    // configuration and submission. The revision also covers
                    // changes of host, transform, placement and logical size.
                    const promoted = !copies && !!live && [...sealed.batch.tiles.values()].some(tile =>
                        !required.has(tile.id) && live.required.has(tile.id)
                        && tile.image != null && !tile.discarded && !tile.error && !tile.gpuCopy
                        && current(tile) && !this.working.tiles.has(tile.canvas));
                    this.chassis.request_publication_boundary(!!copies, promoted);
                }
            }
            this.reopenForRepair(sealed);
            return false;
        }
        if (sealed.fence === undefined || !this.chassis.web_submission_complete(sealed.fence)) {
            this.native?.publicationCapture?.publication('waiting-fence', sealed);
            return false;
        }
        let waiting: Tile | undefined;
        for (const tile of sealed.batch.tiles.values()) {
            const step = planSnapshot(required.has(tile.id), this.canvasSnapshots && !!lostSnapshot(tile),
                allowRepair, tile);
            if (step === 'continue') continue;
            if (step === 'error') throw tile.error;
            if (step === 'wait-copy' || step === 'wait-image') {
                this.native?.publicationCapture?.publication('waiting-snapshot', sealed, tile);
                if (step === 'wait-image') return false;
                waiting = tile;
                continue;
            }
            this.native?.publicationCapture?.publication('lost-snapshot', sealed, tile);
            if (step === 'hold') return false;
            this.rejectSnapshot(sealed.batch, tile);
            if (step === 'repair') {
                this.reopenForRepair(sealed);
                return false;
            }
        }
        if (waiting) {
            sealed.waitingCopy = waiting;
            return false;
        }
        flushObservations(sealed.batch);
        this.apply(sealed.batch.messages);
        if (sealed.hidden) this.groups?.publish(sealed.hidden);
        // An admitted island cell can acquire a new physical lease solely
        // because another scroller was inserted. Keep its displayed bitmap in
        // the same host. The incoming lease still owes its own GPU submission.
        for (const front of this.retired) {
            const source = this.retiredDestination(front);
            // A funded return bitmap has no private target until drawing is due.
            if (source === 'bitmap-only') continue;
            if (source) {
                front.content = undefined;
                this.bindFront(source, front);
            } else {
                this.forgetCell(front);
                removeFront(front);
            }
            this.retired.delete(front);
        }
        // Structural native work can retire an island and release its canvas.
        for (const tile of sealed.batch.tiles.values()) {
            if (!current(tile)) {
                discard(tile);
            } else if (tile.image !== undefined) {
                this.display(tile, tile.image);
            } else if (this.working.tiles.has(tile.canvas)) {
                discard(tile);
            } else {
                // A scroll can promote this pending optional snapshot. Its
                // pixels then become a requirement of the next revision.
                this.working.tiles.set(tile.canvas, tile);
            }
        }
        // Matching native measurements, geometry and pixels now belong to this
        // displayed pose. Font changes, new size requests or retired leaves are
        // checked again after applying the ordered native patches above.
        this.native?.publishInitialText(sealed.textFeedbackRevision);
        this.chassis.publish_displayed_input();
        this.native?.publicationCapture?.publication('published', sealed);
        this.sealed = undefined;
        this.repairingSubmission = false;
        this.pageMoved = false;
        this.publishedInTurn = true;
        return true;
    }

    dispose() {
        this.disposed = true;
        this.capture?.dispose();
        if (this.native) this.native.coherentInitialText = false;
        this.publishedFence = undefined;
        this.groups?.dispose();
        this.root.removeEventListener('pax-tile-submission', this.submitted);
        if (this.canvasSnapshots) this.root.removeEventListener('contextlost', this.snapshotLost, true);
        for (const [source, front] of this.fronts) {
            source.removeEventListener('pax-tile-retirement', this.retire);
            removeFront(front);
        }
        for (const front of this.retired) removeFront(front);
        this.fronts.clear();
        this.retired.clear();
        this.cells.clear();
        this.selectedCells.clear();
        this.root.removeAttribute('data-pax-private-tiles');
        for (const batch of [this.working, this.sealed?.batch]) {
            if (batch) for (const tile of batch.tiles.values()) discard(tile);
        }
        this.sealed = undefined;
        this.working = revision();
    }
}
