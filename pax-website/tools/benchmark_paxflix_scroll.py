# /// script
# requires-python = ">=3.11"
# dependencies = ["playwright>=1.55,<2", "numpy>=2,<3", "pillow>=11,<13"]
# ///
"""Film first poster exposure and a scroll reversal on the full-window Paxflix route."""
import argparse
import asyncio
import base64
import json
import time
from io import BytesIO
from itertools import pairwise
from pathlib import Path
from urllib.parse import urljoin

import numpy as np
from PIL import Image
from playwright.async_api import async_playwright

VIEW = (1280, 760)
FILM = (640, 380)
SWEEP = [513, 1026, 1539, 2052, 2564, 3077, 3590, 4103, 4310, 2564]
OFFSETS_MS = [0, 48, 96, 144, 192, 240, 288, 336, 384, 450]

# The ruler scrolls on Chrome's compositor. Reading scrollTop on the main thread
# alone cannot tell us which shelf appears in a captured frame.
SETUP = """() => {
    const outer = [...document.querySelectorAll('.scroller-container')]
        .find(e => e.scrollHeight - e.clientHeight >= 4310);
    if (!outer || outer.scrollTop !== 0) return false;
    const rails = [...outer.querySelectorAll('.scroller-container')]
        .filter(e => e.scrollWidth > e.clientWidth + 150)
        .sort((a,b) => a.getBoundingClientRect().top - b.getBoundingClientRect().top);
    const capture = document.querySelector('[data-pax-private-tiles]')?.paxCapture;
    if (rails.length < 14 || !capture) return false;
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
    return {top:clip.top, bottom:clip.bottom, rulerX:ruler.getBoundingClientRect().left,
        rails:rails.slice(0,14).map(e => {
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


async def record(url, out, entrances):
    frames = []
    async with async_playwright() as pw:
        browser = await pw.chromium.launch(channel="chrome", args=["--enable-gpu"])
        try:
            info = await (await browser.new_browser_cdp_session()).send("SystemInfo.getInfo")
            gpu = info["gpu"]["auxAttributes"]["glRenderer"]
            if any(s in gpu.lower() for s in ("swiftshader", "llvmpipe", "warp")):
                raise RuntimeError(f"Hardware rendering required. Chrome reported {gpu}")
            page = await browser.new_page(viewport=dict(zip(("width", "height"), VIEW)), device_scale_factor=2)
            await page.goto(url)
            geometry = await (await page.wait_for_function(SETUP, timeout=60000)).json_value()
            cdp = await page.context.new_cdp_session(page)

            async def on_frame(event):
                frames.append((event["metadata"]["timestamp"], event["data"]))
                await cdp.send("Page.screencastFrameAck", {"sessionId": event["sessionId"]})

            cdp.on("Page.screencastFrame", on_frame)
            await page.evaluate("scrollBenchmark.capture.start()")
            initial = await page.evaluate("""() => [...document.querySelectorAll('canvas[data-surface-generation]')]
                .map(c => ({id:c.id, generation:c.dataset.surfaceGeneration,
                            hostSignature:c.dataset.hostSignature, key:c.dataset.tileKey}))""")
            await cdp.send("Page.startScreencast", {"format":"jpeg", "quality":94, "maxWidth":FILM[0],
                                                    "maxHeight":FILM[1], "everyNthFrame":1})
            await asyncio.sleep(.14)
            origin = await page.evaluate("performance.timeOrigin")
            loop = asyncio.get_running_loop()
            start = loop.time()
            wheels = []
            prev = 0
            for y, offset in zip(SWEEP, OFFSETS_MS):
                await asyncio.sleep(max(0, start + offset / 1000 - loop.time()))
                wheels.append({"pose":y, "at":time.time_ns() / 1e6 - origin})
                await cdp.send("Input.dispatchMouseEvent", {"type":"mouseWheel", "x":28, "y":380,
                               "deltaX":0, "deltaY":y - prev})
                prev = y
            await page.wait_for_function("y => scrollBenchmark.outer.scrollTop === y", arg=prev, timeout=5000)
            await asyncio.sleep(.6)
            await cdp.send("Page.stopScreencast")
            cdp.remove_listener("Page.screencastFrame", on_frame)
            capture = await page.evaluate("scrollBenchmark.capture.stop()")
            save(out / "capture.json", capture)
            times = []
            for i, (stamp, data) in enumerate(sorted(frames)):
                times.append(stamp * 1000 - origin)
                (out / "frames" / f"{i}.jpg").write_bytes(base64.b64decode(data))
            run = {"url":url, "cardEntrances":entrances, "chrome":browser.version, "gpu":gpu, "geometry":geometry,
                   "wheels":wheels, "frameTimes":times, "initialSurfaces":initial}
            save(out / "run.json", run)

            # Visit settled poses only after the timed run to avoid warming its resources.
            for pose in sorted({0, *SWEEP}):
                await page.evaluate("y => scrollBenchmark.outer.scrollTop = y", pose)
                await page.wait_for_function("y => scrollBenchmark.outer.scrollTop === y", arg=pose)
                await asyncio.sleep(1.2)
                path = out / "references" / f"{pose}.jpg"
                earlier = image(BytesIO(await page.screenshot(type="jpeg", quality=94, scale="css")))
                await asyncio.sleep(.2)
                await page.screenshot(path=path, quality=94, scale="css")
                reference = image(path)
                if not all(matches(earlier[roi], reference[roi]) for _, roi in crops(geometry, pose)):
                    raise ValueError(f"Unsettled poster reference at scroll position {pose}")
        finally:
            await browser.close()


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


def matches(sample, reference):
    a = reference - reference.mean(axis=(0, 1))
    b = sample - sample.mean(axis=(0, 1))
    variance = np.mean(a*a)
    if variance < 8 or np.mean((a - a.mean(axis=1, keepdims=True))**2) < 8:
        raise ValueError("Settled artwork crop lacks detail. Inspect references before comparing runs.")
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


def analyze(out):
    run = json.loads((out / "run.json").read_text())
    capture = json.loads((out / "capture.json").read_text())
    if any(capture["overwritten"].values()):
        raise ValueError("Surface trace overflowed")
    geo = run["geometry"]
    refs = {pose:image(out / "references" / f"{pose}.jpg") for pose in {0, *SWEEP}}
    areas = {}
    for pose, reference in refs.items():
        areas[pose] = {}
        for shelf, roi in crops(geo, pose):
            height, width = reference[roi].shape[:2]
            areas[pose].setdefault(shelf, []).append(height * width)
    x = int(geo["rulerX"]/2) + 3
    band = np.s_[int(geo["top"]/2)+20:int(geo["bottom"]/2)-20, x:x+4]
    patterns = {p:im[band].mean(axis=(1, 2)) for p, im in refs.items()}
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
            shelves.setdefault(shelf, []).append(matches(im[roi], refs[pose][roi]))
        film.append(dict(at=at, pose=pose, shelves=shelves))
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
    args = parser.parse_args()
    if args.rescore:
        if args.site or args.output or args.card_entrances:
            parser.error("--rescore takes only the saved run directory")
        analyze(args.rescore)
        return
    if not args.site or not args.output:
        parser.error("recording requires a site URL and --output")
    args.output.mkdir(parents=True, exist_ok=False)
    for name in ("frames", "references"):
        (args.output / name).mkdir()
    await record(urljoin(args.site.rstrip("/")+"/", "paxflix/?pax_surface_trace=1"), args.output, args.card_entrances or "unknown")
    analyze(args.output)


if __name__ == "__main__":
    asyncio.run(main())
