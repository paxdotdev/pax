# Staged navigation

This web fixture puts **Contact**, **Delivery**, and **Review** in one
scroller. Each section has a live Markdown heading, an instruction, a button,
and a canvas background. Delivery also has a native image. Its ready controls
remain accessible while that image downloads. Links on either side of the embedded app make its keyboard boundary
observable. The host page has no generated reader article.

From the repository root, start the WebGPU preview in a browser with WebGPU
available. The [loading screen guide](../../../pax-docs/book/src/components-composition.md#loading-context-components-experimental)
covers the required Wasm splitter.

```sh
pax-cli run --libdev --path examples/fixtures/staged-navigation --target web --port 49582
```

### Keyboard and accessibility tree check

With Chrome installed and `playwright-core` available to Node, run the check
against that preview. Set `PAX_FIXTURE_URL` if using a different port.

```sh
node --test examples/fixtures/staged-navigation/check.cjs
```

The check holds the image request, sends Tab and Shift-Tab, and reads Chrome's
accessibility tree before and after releasing the image. It also checks
that Review keeps focus when the image arrives. Two comparison runs
use the same cartridge with `full_mount`, one with the same image held and
one with all assets available.

### VoiceOver and keyboard walkthrough

For a repeatable pause in a browser of your choice, serve the same debug build
from a second terminal. This local server waits for Return before delivering
the image. Someone else can release it from that terminal while the tester
keeps focus in the browser.

```sh
python3 examples/fixtures/staged-navigation/serve.py
```

1. Open the printed URL. From **Before order**, Tab through the app to
   **After order**, then Shift-Tab back to **Review order**. Release the image.
   Check which control has focus, then which control Shift-Tab reaches.
2. Rearm the image hold and reload. With VoiceOver, start at **Contact**,
   read forward through the instructions and buttons, and use the headings
   rotor to reach **Review**. Release the image while reading Review. Check
   whether speech is interrupted, whether the reading cursor moves, and
   whether you can reach Delivery with previous-heading navigation. Repeat
   with the cursor already on **After order**.
3. Leave the image released, append `&exit=full_mount` to the printed URL,
   and repeat in both directions. Record the browser, VoiceOver version or
   OS, loading policy, key or gesture sequence, and actual speech.
