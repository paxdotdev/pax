import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';
import {transformSync} from 'esbuild';
import {surfaceRequire} from './surface-test-loader.mjs';

class Element {
    dataset = {}; style = {}; children = []; parentElement;
    hasAttribute(name) { return name.slice(5).replace(/-([a-z])/g, (_, c) => c.toUpperCase()) in this.dataset; }
    closest(selector) {
        return this.hasAttribute(selector.slice(1, -1)) ? this : this.parentElement?.closest(selector);
    }
    appendChild(child) {
        child.parentElement?.removeChild(child);
        child.parentElement = this;
        this.children.push(child);
    }
    removeChild(child) { this.children = this.children.filter(c => c !== child); child.parentElement = undefined; }
    removeAttribute(name) { delete this.dataset[name.slice(5).replace(/-([a-z])/g, (_, c) => c.toUpperCase())]; }
}
function load(file) {
    const module = {exports: {}};
    const source = readFileSync(new URL(`../src/classes/${file}.ts`, import.meta.url), 'utf8');
    vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code, {
        module, exports: module.exports, HTMLElement: Element, performance,
        require: name => name === './layer' ? {Layer} : name === './surface-host-policy' ? surfaceRequire(name) : ({releaseCanvasBacking() {}}),
    });
    return module.exports;
}
const {Layer} = load('layer');
const {RenderLayerManager} = load('render-layer-context');

function islandManager() {
    const manager = Object.create(RenderLayerManager.prototype);
    manager.scrollerIslandHosts = new Map();
    manager.pendingLayerIslandClaims = new Map();
    manager.layerIslandOwners = new Map();
    manager.parentFrameHosts = new Map();
    manager.containers = new Map();
    manager.disposeMaskImages = () => {};
    manager.effects = {cleanUp() {}};
    return manager;
}

test('only registered scroller native hosts receive compositing promotion', () => {
    const manager = islandManager();
    const canvasHost = new Element(), nativeHost = new Element(), text = new Element();
    const projected = 'matrix3d(1,0,0,0.002,0,1,0,0,0,0,1,0,0,0,0,1)';
    text.style.transform = projected;
    text.style.willChange = 'auto';
    nativeHost.style.transform = 'matrix(1,0,0,1,0,-3000)';
    nativeHost.style.zIndex = '1';
    nativeHost.appendChild(text);
    manager.registerParentFrameHost(1, nativeHost);
    assert.equal(nativeHost.style.willChange, undefined, 'ordinary native parent hosts are unchanged');
    manager.registerScrollerIslandHosts(1, canvasHost, nativeHost);
    assert.equal(nativeHost.style.willChange, 'transform');
    assert.equal(nativeHost.style.transform, 'matrix(1,0,0,1,0,-3000)');
    assert.equal(nativeHost.style.zIndex, '1');
    assert.equal(canvasHost.style.willChange, undefined);
    assert.equal(text.style.willChange, 'auto');
    assert.equal(text.style.transform, projected, 'promotion does not flatten projected leaves');
    manager.unregisterScrollerIslandHosts(1, canvasHost, nativeHost);
    assert.equal(nativeHost.style.willChange, '');
});

test('host replacement, stale teardown, and manager disposal release only owned promotion', () => {
    const manager = islandManager();
    const oldCanvas = new Element(), oldNative = new Element();
    const newCanvas = new Element(), newNative = new Element();
    manager.registerScrollerIslandHosts(1, oldCanvas, oldNative);
    manager.registerScrollerIslandHosts(1, newCanvas, newNative);
    assert.equal(oldNative.style.willChange, '', 'pooled/replaced host must not retain the hint');
    assert.equal(newNative.style.willChange, 'transform');
    manager.unregisterScrollerIslandHosts(1, oldCanvas, oldNative);
    assert.equal(newNative.style.willChange, 'transform', 'late teardown must not demote the replacement');
    manager.cleanUp();
    assert.equal(newNative.style.willChange, '');
    assert.equal(manager.scrollerIslandHosts.size, 0);
});

test('frame movement updates clips without rescanning descendant opacity', () => {
    const manager = Object.create(RenderLayerManager.prototype);
    const container = {
        styles: {clipContent:true, opacity:1, width:100, height:100, transform:[1,0,0,1,0,0]},
        update(patch) { Object.assign(this.styles, patch); },
        clipPathData() { return this.styles.clipContent ? String(this.styles.transform) : undefined; },
        clipPathId: () => 'clip-1',
        clipPathValue() { return this.styles.clipContent ? 'url(#clip-1)' : 'none'; },
    };
    const clips = [], applies = [];
    manager.containers = new Map([[1, container]]);
    manager.effects = {updateClipPath: (...args) => clips.push(args)};
    manager.applyContainerClipPath = (...args) => applies.push(args);
    manager.updateContainer(1, {transform:[1,0,0,1,0,50]});
    assert.deepEqual(applies, [[1,false]]);
    assert.equal(clips.length, 1);
    manager.updateContainer(1, {opacity:0.5});
    assert.deepEqual(applies.at(-1), [1,true]);
    assert.equal(clips.length, 1, 'opacity alone does not rewrite SVG clips');
    manager.updateContainer(1, {width:120});
    assert.equal(applies.length, 3, 'same explicit path still updates WebKit mask dimensions');
    manager.updateContainer(1, {clipContent:false});
    assert.equal(clips.at(-1)[1], undefined);
    const calls = applies.length;
    manager.updateContainer(1, {transform:[1,0,0,1,0,80]});
    assert.equal(applies.length, calls, 'unclipped transform-only changes need no DOM work');
});
const surface = (id, replayPriority = 0) => ({id, key: id, left: 0, top: 0, width: 100, height: 100, replayPriority});
const plan = (...surfaces) => ({layerId: 0, active: true, surfaces});

function harness(capacity) {
    const map = new Map(), free = [], leased = new Set();
    let allocated = 0, misses = 0;
    const pool = {
        reserveBacking: () => true,
        checkout() {
            const available = free.findIndex(canvas => !leased.has(canvas));
            if (available >= 0) return free.splice(available, 1)[0];
            if (allocated === capacity) { misses++; return null; }
            allocated++;
            return new Element();
        },
        release(canvas) { canvas.parentElement?.removeChild(canvas); free.push(canvas); },
    };
    const layers = Array.from({length: 3}, (_, id) => {
        const host = new Element();
        host.dataset.role = 'scroller-canvas-host';
        host.dataset.viewportVisible = id === 1 ? 'true' : 'false';
        const layer = new Layer({getFromPool: () => new Element()});
        layer.build(host, id, map, pool);
        return layer;
    });
    const manager = Object.create(RenderLayerManager.prototype);
    manager.layers = layers;
    return {map, free, leased, layers, manager, misses: () => misses};
}

test('a hidden loader releases both displayed and prepared tile backings', () => {
    const displayed = harness(1);
    const prepared = harness(1);
    displayed.manager.preparationLayers = prepared.layers;
    for (const [view, name] of [[displayed, 'displayed'], [prepared, 'prepared']]) {
        view.layers[1].setCanvasPlan(plan(surface(name)));
        view.layers[1].syncCanvasLayout();
        assert.ok(view.map.has(name));
    }
    displayed.manager.detachCanvases();
    displayed.manager.detachCanvases();
    for (const view of [displayed, prepared]) {
        assert.equal(view.map.size, 0);
        assert.equal(view.free.length, 1);
        assert.ok(view.layers[1].native.parentElement);
    }
});

test('retire across all layers and release GPU ownership before any replacement checkout', () => {
    const h = harness(2);
    h.layers[2].setCanvasPlan(plan(surface('survivor'), surface('old')));
    h.layers[2].syncCanvasLayout();
    const survivor = h.map.get('survivor');
    h.leased.add(h.map.get('old'));
    const plans = [plan(), plan(surface('new')), plan(surface('survivor'))];
    h.manager.syncLayerCanvasLayouts(id => plans[id], retired => {
        assert.deepEqual(Array.from(retired), [2]);
        assert.equal(h.map.has('new'), false);
        h.leased.clear(); // synchronous renderer refresh drops obsolete surfaces
    });
    assert.equal(h.misses(), 0);
    assert.ok(h.map.has('new'));
    assert.equal(h.map.get('survivor'), survivor);
});

test('lost snapshots renew only their own lease, after release, even on an unchanged plan', () => {
    const {NativeElementPool} = load('native-element-pool');
    const h = harness(2);
    const pool = Object.create(NativeElementPool.prototype);
    pool.canvases = h.map;
    let wakes = 0;
    pool.setSurfaceWorkWake(() => { wakes++; });
    const row = plan(surface('lost'), surface('live'));
    const sync = retired => h.manager.syncLayerCanvasLayouts(id => id === 1 ? row : plan(), retired);
    sync();
    const lost = h.map.get('lost'), live = h.map.get('live');
    for (const tile of [lost, live]) {
        tile.dataset.surfaceConfiguredGeneration = tile.dataset.surfaceGeneration;
        tile.dataset.surfaceSubmittedRevision = tile.dataset.surfaceContentRevision;
    }
    const before = lost.dataset.surfaceGeneration, survivor = {...live.dataset};
    h.leased.add(lost);
    pool.requeueLostSurface(lost);
    assert.equal(wakes, 1);
    assert.equal(pool.surfacePlanPending, true);
    assert.equal(lost.dataset.surfaceSubmittedRevision, undefined);
    sync(retired => {
        assert.deepEqual([...retired], [1]);
        assert.equal(h.map.has('lost'), false);
        h.leased.clear();
    });
    assert.equal(h.misses(), 0);
    assert.notEqual(h.map.get('lost').dataset.surfaceGeneration, before);
    assert.equal(h.map.get('lost').dataset.surfaceConfiguredGeneration, undefined);
    assert.equal(h.map.get('lost').dataset.surfaceSubmittedRevision, undefined);
    assert.equal(h.map.get('live'), live);
    assert.deepEqual(live.dataset, survivor);
    // A regular submission can win the race with the next layout.
    pool.requeueLostSurface(live);
    live.dataset.surfaceSubmittedRevision = live.dataset.surfaceContentRevision;
    sync(() => assert.fail('a fresh submission must keep its lease'));
    assert.deepEqual(live.dataset, survivor);
});

test('visible layers allocate before warm layers regardless of numeric layer order', () => {
    const h = harness(1);
    h.manager.syncLayerCanvasLayouts(id => plan(surface(`layer-${id}`)));
    assert.ok(h.map.has('layer-1'));
    assert.equal(h.map.has('layer-0'), false);
});

test('global materialization rank beats layer-local optional ordering', () => {
    const h = harness(2);
    const plans = [plan(surface('first-visible', -2), surface('optional', 1)),
        plan(surface('second-visible', -1)), plan()];
    h.manager.syncLayerCanvasLayouts(id => plans[id]);
    assert.ok(h.map.has('first-visible'));
    assert.ok(h.map.has('second-visible'));
    assert.equal(h.map.has('optional'), false);
});

test('single-layer turnover retires first and prioritizes visible tiles', () => {
    const h = harness(1);
    const layer = h.layers[1];
    layer.setCanvasPlan(plan(surface('old')));
    layer.syncCanvasLayout();
    layer.setCanvasPlan(plan(surface('warm', 2), surface('visible', 0)));
    layer.syncCanvasLayout();
    assert.ok(h.map.has('visible'));
    assert.equal(h.map.has('old'), false);
});

test('an in-flight owner blocks reuse until it releases; unchanged plans retry', () => {
    const h = harness(1);
    const layer = h.layers[1];
    layer.setCanvasPlan(plan(surface('old')));
    layer.syncCanvasLayout();
    h.leased.add(h.map.get('old'));
    layer.setCanvasPlan(plan(surface('new')));
    layer.syncCanvasLayout();
    assert.equal(h.map.has('new'), false);
    h.leased.clear();
    layer.syncCanvasLayout();
    assert.ok(h.map.has('new'));
});

test('priority-only plan changes update the canvas without replacing its lease', () => {
    const h = harness(1);
    const layer = h.layers[1];
    layer.setCanvasPlan(plan(surface('tile', 2)));
    layer.syncCanvasLayout();
    const canvas = h.map.get('tile');
    const generation = canvas.dataset.surfaceGeneration;
    layer.setCanvasPlan(plan(surface('tile', 0)));
    layer.syncCanvasLayout();
    assert.equal(canvas.dataset.replayPriority, '0');
    assert.equal(canvas.dataset.surfaceGeneration, generation);
});

test('a reused WebGPU canvas stays hidden before lease acquisition; retained tiles stay visible', () => {
    const h = harness(1), layer = h.layers[1];
    layer.setCanvasPlan(plan(surface('old')));
    layer.syncCanvasLayout();
    const canvas = h.map.get('old');
    canvas.dataset.paxSurfaceOwners = '0';
    canvas.style.visibility = ''; // former submission / object-manager style reset
    layer.setCanvasPlan(plan(surface('new')));
    layer.syncCanvasLayout();
    assert.equal(h.map.get('new'), canvas);
    assert.equal(canvas.style.visibility, 'hidden', 'do not wait for async GPU initialization to hide old pixels');
    canvas.dataset.paxSurfaceOwners = '1';
    canvas.style.visibility = ''; // first submission by the current lease
    layer.setCanvasPlan(plan(surface('new', 2)));
    layer.syncCanvasLayout();
    assert.equal(canvas.style.visibility, '', 'priority/layout updates must not hide valid same-owner coverage');
});

test('content-origin recenter preserves painted coverage without a new lease or content revision', () => {
    const h = harness(2);
    const layer = h.layers[1];
    const descriptor = {...surface('layer-4-cell-33-0'), left:41184, width:1248,
        surfaceSignature:'cell:33,0:1248x100:scroller:511',
        transformSignature:'41184,0', hostSignature:'scroller:511'};
    layer.setCanvasPlan(plan(descriptor));
    layer.syncCanvasLayout();
    const canvas = h.map.get(descriptor.id);
    canvas.dataset.surfaceSubmittedRevision = canvas.dataset.surfaceContentRevision;
    const revision = canvas.dataset.surfaceContentRevision, generation = canvas.dataset.surfaceGeneration;
    // The native host moves coordinates, not the content-anchored descriptor.
    canvas.parentElement.style.translate = '-16082px 0px';
    layer.setCanvasPlan(plan({...descriptor}));
    layer.syncCanvasLayout();
    assert.equal(h.map.get(descriptor.id), canvas);
    assert.equal(canvas.dataset.surfaceGeneration, generation);
    assert.equal(canvas.dataset.surfaceContentRevision, revision);
    assert.equal(canvas.dataset.surfaceSubmittedRevision, revision);
    assert.equal(canvas.dataset.tileOriginX, '41184');
    assert.equal(h.free.length, 0);
    // An actual content geometry change must still invalidate the submitted revision.
    layer.setCanvasPlan(plan({...descriptor, width:1000, surfaceSignature:'resized'}));
    layer.syncCanvasLayout();
    assert.notEqual(canvas.dataset.surfaceContentRevision, revision);
});

test('preparing a retained private tile preserves the displayed rectangle', () => {
    const h = harness(1), layer = h.layers[1];
    layer.native.parentElement.dataset.paxPrivateTiles = 'gpu-copy';
    layer.setCanvasPlan(plan(surface('tile')));
    layer.syncCanvasLayout();
    const canvas = h.map.get('tile');
    assert.equal(canvas.dataset.paxBitmapFront, 'gpu-copy');
    Object.assign(canvas.style, {left:'0px', top:'0px', width:'100px', height:'100px'});
    layer.setCanvasPlan(plan({...surface('tile'), left:5, top:8, width:80, height:60,
        surfaceSignature:'80x60', transformSignature:'5,8'}));
    layer.syncCanvasLayout();
    assert.deepEqual([canvas.dataset.tileOriginX, canvas.dataset.tileOriginY,
        canvas.dataset.logicalWidth, canvas.dataset.logicalHeight], ['5', '8', '80', '60']);
    assert.deepEqual([canvas.style.left, canvas.style.top, canvas.style.width, canvas.style.height],
        ['0px', '0px', '100px', '100px']);
});

test('same-ID geometry and allocation metadata update in place; settled no-ops stay idle', () => {
    const h = harness(1);
    const layer = h.layers[1];
    let configurations = 0;
    const configure = layer.configureCanvas.bind(layer);
    layer.configureCanvas = (...args) => { configurations++; configure(...args); };
    const descriptor = {...surface('tile'), backingWidth: 200, backingHeight: 200};
    layer.setCanvasPlan({...plan(descriptor), densityPending: true});
    layer.syncCanvasLayout();
    const canvas = h.map.get('tile');
    const generation = canvas.dataset.surfaceGeneration;
    layer.setCanvasPlan({...plan({...descriptor}), densityPending: false});
    layer.syncCanvasLayout();
    assert.equal(configurations, 1, 'observation state alone does not touch the DOM');

    for (const [field, value, dataset] of [
        ['backingWidth', 100, 'expectedBackingWidth'],
        ['left', 20, 'tileOriginX'], ['width', 80, 'logicalWidth'],
        ['key', 'replacement', 'tileKey'], ['densityClamped', true, 'densityClamped'],
    ]) {
        descriptor[field] = value;
        layer.setCanvasPlan(plan({...descriptor}));
        const previous = configurations;
        layer.syncCanvasLayout();
        assert.equal(configurations, previous + 1);
        assert.equal(canvas.dataset[dataset], String(value));
        assert.equal(canvas.dataset.surfaceGeneration, generation, 'same tile retains its lease');
        layer.syncCanvasLayout();
        assert.equal(configurations, previous + 1);
    }
});

test('prepared tiles follow the incoming scroller while native overlays keep their displayed parents', () => {
    const h = harness(2);
    const m = h.manager;
    m.preparationLayers = [];
    m.canvasMap = h.map;
    m.objectManager = {getFromPool: () => new Element(), returnToPool() {}};
    m.parent = new Element();
    const drawer = h.layers[1].native.parentElement;
    const survivor = h.layers[2].native.parentElement;
    m.scrollerIslandHosts = new Map([[9, {canvasHost:drawer}], [7, {canvasHost:survivor}]]);
    m.setCanvasOwners([null, 9, 7]);
    const plans = [plan(), plan(surface('slot-1')), plan(surface('slot-2'))];
    m.syncLayerCanvasLayouts(id => plans[id]);
    assert.equal(h.map.get('slot-1').parentElement, drawer);
    const old = h.map.get('slot-1');

    m.setCanvasOwners([null, 7]);
    m.syncLayerCanvasLayouts(id => plans[id]);
    assert.equal(h.map.has('slot-2'), false);
    assert.equal(old.parentElement, undefined);
    assert.equal(h.map.get('slot-1').parentElement, survivor);
    assert.equal(h.layers[1].native.parentElement, drawer);

    const displayedOwner = h.map.get('slot-1');
    m.scrollerIslandHosts.set(11, {canvasHost:survivor});
    m.setCanvasOwners([null, 11]);
    m.syncLayerCanvasLayouts(id => plans[id]);
    assert.equal(displayedOwner.parentElement, undefined);
    assert.notEqual(h.map.get('slot-1').dataset.surfaceGeneration, displayedOwner.dataset.surfaceGeneration);
});
