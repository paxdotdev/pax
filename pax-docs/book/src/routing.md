# Routing
<!-- summary: Organize screens around routes, navigate from templates or Rust, compose nested paths, and publish web route metadata. -->
<!-- tags: router, navigation, history, routes, metadata, control-flow -->

Routes connect locations to screens -- they are a way to _route_ an incoming request to the right part of your app. 

Pax's router is modeled as a finite state machine, with declarations of how to map routes and dynamic parameters into specific components and state.  Pax also supports nested routers, so individual portions of a screen can respond to routes hierarchically.

On web, routes follow the browser URL and
history. Native apps use the same route tree with an in-app location, without a user-facing nav bar to edit the route manually.

This chapter builds on [Templates](template-language.md),
[Events & Rust](event-handling-rust.md), and
[Components & Composition](components-composition.md).

## Example

Router Playground combines persistent navigation, nested routes, and inspectors
for the active route data. Open **Menu** in the narrow layout to find its screens.

<pax-example
  path="router-playground"
  title="Router Playground"
  height="760"
  files="src/route_outlet.pax,src/team_panel.pax,src/sidebar_nav.rs,src/route_inspector.rs,src/route_inspector.pax,src/lib.pax,src/lib.rs">
</pax-example>

Choose **Open standalone** to try navigation, Back, Forward, and reloading
with its own address bar. Visit a team member, team settings, and an unknown
path to compare the inspectors' route scopes.

The embedded example keeps its location in a `pax_route` query parameter,
leaving this documentation page's address unchanged. Standalone applications
use browser paths. For indexable pages, follow the static structure described
under [Web route metadata](#web-route-metadata).

## Routes and history

Three pieces work together:

- `Router` reads the current location and chooses a branch.
- `Route` declares a path and the content that belongs there.
- `Link` or Rust's `NodeContext::navigate_to` requests a new location.

On web, same-origin navigation in the current tab updates history without
restarting Pax, except for [server-owned paths](#server-owned-web-paths).
Back and Forward update the router too. Direct visits and reloads need
[hosting configured for those paths](#hosting-the-generated-routes).

## Basic shape

`Router` has no visual surface of its own. Place it inside the layout area
that should contain the selected screen.

Here is a small two-page application. In `src/lib.rs`:

```rust
use pax_kit::*;

pax_kit::runnable! { root: crate::App }

#[pax]
#[file("lib.pax")]
pub struct App {}
```

In `src/lib.pax`:

```pax
<Group x=24px y=24px width={100% - 48px} height={100% - 48px}>
    <Link width=100px height=36px url="/">
        <Text width=100% height=100% selectable=false>Home</Text>
    </Link>
    <Link x=120px width=100px height=36px url="/notes">
        <Text width=100% height=100% selectable=false>Notes</Text>
    </Link>

    <Group y=64px width=100% height={100% - 64px}>
        <Router>
            <Route path="/">
                <Text width=100% height=48px>A place for your ideas.</Text>
            </Route>
            <Route path="/notes">
                <Text width=100% height=48px>Your field notes.</Text>
            </Route>
            <Route default=true>
                <Text width=100% height=48px>This page could not be found.</Text>
            </Route>
        </Router>
    </Group>
</Group>
```

Run it with `pax-cli run --target web`. Follow the links, then use Back.
Replace each branch's text with your page component as it grows. Navigation
outside the router stays mounted when the page changes.

### Matching paths

Route patterns are literal strings. The supported forms are:

| Pattern | Matches |
| --- | --- |
| `/` | The root of the current router's scope. |
| `/notes` | That exact path. |
| `/teams/:team_id` | One segment captured as `team_id`. |
| `/teams/:team_id/*` | The team path and any remaining segments. |
| `default=true` | A fallback when no explicit path matches. |

A `*` must occupy the final segment. It can match an empty tail, so
`/teams/:team_id/*` also matches `/teams/design`. Without the `*`, a pattern
must consume the complete scoped path.

**The first matching explicit branch wins.** Put `/teams/new` before
`/teams/:team_id`, and broad catch-alls after specific routes. A default runs
only when all explicit branches fail, wherever it appears. Use one default
per router. With no match or default, the router shows nothing.

Leading and trailing slashes do not change how a route pattern matches its
scope. In a nested router, `members/:member_id` and `/members/:member_id`
both describe a local path; the leading slash does not escape to the root.

## Writing routes

### Links in templates

Wrap the visible content of a navigation control in a `Link`:

```pax
<Link width=200px height=44px url="/teams/design">
    <Text width=100% height=100% selectable=false>Open the design team</Text>
</Link>
```

The default target is `Target::Current`. Use `target=Target::New` when an
external web destination should open in a new browsing context:

```pax
<Link width=200px height=44px url="https://pax.dev" target=Target::New>
    <Text width=100% height=100% selectable=false>Visit Pax</Text>
</Link>
```

For a navigation label, set `selectable=false` on the `Text`. On macOS a
selectable label can take the click for text selection before it reaches
the link.

Children authored inside a `Link` receive hits in their authored order and
clicks bubble to the link. Empty space within its bounds also activates the
link. When a component places its caller's `slot()` inside an internal
`Link`, events from the projected content follow their authored parent chain.
Wrap the projected artwork in a `Link` at its authoring site if it should
activate that destination. For a purely decorative slot, a transparent
Rectangle authored in front of the artwork inside the link can give the
whole illustration the same destination. On the web, a native scroll
gesture can start on linked text.

On the web, when Pax dispatches a click or tap to a displayed `Link` during
the browser event, it requests navigation before that event returns. This
lets the browser open a new tab under its user-activation policy. Input
replayed after startup, timers, and asynchronous tasks can request navigation
later, when the browser's popup restrictions apply.

Give the wrapper and its content a useful interaction area. Link participates
in Pax's event system; see [Accessibility](accessibility.md)
for the current accessibility boundaries.

### Navigation from Rust

Use `navigate_to` after an action, or when Rust determines the destination.
For example, bind a button to this handler on your component:

```rust
impl App {
    pub fn open_team(&mut self, ctx: &NodeContext, _event: Event<ButtonClick>) {
        ctx.navigate_to(
            "/teams/design?view=board#activity",
            NavigationTarget::Current,
        );
    }
}
```

```pax
<Button width=180px height=36px
    @button_click=self.open_team>Open team</Button>
```

Use root-relative destinations such as `/teams/design` within the app.
On web, relative URLs resolve against the current application location,
including the virtual location in an embed, rather than the nearest router.
`settings` resolves differently from `/teams/design` and `/teams/design/`.

Same-origin `Current` navigation stays in Pax unless the path is server-owned.
Other origins and `New` destinations use ordinary browser navigation.
Route matching does not authorize access to data; enforce that in the system
that owns it.

### Server-owned web paths

A site can combine a Pax application with standalone documents such as a
static blog. Declare the paths that the HTTP server or CDN should resolve in
the application's `Cargo.toml`:

```toml
[package.metadata.pax.web]
server_owned_prefixes = ["/blog", "/downloads"]
```

Existing links and Rust handlers then use their ordinary URLs:

```pax
<Link url="/blog/pax-0-40-0/" target=Target::Current>
    <Text>Read the changelog</Text>
</Link>
```

This also applies to `ctx.navigate_to("/blog/", NavigationTarget::Current)`.
Pax loads the real URL in the current tab or embedded frame, preserving query
and fragment data. Leaving the app ends its current session; Back may restore
it from browser cache or start it again.

Prefixes match complete, case-sensitive path segments. `/blog` covers `/blog`
and its descendants, but not `/blogger` or `/Blog`. `/` delegates every path.
Use root-relative paths without wildcards, queries, fragments, whitespace,
backslashes, empty segments, or `.`/`..` segments. A trailing slash is allowed.

The default list is empty. This setting applies to debug and release web
builds; rebuild and restart after changing it. Custom entry HTML must retain
the generated `pax-web-config` script.

Configure production hosting separately. Serve these paths from
[public files](targets-build-deploy.md#web-public-files) or another origin.
`pax-cli run` serves existing files there and returns 404 for missing ones.
Avoid conflicting route metadata entries: public files cannot overwrite
generated application entries.

### Native locations

On native targets, current-target paths update an in-app location without
restarting Pax. `Link` and `navigate_to` both support this, including queries
and fragments. Web `server_owned_prefixes` do not affect native routing.

Use root-relative destinations for portable navigation. Native relative paths
resolve against the application location, not the nearest Router. Native
locations do not retain trailing slashes, so `child` after `/folder/` resolves
to `/child`. Native decoding also differs from browser URLs: `%2F` becomes a
path separator, while query `+` stays a literal plus. Repeated query values
remain separate.

On Windows and Linux, clicking selectable Text inside a Link navigates;
dragging selects text without navigating. External destinations require an
absolute URI such as `https://pax.dev`. `Target::New` cannot open a second
native Pax window. See [Desktop limits](targets-build-deploy.md#current-desktop-limits).

On Android, `?page=2` keeps the current path, and `#details` keeps its path and
query. System Back sends an `Escape` key-down first, allowing a handler to
close a modal with `prevent_default()`. Otherwise it returns to the previous
location or closes the Activity at the root. Activity recreation preserves
in-session history; process-death restoration preserves the latest saved
location, not application state.

Android opens HTTP, HTTPS, `mailto`, and `tel` externally. Relative links with
a non-current target resolve against the configured `site_url`.

Provide your own navigation controls and configure OS deep links separately.
An explicit destination works well for a portable “Back to team” control.

## The `route` binding

Inside the selected branch, Pax supplies a reactive `route` value. Its fields
describe this match:

| Field | Meaning |
| --- | --- |
| `route.location` | The structured location seen by this router. |
| `route.global_location` | The full application location. |
| `route.params` | Named captures from this branch's `:param` segments. |
| `route.remainder` | A list of path segments left for a nested router. |
| `route.consumed_segments` | The number of segments consumed before that remainder. |
| `route.is_exact` | Whether the remainder is empty. |

For example, inside `/teams/:team_id/*`:

```pax
<Text width=100% height=36px>{"Team: " + route.params.team_id}</Text>
```

Both location objects contain `path_segments`, `query`, and `fragment`.
For the web URL
`/teams/design/members/ada?tag=ui&tag=motion#activity`:

- The global path segments are `["teams", "design", "members", "ada"]`.
- `query` maps `tag` to `["ui", "motion"]`; repeated keys retain their values.
- `fragment` is an optional string containing `"activity"`, without `#`.

Query and fragment data can drive filters and other UI, but do not affect
path matching. Check optional values and missing keys, and encode user-supplied
values when constructing URLs. A fragment does not automatically scroll a
Pax Scroller; implement that behavior in your app. See
[Scrolling & Viewports](scrolling-viewports.md).

## Nested routers

A nested router receives the nearest ancestor route's remainder. This lets a
component own the routes beneath its part of the application.

For example, let the outer route supply the team identifier to `TeamPanel`:

```pax
<Router>
    <Route path="/teams/:team_id/*">
        <TeamPanel team_id={route.params.team_id} />
    </Route>
    <Route default=true>
        <NotFound />
    </Route>
</Router>
```

Declare `pub team_id: Property<String>` on `TeamPanel`. Its template can use
that property for persistent team chrome, while its own router chooses the
team's inner screen:

```pax
<Group width=100% height=100%>
    <Text width=100% height=40px>{"Team: " + self.team_id}</Text>
    <Group y=56px width=100% height={100% - 56px}>
        <Router>
            <Route path="/">
                <TeamOverview />
            </Route>
            <Route path="members/:member_id">
                <MemberDetail member_id={route.params.member_id} />
            </Route>
            <Route path="settings/*">
                <TeamSettings />
            </Route>
            <Route default=true>
                <TeamNotFound />
            </Route>
        </Router>
    </Group>
</Group>
```

The screen components here stand for your application's content. For
`/teams/design/members/ada`, scope changes in two steps:

| Router | Input segments | Captures | Remainder |
| --- | --- | --- | --- |
| Outer | `teams / design / members / ada` | `team_id = design` | `members / ada` |
| Team panel | `members / ada` | `member_id = ada` | Empty |

The inner `route.params` contains only its own captures. Passing `team_id`
explicitly keeps it available alongside `member_id`. `route.global_location`
remains the full location, and scoping preserves query and fragment data.

Use `path="/"` for the team overview and `default=true` for unknown subpaths.
The outer route's terminal `*` passes the remaining segments inward.

## Route state and lifetime

Pax uses the route declaration and its captured parameters to identify an
active route instance.

- Changing only query data, a fragment, or a catch-all remainder updates the
  existing instance's reactive route context.
- Changing a captured parameter creates a new instance. Moving from
  `/teams/design` to `/teams/engineering` creates a new team subtree.
- Changing to a different ordinary route keeps the old branch mounted and inert
  until the new screen can appear. Returning after the old branch finishes
  its exit generally creates it again.

A team shell can therefore keep local state while its nested router changes
screens. State that must survive leaving the team belongs above that route
or in application persistence. A store inside a route is cleared at final
unmount; see [Shared state](components-composition.md#shared-state-farther-down-the-tree).

Browser history records locations, not snapshots of every component's
properties. Do not rely on Back or a page reload to restore unsaved form state.

### Preparing a destination

By default an ordinary `Route` can prepare its first visible content across
frames. The location and history change immediately. Pax keeps
the old screen mounted for Back and stops accepting input on it, even if
the indicator is transparent or omitted. Keep controls that should remain
usable, such as a navigation bar, outside the outlet. Each screen keeps its
own matched `route` context. Both can still read and change shared state.

On Web the separate [reader article](#extracted-route-text) follows the URL.
The destination's controls stay out of keyboard navigation until the content
is ready and the loader has finished its exit.

When the destination is ready, its `@in` starts together with the previous
screen's `@out`. The old route finishes its exit behind the destination.
Keep navigation that should disappear under the indicator inside the route.
A viewport `Overlay` still paints above the outlet.
Releasing a press that began on the previous screen cannot
activate a replacement control under the pointer.
Going back while the destination is still preparing cancels it and keeps
the original screen mounted. Choosing a third screen replaces the pending
request. The same behavior applies to a fallback `Route` and to changes
within a nested router. Without a match or a fallback, the outlet empties.

After an ordinary deferred route finishes its exit, Pax removes its controls,
stops its watches and cancels node-scoped tasks. The usual unmount hooks run
in order during that turn, so keep them short. Releasing the old route's
bindings can take several more frames. Navigating back after the exit
creates a new instance even if cleanup is still underway.

Set the literal `deferred=false` on a branch that should mount synchronously
on navigation. It skips the indicator, preflight and inherited splitting.
An explicit `split=true` requires deferred mounting. Unselected routes
remain unmounted in either case.

To give ordinary routes a common [indicator](components-composition.md#loading-a-panel-or-route),
[preflight allowance](components-composition.md#preparing-a-subtree-with-deferred)
and [code splitting](components-composition.md#loading-code-on-demand) policy,
declare them once on their nearest `Router`. By default, preparation is
silent with zero extra time and all code available at startup.

```pax
<Router preflight=120ms split=true>
    <LoaderPax/>
    <Route path="/">
        <Home/>
    </Route>
    <Route path="/station/:id" preflight=0ms>
        <Loader>
            <StationIndicator station={route.params.id}/>
        </Loader>
        <Station name={route.params.id}/>
    </Route>
    <Route path="/about" split=false>
        <Loader/>
        <About/>
    </Route>
</Router>
```

Home uses the shared logo and bar. Station supplies its own indicator and
skips extra preflight. Both request code on demand in a Web release. About
keeps the allowance, ships with the app and suppresses the indicator.
Use `<LoaderBasic background=TRANSPARENT/>` for a bar over the old screen.

The same rule picks one indicator for a direct visit, an in-app link and
Back or Forward. The destination's declaration wins, followed by the
Router's, then the runnable's if this is its single top-level Router.
`<Loader/>` stops inheritance. With no declaration the route opens silently.
If a split download fails, a silent route still shows a local **Retry**.

A custom indicator receives the incoming match and a fresh `@loader` scope.
For example, `/station/North` passes `North` to `StationIndicator` even
on a cold visit. The real root component supplies its usual state and
bindings. On Web, an unambiguous literal path can start its download early.
The Router still selects the destination, including parameterized and
fallback routes. Returning to a route can skip the network transfer while
its new instance prepares.

When upgrading an existing app, check any code that expects the new screen
to mount as soon as the router selects it. Set `deferred=false` on that
route to keep synchronous selection. For a deferred route, put setup in
[`on_mount`](event-handling-rust.md#component-lifecycle) and start visible
motion with `@in`. Setup can run even if the screen never appears.
Rebuild any cached release cartridges with the updated toolchain so the
baked route definitions match the runtime.

```pax
<Router>
    <Route path="/">
        <Text>Home</Text>
    </Route>
    <Route path="/now" deferred=false>
        <Text>Live readings</Text>
    </Route>
    <Route default=true>
        <Text>Unknown station</Text>
    </Route>
</Router>
```

The router waits for UI preparation. A pending network request can outlive
that step. Show a loading state, give errors a retry action and let the
incoming component own a [replaceable request](application-lifecycle-async.md#load-retry-replace-and-cancel-a-request).
For a large result, put [Deferred](components-composition.md#preparing-a-subtree-with-deferred)
inside the branch that displays the data. The
[Tide log fixture](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/deferred-mount)
shows a nested route, retry and late replies.

The automatic default applies to ordinary `Route` branches. `RouteModal`,
`RouteCard`, `RouteCuboid` and custom route shells keep their own presentation
behavior. They can use `Deferred` in their bodies.

## Route branch kinds

Use an ordinary `Route` for mutually exclusive screens. `RouteCard` and
`RouteModal` add a retained background for route-driven overlays.

A card supplies its own sliding shell:

```pax
<Router>
    <Route path="/">
        <Home />
    </Route>
    <RouteCard path="/details" edge=RouteCardEdge::Trailing duration=300ms>
        <Details />
    </RouteCard>
</Router>
```

Navigating from Home to `/details` keeps Home mounted underneath. The card
slides from `Leading`, `Trailing`, `Top`, or `Bottom`. `duration` controls the
transition and `scrim_opacity` controls the background dimming.

`RouteModal` also retains the previous route and fades a scrim. Its content
owns its layout and [enter/exit motion](animation-motion.md); coordinate these
with the modal's `duration`.

Provide a close control that navigates to the background route. Returning
reveals its retained state. The scrim does not close the overlay automatically.
A direct visit has no previous screen to retain, so include the context that
screen needs or keep shared navigation outside the router.

### Cuboid route transitions

With [`pax-kit/3d`](targets-build-deploy.md#optional-runtime-capabilities) enabled,
`RouteCuboid` packages a directional quarter-turn with live content on the
turning faces. Use it under an ordinary `Router`, just like the other route
branch types:

```pax
<Frame width=100% height=100%>
    <Router>
        <RouteCuboid path="/" direction={self.direction} duration=1200ms>
            <Home width=100% height=100% />
        </RouteCuboid>
        <RouteCuboid path="/notes" direction={self.direction} duration=1200ms>
            <Notes width=100% height=100% />
        </RouteCuboid>
    </Router>
</Frame>
```

Declare `direction: Property<RouteCuboidDirection>` on the containing component.
`Left`, `Right`, `Up`, and `Down` describe the outgoing face's motion. Defaults
are `Left` and `1200ms`.

Use sibling cuboid branches with the same layout area. Each navigation samples
the destination's direction and duration; later changes apply to the next
navigation. Route selection and the URL update immediately. Non-positive or
non-finite durations settle immediately.

Navigation during a turn retargets from the current pose and velocity. Returning
to a still-mounted face preserves its state. Hidden faces may be reused for
new routes; after settling, only the selected route remains, subject to child
exit timelines. Keep lasting state outside this temporary retention.

Content fills the viewport at rest and needs its own opaque background.
The outer Frame clips the turning silhouette. Resizing updates all faces
together. Hidden faces remain mounted without exposing hit targets, while
visible native controls stay interactive.

This requires GPU spatial composition and the default orthographic camera.
Custom camera projections and spatially rotated ancestors are unsupported.
See [Cuboids with live face content](2d-and-3d.md#cuboids-with-live-face-content)
for geometry and native-layer limits, or try the
[Cuboid Router example](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/cuboid-router).

## Custom route branches

A custom route branch shares presentation across routes, such as a padded
panel or branded sheet. It is an ordinary component with properties, slots,
and timelines. `#[route_branch(...)]` identifies its path and fallback inputs.

For example, create `src/panel_route.rs`:

```rust
use pax_kit::*;

#[pax]
#[file("panel_route.pax")]
#[route_branch(path = "pattern", default = "fallback")]
pub struct PanelRoute {
    pub pattern: Property<String>,
    pub fallback: Property<bool>,
}
```

Here `pattern` and `fallback` are names chosen by the component author. The
attribute maps them to the router's existing contract. They could also be
named `path` and `default`, as in the standard branches.

Give it a `src/panel_route.pax` template that presents its caller's content:

```pax
<Group x=20px y=20px width={100% - 40px} height={100% - 40px}>
    slot()
</Group>
<Rectangle width=100% height=100%
    fill=rgb(246, 241, 230) corner_radius=16 />
```

Expose the type from your application's `lib.rs`:

```rust
pub mod panel_route;
pub use panel_route::PanelRoute;
```

Then use it directly under a router, in the layout area for the screen:

```pax
<Router>
    <PanelRoute pattern="/notes/:slug">
        <Text width=100% height=40px>{"Note: " + route.params.slug}</Text>
    </PanelRoute>
    <PanelRoute fallback=true>
        <Text width=100% height=40px>No matching note.</Text>
    </PanelRoute>
</Router>
```

The shell provides padding and a background; its slotted content receives
the `route` binding. See [Slots](components-composition.md#slots) for caller scope.

By default, a custom branch mounts synchronously and replaces the previous
active route. To give a replacement branch the same preparation policy as
[`Route`](#preparing-a-destination), declare a `deferred: Property<bool>`
with a default value of `true` and map it with
`#[route_branch(path = "pattern", default = "fallback", deferred = "deferred")]`.
The caller can then set `deferred=false` on a specific route.

To make a custom branch retain the previous route, add `modal = true` to
its attribute.

```rust
#[route_branch(path = "pattern", default = "fallback", modal = true)]
```

This is a policy for that branch **type**. It does not automatically add a
scrim, a close button, or an animation; the component supplies those parts.
Use the standard [RouteModal and RouteCard implementations](https://github.com/paxdotdev/pax/blob/main/pax-std/src/core/router.rs)
as examples of retained-route presentation.

Custom branches use the same matching, scope, and identity rules as standard
routes. For coordinated transitions,
[`ctx.route_presentation()`](api/internal/pax-runtime/api.md#route_presentation)
provides selection callbacks and temporary retention. A shell using
`retain(true)` must clip hidden content and eventually call `retain(false)`.
Capture weak handles in callbacks to avoid keeping retired instances alive.
`RouteCuboid` demonstrates this extension point.

## Web route metadata

A public web route also needs a title and description before someone
interacts with the app. Add literal `RouteMetadata` to the route that owns
that page:

```pax
<Router>
    <Route path="/" metadata=RouteMetadata {
        title: "Field notes",
        description: "A small home for observations and ideas.",
        index: true,
    }>
        <Home />
    </Route>
    <Route path="/notes/*" metadata=RouteMetadata {
        title: "Notes — Field notes",
        description: "Observations from the field.",
        index: true,
        social_image: "assets/notes-card.png",
        social_image_alt: "An open field notebook",
    }>
        <Notes />
    </Route>
    <Route default=true metadata=RouteMetadata {
        title: "Page not found — Field notes",
        description: "This page could not be found.",
        index: false,
    }>
        <NotFound />
    </Route>
</Router>
```

`title` and `description` must be nonempty string literals; `index` must be a
Boolean literal. `social_image` and `social_image_alt` are optional as a pair.
Supply the image at that asset path. Computed metadata is not supported.

Nested routes inherit the nearest metadata block. A replacement must provide
all required fields. Keep indexable route topology static: `if`, `for`, or
projected slots around those routes cause the web build to fail. Responsive
content can live inside a statically declared route.

### Site-wide values

Set the public site identity in the project's `Cargo.toml`:

```toml
[package.metadata.pax.web]
title = "Field notes"
site_name = "Field notes"
site_url = "https://notes.example.com"
social_image = "assets/site-card.png"
social_image_alt = "Field notes"
```

Route social images override the site-wide pair. `site_url` supplies canonical
and absolute social-image URLs. It must be an absolute HTTP(S) URL without a
query or fragment, and is required for release builds with indexable concrete
routes. Use your production URL and include the referenced images in deployment.

### Generated entries and indexing

The web build emits `route-metadata.json` and route-specific entry HTML for
concrete paths that have effective metadata. For the preceding example:

```text
.pax/build/release/web/
    index.html
    notes/
        index.html
    route-metadata.json
    …the rest of the application bundle
```

The entry documents contain the title, description, robots directive,
canonical URL when configured, and Open Graph/Twitter metadata. After
in-app navigation, the web interface updates the document head from the
catalog without restarting the Pax session.

Concrete and symbolic paths have different limits:

- A literal `/notes` can receive its own entry document.
- A terminal catch-all `/notes/*` can emit the concrete prefix `/notes`.
  Arbitrary deeper URLs do not become separate pages.
- A parameterized `/notes/:slug` remains symbolic. The compiler does not
  enumerate records or generate an entry document for every possible slug.
- At runtime, symbolic matches and catch-all tails receive `noindex` and no
  canonical link. An indexable directive applies only at the route's concrete
  path. Declare concrete routes for pages that need individually generated
  metadata.

The live screen renders when Pax starts. Unknown URLs initially receive the
fallback document's metadata; the app then applies its default route metadata.
The build does not generate a sitemap.

### Standalone Markdown pages

To publish a guide that works with JavaScript disabled, put the Markdown in
`public/guide.md` and add a concrete route inside your Router:

```pax
<Route path="/guide" metadata=RouteMetadata {
    title: "Field guide"
    description: "How to use Field notes."
    index: true
    markdown: "guide.md"
}/>
```

Add `"/guide"` to [`server_owned_prefixes`](#server-owned-web-paths) in
`[package.metadata.pax.web]`. The Web build emits `guide/index.html`
with the route metadata, headings, lists, links, and code. The page links to
`/guide.md` and opens without loading the Pax app or its Wasm. Deploy both files.
Use a literal non-root route and a path relative to `public/` with URL-safe
letters, digits, dots, underscores or hyphens in each segment. The default HTML
has no site theme. Raw HTML in Markdown is omitted.

### Extracted route text

Generated entries include [static page text](accessibility.md#reading-static-web-content)
for concrete routes. Extraction follows route matching and nested remainders;
it does not invent parameter values or application data.

The HTML article is available to browser readers and assistive technology
alongside the live scene. In-app navigation updates it from the route catalog;
a route without an extracted document reports that its text view is unavailable.
Its links work without WebAssembly. Serve the generated entries and review their
content; extraction does not guarantee search indexing.

### Hosting the generated routes

Serve a generated entry or real public file when it exists. For other
application paths, serve `/index.html` while preserving the requested browser
URL. A redirect to `/` would discard the location before the router reads it.

The in-app fallback cannot change the server's HTTP status, and the build
does not create a separate `404.html`. Keep missing assets separate from
application fallback.

Generated entries set an HTML base URL for loading the bundle. For subdirectory
hosting, browser paths, `site_url`, and the hosting prefix must agree. See
[Direct links and the base URL](targets-build-deploy.md#direct-links-and-the-base-url).

## Read more

- [Components & Composition](components-composition.md): page components,
  shared shells, and state ownership.
- [State & Properties](state-properties.md): reactive state that follows
  navigation.
- [Animation & Motion](animation-motion.md): enter and exit lifecycles.
- [Targets, Build & Deployment](targets-build-deploy.md): release output,
  direct links, and static hosting.
- [Router and standard route branch reference](api/pax-std/core/router.md)
  and [Link reference](api/pax-std/core/link.md): individual component fields.
