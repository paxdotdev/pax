// Run against a built GPU website with PAX_SITE_URL and Playwright available.
const assert = require('node:assert/strict');
const {test} = require('node:test');
const {chromium} = require('playwright');

// Count contiguous subtractive hues along a single edge, ignoring blended
// transition pixels. Seeing all three somewhere isn't enough: CMYCMY is two cycles.
async function readGlint(encoded) {
    const bytes = Uint8Array.from(atob(encoded), c => c.charCodeAt(0));
    const image = await createImageBitmap(new Blob([bytes], {type: 'image/png'}));
    const ctx = new OffscreenCanvas(image.width, image.height).getContext('2d');
    ctx.drawImage(image, 0, 0);
    const {data} = ctx.getImageData(0, 0, image.width, image.height);
    let bestGap = 0, centerHue = '', oneCycle = false;
    for (let row = 0; row < image.height; row++) {
        const bands = [];
        for (let col = 0; col < image.width; col++) {
            const k = (row * image.width + col) * 4;
            for (let c = 0; c < 3; c++) {
                const others = Math.min(data[k + (c + 1) % 3], data[k + (c + 2) % 3]);
                if (others - data[k + c] <= 18) continue;
                if (col === Math.floor(image.width / 2) && others - data[k + c] > bestGap) {
                    bestGap = others - data[k + c];
                    centerHue = 'CMY'[c];
                }
                const last = bands.at(-1);
                if (last?.channel === c) last.pixels++;
                else bands.push({channel: c, pixels: 1});
                break;
            }
        }
        const sequence = bands.filter(b => b.pixels >= 2).map(b => 'CMY'[b.channel]).join('');
        // A rolling phase can split one pigment between the two ends.
        if (sequence.length >= 3 && sequence.length <= 4 &&
            ('CMYCMY'.includes(sequence) || 'YMCYMC'.includes(sequence))) oneCycle = true;
    }
    return {centerHue, oneCycle};
}

// A 56px pill has a 28px end radius. Three pixels in from either edge,
// the silhouette should be about 15px narrower on each side than at its center.
async function pillInsets({encoded, center}) {
    const bytes = Uint8Array.from(atob(encoded), c => c.charCodeAt(0));
    const image = await createImageBitmap(new Blob([bytes], {type: 'image/png'}));
    const ctx = new OffscreenCanvas(image.width, image.height).getContext('2d');
    ctx.drawImage(image, 0, 0);
    const {data, width, height} = ctx.getImageData(0, 0, image.width, image.height);
    const edge = (y, direction) => {
        // Start outside the centered label and follow the white pool to the dark cloth.
        let x = center + 60 * direction;
        while (x > 0 && x < width && data[(y * width + x) * 4] > 120) x += direction;
        return x;
    };
    return [-1, 1].flatMap(direction => [3, height - 4].map(y =>
        direction * (edge(Math.floor(height / 2), direction) - edge(y, direction))));
}

for (const width of [1280, 390]) {
    test(`the hero has a pill silhouette and both pool faces stay rimless at ${width}px`, async () => {
        const browser = await chromium.launch({channel: 'chrome'});
        try {
            // Hold the water still while sampling the silhouettes.
            const page = await browser.newPage({
                viewport: {width, height: 950},
                deviceScaleFactor: 1,
                reducedMotion: 'reduce',
            });
            await page.goto(new URL('/?pax_renderer=gpu', process.env.PAX_SITE_URL).href);
            await page.waitForFunction(() => document.querySelector('.pax-loading-overlay')?.hidden
                || document.querySelector('[data-pax-loading="active"]'), null, {timeout: 120000});
            await page.waitForTimeout(2200);
            const labels = page.locator('.native-leaf').filter({hasText: /^Get Started$/});
            const box = await labels.evaluateAll(els => els.map(el => el.getBoundingClientRect().toJSON())
                .find(b => b.height === 28 && b.y > 0 && b.bottom < innerHeight));
            assert(box);
            const tab = await page.getByRole('button', {name: 'VIEW SOURCE', exact: true}).first().boundingBox();
            assert(tab);

            const sampleEdge = async (x, y, edgeY, sampleWidth) => {
                await page.mouse.move(x, y);
                await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
                const png = await page.screenshot({clip: {x: x - sampleWidth / 2, y: edgeY, width: sampleWidth, height: 8}});
                return page.evaluate(readGlint, png.toString('base64'));
            };
            const ctaX = Math.round(box.x + box.width / 2), ctaY = Math.round(box.y + box.height / 2);
            const face = await page.screenshot({clip: {x: 0, y: ctaY - 28, width, height: 56}});
            const insets = await page.evaluate(pillInsets, {encoded: face.toString('base64'), center: ctaX});
            for (const inset of insets) assert.ok(inset >= 11 && inset <= 19, `unexpected pill insets ${insets}`);
            const cta = await sampleEdge(ctaX, ctaY, ctaY - 30, 76);
            assert(!cta.oneCycle && !cta.centerHue, 'the water face must not acquire a CMY rim');
            const readAt = dx => sampleEdge(Math.round(tab.x + tab.width / 2) + dx,
                Math.round(tab.y + tab.height / 2), Math.round(tab.y) - 2, 36);
            // SiteTheme explicitly disables source_tab_rim. Moving the pointer
            // along the tab should leave the same neutral edge as the hero CTA.
            for (const dx of [-24, -12, 0, 12, 24]) {
                const {centerHue, oneCycle} = await readAt(dx);
                assert(!centerHue && !oneCycle, `unexpected chromatic rim at offset ${dx}`);
            }
        } finally {
            await browser.close();
        }
    });
}
