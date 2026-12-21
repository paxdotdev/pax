import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';
import {transformSync} from 'esbuild';

class Element {
    attributes = new Map();
    style = {};
    dataset = {};
    setAttribute(key, value) { this.attributes.set(key, value); }
    getAttribute(key) { return this.attributes.get(key) ?? null; }
    hasAttribute(key) { return this.attributes.has(key); }
    removeAttribute(key) { this.attributes.delete(key); }
    appendChild(child) { this.firstChild = child; }
    remove() { this.removed = true; }
}

// Explicit completion lets tests deliver metadata and decoder events between
// arbitrary batches of Pax updates, independently of machine or timer speed.
class Video extends Element {
    paused = true;
    autoplay = false;
    readyState = 0;
    seeking = false;
    plays = 0;
    loads = 0;
    sources = [];
    seeks = [];
    setAttribute(key, value) {
        super.setAttribute(key, value);
        if (key === 'src') {
            this.readyState = 0;
            this.seeking = false;
            this.sources.push({url: value, inline: this.playsInline, muted: this.muted});
        }
    }
    metadata(seconds) {
        this.duration = seconds;
        this.readyState = 1;
        this.ondurationchange?.();
        this.onloadedmetadata?.();
    }
    set currentTime(seconds) {
        assert.ok(this.readyState && !this.seeking && Number.isFinite(seconds));
        this.seeking = true;
        this.seeks.push(seconds);
    }
    finishSeek() { this.seeking = false; this.onseeked?.(); }
    play() { this.plays++; this.paused = false; this.onplay?.(); return Promise.resolve(); }
    pause() { this.paused = true; }
    load() { this.loads++; this.readyState = 0; this.seeking = false; }
}

const modules = {
    '../pools/supported-objects': {DIV: 'div', RENDER_LAYER_MANAGER: 'layers'},
    '../utils/constants': {NATIVE_LEAF_CLASS: 'native-leaf'},
};
function load(name) {
    const module = {exports: {}};
    const source = readFileSync(new URL(`../src/classes/${name}.ts`, import.meta.url), 'utf8');
    vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code, {
        module, exports: module.exports, require: key => modules[key] ?? {},
        ResizeObserver: class { disconnect() {} },
        document: {createElement(tag) { assert.equal(tag, 'video'); return new Video(); }},
    });
    return module.exports;
}
for (const name of ['../utils/helpers', './native-placement', './render-layer-context', './native-video']) {
    modules[name] = load(name);
}
const {NativeElementPool} = load('./native-element-pool');
function harness() {
    const layers = {
        addElement(leaf, frame, layer) { this.placement = [leaf, frame, layer]; },
        removeElementMask(leaf, id) { this.released = [leaf, id]; },
        updateMediaMaskTransform(leaf, transform) { this.maskTransform = [leaf, transform]; },
        disposeMaskImages() {},
    };
    const pool = new NativeElementPool({getFromPool: key => key === 'layers' ? layers : new Element()});
    pool.nativeVideoCreate({id: 0, parentFrame: 3, renderLayerId: 1});
    const leaf = pool.admissionNode(0);
    return {pool, leaf, layers, video: leaf.firstChild, update: patch => pool.nativeVideoUpdate({id: 0, ...patch})};
}

test('native video shares native placement and changes playback without recreating media', () => {
    const {leaf, layers, video, update} = harness();
    assert.deepEqual(layers.placement, [leaf, 3, 1]);
    assert.equal(leaf.getAttribute('pax_id'), '0');
    assert.equal(leaf.getAttribute('class'), 'native-leaf');
    assert.equal(leaf.style.pointerEvents, 'none');
    update({url: 'assets/clip.mp4', poster: 'assets/cover.jpg', muted: true, autoplay: true, looping: true,
        fit: 'cover', size_x: 320, size_y: 180, transform: [1, 0, 0, 1, 8, 9], opacity: 0.5, z_index: 4});
    assert.deepEqual(video.sources, [{url: 'assets/clip.mp4', inline: true, muted: true}]);
    assert.equal(video.getAttribute('poster'), 'assets/cover.jpg');
    assert.ok(video.defaultMuted && video.autoplay && video.loop && !video.paused);
    assert.equal(video.style.objectFit, 'cover');
    assert.deepEqual([video.style.width, video.style.height], ['320px', '180px']);
    assert.match(leaf.style.transform, /matrix3d/);
    assert.deepEqual(layers.maskTransform, [leaf, [1, 0, 0, 1, 8, 9]]);
    assert.deepEqual([leaf.style.opacity, leaf.style.zIndex], ['0.5', '4']);
    video.pause();
    update({url: 'assets/clip.mp4', parent_frame: null, controls: true, fit: 'fill', poster: '', muted: false});
    assert.deepEqual(layers.placement, [leaf, undefined, 0]);
    assert.equal(video.hasAttribute('poster'), false);
    assert.equal(video.style.objectFit, 'fill');
    assert.ok(video.controls && !video.muted && !video.defaultMuted);
    assert.equal(leaf.style.pointerEvents, 'auto');
    assert.equal(video.sources.length, 1);
    assert.equal(video.plays, 1, 'unrelated patches preserve a user pause');
    update({controls: false, autoplay: false});
    assert.equal(leaf.style.pointerEvents, 'none');
});

test('native images forward their own transform to the same mask path as video', () => {
    const {pool, layers, update} = harness();
    pool.nativeImageCreate({id: 1, parentFrame: 3, renderLayerId: 1});
    const image = pool.admissionNode(1);
    update({transform: [1, 0, 0, 1, 0, 0]});
    const transform = [0.12, -0.04, 0.06, 0.22, 15, 30];
    pool.nativeImageUpdate({id: 1, transform});
    assert.deepEqual(layers.maskTransform, [image, transform]);
    pool.nativeImageUpdate({id: 1, url: 'wallpaper.svg'});
    assert.deepEqual(layers.maskTransform, [image, transform]);
});

test('a blocked autoplay attempt leaves controls available and never retries on layout changes', async () => {
    const {leaf, video, update} = harness();
    let attempts = 0;
    video.play = () => {
        attempts++;
        return Promise.reject(new DOMException('User activation required', 'NotAllowedError'));
    };
    update({url: 'clip.mp4', controls: true, autoplay: true});
    await new Promise(resolve => setImmediate(resolve));
    update({size_y: 90, z_index: 1});
    assert.equal(attempts, 1);
    assert.ok(video.paused && video.controls);
    assert.equal(leaf.style.pointerEvents, 'auto');
});

test('scrubbing coalesces seeks through metadata, reversals, and duration changes', () => {
    const {leaf, video, update} = harness();
    update({url: 'clip.mp4', controls: true, looping: true, autoplay: true, time: 1});
    update({time: 0});
    assert.deepEqual(video.seeks, []);
    assert.equal(video.plays, 0);
    assert.ok(video.paused && !video.controls && !video.autoplay && !video.loop);
    assert.equal(leaf.style.pointerEvents, 'none');
    video.metadata(5);
    assert.deepEqual(video.seeks, [0]);
    for (let i = 0; i < 1000; i++) update({time: i / 250});
    update({time: 1.25});
    assert.deepEqual(video.seeks, [0], 'let the first frame finish decoding');
    video.finishSeek();
    assert.deepEqual(video.seeks, [0, 1.25]);
    update({time: 9});
    video.finishSeek();
    assert.deepEqual(video.seeks, [0, 1.25, 5]);
    video.duration = 12;
    video.ondurationchange();
    video.finishSeek();
    video.finishSeek();
    assert.deepEqual(video.seeks, [0, 1.25, 5, 9]);
    assert.equal(video.sources.length, 1);
    update({time: -1});
    assert.ok(!video.paused && video.controls && video.autoplay && video.loop);
    assert.equal(leaf.style.pointerEvents, 'auto');
    update({time: 0});
    assert.ok(video.paused);
    assert.equal(video.seeks.at(-1), 0);
});

test('source replacement reapplies the target and clearing cancels loading', () => {
    const {video, update} = harness();
    update({url: 'first.mp4', time: 2});
    video.metadata(4);
    update({url: 'second.mp4'});
    assert.deepEqual(video.seeks, [2]);
    video.metadata(4);
    assert.deepEqual(video.seeks, [2, 2]);
    update({url: ''});
    assert.equal(video.hasAttribute('src'), false);
    assert.equal(video.loads, 1);
    assert.ok(video.paused);
});

for (const close of ['delete', 'host disposal']) test(`${close} releases video and pending seeks`, () => {
    const {pool, layers, leaf, video, update} = harness();
    update({url: 'clip.mp4', poster: 'cover.jpg', autoplay: true});
    video.metadata(10);
    if (close === 'delete') {
        pool.nativeVideoDelete(0);
        assert.deepEqual(layers.released, [leaf, 0]);
        assert.ok(leaf.removed);
    } else {
        update({time: 1});
        update({time: 3});
        pool.dispose();
    }
    assert.equal(pool.admissionNode(0), undefined);
    assert.ok(video.paused && !video.hasAttribute('src') && !video.hasAttribute('poster'));
    assert.equal(video.loads, 1);
    assert.ok(!video.onseeked && !video.onloadedmetadata && !video.ondurationchange && !video.onplay);
});
