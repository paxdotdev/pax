// Run against a local build with PAX_SITE_URL and Playwright available.
const assert = require('node:assert/strict');
const {test} = require('node:test');
const {chromium} = require('playwright');
const films = require('../../examples/paxflix/catalog.json');

const videos = 'video[src*="assets/devices/"]';

async function approach(page, target, renderer = 'cpu') {
    await page.goto(new URL('/?pax_renderer=' + renderer, process.env.PAX_SITE_URL).href);
    await page.waitForFunction(renderer =>
        document.querySelector('[data-pax-loading="active"]')
        || (renderer === 'gpu' && document.querySelector('.pax-loading-overlay')?.hidden),
        renderer, {timeout: 120000});
    assert.equal(await page.locator(videos).count(), 0, 'no video loads at the hero');
    // Keep the wheel in the page gutter, clear of the live tablet.
    const {height} = page.viewportSize();
    await page.mouse.move(8, height * 0.75);
    for (let step = 0; step < 35; step++) {
        const box = await target.count() ? await target.boundingBox() : null;
        if (box && box.width > 0 && box.y < height && box.y + box.height > 0) return;
        await page.mouse.wheel(0, Math.round(height / 4));
        await page.waitForTimeout(250);
    }
    assert.fail('device stage did not enter the viewport');
}

// A successful seek alone can leave four invisible videos behind the tablet.
async function checkFrame(page, frame, visible) {
    await page.waitForFunction(({selector, frame, visible}) => {
        const players = [...document.querySelectorAll(selector)];
        return players.length === 4 && players.every(v => {
            if (!v.paused || v.seeking || v.readyState < 2 || Math.abs(v.currentTime - frame / 30) > 0.001) {
                return false;
            }
            let opacity = 1;
            for (let el = v; el; el = el.parentElement) opacity *= Number(getComputedStyle(el).opacity);
            if (!visible) return opacity < 0.01;
            const r = v.getBoundingClientRect();
            return opacity > 0.99 && getComputedStyle(v).visibility === 'visible'
                && r.width > 0 && r.height > 0 && r.right > 0 && r.left < innerWidth
                && r.bottom > 0 && r.top < innerHeight;
        });
    }, {selector: videos, frame, visible});
}

async function checkLiveTablet(page, outer) {
    const {width, height} = page.viewportSize();
    await page.getByRole('button', {name: /^Full Window/}).waitFor();
    const catalog = await page.waitForFunction(() => [...document.querySelectorAll('.scroller-container')]
        .find(e => e.offsetWidth === 1024 && e.offsetHeight === 700 && e.scrollHeight > e.clientHeight));
    const box = await catalog.asElement().boundingBox();
    // The 1048×812 bezel surrounds a 1024×768 screen with a 68px app bar.
    const scale = Math.min((height - 160) / 812, width * 0.88 / 1048);
    const inset = (height - 812 * scale) / 2;
    assert(Math.abs(box.width - 1024 * scale) < 2 && Math.abs(box.height - 700 * scale) < 2);
    assert(Math.abs(box.x + box.width / 2 - width / 2) < 2, 'tablet centered horizontally');
    assert(Math.abs(box.y - 98 * scale - inset) < 8, 'tablet top inset');
    assert(Math.abs(height - box.y - box.height - 14 * scale - inset) < 8, 'tablet bottom inset');

    const offset = () => outer.evaluate(el => el.scrollTop + window.scrollY);
    const landing = await offset();
    await page.mouse.move(width / 2, height / 2);
    await page.mouse.wheel(0, 144);
    await page.waitForFunction(el => el.scrollTop >= 140, catalog);
    // The embedded catalog mounts nearby columns only. The far end must
    // still be reachable, including after leaving and returning to the row.
    const shelf = await page.waitForFunction(el => [...el.querySelectorAll('.scroller-container')]
        .find(row => row.scrollWidth > row.clientWidth), catalog);
    const checkEnd = end => page.waitForFunction(({shelf, first, last, end}) => {
        const titles = [...shelf.querySelectorAll('.native-leaf')].map(e => e.textContent.trim());
        const x = end ? shelf.scrollWidth - shelf.clientWidth : 0;
        return Math.abs(shelf.scrollLeft - x) < 2 && titles.includes(end ? last : first)
            && !titles.includes(end ? first : last);
    }, {shelf, first: films[0].title, last: films[9].title, end});
    await checkEnd(false);
    const span = await shelf.evaluate(el => el.scrollWidth - el.clientWidth);
    const row = await shelf.asElement().boundingBox();
    await page.mouse.move(width / 2, row.y + row.height / 2);
    await page.mouse.wheel(span, 0);
    await checkEnd(true);
    await page.mouse.wheel(0, 950);
    await page.waitForFunction(el => el.scrollTop > 1000, catalog);
    await page.mouse.wheel(0, -950);
    await page.waitForFunction(el => Math.abs(el.scrollTop - 144) < 2, catalog);
    await checkEnd(true);
    await page.mouse.wheel(-span, 0);
    await checkEnd(false);
    await page.mouse.wheel(0, -72);
    await page.waitForFunction(el => Math.abs(el.scrollTop - 72) < 2, catalog);
    assert.equal(await offset(), landing, 'the embedded catalog consumes its own wheel gestures');
    await page.mouse.move(8, height * 0.75);
}

for (const [renderer, width] of [['gpu', 1280], ['cpu', 900]]) {
    test(`recordings survive repeated reversals and return from below the tablet (${renderer})`, async () => {
        const browser = await chromium.launch({channel: 'chrome'});
        try {
            // Half a viewport spans 222 film frames, or 111 samples at 30 fps.
            // Four pixels per sample keeps the expected frame exact on both paths.
            const height = 888;
            const page = await browser.newPage({viewport: {width, height}});
            const errors = [];
            page.on('pageerror', error => errors.push(error.message));
            const clips = page.locator(videos);
            await approach(page, page.locator('video[src$="/art.mp4"]'), renderer);
            await page.waitForFunction(selector => {
                const players = [...document.querySelectorAll(selector)];
                return players.length === 4 && players.every(v => v.readyState >= 2 && !v.seeking);
            }, videos);
            assert.deepEqual(await clips.evaluateAll(els => els.map(v => v.src.split('/').pop()).sort()),
                ['art.mp4', 'calculator.mp4', 'redo.mp4', 'scope.mp4']);
            assert(await clips.evaluateAll(els => els.every(v => v.muted && v.paused && !v.controls
                && v.poster === v.src.replace('.mp4', '.jpg') && getComputedStyle(v).objectFit === 'cover')));
            const players = await clips.elementHandles();
            const outer = await clips.first().evaluateHandle(v => v.closest('.scroller-container'));
            const frame = () => clips.first().evaluate(v => Math.round(v.currentTime * 30));
            for (let i = 0; i < 8 && await frame() === 0; i++) {
                await page.mouse.wheel(0, 64);
                await page.waitForTimeout(300);
            }
            const start = await frame();
            assert(start > 0 && start < 110, 'sample during the turn');
            const middle = 53;
            await page.mouse.wheel(0, (middle - start) * 4);
            await checkFrame(page, middle, true);
            // Step just past the landing so rounding the first sample cannot leave
            // the live app one or two pixels short of the end of the turn.
            const toLanding = (111 - middle) * 4 + 3;
            for (let turn = 0; turn < 3; turn++) {
                await page.mouse.wheel(0, toLanding);
                await checkFrame(page, 110, false);
                if (turn === 0) await checkLiveTablet(page, outer);
                await page.mouse.wheel(0, -toLanding);
                await checkFrame(page, middle, true);
                assert(await page.evaluate(els => els.every(v => v.isConnected), players),
                    'all four players remain mounted across tablet landings');
            }

            const beyondChapter = height * 1.5;
            await page.mouse.wheel(0, beyondChapter);
            await clips.first().waitFor({state: 'detached'});
            assert.equal(await clips.count(), 0);
            assert(await page.evaluate(els => els.every(v => !v.isConnected), players));
            await page.mouse.wheel(0, -beyondChapter);
            await checkFrame(page, middle, true);
            assert.deepEqual(errors, []);
        } finally { await browser.close(); }
    });
}

test('compact reduced motion keeps the themed tablet link and launch action', async () => {
    const browser = await chromium.launch({channel: 'chrome'});
    try {
        const page = await browser.newPage({
            viewport: {width: 390, height: 844}, reducedMotion: 'reduce', hasTouch: true,
        });
        const tablet = page.locator('img[src*="assets/paxflix/tablet"]');
        for (const file of ['tablet.jpg', 'tablet-light.jpg']) {
            if (file === 'tablet-light.jpg') {
                await page.evaluate(() => localStorage.setItem('pax-site-theme', 'light'));
            }
            await approach(page, tablet);
            await page.waitForFunction(file => [...document.images].some(img =>
                img.complete && img.naturalWidth > 0 && img.src.endsWith('/assets/paxflix/' + file)), file);
            assert.equal(await page.locator(videos).count(), 0);
            assert.equal(await page.getByRole('button', {name: /^Full Window/}).count(), 0);
            await page.getByRole('button', {name: /^Try Paxflix/}).waitFor();
        }
    } finally { await browser.close(); }
});
