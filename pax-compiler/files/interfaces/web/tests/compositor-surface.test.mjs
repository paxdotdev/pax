import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';
import {transformSync} from 'esbuild';

const modules = {
    '../pools/supported-objects': {DIV: 'div', RENDER_LAYER_MANAGER: 'layers'},
    '../utils/constants': {NATIVE_LEAF_CLASS: 'native-leaf'},
};
const navigator = {userAgent: 'Chrome/158'};
for (const name of ['../utils/helpers', './native-placement', './render-layer-context', './compositor-surface', './native-element-pool']) {
    const module = {exports: {}};
    const source = readFileSync(new URL(`../src/classes/${name}.ts`, import.meta.url), 'utf8');
    vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code, {
        module, exports: module.exports, require: key => modules[key] ?? {},
        navigator, CSS: {supports: () => true}, ResizeObserver: class {},
        SVGFEDisplacementMapElement: class {}, SVGFEImageElement: class {},
    });
    modules[name] = module.exports;
}
const {NativeElementPool} = modules['./native-element-pool'];

class Element {
    constructor(ownerDocument) { this.ownerDocument = ownerDocument; }
    style = {setProperty(key, value) { this[key] = value; }};
    attributes = {};
    dataset = {};
    children = [];
    setAttribute(key, value) { this.attributes[key] = value; }
    append(...children) { this.children.push(...children); }
    appendChild(child) { this.append(child); }
    remove() { this.removed = true; }
}

const effect = {blur: 2, saturation: 1.2, tint: [0, 0, 1, 0.5],
    displacement: {width: 2, height: 1, scale: 24, rg: new Uint8Array([0, 255, 127, 128])}};
function harness() {
    const images = [];
    const doc = {
        getElementById: () => null,
        createElementNS: () => new Element(doc),
        createElement: () => ({
            getContext: () => ({
                createImageData: (w, h) => ({data: new Uint8Array(4 * w * h)}),
                putImageData: image => images.push([...image.data]),
            }),
            toDataURL: () => 'data:image/png;base64,field',
        }),
    };
    const layers = {
        addElement(leaf, parent, layer) { this.placement = [leaf, parent, layer]; },
        removeElementMask(leaf, id) { this.cleaned = [leaf, id]; },
    };
    const pool = new NativeElementPool({getFromPool: key => key === 'layers' ? layers : new Element(doc)});
    pool.compositorSurfaceCreate({id: 0, parentFrame: 2, renderLayerId: 1});
    const update = patch => pool.compositorSurfaceUpdate({id: 0, ...patch});
    update({effect, size_x: 100, size_y: 50, corner_radius: 25, opacity: 0.7, z_index: 12});
    return {pool, images, leaf: pool.admissionNode(0), layers, update};
}

test('the backdrop is the noninteractive masked leaf, and transforms reuse its local field', () => {
    const {pool, images, leaf, layers, update} = harness();
    assert.deepEqual(layers.placement, [leaf, 2, 1]);
    assert.equal(leaf.style.pointerEvents, 'none');
    assert.equal(leaf.attributes['aria-hidden'], 'true');
    assert.deepEqual([leaf.style.opacity, leaf.style.zIndex, leaf.style.borderRadius], ['0.7', '12', '25px']);
    assert.equal(leaf.style.backgroundColor, 'rgba(0,0,255,0.5)');
    const [svg] = leaf.children;
    const [filter] = svg.children;
    const [image, map] = filter.children;
    assert.deepEqual(images, [[0, 255, 0, 255, 127, 128, 0, 255]]);
    assert.deepEqual([map.attributes.scale, map.attributes.in, map.attributes.in2], ['24', 'SourceGraphic', 'field']);
    assert.equal(leaf.style.backdropFilter, `blur(2px) url("#${filter.id}") saturate(1.2)`);
    assert.notEqual(harness().leaf.style.backdropFilter, leaf.style.backdropFilter);
    update({transform: [1, 0, 0, 1, 7, 4], parent_frame: null, size_x: 125});
    assert.match(leaf.style.transform, /matrix3d/);
    assert.deepEqual(layers.placement, [leaf, undefined, 0]);
    assert.equal(images.length, 1);
    assert.deepEqual([image.attributes.width, image.attributes.height], ['125px', '50px']);
    update({effect: {...effect, blur: 8, displacement: undefined}});
    assert.equal(images.length, 1);
    assert.equal(leaf.style.backdropFilter, `blur(8px) url("#${filter.id}") saturate(1.2)`);
    update({effect: {...effect, displacement: null}});
    assert.ok(svg.removed);
    assert.equal(leaf.style.backdropFilter, 'blur(2px) saturate(1.2)');
    pool.compositorSurfaceDelete(0);
    assert.ok(leaf.removed);
    assert.deepEqual(layers.cleaned, [leaf, 0]);
    assert.equal(pool.admissionNode(0), undefined);
});

test('edge light exposes the filtered backdrop only at the perimeter and reuses the field', () => {
    const {leaf, images, update} = harness();
    const {style} = leaf;
    const filter = style.backdropFilter;
    update({effect: {...effect, edge_light: 0.15, displacement: undefined}});
    const alpha = css => Number(css.match(/rgba\(0,0,255,([0-9.]+)\)/)[1]);
    const edge = alpha(style.backgroundColor);
    const face = alpha(style.backgroundImage);
    assert.ok(edge > 0 && edge < 0.5);
    assert.ok(Math.abs(face + edge * (1 - face) - 0.5) < 1e-6);
    assert.equal(style.backgroundClip, 'content-box, border-box');
    assert.equal(style.boxSizing, 'border-box');
    assert.match(style.boxShadow, /inset/);
    update({transform: [1, 0, 0, 1, 7, 4]});
    assert.equal(style.backdropFilter, filter);
    assert.equal(images.length, 1);
    assert.equal(leaf.children.length, 1);
    update({effect: {...effect, edge_light: 0, displacement: undefined}});
    assert.equal(style.backgroundColor, 'rgba(0,0,255,0.5)');
    for (const key of ['backgroundClip', 'backgroundImage', 'boxSizing', 'padding', 'boxShadow']) {
        assert.equal(style[key], '');
    }
});

test('adjacent surfaces reuse only byte-identical fields of the same dimensions', () => {
    const {pool, leaf, images} = harness();
    pool.compositorSurfaceCreate({id: 1, parentFrame: 2, renderLayerId: 1});
    const rg = effect.displacement.rg.slice();
    const update = (width, height) => pool.compositorSurfaceUpdate({
        id: 1, size_x: 120, size_y: 60,
        effect: {...effect, displacement: {width, height, scale: 9, rg}},
    });
    update(2, 1);
    assert.equal(images.length, 1);
    const second = pool.admissionNode(1);
    assert.notEqual(second.style.backdropFilter, leaf.style.backdropFilter);
    assert.equal(second.children[0].children[0].children[1].attributes.scale, '9');
    update(1, 2);
    assert.equal(images.length, 2);
    rg[3] = 91;
    update(1, 2);
    assert.equal(images.length, 3);
    assert.equal(images[2][5], 91);
    pool.compositorSurfaceDelete(0);
    assert.equal(second.removed, undefined);
});

test('CSS blur and tint survive without an SVG-capable compositor', () => {
    navigator.userAgent = 'AppleWebKit/605.1.15 Safari/605.1.15';
    const {leaf, images} = harness();
    assert.equal(images.length, 0);
    assert.equal(leaf.children.length, 0);
    assert.equal(leaf.style.backdropFilter, 'blur(2px) saturate(1.2)');
    assert.equal(leaf.style['-webkit-backdrop-filter'], leaf.style.backdropFilter);
    assert.equal(leaf.style.backgroundColor, 'rgba(0,0,255,0.5)');
});
