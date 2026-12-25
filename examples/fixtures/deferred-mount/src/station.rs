use crate::Requests;
use pax_kit::*;

#[pax]
#[file("station.pax")]
pub struct Station {
    pub name: Property<String>,
    pub status: Property<String>,
}

struct Request {
    owner: AsyncScope,
    current: Option<AsyncScope>,
}
impl Store for Request {}

impl Station {
    pub fn mount(&mut self, ctx: &NodeContext) {
        ctx.provide_store(Request {
            owner: ctx.async_scope().unwrap(),
            current: None,
        })
        .unwrap();
        self.request(ctx, 1600, self.name.get() == "South");
    }

    pub fn retry(&mut self, ctx: &NodeContext, _: Event<ButtonClick>) {
        self.request(ctx, 400, false);
    }

    fn request(&self, ctx: &NodeContext, delay: u64, fail: bool) {
        let status = self.status.clone();
        let endpoint = ctx
            .with_store::<Request, _>(|request| {
                let operation = request
                    .owner
                    .replace(&mut request.current, &status, "Loading".into())
                    .unwrap();
                operation
                    .completion(move |value| status.set(value))
                    .unwrap()
            })
            .unwrap();
        let result = if fail { "Offline" } else { "Ready" };
        ctx.with_store::<Requests, _>(|service| {
            service
                .0
                .push((ctx.elapsed_millis.get() + delay, endpoint, result.into()));
        })
        .unwrap();
    }
}
