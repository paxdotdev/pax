// Re-record the four silent screens from a local 60 fps Pax film preview.
// The camera, masks, glass and tablet are always rendered live.
const {launch, openStage} = require('./capture.cjs');
const {spawn, execFileSync} = require('node:child_process');
const {once} = require('node:events');
const {pipeline} = require('node:stream/promises');
const {mkdir} = require('node:fs/promises');
const path = require('node:path');

async function record(browser, url, directory, crops, offset) {
    const stage = await openStage(browser, url, 1080);
    if (stage.fps !== 60) throw new Error('Expected the 60 fps film clock');
    const outputs = Object.entries(crops).flatMap(([name, filter]) => [
        '-map', '0:v', '-an', '-vf', filter + ',format=yuv420p',
        '-c:v', 'libx264', '-g', '5', '-bf', '0', '-crf', '17', '-movflags', '+faststart',
        path.join(directory, name + '.mp4'),
    ]);
    const encoder = spawn('ffmpeg', ['-v', 'error', '-n', '-framerate', '30',
        '-f', 'image2pipe', '-vcodec', 'png', '-i', 'pipe:0', ...outputs],
        {stdio: ['pipe', 'ignore', 'inherit']});
    async function* frames() {
        for (let frame = 0; frame < 222; frame += 2) yield await stage.sample(offset + frame);
    }
    const [[status]] = await Promise.all([once(encoder, 'close'), pipeline(frames(), encoder.stdin)]);
    if (status !== 0) throw new Error('Screen encoding failed');
    for (const name of Object.keys(crops)) {
        const stem = path.join(directory, name);
        execFileSync('ffmpeg', ['-v', 'error', '-n', '-i', stem + '.mp4',
            '-frames:v', '1', '-q:v', '2', stem + '.jpg']);
        console.log(stem);
    }
}

async function main() {
    const [address, directory] = process.argv.slice(2);
    if (!directory) throw new Error('Usage: node capture-screens.cjs URL EMPTY_OUTPUT_DIR');
    await mkdir(directory, {recursive: true});
    const browser = await launch();
    try {
        await record(browser, new URL('?scene=devices&screens=1', address), directory, {
            calculator: 'crop=390:844:0:0', redo: 'crop=390:888:390:0', scope: 'crop=1140:436:780:0',
        }, 0);
        // Open on a splash of color so the monitor reads even before the first scroll.
        await record(browser, new URL('?scene=art', address), directory, {art: 'scale=800:450'}, 60);
    } finally {
        await browser.close();
    }
}
main().catch(error => { console.error(error); process.exitCode = 1; });
