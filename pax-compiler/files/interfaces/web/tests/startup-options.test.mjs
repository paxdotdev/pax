import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';
import {transformSync} from 'esbuild';
const code = transformSync(readFileSync(new URL('../src/utils/startup-options.ts', import.meta.url), 'utf8'),
    {loader: 'ts', format: 'cjs'}).code;
function host(config = {}, search = '') {
    const module = {exports: {}};
    const document = {getElementById: () => ({textContent: JSON.stringify(config)})};
    vm.runInNewContext(code, {module, exports: module.exports, document, window: {location: {search}}, URLSearchParams});
    return module.exports;
}
const {resolveStartupOptions: resolve, resolveLoaderExit} = host();

test('loader exit defaults to full mounting and accepts a per-host override', () => {
    for (const config of [undefined, null, {}, {loader_exit: true}, {loader_exit: 'invalid'}]) {
        assert.equal(resolveLoaderExit(config), 'full_mount');
    }
    assert.equal(resolveLoaderExit({loader_exit: 'first_viewport'}), 'first_viewport');
    assert.equal(resolveLoaderExit({loader_exit: 'first_viewport'}, 'full_mount'), 'full_mount');
    assert.equal(resolveLoaderExit({}, 'first_viewport'), 'first_viewport');
    assert.throws(() => resolveLoaderExit({}, true), /loaderExit/);
});

test('web mounting yields by default and respects explicit metadata or embedding choices', () => {
    for (const config of [undefined, null, {}, {yield_mount: true}, {yield_mount: 'false'}]) {
        assert.equal(resolve(config).yieldMount, true);
    }
    assert.equal(resolve({yield_mount: false}).yieldMount, false);
    assert.equal(resolve({yield_mount: true}, false).yieldMount, false);
    assert.equal(resolve({yield_mount: false}, true).yieldMount, true);
    assert.throws(() => resolve({}, 'true'), /boolean/);
});

test('legacy preview URLs follow the same mount policy as ordinary links', () => {
    assert.equal(host({}, '?pax_mount_yield=0').readStartupOptions().yieldMount, true);
    assert.equal(host({yield_mount: false}, '?pax_mount_yield=1').readStartupOptions().yieldMount, false);
    assert.equal(host({}, '?pax_mount_yield=1').readStartupOptions(false).yieldMount, false);
});

test('loader preparation defaults to 200 ms, honors zero, and validates host overrides', () => {
    const options = host({loader_prep_headroom_ms: 35}).readLoaderOptions;
    assert.equal(host().readLoaderOptions().loaderPrepHeadroomMs, 200);
    assert.equal(options().loaderPrepHeadroomMs, 35);
    assert.equal(options(undefined, 0).loaderPrepHeadroomMs, 0);
    for (const invalid of [-1, 0.5, '100', NaN, 2 ** 32]) {
        assert.throws(() => options(undefined, invalid), /loaderPrepHeadroomMs/);
    }
});

test('document preparation requires an exact path and two valid durations', () => {
    const read = (entry, path, exit) => host({
        loader_exit: 'first_viewport', loader_prep_headroom_ms: 45,
        loader_prep_by_route: {'/a%2Fb': entry},
    }).readLoaderOptions(exit, undefined, path);
    const valid = {before_exit_ms: 310, after_exit_ms: 0};
    assert.equal(read(valid, '/a%2Fb/').loaderPrepBeforeExitMs, 310);
    for (const opts of [read(valid, '/a/b'), read(valid, '/a%2Fb/more'),
            read(valid, '/a%2Fb', 'full_mount'), read({...valid, after_exit_ms: -1}, '/a%2Fb'),
            read({after_exit_ms: 0}, '/a%2Fb')]) {
        assert.equal(opts.loaderPrepBeforeExitMs, 0);
        assert.equal(opts.loaderPrepHeadroomMs, 45);
    }
});
