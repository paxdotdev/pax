use pax_kit::*;

#[pax]
#[main]
#[file("lib.pax")]
pub struct Example {
    pub items: Property<Vec<i64>>,
    pub index: Property<usize>,
    pub observed: Property<String>,
}

impl Example {
    pub fn on_mount(&mut self, ctx: &NodeContext) {
        self.items.set(vec![10, 20]);
        let observed = self.observed.local();
        let selected: LocalProperty<i64> = paxel! {self.items[self.index]};
        ctx.watch(&selected, move |previous, current| {
            let from = previous.map_or_else(|| "initial".to_owned(), |v| v.to_string());
            observed.set(format!("{from} → {current}"));
        });
    }

    pub fn next(&mut self, _ctx: &NodeContext, _event: Event<Click>) {
        // Deliberately change only the index to exercise dependency invalidation.
        self.index.set((self.index.get() + 1) % 2);
    }
}
