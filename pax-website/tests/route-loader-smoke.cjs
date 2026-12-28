// Run against a local release with PAX_SITE_URL. Hold the destination
// module itself, allowing all shared providers and the entry to load.
const {test} = require('node:test');
const assert = require('node:assert/strict');
const {chromium} = require('playwright');
const base = process.env.PAX_SITE_URL;
const isEntry = /\/split_pax_\d+\.wasm$/;

async function ready(page, label) {
    await page.waitForFunction(label => {
        if (!document.querySelector('#mount > .pax-mount[data-pax-loading="active"]')) return false;
        return [...document.querySelectorAll('.pax-mount .native-leaf')].some(node =>
            !node.closest('[inert]') && node.textContent.trim().startsWith(label)
            && node.checkVisibility({visibilityProperty: true, opacityProperty: true}));
    }, label, {timeout: 60000});
}

// Mobile browser chrome can expose any of these surfaces below the canvas.
async function checkBackdrop(page, expected) {
    const colors = await page.evaluate(() =>
        [document.documentElement, document.body, document.getElementById('mount')]
            .map(node => getComputedStyle(node).backgroundColor));
    assert.deepEqual(colors, [expected, expected, expected]);
}

async function logo(page) {
    const view = page.viewportSize();
    const bytes = await page.screenshot({clip: {
        x: view.width / 2 - 100, y: view.height / 2 - 80, width: 200, height: 160,
    }});
    const pixels = await page.evaluate(async data => {
        const bitmap = await createImageBitmap(new Blob([data], {type: 'image/png'}));
        const ctx = new OffscreenCanvas(200, 160).getContext('2d');
        ctx.drawImage(bitmap, 0, 0);
        const bright = (y, height) => ctx.getImageData(0, y, 200, height).data
            .filter((c, i) => i % 4 === 0 && c > 200).length;
        return {logo: bright(0, 100), progress: bright(136, 1)};
    }, new Uint8Array(bytes));
    return pixels;
}

test('direct and in-app Oscilloscope opens use the same Router loader and module', {timeout: 150000}, async () => {
    assert.ok(base, 'Set PAX_SITE_URL to a local Web release');
    const browser = await chromium.launch({channel: 'chrome'});
    const entries = [];
    const logos = [];
    try {
        for (const direct of [true, false]) {
            const page = await browser.newPage({viewport: {width: 1280, height: 844}, reducedMotion: 'reduce'});
            await page.addInitScript(() => localStorage.setItem('pax-site-theme', 'light'));
            const errors = [], requests = [];
            page.on('pageerror', e => errors.push(e.message));
            page.on('request', req => {
                const path = new URL(req.url()).pathname;
                if (path.endsWith('.wasm')) requests.push(path);
            });
            let release;
            const held = new Promise(resolve => { release = resolve; });
            try {
                const visit = path => page.goto(new URL(path + '?pax_renderer=gpu', base).href,
                    {waitUntil: 'domcontentloaded'});
                if (!direct) {
                    await visit('/');
                    await ready(page, 'Get Started');
                    await checkBackdrop(page, 'rgb(252, 249, 242)');
                    const home = requests.filter(name => isEntry.test(name));
                    assert.equal(home.length, 1);
                    assert.notEqual(home[0], entries[0]);
                }
                const start = requests.length;
                await page.route(isEntry, async route => {
                    await held;
                    await route.continue().catch(() => {});
                });
                const request = page.waitForRequest(isEntry);
                if (direct) await visit('/oscilloscope/');
                else await page.evaluate(() => {
                    history.pushState(null, '', '/oscilloscope/');
                    dispatchEvent(new PopStateEvent('popstate'));
                });
                const destination = new URL((await request).url()).pathname;
                entries.push(destination);
                await page.locator('#mount > .pax-mount[data-pax-loading="downloading"]').waitFor({state: 'attached'});
                await checkBackdrop(page, 'rgb(0, 0, 0)');
                if (direct) {
                    assert.equal(await page.locator('[data-pax-default-loader]').count(), 0);
                } else {
                    await page.waitForFunction(() => Array.from(document.querySelectorAll('.native-leaf')).some(n =>
                        n.textContent.trim() === 'Get Started' && n.closest('[inert]')));
                }
                // The progress bar may move. The logo must stay in the same place.
                let mark;
                for (let i = 0; i < 20; i++) {
                    mark = await logo(page);
                    if (mark.logo > 3000 && mark.logo < 5000 && mark.progress > 0) break;
                    await page.waitForTimeout(100);
                }
                assert.ok(mark.logo > 3000 && mark.logo < 5000 && mark.progress > 0, JSON.stringify(mark));
                logos.push(mark.logo);
                assert.deepEqual(requests.slice(start).filter(n => isEntry.test(n)), [destination]);
                release();
                await ready(page, 'SATURATION');
                await checkBackdrop(page, 'rgb(252, 249, 242)');
                assert.equal(requests.some(n => n.endsWith('/split_application.wasm')), false);
                assert.equal(new Set(requests).size, requests.length, 'providers must be reused in this document');
                assert.deepEqual(errors, []);
            } finally {
                release();
                await page.close();
            }
        }
        assert.equal(entries[0], entries[1]);
        assert.ok(Math.abs(logos[0] - logos[1]) < 40);
    } finally { await browser.close(); }
});

test('a new location during bootstrap supersedes the speculative page', {timeout: 90000}, async () => {
    assert.ok(base, 'Set PAX_SITE_URL to a local Web release');
    const browser = await chromium.launch({channel: 'chrome'});
    let release;
    const held = new Promise(resolve => { release = resolve; });
    try {
        const page = await browser.newPage({reducedMotion: 'reduce'});
        const wasm = [], errors = [];
        page.on('pageerror', error => errors.push(error.message));
        page.on('request', request => {
            const path = new URL(request.url()).pathname;
            if (path.endsWith('.wasm')) wasm.push(path);
        });
        await page.route('**/pax-cartridge_bg.wasm', async route => {
            await held;
            await route.continue().catch(() => {});
        });
        const hint = page.waitForRequest(isEntry);
        await page.goto(new URL('/oscilloscope?pax_renderer=gpu#live', base).href,
            {waitUntil: 'domcontentloaded'});
        await hint;
        assert.equal(await page.locator('[data-pax-route-preview]').count(), 1);
        assert.equal(await page.locator('.pax-mount').count(), 0);

        // The real Router reads the current location when it starts.
        await page.evaluate(() => {
            history.replaceState(null, '', '/paxflix?from=scope#watch');
            dispatchEvent(new PopStateEvent('popstate'));
        });
        release();
        await ready(page, 'Play film');
        assert.equal(await page.locator('[data-pax-route-preview]').count(), 0);
        assert.equal(wasm.filter(path => isEntry.test(path)).length, 2);
        assert.equal(new Set(wasm).size, wasm.length, 'each shared provider should transfer once');
        assert.deepEqual(errors, []);
    } finally {
        release();
        await browser.close();
    }
});
