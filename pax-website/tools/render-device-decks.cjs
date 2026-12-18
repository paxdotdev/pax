// Run with Playwright on NODE_PATH, Chrome and ImageMagick installed:
// node pax-website/tools/render-device-decks.cjs
// A single transparent decal rides each moving metal deck. The keyboard is
// always foreshortened, so prefilter the vertical axis rather than uploading
// full-size artwork or constructing a scene subtree per key.
const { chromium } = require('playwright');
const { execFileSync } = require('node:child_process');
const path = require('node:path');

function drawDeck(model) {
    const mac = model === 'mac', carbon = model === 'carbon', xps = model === 'xps';
    const canvas = document.createElement('canvas');
    canvas.width = 3200;
    canvas.height = 2160;
    const c = canvas.getContext('2d');
    c.scale(2, 2);
    const vertical = (y, h, ...colors) => {
        const ramp = c.createLinearGradient(0, y, 0, y + h);
        colors.forEach((color, i) => ramp.addColorStop(i / (colors.length - 1), color));
        return ramp;
    };
    function rect(x, y, w, h, radius, paint) {
        c.beginPath();
        c.roundRect(x, y, w, h, radius);
        c.fillStyle = paint;
        c.fill();
    }
    function dot(x, y, radius, paint) {
        c.beginPath();
        c.arc(x, y, radius, 0, 2 * Math.PI);
        c.fillStyle = paint;
        c.fill();
    }
    function label(text, x, y, size) {
        c.font = size + 'px Arial';
        c.textAlign = 'center';
        c.textBaseline = 'middle';
        c.fillStyle = '#e6e7eb';
        c.fillText(text, x, y);
    }

    // Hinge barrel, milled speaker holes, and the shadow cast by the lid.
    const end = mac ? 85 : 190;
    rect(end, 4, 1600 - 2 * end, 44, 6, '#0d0e12');
    rect(end + 3, 5, 1594 - 2 * end, 33, 5, vertical(5, 33, '#17171c', '#404146', '#101014'));
    for (const side of [0, 1]) {
        const x = side ? 1510 - end : end;
        rect(x, 6, 90, 33, 4, vertical(6, 33, '#212328', mac ? '#ddd' : '#5c6067', '#252629'));
        if (!xps) {
            for (let i = 0; i < 9; i++) for (let j = 0; j < 90; j++) {
                dot(18 + i * 6 + side * 1516, 131 + j * 5.65, 1.95, mac ? '#101115af' : '#08090b');
            }
        }
    }
    rect(12, 8, 1576, 124, 18, vertical(8, 124, '#0006', '#0000'));

    // The three keyboards share ANSI stagger but not their key pitch,
    // edge profiles, feature rows, legends or pointing hardware.
    const left = xps ? 12 : 96;
    const width = 1600 - 2 * left;
    const pitch = xps ? 99 : 91;
    const top = xps ? 139 : carbon ? 174 : 198;
    const gap = xps ? 3 : carbon ? 11 : 8;
    const radius = xps ? 3 : 11;
    if (xps) {
        rect(12, 50, 1576, 88, 3, vertical(50, 88, '#303139', '#44454c'));
        rect(left, top - 3, width, 5 * pitch + 6, 3, '#111217');
    } else {
        rect(81, 86, 1438, 585, 21, '#ffffff34');
        rect(81, 83, 1438, 585, 21, carbon ? '#0f1115' : '#07080a');
        rect(85, 90, 1430, 575, 18, carbon ? '#2e3139' : '#131418');
    }

    // Widths are in key units, normalized per row. A space in a legend
    // separates the two halves of a split-height arrow key.
    function row(y, h, keys, functions = false) {
        const units = keys.reduce((n, [, w = 1]) => n + w, 0);
        let x = left;
        for (const [legend, w = 1] of keys) {
            const span = w * width / units;
            if (functions && xps) {
                label(legend, x + span / 2, y + h / 2, 24);
            } else {
                const split = legend.split(' ');
                split.forEach((part, i) => {
                    if (i === 0 && !part && split.length > 1) return;
                    key(part, x, y + i * h / split.length, span, h / split.length, functions);
                });
            }
            x += span;
        }
    }

    function key(text, x, y, w, h, functions) {
        const g = h < 70 ? gap * .55 : gap;
        x += g / 2;
        y += g / 2;
        w -= g;
        h -= g;
        const fill = mac ? ['#313236', '#202126'] : carbon ? ['#3c404a', '#242832'] : ['#62636a', '#4b4c53'];
        function face(offset, color) {
            if (carbon && !functions) {
                c.beginPath();
                c.moveTo(x, y + h + offset - 11);
                c.arcTo(x, y + offset, x + w, y + offset, 9);
                c.arcTo(x + w, y + offset, x + w, y + h + offset, 9);
                c.lineTo(x + w, y + h + offset - 11);
                c.bezierCurveTo(x + w, y + h + offset + 2, x, y + h + offset + 2, x, y + h + offset - 11);
                c.fillStyle = color;
                c.fill();
            } else rect(x, y + offset, w, h, radius, color);
        }
        face(xps ? 1 : 4, '#060709');
        face(-2, '#ffffff50');
        face(0, vertical(y, h, ...fill));
        const mid = x + w / 2;
        if (text === '◉') {
            dot(mid, y + h / 2, 28, '#090a0b');
            dot(mid, y + h / 2 + 1, 26, vertical(y, h, '#141519', '#343538'));
        } else if (mac && functions && text !== 'esc') {
            const index = Number(text.slice(1)) - 1;
            label('☼☀▣⌕♩☾◀Ⅱ▶×−+'[index], mid, y + h * .36, 26);
            label(text, mid, y + h * .76, 16);
        } else {
            const small = text.length > 1 || functions;
            const size = small ? 19 : 29;
            const align = carbon && !functions && h > 65;
            label(text, align ? x + (text.length > 1 ? w / 2 : 24) : mid,
                align ? y + (text === 'B' ? 35 : 24) : y + h * .52, size);
            if (text === 'F' || text === 'J') rect(mid - 10, y + h - 12, 20, 3, 1, '#ffffff63');
        }
    }

    const chars = s => Array.from(s, ch => [ch]);
    if (xps) {
        row(60, 62, 'esc ◁ − + × ▷ ▱ ☼ ☀ ▣ prt home end insert delete'.split(' ').map(t => [t]), true);
    } else {
        const functions = Array.from({ length: 12 }, (_, i) => ['F' + (i + 1)]);
        const tail = mac ? [['◉', 1.5]] : [['Home'], ['End'], ['Insert'], ['Delete', 1.35]];
        row(102, top - 102, [['esc', 1.5], ...functions, ...tail], true);
    }
    row(top, pitch, [...chars('~1234567890-='), ...(xps ? [['backspace', 1.5], ['', .6]] : [['delete', 2]])]);
    row(top + pitch, pitch, [['tab', 1.5], ...chars('QWERTYUIOP[]'), ['\\', 1.5]]);
    row(top + 2 * pitch, pitch, [['caps', 1.75], ...chars("ASDFGHJKL;'"), [mac ? 'return' : 'enter', 2.25]]);
    row(top + 3 * pitch, pitch, [['shift', 2.25], ...chars('ZXCVBNM,./'), ['shift', 2.75]]);
    const modifiers = mac
        ? [['fn'], ['ctrl'], ['⌥'], ['⌘', 1.35], ['', 5.3], ['⌘', 1.35], ['⌥']]
        : [['ctrl', 1.3], ['fn'], ['◆'], ['alt'], ['', 5.4], ['alt'], ['prt'], ['ctrl', 1.3]];
    row(top + 4 * pitch, pitch, [...modifiers,
        [mac ? ' ←' : carbon ? 'PgUp ←' : '←'], ['↑ ↓'], [mac ? ' →' : carbon ? 'PgDn →' : '→']]);

    if (mac) {
        rect(376, 698, 848, 348, 26, '#ffffff80');
        rect(376, 694, 848, 348, 26, '#22232a80');
        rect(379, 697, 842, 342, 23, vertical(697, 342, '#c0c1c6', '#d8d9dc'));
        rect(683, 1061, 234, 12, 6, '#292b324f');
    } else if (carbon) {
        const cx = left + width * 6.75 / 15;
        rect(1230, 55, 88, 22, 11, '#16191f');
        dot(1212, 66, 5, '#f7faff');
        dot(cx, top + 3 * pitch, 30, '#090a0c');
        dot(cx, top + 3 * pitch, 25, vertical(top + 3 * pitch - 25, 50, '#ff655b', '#e61214', '#971316'));
        rect(cx - 283, 690, 566, 352, 14, '#0b0c10');
        rect(cx - 280, 771, 560, 268, 11, vertical(771, 268, '#353841', '#262a33'));
        for (const i of [-1, 1]) {
            rect(cx + i * 169 - 111, 693, 222, 72, 7, '#3a3c44');
            rect(cx + i * 169 - 109, 755, 218, 9, 3, '#e44343');
        }
        rect(cx - 54, 693, 108, 72, 5, '#30323a');
        for (let i = -3; i <= 3; i++) dot(cx + i * 12, 710, 3, '#777980');
    } else {
        rect(12, 640, 1576, 420, 9, vertical(640, 420, '#12151a60', '#22242a35'));
    }
    return canvas.toDataURL().split(',')[1];
}

(async () => {
    const browser = await chromium.launch({ channel: 'chrome', args: ['--disable-gpu'] });
    try {
        const page = await browser.newPage();
        for (const model of ['mac', 'xps', 'carbon']) {
            const png = await page.evaluate(drawDeck, model);
            const target = path.resolve(__dirname, '../assets/branding/deck-' + model + '.png');
            execFileSync('magick', ['png:-', '-resize', '1280x440!', '+dither', '-colors', '224',
                '-strip', '-define', 'png:compression-level=9', target], { input: Buffer.from(png, 'base64') });
        }
    } finally {
        await browser.close();
    }
})().catch(error => { console.error(error); process.exitCode = 1; });
