// Run against a built local site with PAX_SITE_URL and Playwright available.
const assert = require('node:assert/strict');
const {test} = require('node:test');
const {chromium} = require('playwright');
const {align: alignDeviceRing} = require('../tools/profile_device_carousel.cjs');

// Collapsing Safari's toolbar exposes the document below the fixed canvas.
async function expectBackdrop(page, mode) {
    const ink = mode === 'light' ? 'rgb(252, 249, 242)' : 'rgb(17, 17, 15)';
    const colors = await page.evaluate(() =>
        [document.documentElement, document.body, document.querySelector('#mount')]
            .map(el => getComputedStyle(el).backgroundColor));
    assert.deepEqual(colors, [ink, ink, ink]);
}

// GPU pages can accept input while offscreen sections are still mounting.
// The overlay is removed once the whole app becomes active.
async function waitForInput(page) {
    await page.waitForFunction(() => document.querySelector('.pax-loading-overlay')?.hidden
        || document.querySelector('[data-pax-loading="active"]'), null, {timeout: 120000});
}

async function visitFooter(page, label) {
    const action = page.getByRole('button', {name: label, exact: true});
    const {width, height} = page.viewportSize();
    await page.mouse.move(8, height - 90);
    for (let attempt = 0; attempt < 30; attempt++) {
        const box = await action.count() ? await action.boundingBox() : null;
        if (box && box.x >= 0 && box.x + box.width <= width && box.y > 55 && box.y + box.height <= height) return action;
        await page.mouse.wheel(0, 2500);
        await page.waitForTimeout(250);
    }
    throw new Error('Footer appearance link did not enter the viewport');
}

test('the footer appearance link stays interactive and restores only the saved appearance', async () => {
    const browser = await chromium.launch({channel: 'chrome'});
    try {
        const page = await browser.newPage({viewport: {width: 1440, height: 840}, deviceScaleFactor: 2, colorScheme: 'light'});
        const errors = [];
        page.on('pageerror', e => errors.push(e.message));
        await page.addInitScript(() => {
            const modes = window.observedTheme = [];
            new MutationObserver(records => {
                for (const r of records) {
                    if (r.target !== document.documentElement) continue;
                    if (r.oldValue) modes.push(r.oldValue);
                    modes.push(r.target.dataset.paxTheme);
                }
            }).observe(document, {subtree: true, attributes: true, attributeOldValue: true, attributeFilter: ['data-pax-theme']});
        });
        const expectMode = (mode, timeout = 10000) => page.waitForFunction(mode =>
            document.documentElement.dataset.paxTheme === mode, mode, {timeout});
        const button = mode => page.getByRole('button', {name: mode === 'light' ? 'Light mode' : 'Dark mode', exact: true});
        await page.goto(new URL('/', process.env.PAX_SITE_URL).href, {waitUntil: 'domcontentloaded'});
        await expectMode('dark', 120000);
        await waitForInput(page);
        await expectBackdrop(page, 'dark');
        await visitFooter(page, 'Light mode');
        for (const mode of ['light', 'dark', 'light']) {
            await button(mode).click();
            await expectMode(mode);
            await expectBackdrop(page, mode);
        }
        await button('dark').waitFor();
        await page.reload({waitUntil: 'domcontentloaded'});
        await waitForInput(page);
        await expectMode('light');
        await expectBackdrop(page, 'light');
        assert.deepEqual(await page.evaluate(() => [...new Set(window.observedTheme)]), ['light']);
        assert.deepEqual(errors, []);
    } finally { await browser.close(); }
});

test('a mounted Markdown link changes theme in place in both directions', async () => {
    const browser = await chromium.launch({channel: 'chrome'});
    try {
        const page = await browser.newPage({viewport: {width: 1280, height: 850}});
        await page.goto(new URL('/?pax_renderer=cpu', process.env.PAX_SITE_URL).href);
        await page.waitForSelector('[data-pax-loading="active"]', {timeout: 120000});
        const appearance = await visitFooter(page, 'Light mode');
        const link = page.getByRole('link', {name: 'Platform support', exact: true});
        const lastLink = await link.boundingBox(), action = await appearance.boundingBox();
        const gap = action.x - (lastLink.x + lastLink.width);
        assert(Math.abs(action.y - lastLink.y) < 3 && gap >= 0 && gap < 24,
            'the appearance action follows the last link on the same desktop line');
        const anchor = await link.elementHandle();
        const expectColor = color => page.waitForFunction(([a, value]) =>
            a.isConnected && getComputedStyle(a).color === value, [anchor, color]);
        await expectColor('rgb(252, 249, 242)');
        for (const [mode, color] of [['light', 'rgb(23, 23, 21)'], ['dark', 'rgb(252, 249, 242)']]) {
            await page.getByRole('button', {name: mode === 'light' ? 'Light mode' : 'Dark mode', exact: true}).click();
            await expectColor(color);
        }
    } finally {
        await browser.close();
    }
});

test('hero replay preserves appearance; the footer, drawers and Paxflix share the preference', async () => {
    const browser = await chromium.launch({channel: 'chrome'});
    try {
        const page = await browser.newPage({viewport: {width: 1280, height: 850}});
        const url = new URL(process.env.PAX_SITE_URL);
        const go = path => page.goto(new URL(path, url).href);
        const mode = value => page.waitForFunction(v => document.documentElement.dataset.paxTheme === v, value);
        const button = name => page.getByRole('button', {name, exact: true});
        // The CPU hero deliberately keeps the first word static.
        await go('/?pax_renderer=gpu');
        await mode('dark');
        await waitForInput(page);
        const word = text => page.locator('.native-leaf').filter({hasText: new RegExp('^' + text + '$')}).first();
        // Native normally advances to portable, not back to creative.
        await word('native').waitFor({state: 'visible', timeout: 30000});
        await button('Replay logo animation').click();
        assert.equal(await button('Switch to light mode').count(), 0);
        const appearance = await visitFooter(page, 'Light mode');
        assert.equal(await page.evaluate(() => localStorage.getItem('pax-site-theme')), 'dark');
        await appearance.focus();
        await page.keyboard.press('Enter');
        await mode('light');
        await page.mouse.move(8, 600);
        await page.mouse.wheel(0, -50000);
        await word('creative').waitFor({state: 'visible', timeout: 5000});
        await button('VIEW SOURCE').first().click();
        await button('×').first().waitFor();
        assert.equal(await page.getByRole('button', {name: /Solarized/}).count(), 0);
        await button('×').first().click();
        // The homepage now uses a theme-specific recording or poster.
        await page.emulateMedia({reducedMotion: 'reduce'});
        await alignDeviceRing(page);
        await page.locator('img[src$="assets/devices/catalog-light.jpg"]').waitFor();
        assert.equal(await page.locator('img[src$="assets/devices/catalog.jpg"]').count(), 0);
        await go('/ai/');
        await page.getByRole('link', {name: 'Raw Markdown', exact: true}).waitFor();
        await go('/paxflix/?pax_renderer=cpu');
        await mode('light');
        await page.waitForSelector('[data-pax-loading="active"]', {timeout: 120000});
        // The reader article repeats the profile label outside the app.
        // Aim at the rendered text over each canvas hit region.
        const labels = page.locator('#mount .native-leaf');
        await labels.filter({hasText: /^P$/}).click({force: true});
        await labels.filter({hasText: /^Light mode$/}).click({force: true});
        await mode('dark');
        await go('/?pax_renderer=cpu');
        await mode('dark');
    } finally { await browser.close(); }
});

test('compact nav leaves the gutters open and the footer appearance link responds to touch', async () => {
    const browser = await chromium.launch({channel: 'chrome'});
    try {
        const page = await browser.newPage({viewport: {width: 320, height: 720}, hasTouch: true});
        await page.goto(new URL('/?pax_renderer=cpu', process.env.PAX_SITE_URL).href);
        await page.waitForSelector('[data-pax-loading="active"]', {timeout: 120000});
        await page.mouse.move(8, 550);
        await page.mouse.wheel(0, 900);
        await page.waitForFunction(() => [...document.querySelectorAll('.native-leaf')].some(el =>
            el.textContent === 'Open menu' && Math.abs(el.getBoundingClientRect().y - 10) < 1));
        const menu = page.getByRole('button', {name: 'Open menu', exact: true});
        const follow = page.getByRole('button', {name: 'Follow', exact: true});
        const box = await menu.boundingBox();
        const island = await menu.evaluate(el => {
            const r = el.closest('.scroller-container').getBoundingClientRect();
            return {x: r.x, width: r.width};
        });
        assert.equal(island.x, 44);
        assert.equal(island.width, 232);
        assert(box && Math.abs(island.x + island.width - (box.x + box.width) - 110) < 1);
        assert.equal(await follow.count(), 0);
        await menu.tap();
        await follow.waitFor();
        // Wait for the vertical stack to acquire its final row sizes and position.
        await page.waitForFunction(() => [...document.querySelectorAll('button')].some(el =>
            el.textContent === 'Follow' && Math.abs(el.getBoundingClientRect().y - 160) < 0.5));
        const rows = await follow.evaluate(el => {
            const surface = el.closest('.scroller-container');
            const top = surface.getBoundingClientRect().top + 48;
            return [...surface.querySelectorAll('.native-leaf')].map(link => {
                const {y, height} = link.getBoundingClientRect();
                return {label: link.textContent.trim(), y, height};
            }).filter(row => row.label && row.y >= top).sort((a, b) => a.y - b.y);
        });
        assert.deepEqual(rows.map(row => row.label), ['Docs', 'GitHub', 'Follow']);
        assert(rows.every(row => row.height >= 43.99 && row.y + row.height < 212));
        await page.getByRole('button', {name: 'Close menu', exact: true}).tap();
        await follow.waitFor({state: 'detached'});
        await menu.tap();
        await follow.waitFor();
        await page.touchscreen.tap(10, 340);
        await follow.waitFor({state: 'detached'});
        await menu.tap();
        await follow.waitFor();
        await page.keyboard.press('Escape');
        await menu.waitFor();
        await menu.tap();
        await follow.tap();
        await page.getByText('@PaxHQ ↗', {exact: true}).waitFor();
        // Only the modal's destinations are outside the scrolling page and menu.
        const destinations = await page.locator('.native-leaf').filter({hasText: /^(Blog|YouTube|Discord|GitHub)$/})
            .evaluateAll(links => links.filter(link => !link.closest('.scroller-container'))
                .sort((a, b) => a.getBoundingClientRect().top - b.getBoundingClientRect().top)
                .map(link => link.textContent));
        assert.deepEqual(destinations, ['Blog', 'YouTube', 'Discord', 'GitHub']);
        // Exercise the actual canvas links without leaving the local preview.
        await page.evaluate(() => {
            window.followLinks = [];
            window.open = (url, target) => { window.followLinks.push([url, target]); return null; };
        });
        for (const [caption, url] of [
            ['@PaxHQ ↗', 'https://www.youtube.com/@PaxHQ'],
            ['Community ↗', 'https://discord.com/invite/Eq8KWAUc6b'],
            ['paxdotdev/pax ↗', 'https://github.com/paxdotdev/pax'],
        ]) {
            const rect = await page.getByText(caption, {exact: true}).boundingBox();
            await page.touchscreen.tap(rect.x + rect.width / 2, rect.y + rect.height / 2);
            await page.waitForFunction(() => window.followLinks.length > 0, null, {timeout: 3000});
            assert.deepEqual(await page.evaluate(() => window.followLinks.splice(0)), [[url, '_blank']]);
        }
        const close = page.getByRole('button', {name: 'Close', exact: true});
        await close.tap();
        await close.waitFor({state: 'detached', timeout: 3500});
        await menu.waitFor();
        await (await visitFooter(page, 'Light mode')).tap();
        await page.waitForFunction(() => document.documentElement.dataset.paxTheme === 'light');
    } finally { await browser.close(); }
});
