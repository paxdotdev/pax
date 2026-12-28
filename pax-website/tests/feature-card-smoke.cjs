// Run against a release WebGPU homepage with PAX_SITE_URL and Playwright available.
const assert = require('node:assert/strict');
const {test} = require('node:test');
const {chromium} = require('playwright');

test('a partially mounted feature card owns its visible title and preserves scroll gestures', async () => {
    const browser = await chromium.launch({channel: 'chrome', args: ['--enable-gpu', '--enable-unsafe-webgpu']});
    try {
        const page = await browser.newPage({viewport: {width: 1440, height: 840}, hasTouch: true});
        await page.addInitScript(() => {
            window.cardNavigations = [];
            window.open = (url, target) => { window.cardNavigations.push([url, target]); return null; };
        });
        await page.goto(process.env.PAX_SITE_URL);
        await page.waitForFunction(() => window.chassis && (document.querySelector('.pax-loading-overlay')?.hidden
            || document.querySelector('#mount > .pax-mount[data-pax-loading=active]')));
        await page.evaluate(() => {
            function watch() {
                const title = [...document.querySelectorAll('[data-pax-rendered-content-signature]')].find(el => {
                    const r = el.getBoundingClientRect();
                    if (el.textContent.trim() !== 'Perspective and animatable cameras'
                        || r.x < 0 || r.x >= innerWidth || r.y <= 0 || r.y + r.height >= innerHeight
                        || !r.width || !r.height) return false;
                    // A deferred card can have bounds while its native controls
                    // are still staged. Stop scrolling before it passes the viewport.
                    window.cardInView = true;
                    return !el.closest('[inert]') && el.checkVisibility({checkOpacity: true, checkVisibilityCSS: true});
                });
                if (!title) return requestAnimationFrame(watch);
                // Keep later attachments from repairing a missing activation route.
                chassis.service_background_mounts = () => true;
                const deferred = chassis.deferred_mount_counts?.()[1] ?? 0;
                if (deferred) {
                    const tick = chassis.tick.bind(chassis);
                    chassis.tick = () => tick(0);
                }
                const id = Number(title.closest('[pax_id]').getAttribute('pax_id'));
                const route = id => {
                    const types = [];
                    for (let node = chassis.inspect_node(id); node; node = chassis.inspect_node(node.template_parent)) {
                        const type = node.node_type?.split('::').pop();
                        if (type) types.push(type);
                        if (type === 'FeatureCard' || node.template_parent == null) break;
                    }
                    return types;
                };
                const r = title.getBoundingClientRect();
                const x = r.x + r.width / 2, y = r.y + r.height / 2;
                const hit = chassis.admission_display_hit(x, y)[0];
                const {registered = 0, selected = 0, discarded = 0} = chassis.live_mount_counts() ?? {};
                window.cardTitle = title;
                window.cardProbe = {pending: registered - selected - discarded + deferred,
                    title: route(id), hit: hit == null ? [] : route(hit)};
            }
            requestAnimationFrame(watch);
        });
        await page.mouse.move(38, 275);
        for (let step = 0; step < 50 && !await page.evaluate(() => !!window.cardInView); step++) {
            await page.mouse.wheel(0, 100);
            await page.waitForTimeout(45);
        }
        await page.waitForFunction(() => window.cardProbe);
        const {title, hit, pending} = await page.evaluate(() => window.cardProbe);
        assert.ok(pending > 0, 'admission should still have work when the title appears');
        assert.equal(title.filter(type => type === 'Link').length, 1, 'title must bubble to exactly one Link');
        assert.equal(hit[0], 'Text', 'native text should receive the hit at its own position');
        assert.equal(hit.filter(type => type === 'Link').length, 1, 'displayed hit must reach one Link');
        const {x, y} = await page.evaluate(() => {
            const r = window.cardTitle.getBoundingClientRect();
            return {x: r.x + r.width / 2, y: r.y + r.height / 2};
        });
        await page.mouse.click(x, y);
        const destination = ['https://docs.pax.dev/2d-and-3d.html#controlling-the-root-camera', '_blank'];
        const expected = [destination];
        await page.waitForFunction(() => window.cardNavigations.length);
        assert.deepEqual(await page.evaluate(() => window.cardNavigations), expected);

        await page.touchscreen.tap(x, y);
        await page.waitForFunction(() => window.cardNavigations.length >= 2);
        expected.push(destination);
        assert.deepEqual(await page.evaluate(() => window.cardNavigations), expected);

        await page.evaluate(() => {
            window.cardRail = window.cardTitle.closest('.scroller-container');
            window.cardScrollX = window.cardRail.scrollLeft;
        });
        const cdp = await page.context().newCDPSession(page);
        await cdp.send('Input.dispatchTouchEvent', {type: 'touchStart', touchPoints: [{x, y}]});
        for (let dx = 15; dx <= 90; dx += 15) {
            await cdp.send('Input.dispatchTouchEvent', {type: 'touchMove', touchPoints: [{x: x + dx, y}]});
            await page.waitForTimeout(20);
        }
        await cdp.send('Input.dispatchTouchEvent', {type: 'touchEnd', touchPoints: []});
        await page.waitForFunction(() => window.cardRail.scrollLeft < window.cardScrollX - 25, null, {timeout: 2000});
        assert.deepEqual(await page.evaluate(() => window.cardNavigations), expected, 'a drag must not navigate');
    } finally {
        await browser.close();
    }
});
