import assert from 'node:assert/strict';
import test from 'node:test';
import {createSplitGraph} from '../src/utils/split-loader.js';

const wasm = Uint8Array.of(0, 97, 115, 109, 1, 0, 0, 0);
const response = () => new Response(wasm);

function setup(t, respond) {
  const calls = [], active = new Map();
  t.mock.method(globalThis, 'fetch', async (url, {signal}) => {
    const file = url.pathname.split('/').pop();
    calls.push(file);
    active.set(file, signal);
    return respond(file, signal);
  });
  const graph = createSplitGraph({
    a: ['split_pax_0.wasm', 8, ['shared']],
    b: ['split_pax_1.wasm', 8, ['shared']],
    shared: ['chunk_0.wasm', 8, []],
  }, () => ({}));
  return {graph, calls, active};
}

test('cross-route cancellation keeps an in-flight provider needed by another view', async t => {
  const gate = Promise.withResolvers();
  const {graph, calls, active} = setup(t, async file => {
    if (file === 'chunk_0.wasm') await gate.promise;
    return response();
  });
  graph.acquire('a');
  graph.acquire('b');
  const a = graph.load('a'), b = graph.load('b');
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(calls.length, 3);
  graph.release('a');
  assert.ok(active.get('split_pax_0.wasm').aborted);
  assert.ok(!active.get('chunk_0.wasm').aborted);
  gate.resolve();
  await assert.rejects(a, {name: 'AbortError'});
  await b;
  assert.deepEqual(graph.status('b'), {received: 16, total: 16, error: undefined});
  graph.release('b');
  graph.acquire('a');
  await graph.load('a');
  graph.release('a');
  assert.equal(calls.filter(f => f === 'chunk_0.wasm').length, 1);
  assert.equal(calls.filter(f => f === 'split_pax_0.wasm').length, 2);
});

test('a failed shared fetch retries without reinstalling a successful provider', async t => {
  let online = false;
  const {graph, calls} = setup(t, file =>
    file === 'chunk_0.wasm' && !online ? new Response('', {status: 503}) : response());
  graph.acquire('a');
  await assert.rejects(graph.load('a'), /503/);
  assert.equal(graph.status('a').error.retryable, true);
  graph.release('a');
  online = true;
  graph.acquire('a');
  await graph.load('a');
  graph.release('a');
  graph.acquire('b');
  await graph.load('b');
  graph.release('b');
  assert.equal(calls.filter(f => f === 'chunk_0.wasm').length, 2);
});

test('one route lease per view, even if the Rust wrapper coalesces callbacks', async t => {
  const {graph, calls} = setup(t, response);
  graph.acquire('a');
  graph.acquire('a');
  const first = graph.load('a');
  graph.release('a');
  await first;
  graph.release('a');
  assert.equal(calls.length, 2);
  assert.throws(() => graph.release('a'), /Unbalanced/);
});

test('serialized Rust waiters share one failed attempt until a new owner or Retry', async t => {
  let requests = 0;
  t.mock.method(globalThis, 'fetch', async () =>
    ++requests === 1 ? new Response('', {status: 503}) : response());
  const table = new Map();
  const graph = createSplitGraph({panel: ['split_pax_0.wasm', 8, []]},
    () => ({__wasm_split: {__indirect_function_table: table}}));
  const callback = graph.callback('panel');
  const invoke = i => new Promise(resolve => {
    table.set(i, (id, ok) => resolve([id, ok]));
    callback(i, i);
  });
  graph.acquire('panel');
  const first = invoke(1);
  graph.acquire('panel');
  graph.acquire('panel');
  assert.deepEqual(await first, [1, false]);
  assert.deepEqual(await invoke(2), [2, false]);
  assert.deepEqual(await invoke(3), [3, false]);
  assert.equal(requests, 1);
  graph.release('panel');
  graph.acquire('panel');
  assert.deepEqual(await invoke(4), [4, true]);
  assert.equal(requests, 2);
  for (let i = 0; i < 3; ++i) graph.release('panel');
});

test('route hints transfer without installing until a real selection takes over', async t => {
  const {graph, calls, active} = setup(t, () => new Response(wasm));
  graph.prime('a');
  await Promise.resolve();
  assert.deepEqual(calls.sort(), ['chunk_0.wasm', 'split_pax_0.wasm']);
  assert.equal(graph.get('a').loader.state, undefined);
  graph.acquire('b');
  assert.equal(active.get('split_pax_0.wasm').aborted, true);
  assert.equal(active.get('chunk_0.wasm').aborted, false);
  await graph.load('b');
  graph.release('b');
  assert.equal(calls.length, 3);
  assert.equal(graph.get('a').loader.state, undefined);
});

test('Back and an immediate return use a fresh attempt before cancellation settles', async t => {
  const {graph, calls} = setup(t, () => new Response(wasm));
  graph.acquire('a');
  const abandoned = graph.load('a');
  graph.release('a');
  graph.acquire('a');
  const next = graph.load('a');
  await assert.rejects(abandoned, {name: 'AbortError'});
  await next;
  assert.equal(graph.status('a').received, 16);
  assert.equal(graph.status('a').error, undefined);
  assert.equal(calls.length, 2);
  graph.release('a');
});

test('a redirected or closed document drops unused hints', async t => {
  const {graph, active} = setup(t, () => new Response(wasm));
  graph.prime('a');
  await Promise.resolve();
  graph.finishPrime();
  for (const signal of active.values()) assert.equal(signal.aborted, true);
  graph.acquire('a');
  await graph.load('a');
  graph.release('a');
});

test('a provider failure interrupts a stalled page and retry starts a new transfer',
    {timeout: 3000}, async t => {
  let offline = true;
  const {graph, calls, active} = setup(t, (file, signal) => {
    if (!offline) return response();
    if (file === 'chunk_0.wasm') return new Response('', {status: 503});
    return new Promise((_, reject) => {
      signal.addEventListener('abort', () => reject(signal.reason), {once: true});
    });
  });
  graph.acquire('a');
  await assert.rejects(graph.load('a'), /503/);
  assert.ok(active.get('split_pax_0.wasm').aborted);
  assert.ok(graph.status('a').error.retryable);
  offline = false;
  await graph.load('a');
  assert.equal(calls.length, 4);
  assert.equal(graph.status('a').received, 16);
  assert.equal(graph.status('a').error, undefined);
  graph.release('a');
});

test('a cancelled page stops waiting even when a sibling still needs the shared provider',
    {timeout: 3000}, async t => {
  const gate = Promise.withResolvers();
  const {graph, active} = setup(t, async file => {
    if (file === 'chunk_0.wasm') await gate.promise;
    return response();
  });
  graph.acquire('a');
  graph.acquire('b');
  const compiled = Promise.withResolvers();
  const off = graph.get('a').loader.observe(state => {
    if (state.phase === 'compiled') compiled.resolve();
  });
  const pending = graph.load('a');
  const other = graph.load('b');
  await compiled.promise;
  off();
  graph.release('a');
  await assert.rejects(pending, {name: 'AbortError'});
  assert.equal(active.get('chunk_0.wasm').aborted, false);
  gate.resolve();
  await other;
  graph.release('b');
});

test('a standalone screen counts its shared dependencies and preserves fatal install state', async t => {
  const {graph} = setup(t, response);
  const adapter = graph.adapter('a');
  const seen = [];
  graph.acquire('a');
  const off = adapter.observe(state => seen.push(state));
  await adapter.load();
  off();
  assert.equal(adapter.state.phase, 'ready');
  assert.equal(adapter.state.received, 16);
  assert.ok(seen.length > 0 && seen.every(state => state.total === 16));
  graph.release('a');

  const poison = createSplitGraph({
    app: ['split_application.wasm', 8, ['shared']],
    shared: ['chunk_0.wasm', 8, []],
  }, () => ({}));
  t.mock.method(WebAssembly, 'instantiate', async () => { throw new Error('bad provider import'); });
  poison.acquire('app');
  const startup = poison.adapter('app');
  await assert.rejects(startup.load(), /installation failed/);
  poison.release('app');
  assert.equal(startup.state.phase, 'error');
  assert.equal(startup.state.retryable, false);
});
