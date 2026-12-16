// From the checkout root with Playwright, Chrome and ImageMagick installed:
// NODE_PATH=pax-film/node_modules node pax-website/tools/render-book-bindings.cjs
const { chromium } = require('playwright');
const { execFileSync } = require('node:child_process');
const { readFileSync } = require('node:fs');
const path = require('node:path');

// Keep the film's binding geometry. Both metals have a broad highlight
// like the cover stamp in book_stamp.pax, including on the moving volume XII.
const logo = readFileSync(path.resolve(__dirname, '../../pax-std/src/drawing/pax_logo/pax-logo.svg'), 'utf8');
const foilWidth = 57.27;
const foilHeight = foilWidth * 445.39 / 892.72;
const ruleWidth = 83 * 0.96;
const rules = [15, 16.4, 78.6, 79.5, 86.2, 87.1];

function gradient(id, stops, direction = '') {
    return `<linearGradient id="${id}" ${direction}>${stops.map(([offset, r, g, b]) =>
        `<stop offset="${offset}%" stop-color="rgb(${r},${g},${b})"/>`).join('')}</linearGradient>`;
}

const artwork = (leather, light = false) => `<svg xmlns="http://www.w3.org/2000/svg" width="168" height="1600" viewBox="0 0 84 800">
    <defs>
        ${gradient('leather', leather)}
        ${gradient('metal', light ? [[0,121,78,29], [28,186,136,59], [55,216,168,83], [100,124,83,35]]
            : [[0,98,104,112], [28,181,187,195], [55,168,174,182], [100,94,101,109]])}
        ${gradient('foil', light ? [[0,133,86,29], [34,186,138,56], [56,226,184,96], [86,163,111,44], [100,132,86,30]]
            : [[0,154,160,168], [34,202,207,213], [56,224,227,231], [86,178,184,191], [100,165,172,181]],
            `gradientUnits="userSpaceOnUse" x2="${0.98 * 892.72}" y2="${0.62 * 445.39}"`)}
    </defs>
    <rect x="0.5" width="83" height="800" rx="9" fill="url(#leather)"/>
    ${rules.map(y => `<rect x="${42 - ruleWidth / 2}" y="${y / 100 * (800 - 1.7)}"
        width="${ruleWidth}" height="1.7" fill="url(#metal)"/>`).join('')}
    <g transform="translate(${42 - foilWidth / 2} ${0.23 * (800 - foilHeight)}) scale(${foilWidth / 892.72})"
        fill="url(#foil)">${logo.match(/<svg[^>]*>([\s\S]*)<\/svg>/)[1]}</g>
</svg>`;

(async () => {
    const browser = await chromium.launch({ channel: 'chrome', args: ['--disable-gpu'] });
    try {
        const page = await browser.newPage();
        const textures = await page.evaluate(async bindings => {
            const canvas = document.createElement('canvas');
            const ctx = canvas.getContext('2d');
            const png = () => canvas.toDataURL().split(',')[1];
            const textures = {};
            for (const [name, svg] of Object.entries(bindings)) {
                const image = new Image();
                image.src = 'data:image/svg+xml,' + encodeURIComponent(svg);
                await image.decode();
                canvas.width = image.width;
                canvas.height = image.height;
                ctx.drawImage(image, 0, 0);
                textures[name] = png();
            }
            // Two decals share a baseline. Center the ink in the band rather
            // than centering the font's entire line box (which has descenders).
            const volumes = 'I II III IV V VI VII VIII IX X XI XII XIII XIV XV XVI XVII XVIII XIX XX XXI XXII XXIII'.split(' ');
            const middle = volumes.indexOf('XII');
            for (const light of [false, true]) for (const moving of [false, true]) {
                canvas.width = 2 * (moving ? 84 : 1920);
                canvas.height = 2 * 32;
                ctx.fillStyle = light ? 'rgb(131,85,28)' : 'rgb(197,202,209)';
                ctx.font = '44px Georgia';
                ctx.textAlign = 'center';
                const ink = ctx.measureText('XII');
                const y = (canvas.height + ink.actualBoundingBoxAscent - ink.actualBoundingBoxDescent) / 2;
                volumes.forEach((label, i) => {
                    if ((i === middle) === moving) ctx.fillText(label, canvas.width / 2 + (i - middle) * 168, y);
                });
                textures[(moving ? 'book-xii' : 'book-numerals') + (light ? '-light' : '')] = png();
            }
            return textures;
        }, {
            'book-bindings': artwork([
                [0,144,123,96], [5,237,225,202], [21,255,254,250], [46,250,244,228],
                [73,241,230,207], [90,219,204,181], [100,134,112,85],
            ], true),
            'book-bindings-dark': artwork([
                [0,3,3,4], [5,22,22,24], [21,39,39,42], [46,22,22,24],
                [73,14,14,16], [90,8,8,9], [100,2,2,3],
            ]),
        });
        for (const [name, png] of Object.entries(textures)) {
            const output = path.resolve(__dirname, '../assets/branding/' + name + '.png');
            execFileSync('magick', ['png:-', '-define', 'png:compression-filter=0',
                '-define', 'png:compression-level=9', '-strip', 'PNG32:' + output], { input: Buffer.from(png, 'base64') });
        }
    } finally {
        await browser.close();
    }
})().catch(error => { console.error(error); process.exitCode = 1; });
