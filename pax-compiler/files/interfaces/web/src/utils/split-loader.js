/** One owner, one module installation. All callers share an attempt and its
 * cancellation before installation. Once installation starts it must settle:
 * Wasm cannot roll back shared memory/table writes. A failed download/compile
 * is retryable; a failed installation poisons this owner. */
export function createSplitLoader({url, getImports, beforeInstall, fetcher = (...args) => fetch(...args), decodedSize = null}) {
  const previewMs = Math.max(0, Math.min(60000, Number(new URLSearchParams(globalThis.location?.search ?? '').get('pax_loader_ms')) || 0));
  let pending, installed, poisoned, controller, installing = false, observers = new Set(), latest;
  const emit = value => {
    latest = Object.freeze(value);
    // UI instrumentation must not change the result of a memory installation.
    for (const observer of observers) {
      try { observer(latest); } catch (error) { console.error('Loading observer failed', error); }
    }
  };
  // Hold one unread response until load() can report progress. The loader
  // must publish before we start reading, compiling or touching shared memory.
  let primed;
  function prime() {
    if (previewMs || primed || pending || installed || poisoned) return;
    controller = new AbortController();
    const signal = controller.signal;
    const request = {};
    request.response = Promise.resolve().then(() => {
      signal.throwIfAborted();
      request.started = performance.now();
      return fetcher(url, {signal});
    });
    // Early failures are reported through load() once the UI can offer retry.
    void request.response.catch(() => {});
    primed = request;
  }
  function load() {
    if (installed) return Promise.resolve(installed);
    if (poisoned) return Promise.reject(poisoned);
    if (pending) return pending;
    const request = primed;
    primed = undefined;
    if (!request) controller = new AbortController();
    // A cancelled stream can report an error after a fresh visit already
    // owns this node. Keep the old rejection local to the abandoned caller.
    const owner = controller;
    const signal = owner.signal;
    const publish = value => { if (controller === owner) emit(value); };
    const attempt = Promise.resolve().then(async () => {
      let phase = 'downloading', received = 0, reader;
      const started = request?.started ?? performance.now();
      try {
        publish({phase, received, total: decodedSize, started});
        signal.throwIfAborted();
        const response = await (request?.response ?? fetcher(url, {signal}));
        if (!response.ok) throw new Error(`HTTP ${response.status} loading ${url}`);
        if (!response.body) throw new Error('The module response has no body');
        // Response streams expose decoded bytes. Content-Length is usable only
        // without content encoding; a build manifest can provide decoded size.
        const length = response.headers.get('Content-Length');
        const encoded = response.headers.get('Content-Encoding');
        const headerSize = !encoded && length !== null && /^\d+$/.test(length) ? Number(length) : null;
        const total = decodedSize ?? headerSize;
        reader = response.body.getReader();
        let previewRemainder;
        const body = new ReadableStream({
          async pull(target) {
            try {
              signal.throwIfAborted();
              let next = previewRemainder ? {done:false,value:previewRemainder} : await reader.read();
              previewRemainder = undefined;
              if (previewMs && total > 0 && !next.done) {
                const limit = Math.max(1, Math.ceil(total / 60));
                if (next.value.byteLength > limit) {
                  previewRemainder = next.value.subarray(limit);
                  next = {done:false, value:next.value.subarray(0, limit)};
                }
              }
              signal.throwIfAborted();
              if (next.done) { target.close(); return; }
              if (previewMs && total > 0) {
                await new Promise((resolve, reject) => {
                  const abort = () => { clearTimeout(timer); reject(signal.reason); };
                  const timer = setTimeout(() => { signal.removeEventListener('abort', abort); resolve(); }, previewMs * next.value.byteLength / total);
                  signal.addEventListener('abort', abort, {once:true});
                });
                signal.throwIfAborted();
              }
              received += next.value.byteLength;
              publish({phase:'downloading', received, total, started});
              target.enqueue(next.value);
            } catch (error) { target.error(error); }
          },
          cancel(reason) { return reader.cancel(reason); },
        });
        // Keep streaming compilation, but separate it from installation so an
        // aborted compile can never install into the running bootstrap memory.
        const module = await WebAssembly.compileStreaming(new Response(body, {headers:{'Content-Type':'application/wasm'}}));
        phase = 'compiled';
        publish({phase, received, total, started, elapsedMs:performance.now()-started});
        signal.throwIfAborted();
        if (decodedSize !== null && received !== decodedSize) throw new Error(`Module size mismatch: ${received} != ${decodedSize}`);
        if (beforeInstall) await beforeInstall(signal);
        signal.throwIfAborted();
        const imports = getImports();
        signal.throwIfAborted();
        phase = 'installing';
        publish({phase, received, total, started});
        signal.throwIfAborted();
        const installStart = performance.now();
        // Async instantiation avoids browsers' main-thread synchronous size
        // limit. Keep the shared attempt alive even if its last view closes:
        // installation may already have written into bootstrap memory/tables.
        // New callers must join it, not start a second installation. The host
        // independently prevents a cancelled view from publishing its app.
        installing = true;
        try { installed = await WebAssembly.instantiate(module, imports); }
        catch (error) { poisoned = new Error('Module installation failed; recreate the runtime before retrying', {cause:error}); throw poisoned; }
        publish({phase:'ready', received, total, started, installMs:performance.now()-installStart, elapsedMs:performance.now()-started});
        return installed;
      } catch (error) {
        // Safari may surface an aborted streaming compile as TypeError. The
        // owner's signal is authoritative; preserve other compile failures.
        const reason = signal.aborted ? signal.reason : error;
        // Also stop the underlying network if compilation rejects early.
        owner.abort();
        if (reader) await reader.cancel(error).catch(() => {});
        publish({phase:reason?.name === 'AbortError' ? 'cancelled' : 'error', failedPhase:phase,
          error:String(reason), retryable:!poisoned, received, started});
        throw reason;
      }
    });
    pending = attempt;
    // Register reset before exposing the promise, so a caller can retry directly
    // from its rejection handler. Avoid an unobserved promise from finally().
    const settled = () => {
      if (controller !== owner) return;
      pending = controller = undefined;
      installing = false;
    };
    attempt.then(settled, settled);
    return attempt;
  }
  return {
    load, prime,
    cancel() {
      primed = undefined;
      if (!installed && !installing) {
        pending = undefined;
        controller?.abort();
      }
    },
    observe(callback) { observers.add(callback); if(latest) callback(latest); return () => observers.delete(callback); },
    get state() { return latest; },
    // Rust's fallible wrapper owns callback data. Settle each invocation once,
    // including deduplicated calls; error detail stays available in state.
    callback(getTable) {
      return (index, data) => {
        load().then(() => getTable().get(index)(data, true), () => getTable().get(index)(data, false));
      };
    },
  };
}

// A sibling may still be using a provider long after this view closes.
// Detach the cancelled consumer without cancelling that shared work.
async function waitForProviders(ready, signal) {
  signal.throwIfAborted();
  let stop;
  try {
    const cancelled = new Promise((_, reject) => {
      stop = () => reject(signal.reason);
      signal.addEventListener('abort', stop, {once: true});
    });
    await Promise.race([ready, cancelled]);
  } finally {
    signal.removeEventListener('abort', stop);
  }
}

/** One linked program, one table and one installation per emitted module.
 * A lease is a view's interest in the entire dependency set. The split
 * helper itself coalesces Rust callers, so callback count is not view count. */
export function createSplitGraph(modules, getImports) {
  const nodes = new Map();
  const get = name => {
    const node = nodes.get(name);
    if (!node) throw new Error('Unknown Pax module ' + name);
    return node;
  };
  for (const [name, [file, decodedSize, dependencies]] of Object.entries(modules)) {
    // The pinned splitter emits a flat set of shared providers per entry.
    // Start streams together and require the providers only at installation.
    const node = { refs: 0, decodedSize, dependencies };
    const loader = createSplitLoader({
      url: new URL(file, import.meta.url), getImports, decodedSize,
      beforeInstall: signal => waitForProviders(node.ready, signal),
    });
    node.loader = loader;
    nodes.set(name, node);
  }
  function members(name) {
    const node = get(name);
    return [node, ...node.dependencies.map(get)];
  }
  // A route hint only starts network transfers. Only Pax can select a
  // destination. Its real lease takes over shared streams before unused
  // hints are cancelled, even if the location changed during bootstrap.
  let hint;
  function prime(name) {
    if (hint || !name) return;
    hint = name;
    for (const node of members(name)) node.loader.prime();
  }
  function finishPrime() {
    if (!hint) return;
    const unused = members(hint);
    hint = undefined;
    for (const node of unused) if (!node.refs) node.loader.cancel();
  }
  function acquire(name) {
    const entry = get(name);
    if (entry.attempt?.failed) entry.attempt = undefined;
    for (const node of members(name)) node.refs++;
    finishPrime();
  }
  function release(name) {
    for (const node of members(name)) {
      if (node.refs === 0) throw new Error('Unbalanced Pax module release');
      if (--node.refs === 0) {
        node.attempt = undefined;
        node.ready = undefined;
        node.loader.cancel();
      }
    }
  }
  function load(name) {
    const node = get(name);
    if (!node.ready) {
      node.ready = Promise.all(node.dependencies.map(dep => get(dep).loader.load()));
    }
    // Either side can fail first. Surface a provider failure immediately,
    // even if the entry response has not sent its first byte yet.
    const current = node.ready;
    const result = Promise.all([node.loader.load(), current]).then(
      ([instance]) => instance,
      error => {
        if (node.ready === current) node.loader.cancel();
        throw error;
      },
    );
    const settle = () => { if (node.ready === current) node.ready = undefined; };
    result.then(settle, settle);
    return result;
  }
  function status(name) {
    let received = 0, total = 0, error;
    for (const node of members(name)) {
      const state = node.loader.state;
      total += node.decodedSize;
      received += state?.received ?? 0;
      if (state?.phase === 'error' && (!error || !state.retryable)) error = state;
    }
    return {received, total, error};
  }
  // Standalone startup screens observe a stream of snapshots. Route and
  // panel owners sample the same totals from Rust during their frame grant.
  function adapter(name) {
    const group = members(name);
    const snapshot = () => {
      const {received, total, error} = status(name);
      const entry = error ?? group[0].loader.state;
      if (!entry) return;
      const downloading = group.some(({loader}) => loader.state?.phase === 'downloading');
      const phase = entry.phase === 'compiled' && downloading ? 'downloading' : entry.phase;
      return {...entry, phase, received, total};
    };
    return {
      load: () => load(name),
      prime: () => group.forEach(({loader}) => loader.prime()),
      get state() { return snapshot(); },
      observe(callback) {
        const notify = () => {
          const state = snapshot();
          if (state) callback(state);
        };
        const stop = group.map(({loader}) => loader.observe(notify));
        return () => stop.forEach(unsubscribe => unsubscribe());
      },
    };
  }
  function callback(name) {
    // Rust owns the callback data and requires exactly one completion, even
    // after cancellation. An obsolete view has already dropped its receiver.
    const node = get(name);
    return (index, data) => {
      const finish = ok => getImports().__wasm_split.__indirect_function_table.get(index)(data, ok);
      // The Rust helper serializes waiters and only memoizes success. Share
      // the failure too, or the next waiting panel silently retries. A new
      // lease (including Retry) may start another attempt.
      const attempt = node.attempt ??= {result: load(name)};
      attempt.result.then(() => finish(true), () => {
        attempt.failed = true;
        finish(false);
      });
    };
  }
  return { acquire, release, prime, finishPrime, load, callback, status, adapter, get };
}
