import test from 'node:test';
import assert from 'node:assert/strict';
import {surfaceRequire} from './surface-test-loader.mjs';
import {sharedSurfaceDecision, sharedSurfaceDecisions} from './shared-surface-policy.mjs';
const {materializeSurfaceSchedule} = surfaceRequire('./surface-scheduler');
const candidate = (id, branch, coverage, distance = 0, retained = false) => ({
    layerId: branch, branch, surface: {id, backingWidth: 100, backingHeight: 200},
    rank: {coverage, distance, retained},
});

// Cross-boundary tests exercise real Rust decisions and the presentation
// adapter. Shared Rust tests own ordering, budgets, activity and geometry.
const scheduleSurfaces = (candidates, capacity) => {
    const snapshot = {version: 1, now: 0, capacity, hosts: [],
        candidates: candidates.map(c => ({id: c.surface.id, owner: null,
            rect: [0,0,100,200], retained: c.rank.retained, ready: !!c.rank.ready, pixels: 20000}))};
    return materializeSurfaceSchedule(candidates, sharedSurfaceDecision(snapshot));
};

test('real Rust bridge output materializes unchanged descriptors and signed replay ranks', () => {
    const input = [candidate('b', 2, 0), candidate('a', 1, 0)];
    const result = scheduleSurfaces(input, 4);
    assert.equal(result.admitted.length, 2);
    assert.equal(result.admitted.map(c => c.surface.id).join(','), 'a,b');
    assert.equal(result.plans.get(1).surfaces[0].replayPriority, -2);
    assert.equal(result.plans.get(2).surfaces[0].replayPriority, -1);
    assert.equal(result.overloaded, false);
    assert.equal(result.backingPixels, 40000);
});

test('ready visible redraws use total layer pixels while preserving installation and optional ranks', () => {
    const host = {id: 1, parent: null, bounds: [0,0,100,100], viewport: [100,100],
        content: [100,1000], offset: [0,0], observed: [0,0], basis: [1,0,0,1],
        active: true, geometry: 'page'};
    const tiles = [['d',6,100], ['a',7,80], ['c',7,80], ['b',4,100], ['e',4,900,110], ['f',6,900,150]]
        .map(([id,layerId,pixels,y = 0]) => ({id, layerId, pixels, owner: y ? 1 : null,
            rect: [0,y,100,y+30], retained: true, ready: y === 0}));
    const snapshot = (patch = {}) => ({version: 2, now: 0, capacity: 6,
        candidates: tiles.map(t => t.id === 'c' ? {...t, ...patch} : t)});
    const [, ready, ...fallback] = sharedSurfaceDecisions([
        {version: 1, now: 0, viewport: host.bounds, hosts: [host]},
        snapshot(), snapshot({ready: false}), snapshot({retained: false}), snapshot({layerId: undefined}),
    ]);
    const result = materializeSurfaceSchedule(tiles.map(t => candidate(t.id, t.layerId, 0)), ready);
    assert.deepEqual(result.admitted.map(c => c.surface.id), ['a','b','c','d','e','f']);
    assert.deepEqual(Array.from(result.plans.keys()), [7,4,6]);
    const plan = layer => Array.from(result.plans.get(layer).surfaces, s => [s.id, s.replayPriority]);
    assert.deepEqual(plan(7), [['a',-4], ['c',-3]], 'both tiles contribute to the layer cost');
    assert.deepEqual(plan(4), [['b',-6], ['e',1]], 'the nearby first draw keeps its slot');
    assert.deepEqual(plan(6), [['d',-5], ['f',7]], 'equal costs preserve the original order');
    for (const decision of fallback) assert.equal(decision.redrawOrdinals, undefined);
});

test('invalid prepared branch is denied without freezing healthy admission and recovers', () => {
    const host = (id, width) => ({id, parent: null, bounds: [0,0,100,100],
        visible:[0,0,100,100],viewport:[width,100],content:[100,1000],
        offset:[0,0],observed:[0,0],basis:[1,0,0,1],active:true,geometry:'same'});
    const prepare = (now, width) => ({version:1, now, viewport:[0,0,100,100],
        hosts:[host(1,100),host(2,width)]});
    const admit = now => ({version:2,now,capacity:64,candidates:[1,2].map(owner => ({
        id:`tile-${owner}`,owner,rect:[0,0,100,100],retained:true,ready:true,pixels:10000}))});
    const [bad, first, good, recovered] = sharedSurfaceDecisions([
        prepare(0,-28),admit(0),prepare(16,100),admit(16)]);
    assert.equal(bad[1].unavailableReason,'negative surface extent');
    assert.deepEqual(first.admitted,[0]);
    assert.equal(first.denied[0][1],'outside-preparation-trajectory');
    assert.equal(good[1].unavailableReason,undefined);
    assert.deepEqual(recovered.admitted,[0,1]);
});

test('real bridge reports overload without hiding denial behind allocation counters', () => {
    const result = scheduleSurfaces([candidate('a', 1, 0), candidate('b', 2, 0)], 1);
    assert.equal(result.overloaded, true);
    assert.equal(result.denied[0].reason, 'visible-demand-exceeds-budget');
});

test('batched observations preserve activity across snapshots and expire it', () => {
    const snapshot = (now, y) => ({version:1, now, capacity:3, hosts:[{
        id:1,parent:null,bounds:[0,0,100,100],visible:[0,0,100,100],viewport:[100,100],
        offset:[0,y],observed:[0,y],basis:[1,0,0,1],active:true,geometry:'same',
    }],candidates:[{id:'ahead',owner:1,rect:[0,300,100,400],retained:false,ready:false,pixels:10000}]});
    const results=sharedSurfaceDecisions([snapshot(0,0),snapshot(20,50),snapshot(300,50)]);
    assert.equal(results[0].ranks[0].coverage,4);
    assert.equal(results[1].ranks[0].coverage,1);
    assert.equal(results[2].ranks[0].coverage,4);
});

test('the first unsubmitted nearby tile can draw at rest once visible tiles are ready', () => {
    const host = {id: 1, parent: null, bounds: [0,0,100,100], viewport: [100,100],
        content: [100,1000], offset: [0,0], observed: [0,0], basis: [1,0,0,1],
        active: true, geometry: 'page'};
    const tiles = [0,110,150].map((y,i) => ({id: String(i), owner: 1, rect: [0,y,100,y+30],
        retained: true, ready: false, pixels: 3000}));
    const admit = (ready, capacity = 3) => ({version: 2, now: 0, capacity,
        candidates: tiles.map((tile, i) => ({...tile, ready: ready.includes(i)}))});
    const [, cold, first, second, complete, denied] = sharedSurfaceDecisions([
        {version: 1, now: 0, viewport: [0,0,100,100], hosts: [host]},
        admit([]), admit([0]), admit([0,1]), admit([0,1,2]), admit([0], 1),
    ]);
    assert.deepEqual(first.ranks.map(r => r.coverage), [0,4,4]);
    assert.equal(cold.incomingFirstDraw, null);
    assert.equal(first.incomingFirstDraw, 1);
    assert.equal(second.incomingFirstDraw, 2);
    assert.equal(complete.incomingFirstDraw, null);
    assert.equal(denied.incomingFirstDraw, null);
});

test('pre-scroll first draw credits compatible offscreen pixels while the replacement stays pending', () => {
    const host = {id: 1, parent: null, bounds: [0,0,100,100], viewport: [100,100],
        content: [100,1000], offset: [0,0], observed: [0,0], basis: [1,0,0,1],
        active: true, geometry: 'page'};
    const schedule = (idleBeforeScroll, visibleReady, compatible) => ({
        version: 2, now: 0, capacity: 3, idleBeforeScroll,
        candidates: [0,110,150].map((y,i) => ({id: String(i), owner: 1, rect: [0,y,100,y+30],
            retained: true, ready: i === 0 && visibleReady,
            displayed: i === 0 || (i === 1 && compatible), pixels: 3000})),
    });
    const [, idle, scrolling, visiblePending, replaced] = sharedSurfaceDecisions([
        {version: 1, now: 0, viewport: host.bounds, hosts: [host]},
        schedule(true, true, true), schedule(false, true, true),
        schedule(true, false, true), schedule(true, true, false),
    ]);
    assert.equal(idle.incomingFirstDraw, 2);
    assert.ok(idle.admitted.includes(1));
    assert.equal(idle.ranks[1].ready, false);
    assert.equal(scrolling.incomingFirstDraw, 1);
    assert.equal(visiblePending.incomingFirstDraw, null);
    assert.equal(replaced.incomingFirstDraw, 1);
});

test('idle first draw yields to unpublished nearby work and stops on scroll', () => {
    const page = {id: 1, parent: null, bounds: [0,0,100,100], viewport: [100,100],
        content: [100,1000], offset: [0,0], observed: [0,0], basis: [1,0,0,1],
        active: true, geometry: 'page'};
    const prepare = {version: 1, now: 0, viewport: page.bounds, hosts: [page]};
    const schedule = (idleBeforeScroll, published) => ({version: 2, now: 0, capacity: 3, idleBeforeScroll,
        candidates: [0,350,320].map((y, i) => ({id: String(i), owner: 1, rect: [0,y,100,y+40],
            retained: i === 0, ready: i === 0, published: i === 0 && published, pixels: 4000}))});
    const [, waiting, idle, scrolling, constrained] = sharedSurfaceDecisions([
        prepare, schedule(true, false), schedule(true, true), schedule(false, true),
        {...schedule(true, true), limitSpeculation: true}]);
    assert.deepEqual(waiting.admitted, [0]);
    assert.deepEqual(idle.admitted, [0,2]);
    assert.equal(idle.incomingFirstDraw, 2);
    assert.deepEqual(constrained.admitted, [0]);
    assert.deepEqual(scrolling.admitted, [0]);
    assert.equal(scrolling.incomingFirstDraw, null);
});

test('the extra viewport for idle discovery applies only before scrolling and respects admission limits', () => {
    const page = {id: 1, parent: null, bounds: [0,0,100,100], viewport: [100,100],
        content: [100,1000], offset: [0,0], observed: [0,0], basis: [1,0,0,1],
        active: true, geometry: 'page'};
    const prepare = idleBeforeScroll => ({version: 1, now: 0, viewport: page.bounds, hosts: [page], idleBeforeScroll});
    const schedule = {version: 2, now: 0, capacity: 3, idleBeforeScroll: true,
        candidates: [0,460,550].map((y,i) => ({id: String(i), owner: 1, rect: [0,y,100,y+30],
            retained: i === 0, ready: i === 0, published: i === 0, pixels: 3000}))};
    const [, initial, limited, , ordinary] = sharedSurfaceDecisions([
        prepare(true), schedule, {...schedule, limitSpeculation: true}, prepare(false), schedule]);
    assert.deepEqual(initial.admitted, [0,1]);
    assert.equal(initial.incomingFirstDraw, 1);
    assert.deepEqual(limited.admitted, [0]);
    assert.deepEqual(ordinary.admitted, [0]);
});

test('a viewport jump resets canvas prediction and the next scroll establishes it again', () => {
    const prepare = (now, y) => ({version: 1, now, viewport: [0,0,100,100], hosts: [{
        id: 1, parent: null, bounds: [0,0,100,100], visible: [0,0,100,100],
        viewport: [100,100], content: [100,3000], offset: [0,y], observed: [0,y],
        basis: [1,0,0,1], active: true, geometry: 'root',
    }]});
    const [,,landing,next] = sharedSurfaceDecisions([
        prepare(0,0), prepare(16,50), prepare(32,900), prepare(48,925),
    ]);
    assert.deepEqual(landing[0].prepared, sharedSurfaceDecisions([prepare(32,900)])[0][0].prepared);
    assert.equal(landing[0].disjointScroll, true);
    assert.equal(next[0].disjointScroll, undefined, 'incremental movement does not repeat the jump');
    assert.ok(next[0].prepared[3] > landing[0].prepared[3] + 25);
});

test('a scrollbar replaces the clipped visible content at the exact page boundary', () => {
    const prepare = (now, top, y) => ({version: 1, now, viewport: [0,0,100,100], hosts: [
        {id: 1, parent: null, bounds: [0,0,100,100], viewport: [100,100], content: [100,1000],
            offset: [0,0], observed: [0,0], basis: [1,0,0,1], active: true, geometry: 'page'},
        {id: 2, parent: 1, bounds: [0,top,100,top+100], viewport: [100,100], content: [100,1000],
            offset: [0,y], observed: [0,y], basis: [1,0,0,1], active: true, geometry: 'shelf'},
    ]});
    for (const top of [0, 68]) {
        const height = 100 - top;
        const [,overlap,landing] = sharedSurfaceDecisions([
            prepare(0, top, 0), prepare(16, top, height - 0.25), prepare(32, top, 2 * height - 0.25),
        ]);
        assert.equal(overlap[1].disjointScroll, undefined);
        assert.equal(landing[1].disjointScroll, true);
        assert.deepEqual(landing[1].returnRegion, overlap[1].required);
        assert.equal(landing[0].disjointScroll, undefined);
    }
    // Both clipped strips changed when layout moved the shelf across the screen.
    // Its own one-pixel scroll did not move one strip onto the other.
    const [,layout] = sharedSurfaceDecisions([prepare(0, -80, 0), prepare(16, 80, 1)]);
    assert.equal(layout[1].disjointScroll, undefined);
    assert.equal(layout[1].returnRegion, undefined);
});

test('smoothly replacing a clipped viewport earns the same mount allowance as a jump', () => {
    const prepare = (now, y, top = 60, trackMountExposure = true, width = 100) => ({
        version: 1, now, trackMountExposure, viewport: [0,0,100,100], hosts: [{
            id: 1, parent: null, bounds: [0,top,width,top+100], viewport: [width,100],
            content: [width,1500], offset: [0,y], observed: [0,y], basis: [1,0,0,1],
            active: true, geometry: 'shelf',
        }],
    });
    const decisions = frames => sharedSurfaceDecisions(frames).map(([p]) => p);
    const smooth = decisions([0,17,14,30,39,40,44].map((y,i) => prepare(i*16,y)));
    assert.deepEqual(smooth.map(p => p.disjointScroll === true), [false,false,false,false,false,true,false]);
    assert.ok(smooth.every(p => p.returnRegion === undefined), 'each displayed tile still overlaps its predecessor');
    assert.equal(decisions([prepare(0,0),prepare(16,40)])[1].disjointScroll, true);
    for (const frames of [
        [prepare(0,0),prepare(16,25),prepare(32,25,120),prepare(48,40),prepare(64,58)],
        [prepare(0,0),prepare(16,25),prepare(32,25,60,true,80),prepare(48,40,60,true,80)],
        [prepare(0,0),prepare(16,25),prepare(32,39,60,false),prepare(48,55)],
        [prepare(0,0),prepare(16,20),prepare(32,20,-60),prepare(48,21,-60)],
    ]) {
        assert.ok(decisions(frames).every(p => p.disjointScroll === undefined),
            'hidden hosts, a changed coordinate space, finished tracking, and ancestor-only travel reset or preserve overlap');
    }
});

test('a submitted tile or its compatible displayed bitmap can survive a disjoint return within budget', () => {
    const prepare = (now, y, width = 100) => ({version: 1, now, viewport: [0,0,width,100], hosts: [{
        id: 1, parent: null, bounds: [0,0,width,100], visible: [0,0,width,100],
        viewport: [width,100], content: [width,3000], offset: [0,y], observed: [0,y],
        basis: [1,0,0,1], active: true, geometry: 'root',
    }]});
    const candidates = [[900,true,true], [12,true,true], [12,false,false], [12,true,false], [450,true,true]]
        .map(([y,retained,ready], i) => ({id: String(i), owner: 1,
            rect: [0,y,16,y+12], retained, ready, pixels: 192}));
    const schedule = now => ({version: 2, now, capacity: 20, candidates});
    const atLanding = [prepare(0,10), prepare(16,900)];
    const [,,held] = sharedSurfaceDecisions([...atLanding, schedule(16)]);
    assert.deepEqual(held.ranks.map(r => r.coverage), [0,8,7,7,7]);
    assert.deepEqual(held.admitted, [0,1]);
    const reading = [...atLanding, prepare(60000,900)];
    const afterReading = sharedSurfaceDecisions([...reading, schedule(60000)]).at(-1);
    assert.deepEqual(afterReading.ranks.map(r => r.coverage), [0,8,7,7,7]);
    assert.deepEqual(afterReading.admitted, [0,1]);
    const pressure = sharedSurfaceDecisions([...reading, {...schedule(60000), capacity: 1}]).at(-1);
    assert.deepEqual(pressure.admitted, [0], 'the current view owns the last slot');
    const renumbered = {...candidates[1], id: 'moved', retained: false, ready: false, displayed: true};
    const returning = {...schedule(16), candidates: [candidates[0], renumbered]};
    const [,,funded, scarce, ,visible] = sharedSurfaceDecisions([...atLanding, returning,
        {...returning, capacity: 1}, prepare(32,10), {...returning, now: 32}]);
    assert.deepEqual(funded.displayOnly, [1]);
    assert.equal(funded.backingPixels, 384);
    const [, , redraw] = sharedSurfaceDecisions([...atLanding, {...returning, candidates: [
        {...candidates[0], layerId: 7}, renumbered,
        {...candidates[0], id: 'small', layerId: 8, pixels: 48},
    ]}]);
    assert.deepEqual(redraw.displayOnly, [1]);
    assert.deepEqual(redraw.redrawOrdinals, [1,0], 'the return bitmap has no draw slot');
    const hostPlan = materializeSurfaceSchedule(returning.candidates.map(c => candidate(c.id, 1, 0)), funded);
    assert.deepEqual(Array.from(hostPlan.plans.get(1).surfaces, s => s.id), ['0']);
    assert.deepEqual(scarce.displayOnly, []);
    assert.deepEqual(scarce.admitted, [0]);
    assert.deepEqual(visible.displayOnly, []);
    assert.equal(visible.ranks[1].coverage, 0);
    assert.equal(visible.ranks[1].ready, false, 'the visible lease still owes a submission');
    for (const observation of [prepare(8,900), prepare(25,900,120), prepare(25,1800)]) {
        const results = sharedSurfaceDecisions([...atLanding, observation, schedule(observation.now)]);
        assert.equal(results.at(-1).ranks[1].coverage, 7);
    }
});

test('nested shelves retain their own last exposure across unrelated jumps', () => {
    const host = (id, parent, top, y) => ({
        id, parent, bounds: [0,top,100,top+100], visible: [0,0,100,100], viewport: [100,100],
        content: [100,2400], offset: [0,y], observed: [0,y], basis: [1,0,0,1],
        active: true, geometry: String(id),
    });
    const prepare = (now, y, children = true) => ({version: 1, now, viewport: [0,0,100,100],
        hosts: [host(1,null,0,y), ...(children ? [host(2,1,-y,3), host(3,1,900-y,7)] : [])]});
    const moves = [prepare(0,0), prepare(16,900), prepare(32,1800)];
    const [initial, landing, next, removed] = sharedSurfaceDecisions([...moves, prepare(48,0,false)]);
    assert.equal(initial[1].returnRegion, undefined);
    assert.deepEqual(landing.map(p => p.disjointScroll), [true, undefined, undefined],
        'only the scroller that moved between two visible nonoverlapping views replaced its contents');
    assert.deepEqual(landing[1].returnRegion, initial[1].required);
    assert.equal(landing[2].returnRegion, undefined);
    assert.deepEqual(next[1].returnRegion, initial[1].required);
    assert.deepEqual(next[2].returnRegion, landing[2].required);
    for (const now of [5017, 60000]) {
        const resting = sharedSurfaceDecisions([...moves, prepare(now, 1800)]).at(-1);
        assert.equal(resting[1].returnRegion, undefined);
        assert.deepEqual(resting[2].returnRegion, landing[2].required);
    }
    assert.deepEqual(removed.map(p => p.id), [1]);
});

test('recursive preparation and admission use the same immutable observation transaction', () => {
    const hosts=(y)=>[
        {id:1,parent:null,bounds:[0,0,400,300],visible:[0,0,400,300],viewport:[400,300],content:[400,5000],
            offset:[0,y],observed:[0,y],basis:[1,0,0,1],active:true,geometry:'root'},
        {id:2,parent:1,bounds:[0,400-y,400,500-y],visible:[0,0,400,300],viewport:[400,100],content:[5000,100],
            offset:[0,0],observed:[0,0],basis:[1,0,0,1],active:false,geometry:'shelf'},
    ];
    const prepare=(now,y)=>({version:1,now,viewport:[0,0,400,300],hosts:hosts(y)});
    const [idle,moving,decision]=sharedSurfaceDecisions([prepare(0,0),prepare(50,100),{
        version:2,now:50,capacity:64,hosts:[],resources:{viewportPixels:120000,unreleasedPixels:0},
        candidates:[
            {id:'upcoming',owner:2,rect:[0,0,400,100],retained:false,ready:false,pixels:40000},
            {id:'idle-horizontal',owner:2,rect:[600,0,1000,100],retained:false,ready:false,pixels:40000},
        ]}]);
    assert.deepEqual(idle[1].prepared,[0,0,400,100]);
    assert.deepEqual(moving[1].prepared,[0,0,400,100]);
    assert.deepEqual(decision.admitted,[0]);
    assert.equal(decision.ranks[0].coverage,1);
    assert.equal(decision.denied[0][1],'outside-preparation-trajectory');
    assert.equal(decision.optionalPixels,40000);
    assert.equal(decision.optionalLimit,240000);
});

test('unreleased physical cost prevents admission without consuming the same allocation twice',()=>{
    const s={version:1,now:0,capacity:64,hosts:[],
        resources:{viewportPixels:1000000,unreleasedPixels:64*1024*1024-10000},
        candidates:[{id:'visible',owner:null,rect:[0,0,100,100],retained:true,ready:true,pixels:10000},
            {id:'extra',owner:null,rect:[0,0,100,100],retained:false,ready:false,pixels:1}]};
    const d=sharedSurfaceDecision(s);
    assert.deepEqual(d.admitted,[0]);
    assert.equal(d.backingPixels,10000);
    assert.equal(d.denied[0][1],'backing-pixel-budget');
    assert.equal(d.overloaded,true);
});

test('safety survives idle boundaries; retention reuses ready content but yields under pressure',()=>{
    const hosts=[{id:1,parent:null,bounds:[0,0,100,100],visible:[0,0,100,100],
        viewport:[100,100],content:[100,2000],offset:[0,500],observed:[0,500],
        basis:[1,0,0,1],active:true,geometry:'root'}];
    const prepare={version:1,now:5000,viewport:[0,0,100,100],hosts};
    const candidates=[
        {id:'visible',owner:1,rect:[0,500,100,600],retained:true,ready:true,pixels:10000},
        {id:'safety',owner:1,rect:[0,600,100,650],retained:false,ready:false,pixels:5000},
        {id:'retained',owner:1,rect:[0,710,100,740],retained:true,ready:true,pixels:3000},
        {id:'cold',owner:1,rect:[0,360,100,390],retained:false,ready:false,pixels:3000},
        {id:'unsubmitted',owner:1,rect:[0,360,100,390],retained:true,ready:false,pixels:3000},
        {id:'too-far',owner:1,rect:[0,760,100,790],retained:true,ready:true,pixels:3000},
    ];
    const schedule=capacity=>({version:2,now:5000,capacity,hosts:[],candidates});
    const [,room,pressure]=sharedSurfaceDecisions([prepare,schedule(64),schedule(2)]);
    assert.deepEqual(room.admitted,[0,1,2]);
    assert.deepEqual(room.ranks.map(r=>r.coverage),[0,4,6,7,7,7]);
    assert.deepEqual(pressure.admitted,[0,1]);
    assert.ok(pressure.denied.some(([i,why])=>i===2&&why==='preparation-budget'));
});

test('readiness feedback extends forward horizon without duplicate-sample inflation',()=>{
    const snapshot=(now,readiness)=>({version:1,now,viewport:[0,0,100,100],hosts:[],readiness});
    // An exposed host makes the calibrated horizon observable in the DTO.
    const h={id:1,parent:null,bounds:[0,0,100,100],visible:[0,0,100,100],viewport:[100,100],
        content:[100,2000],offset:[0,0],observed:[0,0],basis:[1,0,0,1],active:true,geometry:'root'};
    const inputs=[snapshot(0,[]),snapshot(10,[['revision1',220]]),snapshot(20,[['revision1',900]])];
    inputs.forEach(i=>i.hosts=[h]);
    assert.deepEqual(sharedSurfaceDecisions(inputs).map(p=>p[0].horizonMs),[250,490,490]);
});

test('iPhone can share the offscreen budget between incoming and reversal tiles', () => {
    const prepare = (now, y) => ({version:1, now, viewport:[0,0,100,100], hosts:[{
        id:1, parent:null, bounds:[0,0,100,100], visible:[0,0,100,100], viewport:[100,100],
        content:[100,1200], offset:[0,y], observed:[0,y], basis:[1,0,0,1], active:true, geometry:'page',
    }]});
    const tile = (id, top, ready) => ({id, owner:1, rect:[0,top,100,top+50], retained:ready, ready, pixels:5000});
    const schedule = {
        version:2, now:40, capacity:8, hosts:[], limitSpeculation:true,
        resources:{viewportPixels:10000, unreleasedPixels:0},
        candidates:[tile('visible', 200, true), tile('near', 150, true),
            tile('far', 100, true), tile('incoming', 300, false)],
    };
    const [, , limited, split, countOnly] = sharedSurfaceDecisions([
        prepare(0,180), prepare(40,200), schedule, {...schedule, reserveIncoming:true},
        {...schedule, reserveIncoming:true, resources:undefined},
    ]);
    assert.deepEqual(limited.admitted, [0,1,2]);
    assert.deepEqual(split.admitted, [0,3,1]);
    assert.equal(split.optionalLimit, limited.optionalLimit);
    assert.equal(split.borrowedForwardPixels, 0);
    assert.deepEqual(countOnly.admitted, [0,3,1,2]);
});

test('forward reserve borrows spare capacity without granting nested horizontal overscan',()=>{
    const hosts=y=>[
        {id:1,parent:null,bounds:[0,0,100,100],visible:[0,0,100,100],viewport:[100,100],
            content:[100,4000],offset:[0,y],observed:[0,y],basis:[1,0,0,1],active:true,geometry:'root'},
        {id:2,parent:1,bounds:[0,500-y,100,600-y],visible:[0,0,0,0],viewport:[100,100],
            content:[4000,100],offset:[0,0],observed:[0,0],basis:[1,0,0,1],active:false,geometry:'shelf'}];
    const prepare=(now,y)=>({version:1,now,viewport:[0,0,100,100],hosts:hosts(y)});
    const candidates=[
        {id:'visible',owner:1,rect:[0,10,100,110],retained:true,ready:true,pixels:10000},
        {id:'forward',owner:2,rect:[0,0,100,100],retained:false,ready:false,pixels:30000},
        {id:'idle-child-axis',owner:2,rect:[200,0,300,100],retained:false,ready:false,pixels:10000},
    ];
    const schedule=(now,capacity=64)=>({version:2,now,capacity,hosts:[],candidates,
        resources:{viewportPixels:10000,unreleasedPixels:0}});
    const [, , moving, , paused, pressure, , expired]=sharedSurfaceDecisions([
        prepare(0,0),prepare(50,10),schedule(50),prepare(500,10),schedule(500),schedule(500,4),
        prepare(1600,10),schedule(1600)]);
    assert.deepEqual(moving.admitted,[0,1]);
    assert.equal(moving.ranks[1].coverage,5);
    assert.equal(moving.borrowedForwardPixels,30000);
    assert.equal(moving.optionalLimit,20000);
    const [, , constrained, retina] = sharedSurfaceDecisions([
        prepare(0,0),prepare(50,10),{...schedule(50),limitSpeculation:true},
        {...schedule(50),limitSpeculation:true,resources:{viewportPixels:3_150_000,unreleasedPixels:0}}]);
    assert.deepEqual(constrained.admitted,[0], 'phone budget preserves visible work without borrowing for a warm shelf');
    assert.equal(constrained.optionalLimit,10000);
    assert.equal(constrained.borrowedForwardPixels,0);
    assert.equal(retina.optionalLimit,2*1024*1024);
    assert.deepEqual(paused.admitted,[0,1]);
    assert.deepEqual(pressure.admitted,[0], 'borrowing leaves physical slot headroom');
    assert.deepEqual(expired.admitted,[0,1], 'idle filling remains eligible at lower priority');
    assert.ok(expired.ranks[1].distance > paused.ranks[1].distance);
    assert.equal(moving.ranks[2].coverage,7);
});

test('reverse buffer is funded before forward demand and materializes the new execution rank',()=>{
    const prepare=(now,y)=>({version:1,now,viewport:[0,0,100,100],hosts:[{
        id:1,parent:null,bounds:[0,0,100,100],visible:[0,0,100,100],viewport:[100,100],
        content:[100,4000],offset:[0,y],observed:[0,y],basis:[1,0,0,1],active:true,geometry:'root'}]});
    const candidates=[
        {id:'visible',owner:1,rect:[0,500,100,550],retained:true,ready:true,pixels:10000},
        {id:'ahead',owner:1,rect:[0,620,100,640],retained:false,ready:false,pixels:15000},
        {id:'reverse',owner:1,rect:[0,410,100,430],retained:false,ready:false,pixels:15000},
        {id:'old-far-forward',owner:1,rect:[0,900,100,950],retained:true,ready:true,pixels:10000},
    ];
    const schedule=(now,capacity=64)=>({version:2,now,capacity,candidates,
        resources:{viewportPixels:10000,unreleasedPixels:0}});
    const [, ,moving,pressure, ,reversed]=sharedSurfaceDecisions([
        prepare(0,400),prepare(50,500),schedule(50),schedule(50,2),prepare(100,480),schedule(100)]);
    assert.equal(moving.ranks[2].coverage,2, 'cold reverse tile gets a protected preparation class');
    assert.deepEqual(pressure.admitted,[0,2], 'same small budget chooses the reverse buffer over speculation');
    assert.ok(moving.admitted.indexOf(1)<moving.admitted.indexOf(2), 'incoming executes before replenishment');
    assert.equal(moving.incomingFirstDraw, 1);
    assert.equal(pressure.incomingFirstDraw, null, 'a denied tile cannot request drawing');
    assert.equal(reversed.incomingFirstDraw, 2, 'the grant follows the new direction');
    assert.equal(reversed.ranks[2].coverage,1);
    assert.equal(reversed.ranks[1].coverage,2);
    assert.equal(reversed.ranks[3].coverage,7);
    const descriptors=candidates.map(c=>candidate(c.id,1,0));
    const result=materializeSurfaceSchedule(descriptors,reversed);
    assert.deepEqual(result.admitted.map(c=>c.surface.id),['visible','reverse','ahead']);
    assert.ok(result.plans.get(1).surfaces[0].replayPriority<=0);
    assert.equal(result.plans.get(1).surfaces[1].replayPriority, 1);
    assert.ok(result.plans.get(1).surfaces[2].replayPriority > 1);
});

test('a mounted shelf can use spare backing without getting the incoming first draw', () => {
    const prepare = (now, y, mounted, retainOverlap) => ({
        version: 1, now, mounted, retainOverlap, viewport: [0,0,100,100], hosts: [
            {id: 1, parent: null, bounds: [0,0,100,100], viewport: [100,100], content: [100,3000],
                offset: [0,y], observed: [0,y], basis: [1,0,0,1], active: true, geometry: 'page'},
            {id: 2, parent: 1, bounds: [0,920-y,100,960-y], viewport: [100,40], content: [300,40],
                offset: [0,0], observed: [0,0], basis: [1,0,0,1], active: false, geometry: 'shelf'},
        ],
    });
    const schedule = {version: 2, now: 10, capacity: 64,
        resources: {viewportPixels: 10000, unreleasedPixels: 0}, candidates: [
            {id: 'page', owner: 1, rect: [0,166,100,266], retained: true, ready: true, pixels: 10000},
            {id: 'strip', owner: 2, rect: [0,0,100,40], retained: false, ready: false, pixels: 4000},
            {id: 'side', owner: 2, rect: [100,0,200,40], retained: false, ready: false, pixels: 4000},
        ]};
    for (const [mounted, enabled] of [[false, true], [true, false], [true, true]]) {
        const [, hosts, decision] = sharedSurfaceDecisions([
            prepare(0, 150, mounted, enabled), prepare(10, 166, mounted, enabled), schedule,
        ]);
        assert.deepEqual(decision.admitted, mounted && enabled ? [0,1] : [0]);
        assert.equal(decision.incomingFirstDraw, null);
        if (mounted && enabled) {
            assert.deepEqual(hosts.find(h => h.id === 2).prepared, [0,0,100,40]);
            const result = materializeSurfaceSchedule(
                schedule.candidates.map(c => candidate(c.id, c.owner, 0)), decision);
            assert.ok(result.plans.get(1).surfaces[0].replayPriority <= 0);
            assert.ok(result.plans.get(2).surfaces[0].replayPriority > 1);
        }
    }
});

test('nested ready reverse surfaces borrow beyond the optional allowance before far forward work',()=>{
    const prepare=(now,y)=>({version:1,now,viewport:[0,0,100,100],hosts:[
        {id:1,parent:null,bounds:[0,0,100,100],visible:[0,0,100,100],viewport:[100,100],
            content:[100,4000],offset:[0,y],observed:[0,y],basis:[1,0,0,1],active:true,geometry:'root'},
        {id:2,parent:1,bounds:[0,400-y,100,450-y],visible:[0,0,0,0],viewport:[100,50],
            content:[2000,50],offset:[0,0],observed:[0,0],basis:[1,0,0,1],active:false,geometry:'shelf'},
    ]});
    const candidates=[
        {id:'visible',owner:1,rect:[0,500,100,550],retained:true,ready:true,pixels:10000},
        {id:'reverse-shelf',owner:2,rect:[0,0,100,50],retained:true,ready:true,pixels:30000},
        {id:'far-forward',owner:1,rect:[0,900,100,950],retained:false,ready:false,pixels:30000},
        {id:'idle-child-axis',owner:2,rect:[300,0,400,50],retained:true,ready:true,pixels:10000},
    ];
    const schedule=(capacity=64,unreleasedPixels=0)=>({version:2,now:50,capacity,candidates,
        resources:{viewportPixels:10000,unreleasedPixels}});
    const [, , room, slots, pixels]=sharedSurfaceDecisions([
        prepare(0,400),prepare(50,500),schedule(),schedule(5),schedule(64,64*1024*1024-55000)]);
    assert.equal(room.ranks[1].coverage,2, 'reverse exposure inherits the parent axis');
    assert.equal(room.ranks[3].coverage,7, 'no added horizontal child warmth');
    assert.deepEqual(room.admitted,[0,1,2]);
    assert.deepEqual([...room.borrowed].sort(), [1, 2]);
    const plan = materializeSurfaceSchedule(
        candidates.map(c => candidate(c.id, 1, 0)), room,
    ).plans.get(1);
    assert.deepEqual(Array.from(plan.surfaces, s => [s.id, s.borrowedScratch]), [
        ['visible', false], ['reverse-shelf', true], ['far-forward', true],
    ]);
    const {canvasPlanSignature} = surfaceRequire('./surface-host-policy');
    const funded = {...plan, surfaces: plan.surfaces.map(s => ({...s, borrowedScratch: false}))};
    assert.equal(canvasPlanSignature(plan), canvasPlanSignature(funded));
    assert.equal(room.optionalLimit,20000);
    assert.equal(room.borrowedReversePixels,30000);
    assert.equal(room.borrowedForwardPixels,30000);
    assert.deepEqual(room.borrowingLimit,[60,64*1024*1024-10000]);
    assert.deepEqual(slots.admitted,[0], 'four slots of headroom remain intact');
    assert.deepEqual(pixels.admitted,[0,1], 'reverse coverage gets limited borrowing pixels first');
    assert.equal(pixels.borrowedForwardPixels,0);
    assert.equal(pixels.backingPixels,40000);
});
