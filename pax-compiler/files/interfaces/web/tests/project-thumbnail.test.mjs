import {test} from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';
import {transformSync} from 'esbuild';

test('a visible project thumbnail draws the presented canvas directly at thumbnail size', async () => {
    class Element {
        classList = {contains: () => false};
        getBoundingClientRect() {
            return {left: 0, top: 0, right: 1280, bottom: 720, width: 1280, height: 720};
        }
    }
    class Canvas extends Element {
        dataset = {layerId: '4'};
        width = 2560;
        height = 1440;
        closest() { return null; }
    }
    const mount = new Element();
    mount.clientWidth = 1280;
    mount.clientHeight = 720;
    const displayed = new Canvas();
    displayed.parentElement = mount;
    mount.querySelectorAll = selector => selector === 'canvas.layer' ? [displayed] : [];

    const draws = [];
    const context = {
        save() {}, restore() {}, beginPath() {}, rect() {}, clip() {},
        drawImage(...args) { draws.push(args); },
        getImageData(_x, _y, width, height) { return {data: new Uint8ClampedArray(width * height * 4)}; },
    };
    const module = {exports: {}};
    const source = readFileSync(new URL('../src/classes/native-element-pool.ts', import.meta.url), 'utf8');
    vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code, {
        module, exports: module.exports,
        require: name => name.endsWith('/constants') ? {CANVAS_CLASS: 'layer'} : {},
        HTMLElement: Element, HTMLCanvasElement: Canvas,
        window: {getComputedStyle: () => ({})},
        document: {hidden: false, createElement: () => ({getContext: () => context})},
    });
    const pool = Object.create(module.exports.NativeElementPool.prototype);
    pool.layers = {parent: mount};
    let readbacks = 0;
    let response;
    const chassis = {
        request_layer_screenshot() { readbacks++; },
        interrupt(message, pixels) { response = {shot: message.Screenshot.Data, length: pixels.length}; },
    };
    await pool.screenshot({id: 42, scale: 0.25, thumbnail: true}, chassis);

    assert.equal(readbacks, 0);
    assert.deepEqual(draws, [[displayed, 0, 0, 2560, 1440, 0, 0, 320, 180]]);
    assert.equal(response.shot.id, 42);
    assert.equal(response.length, 320 * 180 * 4);
});
