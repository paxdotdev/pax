// Run against a built website with PAX_SITE_URL and Playwright available.
const {test, before, after} = require('node:test');
const assert = require('node:assert/strict');
const {readFileSync} = require('node:fs');
const {resolve} = require('node:path');
const {chromium} = require('playwright');

let browser;
before(async () => { browser = await chromium.launch({channel: 'chrome'}); });
after(async () => { await browser?.close(); });

for (const touch of [false, true]) {
    test(`clipped filename reads once and rewinds on ${touch ? 'second tap' : 'mouse out'}`, async () => {
        const page = await browser.newPage({
            viewport: {width: touch ? 390 : 1280, height: 850},
            hasTouch: touch,
            colorScheme: touch ? 'light' : 'dark',
        });
        try {
            const url = new URL('/circuit-board/?pax_renderer=cpu', process.env.PAX_SITE_URL);
            await page.goto(url.href, {waitUntil: 'domcontentloaded'});
            await page.getByRole('button', {name: 'VIEW SOURCE', exact: true}).click({timeout: 120000});
            const label = page.locator('.native-leaf').getByText('circuit_board.pax', {exact: true});
            await label.waitFor();
            await page.waitForFunction(el => {
                const bar = el.closest('.scroller-container').getBoundingClientRect();
                return bar.right <= innerWidth - 30 && bar.width > 0;
            }, await label.elementHandle());
            const bar = page.locator('.scroller-container').filter({has: label}).last();
            const title = bar.getByText('CircuitBoard', {exact: true});
            const weight = el => Number(getComputedStyle(el).fontWeight);
            assert.ok(await title.evaluate(weight) > await label.evaluate(weight),
                'the example title is bolder than the filenames');
            const start = await label.boundingBox();
            const x = start.x + 8, y = start.y + start.height / 2;
            if (touch) await page.touchscreen.tap(x, y);
            else await page.mouse.move(x, y);
            await page.waitForFunction(({el, x}) => el.getBoundingClientRect().x < x - 12,
                {el: await label.elementHandle(), x: start.x}, {timeout: 4000});
            await page.waitForTimeout(2200);
            const end = await label.boundingBox();
            await page.waitForTimeout(350);
            assert.ok(Math.abs((await label.boundingBox()).x - end.x) < 1, 'holds at the end');
            if (touch) await page.touchscreen.tap(x, y);
            else await page.mouse.move(1, 400);
            await page.waitForFunction(({el, x}) => Math.abs(el.getBoundingClientRect().x - x) < 1,
                {el: await label.elementHandle(), x: start.x}, {timeout: 1500});
        } finally {
            await page.close();
        }
    });
}

for (const [route, directory, first, second] of [
    ['paxflix', 'examples/paxflix/src', 'lib.pax', 'lib.rs'],
    ['calculator', 'examples/calculator/src', 'lib.pax', 'lib.rs'],
    ['oscilloscope', 'examples/led-oscilloscope/src', 'lib.pax', 'lib.rs'],
    ['art', 'pax-film/art/src', 'art.pax', 'lib.rs'],
    ['circuit-board', 'examples/fixtures/circuit-board/src', 'circuit_board.pax', 'circuit_board.rs'],
    ['redo', 'pax-website/src', 'redo.pax', 'redo.rs'],
    ['living-quilt', 'examples/living-quilt/src', 'lib.pax', 'lib.rs'],
    ['print-room', 'pax-website/src/feature_gallery', 'feature_poster.pax', 'instrument_ink.pax'],
]) test(`/${route}/ opens, switches and closes the example's own source`, async () => {
    const page = await browser.newPage({viewport: {width: 1280, height: 850}});
    try {
        await page.goto(new URL(`/${route}/`, process.env.PAX_SITE_URL).href, {waitUntil: 'domcontentloaded'});
        const button = name => page.getByRole('button', {name, exact: true});
        const tab = file => page.locator('.native-leaf').getByText(file, {exact: true});
        const code = page.locator('.native-leaf pre[data-pax-code-markup="example-host"]');
        const checkSource = async file => {
            const expected = readFileSync(resolve(__dirname, '../..', directory, file), 'utf8').trimEnd();
            await code.filter({hasText: expected.slice(0, 80)}).waitFor();
            assert.ok((await code.textContent()).trimEnd() === expected, `source matches ${directory}/${file}`);
        };
        await button('VIEW SOURCE').click({timeout: 120000});
        await tab(first).waitFor();
        await checkSource(first);
        // The native text labels sit over Pax canvas hit targets. Wait for the drawer to settle.
        await tab(second).scrollIntoViewIfNeeded();
        await tab(second).click({force: true});
        await checkSource(second);
        if (route === 'circuit-board') {
            // Revealing the second file scrolls the title off the leading edge.
            // The title and first file fit together when we return.
            await tab(first).click({force: true});
            await checkSource(first);
            await page.waitForFunction(el => el.closest('.scroller-container').scrollLeft === 0,
                await tab(first).elementHandle(), {timeout: 3000});
            const last = 'circuit_traffic.rs';
            await tab(last).scrollIntoViewIfNeeded();
            await tab(last).click({force: true});
            await checkSource(last);
            await button('Expand source').click();
            await code.nth(1).waitFor();
            await page.waitForFunction(() => [...document.querySelectorAll('pre[data-pax-code-markup]')].some(pre => {
                const box = pre.closest('.scroller-container').getBoundingClientRect();
                return box.width >= innerWidth - 1 && box.y < 49;
            }));
            assert.ok(await tab(last).evaluateAll(labels => labels.some(label => {
                const strip = label.closest('.scroller-container').getBoundingClientRect();
                const file = label.getBoundingClientRect();
                return strip.width > innerWidth / 2 && file.left >= strip.left && file.right <= strip.right + 1;
            })), 'expanded strip reveals the selected tab');
            assert.ok((await code.first().textContent()) === (await code.last().textContent()));
            await button('×').click();
            await code.nth(1).waitFor({state: 'detached'});
            await checkSource(last);
        }
        await button('×').click();
        await code.waitFor({state: 'detached'});
        await button('VIEW SOURCE').waitFor();
    } finally {
        await page.close();
    }
});
