# Tide log

This small app exercises a responsive route outlet, delayed content, and an
autosized chart. Run from the repository root.

```sh
pax-cli run --bg --path examples/fixtures/deferred-mount --target web
pax-cli run --bg --path examples/fixtures/deferred-mount --target macos
```

## Try it

1. In **Log**, type a note and choose **Show chart**. The panel reserves
   space for the chart above a wrapping caption and moves “End of notes”
   below both. A Web release can still be downloading the chart. Resize
   the window until the caption wraps. Try hiding and showing the chart
   quickly. **Count** should keep working throughout.
2. Choose **North**. The note stops accepting edits while the station mounts.
   **Count** and the navigation buttons remain usable.
   Go back immediately in the browser. If North has not appeared yet, the
   original textbox keeps its identity and value. Try North again and wait
   for the readings. Scroll the list.
3. Open **Notes**. Only the nested outlet changes. The station stays in place
   and the newly displayed text field requests focus. In a browser, reload
   `/station/North/notes` to check the same match at startup.
4. Choose **South**. Its first request fails. **Retry** replaces the request
   without adding a history entry. Press it twice quickly or leave while a
   request is pending. The counter at the top records replies rejected by
   cancelled scopes.
5. Choose **Now** during a station change. Its small route opts into
   synchronous mounting with `deferred=false`. A late station reply must
   leave this screen alone.

## How it works

[The main template](src/lib.pax) uses `if` to create a fresh `Deferred` for
each opening. Its width comes from the surrounding stack. Its height comes
from the chart and measured text. Standard routes prepare automatically
during navigation. The [station indicator](src/station_indicator.pax) reads
the incoming match and its `@loader` scope. The Router declares it once.
Log overrides it with a transparent bar and zero preflight. The fallback
route and `/quiet/North` suppress the indicator with `<Loader/>`.

In a Web release, `/station/North` and `/quiet/North` share the same
station module. Their indicators differ on direct visits and the quiet
route shows **Retry** only if the transfer fails. The [chart](src/tide_chart.pax)
has its own `split=true` boundary. Its 96 px row gives the indicator room
while the surrounding panel measures the caption.

[The station](src/station.rs) starts an operation at mount and owns its scope.
[The simulated service](src/lib.rs) runs in the app and intentionally delivers
replies after clients have gone away. It needs no server. Station data and
route presentation are independent. The [station template](src/station.pax)
can show loading and failure states immediately, then mount the readings
through a second, fixed-size `Deferred`. Its `LoaderBasic` uses a teal background.
The `120ms` preflight allowance lets nearby rows prepare before reveal when
there is spare work. A short load may finish in a single frame.

## Check navigation and loading

With Chrome installed and `playwright-core` available to Node, set
`PAX_FIXTURE_URL` to the Web preview URL printed by the CLI. From the
repository root, run

```sh
node --test examples/fixtures/deferred-mount/check.cjs
```

The check holds a mouse press or touch on North’s Retry button and navigates
Back to South. Releasing over South’s Retry must leave it offline. A fresh
press must load its readings once and preserve Forward navigation to North.

A second check types a note and pauses North’s preparation. The field
rejects further edits while **Count** still works. Back cancels North and
restores the same field with its original note. The chart can then open.
South gets a fresh loading scope.

## Check code splitting

Install the [Web splitter tools](../../../pax-docs/book/src/components-composition.md#web-splitter-tools).
Build a release and serve `.pax/build/release/web` with a fallback to `index.html`
for paths like `/station/North/`. Point `PAX_FIXTURE_URL` at that server.

```sh
pax-cli build --path examples/fixtures/deferred-mount --target web --release
node --test examples/fixtures/deferred-mount/check-split.cjs
```

The checks hold and fail module transfers. They exercise cancellation,
shared station code, custom and silent loading states, and a local Retry
button that leaves the note editable. Debug previews keep the code together.
