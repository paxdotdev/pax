// From the checkout root with Playwright, Chrome and ImageMagick installed:
// NODE_PATH=pax-film/node_modules node pax-website/tools/render-book-bindings.cjs
const { chromium } = require('playwright');
const { execFileSync } = require('node:child_process');
const { readFileSync } = require('node:fs');
const path = require('node:path');

// Match pax-film/src/book_spine.pax. The moving book keeps the original
// artwork. All volume numbers and lighting are applied at runtime.
const logo = readFileSync(path.resolve(__dirname, '../../pax-std/src/drawing/pax_logo/pax-logo.svg'), 'utf8');
const foilWidth = 57.27;
const foilHeight = foilWidth * 445.39 / 892.72;
const ruleWidth = 83 * 0.96;
const rules = [15, 16.4, 78.6, 79.5, 86.2, 87.1];

function gradient(id, stops, direction = '') {
    return `<linearGradient id="${id}" ${direction}>${stops.map(([offset, r, g, b]) =>
        `<stop offset="${offset}%" stop-color="rgb(${r},${g},${b})"/>`).join('')}</linearGradient>`;
}

const artwork = `<svg xmlns="http://www.w3.org/2000/svg" width="168" height="1600" viewBox="0 0 84 800">
    <defs>
        ${gradient('leather', [
            [0,12,10,10], [5,49,40,33], [21,78,62,50], [46,46,38,31],
            [73,32,26,25], [90,21,18,18], [100,5,4,5],
        ])}
        ${gradient('gold', [[0,93,59,33], [21,255,225,156], [50,195,139,81], [100,100,67,37]])}
        ${gradient('foil', [[0,155,98,43], [31,246,196,115], [57,255,222,158], [100,177,111,53]],
            `gradientUnits="userSpaceOnUse" x2="${0.98 * 892.72}" y2="${0.62 * 445.39}"`)}
    </defs>
    <rect x="0.5" width="83" height="800" rx="9" fill="url(#leather)"/>
    ${rules.map(y => `<rect x="${42 - ruleWidth / 2}" y="${y / 100 * (800 - 1.7)}"
        width="${ruleWidth}" height="1.7" fill="url(#gold)"/>`).join('')}
    <g transform="translate(${42 - foilWidth / 2} ${0.23 * (800 - foilHeight)}) scale(${foilWidth / 892.72})"
        fill="url(#foil)">${logo.match(/<svg[^>]*>([\s\S]*)<\/svg>/)[1]}</g>
</svg>`;

(async () => {
    const browser = await chromium.launch({ channel: 'chrome', args: ['--disable-gpu'] });
    try {
        const page = await browser.newPage();
        const png = await page.evaluate(async svg => {
            const image = new Image();
            image.src = 'data:image/svg+xml,' + encodeURIComponent(svg);
            await image.decode();
            const canvas = document.createElement('canvas');
            canvas.width = image.width;
            canvas.height = image.height;
            canvas.getContext('2d').drawImage(image, 0, 0);
            return canvas.toDataURL().split(',')[1];
        }, artwork);
        // Tile six identical bindings, then compress the repeated scanlines losslessly.
        const output = path.resolve(__dirname, '../assets/branding/book-bindings.png');
        execFileSync('magick', ['png:-', '-duplicate', '5', '+append', '-define', 'png:compression-filter=0',
            '-define', 'png:compression-level=9', '-strip', 'PNG32:' + output], { input: Buffer.from(png, 'base64') });
    } finally {
        await browser.close();
    }
})().catch(error => { console.error(error); process.exitCode = 1; });
