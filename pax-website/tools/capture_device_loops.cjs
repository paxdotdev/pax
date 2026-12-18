// Capture actual browser pixels from local Web previews, not the surrounding devices.
// Run from the repository root. See README.md#paxflix-showcase.
const {chromium} = require('playwright');
const {spawn} = require('node:child_process');
const {once} = require('node:events');
const {join} = require('node:path');
const {mkdirSync} = require('node:fs');
const fps = 30;
const [target, url, out] = process.argv.slice(2);

async function encode(name, frames, width) {
    const encoder = spawn('ffmpeg', ['-v', 'error', '-n', '-f', 'image2pipe', '-framerate', String(fps),
        '-i', 'pipe:0', '-an', '-vf', 'scale=' + width + ':-2:flags=lanczos', '-c:v', 'libx264',
        '-threads', '4', '-preset', 'slow', '-crf', '23', '-pix_fmt', 'yuv420p', '-movflags', '+faststart',
        join(out, name + '.mp4')], {stdio: ['pipe', 'inherit', 'inherit']});
    const done = once(encoder, 'close');
    for (const frame of frames) {
        if (!encoder.stdin.write(frame)) await once(encoder.stdin, 'drain');
    }
    encoder.stdin.end();
    if ((await done)[0] !== 0) throw new Error('Failed to encode ' + name);
}

// As in the film capture, hold the requested pose until two paints agree.
// Encoder or GPU latency must not advance the animation.
async function settledFrame(page, clip) {
    let previous;
    const deadline = performance.now() + 15000;
    do {
        const frame = await page.screenshot({clip, type: 'png'});
        if (previous?.equals(frame)) return frame;
        previous = frame;
    } while (performance.now() < deadline);
    throw new Error('Composite did not settle');
}

async function tablet(browser, theme) {
    const name = theme === 'dark' ? 'catalog' : 'catalog-light';
    // Exclude the standalone host toolbar, including the View Source tab.
    const clip = {x: 0, y: 76, width: 1024, height: 768};
    const page = await browser.newPage({viewport: {width: clip.width, height: clip.y + clip.height}});
    await page.addInitScript(mode => localStorage.setItem('pax-site-theme', mode), theme);
    await page.goto(new URL('/paxflix/?pax_renderer=gpu', url).href);
    await page.waitForSelector('[data-pax-loading="active"]', {timeout: 180000});
    await page.waitForFunction(mode => document.documentElement.dataset.paxTheme === mode, theme);
    await page.evaluate(() => document.fonts.ready);
    const catalog = await page.waitForFunction(() => [...document.querySelectorAll('.scroller-container')]
        .find(el => el.scrollHeight - el.clientHeight > 4310));
    const move = y => catalog.evaluate(async (el, y) => {
        el.scrollTop = y;
        await new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)));
    }, y);
    // Warm the visible artwork before stepping the actual native catalog.
    const travel = 1520;
    for (const y of [0, travel / 2, travel, 0]) {
        await move(y);
        await page.waitForTimeout(1200);
    }
    await page.screenshot({clip, path: join(out, name + '.jpg'), quality: 84});
    const frames = [];
    // Reuse the scroll frames in reverse, but capture both modal transitions live.
    const sweep = 2.5 * fps;
    for (let i = 0; i <= sweep; ++i) {
        await move(Math.round(travel * (1 - Math.cos(Math.PI * i / sweep)) / 2));
        frames.push(await settledFrame(page, clip));
    }
    const returning = frames.slice(1, -1).reverse();
    // WebAssembly retains the Performance object it got at startup. Step that
    // clock only after mounting, leaving browser paints and asset loads running.
    const step = await page.evaluateHandle(() => {
        const origin = performance.now();
        let elapsed = 0;
        performance.now = () => origin + elapsed;
        return ms => { elapsed = ms; };
    });
    // Paper Moons, center card in "A different point of view".
    await page.mouse.click(480, clip.y + 458);
    await page.mouse.move(0, 0);
    const detail = page.getByText('Paxflix | FEATURE', {exact: true});
    await detail.waitFor({state: 'attached'});
    await settledFrame(page, clip);
    for (let i = 1; i <= 3 * fps; i++) {
        if (i === 75) await page.keyboard.press('Escape');
        await step.evaluate((advance, ms) => advance(ms), Math.round(i * 1000 / fps));
        frames.push(await settledFrame(page, clip));
    }
    await detail.waitFor({state: 'detached'});
    await page.close();
    await encode(name, [...frames, ...returning], 896);
}

async function circuit(browser, name) {
    const page = await browser.newPage({viewport: {width: 800, height: 672}});
    await page.clock.install();
    await page.goto(new URL('/?pax_renderer=gpu', url).href);
    await page.getByText('CircuitBoard', {exact: true}).first().waitFor({timeout: 30000});
    await page.evaluate(() => document.fonts.ready);
    await page.waitForTimeout(1200);
    // Advance the Web runtime's elapsed clock through one ten-second rock.
    // Round absolute timestamps so 33/34 ms steps don't accumulate drift.
    await page.clock.pauseAt(new Date(await page.evaluate(() => Date.now()) + 500));
    const at = i => Math.round(i * 1000 / fps);
    // Retire the real-time pose and the jump to the paused clock before frame zero.
    for (let i = 0; i < 3; i++) {
        await page.clock.fastForward(at(i + 1) - at(i));
        await settledFrame(page);
    }
    const frames = [];
    for (let i = 0; i < fps * 10; i++) {
        if (i) await page.clock.fastForward(at(i) - at(i - 1));
        const frame = await settledFrame(page);
        if (frames.at(-1)?.equals(frame)) throw new Error('Repeated board pose at frame ' + i);
        frames.push(frame);
        if (i === 0) await page.screenshot({path: join(out, name + '.jpg'), quality: 86});
    }
    await page.close();
    await encode(name, frames, 720);
}

(async () => {
    if (!url || !out || !['tablet', 'circuit', 'circuit-light'].includes(target)) {
        throw new Error('Expected tablet|circuit|circuit-light, local preview URL, and a fresh output directory');
    }
    mkdirSync(out);
    const browser = await chromium.launch({channel: 'chrome', args: ['--use-angle=metal']});
    try {
        if (target === 'tablet') {
            for (const theme of ['dark', 'light']) await tablet(browser, theme);
        } else {
            await circuit(browser, target === 'circuit-light' ? 'board-light' : 'board');
        }
    } finally {await browser.close();}
})().catch(error => {console.error(error); process.exitCode = 1;});
