// Run against the managed preview. A programmatic scroll alone cannot check
// whether the browser actually targets the controls on the fixed stage.
const assert = require('node:assert/strict');
const {launch} = require('./capture.cjs');

// Match the scene lengths and scrub distance in playback.rs.
const pixelsPerFrame = 5;
const tablet = 270;
const specimen = 265;
const survey = 740;

async function checkScreens(page) {
    for (const frame of [0, 122, 32, 221]) {
        await page.evaluate(y => scrollTo(0, y), (210 + 420 + frame) * pixelsPerFrame);
        await page.waitForFunction(f => {
            const clips = [...document.querySelectorAll('video')];
            return clips.length === 4 && clips.every(v => v.readyState >= 2 &&
                v.paused && v.muted && v.playsInline && !v.controls && !v.seeking &&
                Math.abs(v.currentTime - f / 60) < 0.001);
        }, frame);
    }
    assert.deepEqual(await page.locator('video').evaluateAll(clips =>
        clips.map(v => v.src.split('/').pop()).sort()),
        ['art.mp4', 'calculator.mp4', 'redo.mp4', 'scope.mp4']);
    await page.evaluate(y => scrollTo(0, y), (210 + 420 + tablet) * pixelsPerFrame);
    await page.waitForFunction(() => !document.querySelector('video'));
}

async function checkPhone(browser, address) {
    const page = await browser.newPage({
        viewport: {width: 390, height: 844}, isMobile: true, hasTouch: true,
    });
    const url = new URL(address);
    url.search = '?play=scroll&scene=book&frame=368';
    await page.goto(url.href, {waitUntil: 'domcontentloaded'});
    await page.waitForFunction(y => window.paxApp && scrollY === y, (210 + 368) * pixelsPerFrame);
    await page.getByRole('button', {name: 'Sideways'}).tap();
    await page.getByRole('button', {name: 'Upright'}).waitFor();
    await page.setViewportSize({width: 844, height: 390});
    await page.waitForFunction(() => document.querySelector('.pax-mount')?.dataset.viewportHeight === '390');
    assert.equal(await page.evaluate(() => scrollY), (210 + 368) * pixelsPerFrame);
    await page.setViewportSize({width: 390, height: 844});
    await page.getByRole('button', {name: 'Upright'}).tap();
    await checkScreens(page);
    // Hit the Pax Link with an actual touch. The native label lets input through.
    await page.route('https://pax.dev/', route => route.fulfill({contentType: 'text/html', body: 'Home'}));
    const home = await page.getByText('Explore Pax ↗', {exact: true}).boundingBox();
    await page.touchscreen.tap(home.x + home.width / 2, home.y + home.height / 2);
    await page.waitForURL('https://pax.dev/');
    await page.context().close();
}

async function check(browser, address) {
    const page = await browser.newPage({viewport: {width: 1440, height: 860}});
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    const url = new URL(address);
    url.search = `?play=scroll&scene=devices&frame=${tablet}`;
    await page.goto(url.href, {waitUntil: 'domcontentloaded'});
    await page.waitForFunction(() => window.paxApp);

    // Wheel through the middle of Paxflix, above its nested native lists.
    await page.getByText('One codebase.', {exact: true}).waitFor();
    await page.waitForFunction(y => scrollY === y, (210 + 420 + tablet) * pixelsPerFrame);
    await checkScreens(page);
    await page.mouse.move(720, 430);
    await page.mouse.wheel(0, (480 - tablet + specimen) * pixelsPerFrame);
    const word = page.getByText('text', {exact: true}).first();
    await word.hover();
    const sample = await word.boundingBox();
    const line = sample.y + sample.height / 2;
    await page.mouse.move(sample.x + 5, line);
    await page.mouse.down();
    await page.mouse.move(sample.x + sample.width - 5, line, {steps: 12});
    await page.mouse.up();
    assert.equal(await page.evaluate(() => getSelection().toString()), 'text');

    // Reach the survey by wheeling over the selection, then over the field.
    await page.mouse.wheel(0, (survey - specimen) * pixelsPerFrame);
    const field = page.getByRole('textbox').first();
    await field.click();
    await page.keyboard.type('abc');
    assert.match(await field.inputValue(), /abc/);
    const position = await page.evaluate(() => scrollY + 130);
    await page.mouse.wheel(0, 130);
    await page.waitForFunction(y => scrollY === y, position);

    await page.setViewportSize({width: 1440, height: 690});
    await page.waitForFunction(() => document.querySelector('.pax-mount')?.dataset.viewportHeight === '690');
    assert.equal(await page.evaluate(() => scrollY), position);
    await page.evaluate(() => scrollTo(0, document.documentElement.scrollHeight));
    await page.getByText('Visit pax', {exact: true}).waitFor();
    await page.getByText('This video is a recording of a Pax app: pax.dev/apps/rust', {exact: true}).waitFor();

    // The shelf sits farther back than the moving spine. They project to
    // one row only if the fixed stage still uses the root camera.
    await page.evaluate(y => scrollTo(0, y), 210 * pixelsPerFrame);
    const [left, book, right] = await Promise.all(['XI', 'XII', 'XIII'].map(async numeral => {
        const label = page.getByText(numeral, {exact: true});
        await label.waitFor();
        return label.boundingBox();
    }));
    for (const neighbor of [left, right]) {
        assert.ok(Math.abs(book.y - neighbor.y) < 1, 'Volume XII should sit on the same shelf');
        assert.ok(Math.abs(book.height - neighbor.height) < 1, 'Volume XII should match the other spines');
    }
    await page.evaluate(() => scrollTo(0, 0));
    await page.getByText('Scroll to explore ↓', {exact: true}).waitFor();
    assert.deepEqual(errors, []);
    await page.context().close();
}

async function main() {
    const browser = await launch();
    try {
        await check(browser, process.argv[2]);
        await checkPhone(browser, process.argv[2]);
        console.log('Desktop and phone checks passed, including reverse video seeks, orientation and homepage navigation.');
    } finally {
        await browser.close();
    }
}

main().catch(error => { console.error(error); process.exitCode = 1; });
