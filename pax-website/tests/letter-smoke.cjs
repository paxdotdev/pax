// Run with PAX_SITE_URL pointing to the managed site preview and Playwright installed.
const {test} = require('node:test');
const assert = require('node:assert/strict');
const {chromium} = require('playwright');

test('the mobile letter tilts on outside taps and flattens for reading without blocking the acrostic', async () => {
    const browser = await chromium.launch({channel: 'chrome'});
    try {
        const page = await browser.newPage({
            viewport: {width: 390, height: 844}, hasTouch: true, reducedMotion: 'no-preference',
        });
        const url = new URL('/?pax_renderer=gpu', process.env.PAX_SITE_URL);
        await page.route('**/*', route => new URL(route.request().url()).origin === url.origin
            ? route.continue() : route.abort());
        const metadata = await page.request.get(new URL('/route-metadata.json', url).href);
        const article = (await metadata.json()).documents['/'];
        assert.equal(article.match(/<h2>A love letter to the pixel<\/h2>/g)?.length, 1);
        assert.equal(article.match(/<a href="https:\/\/github.com\/paxdotdev\/pax">Check out Pax on GitHub/g)?.length, 1);
        await page.goto(url.href, {waitUntil: 'domcontentloaded'});
        await page.waitForFunction(() => document.querySelector('.pax-loading-overlay')?.hidden
            || document.querySelector('[data-pax-loading="active"]'), null, {timeout: 120000});
        await page.evaluate(() => scrollTo(0, document.documentElement.scrollHeight));
        const tape = page.getByRole('button', {name: 'Spin the acrostic'});
        await tape.waitFor({state: 'attached'});
        await tape.evaluate(button => {
            const box = button.getBoundingClientRect();
            scrollBy(0, box.top + (box.height - innerHeight) / 2);
        });

        const link = page.locator('.pax-mount').getByRole('link', {name: /Check out Pax on GitHub/});
        await link.waitFor();
        assert.equal(await link.getAttribute('href'), 'https://github.com/paxdotdev/pax');
        // Check the native hit target after it clears the V, without following the link.
        await link.click({trial: true});
        // The text should settle in the middle of the stage, not hang above the pocket.
        await page.waitForFunction(button => {
            const stage = button.getBoundingClientRect();
            const heading = [...document.querySelectorAll('.pax-mount .native-leaf')]
                .find(el => el.textContent === 'A love letter to the pixel');
            const link = [...document.querySelectorAll('.pax-mount a')]
                .find(el => el.textContent.includes('Check out Pax on GitHub'));
            if (!heading || !link) return false;
            const top = heading.getBoundingClientRect().top;
            const bottom = link.getBoundingClientRect().bottom;
            return Math.abs((top + bottom - stage.top - stage.bottom) / 2) < 8;
        }, await tape.elementHandle());
        // The native copy shares the paper's rotation. Aim above the sheet,
        // then touch the copy itself: the flat pose restores its full height.
        const note = page.locator('.native-leaf').filter({hasText: /^Pax is free and open source\.$/}).first();
        const boxAtRest = await note.boundingBox();
        await page.touchscreen.tap(195, 110);
        await page.waitForFunction(({el, height}) =>
            el.getBoundingClientRect().height < height * 0.998,
            {el: await note.elementHandle(), height: boxAtRest.height});
        await page.touchscreen.tap(195, boxAtRest.y + boxAtRest.height / 2);
        await page.waitForFunction(({el, height}) =>
            Math.abs(el.getBoundingClientRect().height - height) < 0.005,
            {el: await note.elementHandle(), height: boxAtRest.height});
        const box = await tape.boundingBox();
        await tape.click({position: {x: box.width / 2, y: box.height * 0.8}});
        await link.click({trial: true});
    } finally {
        await browser.close();
    }
});
