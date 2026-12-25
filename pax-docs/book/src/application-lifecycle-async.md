# Application Lifecycle & Async Work
<!-- summary: Initialize an application, choose dependency lifetimes, and load data with scoped native or browser futures, cancellation, and guarded result delivery. -->
<!-- tags: application, lifecycle, async, tokio, fetch, cancellation, services -->

Use Rust to configure your application and start work that should continue
while the interface stays responsive. Pax connects that work to the lifetime
of an application, a mounted node, or a replaceable operation.

This chapter builds on [Events & Rust](event-handling-rust.md) and
[State & Properties](state-properties.md). It covers setup, a complete request
example, and the ownership choices behind it.

## Application setup

Use a root initializer for startup configuration and dependencies. Select it
in `runnable!`:

```rust
use pax_kit::*;

pax_kit::runnable! { root: crate::Notes, init: init_notes }

#[pax]
#[file("lib.pax")]
pub struct Notes { pub title: Property<String> }

fn init_notes(cx: &InitContext) -> AppResult<Notes> {
    let _target = cx.target;
    Ok(Notes { title: Property::new("Field notes".into()) })
}
```

The initializer runs once on the UI thread. Pax mounts the value it returns.
Without `init:`, the root uses `Default::default()`. `InitContext` supplies
target facts; viewport bounds become available after mounting.

Keep initialization quick. Return a loading state and start asynchronous work
for data the app needs. Pax does not create an async runtime automatically.
See [Entry and mounting](targets-build-deploy.md#entry-and-mounting) for native
and web entry points.

<a id="services-and-application-lifetime"></a>

### Dependencies and application lifetime

Keep dependencies in ordinary Rust fields, constructor inputs, or component
stores. Use `#[pax(rust)]` for a field that should stay outside the template
value system. It still needs the component's `Clone`, `Debug`, and `Default`
behavior; `Option<Rc<Resources>>` is useful for initializer-supplied resources.
These fields cannot be bound from templates.

| Owner | Suitable state | Lifetime |
| --- | --- | --- |
| Component properties | Presentation and interaction state | Component instance |
| Lexical local store | Dependencies shared within a subtree | Providing node |
| Initialized root fields | Configuration, clients, shared state, executor clients | Application instance, across child remounts |

Use [component stores](components-composition.md#shared-state-farther-down-the-tree)
to share dependencies with descendants. `ctx.application()` provides weak
lifetime and cancellation access, without keeping a closed application alive.

<a id="managed-service-shutdown"></a>

### Executor and resource shutdown

Closing an application cancels scoped work, unmounts its tree, and starts
executor cleanup. The root and its dependencies remain allocated until cleanup
finishes. Rust destructors must return promptly; Pax cannot make a blocking
`Drop` asynchronous. See [Managed shutdown](api/pax-runtime-api/application_shutdown.md)
for shutdown integration.

On the Web, the host stops observing text sizes before it removes the
mounted elements. A late font or text measurement from a closing
application cannot send a resize event to the next application in that region.

## Asynchronous work

Event handlers start work and return so input and rendering can continue. Pax
wakes the UI when results are ready. Do not poll a channel from `@tick` or block
the UI loop with `Runtime::block_on`.

Pax does not choose an async runtime for you. Use `pax-tokio` with your native
Tokio runtime and `pax-web-async` with browser futures. Both adapters provide
scoped tasks and the same result-delivery helpers.

<a id="set-up-tokio"></a>

### Load, retry, replace, and cancel a request

This example fetches text from a URL. **Load / retry** starts a request;
pressing it again replaces the previous request. **Cancel** stops it. The
status property shows loading, the response, or an error. Cancellation revokes
the old request's permission to publish, so a late response cannot overwrite
the current status.

An incoming [Route](routing.md#preparing-a-destination) can start a request
in its mount handler while the previous screen is still interactive. Show a
loading or error state in the route. When data arrives, put a
[Deferred](components-composition.md#preparing-a-subtree-with-deferred)
inside the success branch if building the results would be expensive.
The request scope controls who may publish a reply. Deferred controls when the
new UI can appear.

Start with a [new Pax project](getting-started.md#quick-start). Keep its
`pax-kit` dependency and add these target-specific dependencies to `Cargo.toml`:

```toml
[target.'cfg(not(target_arch = "wasm32"))'.dependencies]
pax-tokio = "{{pax-version}}"
tokio = { version = "1", features = ["rt-multi-thread", "time", "net"] }
reqwest = { version = "0.11", default-features = false, features = ["rustls-tls"] }

[target.'cfg(target_arch = "wasm32")'.dependencies]
pax-web-async = "{{pax-version}}"
reqwest = { version = "0.11", default-features = false }
```

Replace `src/lib.rs` with:

```rust
use pax_kit::*;

#[cfg(not(target_arch = "wasm32"))]
use pax_tokio::Executor;
#[cfg(target_arch = "wasm32")]
use pax_web_async::Executor;

pax_kit::runnable! { root: crate::RequestDemo, init: init }

#[pax]
#[file("lib.pax")]
pub struct RequestDemo {
    pub url: Property<String>,
    pub status: Property<String>,
    #[pax(rust)]
    pub executor: Option<Executor>,
}

fn init(cx: &InitContext) -> AppResult<RequestDemo> {
    #[cfg(not(target_arch = "wasm32"))]
    let executor = {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?;
        Executor::owned(runtime, cx.lifetime())?
    };
    #[cfg(target_arch = "wasm32")]
    let executor = Executor::new(cx.lifetime())?;

    Ok(RequestDemo {
        url: Property::new(String::new()),
        status: Property::new("Enter a URL, then load it.".into()),
        executor: Some(executor),
    })
}

struct RequestSession {
    owner: AsyncScope,
    previous: Option<AsyncScope>,
    executor: Executor,
}
impl Store for RequestSession {}

impl RequestDemo {
    pub fn on_mount(&mut self, ctx: &NodeContext) {
        ctx.provide_store(RequestSession {
            owner: ctx.async_scope().unwrap(),
            previous: None,
            executor: self.executor.as_ref().unwrap().clone(),
        }).unwrap();
    }

    pub fn load(&mut self, ctx: &NodeContext, _: Event<ButtonClick>) {
        let url = self.url.get();
        ctx.with_store::<RequestSession, _>(|session| {
            let scope = session.owner.replace(
                &mut session.previous, &self.status, "Loading…".into(),
            ).unwrap();
            session.executor.for_scope(scope).unwrap()
                .spawn_into(&self.status, async move {
                    match fetch_text(&url).await {
                        Ok(text) => format!("Ready: {text}"),
                        Err(error) => format!("Error: {error}. You can retry."),
                    }
                }).unwrap();
        }).unwrap();
    }

    pub fn cancel(&mut self, ctx: &NodeContext, _: Event<ButtonClick>) {
        ctx.with_store::<RequestSession, _>(|session| {
            if let Some(scope) = session.previous.take() {
                scope.cancel();
                self.status.set("Cancelled.".into());
            }
        }).unwrap();
    }
}

async fn fetch_text(url: &str) -> Result<String, reqwest::Error> {
    reqwest::get(url).await?.error_for_status()?.text().await
}
```

And `src/lib.pax` with:

```pax
<Textbox x=24px y=24px width={100% - 48px} height=36px
    text=bind:url placeholder="https://your-service.example/message"/>
<Button x=24px y=76px width=140px height=36px
    @button_click=self.load>Load / retry</Button>
<Button x=180px y=76px width=100px height=36px
    @button_click=self.cancel>Cancel</Button>
<Text x=24px y=132px width={100% - 48px} height=160px>{self.status}</Text>

@settings {
    @mount: on_mount
}
```

Run `pax-cli run --target web` and enter the URL of a small text response from
your service. The browser requires that service to allow the page's origin
through CORS; an HTTPS page also needs an HTTPS endpoint. On macOS, the same
source runs with `pax-cli run --target macos`.

The executor belongs to the application. The store holds a scope captured
from the component's mount context, so button handlers share that component's
lifetime. `replace` cancels the previous operation **before** setting the new
loading state. `spawn_into` publishes the result only while its scope is live.
Unmounting the component cancels its requests too.

The `unwrap` calls assert that the initialized, mounted component still owns
its resources; request failures are displayed as ordinary state. Construct
Tokio I/O and timers inside the async block, where the executor is active.
UI callbacks do not implicitly enter Tokio.

## Choose ownership and result delivery

`spawn_into` publishes its return value to the supplied property. Cancellation
or unmount prevents late results from overwriting it. Keep the returned
`TaskControl` to cancel work or observe its status; dropping the handle does
not cancel the task.

`for_node(ctx)` uses the exact node in the context. In an inline button handler,
that is the button. For component lifetime, retain a scope from the component's
`on_mount`. Use `for_application(&app)` for work that should survive child
unmounts. Native futures must be `Send + 'static`; keep `NodeContext`,
`LocalProperty`, and `Rc` values on the UI thread.

Raw shared `Property` clones captured by `spawn` remain writable after scope
cancellation. Use `spawn_into` or a scope's guarded publisher when cancellation
must prevent further writes.

Use `spawn_with_completion(future, callback)` to update local state on the UI
thread after work finishes. For ordinary threads or callback APIs,
`scope.completion(callback)` provides a transferable, single-use endpoint.

Use `scope.channel(capacity, callback)` for ordered messages. Keep the returned
`UiSubscription`; dropping it closes the channel. Producers can use `try_send`
to handle `Full`/`Closed` errors, or await `send` for capacity. Closing the
lifetime can discard messages awaiting delivery. Keep UI callbacks short.

Task panics are reported separately from ordinary `Result<T, E>` failures in
unwinding builds. With `panic=abort`, including typical browser builds, a panic
terminates execution.

## Runtime ownership and target limits

`Executor::owned` takes ownership of a multithread Tokio runtime.
`Executor::borrowed(handle, lifetime)` leaves ownership with your code, which
must keep the runtime running through cleanup. Started `spawn_blocking` jobs
cannot be forcibly aborted; keep them bounded and cooperate with cancellation.

Scoped tasks created during initialization or mounting wait for host activation.
Template hot reload preserves root dependencies; node unmounts cancel their
scopes. Tasks spawned directly through the raw Tokio handle bypass Pax's tracking
and cancellation.

Browser futures run on the browser thread, may be non-`Send`, and use browser
timers and fetch. Their I/O implementations must release or abort external
resources when cancelled.

Backgrounding, browser suspension, and abrupt termination can interrupt work
without cleanup. Native networking also needs platform permissions, including
[macOS network entitlements](targets-build-deploy.md#apple-property-lists-and-entitlements)
when sandboxed. The [Async Workbench](https://github.com/paxdotdev/pax/tree/main/examples/fixtures/async-workbench)
records tested targets and build modes, with examples of streams, callbacks,
replacement, and application shutdown.

## Read more

Use [component stores](components-composition.md#shared-state-farther-down-the-tree)
to share dependencies, and [State & Properties](state-properties.md#shared-state-and-local-views)
for local and shared state. See the [async API](api/pax-runtime-api/async_runtime.md),
[native adapter](api/pax-tokio/index.md), and
[browser adapter](api/pax-web-async/index.md) for the full interfaces.
