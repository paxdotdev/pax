import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';
import {transformSync} from 'esbuild';
import {surfaceRequire} from './surface-test-loader.mjs';
import {sharedSurfaceDecision, sharedSurfaceDecisions} from './shared-surface-policy.mjs';

const source = readFileSync(new URL('../src/classes/native-element-pool.ts', import.meta.url), 'utf8');

function harness(ios, devicePixelRatio = 1) {
    const module = {exports: {}};
    vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code, {
        module, exports: module.exports,
        require: name => ({...surfaceRequire(name), isIOSWebKitBrowser: () => ios}),
        performance: {now: () => 10000},
        window: {innerWidth: 1000, innerHeight: 900, devicePixelRatio},
    });
    const pool = Object.create(module.exports.NativeElementPool.prototype);
    const candidates = new Map();
    function add(id, surfaceCost, mandatory, distance) {
        const hosts = {
            id, warmed: true, parked: false, vectorIslandEnabled: true, leaf: {clientWidth: 100, clientHeight: 100},
            canvasHost: {dataset: {warmState: 'warm', renderState: 'active'}, style: {}},
            contentHost: {dataset: {renderState: 'active'}, style: {}},
        };
        candidates.set(id, {
            id, hosts, state: {contentLayerId: id, viewportWidth: 100, viewportHeight: 100,
                lastMeasuredScrollX: 0, lastMeasuredScrollY: 0,
                lastMeasuredPresentationScrollX: 0, lastMeasuredPresentationScrollY: 0},
            surfaceCost, mandatory, distance,
            record: {presentedBounds: {left: 0, top: distance, right: 100, bottom: distance + 100}},
            visibleBounds: {left: 0, top: 0, right: distance === 0 ? 100 : 0, bottom: 100},
            parentId: mandatory ? undefined : 1, intent: distance === 0 ? 'active' : 'prewarm',
        });
    }
    add(1, 4, true, 0);
    // A long page can warm more surfaces than the pool holds. Numeric layer
    // order is deliberately opposite visual order, as in Paxflix's shelves.
    for (let row = 0; row < 21; row++) add(22 - row, 3, false, row * 345);
    Object.assign(pool, {
        mount: {dataset: {}}, scrollerHosts: new Map([...candidates].map(([id, c]) => [id, c.hosts])),
        scrollerMeasurementStates: new Map(),
        devicePixelRatio,
        buildWarmScrollerCandidates: () => ({candidates, viewport: [0, 0, 1000, 900], prepared: []}),
        estimateWarmLayerCanvasCount: () => 1,
        surfacePlanPending: false,
        canvases: new Map(), layerCanvasPlanCache: new Map(),
        layers: {layerIds: () => [0, ...candidates.keys()], estimateScrollerIslandOwnedLayers: id => [id]},
        // This admission-only harness uses the legacy observation bridge; the
        // production v2 bridge consumes the separate preparation transaction.
        chassis: {schedule_surfaces: snapshot => sharedSurfaceDecision({...snapshot,version:1,
            hosts: [...candidates.values()].map(c => ({id:c.id,parent:c.parentId ?? null,
                bounds:Object.values(c.record.presentedBounds),visible:Object.values(c.visibleBounds),
                viewport:[100,100],offset:[0,0],observed:[0,0],basis:[1,0,0,1],
                active:c.intent === 'active',geometry:'same'}))}), get_layer_canvas_plan_for_transform: layer => ({layerId: layer, active: true,
            surfaces: Array.from({length: candidates.get(layer)?.surfaceCost ?? 1}, (_, i) => ({
                id: `${layer}:${i}`, key: String(i), left: i * 100, top: 0, width: 100, height: 100,
                hostSignature: `scroller:${layer}`, surfaceSignature: '100', transformSignature: `${i * 100},0`,
                replayPriority: i,
            }))})},
    });
    return {pool, candidates, prototype: module.exports.NativeElementPool.prototype,
        cost: () => [...pool.admittedPlans.values()].reduce((sum, p) => sum + p.surfaces.length, 0)};
}

for (const ios of [false, true]) {
    test(`${ios ? 'iOS' : 'desktop'} warm rows share the pool budget and prioritize nearby content`, () => {
        const h = harness(ios);
        h.pool.syncWarmScrollerHosts();
        assert.ok(h.cost() <= 64, `selected ${h.cost()} surfaces for a 64-canvas pool`);
        assert.equal(h.candidates.get(1).hosts.warmed, true, 'retain the ancestor scroller');
        assert.equal(h.candidates.get(22).hosts.warmed, true, 'the visible first shelf must fit');
        assert.equal(h.candidates.get(2).hosts.warmed, false, 'evict the farthest shelf first');

        // Scroll to the bottom, then back. Previously warmed rows must yield to
        // the new visible region instead of reserving capacity indefinitely.
        for (const atBottom of [true, false]) {
            for (const c of h.candidates.values()) {
                if (c.mandatory) continue;
                c.distance = (atBottom ? c.id - 2 : 22 - c.id) * 345;
                c.intent = c.distance < 1500 ? 'active' : 'cold';
                c.visibleBounds.right = c.distance === 0 ? 100 : 0;
                c.record.presentedBounds.top = c.distance;
                c.record.presentedBounds.bottom = c.distance + 100;
            }
            h.pool.syncWarmScrollerHosts();
            assert.ok(h.cost() <= 64);
            assert.equal(h.candidates.get(atBottom ? 2 : 22).hosts.warmed, true);
            assert.equal(h.candidates.get(atBottom ? 22 : 2).hosts.warmed, false);
        }
    });
}

test('a page fill follows the current measured host and installed visible assignment', () => {
    const {pool} = harness(true);
    const host = pool.scrollerHosts.get(1).canvasHost = {};
    const canvas = {dataset: {hostSignature: 'scroller:1', layerId: '3'}, parentElement: host};
    pool.activePageScrollScrollerId = 1;
    pool.pendingScrollerUpdates = new Map();
    pool.surfaceCoordinator = {isRequiredTile: tile => tile === canvas};
    const state = {delegatesToPageScroll: true, contentLayerId: 3};
    pool.scrollerMeasurementStates.set(1, state);
    assert.equal(pool.requiredPageTileOwner(canvas), 1);
    assert.equal(pool.requiredPageTileOwner({...canvas}), undefined);
    for (const [target, field, value] of [
        [pool, 'surfacePlanPending', true], [canvas, 'parentElement', {}],
        [state, 'awaitingInitialConfiguration', true], [state, 'delegatesToPageScroll', false],
        [state, 'contentLayerId', 4], [canvas.dataset, 'hostSignature', 'scroller:2'],
    ]) {
        const old = target[field];
        target[field] = value;
        assert.equal(pool.requiredPageTileOwner(canvas), undefined, field);
        target[field] = old;
    }
    pool.pendingScrollerUpdates.set(1, {});
    assert.equal(pool.requiredPageTileOwner(canvas), undefined);
});

test('physical viewport budget follows the observed visible extent and display density', () => {
    const {pool} = harness(true, 3);
    const observation = pool.buildWarmScrollerCandidates();
    pool.buildWarmScrollerCandidates = () => ({...observation, viewport: [10, 1100, 410, 1400]});
    const schedule = pool.chassis.schedule_surfaces;
    let pixels;
    pool.chassis.schedule_surfaces = snapshot => {
        pixels = snapshot.resources.viewportPixels;
        return schedule(snapshot);
    };
    pool.syncWarmScrollerHosts();
    assert.equal(pixels, 1200 * 900);
});

test('coverage capture clips a nested tile in owner content coordinates', () => {
    const {pool, candidates} = harness(false);
    const shelf = candidates.get(22);
    const root = candidates.get(1);
    root.visibleBounds = {left: 0, top: 0, right: 100, bottom: 900};
    root.record.presentedBounds = root.visibleBounds;
    shelf.visibleBounds = {left: 0, top: 388, right: 100, bottom: 488};
    shelf.record.presentedBounds = shelf.visibleBounds;
    pool.buildWarmScrollerCandidates = () => ({
        candidates, viewport: [0, 0, 1000, 900],
        prepared: [{id: shelf.id, required: [0, 0, 100, 100]}],
    });
    const {observeSurfaceReadiness} = surfaceRequire('./surface-capture');
    let captured;
    pool.surfaceTrace = {
        capturing: true, recordPhase() {}, observeDemand() {}, recordAdmission() {},
        captureCoverage(tiles, denied, canvases, clips, root) {
            captured = observeSurfaceReadiness(tiles, denied, canvases, clips, root);
        },
    };
    pool.syncWarmScrollerHosts();
    const tile = captured.surfaces.find(s => s.owner === shelf.id);
    assert.ok(tile, 'a visible shelf away from the window origin still contributes coverage');
    assert.deepEqual(Array.from(tile.rect), [0, 0, 100, 100]);
});

test('a collapsed scroller skips hidden magnification and replans on opening', () => {
    const {pool, candidates} = harness(true, 3);
    const pane = candidates.get(2);
    const scales = [];
    const plan = pool.chassis.get_layer_canvas_plan_for_transform;
    pool.chassis.get_layer_canvas_plan_for_transform = (layer, scale) => {
        if (layer === 2) scales.push(scale);
        return plan(layer);
    };
    pool.syncWarmScrollerHosts();
    for (const axis of ['viewportWidth', 'viewportHeight']) {
        pane.intent = 'cold';
        pane.state[axis] = 0;
        pane.state.transform = [2, 0, 0, 2];
        pool.syncWarmScrollerHosts();
        assert.equal(pool.candidatePlan(2).active, false);
        pane.intent = 'prewarm';
        pane.state[axis] = 100;
        pane.state.transform = [1, 0, 0, 1];
        pool.syncWarmScrollerHosts();
        assert.equal(pool.candidatePlan(2).active, true);
    }
    assert.deepEqual(scales, [1, 1, 1]);
});

test('excess density is replanned before an overloaded plan reaches the DOM', () => {
    const h = harness(false);
    // Main exposes admission attributes only while diagnostics are enabled.
    h.pool.surfaceTrace = {record() {}, recordPhase() {}, observeDemand() {}, recordAdmission() {}};
    const host = h.candidates.get(1);
    h.candidates.clear();
    h.candidates.set(1, host);
    h.pool.layers.layerIds = () => [1];
    let replanned = false, decisions = 0, planReads = 0;
    h.pool.chassis.get_layer_canvas_plan_for_transform = () => {
        planReads++;
        return {layerId: 1, active: true, densityPending: !replanned,
            surfaces: Array.from({length: replanned ? 1 : 100}, (_, i) => ({
                id: `1:${i}`, key: String(i), left: 0, top: 0, width: 100, height: 100,
                hostSignature: 'scroller:1', surfaceSignature: '100', transformSignature: '0,0',
                replayPriority: 0,
            }))};
    };
    const schedule = h.pool.chassis.schedule_surfaces;
    h.pool.chassis.schedule_surfaces = snapshot => {
        decisions++;
        assert.equal(h.pool.admittedPlans, undefined, 'no intermediate plan is published');
        const decision = schedule(snapshot);
        if (!replanned) {
            assert.equal(decision.overloaded, true);
            replanned = true;
            return {...decision, densityReplan: true};
        }
        return decision;
    };
    assert.equal(h.pool.syncWarmScrollerHosts(), true);
    assert.equal(decisions, 2);
    assert.equal(planReads, 2);
    assert.equal(h.cost(), 1);
    assert.equal(h.pool.mount.dataset.surfaceBudgetState, 'within-budget');
});

test('only a complete admission may postpone allocation until after publication', () => {
    for (const cause of ['complete', 'missing', 'overloaded', 'rejected']) {
        const {pool} = harness(false);
        const observe = pool.buildWarmScrollerCandidates;
        const schedule = pool.chassis.schedule_surfaces;
        if (cause === 'missing') pool.chassis.get_layer_canvas_plan_for_transform = () => null;
        if (cause === 'overloaded') pool.chassis.schedule_surfaces = s => ({...schedule(s), overloaded: true});
        if (cause === 'rejected') pool.buildWarmScrollerCandidates = () => ({
            ...observe(), prepared: [{id: 1, unavailableReason: 'invalid geometry'}],
        });
        pool.syncWarmScrollerHosts();
        assert.equal(pool.surfaceAdmissionComplete, cause === 'complete', cause);
    }
});

test('visible nested shelves outrank closer warm-only candidates', () => {
    const h = harness(false);
    const visible = h.candidates.get(2);
    visible.visibleBounds = {left: 0, top: 0, right: 100, bottom: 100};
    visible.distance = 10000;
    visible.record.presentedBounds = visible.visibleBounds;
    h.pool.syncWarmScrollerHosts();
    assert.equal(visible.hosts.warmed, true);
    assert.ok(h.cost() <= 64);
});

test('visible native-only scrollers need no canvas allocation to remain visible', () => {
    const h = harness(false);
    const host = h.candidates.get(22);
    host.surfaceCost = 0;
    host.hosts.warmed = false;
    host.hosts.parked = true;
    host.hosts.contentHost.style.visibility = 'hidden';
    h.pool.syncWarmScrollerHosts();
    assert.equal(host.hosts.parked, false);
    assert.equal(host.hosts.contentHost.style.visibility, '');
    assert.equal(h.pool.admittedPlans.has(22), false);
});

test('a nearby native pane can own a layer without competing for a canvas', () => {
    for (const ios of [true, false]) {
        const h = harness(ios);
        h.pool.canvasOwners = new Map([[0, null], ...Array.from(h.candidates.keys(), id => [id, id])]);
        const pane = h.candidates.get(2);
        pane.surfaceCost = 0;
        pane.intent = 'cold';
        h.pool.syncWarmScrollerHosts();
        assert.equal(pane.hosts.contentHost.style.visibility, 'hidden');
        pane.intent = 'prewarm';
        h.pool.layerCanvasPlanCache.set(2, null);
        h.pool.syncWarmScrollerHosts();
        assert.equal(pane.hosts.parked, true, 'a pending plan is not an empty plan');
        h.pool.layerCanvasPlanCache.delete(2);
        h.pool.syncWarmScrollerHosts();
        assert.equal(pane.hosts.contentHost.style.visibility, '');
        assert.equal(h.pool.admittedPlans.has(2), false);
        pane.intent = 'cold';
        h.pool.syncWarmScrollerHosts();
        assert.equal(pane.hosts.parked, true);
        pane.intent = 'prewarm';
        pane.surfaceCost = 3;
        h.pool.layerCanvasPlanCache.delete(2);
        h.pool.syncWarmScrollerHosts();
        assert.equal(h.pool.admittedPlans.has(2), false, 'the farthest row exceeds capacity');
        assert.equal(pane.hosts.parked, true, 'denied canvas demand still parks the host');
    }
});

test('admitted warm rows stay presentable without waiting for a visibility tick', () => {
    const h = harness(false);
    const host = h.candidates.get(21);
    host.hosts.parked = true;
    host.hosts.canvasHost.style.visibility = 'hidden';
    host.hosts.contentHost.style.visibility = 'hidden';
    h.pool.syncWarmScrollerHosts();
    assert.equal(host.intent, 'prewarm');
    assert.equal(host.hosts.parked, false);
    assert.equal(host.hosts.canvasHost.style.visibility, '');
    assert.equal(host.hosts.contentHost.style.visibility, '');
    assert.equal(host.hosts.canvasHost.dataset.renderState, 'active');
    assert.equal(host.hosts.contentHost.dataset.renderState, 'active');
    const cold = h.candidates.get(2);
    assert.equal(cold.hosts.parked, true, 'denied content remains parked');
    assert.equal(cold.hosts.canvasHost.style.visibility, 'hidden');
});

test('zero-sized SVG clip wrappers use their path bounds, not an empty DOM rect', () => {
    const h = harness(false);
    const wrapper = {style: {clipPath: 'url(#frame)', overflow: '', overflowX: '', overflowY: ''},
        dataset: {clipBounds: JSON.stringify({left: 100, top: 200, right: 600, bottom: 500})},
        getBoundingClientRect: () => ({left: 0, top: -50, right: 0, bottom: -50}), parentElement: h.pool.mount};
    const leaf = {getBoundingClientRect: () => ({left: 100, top: 150, right: 600, bottom: 450}),
        parentElement: wrapper};
    const result = h.prototype.getIntermediateScrollerClip.call(h.pool, {leaf});
    assert.deepEqual(JSON.parse(JSON.stringify(result)),
        {left: 100, top: 150, right: 600, bottom: 450});
});

test('iOS prepares a translated shelf at its current position between presentations', () => {
    const {pool} = harness(true);
    const parent = {transform: [1,0,0,1,0,120]};
    const child = {transform: [1,0,0,1,0,650.875]};
    const record = {left: 0, top: 650.875, right: 100, bottom: 750.875};
    let top = record.top;
    let reads = 0;
    const leaf = {clientWidth: 100, clientHeight: 100, getBoundingClientRect() {
        reads++;
        return {left: 0, top, right: 100, bottom: top + 100};
    }};
    const parentBounds = {left: 0, top: 120, right: 100, bottom: 520};
    let offset = 0.001;
    const outer = {id: 1, leaf: {clientWidth: 100, clientHeight: 400, getBoundingClientRect() {
        return {...parentBounds, top: 120 + offset, bottom: 520 + offset};
    }}};
    const shelf = {id: 2, leaf, parentId: 1};
    Object.assign(pool, {
        scrollerHosts: new Map([[2, shelf], [1, outer]]),
        scrollerMeasurementStates: new Map([[1, parent], [2, child]]),
        presentationRecords: new Map([
            [1, {presentedBounds: parentBounds, presentedClipBounds: parentBounds}],
            [2, {presentedBounds: record, presentedClipBounds: record}],
        ]),
        getParentScrollerId: host => host.parentId,
        getIntermediateScrollerClip: () => undefined,
    });
    const plannedTop = () => pool.observeSurfaceHosts('viewport').rows[4];
    for (top of [250.5, -350.25, 490.75]) assert.equal(plannedTop(), top);
    assert.equal(reads, 3);
    assert.equal(pool.presentationRecords.get(2).presentedBounds.top, 650.875);
    // A mount below the page origin keeps both observations mount-local.
    offset = 350;
    top = 350 + record.top;
    assert.equal(plannedTop(), record.top);
    offset = 0;
    // Keep published geometry for other coordinate systems.
    for (const [target, change] of [
        [outer, {parentId: 0}], [shelf, {parentId: undefined}],
        [child, {isRootScroller: true}], [parent, {delegatesToPageScroll: true}],
        [parent, {presentationProjection: new Array(16).fill(1)}],
        [child, {presentationProjection: new Array(16).fill(1)}],
        [parent, {transform: [0.5,0,0,0.5,0,0]}], [child, {transform: [1,1,0,1,0,0]}],
    ]) {
        const key = Object.keys(change)[0];
        const previous = target[key];
        Object.assign(target, change);
        assert.equal(plannedTop(), record.top, key);
        target[key] = previous;
    }
    assert.equal(reads, 3);
});

test('an autosized scroller prepares its first larger tile without resizing the displayed host', () => {
    const {pool} = harness(false);
    const state = {viewportWidth: 860, viewportHeight: 518, contentWidth: 860, contentHeight: 186,
        lastMeasuredPresentationScrollX: 0, lastMeasuredPresentationScrollY: 6};
    const rect = {left: 0, top: 0, right: 860, bottom: 518};
    Object.assign(pool, {
        scrollerHosts: new Map([[4, {leaf: {getBoundingClientRect: () => rect}}]]),
        scrollerMeasurementStates: new Map([[4, state]]),
        getParentScrollerId: () => undefined,
        getIntermediateScrollerClip: () => undefined,
        preparationViewport: () => ({bounds: rect}),
        presentation: {incomingContentSize: id => id === 4 ? {height: 346} : undefined},
    });
    const {rows, geometry} = pool.observeSurfaceHosts('viewport');
    assert.deepEqual(Array.from(rows.slice(9, 15)), [860, 346, 0, 0, 0, 6]);
    assert.match(geometry[0], /:860:346/);
    assert.equal(state.contentHeight, 186);
});

test('iOS keeps a nested shelf and its descendant in one preparation snapshot', () => {
    const {pool} = harness(true);
    const specs = [[0, undefined, 0, 400], [1, 0, 250, 100], [2, 1, 260, 70]];
    const box = (top, height) => ({left: 0, top, right: 100, bottom: top + height});
    Object.assign(pool, {
        scrollerHosts: new Map(specs.map(([id, parentId, y, h]) => [id, {id, parentId, leaf: {
            clientWidth: 100, clientHeight: h, getBoundingClientRect: () => box(id ? y - 200 : y, h),
        }}])),
        scrollerMeasurementStates: new Map(specs.map(([id, , y]) => [id, {transform: [1,0,0,1,0,y]}])),
        presentationRecords: new Map(specs.map(([id, , y, h]) => [id, {
            presentedBounds: box(y, h), presentedClipBounds: box(y, h),
        }])),
        getParentScrollerId: host => host.parentId,
        getIntermediateScrollerClip: () => undefined,
    });
    const {rows} = pool.observeSurfaceHosts('viewport');
    const stride = rows.length / 3;
    assert.deepEqual([rows[stride + 4], rows[2 * stride + 4]], [250, 260]);
    pool.scrollerHosts.delete(2);
    assert.equal(pool.observeSurfaceHosts('viewport').rows[stride + 4], 50);
});

test('a translated fixed sibling uses its applied viewport pose through page reversals', () => {
    const {pool, prototype} = harness(true);
    pool.activePageScrollScrollerId = 1;
    pool.mount = {};
    const fixed = {parentElement: {parentElement: pool.mount}, matches: () => true};
    const state = {isRootScroller: true, viewportWidth: 232, viewportHeight: 48,
        transform: [1, 0, 0, 1, 104, 8]};
    const stale = {left: 104, top: -200, right: 336, bottom: -152};
    const read = (y, patch = {}, leaf = fixed, measure = () => stale) => {
        const sample = {ios: true, pageScroll: {scrollX: 12, scrollY: y},
            bounds: {left: 15, top: y + 7, right: 445, bottom: y + 797}};
        return JSON.parse(JSON.stringify(prototype.preparationBounds.call(
            pool, 2, leaf, {...state, ...patch}, sample, measure)));
    };
    for (const y of [1347, 1555, 1347]) {
        assert.deepEqual(read(y, {}, fixed, () => assert.fail('stale fixed DOM read')),
            {left: 116, top: y + 8, right: 348, bottom: y + 56});
    }
    // Parking the toolbar offscreen is a real authored movement.
    assert.equal(read(1555, {transform: [1, 0, 0, 1, 104, -48]}).bottom, 1555);
    for (const patch of [
        {isRootScroller: false}, {delegatesToPageScroll: true}, {viewportWidth: undefined},
        {viewportHeight: 0}, {presentationProjection: [1]}, {transform: [2, 0, 0, 1, 104, 8]},
    ]) assert.equal(read(1555, patch).top, 1355);
    assert.equal(read(1555, {}, {...fixed, matches: () => false}).top, 1355);
    assert.equal(read(1555, {}, {...fixed, parentElement: {parentElement: {}}}).top, 1355);
});

function checkFixedScrollerSample(ios) {
    const {pool, prototype} = harness(ios);
    const box = (top, bottom) => ({left: 0, top, right: 100, bottom});
    // The parent is at 100..380 and the child at 340..380. WebKit reports
    // both DOM rects and the intervening clip 64px below the applied pose.
    const fixed = {parentElement: {parentElement: pool.mount}, matches: () => true,
        getBoundingClientRect: () => box(164, 444)};
    const child = {getBoundingClientRect: () => box(404, 444)};
    const host = (id, leaf, parentId) => ({id, leaf, parentId, canvasHost: {dataset: {}}});
    const state = (y, height) => ({viewportWidth: 100, viewportHeight: height,
        transform: [1, 0, 0, 1, 0, y], lastMeasuredPresentationScrollX: 0, lastMeasuredPresentationScrollY: 0});
    Object.assign(pool, {
        activePageScrollScrollerId: 1,
        readPageScrollPosition: () => ({scrollX: 0, scrollY: 1000}),
        readVisiblePageViewport: () => ({width: 440, height: 796, offsetX: 0, offsetY: 0}),
        scrollerHosts: new Map([[2, host(2, fixed)], [3, host(3, child, 2)]]),
        scrollerMeasurementStates: new Map([[2, {...state(100, 280), isRootScroller: true}], [3, state(340, 40)]]),
        getParentScrollerId: host => host.parentId,
        getIntermediateScrollerClip: host => host.id === 3 ? box(412, 436) : undefined,
        chassis: {prepare_surface_hosts: sharedSurfaceDecision},
    });
    const observe = () => prototype.buildWarmScrollerCandidates.call(pool, 10000).candidates;
    const nested = observe().get(3);
    assert.equal(nested.intent, 'active');
    assert.deepEqual([nested.visibleBounds.top, nested.visibleBounds.bottom], [1412, 1436]);
    pool.scrollerHosts.delete(3);
    assert.equal(observe().get(2).visibleBounds.top, ios ? 1100 : 1164,
        'only iOS uses the applied translation for a fixed leaf');
}

for (const ios of [false, true]) {
    test(`a fixed ${ios ? 'iOS' : 'desktop'} scroller and its nested clip use the same page-scroll sample`,
        () => checkFixedScrollerSample(ios));
}

test('a fixed Safari island stays visible after its sibling document has scrolled', () => {
    const h = harness(true);
    const content = {clientWidth: 440, clientHeight: 200}, fixed = {};
    h.pool.activePageScrollScrollerId = 1;
    h.pool.scrollerHosts = new Map([[1, {leaf: {contains: e => e === content}}]]);
    h.pool.readVisiblePageViewport = () => ({width: 430, height: 790, offsetX: 3, offsetY: 7});
    h.pool.readPageScrollPosition = () => ({scrollX: 10, scrollY: 2600});
    const measure = () => ({left: 0, top: 0, right: 440, bottom: 64});
    const sample = h.prototype.preparationViewport.call(h.pool);
    assert.deepEqual(JSON.parse(JSON.stringify(sample.bounds)), {left:13, top:2607, right:443, bottom:3397});
    const bounds = (id, leaf, state, read) => JSON.parse(JSON.stringify(
        h.prototype.preparationBounds.call(h.pool, id, leaf, state, sample, read)));
    assert.deepEqual(bounds(1, content, {viewportWidth:440, viewportHeight:780},
        () => assert.fail('use the delegated viewport, not the document-sized DOM leaf')),
        {left:10, top:2600, right:450, bottom:3397});
    assert.deepEqual(bounds(2, fixed, {}, measure), {left: 10, top: 2600, right: 450, bottom: 2664});
    // Moving a scaled inner scroller changes its shelf's displayed position
    // without changing the shelf's authored transform or the page scroll.
    for (const innerOffset of [0, 850, 2850, 850, 0]) {
        const top = 200 - innerOffset * 0.5;
        const shelf = bounds(2, content, {transform: [0.5,0,0,0.5,10,2800]},
            () => ({left: 0, top, right: 220, bottom: top + 100}));
        assert.deepEqual(shelf,
            {left: 10, top: top + 2600, right: 230, bottom: top + 2700});
    }
});

test('shared preparation measures presentation clips without independently padding nested viewports', () => {
    const h = harness(false);
    const rect = (left, top, right, bottom) => ({left, top, right, bottom});
    const states = new Map();
    const hosts = new Map();
    const records = new Map();
    function add(id, parentId, bounds, localWidth, localHeight) {
        hosts.set(id, {id, parentId, vectorIslandEnabled: true, canvasHost: {dataset: {}}, leaf: {clientWidth: localWidth, clientHeight: localHeight}});
        states.set(id, {isRootScroller: id === 1, lastWarmAt: -10000,
            viewportWidth: localWidth, viewportHeight: localHeight, contentWidth: localWidth, contentHeight: 10000,
            lastMeasuredPresentationScrollX:0,lastMeasuredPresentationScrollY:0,lastMeasuredScrollX:0,lastMeasuredScrollY:0});
        records.set(id, {presentedBounds: bounds, presentedClipBounds: rect(0, 0, 1000, 900)});
    }
    add(1, undefined, rect(0, 0, 1000, 900), 1000, 900);
    add(2, 1, rect(100, 100, 600, 450), 1000, 700); // 0.5x embedding
    add(3, 2, rect(100, 1600, 600, 1700), 1000, 200);
    add(4, 2, rect(100, 200, 600, 300), 1000, 200);
    add(5, 3, rect(100, 1600, 500, 1650), 800, 100);
    Object.assign(h.pool, {
        scrollerHosts: hosts, scrollerMeasurementStates: states,
        preparationBounds: id => records.get(id).presentedBounds,
        getParentScrollerId: host => host.parentId,
        getIntermediateScrollerClip: () => undefined,
        estimateScrollerWarmSurfaceCost: () => 1,
        chassis: {prepare_surface_hosts: sharedSurfaceDecision},
    });
    const candidates = h.prototype.buildWarmScrollerCandidates.call(h.pool, 10000).candidates;
    assert.equal(candidates.get(3).intent, 'cold', 'stationary ancestors do not grant an independent child runway');
    assert.equal(candidates.get(4).visibleBounds.top, 200);
    assert.ok(candidates.get(5).visibleBounds.bottom <= candidates.get(5).visibleBounds.top);
    assert.equal(candidates.get(4).coverageKey,'|0,0,1000,800',
        'the actually visible child may enumerate its own bounded retention margin');
    const canvas={dataset:{surfaceContentRevision:'a',surfaceSubmittedRevision:'a',surfaceGeneration:'1',surfacePreparedAt:'9900'}};
    h.pool.canvases.set('test',canvas);
    h.prototype.buildWarmScrollerCandidates.call(h.pool, 10000);
    assert.equal(canvas.dataset.surfacePreparationLatency,'100');
    h.prototype.buildWarmScrollerCandidates.call(h.pool, 12000);
    assert.equal(canvas.dataset.surfacePreparationLatency,'100','idle time is not another latency sample');
    const events = [];
    h.pool.surfaceTrace = {record: (event, fields) => events.push({event, ...fields}), recordPhase() {}};
    states.get(2).viewportWidth = -28;
    const rejected = h.prototype.buildWarmScrollerCandidates.call(h.pool, 12010).candidates;
    assert.equal(rejected.get(1).intent, 'active', 'invalid child does not stop its parent');
    assert.equal(rejected.get(2).intent, 'cold');
    assert.equal(rejected.get(4).intent, 'cold', 'invalid ancestry cannot grant child coverage');
    assert.ok(events.some(e => e.id === 2 && e.reason === 'negative surface extent'));
    h.prototype.buildWarmScrollerCandidates.call(h.pool, 12020);
    assert.equal(events.length, 4, 'unchanged branch rejection is not traced every frame');
    states.get(2).viewportWidth = 1000;
    const recovered = h.prototype.buildWarmScrollerCandidates.call(h.pool, 12030).candidates;
    assert.equal(recovered.get(4).intent, 'active');
    assert.equal(hosts.get(2).canvasHost.dataset.preparationRejection, undefined);
    assert.ok(events.some(e => e.id === 2 && e.event === 'preparation-branch-recovered'));

    const promotions = [];
    h.pool.onAdmissionScroll = (id, foreground) => promotions.push([id, foreground]);
    states.get(3).admissionScrollPending = true;
    states.get(4).admissionScrollPending = true;
    h.prototype.buildWarmScrollerCandidates.call(h.pool, 12040);
    assert.deepEqual(promotions, [[4, false]], 'a moved nested viewport must intersect its parent clip');
    assert.equal(states.get(3).admissionScrollPending, true);
    records.get(3).presentedBounds = rect(100, 250, 600, 350);
    h.prototype.buildWarmScrollerCandidates.call(h.pool, 12050);
    h.prototype.buildWarmScrollerCandidates.call(h.pool, 12060);
    assert.deepEqual(promotions, [[4, false], [3, false]], 'an earlier displacement is served once on exposure');

    let previous;
    h.pool.chassis.prepare_surface_hosts = snapshot => {
        const prepared = sharedSurfaceDecisions(previous ? [previous, snapshot] : [snapshot]).at(-1);
        previous = snapshot;
        return prepared;
    };
    h.prototype.buildWarmScrollerCandidates.call(h.pool, 12070);
    states.get(4).lastMeasuredPresentationScrollY = 600;
    states.get(4).admissionScrollPending = true;
    h.prototype.buildWarmScrollerCandidates.call(h.pool, 12080);
    h.prototype.buildWarmScrollerCandidates.call(h.pool, 12090);
    assert.deepEqual(promotions.slice(2), [[4, true]], 'a disjoint scroll in a visible nested host gets foreground service once');
});
