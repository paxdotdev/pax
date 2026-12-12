// Run against the local website with PAX_SITE_URL and Playwright available.
const assert = require('node:assert/strict');
const {test} = require('node:test');
const {chromium} = require('playwright');

test('the selected heading scrolls with the page independently of the canvas sequence', async () => {
    const browser = await chromium.launch({channel: 'chrome', args: ['--enable-unsafe-webgpu', '--enable-unsafe-swiftshader']});
    try {
        const page = await browser.newPage({viewport: {width: 720, height: 820}, reducedMotion: 'reduce'});
        await page.goto(new URL('/?pax_renderer=cpu', process.env.PAX_SITE_URL).href);
        const heading = page.locator('.native-leaf').filter({hasText: /^Exquisitely steerable$/}).first();
        await page.waitForFunction(() => [...document.querySelectorAll('.scroller-container')]
            .some(el => el.scrollHeight - el.clientHeight > 2000));
        const scroller = await page.evaluateHandle(() => [...document.querySelectorAll('.scroller-container')]
            .sort((a, b) => (b.scrollHeight - b.clientHeight) - (a.scrollHeight - a.clientHeight))[0]);
        const advance = async delta => {
            await scroller.evaluate((el, delta) => { el.scrollTop += delta; }, delta);
            await page.waitForTimeout(360);
        };
        // The layout before this section changes as the gallery mounts.
        const snippet = page.locator('.native-leaf').filter({hasText: /^Try it in Codex or Claude Code:$/}).first();
        for (let i = 0; i < 30; i++) {
            const box = await snippet.boundingBox({timeout: 300}).catch(() => null);
            if (box && box.y > 100 && box.y < 750) break;
            await advance(box ? Math.max(-450, Math.min(450, box.y - 490)) : 450);
        }
        // Reduced motion holds the finished scene at every scroll position.
        const picker = page.getByRole('button', {name: 'Choose color', exact: true}).first();
        await picker.waitFor();
        const sample = async () => ({
            top: (await heading.boundingBox()).y,
            scroll: await scroller.evaluate(el => el.scrollTop),
        });
        const start = await sample();
        for (const delta of [80, -80]) {
            const before = await sample();
            await scroller.evaluate(async (el, delta) => {
                el.scrollTop += delta;
                await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
            }, delta);
            await picker.waitFor();
            const after = await sample();
            assert.equal(after.scroll - before.scroll, delta);
            assert(Math.abs(after.top - before.top + after.scroll - before.scroll) < 3);
        }
        assert(Math.abs((await sample()).top - start.top) < 3);
    } finally {
        await browser.close();
    }
});
