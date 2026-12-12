# /// script
# requires-python = ">=3.11"
# dependencies = ["playwright>=1.55,<2", "numpy>=2,<3", "pillow>=11,<13"]
# ///
"""Film first poster exposure and a scroll reversal on the full-window Paxflix route."""
import argparse
import asyncio
import base64
import hashlib
import json
import shutil
import time
from io import BytesIO
from itertools import pairwise
from math import ceil, floor
from pathlib import Path
from urllib.parse import urljoin

import numpy as np
from PIL import Image
from playwright.async_api import async_playwright

from scroll_benchmark_chrome import ChromeClockTrace, benchmark_tab

VIEW = (1280, 760)
FILM = (640, 380)
SWEEP = [513, 1026, 1539, 2052, 2564, 3077, 3590, 4103, 4310, 2564]
OFFSETS_MS = [0, 48, 96, 144, 192, 240, 288, 336, 384, 450]
COMPOUND_INTERVAL_MS = 36

# The ruler scrolls on Chrome's compositor. Reading scrollTop on the main thread
# alone cannot tell us which shelf appears in a captured frame.
SETUP = """minimumShelves => {
    const outer = [...document.querySelectorAll('.scroller-container')]
        .find(e => e.scrollHeight - e.clientHeight >= 4310);
    if (!outer || outer.scrollTop !== 0) return false;
    const rails = [...outer.querySelectorAll('.scroller-container')]
        .filter(e => e.scrollWidth > e.clientWidth + 150)
        .sort((a,b) => a.getBoundingClientRect().top - b.getBoundingClientRect().top);
    const capture = document.querySelector('[data-pax-private-tiles]')?.paxCapture;
    if (rails.length < minimumShelves || !capture || rails.some(e => !e.querySelector('[data-role=scroller-canvas-host]'))) return false;
    const clip = outer.getBoundingClientRect();
    const ruler = document.createElement('canvas');
    ruler.width = 20;
    ruler.height = outer.scrollHeight;
    ruler.setAttribute('aria-hidden', 'true');
    Object.assign(ruler.style, {position:'absolute', top:'0', left:'0', pointerEvents:'none',
        width:'20px', height:ruler.height+'px', zIndex:'2147483647', overflowAnchor:'none'});
    const ctx = ruler.getContext('2d');
    let seed = 149;
    for (let y = 0; y < ruler.height; y += 8) {
        seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
        const c = [20, 91, 165, 240][seed >>> 30];
        ctx.fillStyle = 'rgb('+[c,c,c].join(',')+')';
        ctx.fillRect(0,y,20,8);
    }
    outer.append(ruler);
    window.scrollBenchmark = {outer, capture};
    return {top:clip.top, bottom:clip.bottom, maxScroll:outer.scrollHeight - outer.clientHeight,
        rulerX:ruler.getBoundingClientRect().left, rulerTop:ruler.getBoundingClientRect().top,
        rails:rails.map(e => {
            const box = e.getBoundingClientRect();
            const host = e.querySelector('[data-role=scroller-canvas-host]');
            // Mirrors movie_shelf.pax's ten-card rail and 16px gaps.
            const width = (e.clientHeight - 36) / .75;
            const gutter = (e.scrollWidth - (width + 16) * 10 + 16) / 2;
            return {owner:host.dataset.scrollerId, top:box.top, height:e.clientHeight,
                    x:box.left + gutter, width};
        })};
}"""


def save(path, data):
    path.write_text(json.dumps(data, separators=(",", ":"), allow_nan=False))


def reference_inputs():
    # Hash authored shelf content separately so engine-only builds can share references.
    website = Path(__file__).resolve().parents[1]
    project = website.parent / "examples" / "paxflix"
    files = [website / "src/paxflix_page.pax", project / "catalog.json",
             *project.joinpath("src").glob("*"), *project.joinpath("assets/thumbs").glob("*")]
    digest = hashlib.sha256()
    for path in sorted(files):
        if path.is_file():
            digest.update(str(path.relative_to(website.parent)).encode() + b"\0")
            digest.update(hashlib.sha256(path.read_bytes()).digest())
    return digest.hexdigest()


def reference_settings(geometry, entrances, chrome, gpu, inputs):
    # Surface owners identify one runtime instance. Positions identify its screenshot crops.
    rails = [{k:v for k, v in rail.items() if k != "owner"} for rail in geometry["rails"]]
    return {"version":2, "viewport":list(VIEW), "film":list(FILM), "dpr":2,
            "cardEntrances":entrances, "chrome":chrome, "gpu":gpu, "inputs":inputs,
            "geometry":{**geometry, "rails":rails}}


def reference_poses(geo):
    """Choose one settled view covering each shelf's entire scoreable interior."""
    poses = {}
    for shelf, rail in enumerate(geo["rails"], 1):
        # Use the same inner bounds as crops(). At either scroll limit only the
        # portion reachable within the viewport needs a reference.
        first = max(0, ceil(rail["top"] + rail["height"] - 86 - (geo["bottom"] - 6)))
        last = min(geo["maxScroll"], floor(rail["top"] + 12 - (geo["top"] + 6)))
        first = min(first, geo["maxScroll"])
        last = max(last, 0)
        if first > last:
            raise ValueError(f"Shelf {shelf} does not fit in a reference view")
        # Pick the furthest usable pose and share it with following shelves when possible.
        pose = next((p for p in poses if first <= p <= last), last)
        poses.setdefault(pose, []).append(shelf)
    return poses


async def capture_references(page, root, settings):
    geo = settings["geometry"]
    poses = reference_poses(geo)
    for pose, shelves in poses.items():
        await page.evaluate("y => scrollBenchmark.outer.scrollTop = y", pose)
        await page.wait_for_function("y => scrollBenchmark.outer.scrollTop === y", arg=pose)
        await asyncio.sleep(1.2)
        earlier = image(BytesIO(await page.screenshot(type="jpeg", quality=94, scale="css")))
        await asyncio.sleep(.2)
        path = root / f"{pose}.jpg"
        await page.screenshot(path=path, type="jpeg", quality=94, scale="css")
        settled = image(path)
        rois = [roi for shelf, roi in crops(geo, pose) if shelf in shelves]
        if len(rois) != 4 * len(shelves) or not all(matches(earlier[roi], settled[roi]) for roi in rois):
            raise ValueError(f"Unsettled or incompletely sampled reference for shelves {shelves}")
    # A partial capture cannot be reused.
    save(root / "atlas.json", {"settings":settings, "shelvesByPose":poses})


def gesture_steps(gesture, geometry):
    if gesture == "sweep":
        return [(p, t, "forward" if i < len(SWEEP) - 1 else "return")
                for i, (p, t) in enumerate(zip(SWEEP, OFFSETS_MS))]
    height = geometry["bottom"] - geometry["top"]
    unit = max(1, floor(height * .02))
    steps = []
    pose = 0
    phases = [("slow", [1] * 20), ("medium", [3] * 9), ("fast", [10] * 5),
              ("very-fast", [48] * 22)]
    glide = [36, 24, 12, 6, 3, 2, 2, 3, 6, 12, 24, 36]
    for cycle in (1, 2):
        for direction, sign in (("back", -1), ("forward", 1)):
            leg = f"{direction}-{cycle}"
            phases.extend([(f"{leg}-vfast-in", [48 * sign] * 8),
                           (f"{leg}-glide", [d * sign for d in glide]),
                           (f"{leg}-vfast-out", [48 * sign] * 9)])
    for phase, strides in phases:
        for stride in strides:
            pose += stride * unit
            steps.append((pose, len(steps) * COMPOUND_INTERVAL_MS, phase))
    if any(p <= 0 or p >= geometry["maxScroll"] for p, _, _ in steps):
        raise ValueError("The compound gesture needs more scroll range to reverse before the bottom")
    return steps


async def record(url, out, entrances, references, gesture="sweep", cadence="120"):
    require_120 = cadence == "120"
    frames = []
    inputs = reference_inputs()
    if references:
        # Keep each film self-contained so --rescore also works after moving it.
        saved = json.loads((references / "atlas.json").read_text())
        for pose in saved["shelvesByPose"]:
            filename = f"{int(pose)}.jpg"
            shutil.copyfile(references / filename, out / "references" / filename)
        shutil.copyfile(references / "atlas.json", out / "references/atlas.json")
    async with async_playwright() as pw:
        async with benchmark_tab(pw, VIEW, require_120) as (browser, page, mode):
            browser_cdp = await browser.new_browser_cdp_session()
            info = await browser_cdp.send("SystemInfo.getInfo")
            processes = (await browser_cdp.send("SystemInfo.getProcessInfo"))["processInfo"]
            browser_pid = next(p["id"] for p in processes if p["type"] == "browser")
            gpu = info["gpu"]["auxAttributes"]["glRenderer"]
            if not gpu or any(s in gpu.lower() for s in ("swiftshader", "llvmpipe", "warp")):
                raise RuntimeError(f"Hardware rendering required. Chrome reported {gpu}")
            # Loader and application mounts can each create a fixed trace panel.
            # Cover late mounts and child documents while retaining their trace APIs.
            await page.add_init_script("""document.addEventListener('DOMContentLoaded', () => {
                const style = document.createElement('style');
                style.textContent = '[data-pax-surface-inspector] { display: none !important; }';
                document.head.append(style);
            }, {once: true})""")
            await page.goto(url)
            minimum_shelves = 42 if gesture == "compound" else 14
            geometry = await (await page.wait_for_function(SETUP, arg=minimum_shelves, timeout=60000)).json_value()
            steps = gesture_steps(gesture, geometry)
            panels = []
            for frame in page.frames:
                panels.extend(await frame.locator('[data-pax-surface-inspector]').evaluate_all(
                    "els => els.map(e => ({display:getComputedStyle(e).display, boxes:e.getClientRects().length}))"))
            if any(p["boxes"] for p in panels):
                raise ValueError(f"Trace inspector still covers the viewport: {panels}")
            settings = reference_settings(geometry, entrances, browser.version, gpu, inputs)
            if mode != "headless":
                settings["chromeMode"] = mode
            if references and saved["settings"] != settings:
                raise ValueError("Reference settings or shelf inputs changed. Record a fresh reference set.")
            cdp = await page.context.new_cdp_session(page)

            async def on_frame(event):
                frames.append((event["metadata"]["timestamp"], event["data"]))
                await cdp.send("Page.screencastFrameAck", {"sessionId": event["sessionId"]})

            cdp.on("Page.screencastFrame", on_frame)
            await page.evaluate("scrollBenchmark.capture.start()")
            initial = await page.evaluate("""() => [...document.querySelectorAll('canvas[data-surface-generation]')]
                .map(c => ({id:c.id, generation:c.dataset.surfaceGeneration,
                            hostSignature:c.dataset.hostSignature, key:c.dataset.tileKey}))""")
            clock = ChromeClockTrace(browser_cdp)
            await clock.start()
            await cdp.send("Page.startScreencast", {"format":"jpeg", "quality":94, "maxWidth":FILM[0],
                                                    "maxHeight":FILM[1], "everyNthFrame":1})
            await asyncio.sleep(.14)
            origin = await page.evaluate("performance.timeOrigin")
            loop = asyncio.get_running_loop()
            await page.evaluate("performance.mark('paxflix-wheel-start')")
            start = loop.time()
            wheels = []
            prev = 0
            for y, offset, phase in steps:
                await asyncio.sleep(max(0, start + offset / 1000 - loop.time()))
                wheels.append({"pose":y, "phase":phase, "at":time.time_ns() / 1e6 - origin})
                await cdp.send("Input.dispatchMouseEvent", {"type":"mouseWheel", "x":28, "y":380,
                               "deltaX":0, "deltaY":y - prev})
                prev = y
            await page.wait_for_function("y => scrollBenchmark.outer.scrollTop === y", arg=prev, timeout=5000)
            await page.evaluate("performance.mark('paxflix-wheel-end')")
            await asyncio.sleep(.6)
            await cdp.send("Page.stopScreencast")
            cdp.remove_listener("Page.screencastFrame", on_frame)
            capture = await page.evaluate("scrollBenchmark.capture.stop()")
            cadence_result = await clock.stop()
            save(out / "capture.json", capture)
            times = []
            for i, (stamp, data) in enumerate(sorted(frames)):
                times.append(stamp * 1000 - origin)
                (out / "frames" / f"{i}.jpg").write_bytes(base64.b64decode(data))
            run = {"url":url, "gesture":gesture, "cardEntrances":entrances, "chrome":browser.version, "headless":mode == "headless",
                   "chromeMode":mode, "browserPid":browser_pid, "requestedCadence":cadence, "cadence":cadence_result,
                   "gpu":gpu, "geometry":geometry, "tracePanelsAtStart":panels,
                   "wheels":wheels, "frameTimes":times, "initialSurfaces":initial}
            save(out / "run.json", run)

            if require_120 and not cadence_result["verified120Hz"]:
                raise ValueError(f"120 Hz unverified during the gesture: {cadence_result}. See run.json.")
            if not references:
                # Prepare references after the filmed gesture, on its already-warm page.
                await capture_references(page, out / "references", settings)


def image(path):
    with Image.open(path) as im:
        return np.asarray(im.convert("RGB").resize(FILM, Image.Resampling.LANCZOS), dtype=np.float32)


def crops(geometry, pose):
    for shelf, rail in enumerate(geometry["rails"], 1):
        y = rail["top"] - pose
        lo = max(y + 12, geometry["top"] + 6)
        hi = min(y + rail["height"] - 86, geometry["bottom"] - 6)
        if hi - lo < 26:
            continue
        for col in range(4):
            w = rail["width"]
            x = rail["x"] + col * (w + 16)
            yield shelf, np.s_[int(lo/2):int(hi/2), int((x+.15*w)/2):int((x+.85*w)/2)]


def ruler_pattern(geo, pose):
    # Render the same 8-CSS-pixel stripes as SETUP, including the offset of the
    # visible ruler in the viewport. The recorded CDP timestamp cannot determine pose.
    rows = np.arange(VIEW[1]) + .5 + pose - geo["rulerTop"]
    indices = np.maximum(0, np.floor(rows / 8).astype(int))
    seed = 149
    levels = []
    for _ in range(indices.max() + 1):
        seed = (seed * 1664525 + 1013904223) & 0xffffffff
        levels.append((20, 91, 165, 240)[seed >> 30])
    strip = Image.fromarray(np.asarray(levels, dtype=np.uint8)[indices, None])
    return np.asarray(strip.resize((1, FILM[1]), Image.Resampling.LANCZOS))[:, 0]


def load_references(root, geo, poses, band):
    manifest = root / "atlas.json"
    if not manifest.exists():
        refs = {p:image(root / f"{p}.jpg") for p in poses}
        return ({p:im[band].mean(axis=(1, 2)) for p, im in refs.items()},
                lambda pose, shelf, roi: refs[pose][roi])

    atlas = json.loads(manifest.read_text())
    expected = {str(p):s for p, s in reference_poses(geo).items()}
    if atlas["shelvesByPose"] != expected:
        raise ValueError("Reference shelf coverage differs from the filmed layout")
    sources = {}
    for position, shelves in expected.items():
        position = int(position)
        path = root / f"{position}.jpg"
        # A recorded ruler is an independent check on the synthesized pose patterns.
        stripe = image(path)[band].mean(axis=(1, 2))
        if np.abs(stripe - ruler_pattern(geo, position)[band[0]]).mean() >= 15:
            raise ValueError(f"Reference ruler does not match settled pose {position}")
        with Image.open(path) as im:
            if im.size != VIEW:
                raise ValueError(f"Unexpected reference size at {path}")
            settled = im.convert("RGB")
        for shelf in shelves:
            sources[shelf] = position, settled

    def reference_crop(pose, shelf, roi):
        position, settled = sources[shelf]
        y, x = roi
        # Translate at CSS resolution before downsampling so odd-pixel moves
        # retain their half-pixel phase in the film.
        shift = pose - position
        left, right, _ = x.indices(FILM[0])
        box = (2*left, 2*y.start + shift, 2*right, 2*y.stop + shift)
        return np.asarray(settled.resize((right-left, y.stop-y.start),
                                         Image.Resampling.LANCZOS, box=box), dtype=np.float32)

    return {p:ruler_pattern(geo, p)[band[0]] for p in poses}, reference_crop


class IndistinctReference(ValueError):
    """The visible portion of a reference has too little texture to score."""


def matches(sample, reference):
    a = reference - reference.mean(axis=(0, 1))
    b = sample - sample.mean(axis=(0, 1))
    variance = np.mean(a*a)
    if variance < 8 or np.mean((a - a.mean(axis=1, keepdims=True))**2) < 8:
        raise IndistinctReference("Settled artwork crop lacks detail. Inspect references before comparing runs.")
    covariance = np.mean(a*b)
    return bool(covariance > .80 * np.sqrt(variance * np.mean(b*b)) and covariance > .30 * variance)


def tile_receipts(run, capture):
    owners = {r["owner"]:i for i, r in enumerate(run["geometry"]["rails"], 1)}
    by_lease = {}
    pairs = {}
    preexisting = []

    def install(surfaces):
        for s in surfaces:
            host = (s.get("hostSignature") or "").removeprefix("scroller:")
            if s.get("key") == "0:0" and host in owners:
                by_lease[s["id"], str(s["generation"])] = owners[host]

    install(run["initialSurfaces"])
    for e in capture["events"]:
        kind = e["event"]
        if kind == "installed":
            install(e["surfaces"])
        elif kind in ("tile-submitted", "tile-published"):
            lease = e["id"], str(e["generation"])
            if lease not in by_lease:
                continue
            key = *lease, e["contentRevision"], e.get("submission")
            identity = dict(shelf=by_lease[lease], id=key[0], generation=key[1],
                            contentRevision=key[2], submission=key[3])
            if key[3] is None:
                # A pre-recording submission has no serial. Preserve individual publications.
                preexisting.append({**identity, "published":e["at"]})
                continue
            pair = pairs.setdefault(key, identity)
            pair[kind.removeprefix("tile-")] = e["at"]
    return preexisting + list(pairs.values())


def measure_exposures(parts):
    exposures = []
    seen_forward = set()
    for direction, frames in parts.items():
        for shelf in sorted({s for f in frames for s in f["shelves"]}):
            views = [f for f in frames if shelf in f["shelves"]]
            first = views[0]
            entry = first["shelves"][shelf]
            complete = next((f["at"] for f in views if all(f["shelves"][shelf])), None)
            posters = []
            for col, visible in enumerate(entry):
                seen = next((f for f in views if f["shelves"][shelf][col]), None)
                poster = dict(column=col+1, onEntry=visible,
                              firstRecognizableMs=round(seen["at"] - first["at"], 1) if seen else None)
                if direction == "forward" and seen:
                    seen_forward.add((shelf, col))
                if direction == "return":
                    poster["seenForward"] = (shelf, col) in seen_forward
                posters.append(poster)
            exposures.append(dict(direction=direction, shelf=shelf, at=first["at"],
                                  firstCount=sum(entry), allFourAt=complete, posters=posters,
                                  everCount=sum(p["firstRecognizableMs"] is not None for p in posters)))
    return exposures


def measure_missing(frames, areas):
    # Hold a sampled pose until its successor. A final frame has no measured duration.
    poster_ms = missing_poster_ms = area_ms = missing_area_ms = 0
    for frame, following in pairwise(frames):
        if frame["pose"] == 0:
            continue
        duration = following["at"] - frame["at"]
        for shelf, bits in frame["shelves"].items():
            for present, area in zip(bits, areas[frame["pose"]][shelf], strict=True):
                poster_ms += duration
                area_ms += area * duration
                if not present:
                    missing_poster_ms += duration
                    missing_area_ms += area * duration
    return {
        "posterPercent": round(100 * missing_poster_ms / poster_ms, 1) if poster_ms else None,
        "areaPercent": round(100 * missing_area_ms / area_ms, 1) if area_ms else None,
    }


def label_steps(film, steps):
    # A position may occur in both directions. Only assign the visit if both
    # the earliest and latest ordered alignment of the whole film agree.
    by_pose = {}
    for i, step in enumerate(steps):
        by_pose.setdefault(step["pose"], []).append(i)
    decoded = [i for i, f in enumerate(film) if f["pose"] is not None]
    earliest = {}
    low, high = 0, len(steps) - 1
    for i in decoded:
        low = next((s for s in by_pose[film[i]["pose"]] if s >= low), len(steps))
        if low == len(steps):
            return
        earliest[i] = low
    for i in reversed(decoded):
        high = next(s for s in reversed(by_pose[film[i]["pose"]]) if s <= high)
        if high == earliest[i]:
            film[i]["step"] = high
            film[i]["phase"] = steps[high]["phase"]


def compound_report(run, capture, film, areas):
    steps = [{"pose":0, "phase":"initial"}, *run["wheels"]]
    label_steps(film, steps)
    observed = [(i, f) for i, f in enumerate(film) if "step" in f]
    geo = run["geometry"]
    visits = []
    for shelf, rail in enumerate(geo["rails"], 1):
        start = None
        previous_end = None
        for i in range(len(steps) + 1):
            visible = i < len(steps) and shelf in areas[steps[i]["pose"]]
            if visible and start is None:
                start = i
            if visible or start is None:
                continue
            views = [(n, f) for n, f in observed if start <= f["step"] < i]
            first_n, first = views[0] if views else (None, None)
            entry_covered = first is not None and first["step"] == start and (
                (start == 0 and first_n == 0) or (first_n > 0
                 and film[first_n - 1].get("step") == start - 1
                 and first["at"] - film[first_n - 1]["at"] <= 2 * COMPOUND_INTERVAL_MS))
            visit = {"shelf":shelf, "phase":steps[start]["phase"], "entryStep":start,
                     "entryPose":steps[start]["pose"], "entryCovered":entry_covered,
                     "firstSampleFrame":first_n, "onEntry":first["shelves"][shelf] if entry_covered else None}
            if previous_end is not None:
                # The tile must have left the viewport, including its clipped edges.
                prior = [(n, f) for n, f in observed if f["step"] < start]
                last_outside = max((n for n, f in prior if f["step"] >= previous_end and (
                                    rail["top"] - f["pose"] >= geo["bottom"] or
                                    rail["top"] + rail["height"] - f["pose"] <= geo["top"])), default=-1)
                visit["seenBeforeExit"] = [any(n < last_outside and shelf in f["shelves"] and f["shelves"][shelf][c]
                                               for n, f in prior) for c in range(4)]
            visits.append(visit)
            previous_end = i
            start = None

    phases = {}
    for phase in dict.fromkeys(w["phase"] for w in run["wheels"]):
        frames = [f for _, f in observed if f["phase"] == phase]
        sampled = {f["step"] for f in frames}
        speed = None
        if len(sampled) >= 2:
            first = frames[0]
            last = next(f for f in frames if f["step"] == frames[-1]["step"])
            elapsed = last["at"] - first["at"]
            if elapsed > 0:
                speed = round((last["pose"] - first["pose"]) * 1000 / elapsed
                              / (geo["bottom"] - geo["top"]), 2)
        entries = [v for v in visits if v["phase"] == phase]
        missing = [n for n, f in observed if f["phase"] == phase
                   and any(False in bits for bits in f["shelves"].values())]
        phases[phase] = {"viewportHeightsPerSecond":speed, "sampledSteps":len(sampled),
                         "plannedSteps":sum(s["phase"] == phase for s in steps),
                         "coveredEntries":sum(v["entryCovered"] for v in entries),
                         "plannedEntries":len(entries), "firstMismatchFrame":missing[0] if missing else None,
                         "sampledFramesWithMismatch":len(missing)}

    reversals = []
    for turn in range(1, len(steps) - 1):
        incoming = steps[turn]["pose"] - steps[turn-1]["pose"]
        outgoing = steps[turn+1]["pose"] - steps[turn]["pose"]
        if incoming * outgoing >= 0:
            continue
        reverse = next(((i, f) for i, f in observed if f["step"] == turn + 1), None)
        covered = bool(reverse and reverse[0] > 0 and film[reverse[0]-1].get("step") == turn
                       and reverse[1]["at"] - film[reverse[0]-1]["at"] <= 2 * COMPOUND_INTERVAL_MS)
        reversals.append({"turnStep":turn, "pose":steps[turn]["pose"], "incomingDelta":incoming,
                          "outgoingDelta":outgoing, "covered":covered,
                          "firstReverseFrame":reverse[0] if reverse else None})
    reversal_covered = bool(reversals) and all(t["covered"] for t in reversals)
    receipts = tile_receipts(run, capture)
    unscored = sum(bits.count(None) for f in film for bits in f["shelves"].values())
    trace_complete = not any(capture["overwritten"].values()) and any(
        "submitted" in r and "published" in r for r in receipts)
    complete = (len(observed) == len(film) and reversal_covered and trace_complete and not unscored
                and all(v["entryCovered"] for v in visits)
                and all(p["sampledSteps"] == p["plannedSteps"] and p["viewportHeightsPerSecond"] is not None
                        for p in phases.values()))
    return {"gesture":"compound", "status":"complete" if complete else "incomplete",
            "cardEntrances":run["cardEntrances"], "coverage":{"sampledFrames":len(film),
            "decodedFrames":sum(f["pose"] is not None for f in film), "attributedFrames":len(observed),
            "reversalCovered":reversal_covered, "reversals":reversals,
            "firstReverseFrame":reversals[0]["firstReverseFrame"] if reversals else None,
            "traceComplete":trace_complete, "unscoredPosterCrops":unscored},
            "phases":phases, "visits":visits, "tileReceipts":receipts}


def analyze(out):
    run = json.loads((out / "run.json").read_text())
    capture = json.loads((out / "capture.json").read_text())
    compound = run.get("gesture") == "compound"
    if not compound and any(capture["overwritten"].values()):
        raise ValueError("Surface trace overflowed")
    geo = run["geometry"]
    x = int(geo["rulerX"]/2) + 3
    band = np.s_[int(geo["top"]/2)+20:int(geo["bottom"]/2)-20, x:x+4]
    poses = {0, *(w["pose"] for w in run["wheels"])}
    patterns, reference_crop = load_references(out / "references", geo, poses, band)
    areas = {}
    for pose in poses:
        areas[pose] = {}
        for shelf, roi in crops(geo, pose):
            y, x = roi
            width = len(range(*x.indices(FILM[0])))
            height = y.stop - y.start
            areas[pose].setdefault(shelf, []).append(height * width)
    film = []
    sequence = []
    for i, at in enumerate(run["frameTimes"]):
        im = image(out / "frames" / f"{i}.jpg")
        stripe = im[band].mean(axis=(1, 2))
        errors = sorted((float(np.abs(stripe - pattern).mean()), p) for p, pattern in patterns.items())
        error, pose = errors[0]
        if error >= 15 or errors[1][0] <= max(3, 3*error):
            film.append(dict(at=at, pose=None, shelves={}))
            continue
        if not sequence or sequence[-1] != pose:
            sequence.append(pose)
        shelves = {}
        for shelf, roi in crops(geo, pose):
            try:
                recognizable = matches(im[roi], reference_crop(pose, shelf, roi))
            except IndistinctReference:
                if not compound:
                    raise
                recognizable = None
            shelves.setdefault(shelf, []).append(recognizable)
        film.append(dict(at=at, pose=pose, shelves=shelves))
    if compound:
        report = compound_report(run, capture, film, areas)
        save(out / "film.json", film)
        save(out / "report.json", report)
        print(json.dumps({k:report[k] for k in ("status", "coverage", "phases")}, indent=2))
        if report["status"] == "incomplete":
            raise ValueError("Incomplete compound capture. See per-visit coverage and observed frames in report.json.")
        return
    save(out / "film.json", film)
    # A falling ruler pose identifies the filmed reversal even when frames are unreadable.
    decoded = [(i, f["pose"]) for i, f in enumerate(film) if f["pose"] is not None]
    returning = next((i for (_, a), (i, b) in pairwise(decoded) if b < a), len(film))
    parts = {"forward": film[:returning], "return": film[returning:]}
    coverage = {"decodedFrames":len(decoded), "sampledFrames":len(film)}
    for direction, poses in (("forward", [0, *SWEEP[:-1]]), ("return", SWEEP[-1:])):
        first_pose = {}
        for pose in poses:
            for shelf in areas[pose]:
                first_pose.setdefault(shelf, pose)
        observed = {f["pose"] for f in parts[direction]}
        coverage[direction] = {"sampledShelfEntries":sum(p in observed for p in first_pose.values()),
                               "expectedShelfEntries":len(first_pose)}
    report = {"cardEntrances":run.get("cardEntrances", "unknown"), "coverage":coverage}
    if sequence != [0, *SWEEP] or len(decoded) != len(film):
        save(out / "report.json", {**report, "status":"incomplete", "observedPoses":sequence})
        raise ValueError(f"Incomplete film. Observed poses {sequence}. See report.json for coverage.")
    receipts = tile_receipts(run, capture)
    if not any("published" in r and "submitted" in r for r in receipts):
        raise ValueError("No shelf publication could be matched to an exact submission")

    exposures = measure_exposures(parts)
    for receipt in receipts:
        # Keep both visits to a returning shelf. Negative values precede filmed exposure.
        receipt["relativeToExposureMs"] = {
            e["direction"]:{stage:round(receipt[stage] - e["at"], 1)
                            for stage in ("submitted", "published") if stage in receipt}
            for e in exposures if e["shelf"] == receipt["shelf"]
        }
    forward_missing = measure_missing(film[:returning + 1], areas)
    return_missing = measure_missing(parts["return"], areas)
    return_complete = next((f["at"] for f in film[returning:] if f["shelves"]
                            and all(all(bits) for bits in f["shelves"].values())), None)
    warm = [p for e in exposures if e["direction"] == "return" for p in e["posters"] if p["seenForward"]]
    report.update({"status":"complete",
              "missingAreaTimePercent":{"forward":forward_missing["areaPercent"],
                                        "return":return_missing["areaPercent"]},
              "previouslySeenOnReturn":{"count":len(warm), "onEntry":sum(p["onEntry"] for p in warm),
                                        "recoveredByEnd":sum(p["firstRecognizableMs"] is not None for p in warm)},
              "forwardMissingPercent":forward_missing["posterPercent"],
              "returnAllPostersMs":round(return_complete-run["wheels"][-1]["at"], 1) if return_complete else None,
              "p95SampleGapMs":round(float(np.percentile(np.diff(run["frameTimes"]), 95)), 1),
              "exposures":exposures, "tileReceipts":receipts})
    # Restrict the gap comparison to motion, excluding startup and the return hold.
    start = next(i for i, f in enumerate(film) if f["pose"] != 0)
    gaps = np.diff([f["at"] for f in film[start-1:returning+1]])
    report["motionSampleGaps"] = {"budgetMs":8.33, "intervals":len(gaps),
                                  "overBudget":int(np.count_nonzero(gaps > 1000/120)),
                                  "p95Ms":round(float(np.percentile(gaps, 95)), 1)}
    save(out / "report.json", report)
    print(f"Forward missing artwork {report['forwardMissingPercent']}% | "
          f"Return to all posters (ms) {report['returnAllPostersMs']} | "
          f"p95 sampled frame gap {report['p95SampleGapMs']} ms")
    print("Posters recognizable on entry / ever during visit (four per shelf)")
    for direction in ("forward", "return"):
        print(direction, " ".join(f"s{e['shelf']}={e['firstCount']}/{e['everCount']}" for e in exposures if e['direction']==direction))
    area = report["missingAreaTimePercent"]
    print(f"Missing visible crop area × time: forward {area['forward']}%, return {area['return']}%")
    retention = report["previouslySeenOnReturn"]
    print(f"Previously seen posters on first return frame: {retention['onEntry']}/{retention['count']}")
    print(f"Motion sample gaps over 8.33 ms: {report['motionSampleGaps']['overBudget']}/{len(gaps)}")


async def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("site", nargs="?", help="Root URL of a locally served release build")
    parser.add_argument("--output", type=Path, help="New directory for the film and report")
    parser.add_argument("--card-entrances", choices=("on", "off", "unknown"),
                        help="Label the served build's authored setting; does not change it")
    parser.add_argument("--rescore", type=Path, help="Recompute film.json and report.json in a saved run")
    parser.add_argument("--references", type=Path, help="Reuse a compatible run's references directory")
    parser.add_argument("--gesture", choices=("sweep", "compound"), help="Wheel sequence (default: sweep)")
    parser.add_argument("--cadence", choices=("120", "native"),
                        help="Require a verified 120 Hz compositor clock (default), or use native headless cadence")
    args = parser.parse_args()
    if args.rescore:
        if args.site or args.output or args.card_entrances or args.references or args.gesture or args.cadence:
            parser.error("--rescore takes only the saved run directory")
        analyze(args.rescore)
        return
    if not args.site or not args.output:
        parser.error("recording requires a site URL and --output")
    if args.references and not (args.references / "atlas.json").is_file():
        parser.error("--references requires a completed shelf reference set containing atlas.json")
    args.output.mkdir(parents=True, exist_ok=False)
    for name in ("frames", "references"):
        (args.output / name).mkdir()
    await record(urljoin(args.site.rstrip("/")+"/", "paxflix/?pax_surface_trace=1"),
                 args.output, args.card_entrances or "unknown", args.references, args.gesture or "sweep", args.cadence or "120")
    analyze(args.output)


if __name__ == "__main__":
    asyncio.run(main())
