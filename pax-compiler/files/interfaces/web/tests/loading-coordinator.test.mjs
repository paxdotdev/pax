import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';
import {transformSync} from 'esbuild';

const source = readFileSync(new URL('../src/loading.ts', import.meta.url), 'utf8')
    .replace("import {requestPreparationFrame} from './utils/shared-work-budget';", '')
    .replace("import {abortable} from './utils/abortable';", '')
    .replace("import(new URL('./__wasm_split.js', new URL(options.cartridgeUrl, document.baseURI)).href)", 'getSplit()');
const abortSource = readFileSync(new URL('../src/utils/abortable.ts', import.meta.url), 'utf8').replace('export function', 'function');
const flush = async () => { for (let i = 0; i < 20; i++) await Promise.resolve(); };
function harness({cancelOnFirstMount = false, ready = true, exitComplete = true, mounting = false, splitAdapter, loaderExit, loaderPrepBeforeExitMs, loaderPrepHeadroomMs, nearby = false, preview, loaderReady = true,
    documentRouting = false, split, loaderSetup, entry} = {}) {
    const jobs = new Map(), phases = [], updates = [], applications = [], elements = [];
    let nextJob = 0, action, loaderClosed = false, exits = 0, retired = 0, loaders = 0;
    const frame = callback => { const id = ++nextJob; jobs.set(id, callback); return id; };
    let now = 0, hidden = false;
    const exitDeadlines = [];
    const timers = new Map();
    const controller = new AbortController();
    const exitedLoaders = new Set();
    const makeLoader = () => ({id: loaders, closed: Promise.resolve(), publish() { return loaderReady && !exitedLoaders.has(this.id); },
        finishLoaderExit() {
            assert.equal(elements[2].hidden, true);
            assert.equal(exitedLoaders.has(this.id), false);
            exitedLoaders.add(this.id);
        }, close() { loaderClosed = true; }, chassis: {
        loading_update(phase, received, total, _error, _retry, _cancel, attempt, mount) {
            phases.push(phase);
            updates.push({phase, received, total, attempt, mount});
        },
        take_loading_request() { const request = action; action = undefined; return request; },
        begin_presentation_exit() { exits++; }, presentation_exit_complete: () => exitComplete,
    }});
    const adapter = splitAdapter ?? {load: async () => {}, observe: () => () => {}, state: {}};
    const module = {exports: {}};
    vm.runInNewContext(transformSync(abortSource + '\n' + source, {loader: 'ts', format: 'cjs'}).code, {
        module, exports: module.exports, AbortController, WebAssembly, URL,
        document: {get hidden() { return hidden; }, baseURI: 'https://example.test/', createElement: () => {
            const element = {style: {}, dataset: {}, hidden: false, appendChild() {}, remove() {}};
            elements.push(element); return element;
        }},
        performance: {now: () => now},
        window: {
            setTimeout(fn, ms) { const id = ++nextJob; timers.set(id, {at: now + ms, fn}); return id; },
            clearTimeout(id) { timers.delete(id); },
        },
        requestAnimationFrame: frame, cancelAnimationFrame: id => jobs.delete(id), requestPreparationFrame: frame,
        getSplit: async () => split ?? ({loader: adapter, acquire: () => {
            let released = false; return () => { if (!released) { released = true; retired++; } };
        }}),
    });
    const pending = module.exports.startLoadingApplication({element: {appendChild() {}, querySelector(selector) {
        assert.equal(selector, ':scope > [data-pax-default-loader]');
        return preview;
    }}, cartridgeUrl: '/app', signal: controller.signal,
        startupData: new Uint8Array([7]), documentRouting, loaderExit, loaderPrepBeforeExitMs, loaderPrepHeadroomMs, entry},
    {paxHasLoadingScreen: name => name !== 'crate::Plain'}, () => ({initApplication: async options => {
        if (options.loader) {
            assert.equal(elements[2].hidden, false, 'loader preparation needs a slot that participates in layout');
            if (loaderSetup) await loaderSetup();
            loaders++; return makeLoader();
        }
        let acknowledge, finish, fail;
        const app = {closed: new Promise(resolve => { acknowledge = resolve; }), isClosed: false, reveals: 0, publishes: 0, inputEnabled: false,
            mounted: new Promise((resolve, reject) => { finish = resolve; fail = reject; }),
            finish() { finish(); }, fail(error) { fail(error); },
            data: [...options.startupData],
            close() { this.isClosed = true; acknowledge(); },
            clockReleases: [],
            reveal(holdClock) { this.reveals++; this.clockHeld = holdClock; return ready && !this.isClosed; },
            releasePresentationClock() {
                assert.equal(this.clockHeld, true);
                assert.equal(exits, 0);
                this.clockHeld = false;
                this.clockReleases.push(now);
            },
            prepareLoaderExit(deadline) { exitDeadlines.push(deadline); return nearby && deadline > now; },
            prepareLoaderHandoff: () => nearby,
            enableInput() {
                assert.equal(elements[2].hidden, true, 'input waits for the loader to retire');
                this.inputEnabled = true;
            },
            publish() { this.publishes++; return !this.isClosed; },
        };
        applications.push(app);
        if (!mounting) app.finish();
        options.signal.addEventListener('abort', () => app.close(), {once: true});
        if (cancelOnFirstMount && applications.length === 1) action = 'cancel';
        return app;
    }}));
    return {pending, controller, phases, updates, applications, exitedLoaders, request(value) { action = value; },
        loaderHidden: () => elements[2].hidden,
        publishLoader() { loaderReady = true; },
        exitDeadlines, setHidden(value) { hidden = value; },
        setNearby(value) { nearby = value; },
        async advance(ms) {
            now += ms;
            for (const [id, timer] of timers) if (timer.at <= now) { timers.delete(id); timer.fn(); }
            await flush();
        },
        setReady(value) { ready = value; }, setExitComplete(value) { exitComplete = value; },
        exits: () => exits, retired: () => retired, loaders: () => loaders, loaderClosed: () => loaderClosed,
        async frame() { const callbacks = [...jobs.values()]; jobs.clear(); for (const callback of callbacks) { callback(); await flush(); } },
    };
}

test('a silent runnable and its sibling with a screen independently own the application download', async () => {
    for (const cancel of ['screen', 'plain', 'both']) {
        const gate = Promise.withResolvers();
        let users = 0, aborted = false;
        const split = {
            acquire() {
                users++;
                let released = false;
                return () => {
                    if (released) return;
                    released = true;
                    if (--users === 0) aborted = true;
                };
            },
            loader: {load: () => gate.promise, observe: () => () => {}, state: {}},
        };
        const plain = harness({split, entry: 'crate::Plain'});
        const screen = harness({split, entry: 'crate::App'});
        await flush();
        assert.equal(users, 2);
        assert.equal(plain.loaders(), 0);
        assert.equal(screen.loaders(), 1);
        assert.equal(plain.applications.length, 0);
        const close = async h => {
            h.controller.abort();
            await assert.rejects(h.pending, {name: 'AbortError'});
        };
        if (cancel !== 'screen') await close(plain);
        if (cancel !== 'plain') await close(screen);
        assert.equal(aborted, cancel === 'both');
        gate.resolve();
        await flush();
        for (let i = 0; i < 5; i++) await screen.frame();
        if (cancel === 'screen') await plain.pending;
        if (cancel === 'plain') await screen.pending;
        assert.equal(plain.applications.length, cancel === 'screen' ? 1 : 0);
        assert.equal(screen.applications.length, cancel === 'plain' ? 1 : 0);
        assert.equal(users, 0);
    }
});

test('the static preview stays until the loader publishes and is retired once', async () => {
    let removed = 0;
    const h = harness({loaderReady: false, preview: {remove() { removed++; }}});
    await flush();
    await h.frame();
    assert.equal(removed, 0);
    assert.deepEqual(h.phases, []);
    h.publishLoader();
    await h.frame();
    assert.equal(removed, 1);
    assert.ok(h.phases.includes('downloading'));
    for (let i = 0; i < 5; i++) await h.frame();
    await h.pending;
    assert.equal(removed, 1);
});

test('a cancel queued at mount completion reaches cancelled, then retries without publishing the retired app', async () => {
    const h = harness({cancelOnFirstMount: true});
    await flush(); assert.equal(h.phases.at(-1), 'preparing');
    await h.frame();
    assert.equal(h.phases.at(-1), 'cancelled');
    assert.equal(h.applications[0].isClosed, true);
    assert.equal(h.applications[0].reveals, 0);
    assert.equal(h.applications[0].publishes, 0);
    assert.equal(h.exits(), 0);
    h.request('retry'); await h.frame();
    for (let i = 0; i < 4 && h.phases.at(-1) !== 'active'; i++) await h.frame();
    const mounted = await h.pending;
    assert.equal(h.phases.at(-1), 'active');
    assert.equal(h.applications.length, 2);
    assert.deepEqual(h.applications.map(app => app.data), [[7], [7]]);
    assert.equal(h.applications[1].publishes, 1);
    assert.equal(h.loaderClosed(), true);
    assert.equal(h.retired(), 2);
    mounted.close(); await mounted.closed;
});

test('viewport readiness resumes mounting without exiting the loader onto a paused application', async () => {
    const h = harness({mounting: true}); await flush();
    await h.frame(); await h.frame();
    assert.equal(h.phases.at(-1), 'preparing');
    assert.equal(h.applications[0].reveals, 1, 'the first viewport must release deferred mounting');
    assert.equal(h.exits(), 0, 'keep the active loader until the application clock can advance');
    assert.equal(h.applications[0].publishes, 0);
    let finished = false; h.pending.then(() => { finished = true; });
    await flush(); assert.equal(finished, false);
    h.applications[0].finish(); await flush();
    assert.equal(h.phases.at(-1), 'ready');
    assert.equal(h.exits(), 0);
    await h.frame();
    assert.equal(h.phases.at(-1), 'revealing');
    assert.equal(h.exits(), 1);
    assert.equal(h.applications[0].publishes, 0, 'input waits for loader exit');
    await h.frame();
    await h.pending;
    assert.equal(h.phases.at(-1), 'active');
    assert.equal(h.applications[0].publishes, 1);
});

test('first-viewport exit releases input while animation publication and init still wait for full mount', async () => {
    const h = harness({loaderExit: 'first_viewport', mounting: true, ready: false, exitComplete: false});
    await flush(); await h.frame();
    assert.equal(h.phases.at(-1), 'preparing');
    assert.equal(h.exits(), 0, 'unsettled native content cannot start exit');
    h.setReady(true); await h.frame();
    assert.equal(h.phases.at(-1), 'ready');
    await h.frame();
    assert.equal(h.exits(), 1);
    assert.equal(h.phases.at(-1), 'revealing');
    assert.equal(h.loaderHidden(), false, 'authored exit must finish before hiding the loader slot');
    assert.equal(h.exitedLoaders.size, 0);
    assert.equal(h.applications[0].inputEnabled, false);
    let finished = false; h.pending.then(() => { finished = true; });
    h.setExitComplete(true); await h.frame();
    assert.equal(h.loaderHidden(), true, 'even a loader without a fade ends before the full mount');
    assert.deepEqual([...h.exitedLoaders], [1]);
    assert.equal(h.loaderClosed(), false);
    assert.equal(h.applications[0].inputEnabled, true);
    assert.equal(finished, false);
    assert.equal(h.applications[0].publishes, 0);
    h.applications[0].finish(); await flush();
    const mounted = await h.pending;
    assert.equal(h.applications[0].publishes, 1);
    assert.equal(h.phases.at(-1), 'active');
    mounted.close(); await mounted.closed;
});

for (const exited of [false, true]) test(`first-viewport failure ${exited ? 'after' : 'during'} exit restores a visible loader and retries`, async () => {
    const h = harness({loaderExit: 'first_viewport', mounting: true, exitComplete: exited});
    await flush(); await h.frame(); await h.frame(); await h.frame();
    assert.equal(h.exits(), 1);
    assert.equal(h.loaderHidden(), exited);
    h.applications[0].fail(new Error('late mount failure')); await flush();
    assert.equal(h.phases.at(-1), 'failed');
    assert.equal(h.loaders(), 2);
    assert.equal(h.loaderHidden(), false);
    assert.equal(h.applications[0].isClosed, true);
    assert.equal(h.applications[0].publishes, 0);
    h.request('retry'); await h.frame();
    assert.equal(h.applications.length, 2);
    h.setExitComplete(true); h.applications[1].finish();
    for (let i = 0; i < 4 && h.phases.at(-1) !== 'active'; i++) await h.frame();
    const mounted = await h.pending;
    assert.equal(h.phases.at(-1), 'active');
    assert.equal(h.applications[1].publishes, 1);
    mounted.close(); await mounted.closed;
});

test('abort after first-viewport loader exit closes the interactive app without starting animations', async () => {
    const h = harness({loaderExit: 'first_viewport', mounting: true});
    await flush(); await h.frame(); await h.frame(); await h.frame();
    assert.equal(h.loaderHidden(), true);
    assert.equal(h.applications[0].inputEnabled, true);
    h.controller.abort(); await assert.rejects(h.pending, {name: 'AbortError'});
    assert.equal(h.applications[0].isClosed, true);
    assert.equal(h.applications[0].publishes, 0);
});

test('failure during remaining mounts keeps the existing loader for error and retry', async () => {
    const h = harness({mounting: true, exitComplete: false}); await flush(); await h.frame();
    assert.equal(h.phases.at(-1), 'preparing');
    h.applications[0].fail(new Error('late mount failure')); await flush();
    assert.equal(h.phases.at(-1), 'failed');
    assert.equal(h.loaders(), 1, 'the loader has not exited while the main app is still mounting');
    assert.equal(h.exits(), 0);
    assert.equal(h.applications[0].isClosed, true);
    assert.equal(h.applications[0].publishes, 0);
    h.controller.abort(); await assert.rejects(h.pending, {name: 'AbortError'});
});

test('abort during remaining mounts cancels the wait without exposing the paused application', async () => {
    const h = harness({mounting: true}); await flush(); await h.frame(); await h.frame();
    assert.equal(h.exits(), 0);
    h.controller.abort(); await assert.rejects(h.pending, {name: 'AbortError'});
    assert.equal(h.applications[0].isClosed, true);
    assert.equal(h.applications[0].publishes, 0);
});

test('a late mount failure retries with the active loader and publishes only the replacement application', async () => {
    const h = harness({mounting: true}); await flush(); await h.frame(); await h.frame();
    h.applications[0].fail(new Error('late mount failure')); await flush();
    assert.equal(h.phases.at(-1), 'failed');
    h.request('retry'); await h.frame();
    assert.equal(h.applications.length, 2);
    h.applications[1].finish();
    for (let i = 0; i < 4 && h.phases.at(-1) !== 'active'; i++) await h.frame();
    const mounted = await h.pending;
    assert.equal(h.phases.at(-1), 'active');
    assert.equal(h.loaders(), 1);
    assert.equal(h.applications[0].publishes, 0);
    assert.equal(h.applications[1].publishes, 1);
    assert.equal(h.retired(), 2);
    mounted.close(); await mounted.closed;
});

test('attempt cancellation breaks a stalled readiness/reveal loop', async () => {
    const h = harness({ready: false}); await flush(); await h.frame();
    assert.equal(h.phases.at(-1), 'preparing');
    h.request('cancel'); await h.frame();
    assert.equal(h.phases.at(-1), 'cancelled');
    assert.equal(h.applications[0].isClosed, true);
    h.controller.abort(); await assert.rejects(h.pending, {name: 'AbortError'});
});

for (const atExit of [false, true]) test(`outer abort settles without another animation frame ${atExit ? 'during exit' : 'before reveal'}`, async () => {
    const h = harness({exitComplete: false}); await flush();
    if (atExit) { await h.frame(); await h.frame(); assert.equal(h.phases.at(-1), 'revealing'); }
    h.controller.abort();
    await assert.rejects(h.pending, {name: 'AbortError'});
    assert.equal(h.loaderClosed(), true);
    assert.equal(h.applications[0].isClosed, true);
    assert.equal(h.applications[0].publishes, 0);
    assert.equal(h.retired(), 1);
});

test('closing a view during async installation never mounts it when the shared install finishes', async () => {
    let finish;
    const installation = new Promise(resolve => { finish = resolve; });
    const observers = new Set();
    const adapter = {
        load: () => installation,
        observe(callback) { observers.add(callback); return () => observers.delete(callback); },
        state: {phase: 'installing'},
    };
    const retired = harness({splitAdapter: adapter});
    await flush();
    for (const observer of observers) observer(adapter.state);
    assert.equal(retired.phases.at(-1), 'preparing');
    retired.controller.abort();
    await assert.rejects(retired.pending, {name: 'AbortError'});
    assert.equal(retired.loaderClosed(), true);
    assert.equal(retired.retired(), 1);
    assert.equal(observers.size, 0);
    const phasesAtClose = [...retired.phases];

    // A later view can wait for the same uncancellable installation.
    const live = harness({splitAdapter: adapter});
    await flush();
    assert.equal(live.applications.length, 0);
    finish();
    await flush();
    for (let i = 0; i < 4 && live.phases.at(-1) !== 'active'; i++) await live.frame();
    const mounted = await live.pending;
    assert.equal(live.phases.at(-1), 'active');
    assert.equal(live.applications.length, 1);
    assert.equal(retired.applications.length, 0);
    assert.deepEqual(retired.phases, phasesAtClose);
    assert.equal(observers.size, 0);
    mounted.close(); await mounted.closed;
});

test('readiness follows the single preflight deadline before the authored exit', async () => {
    const h = harness({loaderExit: 'first_viewport', loaderPrepBeforeExitMs: 600, loaderPrepHeadroomMs: 10, nearby: true});
    await flush(); await h.frame(); await h.advance(25);
    assert.equal(h.applications[0].clockHeld, true);
    assert.equal(h.phases.at(-1), 'preparing');
    assert.ok(!h.phases.includes('ready'));
    assert.deepEqual(h.exitDeadlines, []);
    await h.frame(); await h.advance(200); await h.frame(); await h.advance(399);
    assert.equal(h.phases.at(-1), 'preparing');
    assert.ok(!h.phases.includes('ready'));
    assert.equal(h.exits(), 0);
    assert.equal(h.applications[0].clockHeld, true);
    await h.advance(1);
    assert.deepEqual(h.exitDeadlines, [625, 625, 0]);
    assert.deepEqual(h.phases.slice(-2), ['ready', 'revealing']);
    assert.equal(h.exits(), 1);
    assert.deepEqual(h.applications[0].clockReleases, [625]);
    await h.frame();
    assert.equal(h.applications[0].inputEnabled, false, 'post-exit headroom has its own deadline');
    await h.advance(10); await h.pending;
    assert.equal(h.applications[0].inputEnabled, true);
});

test('finishing nearby work or hiding the document ends preparation before the deadline', async () => {
    for (const hidden of [false, true]) {
        const h = harness({loaderExit: 'first_viewport', loaderPrepBeforeExitMs: 600, nearby: true});
        await flush(); await h.frame(); await h.frame();
        if (hidden) h.setHidden(true); else h.setNearby(false);
        await h.advance(50);
        await h.frame();
        assert.equal(h.exits(), 1);
        assert.deepEqual(h.applications[0].clockReleases, [50]);
        assert.equal(h.exitDeadlines[0], 600);
        assert.equal(h.exitDeadlines.at(-1), 0);
        await h.frame(); await h.pending;
    }
});

test('a failure or cancellation during preparation clears the deadline and keeps the active loader', async () => {
    for (const phase of ['failed', 'cancelled']) {
        const h = harness({loaderExit: 'first_viewport', loaderPrepBeforeExitMs: 600, nearby: true, mounting: true});
        await flush(); await h.frame(); await h.frame();
        if (phase === 'failed') { h.applications[0].fail(new Error('mount failed')); await flush(); }
        else { h.request('cancel'); await h.frame(); }
        assert.equal(h.phases.at(-1), phase);
        assert.deepEqual(h.exitDeadlines, [600, 0]);
        assert.deepEqual(h.applications[0].clockReleases, []);
        assert.equal(h.exits(), 0);
        assert.equal(h.loaders(), 1);
        assert.equal(h.applications[0].inputEnabled, false);
        h.controller.abort(); await assert.rejects(h.pending, {name: 'AbortError'});
    }
});

test('loader headroom starts at authored exit completion and expires without another refresh', async () => {
    const h = harness({loaderExit: 'first_viewport', loaderPrepHeadroomMs: 200, nearby: true, exitComplete: false});
    await flush(); await h.frame(); await h.frame();
    await h.advance(500);
    h.setExitComplete(true); await h.frame();
    await h.advance(199); assert.equal(h.applications[0].inputEnabled, false);
    await h.advance(1); await h.pending;
    assert.equal(h.applications[0].inputEnabled, true);
});

test('finishing nearby mounts releases input early while distant mounts remain', async () => {
    const h = harness({loaderExit: 'first_viewport', loaderPrepHeadroomMs: 200, nearby: true, mounting: true});
    await flush(); await h.frame(); await h.frame(); await h.frame();
    assert.equal(h.applications[0].inputEnabled, false);
    h.setNearby(false); await h.frame();
    assert.equal(h.applications[0].inputEnabled, true);
    assert.equal(h.phases.at(-1), 'revealing');
    h.applications[0].finish(); await h.pending;
});

test('no extra refresh is required with no nearby work, a zero cap, or full_mount', async () => {
    for (const [loaderExit, loaderPrepHeadroomMs, nearby, loaderPrepBeforeExitMs] of [
        ['first_viewport', 200, false], ['first_viewport', 0, true], ['first_viewport', 0, true, 0],
        ['full_mount', 200, true, 600],
    ]) {
        const h = harness({loaderExit, loaderPrepHeadroomMs, nearby, loaderPrepBeforeExitMs});
        await flush(); await h.frame(); await h.frame(); await h.frame();
        assert.deepEqual(h.exitDeadlines, []);
        assert.equal(h.applications[0].clockHeld, false);
        assert.deepEqual(h.applications[0].clockReleases, []);
        assert.equal(h.applications[0].inputEnabled, true);
        await h.pending;
    }
});

test('aborting during headroom retires the held app without releasing input', async () => {
    const h = harness({loaderExit: 'first_viewport', loaderPrepHeadroomMs: 200, nearby: true, mounting: true});
    await flush(); await h.frame(); await h.frame(); await h.frame();
    h.controller.abort(); await assert.rejects(h.pending, {name: 'AbortError'});
    await h.advance(200); assert.equal(h.applications[0].inputEnabled, false);
    assert.equal(h.applications[0].isClosed, true);
});

function standalone(options = {}) {
    return harness({documentRouting: true, loaderExit: 'first_viewport', loaderPrepBeforeExitMs: 600,
        preview: {remove() {}}, loaderReady: false, ...options});
}

test('only visible standalone pages with a default preview and covered preparation prime the request', async () => {
    for (const options of [{}, {hidden: true}, {documentRouting: false}, {preview: undefined},
        {loaderExit: 'full_mount'}, {loaderPrepBeforeExitMs: 0}, {legacy: true}]) {
        let primes = 0, loads = 0;
        const h = standalone({...options, splitAdapter: {
            prime: options.legacy ? undefined : () => primes++,
            load: async () => { loads++; }, observe: () => () => {},
        }});
        if (options.hidden) h.setHidden(true);
        await flush(); await h.frame();
        assert.equal(primes, Object.keys(options).length ? 0 : 1);
        assert.equal(loads, 0);
        assert.deepEqual(h.phases, []);
        h.setHidden(false); h.publishLoader();
        for (let i = 0; i < 5; i++) await h.frame();
        await h.pending;
        assert.equal(loads, 1);
        assert.equal(h.retired(), 1);
        assert.equal(h.phases.at(-1), 'active');
    }
});

test('aborting the split import cannot prime a late module or initialize the loader', async () => {
    let resolve, acquired = 0;
    const split = new Promise(done => { resolve = done; });
    const h = standalone({split});
    h.controller.abort();
    await assert.rejects(h.pending, {name: 'AbortError'});
    resolve({loader: {prime() {}}, acquire() { acquired++; }});
    await flush();
    assert.equal(acquired, 0);
    assert.equal(h.loaders(), 0);
});

test('loader setup failure and cancellation release only the departing view before publication', async () => {
    let owners = 0, cancelled = 0, loads = 0;
    const split = {
        loader: {prime() {}, load: async () => { loads++; }, observe: () => () => {}},
        acquire() {
            owners++;
            let released = false;
            return () => {
                if (!released && --owners === 0) cancelled++;
                released = true;
            };
        },
    };
    const live = standalone({split});
    const closed = standalone({split});
    const failed = standalone({split, loaderSetup: async () => { throw new Error('renderer setup failed'); }});
    await assert.rejects(failed.pending, /renderer setup failed/);
    assert.equal(owners, 2);
    closed.controller.abort();
    await assert.rejects(closed.pending, {name: 'AbortError'});
    assert.equal(owners, 1);
    assert.equal(cancelled, 0);
    assert.equal(loads, 0);
    live.publishLoader();
    for (let i = 0; i < 5; i++) await live.frame();
    await live.pending;
    assert.equal(loads, 1);
    assert.equal(owners, 0);
    assert.equal(cancelled, 1);
});

test('retry starts at zero despite synchronous replay of the previous transfer', async () => {
    for (const phase of ['cancelled', 'error']) {
        let first = true;
        const h = harness({splitAdapter: {
            observe(callback) {
                callback({phase: first ? 'downloading' : phase, received: 27, total: 50});
                return () => {};
            },
            async load() {
                if (first) { first = false; throw new Error('transfer interrupted'); }
            },
        }});
        await flush();
        assert.equal(h.phases.at(-1), 'failed');
        assert.equal(h.updates.at(-1).received, 27);
        h.request('retry');
        for (let i = 0; i < 6; i++) await h.frame();
        await h.pending;
        assert.deepEqual(h.updates.filter(row => row.attempt === 1 && row.phase === 'downloading'), [
            {phase: 'downloading', received: 0, total: undefined, attempt: 1, mount: undefined},
        ]);
    }
});
