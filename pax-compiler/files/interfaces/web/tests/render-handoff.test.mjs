import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';
import {transformSync} from 'esbuild';

// Exercise the actual service callback that decides whether the next rAF can tick.
const source = readFileSync(new URL('../src/index.ts', import.meta.url), 'utf8');
const service = source.slice(source.indexOf('const pump = new CooperativeRenderScheduler('),
    source.indexOf('cooperativeRender = pump;'));
const frame = source.slice(source.indexOf('function runFrame('), source.indexOf('function finishEngineTurn('));
const schedulerModule = {exports: {}};
vm.runInNewContext(transformSync(readFileSync(new URL('../src/utils/cooperative-render.ts', import.meta.url), 'utf8'),
    {loader:'ts', format:'cjs'}).code, {module:schedulerModule, exports:schedulerModule.exports});
function harness(synchronized = false) {
    const state = {publications: 0, remaining: 4, batches: 0, pendingProperties: false, settled: true, calls: [],
        tasks: [], finishes: 0, observe: () => {}, report: {pending: true, visible_pending: true}};
    // Use the real coalescing/wakeup behavior, with explicit host-task delivery.
    class Scheduler extends schedulerModule.exports.CooperativeRenderScheduler {
        constructor(service, allowed) { super(service, allowed, job => state.tasks.push(job)); }
    }
    const module = {exports: {}};
    vm.runInNewContext(transformSync(`
        const admission = state.admission = {mounting: false, afterSubmission() {}};
        let ordinaryRenderPending = false, retainOnInterruption = false, frameInProgress = false, paintPending = false;
        const presentation = synchronized ? {
            settled() {return true;},
            get batchIncoming() {return state.incoming;},
            renderBatch(render, incoming) {state.batches++; state.batchIncoming = incoming; return render();},
        } : undefined;
        const surfaceTraceEnabled = false;
        const chassis = {
            can_prepare_incoming_surface: () => false,
            has_pending_properties: () => state.pendingProperties,
            render_work_is_settled: () => state.settled,
            service_render_work: () => {state.calls.push('render'); return state.report;},
        };
        const mount = {}, currentChassis = chassis, currentMount = mount;
        const liveSession = {publishRouteStage() {state.publications++;}};
        const frameScheduler = {suspended: false};
        const nativePool = {
            sampleFrameInputs() {throw Error('continuation published application input');},
            observeFrameInputs() {state.calls.push('observe'); state.observe();},
            syncRenderSurfaceLayouts() {state.calls.push('layout');},
            startupSurfacesReady(reason) { state.waitReason = reason; },
        };
        const sharedWorkBudget = {
            get remaining() {return state.remaining;},
            run(budget, callback) {state.limit = budget; return callback(budget);},
        };
        function finishEngineTurn() {frameInProgress = false; state.finishes++;}
        ${service}
        export function run(fromFrame) {
            return {report: pump.service(fromFrame), holdsTick: ordinaryRenderPending, frameInProgress};
        }
        export function beginFrame() {pump.beginFrame();}
        export function wake() {return pump.request();}
    `, {loader:'ts', format:'cjs'}).code, {state, synchronized, module, exports:module.exports, CooperativeRenderScheduler:Scheduler});
    return {state, ...module.exports};
}

test('finishing visible drawing releases ticks while offscreen work remains queued', () => {
    const h = harness();
    assert.equal(h.run(true).holdsTick, true);
    h.state.report = {pending:true, visible_pending:false};
    assert.equal(h.state.publications, 0, 'a pending visible draw must keep the HTML preview');
    const result = h.run(false);
    assert.equal(result.holdsTick, false);
    assert.equal(h.state.publications, 1, 'the first visible frame can replace the preview');
    assert.equal(result.report.pending, true, 'the render pump still owns optional work');
    h.state.remaining = 0;
    assert.equal(h.run(false).holdsTick, false, 'an exhausted warm continuation cannot freeze ticks');
    assert.equal(h.run(true).holdsTick, true, 'a new scene still requires classification');
});

test('required visible work retains the hold across exhausted slices', () => {
    const h = harness();
    h.run(true);
    h.state.remaining = 0;
    assert.equal(h.run(false).holdsTick, true);
    h.state.remaining = 4;
    h.state.report = {pending:true, visible_pending:true, blocked:true};
    assert.equal(h.run(false).holdsTick, false, 'blocked work must return to ordinary settlement');
});

test('continuations observe demand without publishing scroll input or bypassing settlement', () => {
    const h = harness();
    h.run(false);
    assert.deepEqual(h.state.calls, ['observe', 'layout', 'render']);
    for (const reason of ['pendingProperties', 'settled']) {
        h.state.calls.length = 0;
        h.state.pendingProperties = reason === 'pendingProperties';
        h.state.settled = reason !== 'settled';
        assert.equal(h.run(false).report.blocked, true);
        assert.deepEqual(h.state.calls, ['observe'], 'genuine changes still require an application tick');
    }
});

test('exhausted continuations skip input/layout work without leaking the engine-entry guard', () => {
    const h = harness();
    h.state.remaining = 0;
    const result = h.run(false);
    assert.equal(result.report.allowance_exhausted, true);
    assert.equal(result.holdsTick, false);
    assert.equal(result.frameInProgress, false);
    assert.equal(h.state.finishes, 1);
    assert.deepEqual(h.state.calls, []);
    assert.equal(h.run(true).holdsTick, true, 'unclassified frame still needs drawing before ticking again');
    assert.deepEqual(h.state.calls, []);
});

test('resuming an exhausted continuation observes fresh input and still requires settlement', () => {
    const h = harness();
    h.state.remaining = 0;
    h.run(false);
    h.state.observe = () => {h.state.settled = false;};
    h.state.remaining = 4;
    assert.equal(h.run(false).report.blocker, 'host_input_requires_settlement');
    assert.deepEqual(h.state.calls, ['observe']);
    h.state.calls.length = 0;
    h.state.observe = () => {};
    h.state.settled = true;
    h.run(false);
    assert.deepEqual(h.state.calls, ['observe', 'layout', 'render']);
});

test('completion wakes survive exhausted preflight and a fresh frame resumes work once', () => {
    const h = harness();
    h.state.remaining = 0;
    h.beginFrame();
    assert.equal(h.state.tasks.length, 0, 'exhaustion does not self-spin');
    assert.equal(h.wake(), 'queued');
    assert.equal(h.wake(), 'coalesced');
    h.state.tasks.shift()();
    assert.deepEqual(h.state.calls, [], 'completion does not replenish the frame allowance');
    assert.equal(h.state.tasks.length, 0);
    // A completion can remain queued as the next ordinary frame arrives.
    h.wake();
    h.state.remaining = 4;
    h.state.report = {pending:false, visible_pending:false};
    h.beginFrame();
    assert.deepEqual(h.state.calls, ['render']);
    h.state.tasks.shift()();
    assert.deepEqual(h.state.calls, ['render'], 'stale task cannot duplicate completed work');
    h.wake();
    h.state.tasks.shift()();
    assert.deepEqual(h.state.calls, ['render', 'observe', 'layout', 'render']);
});

test('batching repaint reads waits for background mounting to finish', () => {
    const h = harness(true);
    h.state.admission.mounting = true;
    h.run(true);
    assert.equal(h.state.batches, 0);
    h.state.admission.mounting = false;
    h.run(true);
    assert.equal(h.state.batches, 1);
    assert.deepEqual(h.state.calls, ['render', 'render']);
});

test('a fast page burst can batch during mounting within the existing shared grant', () => {
    const h = harness(true);
    h.state.admission.mounting = true;
    h.state.incoming = true;
    for (const remaining of [4, 2.5]) {
        h.state.remaining = remaining;
        h.run(true);
        assert.equal(h.state.limit, remaining);
        assert.equal(h.state.batchIncoming, true);
    }
    h.state.remaining = 4;
    h.state.incoming = false;
    h.run(true);
    assert.equal(h.state.batches, 2);
    assert.equal(h.state.limit, 3);
});

test('synchronized presentation holds the animation clock across visible backpressure', () => {
    const h = harness(true);
    const wait = [2, 'replay_target'];
    h.state.report = {blocked:true, visible_pending:true, preparation:{visible_wait:wait}};
    assert.equal(h.run(true).holdsTick, true);
    assert.equal(h.state.waitReason, wait);
    for (const blocker of ['effects', 'gpu_backpressure']) {
        h.state.report = {blocked:true, visible_pending:true, blocker};
        assert.equal(h.run(true).holdsTick, true);
    }
    h.state.report = {pending:true, visible_pending:false};
    assert.equal(h.run(true).holdsTick, false);
});

test('parked text joins the next capture through ordinary or held scene settlement', () => {
    function capture({held = false, sealed = false, opens = true, capacity = true, settledAtEntry = true} = {}) {
        const calls = [];
        const module = {exports: {}};
        vm.runInNewContext(transformSync(`
            let admission, pendingViewportResize, fenceRetry, paintPending = false, settled = settledAtEntry;
            let frameInProgress = false, ordinaryRenderPending = held, retainOnInterruption = false;
            const currentMount = {}, frameScheduler = {}, renderEpoch = 1;
            const mountYieldEnabled = false, perfTraceEnabled = false, liveSession = undefined;
            const currentChassis = {
                render_work_is_settled: () => settled, startup_input_pending: () => false,
                tick() {calls.push('tick'); return [];},
                deferred_mount_elapsed_ms: () => 0,
                settle_render_feedback() {calls.push('settle'); return [];},
                begin_render_work() {}, continue_render_work() {calls.push('continue');},
            };
            const presentation = {
                tracksGroups: true, hasPendingFrame: sealed, awaitingFence: sealed,
                publish: () => false, canSettleFeedback: () => capacity, receiveSettled() {calls.push('post-settlement');},
                advanceGroups(ids) {calls.push(ids ? [...ids] : 'groups'); if (opens) settled = false;},
            };
            const nativePool = {
                beginTraceFrame() {}, observeFrameInputs() {}, sampleFrameInputs() {}, syncRenderSurfaceLayouts() {},
                finishTextFrame(phase = 'all') {calls.push(phase); if (phase === 'parked') return new Set([17]);},
            };
            const cooperativeRender = {beginFrame() {calls.push('capture');}};
            const sharedWorkBudget = {remaining: 4, run: (cap, work) => work(cap), charge() {}};
            function withProfileMeasure(_, f) {return f();}
            function initializeChassis() {}
            function finishEngineTurn() {frameInProgress = false;}
            ${frame}
            runFrame(currentChassis, currentMount);
        `, {loader: 'ts', format: 'cjs'}).code, {module, exports: module.exports, calls, held, sealed, opens, capacity, settledAtEntry});
        return JSON.parse(JSON.stringify(calls));
    }
    assert.deepEqual(capture(), ['parked', 'groups', 'tick', 'post-settlement', 'capture', 'remaining']);
    assert.deepEqual(capture({held: true}), ['parked', [17], 'settle', 'post-settlement', 'capture', 'remaining']);
    assert.deepEqual(capture({held: true, opens: false}), ['parked', [17], 'continue', 'capture', 'remaining']);
    assert.deepEqual(capture({held: true, capacity: false}), ['continue', 'capture', 'all']);
    assert.deepEqual(capture({held: true, capacity: false, settledAtEntry: false}), []);
    assert.deepEqual(capture({held: true, sealed: true}), [], 'a sealed pose keeps its native, canvas and input snapshot');
});

test('a held revision settles drawing feedback and waits for its fence before admitting another tick', () => {
    const calls = [];
    const module = {exports: {}};
    vm.runInNewContext(transformSync(`
        let admission;
        let ordinaryRenderPending = true, retainOnInterruption = false, frameInProgress = false, renderEpoch = 0;
        const sharedWorkBudget = {remaining: 3, run: (cap, work) => work(cap)};
        const frameScheduler = {}, mountYieldEnabled = false, liveSession = {
            options: {}, didMount() {calls.push('mounted');}, publishRouteStage() {calls.push('published');},
        };
        const currentMount = {}, currentChassis = {
            render_work_is_settled: () => false,
            settle_render_feedback() {calls.push('settle'); return ['pose'];},
            begin_render_work() {calls.push('begin');},
        };
        const presentation = {
            awaitingFence: false, ready: false, canSettleFeedback: () => true,
            get hasPendingFrame() {return this.awaitingFence;},
            get pendingFence() {return this.awaitingFence ? 1n : undefined;},
            retain() {calls.push('retain'); this.awaitingFence = true; return true;},
            receiveSettled(messages) {calls.push(...messages);},
            publish() {if (!this.ready) return false; this.awaitingFence = false; return true;},
        };
        const nativePool = {
            beginTraceFrame() {}, observeFrameInputs() {calls.push('observe');},
            sampleFrameInputs() {throw Error('held scene sampled application scroll');}, syncRenderSurfaceLayouts() {}, finishTextFrame() {},
        };
        const cooperativeRender = {beginFrame() {calls.push('draw');}};
        function initializeChassis() {}
        function finishEngineTurn() {frameInProgress = false;}
        function withProfileMeasure() {calls.push('ordinary frame');}
        ${frame}
        export {presentation};
        export function awaitFinalPublication() {
            admission = { finishIf: () => true, waitingForSubmission() {calls.push('detached');} };
        }
        export function run() {runFrame(currentChassis, currentMount);}
    `, {loader:'ts', format:'cjs'}).code, {calls, module, exports:module.exports});
    const {presentation, run, awaitFinalPublication} = module.exports;
    presentation.canSettleFeedback = () => false;
    run();
    run();
    assert.deepEqual(calls, ['observe', 'observe'], 'a backed-up producer holds dirty feedback until the GPU progresses');
    calls.length = 0;
    presentation.canSettleFeedback = () => true;
    run();
    assert.deepEqual(calls, ['observe', 'settle', 'pose', 'begin', 'draw']);
    calls.length = 0;
    run();
    assert.deepEqual(calls, ['observe', 'settle', 'pose', 'begin', 'retain']);
    assert.equal(presentation.awaitingFence, true);
    calls.length = 0;
    awaitFinalPublication();
    run();
    run();
    assert.deepEqual(calls, ['observe', 'detached', 'observe', 'detached']);
    calls.length = 0;
    presentation.ready = true;
    run();
    assert.deepEqual(calls, ['observe', 'published', 'mounted', 'ordinary frame']);
});
