# Custom loading screen

This Web fixture declares `<Loader><BootScreen/></Loader>` in the
[runnable template](src/main.pax). It combines the standard
`LoaderPax` with an `@loader.stage` label, cancellation and a 600 ms exit transition. The main
application contains a native text field and canvas animation. Its entry timeline
starts beneath the exiting loader. The text field cannot receive input until
that exit finishes.

Install the splitter tools described in the [loading-screen guide](../../../pax-docs/book/src/components-composition.md#loading-context-components-experimental), then run:

```sh
pax-cli build --path examples/fixtures/loading-screen --target web --release
python3 -m http.server --bind 127.0.0.1 --directory examples/fixtures/loading-screen/.pax/build/release/web
```

Append `?pax_loader_ms=5000` to the served URL to slow the application-module stream
for inspection. Cancel, then Retry, to exercise a fresh attempt. The default
screen's Retry button uses the same loading context as this custom Cancel button.
A normal reload without the query uses real network progress.

Loading-screen packaging currently targets web. Other chassis still initialize
the main application directly.

To exercise cancellation and a failed download, set `PAX_FIXTURE_URL` to the
Web release preview URL. With Chrome installed and `playwright-core` available,
run `node --test examples/fixtures/loading-screen/check.cjs` from the repository
root. Each test retries, types into the main application and closes it with
the field still focused.
