import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';
import {transformSync} from 'esbuild';

function load(path, require = () => ({}), browser = {}) {
    const module = {exports: {}};
    const source = readFileSync(new URL(path, import.meta.url), 'utf8');
    vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code,
        {module, exports: module.exports, require, window:{innerWidth:1000,innerHeight:900}, ...browser});
    return module.exports;
}

test('ordinary preparation follows the pinch-zoomed area in DOM viewport coordinates', () => {
    const window = {innerWidth:1000, innerHeight:800, scrollX:150, scrollY:900,
        visualViewport:{offsetLeft:35, offsetTop:80, width:400, height:300}};
    const {NativeElementPool} = load('../src/classes/native-element-pool.ts',
        () => ({isIOSWebKitBrowser:() => false}), {window});
    const pool = Object.create(NativeElementPool.prototype);
    assert.deepEqual({...pool.preparationViewport().bounds}, {left:35, top:80, right:435, bottom:380});
});

function pageScrollHarness(width, height, userAgent = 'Chrome/140.0') {
    const window = {innerWidth: width, innerHeight: height};
    const root = {clientWidth: width, clientHeight: height};
    const browser = {window, document: {documentElement: root}, navigator: {userAgent}};
    const policy = load('../src/classes/surface-host-policy.ts', undefined, browser);
    const {NativeElementPool} = load('../src/classes/native-element-pool.ts',
        name => name === './surface-host-policy' ? policy : {}, browser);
    const {pool, state, leaf, update} = harness(false, NativeElementPool);
    delete pool.shouldDelegateToPageScroll;
    pool.allowPageScroll = true;
    pool.setLayoutViewport(width, height);
    Object.assign(state, {isRootScroller: true, contentLayerId: 1, clipContent: true, transform: [1, 0, 0, 1, 0, 0],
        viewportWidth: width, viewportHeight: height, contentWidth: width, contentHeight: 7303,
        delegatesToPageScroll: false});
    const owns = (patch = {}) => pool.shouldDelegateToPageScroll(leaf, patch, state);
    return {pool, state, window, root, owns, update};
}

test('only a clipped, viewport-aligned, vertical desktop root delegates to the document', () => {
    const {pool, state, owns} = pageScrollHarness(1280, 800);
    assert.equal(owns(), true);
    pool.allowPageScroll = false;
    assert.equal(owns(), false, 'an embedded application must not take its host document');
    pool.allowPageScroll = true;
    assert.equal(owns({clipContent: false}), false);
    assert.equal(owns({sizeInnerPaneX: 1600}), false, 'horizontal overflow remains element-owned');
    assert.equal(owns({sizeInnerPaneY: 800}), false, 'no vertical travel');
    assert.equal(owns({contentOriginX: 100}), false);
    assert.equal(owns({contentOriginY: -100}), false);
    assert.equal(owns({sizeY: 680}), false);
    assert.equal(owns({sizeX: 900, sizeInnerPaneX: 900}), false);
    assert.equal(owns({contentOriginY: 500}), false, 'a rebased pane needs its local offset');
    const plane = [720, 0, 0, 0, 0, 720, 0, 0, -640, -400, 0, -1, 0, 0, 1, 720];
    assert.equal(owns({presentationProjection: plane}), true, 'a camera at the native scale of the viewport plane');
    assert.equal(owns({presentationProjection: plane.with(0, 600)}), false);
    state.contentLayerId = undefined;
    assert.equal(owns(), false, 'an element without a content layer stays local');
    state.contentLayerId = 1;
    state.isRootScroller = false;
    assert.equal(owns(), false, 'even a viewport-sized nested Scroller is local');
});

test('the root accepts floating-point noise and rejects translation, scale and shear', () => {
    const {owns} = pageScrollHarness(1280, 800);
    const epsilon = Number.EPSILON;
    assert.equal(owns({transform: [1 + epsilon, -epsilon, epsilon, 1, 0, 0]}), true);
    assert.equal(owns({transform: [1, 0, 0, 1, 0, 24]}), false);
    assert.equal(owns({transform: [0.99, 0, 0, 1, 0, 0]}), false);
    assert.equal(owns({transform: [1, 0, 0.01, 1, 0, 0]}), false);
});

test('root eligibility tracks clipping, projection and parent changes across partial updates', () => {
    const {pool, update} = pageScrollHarness(1280, 800);
    const decisions = [];
    pool.setPageScrollDelegation = (_id, _leaf, _state, active) => decisions.push(active);
    update({borderRadius: 16});
    update({sizeInnerPaneY: 5000});
    update({borderRadius: 0});
    update({presentationProjection: [1, 0, 0, 0.001, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]});
    update({sizeInnerPaneY: 6000});
    update({presentationProjection: []});
    update({parentFrame: 9});
    update({sizeInnerPaneY: 5800});
    update({parentFrame: null});
    assert.deepEqual(decisions, [false, false, true, false, false, true, false, false, true]);
});

test('a classic desktop scrollbar preserves delegation as the layout narrows', () => {
    const {pool, root, state, owns} = pageScrollHarness(1280, 800);
    assert.equal(owns(), true);
    state.delegatesToPageScroll = true;
    // The document now scrolls. innerWidth still includes the scrollbar.
    root.clientWidth = 1263;
    pool.setLayoutViewport(1263, 800);
    assert.equal(owns({sizeX: 1263, sizeInnerPaneX: 1263}), true);
    state.viewportWidth = state.contentWidth = 1263;
    assert.equal(owns({sizeInnerPaneY: 4000}), true, 'later content-only update');
    assert.equal(owns({sizeInnerPaneX: 1280}), false, 'fixed-width content now overflows horizontally');
    state.delegatesToPageScroll = false;
    assert.equal(owns(), true, 'a page with a reserved gutter can also acquire ownership');
});

test('a fixed pane that needs the gutter stays local until the window or content fits', () => {
    for (const resizeWindow of [true, false]) {
        const {pool, root, window, state, owns} = pageScrollHarness(1280, 800);
        assert.equal(owns(), true);
        state.delegatesToPageScroll = true;
        root.clientWidth = 1263;
        assert.equal(owns(), true, 'the browser changed width before the engine received a resize');
        pool.setLayoutViewport(1263, 800);
        assert.equal(owns({sizeX: 1263}), false);
        state.delegatesToPageScroll = false;
        root.clientWidth = 1280;
        pool.setLayoutViewport(1280, 800);
        assert.equal(owns(), false, 'giving back the gutter cannot start another resize cycle');
        if (resizeWindow) {
            root.clientWidth = window.innerWidth = 1299;
            assert.equal(owns({sizeX: 1299}), true);
        } else {
            assert.equal(owns({sizeInnerPaneX: 1250}), true);
        }
    }
});

test('updating a nested snap shelf leaves document snapping intact until release', () => {
    const root = {style: {}};
    const document = {documentElement: root, body: {style: {}}};
    const {NativeElementPool} = load('../src/classes/native-element-pool.ts', undefined, {document});
    const pool = Object.create(NativeElementPool.prototype);
    const leaf = id => ({style: {}, getAttribute: () => String(id)});
    const page = leaf(1), shelf = leaf(2), pageState = {}, shelfState = {};
    let cleared = 0;
    Object.assign(pool, {allowPageScroll: true, renderSnapMarkers() {},
        pageSnapHost: {replaceChildren() {cleared++;}}});
    pool.syncScrollerSnap({snapPointsY: [0, 400, 800]}, pageState, page, {}, true);
    pool.syncScrollerSnap({snapPointsX: [0, 240]}, shelfState, shelf, {}, false);
    pool.syncScrollerSnap({}, shelfState, shelf, {}, false);
    assert.equal(root.style.scrollSnapType, 'y mandatory');
    assert.equal(shelf.style.scrollSnapType, 'x mandatory');
    assert.equal(cleared, 0);
    pool.syncScrollerSnap({}, pageState, page, {}, false);
    assert.equal(root.style.scrollSnapType, '');
    assert.equal(page.style.scrollSnapType, 'y mandatory');
    assert.equal(cleared, 1);
});

test('a wheel over a fixed control supersedes a queued page seek but a shelf retains its own input', () => {
    class Element {}
    const {NativeElementPool} = load('../src/classes/native-element-pool.ts', undefined, {Element});
    const pool = Object.create(NativeElementPool.prototype);
    const field = new Element();
    const shelf = {getAttribute: () => '3'};
    pool.nodesLookup = new Map([[3, shelf]]);
    field.closest = () => null;
    assert.equal(pool.nativeScrollerForTarget(field), undefined);
    pool.activePageScrollScrollerId = 2;
    assert.equal(pool.nativeScrollerForTarget(field), 2);
    field.closest = () => shelf;
    assert.equal(pool.nativeScrollerForTarget(field), 3);
});

test('a delegated desktop root and its nested shelf stay visible several screens down the page', () => {
    const {pool, state, window} = pageScrollHarness(1280, 800);
    pool.activePageScrollScrollerId = 1;
    state.delegatesToPageScroll = true;
    Object.assign(window, {scrollX: 0, scrollY: 2700});
    const sample = pool.preparationViewport();
    const rect = (top, height) => ({left: 0, top, right: 1280, bottom: top + height});
    const measure = leaf => leaf.rect;
    const page = pool.preparationBounds(1, {rect: rect(-2700, 800)}, state, sample, measure);
    const shelf = pool.preparationBounds(2, {rect: rect(100, 200)}, {isRootScroller: false}, sample, measure);
    assert.equal(page.top, sample.bounds.top);
    assert.equal(page.bottom, sample.bounds.bottom);
    assert.equal(shelf.top - page.top, 100);
    assert.equal(shelf.bottom - page.top, 300);
});

test('delegated root scroll survives Safari toolbar changes but not a resized or nested scroller', () => {
    const {window, root, pool, state, owns} = pageScrollHarness(440, 796, 'iPhone AppleWebKit Safari');
    assert.equal(owns(), true);
    root.clientHeight = window.innerHeight = 876;
    assert.equal(owns(), false, 'a new owner must initially fill the actual viewport');
    state.delegatesToPageScroll = true;
    assert.equal(owns(), true, 'toolbar collapse does not give scrolling back to the element');
    assert.equal(owns({sizeY:500}), false, 'an authored smaller viewport still relinquishes ownership');
    assert.equal(owns({sizeInnerPaneX:640}), false);
    root.clientWidth = window.innerWidth = 876;
    root.clientHeight = window.innerHeight = 440;
    pool.setLayoutViewport(876, 440);
    assert.equal(owns(), false, 'old portrait bounds no longer match landscape');
    assert.equal(owns({sizeX:876,sizeY:440}), true);
    state.isRootScroller = false;
    assert.equal(owns({sizeX:876,sizeY:440}), false);
});

test('releasing page scroll clears delegated engine geometry even at a nonzero offset', () => {
    const reset = [];
    const window = {scrollTo(x, y) {reset.push([x, y]);}};
    const {NativeElementPool} = load('../src/classes/native-element-pool.ts', undefined, {window});
    const pool = Object.create(NativeElementPool.prototype);
    const interrupts = [], leaf = {}, state = {delegatesToPageScroll:true};
    Object.assign(pool, {activePageScrollScrollerId:1, publishedPageViewport:{scrollY:900},
        readPageScrollPosition:() => ({scrollX:0, scrollY:900}),
        setLeafPageScrollMode() {}, setDocumentPageScrollMode() {},
        uninstallPageScrollActivityListeners() {}, activateScrollerMeasurement() {},
        chassis:{interrupt:message => interrupts.push(Object.keys(message)[0])}});
    pool.setPageScrollDelegation(1, leaf, state, false, 400, 800, 2000, 0, 900);
    assert.deepEqual(interrupts, ['VisualViewportDetached']);
    assert.equal(pool.publishedPageViewport, undefined);
    assert.deepEqual(reset, [[0, 0]]);
    assert.equal(state.delegatesToPageScroll, false);
});

test('desktop-mode iPad uses Safari scroll policy; a Mac or Chromium does not', () => {
    const ua = 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Version/26.6.1 Safari/605.1.15';
    const detect = (userAgent, maxTouchPoints) => load('../src/classes/surface-host-policy.ts', undefined,
        {navigator:{userAgent, maxTouchPoints}}).isIOSWebKitBrowser();
    assert.equal(detect(ua, 5), true);
    assert.equal(detect(ua, 0), false);
    assert.equal(detect(ua.replace('Version/26.6.1', 'Chrome/140.0'), 5), false);
    assert.equal(detect('iPhone AppleWebKit Safari', 5), true);
});
const helpers = load('../src/utils/helpers.ts');
const placement = load('../src/classes/native-placement.ts', () => helpers);
const {NativeElementPool} = load('../src/classes/native-element-pool.ts', path =>
    path === '../utils/helpers' ? helpers : path === './native-placement' ? placement : {isIOSWebKitBrowser: () => false});
const {NativeElementPool: IOSNativeElementPool} = load('../src/classes/native-element-pool.ts', path =>
    path === '../utils/helpers' ? helpers : path === './native-placement' ? placement : {isIOSWebKitBrowser: () => true});

test('compositing diagnostics report work deltas without attributing old rebuild causes to a new pass', () => {
    const pool = Object.create(NativeElementPool.prototype);
    const events = [];
    pool.surfaceTrace = {record: (kind, data) => events.push({kind, data})};
    const first = {passes:4, rebuilds:2, structural_reconciliations:1, records_retained:2000, orders_updated:1000, records_updated:3000, masks_evaluated:500,
        mask_candidates:900, rebuild_reason:'structure', rebuild_node:null,
        rebuild_origins:[{file:'scene.rs',line:12,node:10,count:2}]};
    pool.recordSurfaceCompositing(first);
    pool.recordSurfaceCompositing({...first,passes:5,records_updated:3004,masks_evaluated:502,mask_candidates:906});
    assert.equal(events.length, 2);
    const second = events[1].data;
    assert.deepEqual(JSON.parse(JSON.stringify(second.delta)), {
        passes:1,rebuilds:0,structural_reconciliations:0,records_retained:0,
        topology_nodes_visited:0,topology_nodes_reused:0,
        orders_updated:0,records_updated:4,masks_evaluated:2,mask_candidates:6,
    });
    assert.equal(second.rebuild_reason, null);
    assert.equal(second.rebuild_origins.length, 0);
    pool.recordSurfaceCompositing({...first,passes:6,structural_reconciliations:2,
        records_retained:4000,orders_updated:1900,rebuild_reason:'structure-reconciled'},
        [['property_effects', 12], ['occlusion.topology', 2], ['occlusion.coverage', 0.5], ['occlusion.masks', 1], ['occlusion', 0]]);
    assert.equal(events[2].data.delta.structural_reconciliations, 1);
    assert.equal(events[2].data.delta.records_retained, 2000);
    assert.equal(events[2].data.delta.orders_updated, 900);
    assert.equal(events[2].data.rebuild_reason, 'structure-reconciled');
    assert.equal(events[2].data.rebuild_origins.length, 1);
    assert.deepEqual(JSON.parse(JSON.stringify(events[2].data.phases)),
        [['occlusion.topology', 2], ['occlusion.coverage', 0.5], ['occlusion.masks', 1], ['occlusion', 0]]);
});

test('planning measures a shared clip once per pass, never reuses it across passes', () => {
    const pool = Object.create(NativeElementPool.prototype);
    const mount = {};
    let reads = 0, left = 0;
    const ancestor = {parentElement:mount, style:{overflow:'hidden'}, dataset:{},
        getBoundingClientRect: () => { reads++; return {left,top:0,right:500,bottom:500}; }};
    const hosts = new Map([1,2].map(id => [id, {id, canvasHost:{dataset:{}},
        leaf:{parentElement:ancestor, clientWidth:100, clientHeight:100,
            getBoundingClientRect: () => ({left:0,top:0,right:100,bottom:100})}}]));
    const observations = [];
    Object.assign(pool, {mount, scrollerHosts:hosts, canvases:new Map(),
        scrollerMeasurementStates:new Map([1,2].map(id=>[id,{}])),
        getParentScrollerId:()=>undefined,
        chassis:{prepare_surface_hosts: snapshot => { observations.push(snapshot); return []; }}});
    pool.buildWarmScrollerCandidates(0);
    assert.equal(reads, 1, 'both visible and preparation clips share the same observation');
    left = 20;
    pool.buildWarmScrollerCandidates(16);
    assert.equal(reads, 2, 'browser-only geometry changes are read next time');
    assert.deepEqual(Array.from(observations[1].rows.slice(19, 24)), [1,20,0,500,500]);
});

function harness(delegated = false, Pool = NativeElementPool) {
    const element = () => ({style: {setProperty(k,v) {this[k]=v;}}, dataset: {}, scrollLeft: 0, scrollTop: 0});
    const leaf = element(), pane = element(), canvas = element(), content = element();
    const state = {};
    const pool = Object.create(Pool.prototype);
    Object.assign(pool, {
        nodesLookup: new Map([[1, leaf]]), scrollerHosts: new Map(),
        scrollerMeasurementStates: new Map([[1, state]]),
        getScrollerInnerPane: () => pane, getScrollerSnapHost: element,
        getScrollerCanvasHost: () => canvas, getScrollerContentHost: () => content,
        updatePresentationRecord() {}, applyLeafPlacement() {},
        shouldDelegateToPageScroll: () => delegated,
        setPageScrollDelegation() {}, syncScrollerSnap() {}, activateScrollerMeasurement() {},
        readPageScrollPosition: () => ({scrollX: leaf.scrollLeft, scrollY: leaf.scrollTop}),
        setPageScrollPosition: (x, y) => {
            if (x != null) leaf.scrollLeft = x;
            if (y != null) leaf.scrollTop = y;
        },
    });
    return {pool, leaf, pane, canvas, content, state, update: patch => pool.scrollerUpdate({id: 1, ...patch})};
}

test('pane recenter preserves content-space scroll and canvas/native alignment', () => {
    const h = harness();
    const transform = [0.5, 0, 0, 0.75, 20, 90];
    h.update({sizeX:1800, sizeY:534, sizeInnerPaneX:50046, sizeInnerPaneY:534,
        transform, scrollX:42000.25, contentOriginX:0});
    assert.equal(h.content.style.transform, '', 'native contents stay scroller-local');
    const inverse = h.content.style['--pax-native-surface-inverse'];
    const measure = () => h.pool.measureScrollerPosition(h.leaf, h.state);
    const before = measure();
    for (const origin of [16082, 0, -16082, 32164]) {
        h.update({scrollX:42000.25 - origin, contentOriginX:origin});
        assert.equal(measure().presentationScrollX, before.presentationScrollX);
        assert.equal(h.canvas.style.translate, origin === 0 ? '' : `${-origin}px 0px`);
        assert.equal(h.content.style.translate, h.canvas.style.translate);
        assert.equal(h.content.style['--pax-native-surface-inverse'], inverse, 'origin does not replace the world adapter');
        assert.equal(h.canvas.dataset.approvedScrollX, '42000.25');
        assert.equal(h.pane.style.width, '50046px', 'finite native scroll extent stays fixed');
    }
    h.leaf.scrollLeft += 137.5;
    assert.equal(measure().presentationScrollX, 42137.75, 'subsequent input uses the new origin');
    h.update({presentationScrollX:42100});
    assert.equal(measure().presentationScrollX, 42137.75, 'observation does not rewind native input');
});

test('queued origin and scroll deltas are replayed as one patch', () => {
    const h = harness();
    h.pool.pendingScrollerUpdates = new Map();
    h.pool.queueScrollerUpdate({id:1, contentOriginX:16082, scrollX:25918.25});
    h.pool.queueScrollerUpdate({id:1, opacity:0.8});
    const queued = h.pool.pendingScrollerUpdates.get(1);
    assert.equal(queued.contentOriginX, 16082);
    assert.equal(queued.scrollX, 25918.25);
});

for (const [platform, Pool] of [['desktop', NativeElementPool], ['iOS', IOSNativeElementPool]]) {
  for (const delegated of [false, true]) {
    test(`${platform}: native observation cannot rewind moving ${delegated ? 'page' : 'nested'} scroller`, () => {
        const h = harness(delegated, Pool);
        h.state.active = true;
        h.leaf.scrollLeft = 55;
        h.leaf.scrollTop = 120;
        h.update({presentationScrollX: 40, presentationScrollY: 100});
        assert.equal(h.leaf.scrollLeft, 55);
        assert.equal(h.leaf.scrollTop, 120);
        assert.equal(h.canvas.dataset.approvedScrollY, '100');
        // Intentional commands work during motion, on either axis.
        h.update({scrollX: 200, presentationScrollX: 200});
        assert.equal(h.leaf.scrollLeft, 200);
        assert.equal(h.leaf.scrollTop, 120);
        h.update({scrollY: 600, presentationScrollY: 600});
        assert.equal(h.leaf.scrollTop, 600);
    });
  }
}

for (const transform of [[0.5, 0, 0, 0.5, 65, 1200], [2, 0, 0, 2, 40, 80],
    [0.5, 0, 0, 0.75, 20, 90], [0, 0.5, -0.5, 0, 400, 80]]) {
    test(`transformed native content cannot enlarge the declared pane: ${transform}`, () => {
        const h = harness();
        h.update({sizeX: 1024, sizeY: 255, sizeInnerPaneX: 3160, sizeInnerPaneY: 255, transform});
        assert.equal(h.pane.style.overflow, 'clip');
        assert.equal(h.pane.style.width, '3160px');
        assert.equal(h.leaf.style.width, '1024px');
        assert.equal(h.canvas.dataset.viewportWidth, '1024');
        assert.equal(h.content.style.transform, '');
        assert.equal(h.content.style['--pax-native-surface-inverse'],
            helpers.packAffineCoeffsIntoMatrix3DString(helpers.invertAffineCoeffs(transform)));
        h.update({sizeInnerPaneY: 7772});
        assert.equal(h.pane.style.height, '7772px');
        assert.equal(h.pane.style.overflow, 'clip');
        // Do not add another scroll container or Blink-sensitive paint containment.
        assert.equal(h.pane.style.contain, undefined);
    });
}

test('unclipped hosts stay unclipped across delta updates and can resume clipping', () => {
    const h = harness();
    h.update({clipContent: false, sizeX: 200, sizeY: 100, sizeInnerPaneX: 500, sizeInnerPaneY: 800});
    h.update({sizeInnerPaneY: 900});
    assert.equal(h.pane.style.overflow, 'visible');
    assert.equal(h.leaf.style.overflowY, 'visible');
    h.update({clipContent: true});
    assert.equal(h.pane.style.overflow, 'clip');
    assert.equal(h.leaf.style.overflowY, 'auto');
});

test('page-scroll delegation keeps the whole declared content pane, not the viewport', () => {
    const h = harness(true);
    h.update({sizeX: 390, sizeY: 844, sizeInnerPaneX: 390, sizeInnerPaneY: 7772});
    assert.equal(h.pane.style.height, '7772px');
    assert.equal(h.pane.style.overflow, 'clip');
    assert.equal(h.leaf.style.overflowY, undefined, 'delegation owns the outer overflow mode');
});
