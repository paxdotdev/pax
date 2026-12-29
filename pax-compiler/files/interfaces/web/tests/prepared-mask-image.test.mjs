import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';
import {transformSync} from 'esbuild';

function load(name, globals = {}) {
    const module = {exports: {}};
    vm.runInNewContext(transformSync(readFileSync(new URL(`../src/classes/${name}.ts`, import.meta.url), 'utf8'),
        {loader: 'ts', format: 'cjs'}).code, {module, exports: module.exports, require: () => ({}), ...globals});
    return module.exports;
}
class MaskPath {constructor(path) {this.path = path;}}
const rasterModule = load('native-mask-raster', {Path2D: MaskPath});
const rectangleModule = load('rectangular-native-mask', {require: () => rasterModule});
const webkitModule = load('webkit-mask-canvas', {Path2D: MaskPath, require: () => rasterModule});
function loadMasks(raster = rasterModule) {
    const modules = {'./native-mask-raster': raster, './rectangular-native-mask': rectangleModule,
        './webkit-mask-canvas': webkitModule};
    return load('prepared-mask-image', {Path2D: MaskPath, require: name => modules[name]});
}
const {PreparedMaskImage} = loadMasks();
const drain = async () => {for (let i = 0; i < 6; i++) await Promise.resolve();};
const entries = (path = 'A') => [{path, opacity: 0.5, clips: []}];
function preparations() {
    const requests = [];
    const prepareNativeMaskRaster = request => {
        const job = {request, disposed: false, dispose() {this.disposed = true;}};
        job.ready = new Promise((resolve, reject) => {
            job.resolve = () => resolve({url: `blob:${request.entries[0].path}`,
                bounds: {left: 0, top: 0, right: 10, bottom: 5}});
            job.reject = reject;
        });
        requests.push(job);
        return job;
    };
    return {requests, prepareNativeMaskRaster};
}
function fixture(ownerDocument, scroller = false) {
    const {requests, prepareNativeMaskRaster} = preparations();
    const element = {ownerDocument, style: {webkitMaskImage: 'previous'}};
    return {element, requests, handoff: new PreparedMaskImage(element, prepareNativeMaskRaster, scroller)};
}
function applied(element, path) {
    assert.equal(element.style.webkitMaskImage, `linear-gradient(white, white), url("blob:${path}")`);
}

test('keeps ready coverage until its replacement and dimensions can be published together', async () => {
    const {handoff, element, requests} = fixture();
    handoff.update(entries(), 200, 100, 2);
    assert.equal(element.style.webkitMaskImage, 'previous');
    requests[0].resolve(); await drain();
    applied(element, 'A');
    assert.equal(element.style.webkitMaskSize, '200px 100px, 10px 5px');
    assert.equal(element.style.webkitMaskComposite, 'source-out');
    assert.equal(element.style.maskComposite, 'subtract');
    assert.equal(element.style.maskMode, 'alpha');
    handoff.update(entries('B'), 300, 150, 2);
    assert.equal(requests[0].disposed, false);
    requests[1].resolve(); await drain();
    applied(element, 'B');
    assert.equal(element.style.webkitMaskSize, '300px 150px, 10px 5px');
    assert.equal(requests[0].disposed, true);
    assert.equal(handoff.retained, requests[1]);
    assert.equal(handoff.pending, undefined);
});

test('coalesces bursts without starving completed work or preparing duplicates', async () => {
    const {handoff, requests, element} = fixture();
    handoff.update(entries(), 100, 100, 1);
    for (let i = 0; i < 100; i++) handoff.update(entries(`B${i}`), 200, 200, 1);
    assert.equal(requests.length, 1);
    requests[0].resolve(); await drain();
    applied(element, 'A');
    assert.equal(requests.length, 2);
    assert.equal(requests[1].request.entries[0].path, 'B99');
    requests[1].resolve(); await drain();
    handoff.update(entries('B99'), 200, 200, 1);
    assert.equal(requests.length, 2);
});

test('returning to ready geometry suppresses obsolete pending work', async () => {
    const {handoff, requests, element} = fixture();
    handoff.update(entries(), 100, 100, 1); requests[0].resolve(); await drain();
    handoff.update(entries('B'), 200, 200, 1); handoff.update(entries(), 100, 100, 1);
    requests[1].resolve(); await drain();
    applied(element, 'A');
    assert.equal(requests.length, 2);
    assert.equal(requests[1].disposed, true);
    assert.equal(requests[0].disposed, false);
});

test('failure retains coverage, drains newer work, and does not retry forever', async () => {
    const {handoff, requests, element} = fixture();
    handoff.update(entries(), 100, 100, 1); requests[0].resolve(); await drain();
    handoff.update(entries('bad'), 100, 100, 1);
    requests[1].reject(new Error('decode failed')); await drain();
    for (let i = 0; i < 20; i++) handoff.update(entries('bad'), 100, 100, 1);
    assert.equal(requests.length, 2);
    applied(element, 'A');
    handoff.update(entries('bad2'), 100, 100, 1); handoff.update(entries('C'), 300, 300, 1);
    requests[2].reject(new Error('encode failed')); await drain();
    assert.equal(requests[3].request.entries[0].path, 'C');
    requests[3].resolve(); await drain();
    applied(element, 'C');
});

test('jobs snapshot pooled patches and rebuild at a changed DPR without new geometry', async () => {
    const {handoff, requests} = fixture();
    const patch = entries(); patch[0].clips.push('clip A');
    handoff.update(patch, 100, 100, 1);
    patch[0].path = 'reused'; patch[0].clips[0] = 'reused';
    requests[0].resolve(); await drain();
    handoff.setPixelRatio(2);
    assert.equal(requests[1].request.scale, 2);
    assert.equal(requests[1].request.entries[0].path, 'A');
    assert.equal(requests[1].request.entries[0].clips[0], 'clip A');
    requests[1].resolve(); await drain();
    handoff.setPixelRatio(2);
    assert.equal(requests.length, 2);
});

test('disposal cancels retained and pending work even when the DOM element is reused', async () => {
    const {handoff, requests, element} = fixture();
    handoff.update(entries(), 100, 100, 1); requests[0].resolve(); await drain();
    handoff.update(entries('old'), 100, 100, 1); handoff.update(entries('queued'), 100, 100, 1);
    handoff.dispose(); element.style.webkitMaskImage = 'new owner';
    requests[1].resolve(); await drain();
    handoff.update(entries('late'), 100, 100, 1);
    assert.equal(element.style.webkitMaskImage, 'new owner');
    assert.equal(requests.length, 2);
    assert.ok(requests.every(job => job.disposed));
});

function managerFixture(userAgent = 'AppleWebKit Version/26 Safari/605') {
    const {requests, prepareNativeMaskRaster} = preparations();
    class Element {
        style = {}; dataset = {}; parentElement = null;
        classes = new Set();
        classList = {
            add: name => this.classes.add(name),
            remove: name => this.classes.delete(name),
            contains: name => this.classes.has(name),
        };
        querySelectorAll() {return [];}
    }
    const maskModule = loadMasks({prepareNativeMaskRaster});
    const {RenderLayerManager} = load('render-layer-context', {
        HTMLElement: Element,
        queueMicrotask,
        navigator: {userAgent, platform: 'MacIntel'},
        require: name => name === '../utils/constants'
            ? {MASKED_NATIVE_LEAF_CLASS: 'masked-native-leaf', NATIVE_LEAF_CLASS: 'native-leaf'}
            : name === './prepared-mask-image' ? maskModule
            : name === './native-mask-rasterizer' ? {NativeMaskRasterizer: class {
                prepare = prepareNativeMaskRaster;
                dispose() {}
            }} : {},
    });
    const manager = new RenderLayerManager({});
    manager.effects = {updateMask() {}, cleanUp() {}};
    return {manager, element: new Element(), requests};
}

for (const clear of ['empty', 'invalid', 'delete', 'teardown']) {
    test(`renderer ${clear} invalidates pending completions`, async () => {
        const {manager, element, requests} = managerFixture();
        manager.updateElementMask(element, 1, entries(), 100, 100);
        if (clear === 'empty') manager.updateElementMask(element, 1, [], 100, 100);
        if (clear === 'invalid') manager.updateElementMask(element, 1, entries(), 0, 100);
        if (clear === 'delete') manager.removeElementMask(element, 1);
        if (clear === 'teardown') manager.cleanUp();
        element.style.webkitMaskImage = 'new owner';
        requests[0].resolve(); await drain();
        assert.equal(element.style.webkitMaskImage, 'new owner');
        assert.equal(manager.maskImages.size, 0);
        assert.equal(requests[0].disposed, true);
    });
}

test('clearing/readding a mask permits a new owner, not its old completion', async () => {
    const {manager, element, requests} = managerFixture();
    manager.updateElementMask(element, 1, entries(), 100, 100);
    manager.updateElementMask(element, 1, [], 100, 100);
    assert.equal(element.style.maskComposite, '');
    manager.updateElementMask(element, 1, entries('B'), 200, 150);
    requests[1].resolve(); await drain();
    requests[0].resolve(); await drain();
    applied(element, 'B');
    assert.equal(element.style.webkitMaskSize, '200px 150px, 10px 5px');
});

test('DPR changes update existing Safari masks', async () => {
    const {manager, element, requests} = managerFixture();
    manager.updateElementMask(element, 1, entries(), 100, 100);
    requests[0].resolve(); await drain();
    manager.updateMaskPixelRatio(2);
    assert.equal(requests[1].request.scale, 2);
});

test('Safari media masks follow projected density across transform and display changes', async () => {
    const {manager, element, requests} = managerFixture();
    manager.updateMaskPixelRatio(3);
    manager.updateMediaMaskTransform(element, [0, 0.4, -0.3, 0, 12, 34]);
    manager.updateElementMask(element, 1, entries(), 800, 450);
    assert.equal(requests[0].request.scale, 1.25);
    requests[0].resolve(); await drain();
    manager.updateMediaMaskTransform(element, [0.38, 0, 0, -0.3, 56, 7]);
    await drain();
    assert.equal(requests.length, 1);
    manager.updateMaskPixelRatio(2);
    assert.equal(requests[1].request.scale, 1);
    requests[1].resolve(); await drain();
    manager.updateMediaMaskTransform(element, [0.5, 0, 0.5, 0.5, 0, 0]);
    await drain();
    assert.equal(requests[2].request.scale, 1.75);
    requests[2].resolve(); await drain();
    manager.updateMediaMaskTransform(element, [0.3, 0, 0, 0.001, 0, 0.3, 0, 0, 0, 0, 1, 0, 50, 50, 0, 1]);
    await drain();
    assert.equal(requests[3].request.scale, 2);
});

test('a minified desktop image keeps moving Safari cutouts on the live canvas at 3× DPR', () => {
    const {manager, element, requests} = managerFixture();
    element.ownerDocument = webkitDocument();
    manager.updateMaskPixelRatio(3);
    manager.updateMediaMaskTransform(element, [0.12, -0.04, 0.06, 0.22, 15, 30]);
    // A folding keyboard sweeps across the screen. Rasterizing at the full
    // device ratio would put both shapes over the per-canvas pixel budget.
    for (const top of [430, 225]) {
        const path = `M0,${top}L1152,${top + 70}L1152,720L0,720Z`;
        manager.updateElementMask(element, 1, [{path, clips: []}], 1152, 720);
        const ctx = element.ownerDocument.contexts.get(canvasName(element));
        assert.equal(ctx.paint[0], path);
        assert.deepEqual(ctx.canvas, {width: 1152, height: 720 - top + 1});
    }
    assert.equal(requests.length, 0);
});

test('a zoom crossing the Safari canvas limit prepares only the new shape in the same turn', async () => {
    const {manager, element, requests} = managerFixture();
    element.ownerDocument = webkitDocument();
    manager.updateMaskPixelRatio(3);
    manager.updateMediaMaskTransform(element, [0.4, 0, 0, 0.4, 0, 0]);
    manager.updateElementMask(element, 1, entries('M0,0L800,0L0,450Z'), 800, 450);
    const previous = canvasName(element);
    assert.ok(previous);

    const next = 'M0,0L800,0L800,450Z';
    manager.updateMediaMaskTransform(element, [0.5, 0, 0, 0.5, 0, 0]);
    manager.updateElementMask(element, 1, entries(next), 800, 450);
    assert.equal(requests.length, 1);
    assert.equal(requests[0].request.scale, 1.5);
    assert.equal(requests[0].request.entries[0].path, next);
    assert.equal(canvasName(element), previous);
    requests[0].resolve(); await drain();
    applied(element, next);
    assert.equal(requests.length, 1);
});

test('a same-turn media zoom reversal keeps the current mask', async () => {
    const {manager, element, requests} = managerFixture();
    manager.updateMaskPixelRatio(3);
    manager.updateElementMask(element, 1, entries(), 800, 450);
    requests[0].resolve(); await drain();
    manager.updateMediaMaskTransform(element, [0.5, 0, 0, 0.5, 0, 0]);
    manager.updateMediaMaskTransform(element, [1, 0, 0, 1, 0, 0]);
    await drain();
    assert.equal(requests.length, 1);
});

test('a Safari media zoom reversal restores overlapping clips before a late bitmap arrives', async () => {
    const {manager, element, requests} = managerFixture();
    element.ownerDocument = webkitDocument();
    manager.updateMaskPixelRatio(3);
    const zoom = s => manager.updateMediaMaskTransform(element, [s, 0, 0, s, 0, 0]);
    const mask = shapes => manager.updateElementMask(element, 1, shapes, 800, 450);
    const path = 'M0,0L800,0L800,450L0,450Z';
    const shapes = [
        {path, opacity: 1, clips: ['M0,0L600,0L600,450L0,450Z']},
        {path, opacity: 0.5, clips: ['M400,40L800,40L800,410L400,410Z']},
    ];
    zoom(0.4);
    mask(entries('M0,0L800,0L0,450Z'));
    zoom(0.5);
    mask(shapes);
    await drain();
    assert.equal(requests[0].request.scale, 1.5);

    // Only the transform changed. The first clip supplies the full height,
    // the second supplies the right edge, and both fit live at 1.25x.
    zoom(0.4);
    await drain();
    const name = canvasName(element);
    const ctx = element.ownerDocument.contexts.get(name);
    assert.deepEqual(ctx.canvas, {width: 1000, height: 563});
    assert.deepEqual(ctx.paint.slice(0, 3), [path, 0.5, shapes[1].clips[0]]);
    assert.ok(requests[0].disposed);
    requests[0].resolve(); await drain();
    assert.equal(canvasName(element), name);
    mask([]);
    mask(shapes);
    assert.ok(canvasName(element));
    assert.equal(requests.length, 1);
});

for (const clear of ['delete', 'teardown']) {
    test(`media ${clear} clears projection and pending resize before a leaf is reused`, async () => {
        const {manager, element, requests} = managerFixture();
        manager.updateMaskPixelRatio(3);
        manager.updateElementMask(element, 1, entries(), 800, 450);
        requests[0].resolve(); await drain();
        manager.updateMediaMaskTransform(element, [0.3, 0, 0, 0.3, 0, 0]);
        if (clear === 'delete') manager.removeElementMask(element, 1);
        else manager.disposeMaskImages();
        manager.updateElementMask(element, 2, entries('B'), 800, 450);
        await drain();
        assert.equal(requests.length, 2);
        assert.equal(requests[1].request.scale, 3);
        requests[1].resolve(); await drain();
        applied(element, 'B');
        assert.equal(requests.length, 2);
    });
}

test('macOS WKWebView uses the WebKit mask fallback without a Safari token', () => {
    const {manager, element, requests} = managerFixture(
        'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)');
    manager.updateElementMask(element, 7, entries(), 100, 100);
    assert.equal(requests.length, 1);
    assert.equal(manager.maskImages.has(element), true);
});

test('Chrome retains synchronous SVG fragment masks without bitmap work', () => {
    const {manager, element, requests} = managerFixture('Macintosh AppleWebKit Chrome/140 Safari/537');
    const paths = [];
    manager.effects.updateMask = (_id, items) => paths.push(items[0]?.path);
    manager.updateElementMask(element, 7, entries(), 100, 100);
    assert.equal(element.style.maskImage, 'url("#pax-native-mask-7")');

    const writes = [];
    element.style = new Proxy(element.style, {
        set(style, name, value) {
            writes.push(name);
            return Reflect.set(style, name, value);
        },
    });
    manager.updateElementMask(element, 7, entries('B'), 100, 100);
    assert.deepEqual(paths, ['A', 'B']);
    assert.deepEqual(writes, [], 'moving a cutout leaves its existing mask attached');

    manager.updateElementMask(element, 7, [], 100, 100);
    assert.equal(element.style.maskImage, '');
    manager.updateElementMask(element, 8, entries('C'), 100, 100);
    assert.equal(element.style.maskImage, 'url("#pax-native-mask-8")');
    assert.equal(requests.length, 0);
});

const panel = (bottom = 80) => ({path: `M0,0L200,0L200,${bottom}L0,${bottom}Z`, clips: [], opacity: 1});

function webkitDocument() {
    const contexts = new Map();
    return {
        contexts,
        defaultView: {Path2D: MaskPath, CSS: {supports: (property, value) =>
            property === '-webkit-mask-image' && value === '-webkit-canvas(pax-mask)'}},
        getCSSCanvasContext(kind, name, width, height) {
            if (kind !== '2d') return null;
            if (!contexts.has(name)) contexts.set(name, {
                canvas: {}, save() {}, restore() {}, clearRect() {}, resetTransform() {},
                setTransform(...values) {this.transform = values;},
                clip(path) {this.clipped = path.path;},
                fill(path) {this.paint = [path.path, this.globalAlpha, this.clipped, this.transform];},
            });
            const ctx = contexts.get(name);
            Object.assign(ctx.canvas, {width, height});
            return ctx;
        },
    };
}

const canvasName = element => element.style.webkitMaskImage.match(/-webkit-canvas\(([^)]+)\)/)?.[1];
// Keep the canvas lifecycle fixtures nonuniform even on a tiny leaf.
const coverage = entries('M0,0L2048,2048L0,2048Z');
const released = ({canvas}) => canvas.width === 0 && canvas.height === 0;

// A rounded panel keeps the page mask on the raster path. An opaque palette
// inside it covers the moving marker even when the whole mask is not a rectangle.
const palette = {path: 'M6,6L304,6L304,190L6,190Z', clips: [], opacity: 1};
function picker(x, field = palette, bottom = 300) {
    return [
        {path: `M6,0L304,0Q310,0 310,6L310,${bottom}L0,${bottom}L0,6Q0,0 6,0Z`, clips: []},
        field,
        {path: `M${x},20Q${x + 6},8 ${x + 12},20Q${x + 6},32 ${x},20Z`, clips: []},
    ];
}

test('a moving marker inside an opaque palette reuses the page mask through preparation and publication', async () => {
    const {handoff, requests} = fixture(webkitDocument(), true);
    const move = x => handoff.update(picker(x), 440, 860, 3);
    move(25);
    move(110);
    requests[0].resolve(); await drain();
    move(284);
    assert.equal(requests.length, 1);
    assert.equal(requests[0].disposed, false);
    // Only the key may ignore interior paths. Reevaluate the latest geometry at a new scale.
    handoff.setPixelRatio(4);
    assert.equal(requests[1].request.entries[2].path, picker(284)[2].path);
    assert.equal(requests[1].request.scale, 4);
    requests[1].resolve(); await drain();
    assert.equal(requests[0].disposed, true);
});

test('a self-clipped palette keeps its raster while a clipped ring changes position and path order', async () => {
    const {handoff, requests} = fixture(undefined, true);
    const field = {...palette, clips: [palette.path]};
    function move(x, first = false) {
        const [panel, background, marker] = picker(x, field);
        marker.clips = [`M${x},8L${x + 12},8L${x + 12},32L${x},32Z`];
        handoff.update(first ? [marker, panel, background] : [panel, background, marker], 412, 850, 3);
    }
    move(40);
    requests[0].resolve(); await drain();
    move(215, true);
    assert.equal(requests.length, 1);
    move(292);
    assert.equal(requests.length, 2);
});

test('WebKit keeps the same live mask canvas until the marker crosses an edge or the context is lost', () => {
    const doc = webkitDocument();
    const {handoff, element, requests} = fixture(doc, true);
    const move = x => handoff.update(picker(x), 440, 860, 2);
    move(12);
    const first = doc.contexts.get(canvasName(element));
    move(100);
    assert.equal(doc.contexts.get(canvasName(element)), first);
    first.isContextLost = () => true;
    move(110);
    assert.ok(released(first));
    const next = doc.contexts.get(canvasName(element));
    first.isContextLost = () => false;
    move(300);
    assert.ok(released(next));
    assert.equal(requests.length, 0);
    handoff.dispose();
});

test('the one-pixel inset follows device scale, and a return cancels an obsolete outside marker', async () => {
    const {handoff, requests} = fixture(undefined, true);
    const move = (x, scale) => handoff.update(picker(x), 440, 860, scale);
    move(20, 2);
    requests[0].resolve(); await drain();
    move(6.5, 2);
    assert.equal(requests.length, 1);
    handoff.setPixelRatio(1);
    requests[1].resolve(); await drain();
    move(20, 1);
    assert.equal(requests.length, 3);
    requests[2].resolve(); await drain();
    move(4, 1);
    move(48, 1);
    requests[3].resolve(); await drain();
    assert.equal(requests.length, 4);
    assert.ok(requests[3].disposed);
    assert.equal(handoff.retained, requests[2]);
});

test('changes outside the palette, clipping, alpha and non-rectangular transforms still require new masks', async () => {
    for (const field of [
        {...palette, opacity: 0.99},
        {...palette, clips: ['M6,6L40,6L40,190L6,190Z']},
        {...palette, clips: [palette.path, 'M6,6L40,6L40,190L6,190Z']},
        {...palette, path: 'M6,6L304,16L294,190L6,180Z'},
    ]) {
        const {handoff, requests} = fixture(undefined, true);
        handoff.update(picker(12, field), 440, 860, 3);
        requests[0].resolve(); await drain();
        handoff.update(picker(70, field), 440, 860, 3);
        assert.equal(requests.length, 2);
    }
    const {handoff, requests} = fixture(undefined, true);
    handoff.update(picker(12), 440, 860, 3);
    requests[0].resolve(); await drain();
    handoff.update(picker(25, palette, 310), 440, 860, 3);
    assert.equal(requests.length, 2);
    requests[1].resolve(); await drain();
    handoff.update(picker(45, {...palette, path: 'M16,6L314,6L314,190L16,190Z'}, 310), 440, 860, 3);
    assert.equal(requests.length, 3);
});

test('full translucent layers leave WebKit mask slots free for moving foreground shapes', () => {
    const doc = webkitDocument();
    const wash = {path: 'M-10,-20L130,-20L130,90L-10,90Z', clips: ['M0,0L83,0L83,48L0,48Z'], opacity: 0.5};
    const leaves = Array.from({length: 42}, () => fixture(doc));
    for (const {handoff, element, requests} of leaves) {
        handoff.update([wash, {...wash, opacity: 0.25}], 83, 48, 2);
        assert.equal(element.style.webkitMaskImage, 'linear-gradient(rgba(255,255,255,0.375), rgba(255,255,255,0.375))');
        assert.equal(element.style.webkitMaskSize, '83px 48px');
        assert.equal(requests.length, 0);
    }
    assert.equal(doc.contexts.size, 0);
    for (const {handoff, element, requests} of leaves.slice(0, 7)) {
        handoff.update([wash, ...coverage], 83, 48, 2);
        assert.ok(canvasName(element));
        assert.equal(requests.length, 0);
    }
    assert.equal(doc.contexts.size, 7);
    for (const {handoff, element} of leaves.slice(0, 7)) {
        handoff.update([...coverage, {...wash, opacity: 1}], 83, 48, 2);
        assert.equal(element.style.webkitMaskImage, 'linear-gradient(rgba(255,255,255,0), rgba(255,255,255,0))');
    }
    assert.ok([...doc.contexts.values()].every(released));
});

test('a scale change rechecks fractional raster edges and cancels a stale bitmap on return', async () => {
    const {element, handoff, requests} = fixture();
    handoff.update(entries('M0,0L200,0L200,50L0,50Z'), 199.5, 50, 2);
    const current = element.style.webkitMaskImage;
    assert.match(current, /rgba\(255,255,255,0\.5\)/);
    assert.equal(requests.length, 0);
    handoff.setPixelRatio(1);
    assert.equal(requests.length, 1);
    assert.equal(element.style.webkitMaskImage, current);
    handoff.setPixelRatio(2);
    assert.ok(requests[0].disposed);
    requests[0].resolve();
    await drain();
    assert.equal(element.style.webkitMaskImage, current);
    assert.equal(element.style.webkitMaskSize, '199.5px 50px');
});

test('a uniform mask cancels an older bitmap and keeps the scroller cutout separate', async () => {
    const {element, handoff, requests} = fixture();
    handoff.update(coverage, 100, 50, 1);
    const wash = entries('M0,0L2048,0L2048,2048L0,2048Z');
    handoff.update(wash, 100, 50, 1);
    const current = element.style.webkitMaskImage;
    assert.match(current, /rgba\(255,255,255,0\.5\)/);
    assert.ok(requests[0].disposed);
    requests[0].resolve();
    await drain();
    assert.equal(element.style.webkitMaskImage, current);
    const page = fixture(webkitDocument(), true);
    page.handoff.update(wash, 100, 50, 1);
    assert.ok(canvasName(page.element));
});

test('foreground screenshot keeps the original mask pixels after a WebKit slot is reused', () => {
    const {manager, element} = managerFixture();
    const doc = element.ownerDocument = webkitDocument();
    manager.updateElementMask(element, 1, coverage, 100, 100);
    const ctx = doc.contexts.get(canvasName(element));
    const live = {...element.style};
    const clone = {style: {...live}};
    const unrelated = {style: {webkitMaskImage: 'url(#other)'}};
    const target = {contains: leaf => leaf === element};
    let reads = 0;
    ctx.canvas.toDataURL = () => { reads++; return 'data:image/png;base64,QQ=='; };
    const apply = manager.snapshotMasks(target);
    assert.deepEqual(element.style, live);
    manager.removeElementMask(element, 1);
    manager.updateElementMask(element, 1, coverage, 90, 90);
    assert.equal(canvasName(element), canvasName(clone));
    ctx.canvas.toDataURL = () => assert.fail('slot changed owners before cloning');
    apply({querySelectorAll: () => [clone, unrelated]});
    assert.equal(reads, 1);
    assert.deepEqual(clone.style, {...live, webkitMaskImage: 'linear-gradient(white, white), url("data:image/png;base64,QQ==")'});
    assert.equal(unrelated.style.webkitMaskImage, 'url(#other)');
    assert.equal(element.style.webkitMaskImage, live.webkitMaskImage);
    manager.disposeMaskImages();
    assert.ok(released(ctx));
});

test('screen capture skips foreign leaves and tolerates unavailable mask readback', () => {
    const {manager, element} = managerFixture();
    const doc = element.ownerDocument = webkitDocument();
    manager.updateElementMask(element, 1, coverage, 100, 100);
    const ctx = doc.contexts.get(canvasName(element));
    let reads = 0;
    ctx.canvas.toDataURL = () => { reads++; throw Error('unavailable'); };
    const clone = {querySelectorAll: () => assert.fail('no captured mask')};
    manager.snapshotMasks({contains: () => false})(clone);
    assert.equal(reads, 0);
    manager.snapshotMasks({contains: () => true})(clone);
    assert.equal(reads, 1);
    assert.ok(canvasName(element));
    manager.disposeMaskImages();
});

test('WebKit paints clipped leaf coverage immediately and releases it for a rectangle', () => {
    const doc = webkitDocument();
    const {element, handoff, requests} = fixture(doc);
    const clip = 'M10,20L30,20L30,30L10,30Z';
    handoff.update([{...coverage[0], clips: [clip]}], 2048, 2048, 2);
    const ctx = doc.contexts.get(canvasName(element));
    assert.ok(ctx);
    assert.equal(element.style.webkitMaskImage, `linear-gradient(white, white), -webkit-canvas(${canvasName(element)})`);
    assert.deepEqual(ctx.canvas, {width: 42, height: 22});
    assert.deepEqual(ctx.paint, [coverage[0].path, 0.5, clip, [2, 0, 0, 2, -19, -39]]);
    assert.equal(element.style.webkitMaskPosition, '0px 0px, 9.5px 19.5px');
    assert.equal(element.style.webkitMaskSize, '2048px 2048px, 21px 11px');
    assert.equal(element.style.webkitMaskComposite, 'source-out');
    handoff.update([{...coverage[0], opacity: 0.25, clips: [clip]}], 2048, 2048, 2);
    assert.ok(released(ctx));
    const latest = doc.contexts.get(canvasName(element));
    assert.equal(latest.paint[1], 0.25);
    handoff.update([panel()], 200, 150, 2);
    assert.equal(element.style.webkitMaskImage, 'linear-gradient(white, white), linear-gradient(white, white)');
    assert.ok(released(latest));
    assert.equal(requests.length, 0);
});

test('synchronous WebKit coverage cancels stale bitmaps and survives until its replacement is ready', async () => {
    const doc = webkitDocument();
    const {element, handoff, requests} = fixture(doc);
    const update = width => handoff.update(coverage, width, 256, 2);
    update(769); // One more column than the per-crop limit.
    requests[0].resolve(); await drain();
    applied(element, coverage[0].path);
    update(770);
    update(768);
    const name = canvasName(element);
    const ctx = doc.contexts.get(name);
    assert.ok(ctx && requests.every(job => job.disposed));
    requests[1].resolve(); await drain();
    assert.equal(canvasName(element), name);
    update(771);
    assert.equal(canvasName(element), name);
    assert.deepEqual(ctx.canvas, {width: 1536, height: 512});
    requests[2].resolve(); await drain();
    applied(element, coverage[0].path);
    assert.ok(released(ctx));
});

test('WebKit uses the page offset only on the cropped scroller canvas', () => {
    const {element, handoff, requests} = fixture(webkitDocument(), true);
    handoff.update(coverage, 100, 100, 1);
    assert.ok(canvasName(element));
    assert.equal(element.style.webkitMaskPosition, '0px 0px, 0px calc(0px + var(--pax-page-y, 0px))');
    assert.equal(requests.length, 0);
    handoff.dispose();
});

test('an empty crop immediately clears the previous coverage and releases the slot', () => {
    const doc = webkitDocument();
    const {element, handoff, requests} = fixture(doc);
    handoff.update(coverage, 100, 100, 1);
    const previous = doc.contexts.get(canvasName(element));
    handoff.update(entries('M150,0L200,0L200,100L150,100Z'), 100, 100, 1);
    assert.equal(element.style.webkitMaskImage, 'linear-gradient(white, white)');
    assert.equal(element.style.webkitMaskSize, '100px 100px');
    assert.ok(released(previous));
    assert.equal(requests.length, 0);
});

test('unavailable WebKit CSS canvases use bitmap preparation', () => {
    for (const reason of ['CSS', 'missing', 'null']) {
        const doc = webkitDocument();
        if (reason === 'CSS') doc.defaultView.CSS.supports = () => false;
        if (reason === 'missing') delete doc.getCSSCanvasContext;
        if (reason === 'null') doc.getCSSCanvasContext = () => null;
        const {requests, handoff} = fixture(doc);
        handoff.update(coverage, 100, 100, 1);
        assert.equal(requests.length, 1, reason);
        assert.equal(doc.contexts.size, 0, reason);
        handoff.dispose();
    }
});

test('a lost WebKit context leaves the previous mask in place until bitmap handoff', async () => {
    const doc = webkitDocument();
    const {requests, element, handoff} = fixture(doc);
    handoff.update(coverage, 100, 100, 1);
    const current = canvasName(element);
    assert.ok(current);
    const create = doc.getCSSCanvasContext.bind(doc);
    doc.getCSSCanvasContext = (...args) => Object.assign(create(...args), {isContextLost: () => true});
    handoff.update(coverage, 120, 120, 1);
    assert.equal(canvasName(element), current);
    assert.equal(requests.length, 1);
    assert.equal([...doc.contexts.values()].filter(released).length, 1);
    requests[0].resolve();
    await drain();
    assert.equal(canvasName(element), undefined);
    assert.ok([...doc.contexts.values()].every(released));
    handoff.dispose();
});

test('WebKit canvas names and pixels are bounded per document and recover after failure and disposal', () => {
    for (const [limit, width] of [[32, 10], [6, 512]]) {
        const doc = webkitDocument();
        const paint = (owner = doc, w = width) => {
            const leaf = fixture(owner);
            leaf.handoff.update(coverage, w, 256, 2);
            return leaf;
        };
        const create = doc.getCSSCanvasContext;
        doc.getCSSCanvasContext = (...args) => ({...create(...args), fill() {throw new Error('paint failed');}});
        const failed = paint();
        assert.equal(failed.requests.length, 1);
        assert.ok([...doc.contexts.values()].every(released));
        doc.getCSSCanvasContext = create;
        const leaves = Array.from({length: limit}, () => paint());
        const names = leaves.map(leaf => canvasName(leaf.element));
        assert.ok(names.every(Boolean));
        assert.equal(new Set(names).size, limit);
        assert.equal(paint(doc, 1).requests.length, 1);
        assert.ok(canvasName(paint(webkitDocument()).element));
        leaves[0].handoff.dispose();
        assert.ok(released(doc.contexts.get(names[0])));
        const next = canvasName(paint().element);
        assert.ok(next);
        if (limit === 32) assert.equal(next, names[0]);
    }
});

test('Safari scroller mask keeps both images bounded and offsets only the cropped occluder', () => {
    const element = {style:{}};
    const handoff = new PreparedMaskImage(element, () => assert.fail('rectangular cutout needs no bitmap'), true);
    handoff.update([{path:'M10,4L120,4L120,64L10,64Z', opacity:1, clips:[]}], 440, 796, 3);
    assert.equal(element.style.webkitMaskSize, '440px 796px, 110px 60px');
    assert.equal(element.style.webkitMaskPosition, '0px 0px, 10px calc(4px + var(--pax-page-y, 0px))');
    assert.equal(element.style.webkitMaskRepeat, 'var(--pax-mask-base-repeat, no-repeat), no-repeat');
    assert.equal(element.style.maskComposite, 'subtract');
});

test('rectangular Safari masks are synchronous and follow dimensions without preparation', () => {
    const {manager, element, requests} = managerFixture();
    manager.updateElementMask(element, 7, [panel()], 200, 150);
    assert.equal(element.style.webkitMaskImage, 'linear-gradient(white, white), linear-gradient(white, white)');
    assert.equal(element.style.webkitMaskSize, '200px 150px, 200px 80px');
    manager.updateElementMask(element, 7, [panel(13)], 200, 160);
    assert.equal(element.style.webkitMaskSize, '200px 160px, 200px 13px');
    manager.updateMaskPixelRatio(3);
    assert.equal(requests.length, 0);
    manager.removeElementMask(element, 7);
    assert.equal(element.style.webkitMaskImage, '');
});

for (const complete of ['resolve', 'reject']) {
    test(`obsolete raster ${complete} cannot regress synchronous coverage or block a later raster`, async () => {
        const {handoff, element, requests} = fixture();
        handoff.update([panel()], 200, 150, 2);
        handoff.update(entries('old-animation'), 200, 150, 2);
        handoff.update([panel(), {path: 'M10,10L20,10L15,20Z', clips: []}], 200, 150, 2);
        assert.equal(requests[0].disposed, true);
        assert.equal(element.style.webkitMaskSize, '200px 150px, 200px 80px');
        handoff.update(entries('new-complex-shape'), 200, 150, 2);
        const pending = handoff.pending;
        if (complete === 'resolve') requests[0].resolve();
        else requests[0].reject(new Error('obsolete'));
        await drain();
        assert.equal(element.style.webkitMaskSize, '200px 150px, 200px 80px');
        assert.equal(handoff.pending, pending);
        assert.equal(handoff.failedKey, undefined);
        requests[1].resolve(); await drain();
        applied(element, 'new-complex-shape');
    });
}

test('a synchronous replacement releases the previous bitmap and late jobs stay cancelled after disposal', async () => {
    const {handoff, element, requests} = fixture();
    handoff.update(entries(), 200, 150, 2); requests[0].resolve(); await drain();
    handoff.update(entries('pending'), 200, 150, 2);
    handoff.update([panel()], 200, 150, 2);
    assert.ok(requests.every(job => job.disposed));
    assert.equal(handoff.retained, undefined);
    handoff.dispose(); element.style.webkitMaskImage = 'new owner';
    requests[1].resolve(); await drain();
    assert.equal(element.style.webkitMaskImage, 'new owner');
});

test('native deletion cancels pending masks before forgetting its ID', async () => {
    const {manager, element, requests} = managerFixture();
    const {NativeElementPool} = load('native-element-pool');
    const pool = Object.create(NativeElementPool.prototype);
    Object.assign(pool, {layers: manager, nodesLookup: new Map([[9, element]])});
    manager.updateElementMask(element, 9, entries(), 100, 100);
    pool.forgetNativeElement(9);
    assert.equal(pool.nodesLookup.size, 0);
    assert.equal(manager.maskImages.size, 0);
    requests[0].resolve(); await drain();
    assert.equal(element.style.webkitMaskImage, '');
});

test('host disposal cancels mask preparation before detaching its mount', async () => {
    const {manager, element, requests} = managerFixture();
    const {NativeElementPool} = load('native-element-pool');
    const pool = Object.create(NativeElementPool.prototype);
    Object.assign(pool, {layers: manager, resizeObserver: {disconnect() {}},
        uninstallPageScrollActivityListeners() {}, setDocumentPageScrollMode() {},
        invalidateSurfaceHostObservation() {},
    });
    for (const name of ['canvases', 'admittedPlans', 'layerCanvasPlanCache', 'nodesLookup', 'nativeVideos', 'compositorSurfaces', 'textStates',
        'pendingTextPresentation', 'scrollerHosts', 'scrollerMeasurementStates', 'presentationRecords',
        'pendingScrollerUpdates']) pool[name] = new Map();
    manager.updateElementMask(element, 9, entries(), 100, 100);
    pool.mount = {set innerHTML(value) {assert.equal(manager.maskImages.size, 0);}};
    pool.dispose(); element.style.webkitMaskImage = 'next mount';
    requests[0].resolve(); await drain();
    assert.equal(element.style.webkitMaskImage, 'next mount');
});
