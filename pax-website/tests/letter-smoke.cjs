// Run with PAX_SITE_URL pointing to the managed site preview and Playwright installed.
const {test} = require('node:test');
const assert = require('node:assert/strict');
const {chromium} = require('playwright');

for (const {name, width, height, reducedMotion, path} of [
    {name: 'desktop', width: 1280, height: 840},
    {name: 'mobile', width: 390, height: 844},
    {name: 'reduced motion', width: 390, height: 844, reducedMotion: 'reduce'},
    {name: 'short viewport', width: 844, height: 390},
    {name: 'CPU', width: 1280, height: 840, path: '/?pax_renderer=cpu'},
]) {
    test(`the letter stays readable above the Get started acrostic on ${name}`, async () => {
        const browser = await chromium.launch({channel: 'chrome'});
        try {
            const page = await browser.newPage({
                viewport: {width, height}, hasTouch: width < 900,
                reducedMotion: reducedMotion || 'no-preference',
            });
            const url = new URL(path || '/', process.env.PAX_SITE_URL);
            await page.route('**/*', route => new URL(route.request().url()).origin === url.origin
                ? route.continue() : route.abort());
            if (name === 'desktop') {
                const metadata = await page.request.get(new URL('/route-metadata.json', url).href);
                const article = (await metadata.json()).documents['/'];
                assert.equal(article.match(/<h2>A love letter to the pixel<\/h2>/g)?.length, 1);
                assert.equal(article.match(/<a href="https:\/\/github.com\/paxdotdev\/pax">Check out Pax on GitHub/g)?.length, 1);
            }
            await page.goto(url.href, {waitUntil: 'domcontentloaded'});
            await page.waitForFunction(() => document.querySelector('.pax-loading-overlay')?.hidden
                || document.querySelector('[data-pax-loading="active"]'), null, {timeout: 120000});
            await page.evaluate(() => scrollTo(0, document.documentElement.scrollHeight));
            const mount = page.locator('.pax-mount');
            const tape = mount.getByRole('button', {name: 'Spin the acrostic'});
            const link = mount.getByRole('link', {name: /Check out Pax on GitHub/});
            const note = mount.getByText('Pax is free and open source.', {exact: true}).first();
            const setup = mount.getByText('Get started', {exact: true}).first();
            // CPU text measurement and the first native scroll can land on different
            // frames. Check the three rectangles in one layout after the grid mounts.
            await page.waitForFunction(({grid, title, link}) => {
                const field = grid.getBoundingClientRect();
                const heading = title.getBoundingClientRect();
                const cta = link.getBoundingClientRect();
                return field.height > 0 && heading.height > 0 && cta.height > 0
                    && field.top <= heading.top && heading.bottom <= field.bottom
                    && cta.bottom < field.top;
            }, {
                grid: await tape.elementHandle(),
                title: await setup.elementHandle(),
                link: await link.elementHandle(),
            });

            await note.evaluate(el => scrollBy(0, el.getBoundingClientRect().y - innerHeight / 2));
            assert.equal(await link.getAttribute('href'), 'https://github.com/paxdotdev/pax');
            await link.click({trial: true});
            if (name === 'mobile') {
                // A tap in the water should leave the settled card and page in place.
                await page.waitForTimeout(4600);
                const before = await note.boundingBox();
                await page.touchscreen.tap(width / 2, 130);
                await page.waitForTimeout(450);
                const after = await note.boundingBox();
                assert(Math.abs(after.y - before.y) < 1 && Math.abs(after.height - before.height) < 1);
                await link.click({trial: true});
                await tape.click({position: {x: width / 2, y: 10}});
            }
        } finally {
            await browser.close();
        }
    });
}
