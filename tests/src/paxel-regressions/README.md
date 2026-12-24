# PAXEL regression fixture (PAX-995, PAX-1116)

From the monorepo root, run the debug fixture:

```sh
cargo run -p pax-cli -- run --bg --path tests/src/paxel-regressions --target web
```

Build the release fixture and serve its emitted bundle:

```sh
cargo run -p pax-cli -- build --path tests/src/paxel-regressions --target web --release
python3 -m http.server 62310 --bind 127.0.0.1 --directory tests/src/paxel-regressions/.pax/build/release/web
```

Both modes should display:

- `Selected: 10`
- `Arithmetic: true`
- `Boolean: true`
- `Modulo: 0`
- `Skipped AND: false`
- `Skipped OR: true`
- `Rust watch: initial → 10`

Click **Change index**. The selected value must alternate between 10 and 20.
The Rust watch must follow the same selection with `10 → 20`, then `20 → 10`.
The handler changes only `index` and deliberately leaves `items` untouched.
The two skipped boolean operands contain out-of-bounds accessors, so eager
execution fails instead of rendering these labels.

Boolean labels use ternaries because string-plus-boolean conversion is outside
this regression's scope. The selection is evaluated both in the template
and in Rust with `paxel!{self.items[self.index]}`. The watch keeps that
local expression alive after the mount method returns.
