import test from 'node:test';
import assert from 'node:assert/strict';
import {createSplitLoader} from '../src/utils/split-loader.js';

const minimal = Uint8Array.of(0, 97, 115, 109, 1, 0, 0, 0);
const instantiate = WebAssembly.instantiate;
const Instance = WebAssembly.Instance;
function deferred() {
    let resolve;
    const promise = new Promise(done => { resolve = done; });
    return {promise, resolve};
}
function fixture(bytes = minimal, imports = {}) {
    let requests = 0;
    const loader = createSplitLoader({
        url: 'fixture', getImports: () => imports,
        fetcher: async () => { requests++; return new Response(bytes); },
    });
    return {loader, requests: () => requests};
}
function delayInstallation(t) {
    const started = deferred(), finish = deferred();
    let calls = 0;
    t.mock.method(WebAssembly, 'instantiate', async (module, imports) => {
        assert.ok(module instanceof WebAssembly.Module);
        calls++;
        started.resolve();
        await finish.promise;
        return instantiate(module, imports);
    });
    return {started: started.promise, finish: finish.resolve, calls: () => calls};
}

test('uses asynchronous instantiation, never the size-limited synchronous constructor', async t => {
    t.mock.method(WebAssembly, 'Instance', function () {
        throw new RangeError('synchronous instantiation is not allowed');
    });
    const {loader} = fixture();
    assert.ok(await loader.load() instanceof Instance);
    assert.equal(loader.state.phase, 'ready');
});

test('loads an application payload larger than the browser synchronous limit', async () => {
    // A custom section makes this a valid >8 MiB module without expensive code.
    const payload = new Uint8Array(8 * 1024 * 1024 + 1);
    payload.set([1, 120]); // one-byte custom-section name: "x"
    let size = payload.length;
    const leb = [];
    do { const byte = size & 127; size >>>= 7; leb.push(byte | (size ? 128 : 0)); } while (size);
    const bytes = new Uint8Array(minimal.length + 1 + leb.length + payload.length);
    bytes.set(minimal);
    bytes.set([0, ...leb], minimal.length);
    bytes.set(payload, minimal.length + 1 + leb.length);
    const {loader} = fixture(bytes);
    assert.ok(await loader.load() instanceof Instance);
    assert.equal(loader.state.received, bytes.length);
    assert.equal(loader.state.phase, 'ready');
});

test('cancellation during installation preserves a single shared, reusable result', async t => {
    const installation = delayInstallation(t);
    const {loader, requests} = fixture();
    const phases = [];
    loader.observe(state => phases.push(state.phase));
    const original = loader.load();
    await installation.started;
    loader.cancel();
    // A replacement view must join the in-flight install, not install twice.
    const replacement = loader.load();
    assert.equal(replacement, original);
    assert.equal(loader.state.phase, 'installing');
    installation.finish();
    const [first, second] = await Promise.all([original, replacement]);
    assert.equal(first, second);
    assert.equal(await loader.load(), first);
    assert.equal(requests(), 1);
    assert.equal(installation.calls(), 1);
    assert.equal(loader.state.phase, 'ready');
    assert.ok(!phases.includes('cancelled'));
});

test('cancellation cannot hide a trapping install or allow another write to shared memory', async t => {
    const installation = delayInstallation(t);
    const memory = new WebAssembly.Memory({initial: 1});
    // Import env.memory, initialize byte 0 to 42, then trap in the start function.
    const trap = Uint8Array.from([
        ...minimal, 1, 4, 1, 96, 0, 0,
        2, 15, 1, 3, 101, 110, 118, 6, 109, 101, 109, 111, 114, 121, 2, 0, 1,
        3, 2, 1, 0, 8, 1, 0, 10, 5, 1, 3, 0, 0, 11,
        11, 7, 1, 0, 65, 0, 11, 1, 42,
    ]);
    const {loader, requests} = fixture(trap, {env: {memory}});
    const pending = loader.load();
    const rejected = assert.rejects(pending, error => {
        assert.match(error.message, /recreate the runtime/);
        assert.ok(error.cause instanceof WebAssembly.RuntimeError);
        return true;
    });
    await installation.started;
    loader.cancel();
    assert.equal(loader.load(), pending);
    installation.finish();
    await rejected;
    assert.equal(new Uint8Array(memory.buffer)[0], 42);
    assert.equal(loader.state.phase, 'error');
    assert.equal(loader.state.failedPhase, 'installing');
    assert.equal(loader.state.retryable, false);
    new Uint8Array(memory.buffer)[0] = 7;
    await assert.rejects(loader.load(), /recreate the runtime/);
    assert.equal(new Uint8Array(memory.buffer)[0], 7);
    assert.equal(requests(), 1);
    assert.equal(installation.calls(), 1);
});

test('each Rust callback settles exactly once after a delayed installation', async t => {
    const installation = delayInstallation(t);
    const {loader} = fixture();
    const calls = [], completed = deferred();
    const callback = loader.callback(() => ({get: index => (data, success) => {
        calls.push([index, data, success]);
        if (calls.length === 2) completed.resolve();
    }}));
    callback(2, 4);
    await installation.started;
    loader.cancel();
    callback(3, 5);
    assert.deepEqual(calls, []);
    installation.finish();
    await completed.promise;
    assert.deepEqual(calls, [[2, 4, true], [3, 5, true]]);
    assert.equal(installation.calls(), 1);
});

test('priming starts one timed request without reading, notifying observers or installing', async t => {
    let now = 10, calls = 0;
    t.mock.method(performance, 'now', () => now);
    const response = new Response(minimal);
    const loader = createSplitLoader({
        url: 'fixture', decodedSize: minimal.length, getImports: () => ({}),
        fetcher: async () => { calls++; return response; },
    });
    const events = [];
    loader.observe(state => events.push(state));
    loader.prime(); loader.prime();
    await Promise.resolve();
    assert.equal(calls, 1);
    assert.equal(response.bodyUsed, false);
    assert.deepEqual(events, []);
    now = 80;
    const first = loader.load();
    loader.prime();
    assert.equal(loader.load(), first);
    const result = await first;
    assert.equal(response.bodyUsed, true);
    assert.equal(loader.state.received, minimal.length);
    assert.equal(loader.state.total, minimal.length);
    assert.equal(loader.state.elapsedMs, 70);
    assert.equal(loader.state.phase, 'ready');
    assert.ok(events.every(state => state.started === 10));
    loader.prime();
    assert.equal(await loader.load(), result);
    assert.equal(calls, 1);
});

test('early request failures wait for load and only a retry starts a second request', async () => {
    for (const failure of ['network', 'status', 'size']) {
        let calls = 0;
        const loader = createSplitLoader({
            url: 'fixture', decodedSize: minimal.length, getImports: () => ({}),
            fetcher: () => {
                if (++calls > 1) return new Response(minimal);
                if (failure === 'network') throw new Error('network error');
                if (failure === 'status') return new Response('unavailable', {status: 503});
                return new Response(Uint8Array.from([...minimal, 0, 1, 0]));
            },
        });
        loader.prime();
        await new Promise(resolve => setImmediate(resolve));
        assert.equal(loader.state, undefined);
        await assert.rejects(loader.load(), /network error|HTTP 503|size mismatch/);
        assert.equal(loader.state.retryable, true);
        assert.equal(calls, 1);
        await loader.load();
        assert.equal(calls, 2);
    }
});

test('cancellation drops an unread response and aborts an adopted request before retry', async () => {
    const signals = [];
    const loader = createSplitLoader({
        url: 'fixture', getImports: () => ({}),
        fetcher: async (_, {signal}) => {
            signals.push(signal);
            if (signals.length !== 2) return new Response(minimal);
            return new Promise((_, reject) => signal.addEventListener('abort', () => reject(signal.reason)));
        },
    });
    loader.prime(); loader.cancel();
    await Promise.resolve();
    assert.equal(signals.length, 0);
    loader.prime(); await Promise.resolve(); loader.cancel();
    assert.equal(signals[0].aborted, true);
    loader.prime();
    const loading = loader.load();
    await Promise.resolve();
    loader.cancel();
    await assert.rejects(loading, {name: 'AbortError'});
    assert.equal(signals[1].aborted, true);
    await loader.load();
    assert.equal(signals.length, 3);
    assert.equal(loader.state.phase, 'ready');
});

test('the paced loader preview still starts the request on load', async () => {
    const location = globalThis.location;
    try {
        globalThis.location = {search: '?pax_loader_ms=100'};
        const {loader, requests} = fixture();
        loader.prime();
        await Promise.resolve();
        assert.equal(requests(), 0);
        await loader.load();
        assert.equal(requests(), 1);
    } finally {
        if (location) globalThis.location = location;
        else delete globalThis.location;
    }
});
