## Background

We're working on Pax, a user interface engine focused on: 1. language ergonomics, and 2. portable high performance

Pax programs are authored in a highly declarative DSL, pax-language, which is like React, if interpolated expressions were constrained to a spreadsheet-like "formula" functional DSL. ("expressions.")

Also unlike React, Pax includes a rendering engine, a portable self-contained runtime, with a wgpu backend that renders on the GPU across web, desktop, and mobile targets -- as well as a compositing system that transforms, masks, and occludes "native elements" (like iOS form controls, or web browser UI controls) in the same coordinate space as vectors and multimedia.

The result is a highly native and high-performance medium, with a high ceiling for creative expressiveness (vectors, animations, rendering effects) as well as logical complexity (Rust-driven application logic, future support for other programming languages, declarative high-performance expressions within templates.)

## Why?

To offer a high-bandwidth, language-first way to create user interfaces for any screen, like a modern, faster, easier reimagination of HTML and CSS.

Pax is intended to give machines and humans both a more creative medium, to expand the boundaries of how humans and computers can interact.

## Work channels

Adopt this workflow at the first release after 0.39.4, whether it is another
0.39.x or 0.40.0. At that handoff, agree with Zack which existing tasks to
carry forward. Don't reassign running tasks in anticipation of the change.

Run at most five active Pax channels on this workstation: 🟣 purple, 🔵 blue,
🟢 green, 🟠 orange and 🔴 red. Each has one standalone Codex Task and one
dedicated Git worktree. Start new worktrees from local `main` unless Zack
specifies another base. Reuse the task and checkout across assignments.
A channel can take one Linear issue, a parent and subtasks, a queue of
issues, or work without a ticket. A new ticket doesn't open a new channel.

- **Claim a color.** “You are the red channel” is enough to claim 🔴. Before
  starting a channel, check open Pax titles with `list_threads` and match
  them to `git worktree list`. A task waiting for review still owns its color.
  If Zack names no color, choose a free one. If his choice is taken, identify
  the owner and ask whether to use that task or another free color. If all
  five are taken or ownership is unclear, ask before proceeding. Don't start
  a sixth channel or substitute a subagent.
- **Maintain your own Codex title.** Use `set_thread_title` at assignment and
  whenever the focus changes. Put the color and a short, recognizable theme
  first: `🟣 Perf | PAX-1141 Scroll Reversals`. The suffix is optional. Show
  only the current issue when space allows, or just `🟣 Perf`. Keep the color
  for the channel's lifetime. Refresh the theme when it drifts. Check it at
  handoffs and periodically during long tasks. If renaming is unavailable,
  give Zack the intended title.
- **Switch work deliberately.** Check the branch, unmerged commits and local
  changes before switching issues. If unrelated work would land in the same
  merge, pause and coordinate the handoff with Zack.

## Pax Primer and Repo Map

Start with the local docs before inventing patterns.  The most useful entry points are:

- `pax-docs/book/src/getting-started.md` for CLI, project layout, targets, assets, and build/deploy basics.
- `pax-docs/book/src/template-language.md` for template syntax, element ordering, IDs, classes, and settings blocks.
- `pax-docs/book/src/data-binding-expressions.md` for PAXEL expressions and reactive bindings.
- `pax-docs/book/src/event-handling-rust.md` for Rust event handlers and state updates.
- [How Pax Runs](pax-docs/book/src/how-pax-runs.md#architecture-schematic) for the architectural overview and interactive schematic.
- The [full-sheet architecture PNG](pax-docs/book/src/images/pax-architecture.png) and the schematic's [source references](examples/fixtures/architecture-diagram/src/content.rs) for component responsibilities, causal connections, and established names. The PNG is a revisioned overview; check the referenced code before changing an engine contract. Capture provenance and refresh instructions live in the [example README](examples/fixtures/architecture-diagram/README.md#composed-raster-export); internal topology and design history are archived in [PAX-1010](https://linear.app/paxdev/issue/PAX-1010).
- `pax-docs/book/src/SUMMARY.md` for the full docs table of contents, including the API docs (generated from this codebase's code comments.)
- [Curated examples](examples/README.md) and [supporting fixtures](examples/fixtures/README.md) for code samples and working patterns.

These docs are also available by CLI: `pax-cli docs`

`pax-cli docs examples architecture-diagram` prints the diagram's implementation
source. The current architecture guide and PNG above provide its architectural reading path.

## Keeping documentation current

Review the docs for every user-facing change and include needed updates in
the same merge. This covers public APIs, Pax/PAXEL syntax, defaults, CLI
workflows, supported capabilities and fixes that change observable behavior.

- Before implementation, identify the affected human-facing articles through
  `pax-docs/book/src/SUMMARY.md`, relevant public API comments, and examples in
  `examples/*`. Search for old names, syntax, commands, and behavioral
  claims so related guidance does not quietly become stale. Check the README
  and CLI help when the change affects first-touch instructions or commands.
- Update the canonical human-facing article where a concept is taught. For a
  new capability, explain what a builder can do with it, show a small usable
  example, and state its limitations. Prefer a subsection in the relevant
  article and deliberate “read more” links over repeating explanations. For
  a new chapter or substantial restructuring, review the outline with Zack
  before drafting prose; routine factual corrections can proceed directly.
- Add a visual when it explains something better than prose alone. Capture a
  still for appearance or a short silent clip with a poster for motion, ideally
  from an existing example or harness. When trying the interaction is more
  instructive, embed a suitable [fixture](examples/fixtures/README.md) with
  [`<pax-example>`](pax-docs/scripts/README.md#local-preflight) and verify it
  in the article. Keep prose sufficient on its own. Skip redundant media.
- Save reusable captures in a durable location before handoff. Verify the
  saved copy and link it from the issue or release handoff for the changelog
  and docs. Include alt text, example, reproduction steps, revision, target,
  renderer, build mode and viewport.
- Keep public Rust `///` comments accurate and regenerate affected API
  reference output through the repository's docs tooling when needed. Edit
  the source comments rather than hand-editing generated API pages. Generated
  reference and internal design/spec documents serve different purposes from
  the public learning path; updating them does not replace needed article
  updates.
- Document the behavior that the current implementation and tests establish.
  Be explicit about target/backend restrictions, experimental or partial
  support, and debug/release differences. For renamed, removed, or changed
  behavior, update the old guidance and explain any migration a builder needs.
  Preserve existing deep-link anchors where practical; update navigation and
  inbound links when moving content.
- Keep documented snippets, commands, and canonical example source aligned.
  Compile or run changed examples and commands, using focused tests for
  semantic claims. Check both debug and release paths when the behavior
  crosses that boundary. When book content changes, run
  `mdbook build pax-docs/book` and check affected links and anchors. Report
  validation limits instead of implying untested targets or workflows passed.
- Include the documentation impact and checks in the handoff. If a change
  needs no human-facing docs update, briefly explain why. If documentation is
  blocked by an active editorial worktree or unresolved product decision,
  coordinate with Zack and identify the affected sections and remaining work;
  do not silently defer it or overwrite someone else's draft.
- Update documentation source for the applicable release. Publishing docs or
  changing already-published version snapshots requires its own authorization;
  it is not an automatic side effect of maintaining the source.

### Periodic docs audit and interactive review

Use this process for a broad documentation refresh. Routine library changes
still follow the focused documentation requirements above.

1. **Establish the baseline.** Start with `pax-docs/book/src/SUMMARY.md` and
   inspect Git history, including renames and per-file history, to find the
   last substantial revision. Chapters may have different baselines. Compare
   subsequent implementation changes with subsequent documentation changes;
   a recent docs commit alone does not establish feature coverage. Keep the
   baseline commits and a concise chapter-by-chapter add/edit/remove/verify
   inventory in the owning Linear ticket.
2. **Verify the current system.** Follow each relevant change into current
   code, tests, CLI help, and canonical examples. Distinguish landed behavior
   from proposals or unmerged branches, and preserve target, backend, and
   debug/release limits. Check related README and API guidance. Reconcile
   development that lands during the review before declaring coverage complete.
3. **Prepare one chapter at a time.** Default to the book's learning order.
   Correct facts and tighten prose before presenting the chapter. Respect the
   reader's time: teach what builders can do, show a usable example, and retain
   limitations that affect their choices. Remove repetition, incidental engine
   details, and obsolete development history; link to maintained references
   where deeper detail helps. Group related material under useful headings.
   Review outlines for new chapters or substantial restructuring with Zack,
   then move the canonical explanation and repair navigation and old bookmarks.
4. **Review the actual source with Zack.** Give a short account of meaningful
   changes, validation limits, and progress as reviewed/total chapters. Use the
   agreed diff-review surface, and open the updated file on disk in VSCode,
   rather than a temporary diff or copy. Verify it opened. Pause chapter edits
   while Zack reviews; reread the saved file before incorporating feedback or
   moving on. Preserve his edits and track reviewed, deferred, and unresolved
   items in Linear, not a repository progress file.
5. **Validate and refresh generated material.** Compile or run changed examples
   and commands, using focused checks for semantic claims and both debug and
   release when relevant. Build the book and check affected links and anchors.
   Regenerate API pages from Rust comments and keep both example bundles current,
   including packaged README changes. Use `{{pax-version}}` for release-dependent
   article snippets; see [dependency versions](pax-docs/scripts/README.md#dependency-versions-in-articles).
   Before a staging or release handoff, follow the
   [full local docs preflight](pax-docs/scripts/README.md#local-preflight), including
   fresh release builds of embedded examples. A book-only build does not verify
   those bundles. Keep preview output outside the checkout when cleaning up.
6. **Hand off the remaining work explicitly.** Record the reviewed scope,
   checks performed, untested targets, and ownership of any follow-ups in Linear.
   Coordinate separately owned website and release work without duplicating it.
   Treat local preflight and live-site review as separate checks; schedule the
   latter with the release owner. Leave commits, merges, and publication to the
   authorized workflow. Keep this process current as the review method evolves.

## Workstation Shell

Codex command shells are non-interactive and do not source `~/.zshrc`. This
workstation initializes its canonical Node toolchain through NVM in that file.
Before a Node-dependent command, source `~/.zshrc` and run `nvm use` in the
same shell; the repository's required version is recorded in `.nvmrc`. Do not
diagnose Node/npm availability from the inherited `PATH` alone.

## Windows and Linux EC2 builds

Before planning a GPU lab run, follow the [task sizing and build concurrency
guide](scripts/native-gpu-lab/SESSIONS.md#task-sizing-and-build-concurrency).
For cold release checks, try more Cargo jobs on the existing Linux size first.
On Windows, ask for approval of the disposable eight-vCPU trial before
selecting it. Record timings and utilization by phase. Never resize a retained
guest or run both lanes concurrently.

## Running Rust tests

Use `cargo test --quiet -p <package>` for routine package checks, with the
features the change exercises. Quiet mode keeps test counts and failure
diagnostics. If you need to summarize a longer run, save stdout and stderr
to a log, preserve the command's exit status, and include the failing test or
compiler error, its source location when available, and the log path.

Use a filter to investigate a known failure, for example
`cargo test --quiet -p pax-language --lib text::tests`. If the package suite
already gives the feedback you need, run it directly. After a focused fix,
verify the affected package and include the integration, target, or release
checks the change requires.

## Library Considerations

Because this is a foundation library and because we're focused on performance and reliability, we try to avoid certain kinds of hacks as much as possible.  Prefer correct solutions, and/or communicating with me to understand trade-offs in case a shortcut is merited.

New features are often proven on one "chassis" at a time (platform target.)  In the course of working on a chassis, if you discover a feature that seems to be missing support, do NOT hack a shortcut -- ask the user for clarification, as we may need to detour and implement a missing feature correctly.

**Binary baking maintenance callout** -- release builds now rely on baked program representations, not just the rich in-memory manifest.  Rule of thumb: if you touch manifest de/serialize behavior for anything the runtime needs in order to execute a program, audit the release cartridge path too unless the change is clearly debug-only or source-only.  More broadly, if you add or change anything that crosses the compiler/runtime boundary, expect to update the binary baking path as well.  Typical triggers include: new manifest fields that affect runtime behavior; new node kinds, control-flow semantics, property/value shapes, expression/PAXEL forms, timelines, event bindings, handler metadata, or asset references; and any change to component/type descriptors used by cartridge generation.  In practice, that usually means checking the `pax-manifest` rich and release binary encoders (`to_vec` and `to_release_vec`) and the separate `program_ir` path, plus the compiler's cartridge generation/templates and the corresponding roundtrip tests.  Designtime-only/source-only metadata should usually stay out of the release-baked format unless the runtime truly needs it.

**Take note of the pain points — in Linear, not the repo.** File concise raw
findings encountered during work as comments on
[PAX-1063 — Pain Points: rolling intake](https://linear.app/paxdev/issue/PAX-1063/pain-points-rolling-intake).
Use one comment per distinct finding: date, attempted action, expected versus
observed behavior, reproduction/evidence, relevant revision and target, and any
workaround or related ticket. Reply to an existing finding with additional
evidence rather than duplicating it. If a dedicated issue already owns the
problem, put the details there and link it from the intake when useful.

This is a reporting inbox, **not required or recommended advance reading for
new work**. During periodic triage, mark resolved/obsolete findings in replies
and move ongoing or repeated problems, with their report details, into dedicated
Pax Core tickets; reply with the destination link to mark them triaged. Keep
the rolling ticket open across tasks and triage passes. Preserve only rare,
broadly important proactive callouts here in `AGENTS.md`; distill settled user
guidance into the appropriate public docs.

Do not create or append to a source-controlled pain-points file or other agent
journal in the repository. If Linear is unavailable, report the finding in the
current chat and flag that filing is pending; do not create a local fallback.

## Writing Pax

* Authoring Pax happens in two layers:

  1. `.pax` templates delcaratively describe UI trees, layout, bindings, events, animation, and style.
  2. Rust files own application state, event handlers, data loading, platform-facing logic, and any kind of side-effects.

*Reactivity* -- Pax templates are grammatically constrained to be 100% declarative.  Dynamic logic is encoded in PAXEL, an expression language that is demarcated by `{...}`.  Since the language is side-effect free, Pax is able to update properties in a "spreadsheet-like" fashion, offering many architectural and performance benefits. While powerful, this paradigm requires approaching some things differently than you might with other toolkits.

  Pax's reactive loop is:

  1. Template (Pax) declares content and structural control flow
  2. Expressions (Pax) can bind Property values or map them through logical expressions into Template settings (PAXEL, pax's spreadsheet-formula-inspired, template-embedded expression language)
  3. Event bindings (Pax) route certain interrupts (e.g. clicks) to #4
  4. Event handlers (Rust) can perform arbitrary side-effects and set Properties, which updates content and rendering reactively

  `pax_runtime_api::properties::Property` also has mechanisms for programmatic subscription and integrating into the spreadsheet like DAG that drives Pax's reactive runtime and rendering engine.

*Element order and z-order* -- in Pax, elements "on top" of others in a file are "on top" in z-index.  E.g. `<Ellipse/><Rectangle/>` will render the ellipse on top of the rectangle in z-index.  This keeps the file spatially arranged in the same way one might e.g. arrange elements in the tree view of a visual design tool, or how one might imagine looking at a stack of cards on a table.  Check z-order before debugging layout math.

*Units* -- Pax offers first-class unit support for declaring property values.  For example `25px`, `25%`, `25deg`, `25rad`. `{100% - 25px}` is an expressive construct for filling a container minus a fixed amount, and you can group units, too `(some_property + 25)px`.  Rely on % for responsive sizing.

*Percentage positioning* -- unlike CSS left/top offsets, percentage `x`/`y` values also supply an implicit percentage anchor (clamped to 0–100%). For example, `x=50%` centers the element rather than placing its left edge halfway across the parent. Set `anchor_x=0%` / `anchor_y=0%` explicitly when positioning the element's top-left edge.

*Input coordinates* -- pointer event coordinates are window-space. Use `ctx.local_point(...)` to account for transforms and ancestor scrolling; its result is normalized local coordinates, so multiply by the node's bounds when pixel coordinates are needed.

## Hot reloading

Start each project's development preview with `pax-cli run --bg` from its
directory (Web by default). For another managed target, add `--target`, for
example `pax-cli run --bg --target macos`. When testing framework changes,
use this checkout's CLI, e.g. `target/debug/pax-cli run --bg --path examples/fixtures/increment`
from the monorepo root. For design iteration, add `--hot-reload=pax` to
override any project or environment setting. Keep the same server and app
running across compatible `.pax` edits to avoid Rust rebuilds. Leave the
preview available for review, then use `pax-cli stop` from the project when
finished with the session.

Pax Process Host manages Web and local desktop previews on macOS, Linux and
Windows, plus Apple mobile previews on macOS. A flagless run uses the same
host and keeps the terminal attached. Use `--fg` for direct foreground runs,
including on Linux machines without a systemd user manager.

Save compatible file-backed `.pax` edits (text, layout, bindings or styles)
and verify the change in the mounted preview. If parsing fails, fix the
reported location and save again in the same session.

A template edit needs a build when it introduces a component type or event
handler missing from the compiled app, changes a template Rust also embeds
with `include_str!` or `include_bytes!`, or changes the Web loading screen or
a template it uses. Editing Rust, including an inline Pax template, also
requires compilation. For managed runs, watch the project log for the rebuild
and verify the updated preview. Relaunch a native preview if it reports a new
build. For a direct run, rebuild and relaunch or refresh the browser.

On restart, managed Web and macOS previews can reuse a previous build after
a compatible template edit. The project log reports reuse or the reason for
rebuilding. See [Developer Workflow & Tools](pax-docs/book/src/developer-workflow.md#hot-reloading).

Rust logic replacement is no longer a supported workflow. `--hot-reload=all`
migrates to `pax` with a notice; `--hot-reload=logic` reports an error.

Use `--hot-reload=pax` or `--hot-reload=off`. The same values can be set with
`PAX_HOT_RELOAD` or `[package.metadata.pax.dev].hot_reload`; precedence is CLI,
environment, Cargo metadata, then the `pax` debug default. Release cartridges
always disable both reload lanes. The separate cartridge ABI remains in place
for platform linking and future replacement work.

## Creative fidelity

One of Pax's driving goals is to enable "creative fidelity" -- to enable an artist's creative vision to be expressed with the maximum possible quality and control. 

Whenever implementing a concept, spec, or comp, take an artist's pride in iterating until the details are captured, using Pax's artists' toolkit to execute the finest details.  

When a design calls for a logo but doesn't specify one, use the Pax logo as a placeholder, as in PAX POP-16.

Where details are not provided, take a conscious visual design pass, stepping through concept -> textual wireframe -> textual visuospatial design spec -> implemented Pax (iterated as needed via hot reloading and computer use)

For all projects, consider: 
 - motion, for example Disney's 12 principles of animation (@timeline enables this)
 - gradients, opacity, and masks as tools for adding depth and drama
 - Scroller as a host not just for spatial content, but for driving an orchestrated timeline for engaging expository or "kinetic" artistic content
 - responsive targets for any app -- consider breakpoints and shifts in content hierarchy, navigation, and touch vs. mouse.  `if` in `@settings` enables this kind of platform fine-tuning.
 - cogent visual identities: typography mapped to content hierarchies, themes, palettes, and moods. almost any app can benefit from encoding this data in a theme, which can be easily imported and applied with `ImportSettings`


## `pax-cli dev` AI + Developer tools

The pax-cli includes developer tools, designed for humans as well as AI use (for improving automated feedback loops.)

For example, you can take screenshots, read docs by CLI, take screenshot sequences (approx. watching a video, e.g. for an animation or interaction), trigger userland events like clicks/touches, and inspect scenes. 

Check `pax-cli dev --help` for a full rundown.

Use these tools liberally to progress your tasks with your own "eyes" and "fingertips".


## Linear and design review

For substantial work, clarify requirements and design with Zack and get any
required approval before implementation. Without a ticket, keep the discussion
and handoff in chat. Don't create an issue just to name a channel.

For each assigned issue, including subtasks:

1. Read the description, comments, status, labels, project and relations before
   editing. Treat the issue as the contract, resolving ambiguity against the
   current architecture and these instructions.
2. Mark the issue In Progress when work starts and In Review when ready.
   Leave queued issues unchanged. Zack manages other states. Don't close,
   cancel or materially rescope an issue without his explicit request.
3. Keep proposals, research and iterations in issue comments. Preserve history
   and approval checkpoints. The description holds the agreed scope and design.
   Post a concise update when asked or when a meaningful blocker isn't visible
   from the branch or PR. Reference the issue key in commits and PR descriptions.

If Linear is unavailable, keep notes in chat and flag pending updates. Keep
drafts, agent journals and raw findings out of source control. Reserve
`pax-docs/` for maintained guidance about the implemented system.

## Git and Commit Practice

- Keep changes scoped to the task. Do not mix opportunistic refactors with feature work unless the refactor is needed to make the feature correct.
- Preserve user work. If the tree is dirty, inspect overlapping files before editing and do not revert unrelated changes.
- The user will handle git commits and operations like rebases.
- Squash commits follow a convention of "summary commit message\n\n0e124312 commit 01's message\n33efa232 commit 02's message\n aefe2222 commit 03's message...".  for example:

```
    stacker animations

    7e51095bc wip: stacker transitions
    4466a83e1 docs
    086493641 cleaning
    e8d9546b7 tune animations and defaults
    6ddac75fc update AGENTS.md
 ```

- Follow the squash convention above when the user requests a squash.
- Include generated files only when they are required source artifacts or
  intentional docs assets. Keep caches, raw captures and build output out of Git.
- The User will occasional direct you to resolve a merge conflict.  When resolving conflicts, refer to your context for knowledge of intentional changes on the working branch.  Be sure to respect the changes made by the incoming branch, and splice logic to maintain both sets of intended changes (surfacing problematic areas for manual testing, if necessary). Don't allow work to be lost during merges, as this can be perniciously difficult to track down.

## Merge preparation

- Remove vestigial experiments, commented-out code, debug logging, temporary assets, and unused imports.
- Check the final diff against tests, examples and the
  [documentation checklist](#keeping-documentation-current) before handoff.
- If a partial implementation must stay, make the boundary explicit with a short comment or follow-up issue reference.
- Choose the narrowest check that verifies the change. Follow the [Rust test guidance](#running-rust-tests) for package checks and include broader validation for shared compiler/runtime changes.

## Disk space and cleanup

- **Treat `~/.codex/visualizations/` as disposable scratch space.** Anything
  there may be deleted without notice or backup. Use your task's directory
  only for regenerable output such as preview frames, traces and test renders.
  Keep source, prototypes and running projects in a worktree. Never depend on
  this directory for a live preview, a patch, a deliverable or review evidence.
  Save anything worth keeping in its intended home (the project, Linear or
  an agreed archive) and verify it there before sharing a durable link.
- **During work**, monitor free space and this worktree's build footprint.
  Reuse Rust caches across tickets when another build is likely. Prune redundant
  profiles, traces, frame sequences and recordings as you go, including your
  own visualization output. Limit cleanup to your task's files.
- **When moving from a fixture or example to the main project**, save any
  useful captures first. If the example has proved the feature and won't be
  rebuilt soon, remove only its own ignored `target/` directory. Verify the
  actual build path and ownership: many fixtures use the workspace target.
  If there's no dedicated target, skip this step. Keep the shared workspace
  and main project caches. Never clean a running build or preview.

### Pre-archive cleanup

After review and any [release handoff](scripts/RELEASING.md#partial-failure-and-recovery),
clean up both the checkout and the scratch files created outside it:

1. Identify this task's exact paths under `/private/tmp`, `/tmp`, `$TMPDIR`,
   `~/.codex/visualizations/` and any other scratch or custom build locations.
   Check for running processes, registered worktrees and references from
   other tasks' scripts. An idle benchmark may still need a baseline.
2. Preserve unique work and review evidence. If another task depends on a
   temporary file, coordinate a durable handoff and verify the replacement
   before removing the original. Leave uncertain paths alone and ask Zack.
3. When retiring the worktree, run `scripts/clean-temp-files.sh --dry-run`
   from its root. Review the list before running `scripts/clean-temp-files.sh`
   to remove ignored `target/` and `.pax/` directories in that checkout.
4. Separately remove this task's disposable builds, staging copies, logs,
   captures and traces outside the checkout. Never sweep a shared directory
   or another channel's files. Report any retained dependencies at handoff.

## Comments

- Use `///` for public Rust API documentation that should appear in generated docs.
- Use `//` for implementation notes, invariants, and short explanations of surprising code.
- Comments should explain why a choice exists, what invariant is being protected, or what external constraint is in play. Avoid repeating what the next line of code already says.
- Update or remove stale comments as part of the change that makes them stale, or when discovered in the course of adjacent work.

## Collaboration

- At the end of each relevant iteration, share the focused project's web preview, or run and share the platform target under development. For template-only edits, share the verified hot-reloaded preview. Build again when the change requires it or the user requests a fresh build artifact.
