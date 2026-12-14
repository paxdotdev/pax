// Pax owns all drawing and time. Chrome flattens native elements with WebGPU,
// and FFmpeg receives one lossless frame at a time, with backpressure.
const { chromium } = require('playwright');
const { createHash } = require('node:crypto');
const { spawn, spawnSync } = require('node:child_process');
const { once } = require('node:events');
const { pipeline } = require('node:stream/promises');
const { writeFile } = require('node:fs/promises');
const assert = require('node:assert/strict');

// document.fonts.ready also resolves when a system font is missing. Check what
// Chrome actually drew while the full opening title is on screen.
async function verifyOpeningFont(cdp) {
    await cdp.send('DOM.enable');
    await cdp.send('CSS.enable');
    const {root} = await cdp.send('DOM.getDocument');
    const {nodeIds} = await cdp.send('DOM.querySelectorAll', {
        nodeId: root.nodeId, selector: '[style*="Real Head Pro"]',
    });
    assert(nodeIds.length, 'Expected the opening title in Real Head Pro');
    for (const nodeId of nodeIds) {
        const {fonts} = await cdp.send('CSS.getPlatformFontsForNode', {nodeId});
        assert.deepEqual(fonts.map(f => f.postScriptName), ['RealHeadPro-Regular'],
            'Activate FF Real Head Pro Regular on this machine before capturing');
    }
}

async function openStage(browser, address, height) {
    const url = new URL(address);
    url.searchParams.set('capture', '1');
    url.searchParams.set('pax_renderer', 'gpu');
    const page = await browser.newPage({
        viewport: { width: height * 16 / 9, height },
        deviceScaleFactor: 1,
    });
    const errors = [];
    page.on('pageerror', e => errors.push(e.message));
    page.on('response', response => {
        if (response.status() >= 400 && new URL(response.url()).pathname !== '/favicon.ico') {
            errors.push(response.status() + ' ' + response.url());
        }
    });
    page.on('console', msg => {
        if (msg.type() === 'error') console.error(msg.text().slice(0, 512));
    });
    await page.goto(url.href, {waitUntil: 'domcontentloaded'});
    await page.waitForFunction(() => !!window.paxApp, null, {timeout: 90000});
    const {fps, count, scene} = await page.evaluate(async () => {
        await document.fonts.ready;
        await Promise.all([...document.images].map(img => img.decode()));
        const data = document.documentElement.dataset;
        return {fps: Number(data.filmFps), count: Number(data.filmFrames), scene: data.filmScene};
    });
    assert.equal(scene, url.searchParams.get('scene') ?? 'opening', 'Unknown or stale scene');
    const cdp = await page.context().newCDPSession(page);
    async function sample(frame) {
        assert(Number.isInteger(frame) && frame >= 0 && frame < count, 'Invalid frame ' + frame);
        await page.evaluate(f => { document.documentElement.dataset.filmRequest = String(f); }, frame);
        // The native label changes when Pax publishes the whole frame. Its opacity
        // is zero, so wait for attachment to the DOM, not visual detectability.
        const receipt = new RegExp('^PAX-FRAME-' + frame + '(?:\\.0+)?$');
        await page.getByText(receipt).waitFor({state: 'attached', timeout: 15000});
        await page.evaluate(async () => {
            await document.fonts.ready;
            await Promise.all([...document.images].filter(i => i.src && !i.complete).map(i => i.decode()));
        });
        // A Pax receipt marks the requested seek. The browser still needs to
        // decode it, especially after a reverse jump between keyframes.
        if (scene === 'devices' && !url.searchParams.has('screens') && frame < 222) {
            await page.waitForFunction(f => {
                const videos = [...document.querySelectorAll('video')];
                return videos.length === 4 && videos.every(video => !video.seeking &&
                    video.readyState >= 2 && Math.abs(video.currentTime - f / 60) < 0.001);
            }, frame, {timeout: 15000});
        }
        await page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
        const {data} = await cdp.send('Page.captureScreenshot', {format: 'png', optimizeForSpeed: true});
        const bytes = Buffer.from(data, 'base64');
        if (errors.length) throw new Error(errors.join('\n'));
        assert.equal(bytes.readUInt32BE(16), height * 16 / 9);
        assert.equal(bytes.readUInt32BE(20), height);
        return bytes;
    }
    // Exercise the unfurl and the settled title before taking references. At UHD
    // the first drawing of the moving banner changes the left tile's edge coverage.
    await sample(Math.min(Math.floor(fps / 2), count - 1));
    await sample(count - 1);
    if (scene === 'opening') await verifyOpeningFont(cdp);
    return {sample, fps, count, scene};
}

function hash(bytes) {
    return createHash('sha256').update(bytes).digest('hex');
}

// Report the pixel difference for manual review when a seek fails exact
// verification. Compare the original RGB samples before video compression.
function reportDifference(frame, before, after) {
    const pixels = before.readUInt32BE(16) * before.readUInt32BE(20);
    const {status, stdout, stderr, error} = spawnSync('ffmpeg', [
        '-v', 'error', '-f', 'image2pipe', '-vcodec', 'png', '-i', 'pipe:0',
        '-f', 'rawvideo', '-pix_fmt', 'rgb24', 'pipe:1',
    ], {input: Buffer.concat([before, after]), maxBuffer: 6 * pixels + 65536});
    if (error) throw error;
    assert.equal(status, 0, stderr.toString());
    assert.equal(stdout.length, pixels * 6);
    let changed = 0, peak = 0;
    for (let i = 0, j = pixels * 3; i < pixels * 3; i += 3, j += 3) {
        const delta = Math.max(Math.abs(stdout[i] - stdout[j]),
            Math.abs(stdout[i+1] - stdout[j+1]), Math.abs(stdout[i+2] - stdout[j+2]));
        if (delta) changed++;
        peak = Math.max(peak, delta);
    }
    console.warn('Review frame ' + frame + ' differs at ' + changed + ' pixels, peak ' + peak + '/255');
}

async function encode(stage, path, start, end) {
    const {fps, sample} = stage;
    const checkpoints = process.env.PAX_VERIFY_ALL === '1'
        ? Array.from({length: end - start}, (_, i) => start + i)
        : [...new Set([start, Math.floor((start + end - 1) / 2), end - 1])];
    const review = process.env.PAX_REVIEW === '1';
    assert(!review || process.env.PAX_VERIFY_ALL !== '1', 'Full verification always requires identical frames');
    const references = new Map();
    const mismatches = [];
    // Full verification retains only hashes. Review holds at most three PNGs.
    for (const f of [...checkpoints].reverse()) {
        const bytes = await sample(f);
        references.set(f, {signature: hash(bytes), bytes: review ? bytes : null});
        if (references.size % 30 === 0) console.log('Sampled ' + references.size + ' reverse frames');
    }
    const encoder = spawn('ffmpeg', [
        '-hide_banner', '-loglevel', 'error', '-n',
        '-framerate', String(fps), '-f', 'image2pipe', '-vcodec', 'png', '-i', 'pipe:0',
        '-an', '-vf', 'scale=out_color_matrix=bt709:out_range=tv,format=yuv420p,' +
            'setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709',
        '-c:v', 'libx264', '-preset', 'fast', '-crf', '14', '-movflags', '+faststart',
        ...(stage.scene === 'opening' ? ['-metadata', 'comment=Rust logo by the Rust Project, monochrome, CC BY 4.0 https://creativecommons.org/licenses/by/4.0/ https://github.com/rust-lang/rust-artwork'] : []),
        path,
    ], {stdio: ['pipe', 'ignore', 'inherit']});
    const startTime = performance.now();
    async function* frames() {
        let previous, holdStart;
        for (let f = start; f < end; f++) {
            const bytes = await sample(f);
            const signature = hash(bytes);
            const ref = references.get(f);
            if (ref && signature !== ref.signature) {
                if (!review) assert.fail('Seek mismatch at ' + f);
                reportDifference(f, ref.bytes, bytes);
                mismatches.push(f);
            }
            if (signature === previous) {
                holdStart ??= f - 1;
            } else if (holdStart !== undefined) {
                console.log('Static frames ' + holdStart + '–' + (f - 1));
                holdStart = undefined;
            }
            previous = signature;
            yield bytes;
            if ((f - start + 1) % 30 === 0) console.log('Captured ' + (f - start + 1) + ' / ' + (end - start));
        }
        if (holdStart !== undefined) console.log('Static frames ' + holdStart + '–' + (end - 1));
    }
    const [[code]] = await Promise.all([once(encoder, 'close'), pipeline(frames(), encoder.stdin)]);
    if (code !== 0) throw new Error('FFmpeg failed with exit ' + code);
    assert(!mismatches.length, 'Review encoded with seek mismatches at ' + mismatches.join(', '));
    console.log('Verified ' + checkpoints.length + ' reverse seeks · ' +
        ((performance.now() - startTime) / 1000).toFixed(1) + ' s to encode ' + (end - start) + ' frames');
}

async function main() {
    const [url, path, height = '2160', start = '0', end] = process.argv.slice(2);
    if (!url || !path || !['1080', '2160'].includes(height) || !/\.(png|mp4)$/.test(path)) {
        throw new Error('Usage: node capture.cjs URL OUTPUT.{mp4,png} [2160|1080] [first] [end-exclusive]');
    }
    // Keep the Pax scene on WebGPU. Rasterize Chrome's native layers on the CPU
    // so glyph edge coverage stays identical when seeking across a fade.
    const browser = await launch();
    try {
        const stage = await openStage(browser, url, Number(height));
        if (path.endsWith('.png')) {
            await writeFile(path, await stage.sample(Number(start)), {flag: 'wx'});
        } else {
            const stop = end === undefined ? stage.count : Number(end);
            assert(Number.isInteger(+start) && Number.isInteger(stop) && +start >= 0 && +start < stop && stop <= stage.count);
            await encode(stage, path, Number(start), stop);
        }
    } finally {
        await browser.close();
    }
}

function launch() {
    return chromium.launch({
        channel: 'chrome',
        args: ['--enable-unsafe-webgpu', '--use-angle=metal', '--disable-gpu-rasterization'],
    });
}

module.exports = {launch, openStage};
if (require.main === module) main().catch(error => { console.error(error); process.exitCode = 1; });
