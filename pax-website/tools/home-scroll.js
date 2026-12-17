// This function is also injected as-is into a Safari WebDriver session.
// Keep DOM reads together, before the next scroll request.
async function homeScroll({duration = 1200, settle = 650, reverse = false, manual = false, trace = false,
    shouldStop = () => false} = {}) {
    if (![duration, settle].every(ms => Number.isFinite(ms) && ms > 0)) throw Error('Invalid timing');
    const frame = () => new Promise(resolve => requestAnimationFrame(resolve));
    const root = document.scrollingElement;
    const host = [...document.querySelectorAll('[data-role="scroller-canvas-host"]')]
        .find(el => Math.abs(el.offsetHeight - root.scrollHeight) <= 2);
    const first = host?.querySelector(':scope > canvas[data-pax-displayed-tile]');
    if (!first || scrollY > 1 || root.scrollHeight <= innerHeight) {
        throw Error('Start at the top of a loaded, tiled homepage');
    }
    const layer = first.dataset.layerId;
    const selector = ':scope > canvas[data-pax-displayed-tile][data-layer-id="' + layer + '"]';
    const samples = [];
    const start = await frame();
    const height = innerHeight;
    async function leg(phase, ms, target) {
        const begin = await frame();
        const from = scrollY;
        let now = begin;
        for (;;) {
            if (!host.isConnected || document.hidden || shouldStop()) throw Error('Scroll pass interrupted');
            const end = root.scrollHeight - innerHeight;
            const y = scrollY;
            // A phone row normally spans the viewport. On a tablet, distinguish
            // a gap across the entire width from a missing center tile.
            const tiles = [];
            for (const canvas of host.querySelectorAll(selector)) {
                const r = canvas.getBoundingClientRect();
                if (r.left >= innerWidth || r.right <= 0 || r.bottom <= 0 ||
                    r.top >= innerHeight || canvas.width < 2 || canvas.height < 2) continue;
                const style = getComputedStyle(canvas);
                if (style.visibility === 'visible' && style.opacity !== '0') tiles.push(r);
            }
            tiles.sort((a, b) => a.top - b.top);
            function intervals(centerOnly) {
                let bottom = 0;
                const gaps = [];
                for (const r of tiles) {
                    if (centerOnly && (r.left > innerWidth / 2 || r.right <= innerWidth / 2)) continue;
                    if (r.top > bottom + 1) gaps.push([bottom, r.top]);
                    bottom = Math.max(bottom, r.bottom);
                }
                if (bottom < innerHeight - 1) gaps.push([bottom, innerHeight]);
                return gaps;
            }
            // A frame timestamp can predate an expensive draw in an earlier
            // callback. Use the observation time to join these reads to a trace.
            samples.push({phase, ms: now - start, sampledMs: performance.now() - start, y, end, height: innerHeight,
                gaps: intervals(true), fullWidth: intervals(false),
                approvedY: Number(host.dataset.approvedScrollY)});
            const t = (now - begin) / ms;
            if (t >= 1) {
                if (target) scrollTo(0, target(end));
                break;
            }
            if (target) {
                // Three successive flicks, each decelerating before the next.
                const pulse = 3 * t;
                const u = pulse % 1;
                const distance = (Math.floor(pulse) + u * (1.7 - 0.7 * u)) / 3;
                scrollTo(0, from + (target(end) - from) * distance);
            }
            now = await frame();
        }
    }
    let capture, recording;
    if (trace) {
        let owner = host;
        while (owner && !owner.paxCapture) owner = owner.parentElement;
        if (!owner) throw Error('Load the homepage with ?pax_surface_trace=1');
        capture = owner.paxCapture;
        capture.start({extended: true, publication: true});
    }
    try {
        await leg(manual ? 'manual' : 'first', duration, manual ? null : end => end);
        await leg('bottom', settle);
        if (reverse && !manual) {
            await leg('return', duration, () => 0);
            await leg('top', settle);
        }
    } finally {
        recording = capture?.stop();
    }
    const summary = {};
    for (const phase of new Set(samples.map(s => s.phase))) {
        const rows = samples.filter(s => s.phase === phase);
        const gaps = rows.filter(s => s.gaps.length);
        const intervals = rows.slice(1).map((s, i) => s.ms - rows[i].ms);
        // Integrate the fraction missing over distance so extra callbacks
        // near rest don't dilute a gap during the fastest part of a flick.
        const missing = rows.map(s => s.fullWidth.reduce((sum, [a, b]) => sum + b - a, 0) / s.height);
        let distance = 0, uncoveredDistance = 0;
        for (let i = 1; i < rows.length; i++) {
            const step = Math.abs(rows[i].y - rows[i - 1].y);
            distance += step;
            uncoveredDistance += step * (missing[i - 1] + missing[i]) / 2;
        }
        summary[phase] = {
            callbacks: rows.length, maxIntervalMs: Math.max(0, ...intervals),
            emptyViewportSamples: missing.filter(m => m >= 1).length,
            fullWidthMissingFraction: distance ? uncoveredDistance / distance : null,
            uncovered: gaps.length, maxGapPx: Math.max(0, ...gaps.flatMap(s => s.gaps.map(([a, b]) => b - a))),
            maxFullWidthPx: Math.max(0, ...gaps.flatMap(s => s.fullWidth.map(([a, b]) => b - a))),
            lastY: rows.at(-1).y,
        };
    }
    const bottom = samples.filter(s => s.phase === 'bottom').at(-1);
    const complete = bottom.end > 0 && Math.abs(bottom.y - bottom.end) < 2 &&
        (!summary.top || Math.abs(summary.top.lastY) < 2);
    const sparse = samples.some((s, i) => i && Math.abs(s.y - samples[i - 1].y) >= s.height);
    const report = {startTime: performance.timeOrigin + start, height, layer, duration, settle,
        complete, sparse, summary, samples};
    if (trace) {
        if (!recording) throw Error('Surface capture unavailable');
        delete recording.metadata.url;
        report.trace = recording;
        report.traceComplete = !!recording.events.length && !!recording.observations.length
            && Number.isFinite(recording.startedAt) && recording.startedAt <= start + samples[0].sampledMs
            && recording.endedAt >= start + samples.at(-1).sampledMs
            && !Object.values(recording.overwritten).some(Boolean)
            && !recording.admission?.dropped;
        // Use the DOM observation clock. A slow draw can finish and publish
        // between the timestamp of a refresh and our callback on that refresh.
        if (report.traceComplete) {
            const ready = new Map(), published = [];
            for (const event of recording.events) {
                if (event.event === 'tile-snapshot-ready' && event.submission != null) {
                    ready.set(event.submission, event.at);
                }
                if (event.event === 'publication' && event.phase === 'published') published.push(event.at);
            }
            // A publication before a reversal still sets the age at the turn.
            let next = 0;
            for (const sample of samples) {
                const at = start + sample.sampledMs;
                while (next < published.length && published[next] <= at) next++;
                sample.sincePublicationMs = next ? at - published[next - 1] : null;
            }
            for (const [phase, leg] of Object.entries(summary)) {
                const from = start + samples.find(s => s.phase === phase).sampledMs;
                const to = start + samples.findLast(s => s.phase === phase).sampledMs;
                let last = from, longest = 0, batches = 0, reopened = 0, tiles = 0, maxReadyWaitMs = null;
                for (const event of recording.events) {
                    if (!(event.at > from && event.at <= to)) continue;
                    if (event.event === 'publication' && event.phase === 'published') {
                        longest = Math.max(longest, event.at - last);
                        last = event.at;
                        batches++;
                    } else if (event.event === 'publication' && event.phase === 'reopened') {
                        reopened++;
                    } else if (event.event === 'tile-published') {
                        tiles++;
                        const at = ready.get(event.submission);
                        if (at != null) maxReadyWaitMs = Math.max(maxReadyWaitMs ?? 0, event.at - at);
                    }
                }
                leg.publication = {durationMs: to - from, batches, tiles, reopened,
                    longestPauseMs: Math.max(longest, to - last), maxReadyWaitMs};
            }
        }
    }
    return report;
}

if (typeof module !== 'undefined') module.exports = homeScroll;
