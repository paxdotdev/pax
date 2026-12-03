import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';
import {transformSync} from 'esbuild';

// Run the real host attachment and frame paths, with fake chassis/DOM endpoints.
// The schedulers are real: this catches accidentally routing surface completions
// through requestFrameFlush even when each scheduler's unit tests pass.
function harness(search = "", webGpu = false, sessionOptions) {
    let gpuReady = true, publications = 0;
    const admissionSetup = [];
    const tasks = [], microtasks = [], frames = [], calls = {tick: 0, layout: 0, render: 0};
    let pool, pending = false, settled = true, exhausted = false, warm = false, duringRender, time = 0, renderCost = 0;
    let browserScroll = 0, observedScroll = 0, publishedScroll = 0;
    class Pool {
        textFeedbackRevision = 0;
        constructor() { pool = this; }
        attach() {}
        presentationCoverage() { return {signature: 'visible', required: new Set()}; }
        setPostAsyncInterruptFlush(fn) { this.interrupt = fn; }
        setSurfaceWorkWake(fn) { this.capacity = fn; }
        observeFrameInputs() {observedScroll = browserScroll;}
        sampleFrameInputs() {
            this.observeFrameInputs();
            if (publishedScroll !== observedScroll) {
                publishedScroll = observedScroll;
                pending = true;
            }
        }
        invalidateSurfaceHostObservation() {}
        syncRenderSurfaceLayouts() { calls.layout++; }
        beginTraceFrame() {}
        recordSurfaceCompletionRequest() {}
        recordSurfacePresentation() {}
        finishTextFrame() {}
        publishInitialText() {}
    }
    class Channel {
        port1 = {};
        port2 = {postMessage: () => tasks.push(() => this.port1.onmessage())};
    }
    const location = {search};
    const globals = {URLSearchParams, location, AbortController, performance: {now: () => time}, queueMicrotask: fn => microtasks.push(fn), MessageChannel: Channel, requestAnimationFrame: fn => {frames.push(fn); return frames.length;},
        window: {location, addEventListener() {}, setInterval: () => 1},
        document: {hidden: false, addEventListener() {}}};
    function load(path, suffix = '') {
        const module = {exports: {}};
        let source = readFileSync(new URL(`../src/${path}.ts`, import.meta.url), 'utf8');
        if (path === 'index') {
            // Instantiate the same per-application closure and expose only test controls.
            source = source.replace('    const host = {initApplication, setSuspended};',
                suffix.replace('export function testAttach', 'function testAttach') +
                '\n    const host = {initApplication, setSuspended, testAttach};');
            suffix = '\nexport const testAttach = createApplicationHost().testAttach;';
        }
        vm.runInNewContext(transformSync(source + suffix, {loader: 'ts', format: 'cjs'}).code,
            {...globals, module, exports: module.exports, require: dependency});
        return module.exports;
    }
    function dependency(name) {
        if (name === './classes/web-presentation') return load('classes/web-presentation');
        if (name === './classes/admission-groups') return load('classes/admission-groups');
        if (name === './classes/native-element-pool') return {NativeElementPool: Pool};
        if (name === './pools/object-manager') return {ObjectManager: class {}};
        if (name.startsWith('./utils/') && /(?:background-admission|frame-scheduler|cooperative-render|startup-scheduler|shared-work-budget)$/.test(name)) {
            return load(name.slice(2));
        }
        return {};
    }
    const host = load('index', `
        export function testAttach(chassis, mount, options) {
            currentChassis = chassis; currentMount = mount; initializedChassis = true;
            if (options) liveSession = {options};
            attachChassis(chassis, mount);
            return {frame: () => runFrame(chassis, mount),
                replace: () => { currentChassis = null; },
                suspend: () => setSuspended(true)};
        }
    `);
    const draw = () => { calls.render++; time += renderCost; duringRender?.(); return {
        pending: exhausted || warm, visible_pending: exhausted, allowance_exhausted: exhausted}; };
    const chassis = {set_property_waker() {},
        configure_admission_resumption() {}, configure_visible_groups() {},
        enable_indexed_mounts() { admissionSetup.push('mounts'); },
        share_viewport_demand() { admissionSetup.push('shared'); },
        configure_projected_heights(enabled) { admissionSetup.push(['heights', enabled]); },
        web_submission_fence: () => webGpu ? 1n : undefined,
        web_submission_complete: () => gpuReady,
        set_displayed_scroll_reader() {}, prepare_displayed_input: () => true,
        publish_displayed_input() { publications++; }, activate_application() {},
        startup_pending: () => false, startup_input_pending: () => false,
        set_surface_ready_callback(fn) { this.complete = fn; },
        has_pending_properties: () => pending, render_work_is_settled: () => settled && !pending,
        tick: () => { calls.tick++; pending = false; return []; },
        begin_render_work() {}, continue_render_work() {}, service_render_work: draw, present_ready_surfaces: draw, render: draw};
    const mount = {setAttribute() {}, addEventListener() {}};
    const controls = host.testAttach(chassis, mount, sessionOptions);
    if (!sessionOptions?.holdPresentation) controls.frame();
    Object.assign(calls, {tick: 0, layout: 0, render: 0});
    function drain() {
        for (let limit = 0; microtasks.length || tasks.length; limit++) {
            assert.ok(limit < 20, 'completion work must not busy-loop');
            (microtasks.shift() ?? tasks.shift())();
        }
    }
    return {pool, chassis, calls, controls, drain, tasks, microtasks, admissionSetup,
        gpuReady: ready => gpuReady = ready, publications: () => publications,
        settled: value => settled = value,
        pending: value => pending = value, exhausted: value => exhausted = value, warm: value => warm = value,
        duringRender: fn => duringRender = fn, renderCost: value => renderCost = value,
        scroll: value => browserScroll = value,
        scrollState: () => ({observedScroll, publishedScroll}),
        nextFrame: () => { for (const frame of frames.splice(0)) frame(); }};
}

test('first-viewport WebGPU apps share demand on ordinary and legacy preview URLs', () => {
    const early = {holdPresentation: true, loaderExit: 'first_viewport'};
    for (const search of ['', '?pax_mount_policy=indexed', '?pax_mount_policy=shared-wait&pax_early_height=0']) {
        assert.deepEqual(harness(search, true, early).admissionSetup, ['mounts', 'shared']);
    }
    assert.deepEqual(harness('', false, early).admissionSetup, []);
    assert.deepEqual(harness('', true, {...early, loaderExit: 'full_mount'}).admissionSetup, []);
    assert.deepEqual(harness('', true, {...early, loader: true}).admissionSetup, []);
});

test('scroll and reversal update continuation demand, then publish once a normal frame settles', () => {
    const h = harness();
    for (const position of [240, 80, 400]) {
        h.scroll(position); h.pool.capacity(); h.drain();
        assert.deepEqual(h.scrollState(), {observedScroll: position, publishedScroll: 0});
    }
    assert.equal(h.calls.tick, 0);
    assert.equal(h.calls.render, 3, 'sampling a new position cannot invalidate the continuation');
    h.controls.frame();
    assert.deepEqual(h.scrollState(), {observedScroll: 400, publishedScroll: 400});
    assert.equal(h.calls.tick, 1);
});

test('scroll publication is not starved by carried visible drawing', () => {
    const h = harness();
    h.exhausted(true); h.controls.frame();
    h.scroll(800); h.pool.capacity(); h.drain();
    assert.equal(h.scrollState().publishedScroll, 0);
    h.exhausted(false); h.controls.frame();
    assert.equal(h.scrollState().publishedScroll, 800);
    assert.equal(h.calls.tick, 2, 'the ordinary frame settles input before resuming drawing');
});

for (const search of ["", "?pax_render_yield=0&pax_wheel_passive=0&pax_frame_clip=svg"]) {
    test(`host completion/capacity bursts never run application ticks (query=${search})`, () => {
        const h = harness(search);
        for (let i = 0; i < 9; i++) { h.pool.capacity(); h.chassis.complete(); }
        h.drain();
        assert.deepEqual(h.calls, {tick: 0, layout: 1, render: 1});
    });
    test(`pending application changes wait for settlement (query=${search})`, () => {
        const h = harness(search);
        h.pending(true); h.pool.capacity(); h.drain();
        assert.deepEqual(h.calls, {tick: 0, layout: 0, render: 0});
        h.controls.frame(); h.drain();
        assert.equal(h.calls.tick, 1); assert.equal(h.calls.render, 1);
    });
    test(`old or suspended host completions cannot render (query=${search})`, () => {
        for (const action of ['replace', 'suspend']) {
            const h = harness(search);
            h.pool.capacity(); h.controls[action](); h.drain();
            assert.deepEqual(h.calls, {tick: 0, layout: 0, render: 0});
        }
    });
}

test('cooperative completion during an active service is preserved without replenishing allowance', () => {
    const h = harness();
    h.exhausted(true);
    h.duringRender(() => { h.duringRender(undefined); h.pool.capacity(); });
    h.pool.capacity(); h.drain();
    assert.equal(h.calls.tick, 0);
    assert.equal(h.calls.render, 2, 'one coalesced follow-up observes the exhausted allowance, then sleeps');
    h.exhausted(false); h.controls.frame(); h.drain();
    assert.equal(h.calls.tick, 0);
    assert.equal(h.calls.render, 3, 'a later display frame finishes the settled drawing');
    h.controls.frame();
    assert.equal(h.calls.tick, 1);
});

test('new application work preempts carried drawing and settles before rendering', () => {
    const h = harness();
    h.exhausted(true); h.controls.frame();
    h.pending(true); h.exhausted(false); h.controls.frame();
    assert.equal(h.calls.tick, 2);
    assert.equal(h.calls.render, 2);
});

test('published drawing can continue after setup exceeds the preparation allowance', () => {
    const h = harness();
    h.renderCost(8);
    h.exhausted(true);
    h.controls.frame();
    h.exhausted(false);
    h.nextFrame();
    h.controls.frame();
    h.drain();
    assert.equal(h.calls.tick, 1);
    assert.equal(h.calls.render, 2, 'setup must not starve drawing until the next tick resets it');
});

test('warm drawing that consumes the budget cannot freeze ordinary application ticks', () => {
    const h = harness();
    h.warm(true); h.renderCost(8);
    h.controls.frame(); h.drain();
    assert.equal(h.calls.tick, 1);
    assert.equal(h.calls.render, 1);
    h.nextFrame(); h.controls.frame(); h.drain();
    assert.equal(h.calls.tick, 2, 'optional work must not retain the ordinary-frame hold');
    assert.equal(h.calls.render, 2, 'warm work remains eligible on the next frame');
});

test('completion during presentation gets a host continuation without an application tick', () => {
    const h = harness();
    h.duringRender(() => { h.duringRender(undefined); h.pool.capacity(); });
    h.pool.capacity(); h.drain();
    assert.deepEqual(h.calls, {tick: 0, layout: 2, render: 2});
    h.controls.frame(); h.drain();
    assert.deepEqual(h.calls, {tick: 1, layout: 3, render: 3});
});

test('a ready foreground draw reaches the display before the next animation tick', () => {
    const h = harness('', true);
    h.controls.frame();
    assert.equal(h.publications(), 2, 'bootstrap and the first ordinary pose are visible');
    assert.equal(h.calls.tick, 1);
    h.chassis.complete();
    h.drain();
    assert.equal(h.publications(), 2, 'a capacity wake cannot replay the pose');
    h.controls.frame();
    assert.equal(h.calls.tick, 2);
    assert.equal(h.publications(), 3);
});

test('one capacity wake can prepare the next batch while a submitted frame waits for its fence', () => {
    const h = harness('', true);
    h.gpuReady(false);
    h.controls.frame();
    const before = {...h.calls};
    for (let i = 0; i < 3; i++) {
        h.chassis.complete();
        h.drain();
    }
    assert.equal(h.calls.render, before.render + 1);
    assert.equal(h.calls.tick, before.tick);
    assert.equal(h.calls.layout, before.layout);
    assert.equal(h.publications(), 1);
    h.gpuReady(true);
    h.controls.frame();
    assert.equal(h.publications(), 2);
});

test('tile preparation waits for settled geometry and spare time on an outstanding submission', () => {
    for (const blocked of ['geometry', 'properties', 'allowance', 'completed fence']) {
        const h = harness('', true);
        h.gpuReady(false);
        if (blocked === 'allowance') h.renderCost(4);
        h.controls.frame();
        const before = {...h.calls};
        if (blocked === 'properties') h.pending(true);
        if (blocked === 'geometry') h.settled(false);
        if (blocked === 'completed fence') h.gpuReady(true);
        h.pool.capacity();
        h.drain();
        assert.deepEqual(h.calls, before);
        assert.equal(h.publications(), 1);
    }
});

test('the ordinary WebGPU URL holds one animation sample and observes the latest scroll through a late fence', () => {
    const h = harness('', true);
    assert.equal(h.publications(), 1, 'initial display establishes the input view');
    h.gpuReady(false);
    h.controls.frame();
    for (const position of [240, 80, 400]) {
        h.scroll(position);
        h.controls.frame();
        assert.deepEqual(h.scrollState(), {observedScroll: position, publishedScroll: 0});
    }
    assert.equal(h.calls.tick, 1);
    assert.equal(h.publications(), 1);
    h.gpuReady(true);
    h.controls.frame();
    assert.equal(h.publications(), 2);
    assert.equal(h.calls.tick, 2);
    assert.deepEqual(h.scrollState(), {observedScroll: 400, publishedScroll: 400});
});
