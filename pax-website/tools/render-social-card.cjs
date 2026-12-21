// Regenerate the wide link preview from the same vector and variable font as the site.
const {chromium} = require('playwright');
const {readFileSync} = require('node:fs');
const {resolve} = require('node:path');

const root = resolve(__dirname, '..');
const asset = (name, mime) => 'data:' + mime + ';base64,' +
    readFileSync(resolve(root, name)).toString('base64');
const logo = asset('../pax-std/src/drawing/pax_logo/pax-logo.svg', 'image/svg+xml');
const type = asset('assets/fonts/Manrope.ttf', 'font/ttf');

async function render() {
    const browser = await chromium.launch({channel: 'chrome'});
    try {
        const page = await browser.newPage({viewport: {width: 1200, height: 630}});
        await page.setContent(`<style>
            @font-face { font-family: Manrope; src:url(${type}); font-weight:200 800; }
            body {
                margin:0; height:100vh; display:grid; place-content:center; justify-items:center;
                background:radial-gradient(ellipse at 50% 15%, #26242a, #11110f 55%, #070706);
                color:#fcf9f2; font:700 44px Manrope; letter-spacing:-1.7px;
            }
            canvas { position:absolute; z-index:-1; }
            .mark {
                width:440px; height:220px; margin:12px auto 46px; background:#fcf9f2;
                mask:url(${logo}) center / contain no-repeat;
            }
        </style>
        <canvas width=1200 height=630></canvas>
        <div class="mark"></div><div>A declarative UI language for Rust</div>`);
        await page.evaluate(async () => {
            await document.fonts.ready;
            // A still fold of the hero curtain. Keep the brightest edges off the type.
            const c = document.querySelector('canvas').getContext('2d');
            c.globalCompositeOperation = 'lighter';
            for (let i = 0; i < 46; ++i) {
                const u = i / 45;
                const left = i < 23;
                const x = left ? -120 + i * 25 : 710 + (i - 23) * 25;
                const f = left ? -1 : 1;
                const sweep = f * 240 * Math.cos(u * 12 + 1.5);
                const g = c.createLinearGradient(0, 0, 0, 630);
                g.addColorStop(0, left ? '#674fc81e' : '#f59b5721');
                g.addColorStop(.5, '#b38bff02');
                g.addColorStop(1, left ? '#5ca3ff22' : '#ff547c27');
                c.fillStyle = g;
                c.beginPath();
                c.moveTo(x, 0);
                c.bezierCurveTo(x + sweep, 200, x - sweep, 430, x + f * 80, 630);
                c.lineTo(x + f * 136, 630);
                c.bezierCurveTo(x - sweep, 430, x + sweep, 200, x + f * 112, 0);
                c.fill();
            }
        });
        await page.screenshot({path: resolve(root, 'assets/branding/pax-share.png')});
    } finally {
        await browser.close();
    }
}
render().catch(error => { console.error(error); process.exitCode = 1; });
