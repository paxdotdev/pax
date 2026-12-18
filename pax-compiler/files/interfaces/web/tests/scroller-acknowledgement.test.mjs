import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';
import {transformSync} from 'esbuild';

function load(path, require = () => ({}), browser = {}) {
    const module = {exports: {}};
    vm.runInNewContext(transformSync(readFileSync(new URL(path, import.meta.url), 'utf8'),
        {loader: 'ts', format: 'cjs'}).code, {module, exports: module.exports, require, ...browser});
    return module.exports;
}
const helpers = load('../src/utils/helpers.ts');

// Only browser layout/snap resolution is simulated. Updates, snap configuration,
// active-frame sampling, deduplication, and interrupt emission use production code.
function harness({ios = false, delegated = false, x = 0, y = 125, max = 500, browser, pixelRatio} = {}) {
    const {NativeElementPool} = load('../src/classes/native-element-pool.ts', path =>
        path === '../utils/helpers' ? helpers : {isIOSWebKitBrowser: () => ios}, browser);
    const element = () => ({style: {}, dataset: {}});
    const leaf = element(), pane = element(), snap = element(), canvas = element(), content = element();
    const native = {x, y}, reads = {x: 0, y: 0}, writes = [];
    const messages = [];
    const state = {
        active: false, stableFrames: 2, delegatesToPageScroll: delegated,
        snapHostDelegatesToPageScroll: delegated,
        lastMeasuredScrollX: x, lastMeasuredScrollY: y,
        lastMeasuredPresentationScrollX: x, lastMeasuredPresentationScrollY: y,
        lastSentScrollX: x, lastSentScrollY: y,
        lastSentPresentationScrollX: x, lastSentPresentationScrollY: y,
    };
    const resolve = (value, points) => {
        if (pixelRatio) value = Math.round(value * pixelRatio) / pixelRatio;
        value = Math.max(0, Math.min(max, value));
        return points?.length ? points.reduce((best, point) =>
            Math.abs(point - value) < Math.abs(best - value) ? point : best) : value;
    };
    for (const [property, axis, points] of [['scrollLeft', 'x', 'snapPointsX'], ['scrollTop', 'y', 'snapPointsY']]) {
        Object.defineProperty(leaf, property, {
            get() { reads[axis]++; return native[axis]; },
            set(value) {
                writes.push([axis, value]);
                if (leaf.style[axis === 'x' ? 'overflowX' : 'overflowY'] !== 'visible')
                    native[axis] = resolve(value, state[points]);
            },
        });
    }
    leaf.getAttribute = () => '1';
    const pool = Object.create(NativeElementPool.prototype);
    Object.assign(pool, {
        nodesLookup: new Map([[1, leaf]]), scrollerHosts: new Map(),
        scrollerMeasurementStates: new Map([[1, state]]),
        getScrollerInnerPane: () => pane, getScrollerSnapHost: () => snap,
        getScrollerCanvasHost: () => canvas, getScrollerContentHost: () => content,
        updatePresentationRecord() {}, applyLeafPlacement() {},
        shouldDelegateToPageScroll: () => delegated, setPageScrollDelegation() {},
        syncDelegatedPageScrollViewport() {}, ensurePageSnapHost: () => null,
        readPageScrollPosition: () => ({scrollX: leaf.scrollLeft, scrollY: leaf.scrollTop}),
        setPageScrollPosition(sx, sy) {
            if (sx !== undefined) leaf.scrollLeft = sx;
            if (sy !== undefined) leaf.scrollTop = sy;
        },
        renderSnapMarkers() {
            const sx = resolve(native.x, state.snapPointsX), sy = resolve(native.y, state.snapPointsY);
            if (sx !== native.x || sy !== native.y) {
                native.x = sx; native.y = sy;
                pool.activateScrollerMeasurement(1); // browser scroll event after re-snapping
            }
        },
        chassis: {interrupt(message) { messages.push(JSON.parse(JSON.stringify(message.ScrollerPosition))); }},
    });
    const update = patch => pool.scrollerUpdate({id: 1, ...patch});
    const sample = () => pool.sampleFrameInputs();
    const settle = () => { sample(); sample(); sample(); };
    const userMove = (sx, sy) => {
        native.x = sx; native.y = sy;
        pool.activateScrollerMeasurement(1);
    };
    return {pool, leaf, native, reads, writes, messages, state, update, sample, settle, userMove};
}

test('automatic rail motion follows refreshes between Pax samples without losing fractional steps', () => {
    const h = harness({pixelRatio: 2, browser: {document: {hidden: false}}});
    h.update({autoScrollVelocityX: 34.5});
    const poses = new Set();
    for (let frame = 0; frame <= 60; frame++) {
        h.pool.advanceAutoScroll(frame * 1000 / 60);
        poses.add(h.native.x);
        if (frame % 3 === 0) h.sample();
    }
    assert.equal(poses.size, 61);
    assert.equal(h.messages.at(-1).scroll_x, 34.5);
});

test('native motion wins, and resume, suspension and loop rebasing never catch up', () => {
    const h = harness({x: 120, browser: {document: {hidden: false}}});
    const step = t => h.pool.advanceAutoScroll(t);
    h.update({autoScrollVelocityX: 40});
    step(0);
    step(25);
    assert.equal(h.native.x, 121);
    h.userMove(160, 125);
    step(50);
    h.userMove(175, 125);
    for (let t = 75; t < 675; t += 25) step(t);
    assert.equal(h.native.x, 175);
    step(675);
    assert.equal(h.native.x, 176);
    h.update({contentOriginX: 100, scrollX: 76});
    step(700);
    step(725);
    assert.equal(h.native.x, 77);
    step(8000);
    assert.equal(h.native.x, 77);
    h.update({autoScrollVelocityX: 0});
    step(8025);
    assert.equal(h.native.x, 77);
});

test('contact and momentum outlive velocity changes, including an initially paused request', () => {
    let now = 0;
    const h = harness({x: 40, browser: {document: {}, performance: {now: () => now}}});
    const step = t => { h.pool.advanceAutoScroll(now = t); h.sample(); };
    h.update({autoScrollVelocityX: 0});
    const touch = type => h.state.autoScrollX.input({type, changedTouches: [{}]});
    touch('touchstart');
    step(0);
    assert.equal(h.messages[0].user_scrolling_x, true);
    assert.equal(h.messages[0].scroll_revision_x, undefined);
    h.update({autoScrollVelocityX: 40});
    step(900);
    step(925);
    assert.equal(h.messages.length, 1);
    touch('touchend');
    h.update({autoScrollVelocityX: 0});
    step(1300);
    h.userMove(85, 125);
    h.sample();
    assert.equal(h.messages.at(-1).user_scrolling_x, true);
    h.update({autoScrollVelocityX: -40});
    step(1850);
    step(1875);
    assert.deepEqual(h.writes, []);
    step(1900);
    assert.equal(h.native.x, 84);
    assert.equal(h.messages.at(-1).user_scrolling_x, false);
});

test('settlement is reported once without a position command when velocity stays zero', () => {
    const h = harness({browser: {document: {}, performance: {now: () => 0}}});
    h.update({autoScrollVelocityX: 0});
    h.state.autoScrollX.input({type: 'wheel', deltaX: 15});
    h.sample();
    h.pool.advanceAutoScroll(600);
    h.settle();
    assert.deepEqual(h.messages.map(m => m.user_scrolling_x), [true, false]);
    assert(h.messages.every(m => m.scroll_revision_x == null && m.scroll_revision_y == null));
    assert.deepEqual(h.writes, []);
});

test('absent requests do no frame work; snapped and delegated scrollers retain native control', () => {
    for (const mode of ['absent', 'snap', 'page']) {
        const h = harness({delegated: mode === 'page', browser: {document: {}}});
        if (mode !== 'absent') h.update({autoScrollVelocityX: 30});
        if (mode === 'snap') h.update({snapPointsX: [0, 100]});
        const reads = h.reads.x;
        for (let t = 0; t <= 100; t += 20) h.pool.advanceAutoScroll(t);
        assert.equal(h.reads.x, reads);
        assert.deepEqual(h.writes, []);
    }
});

test('cancelling a touch releases ownership and vertical wheel input does not reclaim it', () => {
    let now = 0;
    const h = harness({browser: {document: {}, performance: {now: () => now}}});
    h.update({autoScrollVelocityX: 40});
    const motion = h.state.autoScrollX;
    motion.input({type: 'touchstart', changedTouches: [{}, {}]});
    motion.input({type: 'touchend', changedTouches: [{}]});
    h.pool.advanceAutoScroll(now = 800);
    assert.equal(motion.userScrolling, true);
    motion.input({type: 'touchcancel', changedTouches: [{}]});
    h.pool.advanceAutoScroll(now = 1400);
    motion.input({type: 'wheel', deltaY: 10});
    h.pool.advanceAutoScroll(1425);
    assert.equal(h.native.x, 1);
    assert.equal(motion.userScrolling, false);
});

test('a late pair of origin rebases preserves the most recent content-space position', () => {
    const h = harness({x: 120, y: 0});
    h.pool.batchScrollCommands = new Map();
    h.userMove(200, 0);
    h.pool.withScrollCommandBatch(() => {
        h.update({contentOriginX: 60, scrollX: 60, presentationScrollX: 120, scrollRevisionX: 0});
        h.update({contentOriginX: 90, scrollX: 30, presentationScrollX: 120, scrollRevisionX: 0});
    });
    h.sample();
    assert.deepEqual(h.writes, [['x', 110]]);
    assert.equal(h.messages.at(-1).scroll_x, 110);
    assert.equal(h.messages.at(-1).presentation_scroll_x, 200);
    assert.equal(h.messages.at(-1).scroll_revision_x, 1);
});

test('a transient layout clamp inside one batch does not supersede its authored position', () => {
    const h = harness({x: 400});
    h.pool.batchScrollCommands = new Map();
    h.pool.withScrollCommandBatch(() => {
        h.update({sizeInnerPaneX: 100});
        h.native.x = 0; // the browser resolves the temporarily smaller range
        h.update({sizeInnerPaneX: 1000, scrollX: 420, scrollRevisionX: 0});
    });
    h.sample();
    assert.deepEqual(h.writes, [['x', 420]]);
    assert.equal(h.messages.at(-1).scroll_revision_x, 0);
});

test('acquiring document scrolling preserves the source of each position', () => {
    const cases = [
        {lastY: 120, liveY: 200, stale: true, expectedY: 200, revision: 1},
        {lastY: 120, liveY: 0, stale: true, expectedY: 0, revision: 1},
        {lastY: 120, liveY: 200, stale: false, expectedY: 200, revision: 1},
        {lastY: 0, liveY: 0, stale: false, expectedY: 72, revision: 0},
    ];
    for (const {lastY, liveY, stale, expectedY, revision} of cases) {
        const browser = {window: {innerWidth: 360, innerHeight: 240}, document: {documentElement: {}}};
        const h = harness({ios: true, y: lastY, browser});
        const page = {scrollX: 0, scrollY: 72};
        Object.assign(h.state, {isRootScroller: true, clipContent: true, contentLayerId: 1,
            viewportWidth: 360, viewportHeight: 240, contentWidth: 700, contentHeight: 1000,
            transform: [1, 0, 0, 1, 0, 0]});
        h.leaf.style.setProperty = () => {};
        Object.assign(h.pool, {
            allowPageScroll: true, readPageScrollPosition: () => page,
            setPageScrollPosition(x, y) { if (x != null) page.scrollX = x; if (y != null) page.scrollY = y; },
            installPageScrollActivityListeners() {}, setDocumentPageScrollMode() {},
            setLeafPageScrollMode() {}, syncScrollerSnap() {},
        });
        delete h.pool.shouldDelegateToPageScroll;
        delete h.pool.setPageScrollDelegation;
        h.userMove(0, liveY);
        h.update(stale
            ? {sizeInnerPaneX: 360, scrollY: 160, presentationScrollY: 160, scrollRevisionY: 0}
            : {sizeInnerPaneX: 360});
        assert.equal(h.state.delegatesToPageScroll, true);
        assert.equal(page.scrollY, expectedY);
        assert.equal(h.messages.at(-1).scroll_y, expectedY);
        assert.equal(h.messages.at(-1).scroll_revision_y, revision);
    }
});

test('releasing document scroll transfers its live pose to the final leaf scroll box', () => {
    for (const [pageY, commandY, expectedY] of [[315, undefined, 315], [0, undefined, 0],
        [600, undefined, 500], [315, 240, 240]]) {
        for (const batched of [false, true]) {
            const page = {scrollX: 0, scrollY: pageY};
            const browser = {window: {innerWidth: 360, innerHeight: 240,
                scrollTo(x, y) {page.scrollX = x; page.scrollY = y;}}, document: {documentElement: {}}};
            const h = harness({ios: true, delegated: true, y: 200, browser});
            Object.assign(h.state, {isRootScroller: true, clipContent: true, contentLayerId: 1,
                viewportWidth: 360, viewportHeight: 240, contentWidth: 360, contentHeight: 1000,
                transform: [1, 0, 0, 1, 0, 0]});
            Object.assign(h.leaf.style, {width: '360px', height: '240px', overflowY: 'visible', setProperty() {}});
            Object.assign(h.pool.getScrollerInnerPane(h.leaf).style, {width: '360px', height: '1000px'});
            Object.assign(h.pool, {allowPageScroll: true, activePageScrollScrollerId: 1,
                batchScrollCommands: new Map(), readPageScrollPosition: () => ({...page}),
                uninstallPageScrollActivityListeners() {}, setDocumentPageScrollMode() {},
                setLeafPageScrollMode() {}, syncScrollerSnap() {}, chassis: {interrupt() {}}});
            delete h.pool.setPageScrollDelegation;
            delete h.pool.shouldDelegateToPageScroll;
            if (batched) {
                h.pool.withScrollCommandBatch(() => {
                    if (commandY != null) h.update({scrollY: commandY});
                    h.update({sizeInnerPaneX: 700});
                });
            } else {
                h.update({sizeInnerPaneX: 700, scrollY: commandY});
            }
            assert.equal(h.state.delegatesToPageScroll, false);
            assert.equal(page.scrollY, 0);
            assert.equal(h.native.y, expectedY);
        }
    }
});

test('repeated off-anchor requests acknowledge actual position even without native motion', () => {
    const h = harness();
    h.update({snapPointsY: []});
    h.update({scrollY: 173});
    h.settle();
    assert.equal(h.messages.at(-1).scroll_y, 173);
    h.update({snapPointsY: [0, 125, 250, 375, 500]});
    h.settle();
    assert.equal(h.messages.at(-1).scroll_y, 125);
    for (let request = 0; request < 3; request++) {
        const before = h.messages.length;
        h.update({scrollY: 173});
        h.settle();
        assert.equal(h.native.y, 125);
        assert.equal(h.messages.length, before + 1, 'each request needs one actual-position acknowledgement');
        assert.equal(h.messages.at(-1).scroll_y, 125);
        assert.equal(h.state.active, false);
    }
});

test('range clamping and the existing subpixel write threshold still acknowledge actual position', () => {
    for (const requested of [800, 500.2]) {
        const h = harness({y: 500});
        h.update({scrollY: requested});
        h.settle();
        assert.equal(h.messages.length, 1);
        assert.equal(h.messages[0].scroll_y, 500);
        assert.equal(h.writes.length, requested === 800 ? 1 : 0);
    }
});

test('matching echoes, presentation-only and placement patches do not add acknowledgements', () => {
    const h = harness();
    h.update({scrollY: 125});
    h.update({presentationScrollY: 173});
    h.update({sizeX: 200, sizeY: 100, sizeInnerPaneY: 900});
    h.settle();
    assert.equal(h.messages.length, 0);
    assert.equal(h.writes.length, 0);
    const reads = {...h.reads};
    for (let i = 0; i < 120; i++) h.sample();
    assert.deepEqual(h.reads, reads, 'settled desktop scrollers must not be polled');
});

test('one pending acknowledgement uses one native snapshot and retires before interrupt dispatch', () => {
    const h = harness({x: 500, y: 500});
    h.update({scrollX: 700, scrollY: 800});
    h.reads.x = h.reads.y = 0;
    h.pool.chassis.interrupt = message => {
        h.messages.push(JSON.parse(JSON.stringify(message.ScrollerPosition)));
        h.sample(); // a synchronous observer must not receive the same acknowledgement again
    };
    h.sample();
    assert.equal(h.messages.length, 1);
    assert.deepEqual(h.messages[0], {id: 1, scroll_x: 500, scroll_y: 500,
        presentation_scroll_x: 500, presentation_scroll_y: 500, scroll_revision_x: 0, scroll_revision_y: 0});
    assert.deepEqual(h.reads, {x: 2, y: 2}, 'one read per axis in each of the two samples');
});

test('a reversal acknowledges only its axis, and a clamped command still acknowledges its own axis', () => {
    const h = harness({x: 0, y: 125});
    h.userMove(480, 125);
    h.pool.observeHostScroll(1);
    h.userMove(0, 125);
    h.pool.observeHostScroll(1);
    h.sample();
    assert.equal(h.messages.length, 1);
    assert.equal(h.messages[0].scroll_revision_x, 2);
    assert.equal(h.messages[0].scroll_revision_y, undefined);
    h.update({snapPointsY: [0, 125, 250], scrollY: 155, scrollRevisionY: 0});
    h.sample();
    assert.equal(h.messages.length, 2);
    assert.equal(h.messages[1].scroll_y, 125);
    assert.equal(h.messages[1].scroll_revision_y, 0);
    assert.equal(h.messages[1].scroll_revision_x, undefined);
});

test('active iOS and delegated scrolling apply authored commands and preserve observation-only momentum', () => {
    for (const options of [{ios: true}, {delegated: true}]) {
        const h = harness(options);
        h.userMove(0, 125);
        // The runtime now distinguishes authored commands from native observations.
        // A command is honored even during momentum; presentation echoes never write.
        h.update({scrollY: 173});
        h.sample();
        assert.equal(h.messages.length, 1);
        assert.equal(h.messages[0].scroll_y, 173);
        assert.deepEqual(h.writes, [['y', 173]]);
        h.userMove(0, 141);
        h.sample();
        h.update({presentationScrollY: 141});
        h.userMove(0, 156);
        h.sample();
        assert.deepEqual(h.messages.map(message => message.scroll_y), [173, 141, 156]);
        assert.deepEqual(h.writes, [['y', 173]]);
    }
});

test('continuous programmatic movement reports actual positions without extra writes or duplicate echoes', () => {
    const h = harness();
    for (const requested of [140, 155, 170, 185]) {
        h.update({scrollY: requested});
        h.sample();
        h.update({scrollY: requested});
        h.sample();
    }
    assert.deepEqual(h.messages.map(message => message.scroll_y), [140, 155, 170, 185]);
    assert.deepEqual(h.writes, [['y', 140], ['y', 155], ['y', 170], ['y', 185]]);
});

test('a logical request on either axis coalesces into one acknowledgement without waking other scrollers', () => {
    const h = harness({x: 500, y: 500});
    const otherState = {...h.state};
    h.pool.scrollerMeasurementStates.set(2, otherState);
    h.pool.nodesLookup.set(2, {get scrollLeft() { throw new Error('idle sibling read'); },
        get scrollTop() { throw new Error('idle sibling read'); }});
    h.update({scrollX: 700});
    h.update({scrollY: 800});
    h.settle();
    assert.equal(h.messages.length, 1);
    assert.equal(h.messages[0].id, 1);
    assert.equal(otherState.active, false);
});

test('new native movement supersedes only commands produced from older input on that axis', () => {
    for (const options of [{}, {delegated: true}, {ios: true}]) {
        const h = harness(options);
        h.userMove(480, 125);
        // The sealed update publishes before the browser delivers its scroll event.
        h.update({scrollX: 1.5, presentationScrollX: 1.5, scrollRevisionX: 0,
            scrollY: 80, presentationScrollY: 80, scrollRevisionY: 0});
        assert.deepEqual(h.writes, [['y', 80]]);
        h.sample();
        assert.deepEqual([h.messages.at(-1).scroll_revision_x, h.messages.at(-1).scroll_revision_y], [1, 0]);
        h.update({scrollX: 240, scrollRevisionX: 1});
        h.update({scrollX: 242, scrollRevisionX: 1});
        assert.equal(h.native.x, 242);
        h.userMove(0, 80);
        h.pool.observeHostScroll(1);
        h.userMove(242, 80);
        h.pool.observeHostScroll(1);
        h.update({scrollX: 243, scrollRevisionX: 1});
        assert.equal(h.native.x, 242);
        h.sample();
        assert.equal(h.messages.at(-1).scroll_revision_x, 3);
        h.update({scrollX: 245, scrollRevisionX: 3});
        assert.equal(h.native.x, 245);
    }
});
