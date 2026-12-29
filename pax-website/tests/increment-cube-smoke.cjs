// Run against a built website with PAX_SITE_URL and Playwright available.
const assert = require('node:assert/strict');
const {test} = require('node:test');
const {chromium, devices} = require('playwright');

const exampleButton = page => page.getByRole('button', {name: 'Demo', exact: true});
// The tag can have layout bounds before its face turns toward us.
// Allow for the 420 ms hold, 4.56 s entrance and the return to idle.
const entranceWait = 5410;

async function selectTitle(page, intro) {
    // Use real drag selection: a DOM Range alone won't detect a surface
    // intercepting pointer input over just the left side of the headline.
    const [first, last] = await intro.evaluate(e => {
        const range = document.createRange();
        range.selectNodeContents(document.createTreeWalker(e, NodeFilter.SHOW_TEXT).nextNode());
        const boxes = Array.from(range.getClientRects()).filter(r => r.width > 0);
        return [boxes[0], boxes.at(-1)].map(r => [r.left, r.right, r.top + r.height / 2]);
    });
    await page.mouse.move(first[0] + 3, first[2]);
    await page.mouse.down();
    await page.mouse.move(last[1] - 2, last[2], {steps: 20});
    await page.mouse.up();
    const selected = await page.evaluate(() => window.getSelection().toString());
    assert.equal(selected.trim(), 'A declarative language for interactive graphics');
    await page.evaluate(() => window.getSelection().removeAllRanges());
}

async function scrollToCube(page, prompt, animated, mobile, deviceMedia) {
    const {height} = page.viewportSize();
    // The intrinsic filename width is fractional; offsetWidth rounds to whole pixels.
    const tab = page.locator('.native-leaf:not(.scroller-container)').filter({hasText: /^lib\.pax$/});
    await page.mouse.move(3, height * 0.75);
    if (animated) {
        // The heading and button are centered together in the space below
        // the floating navigation. Align the sheet without clicking it.
        const intro = page.locator('.native-leaf:not(.scroller-container)').filter({hasText: /^A declarative language/}).first();
        const button = exampleButton(page);
        // The mobile sheet can be entirely below the fold. Its parked
        // scroller hides the native button until the sheet enters view.
        if (mobile) await page.evaluate(() => scrollTo(0, innerHeight * 0.8));
        await button.waitFor();
        // On short phones the minimum sheet height can put the charge strip
        // below the viewport even when the button is centered. Frame the seam.
        const stop = await button.evaluate(e =>
            Math.round(scrollY + e.closest('.scroller-container').getBoundingClientRect().bottom - innerHeight));
        await page.evaluate(y => scrollTo(0, y), stop);
        await page.waitForTimeout(500);
        assert(await button.isVisible(), 'scrolling into the section leaves the introduction in place');
        const partialExit = await button.evaluate(e => {
            const sheet = e.closest('.scroller-container').getBoundingClientRect();
            return Math.round(scrollY + sheet.bottom - 0.12 * Math.min(sheet.height, innerHeight));
        });
        const {x, y, width, height: diameter} = await button.boundingBox();
        const cx = x + width / 2, cy = y + diameter / 2;
        const heading = await intro.boundingBox();
        const subtitle = await page.locator('.native-leaf:not(.scroller-container)')
            .filter({hasText: /^Designed as a companion to Rust/}).first().boundingBox();
        if (mobile) {
            assert(Math.abs(cx - page.viewportSize().width / 2) < 2, 'the button is centered below the card');
            assert(y > subtitle.y + subtitle.height + 120, 'room for the downward marquee');
        } else {
            assert(x > heading.x + heading.width + 160, 'room for the rightward marquee');
            assert(cy > heading.y && cy < subtitle.y, 'the cap and card share a row');
            await selectTitle(page, intro);
        }
        // Sample a charge site away from the moving plunger.
        const edge = mobile
            ? {x: Math.round(page.viewportSize().width * 0.67) - 20, y: height - 40, width: 40, height: 32}
            : {x: page.viewportSize().width - 50, y: Math.round(height * 0.7), width: 40, height: 50};
        const seam = await page.screenshot({clip: edge});
        if (mobile) {
            const cdp = await page.context().newCDPSession(page);
            await cdp.send('Input.dispatchTouchEvent', {type: 'touchStart', touchPoints: [{x: cx, y: cy}]});
            await page.waitForTimeout(300);
            assert(seam.equals(await page.screenshot({clip: edge})), 'touching the cap does not fire the charges');
            await cdp.send('Input.dispatchTouchEvent', {type: 'touchCancel', touchPoints: []});
            await page.waitForTimeout(300);
            assert(await button.isVisible(), 'a cancelled touch leaves the button armed');
            assert(seam.equals(await page.screenshot({clip: edge})), 'a cancelled touch leaves the seam quiet');
            await page.touchscreen.tap(cx, cy);
        } else {
            // Light the cap without pressing it. At this scroll offset the
            // resting pointer is farther away than the light's radius.
            const clip = {x, y, width, height: diameter};
            await page.mouse.move(3, 3);
            await page.waitForTimeout(200);
            const unlit = await page.screenshot({clip});
            await page.mouse.move(cx, cy);
            await page.waitForTimeout(200);
            assert(!unlit.equals(await page.screenshot({clip})), 'the pointer light reaches the cap after page scroll');
            await page.mouse.down();
            await page.waitForTimeout(300);
            assert(await button.isVisible(), 'holding the button does not start the fold');
            assert(seam.equals(await page.screenshot({clip: edge})), 'holding the button does not fire the charges');
            await page.mouse.move(x - 20, cy);
            await page.mouse.up();
            await page.waitForTimeout(300);
            assert(await button.isVisible(), 'releasing outside the cap cancels activation');
            assert(seam.equals(await page.screenshot({clip: edge})), 'a cancelled press leaves the seam quiet');
            await page.mouse.click(cx, cy);
        }
        await button.waitFor({state: 'hidden', timeout: 3000});
        await page.waitForTimeout(240);
        assert(!seam.equals(await page.screenshot({clip: edge})), 'a successful release fires the charges');
        await page.waitForTimeout(entranceWait);
        await prompt.waitFor({state: 'visible', timeout: 6000});
        assert(Math.abs(await page.evaluate(() => scrollY) - stop) < 2, 'the page stayed still during the turn');
        assert.equal(await page.locator('video').count(), 0, 'the ring stays unloaded during the turn');
        if (mobile) assert.deepEqual(deviceMedia, [], 'no device media requested approaching or playing the first turn');
        // Leave a strip of the demo visible so the button must rearm via
        // the fade, not the immediate reset when the sheet is offscreen.
        // Test the left half of the cap, above the cube's resting area.
        // Target the page, not the full-width mobile source scroller.
        await page.evaluate(y => scrollTo(0, y), partialExit);
        await button.waitFor({timeout: 3000});
        await page.evaluate(y => scrollTo(0, y), stop);
        await page.waitForFunction(([button, y]) => Math.abs(button.getBoundingClientRect().y - y) < 1,
            [await button.elementHandle(), y]);
        // At 12% sheet visibility the carousel is centered and may load.
        // Count new requests from the return to the button, not that visit.
        deviceMedia.length = 0;
        const replayX = cx - width / 4;
        if (mobile) await page.touchscreen.tap(replayX, cy);
        else await page.mouse.click(replayX, cy);
        await button.waitFor({state: 'hidden', timeout: 3000});
        await page.waitForTimeout(entranceWait);
        if (mobile) {
            assert.deepEqual(deviceMedia, [], 'no device media requested during replay');
            assert.equal(await page.locator('video').count(), 0, 'the ring is unmounted during replay');
        }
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
        // mounts. Keep the demo in view and remeasure both before tapping.
        if (animated && readable && !box?.width) {
            await prompt.waitFor({state: 'visible', timeout: 6000});
            continue;
        }
        // An already-open demo can arrive before its native tab strip mounts.
        // Hold the cube in the top half until the source is ready for input.
        const delta = !animated && box?.width
            ? box.y + box.height / 2 - height * 0.32 : height / 6;
        if (Math.abs(delta) > 2) await page.mouse.wheel(0, Math.round(delta));
        await page.waitForTimeout(300);
    }
    assert.fail('the demo did not come into view after scrolling from the hero');
}

for (const [renderer, mobile, reduced = false] of [
    ['gpu', false], ['gpu', true], ['gpu', true, true], ['cpu', true],
]) {
    const animated = renderer === 'gpu' && !reduced;
    test(`Increment Cube counts each ${mobile ? 'tap' : 'click'} once (${renderer}${reduced ? ', reduced motion' : ''})`, async () => {
        const browser = await chromium.launch({channel: 'chrome'});
        try {
            const page = await browser.newPage({
                ...(mobile ? devices['iPhone 13'] : {viewport: {width: 1800, height: 1070}}),
                reducedMotion: reduced ? 'reduce' : 'no-preference',
            });
            // Cover the light sheet and its contrasting ink on the vertical fold.
            const deviceMedia = [];
            if (mobile && animated) {
                await page.addInitScript(() => localStorage.setItem('pax-site-theme', 'light'));
                page.on('request', req => {
                    if (req.url().includes('/assets/devices/')) deviceMedia.push(req.url());
                });
            }
            await page.goto(new URL('/?pax_renderer=' + renderer, process.env.PAX_SITE_URL).href);
            // On GPU the page accepts input as soon as the loader exits. For the
            // flat CPU fallback, exercise the fully mounted native controls.
            await page.waitForFunction(renderer =>
                document.querySelector('[data-pax-loading="active"]')
                || (renderer === 'gpu' && document.querySelector('.pax-loading-overlay')?.hidden),
                renderer, {timeout: 120000});
            const prompt = page.locator('.native-leaf:not(.scroller-container)').filter({hasText: mobile ? /^Tap$/ : /^Click$/});
            const box = await scrollToCube(page, prompt, animated, mobile, deviceMedia);
            assert(box && box.width > 0 && box.height > 0);
            const x = box.x + box.width / 2, y = box.y + box.height / 2;
            const {width, height} = page.viewportSize();
            const stacked = width < 900 && width < height;
            assert(x > 0 && x < (stacked ? width : width / 2) && y > 0 && y < height,
                'the tag is visible in the cube panel');
            if (!animated) {
                // The static demo follows the copy instead of replacing it.
                assert.equal(await exampleButton(page).count(), 0);
                const intro = page.locator('.native-leaf:not(.scroller-container)').filter({hasText: /^Designed as a companion to Rust/});
                const bottom = await intro.evaluate(e => e.getBoundingClientRect().bottom);
                assert(box.y > bottom + 32, 'the already-open cube sits below the subtitle');
                if (stacked) {
                    const tab = await page.locator('.native-leaf').filter({hasText: /^lib\.pax$/}).boundingBox();
                    assert(tab && tab.y > box.y + box.height, 'the source sits below the cube');
                }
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
            await verifyCubeSource(page, animated, {x, y});
        } finally {
            await browser.close();
        }
    });
}

async function verifyCubeSource(page, animated, cube) {
    await page.locator('.native-leaf').filter({hasText: /^room\.pax$/}).waitFor({state: 'attached'});
    const scene = page.locator('pre[data-pax-code-markup="example-host"]').filter({hasText: '<Group id=stage'});
    assert.equal(await scene.evaluate(el => getComputedStyle(el).fontSize), '14px');
    assert.match(await scene.textContent(), /^\/\/ Increment Cube\s+\/\/ A counter[\s\S]*<Group id=stage>/);
    assert.match(await scene.textContent(), /\/\/ Background\s+<Room /);
    assert.match(await scene.textContent(), /CPU fallback:/);
    assert.match(await scene.textContent(), /<Pressable id=counter @submit=self.roll>/);
    assert.doesNotMatch(await scene.textContent(), /slot\(|<Mask |flank_outline|entrance/);
    const tab = page.locator('.native-leaf').filter({hasText: /^lib\.rs$/});
    if (page.viewportSize().width >= 900) {
        // scrollIntoView alone bypasses the native wheel hit test.
        const strip = await tab.evaluateHandle(e => e.closest('.scroller-container'));
        const box = await strip.boundingBox();
        await page.mouse.move(box.x + box.width / 2, box.y + 24);
        const distance = await strip.evaluate(e => e.scrollWidth - e.clientWidth);
        assert(distance > 0, 'the file list overflows the drawer');
        await page.mouse.wheel(distance, 0);
        await page.waitForFunction(e => e.scrollLeft > 0 && e.scrollLeft + e.clientWidth >= e.scrollWidth - 1,
            strip, {timeout: 4000});
        await page.mouse.wheel(-distance, 0);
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
    // The panel spans the right half on desktop and the full width on mobile.
    const {width, height} = page.viewportSize();
    const stacked = width < 900 && width < height;
    assert(Math.abs(width - view.x - view.width) < 2, 'source reaches the right edge');
    assert(Math.abs(view.x - (stacked ? 0 : width / 2)) < 2, 'source starts at the panel edge');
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

    // Wheel input over the cube should scroll the entire section.
    await page.mouse.move(cube.x, cube.y);
    // The native controls should follow the page after landing.
    const button = page.getByRole('button', {name: 'Expand source', exact: true});
    const before = await button.boundingBox();
    await page.mouse.wheel(0, 64);
    await page.waitForFunction(({e, homeY}) => e.scrollTop + window.scrollY === homeY + 64, {e: outer, homeY});
    await page.waitForFunction(({e, y}) => Math.abs(e.getBoundingClientRect().y - y) < 1,
        {e: await button.elementHandle(), y: before.y - 64});
    // The stacked editor may now cover the middle of a short phone.
    await page.mouse.move(3, cube.y - 64);
    await page.mouse.wheel(0, -(homeY + 64));
    await page.waitForFunction(e => e.scrollTop + window.scrollY === 0, outer);
    // Fully offscreen, the source resets beyond the stage immediately.
    await page.waitForFunction(({e, stacked, homeY}) => {
        const r = e.getBoundingClientRect();
        return !e.isConnected || !r.width || !r.height
            || (stacked ? r.top > homeY + innerHeight : r.left >= innerWidth - 1);
    }, {e: inner, stacked, homeY}, {timeout: 6000});
    await page.mouse.wheel(0, homeY);
    await page.waitForFunction(({e, homeY}) => e.scrollTop + window.scrollY === homeY, {e: outer, homeY});
    const replay = exampleButton(page);
    await replay.waitFor({timeout: 6000});
    if (stacked) await replay.tap();
    else await replay.click();
    await replay.waitFor({state: 'hidden', timeout: 3000});
    // The web chassis can recycle hidden native surfaces. Check the visible
    // reader and its offsets after reopening through the normal input path.
    await code.waitFor({state: 'visible'});
    const reopened = await code.evaluateHandle(e => e.closest('.scroller-container'));
    await page.waitForFunction(({e, view}) => {
        const r = e.getBoundingClientRect();
        return r.width > 0 && Math.abs(r.x - view.x) < 2 && Math.abs(r.y - view.y) < 2;
    }, {e: reopened, view}, {timeout: 6000});
    assert.equal(await reopened.evaluate(e => e.scrollTop), sourceY);
    assert.match(await code.textContent(), /pub struct IncrementCube/);
}
