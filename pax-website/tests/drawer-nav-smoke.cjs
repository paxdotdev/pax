// Run against a built local site with PAX_SITE_URL and Playwright available.
const {test} = require('node:test');
const assert = require('node:assert/strict');
const {chromium} = require('playwright');

test('only a full-screen hero source sheet suppresses the scroll navigation', async () => {
    const browser = await chromium.launch({channel: 'chrome'});
    try {
        const page = await browser.newPage({viewport: {width: 1280, height: 850}});
        await page.goto(new URL('/?pax_renderer=cpu', process.env.PAX_SITE_URL).href);
        await page.waitForSelector('[data-pax-loading="active"]', {timeout: 120000});
        const heroTitle = page.locator('.native-leaf').filter({hasText: /^Build user interfaces$/});
        const waitForNav = visible => page.waitForFunction(expected => {
            const docked = [...document.querySelectorAll('.native-leaf')].some(el => {
                if (el.textContent !== 'Updates') return false;
                const r = el.getBoundingClientRect();
                return r.width > 0 && r.top >= 0 && r.bottom <= 80;
            });
            return docked === expected;
        }, visible, {timeout: 10000});

        await page.getByRole('button', {name: 'VIEW SOURCE', exact: true}).first().click();
        await heroTitle.waitFor();
        await waitForNav(false);
        // Scroll the preview, not the independently scrollable source code.
        await page.mouse.move(50, 750);
        await page.mouse.wheel(0, 950);
        await waitForNav(true);
        const island = await page.locator('.native-leaf').filter({hasText: /^Blog$/}).first().evaluate(el => {
            const surface = el.closest('.scroller-container');
            const {x, y, width, height} = surface.getBoundingClientRect();
            const blogLeft = el.getBoundingClientRect().left - x;
            return {x, y, width, height, blogLeft, coversGutter: surface.contains(document.elementFromPoint(8, 35))};
        });
        assert.deepEqual(island, {x: 369, y: 14, width: 542, height: 52, blogLeft: 112, coversGutter: false});

        // The same open drawer becomes a viewport-sized sheet at compact widths.
        await page.setViewportSize({width: 390, height: 850});
        await page.waitForFunction(() => [...document.querySelectorAll('.native-leaf')].some(el =>
            el.textContent === 'Build user interfaces' && Math.abs(el.getBoundingClientRect().y - 24) < 2));
        await waitForNav(false);
        await page.getByRole('button', {name: '×', exact: true}).filter({visible: true}).first().click();
        await heroTitle.waitFor({state: 'detached'});
        await waitForNav(true);
    } finally {
        await browser.close();
    }
});
