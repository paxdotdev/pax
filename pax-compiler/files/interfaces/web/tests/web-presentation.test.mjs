import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import test from 'node:test';
import vm from 'node:vm';
import {transformSync} from 'esbuild';

const source = readFileSync(new URL('../src/classes/web-presentation.ts', import.meta.url), 'utf8');

function harness(onApply = () => {}, groups) {
    const log = [];
    const listeners = new Map();
    const root = {
        setAttribute() {}, removeAttribute() {},
        addEventListener: (name, fn) => listeners.set(name, fn),
        removeEventListener: name => listeners.delete(name),
    };
    class Canvas {
        id = 'tile';
        isConnected = true;
        dataset = {surfaceGeneration: '1', surfaceContentRevision: '1'};
        style = {removeProperty() {}};
        ownerDocument = {createElement: () => new Canvas()};
        after(front) {
            this.front = front;
            front.parentElement = this.parentElement;
            this.parentElement?.children.push(front);
        }
        remove() {
            this.isConnected = false;
            if (this.parentElement) this.parentElement.children = this.parentElement.children.filter(c => c !== this);
        }
        addEventListener(name, handler) { this.retirement = handler; }
        removeEventListener() { this.retirement = undefined; }
        retire() { this.retirement({target:this}); this.retirement = undefined; }
        closest() { return root; }
        getContext() { return {transferFromImageBitmap: image => log.push('draw ' + image.name)}; }
        submit(name) {
            const image = {name, width: 80, height: 40, close() { log.push('close ' + name); }};
            listeners.get('pax-tile-submission')({target: this, detail: image, preventDefault() {}});
        }
    }
    const module = {exports: {}};
    vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code,
        {module, exports: module.exports, HTMLCanvasElement: Canvas});
    const state = {coverage: 'A', complete: 0n, fence: 1n, resident: true};
    const chassis = {
        set_displayed_scroll_reader() {}, prepare_displayed_input: () => true,
        retain_visible_frame: () => state.resident,
        publish_displayed_input: () => log.push('input'),
        web_submission_fence: () => state.fence,
        web_submission_complete: serial => serial <= state.complete,
    };
    const applied = [];
    const owner = new module.exports.WebPresentation(root, chassis,
        messages => messages.forEach(msg => { applied.push(msg); log.push(Object.keys(msg)[0]); onApply(msg); }),
        () => state.coverage, () => [], groups);
    owner.settled();
    log.length = 0;
    return {canvas: new Canvas(), owner, state, log, applied};
}

test('a rejected scroll revision cannot open a measured group or its displayed hit', () => {
    let parked = [11];
    const events = [];
    const {owner, canvas, state, log} = harness(() => events.push('native'), {
        snapshot: () => [...parked], publish: ids => events.push(['hidden', ...ids]),
    });
    canvas.submit('previous');
    owner.receive([{TextUpdate: {id: 11}}]);
    owner.settled();
    parked = [];
    state.coverage = 'after reversal';
    state.complete = 1n;
    assert.equal(owner.publish(), false);
    assert.deepEqual(events, []);
    assert.equal(log.includes('input'), false);
    canvas.submit('destination');
    state.fence = 2n;
    owner.settled();
    assert.equal(owner.publish(), false);
    state.complete = 2n;
    assert.equal(owner.publish(), true);
    assert.deepEqual(events, ['native', ['hidden']]);
    assert.deepEqual(log.slice(-2), ['draw destination', 'input']);
});

test('scroll observations coalesce across a rejected fence and preserve command and ownership barriers', () => {
    const {owner, state, applied} = harness();
    const offset = (axis, value) => ({ScrollerUpdate: {id: 4, subtree_depth: 0, [axis]: value}});
    const geometry = n => ({ScrollerUpdate: {id: 5, subtree_depth: 0, presented_bounds: [0,n,10,n+10],
        presented_clip_bounds: [0,0,10,10], presentation_projection: []}});
    for (let n = 0; n < 2500; n++) owner.receive([geometry(n), offset('presentation_scroll_y', n)]);
    owner.settled();
    owner.receive([offset('presentation_scroll_x', 3), geometry(2500)]);
    state.coverage = 'B';
    state.complete = 1n;
    assert.equal(owner.publish(), false);
    const reparent = {ScrollerUpdate: {id: 4, subtree_depth: 0, parent_frame: null}};
    const claim = {ScrollerUpdate: {...geometry(2501).ScrollerUpdate, content_layer_id: 3}};
    const command = {ScrollerUpdate: {id: 4, subtree_depth: 0, scroll_y: 0}};
    owner.receive([reparent, geometry(2502), claim, geometry(2503), command, command, offset('presentation_scroll_y', 0)]);
    owner.settled();
    assert.equal(owner.publish(), true);
    assert.deepEqual(applied, [
        {ScrollerUpdate: {id: 4, subtree_depth: 0, presentation_scroll_x: 3, presentation_scroll_y: 2499}},
        geometry(2500), reparent, geometry(2502), claim, geometry(2503), command, command, offset('presentation_scroll_y', 0),
    ]);
});

test('a late fence holds its native prefix, image and input and preserves later messages', () => {
    const {canvas, owner, state, log} = harness();
    canvas.submit('old');
    canvas.submit('first');
    owner.receive([{ButtonUpdate: {}}, {ImageLoad: {}}]);
    owner.settled();
    assert.equal(owner.awaitingFence, true);
    owner.receive([{ButtonDelete: {}}]);
    owner.publish();
    assert.deepEqual(log, ['close old', 'ImageLoad']);
    state.complete = 1n;
    owner.publish();
    assert.equal(owner.awaitingFence, false);
    assert.deepEqual(log.slice(-3), ['ButtonUpdate', 'draw first', 'input']);
    state.fence = 2n;
    owner.settled();
    owner.publish();
    assert.equal(log.includes('ButtonDelete'), false);
    state.complete = 2n;
    owner.publish();
    assert.deepEqual(log.slice(-2), ['ButtonDelete', 'input']);
});

test('later input cannot replace a retained pose during submission or its GPU wait', () => {
    const {canvas, owner, state, log} = harness();
    owner.receive([{ButtonUpdate: {}}]);
    state.resident = false;
    assert.equal(owner.retain(), false);
    state.resident = true;
    assert.equal(owner.retain(), true);
    owner.receive([{ButtonDelete: {}}]);
    assert.equal(owner.hasPendingFrame, true);
    assert.equal(owner.hasRetainedFrame, true);
    assert.equal(owner.settled(), false);
    assert.equal(owner.publish(() => { canvas.submit('captured'); return false; }), false);
    assert.equal(owner.awaitingFence, false);
    assert.equal(owner.publish(() => true), false);
    assert.equal(owner.awaitingFence, true);
    assert.equal(owner.hasRetainedFrame, true);
    assert.deepEqual(log, []);
    state.complete = state.fence;
    assert.equal(owner.publish(() => assert.fail('already submitted')), true);
    assert.deepEqual(log, ['ButtonUpdate', 'draw captured', 'input']);
    assert.equal(owner.hasRetainedFrame, false);
    assert.equal(owner.settled(), true);
    assert.equal(owner.publish(), true);
    assert.equal(log.at(-2), 'ButtonDelete');
});

test('retargeting a tile between submission slices repairs the native prefix in order', () => {
    const {canvas, owner, state, log} = harness();
    owner.receive([{ButtonCreate: {}}]);
    assert.equal(owner.retain(), true);
    owner.publish(() => { canvas.submit('outgoing'); return false; });
    owner.receive([{ButtonUpdate: {}}]);
    canvas.dataset.surfaceGeneration = '2';
    state.coverage = 'B';
    assert.equal(owner.publish(() => assert.fail('obsolete work')), false);
    assert.equal(owner.hasPendingFrame, false);
    assert.deepEqual(log, ['close outgoing']);
    canvas.submit('incoming');
    assert.equal(owner.settled(), true);
    state.complete = state.fence;
    assert.equal(owner.publish(), true);
    assert.deepEqual(log.slice(1), ['ButtonCreate', 'ButtonUpdate', 'draw incoming', 'input']);
});

test('a retained tile publishes its CSS rectangle with its bitmap after a late fence', () => {
    const {canvas, owner, state} = harness();
    const rect = () => [canvas.front.style.left, canvas.front.style.top, canvas.front.style.width, canvas.front.style.height];
    Object.assign(canvas.dataset, {tileOriginX:'5', tileOriginY:'8', logicalWidth:'100', logicalHeight:'60'});
    canvas.submit('initial');
    owner.settled();
    state.complete = 1n;
    assert.equal(owner.publish(), true);
    const initial = ['5px', '8px', '100px', '60px'];
    assert.deepEqual(rect(), initial);

    Object.assign(canvas.dataset, {tileOriginX:'7', tileOriginY:'9', logicalWidth:'80', logicalHeight:'55',
        surfaceContentRevision:'2'});
    state.fence = 2n;
    canvas.submit('resized');
    owner.settled();
    assert.equal(owner.publish(), false);
    assert.deepEqual(rect(), initial);
    state.complete = 2n;
    assert.equal(owner.publish(), true);
    assert.deepEqual(rect(), ['7px', '9px', '80px', '55px']);
});

test('a changed visible assignment invalidates the old completion and retains native order', () => {
    const {canvas, owner, state, log} = harness();
    owner.receive([{ButtonCreate: {}}]);
    canvas.submit('retired');
    assert.equal(owner.settled(), true);
    owner.receive([{ButtonUpdate: {}}]);
    canvas.dataset.surfaceGeneration = '2';
    state.coverage = 'B';
    state.complete = 1n;
    assert.equal(owner.publish(), false);
    assert.deepEqual(log, ['close retired']);
    canvas.submit('replacement');
    state.fence = 2n;
    owner.settled();
    owner.publish();
    assert.deepEqual(log, ['close retired']);
    state.complete = 2n;
    owner.publish();
    assert.deepEqual(log.slice(1), ['ButtonCreate', 'ButtonUpdate', 'draw replacement', 'input']);
});

test('a newly required tile invalidates coverage even if a prepared lease is still current', () => {
    const {canvas, owner, state, log} = harness();
    canvas.submit('keep');
    owner.settled();
    state.coverage = 'A+B';
    state.complete = 1n;
    owner.publish();
    assert.deepEqual(log, []);
    owner.dispose();
    assert.deepEqual(log, ['close keep']);
});

test('a large responsive replacement survives a late fence and a coverage retry in order', () => {
    const {canvas, owner, state, applied, log} = harness();
    const replacement = [];
    for (let id = 1; id <= 2500; id++) {
        replacement.push({TextCreate: {id}}, {TextUpdate: {id, content: 'x'.repeat(1024)}});
    }
    assert.equal(owner.canSettleFeedback(), true);
    owner.receive(replacement);
    assert.equal(owner.canSettleFeedback(), false);
    canvas.submit('old coverage');
    owner.settled();
    const command = {ScrollerUpdate: {id: 0, scroll_y: 0}};
    owner.receive([command, command]);
    assert.equal(owner.publish(), false);
    assert.deepEqual(applied, []);
    state.complete = state.fence;
    state.coverage = 'resized';
    canvas.dataset.surfaceGeneration = '2';
    assert.equal(owner.publish(), false);
    assert.deepEqual(log, ['close old coverage']);
    assert.equal(owner.canSettleFeedback(), true);
    canvas.submit('new coverage');
    state.fence++;
    owner.settled();
    assert.equal(owner.publish(), false);
    assert.deepEqual(applied, []);
    state.complete = state.fence;
    assert.equal(owner.publish(), true);
    assert.deepEqual(applied, [...replacement, command, command]);
    assert.deepEqual(log.slice(-2), ['draw new coverage', 'input']);
});

test('missing visible coverage holds an armed revision until it can seal', () => {
    const {owner, state} = harness();
    state.coverage = undefined;
    assert.equal(owner.settled(), false);
    assert.equal(owner.awaitingFence, false);
    state.coverage = 'B';
    assert.equal(owner.settled(), true);
    assert.equal(owner.publish(), false);
    state.complete = 1n;
    assert.equal(owner.publish(), true);
});

test('a native delete that retires its canvas during publication releases its queued image', () => {
    const {canvas, owner, state, log} = harness(() => { canvas.isConnected = false; });
    canvas.submit('retired island');
    owner.receive([{ScrollerDelete: 7}]);
    owner.settled();
    state.complete = state.fence;
    assert.equal(owner.publish(), true);
    assert.deepEqual(log, ['ScrollerDelete', 'close retired island', 'input']);
});

test('a recycled submission endpoint keeps its outgoing bitmap visible through a late ownership change', () => {
    const {canvas, owner, state, log} = harness();
    canvas.submit('outgoing');
    owner.settled();
    state.complete = 1n;
    owner.publish();
    const outgoing = canvas.front;
    canvas.retire();
    canvas.dataset.surfaceGeneration = '2';
    canvas.submit('incoming');
    state.fence = 2n;
    owner.settled();
    assert.equal(owner.publish(), false);
    assert.ok(outgoing.isConnected);
    assert.equal(canvas.front, outgoing);
    state.complete = 2n;
    assert.equal(owner.publish(), true);
    assert.equal(outgoing.isConnected, false);
    assert.ok(canvas.front.isConnected);
    assert.deepEqual(log.slice(-2), ['draw incoming', 'input']);
});

function shelf(beforeRetire = () => {}) {
    const {canvas, owner, state, log} = harness();
    const host = {isConnected: true, dataset: {role: 'scroller-canvas-host', scrollerId: '12'}, children: []};
    function install(source, layer) {
        source.id = 'layer-' + layer + '-cell-0-0';
        Object.assign(source.dataset, {paxBitmapFront: '', layerId: String(layer), tileKey: '0:0',
            hostSignature: 'scroller:12', surfaceSignature: 'cell', transformSignature: '0,0',
            tileOriginX: '0', tileOriginY: '0', logicalWidth: '40', logicalHeight: '20',
            expectedBackingWidth: '80', expectedBackingHeight: '40', surfaceGeneration: String(layer)});
        source.parentElement = host;
        host.children.push(source);
        return source;
    }
    install(canvas, 2).submit('original');
    owner.settled();
    state.complete = 1n;
    owner.publish();
    const front = canvas.front;
    beforeRetire(canvas);
    canvas.retire();
    canvas.remove();
    const next = install(new canvas.constructor(), 3);
    return {owner, state, log, host, front, next, install};
}

test('a renumbered warm shelf keeps its displayed pixels and publishes an edited poster with the new fence', () => {
    const {owner, state, log, host, front, next, install} = shelf();
    owner.settled();
    assert.ok(owner.publish());
    assert.ok(front.isConnected);
    assert.equal(front.dataset.paxDisplayedTile, next.id);
    assert.equal(next.dataset.surfaceSubmittedRevision, undefined);
    assert.equal(next.dataset.surfaceConfiguredGeneration, undefined);
    next.submit('superseded edit');
    state.coverage = 'forward';
    state.fence = 2n;
    owner.receive([{TextUpdate: {content: 'new title'}}]);
    owner.settled();
    next.retire();
    next.remove();
    const back = install(new next.constructor(), 2);
    back.dataset.surfaceGeneration = '4';
    state.coverage = 'reversal';
    state.complete = 2n;
    assert.equal(owner.publish(), false);
    assert.ok(front.isConnected);
    assert.equal(log.includes('TextUpdate'), false);
    back.submit('edited poster');
    state.fence = 3n;
    owner.settled();
    assert.equal(owner.publish(), false);
    state.complete = 3n;
    assert.ok(owner.publish());
    assert.equal(front.dataset.paxDisplayedTile, back.id);
    assert.deepEqual(host.children, [front, back]);
    assert.deepEqual(log.slice(-4), ['close superseded edit', 'TextUpdate', 'draw edited poster', 'input']);
    owner.dispose();
    assert.equal(front.isConnected, false);
});

test('a new owner, different raster, missing cell or ambiguous layer releases the outgoing picture', () => {
    for (const invalidate of [
        ({host, next}) => { host.dataset.scrollerId = '13'; next.dataset.hostSignature = 'scroller:13'; },
        ({host}) => { host.isConnected = false; },
        ({next}) => { next.closest = () => ({}); },
        ({next}) => { next.dataset.tileKey = '1:0'; },
        ({next}) => { next.dataset.tileOriginX = '0.25'; },
        ({next}) => { next.dataset.logicalWidth = '41'; },
        ({next}) => { next.dataset.expectedBackingWidth = '81'; },
        ({next}) => { next.dataset.layerId = '2'; },
        ({next}) => { next.remove(); },
        ({next, install}) => { install(new next.constructor(), 4); },
    ]) {
        const fixture = shelf();
        invalidate(fixture);
        fixture.owner.settled();
        assert.ok(fixture.owner.publish());
        assert.equal(fixture.front.isConnected, false);
    }
});

test('an unpublished move on the outgoing source cannot authorize bitmap reuse at its new position', () => {
    const {owner, front, next} = shelf(source => { source.dataset.tileOriginX = '10'; });
    next.dataset.tileOriginX = '10';
    owner.settled();
    assert.ok(owner.publish());
    assert.equal(front.isConnected, false);
});
