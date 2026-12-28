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
from itertools import groupby, pairwise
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
SUSTAINED_GESTURES = ("sustained", "sustained-full", "sustained-eager")
COMPOUND_GESTURES = ("compound", "compound-coverage", *SUSTAINED_GESTURES)
COMPOUND_SHELVES = 84

# Prepare the recorder during the loader exit. Input waits for the actual
# handoff, even if the exit had already finished by the time setup ran.
OBSERVE_REVEAL = """{
    const reveal = window.scrollBenchmarkReveal = {};
    let finish;
    const done = new Promise(resolve => { finish = resolve; });
    reveal.wait = async () => {
        await done;
        if (reveal.error) throw Error(reveal.error);
    };
    const observer = new MutationObserver(records => {
        for (const {target} of records) {
            if (target.matches('.pax-loading-host > .pax-loading-overlay') && target.hidden === true) {
                reveal.overlay = target;
                reveal.hiddenAt = performance.now();
            } else if (target.matches('#mount > .pax-mount[data-pax-loading=active]')) {
                reveal.route = target;
                reveal.hiddenAt = performance.now();
            } else if (target.matches('.pax-loading-host, #mount > .pax-mount')
                    && ['failed','cancelled'].includes(target.dataset.paxLoading)) {
                reveal.error = 'Paxflix loader ' + target.dataset.paxLoading;
            } else continue;
            observer.disconnect();
            finish();
            break;
        }
    });
    observer.observe(document, {subtree:true, attributes:true, attributeFilter:['hidden','data-pax-loading']});
}"""

BEFORE_FIRST_WHEEL = """async () => {
    await window.scrollBenchmarkReveal.wait();
    const {overlay, route, hiddenAt} = window.scrollBenchmarkReveal;
    const {outer, measure} = window.scrollBenchmark;
    const ready = route
        ? route.isConnected && route === outer.closest('.pax-mount') && route.dataset.paxLoading === 'active'
        : overlay?.isConnected && overlay.parentElement === outer.closest('.pax-loading-host')
            && overlay.hidden === true && !overlay.getClientRects().length;
    if (!ready || outer.closest('[inert]') || outer.scrollTop !== 0) {
        throw Error('Expected the active Paxflix viewport at the top before input');
    }
    const live = measure(2);
    if (!live) throw Error('Missing shelf hosts before the first wheel');
    return {loaderHiddenAt:hiddenAt, measuredAt:performance.now(), live};
}"""

# All shelf hosts can exist while their cards are still being mounted.
# A split route uses the live scheduler after initial startup. Retain both
# sets of counters so archived full-app runs can still be checked.
DRAINED = """() => {
    // Queue counts can transiently reach zero during the last mount.
    // The full-window route exposes paxApp once init_web has resolved.
    if (!window.paxApp) return false;
    const counts = window.chassis?.background_counts?.();
    if (counts?.length !== 6) throw Error('Expected Pax background mount counts');
    const deferred = window.chassis.deferred_mount_counts?.() ?? [0, 0];
    if (deferred.length !== 2) throw Error('Expected Pax deferred mount counts');
    if (counts.slice(3).some(Boolean) || deferred[1]) return false;
    if (scrollBenchmark.outer.scrollTop !== 0) throw Error('Expected an unscrolled viewport');
    return {at:performance.now(), appMounted:true, counts:Array.from(counts), deferred:Array.from(deferred)};
}"""

# The ruler scrolls on Chrome's compositor. Reading scrollTop on the main thread
# alone cannot tell us which shelf appears in a captured frame.
SETUP = """({minimumShelves, visualOnly}) => {
    const reveal = window.scrollBenchmarkReveal;
    if (reveal?.error) throw Error(reveal.error);
    if (reveal && !reveal.overlay && !reveal.route && !document.querySelector(
        '.pax-loading-host[data-pax-loading=revealing], #mount > .pax-mount[data-pax-loading=revealing]')) return false;
    const outer = [...document.querySelectorAll('.scroller-container')]
        .find(e => e.scrollHeight - e.clientHeight >= 4310);
    if (!outer || outer.scrollTop !== 0) return false;
    const shelfRails = minimum => {
        const rails = [...outer.querySelectorAll('.scroller-container')]
            .filter(e => e.scrollWidth > e.clientWidth + 150)
            .sort((a,b) => a.getBoundingClientRect().top - b.getBoundingClientRect().top);
        return rails.length >= minimum && rails.every(e => e.querySelector('[data-role=scroller-canvas-host]'))
            ? rails : null;
    };
    const capture = document.querySelector('[data-pax-private-tiles]')?.paxCapture;
    const initial = shelfRails(minimumShelves);
    if (visualOnly && capture) throw Error('Unexpected Pax surface trace in visual-only run');
    if (!initial || (!visualOnly && !capture)) return false;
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
    // Measure again after a reveal run without adding another ruler or
    // scrolling back. Express all positions in the original coordinate space.
    const geometry = rails => {
        if (!outer.isConnected || ruler.parentElement !== outer) throw Error('Paxflix scroller replaced');
        const clip = outer.getBoundingClientRect(), dy = outer.scrollTop;
        const strip = ruler.getBoundingClientRect();
        return {top:clip.top, bottom:clip.bottom, maxScroll:outer.scrollHeight - outer.clientHeight,
            rulerX:strip.left, rulerTop:strip.top + dy,
            rails:rails.map(e => {
                const box = e.getBoundingClientRect();
                const host = e.querySelector('[data-role=scroller-canvas-host]');
                // Mirrors movie_shelf.pax's ten-card rail and 16px gaps.
                const width = (e.clientHeight - 36) / .75;
                const gutter = (e.scrollWidth - (width + 16) * 10 + 16) / 2;
                return {owner:host.dataset.scrollerId, top:box.top + dy, height:e.clientHeight,
                        x:box.left + gutter, width};
            })};
    };
    window.scrollBenchmark = {outer, capture, measure(minimum) {
        const rails = shelfRails(minimum);
        return rails && geometry(rails);
    }};
    return geometry(initial);
}"""


def save(path, data):
    path.write_text(json.dumps(data, separators=(",", ":"), allow_nan=False))


def reference_inputs():
    # Hash authored shelf content separately so engine-only builds can share references.
    website = Path(__file__).resolve().parents[1]
    project = website.parent / "examples" / "paxflix"
    files = [website / "src/paxflix_page.pax", website / "src/demo_page.pax",
             project / "catalog.json",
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


def require_catalog(geometry, *, archived=False):
    count = len(geometry["rails"])
    # Older films carry their own geometry and reference images. Never mix
    # those references into a fresh recording of the longer catalog.
    if count != COMPOUND_SHELVES and not (archived and count == 42):
        raise ValueError(f"Expected all {COMPOUND_SHELVES} shelves in the layout or reference atlas, got {count}")


def reveal_owners(reference, measured, *, full=False):
    """Map mounted owners to their exact atlas slots, allowing gaps during mounting."""
    expected, live = reference["rails"], measured["rails"]
    if full and len(live) != len(expected):
        raise ValueError("Reveal requires a complete final layout matching the reference atlas")
    if not full and not 2 <= len(live) < len(expected):
        raise ValueError("Reveal requires a partial set of mounted shelves before scrolling")
    if {**measured, "rails":expected} != reference:
        raise ValueError("Reveal viewport, scroll range or ruler differs from the reference layout")
    # Adding scrollTop back to a scrolled DOMRect introduces subpixel rounding.
    # Only the final vertical position undergoes this conversion.
    tolerance = .002 if full else 0
    owners = {}
    for rail in live:
        owner = rail.get("owner")
        if not owner or owner in owners.values():
            raise ValueError(f"Missing or duplicate shelf owner during reveal: {owner}")
        slots = [i for i, r in enumerate(expected) if abs(r["top"] - rail["top"]) <= tolerance
                 and all(r[k] == rail[k] for k in ("height", "x", "width"))]
        if len(slots) != 1 or slots[0] in owners:
            raise ValueError(f"Unmatched or duplicate shelf position during reveal: {rail}")
        owners[slots[0]] = owner
    if any(i not in owners and r["top"] < reference["bottom"] and r["top"] + r["height"] > reference["top"]
           for i, r in enumerate(expected)):
        raise ValueError("Missing shelf in the initial viewport during reveal")
    return owners


def verified_reveal_geometry(reference, reveal, first_wheel, *, archived=False):
    """Use only the owners measured in this run, with the verified reference coordinates."""
    require_catalog(reference, archived=archived)
    if not 0 <= reveal["loaderHiddenAt"] <= reveal["measuredAt"] <= first_wheel <= reveal["verifiedAt"]:
        raise ValueError("Invalid reveal or first wheel timing")
    setup = reveal_owners(reference, reveal["setup"])
    live = reveal_owners(reference, reveal["live"])
    final = reveal_owners(reference, reveal["final"], full=True)
    if not setup.items() <= live.items() <= final.items():
        raise ValueError("A shelf owner changed position or disappeared during reveal")
    return {**reference, "rails":[{**r, "owner":final[i]} for i, r in enumerate(reference["rails"])]}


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


def coverage_steps(geometry, steps, unit):
    """Avoid recurring Chrome screencast gaps at barely clipped shelf bottoms."""
    def shelf_sets(pose):
        visible = {i for i, rail in enumerate(geometry["rails"], 1)
                   if rail["top"] - pose < geometry["bottom"]
                   and rail["top"] + rail["height"] - pose > geometry["top"]}
        return visible, {shelf for shelf, _ in crops(geometry, pose)}

    adjusted = steps.copy()
    for i, (pose, offset, phase) in enumerate(steps):
        if not any(0 < r["top"] + r["height"] - pose - geometry["top"] <= 12 for r in geometry["rails"]):
            continue
        # Move only this absolute target. A turn, endpoint or collapsed wheel
        # would change the gesture, even if the same shelves remained visible.
        target = pose - unit
        before = steps[i-1][0] if i else 0
        after = steps[i+1][0] if i+1 < len(steps) else pose
        if not (before < target < pose < after or after < target < pose < before):
            raise ValueError(f"Coverage adjustment would change the wheel sequence at step {i+1}")
        if shelf_sets(pose) != shelf_sets(target):
            raise ValueError(f"Coverage adjustment would change visible or scoreable shelves at step {i+1}")
        adjusted[i] = (target, offset, phase)
    return adjusted


def gesture_phases(gesture):
    if gesture == "sustained-eager":
        # Start at speed, before the usual ramp can hide cold mounting work.
        # Keep phase names unique so a rescore can check each burst separately.
        return [(f"{leg}-{burst}-{phase}", [sign * stride] * count)
                for leg, sign, repeats in (("down", 1, 3), ("back", -1, 2), ("forward", 1, 2))
                for burst in range(1, repeats + 1)
                for phase, stride, count in (("fast", 18, 10), ("ease", 9, 10), ("glide", 3, 6))]

    # Keep the original route for comparisons. On the full route, split the
    # additional travel evenly around each glide so the upper turn stays put.
    extra = 13 if gesture == "sustained-full" else 0
    phases = [("slow", [1] * 20), ("medium", [3] * 9), ("fast", [10] * 5),
              ("very-fast", [48] * (22 + 2 * extra))]
    glide = [36, 24, 12, 6, 3, 2, 2, 3, 6, 12, 24, 36]
    for cycle in (1, 2):
        for direction, sign in (("back", -1), ("forward", 1)):
            leg = f"{direction}-{cycle}"
            phases.extend([(f"{leg}-vfast-in", [48 * sign] * (8 + extra)),
                           (f"{leg}-glide", [d * sign for d in glide]),
                           (f"{leg}-vfast-out", [48 * sign] * (9 + extra))])
    return phases


def gesture_steps(gesture, geometry):
    if gesture == "sweep":
        return [(p, t, "forward" if i < len(SWEEP) - 1 else "return")
                for i, (p, t) in enumerate(zip(SWEEP, OFFSETS_MS))]
    height = geometry["bottom"] - geometry["top"]
    unit = max(1, floor(height * .02))
    steps = []
    pose = 0
    for phase, strides in gesture_phases(gesture):
        for stride in strides:
            pose += stride * unit
            steps.append((pose, len(steps) * COMPOUND_INTERVAL_MS, phase))
    if any(p <= 0 or p >= geometry["maxScroll"] for p, _, _ in steps):
        raise ValueError("The compound gesture needs more scroll range to reverse before the bottom")
    if gesture == "sustained-full":
        require_catalog(geometry)
        if not any(s == COMPOUND_SHELVES for s, _ in crops(geometry, pose)):
            raise ValueError("The full gesture must reach the final shelf before reversing")
    if gesture == "compound-coverage":
        return coverage_steps(geometry, steps, unit)
    return steps


def sustained_inputs(steps):
    """Replace each phase with one Chrome gesture of the same nominal speed and distance."""
    previous = 0
    for phase, group in groupby(steps, key=lambda step: step[2]):
        targets = list(group)
        pose = targets[-1][0]
        delta = pose - previous
        speed = round(1000 * abs(delta) / (COMPOUND_INTERVAL_MS * len(targets)))
        yield dict(phase=phase, pose=pose, delta=delta, speed=speed)
        previous = pose


async def mark_wheel_start(page):
    # Python dispatches and CDP screencast frames use wall time. Resample its
    # offset from the page clock together with the gesture mark, since the
    # wall clock can shift after navigation while performance.now() advances.
    wall, started = await page.evaluate(
        "() => [Date.now(), performance.mark('paxflix-wheel-start').startTime]")
    return wall - started


async def position_pointer(page, mode, geometry):
    if mode == "none":
        return None
    rail = geometry["rails"][0]
    if mode == "card":
        # Keep the original probe at (805, 380) and stay within a poster
        # interior if a different viewport puts that fraction over a gap.
        x = round(VIEW[0] * 805 / 1280)
        width = rail["width"]
        offset = (x - rail["x"]) % (width + 16)
        x = round(x - offset + min(.85 * width, max(.15 * width, offset)))
    else:
        x = 28 if rail["x"] > 28 else round(rail["x"] / 2)
    y = VIEW[1] // 2
    await page.mouse.move(x, y)
    return dict(mode=mode, x=x, y=y)


async def sample_reveal(page, pointer, geometry):
    try:
        async with asyncio.timeout(8):
            # The application is inert until the overlay hides. Moving earlier
            # would send the pointer probe to the loader.
            if pointer != "none":
                await page.evaluate("() => window.scrollBenchmarkReveal.wait()")
            target = await position_pointer(page, pointer, geometry)
            reveal = await page.evaluate(BEFORE_FIRST_WHEEL)
    except TimeoutError as exc:
        raise ValueError("Timed out waiting for the Paxflix loader handoff") from exc
    reveal_owners(geometry, reveal["live"])
    return reveal, target


def revealed_frames(frames, origin, reveal):
    # CDP delivers frames asynchronously. Compare the sample timestamp, not
    # its arrival order, using the same page clock as the wheel dispatch.
    visible = [(stamp, data) for stamp, data in frames if stamp * 1000 - origin >= reveal["loaderHiddenAt"]]
    reveal["beforeOverlayFrames"] = len(frames) - len(visible)
    if not visible:
        raise ValueError("No screencast frames after the Paxflix loader handoff")
    return visible


async def dispatch_sustained(cdp, steps, origin, pointer=None):
    x, y = (pointer["x"], pointer["y"]) if pointer else (28, 380)
    wheels = list(sustained_inputs(steps))
    for w in wheels:
        w["at"] = time.time_ns() / 1e6 - origin
        await asyncio.wait_for(cdp.send("Input.synthesizeScrollGesture", {
            "x":x, "y":y, "yDistance":-w["delta"], "speed":w["speed"],
            "gestureSourceType":"mouse", "preventFling":True}), timeout=10)
        w["completed"] = time.time_ns() / 1e6 - origin
    return wheels


def validate_start(start, gesture, references, visual_only=False, pointer="none"):
    # A stationary pointer can still hover a card while gathering settled
    # crops after the gesture. Keep the atlas neutral.
    if pointer != "none" and (gesture not in SUSTAINED_GESTURES or not references):
        raise ValueError("--pointer gutter or card requires a sustained --gesture and --references")
    if visual_only and gesture not in SUSTAINED_GESTURES:
        raise ValueError("--visual-only requires a sustained --gesture")
    if start == "reveal" and (gesture not in COMPOUND_GESTURES or not references):
        raise ValueError("--start reveal requires a compound or sustained --gesture and --references")
    if start == "drained" and gesture not in COMPOUND_GESTURES:
        raise ValueError("--start drained requires a compound or sustained --gesture")


def verify_drained(run, *, archived=False):
    validate_start("drained", run["gesture"], None)
    require_catalog(run["geometry"], archived=archived)
    snapshots = run.get("mounts") or {}
    ready, live = snapshots.get("ready"), snapshots.get("beforeWheel")
    for sample in (ready, live):
        counts = sample.get("counts") if isinstance(sample, dict) else None
        deferred = sample.get("deferred", [0, 0]) if isinstance(sample, dict) else None
        if (not isinstance(counts, list) or sample.get("appMounted") is not True or len(counts) != 6
                or not isinstance(deferred, list) or len(deferred) != 2
                or not all(type(v) is int and v >= 0 for v in counts + deferred)
                or (counts[0] == 0 and deferred[0] == 0) or any(counts[3:]) or deferred[1]):
            raise ValueError("Expected a mounted app and empty mount queues at setup and before input")
    if (ready["counts"] != live["counts"]
            or ready.get("deferred") != live.get("deferred")
            or not 0 <= ready["at"] <= live["at"] <= run["wheels"][0]["at"]):
        raise ValueError("Mount counters changed during setup or were measured outside the start window")


def validate_cadence(run):
    # A failed recording still saves run.json for diagnostics. Rescoring it
    # must enforce the same clock requirement as the original capture.
    clock = run.get("cadence") or {}
    if run.get("requestedCadence") == "120" and clock.get("verified120Hz") is not True:
        raise ValueError(f"120 Hz unverified during the gesture: {clock}. See run.json.")


async def record(url, out, entrances, references, gesture="sweep", cadence="120", start="shelves",
                 visual_only=False, pointer="none"):
    validate_start(start, gesture, references, visual_only, pointer)
    require_120 = cadence == "120"
    frames = []
    inputs = reference_inputs()
    if references:
        # Keep each film self-contained so --rescore also works after moving it.
        saved = json.loads((references / "atlas.json").read_text())
        if gesture in COMPOUND_GESTURES:
            require_catalog(saved["settings"]["geometry"])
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
            minimum_shelves = COMPOUND_SHELVES if gesture in COMPOUND_GESTURES else 14
            if start == "reveal":
                await page.add_init_script(OBSERVE_REVEAL)
                await page.goto(url, wait_until="domcontentloaded")
                minimum_shelves = 2
            else:
                await page.goto(url)
            setup_args = {"minimumShelves":minimum_shelves, "visualOnly":visual_only}
            geometry = await (await page.wait_for_function(SETUP, arg=setup_args, timeout=60000)).json_value()
            if start == "drained":
                ready = await page.wait_for_function(DRAINED, timeout=60000)
                mounts = {"ready":await ready.json_value()}
                geometry = await page.evaluate("n => scrollBenchmark.measure(n)", COMPOUND_SHELVES)
                if not geometry:
                    raise ValueError("Lost shelf hosts while draining mount queues")
            if start == "reveal":
                setup = geometry
                geometry = saved["settings"]["geometry"]
                reveal_owners(geometry, setup)
            elif gesture in COMPOUND_GESTURES:
                require_catalog(geometry)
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
            first_sample = asyncio.Event()
            if start != "reveal":
                target = await position_pointer(page, pointer, geometry)

            async def on_frame(event):
                frames.append((event["metadata"]["timestamp"], event["data"]))
                if len(frames) == 1:
                    first_sample.set()
                await cdp.send("Page.screencastFrameAck", {"sessionId": event["sessionId"]})

            cdp.on("Page.screencastFrame", on_frame)
            if not visual_only:
                await page.evaluate("extended => scrollBenchmark.capture.start({extended})", gesture in COMPOUND_GESTURES)
            initial = await page.evaluate("""() => [...document.querySelectorAll('canvas[data-surface-generation]')]
                .map(c => ({id:c.id, generation:c.dataset.surfaceGeneration,
                            hostSignature:c.dataset.hostSignature, key:c.dataset.tileKey}))""")
            clock = ChromeClockTrace(browser_cdp)
            await clock.start()
            await cdp.send("Page.startScreencast", {"format":"jpeg", "quality":94, "maxWidth":FILM[0],
                                                    "maxHeight":FILM[1], "everyNthFrame":1})
            if gesture == "sustained-eager" and start == "reveal":
                # A frame under the loader proves only that capture is running.
                # The scorer still requires a post-handoff sample at pose zero.
                await asyncio.wait_for(first_sample.wait(), timeout=5)
            else:
                await asyncio.sleep(.14)
            loop = asyncio.get_running_loop()
            if start == "reveal":
                reveal, target = await sample_reveal(page, pointer, geometry)
                reveal["setup"] = setup
            if start == "drained":
                mounts["beforeWheel"] = await page.evaluate(DRAINED)
                if not mounts["beforeWheel"]:
                    raise ValueError("Mount queues refilled before input")
            origin = await mark_wheel_start(page)
            if gesture in SUSTAINED_GESTURES:
                wheels = await dispatch_sustained(cdp, steps, origin, target)
                prev = wheels[-1]["pose"]
            else:
                started = loop.time()
                wheels = []
                prev = 0
                for y, offset, phase in steps:
                    await asyncio.sleep(max(0, started + offset / 1000 - loop.time()))
                    wheels.append({"pose":y, "phase":phase, "at":time.time_ns() / 1e6 - origin})
                    await cdp.send("Input.dispatchMouseEvent", {"type":"mouseWheel", "x":28, "y":380,
                                   "deltaX":0, "deltaY":y - prev})
                    prev = y
            await page.wait_for_function("y => scrollBenchmark.outer.scrollTop === y", arg=prev, timeout=5000)
            await page.evaluate("performance.mark('paxflix-wheel-end')")
            await asyncio.sleep(.6)
            await cdp.send("Page.stopScreencast")
            cdp.remove_listener("Page.screencastFrame", on_frame)
            if frames and gesture in COMPOUND_GESTURES and not visual_only:
                # Chrome can deliver a final screencast timestamp just ahead of
                # the page clock. Keep the trace open through that image.
                last_frame = max(stamp for stamp, _ in frames) * 1000 - origin
                await page.wait_for_function("t => performance.now() >= t", arg=last_frame, timeout=1000)
            capture = {"traceDisabled":True} if visual_only else await page.evaluate("scrollBenchmark.capture.stop()")
            cadence_result = await clock.stop()
            if start == "reveal":
                frames = revealed_frames(frames, origin, reveal)
                final = await page.wait_for_function("n => scrollBenchmark.measure(n)",
                                                     arg=COMPOUND_SHELVES, polling=100, timeout=60000)
                reveal["final"] = await final.json_value()
                reveal["verifiedAt"] = await page.evaluate("performance.now()")
                geometry = verified_reveal_geometry(geometry, reveal, wheels[0]["at"])
            save(out / "capture.json", capture)
            times = []
            for i, (stamp, data) in enumerate(sorted(frames)):
                times.append(stamp * 1000 - origin)
                (out / "frames" / f"{i}.jpg").write_bytes(base64.b64decode(data))
            run = {"url":url, "gesture":gesture, "cardEntrances":entrances, "chrome":browser.version, "headless":mode == "headless",
                   "chromeMode":mode, "browserPid":browser_pid, "requestedCadence":cadence, "cadence":cadence_result,
                   "gpu":gpu, "geometry":geometry, "tracePanelsAtStart":panels,
                   "wheels":wheels, "frameTimes":times, "initialSurfaces":initial}
            if target:
                run["pointer"] = target
            if visual_only:
                run["visualOnly"] = True
            if start == "reveal":
                run.update(start=start, reveal=reveal)
            if start == "drained":
                run.update(start=start, mounts=mounts)
            save(out / "run.json", run)

            validate_cadence(run)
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


def trace_covers_film(film, capture, receipts):
    # The trace can time out independently of either bounded ring. A single
    # early submission/publication pair cannot establish coverage of the turns.
    return (bool(film) and capture.get("startedAt") is not None
            and capture.get("endedAt") is not None
            and capture["startedAt"] <= film[0]["at"] <= film[-1]["at"] <= capture["endedAt"]
            and not any(capture["overwritten"].values())
            and not (capture.get("admission") or {}).get("dropped")
            and any("submitted" in r and "published" in r for r in receipts))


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
    trace_complete = trace_covers_film(film, capture, receipts)
    complete = (len(observed) == len(film) and reversal_covered and trace_complete and not unscored
                and all(v["entryCovered"] for v in visits)
                and all(p["sampledSteps"] == p["plannedSteps"] and p["viewportHeightsPerSecond"] is not None
                        for p in phases.values()))
    return {"gesture":run.get("gesture", "compound"), "status":"complete" if complete else "incomplete",
            "cardEntrances":run["cardEntrances"], "coverage":{"sampledFrames":len(film),
            "decodedFrames":sum(f["pose"] is not None for f in film), "attributedFrames":len(observed),
            "reversalCovered":reversal_covered, "reversals":reversals,
            "firstReverseFrame":reversals[0]["firstReverseFrame"] if reversals else None,
            "traceComplete":trace_complete, "unscoredPosterCrops":unscored},
            "phases":phases, "visits":visits, "tileReceipts":receipts}


def poster_scores(im, geo, pose, reference_crop, compound):
    shelves = {}
    for shelf, roi in crops(geo, pose):
        try:
            recognizable = matches(im[roi], reference_crop(pose, shelf, roi))
        except IndistinctReference:
            if not compound:
                raise
            recognizable = None
        shelves.setdefault(shelf, []).append(recognizable)
    return shelves


def ruler_table(geo, band):
    """Reuse overlapping rows of the benchmark's exact integer-pose patterns."""
    height = band.stop - band.start
    table = np.empty((int(geo["maxScroll"]) + 1, height), np.float32)
    # Leave four rows of halo at each edge for Lanczos. A film row shifts
    # the ruler by two CSS pixels, so cover even and odd offsets separately.
    count = FILM[1] - 8 - height + 1
    for parity in (0, 1):
        for start in range(parity, len(table), 2 * count):
            strip = ruler_pattern(geo, start + 2 * (band.start - 4))[4:-4]
            target = table[start:start + 2 * count:2]
            target[:] = np.lib.stride_tricks.sliding_window_view(strip, height)[:len(target)]
    return table


def consensus(alternatives):
    """Keep a shelf only when every plausible position gives the same four decisions."""
    scores, uncertain = {}, []
    for shelf in sorted(set().union(*alternatives)):
        answers = [s.get(shelf) for s in alternatives]
        first = answers[0]
        if first and len(first) == 4 and None not in first and all(a == first for a in answers):
            scores[shelf] = first
        else:
            uncertain.append(shelf)
    return scores, uncertain


def black_scroll_edges(im, geo):
    """Detect a missing band independently of pose, including on undecodable frames."""
    # An edge can cover just 16 CSS pixels and still hide all four entry
    # crops. Skip the first 4 CSS pixels for boundary filtering, then require
    # 12 CSS pixels of missing ruler AND near-black content across the view.
    # The darkest intact stripe is 20. A black gutter or poster alone can't match.
    x = int(geo["rulerX"]/2)
    view = im[int(geo["top"]/2)+2:int(geo["bottom"]/2)-2]
    edges = []
    for edge, strip in (("top", view[:6]), ("bottom", view[-6:])):
        if len(strip) < 6 or np.any(strip[:, x+3:x+7].mean(axis=(1, 2)) > 11):
            continue
        # Exclude the scrollbar and JPEG bleed around the ruler. Allow
        # isolated compression noise in the otherwise empty band.
        body = strip[:, x+14:-8]
        if body.size and (body.mean(axis=2) > 12).mean() < .002:
            edges.append(edge)
    return edges


def sustained_film(out, run, band, reference_crop):
    geo = run["geometry"]
    table = ruler_table(geo, band[0])
    diff = np.empty_like(table)
    film = []
    for i, at in enumerate(run["frameTimes"]):
        im = image(out / "frames" / f"{i}.jpg")
        np.subtract(table, im[band].mean(axis=(1, 2)), out=diff)
        np.abs(diff, out=diff)
        errors = diff.mean(axis=1)
        p = int(errors.argmin())
        f = dict(frame=i, at=at, pose=None, poses=[], shelves={}, uncertain=[])
        f["blackScrollEdges"] = black_scroll_edges(im, geo)
        film.append(f)
        poses = np.flatnonzero(errors <= max(3, 3 * errors[p])).tolist()
        # A nonlocal match cannot establish the position or even the visible shelves.
        if errors[p] >= 15 or poses[-1] - poses[0] > 4:
            continue
        f.update(pose=p, poses=poses)
        decisions = [poster_scores(im, geo, y, reference_crop, True) for y in poses]
        f["shelves"], f["uncertain"] = consensus(decisions)
    return film


def sustained_path(run):
    phases, turns = {}, [(0, 0)]
    previous_delta, distance, pose, completed = 0, 0, 0, 0
    expected = sustained_inputs(gesture_steps(run.get("gesture", "sustained"), run["geometry"]))
    for plan, wheel in zip(expected, run["wheels"], strict=True):
        if not plan.items() <= wheel.items() or not completed <= wheel["at"] < wheel["completed"]:
            raise ValueError(f"Unexpected sustained input during {plan['phase']}")
        if previous_delta * wheel["delta"] < 0:
            turns.append((distance, pose))
        end = distance + abs(wheel["delta"])
        phases[wheel["phase"]] = dict(start=distance, end=end, leg=len(turns)-1, speed=plan["speed"])
        distance, pose = end, wheel["pose"]
        previous_delta, completed = wheel["delta"], wheel["completed"]
    return turns + [(distance, pose)], phases


def align_sustained(film, turns):
    # Distance along the planned path is monotone across reversals. Constrain
    # each frame by both neighbours, without inferring pose from input time.
    for f in film:
        f["distances"] = sorted({d + abs(p - a)
                                 for (d, a), (_, b) in pairwise(turns)
                                 for p in f["poses"] if min(a, b) <= p <= max(a, b)})
    for frames, sign in ((film, 1), (reversed(film), -1)):
        bound = 0 if sign == 1 else turns[-1][0]
        for f in frames:
            if not f["poses"]:
                continue
            valid = [d for d in f["distances"] if sign * (d - bound) >= 0]
            if not valid:
                raise ValueError(f"No ordered ruler alignment at frame {f['frame']}")
            f["distances"] = valid
            bound = valid[0 if sign == 1 else -1]


def sustained_visits(geo, turns, phases):
    """Enumerate every planned scoreable interval, including completely unsampled visits."""
    scoreable = [{s for s, _ in crops(geo, p)} for p in range(max(p for _, p in turns) + 1)]
    active, visits = {}, []
    for (start, a), (end, b) in pairwise(turns):
        for d in range(start, end + 1):
            pose = a + (d - start) * (1 if b > a else -1)
            present = scoreable[pose]
            for shelf in sorted(present - active.keys()):
                name = next(k for k, phase in phases.items() if phase["end"] >= d)
                visit = dict(shelf=shelf, phase=name if d else "initial", leg=phases[name]["leg"],
                             entryPose=pose, start=d)
                visits.append(visit)
                active[shelf] = visit
            for shelf in active.keys() - present:
                active.pop(shelf)["end"] = d - 1
    for visit in active.values():
        visit["end"] = turns[-1][0]
    return visits


def measure_sustained(geo, film, visits):
    prior = {}
    for visit in visits:
        shelf, start, end = (visit[k] for k in ("shelf", "start", "end"))
        previous = prior.get(shelf)
        prior[shelf] = visit
        possible = [f for f in film if any(start <= d <= end for d in f["distances"])]
        samples = [f for f in possible if min(f["distances"]) >= start
                   and max(f["distances"]) <= end and shelf in f["shelves"]]
        complete = [f["frame"] for f in samples if all(f["shelves"][shelf])]
        visit.update(first=previous is None, entryFrame=None, onEntry=None, gapMs=None, entryTravelPx=None,
                     samples=len(samples), badSamples=len(samples) - len(complete),
                     firstComplete=complete[0] if complete else None, exitFrame=None,
                     priorCorrectFrame=None, priorCorrectReturn=False)
        if previous is not None:
            # A clipped edge can remain visible after it stops being scoreable.
            # Require a full exit in this absence and an earlier all-four match.
            rail = geo["rails"][shelf - 1]
            exits = [f["frame"] for f in film if f["distances"]
                     and previous["end"] < min(f["distances"]) and max(f["distances"]) < start
                     and all(rail["top"] - p >= geo["bottom"]
                             or rail["top"] + rail["height"] - p <= geo["top"] for p in f["poses"])]
            if exits:
                visit["exitFrame"] = exits[-1]
                correct = [f["frame"] for f in film[:exits[-1]]
                           if shelf in f["shelves"] and all(f["shelves"][shelf])]
                if correct:
                    visit.update(priorCorrectFrame=correct[-1], priorCorrectReturn=True)
        if not possible:
            visit["reason"] = "no sample"
            continue
        # Never substitute a later clear sample for an uncertain entry.
        entry = possible[0]
        i = entry["frame"]
        visit.update(entryFrame=i, sampledPose=entry["pose"])
        prev = film[i-1] if i else None
        if prev and prev["distances"]:
            visit["gapMs"] = round(entry["at"] - prev["at"], 3)
        if entry not in samples:
            visit["reason"] = "ambiguous position or crop"
        elif not start and (i or entry["distances"] != [0]):
            visit["reason"] = "initial position missing"
        elif start and (not prev or not prev["distances"] or max(prev["distances"]) >= start):
            visit["reason"] = "no unambiguous predecessor"
        else:
            visit["onEntry"] = entry["shelves"][shelf]
            # Travel along the route stays monotone even if the first sample
            # could be on either side of a turn. Keep the full uncertainty.
            visit["entryTravelPx"] = [min(entry["distances"]) - start, max(entry["distances"]) - start]


def sustained_turns(film, turns):
    reversals = []
    for d, pose in turns[1:-1]:
        hits = [f["frame"] for f in film if f["distances"] == [d]]
        before = [f for f in film if f["distances"] and max(f["distances"]) < d]
        after = [f for f in film if f["distances"] and min(f["distances"]) > d]
        row = dict(target=pose, exactFrames=hits, covered=False)
        if before and after:
            left, right = before[-1], after[0]
            span = film[left["frame"]:right["frame"]+1]
            nearest = min((f for f in span if f["poses"]), key=lambda f: abs(f["pose"] - pose))
            gaps = [b["at"] - a["at"] for a, b in pairwise(span)]
            row.update(beforeFrame=left["frame"], afterFrame=right["frame"], nearest=nearest["pose"],
                       bracketMs=round(right["at"] - left["at"], 3), maxGapMs=round(max(gaps), 3),
                       covered=bool(hits) and all(f["distances"] == [d] for f in span[1:-1]))
        reversals.append(row)
    return reversals


def sustained_report(run, capture, film):
    if any(b["at"] <= a["at"] for a, b in pairwise(film)):
        raise ValueError("Sustained frames require strictly increasing timestamps")
    geo = run["geometry"]
    turns, phases = sustained_path(run)
    align_sustained(film, turns)
    visits = sustained_visits(geo, turns, phases)
    measure_sustained(geo, film, visits)
    decoded = [f for f in film if f["distances"]]
    for phase in phases.values():
        # Exclude holds at phase boundaries from sampled motion.
        moving = [f for f in decoded if phase["start"] < min(f["distances"])
                  and max(f["distances"]) < phase["end"]]
        phase["interiorFrames"] = len(moving)
        if len(moving) >= 2 and max(moving[0]["distances"]) < min(moving[-1]["distances"]):
            a, b = moving[0], moving[-1]
            scale = 1000 / ((geo["bottom"] - geo["top"]) * (b["at"] - a["at"]))
            phase["viewportHeightsPerSecond"] = [
                round((min(b["distances"]) - max(a["distances"])) * scale, 2),
                round((max(b["distances"]) - min(a["distances"])) * scale, 2)]

    def entries(group):
        scored = [v for v in group if v["onEntry"] is not None]
        return dict(total=len(group), scored=len(scored), misses=sum(not all(v["onEntry"]) for v in scored))

    def max_entry_travel(first):
        return max((v["entryTravelPx"][1] for v in visits
                    if v["first"] == first and v["entryTravelPx"] is not None), default=None)

    # A missing or truncated trace must never downgrade a traced run to a
    # visual control. Require independent opt-in in both recording files.
    visual_only = run.get("visualOnly") is True
    if visual_only != (capture == {"traceDisabled":True}):
        raise ValueError("Surface capture does not match the recorded visual-only mode")
    receipts = [] if visual_only else tile_receipts(run, capture)
    trace = not visual_only and trace_covers_film(film, capture, receipts)
    gaps = [b["at"] - a["at"] for a, b in pairwise(decoded) if max(a["distances"]) < min(b["distances"])]
    black = [f for f in film if f.get("blackScrollEdges")]
    coverage = dict(sampledFrames=len(film), decodedFrames=len(decoded), traceComplete=trace,
                    blackScrollEdgeFrames=len(black),
                    unreadableBlackScrollEdgeFrames=sum(f["pose"] is None for f in black),
                    uncertainShelfSamples=sum(len(f["uncertain"]) for f in film),
                    scoredShelfSamples=sum(len(f["shelves"]) for f in film),
                    badShelfSamples=sum(not all(bits) for f in film for bits in f["shelves"].values()),
                    sampledFramesWithMismatch=sum(any(not all(v) for v in f["shelves"].values()) for f in film),
                    maxMotionSampleGapMs=round(max(gaps), 3) if gaps else None,
                    maxEntryTravelPx=dict(first=max_entry_travel(True), revisit=max_entry_travel(False)),
                    reversals=sustained_turns(film, turns), plannedVisits=len(visits),
                    first=entries([v for v in visits if v["first"]]),
                    revisit=entries([v for v in visits if not v["first"]]),
                    priorCorrectReturn=entries([v for v in visits if v["priorCorrectReturn"]]))
    usable = ((trace or visual_only) and len(decoded) == len(film) and bool(decoded)
              and decoded[0]["distances"] == [0] and decoded[-1]["distances"] == [turns[-1][0]]
              and all(v["samples"] for v in visits)
              and all("viewportHeightsPerSecond" in p for p in phases.values()))
    status = "visual-only" if visual_only else "diagnostic"
    return dict(gesture=run.get("gesture", "sustained"), status=status if usable else "incomplete",
                cardEntrances=run["cardEntrances"], coverage=coverage, phases=phases,
                visits=visits, tileReceipts=receipts)


def save_compound_report(out, run, film, report):
    if "pointer" in run:
        report["pointer"] = run["pointer"]
    if run.get("start") == "drained":
        report["start"] = "drained"
        report["coverage"]["mounts"] = run["mounts"]
    if run.get("start") == "reveal":
        first_wheel = run["wheels"][0]["at"]
        reveal = run["reveal"]
        report["start"] = "reveal"
        report["coverage"]["reveal"] = {
            "loaderHiddenAt":reveal["loaderHiddenAt"], "firstWheelAt":first_wheel,
            "firstWheelAfterRevealMs":round(first_wheel - reveal["loaderHiddenAt"], 3),
            "mountedShelves":len(reveal["live"]["rails"]), "verifiedShelves":len(run["geometry"]["rails"])}
    save(out / "film.json", film)
    save(out / "report.json", report)
    print(json.dumps({k:report[k] for k in ("status", "coverage", "phases")}, indent=2))
    if report["status"] == "incomplete":
        kind = "sustained" if report["gesture"] in SUSTAINED_GESTURES else "compound"
        raise ValueError(f"Incomplete {kind} capture. See per-visit coverage and observed frames in report.json.")


def analyze(out):
    run = json.loads((out / "run.json").read_text())
    validate_cadence(run)
    if run.get("start") == "drained":
        verify_drained(run, archived=True)
    capture = json.loads((out / "capture.json").read_text())
    compound = run.get("gesture") in COMPOUND_GESTURES
    if not compound and any(capture["overwritten"].values()):
        raise ValueError("Surface trace overflowed")
    geo = run["geometry"]
    if run.get("start") == "reveal":
        validate_start("reveal", run["gesture"], out / "references")
        atlas = json.loads((out / "references/atlas.json").read_text())
        first_wheel = run["wheels"][0]["at"]
        reveal = run["reveal"]
        if geo != verified_reveal_geometry(atlas["settings"]["geometry"], reveal, first_wheel, archived=True):
            raise ValueError("Recorded reveal layout differs from the verified shelf positions or owners")
    x = int(geo["rulerX"]/2) + 3
    band = np.s_[int(geo["top"]/2)+20:int(geo["bottom"]/2)-20, x:x+4]
    poses = {0, *(w["pose"] for w in run["wheels"])}
    if run.get("gesture") in SUSTAINED_GESTURES:
        settings = json.loads((out / "references/atlas.json").read_text())["settings"]
        expected = reference_settings(geo, run["cardEntrances"], run["chrome"], run["gpu"], settings["inputs"])
        if run["chromeMode"] != "headless":
            expected["chromeMode"] = run["chromeMode"]
        if settings != expected:
            raise ValueError("Sustained reference settings differ from the recording")
        _, reference_crop = load_references(out / "references", geo, [0], band)
        film = sustained_film(out, run, band, reference_crop)
        report = sustained_report(run, capture, film)
        return save_compound_report(out, run, film, report)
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
        shelves = poster_scores(im, geo, pose, reference_crop, compound)
        film.append(dict(at=at, pose=pose, shelves=shelves))
    if compound:
        report = compound_report(run, capture, film, areas)
        return save_compound_report(out, run, film, report)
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
    parser.add_argument("--gesture", choices=("sweep", *COMPOUND_GESTURES),
                        help="Scroll gesture (default: sweep). Use sustained-full for all 84 shelves "
                             "or sustained-eager to start at speed without a slow lead-in.")
    parser.add_argument("--pointer", choices=("none", "gutter", "card"),
                        help="Move the mouse once, then scroll at that point. Gutter and card "
                             "require a sustained gesture and --references. Default: no move.")
    parser.add_argument("--visual-only", action="store_true",
                        help="Film sustained motion without Pax surface tracing or tile receipts")
    parser.add_argument("--start", choices=("shelves", "reveal", "drained"),
                        help="Wait for shelf hosts (default), loader reveal with cached references, or empty mount queues")
    parser.add_argument("--cadence", choices=("120", "native"),
                        help="Require a verified 120 Hz compositor clock (default), or use native headless cadence")
    args = parser.parse_args()
    if args.rescore:
        if (args.site or args.output or args.card_entrances or args.references or args.gesture
                or args.cadence or args.start or args.visual_only or args.pointer):
            parser.error("--rescore takes only the saved run directory")
        analyze(args.rescore)
        return
    if not args.site or not args.output:
        parser.error("recording requires a site URL and --output")
    try:
        validate_start(args.start, args.gesture, args.references, args.visual_only, args.pointer or "none")
    except ValueError as exc:
        parser.error(str(exc))
    if args.references and not (args.references / "atlas.json").is_file():
        parser.error("--references requires a completed shelf reference set containing atlas.json")
    args.output.mkdir(parents=True, exist_ok=False)
    for name in ("frames", "references"):
        (args.output / name).mkdir()
    route = "paxflix/" if args.visual_only else "paxflix/?pax_surface_trace=1"
    await record(urljoin(args.site.rstrip("/")+"/", route),
                 args.output, args.card_entrances or "unknown", args.references, args.gesture or "sweep",
                 args.cadence or "120", args.start or "shelves", args.visual_only, args.pointer or "none")
    analyze(args.output)


if __name__ == "__main__":
    asyncio.run(main())
