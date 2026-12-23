// This function is also injected as-is into a Safari WebDriver session.
// Keep DOM reads together, before the next scroll request.
async function homeScroll({smoothSteps, duration, settle, reverse = false, manual = false, trace = false,
    shouldStop = () => false} = {}) {
    const smooth = smoothSteps !== undefined;
    const roundTrip = manual && reverse;
    if (smooth && (!Number.isInteger(smoothSteps) || smoothSteps < 1 || smoothSteps > 7)) {
        throw Error('Expected smoothSteps to be an integer from 1 to 7');
    }
    if (smooth && (manual || duration !== undefined)) throw Error('Smooth scrolling owns the travel timing');
    if (duration === undefined) duration = smooth ? null : 1200;
    const topSettle = settle === undefined ? (smooth ? 400 : 650) : settle;
    if (settle === undefined) settle = smooth ? 1 : 650;
    const validMs = ms => Number.isFinite(ms) && ms > 0;
    if ((!smooth && !validMs(duration)) || !validMs(settle)) throw Error('Invalid timing');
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
    const views = [];
    const start = await frame();
    const height = innerHeight;
    async function leg(phase, ms, target) {
        const begin = await frame();
        const from = scrollY;
        const step = smooth && target ? (root.scrollHeight - innerHeight) / smoothSteps : 0;
        let sent = 0, goal = from;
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
                if (r.left >= r.right || r.top >= r.bottom ||
                    r.left >= innerWidth || r.right <= 0 || r.bottom <= 0 ||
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
            views.push({tiles, width: innerWidth});
            if (smooth || roundTrip) {
                const previous = samples.at(-2);
                const sample = samples.at(-1);
                if (!Number.isFinite(sample.ms) || !Number.isFinite(sample.sampledMs) ||
                    (previous && (sample.ms <= previous.ms || sample.sampledMs < previous.sampledMs))) {
                    throw Error('Invalid scroll timestamps');
                }
                if (!Number.isFinite(end) || end <= 1 || !Number.isFinite(y)) throw Error('Invalid scroll range');
            }
            if (!target) {
                if (now - begin >= ms) break;
            } else if (smooth) {
                if (now - begin > 4750) throw Error('Smooth scroll timed out');
                if (Math.abs(y - target(end)) <= 1) {
                    if (sent !== smoothSteps) throw Error('Smooth scroll missed a waypoint');
                    break;
                }
                if (sent === smoothSteps && Math.abs(goal - y) <= 1 && Math.abs(goal - target(end)) > 1) {
                    throw Error('Smooth scroll endpoint changed after the last request');
                }
                // Let the browser advance each segment. Re-read the document
                // end when retargeting since a cold page may still be growing.
                if (!sent || (sent < smoothSteps && Math.abs(goal - y) < step * 0.12)) {
                    sent++;
                    goal = from + (target(end) - from) * sent / smoothSteps;
                    scrollTo({left: 0, top: goal, behavior: 'smooth'});
                }
            } else if (now - begin >= ms) {
                scrollTo(0, target(end));
                break;
            } else {
                // Three successive flicks, each decelerating before the next.
                const pulse = 3 * ((now - begin) / ms);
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
        await leg(roundTrip ? 'top' : 'bottom', settle);
        if (reverse && !manual) {
            await leg('return', duration, () => 0);
            await leg('top', topSettle);
        }
    } finally {
        recording = capture?.stop();
    }
    // Score the captured rectangles after the gesture. A tile can cover
    // the centerline while a side column is missing. Merge replacements
    // in top-to-bottom order between each pair of horizontal edges.
    for (const [i, {tiles, width}] of views.entries()) {
        const {height} = samples[i];
        const edges = new Set([0, width]);
        for (const r of tiles) {
            edges.add(Math.max(0, r.left));
            edges.add(Math.min(width, r.right));
        }
        const xs = [...edges].sort((a, b) => a - b);
        let missing = 0;
        for (let j = 1; j < xs.length; j++) {
            const x = xs[j - 1], dx = xs[j] - x;
            let bottom = 0;
            for (const r of tiles) {
                if (r.left > x || r.right <= x) continue;
                missing += dx * Math.max(0, r.top - bottom);
                bottom = Math.max(bottom, Math.min(height, r.bottom));
            }
            missing += dx * (height - bottom);
        }
        samples[i].missingFraction = missing / (width * height);
    }
    // A real swipe can turn between two callbacks. Keep one observation per
    // timestamp and use the turn as the shared boundary of both integrals.
    let turn, complete;
    if (roundTrip) {
        const travel = samples.filter(s => s.phase === 'manual');
        turn = travel.reduce((peak, s) => s.y > peak.y ? s : peak);
        complete = Math.abs(travel[0].y) < 2 && turn.end > 2 && Math.abs(turn.y - turn.end) < 2
            && Math.abs(travel.at(-1).y) < 2 && samples.slice(travel.length).every(s => Math.abs(s.y) < 2);
        let down = true, edge = travel[0].y;
        for (const s of travel) {
            s.phase = down ? 'first' : 'return';
            // A second excursion would mix directions in a single score.
            edge = down ? Math.max(edge, s.y) : Math.min(edge, s.y);
            if (Math.abs(s.y - edge) >= 2) complete = false;
            if (s === turn) down = false;
        }
    }
    // Coverage and publication timing must use the same phase boundaries.
    const phaseRows = new Map();
    for (const sample of samples) {
        if (!phaseRows.has(sample.phase)) phaseRows.set(sample.phase, []);
        phaseRows.get(sample.phase).push(sample);
    }
    if (turn) phaseRows.get('return')?.unshift(turn);
    const summary = {};
    for (const [phase, rows] of phaseRows) {
        const gaps = rows.filter(s => s.gaps.length);
        const intervals = rows.slice(1).map((s, i) => s.ms - rows[i].ms);
        // Integrate the fraction missing over distance so extra callbacks
        // near rest don't dilute a gap during the fastest part of a flick.
        const missing = rows.map(s => s.fullWidth.reduce((sum, [a, b]) => sum + b - a, 0) / s.height);
        let distance = 0, uncoveredDistance = 0, missingAreaDistance = 0;
        for (let i = 1; i < rows.length; i++) {
            const step = Math.abs(rows[i].y - rows[i - 1].y);
            distance += step;
            uncoveredDistance += step * (missing[i - 1] + missing[i]) / 2;
            missingAreaDistance += step * (rows[i - 1].missingFraction + rows[i].missingFraction) / 2;
        }
        summary[phase] = {
            durationMs: rows.at(-1).sampledMs - rows[0].sampledMs,
            callbacks: rows.length, maxIntervalMs: Math.max(0, ...intervals),
            emptyViewportSamples: missing.filter(m => m >= 1).length,
            fullWidthMissingFraction: distance ? uncoveredDistance / distance : null,
            missingFraction: distance ? missingAreaDistance / distance : null,
            uncovered: gaps.length, maxGapPx: Math.max(0, ...gaps.flatMap(s => s.gaps.map(([a, b]) => b - a))),
            maxFullWidthPx: Math.max(0, ...gaps.flatMap(s => s.fullWidth.map(([a, b]) => b - a))),
            lastY: rows.at(-1).y,
        };
    }
    if (!roundTrip) {
        const bottom = phaseRows.get('bottom').at(-1);
        complete = bottom.end > 0 && Math.abs(bottom.y - bottom.end) < 2 &&
            (!summary.top || Math.abs(summary.top.lastY) < 2);
    }
    const sparse = samples.some((s, i) => i && (Math.abs(s.y - samples[i - 1].y) >= s.height ||
        ((smooth || roundTrip) && s.y !== samples[i - 1].y && s.sampledMs - samples[i - 1].sampledMs >= 100)));
    const mode = smooth ? 'smooth' : manual ? 'manual' : 'timed';
    const report = {startTime: performance.timeOrigin + start, height, layer, mode, smoothSteps,
        duration, settle, topSettle, complete, sparse, summary, samples};
    if (roundTrip) report.reverse = true;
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
                const rows = phaseRows.get(phase);
                const from = start + rows[0].sampledMs;
                const to = start + rows.at(-1).sampledMs;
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
