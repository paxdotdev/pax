import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';
import {transformSync} from 'esbuild';

// Run the real host attachment and frame paths, with fake chassis/DOM endpoints.
// The schedulers are real: this catches accidentally routing surface completions
// through requestFrameFlush even when each scheduler's unit tests pass.
function harness(search = "", webGpu = false, sessionOptions, view, chassisOverrides) {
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
    class Scroller {
        classList = {contains: token => token === 'scroller-container'};
        closest() { return this; }
        getAttribute() { return '7'; }
    }
    const document = new EventTarget();
    document.hidden = false;
    const globals = {URLSearchParams, location, AbortController, performance: {now: () => time}, queueMicrotask: fn => microtasks.push(fn), MessageChannel: Channel, requestAnimationFrame: fn => {frames.push(fn); return frames.length;},
        scheduler: {postTask: fn => tasks.push(fn)},
        window: {location, addEventListener() {}, removeEventListener() {}, setInterval: () => 1, clearInterval() {}},
        navigator: {}, document, HTMLElement: Scroller, GPUCanvasContext: view?.GPUCanvasContext};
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
        if (name === './presentation-plan') return load('classes/presentation-plan');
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
            if (options) liveSession = {
                options, failStartup: options.failStartup,
                sampleRouteStage() {}, publishRouteStage() {},
            };
            attachChassis(chassis, mount);
            return {frame: () => runFrame(chassis, mount),
                startDrain: () => { options.holdPresentation = false; admission.begin(); },
                prepareExit: ms => admission.prepareLoaderExit(performance.now() + ms),
                endPreparation: () => admission.prepareLoaderExit(0),
                queueResize: fn => { pendingViewportResize = fn; },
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
        enable_native_staging() {}, deferred_mount_elapsed_ms: () => 0,
        ready_visible_groups: () => [], hidden_native_group_members: () => [],
        prepare_background_mounting() { admissionSetup.push('prepared'); },
        supports_scroll_work_extension: () => webGpu,
        mount_scroll_intent() {},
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
    const attributes = new Map();
    const mount = Object.assign(new EventTarget(), {ownerDocument: Object.assign(document, {defaultView: view}),
        setAttribute: (key, value) => attributes.set(key, value), removeAttribute: key => attributes.delete(key)});
    const target = new Scroller();
    Object.assign(chassis, chassisOverrides);
    const controls = host.testAttach(chassis, mount, sessionOptions);
    if (!sessionOptions?.holdPresentation) controls.frame();
    Object.assign(calls, {tick: 0, layout: 0, render: 0});
    function drain() {
        for (let limit = 0; microtasks.length || tasks.length; limit++) {
            assert.ok(limit < 20, 'completion work must not busy-loop');
            (microtasks.shift() ?? tasks.shift())();
        }
    }
    return {pool, chassis, calls, controls, drain, tasks, microtasks, admissionSetup, attributes,
        wheel(deltaY) {
            mount.dispatchEvent(Object.assign(new Event('wheel'), {deltaX: 0, deltaY, composedPath: () => [target]}));
            pool.onScrollMotion(7, 0, deltaY);
        },
        spend: ms => budget.sharedWorkBudget.run(ms, granted => {time += granted;}),
        elapse: ms => {time += ms;},
        inputPending(value) { globals.navigator.scheduling = {isInputPending: () => value}; },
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

const desktopFirefox = {navigator: {userAgent: 'Gecko Firefox/161.0'},
    GPUCanvasContext: class { getConfiguration() {} }};
const desktopSafari = {...desktopFirefox, navigator: {
    userAgent: 'Macintosh AppleWebKit/605.1.15 Version/26.6 Safari/605.1.15', maxTouchPoints: 0}};

function copyHost(view, scroll = true, chassisOverrides) {
    const h = harness('', true, {holdPresentation: true, loaderExit: 'first_viewport'}, view, chassisOverrides);
    const grants = [], draws = [], draw = h.chassis.service_render_work;
    Object.assign(h.chassis, {
        ready_visible_groups: () => [], hidden_native_group_members: () => [],
        begin_background_mounting: () => true, admission_can_continue: () => true,
        service_background_mounts(ms) { grants.push(ms); h.elapse(ms); return true; },
        service_render_work(ms) { draws.push(ms); return draw(); },
    });
    h.controls.startDrain();
    h.controls.enableInput();
    h.controls.refresh(); // Bootstrap the displayed input view before scrolling.
    h.nextFrame();
    draws.length = 0;
    if (scroll) h.pool.onAdmissionScroll(7, true);
    return {...h, grants, draws};
}

test('a carried iPhone draw can spend the remaining grant once after first publication', () => {
    for (const scenario of ['ready', 'unsupported', 'declined', 'waiting', 'input before', 'input during',
        'queued input', 'resize', 'low budget']) {
        const h = copyHost(undefined, true, {
            prefer_canvas_snapshots: () => true, supports_scroll_work_extension: () => false,
            supports_first_bitmap_publication: () => scenario !== 'unsupported',
        });
        h.exhausted(true);
        h.controls.refresh(); // Carry visible drawing into the next refresh.
        h.nextFrame();
        h.exhausted(false);
        h.warm(true);
        h.draws.length = 0;
        const ticks = h.calls.tick, publications = h.publications();
        // The presenter tests cover tile eligibility. Here a ready copy
        // requests its boundary before ordinary continuation service.
        const requests = [];
        h.pool.presentation.requestFirstPublication = () => {
            requests.push(h.draws.length);
            return scenario !== 'declined';
        };
        if (scenario === 'input before') h.inputPending(true);
        if (scenario === 'input during') h.duringRender(() => h.inputPending(true));
        if (scenario === 'queued input') h.duringRender(() => { h.chassis.startup_input_pending = () => true; });
        if (scenario === 'resize') h.duringRender(() => h.controls.queueResize(() => true));
        if (scenario === 'waiting') h.duringRender(() => h.gpuReady(false));
        h.spend(0.5);
        h.renderCost(scenario === 'low budget' ? 2.75 : 1.25);
        h.controls.refresh();
        assert.deepEqual(requests, ['unsupported', 'input before'].includes(scenario) ? [] : [0], scenario);
        const expected = scenario === 'ready' ? [3, 2.25] : [3];
        assert.deepEqual(h.draws, expected, scenario);
        assert.equal(h.tasks.length, scenario === 'waiting' ? 2 : 1,
            'only a pending fence adds a mount task to the ordinary continuation');
        h.drain();
        assert.deepEqual(h.draws, expected, 'the queued task cannot spend the grant again');
        assert.equal(h.calls.tick, ticks);
        assert.equal(h.publications(), publications + Number(scenario !== 'waiting'));
        assert.equal(h.chassis.wakes.length, 0);
    }
});

test('an iPhone first draw prepared behind a paint receipt can finish before the next tick', () => {
    for (const scenario of ['ready', 'one ms', 'declined', 'unsupported', 'sealed', 'empty', 'input', 'queued input',
        'scroll command', 'resize', 'dirty', 'unsettled', 'low budget']) {
        const h = copyHost(undefined, true, {
            prefer_canvas_snapshots: () => true, supports_scroll_work_extension: () => false,
            supports_first_bitmap_publication: () => true,
            supports_early_first_publication: () => scenario !== 'unsupported',
        });
        const presenter = h.pool.presentation;
        h.exhausted(true);
        h.controls.refresh();
        h.nextFrame();
        h.exhausted(false);
        h.warm(true);
        h.draws.length = 0;
        presenter.requestFirstPublication = () => true;
        h.gpuReady(scenario !== 'sealed');
        h.controls.refresh();
        assert.equal(presenter.awaitingPaint, scenario !== 'sealed');
        assert.equal(h.draws.length, scenario === 'sealed' ? 1 : 2, 'spare service follows immediate publication');
        h.drain();

        h.nextFrame();
        h.gpuReady(true);
        h.scroll(800);
        h.draws.length = 0;
        const {tick, layout} = h.calls, published = h.publications();
        const events = [];
        Object.defineProperty(presenter, 'hasUnsealedTiles', {value: scenario !== 'empty'});
        presenter.requestFirstPublication = () => {
            assert.equal(presenter.hasPendingFrame, false, 'the old receipt has cleared');
            assert.ok(h.calls.layout > layout, 'check the new visible set first');
            assert.deepEqual(h.scrollState(), {observedScroll: 800, publishedScroll: 0});
            events.push('request');
            return scenario !== 'declined';
        };
        h.chassis.continue_render_work = () => events.push('continue');
        if (scenario === 'input') h.inputPending(true);
        if (scenario === 'queued input') {
            h.chassis.startup_input_pending = () => true;
            h.chassis.replay_startup_input = () => {};
        }
        if (scenario === 'scroll command') Object.defineProperty(presenter, 'hasQueuedScrollCommands', {value: true});
        if (scenario === 'resize') h.controls.queueResize(() => true);
        if (scenario === 'dirty') h.pending(true);
        if (scenario === 'unsettled') h.settled(false);
        if (scenario === 'one ms') h.spend(3);
        if (scenario === 'low budget') h.spend(3.25);
        h.controls.refresh();
        h.drain();
        const finish = scenario === 'ready' || scenario === 'one ms';
        assert.deepEqual(events, finish ? ['request', 'continue'] : scenario === 'declined' ? ['request'] : [], scenario);
        assert.equal(h.calls.tick, tick + Number(!finish), scenario);
        if (!finish) continue;
        assert.deepEqual(h.draws, [scenario === 'one ms' ? 1 : 3], 'no second spare service');
        assert.equal(h.publications(), published + 1);
        presenter.requestFirstPublication = () => false; // The prepared draw has been consumed.
        h.nextFrame();
        h.controls.refresh();
        assert.equal(h.calls.tick, tick + 1);
        assert.equal(h.scrollState().publishedScroll, 800);
    }
});

test('only polled Firefox copies share eight milliseconds of mounting across a held submission', () => {
    for (const [view, polling] of [
        [desktopFirefox, true],
        [desktopSafari, false],
        [{...desktopSafari, GPUCanvasContext: class {}}, false],
        [{...desktopFirefox, GPUCanvasContext: class {}}, false],
        [{...desktopFirefox, navigator: {userAgent: 'Chrome/145.0'}}, false],
    ]) {
        const h = copyHost(view);
        assert.equal(h.pool.presentation.supportsGpuTileCopies, polling);
        assert.equal(h.attributes.get('data-pax-private-tiles'), polling ? 'gpu-copy' : '');
        h.gpuReady(false);
        h.controls.refresh();
        const before = h.publications(), ticks = h.calls.tick;
        assert.deepEqual(h.grants, [2]);
        h.grants.length = 0;

        const refresh = () => { h.nextFrame(); h.controls.refresh(); };
        h.nextFrame();
        h.spend(3.5); // A second host left only half a millisecond.
        h.controls.refresh();
        assert.deepEqual(h.grants, [0.5]);
        refresh();
        h.controls.frame(); // A second poll in the same epoch cannot borrow another slice.
        assert.deepEqual(h.grants, [0.5, polling ? 2 : 1.5]);
        for (let i = 0; i < 4; i++) refresh();
        const held = polling ? [0.5, 2, 2, 2, 1.5] : [0.5, 1.5];
        assert.deepEqual(h.grants, held);
        assert.equal(h.publications(), before);
        assert.equal(h.calls.tick, ticks);

        h.gpuReady(true);
        refresh();
        assert.equal(h.publications(), before + 1, 'the successor must allow a paint');
        assert.equal(h.calls.tick, ticks + 1);
        h.gpuReady(false);
        refresh();
        assert.deepEqual(h.grants, [...held, 2, 2], 'the new tick releases the held limit');
    }
});

test('only a moving Firefox copy can use the remaining refresh while blocked on the GPU', () => {
    for (const view of [desktopFirefox, desktopSafari]) {
        const h = copyHost(view);
        h.gpuReady(false);
        h.wheel(80);
        h.controls.refresh();
        assert.deepEqual(h.grants, [2], 'the foreground draw still has its share');
        h.grants.length = 0;
        const ticks = h.calls.tick;
        h.nextFrame();
        h.spend(0.5);
        h.controls.refresh();
        h.wheel(-80);
        h.controls.frame();
        assert.deepEqual(h.grants, view === desktopFirefox ? [3.5] : [2]);
        h.nextFrame();
        h.elapse(101);
        h.controls.refresh();
        assert.deepEqual(h.grants, view === desktopFirefox ? [3.5, 2] : [2],
            'the larger grant expires without fresh motion');
        h.nextFrame();
        h.wheel(80);
        h.controls.refresh();
        h.nextFrame();
        h.controls.refresh();
        h.nextFrame();
        h.wheel(-80);
        h.controls.refresh();
        assert.deepEqual(h.grants, view === desktopFirefox ? [3.5, 2, 4, 2.5] : [2],
            'reversing cannot refill the held submission');
        assert.equal(h.calls.tick, ticks);
    }
});

test('a fresh Firefox copy fence charges its first mount grant to the held submission', () => {
    for (const copies of [false, true]) {
        const h = copyHost(copies ? desktopFirefox : undefined);
        const refresh = () => { h.nextFrame(); h.controls.refresh(); };
        h.gpuReady(false);
        h.exhausted(true);
        h.controls.refresh();
        const ticks = h.calls.tick, before = h.publications();
        assert.deepEqual(h.grants, [2]);
        h.grants.length = 0;

        h.exhausted(false);
        h.renderCost(0.5); // Leave room for both the grant and an ordinary continuation.
        refresh(); // Continue the same tick, sealing its first submission in a new epoch.
        assert.equal(h.pool.presentation.awaitingFence, true);
        assert.equal(h.pool.presentation.hasRetainedFrame, false);
        assert.deepEqual(h.grants, [2]);
        assert.equal(h.tasks.length, copies ? 0 : 1);
        h.drain();
        assert.deepEqual(h.grants, copies ? [2] : [2, 0.75]);
        if (!copies) continue;

        for (let i = 0; i < 3; i++) refresh();
        assert.deepEqual(h.grants, [2, 2, 2, 2]);
        refresh();
        assert.deepEqual(h.grants, [2, 2, 2, 2], 'the first grant counts toward the 8 ms limit');
        assert.equal(h.calls.tick, ticks);
        assert.equal(h.publications(), before);
        h.gpuReady(true);
        refresh();
        assert.equal(h.publications(), before + 1);
        assert.equal(h.calls.tick, ticks + 1);
        assert.deepEqual(h.grants, [2, 2, 2, 2, 2], 'ordinary service resumes with the next tick');
    }
});

test('Firefox GPU copies can prepare one optional draw synchronously after sealing during scroll', () => {
    const ordinary = harness('', true, undefined, desktopFirefox);
    ordinary.warm(true);
    ordinary.gpuReady(false);
    ordinary.controls.refresh();
    assert.equal(ordinary.calls.render, 1, 'without a draining first viewport, preparation stays queued');

    for (const scenario of ['waiting', 'ready', 'no copy support', 'Safari', 'idle', 'low budget', 'dirty']) {
        const view = scenario === 'no copy support' ? {navigator: desktopFirefox.navigator}
            : scenario === 'Safari' ? desktopSafari : desktopFirefox;
        const h = copyHost(view, scenario !== 'idle');
        h.warm(true);
        h.gpuReady(scenario === 'ready');
        h.renderCost(scenario === 'low budget' ? 1.5 : 0.5);
        if (scenario === 'dirty') h.duringRender(() => h.pending(true));
        const before = h.publications(), ticks = h.calls.tick;
        h.controls.refresh();
        const prepare = scenario === 'waiting' || scenario === 'ready';
        const expected = prepare ? [2, 1.5] : scenario === 'idle' ? [3] : [2];
        assert.deepEqual(h.draws, expected, scenario);
        if (prepare) {
            h.pool.capacity();
            h.drain();
            assert.deepEqual(h.draws, expected, 'a capacity wake shares the preparation slot');
            assert.equal(h.calls.tick, ticks + 1);
            assert.equal(h.publications(), before + Number(scenario === 'ready'));
        }
    }
});

test('ordinary draws resume after a retained snapshot when the new layout needs preparation', () => {
    for (const [view, interactive, scroll, expected, incoming] of [
        [undefined, false, false, 'draw'],
        [undefined, true, false, 'retain'],
        [undefined, true, true, 'retain'],
        [undefined, true, true, 'draw', 'arriving'],
        [undefined, true, true, 'draw', 'shelf'],
        [undefined, true, true, 'retain', 'withdrawn'],
        [desktopSafari, true, true, 'retain'],
        [desktopFirefox, true, false, 'retain'],
        [desktopFirefox, true, true, 'draw'],
    ]) {
        const h = harness('', true, {holdPresentation: true, loaderExit: 'first_viewport'}, view);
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
        if (scroll) h.pool.onAdmissionScroll(7, true);
        h.nextFrame();
        h.exhausted(true);
        h.controls.refresh();
        events.length = 0;
        h.exhausted(false);
        h.nextFrame();
        h.pending(true);
        h.controls.refresh();
        assert.deepEqual(events, ['retain'], 'an interrupted visible frame still gets a snapshot');
        if (incoming) {
            let selected = incoming === 'withdrawn';
            if (incoming === 'shelf') h.chassis.resume_shelf_drawing = () => selected;
            else h.chassis.can_prepare_incoming_surface = () => selected;
            const tick = h.chassis.tick.bind(h.chassis);
            h.chassis.tick = () => {
                selected = incoming === 'arriving' || incoming === 'shelf';
                return tick();
            };
        }
        h.nextFrame();
        h.pending(true);
        h.controls.refresh();
        assert.deepEqual(events, ['retain', 'submit', expected]);
        if (incoming === 'arriving' || incoming === 'shelf') {
            // Repeated feedback must still be able to finish the visible frame.
            h.exhausted(true);
            h.nextFrame();
            h.controls.refresh();
            h.nextFrame();
            h.pending(true);
            h.controls.refresh();
            assert.equal(events.at(-1), 'retain');
            h.exhausted(false);
            h.nextFrame();
            h.controls.refresh();
            assert.ok(events.lastIndexOf('submit') > events.lastIndexOf('retain'));
        }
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

for (const view of [undefined, desktopFirefox]) test(
    `a moving ${view ? 'Firefox copy' : 'Chrome incoming'} draw shares the refresh with mounting`, () => {
    const h = harness('', true, {holdPresentation: true, loaderExit: 'first_viewport'}, view);
    const grants = [], draw = h.chassis.service_render_work;
    Object.assign(h.chassis, {
        ready_visible_groups: () => [], hidden_native_group_members: () => [],
        begin_background_mounting: () => true, admission_can_continue: () => true,
        can_prepare_incoming_surface: () => !view,
        service_background_mounts(ms) { grants.push(['mount', ms]); h.elapse(ms); return true; },
        service_render_work(ms) { grants.push(['draw', ms]); return draw(); },
    });
    h.controls.startDrain();
    h.controls.enableInput();
    h.pool.onAdmissionScroll(7, true);
    h.wheel(80);
    h.controls.refresh();
    assert.deepEqual(grants, [['mount', 2], ['draw', view ? 2 : 4]]);
    h.nextFrame();
    h.elapse(101);
    h.controls.refresh();
    assert.deepEqual(grants.slice(2), [['mount', 2], ['draw', 2]]);
});

for (const [view, limit] of [[desktopFirefox, 6], [desktopSafari, 3]]) test(
    `a moving copy host gets ${limit} ms for drawing once no mounts remain`, () => {
    const h = harness('', true, {holdPresentation: true, loaderExit: 'first_viewport'}, view);
    const draws = [], draw = h.chassis.service_render_work;
    Object.assign(h.chassis, {
        ready_visible_groups: () => [], hidden_native_group_members: () => [],
        begin_background_mounting: () => false,
        service_render_work(ms) { draws.push(ms); return draw(); },
    });
    h.controls.startDrain();
    h.controls.enableInput();
    h.wheel(-80);
    h.controls.refresh();
    assert.deepEqual(draws, [limit]);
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

test('retry tracing distinguishes notification, delivery and supersession without polling again', () => {
    for (const superseded of [false, true]) {
        const h = harness('', true);
        const phases = [];
        h.pool.publicationCapture = {
            publication() {},
            fenceRetry(retry, phase) { phases.push([retry, phase]); },
        };
        h.gpuReady(false);
        h.controls.refresh();
        h.controls.refresh();
        h.controls.refresh();
        assert.equal(h.chassis.wakes.length, 1);
        h.gpuReady(true);
        h.chassis.wakes[0].callback();
        assert.deepEqual(phases.map(p => p[1]), ['requested', 'woken']);
        assert.equal(h.publications(), 1);
        if (superseded) h.controls.refresh();
        h.drain();
        assert.deepEqual(phases.map(p => p[1]), ['requested', 'woken', superseded ? 'superseded' : 'checking']);
        assert.ok(phases.every(([retry]) => retry === phases[0][0]));
        assert.equal(h.publications(), 2);
    }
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

test('one loader exit image follows publication and waits for the successor fence', () => {
    let fence = 1n, complete = 0n;
    const attempts = [];
    const h = harness('', true, {holdPresentation: true, loaderExit: 'first_viewport'}, undefined, {
        begin_background_mounting: () => true, admission_can_continue: () => true,
        ready_visible_groups: () => [], hidden_native_group_members: () => [],
        begin_loader_preparation: () => 15, end_loader_preparation: () => true,
        service_loader_mounts: () => true,
        web_submission_fence: () => fence, web_submission_complete: serial => serial <= complete,
        submit_loader_repaint() {
            attempts.push(h.publications());
            fence++;
            h.elapse(6);
            return true;
        },
    });
    const refresh = () => { h.nextFrame(); h.controls.refresh(); };
    h.controls.startDrain();
    refresh();
    const initial = h.publications();
    assert.equal(h.controls.prepareExit(100), true);
    refresh();
    h.controls.endPreparation();
    refresh();
    assert.deepEqual(attempts, [], 'the previous viewport still awaits its fence');
    const renders = h.calls.render;
    complete = 1n;
    refresh();
    assert.deepEqual(attempts, [initial + 1], 'the visible viewport publishes first');
    assert.equal(h.calls.render, renders, 'the repair consumed the remaining refresh budget');
    refresh();
    assert.equal(h.calls.render, renders + 1);
    refresh();
    assert.equal(h.publications(), initial + 1);
    complete = 2n;
    refresh();
    assert.equal(h.publications(), initial + 2);
    assert.equal(attempts.length, 1);
});

test('return repaint waits for publication, charges its overrun and joins the next ordinary fence', () => {
    let fence = 1n, complete = 0n;
    const attempts = [];
    const h = harness('', true, {holdPresentation: true, loaderExit: 'first_viewport'}, undefined, {
        supports_scroll_work_extension: () => false, supports_return_repaint: () => true,
        begin_background_mounting: () => true, admission_can_continue: () => true,
        ready_visible_groups: () => [], hidden_native_group_members: () => [],
        service_background_mounts: () => true,
        web_submission_fence: () => fence, web_submission_complete: serial => serial <= complete,
        submit_return_repaint() {
            attempts.push(h.publications());
            fence++;
            h.elapse(6);
            return true;
        },
    });
    const refresh = () => {h.nextFrame(); h.controls.refresh();};
    h.controls.startDrain();
    h.controls.enableInput();
    refresh();
    const initial = h.publications();
    h.pool.onScrollMotion(7, 0, -40);
    refresh();
    h.elapse(300);
    refresh();
    assert.deepEqual(attempts, [], 'a held frame cannot fund the repaint');
    const renders = h.calls.render;
    complete = 1n;
    refresh();
    assert.deepEqual(attempts, [initial + 1], 'publication comes first');
    assert.equal(h.calls.render, renders, 'the indivisible repaint used this refresh’s remaining budget');
    refresh();
    assert.equal(h.calls.render, renders + 1);
    refresh();
    assert.equal(h.publications(), initial + 1, 'the successor still needs its own fence');
    complete = 2n;
    refresh();
    assert.equal(h.publications(), initial + 2);
    assert.equal(attempts.length, 1);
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

test('a settled Chrome page can present animation between refreshes without renewing mount time', () => {
    const grants = [];
    const h = harness('', true, {holdPresentation: true, loaderExit: 'first_viewport'}, undefined, {
        supports_return_repaint: () => true, submit_return_repaint: () => false,
        begin_background_mounting: () => true, admission_can_continue: () => true,
        ready_visible_groups: () => [], hidden_native_group_members: () => [],
        service_background_mounts(ms) { grants.push(ms); h.elapse(ms); return true; },
    });
    h.controls.startDrain();
    h.controls.enableInput();
    h.pool.onAdmissionScroll(7, true);
    h.pool.onPageMotion();
    h.controls.refresh();
    h.nextFrame();
    h.elapse(350);
    h.gpuReady(false);
    h.controls.refresh();
    h.nextFrame();
    h.controls.refresh();
    const before = h.publications(), served = grants.length;
    assert.ok(served > 0);
    assert.equal(h.chassis.wakes.length, 1);
    h.gpuReady(true);
    h.chassis.wakes[0].callback();
    h.drain();
    assert.equal(h.publications(), before + 1);
    assert.equal(grants.length, served, 'publication and animation cannot consume another mount grant');
    h.nextFrame();
    h.controls.refresh();
    assert.equal(h.publications(), before + 1, 'preserve the published pose through paint');
});

test('a queued article resize can only recover its own loader publication', () => {
    for (const scenario of ['same', 'changed', 'expired', 'input', 'blocked', 'embed', 'reveal']) {
        let attempts = 0, measures = 0;
        const h = harness('', true, {holdPresentation: true, loaderExit: 'first_viewport'}, undefined, {
            ready_visible_groups: () => [], hidden_native_group_members: () => [],
            begin_background_mounting: () => true, admission_can_continue: () => true,
            service_loader_mounts: () => true, service_background_mounts: () => true,
            startup_input_pending: () => scenario === 'input', replay_startup_input() {},
            begin_loader_preparation: () => 15,
            submit_loader_repaint() { attempts++; return true; },
        });
        h.pool.hasActivePageScrollDelegation = () => scenario !== 'embed';
        h.pool.startupSurfacesReady = () => scenario !== 'blocked';
        const refresh = () => { h.nextFrame(); h.controls.refresh(); };
        h.controls.startDrain(); refresh();
        assert.equal(h.controls.prepareExit(100), true);
        h.gpuReady(false); refresh();
        h.controls.queueResize(() => {
            measures++;
            if (scenario === 'expired') h.elapse(101);
            return scenario !== 'changed';
        });
        if (scenario === 'reveal') h.controls.enableInput();
        attempts = 0; refresh();
        assert.deepEqual([measures, attempts], [0, 0]);
        h.gpuReady(true); refresh();
        assert.deepEqual([measures, attempts], [1, Number(scenario === 'same')], scenario);
    }
});
