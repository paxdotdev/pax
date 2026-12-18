import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import test from 'node:test';
import vm from 'node:vm';
import {transformSync} from 'esbuild';

const source = readFileSync(new URL('../src/utils/background-admission.ts', import.meta.url), 'utf8');

test('extra mounting after a page pause uses the current refresh and yields to gestures', () => {
    for (const enabled of [true, false]) {
        const grants = [], module = {exports: {}}, root = new EventTarget();
        let now = 0;
        class Shelf {
            classList = {contains: name => name === 'scroller-container'};
            closest() { return this; }
            getAttribute() { return '17'; }
        }
        const sharedWorkBudget = {remaining: 4, run: (n, work) => work(n)};
        vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code, {
            module, exports: module.exports, require: () => ({sharedWorkBudget}),
            performance: {now: () => now}, document: {hidden: false}, window: new EventTarget(),
            navigator: {}, AbortController, HTMLElement: Shelf,
        });
        const chassis = {
            prepare_background_mounting() {}, mount_scroll_intent() {}, has_pending_properties: () => false,
            supports_return_repaint: () => true, submit_return_repaint: () => false,
            supports_idle_mount_extension: () => enabled,
            web_submission_complete: () => false,
            begin_background_mounting: () => true, admission_can_continue: () => true,
            service_background_mounts(n) { grants.push(n); now += n; return true; },
        };
        const a = new module.exports.BackgroundAdmission(chassis, root, () => {});
        a.begin(); a.enableInput(); a.observedScroll(4, true);
        const wait = epoch => { a.frame(epoch, now); a.waitingForSubmission(); };
        wait(1);
        a.afterTick(1); a.observePageMotion();
        now += 119;
        wait(2);
        a.afterTick(2);
        sharedWorkBudget.remaining = 3;
        wait(3);
        sharedWorkBudget.remaining = 4;
        wait(4);
        a.afterTick(3);
        root.dispatchEvent(Object.assign(new Event('wheel'), {
            deltaX: 15, deltaY: 0, composedPath: () => [new Shelf()],
        }));
        wait(5);
        a.afterTick(4); now += 80;
        a.observeScrollMotion(17, 18, 0, false);
        now += 45;
        wait(6);
        a.afterTick(5); now += 125;
        a.observeScrollMotion(17, 1, 0, false);
        wait(7);
        a.afterTick(6);
        a.frame(8, now); a.beforeTick();
        a.afterTick(7); a.observePageMotion();
        wait(9);
        assert.deepEqual(grants, enabled ? [2, 2, 3, 1, 2, 2, 4, 3, 2] : [2, 2, 2, 2, 2, 2, 2, 2]);
        if (enabled) {
            a.afterTick(8);
            now += 125;
            grants.length = 0;
            a.frame(10, now);
            a.afterSubmission(100n, () => 100n);
            wait(11);
            assert.deepEqual(grants, [4]);
        }
        a.dispose();
    }
});

test('a held submission lends bounded time across refreshes and settlement repays the debt', () => {
    const grants = [], module = {exports: {}};
    let now = 0, pendingInput = false, legal = true, extra = 0, begins = 0;
    const sharedWorkBudget = {remaining: 4, run: (n, work) => work(n)};
    vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code, {
        module, exports: module.exports, require: () => ({sharedWorkBudget}),
        performance: {now: () => now}, document: {hidden: false}, window: new EventTarget(),
        navigator: {scheduling: {isInputPending: () => pendingInput}}, AbortController,
    });
    const chassis = {
        prepare_background_mounting(at) { assert.equal(at, now); },
        begin_background_mounting() { begins++; return true; },
        admission_can_continue: () => legal,
        service_background_mounts(n) { grants.push(n); now += n + extra; return true; },
    };
    const admission = new module.exports.BackgroundAdmission(chassis, new EventTarget(), () => {});
    assert.equal(begins, 0);
    admission.begin();
    assert.equal(admission.observedScroll(17, false), false);
    assert.equal(begins, 1, 'background mounting begins at reveal, before any scroll');
    admission.enableInput(); admission.frame(1, now);
    admission.observedScroll(17, false); admission.observedScroll(18, false);
    assert.equal(begins, 1, 'nested offsets do not restart background mounting');
    admission.waitingForSubmission();
    assert.deepEqual(grants, [], 'programmatic movement keeps the foreground animation allowance');
    assert.equal(admission.observedScroll(4, true), true, 'the host can stop tracking first exposure');
    assert.equal(admission.observedScroll(17, false), true);
    assert.equal(begins, 1);
    const wait = epoch => {admission.frame(epoch, now); admission.waitingForSubmission();};
    sharedWorkBudget.remaining = 0.75; wait(1);
    sharedWorkBudget.remaining = 4; wait(1); wait(2); wait(3);
    assert.deepEqual(grants, [0.75, 1.25], 'unused allowance carries to a later refresh until the next foreground tick');
    admission.afterTick(12);
    pendingInput = true; wait(4); pendingInput = false;
    legal = false; wait(5); legal = true;
    sharedWorkBudget.remaining = 0.1; wait(6); sharedWorkBudget.remaining = 4;
    extra = 2; wait(7); wait(8);
    assert.deepEqual(grants, [0.75, 1.25, 2], 'a refresh with enough slack uses the allowance and charges any indivisible overrun');

    admission.afterTick(1);
    extra = 0;
    now = 24.5;
    admission.frame(9, 0);
    admission.waitingForSubmission();
    assert.ok(Math.abs(grants.at(-1) - 0.5) < 1e-8, 'a late delivery has only the remainder of the current 120 Hz interval');
    admission.frame(10, 25);
    now = 36;
    admission.waitingForSubmission();
    assert.equal(grants.length, 4, 'work after frame entry cannot roll its own deadline forward');
});

test('a settled page can retry for one animation tick between mount grants', () => {
    const module = {exports: {}};
    let now = 0, pending = false;
    const sharedWorkBudget = {remaining: 4, run: (n, work) => work(n)};
    vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code, {
        module, exports: module.exports, require: () => ({sharedWorkBudget}),
        performance: {now: () => now}, document: {hidden: false}, window: new EventTarget(),
        navigator: {scheduling: {isInputPending: () => pending}}, AbortController,
    });
    const chassis = {
        prepare_background_mounting() {}, begin_background_mounting: () => true,
        supports_scroll_work_extension: () => true, supports_return_repaint: () => true,
        submit_return_repaint: () => false, has_pending_properties: () => false,
        service_background_mounts: () => true,
    };
    const root = Object.assign(new EventTarget(), {ownerDocument: new EventTarget()});
    const a = new module.exports.BackgroundAdmission(chassis, root, () => {});
    a.begin();
    a.enableInput();
    a.observedScroll(1, true);
    a.observePageMotion();
    now = 350;
    a.frame(1, now);
    assert.equal(a.canRetrySubmission, false, 'no grant yet');
    a.beforeTick();
    assert.equal(a.canRetrySubmission, true);
    pending = true;
    assert.equal(a.canRetrySubmission, false, 'input wins');
    pending = false;
    sharedWorkBudget.remaining = 0;
    a.frame(2, now);
    a.beforeTick();
    assert.equal(a.canRetrySubmission, true);
    a.beforeTick();
    assert.equal(a.canRetrySubmission, false, 'wait for another grant');
    sharedWorkBudget.remaining = 4;
    a.frame(3, now);
    a.beforeTick();
    assert.equal(a.canRetrySubmission, true);
});

test('a repeated completed submission lends idle time once without needing a scroll', () => {
    const module = {exports: {}}, grants = [];
    let pendingInput = false, legal = true, now = 0;
    const sharedWorkBudget = {remaining: 4, run: (n, work) => work(n)};
    vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code, {
        module, exports: module.exports, require: () => ({sharedWorkBudget}),
        performance: {now: () => now}, document: {hidden: false}, window: new EventTarget(),
        navigator: {scheduling: {isInputPending: () => pendingInput}}, AbortController,
    });
    const chassis = {
        prepare_background_mounting() {},
        begin_background_mounting: () => true, admission_can_continue: () => legal,
        web_submission_complete: () => true,
        service_background_mounts(budget) { grants.push(budget); return true; },
    };
    const admission = new module.exports.BackgroundAdmission(chassis, new EventTarget(), () => {});
    admission.begin(); admission.enableInput();
    const present = (epoch, fence) => {
        admission.frame(epoch, 0);
        admission.afterSubmission(fence, () => fence);
    };
    present(1, 5n); present(2, 6n);
    assert.deepEqual(grants, [], 'a new GPU submission gets first service even if already complete');
    present(3, 6n); present(3, 6n);
    assert.deepEqual(grants, [2]);
    pendingInput = true; present(4, 6n); pendingInput = false;
    legal = false; present(5, 6n); legal = true;
    admission.afterTick(9); present(6, 6n); admission.afterTick(1);
    now = 9; present(7, 6n); now = 0;
    present(8, undefined); present(9, 6n);
    sharedWorkBudget.remaining = 0.7; present(10, 6n);
    admission.observedScroll(4, true); present(11, 6n);
    assert.deepEqual(grants, [2, 0.7]);
});

test('a resting viewport prepares once per published refresh within its remaining allowance', () => {
    const module = {exports: {}}, grants = [];
    let now = 0, pending = false, legal = true, complete = true;
    const sharedWorkBudget = {remaining: 4, run: (n, work) => work(n)};
    vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code, {
        module, exports: module.exports, require: () => ({sharedWorkBudget}), setTimeout() {},
        performance: {now: () => now}, document: {hidden: false}, window: new EventTarget(),
        navigator: {scheduling: {isInputPending: () => pending}}, AbortController,
    });
    const chassis = {
        prepare_background_mounting() {},
        begin_background_mounting: () => true, admission_can_continue: () => legal,
        web_submission_complete: () => complete,
        has_pending_properties: () => !legal,
        service_background_mounts(n) { grants.push(n); return true; },
    };
    const admission = new module.exports.BackgroundAdmission(chassis, new EventTarget(), () => {});
    admission.begin();
    admission.frame(1, now);
    admission.beforeTick(5n);
    admission.enableInput();
    admission.afterSubmission(5n, () => 5n);
    admission.beforeTick(); admission.beforeTick(4n);
    assert.deepEqual(grants, [], 'an unsubmitted retained pose or a different sealed fence cannot lend this grant');
    admission.beforeTick(5n); admission.beforeTick(5n);
    assert.deepEqual(grants, [1]);
    admission.frame(2, now);
    pending = true; admission.beforeTick(5n); pending = false;
    legal = false; admission.beforeTick(5n); legal = true;
    admission.afterTick(10); admission.beforeTick(5n); admission.afterTick(1);
    now = 9; admission.beforeTick(5n);
    assert.deepEqual(grants, [1], 'input, unsettled work and a missed deadline defer the grant');
    admission.frame(3, now); sharedWorkBudget.remaining = 0.6; admission.beforeTick(5n);
    assert.deepEqual(grants, [1, 0.6]);
    complete = false;
    admission.afterSubmission(6n, () => 6n);
    admission.frame(4, now); sharedWorkBudget.remaining = 4; admission.beforeTick(6n);
    assert.deepEqual(grants, [1, 0.6], 'a slow fence preserves the upcoming GPU-wait grant');
    admission.afterSubmission(7n, () => 7n);
    assert.deepEqual(grants, [1, 0.6, 2], 'the actual wait can use the full allowance');
    admission.frame(5, now);
    admission.observedScroll(1, true); admission.beforeTick(7n);
    assert.deepEqual(grants, [1, 0.6, 2, 2], 'scroll retains the full interactive allowance');
});

test('a missed scroll grant can run once before the next ordinary publication', () => {
    const run = (mode, expected) => {
        const grants = [], module = {exports: {}}, document = {hidden: false};
        let now = 0, pending = false, legal = true;
        const sharedWorkBudget = {remaining: 4, run: (n, work) => work(n)};
        vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code, {
            module, exports: module.exports, require: () => ({sharedWorkBudget}),
            performance: {now: () => now}, document, window: new EventTarget(), setTimeout() {},
            navigator: {scheduling: {isInputPending: () => pending}}, AbortController,
        });
        const chassis = {
            prepare_background_mounting() {}, begin_background_mounting: () => true,
            supports_early_scroll_mounts: () => mode !== 'disabled',
            web_submission_complete: fence => fence === 6n, has_pending_properties: () => false,
            admission_can_continue: () => legal,
            service_background_mounts(n) { grants.push(n); now += n; return true; },
        };
        const a = new module.exports.BackgroundAdmission(chassis, new EventTarget(), () => {}, mode === 'copy');
        a.begin();
        a.enableInput();
        a.observedScroll(17, mode !== 'idle');
        a.frame(1, now);
        if (mode === 'spent') sharedWorkBudget.remaining = 0;
        now = mode === 'served' ? 1 : 9;
        a.beforeTick(mode === 'no publication' ? undefined : 5n);
        a.afterTick(2);
        a.afterSubmission(6n, () => 6n);
        a.frame(2, now);
        sharedWorkBudget.remaining = mode === 'limited' ? 0.75 : 4;
        if (mode === 'intervening') {
            a.waitingForSubmission();
            a.frame(3, now);
        }
        if (mode === 'late') now += 9;
        pending = mode === 'input';
        legal = mode !== 'unsettled';
        document.hidden = mode === 'hidden';
        a.beforeSealedPublication(mode === 'other fence' ? 7n : 6n);
        pending = document.hidden = false;
        legal = true;
        a.beforeSealedPublication(6n);
        if (mode === 'eligible') a.beforeTick(6n);
        if (mode === 'repair') {
            // Coverage changed before the native updates could publish.
            a.frame(3, now);
            a.afterSubmission(7n, () => 7n);
            a.frame(4, now);
            a.beforeTick(7n);
        }
        assert.deepEqual(grants, expected, mode);
    };
    for (const mode of ['disabled', 'copy', 'idle', 'no publication', 'other fence',
        'input', 'hidden', 'late', 'unsettled', 'spent']) run(mode, []);
    for (const mode of ['eligible', 'served', 'intervening', 'repair']) run(mode, [2]);
    run('limited', [0.75]);
});

test('drawing needs recent intent and motion on the same revealed desktop scroller', () => {
    let now = 0;
    const module = {exports: {}}, document = new EventTarget();
    const root = Object.assign(new EventTarget(), {ownerDocument: document});
    class Scroller {
        classList = {contains: name => name === 'scroller-container'};
        dataset = {};
        scrollHeight = 900; clientHeight = 200;
        scrollWidth = 100; clientWidth = 100;
        closest() { return this; }
        constructor(id) { this.id = id; }
        getAttribute() { return this.id; }
    }
    vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code, {
        module, exports: module.exports, require: () => ({}), HTMLElement: Scroller,
        performance: {now: () => now}, document, navigator: {}, window: new EventTarget(), AbortController,
    });
    const scroller = new Scroller('17');
    const wheel = (deltaX, deltaY, path = [scroller], ctrlKey = false) => {
        root.dispatchEvent(Object.assign(new Event('wheel'), {deltaX, deltaY, ctrlKey, composedPath: () => path}));
    };
    const make = (supported, deferred) => new module.exports.BackgroundAdmission({
        prepare_background_mounting() {}, mount_scroll_intent() {},
        supports_scroll_work_extension: () => supported, begin_background_mounting: () => deferred,
        admission_can_continue: () => false, background_counts: () => [0,0,0,0], service_background_mounts: () => false,
    }, root, () => {}, true);
    const host = make(true, true);
    const move = (id = 17) => host.observeScrollMotion(id, 0, 40);
    host.begin();
    wheel(0, 80);
    move();
    assert.equal(host.scrollingAfterMount, false);
    host.enableInput();
    wheel(0, 80);
    move(19);
    assert.equal(host.activeScroll, false);
    move();
    assert.equal(host.activeScroll, true);
    assert.equal(host.observedScroll(17, false), true);
    assert.equal(host.scrollingAfterMount, false);
    host.afterTick(1);
    assert.equal(host.scrollingAfterMount, false);
    assert.ok(host.finishIf(() => true));
    assert.equal(host.scrollingAfterMount, true);
    assert.equal(host.canPrepareAfterSnapshot, true);
    now = 100;
    wheel(0, 80, []); move();
    wheel(80, 0); move();
    assert.equal(host.activeScroll, false, 'orthogonal movement cannot renew a clamped gesture');
    wheel(0, 80); host.observeScrollMotion(17, 20, 0);
    assert.equal(host.activeScroll, false, 'a horizontal autoplay step cannot renew a vertical gesture');
    wheel(0, 80, [scroller], true); move();
    assert.equal(host.scrollingAfterMount, false);
    assert.equal(host.canPrepareAfterSnapshot, false);
    wheel(0, -80); move();
    assert.equal(host.scrollingAfterMount, true);
    document.hidden = true;
    document.dispatchEvent(new Event('visibilitychange'));
    wheel(0, 80); move();
    document.hidden = false;
    assert.equal(host.scrollingAfterMount, false);
    wheel(0, 80); move();
    host.dispose();
    assert.equal(host.scrollingAfterMount, false);
    for (const supported of [true, false]) {
        const empty = make(supported, false);
        empty.begin();
        empty.enableInput();
        wheel(0, 80); empty.observeScrollMotion?.(17, 0, 40);
        assert.equal(empty.scrollingAfterMount, supported);
        empty.dispose();
    }
});

test('Chrome mounts can use scroll time only during measured motion and leave room for drawing', () => {
    const module = {exports: {}}, document = new EventTarget(), grants = [];
    const root = Object.assign(new EventTarget(), {ownerDocument: document});
    let now = 0;
    class Shelf {
        classList = {contains: name => name === 'scroller-container'};
        closest() { return this; }
        getAttribute() { return '17'; }
    }
    const sharedWorkBudget = {remaining: 6, run: (n, work) => work(n)};
    vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code, {
        module, exports: module.exports, require: () => ({sharedWorkBudget}),
        performance: {now: () => now}, document, window: new EventTarget(),
        navigator: {}, AbortController, HTMLElement: Shelf,
    });
    const host = new module.exports.BackgroundAdmission({
        prepare_background_mounting() {}, mount_scroll_intent() {}, has_pending_properties: () => false,
        supports_scroll_work_extension: () => true, supports_return_repaint: () => true,
        web_submission_complete: () => false,
        submit_return_repaint() {}, begin_background_mounting: () => true, admission_can_continue: () => true,
        service_background_mounts(n) { grants.push(n); now += n; return true; },
    }, root, () => {});
    host.begin(); host.enableInput(); host.observedScroll(17, true);
    host.observePageMotion();
    now = 150;
    root.dispatchEvent(Object.assign(new Event('wheel'), {
        deltaX: 0, deltaY: 50, composedPath: () => [new Shelf()],
    }));
    const tick = (epoch, remaining) => {
        sharedWorkBudget.remaining = remaining;
        host.frame(epoch, now);
        host.beforeTick();
    };
    tick(1, 4);
    assert.equal(host.canRetrySubmission, false, 'an old page movement and intent are insufficient');
    host.observeScrollMotion(17, 0, 30);
    assert.equal(host.canRetrySubmission, true, 'a nested scroll can expose the pending tile');
    tick(2, 4);
    tick(3, 4);
    tick(4, 1);
    // A fresh submission and the wait on the same scene share one grant,
    // even across refreshes. There is no foreground tick between them.
    sharedWorkBudget.remaining = 1.5;
    host.frame(5, now);
    host.afterSubmission(9n, () => 9n);
    sharedWorkBudget.remaining = 4;
    host.frame(6, now);
    host.waitingForSubmission();
    host.frame(7, now);
    host.waitingForSubmission();
    assert.deepEqual(grants, [2, 3, 3, 1, 1.5, 2.5]);
    host.afterTick(1);
    now = 250;
    tick(8, 4);
    assert.equal(host.canRetrySubmission, false, 'the measured gesture expired');
    now = 269;
    assert.equal(host.canRetrySubmission, false, 'the nested wheel input still interrupts the page pause');
    now = 270;
    assert.equal(host.canRetrySubmission, true, 'the settled page can retry after its ordinary grant');
    assert.equal(host.activeScroll, false, 'the retry does not renew scroll time');
    assert.deepEqual(grants, [2, 3, 3, 1, 1.5, 2.5, 2]);
    host.dispose();
});

test('a measured scroll pause can fund one return repaint after reveal, including after mounting', () => {
    const module = {exports: {}}, grants = [], window = new EventTarget(), document = {hidden: false};
    let now = 0, busy = false, startupInput = false, submitted = false;
    const sharedWorkBudget = {remaining: 4, run(cap, work) { grants.push([now, cap]); return work(cap); }};
    vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code, {
        module, exports: module.exports, require: () => ({sharedWorkBudget}),
        performance: {now: () => now}, document, window, AbortController,
        navigator: {scheduling: {isInputPending: () => busy}},
    });
    const chassis = {
        prepare_background_mounting() {}, begin_background_mounting: () => true,
        admission_can_continue: () => false, background_counts: () => [0, 0, 0, 0],
        service_background_mounts: () => false, startup_input_pending: () => startupInput,
        supports_return_repaint: () => true, submit_return_repaint: () => submitted,
    };
    const create = overrides => new module.exports.BackgroundAdmission({...chassis, ...overrides}, new EventTarget(), () => {});
    for (const overrides of [{supports_return_repaint: undefined}, {supports_return_repaint: () => false},
        {submit_return_repaint: undefined}]) {
        const inactive = create(overrides);
        assert.equal(inactive.observeScrollMotion, undefined);
        inactive.dispose();
    }
    const host = create();
    const publish = at => {now = at; host.afterPublication();};
    const move = (dy = 4) => host.observeScrollMotion(7, 0, dy);
    host.begin();
    move();
    host.enableInput();
    move(0);
    publish(300);
    assert.equal(host.returnRepaintPending, false, 'loader offsets and unchanged samples earn nothing');
    move();
    publish(549);
    move(-8);
    publish(798);
    sharedWorkBudget.remaining = 0.99; publish(799);
    sharedWorkBudget.remaining = 1;
    busy = true; publish(800); busy = false;
    startupInput = true; publish(801); startupInput = false;
    assert.deepEqual(grants, [], 'new motion, input and insufficient allowance defer the attempt');
    publish(802);
    submitted = true;
    publish(803);
    publish(900);
    assert.deepEqual(grants, [[802, 1], [803, 1]], 'a refusal can retry, a submission spends the pause');

    host.afterTick(0);
    assert.equal(host.finishIf(() => true), true);
    move(); publish(2100);
    assert.equal(host.returnRepaintPending, false, 'the upper end of the pause window expires');
    for (const type of ['resize', 'touchstart', 'keydown', 'visibilitychange']) {
        move();
        window.dispatchEvent(new Event(type));
        publish(now + 250);
    }
    document.hidden = true;
    move(); publish(now + 250);
    document.hidden = false;
    assert.equal(grants.length, 2);
    move();
    window.dispatchEvent(new Event('scroll'));
    publish(now + 250);
    assert.deepEqual(grants[2], [3600, 1], 'a trailing native event does not lose a measured return');
    move();
    host.dispose();
    publish(now + 250);
    assert.equal(grants.length, 3);
});

test('stationary mouse hover interrupts work but preserves a measured return on opted-in hosts', () => {
    const module = {exports: {}}, listeners = {}, grants = [];
    let now = 0, pending = false, settled = true, continuation;
    const sharedWorkBudget = {remaining: 4, run: (cap, work) => work(cap)};
    vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code, {
        module, exports: module.exports, require: () => ({sharedWorkBudget}),
        performance: {now: () => now}, document: {hidden: false}, navigator: {}, AbortController,
        window: {addEventListener(type, fn) { listeners[type] = fn; }}, setTimeout(fn) { continuation = fn; },
    });
    const create = supported => new module.exports.BackgroundAdmission({
        prepare_background_mounting() {}, begin_background_mounting: () => true,
        supports_return_repaint: () => true, supports_stationary_hover_repaint: () => supported,
        has_pending_properties: () => pending, render_work_is_settled: () => settled,
        web_submission_complete: () => false, service_background_mounts: () => true,
        admission_can_continue: () => true, startup_input_pending: () => false,
        submit_return_repaint() { grants.push(now); return true; },
    }, Object.assign(new EventTarget(), {ownerDocument: new EventTarget()}),
        () => assert.fail('hover must interrupt a posted continuation'));
    const hover = overrides => listeners.pointermove({
        isTrusted: true, isPrimary: true, pointerType: 'mouse', buttons: 0, movementX: 0, movementY: 0, ...overrides,
    });
    const host = create(true);
    host.begin(); host.enableInput(); host.frame(1, now);
    hover();
    assert.equal(host.returnRepaintPending, false, 'hover cannot earn a pause');
    host.observeScrollMotion(7, 0, 15, true);
    host.afterSubmission(1n, () => 1n);
    hover(); continuation();
    now = 120; hover();
    now = 250; host.afterPublication();
    host.beforeTick();
    pending = true; host.afterPublication(); pending = false;
    settled = false; host.afterPublication(); settled = true;
    host.afterPublication(() => false);
    assert.deepEqual(grants, [], 'require a newer tick, settled hover state and unchanged coverage');
    host.afterPublication(); host.afterPublication();
    assert.deepEqual(grants, [250], 'grant once at the original deadline');
    host.observeScrollMotion(7, 0, 10, true);
    now += 1150; hover(); host.beforeTick();
    now += 50; host.afterPublication();
    assert.equal(host.returnRepaintPending, false, 'hover cannot extend expiry');
    for (const change of [{isTrusted: false}, {isPrimary: false}, {buttons: 1}, {movementX: 1},
        {movementY: -1}, {pointerType: 'pen'}, {pointerType: 'touch'}]) {
        host.observeScrollMotion(7, 0, 10, true); hover(change);
        assert.equal(host.returnRepaintPending, false);
    }
    host.dispose();
    const other = create(false);
    other.enableInput(); other.observeScrollMotion(7, 0, 10); hover();
    assert.equal(other.returnRepaintPending, false);
    other.dispose();
});

test('desktop repairs share a frame with first entry and wait for a measured pause on return', () => {
    const module = {exports: {}}, grants = [], window = new EventTarget(), document = new EventTarget();
    const root = Object.assign(new EventTarget(), {ownerDocument: document});
    let now = 0, incoming = true, busy = false, submitted = false;
    class Scroller {
        classList = {contains: name => name === 'scroller-container'};
        closest() { return this; }
        getAttribute() { return '17'; }
    }
    const sharedWorkBudget = {remaining: 4, run(cap, work) { grants.push([now, cap]); return work(cap); }};
    vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code, {
        module, exports: module.exports, require: () => ({sharedWorkBudget}),
        performance: {now: () => now}, document, window, AbortController,
        navigator: {scheduling: {isInputPending: () => busy}}, HTMLElement: Scroller,
    });
    const host = new module.exports.BackgroundAdmission({
        prepare_background_mounting() {}, startup_input_pending: () => false, mount_scroll_intent() {},
        supports_scroll_work_extension: () => true, supports_return_repaint: () => true,
        can_prepare_incoming_surface: () => incoming, submit_return_repaint: () => submitted,
    }, root, () => {});
    const publish = (at, elapsed = 0, recheck) => {
        now = at;
        host.frame(at, at - elapsed);
        host.afterPublication(recheck);
    };
    publish(0);
    host.enableInput();
    publish(10);
    incoming = false;
    busy = true; publish(20); busy = false;
    publish(30, 7);
    assert.deepEqual(grants, [], 'loader, incoming first draw, input and deadline take precedence');
    publish(40);
    submitted = true; publish(50);
    host.enableInput(); publish(60);
    assert.deepEqual(grants, [[40, 3], [50, 3]], 'repeated handoff cannot refill the first grant');

    host.observeScrollMotion(7, 8, 0, false);
    publish(400);
    assert.equal(grants.length, 2, 'autoplay cannot earn a pause');
    assert.equal(host.followScrollEdge, false);
    host.observeScrollMotion(8, 0, 30, true);
    publish(600);
    assert.equal(host.followScrollEdge, true);
    busy = true;
    assert.equal(host.followScrollEdge, false, 'pending input keeps its turn');
    busy = false;
    host.observeScrollMotion(8, 0, -20, true);
    publish(899);
    assert.equal(host.followScrollEdge, true);
    incoming = true; publish(900); incoming = false;
    assert.equal(host.followScrollEdge, false, 'adjacent and paused draws never overlap');
    publish(910, 0, () => false);
    assert.equal(grants.length, 2);
    publish(920, 0, () => true); publish(950);
    assert.deepEqual(grants.slice(2), [[920, 1]], 'one repair after delegated scrolling settles');

    root.dispatchEvent(Object.assign(new Event('wheel'), {
        deltaX: 0, deltaY: 30, composedPath: () => [new Scroller()],
    }));
    host.observeScrollMotion(17, 0, 30, false);
    publish(1100);
    host.observeScrollMotion(17, 0, 8, false);
    publish(1250);
    host.observeScrollMotion(19, 0, 4, false);
    publish(1400);
    assert.deepEqual(grants.slice(3), [[1400, 1]], 'follow inertia without tracking another shelf');
    host.observeScrollMotion(8, 0, 5, true);
    window.dispatchEvent(new Event('pointerdown'));
    assert.equal(host.followScrollEdge, false);
    publish(1800);
    assert.equal(grants.length, 4, 'new input cancels a pending return');
    host.dispose();
});

test('desktop Safari ignores autoplay during a page pause and follows a consuming shelf without extra work', () => {
    const module = {exports: {}}, grants = [], document = new EventTarget();
    const root = Object.assign(new EventTarget(), {ownerDocument: document});
    let now = 0;
    class Scroller {
        classList = {contains: name => name === 'scroller-container'};
        closest() { return this; }
        getAttribute() { return '17'; }
    }
    const sharedWorkBudget = {remaining: 4, run(cap, work) { grants.push([now, cap]); return work(cap); }};
    vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code, {
        module, exports: module.exports, require: () => ({sharedWorkBudget}),
        performance: {now: () => now}, document, window: new EventTarget(), AbortController,
        navigator: {}, HTMLElement: Scroller,
    });
    const host = new module.exports.BackgroundAdmission({
        prepare_background_mounting() {}, startup_input_pending: () => false, mount_scroll_intent() {},
        supports_stationary_hover_repaint: () => true, supports_return_repaint: () => true,
        supports_scroll_work_extension: () => false, submit_return_repaint: () => true,
    }, root, () => {});
    host.enableInput();
    host.frame(1, now);
    host.afterPublication();
    host.observeScrollMotion(17, 8, 0, false);
    assert.equal(host.returnRepaintPending, false, 'neither reveal nor autoplay earns a return');
    host.observeScrollMotion(8, 0, 30, true);
    for (now = 50; now <= 250; now += 50) {
        host.observeScrollMotion(17, 8, 0, false);
        host.afterPublication();
    }
    assert.deepEqual(grants, [[250, 1]], 'shelf motion cannot postpone the page pause');
    root.dispatchEvent(Object.assign(new Event('wheel'), {
        deltaX: 30, deltaY: 0, composedPath: () => [new Scroller()],
    }));
    host.observeScrollMotion(17, 0, 30, false);
    assert.equal(host.returnRepaintPending, false, 'require motion on the gesture axis');
    host.observeScrollMotion(17, 15, 0, false);
    assert.equal(host.activeScroll, false);
    assert.equal(host.followScrollEdge, false);
    now = 450; host.observeScrollMotion(17, 8, 0, false);
    now = 600; host.observeScrollMotion(19, 5, 0, false); host.afterPublication();
    now = 700; host.afterPublication();
    assert.deepEqual(grants, [[250, 1], [700, 1]], 'only the consuming shelf extends the pause through inertia');
    host.dispose();
});

test('a nested gesture preserves its target and can wake a consuming ancestor', () => {
    const module = {exports: {}}, root = new EventTarget(), intents = [];
    const document = {scrollingElement: {scrollTop: 900, scrollHeight: 3000, clientHeight: 600}};
    class Scroller {
        constructor(id, top, height) {
            this.id = id;
            this.scrollTop = top;
            this.scrollHeight = height;
            this.clientHeight = 200;
            this.ownerDocument = document;
            this.classList = {contains: name => name === 'scroller-container'};
            this.dataset = {};
        }
        closest() { return this; }
        getAttribute() { return String(this.id); }
    }
    vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code, {
        module, exports: module.exports, require: () => ({}), HTMLElement: Scroller,
        performance, document, window: new EventTarget(), AbortController,
    });
    const chassis = {
        prepare_background_mounting() {},
        mount_scroll_intent(id) { intents.push(id); },
        begin_background_mounting: () => true,
    };
    const admission = new module.exports.BackgroundAdmission(chassis, root, () => {});
    const page = new Scroller(12, 0, 200), child = new Scroller(17, 75, 800);
    page.dataset.pageScrollDelegated = 'true';
    const wheel = deltaY => {
        const event = Object.assign(new Event('wheel'), {deltaX: 0, deltaY, composedPath: () => [child, page]});
        root.dispatchEvent(event);
    };
    admission.begin();
    assert.equal(admission.idleBeforeScroll, false);
    admission.enableInput();
    assert.equal(admission.idleBeforeScroll, true);
    wheel(-80);
    assert.equal(admission.idleBeforeScroll, false, 'the gesture ends idle draws before an offset arrives');
    child.scrollHeight = child.clientHeight;
    wheel(-80);
    assert.equal(admission.observedScroll(17, false), false, 'a horizontally autoplaying shelf cannot claim vertical input');
    child.scrollHeight = 800;
    assert.equal(admission.observedScroll(88, false), false, 'unrelated movement cannot claim the grant');
    assert.equal(admission.observedScroll(12, false), true, 'the browser can latch the outer host while the child has room');
    child.scrollTop = 0;
    wheel(-80);
    document.scrollingElement.scrollTop = 0;
    wheel(-80);
    child.scrollTop = 600;
    wheel(80);
    document.scrollingElement.scrollTop = 2400;
    wheel(80);
    assert.deepEqual(intents, [17, 17, 17, 17, 17, 17]);
    admission.dispose();
    wheel(-80);
    assert.equal(intents.length, 6, 'a disposed host releases the gesture listener');
});

test('loader preparation shares the refresh allowance and ends at input handoff', () => {
    const module = {exports: {}}, grants = [];
    let pendingInput = false, nearby = true, legal = true;
    const sharedWorkBudget = {remaining: 4, run: (n, work) => work(n)};
    const document = {hidden: false};
    vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code, {
        module, exports: module.exports, require: () => ({sharedWorkBudget}),
        performance: {now: () => 0}, document, window: new EventTarget(),
        navigator: {scheduling: {isInputPending: () => pendingInput}}, AbortController,
    });
    const admission = new module.exports.BackgroundAdmission({
        prepare_background_mounting() {}, begin_background_mounting: () => true,
        admission_can_continue: () => legal,
        service_loader_mounts(n, nearbyOnly, beforeExit) { grants.push([n, nearbyOnly, beforeExit]); return nearby; },
    }, new EventTarget(), () => {});
    const prepare = epoch => { admission.frame(epoch, 0); admission.prepareLoaderFrame(); };
    prepare(0);
    admission.begin(); prepare(1);
    assert.equal(admission.prepareLoaderHandoff(), true);
    document.hidden = true; prepare(2); document.hidden = false;
    pendingInput = true; prepare(3); pendingInput = false;
    legal = false; prepare(4); legal = true;
    sharedWorkBudget.remaining = 0.1; prepare(5);
    sharedWorkBudget.remaining = 0.8; nearby = false; prepare(6);
    assert.equal(admission.prepareLoaderHandoff(), false);
    assert.equal(admission.preparingLoader, true);
    admission.enableInput(); prepare(7);
    assert.equal(admission.preparingLoader, false);
    assert.deepEqual(grants, [[2, false, false], [0.8, true, false]]);
});

test('an opted-in exit image borrows one spare publication before input', () => {
    const module = {exports: {}};
    let pending = false, queued = false, calls = 0;
    const shared = {remaining: 0, run: (n, work) => { assert.equal(n, 1); return work(n); }};
    vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code, {
        module, exports: module.exports, require: () => ({sharedWorkBudget: shared}),
        performance: {now: () => 1}, document: {hidden: false}, window: new EventTarget(),
        navigator: {scheduling: {isInputPending: () => pending}}, AbortController,
    });
    for (const closeEarly of [true, false]) {
        const admission = new module.exports.BackgroundAdmission({
            prepare_background_mounting() {}, begin_background_mounting: () => true,
            admission_can_continue: () => true, can_prepare_incoming_surface: () => false,
            begin_loader_preparation: () => 15, service_loader_mounts: () => true,
            end_loader_preparation: () => true, startup_input_pending: () => queued,
            submit_loader_repaint: () => ++calls === 2,
        }, new EventTarget(), () => {});
        admission.begin();
        admission.prepareLoaderExit(50);
        admission.frame(1, 1);
        admission.prepareLoaderFrame();
        admission.prepareLoaderExit(0);
        assert.equal(admission.loaderRepaintPending, true);
        admission.afterPublication();
        shared.remaining = 2;
        pending = true; admission.afterPublication(); pending = false;
        queued = true; admission.afterPublication(); queued = false;
        admission.afterPublication(() => false);
        assert.equal(calls, 0);
        if (closeEarly) {
            admission.enableInput();
            assert.equal(admission.loaderRepaintPending, false);
            shared.remaining = 0;
            continue;
        }
        admission.afterPublication();
        assert.equal(admission.loaderRepaintPending, true, 'busy GPU leaves the opportunity open');
        admission.afterPublication();
        admission.afterPublication();
        assert.equal(calls, 2);
        assert.equal(admission.loaderRepaintPending, false);
    }
});

test('desktop Chrome shares the opted-in fade with mounts even through a queue of incoming tiles', () => {
    const module = {exports: {}}, grants = [], document = new EventTarget();
    const root = Object.assign(new EventTarget(), {ownerDocument: document});
    const sharedWorkBudget = {remaining: 5, run(n, work) { return work(n); }};
    vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code, {
        module, exports: module.exports, require: () => ({sharedWorkBudget}),
        performance: {now: () => 0}, document, window: new EventTarget(),
        navigator: {}, AbortController,
    });
    const admission = new module.exports.BackgroundAdmission({
        prepare_background_mounting() {}, begin_background_mounting: () => true,
        supports_scroll_work_extension: () => true, supports_return_repaint: () => true,
        submit_return_repaint() {}, admission_can_continue: () => true,
        can_prepare_incoming_surface: () => true, begin_loader_preparation: () => 40,
        service_loader_mounts(n, nearby, covered) { grants.push([n, nearby, covered]); return true; },
    }, root, () => {});
    const prepare = epoch => { admission.frame(epoch, 0); admission.prepareLoaderFrame(); };
    admission.begin();
    prepare(1);
    admission.prepareLoaderExit(100);
    prepare(2);
    admission.prepareLoaderExit(0);
    prepare(3);
    sharedWorkBudget.remaining = 0.2;
    prepare(4);
    sharedWorkBudget.remaining = 1.25;
    prepare(5);
    admission.prepareLoaderHandoff();
    sharedWorkBudget.remaining = 5;
    prepare(6);
    assert.deepEqual(grants, [
        [2, false, false], [40, false, true], [4, false, false],
        [1.25, false, false], [2, true, false],
    ]);
});

for (const limit of [15, 28, 40]) test(`before-exit grants respect the ${limit} ms limit, deadline and release`, () => {
    const module = {exports: {}}, grants = [], shared = [];
    let repaints = 0, releases = 0;
    let starts = 0, now = 0, pendingInput = false, legal = true, nearby = true, incoming = true;
    const document = {hidden: false};
    const sharedWorkBudget = {remaining: 0, run(n, work) { shared.push(n); return work(n); }};
    vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code, {
        module, exports: module.exports, require: () => ({sharedWorkBudget}),
        performance: {now: () => now}, document, window: new EventTarget(),
        navigator: {scheduling: {isInputPending: () => pendingInput}}, AbortController,
    });
    const admission = new module.exports.BackgroundAdmission({
        prepare_background_mounting() {}, begin_background_mounting: () => true,
        admission_can_continue: () => legal, can_prepare_incoming_surface: () => incoming,
        begin_loader_preparation(remaining) {
            assert.equal(remaining, 50, 'the first eligible grant carries the remaining hold time');
            starts++;
            return limit;
        },
        submit_loader_repaint(epoch) {
            assert.equal(epoch, 4, 'publication uses the current refresh before the next ordinary tick');
            repaints++;
            return true;
        },
        end_loader_preparation() { releases++; },
        service_loader_mounts(n, nearbyOnly, beforeExit) { grants.push([n, nearbyOnly, beforeExit]); return nearby; },
    }, new EventTarget(), () => {});
    const prepare = epoch => { admission.frame(epoch, now); admission.prepareLoaderFrame(); };
    assert.equal(admission.prepareLoaderExit(50), false);
    admission.begin();
    assert.equal(admission.prepareLoaderExit(50), true);
    assert.deepEqual(grants, [], 'arming the deadline does no synchronous mount work');
    assert.equal(admission.loaderRepaintPending, false, 'the engine has no row allowance yet');
    admission.afterPublication();
    assert.equal(repaints, 0);
    document.hidden = true; prepare(1); document.hidden = false;
    pendingInput = true; prepare(2); pendingInput = false;
    legal = false; prepare(3); legal = true;
    assert.equal(starts, 0, 'ineligible frames leave the ordinary mount lead in place');
    prepare(4);
    admission.afterPublication(() => false);
    pendingInput = true; admission.afterPublication(); pendingInput = false;
    document.hidden = true; admission.afterPublication(); document.hidden = false;
    assert.equal(repaints, 0);
    admission.afterPublication();
    assert.equal(repaints, 1);
    now = 48.5; prepare(5);
    now = 50; prepare(6);
    admission.afterPublication();
    assert.equal(repaints, 1, 'deadline closed');
    assert.deepEqual(grants, [[limit, false, true], [1.5, false, true]]);
    assert.deepEqual(shared, []);
    assert.equal(admission.prepareLoaderExit(50), false);
    assert.equal(admission.prepareLoaderExit(80), true);
    assert.equal(admission.loaderRepaintPending, true);
    assert.equal(admission.prepareLoaderExit(0), false);
    assert.equal(releases, 1, 'an early release also closes the ordinary drawing window');
    assert.equal(admission.loaderRepaintPending, false);
    admission.afterPublication();
    assert.equal(repaints, 1, 'no preparation during fade');
    sharedWorkBudget.remaining = 0.8;
    prepare(7);
    assert.deepEqual(shared, [], 'an incoming tile can finish during the exit animation');
    incoming = false;
    prepare(8);
    assert.deepEqual(shared, [0.8]);
    assert.deepEqual(grants.at(-1), [0.8, false, false]);
    incoming = true;
    assert.equal(admission.prepareLoaderHandoff(), true);
    nearby = false;
    prepare(9);
    assert.deepEqual(grants.at(-1), [0.8, true, false], 'explicit post-exit headroom still serves nearby mounts');
    assert.equal(admission.prepareLoaderExit(80), false, 'nearby work is complete');
    admission.enableInput(); prepare(10);
    assert.equal(starts, 1, 'the host selects the preparation policy only once');
    assert.equal(grants.length, 4);
});
