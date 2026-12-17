const assert = require('node:assert/strict');
const {test} = require('node:test');
const vm = require('node:vm');
const {localSite, galleryTitles, wheelPlan, missingArea, summarize, observe, approach} = require('../tools/wheel-scroll.cjs');

test('eager approaches still line up with the live nested scroller before sending it wheel input', async () => {
    for (const fixture of ['gallery', 'paxflix']) {
        for (const eager of [false, true]) {
            const calls = [], deltas = [105, 0];
            const root = {asElement: () => ({boundingBox: () => ({x: 32, y: 64, width: 600, height: 480})})};
            const page = {
                mouse: {move: (x, y) => calls.push(['move', x, y]), wheel: (x, y) => calls.push(['wheel', x, y])},
                waitForTimeout: ms => calls.push(['wait', ms]),
                evaluate: () => deltas.shift(), waitForFunction: () => root,
            };
            const approachDeltas = [];
            assert.equal(await approach(page, fixture, eager, approachDeltas), root);
            assert.deepEqual(approachDeltas, eager ? [fixture === 'gallery' ? 3108 : 2220, 105] : [105]);
            assert.deepEqual(calls, [
                ['move', 8, 660],
                ...(eager ? [['wheel', 0, fixture === 'gallery' ? 3108 : 2220], ['wait', 135]] : []),
                ['wheel', 0, 105], ['wait', eager ? 95 : 200], ['move', 332, 304],
            ]);
        }
    }
});

test('direct handoff requires the whole tablet at the fixed landing without extra wheel steps or idle time', async () => {
    const calls = [], deltas = [];
    const box = {left: 70, top: 107.11, right: 970, bottom: 722, width: 900, height: 615};
    const tablet = {offsetWidth: 1024, offsetHeight: 700, scrollHeight: 7772, clientHeight: 700,
        getBoundingClientRect: () => box};
    const root = {asElement: () => ({boundingBox: () => ({...box, x: box.left, y: box.top})})};
    const page = {
        mouse: {move: (x, y) => calls.push(['move', x, y]), wheel: (x, y) => calls.push(['wheel', x, y])},
        waitForFunction(fn, y, options) {
            assert.equal(options.timeout, 5000);
            const context = {scrollY: 2750, innerWidth: 1040, innerHeight: 888,
                document: {querySelectorAll: () => [tablet]}};
            const find = vm.runInNewContext('(' + fn + ')', context);
            assert.ok(!find(y));
            context.scrollY = 2781;
            box.bottom = 900;
            assert.ok(!find(y));
            box.bottom = 722;
            box.top = 80;
            assert.ok(!find(y));
            box.top = 109.11;
            assert.equal(find(y), tablet);
            box.top = 107.11;
            assert.equal(find(y), tablet);
            return root;
        },
    };
    assert.equal(await approach(page, 'paxflix', false, deltas, true), root);
    assert.deepEqual(deltas, [2781]);
    assert.deepEqual(calls, [['move', 8, 660], ['wheel', 0, 2781], ['move', 520, 414.61]]);
});

test('the direct flag is exclusive to the live tablet and cannot be combined with other approaches', () => {
    const {spawnSync} = require('node:child_process');
    const script = require.resolve('../tools/wheel-scroll.cjs');
    for (const [fixture, ...extra] of [['home'], ['gallery'], ['paxflix', '--eager'], ['paxflix', '--settled']]) {
        const result = spawnSync(process.execPath, [script, fixture, 'extreme', '--direct', ...extra],
            {encoding: 'utf8', env: {PAX_SITE_URL: ''}});
        assert.equal(result.status, 1);
        assert.match(result.stderr, /Usage: wheel-scroll/);
    }
});

test('only local previews can be opened', () => {
    assert.equal(localSite('http://127.0.0.1:4300/').origin, 'http://127.0.0.1:4300');
    for (const url of ['https://example.org', 'file:///tmp/site', 'http://localhost.example.org', 'http://localhost@10.0.0.1']) {
        assert.throws(() => localSite(url));
    }
});

test('a changing page height adjusts unsent input and the reverse leg', () => {
    for (const pace of ['moderate', 'extreme']) {
        const plan = wheelPlan(6595, pace, 'home').deltas;
        const start = plan.slice(0, Math.floor(plan.length * 0.4));
        const sent = start.reduce((a, b) => a + b, 0);
        for (const height of [6622, 6568]) {
            const deltas = start.concat(wheelPlan(height, pace, 'home', sent).deltas);
            assert.equal(deltas.filter(d => d > 0).reduce((a, b) => a + b, 0), height);
            assert.equal(deltas.reduce((a, b) => a + b, 0), 0);
        }
        assert.throws(() => wheelPlan(sent, pace, 'home', sent), /range changed/);
    }
});

test('both speeds reverse in full steps with room for one missed downward wheel', () => {
    for (const [pace, cap] of [['moderate', 70], ['extreme', 205]]) {
        const {deltas} = wheelPlan(7072, pace, 'paxflix');
        const turn = deltas.findIndex(delta => delta < 0);
        assert.equal(deltas.slice(0, turn).reduce((a, b) => a + b), 7072 - Math.ceil(cap / 2));
        assert.equal(deltas.reduce((a, b) => a + b), cap);
        assert.ok(deltas.slice(1).reduce((a, b) => a + b) >= 0);
        assert.ok(deltas.every(delta => Math.abs(delta) <= cap && Math.abs(delta) > cap * 0.95));
        const gallery = wheelPlan(8200, pace, 'gallery').deltas;
        assert.equal(gallery.filter(d => d > 0).reduce((a, b) => a + b), 8200);
        assert.equal(gallery.reduce((a, b) => a + b), 0);
        const home = wheelPlan(6595, pace, 'home').deltas;
        assert.equal(home.filter(d => d > 0).reduce((a, b) => a + b), 6595);
        assert.equal(home.reduce((a, b) => a + b), 0);
    }
});

test('clip overlapping fronts without hiding a gap in one column', () => {
    const tiles = [[-5, -5, 60, 110], [0, 0, 60, 100], [60, 25, 120, 100]];
    assert.equal(missingArea(tiles, 100, 100), 0.1);
    assert.equal(missingArea([...tiles, [60, 0, 100, 25]], 100, 100), 0);
    assert.equal(missingArea([], 100, 100), 1);
});

function sweep(positions) {
    const samples = positions.map((pos, i) => ({
        pos, at: 20 * i, pageY: 0, width: 200, height: 100, limit: 120,
        rects: [[0, 0, 200, 100]], rows: [], leaves: 10 + i,
    }));
    return {distance: 120, samples, issues: [], wheel: {forward: [10, 43, 76], reverse: [90, 130]}, layout: []};
}

test('score actual travel on either side of the turn without weighting idle callbacks', () => {
    const data = sweep([0, 20, 20, 60, 120, 120, 60, 0]);
    data.samples[3].rects = [];
    const result = summarize(data, 'home');
    assert.ok(result.valid);
    assert.equal(result.first.missingFraction, 50 / 120);
    assert.equal(result.first.pxPerSecond, 1500);
    assert.equal(result.return.missingFraction, 0);
    assert.equal(result.return.pxPerSecond, 3000);
    assert.equal(result.first.wheelEventsPerSecond, 30);
    assert.equal(result.return.wheelEventsPerSecond, 25);
    assert.equal(result.wheelTurnMs, 14);
    assert.equal(result.motionTurnMs, 40);
});

test('a late bottom, a displaced start or overlapping wheel directions invalidate a sweep', () => {
    const late = sweep([0, 60, 120, 60, 0]);
    late.samples.at(-1).limit = 200;
    assert.deepEqual(summarize(late, 'home').issues, ['missed endpoint']);
    assert.deepEqual(summarize(sweep([15, 60, 120, 60, 15]), 'home').issues, ['missed endpoint']);
    const crossed = sweep([0, 60, 120, 60, 0]);
    crossed.wheel.forward.push(105);
    assert.deepEqual(summarize(crossed, 'home').issues, ['unexpected wheel direction']);
});

function tablet(peak = 6965) {
    const first = Array.from({length: 70}, (_, i) => 100 * i).filter(pos => pos < peak);
    const back = Array.from({length: 70}, (_, i) => peak - 100 * i).filter(pos => pos >= 0);
    const data = sweep([...first, ...back]);
    data.inset = 70;
    data.layout = Array.from({length: 21}, (_, i) => ({top: 400 + 345 * i, height: 255, scrollWidth: 3160}));
    for (const s of data.samples) {
        s.width = 1024;
        s.height = 700;
        s.rects = [[0, 0, 1024, 700]];
        s.limit = 7000;
        s.rows = data.layout.map(({top}) => ({top, titles: 3, rects: [[0, 0, 1024, 340], [0, 340, 1024, 700]]}));
    }
    return data;
}

test('score poster and title entry independently, excluding obscured edges and rows spanning the turn', () => {
    const data = tablet();
    data.samples[1].rows.splice(1, 1); // first poster crop, second shelf
    data.samples[3].rows[1].titles = 0; // still inside the button area
    data.samples[4].rows[1].titles = 2; // first unobstructed title band
    data.samples.findLast(s => s.pos === 565).rows[0].titles = 1; // labels return first
    data.samples.findLast(s => s.pos === 465).rows[0].rects = []; // then poster
    const {valid, first, return: back} = summarize(data, 'paxflix');
    assert.ok(valid);
    assert.equal(first.shelves.entries, 20);
    assert.equal(first.shelves.titleEntries, 20);
    assert.equal(back.shelves.entries, 19);
    assert.equal(back.shelves.titleEntries, 19);
    for (const leg of [first, back]) {
        assert.equal(leg.shelves.uncoveredEntries, 1);
        assert.equal(leg.shelves.uncoveredObservations, 1);
        assert.equal(leg.shelves.incompleteTitles, 1);
    }
    assert.equal(first.shelves.missingTitles, 1);
    assert.equal(back.shelves.missingTitles, 2);
});

test('a partial third poster fails even when all three centers have coverage', () => {
    const data = tablet();
    const row = data.samples[1].rows[1];
    // The third poster runs from 664 to 956. Its interior ends near 912.
    row.rects = [[0, 645, 874, 900]];
    const gap = summarize(data, 'paxflix');
    assert.ok(gap.valid);
    assert.equal(gap.first.shelves.uncoveredEntries, 1);
    assert.equal(gap.return.shelves.uncoveredEntries, 0);
    row.rects.push([874, 645, 956, 900]);
    assert.equal(summarize(data, 'paxflix').first.shelves.uncoveredEntries, 0);
    row.rects = [[48, 645, 340, 900], [356, 645, 648, 900], [664, 645, 956, 900]];
    assert.equal(summarize(data, 'paxflix').first.shelves.uncoveredEntries, 0);
    data.layout[1].scrollWidth += 800;
    assert.ok(summarize(data, 'paxflix').issues.includes('incomplete shelf layout'));
});

test('first-pose gaps and duplicate title columns after entry stay distinct from new arrivals', () => {
    const data = tablet();
    data.samples[0].rows.shift();
    data.samples[1].rows[0].titleXs = [194, 194, 810];
    const result = summarize(data, 'paxflix');
    assert.ok(result.valid);
    assert.equal(result.first.shelves.initialUncovered, 1);
    assert.equal(result.first.shelves.initialMissingTitles, 3);
    assert.equal(result.first.shelves.incompleteTitleObservations, 1);
    assert.equal(result.first.shelves.missingTitles, 0);
    assert.equal(result.return.shelves.initialMissingTitles, 0);
});

test('the end shelf must still fit when a packet is lost', () => {
    const data = tablet(6895);
    data.samples.push({...data.samples.at(-1), pos: 0, at: data.samples.at(-1).at + 40});
    assert.ok(summarize(data, 'paxflix').valid);
    data.layout.at(-1).top += 50;
    assert.ok(summarize(data, 'paxflix').issues.includes('missed end shelf'));
});

test('a jump shorter than a viewport can still skip a title band', () => {
    const data = tablet();
    data.samples.splice(4, 6);
    data.samples[4].pos = 950;
    const result = summarize(data, 'paxflix');
    assert.equal(result.first.maxStep, 650);
    assert.deepEqual(result.issues, ['missed title band']);
});

test('a clean-looking pass can still be inconclusive', () => {
    const data = sweep([1200, 1302, 1200]);
    data.samples[1].pageY = 25;
    data.samples[0].width = 100;
    data.wheel.reverse = [];
    const result = summarize(data, 'gallery');
    assert.equal(result.valid, false);
    for (const reason of ['page moved', 'missing trusted wheel input', 'missed endpoint', 'sparse samples'])
        assert.ok(result.issues.includes(reason));
    assert.equal(summarize(sweep([0, 60, 120, 60, 0]), 'paxflix').valid, false);
    assert.equal(summarize(sweep([0, 60, 30, 120, 60, 0]), 'home').valid, false);
});

function probe(root, fixture, titles) {
    let frame, time = 0;
    const listeners = new Map();
    const context = {window: {addEventListener: (name, fn) => listeners.set(name, fn),
        removeEventListener: (name, fn) => listeners.get(name) === fn && listeners.delete(name)},
        document: {querySelector: () => ({dataset: {paxLoading: 'revealing'}})},
        innerHeight: 888, innerWidth: 1040, scrollY: 0, getComputedStyle: c => c, performance: {now: () => time},
        requestAnimationFrame(callback) { frame = callback; }, cancelAnimationFrame() {}};
    const start = vm.runInNewContext('(' + observe.toString() + ')', context);
    const {stop} = start({root, fixture, titles});
    return {stop, listeners, pageTo(y) {
        context.scrollY = y;
        listeners.get('scroll')?.();
    }, move(deltaX) {
        time += 16;
        listeners.get('wheel')({isTrusted: true, deltaX});
        root.scrollLeft += deltaX;
        frame();
    }};
}

test('detect page leaks between samples and late target motion, then detach the listeners', () => {
    const root = {isConnected: true, scrollHeight: 800, offsetWidth: 200, clientWidth: 200, clientHeight: 100,
        getBoundingClientRect: () => ({left: 0, top: 0, width: 200, height: 100, bottom: 100, right: 200}),
        scrollTop: 0, getElementsByClassName: () => [], querySelectorAll: () => []};
    const {pageTo, stop, listeners} = probe(root, 'paxflix', []);
    pageTo(20);
    pageTo(0);
    root.scrollTop = 8;
    assert.deepEqual(Array.from(stop().issues), ['page moved', 'unsampled motion at stop']);
    assert.equal(listeners.size, 0);
});

test('a full canvas and stable leaf count can hide missing and misplaced gallery titles', () => {
    const titles = galleryTitles();
    const period = 393 * titles.length;
    const box = {left: 0, top: 0, right: 1040, bottom: 543, width: 1040, height: 543};
    const tile = {...box, visibility: 'visible', opacity: '1', dataset: {layerId: '1'}, getBoundingClientRect: () => box};
    const root = {clientWidth: 1040, offsetWidth: 1040, clientHeight: 543, scrollWidth: 1040 + 3 * period,
        isConnected: true, scrollLeft: period, getBoundingClientRect: () => box,
        getElementsByClassName: () => leaves, querySelectorAll: () => [tile]};
    const leaves = titles.map((textContent, i) => ({isConnected: true, textContent,
        visibility: 'visible', opacity: '1', getBoundingClientRect() {
            const left = period + i * 393 + 20 - root.scrollLeft;
            return {left, top: 253, bottom: 288, width: 345, height: 35};
        }}));
    leaves[0].visibility = 'hidden';
    const {move, stop} = probe(root, 'gallery', titles);
    leaves[0].visibility = 'visible';
    leaves[2].textContent = 'Recycled';
    move(100);
    leaves[2].textContent = titles[2];
    const position = leaves[3].getBoundingClientRect;
    leaves[3].getBoundingClientRect = leaves[2].getBoundingClientRect;
    move(400);
    leaves[3].getBoundingClientRect = position;
    for (const dx of [400, -400, -400, -100]) move(dx);
    const result = summarize({...stop(), distance: 900}, 'gallery');
    assert.ok(result.valid);
    assert.equal(result.first.missingFraction, 0);
    assert.deepEqual(result.first.cards, {initialUnready: 1, observations: 6, unreadyObservations: 2,
        entries: 3, missingTitles: 1, misplacedTitles: 1});
    assert.deepEqual(result.return.cards, {initialUnready: 0, observations: 6, unreadyObservations: 0,
        entries: 3, missingTitles: 0, misplacedTitles: 0});
});

test('the scaled tablet excludes hidden and recycled fronts, clipped titles and unrelated text', () => {
    const box = {left: 5, top: 10, right: 105, bottom: 60, width: 100, height: 50};
    const tile = {width: 200, height: 100, visibility: 'visible', opacity: '1',
        getBoundingClientRect: () => box, dataset: {layerId: '72'}};
    const title = (textContent, left, top = 25, height = 20) => ({textContent, visibility: 'visible', opacity: '1',
        getBoundingClientRect: () => ({left, right: left + 25, width: 25, top, height})});
    const row = {getBoundingClientRect: () => box, offsetHeight: 100, scrollLeft: 0, scrollWidth: 980,
        querySelectorAll: selector => selector.includes('canvas') ? [tile] :
            [title('Movie', 7), title('Movie', 89), title('Movie', 118), title('Year', 44),
                {...title('Movie', 41), visibility: 'hidden'}, {...title('Movie', 41), opacity: '0'},
                title('Movie', 41, 25, 0), title('Movie', 41, 45)]};
    const root = {clientWidth: 200, offsetWidth: 200, clientHeight: 100, scrollHeight: 300,
        isConnected: true, scrollTop: 0, getBoundingClientRect: () => box,
        getElementsByClassName: () => [],
        querySelectorAll: selector => selector.includes('canvas') ?
            [tile, {...tile, width: 1}, {...tile, opacity: '0'}, {...tile, visibility: 'hidden'}] : [row]};
    const {samples, loadingAtStart} = probe(root, 'paxflix', ['Movie']).stop();
    assert.equal(loadingAtStart, 'revealing');
    assert.deepEqual(Array.from(samples[0].rects, rect => Array.from(rect)), [[0, 0, 200, 100]]);
    assert.equal(samples[0].rows[0].titles, 1);
    assert.deepEqual(Array.from(samples[0].rows[0].titleXs), [29]);
    assert.deepEqual(Array.from(samples[0].rows[0].rects[0]), [0, 0, 200, 100]);
});
