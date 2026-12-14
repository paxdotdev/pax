import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';
import {transformSync} from 'esbuild';

const source = readFileSync(new URL('../src/index.ts', import.meta.url), 'utf8');
const initialize = source.slice(source.indexOf('function initializeChassis('),
    source.indexOf('function ensureHiddenTabPump('));

function harness(getBoundingClientRect, ios = false) {
    let observer;
    const sizes = [], listeners = new Map(), presentation = {hasPendingFrame: false};
    const nativePool = {hasActivePageScrollDelegation: () => false, setLayoutViewport() {}};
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
        module, exports: module.exports, window, presentation, nativePool, isIOSWebKitBrowser: () => ios,
        chassis: {interrupt(message) { if (message.ViewportResize) sizes.push({...message.ViewportResize}); }},
        mount: {getBoundingClientRect},
        ResizeObserver: class {
            constructor(fn) { observer = fn; }
            observe() {}
            disconnect() { observer = undefined; }
        },
    });
    module.exports.init();
    return {...module.exports, sizes, listeners, presentation, window, nativePool, get observer() { return observer; }};
}

test('mount observers coalesce at scene admission and detach on teardown', () => {
    let rect = {width: 800, height: 600};
    const h = harness(() => rect);
    const {observer, sizes, listeners, presentation} = h;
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
    assert.equal(h.observer, undefined);
    assert.equal(listeners.has('resize'), false);
});

test('desktop page scrolling tracks the scrollbar gutter and height-only window resizes', () => {
    let rect = {width: 1280, height: 800};
    const h = harness(() => rect);
    h.nativePool.hasActivePageScrollDelegation = () => true;
    Object.assign(h.window, {innerWidth: 1280, innerHeight: 800});
    rect = {width: 1263, height: 7303};
    h.observer();
    assert.deepEqual(h.sizes.at(-1), {width: 1263, height: 800});
    h.window.innerHeight = 680;
    h.listeners.get('resize')();
    assert.deepEqual(h.sizes.at(-1), {width: 1263, height: 680});
    rect.height = 8100;
    h.observer();
    assert.equal(h.sizes.length, 3, 'changing the article height alone is not a viewport resize');
    h.dispose();
});

test('Safari toolbar changes leave the delegated layout height intact until rotation', () => {
    let rect = {width: 440, height: 796};
    const h = harness(() => rect, true);
    h.nativePool.hasActivePageScrollDelegation = () => true;
    rect = {width: 440, height: 7303};
    Object.assign(h.window, {innerWidth: 440, innerHeight: 876});
    h.listeners.get('resize')();
    h.observer();
    assert.deepEqual(h.sizes, [{width: 440, height: 796}]);
    rect.width = 876;
    Object.assign(h.window, {innerWidth: 876, innerHeight: 440});
    h.listeners.get('resize')();
    assert.deepEqual(h.sizes.at(-1), {width: 876, height: 440});
    h.dispose();
});
