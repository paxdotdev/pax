import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import vm from 'node:vm';
import {transformSync} from 'esbuild';

const module = {exports: {}};
const source = readFileSync(new URL('../src/classes/native-element-pool.ts', import.meta.url), 'utf8');
vm.runInNewContext(transformSync(source, {loader: 'ts', format: 'cjs'}).code, {
    module, exports: module.exports, require: () => ({}),
});
const {NativeElementPool} = module.exports;

test('paint-depth patches leave sequential navigation to native controls', () => {
    const leaves = [1, 2, 3].map(() => {
        const attributes = new Map();
        const control = {setAttribute: (key, value) => attributes.set(key, value)};
        return {attributes, style: {}, querySelectorAll: () => [control]};
    });
    const pool = Object.create(NativeElementPool.prototype);
    for (const depths of [[1, 2, 3], [3, 2, 1]]) {
        leaves.forEach((leaf, index) => {
            pool.applyLeafPlacement(leaf, {zIndex: depths[index]});
            assert.equal(leaf.style.zIndex, String(depths[index]));
            assert.equal(leaf.attributes.has('tabindex'), false);
        });
    }
});
