const assert = require('node:assert/strict');
const {test} = require('node:test');
const vm = require('node:vm');
const homeScroll = require('../tools/home-scroll.js');

// A 100px viewport over six 100px tiles. Exercise the same self-contained
// function passed to Playwright or Safari, including a changing document end.
function fixture() {
    const root = {scrollHeight: 500};
    const host = {
        offsetHeight: 500, isConnected: true, dataset: {approvedScrollY: '0'},
        querySelector: () => ({dataset: {layerId: '1'}}),
        querySelectorAll: () => tiles,
    };
    const env = {
        document: {scrollingElement: root, querySelectorAll: () => [host]},
        performance: {timeOrigin: 1000, now: () => time + 3},
        innerWidth: 100, innerHeight: 100, scrollY: 0,
        getComputedStyle: c => c,
        scrollTo: (_, y) => { env.scrollY = y; },
        requestAnimationFrame: fn => {
            if (time >= 150) root.scrollHeight = host.offsetHeight = 600;
            fn(time += 10);
        },
    };
    let time = 0;
    const tiles = Array.from({length: 6}, (_, i) => ({
        visibility: 'visible', opacity: '1', width: 300, height: 300,
        getBoundingClientRect() {
            const top = 100 * i - env.scrollY;
            return {left: 0, right: 100, top, bottom: top + 100};
        },
    }));
    return {tiles, env, host, probe: vm.runInNewContext('(' + homeScroll.toString() + ')', env)};
}

test('trace coverage requires the entire gesture and a complete ring', async () => {
    for (const [endedAt, events, clean] of [[5000, 0, true], [1800, 0, false], [5000, 1, false]]) {
        const {host, probe} = fixture();
        host.parentElement = {paxCapture: {
            start: options => assert.ok(options.extended && options.publication),
            stop: () => ({startedAt: 10, endedAt, metadata: {url: 'local'}, events: [{}], observations: [{}],
                overwritten: {events, observations: 0}}),
        }};
        const result = await probe({trace: true, reverse: true});
        assert.equal(result.traceComplete, clean);
        assert.equal('url' in result.trace.metadata, false);
    }
});

test('an interrupted pass closes its surface capture', async () => {
    const {host, probe} = fixture();
    await assert.rejects(probe({trace: true}), /pax_surface_trace/);
    let stopped = false;
    host.paxCapture = {start() {}, stop() { stopped = true; }};
    await assert.rejects(probe({trace: true, shouldStop: () => true}), /interrupted/);
    assert.equal(stopped, true);
});

test('a covered pass reaches the new end and records return separately', async () => {
    const {probe} = fixture();
    const {summary, complete, sparse} = await probe({duration: 600, reverse: true});
    assert.ok(complete && !sparse);
    assert.equal(summary.bottom.lastY, 500);
    assert.equal(summary.top.lastY, 0);
    assert.equal(summary.first.uncovered + summary.return.uncovered, 0);
});

test('a recycled tile is uncovered only while crossing its document interval', async () => {
    const {probe, tiles} = fixture();
    tiles[2].width = 1;
    const {summary, samples} = await probe();
    assert.ok(summary.first.uncovered > 0);
    assert.equal(summary.bottom.uncovered, 0);
    for (const {y, gaps} of samples) {
        const expected = Math.max(0, Math.min(y + 100, 300) - Math.max(y, 200));
        const actual = gaps.reduce((sum, [a, b]) => sum + b - a, 0);
        assert.ok(Math.abs(expected - actual) <= 1);
    }
});

test('stationary manual input and interrupted passes cannot look clean', async () => {
    const {probe} = fixture();
    assert.equal((await probe({manual: true})).complete, false);
    await assert.rejects(probe({shouldStop: () => true}), /interrupted/);
});

test('a narrow visible tile rules out full-width gaps but not center gaps', async () => {
    const {probe, tiles} = fixture();
    const rect = tiles[2].getBoundingClientRect;
    tiles[2].getBoundingClientRect = () => ({...rect(), right: 40});
    const {summary} = await probe();
    assert.ok(summary.first.maxGapPx > 90);
    assert.equal(summary.first.maxFullWidthPx, 0);
    assert.equal(summary.first.fullWidthMissingFraction, 0);
});

test('empty viewports are measured over travel separately from settling and callbacks', async () => {
    const {probe, tiles} = fixture();
    for (const tile of tiles) tile.visibility = 'hidden';
    const {summary, samples} = await probe({reverse: true});
    for (const phase of ['first', 'return']) {
        assert.equal(summary[phase].emptyViewportSamples, summary[phase].callbacks);
        assert.equal(summary[phase].fullWidthMissingFraction, 1);
    }
    assert.equal(summary.top.fullWidthMissingFraction, null);
    assert.ok(samples.every(s => s.sampledMs === s.ms + 3));
});
