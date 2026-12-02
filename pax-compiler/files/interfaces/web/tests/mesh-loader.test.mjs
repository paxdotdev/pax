import test from 'node:test';
import assert from 'node:assert/strict';
import {surfaceRequire} from './surface-test-loader.mjs';

function loader(fetch) {
    const {MeshLoader} = surfaceRequire('./mesh-loader', {fetch, URL});
    const results = [];
    return {reader: new MeshLoader('https://host.test/apps/sculpt/pax-cartridge', (...args) => results.push(args)), results};
}

test('reads nested assets relative to their cartridge and preserves the exact file bytes', async () => {
    const h = loader(async url => {
        assert.equal(url.href, 'https://host.test/apps/sculpt/assets/test%20models/my%252Fbox.glb');
        return new Response(new Uint8Array([0, 3, 255]));
    });
    await h.reader.load(1, 'assets/test models/my%2Fbox.glb');
    const [[request, data, error]] = h.results;
    assert.equal(request, 1);
    assert.deepEqual([...data], [0, 3, 255]);
    assert.equal(error, undefined);
});

test('both advertised and streamed byte limits leave no usable bytes', async () => {
    const max = 32 * 1024 * 1024;
    for (const makeResponse of [
        () => new Response(null, {headers: {'Content-Length': max + 1}}),
        () => new Response(new ReadableStream({start(c) {
            c.enqueue(new Uint8Array(max)); c.enqueue(new Uint8Array(1)); c.close();
        }})),
    ]) {
        const h = loader(async () => makeResponse());
        await h.reader.load(17, 'assets/large.glb');
        const [[request, bytes, error]] = h.results;
        assert.equal(request, 17);
        assert.equal(bytes.length, 0);
        assert.match(error, /32 MiB/);
    }
});

test('retired subscriptions and disposed mounts cannot deliver stale completions', async () => {
    const reads = [];
    const h = loader((_url, {signal}) => new Promise(resolve => reads.push({signal, resolve})));
    const a = h.reader.load(1, 'assets/a.glb');
    const b = h.reader.load(2, 'assets/b.glb');
    h.reader.cancel(1);
    assert.equal(reads[0].signal.aborted, true);
    assert.equal(reads[1].signal.aborted, false);
    h.reader.dispose();
    assert.equal(reads[1].signal.aborted, true);
    for (const {resolve} of reads) resolve(new Response(new Uint8Array([1])));
    await Promise.all([a, b]);
    assert.equal(h.results.length, 0);
});
