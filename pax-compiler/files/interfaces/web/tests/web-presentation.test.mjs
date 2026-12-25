import assert from 'node:assert/strict';
import test from 'node:test';
import vm from 'node:vm';
import {buildSync} from 'esbuild';
import {surfaceRequire} from './surface-test-loader.mjs';

const {SurfaceCapture} = surfaceRequire('./surface-capture');
const source = buildSync({stdin: {
    resolveDir: new URL('../src/', import.meta.url).pathname,
    contents: `export {WebPresentation} from './classes/web-presentation';
        export {sharedWorkBudget} from './utils/shared-work-budget';`,
}, bundle: true, format: 'cjs', write: false}).outputFiles[0].text;

class TestGPUCanvasContext {}

function harness(onApply = () => {}, groups, arm = true, text, snapshotDocument, retireBitmapSources = false,
    reuseSources = false, batchRepaints = false) {
    const log = [];
    const warnings = [];
    const listeners = new Map();
    const root = {
        ownerDocument: snapshotDocument,
        setAttribute(key, value) { if (key === 'data-pax-private-tiles') this.presentation = value; },
        removeAttribute() {},
        addEventListener: (name, fn, capture) => {
            if (name === 'contextlost') assert.equal(capture, true);
            listeners.set(name, fn);
        },
        removeEventListener: name => listeners.delete(name),
    };
    class Canvas {
        id = 'tile';
        isConnected = true;
        dataset = {surfaceGeneration: '1', surfaceContentRevision: '1'};
        style = {removeProperty() {}};
        ownerDocument = {createElement: () => new Canvas()};
        after(front) {
            this.front = front;
            front.parentElement = this.parentElement;
            this.parentElement?.children.push(front);
        }
        replaceWith(next) {
            this.replacement = next;
            next.parentElement = this.parentElement;
            this.isConnected = false;
        }
        submitGpu(name) {
            const image = {element: new Canvas(), close() { log.push('release ' + name); }};
            listeners.get('pax-tile-submission')({target: this, detail: {snapshot: Promise.resolve(image)}});
            return image.element;
        }
        remove() {
            this.isConnected = false;
            if (this.parentElement) this.parentElement.children = this.parentElement.children.filter(c => c !== this);
        }
        releases = [];
        addEventListener(name, handler) {
            if (name === 'pax-surface-released') this.releases.push(handler);
            else this.retirement = handler;
        }
        release(owners = '0') {
            this.dataset.paxSurfaceOwners = owners;
            for (const handler of this.releases.splice(0)) handler({target: this});
        }
        removeEventListener() { this.retirement = undefined; }
        retire() { this.retirement({target:this}); this.retirement = undefined; }
        closest() { return root; }
        getContext() { return {transferFromImageBitmap: image => log.push('draw ' + image.name)}; }
        submit(name, pending) {
            const image = {name, width: 80, height: 40, close() { log.push('close ' + name); }};
            const snapshot = pending ? pending.then(() => image) : {
                then(resolve) { resolve(image); return Promise.resolve(); },
            };
            listeners.get('pax-tile-submission')({target: this, detail: {snapshot}});
        }
        submitClear() {
            listeners.get('pax-tile-submission')({target: this, paxTransparentClear: true,
                detail: {get snapshot() { throw new Error('transparent pixels were copied'); }}});
        }
    }
    const module = {exports: {}};
    const frames = [];
    vm.runInNewContext(source,
        {module, exports: module.exports, URLSearchParams, GPUCanvasContext: TestGPUCanvasContext,
            performance: snapshotDocument?.clock ?? performance, document: {hidden: false},
            requestAnimationFrame: job => frames.push(job),
            HTMLCanvasElement: Canvas, createImageBitmap: source => source.snapshot,
            console: {warn: error => warnings.push(String(error))}});
    const state = {coverage: 'A', required: new Set(['tile']), complete: 0n, fence: 1n, resident: true};
    const chassis = {
        prefer_canvas_snapshots: () => !!snapshotDocument,
        supports_early_first_publication: () => !!text?.requiredPageTileOwner,
        reuse_canvas_sources: () => reuseSources,
        batch_canvas_repaints: () => batchRepaints,
        ...(retireBitmapSources ? {retire_bitmap_sources: () => true} : {}),
        set_displayed_scroll_reader() {}, prepare_displayed_input: () => true,
        retain_visible_frame: () => state.resident,
        publish_displayed_input: () => log.push('input'),
        web_submission_fence: () => state.fence,
        web_submission_complete: serial => serial <= state.complete,
    };
    const applied = [];
    const owner = new module.exports.WebPresentation(root, chassis,
        messages => messages.forEach(msg => { applied.push(msg); log.push(Object.keys(msg)[0]); onApply(msg); }),
        () => state.coverage === undefined ? undefined : {signature: state.coverage, required: state.required}, () => [], groups, text,
        () => state.scrollPhase);
    if (arm) owner.settled();
    log.length = 0;
    const canvas = new Canvas();
    canvas.dataset.paxBitmapFront = root.presentation;
    const submit = (detail, paxTransparentClear = false, paxReadDeadline, target = canvas) =>
        listeners.get('pax-tile-submission')({target, detail, paxTransparentClear, paxReadDeadline});
    return {canvas, submit, owner, chassis, state, log, applied, warnings,
        frames, budget: module.exports.sharedWorkBudget,
        lose: target => listeners.get('contextlost')?.({target})};
}

test('only synchronous hosts can suppress hidden masks after bootstrap becomes atomic', () => {
    for (const enabled of [false, true]) {
        const {owner, chassis, log} = harness(undefined, undefined, false, {synchronousFrameMasks: enabled});
        chassis.set_synchronous_frame_masks = value => log.push('masks ' + value);
        chassis.prepare_displayed_input = () => false;
        owner.settled();
        assert.deepEqual(log, []);
        chassis.prepare_displayed_input = () => true;
        owner.settled();
        assert.deepEqual(log, enabled ? ['input', 'masks true'] : ['input']);
    }
});

test('publication capture separates snapshot, fence and coverage waits across a repair', async () => {
    const capture = new SurfaceCapture(0, {}, undefined, true);
    const {canvas, owner, state, log} = harness(undefined, undefined, true, {
        publicationCapture: capture, publishInitialText() {},
    });
    owner.observeTile = (event, tile) => capture.tile(event, tile);
    state.fence = 2n ** 60n + 1n;
    let deliver;
    canvas.submit('gallery', new Promise(resolve => { deliver = resolve; }));
    assert.ok(owner.settled());
    state.complete = state.fence;
    assert.equal(owner.publish(), false);
    deliver();
    await Promise.resolve();
    await Promise.resolve();
    state.coverage = 'B';
    assert.equal(owner.tryPublishSubmitted(), false);
    assert.equal(owner.publish(), false);
    assert.deepEqual(log, []);
    assert.ok(owner.settled());
    assert.deepEqual(log, ['draw gallery', 'input']);

    // The two seals share a fence and a submission. The failed probe left
    // the batch intact until an ordinary turn could repair its coverage.
    const {events} = JSON.parse(JSON.stringify(capture.snapshot()));
    assert.deepEqual(events.map(e => e.phase ?? e.event), [
        'tile-submitted', 'tile-snapshot-requested', 'sealed', 'waiting-fence', 'waiting-snapshot',
        'tile-snapshot-ready',
        'coverage-changed', 'coverage-changed', 'reopened', 'sealed', 'tile-published', 'published',
    ]);
    assert.deepEqual(events.filter(e => e.event === 'publication').map(e => e.batch), [1,1,1,1,1,1,2,2]);
    assert.deepEqual(events.filter(e => e.id).map(e => e.submission), [1,1,1,1,1]);
    assert.equal(events[1].method, 'bitmap');
    for (const e of events.filter(e => e.phase === 'sealed')) {
        assert.equal(e.fence, state.fence.toString());
        assert.deepEqual(e.required, ['tile']);
        assert.deepEqual(e.submissions, [{id: 'tile', submission: 1}]);
    }
});

test('capture identifies synchronous canvas snapshots and transparent clears before delivery', async () => {
    const capture = new SurfaceCapture(0, {}, undefined, true);
    const doc = {createElement: () => ({getContext: () => ({drawImage() {}})})};
    const {canvas, owner, submit} = harness(undefined, undefined, true, {publicationCapture: capture}, doc);
    owner.observeTile = (event, tile) => capture.tile(event, tile);
    submit({width: 80, height: 40});
    canvas.submitClear();
    const events = Array.from(capture.snapshot().events);
    assert.deepEqual(events.filter(e => e.event === 'tile-snapshot-requested')
        .map(e => [e.submission, e.method]), [[1, 'canvas-2d'], [2, 'clear']]);
    assert.ok(!events.some(e => e.event === 'tile-snapshot-ready'));
    await Promise.resolve();
    assert.deepEqual(Array.from(capture.snapshot().events).filter(e => e.event === 'tile-snapshot-ready')
        .map(e => e.submission), [2]);
});

test('a capture starting after retention sees submitted tiles without inventing a seal', () => {
    const native = {publishInitialText() {}};
    const {canvas, owner, state} = harness(undefined, undefined, true, native);
    assert.equal(owner.retain(), true);
    const capture = new SurfaceCapture(0, {}, undefined, true);
    native.publicationCapture = capture;
    owner.observeTile = (event, tile) => capture.tile(event, tile);
    state.complete = state.fence;
    assert.equal(owner.publish(() => { canvas.submit('retained'); return true; }), true);
    const {events} = JSON.parse(JSON.stringify(capture.snapshot()));
    const decisions = events.filter(e => e.event === 'publication');
    assert.deepEqual(decisions.map(e => e.phase), ['retained-submit', 'published']);
    assert.ok(decisions.every(e => !('batch' in e)));
    assert.deepEqual(decisions[0].submissions, [{id: 'tile', submission: 1}]);
});

test('a ready ordinary frame publishes at seal and gives the foreground its fence exactly once', () => {
    const {canvas, owner, state, log} = harness();
    state.complete = state.fence;
    owner.receive([{TextUpdate: {id: 7}}]);
    canvas.submit('hero');
    assert.ok(owner.settled());
    assert.deepEqual(log, ['TextUpdate', 'draw hero', 'input']);
    assert.equal(owner.pendingFence, state.fence);
    owner.finishTurn();

    owner.receive([{ButtonUpdate: {id: 8}}]);
    assert.equal(owner.settled(), false);
    assert.equal(owner.retain(), false);
    assert.ok(owner.publish());
    assert.equal(owner.hasPendingFrame, false);
    assert.equal(owner.pendingFence, undefined);
    assert.equal(owner.publish(), false);
    assert.deepEqual(log, ['TextUpdate', 'draw hero', 'input']);
    assert.ok(owner.settled());
    assert.deepEqual(log.slice(3), ['ButtonUpdate', 'input']);
});

test('a transparent clear counts as published only for its completed assignment', async () => {
    const {canvas, owner, state} = harness();
    canvas.submitClear();
    await Promise.resolve();
    owner.settled();
    assert.equal(owner.hasPublished(canvas), false);
    state.complete = state.fence;
    assert.ok(owner.publish());
    assert.equal(owner.hasPublished(canvas), true);
    canvas.dataset.surfaceContentRevision = '2';
    assert.equal(owner.hasPublished(canvas), false);
    canvas.dataset.surfaceContentRevision = '1';
    canvas.dataset.surfaceGeneration = '2';
    assert.equal(owner.hasPublished(canvas), false);
});

test('a detached canvas captures the submitted pixels and waits for the matching input and fence', async () => {
    const targets = [];
    const doc = {createElement() {
        const t = {style: {}, dataset: {}, getContext(kind) {
            assert.equal(kind, '2d');
            return {drawImage: (source, x, y) => {
                t.pixels = [source.ink, x, y, t.width, t.height];
            }};
        }, remove() { t.removed = true; }};
        targets.push(t);
        return t;
    }};
    const {canvas, owner, state, log, submit} = harness(undefined, undefined, true, undefined, doc);
    assert.equal(owner.supportsGpuTileCopies, false);
    const source = {width: 83, height: 48, ink: 'discarded'};
    submit(source);
    source.ink = 'visible';
    submit(source);
    source.ink = 'later';
    owner.receive([{TextUpdate: {id: 7}}]);
    await Promise.resolve();
    assert.equal(targets.length, 2);
    assert.deepEqual([targets[0].width, targets[0].height], [1, 1]);
    assert.deepEqual(targets[1].pixels, ['visible', 0, 0, 83, 48]);
    assert.ok(owner.settled());
    assert.equal(owner.publish(), false);
    assert.equal(canvas.front, undefined);
    assert.deepEqual(log, []);
    state.complete = state.fence;
    assert.ok(owner.publish());
    assert.equal(canvas.front, targets[1]);
    assert.deepEqual(log, ['TextUpdate', 'input']);
    owner.dispose();
    assert.equal(targets[1].removed, true);
    assert.deepEqual([targets[1].width, targets[1].height], [1, 1]);
});

function pendingCanvas(search = '?pax_defer_tile_snapshots=1', capture, recycle = true, batch = false, pageOwner) {
    const reads = [], work = [];
    let fail = false;
    let now = 0;
    const doc = {clock: {now: () => now}, defaultView: {location: {search}, navigator: {userAgent: ''}}, createElement() {
        const target = {dataset: {}, style: {}, remove() {}, replaceWith(next) { this.replacement = next; }, getContext: () => fail ? null : {
            drawImage(src) { now += 2; reads.push([src.ink, target.width, target.height]); },
        }};
        return target;
    }};
    const native = {
        ...(!batch && {requiredPageTileOwner() {}}), publishInitialText() {}, publicationCapture: capture,
    };
    const h = harness(undefined, undefined, true, native, doc, false, recycle, batch);
    if (pageOwner) native.requiredPageTileOwner = pageOwner;
    if (capture) h.owner.observeTile = (event, tile) => capture.tile(event, tile);
    const queue = {onSubmittedWorkDone() {
        return new Promise((resolve, reject) => work.push({resolve, reject}));
    }};
    const context = Object.assign(new TestGPUCanvasContext(), {
        getConfiguration: () => ({device: {queue}}), unconfigure() { reads.push('release'); },
    });
    const source = {width: 80, height: 40, ink: 'first', getContext: () => context};
    return {...h, source, context, work, reads, advance: ms => { now += ms; }, failCopy: () => { fail = true; }};
}

test('an iPhone deferred copy belongs to its exact buffer until completion or the next write', async () => {
    for (const first of ['queue', 'resize', 'release']) {
        const {owner, canvas, state, submit, work, reads, source, log} = pendingCanvas();
        assert.equal(canvas.dataset.paxBitmapFront, 'defer');
        const deadline = new AbortController();
        submit(source, false, deadline.signal);
        owner.receive([{TextUpdate: {id: 7}}]);
        assert.ok(owner.settled());
        assert.equal(owner.publish(), false);
        assert.deepEqual(reads, []);
        if (first === 'queue') {
            work[0].resolve();
            await Promise.resolve();
        } else {
            deadline.abort();
        }
        assert.deepEqual(reads, [['first', 80, 40]]);
        source.ink = 'next';
        source.width = 120;
        if (first === 'release') {
            canvas.release();
            assert.equal(canvas.paxReusableSource, source);
        }
        deadline.abort();
        if (first !== 'queue') work[0].reject(new Error('old queue'));
        await new Promise(resolve => setImmediate(resolve));
        assert.equal(reads.length, first === 'release' ? 2 : 1);
        assert.equal(owner.publish(), false);
        assert.deepEqual(log, []);
        state.complete = state.fence;
        assert.ok(owner.publish());
        assert.equal(canvas.front.width, 80);
        assert.deepEqual(log, ['TextUpdate', 'input']);
        owner.dispose();
    }
});

test('queue and forced copies each spend the shared allowance exactly once', async () => {
    for (const force of [false, true]) {
        const capture = new SurfaceCapture(0, {}, undefined, true);
        const {budget, frames, owner, submit, source, work, reads} = pendingCanvas(undefined, capture);
        const deadline = new AbortController();
        submit(source, false, deadline.signal);
        const before = budget.remaining;
        if (force) budget.scrolling.run(1, () => deadline.abort());
        work[0].resolve();
        await new Promise(resolve => setImmediate(resolve));
        assert.equal(reads.length, 1);
        assert.equal(budget.remaining, before - 2);
        const timings = Array.from(capture.snapshot().events).filter(e => e.event === 'tile-snapshot-read');
        assert.deepEqual(timings.map(e => [e.submission, e.trigger, e.method, e.elapsedMs]),
            [[1, force ? 'reuse' : 'queue', 'canvas-2d', 2]]);
        assert.equal(frames.length, 1);
        frames[0]();
        assert.equal(budget.remaining, before);
        owner.dispose();
    }
});

test('Mac and iPad Safari use immediate copies unless the experiment is enabled', () => {
    for (const recycle of [true, false]) for (const search of ['', '?pax_defer_tile_snapshots=0']) {
        const {canvas, owner} = pendingCanvas(search, undefined, recycle, true);
        assert.equal(canvas.dataset.paxBitmapFront, recycle ? 'recycle' : '');
        owner.dispose();
    }
});

test('stationary iPad repaints charge their reads to the render service', async () => {
    for (const force of [false, true]) {
        const capture = new SurfaceCapture(0, {}, undefined, true);
        const {budget, frames, owner, canvas, state, submit, source, work, reads, log, advance} =
            pendingCanvas(undefined, capture, true, true);
        assert.equal(canvas.dataset.paxBitmapFront, 'defer');
        const paint = () => submit(source, false, new AbortController().signal);
        owner.renderBatch(() => {
            paint();
            assert.deepEqual(reads, [['first', 80, 40]]);
        });
        await Promise.resolve();
        assert.ok(owner.settled());
        state.complete = state.fence++;
        assert.ok(owner.publish());
        owner.finishTurn();
        log.length = 0;
        const deadline = new AbortController();
        advance(600);
        const before = budget.remaining;
        budget.run(3, () => owner.renderBatch(() => {
            source.ink = 'second';
            submit(source, false, deadline.signal);
            assert.equal(reads.length, 1);
            if (force) {
                deadline.abort();
                source.ink = 'third';
                assert.equal(reads.length, 2);
            }
        }));
        assert.deepEqual(reads, [['first', 80, 40], ['second', 80, 40]]);
        assert.equal(budget.remaining, before - 2);
        assert.equal(frames.length, 1);
        assert.equal(work.length, 0);
        deadline.abort();
        owner.receive([{TextUpdate: {id: 7}}]);
        assert.ok(owner.settled());
        await new Promise(resolve => setImmediate(resolve));
        const timings = Array.from(capture.snapshot().events).filter(e => e.event === 'tile-snapshot-read');
        assert.deepEqual(timings.map(e => e.trigger), [force ? 'reuse' : 'batch']);
        assert.equal(owner.publish(), false);
        assert.deepEqual(log, []);
        state.complete = state.fence;
        assert.ok(owner.publish());
        assert.deepEqual(log, ['TextUpdate', 'input']);
        canvas.release();
        assert.equal(canvas.paxReusableSource, source);
        owner.dispose();
    }
});

test('stationary Mac repaints wait for the queue or forced reuse and pause again on motion', async () => {
    for (const force of [false, true]) {
        const {owner, state, source, submit, canvas, work, reads, advance, budget} =
            pendingCanvas(undefined, undefined, false, true);
        assert.equal(canvas.dataset.paxBitmapFront, 'batch');
        const paint = deadline => owner.renderBatch(() => submit(source, false, deadline.signal));
        paint(new AbortController());
        await Promise.resolve();
        assert.equal(work.length, 0);
        assert.ok(owner.settled());
        state.complete = state.fence++;
        assert.ok(owner.publish());
        owner.finishTurn();
        advance(600);
        owner.observeScrollMotion();
        advance(300);
        paint(new AbortController());
        assert.equal(work.length, 0);
        assert.equal(reads.length, 2);
        advance(300);
        const deadline = new AbortController();
        const before = budget.remaining;
        paint(deadline);
        assert.equal(work.length, 1);
        assert.equal(reads.length, 2);
        if (force) budget.run(3, () => deadline.abort());
        work[0].resolve();
        await new Promise(resolve => setImmediate(resolve));
        assert.equal(reads.length, 3);
        assert.equal(budget.remaining, before - 2);
        canvas.release();
        assert.equal(canvas.paxReusableSource, undefined);
        owner.dispose();
    }
});

test('a required page repaint stays synchronous after scrolling settles', async () => {
    for (const recycle of [true, false]) {
        const {owner, state, source, submit, reads, work, advance} =
            pendingCanvas(undefined, undefined, recycle, true, () => 0);
        const paint = () => owner.renderBatch(() => {
            submit(source, false, new AbortController().signal);
            assert.equal(reads.length, 1);
        });
        paint();
        await Promise.resolve();
        assert.ok(owner.settled());
        state.complete = state.fence;
        assert.ok(owner.publish());
        owner.finishTurn();
        advance(700);
        reads.length = 0;
        paint();
        assert.equal(work.length, 0);
        owner.dispose();
    }
});

test('an iPad first draw during fast travel waits for the copy and fence in either order', async () => {
    for (const fenceFirst of [true, false]) {
        const {owner, source, submit, reads, advance, state, log, work} =
            pendingCanvas(undefined, undefined, true, true);
        const deadline = new AbortController();
        for (let i = 0; i < 10; i++) {
            owner.observePageScroll(1, i * 80, (i + 1) * 80, 800);
            assert.equal(owner.batchIncoming, false, 'slow movement does not build up a burst');
            advance(20);
        }
        owner.observePageScroll(1, 800, 1040, 800);
        advance(16);
        owner.observePageScroll(1, 1040, 1280, 800);
        assert.equal(owner.batchIncoming, true);
        owner.renderBatch(() => submit(source, false, deadline.signal), owner.batchIncoming);
        assert.deepEqual(reads, []);
        owner.receive([{TextUpdate: {id: 7}}]);
        assert.ok(owner.settled());
        if (fenceFirst) state.complete = state.fence;
        else work[0].resolve();
        await new Promise(resolve => setImmediate(resolve));
        assert.equal(owner.publish(), false);
        assert.deepEqual(log, []);
        if (fenceFirst) work[0].resolve();
        else state.complete = state.fence;
        await new Promise(resolve => setImmediate(resolve));
        assert.deepEqual(reads, [['first', 80, 40]]);
        assert.ok(owner.publish());
        owner.finishTurn();
        assert.deepEqual(log, ['TextUpdate', 'input']);

        advance(160);
        assert.equal(owner.batchIncoming, false);
        owner.renderBatch(() => {
            submit(source, false, new AbortController().signal);
            assert.equal(reads.length, 2, 'ordinary reads resume as the burst expires');
        });
        owner.dispose();
    }
});

test('incoming iPad tiles keep separate deadlines and charge each read once', async () => {
    const {owner, canvas, source, submit, reads, work, budget} = pendingCanvas(undefined, undefined, true, true);
    owner.observePageScroll(1, 0, 800, 800);
    const paint = (id, deadline) => {
        const tile = new canvas.constructor();
        tile.id = id;
        submit({...source, ink: id}, false, deadline.signal, tile);
    };
    const left = new AbortController(), right = new AbortController();
    budget.run(4, () => owner.renderBatch(() => {
        paint('left', left);
        paint('right', right);
        assert.deepEqual(reads, []);
        right.abort();
        assert.deepEqual(reads.map(r => r[0]), ['right']);
    }, owner.batchIncoming));
    assert.equal(budget.remaining, 2);
    for (const item of work) item.resolve();
    await new Promise(resolve => setImmediate(resolve));
    left.abort();
    assert.deepEqual(reads.map(r => r[0]), ['right', 'left']);
    assert.equal(budget.remaining, 0);
    owner.dispose();
});

test('a failed GPU wait cannot publish an incoming tile, native updates or input', async () => {
    const {owner, source, submit, work, state, log, reads} = pendingCanvas(undefined, undefined, true, true);
    const deadline = new AbortController();
    owner.observePageScroll(1, 0, 800, 800);
    owner.renderBatch(() => submit(source, false, deadline.signal), owner.batchIncoming);
    owner.receive([{TextUpdate: {id: 7}}]);
    assert.ok(owner.settled());
    state.complete = state.fence;
    work[0].reject(new Error('queue rejected'));
    await new Promise(resolve => setImmediate(resolve));
    deadline.abort();
    assert.throws(() => owner.publish(), /Could not present Pax tile tile .*queue rejected/);
    assert.deepEqual(reads, []);
    assert.deepEqual(log, []);
    owner.dispose();
});

test('a fast burst stays local to one page and viewport and requires the opted-in iPad path', () => {
    for (const [search, recycle, batch] of [['', true, true], [undefined, false, true], [undefined, true, false]]) {
        const {owner} = pendingCanvas(search, undefined, recycle, batch);
        owner.observePageScroll(1, 0, 1000, 800);
        assert.equal(owner.batchIncoming, false);
        owner.dispose();
    }
    const {owner} = pendingCanvas(undefined, undefined, true, true);
    for (const height of [undefined, 0, -1, NaN, Infinity]) {
        owner.observePageScroll(1, 0, 1000, height);
        assert.equal(owner.batchIncoming, false);
    }
    owner.observePageScroll(1, 0, 800, 800);
    assert.equal(owner.batchIncoming, true);
    owner.observePageScroll(2, 0, 10, 800);
    assert.equal(owner.batchIncoming, false);
    owner.observePageScroll(2, 810, 10, 800);
    assert.equal(owner.batchIncoming, true, 'a reversal can expose another first draw');
    owner.observePageScroll(2, 10, 20, 600);
    assert.equal(owner.batchIncoming, false);
    owner.dispose();
});

test('page motion suspends repaints until both the scene and the gesture have settled', async () => {
    const {owner, state, source, submit, reads, advance} = pendingCanvas(undefined, undefined, true, true);
    const paint = () => submit(source, false, new AbortController().signal);
    paint();
    await Promise.resolve();
    assert.ok(owner.settled());
    state.complete = state.fence++;
    assert.ok(owner.publish());
    owner.finishTurn();

    owner.observePageScroll(1, 0, 120);
    advance(600);
    owner.renderBatch(() => {
        paint();
        assert.equal(reads.length, 2);
    });
    await Promise.resolve();
    assert.ok(owner.settled());
    assert.equal(owner.publish(), false);
    owner.finishTurn();
    state.complete = state.fence;
    assert.ok(owner.publish());
    owner.finishTurn();

    owner.renderBatch(() => {
        paint();
        assert.equal(reads.length, 2);
    });
    assert.equal(reads.length, 3);
    owner.dispose();
});

test('a new assignment, disabled batching and older renderers still copy immediately', async () => {
    for (const kind of ['generation', 'content', 'control', 'old', 'outside']) {
        const {owner, state, canvas, submit, source, work, reads, advance} =
            pendingCanvas(kind === 'control' ? '' : undefined, undefined, true, true);
        owner.renderBatch(() => {});
        advance(600);
        submit(source);
        await Promise.resolve();
        assert.ok(owner.settled());
        state.complete = state.fence++;
        assert.ok(owner.publish());
        owner.finishTurn();
        if (kind === 'generation') canvas.dataset.surfaceGeneration = '2';
        if (kind === 'content') canvas.dataset.surfaceContentRevision = '2';
        const paint = () => {
            submit(source, false, kind === 'old' || kind === 'control' ? undefined : new AbortController().signal);
            assert.equal(reads.length, 2);
        };
        if (kind === 'control') assert.equal(canvas.dataset.paxBitmapFront, 'recycle');
        if (kind === 'outside') paint();
        else owner.renderBatch(paint);
        assert.equal(work.length, 0);
        owner.dispose();
    }
});

test('a failed render flushes pending reads and a late fallback cannot recycle the source', async () => {
    const {owner, state, canvas, submit, source, reads, work, failCopy, advance} =
        pendingCanvas(undefined, undefined, true, true);
    owner.renderBatch(() => {});
    advance(600);
    submit(source);
    await Promise.resolve();
    assert.ok(owner.settled());
    state.complete = state.fence++;
    assert.ok(owner.publish());
    owner.finishTurn();
    const deadline = new AbortController();
    let finish, closes = 0;
    source.snapshot = new Promise(resolve => { finish = resolve; });
    failCopy();
    assert.throws(() => owner.renderBatch(() => {
        submit(source, false, deadline.signal);
        throw Error('interrupted');
    }), /interrupted/);
    deadline.abort();
    canvas.release();
    assert.equal(canvas.paxReusableSource, undefined);
    assert.deepEqual(reads, [['first', 80, 40]]);
    owner.dispose();
    finish({close() { closes++; }});
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(closes, 1);
    assert.equal(work.length, 0);
});

test('an obsolete deferred read leaves its replacement and native prefix together', async () => {
    for (const change of ['retire', 'generation', 'content']) for (const force of [true, false]) {
        const {owner, canvas, submit, source, work, reads, state, log, frames} = pendingCanvas();
        const deadline = new AbortController();
        submit(source, false, deadline.signal);
        owner.receive([{TextUpdate: {id: 7}}]);
        assert.ok(owner.settled());

        if (change === 'retire') {
            canvas.id = '';
            delete canvas.dataset.surfaceContentRevision;
        } else if (change === 'generation') canvas.dataset.surfaceGeneration = '2';
        else canvas.dataset.surfaceContentRevision = '2';
        if (force) deadline.abort();
        work[0].resolve();
        await new Promise(resolve => setImmediate(resolve));
        deadline.abort();
        assert.deepEqual(reads, []);
        assert.deepEqual(frames, []);
        if (change === 'retire') {
            canvas.release();
            assert.deepEqual(reads, ['release']);
            assert.equal(canvas.paxReusableSource, source);
            canvas.id = 'tile';
            canvas.dataset.surfaceGeneration = '2';
            canvas.dataset.surfaceContentRevision = '2';
        }
        state.complete = state.fence++;
        assert.equal(owner.publish(), false);
        assert.equal(canvas.front, undefined);
        assert.deepEqual(log, []);

        source.ink = 'next';
        submit(source);
        await Promise.resolve();
        assert.ok(owner.settled());
        assert.equal(owner.publish(), false);
        assert.deepEqual(log, []);
        state.complete = state.fence;
        assert.ok(owner.publish());
        assert.deepEqual(reads.at(-1), ['next', 80, 40]);
        assert.equal(canvas.front.width, 80);
        assert.deepEqual(log, ['TextUpdate', 'input']);
        owner.dispose();
    }
});

test('a temporarily detached canvas can still owe its current image', async () => {
    const {owner, canvas, submit, source, work, reads, state} = pendingCanvas();
    const deadline = new AbortController();
    submit(source, false, deadline.signal);
    assert.ok(owner.settled());
    canvas.isConnected = false;
    deadline.abort();
    work[0].resolve();
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(reads, [['first', 80, 40]]);
    canvas.isConnected = true;
    state.complete = state.fence;
    assert.ok(owner.publish());
    assert.equal(canvas.front.width, 80);
    owner.dispose();
});


test('a discarded deferred copy never reads a later assignment or a transparent clear', async () => {
    for (const finish of ['clear', 'dispose']) {
        const {owner, canvas, submit, source, work, reads, frames} = pendingCanvas();
        const deadline = new AbortController();
        submit(source, false, deadline.signal);
        if (finish === 'clear') submit(source, true);
        else owner.dispose();
        if (finish === 'clear') deadline.abort();
        work[0].resolve();
        await new Promise(resolve => setImmediate(resolve));
        deadline.abort();
        assert.deepEqual(frames, []);
        assert.deepEqual(reads, []);
        assert.equal(canvas.front, undefined);
        if (finish === 'clear') owner.dispose();
    }
});

test('deferred fallback requests a bitmap before reuse and never recycles that source', async () => {
    const {canvas, owner, submit, source, reads, work, failCopy} = pendingCanvas();
    const deadline = new AbortController();
    Object.defineProperty(source, 'snapshot', {get() { reads.push(source.ink); return Promise.resolve(null); }});
    submit(source, false, deadline.signal);
    failCopy();
    deadline.abort();
    source.ink = 'other';
    canvas.release();
    work[0].resolve();
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(reads, ['first']);
    assert.equal(canvas.paxReusableSource, undefined);
    owner.dispose();
});

test('default iPhone, older renderer, or missing queue support preserves the synchronous copy', () => {
    for (const mode of ['default', 'no signal', 'no configuration', 'unavailable']) {
        const {canvas, owner, context, source, submit, reads, work} = pendingCanvas(mode === 'default' ? '' : undefined);
        if (mode === 'default') assert.equal(canvas.dataset.paxBitmapFront, 'recycle');
        if (mode === 'no configuration') delete context.getConfiguration;
        if (mode === 'unavailable') context.getConfiguration = () => { throw Error('unsupported'); };
        submit(source, false, mode === 'default' || mode === 'no signal' ? undefined : new AbortController().signal);
        assert.deepEqual(reads, [['first', 80, 40]]);
        assert.equal(work.length, 0);
        owner.dispose();
    }
});

test('a lost 2D copy keeps the old front until the current lease recovers', async () => {
    for (const required of [true, false]) {
        const {canvas, owner, state, log, submit, repairs, paint, invalidateCopy} = webkitFront();
        const prior = await paint();
        log.length = 0;
        if (!required) state.required.clear();
        canvas.dataset.surfaceContentRevision = '2';
        owner.receive([{TextUpdate: {id: 2}}]);
        submit({width: 80, height: 40});
        await Promise.resolve();
        assert.ok(owner.settled());
        assert.equal(owner.publish(), false);
        invalidateCopy(required);
        state.complete = state.fence++;
        // A probe cannot repair coverage or change the native prefix.
        assert.equal(owner.tryPublishSubmitted(), false);
        assert.deepEqual(repairs, []);
        assert.equal(owner.publish(), !required);
        assert.equal(owner.hasPendingFrame, false);
        assert.deepEqual(repairs, [canvas]);
        assert.deepEqual(log, required ? [] : ['TextUpdate', 'input']);
        assert.ok(owner.displayedTileReferences().has(prior));
        assert.equal(owner.hasPublished(canvas), false);
        assert.deepEqual([prior.width, prior.height], [80, 40]);
        owner.finishTurn();
        state.required.add(canvas.id);
        canvas.dataset.surfaceGeneration = '2';
        owner.receive([{ImageUpdate: {id: 3}}]);
        const restored = await paint();
        assert.notEqual(restored, prior);
        assert.ok(owner.hasPublished(canvas));
        assert.deepEqual(log, required ? ['TextUpdate', 'ImageUpdate', 'input']
            : ['TextUpdate', 'input', 'ImageUpdate', 'input']);
        assert.deepEqual(repairs, [canvas]);
        owner.dispose();
    }
});

test('a lost startup copy requests a redraw before the first input publication', async () => {
    const {canvas, owner, state, log, submit, repairs, invalidateCopy} = webkitFront(false);
    submit({width: 80, height: 40});
    invalidateCopy(false);
    await Promise.resolve();
    assert.deepEqual(repairs, [canvas]);
    assert.deepEqual(log, []);
    assert.equal(owner.displayedTileReferences().size, 0);
    state.coverage = undefined;
    assert.equal(owner.bootstrapTilesReady(), false);
    canvas.dataset.surfaceGeneration = '2';
    state.coverage = 'B';
    submit({width: 80, height: 40});
    assert.equal(owner.bootstrapTilesReady(), false);
    await Promise.resolve();
    assert.ok(owner.settled());
    assert.ok(owner.hasPublished(canvas));
    assert.deepEqual(log, ['input']);
    owner.dispose();
});

test('a newer copy of the same assignment survives a lost sealed copy', async () => {
    const {canvas, owner, state, submit, repairs, paint, invalidateCopy} = webkitFront();
    const prior = await paint();
    submit({width: 80, height: 40});
    await Promise.resolve();
    assert.ok(owner.settled());
    invalidateCopy(true);
    submit({width: 80, height: 40});
    await Promise.resolve();
    state.complete = state.fence++;
    assert.equal(owner.publish(), false);
    assert.deepEqual(repairs, []);
    assert.ok(owner.displayedTileReferences().has(prior));
    assert.ok(owner.settled());
    state.complete = state.fence;
    assert.ok(owner.publish());
    assert.equal(owner.displayedTileReferences().has(prior), false);
    assert.ok(owner.hasPublished(canvas));
    assert.deepEqual(repairs, []);
    owner.dispose();
});

function webkitFront(arm = true, native) {
    let invalidateCopy;
    const repairs = [];
    const doc = {createElement() {
        const front = new canvas.constructor();
        let lost = false, onLoss;
        front.getContext = () => ({drawImage() {}, isContextLost: () => lost});
        front.addEventListener = (type, handler) => { if (type === 'contextlost') onLoss = handler; };
        invalidateCopy = persistent => { if (persistent) lost = true; else onLoss(); };
        front.lose = () => h.lose(front);
        return front;
    }};
    const h = harness(undefined, undefined, arm,
        {publishInitialText() {}, requeueLostSurface: source => repairs.push(source), ...native}, doc);
    const {canvas, owner, state} = h;
    const paint = async () => {
        h.submit({width: 80, height: 40});
        await Promise.resolve();
        assert.ok(owner.settled());
        state.complete = state.fence++;
        assert.ok(owner.publish());
        owner.finishTurn();
        return [...owner.displayedTileReferences().keys()][0];
    };
    return {...h, repairs, paint, invalidateCopy: persistent => invalidateCopy(persistent)};
}

test('losing the displayed 2D snapshot requeues its exact assignment once', async () => {
    const {canvas, owner, repairs, paint} = webkitFront();
    const old = await paint();
    old.lose();
    assert.deepEqual(repairs, [canvas]);
    assert.equal(owner.hasPublished(canvas), false);
    assert.equal(owner.displayedTileReferences().size, 0);
    assert.deepEqual([old.width, old.height], [1, 1]);
    canvas.dataset.surfaceGeneration = '2';
    const restored = await paint();
    old.lose();
    assert.deepEqual(repairs, [canvas]);
    assert.ok(owner.hasPublished(canvas));
    assert.ok(owner.displayedTileReferences().has(restored));
    owner.dispose();
    restored.lose();
    assert.deepEqual(repairs, [canvas]);
});

test('a lost 2D front cannot invalidate a newer submission or a different lease', async () => {
    for (const step of ['working', 'sealed', 'published', 'clear', 'revision', 'generation', 'retired']) {
        const {canvas, owner, state, submit, repairs, paint} = webkitFront();
        const old = await paint();
        if (step === 'working' || step === 'sealed') {
            submit({width: 80, height: 40});
            if (step === 'sealed') assert.ok(owner.settled());
        } else if (step === 'clear') {
            canvas.submitClear();
            await Promise.resolve();
            assert.ok(owner.settled());
            state.complete = state.fence;
            assert.ok(owner.publish());
        } else if (step === 'published') await paint();
        else if (step === 'revision') canvas.dataset.surfaceContentRevision = '2';
        else if (step === 'generation') canvas.dataset.surfaceGeneration = '2';
        else canvas.retire();
        old.lose();
        assert.deepEqual(repairs, [], step);
        assert.equal(owner.displayedTileReferences().has(old), false);
        if (step === 'working' || step === 'sealed') {
            assert.equal(owner.hasPublished(canvas), false);
            await Promise.resolve();
            if (step === 'working') assert.ok(owner.settled());
            assert.equal(owner.publish(), false);
            state.complete = state.fence;
            assert.ok(owner.publish());
        }
        if (step === 'clear') assert.ok(owner.hasPublished(canvas));
        if (['working', 'sealed', 'published'].includes(step)) {
            assert.ok(owner.hasPublished(canvas), step);
            assert.equal(owner.displayedTileReferences().size, 1);
        }
        owner.dispose();
    }
});

test('a lost offscreen 2D image cannot cover a returning cell or renew a different owner', async () => {
    for (const rebind of [true, false]) {
        const {canvas, owner, state, repairs, paint} = webkitFront();
        const host = {isConnected: true, dataset: {role: 'scroller-canvas-host', scrollerId: '12'}, children: [canvas]};
        const cell = {key: '0:0', hostSignature: 'scroller:12', surfaceSignature: 'cell',
            transformSignature: '0,0', left: 0, top: 0, width: 40, height: 20, backingWidth: 80, backingHeight: 40};
        canvas.parentElement = host;
        canvas.style.zIndex = '0';
        Object.assign(canvas.dataset, {paxBitmapFront: '', layerId: '2', tileKey: cell.key,
            hostSignature: cell.hostSignature, surfaceSignature: cell.surfaceSignature, transformSignature: cell.transformSignature,
            tileOriginX: '0', tileOriginY: '0', logicalWidth: '40', logicalHeight: '20', densityClamped: 'false',
            expectedBackingWidth: '80', expectedBackingHeight: '40'});
        const front = await paint();
        canvas.retire();
        if (rebind) {
            canvas.id = 'new';
            canvas.dataset.surfaceGeneration = '2';
        } else canvas.remove();
        state.required.clear();
        owner.selectDisplayedCells(new Map([[front, canvas.id]]));
        owner.settled();
        state.complete = state.fence;
        assert.ok(owner.publish());
        assert.equal(owner.displayedCell(host, cell, false), front);
        front.lose();
        assert.equal(owner.displayedCell(host, cell, false), undefined);
        assert.deepEqual(repairs, []);
        owner.dispose();
    }
});

test('a private source outlives submission and is unconfigured once at final lease release', async () => {
    const doc = {createElement: () => ({dataset: {}, style: {}, remove() {},
        getContext: () => ({drawImage() {}})})};
    const {canvas, owner, state, submit} = harness(undefined, undefined, true, undefined, doc);
    const freed = [];
    const source = {width: 80, height: 40, getContext: kind => ({unconfigure() { freed.push(kind); }})};
    submit(source);
    submit(source);
    await Promise.resolve();
    assert.ok(owner.settled());
    state.complete = state.fence;
    assert.ok(owner.publish());
    const front = canvas.front;
    assert.deepEqual(freed, []);
    canvas.release();
    assert.deepEqual(freed, ['webgpu']);
    assert.equal(canvas.paxReusableSource, undefined);
    assert.deepEqual([front.width, front.height], [80, 40], 'the visible copy is independent');
    // The same DOM slot can get another private backing.
    canvas.dataset.surfaceGeneration = '2';
    submit({...source});
    canvas.release();
    assert.deepEqual(freed, ['webgpu', 'webgpu']);
    owner.dispose();
});

test('a pooled tile can return the same private source after every detached lease', async () => {
    const doc = {createElement: () => ({dataset: {}, style: {}, remove() {},
        getContext: () => ({drawImage() {}})})};
    const {canvas, owner, submit} = harness(undefined, undefined, true, undefined, doc, false, true);
    let releases = 0;
    const source = {width: 80, height: 40, getContext: () => ({unconfigure() { releases++; }})};
    for (let generation = 1; generation <= 4; generation++) {
        canvas.dataset.surfaceGeneration = String(generation);
        canvas.dataset.paxSurfaceOwners = '1';
        submit(source);
        submit(source, generation === 3);
        assert.equal(canvas.paxReusableSource, undefined);
        canvas.release();
        assert.equal(releases, generation);
        assert.equal(canvas.paxReusableSource, source);
        // The next Rust lease consumes the spare before reconfiguring it.
        delete canvas.paxReusableSource;
        await Promise.resolve();
    }
    owner.dispose();
});

test('fallback snapshots, concurrent ownership and ordinary bitmap sources keep browser retirement', async () => {
    for (const scenario of ['fallback', 'other owner', 'bitmap', 'no unconfigure']) {
        let available = true, freed = 0;
        const doc = {createElement: () => ({dataset: {}, style: {}, remove() {},
            getContext: () => available ? {drawImage() {}} : null})};
        const {canvas, owner, submit} = harness(undefined, undefined, true, undefined,
            scenario === 'bitmap' ? undefined : doc, false, true);
        const source = {width: 80, height: 40, snapshot: Promise.resolve(null),
            getContext: () => scenario === 'no unconfigure' ? {} : {unconfigure() { freed++; }}};
        submit(source);
        if (scenario === 'fallback') {
            available = false;
            submit(source);
            available = true;
            submit(source);
        }
        canvas.release(scenario === 'other owner' ? '1' : '0');
        await Promise.resolve();
        assert.equal(freed, 0, scenario);
        assert.equal(canvas.paxReusableSource, undefined, scenario);
        owner.dispose();
    }
});

function bitmapLeases() {
    const h = harness(undefined, undefined, true, undefined, undefined, true);
    h.canvas.dataset.paxSurfaceOwners = '1';
    const freed = [];
    const source = name => ({getContext: kind => kind === 'webgpu' ? {unconfigure() { freed.push(name); }} : null});
    function capture(backing, name) {
        const read = Promise.withResolvers();
        backing.snapshot = read.promise.then(() => ({
            name, width: 80, height: 40, close() { h.log.push('close ' + name); },
        }));
        h.submit(backing);
        return read;
    }
    return {...h, freed, source, capture};
}

test('a released source waits for an obsolete read while its winning bitmap waits for publication', async () => {
    const {canvas, owner, state, capture, source, freed, log} = bitmapLeases();
    const backing = source('old');
    const earlier = capture(backing, 'superseded');
    const winner = capture(backing, 'held');
    assert.ok(owner.settled());
    assert.equal(canvas.releases.length, 1);
    canvas.release();
    winner.resolve();
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(freed, []);
    earlier.resolve();
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(freed, ['old']);
    assert.deepEqual(log, ['close superseded']);
    state.complete = state.fence;
    assert.ok(owner.publish());
    assert.deepEqual(log, ['close superseded', 'draw held', 'input']);
    owner.dispose();
});

test('a rejected read after endpoint reuse retires only its own private backing', async () => {
    const {canvas, owner, state, capture, source, freed, log} = bitmapLeases();
    const retired = capture(source('old'), 'stale');
    canvas.release();
    Object.assign(canvas.dataset, {surfaceGeneration: '2', paxSurfaceOwners: '1'});
    const current = capture(source('new'), 'fresh');
    assert.deepEqual(freed, []);
    retired.reject(new Error('obsolete snapshot'));
    current.resolve();
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(freed, ['old']);
    owner.settled();
    state.complete = state.fence;
    assert.ok(owner.publish());
    assert.deepEqual(log, ['draw fresh', 'input']);
    canvas.release();
    assert.deepEqual(freed, ['old', 'new']);
    assert.ok(canvas.front.isConnected);
    owner.dispose();
});

test('a transparent clear and disposal do not cancel an outstanding bitmap read', async () => {
    const {canvas, owner, capture, source, submit, freed, log} = bitmapLeases();
    const backing = source('tile');
    const pending = capture(backing, 'retired');
    submit(backing, true);
    await Promise.resolve();
    owner.dispose();
    canvas.release();
    assert.deepEqual(freed, []);
    pending.resolve();
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(freed, ['tile']);
    assert.deepEqual(log, ['close retired']);
});

test('a missing or failed 2D context falls back to the original bitmap snapshot', async () => {
    for (const ctx of [null, {drawImage() { throw new Error('not supported'); }},
        {drawImage() {}, isContextLost: () => true}]) {
        const target = {getContext: () => ctx};
        const doc = {createElement: () => target};
        const {canvas, owner, state, log} = harness(undefined, undefined, true, undefined, doc);
        canvas.submit('fallback');
        await Promise.resolve();
        assert.deepEqual([target.width, target.height], [1, 1]);
        assert.ok(owner.settled());
        state.complete = state.fence;
        assert.ok(owner.publish());
        assert.deepEqual(log, ['draw fallback', 'input']);
        owner.dispose();
    }
});

test('a failed bitmap replacement keeps the previous 2D image and input', async () => {
    for (const fallback of [null, {transferFromImageBitmap() { throw new Error('transfer failed'); }}]) {
        let available = true;
        const doc = {createElement: () => ({dataset: {}, style: {}, remove() {},
            getContext: () => available ? {drawImage() {}} : null})};
        const {canvas, owner, state, submit, log} = harness(undefined, undefined, true, undefined, doc);
        submit({width: 80, height: 40});
        await Promise.resolve();
        assert.ok(owner.settled());
        state.complete = state.fence;
        assert.ok(owner.publish());
        owner.finishTurn();
        const prior = canvas.front;
        log.length = 0;
        available = false;
        state.fence++;
        canvas.dataset.surfaceContentRevision = '2';
        canvas.ownerDocument.createElement = () => ({getContext: () => fallback});
        owner.receive([{TextUpdate: {id: 2}}]);
        canvas.submit('failed', Promise.resolve());
        await new Promise(resolve => setImmediate(resolve));
        assert.ok(owner.settled());
        state.complete = state.fence;
        assert.throws(() => owner.publish(), /Missing bitmap presentation context|transfer failed/);
        assert.deepEqual(log, ['close failed']);
        assert.equal(canvas.front, prior);
        assert.deepEqual([prior.width, prior.height], [80, 40]);
        owner.dispose();
    }
});

test('GPU copies replace the displayed canvas only with the matching native and hit revision', async () => {
    const {canvas, owner, state, log} = harness();
    const published = [];
    owner.observeTile = event => {
        if (event === 'tile-published') published.push([...owner.displayedTileReferences().keys()]);
    };
    const initial = canvas.submitGpu('first');
    await Promise.resolve();
    owner.settled();
    state.complete = state.fence;
    assert.ok(owner.publish());
    assert.equal(canvas.front, initial);
    const screenshotTile = owner.displayedTileReferences().get(initial);
    owner.finishTurn();

    state.fence++;
    const next = canvas.submitGpu('second');
    await Promise.resolve();
    owner.receive([{TextUpdate: {id: 5}}]);
    owner.settled();
    assert.equal(owner.publish(), false);
    assert.equal(initial.replacement, undefined);
    assert.equal(screenshotTile.element, initial);
    assert.deepEqual(published, [[initial]]);
    assert.deepEqual(log, ['input']);
    state.complete = state.fence;
    assert.ok(owner.publish());
    assert.equal(initial.replacement, next);
    assert.equal(screenshotTile.element, next);
    assert.deepEqual(published, [[initial], [next]]);
    assert.deepEqual(log, ['input', 'TextUpdate', 'release first', 'input']);
    owner.dispose();
    assert.equal(log.at(-1), 'release second');
});

test('a submitted clear retires previous ink with native and input publication', async () => {
    const {canvas, owner, state, log} = harness();
    owner.observeTile = event => log.push(event);
    canvas.submit('initial');
    owner.settled();
    state.complete = state.fence;
    assert.ok(owner.publish());
    const previous = canvas.front;
    owner.finishTurn();

    state.fence++;
    canvas.submitClear();
    await Promise.resolve();
    owner.receive([{TextUpdate: {id: 4}}]);
    owner.settled();
    assert.equal(owner.publish(), false);
    assert.equal(previous.isConnected, true);
    state.complete = state.fence;
    assert.ok(owner.publish());
    assert.equal(previous.isConnected, false);
    assert.deepEqual(log, ['tile-submitted', 'draw initial', 'tile-published', 'input',
        'tile-submitted', 'TextUpdate', 'tile-cleared', 'input']);
    owner.finishTurn();

    canvas.submitClear();
    canvas.submit('replacement');
    await Promise.resolve();
    owner.settled();
    assert.deepEqual(log.slice(-5), ['tile-submitted', 'tile-submitted', 'draw replacement', 'tile-published', 'input']);
    assert.equal(canvas.front.isConnected, true);
});

test('a coverage change during input capture repairs the same native prefix before publishing', () => {
    const {canvas, owner, chassis, state, log} = harness();
    state.complete = state.fence;
    owner.receive([{ButtonCreate: {id: 5}}]);
    canvas.submit('old lease');
    chassis.prepare_displayed_input = () => {
        state.coverage = 'replacement';
        canvas.dataset.surfaceGeneration = '2';
        return true;
    };
    assert.equal(owner.settled(), false);
    assert.equal(owner.hasPendingFrame, false);
    assert.deepEqual(log, ['close old lease']);

    owner.receive([{ButtonUpdate: {id: 5}}]);
    canvas.submit('replacement');
    assert.ok(owner.settled());
    assert.deepEqual(log.slice(1), ['ButtonCreate', 'ButtonUpdate', 'draw replacement', 'input']);
});

test('a published title keeps its pose and hit geometry until its first illustration can join it', async () => {
    const {canvas, owner, state, log} = harness();
    state.required.clear();
    owner.receive([{TextCreate: {id: 7}}]);
    owner.settled();
    state.complete = state.fence;
    assert.equal(owner.publish(), true);
    assert.deepEqual(log, ['TextCreate', 'input']);
    log.length = 0;

    state.coverage = 'B';
    state.required.add('tile');
    state.fence++;
    let finishBitmap;
    canvas.submit('illustration', new Promise(resolve => { finishBitmap = resolve; }));
    owner.receive([{TextUpdate: {id: 7, transform: [1, 0, 0, 1, 0, 40]}}]);
    owner.settled();
    assert.equal(owner.publish(), false);
    state.complete = state.fence;
    assert.equal(owner.publish(), false);
    assert.deepEqual(log, []);
    finishBitmap();
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(owner.publish(), true);
    assert.deepEqual(log, ['TextUpdate', 'draw illustration', 'input']);
});

test('a completed GPU fence waits for both adjoining snapshots and holds later input', async () => {
    const {canvas, owner, state, log} = harness();
    const adjacent = new canvas.constructor();
    adjacent.id = 'adjacent';
    state.required = new Set(['tile', 'adjacent']);
    let finish;
    canvas.submit('upper', new Promise(resolve => { finish = resolve; }));
    adjacent.submit('lower');
    owner.receive([{TextUpdate: {}}]);
    owner.settled();
    owner.receive([{ButtonUpdate: {}}]);
    state.complete = state.fence;
    assert.equal(owner.publish(), false);
    assert.deepEqual(log, []);
    finish();
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(owner.publish(), true);
    assert.deepEqual(log, ['TextUpdate', 'draw upper', 'draw lower', 'input']);
    owner.settled();
    assert.equal(owner.publish(), true);
    assert.deepEqual(log.slice(-2), ['ButtonUpdate', 'input']);
});

test('reusing a private canvas behind a fence cannot substitute the next pose', async () => {
    const {canvas, owner, state, log} = harness();
    let first;
    canvas.submit('held pose', new Promise(resolve => { first = resolve; }));
    owner.receive([{TextUpdate: {id: 1}}]);
    owner.settled();
    canvas.submit('following pose');
    owner.receive([{ButtonUpdate: {id: 2}}]);
    state.complete = state.fence;
    assert.equal(owner.publish(), false);
    first();
    await new Promise(resolve => setImmediate(resolve));
    assert.ok(owner.publish());
    assert.deepEqual(log, ['TextUpdate', 'draw held pose', 'input']);
    owner.settled();
    assert.ok(owner.publish());
    assert.deepEqual(log.slice(-3), ['ButtonUpdate', 'draw following pose', 'input']);
});

test('an optional snapshot can arrive late and becomes mandatory when scroll exposes its lease', async () => {
    const {canvas, owner, state, log} = harness();
    const warm = new canvas.constructor();
    warm.id = 'next row';
    let finish;
    canvas.submit('visible');
    warm.submit('next row', new Promise(resolve => { finish = resolve; }));
    owner.receive([{TextUpdate: {id: 1}}]);
    owner.settled();
    state.complete = state.fence;
    assert.ok(owner.publish());
    assert.deepEqual(log, ['TextUpdate', 'draw visible', 'input']);

    state.required = new Set([warm.id]);
    state.coverage = 'next viewport';
    owner.receive([{ButtonUpdate: {id: 2}}]);
    owner.settled();
    assert.equal(owner.publish(), false);
    assert.equal(log.at(-1), 'input');
    finish(); await new Promise(resolve => setImmediate(resolve));
    assert.ok(owner.publish());
    assert.deepEqual(log.slice(3), ['ButtonUpdate', 'draw next row', 'input']);
});

test('a retired optional lease cannot invalidate a ready visible revision', () => {
    const {canvas, owner, state, log} = harness();
    const warm = new canvas.constructor();
    warm.id = 'retiring';
    canvas.submit('visible');
    warm.submit('retired');
    owner.receive([{TextUpdate: {id: 1}}]);
    owner.settled();
    warm.remove();
    state.complete = state.fence;
    assert.ok(owner.publish());
    assert.deepEqual(log, ['TextUpdate', 'draw visible', 'close retired', 'input']);
});

test('a reversal exchanges a late visible tile for a warm one while preserving the ordered native prefix', async () => {
    const {canvas, owner, state, log} = harness();
    const next = new canvas.constructor();
    next.id = 'next';
    let previousPixels, nextPixels;
    canvas.submit('previous', new Promise(resolve => { previousPixels = resolve; }));
    next.submit('next', new Promise(resolve => { nextPixels = resolve; }));
    owner.receive([{ButtonCreate: {id: 1}}]);
    owner.settled();
    owner.receive([{ButtonUpdate: {id: 1}}]);
    state.required = new Set(['next']);
    state.coverage = 'reversal';
    assert.equal(owner.publish(), false);
    assert.equal(owner.hasPendingFrame, false);

    state.fence = 2n;
    owner.settled();
    state.complete = 2n;
    assert.equal(owner.publish(), false);
    assert.deepEqual(log, []);
    nextPixels(); await new Promise(resolve => setImmediate(resolve));
    assert.ok(owner.publish());
    assert.deepEqual(log, ['ButtonCreate', 'ButtonUpdate', 'draw next', 'input']);
    previousPixels(); await new Promise(resolve => setImmediate(resolve));
    assert.equal(log.at(-1), 'input', 'an older offscreen delivery cannot publish on its own');
    owner.dispose();
    assert.equal(log.at(-1), 'close previous');
});

test('a newer optional submission owns its pixels when an earlier delivery misses publication', async () => {
    const {canvas, owner, state, log} = harness();
    canvas.id = 'warm';
    let old;
    canvas.submit('superseded', new Promise(resolve => { old = resolve; }));
    owner.settled();
    canvas.submit('new');
    state.complete = state.fence;
    assert.ok(owner.publish());
    old(); await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(log, ['input', 'close superseded']);
    owner.settled();
    assert.ok(owner.publish());
    assert.deepEqual(log.slice(2), ['draw new', 'input']);
});

test('a failed optional capture does not hold other pixels and reports its cause if promoted', async () => {
    const {canvas, owner, state, log, warnings} = harness();
    canvas.id = 'warm';
    canvas.submit('bad', Promise.reject(new Error('unavailable')));
    await new Promise(resolve => setImmediate(resolve));
    owner.settled();
    state.complete = state.fence;
    assert.ok(owner.publish());
    assert.deepEqual(log, ['input']);
    assert.equal(warnings.length, 1);
    assert.match(warnings[0], /Could not present Pax tile warm .*unavailable/);
    state.required = new Set(['warm']);
    state.coverage = 'promoted';
    owner.finishTurn();
    assert.throws(() => owner.settled(), /Could not present Pax tile warm .*unavailable/);
    assert.deepEqual(log, ['input']);
});

test('initial reveal waits for a visible snapshot; obsolete deliveries release their images', async () => {
    const {canvas, owner, log} = harness(undefined, undefined, false);
    const warm = new canvas.constructor();
    warm.id = 'warm';
    warm.dataset.replayPriority = '1';
    let old, visible, offscreen;
    canvas.submit('superseded', new Promise(resolve => { old = resolve; }));
    canvas.submit('current', new Promise(resolve => { visible = resolve; }));
    warm.submit('distant', new Promise(resolve => { offscreen = resolve; }));
    assert.equal(owner.bootstrapTilesReady(), false);
    assert.equal(owner.settled(), false);
    visible();
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(log, ['draw current']);
    assert.ok(owner.bootstrapTilesReady());
    owner.settled();
    owner.dispose();
    old();
    offscreen();
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(log, ['draw current', 'input', 'close superseded', 'close distant']);
});

test('a snapshot failure reports its tile before publishing native or input changes', async () => {
    const {canvas, owner, state, log} = harness();
    canvas.submit('failed', Promise.reject(new Error('capture failed')));
    owner.receive([{TextUpdate: {}}]);
    owner.settled();
    state.complete = state.fence;
    await new Promise(resolve => setImmediate(resolve));
    assert.throws(() => owner.publish(), /Could not present Pax tile tile .*capture failed/);
    assert.deepEqual(log, []);
});

test('a failed bootstrap display releases the bitmap and reports the tile at reveal', async () => {
    const {canvas, owner, log} = harness(undefined, undefined, false);
    canvas.constructor.prototype.getContext = () => null;
    canvas.submit('bootstrap', Promise.resolve());
    await new Promise(resolve => setImmediate(resolve));
    assert.throws(() => owner.bootstrapTilesReady(), /Could not present Pax tile tile .*Missing bitmap presentation context/);
    owner.dispose();
    assert.deepEqual(log, ['close bootstrap']);
});

test('a rejected scroll revision cannot open a measured group or its displayed hit', () => {
    let parked = [11];
    const events = [];
    const {owner, canvas, state, log} = harness(() => events.push('native'), {
        snapshot: () => [...parked], publish: ids => events.push(['hidden', ...ids]),
    });
    canvas.submit('previous');
    owner.receive([{TextUpdate: {id: 11}}]);
    owner.settled();
    parked = [];
    state.coverage = 'after reversal';
    state.complete = 1n;
    assert.equal(owner.publish(), false);
    assert.deepEqual(events, []);
    assert.equal(log.includes('input'), false);
    canvas.submit('destination');
    state.fence = 2n;
    owner.settled();
    assert.equal(owner.publish(), false);
    state.complete = 2n;
    assert.equal(owner.publish(), true);
    assert.deepEqual(events, ['native', ['hidden']]);
    assert.deepEqual(log.slice(-2), ['draw destination', 'input']);
});

test('incoming scroll extents stay with their own frame until publication', () => {
    const {owner, state, applied, canvas} = harness();
    const size = p => ({ScrollerUpdate: {id: 4, subtree_depth: 0, ...p}});
    owner.receive([size({size_inner_pane_x: 860}), size({size_inner_pane_y: 346})]);
    assert.deepEqual({...owner.incomingContentSize(4)}, {width: 860, height: 346});
    assert.equal(owner.incomingContentSize(5), undefined);
    canvas.submit('chart');
    owner.settled();
    owner.receive([size({size_inner_pane_y: 0})]);
    assert.equal(owner.incomingContentSize(4).height, 346);
    assert.deepEqual(applied, []);
    state.complete = state.fence;
    assert.ok(owner.publish());
    assert.equal(applied.length, 2);
    assert.deepEqual({...owner.incomingContentSize(4)}, {height: 0});
    owner.finishTurn();
    canvas.submit('closed');
    owner.settled();
    assert.equal(owner.incomingContentSize(4), undefined);
    assert.equal(applied.length, 3);
});

test('scroll observations coalesce across a rejected fence and preserve command and ownership barriers', () => {
    const {owner, state, applied} = harness();
    const offset = (axis, value) => ({ScrollerUpdate: {id: 4, subtree_depth: 0, [axis]: value}});
    const geometry = n => ({ScrollerUpdate: {id: 5, subtree_depth: 0, presented_bounds: [0,n,10,n+10],
        presented_clip_bounds: [0,0,10,10], presentation_projection: []}});
    for (let n = 0; n < 2500; n++) owner.receive([geometry(n), offset('presentation_scroll_y', n)]);
    owner.settled();
    owner.receive([offset('presentation_scroll_x', 3), geometry(2500)]);
    state.coverage = 'B';
    state.complete = 1n;
    assert.equal(owner.publish(), false);
    const reparent = {ScrollerUpdate: {id: 4, subtree_depth: 0, parent_frame: null}};
    const claim = {ScrollerUpdate: {...geometry(2501).ScrollerUpdate, content_layer_id: 3}};
    const command = {ScrollerUpdate: {id: 4, subtree_depth: 0, scroll_y: 0}};
    owner.receive([reparent, geometry(2502), claim, geometry(2503), command, command, offset('presentation_scroll_y', 0)]);
    owner.settled();
    assert.equal(owner.publish(), true);
    assert.deepEqual(applied, [
        {ScrollerUpdate: {id: 4, subtree_depth: 0, presentation_scroll_x: 3, presentation_scroll_y: 2499}},
        geometry(2500), reparent, geometry(2502), claim, geometry(2503), command, command, offset('presentation_scroll_y', 0),
    ]);
});

test('native scroll intent supersedes only older moves for that scroller and axis', () => {
    const {owner, state, applied} = harness();
    const scroller = (id, fields) => ({ScrollerUpdate: {id, ...fields}});
    owner.receive([scroller(4, {scroll_x: 10, scroll_y: 3}), scroller(5, {scroll_x: 77})]);
    owner.settled();
    owner.receive([scroller(4, {scroll_x: 11}), scroller(4, {scroll_x: 500, content_origin_x: -500}),
        scroller(4, {scroll_x: 42, parent_frame: null})]);
    owner.nativeScrollIntent(4, true, false);
    owner.receive([scroller(4, {scroll_x: 22})]);
    state.complete = state.fence;
    assert.ok(owner.publish());
    owner.settled();
    assert.ok(owner.publish());
    assert.deepEqual(applied.map(m => m.ScrollerUpdate), [
        {id: 4, scroll_y: 3}, {id: 5, scroll_x: 77}, {id: 4},
        {id: 4, scroll_x: 500, content_origin_x: -500}, {id: 4, scroll_x: 42, parent_frame: null},
        {id: 4, scroll_x: 22},
    ]);
});

test('coalesced observations retain each offset and its own native revision', () => {
    const {owner, state, applied} = harness();
    const update = fields => ({ScrollerUpdate: {id: 4, subtree_depth: 0, ...fields}});
    owner.receive([update({presentation_scroll_x: 10, scroll_revision_x: 1}),
        update({presentation_scroll_y: 21, scroll_revision_y: 7}),
        update({presentation_scroll_x: 12, scroll_revision_x: 2})]);
    owner.settled();
    state.complete = 1n;
    assert.equal(owner.publish(), true);
    assert.deepEqual(applied, [update({presentation_scroll_x: 12, scroll_revision_x: 2,
        presentation_scroll_y: 21, scroll_revision_y: 7})]);
});

test('a late fence holds its native prefix, image and input and preserves later messages', () => {
    const {canvas, owner, state, log} = harness();
    canvas.submit('old');
    canvas.submit('first');
    owner.receive([{ButtonUpdate: {}}, {ImageLoad: {}}]);
    owner.settled();
    assert.equal(owner.awaitingFence, true);
    owner.receive([{ButtonDelete: {}}]);
    owner.publish();
    assert.deepEqual(log, ['close old', 'ImageLoad']);
    state.complete = 1n;
    owner.publish();
    assert.equal(owner.awaitingFence, false);
    assert.deepEqual(log.slice(-3), ['ButtonUpdate', 'draw first', 'input']);
    state.fence = 2n;
    owner.settled();
    owner.publish();
    assert.equal(log.includes('ButtonDelete'), false);
    state.complete = 2n;
    owner.publish();
    assert.deepEqual(log.slice(-2), ['ButtonDelete', 'input']);
});

test('later input cannot replace a retained pose during submission or its GPU wait', () => {
    const {canvas, owner, state, log} = harness();
    owner.receive([{ButtonUpdate: {}}]);
    state.resident = false;
    assert.equal(owner.retain(), false);
    state.resident = true;
    assert.equal(owner.retain(), true);
    owner.receive([{ButtonDelete: {}}]);
    assert.equal(owner.hasPendingFrame, true);
    assert.equal(owner.hasRetainedFrame, true);
    assert.equal(owner.settled(), false);
    assert.equal(owner.publish(() => { canvas.submit('captured'); return false; }), false);
    assert.equal(owner.awaitingFence, false);
    assert.equal(owner.publish(() => true), false);
    assert.equal(owner.awaitingFence, true);
    assert.equal(owner.hasRetainedFrame, true);
    assert.deepEqual(log, []);
    state.complete = state.fence;
    assert.equal(owner.publish(() => assert.fail('already submitted')), true);
    assert.deepEqual(log, ['ButtonUpdate', 'draw captured', 'input']);
    assert.equal(owner.hasRetainedFrame, false);
    assert.equal(owner.settled(), true);
    assert.equal(owner.publish(), true);
    assert.equal(log.at(-2), 'ButtonDelete');
});

test('retargeting a tile between submission slices repairs the native prefix in order', () => {
    const {canvas, owner, state, log} = harness();
    owner.receive([{ButtonCreate: {}}]);
    assert.equal(owner.retain(), true);
    owner.publish(() => { canvas.submit('outgoing'); return false; });
    owner.receive([{ButtonUpdate: {}}]);
    canvas.dataset.surfaceGeneration = '2';
    state.coverage = 'B';
    assert.equal(owner.publish(() => assert.fail('obsolete work')), false);
    assert.equal(owner.hasPendingFrame, false);
    assert.deepEqual(log, ['close outgoing']);
    canvas.submit('incoming');
    assert.equal(owner.settled(), true);
    state.complete = state.fence;
    assert.equal(owner.publish(), true);
    assert.deepEqual(log.slice(1), ['ButtonCreate', 'ButtonUpdate', 'draw incoming', 'input']);
});

test('a retained tile publishes its CSS rectangle with its bitmap after a late fence', () => {
    const {canvas, owner, state} = harness();
    const rect = () => [canvas.front.style.left, canvas.front.style.top, canvas.front.style.width, canvas.front.style.height];
    Object.assign(canvas.dataset, {tileOriginX:'5', tileOriginY:'8', logicalWidth:'100', logicalHeight:'60'});
    canvas.submit('initial');
    owner.settled();
    state.complete = 1n;
    assert.equal(owner.publish(), true);
    const initial = ['5px', '8px', '100px', '60px'];
    assert.deepEqual(rect(), initial);

    Object.assign(canvas.dataset, {tileOriginX:'7', tileOriginY:'9', logicalWidth:'80', logicalHeight:'55',
        surfaceContentRevision:'2'});
    state.fence = 2n;
    canvas.submit('resized');
    owner.settled();
    assert.equal(owner.publish(), false);
    assert.deepEqual(rect(), initial);
    state.complete = 2n;
    assert.equal(owner.publish(), true);
    assert.deepEqual(rect(), ['7px', '9px', '80px', '55px']);
});

test('changing the required viewport starts repair before its old fence and retains native order', () => {
    const {canvas, owner, state, log} = harness();
    owner.receive([{ButtonCreate: {}}]);
    canvas.submit('retired');
    assert.equal(owner.settled(), true);
    owner.receive([{ButtonUpdate: {}}]);
    canvas.dataset.surfaceGeneration = '2';
    state.coverage = undefined;
    assert.equal(owner.publish(), false);
    assert.equal(owner.hasPendingFrame, false, 'the new viewport can start drawing immediately');
    assert.equal(owner.settled(), false, 'the new viewport still owes a visible submission');
    assert.deepEqual(log, ['close retired']);
    state.coverage = 'B';
    canvas.submit('replacement');
    state.fence = 2n;
    owner.settled();
    owner.publish();
    assert.deepEqual(log, ['close retired']);
    state.complete = 1n;
    assert.equal(owner.publish(), false, 'the old acknowledgment cannot publish the new revision');
    state.complete = 2n;
    owner.publish();
    assert.deepEqual(log.slice(1), ['ButtonCreate', 'ButtonUpdate', 'draw replacement', 'input']);
});

test('a capacity retry cannot publish a stale or unfinished submission, or consume the pending repair', async () => {
    const {owner, state, canvas, log} = harness();
    let resolve;
    const capture = new Promise(done => {resolve = done;});
    owner.receive([{TextUpdate: {id: 7}}]);
    canvas.submit('incoming', capture);
    assert.ok(owner.settled());
    assert.equal(owner.tryPublishSubmitted(), false);
    state.complete = state.fence;
    assert.equal(owner.tryPublishSubmitted(), false, 'bitmap pending');
    resolve();
    await capture;
    await Promise.resolve();
    for (const key of ['surfaceGeneration', 'surfaceContentRevision']) {
        canvas.dataset[key] = '2';
        assert.equal(owner.tryPublishSubmitted(), false);
        canvas.dataset[key] = '1';
    }
    state.coverage = 'other';
    assert.equal(owner.tryPublishSubmitted(), false);
    assert.equal(owner.pendingFence, state.fence);
    assert.deepEqual(log, []);
    state.coverage = 'A';
    assert.ok(owner.tryPublishSubmitted());
    assert.deepEqual(log, ['TextUpdate', 'draw incoming', 'input']);
    assert.equal(owner.hasPendingFrame, false);
});

test('a required Firefox copy arriving after the fence wakes a coverage recheck only', async () => {
    for (const kind of ['current', 'optional', 'retired', 'stale', 'early', 'bitmap']) {
        const {owner, state, canvas, log} = harness();
        const copy = Promise.withResolvers();
        let wakes = 0;
        owner.retryAfterCopy = () => wakes++;
        if (kind !== 'bitmap') owner.capture = {capture: source => source.snapshot, dispose() {}};
        if (kind === 'optional') state.required.clear();
        canvas.submit('incoming', copy.promise);
        assert.ok(owner.settled());
        if (kind !== 'early') state.complete = state.fence;
        assert.equal(owner.tryPublishSubmitted(), kind === 'optional');
        if (kind === 'retired') owner.dispose();
        if (kind === 'stale') canvas.dataset.surfaceContentRevision = '2';
        copy.resolve();
        await copy.promise;
        await Promise.resolve();
        assert.equal(wakes, Number(kind === 'current'), kind);
        if (kind === 'current') {
            assert.deepEqual(log, []);
            state.coverage = 'other';
            assert.equal(owner.tryPublishSubmitted(), false);
            assert.deepEqual(log, []);
            state.coverage = 'A';
            assert.ok(owner.tryPublishSubmitted());
            assert.deepEqual(log, ['draw incoming', 'input']);
        }
    }
});

test('a wake coalesces required copies and rechecks earlier ones after out-of-order delivery', async () => {
    for (const reversed of [false, true]) {
        const {owner, state, canvas, log} = harness();
        const second = new canvas.constructor();
        second.id = 'tile2';
        state.required.add(second.id);
        const copies = [Promise.withResolvers(), Promise.withResolvers()];
        let wakes = 0;
        owner.retryAfterCopy = () => wakes++;
        owner.capture = {capture: source => source.snapshot, dispose() {}};
        canvas.submit('one', copies[0].promise);
        second.submit('two', copies[1].promise);
        assert.ok(owner.settled());
        state.complete = state.fence;
        assert.equal(owner.tryPublishSubmitted(), false);
        const resolve = async index => {
            copies[index].resolve();
            await copies[index].promise;
            await Promise.resolve();
        };
        await resolve(reversed ? 1 : 0);
        assert.equal(wakes, Number(reversed));
        if (reversed) assert.equal(owner.tryPublishSubmitted(), false);
        assert.deepEqual(log, []);
        await resolve(reversed ? 0 : 1);
        assert.equal(wakes, reversed ? 2 : 1);
        assert.ok(owner.tryPublishSubmitted());
        assert.deepEqual(log, ['draw one', 'draw two', 'input']);
    }
});

test('a newly required tile invalidates coverage even if a prepared lease is still current', () => {
    const {canvas, owner, state, log} = harness();
    canvas.submit('keep');
    owner.settled();
    state.coverage = 'A+B';
    state.complete = 1n;
    owner.publish();
    assert.deepEqual(log, []);
    owner.dispose();
    assert.deepEqual(log, ['close keep']);
});

test('repeated GPU copy repairs can reserve a boundary before completion without displaying a stale frame', async () => {
    const {canvas, owner, chassis, state, log} = harness();
    let requests = 0;
    chassis.request_publication_boundary = gpuCopy => { assert.equal(gpuCopy, true); requests++; };
    owner.capture = {capture: source => source.snapshot, dispose() {}};
    owner.receive([{ButtonCreate: {id: 8}}]);
    const next = canvas.submitGpu('return');
    await Promise.resolve();
    const change = coverage => {
        assert.ok(owner.settled());
        state.coverage = coverage;
        assert.equal(owner.publish(), false);
        assert.equal(canvas.front, undefined);
        assert.deepEqual(log, []);
        state.fence++;
    };
    state.scrollPhase = 'mounted';
    change('A+B');
    assert.equal(requests, 0);
    state.scrollPhase = undefined;
    change('B');
    assert.equal(requests, 0);
    state.scrollPhase = 'mounted';
    change('A');
    assert.equal(requests, 1);
    assert.ok(owner.settled());
    assert.equal(owner.publish(), false);
    assert.deepEqual(log, []);
    state.complete = state.fence;
    assert.ok(owner.publish());
    assert.equal(canvas.front, next);
    assert.deepEqual(log, ['ButtonCreate', 'input']);
    owner.dispose();
});

test('GPU copy support alone does not reserve a pending boundary for bitmap fallback or a clear', () => {
    for (const clear of [false, true]) {
        const {canvas, owner, chassis, state} = harness();
        owner.capture = {capture: () => undefined, dispose() {}};
        chassis.request_publication_boundary = () => assert.fail('unexpected boundary');
        state.scrollPhase = 'mounted';
        if (clear) canvas.submitClear();
        else canvas.submit('bitmap');
        for (const coverage of ['B', 'A', 'C']) {
            assert.ok(owner.settled());
            if (coverage === 'C') state.complete = state.fence;
            state.coverage = coverage;
            assert.equal(owner.publish(), false);
        }
        owner.dispose();
    }
});

function pageFill(positions = [0, 500, 250], capture) {
    const h = webkitFront(true, {requiredPageTileOwner: c => h.state.required.has(c.id) ? 99 : undefined,
        publicationCapture: capture, presentationDemand: () => [{id: h.canvas.id, canvas: h.canvas}]});
    if (capture) h.owner.observeTile = (event, tile) => capture.tile(event, tile);
    h.canvas.parentElement = {children: []};
    Object.assign(h.canvas.dataset, {surfaceConfiguredGeneration: '1', surfaceSubmittedRevision: '1',
        hostSignature: 'scroller:99', tileKey: '0-7', surfaceSignature: 'row', transformSignature: 'flat',
        tileOriginX: '0', tileOriginY: '280', logicalWidth: '80', logicalHeight: '40'});
    h.chassis.can_publish_page_tile = (id, key) => id === 99 && (key === '0-7' || key === '0-8');
    if (capture) {
        h.chassis.can_publish_page_tile = () => assert.fail('a diagnostic must not capture input');
        h.chassis.review_sealed_page_tile = () => 'eligible';
    }
    h.state.complete = h.state.fence;
    for (let i = 1; i < positions.length; i++) h.owner.observePageScroll(99, positions[i - 1], positions[i]);
    h.submit({width: 80, height: 40});
    return h;
}

test('repair distinguishes a clear from missing work and preserves the native prefix through repeated reversals', async () => {
    const capture = new SurfaceCapture(0, {}, undefined, true);
    const {owner, canvas, state, log, chassis} = harness(undefined, undefined, true, {
        publicationCapture: capture, publishInitialText() {},
        presentationDemand: () => [{id: canvas.id, canvas}, {id: 'missing'}],
    });
    owner.observeTile = (event, tile) => capture.tile(event, tile);
    Object.assign(canvas.dataset, {surfaceConfiguredGeneration: '1', surfaceSubmittedRevision: '1'});
    owner.receive([{FrameUpdate: {id: 1}}]);
    canvas.submitClear();
    await Promise.resolve();
    chassis.request_publication_boundary = (copies, promoted) => assert.deepEqual([copies, promoted], [false, false]);
    state.complete = state.fence;
    for (let i = 0; i < 10; i++) {
        assert.ok(owner.settled(false));
        state.coverage = i % 2 ? 'A' : 'B';
        assert.equal(owner.publish(), false);
    }
    assert.deepEqual(log, []);
    assert.ok(owner.settled());
    assert.deepEqual(log, ['FrameUpdate', 'input']);
    const events = JSON.parse(JSON.stringify(capture.snapshot())).events;
    const checks = events.filter(e => e.phase === 'coverage-changed');
    assert.equal(checks.length, 10);
    for (const {review} of checks) {
        assert.equal(review.scene, 'assignment');
        assert.deepEqual(review.demand, [{id: 'tile', state: 'clear', submission: 1}, {id: 'missing', state: 'assignment'}]);
    }
    assert.equal(events.filter(e => e.event === 'tile-cleared').length, 1);
    owner.dispose();
});

test('a coverage change with capture off does not probe demand or poll the fence', () => {
    const {owner, state, chassis} = harness(undefined, undefined, true, {
        presentationDemand: () => assert.fail('untraced demand'),
    });
    assert.ok(owner.settled(false));
    chassis.web_submission_complete = () => assert.fail('untraced poll');
    state.coverage = 'B';
    assert.equal(owner.tryPublishSubmitted(), false);
    assert.equal(owner.publish(), false);
    owner.dispose();
});

test('a late fence can qualify a promoted first image without displaying it or consuming repair', async () => {
    const capture = new SurfaceCapture(0, {}, undefined, true);
    const {owner, state, canvas, log} = pageFill([0, 250], capture);
    await Promise.resolve();
    state.required = new Set();
    state.complete = 0n;
    assert.ok(owner.settled(false));
    state.required = new Set([canvas.id]);
    state.coverage = 'promoted';
    assert.equal(owner.tryPublishSubmitted(), false);
    state.complete = state.fence;
    assert.equal(owner.tryPublishSubmitted(), false);
    assert.equal(owner.publish(), false);
    const events = JSON.parse(JSON.stringify(capture.snapshot())).events;
    const checks = events.filter(e => e.phase === 'coverage-changed').map(e => e.review);
    assert.deepEqual(checks.map(c => c.fence), ['pending', 'complete', 'complete']);
    assert.deepEqual(checks.map(c => c.demand[0].fill), ['fence', 'eligible', 'eligible']);
    assert.ok(checks.every(c => c.demand[0].submission === 1));
    assert.equal(checks[1].scene, 'unverified-scene');
    assert.equal(events.filter(e => e.phase === 'reopened').length, 1);
    owner.publishFirstPageTiles();
    assert.equal(canvas.front, undefined, 'a first descent never arms a real fill');
    assert.deepEqual(log, []);
    assert.ok(owner.settled());
    assert.ok(canvas.front);
    assert.deepEqual(log, ['input']);
    owner.dispose();
});

test('observing repair never qualifies a changed assignment, dependency or input view', async () => {
    for (const [reason, change] of [
        ['stale', h => h.canvas.dataset.surfaceGeneration = '2'],
        ['placement', h => h.canvas.dataset.transformSignature = 'scaled'],
        ['owner', h => h.state.required = new Set()],
        ['native', h => h.owner.receive([{FrameUpdate: {id: 99}}])],
        ['input', h => h.chassis.review_sealed_page_tile = () => 'input'],
        ['paint', h => h.chassis.review_sealed_page_tile = () => 'paint'],
        ['superseded', h => h.submit({width: 80, height: 40})],
        ['lost', h => h.invalidateCopy(true)],
    ]) {
        const capture = new SurfaceCapture(0, {}, undefined, true);
        const h = pageFill([0, 250], capture);
        await Promise.resolve();
        assert.ok(h.owner.settled(false));
        change(h);
        h.state.coverage = 'changed';
        assert.equal(h.owner.tryPublishSubmitted(), false);
        const {review} = capture.snapshot().events.find(e => e.phase === 'coverage-changed');
        assert.equal(review.demand[0].fill ?? review.demand[0].state, reason);
        assert.deepEqual(h.log, []);
        h.owner.dispose();
    }
});

test('independent page publication is limited to revisiting an observed vertical range', async () => {
    for (const [positions, expected] of [
        [[], false], [[0, 250], false], [[500, 250], false],
        [[500, 0, 250], true], [[250, 500, 250], true], [[500, 0, 250, 600], false],
    ]) {
        const {owner, canvas} = pageFill(positions);
        await Promise.resolve();
        owner.publishFirstPageTiles();
        assert.equal(!!canvas.front, expected, String(positions));
        owner.dispose();
    }
});

test('a first page row can fill a hole while a peer waits without publishing a new input view', async () => {
    const {owner, state, canvas, log, submit} = pageFill();
    const offset = {ScrollerUpdate: {id: 99, subtree_depth: 0, presentation_scroll_y: 250}};
    owner.receive([offset]);
    state.coverage = undefined;
    owner.publishFirstPageTiles();
    assert.equal(canvas.front, undefined, 'waiting for the snapshot');
    await Promise.resolve();
    owner.publishFirstPageTiles();
    assert.ok(owner.hasPublished(canvas));
    const first = canvas.front;
    assert.ok(first);
    assert.equal(owner.hasUnsealedTiles, false);
    assert.equal(owner.hasPendingFrame, false);
    assert.deepEqual(log, []);
    submit({width: 80, height: 40});
    await Promise.resolve();
    owner.publishFirstPageTiles();
    assert.equal(owner.hasUnsealedTiles, true, 'subsequent animation waits for the whole frame');
    assert.equal(first.replacement, undefined);
    state.coverage = 'B';
    assert.ok(owner.settled());
    assert.ok(owner.publish());
    assert.ok(first.replacement);
    assert.deepEqual(log, ['ScrollerUpdate', 'input']);
    owner.dispose();
});

test('a second blank row needs its own completed geometry replay', async () => {
    const {owner, state, canvas, chassis} = pageFill();
    const next = new canvas.constructor();
    next.parentElement = canvas.parentElement;
    next.id = 'next';
    Object.assign(next.dataset, canvas.dataset, {tileKey: '0-8', tileOriginY: '320'});
    state.required.add(next.id);
    next.submit('pending geometry');
    await Promise.resolve();
    chassis.can_publish_page_tile = (id, key) => id === 99 && key === '0-7';
    owner.publishFirstPageTiles();
    assert.ok(canvas.front);
    assert.equal(next.front, undefined);
    assert.equal(owner.hasUnsealedTiles, true);
    owner.dispose();
});

for (const lease of ['same', 'renewed']) {
    test(`a paint-only update spanning a displayed and an empty row stays together (${lease} lease)`, async () => {
        const {owner, state, canvas, submit} = pageFill();
        await Promise.resolve();
        assert.ok(owner.settled());
        assert.ok(owner.publish());
        owner.finishTurn();
        const old = canvas.front;
        const neighbor = new canvas.constructor();
        neighbor.parentElement = canvas.parentElement;
        neighbor.id = 'next';
        Object.assign(neighbor.dataset, canvas.dataset, {tileKey: '0-8', tileOriginY: '320'});
        state.required.add(neighbor.id);
        neighbor.submit('blue');
        if (lease === 'renewed') {
            canvas.dataset.surfaceGeneration = canvas.dataset.surfaceConfiguredGeneration = '2';
            assert.equal(owner.hasPublished(canvas), false);
        }
        submit({width: 80, height: 40});
        await Promise.resolve();
        owner.publishFirstPageTiles();
        assert.equal(neighbor.front, undefined);
        assert.equal(old.replacement, undefined);
        assert.ok(owner.settled());
        assert.ok(owner.publish());
        assert.ok(neighbor.front);
        assert.ok(old.replacement);
        owner.dispose();
    });
}

test('a nested repaint may wait only when its clipped viewport stays clear of the page row', async () => {
    for (const [top, change, independent] of [[200, '', true], [161, '', false],
        [125, '', false], [200, 'moved', false], [200, 'fixed', false],
        [200, 'unclipped', false], [200, 'scrollable', false]]) {
        const {owner, state, canvas, submit} = pageFill();
        canvas.dataset.hostSignature = 'scroller:100';
        await Promise.resolve();
        assert.ok(owner.settled());
        assert.ok(owner.publish());
        owner.finishTurn();
        const old = canvas.front;
        old.getBoundingClientRect = () => ({top, height: 40, bottom: top + 40});
        const page = {};
        const child = {
            style: {overflowY: change === 'unclipped' ? 'visible' : 'auto'},
            parentElement: {closest: () => change === 'fixed' ? null : page},
            getBoundingClientRect: () => change === 'scrollable'
                ? {top: 140, height: 100, bottom: 240} : old.getBoundingClientRect(),
        };
        const closest = canvas.closest.bind(canvas);
        canvas.closest = selector => selector === '.scroller-container' ? child : closest(selector);
        const row = new canvas.constructor();
        row.id = 'next';
        row.parentElement = {children: [], offsetHeight: 1000, closest: () => page,
            getBoundingClientRect: () => ({top: -200, height: 1000})};
        Object.assign(row.dataset, canvas.dataset, {hostSignature: 'scroller:99', tileKey: '0-8', tileOriginY: '320'});
        state.required.add(row.id);
        row.submit('blue');
        if (change === 'moved') canvas.dataset.transformSignature = 'changed';
        submit({width: 80, height: 40});
        await Promise.resolve();
        owner.publishFirstPageTiles();
        assert.equal(!!row.front, independent, change);
        assert.equal(old.replacement, undefined);
        assert.ok(owner.settled());
        assert.ok(owner.publish());
        assert.ok(row.front);
        assert.ok(old.replacement);
        owner.dispose();
    }
});

test('an early row requires unchanged input, host, placement, completed submission and no native work', async () => {
    for (const [reason, change] of Object.entries({
        input: h => h.chassis.can_publish_page_tile = () => false,
        unsupported: h => delete h.chassis.can_publish_page_tile,
        pose: h => h.owner.receiveSettled([]),
        patch: h => h.owner.receive([{NativeMaskUpdate: {id: 12}}]),
        scroll: h => h.owner.receive([{ScrollerUpdate: {id: 99, subtree_depth: 0, scroll_y: 8}}]),
        nested: h => h.owner.receive([{ScrollerUpdate: {id: 111, subtree_depth: 0, presentation_scroll_y: 4}}]),
        clip: h => h.owner.receive([{ScrollerUpdate: {id: 99, subtree_depth: 0, presented_bounds: [],
            presentation_projection: [], presented_clip_bounds: []}}]),
        optional: h => h.state.required.clear(),
        newRange: h => h.owner.observePageScroll(99, 250, 600),
        newPage: h => {
            h.owner.observePageScroll(101, 0, 500);
            h.owner.observePageScroll(101, 500, 250);
        },
        parent: h => h.canvas.parentElement = {children: []},
        position: h => h.canvas.dataset.tileOriginY = '270',
        placement: h => h.canvas.dataset.transformSignature = 'projected',
        stacking: h => h.canvas.style.zIndex = '5',
        retired: h => h.canvas.isConnected = false,
        stale: h => h.canvas.dataset.surfaceGeneration = '2',
        unconfigured: h => delete h.canvas.dataset.surfaceConfiguredGeneration,
        unsubmitted: h => delete h.canvas.dataset.surfaceSubmittedRevision,
        lost: h => h.invalidateCopy(true),
        superseded: h => h.submit({width: 80, height: 40}),
        fence: h => h.state.complete = 0n,
        missing: h => h.state.fence = undefined,
    })) {
        const h = pageFill();
        await Promise.resolve();
        change(h);
        h.owner.publishFirstPageTiles();
        assert.equal(h.canvas.front, undefined, reason);
        assert.equal(h.owner.hasUnsealedTiles, true, reason);
        assert.deepEqual(h.log, [], reason);
        h.owner.dispose();
    }
});

test('a first canvas snapshot can request a boundary without a scroll allowance but cannot publish a new pose', async () => {
    for (const phase of [undefined, 'mounting', 'mounted']) {
        const {canvas, owner, chassis, state, log, submit} = webkitFront();
        const requests = [];
        let accepted = false;
        chassis.request_publication_boundary = (...args) => { requests.push(args); return accepted; };
        state.scrollPhase = phase;
        state.complete = state.fence;
        owner.receive([{ButtonUpdate: {id: 7}}]);
        submit({width: 80, height: 40});
        assert.equal(owner.requestFirstPublication(), false, 'the copy has not arrived');
        await Promise.resolve();
        assert.equal(owner.requestFirstPublication(), false, 'the engine declined the request');
        accepted = true;
        assert.equal(owner.requestFirstPublication(), true);
        assert.deepEqual(requests, [[false, true], [false, true]]);
        assert.equal(owner.hasPendingFrame, false);
        assert.equal(canvas.front, undefined);
        assert.deepEqual(log, []);

        chassis.prepare_displayed_input = () => false;
        assert.equal(owner.settled(), false);
        chassis.prepare_displayed_input = () => true;
        state.fence++;
        assert.ok(owner.settled());
        assert.equal(owner.publish(), false);
        assert.equal(canvas.front, undefined);
        assert.deepEqual(log, []);
        state.complete = state.fence;
        assert.ok(owner.publish());
        assert.ok(owner.hasPublished(canvas));
        assert.deepEqual(log, ['ButtonUpdate', 'input']);
        owner.dispose();
    }
});

test('a first publication request requires a current, visible, intact canvas snapshot and a completed fence', async () => {
    for (const kind of ['bootstrap', 'bitmap', 'clear', 'optional', 'unknown', 'fence', 'no fence',
        'generation', 'content', 'retired', 'lost', 'superseded']) {
        const h = kind === 'bitmap' ? harness() : webkitFront(kind !== 'bootstrap');
        const {canvas, owner, chassis, state, submit, invalidateCopy, log} = h;
        chassis.request_publication_boundary = () => assert.fail(kind);
        if (kind !== 'fence') state.complete = state.fence;
        if (kind === 'bitmap') canvas.submit('ready');
        else if (kind === 'clear') canvas.submitClear();
        else submit({width: 80, height: 40});
        await Promise.resolve();
        if (kind === 'optional') state.required.clear();
        if (kind === 'unknown') state.coverage = undefined;
        if (kind === 'no fence') state.fence = undefined;
        if (kind === 'generation') canvas.dataset.surfaceGeneration = '2';
        if (kind === 'content') canvas.dataset.surfaceContentRevision = '2';
        if (kind === 'retired') canvas.isConnected = false;
        if (kind === 'lost') invalidateCopy(true);
        if (kind === 'superseded') submit({width: 80, height: 40});
        assert.equal(owner.requestFirstPublication(), false, kind);
        assert.deepEqual(log, []);
        owner.dispose();
    }
});

test('an image or clear receipt blocks first publication only for its own assignment', async () => {
    for (const clear of [false, true]) {
        const {canvas, owner, chassis, state, submit} = webkitFront();
        state.scrollPhase = 'mounted';
        state.complete = state.fence;
        if (clear) canvas.submitClear();
        else submit({width: 80, height: 40});
        await Promise.resolve();
        assert.ok(owner.settled());
        assert.ok(owner.publish());
        owner.finishTurn();
        assert.ok(owner.hasPublished(canvas));
        chassis.request_publication_boundary = () => assert.fail('same assignment');
        submit({width: 80, height: 40});
        await Promise.resolve();
        assert.equal(owner.requestFirstPublication(), false);
        canvas.dataset.surfaceContentRevision = '2';
        submit({width: 80, height: 40});
        await Promise.resolve();
        chassis.request_publication_boundary = () => true;
        assert.equal(owner.requestFirstPublication(), true);
        assert.equal(owner.hasPublished(canvas), false);
        owner.dispose();
    }
});

test('a spare draw becomes eligible only after paint and promotion into the current view', async () => {
    const {owner, chassis, canvas, state, submit} = webkitFront();
    state.complete = state.fence;
    state.required.clear();
    assert.ok(owner.settled());
    assert.equal(owner.awaitingPaint, true);
    assert.equal(owner.hasUnsealedTiles, false);
    submit({width: 80, height: 40});
    await Promise.resolve();
    assert.equal(owner.hasUnsealedTiles, true);
    owner.finishTurn();
    chassis.request_publication_boundary = () => assert.fail('still awaiting paint or offscreen');
    assert.equal(owner.requestFirstPublication(), false);
    assert.ok(owner.publish());
    assert.equal(owner.requestFirstPublication(), false);
    state.required.add(canvas.id);
    chassis.request_publication_boundary = () => true;
    assert.equal(owner.requestFirstPublication(), true);
    assert.equal(owner.hasPublished(canvas), false);
    assert.ok(owner.settled());
    assert.equal(owner.hasPublished(canvas), true);
    assert.equal(owner.hasUnsealedTiles, false);
    owner.dispose();
});

test('a ready working snapshot waits for the pending frame and the next turn', async () => {
    const {owner, chassis, state, submit} = webkitFront();
    state.scrollPhase = 'mounted';
    state.complete = state.fence;
    assert.ok(owner.settled(false));
    submit({width: 80, height: 40});
    await Promise.resolve();
    chassis.request_publication_boundary = () => assert.fail('frame pending or already published this turn');
    assert.equal(owner.requestFirstPublication(), false);
    assert.ok(owner.publish());
    assert.equal(owner.hasPendingFrame, false);
    assert.equal(owner.requestFirstPublication(), false);
    owner.finishTurn();
    chassis.request_publication_boundary = () => true;
    assert.equal(owner.requestFirstPublication(), true);
    owner.dispose();
});

test('only a fresh optional bitmap becoming required can shorten a completed repair', () => {
    for (const kind of ['promoted', 'visible', 'unready', 'optional', 'pending', 'clear',
        'generation', 'content', 'retired', 'superseded']) {
        const {canvas, owner, chassis, state, log} = harness();
        const requests = [];
        chassis.request_publication_boundary = (...args) => requests.push(args);
        if (kind !== 'visible') state.required = new Set();
        owner.receive([{ButtonCreate: {id: 8}}]);
        if (kind === 'clear') canvas.submitClear();
        else canvas.submit('held', kind === 'pending' ? new Promise(() => {}) : undefined);
        assert.ok(owner.settled());
        state.coverage = 'moved';
        assert.equal(owner.publish(), false);
        assert.deepEqual(requests, []);
        assert.ok(owner.settled());
        if (kind === 'superseded') canvas.submit('new');
        if (kind === 'generation') canvas.dataset.surfaceGeneration = '2';
        if (kind === 'content') canvas.dataset.surfaceContentRevision = '2';
        if (kind === 'retired') canvas.isConnected = false;
        state.complete = state.fence;
        state.coverage = kind === 'unready' ? undefined : 'returned';
        if (kind !== 'optional') state.required = new Set(['tile']);
        assert.equal(owner.publish(), false);
        assert.deepEqual(requests, [[false, kind === 'promoted']], kind);
        assert.equal(log.some(event => event === 'ButtonCreate' || event === 'input' || event.startsWith('draw')), false);
        if (kind === 'promoted') {
            // The opportunity is only a request. The new revision must still
            // wait for its own fence and publish native content and hits once.
            state.fence++;
            assert.ok(owner.settled());
            assert.equal(owner.publish(), false);
            assert.deepEqual(log, []);
            state.complete = state.fence;
            assert.ok(owner.publish());
            assert.deepEqual(log, ['ButtonCreate', 'draw held', 'input']);
        }
        owner.dispose();
    }
});

test('only repeated invalidation of a completed submission asks for a publication boundary', () => {
    const {canvas, owner, chassis, state, log} = harness();
    let requests = 0;
    chassis.request_publication_boundary = gpuCopy => { assert.equal(gpuCopy, false); requests++; };
    owner.receive([{ButtonCreate: {id: 8}}]);
    canvas.submit('held');
    const invalidate = (coverage, completed = true) => {
        assert.ok(owner.settled());
        if (completed) state.complete = state.fence;
        state.coverage = coverage;
        assert.equal(owner.publish(), false);
        assert.equal(owner.hasPendingFrame, false);
    };
    invalidate('A+B');
    assert.equal(requests, 0);
    state.fence++;
    invalidate('B+C', false);
    assert.equal(requests, 0, 'a pending fence can still hide preparation');
    invalidate('C');
    assert.equal(requests, 1);
    assert.deepEqual(log, []);
    assert.ok(owner.settled());
    assert.deepEqual(log, ['ButtonCreate', 'draw held', 'input']);
    owner.finishTurn();
    assert.ok(owner.publish());

    state.fence++;
    invalidate('A');
    assert.equal(requests, 1, 'a successful publication ends the retry chain');
    owner.dispose();
});

test('a large responsive replacement survives a late fence and a coverage retry in order', () => {
    const {canvas, owner, state, applied, log} = harness();
    const replacement = [];
    for (let id = 1; id <= 2500; id++) {
        replacement.push({TextCreate: {id}}, {TextUpdate: {id, content: 'x'.repeat(1024)}});
    }
    assert.equal(owner.canSettleFeedback(), true);
    owner.receive(replacement);
    assert.equal(owner.canSettleFeedback(), false);
    canvas.submit('old coverage');
    owner.settled();
    const command = {ScrollerUpdate: {id: 0, scroll_y: 0}};
    owner.receive([command, command]);
    assert.equal(owner.publish(), false);
    assert.deepEqual(applied, []);
    state.complete = state.fence;
    state.coverage = 'resized';
    canvas.dataset.surfaceGeneration = '2';
    assert.equal(owner.publish(), false);
    assert.deepEqual(log, ['close old coverage']);
    assert.equal(owner.canSettleFeedback(), true);
    canvas.submit('new coverage');
    state.fence++;
    owner.settled();
    assert.equal(owner.publish(), false);
    assert.deepEqual(applied, []);
    state.complete = state.fence;
    assert.equal(owner.publish(), true);
    assert.deepEqual(applied, [...replacement, command, command]);
    assert.deepEqual(log.slice(-2), ['draw new coverage', 'input']);
});

test('missing visible coverage holds an armed revision until it can seal', () => {
    const {owner, state} = harness();
    state.coverage = undefined;
    assert.equal(owner.settled(), false);
    assert.equal(owner.awaitingFence, false);
    state.coverage = 'B';
    assert.equal(owner.settled(), true);
    assert.equal(owner.publish(), false);
    state.complete = 1n;
    assert.equal(owner.publish(), true);
});

test('a native delete that retires its canvas during publication releases its queued image', () => {
    const {canvas, owner, state, log} = harness(() => { canvas.isConnected = false; });
    canvas.submit('retired island');
    owner.receive([{ScrollerDelete: 7}]);
    owner.settled();
    state.complete = state.fence;
    assert.equal(owner.publish(), true);
    assert.deepEqual(log, ['ScrollerDelete', 'close retired island', 'input']);
});

test('a recycled submission endpoint keeps its outgoing bitmap visible through a late ownership change', () => {
    const {canvas, owner, state, log} = harness();
    canvas.submit('outgoing');
    owner.settled();
    state.complete = 1n;
    owner.publish();
    const outgoing = canvas.front;
    canvas.retire();
    canvas.dataset.surfaceGeneration = '2';
    canvas.submit('incoming');
    state.fence = 2n;
    owner.settled();
    assert.equal(owner.publish(), false);
    assert.ok(outgoing.isConnected);
    assert.equal(canvas.front, outgoing);
    state.complete = 2n;
    assert.equal(owner.publish(), true);
    assert.equal(outgoing.isConnected, false);
    assert.ok(canvas.front.isConnected);
    assert.deepEqual(log.slice(-2), ['draw incoming', 'input']);
});

function shelf(beforeRetire = () => {}) {
    const {canvas, owner, state, log} = harness();
    const host = {isConnected: true, dataset: {role: 'scroller-canvas-host', scrollerId: '12'}, children: []};
    function install(source, layer) {
        source.id = 'layer-' + layer + '-cell-0-0';
        source.style.zIndex = '0';
        Object.assign(source.dataset, {paxBitmapFront: '', layerId: String(layer), tileKey: '0:0',
            hostSignature: 'scroller:12', surfaceSignature: 'cell', transformSignature: '0,0',
            tileOriginX: '0', tileOriginY: '0', logicalWidth: '40', logicalHeight: '20', densityClamped: 'false',
            expectedBackingWidth: '80', expectedBackingHeight: '40', surfaceGeneration: String(layer)});
        source.parentElement = host;
        host.children.push(source);
        return source;
    }
    install(canvas, 2).submit('original');
    owner.settled();
    state.complete = 1n;
    owner.publish();
    const front = canvas.front;
    beforeRetire(canvas);
    canvas.retire();
    canvas.remove();
    const next = install(new canvas.constructor(), 3);
    return {owner, state, log, host, front, next, install};
}

test('publication before a capacity retry respects the last funded placement of a retired bitmap', () => {
    for (const scenario of ['funded', 'evicted', 'moved']) {
        const {owner, state, host, front, next} = shelf();
        next.remove();
        owner.selectDisplayedCells(scenario === 'evicted' ? new Map() : new Map([[front, next.id]]));
        if (scenario === 'moved') host.dataset.scrollerId = '13';
        state.fence = 2n;
        state.required = new Set();
        owner.settled();
        assert.equal(owner.tryPublishSubmitted(), false);
        assert.equal(front.isConnected, true);
        state.complete = 2n;
        assert.ok(owner.tryPublishSubmitted());
        assert.equal(front.isConnected, scenario === 'funded');
        owner.dispose();
    }
});

test('a funded scroller cell survives offscreen without a lease until return, clear, or eviction', async () => {
    for (const outcome of ['replace', 'clear', 'evict', 'recycle']) {
        const {owner, state, host, front, next, install, log} = shelf();
        const cell = {id: next.id, key: '0:0', hostSignature: 'scroller:12',
            surfaceSignature: 'cell', transformSignature: '0,0', left: 0, top: 0, width: 40, height: 20,
            backingWidth: 80, backingHeight: 40};
        assert.equal(owner.displayedCell(host, cell, false), front);
        assert.equal(owner.displayedCell(host, {...cell, left: 1}, false), undefined);
        assert.equal(owner.displayedCell(host, {...cell, backingWidth: 81}, false), undefined);
        next.remove();
        owner.selectDisplayedCells(new Map([[front, cell.id]]));
        owner.settled();
        assert.ok(owner.publish());
        assert.deepEqual(host.children, [front]);
        if (outcome === 'evict' || outcome === 'recycle') {
            if (outcome === 'evict') owner.selectDisplayedCells(new Map());
            else host.dataset.scrollerId = '13';
            owner.settled();
            assert.ok(owner.publish());
            assert.equal(front.isConnected, false);
            assert.equal(owner.displayedCell(host, cell, false), undefined);
        } else {
            const back = install(new next.constructor(), 2);
            owner.selectDisplayedCells(new Map([[front, back.id]]));
            state.fence = 2n;
            state.required = new Set([back.id]);
            if (outcome === 'clear') back.submitClear();
            else back.submit('changed while away');
            owner.receive([{TextUpdate: {content: 'changed'}}]);
            owner.settled();
            assert.equal(owner.publish(), false);
            assert.equal(front.isConnected, true);
            assert.equal(log.includes('TextUpdate'), false);
            state.complete = 2n;
            await Promise.resolve();
            assert.ok(owner.publish());
            assert.equal(front.isConnected, outcome === 'replace');
            if (outcome === 'replace') assert.deepEqual(log.slice(-3), ['TextUpdate', 'draw changed while away', 'input']);
        }
        owner.dispose();
    }
});

test('a renumbered warm shelf keeps its displayed pixels and publishes an edited poster with the new fence', () => {
    const {owner, state, log, host, front, next, install} = shelf();
    owner.settled();
    assert.ok(owner.publish());
    assert.ok(front.isConnected);
    assert.equal(front.dataset.paxDisplayedTile, next.id);
    assert.equal(next.dataset.surfaceSubmittedRevision, undefined);
    assert.equal(next.dataset.surfaceConfiguredGeneration, undefined);
    next.submit('superseded edit');
    state.coverage = 'forward';
    state.fence = 2n;
    owner.receive([{TextUpdate: {content: 'new title'}}]);
    owner.settled();
    next.retire();
    next.remove();
    const back = install(new next.constructor(), 2);
    back.dataset.surfaceGeneration = '4';
    state.coverage = 'reversal';
    state.complete = 2n;
    assert.equal(owner.publish(), false);
    assert.ok(front.isConnected);
    assert.equal(log.includes('TextUpdate'), false);
    back.submit('edited poster');
    state.fence = 3n;
    owner.settled();
    assert.equal(owner.publish(), false);
    state.complete = 3n;
    assert.ok(owner.publish());
    assert.equal(front.dataset.paxDisplayedTile, back.id);
    assert.deepEqual(host.children, [front, back]);
    assert.deepEqual(log.slice(-4), ['close superseded edit', 'TextUpdate', 'draw edited poster', 'input']);
    owner.dispose();
    assert.equal(front.isConnected, false);
});

test('a new owner, different raster, missing cell or ambiguous layer releases the outgoing picture', () => {
    for (const invalidate of [
        ({host, next}) => { host.dataset.scrollerId = '13'; next.dataset.hostSignature = 'scroller:13'; },
        ({host}) => { host.isConnected = false; },
        ({next}) => { next.closest = () => ({}); },
        ({next}) => { next.dataset.tileKey = '1:0'; },
        ({next}) => { next.dataset.tileOriginX = '0.25'; },
        ({next}) => { next.dataset.logicalWidth = '41'; },
        ({next}) => { next.dataset.expectedBackingWidth = '81'; },
        ({next}) => { next.dataset.layerId = '2'; },
        ({next}) => { next.remove(); },
        ({next, install}) => { install(new next.constructor(), 4); },
    ]) {
        const fixture = shelf();
        invalidate(fixture);
        fixture.owner.settled();
        assert.ok(fixture.owner.publish());
        assert.equal(fixture.front.isConnected, false);
    }
});

test('an unpublished move on the outgoing source cannot authorize bitmap reuse at its new position', () => {
    const {owner, front, next} = shelf(source => { source.dataset.tileOriginX = '10'; });
    next.dataset.tileOriginX = '10';
    owner.settled();
    assert.ok(owner.publish());
    assert.equal(front.isConnected, false);
});

test('post-settlement admission queues its repair before sealing native visibility, pixels and hits', () => {
    let eligible = false, opened = false, repairs = 0;
    const groups = {
        advance(batches) {
            if (!eligible || opened || batches.some(batch => batch.some(m => m.TextUpdate?.content))) return false;
            return opened = true;
        },
        snapshot: () => opened ? [] : [7],
        publish: hidden => log.push(hidden.length ? 'parked' : 'visible'),
    };
    const {owner, chassis, canvas, state, log} = harness(undefined, groups);
    chassis.settle_render_feedback = () => {
        repairs++;
        return [{FrameUpdate: {id: 7}}];
    };
    eligible = true;
    owner.receiveSettled([{TextUpdate: {id: 7, content: 'new label'}}]);
    assert.equal(repairs, 0);
    owner.settled();
    owner.receiveSettled([]);
    assert.equal(repairs, 0, 'the sealed revision still owns the text update');
    state.complete = 1n;
    assert.ok(owner.publish());
    assert.deepEqual(log, ['TextUpdate', 'parked', 'input']);
    log.length = 0;

    owner.receiveSettled([]);
    assert.equal(repairs, 1);
    state.fence = 2n;
    canvas.submit('card');
    owner.settled();
    assert.equal(owner.publish(), false);
    assert.deepEqual(log, []);
    state.complete = 2n;
    assert.ok(owner.publish());
    assert.deepEqual(log, ['FrameUpdate', 'visible', 'draw card', 'input']);
    owner.receiveSettled([]);
    assert.equal(repairs, 1);
});

test('only delivered geometry can release measured text, after a late real tile and before its displayed hit view', async () => {
    let tape;
    const text = {textFeedbackRevision: 10, publishInitialText: value => {
        if (value === text.textFeedbackRevision) tape.push('measured text');
    }};
    const {canvas, owner, state, log} = harness(() => {}, undefined, true, text);
    tape = log;
    let deliver;
    canvas.submit('held', new Promise(resolve => deliver = resolve));
    owner.receiveSettled([{TextUpdate: {id: 7, transform: [1, 0, 0, 1, 0, 55]}}]);
    owner.settled();
    state.complete = state.fence;
    assert.equal(owner.publish(), false);
    assert.deepEqual(log, []);
    // This later native size was not in the sealed pose.
    ++text.textFeedbackRevision;
    deliver(); await new Promise(resolve => setImmediate(resolve));
    assert.equal(owner.publish(), true);
    assert.deepEqual(log, ['TextUpdate', 'draw held', 'input']);
    owner.receiveSettled([{TextUpdate: {id: 7, transform: [1, 0, 0, 1, 0, 87]}}]);
    owner.finishTurn();
    canvas.submit('settled');
    owner.settled();
    assert.deepEqual(log.slice(-4), ['TextUpdate', 'draw settled', 'measured text', 'input']);
});

test('an active quiet page publishes native feedback with its existing fence and no new drawing', () => {
    let tape;
    const text = {textFeedbackRevision: 7, coherentInitialText: false,
        publishInitialText: value => { if (value === text.textFeedbackRevision) tape.push('visible'); }};
    const {owner, state, log} = harness(() => {}, undefined, true, text);
    tape = log;
    assert.equal(text.coherentInitialText, true);
    state.required.clear();
    state.fence = state.complete = 0n;
    owner.receiveSettled([]);
    assert.equal(owner.settled(), true);
    assert.deepEqual(log, ['visible', 'input']);
    owner.dispose();
    assert.equal(text.coherentInitialText, false);
    assert.equal(owner.settled(), false);
});

test('applying a later-generation update at publication cannot count new feedback in the old scene', () => {
    let tape;
    const text = {textFeedbackRevision: 5, publishInitialText: value => {
        if (value === text.textFeedbackRevision) tape.push('visible');
    }};
    const {owner, state, log} = harness(() => ++text.textFeedbackRevision, undefined, true, text);
    tape = log;
    state.required.clear();
    state.complete = state.fence;
    owner.receiveSettled([{TextUpdate: {id: 4, size_y: -1, measure_generation: 71}}]);
    assert.equal(owner.settled(), true);
    assert.deepEqual(log, ['TextUpdate', 'input']);
    assert.equal(owner.publish(), true);
    owner.finishTurn();
    owner.receiveSettled([]);
    assert.equal(owner.settled(), true);
    assert.deepEqual(log, ['TextUpdate', 'input', 'visible', 'input']);
});

test('a guarded continuation keeps a ready bitmap, native mask and hit view together until publication', () => {
    const {canvas, owner, state, log} = harness();
    state.complete = state.fence;
    owner.receive([{NativeMaskUpdate: {id: 7}}]);
    canvas.submit('book');
    assert.ok(owner.settled(false));
    assert.deepEqual(log, []);
    owner.finishTurn();
    assert.ok(owner.publish());
    assert.deepEqual(log, ['NativeMaskUpdate', 'draw book', 'input']);
    assert.equal(owner.publish(), false);
});
