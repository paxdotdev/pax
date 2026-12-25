import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';
import {transformSync} from 'esbuild';
function load(name, context) {
    const module = {exports: {}};
    vm.runInNewContext(transformSync(readFileSync(new URL(`../src/classes/${name}.ts`, import.meta.url), 'utf8'), {loader: 'ts', format: 'cjs'}).code, {...context, module, exports: module.exports});
    return module.exports;
}
const {InitialTextPresentation} = load('initial-text-presentation', {});
const helpers = load('../utils/helpers', {require: () => ({})});
const placement = load('native-placement', {require: () => helpers});
const font = ready => {const load = () => ready; return {getTextLoader: () => load, applyFontToDiv() {}};};
const drain = async () => { for (let i = 0; i < 6; ++i) await Promise.resolve(); };
function harness() {
    let callback;
    const observed = new Set(), messages = [], leaves = [], focused = [];
    let flushes = 0;
    const makeDiv = () => ({style: {width: '', height: '', transform: '', setProperty(k,v) {this[k]=v;}}, dataset: {}, attrs: {}, isConnected: true,
        setAttribute(k,v) {this.attrs[k]=v;}, getAttribute(k) {return this.attrs[k];}, hasAttribute(k) {return k in this.attrs;},
        addEventListener() {}, appendChild(n) {this.firstChild=n;}, focus() {focused.push(this);},
        textContent: "Example", set innerText(value) { this.textContent = value; },
        querySelectorAll() {return this.hasLinks ? [{textContent: "Link"}] : [];},
        querySelector() {return this.hasLinks ? {} : null;},
        parentElement: {removeChild(n) {n.isConnected=false;}},
    });
    const layers = {removeElementMask() {}, addElement(leaf) {leaves.push(leaf);}};
    const {NativeElementPool} = load('native-element-pool', {
        require: name => name.endsWith('initial-text-presentation') ? {InitialTextPresentation}
            : name.endsWith('native-placement') ? placement : name.endsWith('utils/helpers') ? helpers
            : name.endsWith('supported-objects') ? {DIV: 'div', RENDER_LAYER_MANAGER: 'layers'} : {},
        console, setTimeout, queueMicrotask,
        window: {removeEventListener() {}, getSelection: () => ({removeAllRanges() {}, addRange() {}})},
        document: {createRange: () => ({selectNodeContents() {}})},
        ResizeObserver: class {
            constructor(cb) {callback=cb;}
            observe(n) {observed.add(n);}
            unobserve(n) {observed.delete(n);}
            disconnect() {observed.clear();}
        },
    });
    const pool = new NativeElementPool({getFromPool: kind => kind === 'layers' ? layers : makeDiv()});
    pool.chassis = {interrupt: m => messages.push(JSON.parse(JSON.stringify(m)))};
    pool.postAsyncInterruptFlush = () => ++flushes;
    pool.applyLeafPlacement = () => {};
    pool.textCreate({id: 1, renderLayerId: 0});
    return {pool, leaves, leaf: leaves[0], observed, messages, focused,
        measureLeaf: (n,width,height) => callback([{target:leaves[n],contentRect:{width,height}}]),
        measure: (width=100,height=20) => callback([{target: leaves[0], contentRect: {width,height}}]),
        flushes: () => flushes};
}

test('placement-only patches retain local text without traversing content or loading fonts', () => {
    const h = harness();
    h.leaf.firstChild.querySelectorAll = () => { throw new Error('placement traversed text'); };
    const transform = [1, 0, 0, 1, 20, 30];
    const packed = helpers.packAffineCoeffsIntoMatrix3DString(transform);
    h.pool.textUpdate({id: 1, transform_scroller: 42, transform});
    assert.equal(h.leaf.dataset.textTransformScroller, '42');
    assert.equal(h.leaf.style.transform, packed);
    h.pool.textUpdate({id: 1, transform});
    assert.equal(h.leaf.style.transform, packed, 'an omitted owner retains its chart');
    h.pool.textUpdate({id: 1, transform_scroller: null, transform});
    assert.equal(h.leaf.dataset.textTransformScroller, undefined);
    assert.equal(h.leaf.style.transform, placement.nativeWorldTransform(transform));
});

test('pooled text patches distinguish unchanged, local and world placement', () => {
    const {TextUpdatePatch} = load('messages/text-update-patch', {require: () => ({})});
    const patch = new TextUpdatePatch({returnToPool() {}});
    patch.fromPatch({id: 1, transform_scroller: 42}, new Set());
    assert.equal(patch.transform_scroller, 42);
    patch.cleanUp();
    patch.fromPatch({id: 2}, new Set());
    assert.equal(patch.transform_scroller, undefined);
    patch.fromPatch({id: 2, transform_scroller: null}, new Set());
    assert.equal(patch.transform_scroller, null);
});

test('a late measurement cannot reach a freed chassis if another disposer throws', async () => {
    const h = harness();
    h.pool.textUpdate({id:1, size_x:100, size_y:-1, style:{font:font(Promise.resolve())}});
    h.measure();
    assert.equal(h.messages.length, 1);
    assert.ok(h.observed.has(h.leaf));
    let traceStopped = false;
    h.pool.surfaceTrace = {dispose() {traceStopped = true;}};
    h.pool.pageScrollActivityListenersInstalled = true;
    h.pool.layers.disposeMaskImages = () => { throw new Error('mask disposal failed'); };
    assert.throws(() => h.pool.dispose(), /mask disposal failed/);
    assert.ok(traceStopped);
    assert.equal(h.pool.pageScrollActivityListenersInstalled, false);
    // The host proceeds to chassis.free() even after an error in a disposer.
    h.measure(100, 30);
    await drain();
    assert.equal(h.messages.length, 1);
    assert.equal(h.observed.size, 0);
    assert.equal(h.flushes(), 0);
});

test('fallback metrics size hidden layout and loaded metrics acknowledge the request', async () => {
    const h=harness(); let resolve;
    const ready = new Promise(r=>resolve=r);
    const patch={id:1, size_x:100, size_y:-1, measure_generation:7, style:{font:font(ready)}};
    h.pool.textUpdate(patch);
    patch.id=999; // Production patch instances are returned to their object pool.
    h.measure(); h.pool.finishTextFrame();
    assert.deepEqual(h.messages,[{ChassisResizeRequestCollection:[{id:1,width:100,height:20}]}]);
    assert.equal(h.leaf.style.visibility,'hidden');
    resolve(); await drain();
    assert.equal(h.flushes(),2, 'font completion still addresses original node after patch reuse');
    h.pool.finishTextFrame(); h.pool.finishTextFrame();
    assert.equal(h.leaf.style.visibility,'hidden', 'fallback metrics cannot release the font gate');
    h.measure(100,24);
    assert.deepEqual(h.messages[1],{TextMeasurementResponse:{id:1,generation:7,width:100,height:24}});
    h.pool.finishTextFrame(); assert.equal(h.leaf.style.visibility,'hidden');
    h.pool.finishTextFrame(); assert.equal(h.leaf.style.visibility,'');
    h.measure(100,28);
    assert.deepEqual(h.messages[2],{ChassisResizeRequestCollection:[{id:1,width:100,height:28}]});
});

test('measured text gets one feedback opportunity per frame in either phase', () => {
    for (const parked of [true, false]) {
        const h = harness();
        h.pool.textUpdate({id: 1, size_x: 100, size_y: -1, content: 'Paragraph', measure_generation: 1});
        h.measure(100, 20);
        if (parked) h.leaf.setAttribute('data-pax-group-parked', '');
        assert.equal(h.pool.finishTextFrame('parked'), undefined);
        h.pool.finishTextFrame('remaining');
        assert.equal(h.leaf.style.visibility, 'hidden');
        const released = h.pool.finishTextFrame('parked');
        assert.deepEqual(Array.from(released ?? []), parked ? [1] : []);
        assert.equal(h.leaf.style.visibility, parked ? '' : 'hidden');
        h.pool.finishTextFrame('remaining');
        assert.equal(h.leaf.style.visibility, '');
        assert.equal(h.leaf.hasAttribute('data-pax-group-parked'), parked, 'publication owns group visibility');
    }
});

test('a parked two-axis text releases on its first pass with the current content and font', async () => {
    const h = harness();
    h.leaf.setAttribute('data-pax-group-parked', '');
    const loads = [];
    const loader = () => new Promise(resolve => loads.push(resolve));
    const style = {font: {getTextLoader: () => loader, applyFontToDiv() {}}};
    h.pool.textUpdate({id: 1, size_x: 100, size_y: 20, content: 'First', style});
    h.pool.textUpdate({id: 1, content: 'Replacement'});
    loads[0](); await drain();
    assert.equal(h.pool.finishTextFrame('parked'), undefined);
    loads[1](); await drain();
    assert.deepEqual(Array.from(h.pool.finishTextFrame('parked')), [1]);
    assert.equal(h.leaf.hasAttribute('data-pax-group-parked'), true);
    assert.equal(h.pool.firstContentState(1), 'ready');
});

test('a fixed text changed to autosize before opening waits for measurement and parent feedback', () => {
    const h = harness();
    h.leaf.setAttribute('data-pax-group-parked', '');
    h.pool.textUpdate({id: 1, size_x: 100, size_y: 20, content: 'Reflow'});
    h.pool.textUpdate({id: 1, size_y: -1, measure_generation: 8});
    assert.equal(h.pool.finishTextFrame('parked'), undefined);
    h.measure(100, 42);
    assert.equal(h.pool.finishTextFrame('parked'), undefined);
    assert.deepEqual(Array.from(h.pool.finishTextFrame('parked')), [1]);
});

test('switching back to fixed dimensions cancels a font remeasurement without an engine generation', async () => {
    const h = harness();
    h.leaf.setAttribute('data-pax-group-parked', '');
    h.pool.textUpdate({id: 1, size_x: 100, size_y: -1, content: 'Label', measure_generation: 1});
    h.measure(100, 24);
    let loaded;
    h.pool.textUpdate({id: 1, style: {font: font(new Promise(resolve => { loaded = resolve; }))}});
    loaded(); await drain();
    assert.equal(h.pool.startupTextReady(), false);
    h.pool.textUpdate({id: 1, size_y: 24});
    assert.deepEqual(Array.from(h.pool.finishTextFrame('parked') ?? []), [1]);
    assert.equal(h.observed.has(h.leaf), false);
});

test('a waiting textbox honors the latest focus request and control at admission', () => {
    for (const requested of [false, true]) {
        const h = harness();
        h.leaf.setAttribute('data-pax-group-parked', '');
        h.pool.textboxUpdate({id: 1, focus_on_mount: true});
        h.pool.admitFocus(1);
        assert.equal(h.focused.length, 0);
        // Switching between a single-line field and a text area replaces the
        // input while preserving its leaf and, unless withdrawn, its request.
        const replacement = {focus() {h.focused.push(this);}};
        h.leaf.firstChild = replacement;
        if (!requested) h.pool.textboxUpdate({id: 1, focus_on_mount: false});
        delete h.leaf.attrs['data-pax-group-parked'];
        h.pool.admitFocus(1);
        assert.deepEqual(h.focused, requested ? [replacement] : []);
    }
});

test('parked editable text measures after draw and focuses only at publication', () => {
    const h = harness();
    h.leaf.setAttribute('data-pax-group-parked', '');
    h.pool.textUpdate({id: 1, size_x: 100, size_y: 20, content: 'Edit', editable: true});
    h.pool.finishTextFrame('parked');
    h.pool.finishTextFrame('remaining');
    h.pool.finishTextFrame('parked');
    assert.equal(h.focused.length, 0);
    h.pool.finishTextFrame('remaining');
    assert.equal(h.focused.length, 0);
    delete h.leaf.attrs['data-pax-group-parked'];
    h.pool.admitFocus(1);
    h.pool.admitFocus(1);
    assert.deepEqual(h.focused, [h.leaf.firstChild]);
});

test('editable initial text focuses only after becoming visible', () => {
    const h=harness();
    h.pool.textUpdate({id:1, size_x:100, size_y:20, editable:true});
    assert.equal(h.focused.length,0);
    h.pool.finishTextFrame(); h.pool.finishTextFrame();
    assert.equal(h.leaf.style.visibility,'');
    assert.equal(h.focused[0],h.leaf.firstChild);
});

test('deleted text ignores late font completion and measurement delivery', async () => {
    const h=harness(); let resolve;
    const ready = new Promise(r=>resolve=r);
    h.pool.textUpdate({id:1, size_x:100, size_y:-1, measure_generation:1, style:{font:font(ready)}});
    h.pool.textDelete(1);
    resolve(); await drain(); h.measure(); h.pool.finishTextFrame();
    assert.equal(h.observed.size,0);
    assert.equal(h.messages.length,0);
    assert.equal(h.pool.pendingTextPresentation.size,0);
});

test('a burst of font readiness notifications requests one engine frame', async () => {
    const h=harness();
    for(let i=0;i<1365;i++) h.pool.requestTextFrame();
    assert.equal(h.flushes(),0);
    await drain();
    assert.equal(h.flushes(),1);
});


test('independent link-style and content patches preserve Markdown and the latest link style', () => {
    const h = harness(), child = h.leaf.firstChild;
    const markup = '<pre data-pax-code-markup="example-host" ><a href="/">Link</a></pre>';
    const red = {fill: {Rgba: [1, 0, 0, 1]}, font_size: 14};
    const blue = {fill: {Rgba: [0, 0, 1, 1]}, font_size: 18};
    let renders = 0;
    Object.defineProperty(child, 'innerHTML', {set() { renders++; }});
    h.pool.textUpdate({id: 1, markdown: true, content: markup, style_link: red});
    h.pool.textUpdate({id: 1, style_link: blue});
    assert.equal(renders, 1, 'restyling must not replace anchors or their selection');
    h.pool.textUpdate({id: 1, markdown: true, content: markup + '!'});
    assert.equal(renders, 2);
    assert.equal(child.style['--pax-link-color'], 'rgba(0,0,255,1)');
    assert.equal(child.style['--pax-link-size'], '18px', 'new anchors inherit the latest values');
    assert.equal(child.style.fontSize, undefined, 'link size must not change the paragraph');
});

test('a partial main-style update still waits for the existing link font', async () => {
    const h=harness(); let resolve;
    h.leaf.firstChild.hasLinks=true;
    const main = font(Promise.resolve());
    const link = font(new Promise(r=>resolve=r));
    h.pool.textUpdate({id:1,size_x:100,size_y:20,style:{font:main},style_link:{font:link}});
    h.pool.textUpdate({id:1,style:{font:main,font_size:22}});
    await drain(); h.pool.finishTextFrame(); h.pool.finishTextFrame();
    assert.equal(h.leaf.style.visibility,'hidden');
    resolve(); await drain(); h.pool.finishTextFrame(); h.pool.finishTextFrame();
    assert.equal(h.leaf.style.visibility,'');
});


test('plain text does not wait for an unused link font', async () => {
    const h=harness();
    const main = font(Promise.resolve());
    const link = font(new Promise(() => {}));
    h.pool.textUpdate({id:1,size_x:100,size_y:20,style:{font:main},style_link:{font:link}});
    await drain(); h.pool.finishTextFrame(); h.pool.finishTextFrame();
    assert.equal(h.leaf.style.visibility,'');
});

test('startup waits for the latest measurement, then reveals without extra application ticks', async () => {
    const h = harness(); let resolve;
    const ready = new Promise(r => resolve = r);
    h.pool.textUpdate({id:1,size_x:100,size_y:-1,measure_generation:1,style:{font:font(ready)}});
    h.measure();
    assert.equal(h.pool.startupTextReady(), false);
    resolve(); await drain();
    assert.equal(h.pool.startupTextReady(), false, 'loaded font needs a fresh measurement');
    h.measure();
    assert.equal(h.pool.startupTextReady(), true);
    h.pool.textUpdate({id:1,size_x:120,measure_generation:2});
    assert.equal(h.pool.startupTextReady(), false, 'resize invalidates previously ready text');
    h.measure(120,20);
    assert.equal(h.pool.startupTextReady(), true);
    h.pool.finishTextFrame('startup-settled');
    assert.equal(h.leaf.style.visibility, '');
    assert.equal(h.pool.pendingTextPresentation.size, 0);
});

test('previewed text still holds startup open for a new measurement generation', async () => {
    const h = harness();
    h.pool.textUpdate({id:1,size_x:100,size_y:-1,measure_generation:1});
    h.measure(); await drain();
    h.pool.finishTextFrame(); h.pool.finishTextFrame();
    assert.equal(h.leaf.style.visibility, '');
    assert.equal(h.pool.pendingTextPresentation.size, 0);
    h.pool.textUpdate({id:1,size_x:120,measure_generation:2});
    assert.equal(h.pool.startupTextReady(), false);
    h.measure(120,20);
    assert.equal(h.pool.startupTextReady(), true);
});

test('an already available font leaves the first autosize measurement outstanding', () => {
    const h = harness();
    h.leaf.firstChild.textContent = 'Measured paragraph';
    h.pool.textUpdate({id: 1, size_x: 100, size_y: -1, measure_generation: 7, style: {font: font(undefined)}});
    assert.equal(h.pool.startupTextReady(), false);
    h.pool.finishTextFrame('startup-settled');
    assert.equal(h.leaf.style.visibility, 'hidden');
    h.measure(100, 38);
    assert.deepEqual(h.messages.at(-1), {TextMeasurementResponse: {id: 1, generation: 7, width: 100, height: 38}});
    assert.equal(h.pool.startupTextReady(), true);
});


test('content changes load the new unicode subset and ignore stale readiness', async () => {
    const h = harness(), requests = [], completions = [];
    const load = text => { requests.push(text); return new Promise(resolve => completions.push(resolve)); };
    const style = {font: {getTextLoader: () => load, applyFontToDiv() {}}};
    h.leaf.firstChild.textContent = 'Latin';
    h.pool.textUpdate({id: 1, size_x: 100, size_y: 20, style});
    h.leaf.firstChild.textContent = 'Ж';
    h.pool.textUpdate({id: 1, content: 'Ж'});
    completions[0](); await drain();
    assert.equal(h.pool.startupTextReady(), false);
    completions[1](); await drain();
    assert.equal(h.pool.startupTextReady(), true);
    h.pool.textUpdate({id: 1, style});
    assert.deepEqual(requests, ['Latin', 'Ж'], 'unchanged content/style does not reset readiness');
});

test('fixed text can first paint in the publication that applies its placement and current font', async () => {
    const h = harness();
    const revision = h.pool.textFeedbackRevision;
    let resolveFont;
    h.pool.textUpdate({id: 1, content: 'Title', size_x: 310, size_y: 58,
        style: {font: font(new Promise(resolve => { resolveFont = resolve; }))}});
    h.pool.publishInitialText(revision);
    assert.equal(h.leaf.style.visibility, 'hidden');
    h.pool.textUpdate({id: 1, transform_scroller: 42, transform: [1, 0, 0, 1, 123, 45]});
    h.pool.publishInitialText(revision);
    assert.equal(h.leaf.style.visibility, 'hidden', 'placement alone cannot release a pending font');
    resolveFont();
    await drain();
    assert.equal(h.leaf.style.visibility, 'hidden');
    h.pool.publishInitialText(revision);
    assert.equal(h.leaf.style.visibility, '');
    assert.equal(h.leaf.dataset.textTransformScroller, '42');
});

test('accelerated fixed text requires a complete box, content and a published transform', () => {
    const h = harness(), publish = () => h.pool.publishInitialText(h.pool.textFeedbackRevision);
    h.pool.textUpdate({id: 1, size_x: 120, content: 'Title'});
    publish();
    h.pool.textUpdate({id: 1, transform: [1, 0, 0, 1, 10, 20]});
    publish();
    assert.equal(h.leaf.style.visibility, 'hidden', 'the second dimension is still pending');
    h.pool.textUpdate({id: 1, size_y: 42});
    h.leaf.setAttribute('data-pax-group-parked', '');
    publish();
    assert.equal(h.leaf.style.visibility, 'hidden', 'a parked group owns its first appearance');
    delete h.leaf.attrs['data-pax-group-parked'];
    publish();
    assert.equal(h.leaf.style.visibility, '');
});

test('a preceding intrinsic measurement must be consumed by the scene for accelerated fixed text', () => {
    const h = harness();
    h.pool.textUpdate({id: 1, content: 'Introduction', size_x: 100, size_y: -1, measure_generation: 20});
    h.pool.textCreate({id: 2, renderLayerId: 0});
    h.pool.textUpdate({id: 2, content: 'Title', size_x: 310, size_y: 58, transform: [1, 0, 0, 1, 0, 0]});
    const before = h.pool.textFeedbackRevision;
    h.pool.publishInitialText(before);
    assert.equal(h.leaves[1].style.visibility, 'hidden');
    h.measureLeaf(0, 100, 50);
    h.pool.publishInitialText(before);
    assert.equal(h.leaves[1].style.visibility, 'hidden', 'the old scene predates the measurement');
    h.pool.textUpdate({id: 2, transform: [1, 0, 0, 1, 0, 50]});
    h.pool.publishInitialText(h.pool.textFeedbackRevision);
    assert.equal(h.leaves[1].style.visibility, '');
});

test('a fixed box can receive placement before its content, and deferred focus keeps its ordinary turn', () => {
    const h = harness(), publish = () => h.pool.publishInitialText(h.pool.textFeedbackRevision);
    h.pool.textUpdate({id: 1, size_x: 120, size_y: 42, transform: [1, 0, 0, 1, 10, 20]});
    publish();
    assert.equal(h.leaf.style.visibility, 'hidden');
    h.pool.textUpdate({id: 1, content: 'Edit', editable: true});
    publish();
    assert.equal(h.leaf.style.visibility, 'hidden');
    assert.equal(h.focused.length, 0);
    h.pool.finishTextFrame();
    h.pool.finishTextFrame();
    assert.deepEqual(h.focused, [h.leaf.firstChild]);
});

test('a drawn scene cannot reveal wrapping text while its measured pose is waiting to publish', () => {
    const h = harness();
    h.pool.coherentInitialText = true;
    const before = h.pool.textFeedbackRevision;
    h.pool.textCreate({id: 2, renderLayerId: 0});
    h.pool.textUpdate({id: 1, content: 'First', size_x: 100, size_y: -1, measure_generation: 20});
    h.pool.textUpdate({id: 2, content: 'Next', size_x: 100, size_y: -1, measure_generation: 21});
    h.measureLeaf(1, 100, 38);
    const second = h.pool.textFeedbackRevision;
    h.pool.publishInitialText(before);
    h.pool.finishTextFrame('remaining'); h.pool.finishTextFrame('all');
    h.pool.publishInitialText(second);
    assert.deepEqual(h.leaves.map(n => n.style.visibility), ['hidden', 'hidden']);
    h.measureLeaf(0, 100, 40);
    h.pool.finishTextFrame(); h.pool.finishTextFrame('remaining');
    assert.deepEqual(h.leaves.map(n => n.style.visibility), ['hidden', 'hidden']);
    h.pool.publishInitialText(h.pool.textFeedbackRevision);
    assert.deepEqual(h.leaves.map(n => n.style.visibility), ['', '']);
});

test('an unrelated changing measurement does not prevent a measured leaf from ever appearing', () => {
    const h = harness();
    h.pool.coherentInitialText = true;
    h.pool.textCreate({id: 2, renderLayerId: 0});
    h.pool.textUpdate({id: 1, content: 'Ready', size_x: 100, size_y: -1, measure_generation: 15});
    h.pool.textUpdate({id: 2, content: 'Elsewhere', size_x: 70, size_y: -1, measure_generation: 16});
    h.measureLeaf(0, 100, 24);
    const measured = h.pool.textFeedbackRevision;
    h.pool.publishInitialText(measured);
    assert.equal(h.leaf.style.visibility, 'hidden');
    h.pool.textUpdate({id: 2, size_x: 40, measure_generation: 17});
    h.measureLeaf(1, 40, 100);
    h.pool.publishInitialText(measured);
    assert.deepEqual(h.leaves.map(n => n.style.visibility), ['', 'hidden']);
});

test('new text arriving with a publication cannot hold an already measured title', () => {
    const h = harness();
    h.pool.coherentInitialText = true;
    h.pool.textUpdate({id: 1, content: 'Title', size_x: 100, size_y: -1, measure_generation: 20});
    h.measureLeaf(0, 100, 25);
    const settled = h.pool.textFeedbackRevision;
    h.pool.textCreate({id: 2, renderLayerId: 0});
    h.pool.textUpdate({id: 2, content: 'Next section', size_x: 90, size_y: -1, measure_generation: 21});
    h.pool.publishInitialText(settled);
    assert.deepEqual(h.leaves.map(n => n.style.visibility), ['', 'hidden']);
});

test('a late font in a fixed-size box contributes no intrinsic measurement to title placement', () => {
    const h = harness();
    h.pool.coherentInitialText = true;
    h.pool.textCreate({id: 2, renderLayerId: 0});
    h.pool.textUpdate({id: 2, content: 'Elsewhere', size_x: 100, size_y: 35,
        style: {font: font(new Promise(() => {}))}});
    h.pool.textUpdate({id: 1, content: 'Title', size_x: 100, size_y: -1, measure_generation: 8});
    h.measureLeaf(0, 100, 25);
    h.pool.publishInitialText(h.pool.textFeedbackRevision);
    assert.deepEqual(h.leaves.map(n => n.style.visibility), ['', 'hidden']);
});

test('an intrinsic title remeasured while its scene is held waits for a new pose', () => {
    const h = harness();
    h.pool.coherentInitialText = true;
    h.pool.textUpdate({id: 1, content: 'Title', size_x: 100, size_y: -1, measure_generation: 8});
    h.measureLeaf(0, 100, 25);
    const old = h.pool.textFeedbackRevision;
    h.measureLeaf(0, 100, 50);
    h.pool.publishInitialText(old);
    assert.equal(h.leaf.style.visibility, 'hidden');
    h.pool.publishInitialText(h.pool.textFeedbackRevision);
    assert.equal(h.leaf.style.visibility, '');
});

test('a revised preceding row cannot accelerate the title into a superseded Stacker pose', () => {
    const h = harness();
    h.pool.coherentInitialText = true;
    h.pool.textCreate({id: 2, renderLayerId: 0});
    h.pool.textUpdate({id: 1, content: 'Row', size_x: 100, size_y: -1, measure_generation: 20});
    h.pool.textUpdate({id: 2, content: 'Title', size_x: 100, size_y: -1, measure_generation: 21,
        transform: [1, 0, 0, 1, 0, 40]});
    h.measureLeaf(0, 100, 40);
    h.measureLeaf(1, 100, 24);
    const sealed = h.pool.textFeedbackRevision;
    h.pool.textUpdate({id: 1, size_x: 70, measure_generation: 22});
    h.measureLeaf(0, 70, 80);
    h.pool.publishInitialText(sealed);
    assert.equal(h.leaves[1].style.visibility, 'hidden');
    const moved = [1, 0, 0, 1, 0, 80];
    h.pool.textUpdate({id: 2, transform: moved});
    h.pool.publishInitialText(h.pool.textFeedbackRevision);
    assert.equal(h.leaves[1].style.transform, placement.nativeWorldTransform(moved));
    assert.equal(h.leaves[1].style.visibility, '');
});

test('a renewed intrinsic request invalidates earlier first-paint evidence before the observer runs', () => {
    const h = harness();
    h.pool.coherentInitialText = true;
    h.pool.textCreate({id: 2, renderLayerId: 0});
    h.pool.textUpdate({id: 1, content: 'Row', size_x: 100, size_y: -1, measure_generation: 5});
    h.pool.textUpdate({id: 2, content: 'Title', size_x: 100, size_y: -1, measure_generation: 6});
    h.measureLeaf(0, 100, 20);
    h.measureLeaf(1, 100, 24);
    const sealed = h.pool.textFeedbackRevision;
    h.pool.textUpdate({id: 1, size_x: 42, measure_generation: 7});
    h.pool.publishInitialText(sealed);
    assert.equal(h.leaves[1].style.visibility, 'hidden');
    h.measureLeaf(0, 42, 60);
    h.pool.publishInitialText(h.pool.textFeedbackRevision);
    assert.equal(h.leaves[1].style.visibility, '');
});

test('continuous wrap generations can present their first measured pose', () => {
    const h = harness();
    h.pool.coherentInitialText = true;
    h.pool.textUpdate({id: 1, content: 'Dynamic width', size_x: 100, size_y: -1, measure_generation: 10});
    h.measureLeaf(0, 100, 32);
    const first = h.pool.textFeedbackRevision;
    h.pool.textUpdate({id: 1, size_x: 96, measure_generation: 11});
    h.pool.publishInitialText(first);
    h.measureLeaf(0, 96, 38);
    h.pool.textUpdate({id: 1, size_x: 88, measure_generation: 12});
    h.pool.publishInitialText(h.pool.textFeedbackRevision);
    assert.equal(h.leaf.style.visibility, '');
});
test('font replacement, parked and editable leaves preserve their existing release paths', async () => {
    const h = harness(); let complete;
    h.pool.textUpdate({id: 1, content: 'Wrapped', size_x: 100, size_y: -1, measure_generation: 81});
    h.measure();
    const previous = h.pool.textFeedbackRevision;
    h.pool.textUpdate({id: 1, style: {font: font(new Promise(resolve => complete = resolve))}});
    h.pool.publishInitialText(previous);
    assert.equal(h.leaf.style.visibility, 'hidden');
    complete(); await drain();
    h.pool.publishInitialText(previous);
    assert.equal(h.leaf.style.visibility, 'hidden', 'resolved replacement still needs fresh metrics');
    h.measure(100, 46);
    h.leaf.setAttribute('data-pax-group-parked', '');
    h.pool.publishInitialText(h.pool.textFeedbackRevision);
    assert.equal(h.leaf.style.visibility, 'hidden');
    delete h.leaf.attrs['data-pax-group-parked'];
    h.pool.textUpdate({id: 1, editable: true});
    h.pool.publishInitialText(h.pool.textFeedbackRevision);
    assert.equal(h.leaf.style.visibility, 'hidden');
    assert.equal(h.focused.length, 0);
    h.pool.finishTextFrame(); h.pool.finishTextFrame();
    assert.deepEqual(h.focused, [h.leaf.firstChild]);
});

test('a late font, observer or published receipt cannot expose a replacement that reuses the id', async () => {
    const h = harness(); let oldFont;
    h.pool.coherentInitialText = true;
    h.pool.textUpdate({id: 1, content: 'Old', size_x: 100, size_y: -1, measure_generation: 19});
    h.measureLeaf(0, 100, 25);
    const old = h.pool.textFeedbackRevision;
    h.pool.textUpdate({id: 1, style: {font: font(new Promise(resolve => oldFont = resolve))}});
    h.pool.textDelete(1);
    h.pool.textCreate({id: 1, renderLayerId: 0});
    h.pool.textUpdate({id: 1, content: 'Fresh', size_x: 65, size_y: -1, measure_generation: 38});
    oldFont(); await drain();
    h.measureLeaf(0, 100, 25);
    h.pool.publishInitialText(old);
    assert.deepEqual(h.messages.filter(m => m.TextMeasurementResponse)
        .map(m => m.TextMeasurementResponse.generation), [19]);
    assert.equal(h.leaves[1].style.visibility, 'hidden');
    h.measureLeaf(1, 65, 50);
    h.pool.publishInitialText(old);
    assert.equal(h.leaves[1].style.visibility, 'hidden');
    h.pool.publishInitialText(h.pool.textFeedbackRevision);
    assert.equal(h.leaves[1].style.visibility, '');
});
