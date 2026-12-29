// Run against a local build with PAX_SITE_URL and Playwright available.
const assert = require('node:assert/strict');
const {test} = require('node:test');
const {chromium} = require('playwright');
const {align, videos, waitForPlayback} = require('../tools/profile_device_carousel.cjs');

const tabletImage = 'img[src*="assets/devices/catalog"]';
const posters = 'img[src*="assets/devices/"][src$=".jpg"]';
const stageFades = 'img[src*="carousel-edge-fade"],img[src*="device-fade"],img[src*="device-copy-fade"]';
const destinations = {
    catalog: 'paxflix', calculator: 'calculator', art: 'art',
    board: 'circuit-board', scope: 'oscilloscope', redo: 'redo', quilt: 'living-quilt',
};
const slots = Object.keys(destinations);

// The desktop stage occupies the rightmost 75% of the page.
const stageCenter = width => width * (width < 760 ? 0.5 : 0.625);

// The input rail is a sibling of the hardware. Its centered native range
// is independent of page size and distinct from the longer gallery rail.
const deviceRail = page => page.waitForFunction(() =>
    [...document.querySelectorAll('.scroller-container')].find(el =>
        Math.abs(el.scrollWidth - el.clientWidth - 65536) <= 1));

test('each device destination serves its own document, not the homepage fallback', async () => {
    for (const path of Object.values(destinations)) {
        const response = await fetch(new URL('/' + path + '/', process.env.PAX_SITE_URL));
        assert.equal(response.status, 200, path);
        const html = await response.text();
        assert(html.includes('rel="canonical" href="https://pax.dev/' + path + '"'), path);
    }
});

async function approach(page, renderer, requests = []) {
    await page.goto(new URL('/?pax_renderer=' + renderer, process.env.PAX_SITE_URL).href);
    await page.waitForFunction(renderer =>
        document.querySelector('[data-pax-loading="active"]')
        || (renderer === 'gpu' && document.querySelector('.pax-loading-overlay')?.hidden),
        renderer, {timeout: 120000});
    assert.equal(await page.locator(videos).count(), 0, 'no video loads at the hero');
    assert.deepEqual(requests, [], 'no device media requests at the hero');
    return align(page);
}

test('returning from a playing mobile carousel gives the demo button the stage', async () => {
    const browser = await chromium.launch({channel: 'chrome'});
    try {
        const page = await browser.newPage({
            viewport: {width: 440, height: 956}, hasTouch: true, reducedMotion: 'no-preference',
        });
        await approach(page, 'gpu');
        await waitForPlayback(page);
        const rail = await deviceRail(page);
        // Overshoot, then reverse and tap while the devices are still leaving.
        await page.evaluate(() => scrollBy(0, -innerHeight / 2));
        const button = page.getByRole('button', {name: 'Demo', exact: true});
        await button.waitFor();
        const bottom = await button.evaluate(e => scrollY + e.closest('.scroller-container').getBoundingClientRect().bottom);
        await button.tap();
        await button.waitFor({state: 'hidden'});
        await page.locator(videos).first().waitFor({state: 'detached', timeout: 1000});

        await page.waitForFunction(rail => !rail.isConnected, rail, {timeout: 1000});
        // Put the stage back inside its entry window, but keep enough of the
        // cube visible that it hasn't rearmed. Playback must not restart yet.
        await page.evaluate(y => scrollTo(0, y - innerHeight * 0.24), bottom);
        // Allow time for a normal-speed arrival to turn its screen forward.
        await page.waitForTimeout(2000);
        assert.equal(await page.locator(videos).count(), 0);
        await align(page);
        await waitForPlayback(page);
    } finally { await browser.close(); }
});

test('mobile devices descend early and resume in place after native horizontal scroll', async () => {
    const browser = await chromium.launch({channel: 'chrome'});
    try {
        const page = await browser.newPage({
            viewport: {width: 430, height: 932}, hasTouch: true, reducedMotion: 'no-preference',
        });
        const cdp = await page.context().newCDPSession(page);
        const touch = (type, x, y) => cdp.send('Input.dispatchTouchEvent', {
            type, touchPoints: type === 'touchEnd' ? [] : [{x, y}],
        });
        const swipe = async (x, y, dx, dy) => {
            await touch('touchStart', x, y);
            for (let i = 1; i <= 8; i++) {
                await touch('touchMove', x + dx * i / 8, y + dy * i / 8);
                await page.waitForTimeout(22);
            }
            await touch('touchEnd');
        };
        await approach(page, 'gpu');
        await waitForPlayback(page);
        // Re-enter between the mobile descent and playback thresholds.
        const {top, partial, outside, y} = await page.locator(videos).first().evaluate(v => {
            const r = v.closest('.scroller-container').getBoundingClientRect();
            const outside = scrollY + r.top - innerHeight - 24;
            return {top: scrollY, partial: outside + 24 + r.height * 0.55, outside, y: r.top + r.height / 2};
        });
        await page.evaluate(y => scrollTo(0, y), outside);
        await page.locator(videos).first().waitFor({state: 'detached'});
        await page.evaluate(y => scrollTo(0, y), partial);
        for (const landed of [false, true]) {
            await page.waitForFunction(({selector, landed}) => {
                const v = document.querySelector(selector);
                if (!v?.paused) return false;
                const box = v.getBoundingClientRect();
                const stage = v.closest('.scroller-container').getBoundingClientRect();
                const height = (box.y + box.height / 2 - stage.top) / stage.height;
                return box.width > 0 && (landed ? height > 0.48 : height > 0 && height < 0.4);
            }, {selector: videos, landed}, {timeout: 3500});
        }
        const rail = await deviceRail(page);
        const offset = () => rail.evaluate(el => el.scrollLeft);
        const start = await offset();
        assert(start > 0, 'the native scroller has room for either direction');
        await page.evaluate(y => scrollTo(0, y), top);
        await waitForPlayback(page);

        // A large native wheel sample should neither carry the screen
        // with the scroller nor skip ahead by the full input distance.
        await page.mouse.move(240, y);
        const tablet = page.locator('video[src$="/catalog.mp4"]');
        const center = () => tablet.evaluate(el => {
            const r = el.getBoundingClientRect();
            return {x: r.left + r.width / 2, ms: performance.now()};
        });
        assert.equal(await rail.evaluate((el, selector) => el.querySelectorAll(selector).length, videos),
            0, 'the native rail moves independently of the devices');
        const from = await center();
        await page.mouse.wheel(280, 0);
        await page.waitForFunction(({rail, start}) => rail.scrollLeft >= start + 278, {rail, start});
        await page.waitForTimeout(100);
        const before = await center();
        // Wheel dispatch and native scroll acknowledgement add time to the
        // 100 ms wait. Use the measured interval and mobile slot pitch.
        const idle = page.viewportSize().width * 0.82 / (3200 / 0.85);
        const elapsed = before.ms - from.ms;
        const distance = from.x - before.x;
        assert(distance > 0 && distance < 140 && distance <= 7.5 * idle * elapsed + 4,
            'wheel travel ' + distance + 'px in ' + elapsed + 'ms');
        await page.waitForTimeout(450);
        const after = await center();
        const speed = (before.x - after.x) / (after.ms - before.ms);
        assert(speed > idle * 0.45 && speed < idle * 1.55, 'autoplay speed ' + speed + 'px/ms');

        const afterWheel = await offset();
        await swipe(248, y, -170, 3);
        await page.waitForFunction(({rail, afterWheel}) => rail.scrollLeft > afterWheel + 80, {rail, afterWheel});
        // Reverse from a gap. Native momentum may continue past touchend.
        const afterSwipe = await offset();
        await swipe(20, y, 210, 0);
        await page.waitForFunction(({rail, afterSwipe}) => rail.scrollLeft < afterSwipe - 80, {rail, afterSwipe});
        assert.equal(await page.evaluate(() => scrollY), top);
        await swipe(212, y, 3, -148);
        await page.waitForFunction(top => scrollY > top + 65, top);
    } finally { await browser.close(); }
});

async function openScreen(page, box, path, mobile) {
    const live = path === 'paxflix' || path === 'oscilloscope';
    const requested = live ? null : page.waitForRequest(req => req.isNavigationRequest(), {timeout: 5000});
    // Leave the destination pending so Back must rescue the original stage.
    if (live) await page.evaluate(() => {
        window.originalTick = window.chassis.tick;
        window.chassis.tick = () => window.originalTick.call(window.chassis, 0.000001);
    });
    const x = box.x + box.width / 2, y = box.y + box.height / 2;
    if (mobile) await page.touchscreen.tap(x, y);
    else await page.mouse.click(x, y);
    if (requested) {
        assert.equal(new URL((await requested).url()).pathname, '/' + path + '/');
        return;
    }
    await page.waitForURL(url => url.pathname === '/' + path + '/');
    const stage = await page.locator('.native-leaf').filter({hasText: /^One codebase, many devices$/}).first().elementHandle();
    await page.waitForFunction(el => !!el.closest('[inert]'), stage);
    await page.goBack();
    await page.waitForFunction(el => el.isConnected && !el.closest('[inert]'), stage);
    await page.evaluate(() => {
        window.chassis.tick = window.originalTick;
        delete window.originalTick;
    });
}

// Sample actual playback, not just network requests. An arriving device can
// be preloading, and there may be a gap while both devices face away.
async function observeLap(page, checkHover) {
    const state = await page.evaluateHandle(() => ({passes: []}));
    const center = stageCenter(page.viewportSize().width);
    const waitForPasses = count => page.waitForFunction(({selector, state, count, center}) => {
        const players = [...document.querySelectorAll(selector)];
        const playing = players.filter(v => !v.paused);
        if (players.length > 2) throw new Error('A distant device kept its player mounted');
        if (playing.length > 1) throw new Error('Overlapping device playback');
        const video = playing[0];
        if (!video || !video.currentTime || video.readyState < 2) return false;
        const file = video.src.split('/').pop();
        const box = video.getBoundingClientRect();
        const x = box.x + box.width / 2, y = box.y + box.height / 2;
        if (!box.width || !box.height || y <= 0 || y >= innerHeight) return false;
        const last = state.passes.at(-1);
        if (last?.file === file) {
            last.travel = Math.max(last.travel, last.x - x);
            return false;
        }
        if (Math.abs(x - center) > innerWidth * 0.04) return false;
        const fit = file.startsWith('board') ? 'contain' : 'cover';
        if (!video.muted || !video.loop || !video.autoplay || video.controls
            || video.poster !== video.src.replace('.mp4', '.jpg') || getComputedStyle(video).objectFit !== fit) {
            throw new Error('Incorrect playback settings for ' + file);
        }
        state.first ??= video;
        state.passes.push({file, x, y, travel: 0, at: performance.now()});
        return state.passes.length === count;
    }, {selector: videos, state, count, center}, {timeout: 60000});

    await waitForPasses(slots.length + 1);
    const passes = await state.evaluate(s => s.passes);
    assert.equal(passes[0].file, passes.at(-1).file, 'one full lap');
    // The first and last passes may be incomplete.
    const complete = passes.slice(1, -1);
    assert(complete.every(p => p.travel > 5), 'videos move right to left through center');
    assert.equal(await state.evaluate(s => s.first.isConnected), false, 'the original player was released');
    if (checkHover) {
        const last = passes.at(-1);
        await page.mouse.move(last.x, last.y);
        await waitForPasses(passes.length + 1);
        const hovered = await state.evaluate(s => s.passes.at(-1).at) - last.at;
        const normal = (last.at - complete[0].at) / complete.length;
        // Allow for browser scheduling, but catch the old half-speed hover.
        assert(Math.abs(hovered - normal) < normal * 0.35,
            `hover should preserve the cadence: ${hovered}ms vs ${normal}ms`);
        await page.mouse.move(8, 30);
    }
    await state.dispose();
    return passes.slice(0, -1).map(pass => pass.file);
}

for (const [renderer, width] of [['gpu', 1280], ['gpu', 390]]) {
    test(`devices fly through center without scrolling and release hidden clips (${renderer}, ${width}px)`, async () => {
        const browser = await chromium.launch({channel: 'chrome'});
        try {
            const mobile = width < 760;
            const page = await browser.newPage({
                viewport: {width, height: 844}, hasTouch: mobile, reducedMotion: 'no-preference',
            });
            const errors = [], requests = [];
            page.on('pageerror', error => errors.push(error.message));
            page.on('request', req => {
                if (/\/assets\/(devices|thumbs)\//.test(req.url())) requests.push(req.url());
            });
            if (mobile) await page.addInitScript(() => localStorage.setItem('pax-site-theme', 'light'));
            const title = await approach(page, renderer, requests);
            const clips = page.locator(videos);
            await waitForPlayback(page);
            // The gallery below uses the same gradient asset.
            const fades = await clips.first().evaluate((el, selector) => {
                const stage = el.closest('.scroller-container').getBoundingClientRect();
                return [...document.querySelectorAll(selector)].filter(img => {
                    const box = img.getBoundingClientRect();
                    return box.top < stage.bottom && box.bottom > stage.top;
                }).length;
            }, stageFades);
            assert.equal(fades, mobile ? 0 : 3, 'only the desktop stage uses top and side fades');
            const {y} = await title.boundingBox();
            const files = await observeLap(page, renderer === 'gpu' && !mobile);
            const expected = slots.map(file =>
                file + (mobile && ['catalog', 'board'].includes(file) ? '-light.mp4' : '.mp4'));
            // Alignment may finish partway through a pass.
            const start = expected.indexOf(files[0]);
            assert.deepEqual(files, [...expected.slice(start), ...expected.slice(0, start)]);
            const otherBoard = mobile ? '/board.' : '/board-light.';
            assert(!requests.some(url => url.includes(otherBoard)), 'only fetch the current board theme');
            assert(!requests.some(url => url.includes('/thumbs/')), 'no live catalog images');
            assert.deepEqual([...new Set(requests.filter(url => url.endsWith('.mp4'))
                .map(url => url.split('/').pop()))].sort(), expected.sort());
            assert(Math.abs((await title.boundingBox()).y - y) < 3, 'the page stayed still');

            const heading = await title.elementHandle();
            const players = await clips.elementHandles();
            const beyond = page.viewportSize().height * 3;
            // Keep the pointer inside the stage at either width.
            await page.mouse.move(8, page.viewportSize().height / 2);
            await page.mouse.wheel(0, beyond);
            await page.waitForFunction(({heading, players}) => (
                (!heading.isConnected || heading.getBoundingClientRect().bottom < 0)
                && players.every(v => !v.isConnected)
            ), {heading, players});
            assert.equal(await clips.count(), 0);
            await page.mouse.wheel(0, -beyond);
            await waitForPlayback(page);
            // Playback can resume before the device has finished entering.
            // Sample the URL and position together once the device is hittable.
            const active = await (await page.waitForFunction(({selector, center}) => {
                const el = [...document.querySelectorAll(selector)].find(v => !v.paused);
                if (!el) return false;
                const box = el.getBoundingClientRect();
                const x = box.x + box.width / 2, y = box.y + box.height / 2;
                if (Math.abs(x - center) > innerWidth * 0.04) return false;
                // A centered screen can already be playing outside the stage,
                // with its hit area still clipped by the entrance.
                if (!box.width || !box.height || box.top < 80 || box.bottom > innerHeight) return false;
                const stage = el.closest('.scroller-container').getBoundingClientRect();
                if (box.top < stage.top || box.bottom > stage.bottom) return false;
                return {box: box.toJSON(), file: el.src.split('/').pop()};
            }, {selector: videos, center: stageCenter(width)})).jsonValue();
            await openScreen(page, active.box, destinations[active.file.replace(/(?:-light)?\.mp4$/, '')], mobile);
            assert.deepEqual(errors, []);
        } finally { await browser.close(); }
    });
}

for (const [renderer, reducedMotion, width] of [
    ['cpu', 'no-preference', 1280], ['cpu', 'no-preference', 390],
    ['gpu', 'reduce', 1280], ['gpu', 'reduce', 390],
]) {
    test(`poster navigation without video (${renderer}, ${reducedMotion}, ${width}px)`, async () => {
        const browser = await chromium.launch({channel: 'chrome'});
        try {
            const mobile = width < 760;
            const page = await browser.newPage({
                viewport: {width, height: 844}, hasTouch: mobile, reducedMotion,
            });
            const media = [];
            page.on('request', req => { if (req.url().endsWith('.mp4')) media.push(req.url()); });
            const title = await approach(page, renderer);
            await page.waitForFunction(selector => {
                const screens = document.querySelectorAll(selector);
                return screens.length === 1 && screens[0].complete && screens[0].naturalWidth;
            }, posters);
            const bounds = () => page.locator(posters).evaluateAll(els =>
                els.map(img => img.getBoundingClientRect().toJSON()));
            assert.equal(await page.getByRole('button', {name: /^Try Paxflix/}).count(), 0);
            const before = await bounds();

            const tablet = page.locator(tabletImage);
            const box = await tablet.boundingBox();
            const heading = await title.boundingBox();
            const paragraph = page.locator('.native-leaf').filter({hasText: /^Pax compiles into machine code, as native apps for:/}).first();
            const platforms = paragraph.getByRole('listitem');
            assert.deepEqual((await platforms.allTextContents()).map(row => row.replace(/\s+/g, ' ')), [
                'Desktop: macOS BETA · Windows ALPHA · Linux ALPHA',
                'Mobile: iOS BETA · iPadOS BETA · Android ALPHA',
                'Web: WASM BETA',
            ]);
            const marks = await platforms.locator('sup').evaluateAll(elements => elements.map(el => {
                const style = getComputedStyle(el);
                const size = parseFloat(getComputedStyle(el.parentElement).fontSize);
                return [Math.round(parseFloat(style.fontSize) / size * 100), style.fontWeight];
            }));
            assert.deepEqual(marks, Array(7).fill([59, '600']));
            assert.deepEqual(await platforms.locator(':scope > strong').evaluateAll(labels =>
                labels.map(label => getComputedStyle(label).fontWeight)), ['700', '700', '700']);
            const body = await paragraph.boundingBox();
            assert(heading.y + heading.height <= body.y);
            if (mobile) {
                const stage = await tablet.evaluate(el => el.closest('.scroller-container').getBoundingClientRect().toJSON());
                assert(heading.y + heading.height <= stage.top && stage.bottom <= body.y,
                    'mobile stage sits between the heading and the paragraphs');
                assert(stage.top <= box.y && box.y + box.height <= stage.bottom);
                const glassBehindCopy = await page.locator('[data-pax-compositor]').evaluateAll(
                    (nodes, blocks) => nodes.some(el => {
                        const panel = el.getBoundingClientRect();
                        return blocks.some(b => panel.left <= b.x && panel.right >= b.x + b.width
                            && panel.top <= b.y && panel.bottom >= b.y + b.height);
                    }), [heading, body]);
                assert(!glassBehindCopy, 'mobile copy sits directly on the page background');
            } else {
                for (const block of [heading, body]) {
                    assert(Math.abs(block.x - width * 0.06) < 2, 'copy follows the site gutter');
                    assert(Math.abs(block.width - width * 0.33) < 2, 'copy occupies a third of the page');
                }
                assert(body.y < box.y + box.height && body.y + body.height > box.y,
                    'desktop copy sits beside the device');
            }
            const center = stageCenter(width);
            assert(Math.abs(box.x + box.width / 2 - center) < 2);
            assert.match(await tablet.getAttribute('src'), /\/catalog\.jpg$/);
            await page.waitForTimeout(1200);
            assert.deepEqual(await bounds(), before);
            assert.equal(await page.locator(videos).count(), 0);
            // Exercise each real hit target without reloading the homepage.
            const routes = url => Object.values(destinations).some(path => url.pathname === '/' + path + '/');
            await page.route(routes, route => route.fulfill({status: 204}));
            for (const [file, path] of Object.entries(destinations)) {
                const src = 'assets/devices/' + file + '.jpg';
                await page.waitForFunction(({src, center}) => {
                    const image = [...document.images].find(img => img.src.endsWith(src));
                    const r = image?.getBoundingClientRect();
                    return image?.naturalWidth && Math.abs(r.x + r.width / 2 - center) < 2;
                }, {src, center}, {timeout: 5000});
                const screen = await page.locator('img[src$="' + src + '"]').boundingBox();
                if (file === 'catalog' || file === 'board') {
                    assert(Math.abs(screen.width / screen.height - 4 / 3) < 0.01);
                } else if (file === 'scope') {
                    const desktop = await page.locator('img[src$="windows-desktop.svg"]').boundingBox();
                    assert(Math.abs(desktop.width / desktop.height - 1.6) < 0.01);
                    assert(Math.abs(screen.width / screen.height - 1140 / 436) < 0.02);
                } else if (file === 'quilt') {
                    const header = await page.locator('img[src$="linux-header.svg"]').boundingBox();
                    assert(Math.abs(header.y + header.height - screen.y) < 1);
                }
                await openScreen(page, screen, path, mobile);
                await page.getByRole('button', {name: '→', exact: true}).click();
            }
            await tablet.waitFor();
            await page.getByRole('button', {name: '←', exact: true}).click();
            await page.locator('img[src$="assets/devices/' + slots.at(-1) + '.jpg"]').waitFor();
            await page.unroute(routes);
            assert.deepEqual(media, [], 'manual navigation requests only posters');
            if (mobile) {
                await page.evaluate(() => localStorage.setItem('pax-site-theme', 'light'));
                await approach(page, renderer);
                await page.waitForFunction(() => [...document.images].some(img => img.complete && img.naturalWidth
                    && img.src.endsWith('/assets/devices/catalog-light.jpg')));
            }
        } finally { await browser.close(); }
    });
}
