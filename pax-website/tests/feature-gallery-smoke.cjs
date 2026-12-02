// Run with PAX_SITE_URL pointing at a built website and Playwright available.
const assert = require('node:assert/strict');
const {test} = require('node:test');
const {chromium} = require('playwright');

const text = (page, value) => page.locator('.native-leaf').filter({hasText: value}).first();
const button = (page, label) => page.getByRole('button', {name: label, exact: true}).first();

async function enterGallery(page) {
    const heading = text(page, /^Simple meets powerful$/);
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
    return page.evaluateHandle(() => [...document.querySelectorAll('.scroller-container')]
        .find(e => e.clientHeight > 240 && e.scrollWidth > e.clientWidth * 10));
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
    ['Component stores', null, 'components-composition.html#provide-and-borrow-a-store'],
    ['Perspective and animatable cameras', null, '2d-and-3d.html#controlling-the-root-camera'],
    ['Transform origins', null, 'layout-responsiveness.html#transforms-and-origins'],
    ['Image fitting', null, 'text-fonts-images.html#fit-an-image-into-its-bounds'],
    ['Keyframe easing', null, 'animation-motion.html#easing'],
    ['Keyed lists', /^List order\s*\//, 'components-composition.html#keyed-lists'],
    ['Component slots', /^Projection\s*\/\s*slot\(/, 'components-composition.html#slots'],
    ['3D router transitions', /^Location\s*\/(arrivals|departures)$/, 'routing.html#cuboid-route-transitions'],
    ['Mesh gradients', /^Fill\s*\/\s*(mesh|linear) gradient/, 'drawing-styling.html#mesh-gradients'],
    ['3D-transformed forms', null, '2d-and-3d.html#add-depth-to-a-flat-interface'],
    ['Fixed overlays and component transfers', /^Transfer\s*\/\s*state preserved$/, 'compositing-effects.html#fixed-overlays'],
    ['Async execution', /^Request [12]\s*\//, 'application-lifecycle-async.html#load-retry-replace-and-cancel-a-request'],
    ['Reader and crawler text', /^Build time\s*\//, 'accessibility.html#reading-static-web-content'],
    ['Template Hot Reload', /^Pinball\s*\//, 'getting-started.html#hot-reloading'],
    ['Vector Materials', /^Assay tray\s*\//, 'api/pax-runtime-api/drawing.html#material'],
    ['Enter & Exit Transitions', /^Cuckoo\s*\//, 'animation-motion.html#in-transitions'],
    ['Animated Reflow', /^Shelf\s*\//, 'animation-motion.html#container-owned-motion'],
    ['Dynamic Classes', /^Plate\s*\//, 'template-language.html#ids-and-classes'],
    ['Content Autosizing', /^Deli ticket\s*\//, 'layout-responsiveness.html#autosize'],
    ['Scoped Lighting', /^Scope\s*\//, 'api/pax-std/drawing/lighting.html'],
    ['Photo Picker', /^Locket\s*\//, 'user-interface-controls.html#photopicker'],
    ['Inspectable Examples', /^Windmill\s*\//, 'api/pax-std/reference/example_host.html'],
    ['Touch Capture', /^Mixer\s*\//, 'event-handling-rust.html'],
    ['Custom Cursors', /^Map\s*\//, 'api/pax-runtime-api/cursor.html'],
    ['Declarative Routing', null, 'routing.html'],
    ['Hosted Fonts', null, 'text-fonts-images.html#font-values'],
];

// Measure from the card title: the media frame's center is 132px above it,
// irrespective of whether the illustration contains any native text.
function artClip(heading) {
    const scale = Math.min(1, (heading.width + 40 - 48) / 288);
    return {x: Math.round(heading.x + heading.width / 2 - 120 * scale),
        y: Math.round(heading.y - 132 - 64 * scale),
        width: Math.round(240 * scale), height: Math.round(120 * scale)};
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
    const [a, b] = await Promise.all([decode(first), decode(second)]);
    let moved = 0, colored = 0, low = 255, high = 0;
    for (let k = 0; k < a.length; k += 4) {
        if (Math.abs(a[k] - b[k]) > 12) moved++;
        const max = Math.max(a[k], a[k+1], a[k+2]);
        const min = Math.min(a[k], a[k+1], a[k+2]);
        // The site’s light paper is deliberately warm; it isn’t colored artwork.
        if (max - min > 15) colored++;
        low = Math.min(low, min);
        high = Math.max(high, max);
    }
    return {moved, colored, pixels: a.length / 4, range: high - low};
}

for (const [width, renderer, theme, motion] of [
    [1440, 'gpu', 'dark', 'no-preference'],
    [390, 'cpu', 'light', 'reduce'],
]) {
    test(`carousel illustrations and editable tag: ${renderer}, ${theme}, ${motion}, ${width}px`, async () => {
        const browser = await chromium.launch({channel: 'chrome'});
        try {
            const context = await browser.newContext({viewport: {width, height: 840}, reducedMotion: motion});
            const page = await context.newPage();
            const errors = [];
            page.on('pageerror', error => errors.push(error.message));
            await context.route('https://docs.pax.dev/**', route => route.fulfill({body: 'Documentation'}));
            await page.goto(new URL('/?pax_renderer=' + renderer, process.env.PAX_SITE_URL).href, {waitUntil: 'domcontentloaded'});
            await page.waitForSelector('[data-pax-loading="active"]', {timeout: 120000});
            const rail = await enterGallery(page);
            await button(page, 'Pause carousel').click();
            if (theme === 'light') {
                await button(page, 'Switch to light mode').click();
                await page.waitForFunction(() => document.documentElement.dataset.paxTheme === 'light');
            }
            assert.equal(await text(page, /^Painterly rendering$/).count(), 0);
            assert.equal(await text(page, /^(?:MOUNT \/ UNMOUNT|ONE FORM \/ ONE PLANE)$/).count(), 0);
            const catalog = await (await page.request.get(new URL('/route-metadata.json', page.url()).href)).json();
            const summaries = await page.evaluate(html => Object.fromEntries(
                [...new DOMParser().parseFromString(html, 'text/html').querySelectorAll('h3')]
                    .map(h => [h.textContent, h.nextElementSibling?.textContent])), catalog.documents['/']);
            for (const [title, retiredCaption, docs] of scenes) {
                await showCard(page, rail, title);
                await page.waitForTimeout(300);
                assert(summaries[title] && await page.getByText(summaries[title], {exact: true}).first().isVisible(),
                    title + ': the visible description should match its reader text');
                if (retiredCaption) assert.equal(await text(page, retiredCaption).count(), 0, title + ': no illustration caption');
                const box = await text(page, new RegExp('^' + title + '$')).boundingBox();
                const editable = title === '3D-transformed forms';
                const clip = artClip(box);
                const capture = () => page.screenshot({clip});
                const first = await capture();
                if (process.env.PAX_GALLERY_PROOFS) {
                    // Capture the full media frame, excluding neighboring cards.
                    await page.screenshot({clip: {x: Math.round(box.x - 4), y: Math.round(box.y - 219),
                        width: Math.round(box.width + 8), height: 174},
                        path: require('node:path').join(process.env.PAX_GALLERY_PROOFS, theme + '-' + title + '.png')});
                }
                let result;
                // Allow a short endpoint hold without mistaking it for a frozen plate.
                for (let i = 0; i < (motion === 'reduce' ? 1 : 4); i++) {
                    await page.waitForTimeout(600);
                    result = await page.evaluate(artworkPixels,
                        [first.toString('base64'), (await capture()).toString('base64')]);
                    if (result.moved > 55) break;
                }
                assert(result.colored < result.pixels * 0.006 && result.range > 85,
                    title + ' should have neutral ink and visible contrast: ' + JSON.stringify(result));
                assert(motion === 'reduce' ? result.moved < 10 : result.moved > 55,
                    title + ' ' + motion + ': ' + JSON.stringify(result));
                if (title === 'Keyframe easing') await checkKeyReturns(page, clip, motion === 'reduce');
                let docPoint = {x: clip.x + clip.width / 2, y: clip.y + clip.height / 2};
                if (editable) {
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
                    const footerLabel = text(page, /^SPATIAL TRANSFORMS\s*→$/);
                    let footer = await footerLabel.boundingBox();
                    const bottom = page.viewportSize().height - 24;
                    for (let i = 0; i < 3 && footer.y + footer.height > bottom; i++) {
                        // Scroll the page above the horizontal rail, not the rail itself.
                        await page.mouse.move(8, 150);
                        await page.mouse.wheel(0, Math.ceil(footer.y + footer.height - bottom) + 32);
                        await page.waitForTimeout(200);
                        footer = await footerLabel.boundingBox();
                    }
                    assert(footer.y + footer.height <= bottom, 'the tag documentation link is in the viewport');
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
            assert.match(catalog.documents['/'], /<h3>Reader and crawler text<\/h3>/);
            assert.doesNotMatch(catalog.documents['/'], /Painterly rendering|Static HTML extraction/);
            assert.match(catalog.documents['/print-room'], /<h1>After Hours<\/h1>/);
            assert.match(catalog.documents['/print-room'], /<a href="\/gallery\/ticket.txt"/);
            assert.deepEqual(errors, []);
        } finally { await browser.close(); }
    });
}
