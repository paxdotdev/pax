const assert = require('node:assert/strict');
const {test} = require('node:test');
const {chromium} = require('playwright-core');

for (const action of ['cancelled', 'failed']) {
    test(`a ${action} application download retries, hands off input and closes cleanly`, async () => {
        const browser = await chromium.launch({channel: 'chrome'});
        try {
            const page = await browser.newPage();
            const errors = [];
            page.on('pageerror', error => errors.push(error.message));
            const url = new URL(process.env.PAX_FIXTURE_URL);
            url.searchParams.set('pax_renderer', 'gpu');
            let transfers = 0;
            let resume;
            const hold = new Promise(resolve => { resume = resolve; });
            await page.route('**/split_application.wasm*', async request => {
                if (++transfers === 1) {
                    if (action === 'failed') return request.fulfill({status: 503});
                    // Hold the transfer until the user's cancel action wins.
                    await hold;
                    return request.abort();
                }
                return request.continue();
            });
            const button = name => page.getByRole('button', {name, exact: true});
            const stage = name => page.locator(`[data-pax-loading="${name}"]`).waitFor({state: 'attached'});
            const first = page.waitForRequest('**/split_application.wasm*');
            await page.goto(url.href, {waitUntil: 'domcontentloaded'});
            await first;
            if (action === 'cancelled') {
                await button('Cancel').click();
                await stage(action);
                resume();
            }
            await stage(action);
            await button('Retry').click();
            await stage('active');
            assert.equal(transfers, 2);
            const input = page.getByRole('textbox');
            await input.click();
            await page.keyboard.type('Ready');
            assert.equal(await input.inputValue(), 'Ready');
            await page.close();
            assert.deepEqual(errors, []);
        } finally {
            await browser.close();
        }
    });
}
