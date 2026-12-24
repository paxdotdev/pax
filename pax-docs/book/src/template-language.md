# Templates and UI structure
<!-- summary: Read a Pax template, set values, arrange elements, and share settings. -->
<!-- tags: templates, syntax -->

A Pax template describes a component's interface: the elements it contains,
their properties, and their connections to state and events.

## Reading a template

A component usually pairs a Rust type with a `.pax` file. For a main component
called `Notes`, the Rust declaration can be as small as:

```rust
use pax_kit::*;

pax_kit::runnable! { root: crate::Notes }

#[pax]
#[file("lib.pax")]
pub struct Notes {}
```

`#[pax]` makes the type a Pax component, `runnable!` selects it as this
application's root, and `#[file("lib.pax")]` names its template. Here is that template:

```pax
<Group x=24px y=24px width=320px height=160px>
    <Text x=24px y=24px width={100% - 48px} height=36px
        style={font_size: 24px, fill: rgb(32, 40, 48)}>Field notes</Text>
    <Text x=24px y=72px width={100% - 48px} height=48px
        style={font_size: 16px, fill: rgb(72, 80, 88)}>A place for your next idea.</Text>
    // The background is behind the text above it.
    <Rectangle width=100% height=100%
        fill=rgb(246, 241, 230) corner_radius=12
    />
</Group>
```

Tags name components in PascalCase. Elements can contain children, receive
text between their tags, or use a self-closing tag such as `<Rectangle />`.
Here, the `Group` gives its children a shared 320-by-160-pixel layout area.
Each child's position and percentage dimensions are relative to that area.
A template can also have several root elements.

Keep comments between elements or settings. Pax accepts `//`, `/* ... */`,
and `<!-- ... -->` comments.

Templates can also be embedded in Rust with `#[inlined(...)]`. See
[Components & Composition](components-composition.md) for defining reusable
components.

## Static page text on the web

Use `///@reader.h1` through `///@reader.h6` to mark headings in the generated
web article, and `///@reader.ignore` to omit a subtree. See
[Reading static web content](accessibility.md#reading-static-web-content)
for an example, component contracts, and extraction limits.

## Setting values

An attribute such as `width=320px` assigns a property on an element. Some
properties are common across elements, including position and size; others,
such as `text` or `corner_radius`, belong to the receiving component.

The shape of the value tells you how it is supplied:

| Form | Example | Meaning |
| --- | --- | --- |
| Literal | `text="Field notes"` | Use this value directly. |
| Value with a unit | `width=320px` or `width=100%` | Express a dimension in pixels or relative to the parent. |
| Expression | `width={100% - 48px}` | Derive the value with PAXEL. |
| State binding | `text={self.title}` | Read the containing component's `title` property reactively. |
| Event binding | `@click=self.activate` | Invoke the component's `activate` handler when the event occurs. |
| Read/write binding | `text=bind:title` | Connect a supporting control's value to the component's property in both directions. |

`self` refers to the component whose template you are editing. Declare its
properties and handlers in Rust. When `title` changes, `text={self.title}`
updates the text. `<Textbox text=bind:title />` also writes edits back to `title`.

See [Data Binding & Expressions](data-binding-expressions.md) for expression
syntax, [State & Properties](state-properties.md) for declaring properties,
and [Events & Rust](event-handling-rust.md) for writing handlers.

## Text bodies

`Text`, `Button`, `Handwriter`, `Toast`, and `ConfirmationDialog` accept text
between their opening and closing tags:

```pax
<Text width=240px height=40px>Hello, world.</Text>
<Button width=180px height=40px>Continue</Button>
<Text width=240px height=40px>{"Hello, " + self.name}</Text>
```

A body is either literal text or one complete `{...}` expression. Interpolation such as
`Hello {self.name}` is not supported; put the entire string expression in braces.
Text bodies cannot be mixed with child elements or template control flow.

Bodies assign an ordinary property: `Text.text`, `Button.label`,
`Handwriter.text`, `Toast.message`, `ConfirmationDialog.text`, or a custom
component's [content receiver](components-composition.md#receiving-text-content).
Attribute forms still work. Use either the body or its receiving attribute on
a tag, not both. Like an inline attribute, a body overrides shared settings.

### Whitespace and literal characters

Inline bodies preserve spaces. For multiline text, put the opening and closing
tags on their own lines. Pax removes the first and last blank lines and the
common indentation, preserving extra indentation and line breaks:

```pax
<Text width=320px height=80px>
    First line
        Four intentional spaces on this line
    Last line
</Text>
```

An empty or whitespace-only ordinary body supplies no value, leaving defaults
and settings in effect. Use `{""}` to assign an empty string explicitly.

Write literal `<`, `{`, `}`, and `&` as `&lt;`, `&#123;`, `&#125;`, and `&amp;`.
Pax also accepts `&gt;`, `&quot;`, `&apos;`, and Unicode references such as
`&#233;` or `&#x1F680;`. Quotes, apostrophes, and backslashes need no escaping
in ordinary text bodies.

### Exact text with raw strings

Use a raw string expression for exact whitespace, literal markup, or embedded
code. The formatter leaves its contents unchanged:

```pax
<Text width=320px height=80px>{r#"  Keep these two spaces.
    Keep these four, too. <Text>{name}</Text> & \n"#}</Text>
```

Raw strings leave character references and backslashes literal. Add hashes
to the delimiters (`r##"..."##`, for example) if the text contains `"#`.
They also work in attributes and are useful inside `#[inlined(...)]` when
prose contains punctuation Rust would otherwise parse as tokens.

Text bodies do not enable Markdown. See
[Markdown content](text-fonts-images.md#markdown-content) for the explicit switch
and target limitations.

## Element order

Earlier siblings appear in front of later siblings. "The top element is on top." In the panel above, both
text elements are in front of the rectangle. Moving the rectangle before the
text would put its opaque fill over the words.

Think of the template as a stack of layers: foreground first, background last.
Use `x`, `y`, `width`, and `height` to position and size elements, or a container
such as `Stacker` to arrange them. See [Layout & Responsiveness](layout-responsiveness.md)
for layout tools and [Compositing & Effects](compositing-effects.md) for clipping
and masks.

## IDs and classes

Inline values keep a small element easy to read. As settings become reusable,
give elements a class and collect those settings in an `@settings` block:

```pax
<Group id=panel x=24px y=24px>
    <Text class="heading" x=24px y=24px width={100% - 48px}
        height=36px>Field notes</Text>
    <Text class="body" x=24px y=72px width={100% - 48px}
        height=48px>A place for your next idea.</Text>
    <Rectangle class="surface" width=100% height=100% />
</Group>

@settings {
    #panel {
        width: 320px
        height: 160px
    }
    .heading {
        style: {
            font_size: 24px
            fill: rgb(32, 40, 48)
        }
    }
    .body {
        style: {
            font_size: 16px
            fill: rgb(72, 80, 88)
        }
    }
    .surface {
        fill: rgb(246, 241, 230)
        corner_radius: 12
    }
}
```

This produces the same panel. Tags use `=` for assignments; the settings block
uses `:`. The nested `style` object groups properties of the text style.

Use an `id` to address an individual node within the template, and a class for
settings that several elements can share. `#panel` selects `id=panel`;
`.heading` selects elements with `class="heading"`. The supported selectors
inside `@settings` are these ID and class forms.

Settings belong to the component's template. A class on a child component's
tag can configure that child instance; the child's internal template has its
own settings. Explicit sharing is covered in [Imported settings](#imported-settings).

### Multiple and reactive classes

A single class is a string. Multiple classes use one ordered string list:

```pax
<Rectangle class=["surface", "selected"] />
```

Within the component's local settings, matching classes apply in the order
listed on the element. Later classes can override earlier ones, matching ID
settings apply after those classes, and inline values apply last. If several
blocks use the same selector, their source order decides which comes later.

For example, inline `fill=WHITE` wins over a `fill` from `.surface`, `.selected`,
or an ID selector. Use a class for values a theme should be able to change.

Class bindings can be reactive too. If the containing component exposes a
boolean `selected` property, it can choose the class list:

```pax
<Rectangle class={self.selected ? ["surface", "selected"] : "surface"} />
```

An expression may return a string or a list of strings. An empty string or list
means no classes. A string names one class: use `["surface", "selected"]`,
not `"surface selected"`, for two. Duplicate names keep their final position.

Class names start with an ASCII letter or underscore and may contain ASCII
letters, digits, underscores, or hyphens. Invalid names are ignored with a
runtime warning. Give an element one `class` attribute; `class` cannot be set
inside `@settings` or `@timeline`.

## Conditional settings

Settings can respond to a condition while keeping the same elements in the
tree. For example, this panel has a fixed width in a wide viewport and leaves
a 24-pixel margin on each side in a narrow one:

```pax
<Group class="panel" x=24px y=24px height=160px>
    <Rectangle class="surface" width=100% height=100% />
</Group>

@settings {
    .panel {
        width: 320px
    }
    .surface {
        fill: rgb(246, 241, 230)
        corner_radius: 12
    }
    if @viewport.width < 600 {
        .panel {
            width: {100% - 48px}
        }
    }
}
```

The condition is a boolean PAXEL expression. Below a 600-pixel viewport width,
the conditional setting overrides the earlier `.panel` width. At 600 pixels
or wider, the panel returns to 320 pixels.

Use `else if` and `else` for additional branches. Conditions can also use
component state or built-in globals such as `@ios`, `@macos`, and `@landscape`.
The viewport describes the application window; percentages in the assigned
width still resolve against the element's parent. See
[Layout & Responsiveness](layout-responsiveness.md) for choosing responsive
rules for nested components.

Place conditions around selector blocks. Inside a selector, use an expression
such as `width: {self.expanded ? 320px : 160px}`. To add or remove elements,
use [structural `if`](components-composition.md#conditional-content) in the
template tree.

## Imported settings

`ImportSettings` lets a component use settings provided by other components.
This is useful for sharing a palette, typography, or other coordinated choices.
The provider subtree supplies settings without drawing its own interface.

For example, declare a provider alongside the main component in Rust:

```rust
#[pax]
#[file("paper_theme.pax")]
pub struct PaperTheme {}
```

Its `paper_theme.pax` file can supply the panel's surface settings:

```pax
<Group />

@settings {
    .surface {
        fill: rgb(232, 240, 226)
        corner_radius: 18
    }
}
```

Add the provider to the panel's template, keeping the visible elements as
siblings of `ImportSettings`:

```pax
<ImportSettings>
    <PaperTheme />
</ImportSettings>

<Group x=24px y=24px width=320px height=160px>
    <Text x=24px y=24px width={100% - 48px} height=36px
        style={font_size: 24px, fill: rgb(32, 40, 48)}>Field notes</Text>
    <Rectangle class="surface" width=100% height=100% />
</Group>
```

The rectangle receives `.surface` from `PaperTheme`. The import applies to
elements authored in the containing component's template. A child component
manages imports for its own internal template.

For ordinary settings, the layers are applied in this order:

1. The containing component's local settings.
2. Imported providers, in provider order.
3. Inline values on the element.

Later layers override earlier ones. Within a provider, the same class-list and
ID ordering applies. An imported class can therefore override a local ID setting.
List providers in the order you want them applied.

A provider can have reactive properties. Expressions in its settings use its
own `self`, so changing the provider's state updates the shared palette.
A slot can supply imports from its caller, while a nested component owns its
internal imports. Changing an `if` or `for` updates the active providers in order. A
theme control can switch palettes while other components are still mounting.
If startup defers an element's mount, its mount handler sees the current
imported settings.

Unchanged settings retain their bindings. Removed settings fall back to the
remaining layers or the property's default. Import changes do not rerun mount
handlers, in either debug or release builds.
See [PAXEL's `@base`](data-binding-expressions.md#base) for building on an earlier
property value.

Add a transition to ease changes to the effective imported settings:

```pax
<ImportSettings transition=SettingsTransition::Ease(400ms, TransitionCurve::InOutQuad)>
    <PaperTheme />
</ImportSettings>
```

An element that first appears during a transition starts at the target values.
Elements already on screen continue animating from their current values.
Without `transition`, updates are immediate. See
[Automatic settings transitions](animation-motion.md#automatic-settings-transitions)
for supported properties and interruption behavior.

## Read more

Templates also support structural `if` and `for` blocks, child projection with
`slot(...)`, and motion with `@timeline`. Continue with
[Components & Composition](components-composition.md)
and [Animation & Motion](animation-motion.md) as you encounter those needs.

For working with values, [Data Binding & Expressions](data-binding-expressions.md)
is the next step. To keep source formatting consistent as you edit, use
[`pax-cli fmt`](developer-workflow.md#format-pax-source).
