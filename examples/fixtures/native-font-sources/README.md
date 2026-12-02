# Native font sources

The two Text elements use Source Sans 3. Rust selects normal weight 300 for
the first sample and italic weight 700 for the second. The package declares
the stylesheet in Cargo metadata so both faces are available to the native
packager. The lockfile and cached files include the upstream redistribution
notice.

```sh
pax-cli fonts --path examples/fixtures/native-font-sources
pax-cli run --libdev --path examples/fixtures/native-font-sources --target linux
```

On Windows use `--target windows`. Copy the complete Debug or Release
distribution to its new location before checking it. Both samples include
the accented word “Café”.

The [Linux probe](../../../tests/src/native-platform-probes/linux/check-native-font-sources.py)
reads the actual Pango face and checks its file and notice against the lock.
Run it in the authenticated Xorg session with only loopback in its network
namespace. The [Windows probe](../../../tests/src/native-platform-probes/windows/check-native-font-sources.ps1)
compares the live WinUI text metrics with the packaged DirectWrite face. It
requires a connected desktop, the [font metrics helper](../../../tests/src/native-platform-probes/windows/build-font-metrics.ps1),
and an outbound firewall block for the relocated executable. Both probes
also accept the Increment starter.

For the direct Cargo check, run `cargo build --offline --lib --bin native-font-sources`
from this fixture after its Cargo dependencies are cached. Its Windows build
script embeds the application's compatibility and DPI manifest.
