// Run against a built local site with PAX_SITE_URL and Playwright available.
const assert = require('node:assert/strict');
const {test} = require('node:test');
const {chromium} = require('playwright');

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
        // Use the first user-interactive frame, not an arbitrary sleep or a
        // wait for offscreen examples. The loading veil consumes earlier input.
        await page.waitForSelector('[data-pax-loading="active"]', {timeout: 120000});
        await visitFooter(page, 'Light mode');
        for (const mode of ['light', 'dark', 'light']) {
            await button(mode).click();
            await expectMode(mode);
        }
        await button('dark').waitFor();
        await page.reload({waitUntil: 'domcontentloaded'});
        await page.waitForSelector('[data-pax-loading="active"]', {timeout: 120000});
        await expectMode('light');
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
        const wings = filenames => page.waitForFunction(names =>
            names.every(name => [...document.images].some(img => img.complete && img.naturalWidth > 0 &&
                img.src.endsWith('/assets/paxflix/' + name))), filenames);
        const button = name => page.getByRole('button', {name, exact: true});
        await go('/?pax_renderer=cpu');
        await mode('dark');
        await page.waitForSelector('[data-pax-loading="active"]', {timeout: 120000});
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
        // Move the page scroller itself; the live tablet has its own nested scrollers.
        // The carousel also has isolated letters, including an offscreen P.
        // The live profile badge is inside the tablet, above its Full Window action.
        const badges = page.getByText('P', {exact:true});
        const tablet = page.getByRole('button', {name: /^Full Window/});
        let profile;
        for (let i = 0; i < 12; ++i) {
            const corner = await tablet.count() ? await tablet.boundingBox() : null;
            const match = corner && await badges.evaluateAll((els, edge) => els.findIndex(el => {
                const r = el.getBoundingClientRect();
                return r.x > edge.x && r.x < edge.x + edge.width + 16 && r.y < edge.y;
            }), corner);
            if (match != null && match >= 0) profile = badges.nth(match);
            const box = profile && await profile.boundingBox();
            if (box && box.y > 95 && box.y < 580) break;
            await page.mouse.move(160, 650);
            await page.mouse.wheel(0, Math.max(-600, Math.min(600, (box?.y ?? 1200) - 340)));
            await page.waitForTimeout(350);
        }
        assert.ok(profile, 'found the embedded Paxflix profile badge');
        await wings(['laptop-light.jpg', 'phone-light.jpg']);
        await profile.click({force:true});
        await page.getByText('Light mode', {exact:true}).last().click({force:true});
        await mode('dark');
        await wings(['macos.jpg', 'ios.jpg']);
        await (await visitFooter(page, 'Light mode')).click();
        await mode('light');
        await go('/ai/');
        await page.getByRole('link', {name: 'Raw Markdown'}).waitFor();
        await go('/paxflix/?pax_renderer=cpu');
        await mode('light');
        await page.waitForSelector('[data-pax-loading="active"]', {timeout: 120000});
        // The visible text marks a canvas hit region, not a DOM button.
        await page.getByText('P', {exact:true}).last().click({force:true});
        await page.getByText('Light mode', {exact:true}).last().click({force:true});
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
            el.textContent === 'Updates' && Math.abs(el.getBoundingClientRect().y - 10) < 1));
        const updates = page.locator('.native-leaf').filter({hasText: /^Updates$/}).first();
        const box = await updates.boundingBox();
        const island = await updates.evaluate(el => {
            const r = el.closest('.scroller-container').getBoundingClientRect();
            return {x: r.x, width: r.width};
        });
        assert.equal(island.x, 44);
        assert.equal(island.width, 232);
        assert(box && Math.abs(island.x + island.width - (box.x + box.width) - 104) < 1);
        await (await visitFooter(page, 'Light mode')).tap();
        await page.waitForFunction(() => document.documentElement.dataset.paxTheme === 'light');
    } finally { await browser.close(); }
});
