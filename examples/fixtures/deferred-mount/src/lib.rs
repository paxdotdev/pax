use pax_kit::*;

mod station;
#[allow(unused_imports)]
use station::Station;

pax_kit::runnable! { root: crate::TideLog }

#[pax]
#[file("tide_chart.pax")]
pub struct TideChart {}

#[pax]
#[file("station_indicator.pax")]
pub struct StationIndicator {
    pub station: Property<String>,
}

impl StationIndicator {
    pub fn retry(&mut self, ctx: &NodeContext, _event: Event<ButtonClick>) {
        if let Some(loader) = ctx.loader() {
            loader.retry();
        }
    }
}

#[pax]
#[file("lib.pax")]
pub struct TideLog {
    pub clicks: Property<usize>,
    pub note: Property<String>,
    pub expanded: Property<bool>,
    pub discarded: Property<usize>,
}

// The simulated service outlives its clients. Intentionally deliver even after
// navigation or retry so the receiving scope has to reject stale results.
#[derive(Default)]
struct Requests(Vec<(u64, Completion<String>, String)>);
impl Store for Requests {}

impl TideLog {
    pub fn mount(&mut self, ctx: &NodeContext) {
        ctx.provide_store(Requests::default()).unwrap();
    }

    pub fn tick(&mut self, ctx: &NodeContext) {
        let now = ctx.elapsed_millis.get();
        ctx.with_store::<Requests, _>(|requests| {
            for (_, reply, value) in requests.0.extract_if(.., |(due, _, _)| *due <= now) {
                if reply.complete(value).is_err() {
                    self.discarded.update(|n| *n += 1);
                }
            }
        })
        .unwrap();
    }

    pub fn count(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.clicks.update(|n| *n += 1);
    }

    pub fn expand(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.expanded.set(!self.expanded.get());
    }

    pub fn home(&mut self, ctx: &NodeContext, _: Event<ButtonClick>) {
        ctx.navigate_to("/", NavigationTarget::Current);
    }

    pub fn north(&mut self, ctx: &NodeContext, _: Event<ButtonClick>) {
        ctx.navigate_to("/station/North", NavigationTarget::Current);
    }

    pub fn south(&mut self, ctx: &NodeContext, _: Event<ButtonClick>) {
        ctx.navigate_to("/station/South", NavigationTarget::Current);
    }

    pub fn now(&mut self, ctx: &NodeContext, _: Event<ButtonClick>) {
        ctx.navigate_to("/now", NavigationTarget::Current);
    }
}
