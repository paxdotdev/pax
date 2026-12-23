// Run with PAX_SITE_URL pointing at a local website and Playwright available.
const {test} = require('node:test');
const assert = require('node:assert/strict');
const {chromium} = require('playwright');

test('both halves of the live Redo card clear the backdrop during a flip', async () => {
    const browser = await chromium.launch({channel: 'chrome'});
    try {
        const page = await browser.newPage({
            viewport: {width: 430, height: 932}, reducedMotion: 'no-preference',
        });
        await page.goto(new URL('/redo/?pax_renderer=gpu', process.env.PAX_SITE_URL).href);
        await page.waitForSelector('[data-pax-loading="active"]', {timeout: 120000});
        const word = page.locator('.native-leaf').filter({hasText: /^(Bonjour…|Hello…)$/}).first();
        const box = await word.boundingBox();
        // The WebAssembly clock can be stepped while Chrome keeps presenting frames.
        const clock = await page.evaluateHandle(() => {
            let t = performance.now();
            performance.now = () => t;
            return ms => { t += ms; };
        });
        await page.getByRole('button', {name: 'Flip', exact: true}).click();
        const clip = {x: 195, y: Math.round(box.y) - 46, width: 40, height: 1};
        for (const [step, face] of [[215, 250], [130, 36]]) {
            await clock.evaluate((advance, ms) => advance(ms), step);
            // Both samples are in the foreshortened middle of the turn. A
            // coplanar backdrop hides one side even though text bounds rotate.
            await page.waitForFunction(({element, width, face}) => {
                const w = element.getBoundingClientRect().width;
                return w > width * 0.35 && w < width * 0.85
                    && element.textContent === (face === 250 ? 'Bonjour…' : 'Hello…');
            }, {element: await word.elementHandle(), width: box.width, face}, {timeout: 3000});
            const stripe = await page.screenshot({clip});
            const samples = await page.evaluate(async src => {
                const image = new Image();
                image.src = 'data:image/png;base64,' + src;
                await image.decode();
                const ctx = document.createElement('canvas').getContext('2d');
                ctx.drawImage(image, 0, 0);
                return [4, 35].map(x => ctx.getImageData(x, 0, 1, 1).data[0]);
            }, stripe.toString('base64'));
            assert(samples.every(v => Math.abs(v - face) < 4), 'expected both halves, got ' + samples);
        }
    } finally { await browser.close(); }
});
