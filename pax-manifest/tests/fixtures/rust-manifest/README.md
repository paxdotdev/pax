# Compiled release manifest acceptance

This fixture compiles the production cartridge initializer with a renamed
engine path. The build script checks that changing the insertion order of the
type table leaves the initializer unchanged. The test binary has no compiler
dependency. It checks binary field parity, empty collections, independent
decodes, and wall-clock exit timing. Its inputs cover overlapping component
names, ordered children, source locations, expressions, nested values,
handlers, timelines, route descriptors, type definitions and asset roots.

From the repository root, run both configurations with cached dependencies:

```sh
cargo test --offline --manifest-path pax-manifest/tests/fixtures/rust-manifest/Cargo.toml --jobs 1
cargo test --offline --manifest-path pax-manifest/tests/fixtures/rust-manifest/Cargo.toml --jobs 1 --release
```

Set `CARGO_TARGET_DIR` to reuse an existing validation target directory. The
fixture exercises the generated initializer without launching a platform host.
