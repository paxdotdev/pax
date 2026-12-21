# What is Pax?
<!-- summary: Pax's authoring model, runtime, targets, and current maturity. -->
<!-- tags: foundations, mental-model, rust, paxel, targets -->

Pax is a language-first GUI framework for Rust. A Pax application combines
declarative `.pax` templates, reactive properties and PAXEL expressions, Rust
application logic, and a portable runtime. You can build for web browsers,
macOS, iOS, and iPadOS, with alpha support for Android, Windows, and Linux.

Pax combines application structure with direct control over layout, vector
drawing, composition, and motion. Its language keeps those visual choices close
to the state and interactions that drive them.

If you already know you want to try it, go directly to
[Getting Started](getting-started.md). That chapter stands on its own.

## A language built for interfaces

A Pax component usually has two source layers: a Rust type and a `.pax`
template. The template declares the component's interface tree, layout,
styling, bindings, control flow, event routing, responsive choices, and motion.
The Rust type exposes application state and owns handlers, data access,
platform integration, and other imperative work.

Inside a template, PAXEL expressions derive values from reactive properties.
They can combine values, choose between alternatives, perform unit arithmetic,
and feed the result into content, layout, styling, or animation. PAXEL is
side-effect-free: it describes relationships between values rather than a
sequence of commands.

For example, a Rust handler can load data and update a property, while a
template expression derives the label or color to display. Read the template
and Rust file together to understand a component's behavior.

## Try it: Increment Cube

Click or tap the cube with the pink tag. It rolls and lands on **1**. Tap again before it settles:
each tap adds one to the count and winds up the roll. Without GPU rendering,
the same interaction updates a flat silver counter.

<pax-example path="increment-cube" title="Increment Cube" height="540" files="src/lib.pax,src/lib.rs,src/room.pax,src/invitation_tag.pax,src/motion.rs,src/input.pax,src/input.rs,src/example.pax"></pax-example>

Open `src/lib.pax` to see how one template describes all six faces.
Each face reads its label from state; the cube reads its rotation from state,
too. In `src/lib.rs`, the Rust handler increments the count and starts the roll.
The template doesn't need a separate instruction to redraw.

<a id="try-it-living-quilt"></a>

For a layered scene that uses the same authoring model, try
[Living Quilt in Compositing & Effects](compositing-effects.md#living-quilt).

## The Pax authoring loop

The central loop has four beats:

1. A `.pax` template declares the interface and binds an event.
2. PAXEL expressions derive visible values from reactive properties.
3. An interaction invokes a Rust handler.
4. The handler updates a property, and Pax updates the parts of the interface
   that depend on it.


```text
 .pax template ──renders──> interface ──event──> Rust handler
       ▲                                           │
       │                                           │ sets
       └── PAXEL derives visible values ◀── reactive properties
```

When the property changes, Pax invalidates the values that depend on it and
reevaluates them when needed. Like a spreadsheet, changing an input updates
the formulas that use it. Rust can also construct computed properties and
subscriptions directly when an application needs a relationship or effect
beyond the template.

The later chapters separate these responsibilities in more detail:
[Templates & UI Structure](template-language.md) covers the declarative
tree, [Data Binding & Expressions](data-binding-expressions.md) covers PAXEL,
[State & Properties](state-properties.md) covers the reactive graph, and
[Events & Rust](event-handling-rust.md) covers the imperative
side of the loop.

## One interface model, multiple native targets

The same templates, properties, and Rust logic can be used across targets.
Each target has a platform adapter, called a *chassis*, that connects the
runtime to rendering, input, native elements, and platform services.

| Application targets | Current scope |
| --- | --- |
| Web browsers | Runs through WebAssembly, with GPU and CPU rendering paths. |
| macOS, iOS, and iPadOS | Native Apple applications with GPU rendering. |
| Android, Windows, and Linux | Alpha native hosts with target-specific requirements and limits. |

Web and desktop development are supported from macOS, Debian/Ubuntu Linux,
and Windows; Apple targets require a suitable macOS and Xcode environment.
[Getting Started](getting-started.md#prepare-your-workstation) covers workstation
setup. [Targets, Build & Deployment](targets-build-deploy.md#targets-and-workstations)
lists the requirements and limitations for each target.

Web builds select WebGPU when browser policy permits and initialization
succeeds, with Vello CPU as the software fallback. Effects such as lighting
and GPU shaders need fallback choices when the CPU renderer is selected.
[Compositing & Effects](compositing-effects.md#cpu-effect-fallbacks) explains
how to make those choices.

Pax also integrates native elements where platform behavior matters. Native
text, form controls, and scrolling can share a scene and coordinate space with
rendered shapes, images, paths, and motion. Native elements have their own
clipping, masking, and styling limits, described in
[User Interface Controls](user-interface-controls.md) and
[Compositing & Effects](compositing-effects.md).

[How Pax Runs](how-pax-runs.md) explains how the compiler, runtime, and chassis
bring these parts to the screen.

## Why choose Pax?

Pax draws on HTML, XAML, and React for the idea that an interface can be
described in terms of its parts. Visual Basic and Delphi are touchstones for
how directly a control can connect to code. Flash and the Nintendo
Entertainment System are influences for a different reason: an interaction
can be worth making for the way it moves, sounds, or feels.

The language is designed for ambitious user interfaces. Structure, reactive formulas,
units, event bindings, conditional settings, and declarative motion live close
to the elements they affect. Rust handles application logic and integration
with existing libraries and services.

Components, state, routing, and responsive layout can share a scene with
paths, gradients, masks, native controls, and animation. You can build a form,
an interactive visualization, or a richly animated interface using the same
authoring model.

The [developer tools](developer-workflow.md) support template hot reload,
scene inspection, screenshots, and repeatable event-driven checks. These make
it possible to test changes in the running application during development.

## Current scope and maturity

Pax is ready for building. It remains pre-1.0, so APIs can
evolve, some areas are still limited, and feature or backend maturity can vary
by target. Evaluate the capabilities your application needs on its intended
devices and rendering backends before shipping.

Rust is the current application language. Native text and controls supply platform
editing and selection. See [Accessibility](accessibility.md)
for current keyboard behavior, image-alternative limitations and reader annotations.

The framework, language, compiler, runtime, CLI, hot reload, source mapping,
inspection, screenshots, and event-driving infrastructure ship as open source
in the [Pax repository](https://github.com/paxdotdev/pax).

## Start building

[Install the CLI, create a project, and run it](getting-started.md).

If you prefer to explore before installing, browse the
[repository examples](https://github.com/paxdotdev/pax/tree/main/examples)
and return to the authoring loop above when you want to understand how their
templates and Rust code fit together.
