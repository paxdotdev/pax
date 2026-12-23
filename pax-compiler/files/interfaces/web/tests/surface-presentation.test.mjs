import test from 'node:test';
import assert from 'node:assert/strict';
import {surfaceRequire} from './surface-test-loader.mjs';
const {SurfaceCoordinator} = surfaceRequire('./surface-coordinator');

test('only an explicitly planned layer outside current demand can skip initial GPU setup for presentation', () => {
    const layers = {syncLayerCanvasLayouts(provider) { for (const id of [0, 1, 2, 3]) provider(id); }};
    let installed;
    const owner = new SurfaceCoordinator(new Map(), layers, () => {}, plan => { installed = plan; });
    const sync = rank => owner.sync(id => [
        {active: true, surfaces: [{id: 'missing', replayPriority: rank}]},
        {active: false, surfaces: [{id: 'parked', replayPriority: -2}]},
        {active: true, surfaces: []},
        undefined,
    ][id]);
    sync(1);
    assert.deepEqual(Array.from(installed.layersWithoutVisibleTiles), [0, 1, 2]);
    sync(0);
    assert.deepEqual(Array.from(installed.layersWithoutVisibleTiles), [1, 2]);
    assert.ok(installed.pending.includes('missing'));
    assert.deepEqual(Array.from(owner.presentationDemand(), t => [t.id, t.canvas]), [['missing', undefined]]);
    assert.equal(owner.presentationReady(), false);
});

test('visible tile priority can reverse while the same frame is in flight', () => {
    const {SurfaceCoordinator} = surfaceRequire('./surface-coordinator', {
        window: {innerWidth: 800, innerHeight: 600, devicePixelRatio: 2},
    });
    const canvas = id => ({id, dataset: {surfaceGeneration: '1', surfaceConfiguredGeneration: '1',
        surfaceContentRevision: '7', surfaceSubmittedRevision: '7'}});
    const canvases = new Map(['left', 'right'].map(id => [id, canvas(id)]));
    const layers = {syncLayerCanvasLayouts(provider) { provider(0); }};
    const owner = new SurfaceCoordinator(canvases, layers, () => {});
    const sync = ids => owner.sync(() => ({active: true, surfaces:
        ids.map((id, index) => ({id, replayPriority: index - ids.length}))}));
    sync(['left', 'right']);
    const sealed = owner.presentationCoverage();
    assert.ok(sealed);
    sync(['right', 'left']);
    assert.equal(owner.presentationCoverage().signature, sealed.signature);
    canvases.get('right').dataset.surfaceContentRevision = '8';
    assert.equal(owner.presentationCoverage(), undefined);
    assert.deepEqual(Array.from(owner.presentationDemand(), t => t.canvas), [canvases.get('left'), canvases.get('right')]);
    canvases.get('right').dataset.surfaceSubmittedRevision = '8';
    assert.notEqual(owner.presentationCoverage().signature, sealed.signature);
    sync(['left']);
    assert.deepEqual([...owner.presentationCoverage().required], ['left']);
    assert.deepEqual([...sealed.required], ['left', 'right'], 'the earlier frame owns its original demand');
});

test('a retained canvas on an unresolved host relinquishes its incoming turn', () => {
    const canvas = layerId => ({parentElement: {dataset: {}}, dataset: {
        layerId: String(layerId), hostSignature: 'root', logicalWidth: '10', logicalHeight: '10',
        expectedBackingWidth: '10', expectedBackingHeight: '10', replayPriority: '1',
        surfaceGeneration: '1',
    }});
    const canvases = new Map([['old', canvas(0)], ['next', canvas(1)]]);
    const layers = {syncLayerCanvasLayouts(provider) { provider(0); provider(1); }};
    let installed;
    const owner = new SurfaceCoordinator(canvases, layers, () => {}, plan => { installed = plan; });
    owner.sync(layer => layer === 0 ? undefined : {active: true, surfaces: [{id: 'next', replayPriority: 1}]});
    assert.deepEqual(Array.from(installed.surfaces, s => s.replayPriority), [2, 1]);
    owner.sync(layer => layer === 0 ? {active: true, surfaces: [{id: 'old', replayPriority: 1}]} : undefined);
    assert.deepEqual(Array.from(installed.surfaces, s => s.replayPriority), [1, 2]);
    assert.equal(owner.presentationReady(), true);
});

test('publication requires configured and submitted visible surfaces, but not warm tiles', () => {
    const canvases=new Map();
    const layers={syncLayerCanvasLayouts(provider){provider(0);}};
    const owner=new SurfaceCoordinator(canvases,layers,()=>{});
    owner.sync(()=>({active:true,surfaces:[{id:'visible',replayPriority:0},{id:'warm',replayPriority:2}]}));
    assert.equal(owner.presentationReady(),false);
    const canvas={dataset:{surfaceGeneration:'1',surfaceContentRevision:'7'}};
    canvases.set('visible',canvas);
    assert.equal(owner.presentationReady(),false);
    canvas.dataset.surfaceConfiguredGeneration='1';
    assert.equal(owner.presentationReady(),false);
    canvas.dataset.surfaceSubmittedRevision='7';
    assert.equal(owner.presentationReady(),true);
    canvas.dataset.surfaceContentRevision='8';
    assert.equal(owner.presentationReady(),false,'a changed scene needs a fresh submission');
    canvas.dataset.surfaceSubmittedRevision='8';
    assert.equal(owner.presentationReady(),true);
    canvas.dataset.surfaceGeneration='2';
    assert.equal(owner.presentationReady(),false,'a resized surface needs configuration');
});

test('reversing releases a configured lease and rearms the diagnostic for a new revision', t => {
    const warning = t.mock.method(console, 'warn', () => {});
    const canvas = {id: 'tile', dataset: {surfaceGeneration: '1',
        surfaceConfiguredGeneration: '1', surfaceContentRevision: '7'}};
    const layers = {syncLayerCanvasLayouts(provider) { provider(0); }};
    const owner = new SurfaceCoordinator(new Map([['tile', canvas]]), layers, () => {});
    const priority = replayPriority => owner.sync(() => ({active: true, surfaces: [{id: 'tile', replayPriority}]}));
    priority(-1);
    owner.presentationReady('no visible work reported', 0);
    owner.presentationReady('no visible work reported', 1010);
    owner.presentationReady('no visible work reported', 2020);
    assert.equal(warning.mock.callCount(), 1);
    assert.equal(warning.mock.calls[0].arguments[1].revision, '7');
    assert.equal(owner.presentationReady(), false);

    priority(2);
    assert.equal(owner.presentationReady(), true);
    priority(-1);
    canvas.dataset.surfaceContentRevision = '8';
    canvas.dataset.surfaceSubmittedRevision = '7';
    assert.equal(owner.presentationReady('no visible work reported', 3000), false);
    assert.equal(warning.mock.callCount(), 1);
    canvas.dataset.surfaceSubmittedRevision = '8';
    owner.presentationReady('no visible work reported', 4020);
    assert.equal(owner.presentationReady(), true);
    assert.equal(warning.mock.callCount(), 1);
});

test('a changing lease cannot hide another tile that still owes its revision', t => {
    const warning = t.mock.method(console, 'warn', () => {});
    const tile = id => ({id, dataset: {surfaceGeneration: '5', surfaceConfiguredGeneration: '5',
        surfaceContentRevision: '7'}});
    const first = tile('changing'), second = tile('stalled');
    const owner = new SurfaceCoordinator(new Map([[first.id, first], [second.id, second]]),
        {syncLayerCanvasLayouts(provider) { provider(0); }}, () => {});
    owner.sync(() => ({active: true, surfaces: [first, second].map(({id}) => ({id, replayPriority: 0}))}));
    owner.presentationReady('replay target', 0);
    first.dataset.surfaceContentRevision = '8';
    assert.equal(owner.presentationReady('replay target', 1010), false);
    assert.equal(warning.mock.callCount(), 1);
    assert.equal(warning.mock.calls[0].arguments[1].id, 'stalled');
});

test('a change in optional scratch credit refreshes the same lease without resetting its submission', () => {
    const tile = {width: 10, height: 10, parentElement: {dataset: {}}, dataset: {
        layerId: '2', hostSignature: 'scroller:1', tileKey:'0:0', logicalWidth: '10', logicalHeight: '10',
        expectedBackingWidth: '10', expectedBackingHeight: '10', replayPriority: '5',
        surfaceGeneration: '2', surfaceContentRevision: '3', surfaceSubmittedRevision: '3',
    }};
    const layers = {syncLayerCanvasLayouts(provider) {provider(2);}};
    const refreshed = [];
    let snapshot;
    const owner = new SurfaceCoordinator(new Map([['cell', tile]]), layers, ids => refreshed.push([...ids]), p => snapshot=p);
    const sync = loan => owner.sync(() => loan === undefined ? undefined : {
        layerId:2, active:true, surfaces:[{id:'cell', replayPriority:5, borrowedScratch:loan}],
    });
    sync(false);
    refreshed.length=0;
    for (const loan of [true,true,undefined,true,false]) {
        sync(loan);
        assert.equal(snapshot.surfaces[0].borrowedScratch,loan);
        assert.equal(snapshot.surfaces[0].generation,'2');
        assert.equal(tile.dataset.surfaceSubmittedRevision,'3');
    }
    assert.deepEqual(refreshed, [[2],[2],[2],[2]]);
});
