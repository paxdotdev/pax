const assert = require('node:assert/strict');
const {test} = require('node:test');
const {chromium} = require('playwright-core');

async function visibleText(page, prefix) {
    // Exclude the URL's reader article and the incoming route's staged text.
    await page.waitForFunction(prefix => [...document.querySelectorAll('.pax-mount .native-leaf')]
        .some(el => !el.closest('[inert]') && el.textContent.trim().startsWith(prefix)
            && el.checkVisibility({visibilityProperty: true})), prefix);
}

async function retryButton(page) {
    const button = page.getByRole('button', {name: 'Retry', exact: true});
    await button.waitFor();
    return button.evaluate(el => {
        const box = el.getBoundingClientRect();
        return {
            id: el.closest('.native-leaf').getAttribute('pax_id'),
            x: box.x + box.width / 2,
            y: box.y + box.height / 2,
        };
    });
}

for (const touch of [false, true]) {
    test(`${touch ? 'Touch' : 'Mouse'} release after Back cannot retry another station`, async () => {
        const browser = await chromium.launch({channel: 'chrome'});
        try {
            const page = await browser.newPage({viewport: {width: 390, height: 844}, hasTouch: true});
            const client = await page.context().newCDPSession(page);
            const errors = [];
            page.on('pageerror', error => errors.push(error.message));
            assert.ok(process.env.PAX_FIXTURE_URL, 'Set PAX_FIXTURE_URL to the Web preview URL');
            const url = new URL(process.env.PAX_FIXTURE_URL);
            url.searchParams.set('pax_renderer', 'gpu');
            await page.goto(url.href, {waitUntil: 'domcontentloaded'});

            // Use browser history so the original contact can stay down across navigation.
            await page.getByRole('button', {name: 'South'}).click();
            await visibleText(page, 'South station');
            await page.getByRole('button', {name: 'North'}).click();
            await visibleText(page, 'North station');
            const {id, x, y} = await retryButton(page);
            await page.evaluate(() => {
                window.retryEvents = [];
                for (const name of ['touchstart', 'mousedown', 'click']) {
                    document.addEventListener(name, event => {
                        const button = event.target.closest('button');
                        if (button?.textContent.trim() === 'Retry') {
                            window.retryEvents.push([name, button.closest('.native-leaf').getAttribute('pax_id')]);
                        }
                    }, true);
                }
            });
            if (touch) {
                await client.send('Input.dispatchTouchEvent', {type: 'touchStart', touchPoints: [{x, y}]});
            } else {
                await page.mouse.move(x, y);
                await page.mouse.down();
            }
            await page.goBack();
            await visibleText(page, 'South station');
            const next = await retryButton(page);
            assert.notEqual(next.id, id);
            assert.ok(Math.hypot(next.x - x, next.y - y) < 2, 'Retry is still under the pointer');
            if (touch) await client.send('Input.dispatchTouchEvent', {type: 'touchEnd', touchPoints: []});
            else await page.mouse.up();
            await visibleText(page, 'Station offline.');
            assert.deepEqual(await page.evaluate(() => window.retryEvents), [[touch ? 'touchstart' : 'mousedown', id]]);

            if (touch) await page.touchscreen.tap(x, y);
            else await page.mouse.click(x, y);
            await visibleText(page, 'South · Sample 1 ');
            const clicks = await page.evaluate(() => window.retryEvents.filter(([type]) => type === 'click'));
            assert.deepEqual(clicks, [['click', next.id]]);
            // A successful retry must leave Forward pointing at North.
            await page.goForward();
            await visibleText(page, 'North station');
            assert.deepEqual(errors, []);
        } finally {
            await browser.close();
        }
    });
}

test('the shared loader sees the destination and only the route being replaced stops accepting edits', async () => {
    const browser = await chromium.launch({channel: 'chrome'});
    try {
        const page = await browser.newPage({viewport: {width: 620, height: 806}});
        const errors = [];
        page.on('pageerror', error => errors.push(error.message));
        const url = new URL(process.env.PAX_FIXTURE_URL);
        url.searchParams.set('pax_renderer', 'gpu');
        await page.goto(url.href, {waitUntil: 'domcontentloaded'});
        const button = name => page.getByRole('button', {name, exact: true});
        await button('North').waitFor();
        const field = page.locator('.pax-mount input[type=text], .pax-mount textarea').first();
        await field.fill('12 cm');
        const original = await field.elementHandle();
        // Allow the first mount unit, then withhold further grants. This
        // exercises the same pending state on fast and slow machines.
        await page.evaluate(() => {
            const tick = window.chassis.tick.bind(window.chassis);
            window.chassis.tick = budget => tick(window.testAllowance ?? budget);
            window.testAllowance = 0.000001;
        });
        const grant = budget => page.evaluate(value => { window.testAllowance = value; }, budget);
        await button('North').click();
        await visibleText(page, 'Opening North');
        await grant(0);
        await page.waitForFunction(el => !!el.closest('[inert]'), original);
        assert.equal(await original.evaluate(el => el.closest('[data-pax-group-parked]') === null), true);
        await original.evaluate(el => el.focus());
        await page.keyboard.type('lost');
        assert.equal(await original.inputValue(), '12 cm');
        await button('Count · 0').click();
        await button('Count · 1').waitFor();
        await page.goBack();
        await grant(null);
        await page.getByText('Opening North', {exact: true}).first().waitFor({state: 'detached'});
        await visibleText(page, 'Field notes');
        assert.equal(await original.evaluate(el => el.isConnected && !el.closest('[inert]')), true);
        assert.equal(await field.inputValue(), '12 cm');
        await button('Show chart').click();
        await visibleText(page, 'At slack tide');
        await field.fill('15 cm');
        assert.equal(await field.inputValue(), '15 cm');

        await grant(0.000001);
        await button('South').click();
        await visibleText(page, 'Opening South');
        await grant(null);
        await visibleText(page, 'South station');
        await page.getByText('Ready · South', {exact: true}).first().waitFor({state: 'detached'});
        await visibleText(page, 'Station offline.');
        await button('Retry').click();
        await visibleText(page, 'South · Sample 1 ');
        await page.close();
        assert.deepEqual(errors, []);
    } finally {
        await browser.close();
    }
});
