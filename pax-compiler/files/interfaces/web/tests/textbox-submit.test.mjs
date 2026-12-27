import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';
import {transformSync} from 'esbuild';

class Field extends EventTarget {
    value = 'Until Monday!';
    ownerDocument = {activeElement: this};
    selectionStart = 1;
    selectionEnd = 4;
    selectionDirection = 'backward';
    selections = [];
    setSelectionRange(...range) { this.selections.push(range); }
    fire(name, args = {}) {
        const event = Object.assign(new Event(name, {cancelable: true}),
            {key: 'Enter', repeat: false, isComposing: false, keyCode: 13, ...args});
        this.dispatchEvent(event);
        return event;
    }
    blur() { assert.fail('submission must not blur the field'); }
}
class Area extends Field {}
const module = {exports: {}};
vm.runInNewContext(transformSync(readFileSync(new URL('../src/classes/native-element-pool.ts', import.meta.url), 'utf8'), {loader: 'ts', format: 'cjs'}).code, {
    module, exports: module.exports, require: () => ({}), HTMLTextAreaElement: Area, setTimeout, AbortController,
});
const {NativeElementPool} = module.exports;
function harness(area = false) {
    const messages = [];
    const pool = Object.create(NativeElementPool.prototype);
    pool.chassis = {interrupt(message) { messages.push(JSON.parse(JSON.stringify(message))); }};
    const field = area ? new Area() : new Field();
    pool.attachTextboxListeners(field, 42);
    return {field, messages, pool};
}

test('Return submits exactly once with final text and blocks embedding HTML implicit submission', () => {
    const {field, messages} = harness();
    field.value = 'Final value';
    assert.equal(field.fire('keydown').defaultPrevented, true);
    field.fire('keyup');
    assert.deepEqual(messages, [{FormTextboxSubmit: {id: 42, text: 'Final value'}}]);
});

test('editing and blur/change do not submit', () => {
    const {field, messages} = harness();
    field.fire('input'); field.fire('change'); field.fire('blur');
    assert.deepEqual(messages, [
        {FormTextboxInput: {id: 42, text: 'Until Monday!', edit_revision: 1}},
        {FormTextboxChange: {id: 42, text: 'Until Monday!'}},
    ]);
});

test('removing a focused field cannot send a final change or finish an old composition', async () => {
    for (const replace of [false, true]) {
        const {field, pool, messages} = harness();
        const leaf = {
            firstChild: field,
            parentElement: {removeChild() { field.fire('change'); }},
            replaceChild(next) { field.fire('change'); this.firstChild = next; },
        };
        pool.nodesLookup = new Map([[42, leaf]]);
        pool.layers = {removeElementMask() {}};
        pool.applyLeafPlacement = () => {};
        pool.createTextboxElement = () => new Area();
        field.fire('compositionstart');
        field.fire('input');
        pool.reconcileTextboxValue(field, 'obsolete correction', 1);
        field.fire('compositionend');
        messages.length = 0;
        if (replace) pool.textboxUpdate({id: 42, is_text_area: true});
        else pool.textboxDelete(42);
        field.fire('input');
        field.fire('keydown');
        await new Promise(resolve => setTimeout(resolve, 1));
        assert.deepEqual(messages, []);
        assert.equal(field.value, 'Until Monday!');
        if (replace) {
            leaf.firstChild.fire('input');
            assert.deepEqual(messages, [{FormTextboxInput: {id: 42, text: field.value, edit_revision: 2}}]);
        }
    }
});

test('multiline Return keeps native newline behavior', () => {
    const {field, messages} = harness(true);
    assert.equal(field.fire('keydown').defaultPrevented, false);
    assert.deepEqual(messages, []);
});

test('repeat, non-Return keys, and IME confirmation do not submit', () => {
    for (const args of [{repeat: true}, {key: 'a'}, {isComposing: true}, {keyCode: 229}]) {
        const {field, messages} = harness();
        field.fire('keydown', args);
        assert.deepEqual(messages, []);
    }
    const {field, messages} = harness();
    field.fire('compositionstart');
    field.fire('keydown');
    assert.deepEqual(messages, []);
    field.fire('compositionend');
    field.fire('keydown', {keyCode: 229});
    assert.deepEqual(messages, []);
    field.fire('keydown');
    assert.equal(messages.length, 1);
});

test('late publications preserve newer typing and a current correction preserves the selection', () => {
    for (const multiline of [false, true]) {
        const {field, pool} = harness(multiline);
        field.value = 'Ma';
        field.fire('input');
        field.value = 'Map';
        field.fire('input');
        pool.reconcileTextboxValue(field, 'Ma', 1);
        pool.reconcileTextboxValue(field, 'Map', 2);
        assert.equal(field.value, 'Map');
        assert.deepEqual(field.selections, []);
        pool.reconcileTextboxValue(field, 'MAP', 2);
        assert.equal(field.value, 'MAP');
        assert.deepEqual(field.selections, [[1, 4, 'backward']]);
    }
});

test('composition defers model corrections and a final input supersedes preedit', async () => {
    for (const finalInput of [true, false]) {
        const {field, pool} = harness();
        field.fire('compositionstart');
        field.value = 'か';
        field.fire('input');
        pool.reconcileTextboxValue(field, 'corrected', 1);
        assert.equal(field.value, 'か');
        field.fire('compositionend');
        if (finalInput) {
            field.value = '蚊';
            field.fire('input');
        }
        await new Promise(resolve => setTimeout(resolve, 1));
        assert.equal(field.value, finalInput ? '蚊' : 'corrected');
    }
});

test('a matching preedit echo cannot resurrect cancelled composition', async () => {
    const {field, pool} = harness();
    field.fire('compositionstart');
    field.value = 'かな';
    field.fire('input');
    pool.reconcileTextboxValue(field, 'かな', 1);
    field.value = '';
    field.fire('compositionend');
    await new Promise(resolve => setTimeout(resolve, 1));
    assert.equal(field.value, '');
});

test('closing an application retires textbox callbacks before detaching focused controls', async () => {
    const {field, pool, messages} = harness();
    for (const name of ['textStates', 'nativeVideos', 'canvases', 'admittedPlans', 'layerCanvasPlanCache',
        'pendingTextPresentation', 'scrollerHosts', 'scrollerMeasurementStates', 'presentationRecords', 'pendingScrollerUpdates']) {
        pool[name] = new Map();
    }
    pool.nodesLookup = new Map([[42, {firstChild: field}]]);
    pool.resizeObserver = {disconnect() {}};
    pool.layers = {disposeMaskImages() {}};
    pool.uninstallPageScrollActivityListeners = pool.setDocumentPageScrollMode = pool.invalidateSurfaceHostObservation = () => {};
    pool.mount = {set innerHTML(_) { field.fire('change'); }};
    field.fire('compositionstart');
    pool.reconcileTextboxValue(field, 'retired correction', 0);
    field.fire('compositionend');
    pool.dispose();
    await new Promise(resolve => setTimeout(resolve, 1));
    assert.deepEqual(messages, []);
    assert.equal(field.value, 'Until Monday!');
});
