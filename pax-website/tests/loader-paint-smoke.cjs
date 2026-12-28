// Run against a locally packaged release. Keep both external resources pending
// so a fast loopback response cannot hide a render-blocking stylesheet.
const {test} = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');
const {chromium} = require('playwright');

test('the packaged logo and bar paint before CSS or JavaScript arrives', async () => {
    const site = path.resolve(process.env.PAX_TEST_SITE);
    const browser = await chromium.launch({channel: process.env.PAX_TEST_BROWSER || 'chrome'});
    try {
        for (const route of ['/', '/paxflix/', '/oscilloscope/']) {
            const page = await browser.newPage({
                viewport: {width: 800, height: 600}, reducedMotion: 'reduce',
            });
            const documentUrl = 'http://localhost' + route;
            const requests = [];
            await page.route('**/*', interception => {
                const url = interception.request().url();
                if (url === documentUrl) {
                    return interception.fulfill({path: path.join(site, route, 'index.html')});
                }
                if (/\/pax-interface-web\.(css|js)$/.test(url)) {
                    requests.push(url);
                    return; // Intentionally unanswered until the page closes.
                }
                return interception.abort();
            });
            await Promise.all([
                page.waitForRequest('**/pax-interface-web.css'),
                page.waitForRequest('**/pax-interface-web.js'),
                page.goto(documentUrl, {waitUntil: 'commit'}),
            ]);
            await page.waitForFunction(() => performance.getEntriesByName('first-contentful-paint').length);
            // The preload scanner can find the script before the parser
            // reaches its element while the body stylesheet is pending.
            const prefix = new URL('.', requests[0]).href;
            assert.match(prefix, /^http:\/\/localhost\/_pax\/releases\/v2\/[a-f0-9]{64}\/$/);
            assert.deepEqual(requests.sort(), [prefix + 'pax-interface-web.css', prefix + 'pax-interface-web.js']);
            const shot = await page.screenshot({clip: {x: 300, y: 220, width: 200, height: 160}});
            const pixels = await page.evaluate(async bytes => {
                const bitmap = await createImageBitmap(new Blob([bytes], {type: 'image/png'}));
                const ctx = new OffscreenCanvas(200, 160).getContext('2d');
                ctx.drawImage(bitmap, 0, 0);
                const red = (x, y, w, h) => ctx.getImageData(x, y, w, h).data.filter((_, i) => i % 4 === 0);
                return {
                    logo: red(0, 0, 200, 100).filter(v => v > 200).length,
                    fill: red(8, 136, 184, 1).filter(v => v > 200).length,
                    track: red(48, 136, 1, 1)[0],
                };
            }, new Uint8Array(shot));
            assert.ok(pixels.logo > 3000 && pixels.logo < 5000);
            assert.ok(pixels.fill >= 27 && pixels.fill <= 28);
            assert.equal(pixels.track, 49);
            await page.close();
        }
    } finally {
        await browser.close();
    }
});
