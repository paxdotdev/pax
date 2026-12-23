// Run against a local homepage with Playwright and Chrome. See the website README.
const {chromium} = require('playwright');
const {once} = require('node:events');

const videos = 'video[src*="assets/devices/"]';

async function align(page) {
    const {width, height} = await page.evaluate(() => ({width: innerWidth, height: innerHeight}));
    const mobile = width < 760;
    const title = page.locator('.native-leaf').filter({hasText: /^One codebase, many devices$/}).first();
    const paragraph = page.locator('.native-leaf').filter({
        hasText: mobile ? /^Pax compiles into machine code/ : /^Pax renders on the GPU/,
    }).first();
    // Center the gap between heading and body on phones, or the whole
    // copy column on desktop. Neither measurement tracks a moving device.
    await page.mouse.move(8, 30);
    for (let i = 0; i < 36; i++) {
        const box = await title.count() ? await title.boundingBox() : null;
        const body = await paragraph.count() ? await paragraph.boundingBox() : null;
        const step = height * 0.6;
        let delta = step;
        if (box?.width && body?.height) {
            delta = (box.y + body.y + (mobile ? box.height : body.height) - height) / 2;
        }
        if (Math.abs(delta) < 4) return title;
        const dy = Math.round(Math.max(-step, Math.min(step, delta)));
        // Small synthetic wheel deltas can be swallowed on touch layouts.
        if (mobile) await page.evaluate(dy => window.scrollBy(0, dy), dy);
        else await page.mouse.wheel(0, dy);
        await page.waitForTimeout(350);
    }
    throw new Error('Could not align the One codebase, many devices section');
}

async function waitForPlayback(page) {
    await page.waitForFunction(selector => {
        const players = [...document.querySelectorAll(selector)];
        const playing = players.filter(v => !v.paused);
        return playing.length === 1 && playing[0].readyState >= 2 && playing[0].autoplay
            && players.every(v => v.autoplay === !v.paused);
    }, videos);
}

async function sample(page, tiles) {
    return page.evaluate(async ({selector, tiles}) => {
        // A screen only exists during the front of its pass. Compare the same
        // player across callbacks so a mount/unmount never counts as motion
        // or subtracts a departed player's decoded frames from the total.
        let previous = new Map(), poses = 0, screenMs = 0, videoFrames = 0;
        function observe(dt) {
            const current = new Map();
            let tracked = false, moved = false;
            for (const video of document.querySelectorAll(selector)) {
                // Read inline transforms without forcing layout.
                const pose = video.parentElement.style.transform;
                const frames = video.getVideoPlaybackQuality().totalVideoFrames;
                const prior = previous.get(video);
                if (prior) {
                    tracked = true;
                    moved ||= prior.pose !== pose;
                    videoFrames += Math.max(0, frames - prior.frames);
                }
                current.set(video, {pose, frames});
            }
            if (tracked) screenMs += dt;
            if (moved) poses++;
            previous = current;
        }
        observe(0);
        const times = [];
        // Count the backing pixels sent for copying, including neighboring
        // cells that never intersect the stationary carousel.
        const submissions = new Map();
        function submitted(event) {
            const id = event.target.id;
            const host = event.target.dataset.hostSignature;
            const {width, height} = event.detail;
            const key = `${host}/${id}/${width}/${height}`;
            let tile = submissions.get(key);
            if (!tile) {
                tile = {host, id, width, height, draws: 0, clears: 0};
                submissions.set(key, tile);
            }
            if (event.paxTransparentClear) tile.clears++;
            else tile.draws++;
        }
        if (tiles) document.addEventListener('pax-tile-submission', submitted, true);
        let last = performance.now();
        const begin = last, from = scrollY;
        performance.mark('flight-start');
        try {
            while (last - begin < 1750) {
                await new Promise(requestAnimationFrame);
                const now = performance.now();
                observe(now - last);
                times.push(now - last);
                last = now;
            }
        } finally {
            if (tiles) document.removeEventListener('pax-tile-submission', submitted, true);
        }
        performance.mark('flight-end');
        if (scrollY !== from) {
            throw new Error('Device stage changed during a stationary sample');
        }
        times.sort((a, b) => a - b);
        const percentile = p => Number(times[Math.ceil(p * times.length) - 1].toFixed(1));
        const loading = document.querySelector('[data-pax-loading]')?.dataset.paxLoading;
        return {scrollY, loading, elapsedMs: Math.round(last - begin), screenMs: Math.round(screenMs),
            poses, videoFrames, callbacks: times.length,
            ...(tiles && {tileSubmissions: [...submissions.values()]}),
            p50Ms: percentile(0.5), p95Ms: percentile(0.95), over50Ms: times.filter(t => t > 50).length};
    }, {selector: videos, tiles});
}

async function profile() {
    const tiles = process.argv.includes('--tiles');
    const freeze = process.argv.includes('--freeze-video');
    const settled = process.argv.includes('--settled');
    const headed = process.argv.includes('--headed');
    const browser = await chromium.launch({
        channel: 'chrome', headless: !headed,
        args: headed ? ['--window-size=1800,1100'] : ['--use-angle=metal'],
    });
    try {
        const display = headed ? {viewport: null} : {viewport: {width: 1800, height: 1043}, deviceScaleFactor: 2};
        const page = await browser.newPage({...display, reducedMotion: 'no-preference'});
        const {viewport, deviceScaleFactor} = await page.evaluate(() => ({
            viewport: {width: innerWidth, height: innerHeight}, deviceScaleFactor: devicePixelRatio,
        }));
        await page.goto(new URL('/?pax_renderer=gpu', process.env.PAX_SITE_URL).href);
        await page.waitForFunction(() => document.querySelector('.pax-loading-overlay')?.hidden
            || document.querySelector('[data-pax-loading="active"]'), null, {timeout: 120000});
        await align(page);
        if (settled) {
            await page.waitForFunction(() => document.querySelector('[data-pax-loading="active"]'),
                null, {timeout: 180000});
            await align(page);
        }
        await waitForPlayback(page);
        // Pause future players too, including handoffs during tracing.
        if (freeze) await page.evaluate(selector => {
            document.addEventListener('play', ({target}) => {
                if (target.matches(selector)) target.pause();
            }, true);
            document.querySelectorAll(selector).forEach(v => v.pause());
        }, videos);
        await page.waitForTimeout(900);
        const session = await page.context().newCDPSession(page);
        const events = [];
        session.on('Tracing.dataCollected', ({value}) => {
            events.push(...value.filter(e => ['flight-start', 'flight-end', 'DrawFrame', 'DroppedFrame'].includes(e.name)));
        });
        await session.send('Tracing.start', {categories: 'blink.user_timing,disabled-by-default-devtools.timeline.frame'});
        const results = [];
        for (let i = 0; i < 4; ++i) results.push(await sample(page, tiles));
        const complete = once(session, 'Tracing.tracingComplete');
        await session.send('Tracing.end');
        await complete;
        const marks = events.filter(e => e.name.startsWith('flight-')).sort((a, b) => a.ts - b.ts);
        results.forEach((row, i) => {
            const [a, b] = marks.slice(2 * i, 2 * i + 2);
            const count = name => events.filter(e => e.pid === a.pid && e.ts >= a.ts && e.ts < b.ts && e.name === name).length;
            row.drawEvents = count('DrawFrame');
            row.dropEvents = count('DroppedFrame');
        });
        console.log(JSON.stringify({chrome: browser.version(), headed, viewport, deviceScaleFactor, freeze, settled, results}, null, 2));
    } finally {
        await browser.close();
    }
}

module.exports = {align, videos, waitForPlayback};
if (require.main === module) profile().catch(error => {
    console.error(error);
    process.exitCode = 1;
});
