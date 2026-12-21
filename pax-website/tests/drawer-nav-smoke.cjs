// Run against a built local site with PAX_SITE_URL and Playwright available.
const {test} = require('node:test');
const assert = require('node:assert/strict');
const {chromium} = require('playwright');

test('hero and returning navigation links keep the pointer over their labels and icon', async () => {
    const browser = await chromium.launch({channel: 'chrome', args: ['--enable-gpu']});
    try {
        const page = await browser.newPage({viewport: {width: 1280, height: 760}});
        const url = new URL('/?pax_renderer=gpu', process.env.PAX_SITE_URL);
        await page.route('**/*', route => new URL(route.request().url()).origin === url.origin
            ? route.continue() : route.abort());
        await page.goto(url.href, {waitUntil: 'domcontentloaded'});
        await page.waitForFunction(() => document.querySelector('.pax-loading-overlay')?.hidden
            || document.querySelector('[data-pax-loading="active"]'), null, {timeout: 120000});
        const pointer = expected => page.waitForFunction(on => {
            return (document.querySelector('.pax-mount').style.cursor === 'pointer') === on;
        }, expected, {timeout: 3000});
        const hover = async (label, scroll = 0) => {
            // Clear any hover first so the previous link can't satisfy this check.
            await page.mouse.move(80, 350);
            await pointer(false);
            if (scroll) await page.mouse.wheel(0, scroll);
            const center = await page.waitForFunction(({label, docked}) => {
                for (const el of document.querySelectorAll('.native-leaf:not(.scroller-container)')) {
                    if (label === 'icon' ? !el.querySelector(':scope > img[src*="github-invertocat"]')
                        : el.textContent.trim() !== label) continue;
                    if (!el.checkVisibility({visibilityProperty: true, opacityProperty: true})) continue;
                    const r = el.getBoundingClientRect();
                    // During a crossing both copies can be in view. Let the
                    // destination reach its resting position before aiming.
                    if (r.width && r.bottom < innerHeight && (docked
                        ? Math.abs(r.top - 18) < 1 && r.height === 44 : r.top > innerHeight / 2))
                        return [r.left + r.width / 2, r.top + r.height / 2];
                }
            }, {label, docked: scroll > 0});
            await page.mouse.move(...await center.jsonValue());
            await pointer(true);
        };
        const follow = page.getByRole('button', {name: 'Follow', exact: true, includeHidden: true});
        const parked = async () => {
            // The navigation artwork is mounted outside the viewport. Only
            // the hero action can be reached, and there is no parked tab stop.
            await follow.waitFor({state: 'detached'});
            const target = await page.waitForFunction(() => {
                for (const leaf of document.querySelectorAll('.native-leaf')) {
                    if (leaf.textContent !== 'Get Started') continue;
                    const bar = leaf.closest('.scroller-container');
                    if (!bar || bar.getBoundingClientRect().bottom > 0) continue;
                    const {x, width} = leaf.getBoundingClientRect();
                    if (!width) continue;
                    const focusable = bar.querySelector(
                        'button, a[href], input, select, textarea, [contenteditable=true], [tabindex]:not([tabindex="-1"])');
                    return {x: x + width / 2, focusable: focusable?.tagName ?? null};
                }
            });
            const {x, focusable} = await target.jsonValue();
            assert.equal(focusable, null);
            await page.mouse.move(x, 40);
            await pointer(false);
        };
        await parked();
        for (const label of ['Get Started', 'GitHub', 'icon']) await hover(label);
        for (const scroll of [342, -342, 342]) {
            await hover('Get Started', scroll);
            if (scroll > 0) await follow.waitFor({state: 'visible'});
            else await parked();
        }
    } finally {
        await browser.close();
    }
});

test('only a full-screen hero source sheet suppresses the scroll navigation', async () => {
    const browser = await chromium.launch({channel: 'chrome'});
    try {
        const page = await browser.newPage({viewport: {width: 1280, height: 850}});
        const url = new URL('/?pax_renderer=cpu', process.env.PAX_SITE_URL);
        await page.route('**/*', route => new URL(route.request().url()).origin === url.origin
            ? route.continue() : route.abort());
        await page.goto(url.href);
        await page.waitForSelector('[data-pax-loading="active"]', {timeout: 120000});
        const heroTitle = page.locator('.native-leaf').filter({hasText: /^Build user interfaces$/});
        const waitForNav = visible => page.waitForFunction(expected => {
            const docked = [...document.querySelectorAll('.native-leaf')].some(el => {
                if (el.textContent !== (innerWidth < 760 ? 'Open menu' : 'Follow')) return false;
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
        const island = await page.getByRole('button', {name: 'Follow', exact: true}).evaluate(el => {
            const surface = el.closest('.scroller-container');
            const {x, y, width, height} = surface.getBoundingClientRect();
            const links = [...surface.querySelectorAll('.native-leaf')].filter(link => link.textContent.trim())
                .sort((a, b) => a.getBoundingClientRect().left - b.getBoundingClientRect().left);
            const docsLeft = links[0].getBoundingClientRect().left - x;
            return {x, y, width, height, docsLeft, labels: links.map(link => link.textContent.trim()),
                coversGutter: surface.contains(document.elementFromPoint(8, 35))};
        });
        assert.deepEqual(island, {x: 403, y: 14, width: 474, height: 52, docsLeft: 112,
            labels: ['Docs', 'GitHub', 'Follow', 'Get Started'], coversGutter: false});

        // The same open drawer becomes a viewport-sized sheet at compact widths.
        await page.setViewportSize({width: 390, height: 850});
        await page.waitForFunction(() => [...document.querySelectorAll('.native-leaf')].some(el =>
            el.textContent === 'Build user interfaces' && Math.abs(el.getBoundingClientRect().top - 8) < 2));
        await waitForNav(false);
        await page.getByRole('button', {name: '×', exact: true}).filter({visible: true}).first().click();
        await heroTitle.waitFor({state: 'detached'});
        await waitForNav(true);
    } finally {
        await browser.close();
    }
});
