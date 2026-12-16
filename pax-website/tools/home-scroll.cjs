// node tools/home-scroll.cjs URL NEW_OUTPUT_DIR [milliseconds] [--return] [--capture]
const fs = require('node:fs');
const path = require('node:path');
const {chromium, devices} = require('playwright');
const homeScroll = require('./home-scroll.js');

async function run([url, dir, ...args]) {
    const duration = Number(args.find(s => !s.startsWith('--')) ?? 1200);
    if (!url || !dir) throw Error('Expected a website URL and a new output directory');
    fs.mkdirSync(dir);
    const browser = await chromium.launch({channel: 'chrome', headless: true});
    try {
        const page = await browser.newPage({...devices['iPhone 13'], viewport: {width: 440, height: 796},
            deviceScaleFactor: 3, colorScheme: 'dark'});
        const errors = [];
        page.on('pageerror', e => errors.push(e.message));
        await page.goto(url, {waitUntil: 'commit'});
        await page.waitForFunction(() => (document.querySelector('.pax-loading-overlay')?.hidden ||
            document.querySelector('[data-pax-loading="active"]')) &&
            document.querySelector('[data-role="scroller-canvas-host"] > canvas[data-pax-displayed-tile]'));
        const frames = [];
        const client = await page.context().newCDPSession(page);
        if (args.includes('--capture')) {
            client.on('Page.screencastFrame', ({sessionId, metadata, data}) => {
                client.send('Page.screencastFrameAck', {sessionId}).catch(() => {});
                frames.push({timestamp: metadata.timestamp * 1000, y: metadata.scrollOffsetY, data});
            });
            await client.send('Page.startScreencast', {format: 'jpeg', quality: 85, maxWidth: 440, maxHeight: 796});
        }
        const result = await page.evaluate(homeScroll, {duration, reverse: args.includes('--return')});
        if (args.includes('--capture')) await client.send('Page.stopScreencast');
        result.errors = errors;
        result.frames = frames.map(({timestamp, y, data}, i) => {
            const file = 'frame-' + String(i).padStart(4, '0') + '.jpg';
            fs.writeFileSync(path.join(dir, file), Buffer.from(data, 'base64'));
            return {ms: timestamp - result.startTime, y, file};
        });
        const save = () => fs.writeFileSync(path.join(dir, 'report.json'), JSON.stringify(result, null, 2));
        save();
        console.log({complete: result.complete, sparse: result.sparse, summary: result.summary,
            captures: frames.length, errors});
        // Seek only after the cold pass. Pair by the compositor's own scroll
        // offset, never by assuming a captured image for every callback.
        const seen = [];
        const size = s => Math.max(0, ...s.gaps.map(([a, b]) => b - a));
        const candidates = result.samples.filter(s => s.gaps.length).sort((a, b) => size(b) - size(a));
        for (const sample of candidates) {
            const frame = result.frames.filter(f => Math.abs(f.ms - sample.ms) < 80 && Math.abs(f.y - sample.y) < 2)
                .sort((a, b) => Math.abs(a.ms - sample.ms) - Math.abs(b.ms - sample.ms))[0];
            const nearby = seen.filter(s => s.phase === sample.phase);
            if (!frame || frame.reference || nearby.length >= 2 ||
                nearby.some(s => Math.abs(frame.y - s.y) < 200)) continue;
            seen.push(sample);
            frame.sampleMs = sample.ms;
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
        if (!result.complete || errors.length) process.exitCode = 1;
    } finally {
        await browser.close();
    }
}

run(process.argv.slice(2)).catch(e => { console.error(e); process.exitCode = 1; });
