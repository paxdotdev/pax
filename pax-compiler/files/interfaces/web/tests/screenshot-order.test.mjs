import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';
import {transformSync} from 'esbuild';

const source = readFileSync(new URL('../src/classes/native-element-pool.ts', import.meta.url), 'utf8');
const {code} = transformSync(source, {loader: 'ts', format: 'cjs'});
const presenter = readFileSync(new URL('../src/classes/web-presentation.ts', import.meta.url), 'utf8');
const presenterCode = transformSync(presenter, {loader: 'ts', format: 'cjs'}).code;

// All canvases overlap. Each paint identifies one tile, including when two
// different layers share the same tile key. Exercise the real screenshot loop.
function harness(hidden) {
    const draws = [], requests = [], reads = [], errors = [], canvases = [];
    const surfaces = new Map(), fronts = new Map(), sources = new Map(), hooks = {};
    let responses = 0;
    class Element {
        dataset = {};
        isConnected = true;
        addEventListener() {}
        setAttribute() {}
        constructor(parent, z = 'auto', scroller = false) {
            this.parentElement = parent;
            this.style = {zIndex: String(z), overflow: scroller ? 'clip' : 'visible'};
            this.classList = {contains: name => scroller && name === 'scroller-container'};
        }
        getBoundingClientRect() { return {left: 0, top: 0, right: 8, bottom: 8, width: 8, height: 8}; }
    }
    class Canvas extends Element {
        width = 8;
        height = 8;
        closest() { return this.pooled ? {} : null; }
        getContext() {
            return {
                save() {}, restore() {}, beginPath() {}, rect() {}, clip() {},
                getImageData: () => ({data: new Uint8ClampedArray(256)}),
                drawImage: tile => draws.push(tile.paint),
                putImageData: image => { this.paint = image.data[0]; },
            };
        }
    }
    const mount = new Element(null);
    mount.clientWidth = mount.clientHeight = 8;
    mount.querySelectorAll = selector => selector === 'canvas.canvas' ? canvases : [];
    const module = {exports: {}};
    vm.runInNewContext(code, {
        module, exports: module.exports, HTMLElement: Element, HTMLCanvasElement: Canvas,
        document: {hidden, createElement: () => new Canvas()},
        window: {getComputedStyle: element => element.style},
        ImageData: class { constructor(data) { this.data = data; } },
        console: {warn: (...args) => errors.push(args), error: (...args) => errors.push(args)},
        require: () => ({
            CANVAS_CLASS: 'canvas', SCROLLER_CONTAINER: 'scroller-container',
            waitForRegisteredFonts() { hooks.beforeRead?.(); }, waitForDocumentFrame() {},
        }),
    });
    const pool = Object.create(module.exports.NativeElementPool.prototype);
    pool.layers = {parent: mount};
    const chassis = {
        set_displayed_scroll_reader() {},
        request_layer_screenshot(layer) { requests.push(layer); },
        take_layer_surface_screenshots(layer) {
            reads.push(layer);
            return hooks.read?.(layer) ?? surfaces.get(layer);
        },
        interrupt() { responses++; },
    };
    const presentationModule = {exports: {}};
    vm.runInNewContext(presenterCode, {
        module: presentationModule, exports: presentationModule.exports, HTMLCanvasElement: Canvas,
        require: () => ({FirefoxTileCapture: {forDocument() {}}}),
    });
    const presentation = pool.presentation = new presentationModule.exports.WebPresentation(mount, chassis);
    presentation.armed = true;
    function owner(parent, z) {
        const element = new Element(parent, 'auto', true);
        if (z !== undefined) pool.applyLeafPlacement(element, {zIndex: z});
        return element;
    }
    function tile(parent, layer, paint, key = '0:0', z = 0) {
        const canvas = new Canvas(parent, z);
        canvas.paint = paint;
        canvases.push(canvas);
        const source = new Canvas(parent, z);
        const generation = String(canvases.length);
        if (layer) parent.dataset.scrollerId ??= generation;
        source.id = layer + ':' + key;
        source.dataset = {layerId: String(layer), tileKey: key, surfaceGeneration: generation,
            surfaceContentRevision: generation, hostSignature: layer ? 'scroller:' + parent.dataset.scrollerId : 'root'};
        const front = {element: canvas, content: generation};
        presentation.bindFront(source, front);
        presentation.recordPublication({canvas: source, generation, content: generation});
        sources.set(canvas, source);
        fronts.set(canvas, front);
        if (!surfaces.has(layer)) surfaces.set(layer, []);
        surfaces.get(layer).push({key, width: 8, height: 8, data: new Uint8Array(256).fill(paint)});
        return canvas;
    }
    async function check(expected, slots, expectedReads = slots) {
        await pool.screenshot({id: 7}, chassis);
        assert.deepEqual(errors, []);
        assert.equal(responses, 1);
        assert.deepEqual(draws, expected);
        assert.deepEqual(requests, hidden ? [] : slots);
        assert.deepEqual(reads, hidden ? [] : expectedReads);
    }
    return {mount, owner, tile, check, Element, fronts, hooks, pool, presentation, sources, surfaces};
}

for (const hidden of [false, true]) {
    const mode = hidden ? 'hidden DOM fallback' : 'visible GPU readback';
    for (const slots of [[1, 2, 3, 4, 5], [4, 5, 1, 3, 2]]) {
        test(`${mode} preserves nested paint order with physical slots ${slots}`, async () => {
            const {mount, owner, tile, check, Element} = harness(hidden);
            // Native z follows postorder. Canonical canvas slots follow preorder.
            const back = owner(mount, 9);
            const inner = owner(new Element(back, 999), 4);
            const deep = owner(inner, 2);
            const neighbor = owner(back, 7);
            const front = owner(mount, 12);
            // DOM insertion order, tile key order and physical slot order can all differ.
            tile(front, slots[4], 50);
            tile(neighbor, slots[3], 40);
            tile(deep, slots[2], 30);
            tile(inner, slots[1], 21, '1:0');
            tile(inner, slots[1], 20);
            tile(back, slots[0], 10);
            tile(mount, 0, 1);
            await check([1, 10, 21, 20, 30, 40, 50], [0, ...slots]);
        });
    }
    test(`${mode} orders siblings under a host without a canvas and skips hidden leases`, async () => {
        const {mount, owner, tile, check} = harness(hidden);
        const parent = owner(mount, 65);
        const front = owner(parent, 55);
        const back = owner(parent, 20);
        tile(front, 2, 50);
        tile(back, 6, 10);
        tile(front, 2, 51, '1:0').style.visibility = 'hidden';
        tile(front, 2, 52, '2:0').pooled = true;
        const hiddenParent = owner(mount, 1);
        hiddenParent.style.display = 'none';
        tile(hiddenParent, 3, 30);
        await check([10, 50], [6, 2]);
    });
    test(`${mode} keeps explicit canvas z and falls back consistently when host order is unknown`, async () => {
        const {mount, owner, tile, check} = harness(hidden);
        tile(owner(mount, 2), 3, 30);
        tile(owner(mount), 2, 20);
        tile(owner(mount, 20), 1, 10);
        tile(mount, 0, 1, 'single', 8);
        await check([10, 20, 30, 1], [1, 2, 3, 0]);
    });
    test(`${mode} uses canonical order when two owners share an unresolved z`, async () => {
        const {mount, owner, tile, check} = harness(hidden);
        const back = owner(mount, 9);
        tile(owner(mount, 9), 3, 30);
        tile(owner(back, 3), 2, 20);
        tile(back, 1, 10);
        await check([10, 20, 30], [1, 2, 3]);
    });
}

test('visible readback follows a replacement front but retains the order sampled at request time', async () => {
    const {mount, owner, tile, check, fronts, hooks} = harness(false);
    const back = owner(mount, 7);
    tile(owner(mount, 11), 1, 20);
    const outgoing = tile(back, 2, 10);
    hooks.beforeRead = () => {
        const replacement = Object.create(outgoing);
        replacement.getBoundingClientRect = outgoing.getBoundingClientRect;
        fronts.get(outgoing).element = replacement;
        outgoing.getBoundingClientRect = () => assert.fail('readback used the detached canvas');
        back.style.zIndex = '18';
    };
    await check([10, 20], [2, 1]);
});

test('a retired bitmap and the new slot owner can share a tile key without sharing pixels', async () => {
    const {mount, owner, tile, check, presentation, sources, surfaces} = harness(false);
    const old = tile(owner(mount, 2), 1, 10);
    presentation.retire({target: sources.get(old)});
    surfaces.delete(1);
    const live = tile(owner(mount, 7), 1, 20);
    live.paint = 99; // Only the matching new owner should use GPU readback.
    await check([10, 20], [1]);
});

test('a bitmap-only display does not request the recycled slot or wait for its key', async () => {
    const {mount, owner, tile, check, presentation, sources, surfaces} = harness(false);
    const old = tile(owner(mount, 5), 1, 10);
    presentation.retire({target: sources.get(old)});
    surfaces.delete(1);
    await check([10], []);
});

test('a rebound front with no matching publication uses its displayed bitmap', async () => {
    const {mount, owner, tile, check, presentation, sources, fronts} = harness(false);
    const shown = tile(owner(mount, 2), 1, 10);
    const old = sources.get(shown);
    presentation.retire({target: old});
    const front = fronts.get(shown);
    presentation.retired.delete(front);
    front.content = undefined;
    old.dataset.surfaceGeneration = '2';
    presentation.bindFront(old, front);
    await check([10], []);
});

test('a late readback for a retired lease is collected but never painted', async () => {
    const {mount, owner, tile, check, presentation, sources, surfaces, hooks} = harness(false);
    const host = owner(mount, 2);
    const old = tile(host, 1, 10);
    const live = tile(host, 1, 20, '1:0');
    live.paint = 99;
    old.paint = 11;
    hooks.read = () => {
        delete hooks.read;
        presentation.retire({target: sources.get(old)});
        return [surfaces.get(1).pop()];
    };
    await check([11, 20], [1], [1, 1]);
});

test('a live sibling requests the whole layer including a pending revision', async () => {
    const {mount, owner, tile, check, sources, surfaces, hooks} = harness(false);
    const host = owner(mount, 2);
    const old = tile(host, 1, 10);
    sources.get(old).dataset.surfaceContentRevision = '3';
    old.paint = 11;
    tile(host, 1, 20, '1:0').paint = 99;
    hooks.read = () => {
        delete hooks.read;
        return [surfaces.get(1).pop()];
    };
    await check([11, 20], [1], [1, 1]);
});

test('direct canvases without a presenter retain their GPU readback path', async () => {
    const {mount, tile, check, pool} = harness(false);
    const direct = tile(mount, 0, 10);
    delete direct.dataset.paxDisplayedTile;
    direct.paint = 99;
    pool.presentation = undefined;
    await check([10], [0]);
});

for (const change of ['retirement', 'generation', 'content', 'owner', 'recycled host']) {
    test('visible readback rechecks ' + change + ' after the asynchronous capture', async () => {
        const {mount, owner, tile, check, presentation, sources, hooks} = harness(false);
        const host = owner(mount, 6);
        const shown = tile(host, 2, 20);
        const source = sources.get(shown);
        shown.paint = 10;
        hooks.beforeRead = () => {
            if (change === 'retirement') presentation.retire({target: source});
            if (change === 'generation') source.dataset.surfaceGeneration = '98';
            if (change === 'content') source.dataset.surfaceContentRevision = '99';
            if (change === 'owner') host.dataset.scrollerId = '100';
            if (change === 'recycled host') {
                host.dataset.scrollerId = '100';
                source.dataset.hostSignature = 'scroller:100';
            }
        };
        await check([10], [2]);
    });
}
