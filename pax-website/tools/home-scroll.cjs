// node tools/home-scroll.cjs URL NEW_OUTPUT_DIR [milliseconds | --smooth-steps=N] [--return] [--capture] [--trace]
const fs = require('node:fs');
const path = require('node:path');
const homeScroll = require('./home-scroll.js');

function scrollOptions(args) {
    const mode = args.filter(arg => !['--return', '--capture', '--trace'].includes(arg));
    const options = {reverse: args.includes('--return'), trace: args.includes('--trace')};
    if (!mode.length) return options;
    const smooth = /^--smooth-steps=([1-7])$/.exec(mode[0]);
    const duration = Number(mode[0]);
    if (mode.length !== 1 || (!smooth && (!Number.isFinite(duration) || duration <= 0))) {
        throw Error('Choose a positive duration in milliseconds or --smooth-steps=N with N from 1 to 7');
    }
    if (smooth) options.smoothSteps = Number(smooth[1]);
    else options.duration = duration;
    return options;
}

function referenceCandidates(samples) {
    // Keep the centerline probe's one-pixel tolerance for reference seeks.
    // Fractional edges at the page end still count in the area report.
    const size = s => Math.max(0, ...s.gaps.map(([a, b]) => b - a));
    return samples.filter(s => s.gaps.length || s.missingFraction * s.height > 1)
        .sort((a, b) => size(b) - size(a) || b.missingFraction - a.missingFraction);
}

async function run([url, dir, ...args]) {
    if (!url || !dir) throw Error('Expected a website URL and a new output directory');
    const options = scrollOptions(args);
    const {chromium, devices} = require('playwright');
    fs.mkdirSync(dir);
    const browser = await chromium.launch({channel: 'chrome', headless: true});
    try {
        const page = await browser.newPage({...devices['iPhone 13'], viewport: {width: 440, height: 796},
            deviceScaleFactor: 3, colorScheme: 'dark'});
        const errors = [];
        page.on('pageerror', e => errors.push(e.message));
        const {trace} = options;
        const target = new URL(url);
        if (trace) target.searchParams.set('pax_surface_trace', '1');
        await page.goto(target.href, {waitUntil: 'commit'});
        await page.waitForFunction(() => (document.querySelector('.pax-loading-overlay')?.hidden ||
            document.querySelector('[data-pax-loading="active"]')) &&
            document.querySelector('[data-role="scroller-canvas-host"] > canvas[data-pax-displayed-tile]'));
        if (trace) await page.addStyleTag({content: '[data-pax-surface-inspector] {display: none !important}'});
        const frames = [];
        const client = await page.context().newCDPSession(page);
        if (args.includes('--capture')) {
            client.on('Page.screencastFrame', ({sessionId, metadata, data}) => {
                client.send('Page.screencastFrameAck', {sessionId}).catch(() => {});
                frames.push({timestamp: metadata.timestamp * 1000, y: metadata.scrollOffsetY, data});
            });
            await client.send('Page.startScreencast', {format: 'jpeg', quality: 85, maxWidth: 440, maxHeight: 796});
        }
        const result = await page.evaluate(homeScroll, options);
        if (args.includes('--capture')) await client.send('Page.stopScreencast');
        if (trace) {
            fs.writeFileSync(path.join(dir, 'trace.json'), JSON.stringify(result.trace));
            delete result.trace;
        }
        result.errors = errors;
        result.frames = frames.map(({timestamp, y, data}, i) => {
            const file = 'frame-' + String(i).padStart(4, '0') + '.jpg';
            fs.writeFileSync(path.join(dir, file), Buffer.from(data, 'base64'));
            return {ms: timestamp - result.startTime, y, file};
        });
        const save = () => fs.writeFileSync(path.join(dir, 'report.json'), JSON.stringify(result, null, 2));
        save();
        console.log({mode: result.mode, smoothSteps: result.smoothSteps, complete: result.complete,
            sparse: result.sparse, summary: result.summary,
            captures: frames.length, traceComplete: result.traceComplete, errors});
        // Seek only after the cold pass. Pair by the compositor's own scroll
        // offset, never by assuming a captured image for every callback.
        const seen = [];
        for (const sample of referenceCandidates(result.samples)) {
            const frame = result.frames.filter(f => Math.abs(f.ms - sample.sampledMs) < 80 && Math.abs(f.y - sample.y) < 2)
                .sort((a, b) => Math.abs(a.ms - sample.sampledMs) - Math.abs(b.ms - sample.sampledMs))[0];
            const nearby = seen.filter(s => s.phase === sample.phase);
            if (!frame || frame.reference || nearby.length >= 2 ||
                nearby.some(s => Math.abs(frame.y - s.y) < 200)) continue;
            seen.push(sample);
            frame.sampleMs = sample.ms;
            frame.sampledMs = sample.sampledMs;
            frame.phase = sample.phase;
            await page.evaluate(y => scrollTo(0, y), frame.y);
            await page.waitForTimeout(900);
            frame.referenceY = await page.evaluate(() => scrollY);
            if (Math.abs(frame.referenceY - frame.y) < 2) {
                frame.reference = 'settled-' + frame.file;
                await page.screenshot({path: path.join(dir, frame.reference), scale: 'css'});
            }
        }
        save();
        if (!result.complete || result.sparse || result.traceComplete === false || errors.length) process.exitCode = 1;
    } finally {
        await browser.close();
    }
}

module.exports = {scrollOptions, referenceCandidates};
if (require.main === module) run(process.argv.slice(2)).catch(e => { console.error(e); process.exitCode = 1; });
