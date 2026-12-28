import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';
import {transformSync} from 'esbuild';

function moduleFrom(source, globals = {}) {
    const module = {exports: {}};
    vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code,
        {module, exports: module.exports, ...globals});
    return module.exports;
}
const {abortable} = moduleFrom(readFileSync(new URL('../src/utils/abortable.ts', import.meta.url), 'utf8'));
const loading = readFileSync(new URL('../src/loading.ts', import.meta.url), 'utf8');
const entry = readFileSync(new URL('../src/index.ts', import.meta.url), 'utf8');
// Keep the public async boundary and real sharing/cancellation logic. Only
// module acquisition and application mounting are replaced with controlled I/O.
const source = entry.slice(entry.indexOf('type CartridgeLoad'), entry.indexOf('const nativeMessageOwners'))
    .replace('import(key)', 'importGlue(key)');
const deferred = () => { let resolve, reject; const promise = new Promise((a, b) => {resolve = a; reject = b;}); return {promise, resolve, reject}; };
const flush = async () => { for (let i = 0; i < 20; i++) await Promise.resolve(); };
function harness({importGate, installGate, loader = false, preview = false, hidden = false, config = {}, href = 'https://example.test/'} = {}) {
    const document = {hidden, baseURI: 'https://example.test/', querySelector: () => element,
        getElementById: () => ({textContent: JSON.stringify(config)})};
    const {readLoaderOptions} = moduleFrom(readFileSync(new URL('../src/utils/startup-options.ts', import.meta.url), 'utf8'), {document});
    const window = {location: new URL(href)};
    const {browserRouteLocation, literalRouteKey} = moduleFrom(readFileSync(new URL('../src/utils/route-location.ts', import.meta.url), 'utf8'), {URL, window});
    const {normalizePath} = moduleFrom(readFileSync(new URL('../src/utils/navigation.ts', import.meta.url), 'utf8'), {require: () => ({})});
    const {canOverlapLoaderRequests} = moduleFrom(loading, {document, require: () => ({})});
    class HTMLElement {
        constructor() { this.ownerDocument = document; }
        querySelector(selector) { return preview && selector === ':scope > [data-pax-default-loader]' ? {} : null; }
    }
    const element = new HTMLElement(), requests = [], mounts = [], loadingCalls = [];
    let imports = 0, installations = 0;
    const glue = {default: async () => { installations++; await installGate?.promise; },
        pax_set_shutdown_waker() {}, ...(loader ? {init_loading_screen() {}} : {})};
    const api = moduleFrom(source, {
        URL, URLSearchParams, Uint8Array, AbortController, abortable, HTMLElement, document, readLoaderOptions, canOverlapLoaderRequests,
        window, browserRouteLocation, literalRouteKey, normalizePath, hosts: new Set(), queueMicrotask,
        async importGlue() { imports++; await importGate?.promise; return glue; },
        fetch(_url, {signal}) { const result = deferred(); requests.push({...result, signal}); return result.promise; },
        createApplicationHost: () => ({initApplication: async options => { mounts.push(options); return options; }}),
        startLoadingApplication: async options => { loadingCalls.push(options); return options; },
    });
    return {api, element, requests, mounts, loadingCalls, imports: () => imports, installations: () => installations};
}

test('startup data is snapshotted at invocation before bootstrap and loader waits', async () => {
    for (const loader of [false, true]) {
        const h = harness({loader}), bytes = new Uint8Array([1, 2]);
        const pending = h.api.init_web({element: h.element, cartridgeUrl: '/app', startupData: bytes});
        bytes[0] = 9;
        await flush(); h.requests[0].resolve({ok: true});
        const options = await pending;
        bytes[1] = 8;
        assert.deepEqual([...options.startupData], [1, 2]);
        assert.notEqual(options.startupData, bytes);
        assert.equal(loader ? h.loadingCalls.length : h.mounts.length, 1);
    }
});

test('invalid public inputs reject before loading a cartridge', async () => {
    const h = harness();
    for (const options of [{startupData: []}, {startupData: new Uint8Array(65537)}, {entry: 42}, {loaderExit: true}, {loaderPrepHeadroomMs: -1}]) {
        await assert.rejects(h.api.init_web({element: h.element, cartridgeUrl: '/app', ...options}));
    }
    assert.equal(h.imports(), 0);
});

test('loader exit policy is resolved and snapshotted before asynchronous bootstrap', async () => {
    const config = {loader_exit: 'first_viewport', loader_prep_headroom_ms: 87};
    const h = harness({loader: true, config});
    const pending = h.api.init_web({element: h.element, cartridgeUrl: '/app'});
    config.loader_exit = 'full_mount';
    config.loader_prep_headroom_ms = 0;
    await flush(); h.requests[0].resolve({ok: true});
    assert.equal((await pending).loaderExit, 'first_viewport');
    assert.equal((await pending).loaderPrepHeadroomMs, 87);
    assert.equal((await h.api.init_web({element: h.element, cartridgeUrl: '/app', loaderExit: 'full_mount'})).loaderExit, 'full_mount');
});

test('only the initial document route can opt into pre-exit preparation', async () => {
    const route = {before_exit_ms: 540, after_exit_ms: 0};
    const config = {loader_exit: 'first_viewport', loader_prep_by_route: {'/films': route}};
    const h = harness({loader: true, config, href: 'https://example.test/demo/?pax_route=/%2566ilms/%3Fq=1%23new'});
    const init = options => h.api.init_web({element: h.element, cartridgeUrl: '/app', ...options});
    const pending = init({documentRouting: true});
    route.before_exit_ms = 10;
    await flush(); h.requests[0].resolve({ok: true});
    assert.equal((await pending).loaderPrepBeforeExitMs, 540);
    assert.equal((await pending).loaderPrepHeadroomMs, 0);
    assert.equal((await init({})).loaderPrepBeforeExitMs, 0);
    const override = await init({documentRouting: true, loaderPrepHeadroomMs: 40});
    assert.equal(override.loaderPrepBeforeExitMs, 0);
    assert.equal(override.loaderPrepHeadroomMs, 40);
});

function previewLoad(options = {}) {
    const config = {loader_exit: 'first_viewport',
        loader_prep_by_route: {'/': {before_exit_ms: 400, after_exit_ms: 0}}};
    const importGate = deferred();
    const h = harness({importGate, config, loader: true, preview: true, ...options});
    const start = overrides => h.api.init_web({element: h.element, cartridgeUrl: '/app', documentRouting: true, ...overrides});
    return {...h, importGate, start};
}

test('only visible standalone previews with route preparation fetch during import', async () => {
    for (const [options, overrides] of [[{preview: false}], [{hidden: true}], [{config: {}}],
        [{}, {documentRouting: false}], [{}, {loaderExit: 'full_mount'}], [{}, {loaderPrepHeadroomMs: 0}]]) {
        const h = previewLoad(options), pending = h.start(overrides);
        await flush();
        assert.equal(h.imports(), 1);
        assert.equal(h.requests.length, 0);
        h.importGate.resolve(); await flush();
        h.requests[0].resolve({ok: true});
        await pending;
    }
});

test('discarding a preview in the initiating turn starts neither import nor bootstrap', async () => {
    const h = previewLoad(), controller = new AbortController();
    const pending = h.start({signal: controller.signal});
    controller.abort();
    await assert.rejects(pending, {name: 'AbortError'});
    h.importGate.resolve(); await flush();
    assert.equal(h.imports(), 0);
    assert.equal(h.requests.length, 0);
    assert.equal(h.installations(), 0);
});

test('an early bootstrap is shared and waits for glue even when the bytes arrive first', async () => {
    const h = previewLoad(), controller = new AbortController();
    const first = h.start({signal: controller.signal}), second = h.start();
    await flush();
    assert.equal(h.imports(), 1);
    assert.equal(h.requests.length, 1);
    h.requests[0].resolve({ok: true});
    controller.abort();
    await assert.rejects(first, {name: 'AbortError'});
    assert.equal(h.requests[0].signal.aborted, false);
    assert.equal(h.installations(), 0);
    h.importGate.resolve(); await second;
    assert.equal(h.installations(), 1);
    assert.equal(h.loadingCalls.length, 1);
});

test('closing the last preview after headers cancels the body and prevents a late install', async () => {
    const h = previewLoad(), controller = new AbortController();
    const first = h.start({signal: controller.signal});
    await flush();
    h.requests[0].resolve({ok: true}); await flush();
    controller.abort(); await assert.rejects(first, {name: 'AbortError'});
    assert.equal(h.requests[0].signal.aborted, true);
    const retry = h.start(); await flush();
    assert.equal(h.requests.length, 1);
    h.importGate.resolve(); await flush();
    assert.equal(h.installations(), 0);
    h.requests[1].resolve({ok: true}); await retry;
    assert.equal(h.installations(), 1);
});

test('glue failure aborts the early fetch and HTTP failure cannot initialize late glue', async () => {
    const h = previewLoad(), pending = h.start();
    await flush();
    h.importGate.reject(new Error('glue unavailable'));
    await assert.rejects(pending, /glue unavailable/);
    assert.equal(h.requests[0].signal.aborted, true);
    h.requests[0].reject(h.requests[0].signal.reason);

    const failed = previewLoad(), attempt = failed.start();
    await flush();
    failed.requests[0].resolve({ok: false, status: 404});
    await assert.rejects(attempt, /HTTP 404/);
    failed.importGate.resolve(); await flush();
    assert.equal(failed.installations(), 0);
    const retry = failed.start(); await flush();
    failed.requests[1].resolve({ok: true}); await retry;
    assert.equal(failed.installations(), 1);
});

test('abort while importing detaches immediately and never starts the fetch', async () => {
    const gate = deferred(), h = harness({importGate: gate}), controller = new AbortController();
    const pending = h.api.init_web({element: h.element, cartridgeUrl: '/app', signal: controller.signal});
    await flush(); controller.abort();
    await assert.rejects(pending, {name: 'AbortError'});
    gate.resolve(); await flush();
    assert.equal(h.requests.length, 0);
    assert.equal(h.mounts.length, 0);
});

test('cancelling one caller preserves the shared bootstrap for a live caller', async () => {
    const h = harness(), controller = new AbortController();
    const left = h.api.init_web({element: h.element, cartridgeUrl: '/app', signal: controller.signal});
    const right = h.api.init_web({element: h.element, cartridgeUrl: '/app'});
    await flush();
    assert.equal(h.requests.length, 1);
    controller.abort(); await assert.rejects(left, {name: 'AbortError'});
    assert.equal(h.requests[0].signal.aborted, false);
    h.requests[0].resolve({ok: true}); await right;
    await h.api.init_web({element: h.element, cartridgeUrl: '/app'});
    assert.equal(h.requests.length, 1);
    assert.equal(h.installations(), 1);
    assert.equal(h.mounts.length, 2);
});

test('last caller aborts the fetch; immediate retry waits for abandoned work to settle', async () => {
    const h = harness(), controller = new AbortController();
    const pending = h.api.init_web({element: h.element, cartridgeUrl: '/app', signal: controller.signal});
    await flush(); controller.abort(); await assert.rejects(pending, {name: 'AbortError'});
    assert.equal(h.requests[0].signal.aborted, true);
    const retry = h.api.init_web({element: h.element, cartridgeUrl: '/app'});
    await flush(); assert.equal(h.requests.length, 1);
    h.requests[0].reject(h.requests[0].signal.reason);
    await flush(); assert.equal(h.requests.length, 2);
    h.requests[1].resolve({ok: true}); await retry;
    assert.equal(h.installations(), 1);
});

test('abandoned installation may finish and is reused without concurrent initialization', async () => {
    const gate = deferred(), h = harness({installGate: gate}), controller = new AbortController();
    const pending = h.api.init_web({element: h.element, cartridgeUrl: '/app', signal: controller.signal});
    await flush(); h.requests[0].resolve({ok: true}); await flush();
    assert.equal(h.installations(), 1);
    controller.abort(); await assert.rejects(pending, {name: 'AbortError'});
    const retry = h.api.init_web({element: h.element, cartridgeUrl: '/app'});
    await flush(); assert.equal(h.installations(), 1); assert.equal(h.mounts.length, 0);
    gate.resolve(); await retry;
    assert.equal(h.installations(), 1); assert.equal(h.requests.length, 1); assert.equal(h.mounts.length, 1);
});

test('legacy mount retains standalone defaults while init_web keeps embedding defaults', async () => {
    const h = harness();
    const pending = h.api.mount('#app', '/app');
    await flush(); h.requests[0].resolve({ok: true});
    const legacy = await pending;
    assert.equal(legacy.pageScroll, true); assert.equal(legacy.documentRouting, true);
    const embedded = await h.api.init_web({element: h.element, cartridgeUrl: '/app'});
    assert.equal(embedded.pageScroll, undefined); assert.equal(embedded.documentRouting, undefined);
});

test('the generated page keeps cached history alive and aborts a discarded document during startup', async () => {
    const html = readFileSync(new URL('../public/index.html', import.meta.url), 'utf8');
    const script = [...html.matchAll(/<script>([\s\S]*?)<\/script>/g)]
        .map(match => match[1]).find(script => script.includes('window.Pax.init_web'));
    const listeners = new EventTarget(), errors = [], pending = deferred();
    let options;
    vm.runInNewContext(script, {
        window: {Pax: {init_web: request => { options = request; return pending.promise; }}},
        document: {baseURI: 'https://example.test/', getElementById: () => ({})},
        addEventListener: listeners.addEventListener.bind(listeners), URL, AbortController,
        console: {error: (...args) => errors.push(args)},
    });
    assert.equal(options.pageScroll, true, 'the generated standalone page enables document scrolling');
    const {signal} = options;
    const hide = persisted => listeners.dispatchEvent(Object.assign(new Event('pagehide'), {persisted}));
    hide(true);
    assert.equal(signal.aborted, false);
    hide(false);
    assert.equal(signal.aborted, true);
    pending.reject(signal.reason);
    await flush();
    assert.deepEqual(errors, []);
});
