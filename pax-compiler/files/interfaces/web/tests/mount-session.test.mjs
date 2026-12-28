import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';
import {transformSync} from 'esbuild';

// Exercise the entrypoint's actual session owner without loading a Wasm cartridge.
const entry = readFileSync(new URL('../src/index.ts', import.meta.url), 'utf8');
const owner = entry.slice(entry.indexOf('class MountSession'), entry.indexOf('/** Explicit browser entry'));
function session(route) {
    const module = {exports: {}};
    let disposals = 0, removals = 0;
    vm.runInNewContext(transformSync(`let liveSession = null, currentChassis = null;
        function captureStartupProfile() {}
        ${owner}
        export function create(options) { return liveSession = new MountSession(options); }
    `, {loader: 'ts', format: 'cjs'}).code, {
        module, exports: module.exports, DOMException,
        shutdownObservers: new WeakMap(), hosts: new Set(), host: {},
        document: {createElement: () => ({dataset: {}, remove() { removals++; }})},
        disposeCurrentChassis() { disposals++; },
    });
    const cancellation = new AbortController();
    const app = module.exports.create({
        element: {appendChild() {}, querySelector: () => route?.preview ?? null},
        documentRouting: !!route, glue: {paxFinishPrime: () => route?.finish()},
        signal: cancellation.signal,
    });
    return {app, cancellation, disposals: () => disposals, removals: () => removals};
}

test('a direct route keeps its preview through preparation until a real frame publishes', () => {
    let removals = 0, finished = 0;
    const {app} = session({preview: {remove() {removals++;}}, finish() {finished++;}});
    const stage = value => app.sampleRouteStage({document_route_stage: () => value});
    stage('pending');
    app.publishRouteStage();
    assert.equal(removals, 0);
    stage('downloading');
    assert.equal(removals, 0);
    app.publishRouteStage();
    assert.equal(removals, 1);
    assert.equal(app.region.dataset.paxLoading, 'downloading');
    for (const value of ['failed', 'downloading', 'preparing', 'revealing', undefined]) {
        stage(value);
        app.publishRouteStage();
        assert.equal(app.region.dataset.paxLoading, value ?? 'active');
    }
    assert.equal(removals, 1);
    assert.equal(finished, 1);
    const idle = () => app.sampleRouteStage({document_route_stage() {assert.fail('idle frame queried the Router');}});
    idle();
    app.watchDocumentRoute();
    stage('downloading');
    app.publishRouteStage();
    assert.equal(app.region.dataset.paxLoading, 'downloading');
    stage(undefined);
    app.publishRouteStage();
    assert.equal(app.region.dataset.paxLoading, 'active');
    assert.equal(removals, 1);
    assert.equal(finished, 1);
    idle();
});

test('a routed entry without artwork also releases its pending hint once', () => {
    let finished = 0;
    const {app} = session({finish() {finished++;}});
    app.sampleRouteStage({document_route_stage: () => 'preparing'});
    app.publishRouteStage();
    app.publishRouteStage();
    app.finishRoutePreview();
    assert.equal(finished, 1);
    app.sampleRouteStage({document_route_stage: () => undefined});
    app.publishRouteStage();
    assert.equal(app.region.dataset.paxLoading, 'active');
});

test('mount readiness waits for initial presentation', async () => {
    const {app} = session();
    let mounted = false;
    app.mounted.then(() => { mounted = true; });
    await Promise.resolve();
    assert.equal(mounted, false);
    app.didMount();
    await app.mounted;
    assert.equal(mounted, true);
    app.finishStartup();
    app.close();
    await app.closed;
});

test('abort during mounting rejects readiness and retains cleanup until startup unwinds', async () => {
    const h = session();
    let closed = false;
    h.app.closed.then(() => { closed = true; });
    h.cancellation.abort();
    h.app.didMount(); // A stale completion cannot turn cancellation into success.
    await assert.rejects(h.app.mounted, error => error.name === 'AbortError');
    assert.equal(closed, false);
    h.app.finishStartup();
    await h.app.closed;
    h.app.close();
    assert.equal(h.disposals(), 1);
    assert.equal(h.removals(), 1);
});

test('startup service failure preserves its original error and closes the region', async () => {
    const h = session();
    const failure = new Error('mount handler failed');
    h.app.failStartup(failure);
    await assert.rejects(h.app.mounted, error => error === failure);
    h.app.finishStartup();
    await h.app.closed;
    assert.equal(h.disposals(), 1);
});

function heldSession(partial, admit = false) {
    const state = {ready: false, captured: false, partial, unpaused: 0, frames: 0, disposed: 0, resumes: 0, inputReleased: false};
    const attributes = new Map();
    const region = {
        inert: false,
        setAttribute(name, value) { attributes.set(name, value); },
        removeAttribute(name) { attributes.delete(name); },
    };
    const module = {exports: {}};
    vm.runInNewContext(transformSync(`
        const admission = admit ? {begin() { state.resumes++; return true; }, enableInput() {}} : undefined;
        let liveSession = null;
        function captureStartupProfile() {}
        const currentChassis = {
            prepare_startup_presentation: () => state.ready,
            publish_application() { state.unpaused++; },
            finish_startup_presentation() { state.inputReleased = true; },
            resume_startup_after_presentation() { state.resumes++; },
        };
        const mountYieldEnabled = true;
        let startupViewportReady = true;
        let startupPresented = !state.partial, startupViewportPresented = !state.partial;
        const nativePool = {startupTextReady: () => true, startupSurfacesReady: () => true};
        const presentation = {bootstrapTilesReady: () => state.captured};
        let startupScheduler = {request() {}, dispose() { state.disposed++; }}, startupWork = {};
        function runFrame() { state.frames++; }
        ${owner}
        export const app = new MountSession({element: {appendChild() {}}, holdPresentation: true});
        export function prepare() { startupViewportReady = true; }
        export function finish() { startupPresented = true; app.didMount(); }
    `, {loader: 'ts', format: 'cjs'}).code, {
        module, exports: module.exports, state, admit,
        document: {createElement: () => region},
    });
    return {state, attributes, region, ...module.exports};
}

for (const partial of [false, true]) test(`revealing ${partial ? 'a viewport' : 'a complete scene'} releases input independently after loader exit`, () => {
    const {app, state, attributes, region, prepare, finish} = heldSession(partial);
    assert.equal(app.enableInput(), false, 'an unrevealed region cannot accept input');
    assert.equal(state.inputReleased, false);
    assert.equal(app.reveal(), false);
    assert.ok(attributes.has('data-pax-preparing'));
    state.ready = true;
    assert.equal(app.reveal(), false, 'new settlement requires a fresh rendered viewport checkpoint');
    prepare();
    assert.equal(app.reveal(), false, 'the visible GPU submission still owes its bitmap');
    assert.ok(attributes.has('data-pax-preparing'));
    state.captured = true;
    assert.equal(app.reveal(), true);
    assert.equal(attributes.has('data-pax-preparing'), false);
    assert.equal(region.inert, true);
    assert.equal(attributes.get('aria-hidden'), 'true');
    assert.equal(state.unpaused, partial ? 0 : 1);
    assert.equal(state.frames, 1);
    assert.equal(state.resumes, partial ? 1 : 0);
    assert.equal(state.inputReleased, false, 'revealing beneath the loader retains input');
    assert.equal(app.enableInput(), true);
    assert.equal(region.inert, false);
    assert.equal(attributes.has('aria-hidden'), false);
    assert.equal(state.inputReleased, true);
    assert.equal(state.unpaused, partial ? 0 : 1, 'input release cannot advance the animation clock');
    assert.equal(app.enableInput(), true, 'input handoff is idempotent');
    if (partial) {
        assert.equal(app.publish(), false);
        assert.equal(state.disposed, 0, 'the remainder keeps its scheduler');
        assert.equal(region.inert, false);
        finish();
    }
    assert.equal(app.reveal(), true);
    assert.equal(app.publish(), true);
    assert.equal(region.inert, false);
    assert.equal(attributes.has('aria-hidden'), false);
    assert.equal(state.unpaused, 1);
    assert.equal(state.disposed, partial ? 0 : 1);
});

for (const finishEarly of [false, true]) test(`background mounting can finish ${finishEarly ? 'before' : 'after'} the loader starts its exit`, () => {
    const {app, state, finish} = heldSession(true, true);
    state.ready = state.captured = true;
    assert.equal(app.reveal(true), true);
    assert.equal(state.resumes, 1, 'release deferred work immediately');
    if (finishEarly) finish();
    assert.equal(state.unpaused, 0, 'neither reveal nor completion can spend the intro');
    app.releasePresentationClock();
    assert.equal(state.unpaused, 1);
    assert.equal(state.inputReleased, false);
    if (!finishEarly) finish();
    assert.equal(app.publish(), true);
    assert.equal(state.unpaused, 1);
});


test('viewport readiness does not resolve full mounting, and later failure still rejects it', async () => {
    const h = session();
    h.app.didPrepare(); await h.app.prepared;
    let mounted = false;
    h.app.mounted.then(() => { mounted = true; }, () => {});
    await Promise.resolve(); assert.equal(mounted, false);
    const error = new Error('remainder failed');
    h.app.failStartup(error);
    await assert.rejects(h.app.mounted, e => e === error);
    assert.throws(() => h.app.reveal(), e => e === error);
    h.app.finishStartup(); await h.app.closed;
});
