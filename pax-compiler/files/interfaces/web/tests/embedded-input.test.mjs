import test from 'node:test';
import assert from 'node:assert/strict';
import {buildSync} from 'esbuild';
import vm from 'node:vm';

const code = buildSync({entryPoints: [new URL('../src/events/listeners.ts', import.meta.url).pathname],
    bundle: true, write: false, platform: 'browser', format: 'cjs'}).outputFiles[0].text;
class Target {
    listeners = new Map();
    addEventListener(type, callback) { const list = this.listeners.get(type) ?? new Set(); list.add(callback); this.listeners.set(type, list); }
    removeEventListener(type, callback) { this.listeners.get(type)?.delete(callback); }
    send(type, event) { for (const listener of this.listeners.get(type) ?? []) listener(event); }
    listenerCount() { return [...this.listeners.values()].reduce((n, set) => n + set.size, 0); }
}
function harness(permission, nativeHit = () => true, options = {}) {
    const window = new Target(), document = {activeElement: null}, interrupts = [];
    class Element extends Target {
        closest() { return null; }
        matches() { return false; }
        contains(target) { return target === this; }
        getBoundingClientRect() { return {left: 100, top: 50}; }
        focus() { document.activeElement = this; }
    }
    const mount = new Element(), outside = new Element();
    if (permission) window.DeviceOrientationEvent = {requestPermission: () => permission};
    const module = {exports: {}};
    vm.runInNewContext(code, {module, exports: module.exports, window, document, console,
        Element, HTMLElement: Element, HTMLInputElement: class {}, HTMLTextAreaElement: class {},
        getComputedStyle: e => e.style, performance: {now: () => 0}});
    const response = {prevent_default: false};
    const dispose = module.exports.setupEventListeners({native_pointer_hit_test: nativeHit, interrupt: message => { interrupts.push(message); return response; }}, mount, options);
    const event = (target, clientX = 120, clientY = 80) => ({target, clientX, clientY, button: 0, preventDefault() {}, stopPropagation() {}});
    return {window, document, Element, mount, outside, dispose, interrupts, event, response};
}
test('embedded pointer input is local and only an initiated drag continues outside', () => {
    const h = harness();
    h.window.send('mousemove', h.event(h.outside));
    h.window.send('mouseup', h.event(h.outside));
    assert.equal(h.interrupts.length, 0);
    h.mount.send('mousedown', h.event(h.mount));
    assert.equal(h.document.activeElement, h.mount);
    assert.equal(h.interrupts[0].MouseDown.x, 20);
    assert.equal(h.interrupts[0].MouseDown.y, 30);
    h.window.send('mousemove', h.event(h.outside, 80, 40));
    assert.equal(h.interrupts[1].MouseMove.x, -20);
    assert.equal(h.interrupts[1].MouseMove.y, -10);
    h.window.send('mouseup', h.event(h.outside));
    h.window.send('mousemove', h.event(h.outside));
    assert.equal(h.interrupts.length, 3);
    h.dispose();
    assert.equal(h.mount.listenerCount() + h.window.listenerCount(), 0);
});
test('late sensor permission cannot reattach callbacks after disposal', async () => {
    let resolve;
    const h = harness(new Promise(done => { resolve = done; }));
    h.window.paxRequestDeviceSensorPermissions();
    h.dispose();
    resolve('granted');
    await Promise.resolve(); await Promise.resolve(); await Promise.resolve();
    assert.equal(h.window.listenerCount() + h.mount.listenerCount(), 0);
    assert.equal(h.window.paxRequestDeviceSensorPermissions, undefined);
    assert.equal(h.interrupts.length, 0);
});

test('delegated input uses the scene viewport; a painted tile cannot cancel a page pan', () => {
    let delegated = true;
    const hits = [];
    const h = harness(undefined, (...args) => { hits.push(args); return false; }, {pageScrollDelegated: () => delegated});
    h.window.scrollX = 0; h.window.scrollY = 649;
    h.mount.getBoundingClientRect = () => ({left: 0, top: -649});
    h.outside.closest = s => s === '.native-leaf[pax_id]' ? {getAttribute: () => '61'} : null;
    h.outside.matches = s => s === '.scroller-container[data-page-scroll-delegated]';
    let cancelled = 0;
    const finger = {identifier: 3, clientX: 185, clientY: 645};
    const e = {...h.event(h.outside), touches: [finger], changedTouches: [finger], preventDefault: () => cancelled++};
    h.mount.send('touchstart', e);
    assert.deepEqual([h.interrupts[0].TouchStart.touches[0].y, cancelled, hits.length], [645, 0, 0]);
    h.outside.matches = () => false;
    h.mount.send('touchstart', e);
    assert.deepEqual(hits[0], [61, 185, 645], 'a covered native control is still gated');
    assert.equal(cancelled, 0, 'a covered label cannot cancel the whole swipe on contact');
    h.mount.send('touchend', {...e, touches: []});
    assert.equal(cancelled, 1);
    h.outside.closest = s => s.startsWith('input,') ? h.outside : s === '.native-leaf[pax_id]' ? {getAttribute: () => '61'} : null;
    h.mount.send('touchstart', e);
    assert.equal(cancelled, 2, 'an occluded editor that acts on contact is still protected');
    delegated = false;
    h.mount.send('wheel', {...h.event(h.outside, 185, 645), deltaX: 0, deltaY: 10});
    assert.equal(h.interrupts.at(-1).Wheel.y, 1294, 'an embedded mount keeps local coordinates');
});

test('focus loss cancels a drag once and later outside moves cannot continue it', () => {
    const h = harness();
    h.mount.send('mousedown', h.event(h.mount));
    h.window.send('mousemove', {...h.event(h.outside, 80, 40), buttons: 1});
    h.window.send('blur', {});
    assert.equal(h.interrupts[2].MouseCancel.button, 'Left');
    assert.equal(h.interrupts[2].MouseCancel.x, -20);
    h.window.send('mousemove', h.event(h.outside));
    h.window.send('blur', {});
    assert.equal(h.interrupts.length, 3);
    h.dispose();
});

test('a lost release cancels capture before hover resumes; disposal also cancels', () => {
    const h = harness();
    h.mount.send('mousedown', h.event(h.mount));
    h.window.send('mousemove', {...h.event(h.mount), buttons: 0});
    assert.ok(h.interrupts[1].MouseCancel);
    assert.ok(h.interrupts[2].MouseMove);
    h.mount.send('mousedown', h.event(h.mount));
    h.dispose();
    assert.ok(h.interrupts.at(-1).MouseCancel);
});

test('a covered horizontal shelf cannot be dragged but lets a vertical gesture reach the page', () => {
    const h = harness(undefined, () => false, {pageScrollDelegated: () => true});
    h.window.scrollX = h.window.scrollY = 0;
    const shelf = h.outside;
    Object.assign(shelf, {scrollWidth: 810, clientWidth: 320, scrollHeight: 80, clientHeight: 80, style: {overflowX: 'auto', overflowY: 'hidden'}});
    shelf.closest = s => s === '.native-leaf[pax_id]' ? {getAttribute: () => '72'} : null;
    shelf.matches = s => s === '.scroller-container:not([data-page-scroll-delegated])';
    let cancelled = 0;
    const gesture = (type, x, y) => {
        const point = {identifier: 1, clientX: x, clientY: y};
        h.mount.send(type, {...h.event(shelf), touches:[point], changedTouches:[point], preventDefault: () => cancelled++});
    };
    gesture('touchstart', 100, 100); gesture('touchmove', 100, 75);
    assert.equal(cancelled, 0);
    gesture('touchstart', 100, 100); gesture('touchmove', 65, 98);
    assert.equal(cancelled, 1);
});

test('Escape reaches dismissal handlers from native focus without stealing text or IME input', () => {
    const h = harness();
    h.document.activeElement = h.outside;
    let prevented = 0;
    const key = (value, isComposing = false) => ({...h.event(h.mount), key: value, isComposing,
        preventDefault() { prevented++; }});
    h.mount.send('keydown', key('a'));
    h.mount.send('keydown', key('Escape', true));
    assert.equal(h.interrupts.length, 0);
    h.response.prevent_default = true;
    h.mount.send('keydown', key('Escape'));
    h.mount.send('keyup', key('Escape'));
    assert.equal(h.interrupts[0].KeyDown.key, 'Escape');
    assert.equal(h.interrupts[1].KeyUp.key, 'Escape');
    assert.equal(prevented, 2);
    h.dispose();
});

test('click and wheel still reach Pax when a transparent native leaf is not the DOM target', () => {
    const h = harness();
    // NativeImage and non-selectable Text leave browser hit-testing to the
    // underlying host; engine dispatch must rely on position, not a leaf ID.
    h.mount.send('click', h.event(h.mount));
    h.mount.send('wheel', {...h.event(h.mount), deltaX: 0, deltaY: 80});
    assert.equal(h.interrupts[0].Click.x, 20);
    assert.equal(h.interrupts[0].Click.y, 30);
    assert.equal(h.interrupts[1].Wheel.delta_y, 80);
    h.dispose();
});


test('covered native starts are blocked while engine events and keyboard activation survive', () => {
    const queries=[];
    const h=harness(undefined, (...args) => {queries.push(args); return false;});
    h.outside.closest=selector=>selector === '.native-leaf[pax_id]' ? {getAttribute:()=> '42'} : null;
    let prevented=0,stopped=0;
    const event={...h.event(h.outside),detail:1,preventDefault(){prevented++;},stopPropagation(){stopped++;}};
    h.mount.send('mousedown',event);
    h.mount.send('click',event);
    assert.deepEqual(queries,[[42,20,30]]);
    assert.equal(prevented,2);assert.equal(stopped,2);
    assert.ok(h.interrupts[0].MouseDown);assert.ok(h.interrupts[1].Click);
    h.mount.send('click',{...event,detail:0});
    assert.equal(h.interrupts.length,2,'keyboard activation has no pointer target');
    assert.equal(prevented,2,'keyboard activation is independent of visual occlusion');
    h.window.send('mousemove',{...event,buttons:1});
    assert.equal(queries.length,1,'an established drag is not re-targeted as content moves');
    h.dispose();
});

test('a covered native press cannot activate on release after the control becomes exposed', () => {
    let exposed = false;
    const h = harness(undefined, () => exposed);
    const control = h.outside;
    h.mount.contains = target => target === h.mount || target === control;
    control.closest = s => s === '.native-leaf[pax_id]' ? {getAttribute: () => '42'} :
        s.includes('button') ? control : null;
    const dispatch = (type, detail = 1) => {
        let prevented = false, stopped = false;
        const event = {...h.event(control), detail, buttons: type === 'mousemove' ? 1 : 0,
            preventDefault() { prevented = true; }, stopPropagation() { stopped = true; }};
        (type === 'mouseup' || type === 'mousemove' ? h.window : h.mount).send(type, event);
        return {prevented, stopped};
    };
    const blocked = {prevented: true, stopped: true};
    const allowed = {prevented: false, stopped: false};
    assert.deepEqual(dispatch('mousedown'), blocked);
    assert.equal(h.document.activeElement, h.mount, 'painted content gets the normal mount focus');
    exposed = true;
    assert.deepEqual(dispatch('mousemove'), blocked);
    assert.deepEqual(dispatch('mouseup'), blocked);
    assert.deepEqual(dispatch('click', 0), allowed, 'keyboard action between pointer events');
    assert.deepEqual(dispatch('click'), blocked);
    assert.deepEqual(h.interrupts.map(m => Object.keys(m)[0]), ['MouseDown', 'MouseMove', 'MouseUp', 'Click']);
    assert.deepEqual(dispatch('mousedown'), allowed);
    exposed = false;
    assert.deepEqual(dispatch('mousemove'), allowed, 'an admitted native drag keeps tracking');
    assert.deepEqual(dispatch('mouseup'), allowed);
    exposed = true;
    assert.deepEqual(dispatch('click'), allowed, 'a fresh outside click still operates the control');
    h.dispose();
});

test('a covered touch cannot activate a newly exposed native control through compatibility mouse events', () => {
    let exposed = false;
    const h = harness(undefined, () => exposed);
    h.mount.closest = s => s === '.native-leaf[pax_id]' ? {getAttribute: () => '42'} : null;
    const finger = {identifier: 1, clientX: 120, clientY: 80};
    const base = h.event(h.mount);
    h.mount.send('touchstart', {...base, touches: [finger], changedTouches: [finger]});
    exposed = true;
    h.mount.send('touchend', {...base, touches: [], changedTouches: [finger]});
    const stopped = [];
    const mouse = (type, fromTouch) => {
        const event = {...base, detail: 1, sourceCapabilities: {firesTouchEvents: fromTouch},
            stopPropagation() { stopped.push(type); }};
        (type === 'mouseup' ? h.window : h.mount).send(type, event);
    };
    // A physical mouse can click the same pixel immediately after a touch.
    for (const type of ['mousedown', 'mouseup', 'click']) mouse(type, false);
    assert.deepEqual(stopped, []);
    for (const type of ['mousedown', 'mouseup', 'click']) mouse(type, true);
    assert.deepEqual(stopped, ['mousedown', 'mouseup', 'click']);
    assert.equal(h.interrupts.filter(m => m.Tap).length, 1);
    assert.equal(h.interrupts.filter(m => m.Click).length, 1);
    h.dispose();
});

test('a native control tap delivers one pointer activation and retains its browser action', () => {
    const h = harness();
    const control = h.outside;
    control.closest = s => s === '.native-leaf[pax_id]' ? {getAttribute: () => '42'} : null;
    const touch = {identifier: 5, clientX: 120, clientY: 80};
    const event = {...h.event(control), changedTouches: [touch],
        preventDefault() { assert.fail('native action was cancelled'); }};
    h.mount.send('touchstart', {...event, touches: [touch]});
    h.mount.send('touchend', {...event, touches: []});
    h.mount.send('click', {...event, detail: 1, sourceCapabilities: {firesTouchEvents: true}});
    assert.deepEqual(h.interrupts.map(m => Object.keys(m)[0]), ['TouchStart', 'TouchEnd', 'Tap']);
    h.dispose();
});

test('a touch cannot activate the next control at the same point during a route handoff', () => {
    for (const detached of [false, true]) {
        const h = harness();
        const field = id => {
            const button = new h.Element();
            button.closest = s => s === '.native-leaf[pax_id]' ? {getAttribute: () => id} : null;
            return button;
        };
        const old = field('11'), next = field('24');
        let connected = true;
        h.mount.contains = el => el === next || (connected && el === old);
        const point = {identifier: 7, clientX: 120, clientY: 80};
        const finger = {...h.event(old), changedTouches: [point]};
        h.mount.send('touchstart', {...finger, touches: [point]});
        connected = !detached;
        // An unparented element receives touchend outside mount's capture path.
        let cancelled = false;
        (detached ? old : h.mount).send('touchend', {...finger, type: 'touchend', touches: [], preventDefault() { cancelled = true; }});
        assert.equal(cancelled, detached);
        assert.equal(old.listenerCount(), 0);
        const stopped = [];
        const compatibility = (type, detail = 1) => (type === 'mouseup' ? h.window : h.mount).send(type, {
            ...h.event(next), detail, stopPropagation() { stopped.push(type); }
        });
        compatibility('click', 0);
        assert.deepEqual(stopped, [], 'keyboard activation still works');
        for (const type of ['mousedown', 'mouseup', 'click']) compatibility(type);
        assert.deepEqual(stopped, ['mousedown', 'mouseup', 'click']);
        assert.deepEqual(h.interrupts.map(m => Object.keys(m)[0]),
            detached ? ['TouchStart', 'TouchCancel'] : ['TouchStart', 'TouchEnd', 'Tap']);
        h.mount.send('pointerdown', {...h.event(next), pointerType: 'mouse'});
        for (const type of ['mousedown', 'mouseup', 'click']) compatibility(type);
        assert.equal(stopped.length, 3);
        assert.deepEqual(h.interrupts.slice(-3).map(m => Object.keys(m)[0]), ['MouseDown', 'MouseUp', 'Click']);
        h.mount.send('touchstart', {...finger, touches: [point]});
        h.dispose();
        assert.equal(old.listenerCount(), 0);
    }
});

test('only the last contact on a detached target releases its cancellation listeners', () => {
    const h = harness();
    const finger = id => ({identifier: id, clientX: 120, clientY: 80, target: h.outside});
    const a = finger(7), b = finger(8);
    const contact = (type, touches, changedTouches) =>
        ({...h.event(h.outside), type, touches, changedTouches});
    h.mount.send('touchstart', contact('touchstart', [a], [a]));
    h.mount.send('touchstart', contact('touchstart', [a, b], [b]));
    assert.equal(h.outside.listenerCount(), 2);
    h.outside.send('touchcancel', contact('touchcancel', [b], [a]));
    assert.equal(h.outside.listenerCount(), 2);
    h.outside.send('touchend', contact('touchend', [], [b]));
    assert.equal(h.outside.listenerCount(), 0);
    assert.deepEqual(h.interrupts.slice(2).map(m => m.TouchCancel.touches[0].identifier), [7, 8]);
    h.mount.send('touchstart', contact('touchstart', [a], [a]));
    h.mount.send('touchend', contact('touchend', [], [a]));
    assert.ok(h.interrupts.at(-1).Tap, 'a new tap may immediately reuse the contact');
    assert.equal(h.outside.listenerCount(), 0);
    h.dispose();
});

test('tapping a re-rendered label in the same native button keeps its normal activation', () => {
    const h = harness();
    const label = new h.Element();
    const leaf = {getAttribute: () => '13'};
    h.outside.closest = label.closest = s => s === '.native-leaf[pax_id]' ? leaf : null;
    const point = {identifier: 4, clientX: 120, clientY: 80};
    const touch = {...h.event(label), changedTouches: [point]};
    h.mount.send('touchstart', {...touch, touches: [point]});
    h.mount.send('touchend', {...touch, touches: []});
    let blocked = false;
    h.mount.send('click', {...h.event(h.outside), detail: 1, pointerType: 'touch',
        preventDefault() { blocked = true; }});
    assert.equal(blocked, false);
    assert.deepEqual(h.interrupts.map(m => Object.keys(m)[0]), ['TouchStart', 'TouchEnd', 'Tap']);
    h.dispose();
});

test('a mouse-labelled compatibility click after a Safari tap activates the link only once', () => {
    const navigations = [];
    const h = harness(undefined, () => true, {navigate: messages => navigations.push(...messages)});
    h.response.navigation = [{Navigate: {url: '/gallery', target: 'new'}}];
    const touch = {identifier: 4, clientX: 120, clientY: 80};
    const event = {...h.event(h.mount), isTrusted: true, changedTouches: [touch]};
    const tap = () => {
        h.mount.send('pointerdown', {...event, pointerType: 'touch'});
        h.mount.send('touchstart', {...event, touches: [touch]});
        h.mount.send('touchend', {...event, touches: []});
    };
    tap();
    assert.equal(navigations.length, 1, 'navigation is delivered in the touchend handler');
    const mouse = {...event, detail: 1, pointerType: 'mouse'};
    h.mount.send('click', mouse);
    assert.equal(h.interrupts.filter(m => m.Click).length, 0);
    tap();
    h.mount.send('pointerdown', mouse);
    h.mount.send('click', mouse);
    assert.equal(h.interrupts.filter(m => m.Click).length, 1, 'a real mouse press at the same pixel still works');
    assert.equal(navigations.length, 3);
    h.dispose();
});
