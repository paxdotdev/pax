// Run against a local homepage with Playwright and Chrome. See the website README.
const {chromium} = require('playwright');
const {once} = require('node:events');

const viewport = {width: 1800, height: 1043};
const deviceScaleFactor = 2;
const freeze = process.argv.includes('--freeze-video');
const settled = process.argv.includes('--settled');

async function align(page) {
    await page.mouse.move(8, viewport.height * 0.75);
    // Find the turn from a decoded sample. The height of the introduction
    // changes as fonts, the book and the previous sections finish layout.
    for (let i = 0; i < 36; i++) {
        const sample = await page.evaluate(() => {
            const v = document.querySelector('video[src$="/art.mp4"]');
            return v && {y: scrollY, t: v.currentTime, ready: v.readyState >= 2 && !v.seeking};
        });
        if (sample?.ready && sample.t > 0.05 && sample.t < 3.6) {
            return Math.round(sample.y - sample.t * 60 / 222 * viewport.height / 2);
        }
        await page.mouse.wheel(0, Math.round(viewport.height * (!sample ? 0.28 : sample.t >= 3.6 ? -0.15 : 0.14)));
        await page.waitForTimeout(650);
    }
    throw new Error('Could not locate the animated carousel');
}

async function sweep(page, start, reverse, freeze) {
    return page.evaluate(async ({start, reverse, freeze}) => {
        const selector = 'video[src*="assets/devices/"]';
        let seeks = 0;
        const onSeek = e => { if (e.target.matches(selector)) seeks++; };
        document.addEventListener('seeking', onSeek, true);
        if (freeze) {
            // A/B control for decoding cost. Leave all layers, masks, player
            // instances and Pax timeline updates intact in the test page.
            const {get} = Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, 'currentTime');
            Object.defineProperty(HTMLVideoElement.prototype, 'currentTime', {configurable: true, get, set() {}});
        }
        const times = [];
        let last = performance.now(), transform, poses = 0;
        const begin = last, from = scrollY;
        performance.mark('sweep-start');
        for (;;) {
            await new Promise(requestAnimationFrame);
            const now = performance.now();
            const position = document.querySelector(selector)?.parentElement.style.transform;
            if (position && position !== transform) {
                transform = position;
                poses++;
            }
            times.push(now - last);
            last = now;
            const t = Math.min(1, (now - begin) / 1750);
            const progress = (reverse ? 1 - t : t) * 1.12 - 0.06;
            scrollTo(0, start + Math.round(progress * innerHeight / 2));
            if (t === 1) break;
        }
        performance.mark('sweep-end');
        document.removeEventListener('seeking', onSeek, true);
        times.sort((a, b) => a - b);
        const percentile = p => Number(times[Math.ceil(p * times.length) - 1].toFixed(1));
        const loading = document.querySelector('[data-pax-loading]')?.dataset.paxLoading;
        return {direction: reverse ? 'up' : 'down', from, to: scrollY, loading, poses, seeks, callbacks: times.length,
            p50Ms: percentile(0.5), p95Ms: percentile(0.95), over50Ms: times.filter(t => t > 50).length};
    }, {start, reverse, freeze});
}

(async () => {
    const browser = await chromium.launch({channel: 'chrome', args: ['--use-angle=metal']});
    try {
        const page = await browser.newPage({viewport, deviceScaleFactor, reducedMotion: 'no-preference'});
        await page.goto(new URL('/?pax_renderer=gpu', process.env.PAX_SITE_URL).href);
        await page.waitForFunction(() => document.querySelector('.pax-loading-overlay')?.hidden
            || document.querySelector('[data-pax-loading="active"]'), null, {timeout: 120000});
        const start = await align(page);
        await page.evaluate(y => scrollTo(0, y), start - Math.round(viewport.height * 0.03));
        // The page accepts scrolling before the offscreen cards finish mounting.
        // Hold the same starting pose to measure the fully populated scene.
        if (settled) {
            await page.waitForFunction(() => document.querySelector('[data-pax-loading="active"]'),
                null, {timeout: 180000});
        }
        await page.waitForTimeout(900);
        const session = await page.context().newCDPSession(page);
        const events = [];
        session.on('Tracing.dataCollected', ({value}) => {
            events.push(...value.filter(e => ['sweep-start', 'sweep-end', 'DrawFrame', 'DroppedFrame'].includes(e.name)));
        });
        await session.send('Tracing.start', {categories: 'blink.user_timing,disabled-by-default-devtools.timeline.frame'});
        const results = [];
        for (const reverse of [false, true, false, true]) {
            results.push(await sweep(page, start, reverse, freeze));
            await page.waitForTimeout(620);
        }
        const complete = once(session, 'Tracing.tracingComplete');
        await session.send('Tracing.end');
        await complete;
        const marks = events.filter(e => e.name.startsWith('sweep-')).sort((a, b) => a.ts - b.ts);
        results.forEach((row, i) => {
            const [a, b] = marks.slice(2 * i, 2 * i + 2);
            const count = name => events.filter(e => e.pid === a.pid && e.ts >= a.ts && e.ts < b.ts && e.name === name).length;
            row.drawEvents = count('DrawFrame');
            row.dropEvents = count('DroppedFrame');
        });
        console.log(JSON.stringify({chrome: browser.version(), viewport, deviceScaleFactor, freeze, settled, results}, null, 2));
    } finally {
        await browser.close();
    }
})().catch(error => {
    console.error(error);
    process.exitCode = 1;
});
