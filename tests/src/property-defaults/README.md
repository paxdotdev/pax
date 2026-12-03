# Component and primitive defaults

From the repository root, run the Web fixture.

```sh
pax-cli run --target web --path tests/src/property-defaults
```

On macOS, `pax-cli portal tests/src/property-defaults` opens the same project
in a native Portal tab. Choose **Design**. With the stage selection empty,
change **density** from `2` to `4`. Portal writes the root default in
`src/samples.pax`. The two inherited readings become `2.00` and `2.60`.
The two overrides stay at `9.00`. **Undo** restores the original values.

Select **Overridden** on the stage and enter `=self.density * 4` for its
**amplitude**. At the original density, only that reading becomes `8.00`.
**Reset** removes the tag's override and the reading falls to `1.00`.
To edit the shared component definition, double-click **Inherited** and
change its **amplitude** under **Component defaults**. That edit goes to
`src/wave.pax`. Keep the Web preview open to see the same saved edits.

The two `WaveSample` instances use the template in `src/wave.pax`. The two
`WaveReading` instances use public field annotations in `src/primitive.rs`.
Both pairs share the root's density through a two-way binding. Each second
instance has an inline amplitude of 9.

| Density | Inherited template amplitude | Inherited primitive amplitude | Both inline overrides |
| --- | --- | --- | --- |
| 2 at mount | 1.00 | 1.30 | 9.00 |
| 3 after **Increase density** | 1.50 | 1.95 | 9.00 |

To exercise a source edit, use the [design-server contract](../../../pax-docs/book/src/developer-workflow.md#editing-a-component-definition).
Change the multiplier in `crate::WaveSample.amplitude` to 0.25. With density
still at 3, its inherited reading becomes 0.75. Changing the multiplier in
`crate::primitive::WaveReading.amplitude` to 0.4 takes effect after a Rust
rebuild. At density 2 it reads 0.80 and at density 3 it reads 1.20.

Build and serve the baked cartridge to repeat the same checks.

```sh
pax-cli build --target web --release --path tests/src/property-defaults
python3 -m http.server 8000 --bind 127.0.0.1 --directory tests/src/property-defaults/.pax/build/release/web
```

Open `http://127.0.0.1:8000/`. The readings follow the multipliers saved when
you built that cartridge.
