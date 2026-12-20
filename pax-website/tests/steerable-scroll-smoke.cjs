// Run against the local website with PAX_SITE_URL and Playwright available.
const assert = require('node:assert/strict');
const {test} = require('node:test');
const {chromium} = require('playwright');

test('typing and enlarging the heading leaves the copy in place', async () => {
    const browser = await chromium.launch({channel: 'chrome'});
    try {
        const page = await browser.newPage({viewport: {width: 1040, height: 888}, reducedMotion: 'no-preference'});
        await page.goto(new URL('/?pax_renderer=gpu', process.env.PAX_SITE_URL).href);
        await page.waitForFunction(() => document.querySelector('[data-pax-loading="active"]') ||
            document.querySelector('.pax-loading-overlay')?.hidden);
        const heading = page.locator('.native-leaf').filter({hasText: /^Exquisitely steerable$/}).first();
        const copy = page.locator('.native-leaf').filter({hasText: /^We aim to make Pax the best possible substrate for crafting pixels with AI\.$/}).first();
        const nodes = {heading: await heading.elementHandle(), copy: await copy.elementHandle()};
        // Move the heading into view before the first letter appears. The
        // transparent selection run grows with the typed and enlarged text.
        const start = await page.evaluate(({heading, copy}) => {
            const title = heading.getBoundingClientRect();
            const top = copy.getBoundingClientRect().top + scrollY;
            scrollBy(0, title.top - 90);
            return {top, width: title.width};
        }, nodes);
        assert.ok(start.width < 20);
        for (const width of [100, 800]) {
            const top = await page.waitForFunction(({heading, copy, width}) =>
                heading.getBoundingClientRect().width > width && copy.getBoundingClientRect().top + scrollY,
                {...nodes, width}, {timeout: 15000}).then(handle => handle.jsonValue());
            assert.ok(Math.abs(top - start.top) < 1, `copy moved from ${start.top} to ${top}`);
        }
    } finally {
        await browser.close();
    }
});

for (const renderer of ['cpu', 'gpu']) {
    test(`the selected heading scrolls with the page independently of the canvas sequence (${renderer})`,
        () => checkHeading(renderer));
}

async function checkHeading(renderer) {
    const browser = await chromium.launch({channel: 'chrome', args: ['--enable-unsafe-webgpu', '--enable-unsafe-swiftshader']});
    try {
        const page = await browser.newPage({viewport: {width: 720, height: 820}, reducedMotion: 'reduce'});
        await page.goto(new URL('/?pax_renderer=' + renderer, process.env.PAX_SITE_URL).href);
        await page.locator('.native-leaf').filter({hasText: /^This website is a Pax app\.$/}).first().waitFor();
        const heading = page.locator('.native-leaf').filter({hasText: /^Exquisitely steerable$/}).first();
        // The home Scroller delegates to the document. Its inner container
        // still has the page height but setting its scrollTop has no effect.
        const scroller = await page.waitForFunction(() => {
            const root = document.scrollingElement;
            return root && root.scrollHeight - root.clientHeight > 2000 && root;
        });
        const advance = async delta => {
            await scroller.evaluate((el, delta) => { el.scrollTop += delta; }, delta);
            await page.waitForTimeout(360);
        };
        // The layout before this section changes as the gallery mounts.
        const snippet = page.locator('.native-leaf').filter({hasText: /^Try it yourself:$/}).first();
        // Keep both the heading and the starter controls in view while the
        // native selection run catches up with the reduced-motion layout.
        for (let i = 0; i < 30; i++) {
            const box = await snippet.boundingBox({timeout: 300}).catch(() => null);
            if (box && Math.abs(box.y - 620) < 3) break;
            await advance(box ? Math.max(-450, Math.min(450, box.y - 620)) : 450);
        }
        // Reduced motion holds the finished scene at every scroll position.
        const picker = page.getByRole('button', {name: 'Choose color', exact: true}).first();
        await picker.waitFor();
        const aim = page.locator('.native-leaf').filter({hasText: /^We aim to make Pax the best possible substrate for crafting pixels with AI\.$/}).first();
        const audience = page.locator('.native-leaf').filter({hasText: /^For designers, developers, and anyone with a vision\.$/}).first();
        const sent = page.locator('.native-leaf').filter({hasText: renderer === 'cpu'
            ? /^Add a background color picker\.$/ : /^Add a color picker for the snakeskin$/}).first();
        const prompt = page.locator('.native-leaf').filter({hasText: /^Prompt$/}).first();
        const [first, second, message, field, label, swatch] = await Promise.all(
            [aim, audience, sent, prompt, snippet, picker].map(node => node.boundingBox()));
        // The native selection run includes the E’s 0.07em left side bearing.
        const title = await page.waitForFunction(node => {
            const text = document.createTreeWalker(node, NodeFilter.SHOW_TEXT).nextNode();
            const size = parseFloat(getComputedStyle(text.parentElement).fontSize);
            if (Math.abs(size - 42 * 1.15 * 1.32) < 0.01) return {x: node.getBoundingClientRect().left, size};
        }, await heading.elementHandle(), {timeout: 5000}).then(value => value.jsonValue());
        assert.ok(Math.abs(title.x + 0.07 * title.size - label.x) < 1);
        const paragraphGap = second.y - first.y - first.height;
        assert.ok(swatch.y + swatch.height < first.y);
        assert.ok(Math.abs(paragraphGap - 34) < 1);
        assert.ok(second.y + second.height < message.y && message.y + message.height < field.y);
        assert.ok(Math.abs(field.x - label.x - 19) < 1);
        assert.ok(Math.abs(label.y - field.y - field.height - paragraphGap) < 1);
        const idea = page.getByRole('button', {name: 'New Idea', exact: true}).first();
        const clipboard = page.getByRole('button', {name: 'Copy to Clipboard', exact: true});
        const [refresh, buttons] = await Promise.all([idea.boundingBox(), clipboard.evaluateAll(nodes =>
            nodes.map(node => node.getBoundingClientRect().toJSON()))]);
        assert.ok(refresh.y > label.y + label.height && refresh.y + refresh.height < 820);
        assert.ok(buttons.some(b => Math.abs(b.y - refresh.y) < 1 && Math.abs(b.x - refresh.x - refresh.width - 8) < 1));
        const sample = async () => ({
            top: (await heading.boundingBox()).y,
            prompt: (await prompt.boundingBox()).y,
            scroll: await scroller.evaluate(el => el.scrollTop),
        });
        const start = await sample();
        for (const delta of [80, -80]) {
            const before = await sample();
            await scroller.evaluate(async (el, delta) => {
                el.scrollTop += delta;
                await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
            }, delta);
            await picker.waitFor();
            const after = await sample();
            assert.equal(after.scroll - before.scroll, delta);
            assert(Math.abs(after.top - before.top + after.scroll - before.scroll) < 3);
            assert(Math.abs(after.prompt - before.prompt + after.scroll - before.scroll) < 3);
        }
        assert(Math.abs((await sample()).top - start.top) < 3);

        // Compare the enlarged paths to the pigment mask, after the motion
        // preference change has settled elsewhere on the page.
        const copyBoxes = () => Promise.all([aim, audience, snippet].map(node => node.boundingBox()));
        await page.emulateMedia({reducedMotion: 'no-preference'});
        if (renderer === 'cpu') {
            await page.waitForTimeout(600);
            assert(await picker.isVisible() && await sent.isVisible());
            return;
        }
        const waitForSend = hasText => page.locator('.native-leaf').filter({hasText}).first().waitFor({timeout: 10000});
        await waitForSend(/^Bigger\.$/);
        const original = await copyBoxes();
        await waitForSend(/^More colorful\.$/);
        assert.deepEqual(await copyBoxes(), original, 'enlarging the glyphs moved the copy');
        await waitForSend(/^Turn the background into animated snakeskin$/);
        assert.deepEqual(await copyBoxes(), original, 'switching to the mask moved the copy');
    } finally {
        await browser.close();
    }
}
