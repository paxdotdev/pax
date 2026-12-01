// Run with PAX_SITE_URL pointing at a built website and Playwright available.
const assert = require('node:assert/strict');
const {test} = require('node:test');
const {chromium} = require('playwright');

const text = (page, value) => page.locator('.native-leaf').filter({hasText: value}).first();
const button = (page, label) => page.getByRole('button', {name: label, exact: true}).first();

async function enterGallery(page) {
    const heading = text(page, /^Simple meets powerful$/);
    await page.mouse.move(8, 690);
    for (let i = 0; i < 65; i++) {
        const box = await heading.count() ? await heading.boundingBox() : null;
        if (box && Math.abs(box.y - 50) < 30) break;
        await page.mouse.wheel(0, box ? Math.max(-540, Math.min(540, box.y - 50)) : 450);
        await page.waitForTimeout(170);
    }
    const box = await heading.boundingBox();
    assert(box && Math.abs(box.y - 50) < 80, 'toolkit header is visible');
    await page.mouse.move(page.viewportSize().width / 2, 480);
    return page.evaluateHandle(() => [...document.querySelectorAll('.scroller-container')]
        .find(e => e.clientHeight > 240 && e.scrollWidth > e.clientWidth * 10));
}

async function showCard(page, rail, title) {
    const heading = text(page, new RegExp('^' + title + '$'));
    const positions = [];
    for (let i = 0; i < 12; i++) {
        const box = await heading.boundingBox();
        const delta = box.x + box.width / 2 - page.viewportSize().width / 2;
        if (Math.abs(delta) < Math.min(170, page.viewportSize().width / 7)) return;
        positions.push(Math.round(delta));
        await rail.evaluate((e, dx) => { e.scrollLeft += Math.max(-700, Math.min(700, dx)); }, delta);
        await page.waitForTimeout(180);
    }
    assert.fail(title + ' did not enter the viewport: offsets ' + positions.join(', '));
}

test('the six interactive artworks keep their own input and link separately to documentation', async () => {
    const browser = await chromium.launch({channel: 'chrome'});
    try {
        const page = await browser.newPage({viewport: {width: 1440, height: 840}, reducedMotion: 'reduce'});
        await page.goto(new URL('/?pax_renderer=gpu', process.env.PAX_SITE_URL).href);
        await page.waitForSelector('[data-pax-loading="active"]', {timeout: 100000});
        const rail = await enterGallery(page);
        await showCard(page, rail, 'Mesh gradients');
        await button(page, 'Move sun').click();
        await button(page, 'Resume carousel').waitFor({timeout: 3000});
        const key = await button(page, 'Move sun').boundingBox();
        const sky = {x: key.x - 160, y: key.y - 101};
        const patch = {x: Math.round(sky.x + 121), y: Math.round(sky.y + 28), width: 18, height: 12};
        await page.waitForTimeout(120);
        const before = await page.screenshot({clip: patch});
        await page.mouse.move(sky.x + 0.77 * 258, sky.y + 0.61 * 96);
        await page.mouse.down();
        await page.mouse.move(sky.x + 0.24 * 258, sky.y + 0.39 * 96, {steps: 10});
        await page.mouse.up();
        await page.waitForTimeout(150);
        assert(!before.equals(await page.screenshot({clip: patch})), 'drag repaints the sky away from the handle');
        await showCard(page, rail, '3D-transformed forms');
        const field = page.getByPlaceholder('Your name');
        await field.fill('Ada');
        const element = await field.elementHandle();
        await button(page, 'Tilt tag').click();
        await field.click();
        await field.press('Meta+ArrowLeft');
        await field.press('ArrowRight');
        await page.keyboard.type('x');
        assert.equal(await element.inputValue(), 'Axda'); // Same editable element after the spatial change.

        await showCard(page, rail, 'Painterly rendering');
        await button(page, 'Seurat').click();
        await button(page, 'Van Gogh').click();

        await showCard(page, rail, 'Fixed overlays and component transfers');
        await button(page, 'Start').click();
        await page.waitForFunction(() => /00:00\.[1-9]/.test(document.querySelector('.pax-root')?.innerText || document.body.innerText));
        await button(page, 'Undock watch').click();
        const dock = button(page, 'Dock watch');
        await dock.waitFor();
        const floating = await dock.boundingBox();
        assert(floating && floating.y > 650, 'watch is in the viewport overlay');
        await showCard(page, rail, 'Async tasks and cancellation');
        const stillFloating = await dock.boundingBox();
        assert(Math.abs(floating.x - stillFloating.x) < 2 && Math.abs(floating.y - stillFloating.y) < 2);
        await dock.click();
        await showCard(page, rail, 'Fixed overlays and component transfers');
        await button(page, 'Pause').click(); // If it had remounted, this would be Start.

        await showCard(page, rail, 'Async tasks and cancellation');
        await button(page, 'Local').click();
        await button(page, 'Express').click();
        await text(page, /^Express\s+•\s+Track 2$/).waitFor();
        await page.waitForTimeout(1650);
        assert.equal(await text(page, /^Local\s+•\s+Track 7$/).count(), 0, 'stale local result discarded');
        await button(page, 'Express').click();
        await button(page, 'Cancel').click();
        await page.waitForTimeout(350);
        await text(page, /^Cancelled$/).waitFor();

        await showCard(page, rail, 'Static HTML extraction');
        const catalog = await (await page.request.get(new URL('/route-metadata.json', page.url()).href)).json();
        const article = catalog.documents['/print-room'];
        assert.match(article, /<h1>After Hours<\/h1>/);
        assert.match(article, /<a href="\/gallery\/ticket.txt"/);
        const ticket = await page.request.get(new URL('/gallery/ticket.txt', page.url()).href);
        assert.match(await ticket.text(), /ADMIT ONE/);
        await button(page, 'Show reader HTML').click();
        // Native Text shows the exact markup, not an independently authored transcript.
        await page.waitForFunction(html => [...document.querySelectorAll('.native-leaf')]
            .some(e => e.innerText.trim() === html.trim()), article);
        await button(page, 'Show poster').click();
        await button(page, 'Resume carousel').click();
        assert.equal(new URL(page.url()).pathname, '/');
        assert.equal(page.context().pages().length, 1, 'no artwork unexpectedly followed a full-card link');
    } finally { await browser.close(); }
});

test('compact CPU layout switches the rendered pear prints without offering a live filter', async () => {
    const browser = await chromium.launch({channel: 'chrome'});
    try {
        const page = await browser.newPage({viewport: {width: 390, height: 840}});
        await page.goto(new URL('/?pax_renderer=cpu', process.env.PAX_SITE_URL).href);
        await page.waitForSelector('[data-pax-loading="active"]', {timeout: 100000});
        const rail = await enterGallery(page);
        await button(page, 'Pause carousel').click();
        await showCard(page, rail, 'Painterly rendering');
        assert.equal(await button(page, 'Animate').count(), 0);
        const key = await button(page, 'Gauguin').boundingBox();
        const scale = key.width / 72;
        const crop = {x: Math.round(key.x + 113 * scale), y: Math.round(key.y - 72 * scale),
            width: Math.round(48 * scale), height: Math.round(36 * scale)};
        const print = async name => {
            await button(page, name).click();
            await page.waitForFunction(asset => performance.getEntriesByType('resource').some(r => r.name.endsWith(asset)),
                '/gallery/pear-' + name.toLowerCase() + '.jpg');
            await page.waitForTimeout(300);
            return page.screenshot({clip: crop});
        };
        assert(!(await print('Gauguin')).equals(await print('Seurat')), 'the pear changes, not just its selected button');
    } finally { await browser.close(); }
});
