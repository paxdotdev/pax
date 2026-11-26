# Accessibility form

Enter a display name, toggle Email updates and save. The result includes the
number of successful saves so a duplicate activation is visible. The checkbox
starts in a clipped Frame. The last button transfers that same control to a
viewport Overlay at the same position, and can return it to the Frame.

```sh
cargo run -p pax-cli -- run --libdev --path examples/fixtures/accessibility-form --target web
```

Open the served root for the standalone form or `/assets/embed.html` for a
same-document embedded mount with host links on either side. For the native
app, use the same command with `--target macos`, `ios` or `ipados`.

- From **Before form**, Tab through the mount, Display name, Email updates,
  Save, the layer button, and **After form**. Walk backward with Shift-Tab.
  Check focus visibility, activate Save with the keyboard, transfer the
  checkbox, and repeat. The visual position and checked state should persist.
  A browser's keyboard navigation settings can affect which items receive Tab.
- Start a separate VoiceOver pass. Read the instruction, find the field,
  enter a name, toggle Email updates and save. Listen to each item's role,
  name and state, and to what happens after Save or an error. Record the
  actual speech and actions. The visible captions intentionally exercise
  Pax's current label-association behavior.
- On a physical iPhone or iPad, use touch exploration, previous/next swipes
  and double-tap. Compare the same task using an iPad hardware keyboard.
- Compare the generated article in the standalone page with the live form.
  The title is marked with `///@reader.h1`. The layer-test instruction and
  button are excluded from the article with `///@reader.ignore` and remain
  available in the live form.
