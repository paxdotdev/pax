// Run against a Web release. A debug preview deliberately keeps all bodies linked.
const assert = require('node:assert/strict');
const {test} = require('node:test');
const {chromium} = require('playwright-core');

const moduleRequest = /\/split_pax_\d+\.wasm$/;

async function visible(page, prefix) {
    await page.waitForFunction(value => [...document.querySelectorAll('.pax-mount .native-leaf')]
        .some(node => node.textContent.trim().startsWith(value) && !node.closest('[inert]')
            && node.checkVisibility({visibilityProperty: true, opacityProperty: true})), prefix);
}

async function exercise(run) {
    assert.ok(process.env.PAX_FIXTURE_URL, 'Set PAX_FIXTURE_URL to the release URL');
    const browser = await chromium.launch({channel: 'chrome'});
    try {
        const page = await browser.newPage({viewport: {width: 620, height: 806}});
        const errors = [], requests = [];
        page.on('pageerror', error => errors.push(error.message));
        page.on('request', r => { if (moduleRequest.test(r.url())) requests.push(r.url()); });
        const visit = path => page.goto(new URL(path + '?pax_renderer=gpu', process.env.PAX_FIXTURE_URL).href,
            {waitUntil: 'domcontentloaded'});
        const button = name => page.getByRole('button', {name, exact: true});
        await run({page, button, requests, visit});
        assert.deepEqual(errors, []);
    } finally {
        await browser.close();
    }
}

test('Back cancels a held station and preserves the original field and its value', () =>
    exercise(async ({page, visit, button, requests}) => {
        await visit('/');
        await visible(page, 'Field notes');
        const box = page.getByRole('textbox').first();
        await box.fill('75 cm');
        const old = await box.elementHandle();
        assert.deepEqual(requests, []);
        let release;
        const pending = new Promise(resolve => { release = resolve; });
        await page.route(moduleRequest, async route => {
            await pending;
            await route.continue().catch(() => {});
        }, {times: 1});
        try {
            await button('North').click();
            await visible(page, 'Opening North');
            assert.ok(await old.evaluate(el => el.isConnected && !!el.closest('[inert]')));
            await button('Count · 0').click();
            await button('Count · 1').waitFor();
            await page.goBack();
            await visible(page, 'Field notes');
            assert.ok(await old.evaluate(el => el.isConnected && !el.closest('[inert]') && el.value === '75 cm'));
            await button('South').click();
            await visible(page, 'South station');
        } finally { release(); }
        await button('North').click();
        await visible(page, 'North station');
        assert.equal(requests.length, 2, 'the installed module serves subsequent visits');
        assert.equal(requests[0], requests[1]);
    }));

test('the same page honors a custom indicator or a silent override, including on failure', () =>
    exercise(async ({page, visit, button, requests}) => {
        for (const route of ['station', 'quiet']) {
            let reject;
            const failure = new Promise(resolve => { reject = resolve; });
            await page.route(moduleRequest, async request => {
                await failure;
                await request.fulfill({status: 503});
            }, {times: 1});
            const started = page.waitForRequest(moduleRequest);
            await visit('/' + route + '/North/');
            await started;
            try {
                await button('Count · 0').click();
                await button('Count · 1').waitFor();
                if (route === 'station') await visible(page, 'Opening North');
                else assert.equal(await page.getByText('Opening North', {exact: true}).count(), 0);
                assert.equal(await button('Retry').count(), 0);
            } finally { reject(); }
            await visible(page, route === 'station' ? 'Unavailable · North' : 'Unable to load content');
            if (route === 'quiet') {
                // The short layout has a 32px outlet between y=128 and 160.
                await page.setViewportSize({width: 480, height: 192});
                await page.waitForFunction(() => {
                    const retry = [...document.querySelectorAll('.native-leaf')].find(n => n.textContent.trim() === 'Retry');
                    const box = retry?.getBoundingClientRect();
                    return box && box.height > 0 && box.top >= 128 && box.bottom <= 160;
                }, undefined, {timeout: 3500});
                await page.setViewportSize({width: 620, height: 806});
                await visible(page, 'Unable to load content');
            }
            await button('Retry').click();
            await visible(page, 'North station');
        }
        assert.equal(requests.length, 4);
        assert.equal(new Set(requests).size, 1, 'loader choice is independent of code sharing');
    }));

test('a split chart keeps its Retry control within the row and leaves sibling input live', () =>
    exercise(async ({page, visit, button, requests}) => {
        await visit('/');
        await visible(page, 'Field notes');
        assert.deepEqual(requests, []);
        await page.route(moduleRequest, route => route.fulfill({status: 503}), {times: 1});
        await button('Show chart').click();
        await visible(page, 'At slack tide');
        await visible(page, 'Unable to load content');
        const control = await button('Retry').boundingBox();
        const toggle = await button('Hide chart').boundingBox();
        const notes = await page.locator('.native-leaf').filter({hasText: /^At slack tide/}).first().boundingBox();
        assert.ok(control.y > toggle.y + toggle.height && control.y + control.height < notes.y);
        const field = page.getByRole('textbox').first();
        await field.fill('98 cm');
        const response = page.waitForResponse(r => moduleRequest.test(r.url()) && r.ok());
        await button('Retry').click();
        await response;
        await button('Retry').waitFor({state: 'detached'});
        assert.equal(await field.inputValue(), '98 cm');
        assert.equal(requests.length, 2);
    }));
