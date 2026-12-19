# Increment Cube

The centered cube starts with a pink **Click Me** tag on desktop or **Tap Me**
on mobile (`@mobile`, independent of window width). The tag hangs from the
top edge, just left of center. The knotted cord, metallic
eyelet, and punched paper are drawn in `src/invitation_tag.pax`. The paper scales
to 110% around the eyelet on mobile. Both versions use the bundled
[Great Vibes](https://github.com/google/fonts/tree/45e3d5269e4a17d823f6d84470bc084dc5ae46f6/ofl/greatvibes)
script face (license: `assets/fonts/OFL-GreatVibes.txt`). The count starts at zero. The first
activation turns the tagged face away and lands on **1**. The tag gives way to
**2** when that face is needed on the second roll. Each later activation rolls to
the next number. From 7 onward, the newest value replaces the oldest of the
six printed numbers. The count survives responsive remounts in the website.

The cube takes a direct turn on X and Y, with a small sideways tilt that
brings an edge into view. Quick clicks wind up the roll in the direction it
is already turning, with at most two turns left to travel. It settles on
the newest number one second after the last activation.

Hovering the cube shows a pointing-hand cursor, including on the flat CPU counter.
Pressing compresses the cube. Releasing makes it expand briefly and return to
normal; cancellation relaxes it without incrementing. Mouse and touch share
this feedback. There is no separate button or keyboard activation control.
Captured press/release events keep rapid pokes reliable while faces move under
the pointer. Moving more than 12 window pixels cancels the poke; `src/input.rs`
owns this small gesture recognizer and its tests.

From the repository root:

```sh
pax-cli run --path examples/increment-cube --target web
cargo run -p increment-cube  # native macOS
```

`src/room.pax` paints the inside of a hollow `Cuboid`. The back, right and
bottom faces meet at the center of the view. In `src/increment.pax`, the cube
and its shadow share a stage that scales to fit the room.
A single four-second sine wave, `lift`, moves the cube up and down. As the
cube approaches the floor, the shadow contracts and its center darkens from
30% to 50% opacity. The rim stays transparent.

`src/lib.rs` owns input and publishes the lift, pose and labels.
`src/motion.rs` contains face history, interrupted-roll math, and the optional
entrance pose.

The standalone demo starts ready to click, tilted slightly to show the top
and side behind the tag. A host can scrub the entrance by
setting `entrance` from `1` (hidden) down to `0` (the default). For example,
the website binds `entrance={self.pose.entrance}` to a timed release once
the curtain gathers. The cube arcs out, rocks on its lower edge, then
floats up. A damped pendulum
approximation swings the tag around the string attachment and limits its pitch
at the steel surface. Mounting the tag outside the rectangular `CuboidFace`
clip lets it swing past the edge. All of this motion is a function of the
playhead, so reversing it needs no simulation history. Leave `entrance` at
zero on CPU and for reduced motion; host-driven progress is independent of
the idle animation.

With `3d` and `shaders` enabled on WGPU, each `CuboidFace` has an opaque
`BrushedSteel` finish. The face loop sets `rectangular_coverage=true` on the
steel backing, so all six sides skip the offscreen capture of their opaque
rectangles. Fine horizontal grain stays attached to each face as it turns,
and host lights cast an elongated reflection along the grain. The native
labels use dark ink. Because the cube is opaque, each rear-facing
`CuboidFace` hides both its label and its steel finish. The labels stay
mounted so a turn doesn't interrupt a captured poke.
CPU rendering uses the same invitation, count, and
press/release feedback on a flat silver face without the 3D roll or reflections.

All authored source is available through `increment_cube::sources()`.
The idle hover stops updating offscreen or when the host sets
`reduced_motion=true`. Active rolls still finish while mounted. The standalone
example does not read an operating-system motion preference. The bundled
Manrope font is licensed under the SIL Open Font License in
`assets/fonts/OFL-Manrope.txt`.

For the smaller introductory counter, see [Increment](../fixtures/increment).
Its CLI starter remains `pax-cli create my-counter --example=increment`.
See [Animation and Motion](../../pax-docs/book/src/animation-motion.md#wind-up-a-roll)
for the teaching walkthrough.
