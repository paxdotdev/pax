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
        dispose() {}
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
        canDeferSurfaceCapacity() { return false; }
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
    const document = new EventTarget();
    document.hidden = false;
    const globals = {URLSearchParams, location, AbortController, performance: {now: () => time}, queueMicrotask: fn => microtasks.push(fn), MessageChannel: Channel, requestAnimationFrame: fn => {frames.push(fn); return frames.length;},
        scheduler: {postTask: fn => tasks.push(fn)},
        window: {location, addEventListener() {}, removeEventListener() {}, setInterval: () => 1, clearInterval() {}},
        navigator: {}, document};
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
    const budget = load('utils/shared-work-budget');
    function dependency(name) {
        if (name === './shared-work-budget' || name === './utils/shared-work-budget') return budget;
        if (name === './classes/web-presentation') return load('classes/web-presentation');
        if (name === './firefox-tile-capture') return load('classes/firefox-tile-capture');
        if (name === './classes/admission-groups') return load('classes/admission-groups');
        if (name === './classes/native-element-pool') return {NativeElementPool: Pool};
        if (name === './pools/object-manager') return {ObjectManager: class {}};
        if (name.startsWith('./utils/') && /(?:background-admission|frame-scheduler|cooperative-render|startup-scheduler)$/.test(name)) {
            return load(name.slice(2));
        }
        return {};
    }
    const host = load('index', `
        export function testAttach(chassis, mount, options) {
            currentChassis = chassis; currentMount = mount; initializedChassis = true;
            if (options) liveSession = {options, failStartup: options.failStartup};
            attachChassis(chassis, mount);
            return {frame: () => runFrame(chassis, mount),
                startDrain: () => { options.holdPresentation = false; admission.begin(); },
                prepareExit: ms => admission.prepareLoaderExit(performance.now() + ms),
                enableInput: () => admission.enableInput(),
                refresh: (yieldMount = true) => {
                    startupPresented = true;
                    mountYieldEnabled = yieldMount;
                    renderEpoch++;
                    admission?.frame(renderEpoch, performance.now());
                    runFrame(chassis, mount, true);
                },
                dispose: disposeCurrentChassis,
                replace: () => { currentChassis = null; },
                suspend: () => setSuspended(true),
                resume: () => setSuspended(false)};
        }
    `);
    const draw = () => { calls.render++; time += renderCost; duringRender?.(); return {
        pending: exhausted || warm, visible_pending: exhausted, allowance_exhausted: exhausted}; };
    const chassis = {set_property_waker() {},
        prepare_background_mounting() { admissionSetup.push('prepared'); },
        configure_projected_heights(enabled) { admissionSetup.push(['heights', enabled]); },
        web_submission_fence: () => webGpu ? 1n : undefined,
        web_submission_complete: () => gpuReady,
        can_prepare_incoming_surface: () => false,
        wakes: [],
        wake_on_web_submission(serial, callback) {
            this.wakes.push({serial, callback});
            return true;
        },
        set_displayed_scroll_reader() {}, prepare_displayed_input: () => true,
        publish_displayed_input() { publications++; }, activate_application() {},
        startup_pending: () => false, startup_input_pending: () => false,
        set_surface_ready_callback(fn) { this.complete = fn; },
        has_pending_properties: () => pending, render_work_is_settled: () => settled && !pending,
        tick: () => { calls.tick++; pending = false; return []; },
        begin_render_work() {}, continue_render_work() {}, service_render_work: draw, present_ready_surfaces: draw, render: draw};
    const mount = {setAttribute() {}, removeAttribute() {}, addEventListener() {}, removeEventListener() {}};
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
        spend: ms => budget.sharedWorkBudget.run(ms, granted => {time += granted;}),
        elapse: ms => {time += ms;},
        hidden(value) { document.hidden = value; document.dispatchEvent(new Event('visibilitychange')); },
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
        assert.deepEqual(harness(search, true, early).admissionSetup, ['prepared']);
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

test('incoming work can use one remaining grant after immediate publication without ticking', () => {
    const h = harness('', true);
    let incoming = true;
    h.chassis.can_prepare_incoming_surface = () => incoming;
    const grants = [];
    const draw = h.chassis.service_render_work;
    h.chassis.service_render_work = ms => { grants.push(ms); return draw(); };
    h.controls.refresh();
    assert.equal(h.publications(), 2);
    h.spend(1.75);
    for (let i = 0; i < 2; i++) {
        h.pool.capacity();
        h.drain();
    }
    assert.deepEqual(grants, [4, 2.25]);
    assert.equal(h.calls.tick, 1);
    assert.equal(h.publications(), 2);
    h.nextFrame();
    h.controls.refresh();
    h.pool.capacity();
    incoming = false; // Demand changed before the queued task ran.
    h.drain();
    assert.deepEqual(grants, [4, 2.25, 4]);
    h.nextFrame();
    h.controls.refresh();
    assert.equal(grants.at(-1), 3, 'ordinary work leaves time for other preparation');
});

test('the loader can finish a decoded repaint after sealing the viewport, once per refresh', () => {
    for (const scenario of ['ready', 'waiting', 'overrun', 'dirty', 'unsettled', 'interactive']) {
        const h = harness('', true, {holdPresentation: true, loaderExit: 'first_viewport'});
        const grants = [];
        const draw = h.chassis.service_render_work;
        Object.assign(h.chassis, {
            ready_visible_groups: () => [], hidden_native_group_members: () => [],
            begin_background_mounting: () => true, admission_can_continue: () => true,
            service_loader_mounts: () => true, service_background_mounts: () => true,
            service_render_work(ms) { grants.push(ms); return draw(); },
        });
        h.controls.startDrain();
        assert.equal(h.pool.idleBeforeScroll(), true, 'discover idle tiles while the loader owns input');
        h.controls.refresh(); // Bootstrap the displayed input view.
        h.nextFrame();
        grants.length = 0;
        if (scenario === 'interactive') h.controls.enableInput();
        h.warm(true);
        h.gpuReady(scenario !== 'waiting');
        h.renderCost(scenario === 'overrun' ? 3.2 : 1.5);
        h.duringRender(() => {
            if (scenario === 'dirty') h.pending(true);
            if (scenario === 'unsettled') h.settled(false);
        });
        const ticks = h.calls.tick, publications = h.publications();
        h.controls.refresh();
        const prepare = scenario === 'ready' || scenario === 'waiting';
        assert.deepEqual(grants, prepare ? [3, 2.5] : [3], scenario);
        if (prepare) {
            h.pool.capacity();
            h.drain();
            assert.equal(grants.length, 2, 'a capacity wake cannot spend the same turn twice');
            assert.equal(h.calls.tick, ticks + 1);
            assert.equal(h.publications(), publications + Number(scenario === 'ready'));
        }
    }
});

test('successive loader mounts cannot keep every frame on the visible-only retention path', () => {
    for (const interactive of [false, true]) {
        const h = harness('', true, {holdPresentation: true, loaderExit: 'first_viewport'});
        const events = [];
        const draw = h.chassis.service_render_work;
        Object.assign(h.chassis, {
            ready_visible_groups: () => [], hidden_native_group_members: () => [],
            begin_background_mounting: () => true, admission_can_continue: () => true,
            service_loader_mounts: () => true, service_background_mounts: () => true,
            settle_render_feedback() { h.pending(false); return []; },
            retain_visible_frame() { events.push('retain'); return true; },
            submit_retained_frame() { events.push('submit'); return true; },
            service_render_work() { events.push('draw'); return draw(); },
        });
        h.controls.startDrain();
        h.controls.refresh();
        if (interactive) h.controls.enableInput();
        h.nextFrame();
        h.exhausted(true);
        h.controls.refresh();
        events.length = 0;
        h.exhausted(false);
        h.nextFrame();
        h.pending(true);
        h.controls.refresh();
        assert.deepEqual(events, ['retain'], 'an interrupted visible frame still gets a snapshot');
        h.nextFrame();
        h.pending(true);
        h.controls.refresh();
        assert.deepEqual(events, ['retain', 'submit', interactive ? 'retain' : 'draw']);
    }
});

test('an incoming first draw preserves the mounting share during a cold scroll', () => {
    const h = harness('', true, {holdPresentation: true, loaderExit: 'first_viewport'});
    const draws = [];
    const draw = h.chassis.service_render_work;
    Object.assign(h.chassis, {
        ready_visible_groups: () => [], hidden_native_group_members: () => [],
        begin_background_mounting: () => true, admission_can_continue: () => true,
        service_background_mounts: () => true,
        can_prepare_incoming_surface: () => true,
        service_render_work(ms) { draws.push(ms); return draw(); },
    });
    h.controls.startDrain();
    h.controls.enableInput();
    h.pool.onAdmissionScroll(7, true);
    h.controls.refresh();
    assert.deepEqual(draws, [3]);
});

test('a continued incoming draw registers its fence after serving the cold mount grant', () => {
    for (const changed of [false, true]) {
        const h = harness('', true, {holdPresentation: true, loaderExit: 'first_viewport'});
        const grants = [], draws = [];
        const draw = h.chassis.service_render_work;
        Object.assign(h.chassis, {
            ready_visible_groups: () => [], hidden_native_group_members: () => [],
            begin_background_mounting: () => true, admission_can_continue: () => true,
            can_prepare_incoming_surface: () => true,
            service_background_mounts(ms) { grants.push(ms); h.elapse(ms); return true; },
            service_render_work(ms) { draws.push(ms); return draw(); },
        });
        const refresh = () => { h.nextFrame(); h.controls.refresh(); };
        h.controls.startDrain();
        h.controls.enableInput();
        h.pool.onAdmissionScroll(7, true);
        refresh();
        h.gpuReady(false);
        h.exhausted(true);
        refresh();
        h.exhausted(false);
        h.renderCost(1.5);
        refresh(); // Continue the same tick. Only afterSubmission can grant mounts here.
        assert.equal(h.calls.tick, 2);
        assert.deepEqual(grants, [2, 2, 2]);
        assert.deepEqual(draws, [2, 2, 3]);
        assert.equal(h.chassis.wakes.length, 1, 'register before the next refresh');
        h.renderCost(0);
        h.gpuReady(true);
        h.chassis.wakes[0].callback();
        if (changed) h.pool.presentationCoverage = () => ({signature: 'replacement', required: new Set()});
        h.drain();
        assert.equal(h.publications(), changed ? 1 : 2, 'only matching coverage can publish');
        assert.deepEqual(grants, [2, 2, 2], 'the retry cannot replenish the grant');
        assert.deepEqual(draws, changed ? [2, 2, 3] : [2, 2, 3, 0.5]);
    }
});

test('an unchanged incoming frame can publish before the capacity retry on the same turn', () => {
    for (const moved of [false, true]) {
        const h = harness('', true);
        h.chassis.can_prepare_incoming_surface = () => true;
        h.gpuReady(false);
        h.controls.refresh();
        const calls = [];
        h.pool.canDeferSurfaceCapacity = () => h.scrollState().observedScroll === 0;
        h.pool.syncRenderSurfaceLayouts = () => calls.push('layout');
        h.chassis.publish_displayed_input = () => calls.push('publish');
        h.chassis.tick = () => { calls.push('tick'); return []; };
        if (moved) h.scroll(-0.05);
        h.gpuReady(true);
        h.chassis.wakes[0].callback();
        h.drain();
        assert.deepEqual(calls, moved ? ['layout', 'publish', 'tick', 'layout'] : ['publish', 'tick', 'layout']);
    }
});

test('a ready unpublished fence goes before incoming work, including on reversal', () => {
    const h = harness('', true);
    h.chassis.can_prepare_incoming_surface = () => true;
    h.gpuReady(false);
    h.scroll(380);
    h.controls.refresh();
    assert.equal(h.chassis.wakes.length, 1, 'registration needs no second refresh');
    const before = {...h.calls};
    h.gpuReady(true);
    h.pool.capacity();
    h.drain();
    assert.deepEqual(h.calls, before, 'a ready pose gets the next opportunity');
    h.scroll(120);
    h.chassis.wakes[0].callback();
    assert.equal(h.publications(), 1, 'completion only queues a task');
    h.drain();
    assert.equal(h.publications(), 2);
    assert.equal(h.scrollState().publishedScroll, 120);
    assert.equal(h.calls.tick, 2);
    h.controls.refresh();
    assert.equal(h.publications(), 2, 'the next pose must allow a paint');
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

test('a late fence can publish and sample one successor before the next refresh', () => {
    const h = harness('', true);
    h.gpuReady(false);
    h.controls.refresh();
    assert.equal(h.chassis.wakes.length, 0, 'a newly submitted frame gets its normal refresh');
    h.controls.refresh();
    h.controls.refresh();
    assert.equal(h.chassis.wakes.length, 1, 'one observer per outstanding submission');
    h.gpuReady(true);
    h.chassis.wakes[0].callback();
    h.scroll(330);
    assert.equal(h.calls.tick, 1, 'the completion itself never re-enters the chassis');
    h.drain();
    assert.equal(h.publications(), 2);
    assert.equal(h.calls.tick, 2);
    assert.equal(h.scrollState().publishedScroll, 330);
    h.controls.suspend();
    h.controls.resume();
    for (let count = 2; count < 6; count++) {
        h.controls.refresh();
        assert.equal(h.publications(), count, 'the successor cannot replace the pose before paint');
        assert.equal(h.calls.tick, count);
        h.drain();
        assert.equal(h.publications(), count + 1, 'ready successors cannot start a task loop');
        assert.equal(h.calls.tick, count + 1);
    }
    assert.equal(h.chassis.wakes.length, 1, 'a completed serial needs no further observer');
});

test('a queued late fence cannot run after suspension, replacement, disposal or normal publication', () => {
    for (const action of ['suspend', 'replace', 'refresh', 'dispose']) {
        const h = harness('', true);
        h.gpuReady(false);
        h.controls.refresh();
        h.controls.refresh();
        h.gpuReady(true);
        h.chassis.wakes[0].callback();
        h.chassis.free = () => { h.chassis.web_submission_complete = () => assert.fail('freed chassis'); };
        h.controls[action]();
        const before = {...h.calls};
        const publications = h.publications();
        h.drain();
        assert.deepEqual(h.calls, before);
        assert.equal(h.publications(), publications);
    }
});

test('a throttled callback cannot advance a hidden tab or outlive a visibility change', () => {
    const h = harness('', true);
    h.gpuReady(false);
    h.controls.refresh();
    h.controls.refresh();
    h.hidden(true);
    h.controls.refresh();
    assert.equal(h.chassis.wakes.length, 1, 'hidden refreshes leave progress to the timer');
    h.gpuReady(true);
    h.chassis.wakes[0].callback();
    h.hidden(false);
    h.drain();
    assert.equal(h.publications(), 1);
    h.controls.refresh();
    assert.equal(h.publications(), 2, 'the foreground refresh still owns the sealed scene');
});

test('one completion can resume a pose even when the serial is reused', () => {
    const h = harness('', true);
    h.gpuReady(false);
    h.controls.refresh();
    h.controls.refresh();
    h.controls.suspend();
    h.controls.resume();
    h.controls.refresh();
    const [old, current] = h.chassis.wakes;
    assert.equal(old.serial, current.serial);
    h.gpuReady(true);
    old.callback();
    h.drain();
    assert.equal(h.publications(), 1, 'the old registration cannot consume its replacement');
    current.callback();
    current.callback();
    h.drain();
    assert.equal(h.publications(), 2);
    assert.equal(h.calls.tick, 2);
});

test('ordinary refreshes still publish when late registration is disabled or fails', () => {
    for (const yieldMount of [false, true]) {
        const h = harness('', true);
        let registrations = 0;
        h.chassis.wake_on_web_submission = () => { registrations++; return false; };
        h.gpuReady(false);
        h.controls.refresh(yieldMount);
        h.controls.refresh(yieldMount);
        assert.equal(registrations, Number(yieldMount));
        h.gpuReady(true);
        h.controls.refresh(yieldMount);
        assert.equal(h.publications(), 2);
        assert.equal(h.calls.tick, 2);
    }
});

test('a delayed task must still have a current mounting grant', () => {
    const h = harness('', true, {holdPresentation: true, loaderExit: 'first_viewport'});
    Object.assign(h.chassis, {
        ready_visible_groups: () => [], hidden_native_group_members: () => [],
        begin_background_mounting: () => true, admission_can_continue: () => true,
        service_background_mounts: () => true, // No measurable time carries into the next refresh.
    });
    h.controls.startDrain();
    h.controls.enableInput();
    h.pool.onAdmissionScroll(7, true);
    h.controls.refresh();
    h.gpuReady(false);
    h.controls.refresh();
    h.controls.refresh();
    assert.equal(h.chassis.wakes.length, 1);
    h.spend(4);
    h.controls.refresh();
    h.gpuReady(true);
    h.chassis.wakes[0].callback();
    h.drain();
    assert.equal(h.publications(), 1, 'another host exhausted the new allowance');
    h.nextFrame();
    h.controls.refresh();
    assert.equal(h.publications(), 2);
});

test('a late fence revalidates coverage before publishing native input or sampling the successor', () => {
    const h = harness('', true);
    h.gpuReady(false);
    h.controls.refresh();
    h.controls.refresh();
    h.gpuReady(true);
    h.chassis.wakes[0].callback();
    h.pool.presentationCoverage = () => ({signature: 'replacement', required: new Set()});
    h.scroll(460);
    const draws = h.calls.render;
    h.drain();
    assert.equal(h.publications(), 1, 'coverage invalidated the sealed pose');
    assert.equal(h.calls.tick, 1, 'the repair still owns the original animation sample');
    assert.deepEqual(h.scrollState(), {observedScroll: 460, publishedScroll: 0});
    assert.equal(h.calls.render, draws, 'the retry never draws a replacement behind the paint guard');
    h.controls.refresh();
    assert.equal(h.publications(), 2, 'the ordinary draw repaired and published the pose');
    h.controls.refresh();
    assert.equal(h.scrollState().publishedScroll, 460);
});

test('a failed mount under the loader rejects startup before advancing the frame', () => {
    const errors = [], failure = new Error('attachment failed');
    const h = harness('', true, {holdPresentation: true, loaderExit: 'first_viewport',
        failStartup: error => errors.push(error)});
    Object.assign(h.chassis, {
        begin_background_mounting: () => true, admission_can_continue: () => true,
        begin_loader_preparation: () => 40,
        service_loader_mounts() { throw failure; },
    });
    h.controls.startDrain();
    assert.equal(h.controls.prepareExit(100), true);
    h.controls.refresh();
    assert.deepEqual(errors, [failure]);
    assert.equal(h.calls.tick, 0);
});

test('a failed grant while submitting a retained frame rejects the pending mount after handoff', () => {
    const errors = [], failure = new Error('partial attachment failed');
    const h = harness('', true, {holdPresentation: true, loaderExit: 'first_viewport',
        failStartup: error => errors.push(error)});
    Object.assign(h.chassis, {
        ready_visible_groups: () => [], hidden_native_group_members: () => [],
        begin_background_mounting: () => true, admission_can_continue: () => true,
        service_loader_mounts: () => true,
        service_background_mounts() { throw failure; },
        settle_render_feedback() { h.pending(false); return []; },
        retain_visible_frame: () => true,
        submit_retained_frame: () => false,
    });
    const refresh = () => { h.nextFrame(); h.controls.refresh(); };
    h.controls.startDrain();
    h.controls.refresh();
    h.controls.enableInput();
    h.exhausted(true);
    refresh();
    h.exhausted(false);
    h.pending(true);
    refresh();
    const before = h.publications(), ticks = h.calls.tick;
    assert.deepEqual(errors, []);
    h.pool.onAdmissionScroll(7, true);
    refresh();
    assert.deepEqual(errors, [failure]);
    assert.equal(h.publications(), before);
    assert.equal(h.calls.tick, ticks);
});

for (const partial of [false, true]) {
    test(`retained submission shares its grant with the GPU wait (partial service ${partial})`, () => {
        const h = harness('', true, {holdPresentation: true, loaderExit: 'first_viewport'});
        const grants = [], events = [];
        let release = false;
        Object.assign(h.chassis, {
            ready_visible_groups: () => [], hidden_native_group_members: () => [],
            begin_background_mounting: () => true, admission_can_continue: () => true,
            service_loader_mounts: () => true,
            service_background_mounts(ms) { grants.push(ms); h.elapse(ms); return true; },
            settle_render_feedback() { h.pending(false); return []; },
            retain_visible_frame() { events.push('retain'); return true; },
            submit_retained_frame() { events.push('submit'); return release; },
        });
        const refresh = () => { h.nextFrame(); h.controls.refresh(); };
        h.controls.startDrain();
        h.controls.refresh();
        h.controls.enableInput();
        h.exhausted(true);
        refresh();
        h.exhausted(false);
        h.pending(true);
        refresh();
        assert.deepEqual(events, ['retain']);
        assert.deepEqual(grants, [], 'no interactive work before scrolling');
        const before = h.publications();
        h.pool.onAdmissionScroll(7, true);
        h.nextFrame();
        h.spend(partial ? 3.25 : 3.875);
        h.controls.refresh();
        assert.deepEqual(grants, partial ? [0.75] : []);
        h.nextFrame();
        if (!partial) h.spend(3.875);
        h.controls.refresh();
        assert.deepEqual(grants, partial ? [0.75, 1.25] : []);
        release = true;
        h.gpuReady(false);
        refresh();
        refresh();
        assert.deepEqual(events, ['retain', 'submit', 'submit', 'submit']);
        assert.deepEqual(grants, partial ? [0.75, 1.25] : [2], 'getting a fence cannot renew the held allowance');
        assert.equal(h.publications(), before);
        h.gpuReady(true);
        refresh();
        assert.equal(h.publications(), before + 1);
        assert.deepEqual(grants, partial ? [0.75, 1.25, 2] : [2, 2], 'the next tick can resume ordinary service');
    });
}

test('a late fence during first-viewport mounting preserves the held grant and shares the refresh allowance', () => {
    const h = harness('', true, {holdPresentation: true, loaderExit: 'first_viewport'});
    const loader = [], grants = [], draws = [];
    const draw = h.chassis.service_render_work;
    Object.assign(h.chassis, {
        ready_visible_groups: () => [], hidden_native_group_members: () => [],
        begin_background_mounting: () => true, admission_can_continue: () => true,
        service_loader_mounts(ms) { loader.push(ms); return true; },
        service_background_mounts(ms) { grants.push(ms); h.elapse(ms); return true; },
        service_render_work(ms) { draws.push(ms); return draw(); },
    });
    const refresh = () => { h.nextFrame(); h.controls.refresh(); };
    h.controls.startDrain();
    refresh();
    h.gpuReady(false);
    refresh();
    refresh();
    assert.deepEqual(loader, [2, 2, 2]);
    assert.equal(h.chassis.wakes.length, 0, 'loader grants keep their normal refresh');
    h.controls.enableInput();
    refresh();
    assert.equal(h.chassis.wakes.length, 0, 'a resting viewport keeps its idle schedule');
    h.pool.onAdmissionScroll(7, true);
    h.spend(4); // A second host used the shared allowance.
    h.controls.refresh();
    assert.deepEqual(grants, []);
    assert.equal(h.chassis.wakes.length, 0, 'no late turn at the expense of the next grant');
    refresh();
    assert.deepEqual(grants, [2]);
    assert.equal(h.chassis.wakes.length, 1);
    h.gpuReady(true);
    h.chassis.wakes[0].callback();
    h.scroll(420);
    h.drain();
    assert.equal(h.scrollState().publishedScroll, 420);
    assert.deepEqual(grants, [2], 'the retry stays in the same admission epoch');
    assert.equal(draws.at(-1), 2, 'the retry can only draw with the remaining shared budget');
    const before = h.publications();
    refresh();
    assert.equal(h.publications(), before, 'a ready successor waits through paint');
    assert.deepEqual(grants, [2, 2], 'the protected refresh still serves detached work');
    h.drain();
    assert.equal(h.publications(), before + 1);
    assert.deepEqual(grants, [2, 2]);
});

test('a paint-protected refresh can finish a carried draw without publishing over its predecessor', () => {
    const h = harness('', true);
    h.gpuReady(false);
    h.renderCost(4);
    h.controls.refresh();
    h.controls.refresh();
    h.gpuReady(true);
    h.chassis.wakes[0].callback();
    h.drain();
    assert.equal(h.publications(), 2);
    assert.equal(h.calls.tick, 2, 'the successor sampled the latest input');
    assert.equal(h.calls.render, 1, 'the retry did not replenish exhausted drawing time');
    h.renderCost(0);
    h.nextFrame();
    h.controls.refresh();
    assert.equal(h.calls.render, 2, 'the first available refresh continues the draw');
    assert.equal(h.calls.tick, 2, 'continuation cannot resample the scene');
    assert.equal(h.publications(), 2, 'the sealed successor waits through paint');
    h.drain();
    assert.equal(h.publications(), 3);
});

test('page motion renews late retries and rest restores ordinary refreshes during mounting', () => {
    const h = harness('', true, {holdPresentation: true, loaderExit: 'first_viewport'});
    const grants = [];
    Object.assign(h.chassis, {
        ready_visible_groups: () => [], hidden_native_group_members: () => [],
        begin_background_mounting: () => true, admission_can_continue: () => true,
        service_background_mounts(ms) { grants.push(ms); return true; },
    });
    h.controls.startDrain();
    h.pool.onPageMotion(); // The loader still owns input.
    h.controls.enableInput();
    h.pool.onAdmissionScroll(17, true); // A nested gallery exposed a new viewport.
    assert.equal(h.pool.onAdmissionScroll, undefined, 'tracking first exposure ends once');
    h.controls.refresh();
    assert.deepEqual(grants, [2]);
    h.pool.onPageMotion();
    h.controls.refresh();
    h.elapse(100);
    h.pool.onPageMotion();
    h.gpuReady(false);
    h.controls.refresh();
    h.elapse(119);
    h.controls.refresh();
    assert.deepEqual(grants, [2, 2, 2, 2], 'motion preserves full grants across ticks and held submissions');
    assert.equal(h.chassis.wakes.length, 1);
    const before = h.publications();
    h.elapse(1);
    h.gpuReady(true);
    h.chassis.wakes[0].callback();
    h.drain();
    assert.equal(h.publications(), before, 'a delayed retry respects the end of motion');
    h.controls.refresh();
    assert.equal(h.publications(), before + 1);
    assert.equal(grants.at(-1), 2);
    assert.equal(h.pool.onAdmissionScroll, undefined);
});
