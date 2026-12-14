import assert from 'node:assert/strict';
import test from 'node:test';
import vm from 'node:vm';
import {buildSync} from 'esbuild';

const source = buildSync({entryPoints: [new URL('../src/classes/firefox-tile-capture.ts', import.meta.url).pathname],
    bundle: true, format: 'cjs', write: false}).outputFiles[0].text;

function harness(userAgent = 'Gecko Firefox/161.0', mountingScroll) {
    const callbacks = new Map(), timers = new Map(), fences = [], submits = [];
    let frame = 0, closed = 0;
    const queue = {
        submit: commands => submits.push(commands.length),
        onSubmittedWorkDone: () => new Promise((resolve, reject) => fences.push({resolve, reject})),
    };
    const device = {queue, createCommandEncoder: () => ({copyTextureToTexture() {}, finish() { return {}; }})};
    class GPUCanvasContext {
        getConfiguration() { return {device, usage: 1}; }
        configure() {}
        unconfigure() { closed++; }
        getCurrentTexture() { return {}; }
    }
    const canvas = () => ({getContext: () => new GPUCanvasContext(), width: 40, height: 20});
    const doc = {createElement: canvas, hidden: false, defaultView: {navigator: {userAgent},
        requestAnimationFrame(fn) { callbacks.set(++frame, fn); return frame; },
        cancelAnimationFrame(id) { callbacks.delete(id); },
        setTimeout(fn, delay) { assert.equal(delay, 4); timers.set(++frame, fn); return frame; },
        clearTimeout(id) { timers.delete(id); }}};
    const module = {exports: {}};
    vm.runInNewContext(source, {module, exports: module.exports, GPUCanvasContext,
        GPUTextureUsage: {COPY_SRC: 1, COPY_DST: 2, RENDER_ATTACHMENT: 16}});
    function fire(queue) {
        const ready = [...queue.values()];
        queue.clear();
        ready.forEach(fn => fn());
    }
    return {capture: module.exports.FirefoxTileCapture.forDocument(doc, mountingScroll), doc, canvas, fences, submits,
        refresh: () => fire(callbacks), callbacks, timers, wake: () => fire(timers), closed: () => closed};
}

test('only an active mounting scroll gets a shared wake between refreshes', async () => {
    let active = false;
    const h = harness(undefined, () => active);
    const first = h.capture.capture(h.canvas()), second = h.capture.capture(h.canvas());
    h.refresh();
    assert.equal(h.timers.size, 0);
    active = true;
    h.refresh();
    assert.equal(h.timers.size, 1);
    h.wake();
    assert.equal(h.timers.size, 0);
    assert.deepEqual(h.submits, [1, 1, 0, 0, 0]);
    h.refresh();
    active = false;
    h.wake();
    active = true;
    h.refresh();
    h.doc.hidden = true;
    h.wake();
    assert.equal(h.submits.length, 7);
    h.doc.hidden = false;
    h.refresh();
    h.fences[0].resolve();
    (await first).close();
    assert.equal(h.timers.size, 1);
    h.fences[1].resolve();
    (await second).close();
    assert.equal(h.timers.size, 0);
    assert.equal(h.callbacks.size, 0);
});

test('multiple copies on the same queue share a refresh and stop on the last completion', async () => {
    const {capture, canvas, doc, fences, submits, refresh, callbacks, closed} = harness();
    const first = capture.capture(canvas()), second = capture.capture(canvas());
    assert.equal(callbacks.size, 1);
    refresh();
    assert.deepEqual(submits, [1, 1, 0]);
    doc.hidden = true;
    refresh();
    assert.deepEqual(submits, [1, 1, 0]);
    fences[1].resolve();
    const image = await second;
    assert.equal(image.element.width, 40);
    assert.equal(callbacks.size, 1);
    fences[0].reject(new Error('device lost'));
    await assert.rejects(first, /device lost/);
    assert.equal(closed(), 1);
    assert.equal(callbacks.size, 0);
    image.close();
    doc.hidden = false;
    refresh();
    assert.deepEqual(submits, [1, 1, 0]);
});

test('older private surfaces fall back and disposal cancels a pending wakeup', async () => {
    const {capture, canvas, fences, submits, refresh, callbacks, timers} = harness(undefined, () => true);
    const context = canvas().getContext();
    context.getConfiguration = () => ({usage: 16});
    assert.equal(capture.capture({getContext: () => context}), undefined);
    const copy = capture.capture(canvas());
    refresh();
    assert.equal(timers.size, 1);
    capture.dispose();
    assert.equal(callbacks.size, 0);
    assert.equal(timers.size, 0);
    refresh();
    fences[0].resolve();
    (await copy).close();
    assert.deepEqual(submits, [1, 0]);
    assert.equal(harness('Android Mobile Gecko Firefox/161.0').capture, undefined);
    assert.equal(harness('Macintosh AppleWebKit Safari/619').capture, undefined);
});
