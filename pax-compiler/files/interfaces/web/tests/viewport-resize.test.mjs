import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';
import {transformSync} from 'esbuild';

const source = readFileSync(new URL('../src/index.ts', import.meta.url), 'utf8');
const initialize = source.slice(source.indexOf('function initializeChassis('),
    source.indexOf('function ensureHiddenTabPump('));

test('mount observers coalesce at scene admission and detach on teardown', () => {
    let rect = {width: 800, height: 600}, observer;
    const sizes = [], listeners = new Map(), presentation = {hasPendingFrame: false};
    const window = {
        addEventListener(name, fn) { listeners.set(name, fn); },
        removeEventListener(name) { listeners.delete(name); },
    };
    const module = {exports: {}};
    vm.runInNewContext(transformSync(`
        let initializedChassis, pendingViewportResize, teardownResizeHandler, teardownRouteLocationSync, teardownEventListeners;
        const liveSession = null, perfTraceEnabled = false, ordinaryRenderPending = false;
        const cooperativeRender = {invalidate() {}};
        const browserRouteLocation = () => '/', serializeRouteLocation = () => ({});
        function setupEventListeners() {}
        ${initialize}
        export const init = () => initializeChassis(chassis, mount);
        export const admit = () => {pendingViewportResize?.(); pendingViewportResize = undefined;};
        export const dispose = () => teardownResizeHandler();
    `, {loader: 'ts', format: 'cjs'}).code, {
        module, exports: module.exports, window, presentation,
        chassis: {interrupt(message) { if (message.ViewportResize) sizes.push({...message.ViewportResize}); }},
        nativePool: {hasActivePageScrollDelegation: () => false, setLayoutViewport() {}},
        mount: {getBoundingClientRect: () => rect},
        ResizeObserver: class {
            constructor(fn) { observer = fn; }
            observe() {}
            disconnect() { observer = undefined; }
        },
    });
    const h = module.exports;
    h.init();
    observer();
    assert.deepEqual(sizes, [rect]);
    presentation.hasPendingFrame = true;
    rect = {width: 700, height: 600};
    observer();
    rect = {width: 800, height: 600};
    listeners.get('resize')();
    h.admit();
    assert.equal(sizes.length, 1, 'a reversal back to the admitted size does no layout work');
    rect = {width: 640.25, height: 450};
    observer();
    h.admit();
    assert.deepEqual(sizes.at(-1), rect);
    presentation.hasPendingFrame = false;
    rect = {width: NaN, height: 400};
    observer();
    assert.equal(sizes.length, 2);
    rect = {width: 0, height: 520};
    observer();
    assert.deepEqual(sizes.at(-1), rect);
    presentation.hasPendingFrame = true;
    rect = {width: 320, height: 520};
    observer();
    assert.deepEqual(sizes.at(-1), rect, 'restoration can proceed while the zero-area draw is pending');
    rect = {width: 900, height: 600};
    observer();
    h.dispose();
    h.admit();
    assert.equal(sizes.length, 4);
    assert.equal(observer, undefined);
    assert.equal(listeners.has('resize'), false);
});
