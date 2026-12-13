// Run against the local website with PAX_SITE_URL and Playwright available.
const assert = require('node:assert/strict');
const {test} = require('node:test');
const {chromium} = require('playwright');

test('Portal prompts leave a stable, tappable button and respect reduced motion', async () => {
    const browser = await chromium.launch({channel: 'chrome', args: ['--enable-unsafe-webgpu', '--enable-unsafe-swiftshader']});
    try {
        const page = await browser.newPage({
            viewport: {width: 390, height: 844}, hasTouch: true, reducedMotion: 'reduce',
        });
        await page.goto(new URL('/', process.env.PAX_SITE_URL).href);
        const leaf = re => page.locator('.native-leaf').filter({hasText: re}).first();
        // Sample on animation frames. A short draft can come and go between
        // Playwright's increasingly spaced locator retries.
        const waitForDraft = full => page.waitForFunction(text =>
            [...document.querySelectorAll('.native-leaf')].some(node => {
                const draft = node.textContent.trim().replace(/\s+/g, ' ');
                return draft.length >= 3 && draft.length < text.length && text.startsWith(draft);
            }), full, {timeout: 6500});
        const title = leaf(/^Coming soon: Pax Portal$/);
        const paragraph = leaf(/^A visual, promptable, designable workspace/);
        const button = page.getByRole('button', {name: 'GET NOTIFIED', exact: true});
        await page.waitForFunction(() => [...document.querySelectorAll('.scroller-container')]
            .some(el => el.scrollHeight - el.clientHeight > 2000));
        const scroller = await page.evaluateHandle(() => [...document.querySelectorAll('.scroller-container')]
            .sort((a, b) => (b.scrollHeight - b.clientHeight) - (a.scrollHeight - a.clientHeight))[0]);
        // Earlier sections settle as they enter the viewport.
        for (let i = 0; i < 36; i++) {
            const box = await title.boundingBox({timeout: 300}).catch(() => null);
            if (box && Math.abs(box.y - 220) < 3) break;
            const delta = box ? Math.max(-1100, Math.min(1100, box.y - 220)) : 670;
            await scroller.evaluate((el, dy) => el.scrollTop += dy, delta);
            await page.waitForTimeout(350);
        }
        await page.waitForTimeout(400);
        const a = await title.boundingBox(), b = await paragraph.boundingBox(), c = await button.boundingBox();
        assert.ok(a.y > 170 && c.y + c.height < 700);
        assert.ok(Math.abs(c.x + c.width / 2 - 195) < 1);
        assert.ok(Math.abs(a.x + a.width / 2 - (c.x + c.width / 2)) < 1);
        // The paragraph fills its column. Measure the short final line inside it.
        const lastLineCenter = await paragraph.evaluate(node => {
            const range = document.createRange();
            range.selectNodeContents(node);
            const line = [...range.getClientRects()].filter(r => r.width > 0).at(-1);
            return line.x + line.width / 2;
        });
        assert.ok(Math.abs(lastLineCenter - (c.x + c.width / 2)) < 1);
        assert.ok(Math.abs(c.width - 177.1) < 1 && Math.abs(c.height - 50.6) < 1);
        assert.ok(Math.abs(b.y - a.y - a.height - 38) < 1);
        assert.ok(Math.abs(c.y - b.y - b.height - 46) < 1);
        assert.equal(await leaf(/^Turn it neon$|^Add some glass bricks and lights\.$|^Encourage engagement$/).count(), 0);
        await page.emulateMedia({reducedMotion: 'no-preference'});
        await waitForDraft('Coming soon: Pax Portal');
        assert.equal(await button.count(), 0);
        const activeTitle = await title.boundingBox();
        const neon = leaf(/^Turn it neon$/);
        await neon.waitFor({timeout: 6000});
        await page.waitForTimeout(600);
        const command = await neon.boundingBox();
        assert.ok(command.y + command.height <= activeTitle.y);
        await waitForDraft('A visual, promptable, designable workspace for turning your imagination into pixels.');
        assert.equal(await button.count(), 0);
        await waitForDraft('GET NOTIFIED');
        await button.waitFor({timeout: 3500});
        const original = await button.elementHandle();
        const activeButton = await original.boundingBox();
        assert.deepEqual(await title.boundingBox(), activeTitle);
        // At this width the last word just fits without a caret. Sending
        // the message must leave it on the second line throughout the lift.
        const draftHeight = await page.waitForFunction(text => {
            const draft = [...document.querySelectorAll('.native-leaf')].find(node =>
                node.textContent.startsWith(text) && node.textContent.length > text.length);
            return draft && draft.getBoundingClientRect().height;
        }, 'Add some glass bricks and lights.', {timeout: 6000}).then(value => value.jsonValue());
        assert.ok(draftHeight >= 44);
        for (const prompt of [/^Add some glass bricks and lights\.$/, /^Encourage engagement$/]) {
            const message = leaf(prompt);
            await message.waitFor({timeout: 6500});
            await page.waitForTimeout(600);
            const box = await message.boundingBox();
            if (prompt.test('Add some glass bricks and lights.')) assert.equal(box.height, draftHeight);
            assert.ok(box.x >= 0 && box.x + box.width <= 390);
            assert.ok(box.y >= activeButton.y + activeButton.height);
            assert.deepEqual(await original.boundingBox(), activeButton);
        }
        // Check the upper-left crossing on every frame through the eyes, bell
        // and comet. A transparent native button must still own this point.
        const crossing = {x: 13, y: 9};
        const staysClickable = await original.evaluate(async (button, point) => {
            const box = button.getBoundingClientRect();
            const until = performance.now() + 7300;
            do {
                await new Promise(resolve => requestAnimationFrame(resolve));
                const hit = document.elementFromPoint(box.x + point.x, box.y + point.y);
                if (!button.contains(hit)) return false;
            } while (performance.now() < until);
            return true;
        }, crossing);
        assert.ok(staysClickable);
        assert.equal(await leaf(/^Encourage engagement$/).count(), 0);
        const fields = await page.locator('.native-leaf').filter({hasText: /^Prompt$/})
            .evaluateAll(nodes => nodes.map(node => node.getBoundingClientRect().top));
        assert.ok(fields.every(y => y < activeTitle.y || y > activeButton.y + 210));
        assert.deepEqual(await original.boundingBox(), activeButton);
        await original.tap({position: crossing});
        await leaf(/^Stay in the loop$/).waitFor({timeout: 3500});
        await page.getByRole('button', {name: 'Close', exact: true}).first().tap();
        await leaf(/^Stay in the loop$/).waitFor({state: 'detached'});
        assert.deepEqual(await original.boundingBox(), activeButton);
    } finally {
        await browser.close();
    }
});
