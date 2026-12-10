// Run against a built website with PAX_SITE_URL and Playwright available.
const assert = require('node:assert/strict');
const {test} = require('node:test');
const {chromium, devices} = require('playwright');

async function scrollToCube(page, prompt) {
    const {height} = page.viewportSize();
    // Offscreen sections mount as the visitor scrolls; the label need not
    // exist yet. Wheel over the page gutter, outside the embedded source viewer.
    await page.mouse.move(12, height * 0.75);
    for (let step = 0; step < 40; step++) {
        const box = (await prompt.count()) ? await prompt.boundingBox() : null;
        const dy = box ? box.y + box.height / 2 - height / 2 : height / 3;
        if (box && Math.abs(dy) < 40) return box;
        await page.mouse.wheel(0, Math.max(-height / 3, Math.min(height / 3, dy)));
        await page.waitForTimeout(250);
    }
    assert.fail('the cube did not come into view after scrolling from the hero');
}

for (const [renderer, mobile] of [['gpu', false], ['gpu', true], ['cpu', true]]) {
    test(`Increment Cube counts each ${mobile ? 'tap' : 'click'} once (${renderer})`, async () => {
        const browser = await chromium.launch({channel: 'chrome'});
        try {
            const page = await browser.newPage(mobile ? devices['iPhone 13'] : {viewport: {width: 1440, height: 900}});
            await page.goto(new URL('/?pax_renderer=' + renderer, process.env.PAX_SITE_URL).href);
            await page.waitForFunction(() => document.querySelector('.pax-loading-overlay')?.hidden
                || document.querySelector('[data-pax-loading="active"]'), null, {timeout: 120000});
            const prompt = page.locator('.native-leaf').filter({hasText: mobile ? /^Tap Me$/ : /^Click Me$/});
            const box = await scrollToCube(page, prompt);
            assert(box && box.width > 0 && box.height > 0);
            const x = box.x + box.width / 2, y = box.y + box.height / 2;
            for (const expected of [1, 2]) {
                if (mobile) await page.touchscreen.tap(x, y);
                else await page.mouse.click(x, y);
                // Sample after the one-second roll, not as the label crosses center in flight.
                await page.waitForTimeout(1200);
                await page.waitForFunction(([expected, x, y]) =>
                    Array.from(document.querySelectorAll('.native-leaf')).some(node => {
                        if (node.textContent.trim() !== String(expected)) return false;
                        for (let el = node; el; el = el.parentElement) {
                            if (Number(getComputedStyle(el).opacity) === 0) return false;
                        }
                        const r = node.getBoundingClientRect();
                        return r.width > 0 && r.height > 0
                            && x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
                    }), [expected, x, y], {timeout: 6000});
                // In 3D the invitation is still on the far face at 1. At 2
                // the same face returns with a number. CPU has just one face.
                assert.equal(await prompt.count(), renderer === 'gpu' && expected === 1 ? 1 : 0);
                const visiblePrompt = await prompt.evaluateAll(nodes => nodes.some(node => {
                    for (let el = node; el; el = el.parentElement) {
                        if (Number(getComputedStyle(el).opacity) === 0) return false;
                    }
                    return node.getBoundingClientRect().width > 0;
                }));
                assert.equal(visiblePrompt, false);
            }
        } finally {
            await browser.close();
        }
    });
}
