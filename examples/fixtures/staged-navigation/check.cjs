const assert = require('node:assert/strict');
const {test} = require('node:test');
const {chromium} = require('playwright-core');

const actions = ['Edit contact', 'Edit delivery', 'Review order'];
const headings = ['Contact', 'Delivery', 'Review'];
const instructions = ['Check who will receive the order.', 'Check where the order will go.', 'Check the order before submitting.'];

async function readOrderTree(client) {
    const {nodes} = await client.send('Accessibility.getFullAXTree');
    const main = nodes.find(node => node.role?.value === 'main' && node.name?.value === 'Order');
    assert.ok(main, 'Order landmark is exposed');
    const byId = new Map(nodes.map(node => [node.nodeId, node]));
    const items = [];
    function visit(node) {
        const role = node.role?.value, name = node.name?.value;
        if (!node.ignored && (role === 'heading' || role === 'button' ||
            (role === 'StaticText' && instructions.includes(name)))) items.push([role, name]);
        for (const id of node.childIds ?? []) visit(byId.get(id));
    }
    visit(main);
    return items;
}

function expectedTree(sections) {
    return sections.flatMap(i => [['heading', headings[i]], ['StaticText', instructions[i]], ['button', actions[i]]]);
}

async function walk(page, key, destination) {
    const trace = [];
    for (let step = 0; step < 12; step++) {
        await page.keyboard.press(key);
        const active = await page.evaluate(() => {
            const element = document.activeElement;
            if (element.classList.contains('pax-mount')) return 'mount';
            return element.matches('button, a') ? element.textContent.trim() : element.tagName;
        });
        trace.push(active);
        if (active === destination) return trace;
    }
    assert.fail(`${key} never reached ${destination}: ${trace.join(' → ')}`);
}

for (const [mode, holdImage] of [['first_viewport', true], ['full_mount', true], ['full_mount', false]]) {
    test(`${mode}, delivery image ${holdImage ? 'held' : 'available'}`, async () => {
        const browser = await chromium.launch({channel: 'chrome', args: ['--enable-unsafe-webgpu']});
        let release;
        const gate = new Promise(resolve => { release = resolve; });
        try {
            const page = await browser.newPage({viewport: {width: 800, height: 700}});
            const client = await page.context().newCDPSession(page);
            const url = new URL('/navigation.html', process.env.PAX_FIXTURE_URL ?? 'http://127.0.0.1:49582');
            url.searchParams.set('exit', mode);
            url.searchParams.set('pax_renderer', 'gpu');
            const imageRequest = page.waitForRequest('**/assets/delivery.png');
            if (holdImage) {
                await page.route('**/assets/delivery.png', async route => {
                    await gate;
                    await route.continue();
                });
            }
            await page.goto(url.href, {waitUntil: 'domcontentloaded'});
            await imageRequest;
            const delivery = page.getByRole('button', {name: actions[1], exact: true});
            await page.getByRole('button', {name: actions[2], exact: true}).waitFor();
            await delivery.waitFor();
            const imageReady = () => page.waitForFunction(() =>
                document.querySelector('img[src$="delivery.png"]')?.naturalWidth > 0);
            if (!holdImage) await imageReady();
            const checkOrder = async () => {
                assert.deepEqual(await readOrderTree(client), expectedTree([0, 1, 2]));
                await page.locator('#before').focus();
                assert.deepEqual(await walk(page, 'Tab', 'After order'), ['mount', ...actions, 'After order']);
                assert.deepEqual(await walk(page, 'Shift+Tab', 'Before order'),
                    [...actions].reverse().concat('mount', 'Before order'));
            };
            // A ready control is accessible independently of an image in the same section.
            await checkOrder();
            if (holdImage) {
                assert.equal(await page.locator('img[src$="delivery.png"]').evaluate(img => img.naturalWidth), 0);
                await page.locator('#after').focus();
                assert.deepEqual(await walk(page, 'Shift+Tab', actions[2]), [actions[2]]);
                const focused = await page.getByRole('button', {name: actions[2]}).elementHandle();
                release();
                await imageReady();
                assert.ok(await focused.evaluate(el => el.isConnected && el === document.activeElement));
                assert.deepEqual(await walk(page, 'Shift+Tab', actions[1]), [actions[1]]);
                await checkOrder();
            }
        } finally {
            release();
            await browser.close();
        }
    });
}
