import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';
import {transformSync} from 'esbuild';

async function load(source) {
    const text = readFileSync(new URL('../src/classes/' + source, import.meta.url), 'utf8');
    const {code} = transformSync(text, {loader: 'ts', format: 'esm'});
    return import('data:text/javascript;base64,' + Buffer.from(code).toString('base64'));
}

const {localPreview, presentInlineFrame} = await load('inline-frame.ts');
const {FrameUpdatePatch} = await load('messages/frame-update-patch.ts');
const host = new URL('http://127.0.0.1:8000/');
const guest = 'http://127.0.0.1:8001/';

test('a preview inside a scroller uses its local placement exactly once', () => {
    const module = {exports: {}};
    const source = readFileSync(new URL('../src/classes/native-element-pool.ts', import.meta.url), 'utf8');
    const dependencies = {
        './inline-frame': {localPreview, presentInlineFrame},
        './native-placement': {nativeWorldTransform: m => 'inverse ' + m},
        '../utils/helpers': {packAffineCoeffsIntoMatrix3DString: m => 'local ' + m},
    };
    vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code, {
        module, exports: module.exports, require: path => dependencies[path] ?? {},
        console, window: {location: host},
    });
    const frame = {style: {}};
    const leaf = {style: {}, firstElementChild: frame, firstChild: frame};
    const pool = Object.assign(Object.create(module.exports.NativeElementPool.prototype), {
        nodesLookup: new Map([[7, leaf]]), updatePresentationRecord() {}, applyLeafPlacement() {},
    });
    const patch = new FrameUpdatePatch();
    for (const owner of [0, 42, null]) {
        patch.fromPatch({id: 7, inline_session: guest, transform_scroller: owner,
            transform: [1.5, 0, 0, 1.5, 172, 96]});
        pool.frameUpdate(patch);
        assert.equal(leaf.style.transform, (owner == null ? 'inverse ' : 'local ') + patch.transform);
    }
});

test('only separate, local Web preview roots are mountable', () => {
    assert.equal(localPreview(guest, host), guest);
    assert.equal(localPreview(guest.slice(0, -1), host), guest);
    for (const invalid of ['', 'project', host.href, guest + 'api/session', guest + '?key=value',
        'http://127.0.0.1:8001@other.example', 'http://127.0.0.1:65536/', 'javascript:alert(1)']) {
        assert.equal(localPreview(invalid, host), undefined);
    }
    assert.equal(localPreview(guest, new URL('https://example.org')), undefined);
});

test('pooled Frame updates never carry a guest into an ordinary Frame', () => {
    const patch = new FrameUpdatePatch();
    patch.fromPatch({id: 3, inline_session: guest, input_passthrough: true});
    assert.equal(patch.inlineSession, guest);
    assert.equal(patch.inputPassthrough, true);
    patch.cleanUp();
    assert.equal(patch.inlineSession, undefined);
    assert.equal(patch.inputPassthrough, undefined);
    patch.fromPatch({id: 3, inline_session: '', input_passthrough: false});
    assert.equal(patch.inlineSession, '');
    assert.equal(patch.inputPassthrough, false);
    patch.fromPatch({id: 4});
    assert.equal(patch.inlineSession, undefined);
});

test('moving a live guest and switching input ownership do not navigate again', () => {
    let url, navigations = 0, blurs = 0;
    const frame = {
        get src() { return url; },
        set src(value) { url = value; navigations++; },
        blur() { blurs++; },
    };
    const leaf = {firstElementChild: frame, style: {}, ownerDocument: {activeElement: frame}};
    presentInlineFrame(leaf, guest, false);
    presentInlineFrame(leaf, guest, true);
    assert.equal(blurs, 1);
    assert.equal(leaf.style.pointerEvents, 'none');
    assert.equal(leaf.inert, true);
    presentInlineFrame(leaf, guest, false);
    assert.equal(leaf.style.pointerEvents, 'auto');
    assert.equal(leaf.inert, false);
    assert.equal(navigations, 1);
    presentInlineFrame(leaf, 'http://127.0.0.1:8002/', false);
    assert.equal(navigations, 2);
});
