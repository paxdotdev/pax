const {test} = require('node:test');
const assert = require('node:assert/strict');
const {readFileSync} = require('node:fs');
const {join} = require('node:path');
const {runInNewContext} = require('node:vm');

const handler = runInNewContext(readFileSync(join(__dirname, '../infra/wasm.js'), 'utf8') + '\nhandler');
const prefix = '/_pax/releases/v2/' + 'a'.repeat(64) + '/';
const send = (uri, accept, method = 'GET') => handler({request: {
    uri, method, headers: accept === undefined ? {} : {'accept-encoding': {value: accept}},
}});

test('quality, explicit exclusions and fallback select distinct immutable objects', () => {
    for (const file of ['pax-cartridge_bg.wasm', 'split_application.wasm', 'split_pax_0.wasm', 'chunk_12.wasm']) {
        const uri = prefix + file;
        for (const [header, suffix] of [
            [undefined, ''], ['', ''], ['identity', ''], ['deflate', ''],
            ['gzip', '.gz'], ['gzip, deflate, br, zstd', '.br'], ['bR;Q=0, gzip', '.gz'],
            ['br;q=0.5, gzip;q=0.8', '.gz'], ['identity;q=1, br;q=0.2', ''],
            ['*', '.br'], ['*;q=0, gzip', '.gz'], ['*;q=1, br;q=0', '.gz'],
            ['gzip;q=0, br;q=0', ''], ['br;q=invalid', ''], ['br, br;q=0', ''],
        ]) {
            assert.equal(send(uri, header).uri, uri + suffix, header);
            assert.equal(send(uri, header, 'HEAD').uri, uri + suffix, header);
        }
        for (const header of ['*;q=0', 'identity;q=0, br;q=0, gzip;q=0']) {
            const result = send(uri, header);
            assert.equal(result.statusCode, 406);
            assert.equal(result.headers.vary.value, 'Accept-Encoding');
        }
        const request = {uri, method: 'GET', headers: {'accept-encoding': {
            value: 'gzip', multiValue: [{value: 'gzip'}, {value: 'br'}],
        }}};
        assert.equal(handler({request}).uri, uri + '.br');
    }
});

test('vary on identity and compressed responses without dropping other fields', () => {
    for (const suffix of ['', '.br', '.gz']) {
        const request = {uri: prefix + 'split_application.wasm' + suffix};
        for (const [before, after] of [[null, 'Accept-Encoding'], ['Origin', 'Origin, Accept-Encoding'],
            ['Origin, accept-encoding', 'Origin, accept-encoding'], ['*', '*']]) {
            const response = {headers: before ? {vary: {value: before}} : {}};
            assert.equal(handler({request, response}).headers.vary.value, after);
        }
    }
});

test('leave previous releases, blog, ordinary assets and existing variant names alone', () => {
    for (const uri of [prefix.replace('v2/', '') + 'pax-cartridge_bg.wasm', prefix + 'other.wasm', prefix + 'split_pax_other.wasm', prefix + 'chunk_.wasm',
        '/blog/_pax/header/pax-cartridge_bg.wasm', '/pax-cartridge_bg.wasm', prefix + 'pax-cartridge.js',
        prefix + 'split_application.wasm.gz']) {
        assert.equal(send(uri, 'br').uri, uri);
    }
    const response = {headers: {}};
    handler({request: {uri: '/blog/'}, response});
    assert.deepEqual(response.headers, {});
});

const site = process.env.PAX_TEST_SITE;
test('packaged website exports its own entry and verifies the delivered module set over HTTP',
    {skip: !site && 'set PAX_TEST_SITE to the production package'}, async t => {
        const {createServer} = require('node:http');
        const exec = require('node:util').promisify(require('node:child_process').execFile);
        const plan = JSON.parse((await exec('python3',
            ['-B', join(__dirname, '../tools/publish_runtime.py'), site])).stdout);
        const runtime = join(site, plan.prefix);
        const wasm = new WebAssembly.Module(readFileSync(join(runtime, 'pax-cartridge_bg.wasm')));
        const exports = WebAssembly.Module.exports(wasm).map(e => e.name).filter(n => n.startsWith('__pax_init_web_'));
        const glue = readFileSync(join(runtime, 'pax-cartridge.js'), 'utf8');
        const entry = glue.match(/export \{ (__pax_init_web_[a-f0-9]+) as init_web \}/)[1];
        const graph = plan.objects.some(o => o.name === 'pax-modules.json')
            ? JSON.parse(readFileSync(join(runtime, 'pax-modules.json'), 'utf8')) : null;
        const startup = !graph || !!graph.application;
        const expected = [entry];
        if (graph?.application) expected.push(entry + '_has_loader');
        if (startup) expected.push(entry + '_loader');
        assert.deepEqual(exports.sort(), expected);
        assert.equal(glue.includes('export { ' + entry + '_loader as init_loading_screen }'), startup);
        if (graph) for (const [name, size] of Object.values(graph)) {
            const bytes = readFileSync(join(runtime, name));
            assert.equal(bytes.length, size);
            assert.ok(WebAssembly.validate(bytes), name);
        }

        // Use the production metadata and run both edge events. No direct
        // suffix selection here, so accidental identity responses fail verification.
        const objects = new Map(plan.objects.map(o => [plan.prefix + o.name, o]));
        const server = createServer((req, res) => {
            const request = handler({request: {uri: req.url, method: req.method,
                headers: {'accept-encoding': {value: req.headers['accept-encoding'] || ''}}}});
            const object = objects.get(request.uri);
            if (!object) return res.writeHead(request.statusCode || 404).end();
            const headers = {'content-type': {value: object.contentType}, 'cache-control': {value: object.cacheControl}};
            if (object.contentEncoding) headers['content-encoding'] = {value: object.contentEncoding};
            const response = handler({request, response: {headers}});
            for (const [name, field] of Object.entries(response.headers)) res.setHeader(name, field.value);
            res.end(readFileSync(join(runtime, object.name)));
        });
        await new Promise((resolve, reject) => server.on('error', reject).listen(0, '127.0.0.1', resolve));
        t.after(() => server.close());
        await exec(process.env.PAX_CLI || 'pax-cli', ['web', 'verify', '--dir', runtime,
            '--base-url', 'http://127.0.0.1:' + server.address().port + plan.prefix, '--require-br']);
    });
