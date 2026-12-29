// Run with PAX_SITE_URL pointing at a built website and Playwright available.
const assert = require('node:assert/strict');
const {test} = require('node:test');
const {readFileSync} = require('node:fs');
const {join} = require('node:path');
const {chromium, devices} = require('playwright');

const text = (page, value) => page.locator('.native-leaf').filter({hasText: value}).first();
async function enterGallery(page) {
    // The rail can already be measurable while the loader still owns touches.
    await page.waitForFunction(() => document.querySelector('.pax-loading-overlay')?.hidden
        || document.querySelector('[data-pax-loading="active"]'), null, {timeout: 120000});
    const heading = text(page, /^Meet your Creative Toolkit$/);
    await page.mouse.move(8, 690);
    for (let i = 0; i < 65; i++) {
        const box = await heading.count() ? await heading.boundingBox() : null;
        if (box && Math.abs(box.y - 50) < 30) break;
        await page.mouse.wheel(0, box ? Math.max(-540, Math.min(540, box.y - 50)) : 450);
        await page.waitForTimeout(170);
    }
    const box = await heading.boundingBox();
    assert(box && Math.abs(box.y - 50) < 80, 'toolkit header is visible');
    await page.mouse.move(page.viewportSize().width / 2, 480);
    // Staged panes already have measurable DOM while still hidden and inert.
    // Start at the first interactive frame, without waiting for any lenses.
    return page.waitForFunction(() => [...document.querySelectorAll('.scroller-container')]
        .find(e => e.clientHeight > 240 && e.scrollWidth > e.clientWidth * 10
            && !e.closest('[inert]') && e.checkVisibility({checkVisibilityCSS: true})));
}

async function showCard(page, rail, title) {
    const heading = text(page, new RegExp('^' + title + '$'));
    const positions = [];
    // A distant card can still be parked in the previous copy of the rail.
    for (let i = 0; i < 32; i++) {
        const box = await heading.boundingBox();
        const delta = box.x + box.width / 2 - page.viewportSize().width / 2;
        if (Math.abs(delta) < 12) return;
        positions.push(Math.round(delta));
        await rail.evaluate((e, dx) => { e.scrollLeft += Math.max(-700, Math.min(700, dx)); }, delta);
        await page.waitForTimeout(180);
    }
    assert.fail(title + ' did not enter the viewport: offsets ' + positions.join(', '));
}

// Native gestures bypass the JS setter. Any writes here while the browser is
// scrolling would move the rail out from underneath the user's gesture.
async function observePositionWrites(rail, eventName) {
    await rail.evaluate((e, name) => {
        const native = Object.getOwnPropertyDescriptor(Element.prototype, 'scrollLeft');
        e.testWrites = [];
        e.addEventListener(name, () => { e.testGestureActive = true; }, {passive: true, capture: true});
        Object.defineProperty(e, 'scrollLeft', {
            get() { return native.get.call(this); },
            set(x) {
                if (e.testGestureActive) e.testWrites.push(x - native.get.call(this));
                native.set.call(this, x);
            },
        });
    }, eventName);
}
async function takePositionSample(rail) {
    return rail.evaluate(e => {
        e.testGestureActive = false;
        return [e.scrollLeft, e.testWrites.splice(0)];
    });
}

test('automatic motion keeps its pace without yielding to its own scroll updates', async () => {
    // Emulating DPR alone can leave scrollLeft quantized to whole CSS pixels.
    const browser = await chromium.launch({channel: 'chrome', args: ['--force-device-scale-factor=2']});
    try {
        const page = await browser.newPage({viewport: {width: 1800, height: 1040}, deviceScaleFactor: 2});
        await page.goto(process.env.PAX_SITE_URL);
        const rail = await enterGallery(page);
        await page.mouse.move(5, 80);
        const start = await rail.evaluate(e => e.scrollLeft);
        await page.waitForFunction(({rail, start}) => rail.scrollLeft > start + 2, {rail, start});
        const {speed, longestHold, moves, possible} = await rail.evaluate(async e => {
            const frame = () => new Promise(resolve => requestAnimationFrame(resolve));
            const begin = await frame();
            const x = e.scrollLeft;
            let lastX = x, longestHold = 0;
            let now = begin, lastMove = begin;
            // Count refreshes where a 2x host can show a new position.
            const pixel = t => Math.round((t - begin) * 34.5 * 2 / 1000);
            let moves = 0, possible = 0;
            while (now - begin < 5000) {
                const previous = now;
                now = await frame();
                if (pixel(now) !== pixel(previous)) possible++;
                longestHold = Math.max(longestHold, now - lastMove);
                if (e.scrollLeft !== lastX) {
                    moves++;
                    lastX = e.scrollLeft;
                    lastMove = now;
                }
            }
            return {speed: (lastX - x) * 1000 / (now - begin), longestHold, moves, possible};
        });
        // Allow for frame scheduling and pixel rounding, but not the 600ms gesture timeout.
        assert(longestHold < 400, `stationary for ${longestHold}ms without input`);
        assert(Math.abs(speed - 34.5) < 2, `automatic speed: ${speed}px/s`);
        assert(moves >= possible * 0.9, `only ${moves} changes over ${possible} available refreshes`);
    } finally { await browser.close(); }
});

test('horizontal input owns the gallery gutter through momentum', async () => {
    const browser = await chromium.launch({channel: 'chrome'});
    try {
        const page = await browser.newPage({viewport: {width: 1440, height: 900}});
        await page.goto(process.env.PAX_SITE_URL);
        const rail = await enterGallery(page);
        const y = await rail.evaluate(e => e.getBoundingClientRect().top + 7);
        await page.mouse.move(425, y);
        const left = () => rail.evaluate(e => e.scrollLeft);
        const start = await left();
        await page.waitForFunction(({rail, start}) => rail.scrollLeft > start + 2, {rail, start});
        await observePositionWrites(rail, 'wheel');
        for (const sign of [-1, 1]) {
            const before = await left();
            for (let i = 0; i < 12; i++) await page.mouse.wheel(sign * 20, 0);
            await page.waitForTimeout(180);
            const [after, writes] = await takePositionSample(rail);
            assert((after - before) * sign > 220, `native movement: ${before} → ${after}`);
            assert.deepEqual(writes, [], 'no automatic offsets during the wheel burst or its quiet period');
            await page.waitForFunction(({rail, after}) => rail.scrollLeft > after + 3, {rail, after});
        }
    } finally { await browser.close(); }
});

test('coalesced swipes have cards in place before scroll feedback', async () => {
    const browser = await chromium.launch({channel: 'chrome'});
    try {
        const page = await browser.newPage({viewport: {width: 1440, height: 900}, reducedMotion: 'reduce'});
        await page.goto(process.env.PAX_SITE_URL);
        const rail = await enterGallery(page);
        const gpu = new URL(page.url()).searchParams.get('pax_renderer') === 'gpu';
        // In the loop, Custom Cursors is immediately to the left of the
        // first card. It can mount before almost all of the other cards.
        const source = readFileSync(join(__dirname, '../src/feature_gallery.pax'), 'utf8');
        const count = source.match(/<FeatureCard\s/g).length;
        const sample = e => {
            const labels = [...e.querySelectorAll('.native-leaf')]
                .filter(el => / DOCS\s*→$/.test(el.textContent.trim()));
            const lenses = [...e.querySelectorAll('[data-pax-compositor]')].filter(el =>
                getComputedStyle(el).backdropFilter !== 'none' &&
                el.checkVisibility({checkOpacity: true, checkVisibilityCSS: true}));
            const start = e.scrollLeft;
            const viewport = e.getBoundingClientRect();
            const center = el => {
                const box = el.getBoundingClientRect();
                return box.x + box.width / 2;
            };
            const inView = x => x >= viewport.left && x < viewport.right;
            // Read synchronously before the browser gives Pax a scroll event.
            return [-1250, -2500, -3750, -6000, -7000, 0, 1250, 2500, 3750, 6000, 7000, 0].map(dx => {
                e.scrollLeft = start + dx;
                const cards = labels.map(center).filter(inView);
                const glass = lenses.map(center).filter(inView);
                const uncovered = cards.filter(x => !glass.some(cx => Math.abs(cx - x) < 1));
                return {dx, actual: e.scrollLeft - start, cards: cards.length, glass: glass.length,
                    uncovered: uncovered.length};
            });
        };
        // Check the backings as soon as the first card is available,
        // including positions whose foreground is still queued to mount.
        if (gpu) {
            await text(page, /^Perspective and animatable cameras$/).waitFor({state: 'visible'});
            // The opaque watercolor covers root canvas paint. The browser must
            // sample it behind the fixed links, without filtering the links too.
            const follow = page.getByRole('button', {name: 'Follow', exact: true});
            assert(await follow.evaluate(button => {
                const front = button.closest('.scroller-container');
                const nav = front.getBoundingClientRect();
                const page = document.querySelector('[data-page-scroll-delegated]');
                return [...document.querySelectorAll('[data-pax-compositor]')].some(lens => {
                    const pane = lens.closest('.scroller-container');
                    const box = lens.getBoundingClientRect();
                    return pane && Number(page.style.zIndex) < Number(pane.style.zIndex)
                        && Number(pane.style.zIndex) < Number(front.style.zIndex)
                        && ['x', 'y', 'width', 'height'].every(key => Math.abs(box[key] - nav[key]) < 1)
                        && getComputedStyle(lens).backdropFilter !== 'none'
                        && lens.checkVisibility({checkOpacity: true, checkVisibilityCSS: true});
                });
            }), 'the nav glass should sit between the scrolling gallery and sharp controls');
            for (const {dx, actual, glass, uncovered} of await rail.evaluate(sample)) {
                assert.equal(actual, dx);
                assert(glass >= 3, `only ${glass} glass centers at ${dx}px on entry`);
                assert.equal(uncovered, 0, `missing glass at ${dx}px on entry`);
            }
        }
        await page.waitForFunction(({rail, count}) => [...rail.querySelectorAll('.native-leaf')]
            .filter(el => / DOCS\s*→$/.test(el.textContent.trim())).length === count,
            {rail, count}, {timeout: 90000});
        for (const {dx, actual, cards, uncovered} of await rail.evaluate(sample)) {
            assert.equal(actual, dx);
            assert(cards >= 3, `only ${cards} card centers at ${dx}px before scroll feedback`);
            if (gpu) assert.equal(uncovered, 0, `missing glass at ${dx}px before scroll feedback`);
        }
    } finally { await browser.close(); }
});

test('gallery wheel travel survives both runway edges and immediate reversals', async () => {
    const browser = await chromium.launch({channel: 'chrome'});
    try {
        const page = await browser.newPage({viewport: {width: 1440, height: 900}, reducedMotion: 'reduce'});
        await page.goto(process.env.PAX_SITE_URL);
        const rail = await enterGallery(page);
        const y = await rail.evaluate(e => e.getBoundingClientRect().top + 7);
        await page.mouse.move(425, y);
        const host = await rail.evaluateHandle(e => e.querySelector('[data-role="scroller-canvas-host"]'));
        const middle = await rail.evaluate(e => (e.scrollWidth - e.clientWidth) / 2);
        assert(middle > 50000, 'one long wheel burst fits without recentering');
        for (const sign of [1, -1]) {
            // Start just outside the guard, then cross it with native input.
            const x = middle + sign * (middle - 9216);
            const origin = await host.evaluate(e => Number(e.dataset.contentOriginX));
            await rail.evaluate((e, x) => { e.scrollLeft = x; }, x);
            await page.mouse.wheel(sign * 2048, 0);
            await page.waitForFunction(({rail, middle}) => Math.abs(rail.scrollLeft - middle) < 1,
                {rail, middle}, {timeout: 5000});
            await page.mouse.wheel(-sign * 200, 0);
            await page.waitForFunction(({rail, host, expected}) =>
                Math.abs(rail.scrollLeft + Number(host.dataset.contentOriginX) - expected) < 1,
                {rail, host, expected: x + origin + sign * (2048 - 200)}, {timeout: 5000});
        }
    } finally { await browser.close(); }
});

// Exercise the Rust/JS handoff using the mobile policies in Chrome. Safari's
// actual memory behavior still needs a physical device check.
for (const [name, device, width, height] of [
    ['iPhone', 'iPhone 13', 440, 796],
    ['iPad', 'iPad Pro 11 landscape', 1376, 946],
]) test(`the ${name} WebGPU policy reuses private canvases across successive gallery tiles`, async () => {
    const browser = await chromium.launch({channel: 'chrome'});
    try {
        const page = await browser.newPage({...devices[device], viewport: {width, height}});
        await page.goto(process.env.PAX_SITE_URL);
        const rail = await enterGallery(page);
        const counts = await rail.evaluate(async e => {
            const leases = new WeakMap();
            let distinct = 0, assignments = 0, longest = 0;
            function submitted({target, detail}) {
                if (target.dataset.paxBitmapFront !== 'recycle' ||
                    !target.dataset.hostSignature?.startsWith('scroller:')) return;
                let lease = leases.get(detail);
                if (!lease) {
                    lease = {inUse: false, count: 0};
                    leases.set(detail, lease);
                    distinct++;
                }
                if (lease.inUse) return;
                lease.inUse = true;
                assignments++;
                longest = Math.max(longest, ++lease.count);
                target.addEventListener('pax-surface-released', () => { lease.inUse = false; }, {once: true});
            }
            document.addEventListener('pax-tile-submission', submitted, true);
            for (let i = 0; i < 240; i++) {
                await new Promise(resolve => requestAnimationFrame(resolve));
                e.scrollLeft += 117;
            }
            document.removeEventListener('pax-tile-submission', submitted, true);
            return {distinct, assignments, longest};
        });
        assert(counts.longest >= 3 && counts.assignments > 2 * counts.distinct,
            'private sources keep returning after the second lease ' + JSON.stringify(counts));
    } finally { await browser.close(); }
});

test('horizontal touch swipes can start in empty gallery gutters', async () => {
    const browser = await chromium.launch({channel: 'chrome'});
    try {
        const page = await browser.newPage({viewport: {width: 430, height: 840}, hasTouch: true, isMobile: true});
        await page.goto(process.env.PAX_SITE_URL);
        const rail = await enterGallery(page);
        const cdp = await page.context().newCDPSession(page);
        const y = await rail.evaluate(e => e.getBoundingClientRect().top + 7);
        await observePositionWrites(rail, 'touchstart');
        for (const [x, sign] of [[335, -1], [85, 1]]) {
            await cdp.send('Input.dispatchTouchEvent', {type: 'touchStart', touchPoints: [{x, y}]});
            // A stationary finger is still a gesture, even after the quiet interval.
            const before = await rail.evaluate(e => e.scrollLeft);
            await page.waitForTimeout(750);
            assert.equal(await rail.evaluate(e => e.scrollLeft), before);
            for (let i = 1; i <= 12; i++) {
                await cdp.send('Input.dispatchTouchEvent', {type: 'touchMove', touchPoints: [{x: x + sign * i * 16, y}]});
                await page.waitForTimeout(22);
            }
            await cdp.send('Input.dispatchTouchEvent', {type: 'touchEnd', touchPoints: []});
            await page.waitForTimeout(180);
            const [after, writes] = await takePositionSample(rail);
            assert((before - after) * sign > 140, `native swipe: ${before} → ${after}`);
            assert.deepEqual(writes, [], 'no automatic offsets during the swipe or its quiet period');
            await page.waitForFunction(({rail, after}) => rail.scrollLeft > after + 3, {rail, after});
        }
    } finally { await browser.close(); }
});

async function checkKeyReturns(page, clip, reduced) {
    const result = await page.evaluate(async ({clip, reduced}) => {
        const labels = [...document.querySelectorAll('.native-leaf')].filter(el => {
            const {x, y} = el.getBoundingClientRect();
            return /^[PAX]$/.test(el.textContent.trim()) && x >= clip.x && x < clip.x + clip.width
                && y >= clip.y && y < clip.y + clip.height;
        });
        if (labels.length !== 3) return {keys: labels.length};
        const end = performance.now() + (reduced ? 650 : 8000);
        let minSpread = Infinity, maxSpread = 0, travel = 0;
        const start = labels.map(el => el.getBoundingClientRect().y);
        do {
            await new Promise(requestAnimationFrame);
            const ys = labels.map(el => el.getBoundingClientRect().y);
            const spread = Math.max(...ys) - Math.min(...ys);
            minSpread = Math.min(minSpread, spread);
            maxSpread = Math.max(maxSpread, spread);
            travel = Math.max(travel, ...ys.map((y, i) => Math.abs(y - start[i])));
            if (!reduced && minSpread < 1.5 && maxSpread > 5 && travel > 5) break;
        } while (performance.now() < end);
        return {keys: labels.length, minSpread, maxSpread, travel};
    }, {clip, reduced});
    assert.equal(result.keys, 3, 'all three key legends are inside the artwork');
    assert(reduced ? result.travel < 1 && result.maxSpread > 5
        : result.minSpread < 1.5 && result.maxSpread > 5 && result.travel > 5,
        'keys should strike together and return differently, or hold that comparison: ' + JSON.stringify(result));
}

const scenes = [
    ['Perspective and animatable cameras', null, '2d-and-3d.html#controlling-the-root-camera'],
    ['3D-transformed forms', null, '2d-and-3d.html#add-depth-to-a-flat-interface'],
    ['Mesh gradients', /^Fill\s*\/\s*(mesh|linear) gradient/, 'drawing-styling.html#mesh-gradients'],
    ['Enter & Exit Transitions', /^Cuckoo\s*\//, 'animation-motion.html#in-transitions'],
    ['Tap and click events', null, 'event-handling-rust.html#events-and-coordinates'],
    ['Component stores', null, 'components-composition.html#provide-and-borrow-a-store'],
    ['Keyframe easing', null, 'animation-motion.html#easing'],
    ['Transform origins', null, 'layout-responsiveness.html#transforms-and-origins'],
    ['Image fitting', null, 'text-fonts-images.html#fit-an-image-into-its-bounds'],
    ['Keyed lists', /^List order\s*\//, 'components-composition.html#keyed-lists'],
    ['Component slots', /^Projection\s*\/\s*slot\(/, 'components-composition.html#slots'],
    ['3D router transitions', /^Location\s*\/(arrivals|departures)$/, 'routing.html#cuboid-route-transitions'],
    ['Fixed overlays and component transfers', /^Transfer\s*\/\s*state preserved$/, 'compositing-effects.html#fixed-overlays'],
    ['Async execution', /^Request [12]\s*\//, 'application-lifecycle-async.html#load-retry-replace-and-cancel-a-request'],
    ['Template Hot Reload', /^Pinball\s*\//, 'getting-started.html#hot-reloading'],
    ['Vector Materials', /^Assay tray\s*\//, 'api/pax-runtime-api/drawing.html#material'],
    ['Animated Reflow', /^Shelf\s*\//, 'animation-motion.html#container-owned-motion'],
    ['Dynamic Classes', /^Plate\s*\//, 'template-language.html#ids-and-classes'],
    ['Content Autosizing', /^Deli ticket\s*\//, 'layout-responsiveness.html#autosize'],
    ['Scoped Lighting', /^Scope\s*\//, 'api/pax-std/drawing/lighting.html'],
    ['Photo Picker', /^Locket\s*\//, 'user-interface-controls.html#photopicker'],
    ['Inspectable Examples', /^Windmill\s*\//, 'api/pax-std/reference/example_host.html'],
    ['Touch Capture', /^Mixer\s*\//, 'event-handling-rust.html'],
    ['Custom Cursors', /^Map\s*\//, 'api/pax-runtime-api/cursor.html'],
    ['Declarative Routing', null, 'routing.html'],
    ['Custom Fonts', null, 'text-fonts-images.html#font-values'],
    ['Mixed Units', null, 'data-binding-expressions.html#literals'],
    ['Breakout Layout', null, 'layout-responsiveness.html#layout-role'],
    ['SVG Ejection', null, 'drawing-styling.html#bring-in-an-svg'],
    ['Scene Ray-Casting', null, 'developer-workflow.html#find-what-occupies-a-screen-point'],
    ['Reactive Image Sources', null, 'text-fonts-images.html#image-sources'],
    ['History-Aware Links', null, 'routing.html#routes-and-history'],
    ['Subscriptions & Effects', null, 'state-properties.html#subscriptions-and-effects'],
];

// Measure from the card title: the media frame's center is 136px above it,
// irrespective of whether the illustration contains any native text.
function artClip(heading) {
    const scale = Math.min(1, (heading.width + 40 - 48) / 288);
    return {x: Math.round(heading.x + heading.width / 2 - 120 * scale),
        y: Math.round(heading.y - 136 - 64 * scale),
        width: Math.round(240 * scale), height: Math.round(120 * scale)};
}

async function checkSeal(page, rail, context) {
    const postmark = n => text(page, new RegExp('^PAX POST / ' + n + '$'));
    // Target the scaled envelope itself, using the postmark as a registration mark.
    const mark = await postmark(0).boundingBox();
    const x = Math.round(mark.x), y = Math.round(mark.y + mark.width * 0.58);
    const checkWax = at => waitForWash(page, {x: at - 14, y: y - 14, width: 28, height: 28},
        ({lit, pixels}) => lit < pixels * 0.6, 'the dark wax covers the pressed spot at ' + at + ', ' + y);
    await page.mouse.click(x, y);
    await postmark(1).waitFor({timeout: 3000});
    await checkWax(x);

    if (page.viewportSize().width === 390) {
        const right = Math.round(mark.x + mark.width);
        await page.touchscreen.tap(right, y);
        await postmark(2).waitFor({timeout: 3000});
        await checkWax(right);
        const before = await rail.evaluate(e => e.scrollLeft);
        const cdp = await context.newCDPSession(page);
        await cdp.send('Input.dispatchTouchEvent', {type: 'touchStart', touchPoints: [{x: right, y}]});
        for (let dx = 15; dx <= 90; dx += 15) {
            await cdp.send('Input.dispatchTouchEvent', {type: 'touchMove', touchPoints: [{x: right - dx, y}]});
            await page.waitForTimeout(25);
        }
        await page.waitForTimeout(150);
        await cdp.send('Input.dispatchTouchEvent', {type: 'touchEnd', touchPoints: []});
        await page.waitForFunction(([el, start]) => el.scrollLeft > start + 25, [rail, before], {timeout: 2500});
        await showCard(page, rail, 'Tap and click events');
        assert(await postmark(2).isVisible(), 'swiping the envelope scrolls without stamping');
        await cdp.detach();
    }
    assert.equal(context.pages().length, 1, 'the envelope is independent of the docs link');
}

async function artworkPixels([first, second]) {
    async function decode(encoded) {
        const bytes = Uint8Array.from(atob(encoded), c => c.charCodeAt(0));
        const bitmap = await createImageBitmap(new Blob([bytes], {type: 'image/png'}));
        const ctx = new OffscreenCanvas(bitmap.width, bitmap.height).getContext('2d');
        ctx.drawImage(bitmap, 0, 0);
        bitmap.close();
        return ctx.getImageData(0, 0, ctx.canvas.width, ctx.canvas.height).data;
    }
    const [a, b] = await Promise.all([decode(first), second && decode(second)]);
    let moved = 0, colored = 0, lit = 0, low = 255, high = 0;
    for (let k = 0; k < a.length; k += 4) {
        if (b && Math.abs(a[k] - b[k]) > 12) moved++;
        if (a[k] > 120) lit++;
        const max = Math.max(a[k], a[k+1], a[k+2]);
        const min = Math.min(a[k], a[k+1], a[k+2]);
        // The site’s light paper is deliberately warm; it isn’t colored artwork.
        if (max - min > 15) colored++;
        low = Math.min(low, min);
        high = Math.max(high, max);
    }
    return {moved, colored, lit, pixels: a.length / 4, range: high - low};
}

// The native scroller can reach its target before the paint catches up.
async function waitForWash(page, clip, painted, message) {
    const deadline = Date.now() + 3000;
    do {
        const frame = await page.screenshot({clip});
        const stats = await page.evaluate(artworkPixels, [frame.toString('base64')]);
        if (painted(stats)) return;
    } while (Date.now() < deadline);
    assert.fail(message);
}

for (const [width, renderer, theme, motion] of [
    [1440, 'gpu', 'dark', 'no-preference'],
    [390, 'cpu', 'light', 'reduce'],
]) {
    test(`carousel illustrations and editable tag: ${renderer}, ${theme}, ${motion}, ${width}px`, async () => {
        const browser = await chromium.launch({channel: 'chrome'});
        try {
            const context = await browser.newContext({viewport: {width, height: 840}, reducedMotion: motion, hasTouch: width === 390});
            const page = await context.newPage();
            if (theme === 'light') await page.addInitScript(() => localStorage.setItem('pax-site-theme', 'light'));
            const errors = [];
            page.on('pageerror', error => errors.push(error.message));
            await context.route('https://docs.pax.dev/**', route => route.fulfill({body: 'Documentation'}));
            await page.goto(new URL('/?pax_renderer=' + renderer, process.env.PAX_SITE_URL).href, {waitUntil: 'domcontentloaded'});
            const rail = await enterGallery(page);
            assert.equal(await page.getByRole('button', {name: /^(Pause|Resume) carousel$/}).count(), 0);
            const railHeight = await rail.evaluate(e => e.clientHeight);
            // The scroll host includes 36px of insets and two 12px chrome allowances.
            assert.equal(railHeight, Math.round((width < 760 ? 597.6 : 568.8) * 0.85 + 60));
            if (renderer === 'gpu') {
                const title = await text(page, /^Meet your Creative Toolkit$/).boundingBox();
                // Sample the center of the finished wash, clear of the floating navigation and rail.
                const clip = {x: width / 4, y: Math.round(title.y + title.height), width: width / 2, height: 80};
                await waitForWash(page, clip, ({colored, pixels, range}) => colored > pixels * 0.5 && range > 180,
                    'colored pigment and dark cutouts are both visible');
            }
            if (theme === 'light') {
                await page.waitForFunction(() => document.documentElement.dataset.paxTheme === 'light');
            }
            assert.equal(await text(page, /^Painterly rendering$/).count(), 0);
            assert.equal(await text(page, /^(?:MOUNT \/ UNMOUNT|ONE FORM \/ ONE PLANE)$/).count(), 0);
            const catalog = await (await page.request.get(new URL('/route-metadata.json', page.url()).href)).json();
            assert.equal(catalog.documents['/'].match(/<h2>Meet your Creative Toolkit<\/h2>/g)?.length, 1,
                'the calligraphic title has one readable heading');
            const summaries = await page.evaluate(html => Object.fromEntries(
                [...new DOMParser().parseFromString(html, 'text/html').querySelectorAll('h3')]
                    .map(h => [h.textContent, h.nextElementSibling?.textContent])), catalog.documents['/']);
            for (const [title, retiredCaption, docs] of scenes) {
                await showCard(page, rail, title);
                // Hover the newly centered card to hold the rail while its illustration runs.
                const stamp = title === 'Tap and click events';
                // The interactive seal lives in the projected slot, above the docs link.
                const hoverY = stamp ? (await text(page, /^PAX POST \/ 0$/).boundingBox()).y + 60 : 480;
                await page.mouse.move(width / 2, hoverY);
                await page.waitForTimeout(300);
                // The page also has a text measurement surface. Check the rendered label.
                const description = page.locator('.native-leaf').getByText(summaries[title], {exact: true}).first();
                assert(summaries[title] && await description.isVisible(),
                    title + ': the visible description should match its reader text');
                if (retiredCaption) assert.equal(await text(page, retiredCaption).count(), 0, title + ': no illustration caption');
                const box = await text(page, new RegExp('^' + title + '$')).boundingBox();
                const body = await description.boundingBox();
                assert(body.y >= box.y + box.height + 8, title + ': title and description have room to wrap');
                const railBottom = await rail.evaluate(e => e.getBoundingClientRect().bottom);
                assert(body.y + body.height <= railBottom - 85, title + ': description clears the documentation link');
                const editable = stamp || title === '3D-transformed forms';
                const clip = artClip(box);
                if (title === 'Subscriptions & Effects') {
                    await page.waitForFunction(({x, y, width, height}) =>
                        [...document.querySelectorAll('.native-leaf')].some(e => {
                            const r = e.getBoundingClientRect();
                            return /^(OPEN|CLOSED)$/.test(e.textContent.trim()) && r.height > 15 &&
                                r.x >= x && r.right <= x + width && r.y >= y && r.bottom <= y + height;
                        }), clip);
                }
                if (title === 'Reactive Image Sources') {
                    // The dial and label can animate even with an empty aperture.
                    const scale = clip.width / 240;
                    const disc = {x: Math.round(clip.x + 42 * scale), y: Math.round(clip.y + 30 * scale),
                        width: Math.round(60 * scale), height: Math.round(60 * scale)};
                    let lit = 0;
                    for (let attempt = 0; attempt < 8 && lit < 40 * scale * scale; attempt++) {
                        const frame = await page.screenshot({clip: disc});
                        ({lit} = await page.evaluate(artworkPixels, [frame.toString('base64')]));
                        if (!lit) await page.waitForTimeout(150);
                    }
                    assert(lit >= 40 * scale * scale, 'an illuminated lunar plate is visible inside the aperture');
                }
                const capture = () => page.screenshot({clip});
                const hoverStart = stamp && await rail.evaluate(e => e.scrollLeft);
                let first = await capture();
                if (motion === 'reduce') {
                    // A newly visible plate can still be mounting details like the footlights.
                    // Wait for a painted, stable baseline before the 600ms comparison.
                    const deadline = Date.now() + 3000;
                    do {
                        await page.waitForTimeout(150);
                        const next = await capture();
                        const {moved, range} = await page.evaluate(artworkPixels,
                            [next.toString('base64'), first.toString('base64')]);
                        first = next;
                        if (range > 85 && moved < 10) break;
                    } while (Date.now() < deadline);
                }
                if (process.env.PAX_GALLERY_PROOFS) {
                    // Capture the full media frame, excluding neighboring cards.
                    await page.screenshot({clip: {x: Math.round(box.x - 12), y: Math.round(box.y - 227),
                        width: Math.round(box.width + 24), height: 182},
                        path: require('node:path').join(process.env.PAX_GALLERY_PROOFS, theme + '-' + title + '.png')});
                }
                let result;
                // Scoped Lighting switches trays every 3.2s. Observe a full hold
                // before calling it frozen, even if the first shot just missed a switch.
                const samples = motion === 'reduce' || stamp ? 1 : title === 'Scoped Lighting' ? 7 : 4;
                for (let i = 0; i < samples; i++) {
                    await page.waitForTimeout(600);
                    result = await page.evaluate(artworkPixels,
                        [first.toString('base64'), (await capture()).toString('base64')]);
                    if (result.moved > 55) break;
                }
                if (stamp) assert.equal(await rail.evaluate(e => e.scrollLeft), hoverStart,
                    'holding the pointer over the envelope pauses the rail');
                assert(result.colored < result.pixels * 0.006 && result.range > 85,
                    title + ' should have neutral ink and visible contrast: ' + JSON.stringify(result));
                assert(motion === 'reduce' || stamp ? result.moved < 10 : result.moved > 55,
                    title + ' ' + motion + ': ' + JSON.stringify(result));
                if (title === 'Keyframe easing') await checkKeyReturns(page, clip, motion === 'reduce');
                let docPoint = {x: clip.x + clip.width / 2, y: clip.y + clip.height / 2};
                if (stamp) {
                    await checkSeal(page, rail, context);
                } else if (editable) {
                    assert.equal(await text(page, /^Baggage claim\s*\//i).count(), 0);
                    assert(await text(page, /^PASSENGER \/ 01$/).isVisible());
                    const input = page.getByPlaceholder('Passenger name', {exact: true});
                    assert.equal(await input.inputValue(), 'Miso');
                    const field = await input.boundingBox();
                    await page.mouse.click(field.x + field.width / 2, field.y + field.height / 2);
                    assert(await input.evaluate(e => document.activeElement === e), 'the moving name field takes focus');
                    await input.press('ControlOrMeta+a');
                    await page.keyboard.type('Miso Jr.');
                    await page.waitForTimeout(700);
                    assert.equal(await input.inputValue(), 'Miso Jr.');
                    assert.equal(context.pages().length, 1, 'editing does not open docs');
                }
                if (editable) {
                    const footerLabel = text(page, stamp ? /^INPUT EVENTS DOCS\s*→$/ : /^SPATIAL TRANSFORMS DOCS\s*→$/);
                    let footer = await footerLabel.boundingBox();
                    const bottom = page.viewportSize().height - 24;
                    for (let i = 0; i < 3 && footer.y + footer.height > bottom; i++) {
                        // Scroll the page above the horizontal rail, not the rail itself.
                        await page.mouse.move(8, 150);
                        await page.mouse.wheel(0, Math.ceil(footer.y + footer.height - bottom) + 32);
                        await page.waitForTimeout(200);
                        footer = await footerLabel.boundingBox();
                    }
                    assert(footer.y + footer.height <= bottom, title + ': documentation link is in the viewport');
                    docPoint = {x: footer.x + 30, y: footer.y + footer.height / 2};
                }
                const [doc] = await Promise.all([context.waitForEvent('page', {timeout: 7000}).catch(() => {
                    throw Error(title + ': clicking its ' + (editable ? 'footer' : 'illustration') + ' did not open its documentation');
                }),
                    page.mouse.click(docPoint.x, docPoint.y)]);
                await doc.waitForURL('https://docs.pax.dev/' + docs);
                await doc.close();
                await page.bringToFront();
            }
            if (renderer === 'gpu') {
                // Follow the paint past the bottom of the rail and into the section padding.
                const bottom = await rail.evaluate(e => e.getBoundingClientRect().bottom);
                await page.mouse.move(8, 100);
                await page.mouse.wheel(0, Math.round(bottom - 500));
                await page.waitForFunction(rail =>
                    Math.abs(rail.getBoundingClientRect().bottom - 500) < 5, rail);
                await waitForWash(page, {x: width / 4, y: 530, width: width / 2, height: 24},
                    ({colored, pixels}) => colored > pixels * 0.7, 'the last wash reaches the lower edge of the gallery');
            }
            assert.match(catalog.documents['/'], /<h3>Tap and click events<\/h3>/);
            assert.doesNotMatch(catalog.documents['/'], /Painterly rendering|Static HTML extraction/);
            for (const retired of ['Relative Property Values', 'Multi-Axis Properties', 'Reader and crawler text',
                'Screenshot Sequences', 'Pax Formatter', 'Local Docs & Examples', 'Project Metadata', 'Scroll Snapping']) {
                assert(!Object.hasOwn(summaries, retired), retired + ' is no longer in the gallery');
            }
            assert.match(catalog.documents['/print-room'], /<h1>After Hours<\/h1>/);
            assert.match(catalog.documents['/print-room'], /<a href="\/gallery\/ticket.txt"/);
            assert.deepEqual(errors, []);
        } finally { await browser.close(); }
    });
}
