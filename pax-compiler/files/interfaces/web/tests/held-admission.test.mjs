import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import test from 'node:test';
import vm from 'node:vm';
import {transformSync} from 'esbuild';

const source = readFileSync(new URL('../src/utils/background-admission.ts', import.meta.url), 'utf8');

test('a held submission lends bounded time across refreshes and settlement repays the debt', () => {
    const grants = [], module = {exports: {}};
    let now = 0, pendingInput = false, legal = true, extra = 0, viewportRequests = 0;
    let parkVisibleGroups;
    const sharedWorkBudget = {remaining: 4, run: (n, work) => work(n)};
    vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code, {
        module, exports: module.exports, require: () => ({sharedWorkBudget}),
        performance: {now: () => now}, document: {hidden: false}, window: new EventTarget(),
        navigator: {scheduling: {isInputPending: () => pendingInput}}, AbortController,
    });
    const chassis = {
        configure_admission_resumption() {},
        configure_visible_groups(park) { parkVisibleGroups = park; },
        prioritize_background_owners() { viewportRequests++; },
        enable_indexed_mounts() {}, share_viewport_demand() {},
        begin_background_mounting: () => true, admission_can_continue: () => legal,
        service_background_mounts(n) { grants.push(n); now += n + extra; return true; },
    };
    const admission = new module.exports.BackgroundAdmission(chassis, new EventTarget(), () => {});
    assert.equal(parkVisibleGroups, false, 'keep groups for scheduling and present ready output');
    admission.begin();
    assert.equal(admission.observedScroll(17, false), false);
    assert.equal(viewportRequests, 1, 'parked work uses the revealed viewport before any scroll');
    admission.enableInput(); admission.frame(1, now);
    admission.observedScroll(17, false); admission.observedScroll(18, false);
    assert.equal(viewportRequests, 1, 'nested offsets use the existing spatial order');
    admission.waitingForSubmission();
    assert.deepEqual(grants, [], 'programmatic movement keeps the foreground animation allowance');
    assert.equal(admission.observedScroll(4, true), true, 'the host can stop tracking first exposure');
    assert.equal(admission.observedScroll(17, false), true);
    assert.equal(viewportRequests, 1);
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
        configure_admission_resumption() {}, configure_visible_groups() {}, prioritize_background_owners() {},
        enable_indexed_mounts() {}, share_viewport_demand() {},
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
        configure_admission_resumption() {}, configure_visible_groups() {},
        enable_indexed_mounts() {}, share_viewport_demand() {}, prioritize_background_owners() {},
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

test('a reversal consumes the nested scroller or the delegated document at its live offset', () => {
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
        configure_admission_resumption() {}, configure_visible_groups() {}, enable_indexed_mounts() {}, share_viewport_demand() {},
        mount_scroll_intent(id) { intents.push(id); },
    };
    const admission = new module.exports.BackgroundAdmission(chassis, root, () => {});
    const page = new Scroller(12, 0, 200), child = new Scroller(17, 75, 800);
    page.dataset.pageScrollDelegated = 'true';
    const wheel = deltaY => {
        const event = Object.assign(new Event('wheel'), {deltaX: 0, deltaY, composedPath: () => [child, page]});
        root.dispatchEvent(event);
    };
    wheel(-80);
    child.scrollTop = 0;
    wheel(-80);
    document.scrollingElement.scrollTop = 0;
    wheel(-80);
    child.scrollTop = 600;
    wheel(80);
    document.scrollingElement.scrollTop = 2400;
    wheel(80);
    assert.deepEqual(intents, [17, 12, undefined, 12, undefined]);
    admission.dispose();
    wheel(-80);
    assert.equal(intents.length, 5, 'a disposed host releases the gesture listener');
});
