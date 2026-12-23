const assert = require('node:assert/strict');
const {test} = require('node:test');
const vm = require('node:vm');
const homeScroll = require('../tools/home-scroll.js');
const {scrollOptions, referenceCandidates} = require('../tools/home-scroll.cjs');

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

function smoothFixture(speed = 19) {
    const f = fixture();
    const {env} = f;
    const frame = env.requestAnimationFrame;
    const requests = [];
    let goal = 0;
    env.scrollTo = ({left, top, behavior}) => {
        assert.equal(left, 0);
        assert.equal(behavior, 'smooth');
        requests.push({from: env.scrollY, top});
        goal = top;
    };
    env.requestAnimationFrame = fn => frame(at => {
        env.scrollY += Math.max(-speed, Math.min(speed, goal - env.scrollY));
        fn(at);
    });
    return {...f, requests};
}

test('smooth travel retargets near each waypoint, follows a growing end and times each leg', async () => {
    const {probe, requests} = smoothFixture();
    const report = await probe({smoothSteps: 4, reverse: true});
    assert.equal(report.mode, 'smooth');
    assert.equal(report.duration, null);
    assert.equal(report.smoothSteps, 4);
    assert.deepEqual(requests.map(r => r.top), [100, 200, 300, 500, 375, 250, 125, 0]);
    assert.equal(requests[1].from, 95);
    assert.ok(report.complete && !report.sparse);
    assert.equal(report.summary.bottom.durationMs, 10);
    assert.equal(report.summary.top.durationMs, 400);
    for (const phase of ['first', 'return']) {
        const leg = report.samples.filter(s => s.phase === phase);
        assert.equal(report.summary[phase].durationMs, leg.at(-1).sampledMs - leg[0].sampledMs);
        assert.ok(report.summary[phase].durationMs > 0);
    }
});

test('smooth travel rejects ambiguous timing and invalid step counts before writing', async () => {
    const {probe, requests} = smoothFixture();
    for (const smoothSteps of [0, 8, 1.5, NaN, null, '3']) {
        await assert.rejects(probe({smoothSteps}), /smoothSteps/);
    }
    await assert.rejects(probe({smoothSteps: 3, duration: 1200}), /travel timing/);
    await assert.rejects(probe({smoothSteps: 3, manual: true}), /travel timing/);
    assert.equal(requests.length, 0);
    assert.deepEqual(scrollOptions(['--return', '--smooth-steps=3', '--trace', '--capture']),
        {reverse: true, trace: true, smoothSteps: 3});
    assert.deepEqual(scrollOptions(['1200']), {reverse: false, trace: false, duration: 1200});
    for (const args of [['--smooth-steps=0'], ['--smooth-steps=8'], ['--smooth-steps=2.5'],
        ['--smooth-steps=3', '--smooth-steps=4'], ['1200', '--smooth-steps=3']]) {
        assert.throws(() => scrollOptions(args), /smooth-steps/);
    }
});

test('smooth travel waits at exactly 12 percent and checks both endpoints after settling', async () => {
    const {probe, requests} = smoothFixture(22);
    const report = await probe({smoothSteps: 4, reverse: true, settle: 30});
    assert.ok(report.samples.some(s => s.y === 88));
    assert.equal(requests[1].from, 100);
    assert.equal(report.summary.bottom.durationMs, 30);
    assert.equal(report.summary.top.durationMs, 30);
    // The single waypoint is reached before the document grows during the pause.
    const early = smoothFixture(50);
    const partial = await early.probe({smoothSteps: 1, settle: 120});
    assert.equal(partial.complete, false);

    // Growing after the last request must not add an extra gesture or
    // report a stall when the browser reached exactly what we requested.
    const growing = smoothFixture(20);
    await assert.rejects(growing.probe({smoothSteps: 1}), /endpoint changed/);
    assert.equal(growing.requests.length, 1);
});

test('smooth passes flag sparse travel and reject stalls without leaking the capture', async () => {
    const stalled = smoothFixture(0);
    let stopped = false;
    stalled.host.paxCapture = {start() {}, stop() { stopped = true; }};
    await assert.rejects(stalled.probe({smoothSteps: 3, trace: true}), /timed out/);
    assert.ok(stopped);
    const skipped = smoothFixture(120);
    assert.ok((await skipped.probe({smoothSteps: 1})).sparse);
    const delayed = smoothFixture();
    const now = delayed.env.performance.now;
    delayed.env.performance.now = () => now() + (now() > 150 ? 100 : 0);
    assert.ok((await delayed.probe({smoothSteps: 4})).sparse);
    const frozen = smoothFixture();
    frozen.env.requestAnimationFrame = fn => fn(0);
    await assert.rejects(frozen.probe({smoothSteps: 3}), /timestamps/);
});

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
        assert.equal('publication' in result.summary.first, clean);
        assert.ok(result.samples.every(s => clean ? s.sincePublicationMs === null : !('sincePublicationMs' in s)));
        assert.equal('url' in result.trace.metadata, false);
    }
});

test('publication uses observation times and tracks the same snapshot through a reversal', async () => {
    const {host, probe} = fixture();
    // DOM reads span 23–123 ms on descent and 183–283 ms on return.
    // The animation timestamps are 3 ms earlier.
    const events = [
        {at: 22, event: 'publication', phase: 'published'},
        {at: 40, event: 'publication', phase: 'sealed'},
        {at: 58, event: 'tile-snapshot-ready', submission: 7},
        {at: 60, event: 'tile-snapshot-ready'},
        {at: 68, event: 'tile-published'},
        {at: 68, event: 'tile-cleared'},
        {at: 68, event: 'publication', phase: 'published'},
        {at: 90, event: 'tile-snapshot-ready', submission: 8},
        {at: 122, event: 'publication', phase: 'reopened'},
        // Between the final bottom observation and the first on return.
        {at: 178, event: 'publication', phase: 'published'},
        {at: 198, event: 'tile-published', submission: 7},
        {at: 198, event: 'tile-published', submission: 8},
        {at: 198, event: 'publication', phase: 'published'},
        {at: 283, event: 'publication', phase: 'published'},
    ];
    host.paxCapture = {start() {}, stop: () => ({startedAt: 10, endedAt: 500, metadata: {},
        events, observations: [{}], overwritten: {events: 0, observations: 0}})};
    const {summary, samples} = await probe({duration: 100, settle: 40, reverse: true, trace: true});
    assert.equal(samples[0].sincePublicationMs, 1);
    assert.equal(samples.find(s => s.phase === 'return').sincePublicationMs, 5);
    assert.equal(samples.findLast(s => s.phase === 'return').sincePublicationMs, 0);
    assert.deepEqual({...summary.first.publication}, {durationMs: 100, batches: 1, tiles: 1,
        reopened: 1, longestPauseMs: 55, maxReadyWaitMs: null});
    assert.equal(summary.bottom.publication.longestPauseMs, 40);
    assert.equal(summary.bottom.publication.batches, 0);
    assert.deepEqual({...summary.return.publication}, {durationMs: 100, batches: 2, tiles: 2,
        reopened: 0, longestPauseMs: 85, maxReadyWaitMs: 140});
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
    const {summary, complete, sparse, mode, settle, duration} = await probe({duration: 600, reverse: true});
    assert.equal(mode, 'timed');
    assert.equal(duration, 600);
    assert.equal(settle, 650);
    assert.ok(complete && !sparse);
    assert.equal(summary.bottom.lastY, 500);
    assert.equal(summary.top.lastY, 0);
    assert.equal(summary.first.uncovered + summary.return.uncovered, 0);
    assert.equal('publication' in summary.first, false);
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

function manualTrip(positions, options = {}) {
    const {probe, env, host, tiles} = fixture();
    env.scrollTo = () => assert.fail('manual input must never write a scroll offset');
    const frame = env.requestAnimationFrame;
    // The first callback sets the time origin. Sampling starts on the second.
    let index = -2;
    env.requestAnimationFrame = fn => frame(at => {
        index++;
        env.scrollY = positions[index] ?? env.scrollY;
        if (index === positions.length && options.moveDuringSettle) env.scrollY = 20;
        if (index > positions.length && options.moveDuringSettle) env.scrollY = 0;
        if (index === options.hideAt) tiles[3].visibility = 'hidden';
        else tiles[3].visibility = 'visible';
        fn(at);
    });
    if (options.delayAt !== undefined) {
        const clock = env.performance.now;
        env.performance.now = () => clock() + (index >= options.delayAt ? 100 : 0);
    }
    host.paxCapture = {start() {}, stop: () => ({startedAt: 10, endedAt: 500, metadata: {},
        events: [{at: 105, event: 'publication', phase: 'published'}], observations: [{}],
        overwritten: {events: 0, observations: 0}})};
    return probe({manual: true, reverse: true, duration: (positions.length - 1) * 10,
        settle: 10, trace: !!options.trace});
}

test('manual round trip scores the first return step and its publications without writing offsets', async () => {
    const path = [0, 50, 100, 150, 200, 250, 300, 350, 400, 350, 300, 250, 200, 150, 100, 50, 0];
    const result = await manualTrip(path, {hideAt: 9, trace: true});
    const {samples, summary} = result;
    assert.ok(result.reverse && result.complete && !result.sparse && result.traceComplete);
    assert.equal(result.mode, 'manual');
    assert.deepEqual(Array.from(samples, s => s.y), [...path, 0, 0]);
    assert.equal(summary.first.lastY, 400);
    assert.equal(summary.first.missingFraction, 0);
    assert.equal(summary.first.publication.batches, 0);
    // One half-missing view at y=350, with 50px on either side of it.
    assert.equal(summary.return.missingFraction, 25 / 400);
    assert.equal(summary.return.publication.batches, 1);
    assert.equal(summary.return.publication.durationMs, 80);
    assert.equal(summary.top.lastY, 0);
});

test('manual round trip requires both endpoints and one turn, and flags sparse observations', async () => {
    const down = [0, 80, 160, 240, 320, 400];
    const back = [320, 240, 160, 80, 0];
    for (const path of [[0, 0], down, [...down.slice(1), ...back], [...down.slice(0, -1), ...back],
        [...down, ...back.slice(0, -1)], [...down, 320, 400, ...back]]) {
        assert.equal((await manualTrip(path)).complete, false, path.join(','));
    }
    assert.ok((await manualTrip([...down, 400, ...back])).complete);
    assert.equal((await manualTrip([...down, ...back], {moveDuringSettle: true})).complete, false);
    await assert.rejects(manualTrip([...down, NaN, ...back]), /range/);
    assert.ok((await manualTrip([...down, 0])).sparse);
    assert.ok((await manualTrip([...down, ...back], {delayAt: 6})).sparse);
});

test('a narrow visible tile rules out full-width gaps but not center gaps', async () => {
    const {probe, tiles} = fixture();
    const rect = tiles[2].getBoundingClientRect;
    tiles[2].getBoundingClientRect = () => ({...rect(), right: 40});
    const {summary} = await probe();
    assert.ok(summary.first.maxGapPx > 90);
    assert.equal(summary.first.maxFullWidthPx, 0);
    assert.equal(summary.first.fullWidthMissingFraction, 0);
    assert.ok(summary.first.missingFraction > 0);
});

test('a missing side column counts once across overlapping and clipped fronts', async () => {
    const {probe, tiles} = fixture();
    const rects = [
        [-10, -20, 75, 120],
        [65, 0, 115, 30],
        [65, 20, 115, 40],
        [65, 80, 115, 120],
    ];
    tiles.splice(rects.length);
    for (const [i, [left, top, right, bottom]] of rects.entries()) {
        tiles[i].getBoundingClientRect = () => ({left, top, right, bottom});
    }
    const {summary, samples} = await probe({reverse: true});
    // Only the rightmost 25 px between y=40 and y=80 are missing.
    assert.ok(samples.every(s => s.missingFraction === 0.1));
    for (const phase of ['first', 'return']) {
        assert.equal(summary[phase].uncovered, 0);
        assert.equal(summary[phase].fullWidthMissingFraction, 0);
        assert.ok(Math.abs(summary[phase].missingFraction - 0.1) < 1e-9);
    }
    assert.equal(summary.bottom.missingFraction, null);
});

test('reference seeks include side gaps without chasing subpixel page edges', () => {
    const side = {gaps: [], height: 796, missingFraction: 0.25};
    const rounding = {...side, missingFraction: 0.375 / 796};
    const center = {...side, gaps: [[25, 28]], missingFraction: 0.001};
    assert.deepEqual(referenceCandidates([side, rounding, center]), [center, side]);
});

test('partial gaps are weighted by travel, ignoring extra callbacks at rest', async () => {
    const {probe, env, tiles} = fixture();
    tiles.splice(1);
    tiles[0].getBoundingClientRect = () => ({
        left: 0, top: 0, right: env.scrollY === 25 ? 60 : 100, bottom: 100,
    });
    const positions = [0, 25, 25, 25, 50, 100];
    env.scrollTo = () => { env.scrollY = positions.shift() ?? 100; };
    const {summary} = await probe({duration: 80, settle: 10});
    // A 40% gap at y=25 contributes half of each adjacent 25px step.
    assert.equal(summary.first.missingFraction, 0.1);
});

test('empty viewports are measured over travel separately from settling and callbacks', async () => {
    const {probe, tiles} = fixture();
    for (const tile of tiles) tile.visibility = 'hidden';
    const {summary, samples} = await probe({reverse: true});
    for (const phase of ['first', 'return']) {
        assert.equal(summary[phase].emptyViewportSamples, summary[phase].callbacks);
        assert.equal(summary[phase].fullWidthMissingFraction, 1);
        assert.equal(summary[phase].missingFraction, 1);
    }
    assert.equal(summary.top.fullWidthMissingFraction, null);
    assert.ok(samples.every(s => s.sampledMs === s.ms + 3));
});
