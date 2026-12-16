// PAX_SITE_URL must serve the GPU website. Check the pixels of the moving
// sheet, since an opaque DOM backdrop can still have a hole in its mask.
const {test} = require('node:test');
const assert = require('node:assert/strict');
const {chromium, devices} = require('playwright');

async function inspectPaper(data) {
    const bytes = Uint8Array.from(atob(data), c => c.charCodeAt(0));
    const image = await createImageBitmap(new Blob([bytes], {type: 'image/png'}));
    const {width, height} = image;
    const ctx = new OffscreenCanvas(width, height).getContext('2d');
    ctx.drawImage(image, 0, 0);
    image.close();
    const pixels = ctx.getImageData(0, 0, width, height).data;
    const at = (x, y, rgb) => rgb.every((v, i) => Math.abs(pixels[(y * width + x) * 4 + i] - v) < 5);
    // The selected white tab and the idle gray tab are 36px tall.
    // Locate their shared bottom edge from the image itself.
    const tabs = row => [12, 30, 70, 142].every(x => at(x, row, [255, 255, 255])
        && at(x + 160, row, [38, 38, 38]));
    for (let y = 109; y < height - 24; y++) {
        if (!tabs(y) || !tabs(y - 3) || !tabs(y - 30) || tabs(y + 2)) continue;
        // Sample the empty margin outside the glyphs, including across
        // horizontal tile edges. Both margins should be Solarized base03.
        let misses = 0;
        for (let row = y + 6; row < height - 8; row += 3) {
            if (!at(6, row, [0, 43, 54])) misses++;
        }
        for (let x = 6; x < width - 6; x += 3) {
            if (!at(x, y + 8, [0, 43, 54])) misses++;
        }
        return {y, misses};
    }
}

test('View Source keeps opaque paper under the code as the phone sheet opens', async () => {
    const browser = await chromium.launch({channel: 'chrome'});
    try {
        const page = await browser.newPage({...devices['iPhone 13'], viewport: {width: 440, height: 796}});
        await page.goto(new URL('/?pax_renderer=gpu', process.env.PAX_SITE_URL).href);
        await page.waitForFunction(() => document.querySelector('.pax-loading-overlay')?.hidden ||
            document.querySelector('[data-pax-loading="active"]'), null, {timeout: 90000});
        const client = await page.context().newCDPSession(page);
        const frames = [];
        client.on('Page.screencastFrame', ({sessionId, data}) => {
            client.send('Page.screencastFrameAck', {sessionId}).catch(() => {});
            frames.push(data);
        });
        await client.send('Page.startScreencast', {format: 'png', maxWidth: 440, maxHeight: 796});
        await page.getByRole('button', {name: 'VIEW SOURCE', exact: true}).first().tap();
        await page.waitForFunction(() => [...document.querySelectorAll('.native-leaf')].some(el =>
            el.textContent === 'Build user interfaces' && Math.abs(el.getBoundingClientRect().top - 24) < 1));
        await page.waitForTimeout(300);
        await client.send('Page.stopScreencast');
        const samples = [];
        for (const data of frames) {
            const sample = await page.evaluate(inspectPaper, data);
            if (sample) samples.push(sample);
        }
        assert.ok(samples.some(s => s.y > 120), 'inconclusive capture, missing the moving sheet');
        assert.ok(samples.some(s => s.y <= 111), 'missing the settled sheet');
        assert.deepEqual(samples.filter(s => s.misses), []);
    } finally {
        await browser.close();
    }
});
