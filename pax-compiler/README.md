# Pax compiler

`pax-compiler::perform_build` coordinates source preparation, platform compilation,
resource assembly and packaging for `pax-cli`. The supported backends are web,
macOS, iOS and iPadOS. Native applications retain a separate cartridge ABI;
web cartridges compile to Wasm.

## Source analysis and generation

The shared implementation lives in [`pax-codegen`](../pax-codegen/README.md):

1. Cargo expands Pax macros, which analyze the Rust source selected by each
   owning compiler and parse templates into a `PaxManifest`. The CLI requests a
   manifest sidecar from this same compilation. It does not execute application
   code or compile a parser binary.
2. Cartridge generation connects the definitions to Rust component types and
   handlers. Development cartridges embed editable JSON. Release cartridges
   decode the embedded binary manifest at startup. PAXEL expressions remain
   program data for the runtime evaluator.
3. This crate prepares the platform interface, compiles the application and
   assembles its resources. Its build and development-server responsibilities
   are separate from the source-analysis library.

`pax_compiler::static_analysis` and `pax_compiler::svg_import` remain re-exports,
so existing compiler clients keep their source paths. Ordinary macOS `cargo run`
and repository `cargo run --example <name>` compile
Pax through the macros without an application build script. `pax-host` builds
the generic macOS SDK; this crate packages the same native sources for Apple
bundles and manages web serving and development sessions. See
[Targets, Build, and Deployment](../pax-docs/book/src/targets-build-deploy.md)
for application entry points and supported build workflows.
