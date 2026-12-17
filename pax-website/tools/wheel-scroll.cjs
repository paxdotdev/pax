// One desktop fixture per fresh Chrome context. See pax-website/README.md.
const assert = require('node:assert/strict');

function localSite(url) {
    assert(url, 'Set PAX_SITE_URL to a local HTTP preview');
    const site = new URL(url);
    assert(site.protocol === 'http:' && ['127.0.0.1', 'localhost', '[::1]'].includes(site.hostname)
        && !site.username && !site.password, 'PAX_SITE_URL must point to a local HTTP preview');
    return new URL('/?pax_renderer=gpu', site);
}

// Take the expected order from the fixture. The live DOM can omit a whole
// card while a neighboring card or an empty canvas already covers its slot.
function galleryTitles() {
    const source = require('node:fs').readFileSync('pax-website/src/feature_gallery/gallery.pax', 'utf8');
    const cards = source.match(/<FeatureCard\b[^>]*>/g) ?? [];
    const titles = cards.map(card => card.match(/\btitle="([^"]+)"/)?.[1]);
    assert(titles.length && titles.every(Boolean) && new Set(titles).size === titles.length,
        'Expected a distinct literal title for each FeatureCard');
    return titles;
}

// Distribute rounding across each leg so the reversal uses full steps.
// Leave one packet on return in case Chrome dropped the first downward
// step. Otherwise the last upward step could scroll the surrounding page.
function wheelPlan(distance, pace, fixture, sent = 0) {
    const packet = pace === 'extreme' ? 205 : 70;
    const inset = fixture === 'paxflix' ? packet : 0;
    // Sending excess distance to the page can leave a small elastic rebound
    // in the reverse leg. Keep the endpoint and check the observed direction.
    const turn = distance - Math.ceil(inset / 2);
    function leg(span) {
        const count = Math.ceil(Math.abs(span) / packet);
        const at = i => Math.round(span * i / count);
        return Array.from({length: count}, (_, i) => at(i + 1) - at(i));
    }
    assert(sent >= 0 && sent < turn, 'scroll range changed beyond the planned turn');
    return {inset, deltas: [...leg(turn - sent), ...leg(inset - turn)]};
}

// Merge overlapping tiles in vertical strips. Fronts can overlap during
// replacement. A full-height strip on one side must not hide a gap on the other.
function missingArea(rects, width, height) {
    const clipped = rects.map(([l, t, r, b]) => [
        Math.max(0, l), Math.max(0, t), Math.min(width, r), Math.min(height, b),
    ]).filter(([l, t, r, b]) => r > l && b > t);
    const edges = [...new Set([0, width, ...clipped.flatMap(([l, , r]) => [l, r])])].sort((a, b) => a - b);
    clipped.sort((a, b) => a[1] - b[1]);
    let missing = 0;
    for (let i = 1; i < edges.length; i++) {
        const x = edges[i - 1], dx = edges[i] - x;
        let bottom = 0;
        for (const [l, t, r, b] of clipped) {
            if (l > x || r <= x) continue;
            if (t > bottom) missing += dx * (t - bottom);
            bottom = Math.max(bottom, b);
        }
        missing += dx * (height - bottom);
    }
    return missing / (width * height);
}

// Reverse movie_shelf.pax's ten-card layout, as in benchmark_paxflix_scroll.py.
// Crop each full poster to its inner 70%. Gutters and clipped cards don't count.
function posterCrops({height, scrollWidth}, viewport) {
    const width = (height - 36) / 0.75, stride = width + 16;
    const gutter = (scrollWidth - 10 * stride + 16) / 2;
    if (!(width > 0 && gutter >= 0 && gutter + 2 * stride + width <= viewport &&
        gutter + 3 * stride + width > viewport)) return [];
    return Array.from({length: 3}, (_, i) => [gutter + i * stride + 0.15 * width, 0.7 * width]);
}

// The eventual layout includes shelves whose host was absent on entry.
// movie_card.pax puts titles lower. Wait for the band to clear Full Window.
function shelfCoverage(sample, layout) {
    const visible = [];
    for (const {top, height, crops} of layout) {
        const y = top - sample.pos;
        const lo = Math.max(y + 12, 6), hi = Math.min(y + height - 86, sample.height - 6);
        const poster = hi - lo >= 26;
        const titles = y + height - 70 >= 6 && y + height - 30 <= sample.height - 68;
        if (!poster && !titles) continue;
        const row = sample.rows.find(row => Math.abs(row.top - top) <= 1);
        const missing = poster && (!row?.rects || crops.some(([x, width]) => {
            const rects = row.rects.map(([l, t, r, b]) => [l - x, t - lo - 1, r - x, b - lo + 1]);
            return missingArea(rects, width, hi - lo) > 0;
        }));
        // Old captures only stored a count. For new ones require a title
        // center in each column so two leaves in one slot cannot fill another.
        const count = row?.titleXs ? crops.filter(([x, width]) =>
            row.titleXs.some(cx => cx >= x && cx < x + width)).length : row?.titles ?? 0;
        visible.push({top, poster, titles, missing, missingTitles: Math.max(0, 3 - count)});
    }
    return visible;
}

function summarize({samples, layout, issues, wheel, distance, inset = 0}, fixture) {
    const horizontal = fixture === 'gallery';
    assert(samples.length, 'No samples');
    const peak = Math.max(...samples.map(s => s.pos));
    const apex = samples.findIndex(s => s.pos === peak);
    const start = samples[0], end = samples.at(-1);
    if (!samples.some(s => s.rects.length)) issues.push('no displayed tiles');
    if (!wheel.forward.length || !wheel.reverse.length) issues.push('missing trusted wheel input');
    const wheelTurnMs = wheel.forward.length && wheel.reverse.length ? wheel.reverse[0] - wheel.forward.at(-1) : null;
    if (wheelTurnMs !== null && wheelTurnMs < 0) issues.push('unexpected wheel direction');
    const retreat = samples.find((s, i) => i > apex && s.pos < peak);
    const motionTurnMs = retreat ? retreat.at - samples[apex].at : null;
    const target = horizontal ? start.pos + distance : samples[apex].limit;
    if ((!horizontal && Math.abs(start.pos) > 2) || (fixture === 'home' && end.limit > peak + 2) ||
        Math.abs(peak - target) > Math.ceil(1.5 * inset) + 2 ||
        Math.abs(end.pos - start.pos) > inset + 2) issues.push('missed endpoint');
    if (fixture !== 'home' && samples.some(s => Math.abs(s.pageY - start.pageY) > 2)) issues.push('page moved');
    layout = layout.map(row => ({...row, crops: posterCrops(row, start.width)}));
    if (fixture === 'paxflix' && (layout.length !== 21 || new Set(layout.map(row => row.top)).size !== 21 ||
        layout.some(row => !row.crops.length))) issues.push('incomplete shelf layout');
    if (fixture === 'paxflix' && layout.length) {
        const last = Math.max(...layout.map(row => row.top + row.height));
        const first = Math.min(...layout.map(row => row.top));
        if (peak + samples[apex].height < last || end.pos > first) issues.push('missed end shelf');
    }
    for (const s of samples) {
        s.loss = missingArea(s.rects, s.width, s.height);
        s.visible = shelfCoverage(s, layout);
    }
    function leg(from, to, sign) {
        const moving = [];
        let travel = 0, lost = 0, maxStep = 0, maxGapMs = 0;
        for (let i = from + 1; i <= to; i++) {
            const a = samples[i - 1], b = samples[i];
            const step = sign * (b.pos - a.pos);
            if (step < -2) issues.push('unexpected reversal');
            if (step <= 0) continue;
            moving.push(i);
            travel += step;
            lost += step * (a.loss + b.loss) / 2;
            maxStep = Math.max(maxStep, step);
            maxGapMs = Math.max(maxGapMs, b.at - a.at);
        }
        if (!moving.length) { issues.push('no measured motion'); return null; }
        const elapsed = samples[moving.at(-1)].at - samples[moving[0] - 1].at;
        if (maxStep >= (horizontal ? start.width * 0.76 : start.height) || elapsed <= 0) issues.push('sparse samples');
        const input = sign > 0 ? wheel.forward : wheel.reverse;
        const report = {
            distancePx: travel, pxPerSecond: elapsed > 0 ? Math.round(travel * 1000 / elapsed) : null,
            wheelEvents: input.length, wheelEventsPerSecond: input.at(-1) > input[0]
                ? Math.round(1000 * (input.length - 1) / (input.at(-1) - input[0])) : null,
            maxStep, maxGapMs, steps: moving.length, missingFraction: lost / travel,
            uncoveredSteps: moving.filter(i => samples[i].loss > 0).length,
            nativeLeavesAtEnd: samples[moving.at(-1)].leaves,
        };
        if (horizontal) {
            const cards = moving.flatMap(i => samples[i].cards ?? []);
            const entries = moving.flatMap(i => (samples[i].cards ?? []).filter(card =>
                !samples[i - 1].cards?.some(prev => prev.title === card.title)));
            if (!entries.length) issues.push('no gallery entries');
            const unready = card => card.dx === null || Math.abs(card.dx) > 2;
            report.cards = {
                initialUnready: (samples[from].cards ?? []).filter(unready).length,
                observations: cards.length,
                unreadyObservations: cards.filter(unready).length,
                entries: entries.length, missingTitles: entries.filter(c => c.dx === null).length,
                misplacedTitles: entries.filter(c => Math.abs(c.dx) > 2).length,
            };
        }
        if (fixture === 'paxflix') {
            const rows = moving.flatMap(i => samples[i].visible.filter(row => row.poster));
            const entering = part => moving.flatMap(i => samples[i].visible.filter(row =>
                row[part] && !samples[i - 1].visible.some(prev => prev.top === row.top && prev[part])));
            const entries = entering('poster'), labels = entering('titles');
            const initial = samples[from].visible.filter(row => row.titles);
            const bands = moving.flatMap(i => samples[i].visible.filter(row => row.titles));
            if (new Set([...initial, ...labels].map(row => row.top)).size < layout.length)
                issues.push('missed title band');
            report.shelves = {
                initialUncovered: samples[from].visible.filter(row => row.missing).length,
                initialMissingTitles: initial.reduce((sum, row) => sum + row.missingTitles, 0),
                observations: rows.length, uncoveredObservations: rows.filter(row => row.missing).length,
                incompleteTitleObservations: bands.filter(row => row.missingTitles).length,
                entries: entries.length, uncoveredEntries: entries.filter(row => row.missing).length,
                titleEntries: labels.length, incompleteTitles: labels.filter(row => row.missingTitles).length,
                missingTitles: labels.reduce((sum, row) => sum + row.missingTitles, 0),
            };
        }
        return report;
    }
    const first = leg(0, apex, 1), back = leg(apex, samples.length - 1, -1);
    return {valid: !issues.length, issues: [...new Set(issues)], nativeLeavesAtStart: start.leaves,
        startPx: start.pos, turnPx: peak, endPx: end.pos, wheelTurnMs, motionTurnMs, first, return: back};
}

// Passed into the page as a single function. Collect rectangles here and
// score in Node after the wheel gesture so scoring cannot delay the next draw.
function observe({root, fixture, titles}) {
    const home = fixture === 'home', gallery = fixture === 'gallery';
    const samples = [], issues = new Set(), names = new Set(titles);
    const loadingAtStart = document.querySelector('[data-pax-loading]')?.dataset.paxLoading ?? null;
    const wheel = {forward: [], reverse: []};
    function input(event) {
        const delta = gallery ? event.deltaX : event.deltaY;
        if (event.isTrusted && delta) wheel[delta > 0 ? 'forward' : 'reverse'].push(performance.now());
    }
    const leaves = root.getElementsByClassName('native-leaf');
    const limit = () => home ? document.scrollingElement.scrollHeight - innerHeight :
        gallery ? root.scrollWidth - root.clientWidth : root.scrollHeight - root.clientHeight;
    const distance = gallery ? 8200 : limit();
    function bounds() {
        if (home) return {left: 0, top: 0, scale: 1, width: innerWidth, height: innerHeight};
        const box = root.getBoundingClientRect();
        if (!box.width || !box.height || box.top < -1 || box.left < -1 ||
            box.bottom > innerHeight + 1 || box.right > innerWidth + 1)
            issues.add('target clipped');
        // The gallery frame clips the 12px of scrollbar headroom.
        return {left: box.left, top: box.top, scale: box.width / root.offsetWidth,
            width: root.clientWidth, height: root.clientHeight - (gallery ? 12 : 0)};
    }
    function fronts(container, {left, top, scale}) {
        const rects = [], layers = new Set();
        const selector = ':scope > .inner-pane > [data-role="scroller-canvas-host"] > canvas[data-pax-displayed-tile]';
        for (const tile of container.querySelectorAll(selector)) {
            if (tile.width < 2 || tile.height < 2) continue;
            const style = getComputedStyle(tile), b = tile.getBoundingClientRect();
            if (style.visibility !== 'visible' || Number(style.opacity) === 0 || !b.width || !b.height) continue;
            layers.add(tile.dataset.layerId);
            // Undo the tablet transform before rounding shared tile edges.
            rects.push([b.left - left, b.top - top, b.right - left, b.bottom - top].map(v => Math.round(v / scale)));
        }
        if (layers.size > 1) issues.add('ambiguous canvas layer');
        return rects;
    }
    const labels = new Map();
    function galleryCards(box, pos) {
        // MarqueeCarousel spans three copies with an 8px gap per card.
        // Only score centers clear of the gallery's two 12% edge fades.
        const stride = limit() / (3 * titles.length);
        if (!(stride > 8)) { issues.add('invalid gallery stride'); return []; }
        const cards = [];
        for (let k = Math.floor(pos / stride); k * stride < pos + box.width; k++) {
            const x = k * stride - pos, center = x + (stride - 8) / 2;
            if (center < box.width * 0.12 || center >= box.width * 0.88) continue;
            const title = titles[k % titles.length];
            let node = labels.get(title);
            if (!node?.isConnected || node.textContent.trim() !== title) {
                node = Array.prototype.find.call(leaves, leaf => leaf.textContent.trim() === title);
                labels.set(title, node);
            }
            const b = node?.getBoundingClientRect(), style = node && getComputedStyle(node);
            const visible = b && b.width > 1 && b.height > 1 && style.visibility === 'visible' &&
                Number(style.opacity) > 0 && b.top >= box.top && b.bottom <= box.top + box.height * box.scale;
            // The title stack in card.pax starts 20px inside the card.
            cards.push({title, dx: visible ? Math.round((b.left - box.left) / box.scale - x - 20) : null});
        }
        return cards;
    }
    function shelves(box, layout = false) {
        if (fixture !== 'paxflix') return [];
        const rows = [];
        for (const el of root.querySelectorAll('.scroller-container')) {
            const y = (el.getBoundingClientRect().top - box.top) / box.scale;
            const top = Math.round(root.scrollTop + y), height = el.offsetHeight;
            if (layout) rows.push({top, height, scrollWidth: el.scrollWidth});
            else if (y < box.height && y + height > 0) {
                if (Math.abs(el.scrollLeft) > 1) issues.add('shelf moved horizontally');
                // A parked shelf can retain all its leaves and their layout.
                const titleXs = [];
                for (const n of el.querySelectorAll('.native-leaf')) {
                    if (!names.has(n.textContent.trim())) continue;
                    const b = n.getBoundingClientRect();
                    if (b.width <= 0 || b.height <= 0 || b.left < box.left || b.right > box.left + box.width * box.scale) continue;
                    const centerY = (b.top + b.height / 2 - box.top) / box.scale - y;
                    if (centerY < height - 70 || centerY > height - 30) continue;
                    const style = getComputedStyle(n);
                    if (style.visibility === 'visible' && Number(style.opacity) > 0)
                        titleXs.push((b.left + b.width / 2 - box.left) / box.scale);
                }
                rows.push({top, titles: titleXs.length, titleXs, rects: fronts(el, box)});
            }
        }
        return rows;
    }
    const position = () => home ? scrollY : gallery ? root.scrollLeft : root.scrollTop;
    const initialPageY = scrollY;
    function checkPage() {
        if (!home && Math.abs(scrollY - initialPageY) > 2) issues.add('page moved');
    }
    let request;
    function sample() {
        if (document.hidden || !root.isConnected) { issues.add('interrupted'); return; }
        const box = bounds();
        const pos = position();
        samples.push({pos, cards: gallery ? galleryCards(box, pos) : undefined,
            pageY: scrollY, limit: limit(), width: box.width, height: box.height,
            leaves: leaves.length, rects: fronts(root, box), rows: shelves(box), at: performance.now()});
        request = requestAnimationFrame(sample);
    }
    if (!home) window.addEventListener('scroll', checkPage, {passive: true});
    window.addEventListener('wheel', input, {passive: true, capture: true});
    sample();
    return {distance, limit, stop() {
        cancelAnimationFrame(request);
        window.removeEventListener('wheel', input, true);
        if (!home) window.removeEventListener('scroll', checkPage);
        checkPage();
        if (document.hidden || !root.isConnected) issues.add('interrupted');
        const last = samples.at(-1);
        if (last && Math.abs(position() - last.pos) > 2) issues.add('unsampled motion at stop');
        if (home && last && limit() > last.limit + 2) issues.add('page grew at stop');
        const layout = shelves(bounds(), true);
        return {samples, issues: [...issues], wheel, distance, layout, loadingAtStart};
    }};
}

// Both nested fixtures sit below sections whose heights depend on mounting.
// Keep wheel input over the page gutter until the target is in position.
async function approach(page, fixture, eager, approachDeltas = [], direct = false) {
    async function enter(root) {
        const box = await root.asElement().boundingBox();
        assert(box, 'nested scroller not visible');
        await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
        return root;
    }
    await page.mouse.move(8, 660);
    if (fixture === 'home') return page.waitForFunction(() => document.querySelector('[data-page-scroll-delegated]'));
    if (direct) {
        // Calibrated for the live tablet on the 1040 × 888 homepage. Corrective
        // wheel steps would give the cold shelves additional mounting time.
        const landing = 2781;
        approachDeltas.push(landing);
        await page.mouse.wheel(0, landing);
        const root = await page.waitForFunction(y => scrollY === y &&
            [...document.querySelectorAll('.scroller-container')].find(el => {
                if (el.offsetWidth !== 1024 || el.offsetHeight !== 700 || el.scrollHeight <= el.clientHeight) return false;
                const box = el.getBoundingClientRect();
                // The same wheel offset lands at 107 px in background Chrome
                // and 109 px in Playwright's headless Chrome on macOS.
                return Math.abs(box.top - 108) <= 2 && box.width > 0 && box.height > 0 &&
                    box.left >= 0 && box.right <= innerWidth && box.bottom <= innerHeight;
            }), landing, {timeout: 5000});
        return enter(root);
    }
    if (eager) {
        // Cover the hero and book with one wheel burst, then use the same
        // landmarks as the regular approach while offscreen mounting continues.
        const burst = fixture === 'paxflix' ? 2220 : 3108;
        approachDeltas.push(burst);
        await page.mouse.wheel(0, burst);
        await page.waitForTimeout(135);
    }
    for (let i = 0; i < 50; i++) {
        const delta = await page.evaluate(which => {
            if (which === 'gallery') {
                const heading = [...document.querySelectorAll('.native-leaf')]
                    .find(n => n.textContent.trim() === 'Meet your Creative Toolkit');
                if (!heading) return 445;
                const dy = heading.getBoundingClientRect().top - 45;
                return Math.abs(dy) < 20 ? 0 : Math.max(-540, Math.min(540, Math.round(dy)));
            }
            // The last video frame coincides with the live tablet landing.
            const recording = document.querySelector('video[src$="/art.mp4"]');
            if (!recording) return Math.round(innerHeight / 4);
            const frame = Math.round(recording.currentTime * 30);
            if (!frame) return 64;
            return frame >= 110 ? 0 : Math.ceil((111 - frame) * innerHeight / 222) + 3;
        }, fixture);
        if (!delta) {
            const root = await page.waitForFunction(which => [...document.querySelectorAll('.scroller-container')]
                .find(el => which === 'gallery' ? el.clientHeight > 240 && el.scrollWidth > el.clientWidth * 10
                    : el.offsetWidth === 1024 && el.offsetHeight === 700 && el.scrollHeight > el.clientHeight), fixture);
            return enter(root);
        }
        approachDeltas.push(delta);
        await page.mouse.wheel(0, delta);
        await page.waitForTimeout(eager ? 95 : 200);
    }
    throw Error('Could not reach ' + fixture + ' on the homepage');
}

async function run([fixture, pace, ...args]) {
    assert(['home', 'gallery', 'paxflix'].includes(fixture) && ['moderate', 'extreme'].includes(pace)
        && (!args.length || args.length === 1 &&
            (args[0] === '--settled' || fixture !== 'home' && args[0] === '--eager' ||
                fixture === 'paxflix' && args[0] === '--direct')),
        'Usage: wheel-scroll.cjs home|gallery|paxflix moderate|extreme [--settled | --eager (nested only) | --direct (paxflix only)]');
    const url = localSite(process.env.PAX_SITE_URL);
    const browser = await require('playwright').chromium.launch({channel: 'chrome', headless: true});
    try {
        const page = await browser.newPage({viewport: {width: 1040, height: 888}, deviceScaleFactor: 1, serviceWorkers: 'block'});
        const errors = [];
        page.on('pageerror', e => errors.push(e.message));
        await page.context().routeWebSocket(/.*/, socket => socket.close());
        await page.context().route('**/*', route =>
            new URL(route.request().url()).origin === url.origin ? route.continue() : route.abort());
        await page.goto(url.href, {waitUntil: 'commit'});
        const settled = args.includes('--settled');
        const release = await page.waitForFunction(() => (document.querySelector('[data-pax-loading="active"]') ||
            document.querySelector('.pax-loading-overlay')?.hidden) && performance.now());
        const adapter = await page.evaluate(async () => {
            const gpu = await navigator.gpu?.requestAdapter();
            if (!gpu) return null;
            const {vendor, architecture, isFallbackAdapter} = gpu.info;
            return {vendor, architecture, isFallbackAdapter};
        });
        assert(adapter && !adapter.isFallbackAdapter && !/swiftshader|llvmpipe/i.test(adapter.architecture),
            'Requires hardware WebGPU');
        const eager = args.includes('--eager');
        const direct = args.includes('--direct');
        const approachDeltas = [];
        const root = await approach(page, fixture, eager, approachDeltas, direct);
        // Offscreen work can remain deferred until the user approaches.
        // Give the chosen fixture an equal idle window in every build.
        if (settled) await page.waitForTimeout(3000);
        const titles = fixture === 'paxflix' ? require('../../examples/paxflix/catalog.json').map(movie => movie.title)
            : fixture === 'gallery' ? galleryTitles() : [];
        const probe = await page.evaluateHandle(observe, {root, fixture, titles});
        const distance = await probe.evaluate(p => p.distance);
        assert(distance > 0 && distance < 20000, 'unexpected scroll range');
        const {inset, deltas} = wheelPlan(distance, pace, fixture);
        // The cold page can finish laying out while we're scrolling. Recheck
        // once, well before the turn, without waiting at the bottom or
        // compensating for missed wheel input. Both endpoints still matter.
        const checkAt = fixture === 'home' ? Math.floor(deltas.length * 0.4) : -1;
        let sent = 0, count = 0;
        for (const delta of deltas) {
            if (fixture === 'gallery') await page.mouse.wheel(delta, 0);
            else await page.mouse.wheel(0, delta);
            sent += delta;
            if (++count === checkAt) {
                const latest = await probe.evaluate(p => p.limit());
                if (latest !== distance) {
                    const remaining = wheelPlan(latest, pace, fixture, sent).deltas;
                    deltas.splice(count, deltas.length, ...remaining);
                }
            }
        }
        await page.waitForTimeout(365);
        const data = await probe.evaluate(p => p.stop());
        const releaseMs = await release.jsonValue();
        const releaseToWheelMs = data.wheel.forward.length ? Math.round(data.wheel.forward[0] - releaseMs) : null;
        data.issues.push(...errors);
        const summary = summarize({...data, inset}, fixture);
        console.log(JSON.stringify({fixture, pace, settled, eager, direct, loadingAtStart: data.loadingAtStart,
            startMs: Math.round(data.samples[0].at), approachDeltas, releaseToWheelMs,
            chrome: browser.version(), adapter, ...summary}, null, 2));
        if (!summary.valid) process.exitCode = 1;
    } finally {
        await browser.close();
    }
}

module.exports = {localSite, galleryTitles, wheelPlan, missingArea, summarize, observe, approach};
if (require.main === module) run(process.argv.slice(2)).catch(e => { console.error(e); process.exitCode = 1; });
