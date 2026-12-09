// Run with Playwright and PAX_SITE_URL pointing at a website with a staged blog.
const assert = require('node:assert/strict');
const {test} = require('node:test');
const {chromium} = require('playwright');

test('the blog logo opens the website root before and after Pax enhancement', async () => {
    const root = new URL('/', process.env.PAX_SITE_URL).href;
    const browser = await chromium.launch({channel: 'chrome'});
    try {
        for (const javaScriptEnabled of [false, true]) {
            const page = await browser.newPage({javaScriptEnabled});
            await page.goto(new URL('/blog/', root).href);
            if (javaScriptEnabled) await page.waitForSelector('[data-pax-ready="true"]');
            // After enhancement the HTML nav is visually clipped; click the
            // actual painted logo, not a programmatically activated HTML link.
            const box = await page.locator('.pax-home').boundingBox();
            await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
            await page.waitForURL(root, {waitUntil: 'commit'});
            assert.equal(page.url(), root);
            await page.close();
        }
    } finally { await browser.close(); }
});
