import test from 'node:test';
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';

const source = await readFile(new URL('./static/pax-header.js', import.meta.url), 'utf8');
const {enhanceHeader, navigationDestination} = await import(`data:text/javascript;base64,${Buffer.from(source).toString('base64')}`);

test('embedded links use document navigation with normal URLs and targets', () => {
    const base = 'https://www.pax.dev/blog/a-place-for-notes/';
    assert.deepEqual(navigationDestination({url: '/', target: 'current'}, base), {url: 'https://www.pax.dev/', newTab: false});
    assert.deepEqual(navigationDestination({url: '/blog/?tag=Notes#posts', target: 'current'}, base), {url: 'https://www.pax.dev/blog/?tag=Notes#posts', newTab: false});
    assert.deepEqual(navigationDestination({url: 'https://docs.pax.dev/', target: 'new'}, base), {url: 'https://docs.pax.dev/', newTab: true});
});

test('unsupported protocols and malformed navigation do not execute', () => {
    for (const detail of [null, {}, {url: 'javascript:alert(1)'}, {url: 'data:text/html,hello'}, {url: 'http://['}]) {
        assert.equal(navigationDestination(detail, 'https://www.pax.dev/'), null);
    }
});

test('the embedded header neither owns the page nor loads the root website cartridge', () => {
    assert.match(source, /pageScroll: false/);
    assert.match(source, /documentRouting: false/);
    assert.match(source, /_pax\/header\/pax-cartridge/);
    assert.match(source, /if \(!event.persisted\) close\(\)/);
});

test('compact menus dismiss without Pax, and rotating to desktop starts the bundle only once', t => {
    const compact = Object.assign(new EventTarget(), {matches: true});
    globalThis.window = Object.assign(new EventTarget(), {matchMedia(query) {
        assert.equal(query, '(max-width: 759px)');
        return compact;
    }});
    globalThis.document = new EventTarget();
    t.after(() => { delete globalThis.window; delete globalThis.document; });
    const focus = t.mock.fn();
    const menu = Object.assign(new EventTarget(), {
        contains: target => target === menu,
        querySelector: name => name === 'summary' && {focus},
    });
    const mount = new EventTarget();
    const header = {querySelector: name => name === '.pax-menu' ? menu : mount};
    const load = t.mock.fn(() => new Promise(() => {}));
    enhanceHeader(header, load);
    menu.open = true;
    document.dispatchEvent(Object.assign(new Event('keydown'), {key: 'Escape'}));
    assert.equal(menu.open, false);
    assert.equal(focus.mock.callCount(), 1);
    for (const type of ['pointerdown', 'focusin']) {
        menu.open = true;
        document.dispatchEvent(new Event(type));
        assert.equal(menu.open, false);
    }
    assert.equal(focus.mock.callCount(), 1, 'outside gestures do not steal focus');
    assert.equal(load.mock.callCount(), 0);
    menu.open = true;
    for (const matches of [false, true, false]) {
        compact.matches = matches;
        compact.dispatchEvent(new Event('change'));
        assert.equal(menu.open, false);
        assert.equal(load.mock.callCount(), 1);
    }
});
