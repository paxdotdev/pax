// Run against a built website with PAX_SITE_URL and Playwright available.
const assert = require('node:assert/strict');
const {test} = require('node:test');
const {chromium, devices} = require('playwright');

async function scrollToCube(page, prompt, animated) {
    const {height} = page.viewportSize();
    // The intrinsic filename width is fractional; offsetWidth rounds to whole pixels.
    const tab = page.locator('.native-leaf:not(.scroller-container)').filter({hasText: /^increment\.pax$/});
    await page.mouse.move(3, height * 0.75);
    if (animated) {
        // Stop with the top of the resting book still below the fold.
        // The turn must finish without another scroll, even on stacked pages.
        const intro = page.locator('.native-leaf:not(.scroller-container)').filter({hasText: /^With this simple/});
        const bottom = () => intro.evaluate(e => e.getBoundingClientRect().bottom);
        const stop = Math.round(height * 0.94);
        await page.mouse.wheel(0, Math.round(await bottom()) - stop);
        await page.waitForFunction(e => {
            const r = e.getBoundingClientRect();
            return r.width > 0 && Math.abs(r.width - e.offsetWidth) <= 0.5
                && Math.abs(r.height - e.offsetHeight) < 0.01;
        }, await tab.elementHandle(), {timeout: 8000});
        assert(Math.abs(await bottom() - stop) < 2, 'the page stayed still during the turn');
        assert.equal(await page.locator('video').count(), 0, 'the ring stays unloaded during the turn');
    }
    for (let step = 0; step < 40; step++) {
        const box = (await prompt.count()) ? await prompt.boundingBox() : null;
        const readable = await tab.evaluateAll(tabs => tabs.some(tab => {
            const r = tab.getBoundingClientRect();
            return r.width > 0 && Math.abs(r.width - tab.offsetWidth) <= 0.5
                && Math.abs(r.height - tab.offsetHeight) < 0.01
                && r.top >= 0 && r.bottom + 75 < innerHeight;
        }));
        if (readable && box?.width && box.y > 0 && box.y + box.height < height) return box;
        // On a first visit the tab can land before the cube's native prompt
        // mounts. Keep the spread in view and remeasure both before tapping.
        if (animated && readable && !box?.width) {
            await prompt.waitFor({state: 'visible', timeout: 6000});
            continue;
        }
        // An already-open spread can arrive before its native tab strip mounts.
        // Hold the cube in the top half until the source is ready for input.
        const delta = !animated && box?.width
            ? box.y + box.height / 2 - height * 0.32 : height / 6;
        if (Math.abs(delta) > 2) await page.mouse.wheel(0, Math.round(delta));
        await page.waitForTimeout(300);
    }
    assert.fail('the open spread did not come into view after scrolling from the hero');
}

for (const [renderer, mobile, reduced = false] of [
    ['gpu', false], ['gpu', true], ['gpu', true, true], ['cpu', true],
]) {
    const animated = renderer === 'gpu' && !reduced;
    test(`Increment Cube counts each ${mobile ? 'tap' : 'click'} once (${renderer}${reduced ? ', reduced motion' : ''})`, async () => {
        const browser = await chromium.launch({channel: 'chrome'});
        try {
            const page = await browser.newPage({
                ...(mobile ? devices['iPhone 13'] : {viewport: {width: 1440, height: 900}}),
                reducedMotion: reduced ? 'reduce' : 'no-preference',
            });
            await page.goto(new URL('/?pax_renderer=' + renderer, process.env.PAX_SITE_URL).href);
            // On GPU the page accepts input as soon as the loader exits. For the
            // flat CPU fallback, exercise the fully mounted native controls.
            await page.waitForFunction(renderer =>
                document.querySelector('[data-pax-loading="active"]')
                || (renderer === 'gpu' && document.querySelector('.pax-loading-overlay')?.hidden),
                renderer, {timeout: 120000});
            const prompt = page.locator('.native-leaf:not(.scroller-container)').filter({hasText: mobile ? /^Tap Me$/ : /^Click Me$/});
            const box = await scrollToCube(page, prompt, animated);
            assert(box && box.width > 0 && box.height > 0);
            const x = box.x + box.width / 2, y = box.y + box.height / 2;
            // A mounted tag can still have a box while the page aperture is closed.
            const pane = await prompt.evaluateHandle(e => e.closest('.scroller-container'));
            const bounds = await pane.boundingBox();
            assert(bounds && x > bounds.x && x < bounds.x + bounds.width
                && y > bounds.y && y < bounds.y + bounds.height, 'the tag is inside the open cube surface');
            if (!animated) {
                // The flat layout leaves 24px below the copy. The stacked
                // page adds a 12px inset, or 13px on side-by-side pages.
                const intro = page.locator('.native-leaf:not(.scroller-container)').filter({hasText: /^With this simple/});
                const bottom = await intro.evaluate(e => e.getBoundingClientRect().bottom);
                const {width, height} = page.viewportSize();
                const inset = width < 900 && width < height ? 12 : 13;
                assert(Math.abs(bounds.y - bottom - inset - 24) < 2, 'the spread uses the already-open layout');
            }
            for (const expected of [1, 2]) {
                if (mobile) await page.touchscreen.tap(x, y);
                else await page.mouse.click(x, y);
                // Sample after the one-second roll, not as the label crosses center in flight.
                await page.waitForTimeout(1200);
                await page.waitForFunction(([expected, x, y]) =>
                    Array.from(document.querySelectorAll('.native-leaf:not(.scroller-container)')).some(node => {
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
            await verifyBookSource(page, animated, {x, y, paneId: await pane.getAttribute('pax_id')});
        } finally {
            await browser.close();
        }
    });
}

async function verifyBookSource(page, animated, cube) {
    await page.locator('.native-leaf').filter({hasText: /^room\.pax$/}).waitFor({state: 'attached'});
    const scene = page.locator('pre[data-pax-code-markup="example-host"]').filter({hasText: '<Group id=stage'});
    assert.match(await scene.textContent(), /<Room /);
    const tab = page.locator('.native-leaf').filter({hasText: /^lib\.rs$/});
    if (page.viewportSize().width >= 900) {
        // scrollIntoView alone bypasses the native wheel hit test.
        const strip = await tab.evaluateHandle(e => e.closest('.scroller-container'));
        const box = await strip.boundingBox();
        await page.mouse.move(box.x + box.width / 2, box.y + 24);
        await page.mouse.wheel(500, 0);
        await page.waitForFunction(e => e.scrollLeft > 0 && e.scrollLeft + e.clientWidth >= e.scrollWidth - 1,
            strip, {timeout: 4000});
        await page.mouse.wheel(-500, 0);
        await page.waitForFunction(e => e.scrollLeft === 0, strip, {timeout: 4000});
    }
    await tab.scrollIntoViewIfNeeded();
    // A native horizontal scroll moves the label before Pax receives the
    // scroll event and updates the canvas hit target under it.
    await page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
    const tabBox = await tab.boundingBox();
    await page.mouse.click(tabBox.x + tabBox.width / 2, tabBox.y + tabBox.height / 2);
    const code = page.locator('.native-leaf').filter({hasText: /^use pax_kit::\*;[\s\S]*pub struct IncrementCube/}).last();
    await code.waitFor({state: 'attached'});
    const inner = await code.evaluateHandle(e => e.closest('.scroller-container'));
    const outer = await inner.evaluateHandle(e => {
        for (let p = e.parentElement; p; p = p.parentElement) {
            if (p.classList.contains('scroller-container') && p.scrollHeight > p.clientHeight) return p;
        }
    });
    const pageOffset = () => outer.evaluate(e => e.scrollTop + window.scrollY);
    const homeY = await pageOffset();
    const view = await inner.boundingBox();
    // The printed area sits 12px inside the cover, or 13px after rotation.
    const {width, height} = page.viewportSize();
    const stacked = width < 900 && width < height;
    const edge = stacked ? 13 : (width < 900 ? 24 : width * 0.06) + 12;
    assert(Math.abs(width - view.x - view.width - edge) < 2, 'source follows the outer cover');
    if (stacked) assert(Math.abs(view.x - edge) < 2, 'stacked book uses both viewport edges');
    const visibleBottom = Math.min(view.y + view.height, page.viewportSize().height);
    assert(visibleBottom > view.y);
    await page.mouse.move(view.x + view.width / 2, (view.y + visibleBottom) / 2);
    await page.mouse.wheel(0, 225);
    await page.waitForFunction(e => e.scrollTop >= 220, inner);
    const sourceY = await inner.evaluate(e => e.scrollTop);
    assert.equal(await pageOffset(), homeY);

    await page.getByRole('button', {name: 'Expand source', exact: true}).click();
    const close = page.getByRole('button', {name: '×', exact: true}).filter({visible: true}).first();
    await close.waitFor();
    const sheet = await page.waitForFunction(() => Array.from(document.querySelectorAll('pre'))
        .filter(e => /^use pax_kit::\*;/.test(e.textContent))
        .map(e => e.closest('.scroller-container'))
        .find(e => {
            const r = e.getBoundingClientRect();
            return r.width >= innerWidth - 1 && r.y >= 0 && r.y < 180;
        }));
    await close.click();
    await page.waitForFunction(e => !e.isConnected, sheet);
    await close.waitFor({state: 'hidden'});
    assert.equal(await pageOffset(), homeY);
    if (!animated) return;

    // The cube's independent drawing surface must pass wheel input to the book.
    await page.mouse.move(cube.x, cube.y);
    // The open book belongs to the document. Its paper and native controls
    // should travel the same distance as the surrounding copy after landing.
    const button = page.getByRole('button', {name: 'Expand source', exact: true});
    const before = await button.boundingBox();
    await page.mouse.wheel(0, 64);
    await page.waitForFunction(({e, homeY}) => e.scrollTop + window.scrollY === homeY + 64, {e: outer, homeY});
    await page.waitForFunction(({e, y}) => Math.abs(e.getBoundingClientRect().y - y) < 1,
        {e: await button.elementHandle(), y: before.y - 64});
    await page.mouse.move(3, page.viewportSize().height / 2);
    await page.mouse.wheel(0, -(homeY + 64));
    await page.waitForFunction(e => e.scrollTop + window.scrollY === 0, outer);
    // At the shelf the source turns edge-on and the cube surface collapses.
    await page.waitForFunction(({source, paneId}) => {
        const r = source.getBoundingClientRect();
        const pane = document.querySelector(`.scroller-container[pax_id="${paneId}"]`);
        return r.width * r.height < 1 && (!pane || (pane.clientWidth === 0 && pane.clientHeight === 0));
    }, {source: inner, paneId: cube.paneId});
    await page.mouse.wheel(0, homeY);
    await page.waitForFunction(({e, homeY}) => e.scrollTop + window.scrollY === homeY, {e: outer, homeY});
    // The web chassis can recycle hidden native surfaces. Check the visible
    // reader and its offsets after reopening through the normal input path.
    await code.waitFor({state: 'visible'});
    const reopened = await code.evaluateHandle(e => e.closest('.scroller-container'));
    await page.waitForFunction(e => e.clientWidth > 0 && e.getBoundingClientRect().width >= e.clientWidth - 1, reopened);
    assert.equal(await reopened.evaluate(e => e.scrollTop), sourceY);
    assert.match(await code.textContent(), /pub struct IncrementCube/);
}
