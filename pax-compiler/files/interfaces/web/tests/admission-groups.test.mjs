import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import test from 'node:test';
import vm from 'node:vm';
import {transformSync} from 'esbuild';

const source = readFileSync(new URL('../src/classes/admission-groups.ts', import.meta.url), 'utf8');
const code = transformSync(source, {loader: 'ts', format: 'cjs'}).code;
function loadGroups(now = () => 0) {
    const module = {exports: {}};
    vm.runInNewContext(code, {module, exports: module.exports, performance: {now}});
    return module.exports.AdmissionGroups;
}
const AdmissionGroups = loadGroups();

test('incoming native content waits through application and an unrelated ready group opens', () => {
    const opened = [];
    const chassis = {
        ready_visible_groups: () => [[1, 7, [10]], [2, 8, [20, 21]]],
        open_visible_group: (...receipt) => opened.push(receipt),
    };
    const ready = new Set([10, 20]);
    const owner = new AdmissionGroups(chassis, {firstContentState: id => ready.has(id) ? 'ready' : 'text'});
    assert.equal(owner.advance([[{TextUpdate: {id: 10, content: 'replacement'}}]]), false);
    assert.equal(owner.advance([[{TextUpdate: {id: 10, wrap: false}}]]), false);
    assert.equal(owner.advance([[{TextUpdate: {id: 10, markdown: true}}]]), false);
    assert.deepEqual(opened, []);
    assert.equal(owner.advance([[]]), true);
    assert.deepEqual(opened, [[1, 7]]);
    ready.add(21);
    owner.advance([[{NativeImageUpdate: {id: 21, url: '/updated.png'}}]]);
    assert.deepEqual(opened, [[1, 7], [1, 7]]);
    owner.advance([[]]);
    assert.deepEqual(opened.at(-1), [2, 8]);
});

test('a stale publication receipt never requests a second settlement', () => {
    const groups = new AdmissionGroups({
        ready_visible_groups: () => [[4, 9, [17]]],
        open_visible_group: () => false,
    }, {firstContentState: () => 'ready'});
    assert.equal(groups.advance([]), false);
});

test('missing native producers identify the group, publication and element', () => {
    const groups = new AdmissionGroups({ready_visible_groups: () => [[17, 3, [42]]]},
        {firstContentState: () => 'missing'});
    groups.advance([[{TextCreate: {id: 42}}]]);
    assert.throws(() => groups.advance([[]]), /group 17 .*publication 3.*native content 42/);
});

test('a text release rechecks its group and respects queued replacement content', () => {
    const opened = [];
    const groups = new AdmissionGroups({
        ready_visible_groups: () => [[1, 3, [10, 11]], [2, 7, [20]]],
        open_visible_group(id) { opened.push(id); return true; },
    }, {firstContentState(id) {
        assert.notEqual(id, 20, 'the other group had no text release');
        return 'ready';
    }});
    const released = new Set([10]);
    groups.advance([[{TextUpdate: {id: 11, measure_generation: 4}}]], released);
    assert.deepEqual(opened, []);
    groups.advance([], released);
    assert.deepEqual(opened, [1]);
});

test('a ready group gets one turn even when earlier candidates used up the time allowance', () => {
    let clock = 0;
    const Groups = loadGroups(() => clock);
    const opened = [];
    const chassis = {
        ready_visible_groups: () => [[1, 7, [10]], [2, 8, [20]], [3, 9, [30]]].filter(([id]) => !opened.includes(id)),
        open_visible_group(id) { opened.push(id); return true; },
    };
    const groups = new Groups(chassis, {firstContentState(id) {
        clock += 1;
        return id === 10 ? 'text' : 'ready';
    }});
    groups.advance([]);
    assert.deepEqual(opened, [2]);
    groups.advance([]);
    assert.deepEqual(opened, [2, 3]);
});

test('focus on a newly admitted control waits for its containing frame to be interactive', () => {
    const leaf = () => ({inert: false, setAttribute() {}, removeAttribute() {}});
    const control = leaf(), frame = leaf();
    const focused = [];
    const groups = new AdmissionGroups({}, {
        admissionNode: id => id === 10 ? control : frame,
        admitFocus(id) {
            if (id === 10 && !frame.inert && !control.inert) focused.push(id);
        }
    });
    // A leaf can be staged before it acquires its native container.
    groups.publish({hidden: [10]});
    groups.publish({hidden: [10, 11]});
    assert.deepEqual(focused, []);
    groups.publish({hidden: []});
    assert.deepEqual(focused, [10]);
});

test('disposal removes parking without delivering focus to an unseen document', () => {
    const leaf = {inert: false, setAttribute() {}, removeAttribute() {}};
    const groups = new AdmissionGroups({}, {
        admissionNode: () => leaf,
        admitFocus: () => assert.fail('no focus during teardown'),
    });
    groups.publish({hidden: [10]});
    assert.equal(leaf.inert, true);
    groups.dispose();
    assert.equal(leaf.inert, false);
    groups.publish({hidden: []});
});

test('replacement native elements retain their own inert state after publication', () => {
    const leaf = inert => ({inert, hiddenByGroup: false,
        setAttribute() { this.hiddenByGroup = true; },
        removeAttribute() { this.hiddenByGroup = false; }});
    const first = leaf(false), replacement = leaf(true);
    let current = first;
    const groups = new AdmissionGroups({}, {admissionNode: () => current});
    groups.publish({hidden: [3]});
    assert.equal(first.inert, true);
    current = replacement;
    groups.publish({hidden: [3]});
    assert.equal(first.inert, false);
    assert.equal(replacement.hiddenByGroup, true);
    groups.publish({hidden: []});
    assert.equal(replacement.hiddenByGroup, false);
    assert.equal(replacement.inert, true);
});

test('unchanged old controls become inert while visible and staged controls stay inert through loader exit', () => {
    const leaf = () => ({inert: false, hidden: false, setAttribute() { this.hidden = true; },
        removeAttribute() { this.hidden = false; }, toggleAttribute(_, value) { this.hidden = value; }});
    const nodes = [leaf(), leaf(), leaf()];
    let loading = true, staged = true;
    const groups = new AdmissionGroups({
        has_inert_content: () => loading,
        inert_native_group_members(ids) { return ids.filter(id => id !== 2); },
        hidden_native_group_members() { return staged ? [1] : []; }
    }, {admissionNode: id => nodes[id], admissionIds: () => nodes.keys()});
    const step = () => groups.publish(groups.snapshot([]));
    step();
    assert.deepEqual(nodes.map(n => [n.inert, n.hidden]), [[true, false], [true, true], [false, false]]);
    staged = false;
    step();
    assert.deepEqual(nodes.map(n => [n.inert, n.hidden]), [[true, false], [true, false], [false, false]]);
    loading = false;
    step();
    assert.ok(nodes.every(n => !n.inert && !n.hidden));
});
