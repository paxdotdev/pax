"""Chrome launch and compositor clock measurement for the Paxflix scroll benchmark."""
import asyncio
import os
import signal
import subprocess
import sys
import tempfile
from collections import Counter
from contextlib import asynccontextmanager
from itertools import pairwise
from pathlib import Path


@asynccontextmanager
async def background_chrome(pw):
    # A new regular window has a display link on macOS. LaunchServices starts
    # a separate instance without activation; CDP creates its window in back.
    with tempfile.TemporaryDirectory(prefix="paxflix-chrome-") as directory:
        profile = Path(directory)
        launcher = await asyncio.create_subprocess_exec(
            "/usr/bin/open", "-g", "-j", "-n", "-W", "-b", "com.google.Chrome", "--args",
            f"--user-data-dir={profile}", "--remote-debugging-port=0",
            "--remote-debugging-address=127.0.0.1", "--no-startup-window", "--no-first-run",
            "--no-default-browser-check", "--disable-sync", "--disable-extensions", "--enable-automation",
            "--enable-gpu", "--disable-backgrounding-occluded-windows", "--disable-renderer-backgrounding",
            "--disable-background-timer-throttling", "--window-size=1280,760")
        portfile = profile / "DevToolsActivePort"
        session = None
        try:
            async with asyncio.timeout(30):
                while True:
                    if launcher.returncode is not None:
                        raise RuntimeError(f"Background Chrome exited before opening CDP ({launcher.returncode})")
                    if portfile.exists() and (lines := portfile.read_text().splitlines()) and lines[0].isdigit():
                        break
                    await asyncio.sleep(0.05)
            browser = await pw.chromium.connect_over_cdp(f"http://127.0.0.1:{int(lines[0])}")
            session = await browser.new_browser_cdp_session()
            context = browser.contexts[0]
            async with context.expect_page() as pending:
                await session.send("Target.createTarget", {"url": "about:blank", "newWindow": True, "background": True})
            yield browser, await pending.value
        finally:
            try:
                if session is not None:
                    await session.send("Browser.close")
            finally:
                try:
                    await asyncio.wait_for(launcher.wait(), 5)
                except TimeoutError:
                    # Only terminate a main browser with this invocation's fresh profile.
                    processes = subprocess.check_output(["ps", "-axww", "-o", "pid=,command="], text=True)
                    for line in processes.splitlines():
                        fields = line.split(maxsplit=1)
                        if len(fields) != 2:
                            continue
                        pid, command = fields
                        if ("/Contents/MacOS/Google Chrome " in command
                                and f"--user-data-dir={profile}" in command.split()):
                            try:
                                os.kill(int(pid), signal.SIGTERM)
                            except ProcessLookupError:
                                pass
                    await asyncio.wait_for(launcher.wait(), 10)


@asynccontextmanager
async def benchmark_tab(pw, viewport, require_120):
    if require_120 and sys.platform == "darwin":
        async with background_chrome(pw) as (browser, page):
            client = await page.context.new_cdp_session(page)
            await client.send("Emulation.setDeviceMetricsOverride", {
                "width": viewport[0], "height": viewport[1], "deviceScaleFactor": 2, "mobile": False})
            yield browser, page, "background"
    else:
        browser = await pw.chromium.launch(channel="chrome", headless=True, args=["--enable-gpu"])
        try:
            page = await browser.new_page(viewport={"width": viewport[0], "height": viewport[1]}, device_scale_factor=2)
            yield browser, page, "headless"
        finally:
            await browser.close()


def compositor_clock(events):
    marks = [event for event in events if event["name"] in ("paxflix-wheel-start", "paxflix-wheel-end")]
    starts = [event for event in marks if event["name"] == "paxflix-wheel-start"]
    ends = [event for event in marks if event["name"] == "paxflix-wheel-end"]
    if len(starts) != 1 or len(ends) != 1:
        return {"verified120Hz": False, "reason": "missing or ambiguous gesture markers"}
    start, end = starts[0], ends[0]
    if start["pid"] != end["pid"] or start["ts"] >= end["ts"]:
        return {"verified120Hz": False, "reason": "gesture crossed renderer or clock boundary"}
    compositor_threads = {event["tid"] for event in events if event["name"] == "thread_name"
                          and event["pid"] == start["pid"] and event["args"].get("name") == "Compositor"}
    periods = Counter()
    ticks = set()
    for event in events:
        if (event["name"] != "Scheduler::BeginFrame" or event["pid"] != start["pid"]
                or event["tid"] not in compositor_threads or not start["ts"] <= event["ts"] <= end["ts"]):
            continue
        row = event["args"].get("args", {})
        if "interval_us" not in row or "frame_time_us" not in row:
            return {"verified120Hz": False, "reason": "begin frame missing clock data"}
        periods[row["interval_us"]] += 1
        if start["ts"] <= row["frame_time_us"] <= end["ts"]:
            ticks.add(row["frame_time_us"])

    # A busy renderer may miss opportunities at a valid 120 Hz. Qualify the
    # assigned period and reject stretches where the trace can't establish it.
    bounds = [start["ts"], *sorted(ticks), end["ts"]]
    gap = max(b - a for a, b in pairwise(bounds))
    return {
        "verified120Hz": len(ticks) >= 2 and gap <= 150_000 and all(8250 <= i <= 8420 for i in periods),
        "intervalUs": dict(sorted(periods.items())),
        "beginFrames": len(ticks),
        "gestureMs": round((end["ts"] - start["ts"]) / 1000, 1),
        "maxObservationGapMs": round(gap / 1000, 2),
    }


class ChromeClockTrace:
    def __init__(self, client):
        self.client = client
        self.events = []
        self.done = asyncio.Event()
        self.data_loss = False

    def collect(self, batch):
        names = {"Scheduler::BeginFrame", "thread_name", "paxflix-wheel-start", "paxflix-wheel-end"}
        self.events.extend(e for e in batch["value"] if e["name"] in names)

    def complete(self, event):
        self.data_loss = event.get("dataLossOccurred", False)
        self.done.set()

    async def start(self):
        self.client.on("Tracing.dataCollected", self.collect)
        self.client.on("Tracing.tracingComplete", self.complete)
        await self.client.send("Tracing.start", {"categories": "benchmark,blink.user_timing",
                                                 "transferMode": "ReportEvents"})

    async def stop(self):
        await self.client.send("Tracing.end")
        await asyncio.wait_for(self.done.wait(), 15)
        if self.data_loss:
            return {"verified120Hz": False, "reason": "Chrome reported trace data loss"}
        return compositor_clock(self.events)
