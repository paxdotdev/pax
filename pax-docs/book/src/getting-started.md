# Getting Started
<!-- summary: Create a Pax project and run it in the browser with pax-cli on macOS, Linux, or Windows. -->
<!-- tags: foundations, cargo, cli, build -->

The web target gives macOS, Linux, and Windows users the same starting point.
You can then explore [native Apple applications](targets-build-deploy.md#build-for-apple-platforms), including macOS and iOS, as well as the alpha targets for
[Android](targets-build-deploy.md#android-alpha) and
[Windows and Linux](targets-build-deploy.md#windows-and-linux-desktop-alpha).

## Quick start

With Rust and your workstation's [web prerequisites](#prepare-your-workstation)
installed, run:

```sh
cargo install pax-cli
pax-cli create my-first-project
cd my-first-project
pax-cli run --target web
```

Open the local URL printed by the last command. You should see an animated Pax
logo with a slider and replay controls. The CLI builds and serves the application,
then reloads `.pax` edits as you save them. The managed project server rebuilds
active previews after Rust edits. For a direct run, rebuild and restart
the app, then refresh the browser.

Installing the CLI and building your first project can take a while because
Cargo compiles their dependencies. Later builds reuse that work.

Choose a web port or see the available development options:

```sh
pax-cli run --target web --port 8080
pax-cli run --help
```

Already running? Continue to [Project anatomy](#project-anatomy).

<a id="development-environment-setup"></a>

## Prepare your workstation

You can develop Pax web applications on macOS, Debian/Ubuntu Linux, or Windows.
Native macOS, iOS, and iPadOS development requires a macOS workstation with full
Xcode. For native Linux or Windows work, follow the separate
[alpha desktop prerequisites](targets-build-deploy.md#windows-and-linux-desktop-alpha).

The installed CLI includes a web development server, so this setup does not require Node.js or npm.

### macOS

For web development, Apple's Command Line Tools are sufficient. Install them
if needed:

```sh
xcode-select --install
```

Install Rust:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
. "$HOME/.cargo/env"
```

Install the web tools:

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-pack --version 0.15.0
```

Native Apple development additionally requires full Xcode and its first-launch
setup. See [Apple preparation](targets-build-deploy.md#prepare-the-apple-toolchain)
when you are ready to use a native target.

Continue to [Install the Pax CLI](#install-the-pax-cli).

### Linux (Debian / Ubuntu)

Install the system packages, Rust, and the web build tools:

```sh
# Install native build dependencies.
sudo apt update
sudo apt install -y \
  ca-certificates curl git build-essential pkg-config libssl-dev \
  python3 unzip xvfb \
  libglib2.0-dev libcairo2-dev libpango1.0-dev

# Install Rust.
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
. "$HOME/.cargo/env"

# Install the WebAssembly target and helper.
rustup target add wasm32-unknown-unknown
cargo install wasm-pack --version 0.15.0
```

Continue to [Install the Pax CLI](#install-the-pax-cli).

### Windows

Install Visual Studio Build Tools with the C++ workload, Git, Rust, and the web
build tools from PowerShell. The setup below also installs Clang for dependencies
that need it on ARM64 Windows. It uses `winget` to install Git and may prompt
for administrator approval.

<details>
<summary>Windows setup commands</summary>

Run these commands in order in the same PowerShell session:

```powershell
# Install Visual Studio Build Tools.
$installer = "$env:TEMP\vs_BuildTools.exe"
Invoke-WebRequest https://aka.ms/vs/17/release/vs_BuildTools.exe -OutFile $installer
$vsArgs = @(
  "--quiet",
  "--wait",
  "--norestart",
  "--installPath", "C:\BuildTools",
  "--add", "Microsoft.VisualStudio.Workload.VCTools",
  "--add", "Microsoft.VisualStudio.Component.VC.Llvm.Clang",
  "--add", "Microsoft.VisualStudio.Component.VC.Llvm.ClangToolset",
  "--includeRecommended"
)

if ($env:PROCESSOR_ARCHITECTURE -eq "ARM64") {
  $vsArgs += @("--add", "Microsoft.VisualStudio.Component.VC.Tools.ARM64")
}

Start-Process $installer -Wait -ArgumentList $vsArgs

# Load the MSVC environment in this shell.
$vcvars = "C:\BuildTools\VC\Auxiliary\Build\vcvarsall.bat"
$vcArch = if ($env:PROCESSOR_ARCHITECTURE -eq "ARM64") { "arm64" } else { "x64" }
cmd.exe /s /c "`"$vcvars`" $vcArch >nul && set" | ForEach-Object {
  $separator = $_.IndexOf("=")
  if ($separator -gt 0) {
    Set-Item -Path "Env:$($_.Substring(0, $separator))" `
      -Value $_.Substring($separator + 1)
  }
}

# Make Git and clang available to future shells.
winget install --id Git.Git --exact --source winget `
  --accept-package-agreements --accept-source-agreements

$llvmPath = "C:\BuildTools\VC\Tools\Llvm\bin"
$userPath = @(
  [Environment]::GetEnvironmentVariable("Path", "User") -split ";" |
    Where-Object { $_ }
)
foreach ($path in @("C:\Program Files\Git\cmd", $llvmPath)) {
  if ($userPath -notcontains $path) {
    $userPath = @($userPath) + $path
  }
}
[Environment]::SetEnvironmentVariable("Path", ($userPath -join ";"), "User")
$env:Path = "C:\Program Files\Git\cmd;$llvmPath;$env:Path"

# Install Rust.
$rustupArch = if ($env:PROCESSOR_ARCHITECTURE -eq "ARM64") {
  "aarch64-pc-windows-msvc"
} else {
  "x86_64-pc-windows-msvc"
}

$rustup = "$env:TEMP\rustup-init.exe"
Invoke-WebRequest "https://static.rust-lang.org/rustup/dist/$rustupArch/rustup-init.exe" -OutFile $rustup
& $rustup -y --profile default --default-toolchain stable
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"

# Install the WebAssembly target and helper.
rustup target add wasm32-unknown-unknown
cargo install wasm-pack --version 0.15.0
```

</details>

Continue in the same PowerShell session to [Install the Pax CLI](#install-the-pax-cli).

## Install the Pax CLI

Cargo is Rust's package manager. Use it to install the published Pax CLI:

```sh
cargo install pax-cli
pax-cli --version
```

The version command confirms that your shell can find the installed CLI.
Installing it compiles Pax and its dependencies, so expect compilation output
before the command finishes.

If you already ran the quick-start commands, continue to
[Project anatomy](#project-anatomy).

## Create a project

From the directory where you keep your projects, run:

```sh
pax-cli create my-first-project
```

For a smaller starting point, use `pax-cli create my-counter --example=increment`.
The curated alternatives and their purpose are covered in
[Developer Workflow & Tools](developer-workflow.md#create-from-a-bundled-example).

## Run it on the web

Enter the project directory and start the web target:

```sh
cd my-first-project
pax-cli run --target web
```

The first run builds your application and its dependencies. Once the server is
ready, the terminal prints a local URL beginning with `http://127.0.0.1:`. Open
that URL in your browser. Use the address from your current run, since the port
can change between sessions.

On macOS, Linux and Windows, the CLI starts **Pax Process Host** for your user account on the first managed development run. Each project directory gets one server, so separate worktrees can run side by side. Web and native previews of the same project share a server.

| Command | What happens |
| --- | --- |
| `pax-cli run` | Attach to the managed Web preview and stream build output. Closing the last attached terminal stops the project, even during a build. |
| `pax-cli run --bg` | Keep the project running and print the preview URL or native runtime ID when ready. Running this in a second terminal promotes an existing attached run. |
| `pax-cli run --fg` | Run directly in this terminal. Ctrl-C ends the run. |
| `pax-cli stop` | Stop the managed project in the current directory for all clients. Use `--path` to select another project. |

The long flag names are `--background` and `--foreground`. Managed native targets are `linux` on Linux, `windows` on Windows and `macos`, `ios` and `ipados` on macOS. Pax Portal is an optional macOS desktop app for browsing or editing these projects. [Workstation services and managed previews](developer-workflow.md#optimized-development-previews).

Use a browser with WebAssembly SIMD support, such as Safari 16.4 or newer.
See [web build profiles](developer-workflow.md#web-build-profiles) for the
scalar build option and custom compiler flags.

Leave the command running while you use the app. To stop the development session,
press **Ctrl-C** in its terminal. You can start it again with
`pax-cli run --target web` from the project directory.

## Run it natively on macOS

With full Xcode installed, run this from your project directory:

```sh
pax-cli run --target macos
```

The window displays the same logo scene and controls. Drag the slider to scrub
the animation, replay it, and try the background toggle. Use `cargo build` to compile without launching.
[Distribution bundles](targets-build-deploy.md#run-build-and-release) are a
separate packaging step, even when Cargo builds optimized artifacts.

Use `--target=ios` or `--target=ipados` for a simulator session; see
[mobile development](targets-build-deploy.md#ios-and-ipados-development).

### Open the project in Pax Portal

With the Pax Portal desktop app installed on macOS, you can open a native
preview directly from the directory containing your project's `Cargo.toml`.

```sh
pax-cli portal
```

The path defaults to `.`. To open a project elsewhere, pass its directory,
for example `pax-cli portal "../My Project"`. Portal launches if needed and
opens the native preview in a project tab. Opening the same directory again
brings its tab forward. Separate worktrees get separate tabs.

The command prints the runtime session ID when the preview is ready. You can
close the terminal or use that ID with `pax-cli dev inspect tree --session <ID>`.
To select a specific local build of the desktop app, set `PAX_PORTAL_APP` to
the path of its `.app` bundle.

## Project anatomy

Open the project in your editor. These are the main roles to recognize:

| File or directory | What it contains |
| --- | --- |
| `Cargo.toml` | The Rust package definition, dependencies, and optional Pax project metadata. |
| `src/main.rs` | Calls `pax_kit::init!()?.run()` to initialize and run the UI in the native application process. |
| `src/lib.rs` | The scene's state and event handlers, plus `pax_kit::runnable! { root: crate::Example }`. An optional `init` callback customizes root construction. |
| `src/lib.pax` | The starter's layout, logo instance, slider, and buttons. |
| `assets/`, when present | Application media such as images and fonts. |
| `.pax/` | Generated build and development files, created by Pax's packaging tools. Make application changes in the source files above. |

Pax templates describe the interface. Rust holds the state and behavior behind
it. Expressions inside templates connect property values to what you see on
screen. You'll work with these parts together as you build an interface.

Pax compiles the templates during Rust compilation. The generated Cargo
configuration is ready to use, with no application `build.rs` needed.
As your application grows, add components with their own Rust state and Pax
templates. See [Components & Composition](components-composition.md) for
organizing them and [application setup](application-lifecycle-async.md#application-setup)
for customizing initialization.

## Make a first edit

### Change a label

With `pax-cli run` still running, open `src/lib.pax` and find the `Text` element
with `id=replay_label`:

```pax
<Text id=replay_label x=50% y=50% width=100px height=20px anchor=50% selectable=false>Replay</Text>
```

Change the text between its tags:

```pax
<Text id=replay_label x=50% y=50% width=100px height=20px anchor=50% selectable=false>Play again</Text>
```

Save the file. The running app should now show **Play again**. Your edit changes
the label; the click still replays the animation.

### Follow the interaction

Find `@click=self.replay` on the enclosing `Group`, then open `src/lib.rs`
to see how the button resets the shared `playhead_ms` clock. The `logo_light`
timeline maps that clock to `logo_progress`, light position, and brightness.
Dragging the slider pauses and scrubs the reveal and light together. The scene
controls this state while `AnimatedPaxLogo` draws the standard-library animation.

If you change the Rust handler, the managed server rebuilds the app and
refreshes each connected browser tab. With `--fg`, rerun the app and refresh
the browser yourself.
Direct `cargo run` also requires rebuilding after template edits because it does
not start a reload server. See [Hot reloading](developer-workflow.md#hot-reloading).

## When something goes wrong

| Symptom | What to check |
| --- | --- |
| `cargo` or `pax-cli` is not found | Confirm the installation finished successfully. Rust installs commands in `$HOME/.cargo/bin` on macOS/Linux or `%USERPROFILE%\.cargo\bin` on Windows. That directory must be on your shell's `PATH`; reopening the terminal after installation usually picks up the change. |
| A build cannot find the WebAssembly target or its standard library | Run `rustup target add wasm32-unknown-unknown`, then retry. |
| `wasm-pack` is not found | Run `cargo install wasm-pack --version 0.15.0`, then check `wasm-pack --version`. |
| A compiler, linker, or system library is missing | Revisit your [workstation setup](#prepare-your-workstation). On Windows, use the PowerShell session where you loaded the MSVC environment. |
| The project destination already exists | Choose a new directory name. Keep any existing project files. |
| The browser cannot connect | Use the URL printed by the run. Check the terminal for an attached run or Portal’s Sessions view for a background run. |

For more build detail, run `pax-cli run --target=web --verbose`. If compilation
fails, start with the first reported error. When asking for help, include that
error, your workstation OS, and the output of `pax-cli --version`.

## Where to go next

Continue with [Templates & UI Structure](template-language.md) to learn how to describe
an interface. [Data Binding & Expressions](data-binding-expressions.md) explains
how values flow into that interface, and [Events & Rust](event-handling-rust.md)
covers responding to input.

For hot reload, inspection, screenshots, and local reference, continue with
[Developer Workflow & Tools](developer-workflow.md).

To choose another target or ship a release, see
[Targets, Build & Deployment](targets-build-deploy.md).

## Further reference

These guides cover common tasks as you continue building.

### Formatting Pax source

Use `pax-cli fmt` for Pax source and `pax-cli fmt --check` to check without
writing. See [Format Pax source](developer-workflow.md#format-pax-source) for
file selection, inline templates, and CI usage.

### Hot reloading

Development `pax-cli run` sessions reload compatible `.pax` template edits by
default. Pax Process Host rebuilds active targets after Rust changes. For
a direct run, restart the app and refresh a Web preview after rebuilding. See
[Hot reloading](developer-workflow.md#hot-reloading) for the mode matrix,
target boundaries, and project configuration.

### Web public files

Use a project-root `public/` directory for web-only files such as `robots.txt`
and well-known metadata. See [Web public files](targets-build-deploy.md#web-public-files)
for copying, live serving, reserved paths, and the distinction from app assets.

### Project Metadata

Configure titles, icons, Apple identity, and packaging values in
`[package.metadata.pax]` in `Cargo.toml`. See
[Project metadata](targets-build-deploy.md#project-metadata) for the supported
keys, target inheritance, and icon requirements.
Apple apps can also declare typed Info.plist values and signing entitlements;
see [Apple property lists and entitlements](targets-build-deploy.md#apple-property-lists-and-entitlements).

### Local release runs on iOS and iPadOS

Use `pax-cli run --release --target ios` or `--target ipados` for an optimized
simulator run. Connected-device runs also accept a device selector and Apple
development team. See [Local release runs](targets-build-deploy.md#local-release-runs)
for signing, device selection, and the boundary with App Store distribution.
