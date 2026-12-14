use pax_kit::*;

// The camera, two hinged boards and the explanation are all sampled from
// the same local playhead. The number remains a separate app property.
#[pax]
#[file("book.pax")]
pub struct Book {
    pub frame: Property<f64>,
    pub count: Property<u32>,
    pub center: Property<f64>,
    pub high: Property<f64>,
    pub size: Property<f64>,
    pub yaw: Property<f64>,
    pub pitch: Property<f64>,
    pub roll: Property<f64>,
    pub fold: Property<f64>,
    pub shelf: Property<f64>,
    pub press: Property<f64>,
    pub touch: Property<f64>,
    pub spread: Property<f64>,
    pub call: Property<f64>,
    pub add: Property<f64>,
    pub state: Property<f64>,
    pub spines: Property<Vec<String>>,
    pub source: Property<Vec<BookToken>>,
}

struct BookClock(Property<f64>);
impl Store for BookClock {}

impl Book {
    pub fn mount(&mut self, ctx: &NodeContext) {
        ctx.provide_store(BookClock(self.frame.clone()))
            .expect("book clock");
        self.spines.set("I II III IV V VI VII VIII IX X XI XII XIII XIV XV XVI XVII XVIII XIX XX XXI XXII XXIII"
            .split_whitespace().map(str::to_owned).collect());
        self.source.set(typeset());
    }

    pub fn increment(&mut self, _: &NodeContext, _: Event<Click>) {
        let n = self.count.get();
        self.count.set(n + 1);
    }
}

#[pax]
#[file("book_cube.pax")]
pub struct NumberCube {
    pub value: Property<u32>,
    pub frame: Property<f64>,
    pub turn: Property<f64>,
    pub bank: Property<f64>,
}

impl NumberCube {
    pub fn mount(&mut self, ctx: &NodeContext) {
        let frame = ctx
            .with_store(|clock: &mut BookClock| clock.0.local())
            .expect("book clock");
        let deps = [frame.untyped()];
        self.frame
            .replace_with(LocalProperty::computed(move || frame.get(), &deps));
    }
}

#[pax]
#[file("book_invitation.pax")]
pub struct BookInvitation {}

#[pax]
#[file("book_spine.pax")]
pub struct BookSpine {
    pub numeral: Property<String>,
}

#[pax]
#[file("../examples/fixtures/circuit-board/src/circuit_logo.pax")]
pub struct BookFoil {
    pub fill: Property<Vec<Fill>>,
}

#[pax]
pub struct BookToken {
    pub row: usize,
    pub x: f64,
    pub y: f64,
    pub ink: usize,
    pub word: String,
}

// JetBrains Mono's 0.6 em advance keeps syntax colors aligned with the
// marker rectangles. Only the Rust argument list is folded.
fn typeset() -> Vec<BookToken> {
    let mut tokens = Vec::new();
    let mut line = |row, y, indent: usize, spans: &[(usize, &str)]| {
        let mut col = indent;
        for &(ink, word) in spans {
            tokens.push(BookToken {
                row,
                x: 65. + col as f64 * 39.6,
                y,
                ink,
                word: word.into(),
            });
            col += word.chars().count();
        }
    };
    line(0, 158., 0, &[(1, "<NumberCube")]);
    line(1, 244., 2, &[(0, "value={"), (1, "self"), (0, ".count}")]);
    line(
        2,
        330.,
        2,
        &[
            (2, "@tap"),
            (0, "="),
            (1, "self"),
            (0, ".increment "),
            (1, "/>"),
        ],
    );
    line(3, 574., 0, &[(1, "pub fn "), (0, "increment(…) {")]);
    line(
        4,
        660.,
        2,
        &[
            (1, "let "),
            (0, "n = "),
            (1, "self"),
            (0, ".count."),
            (2, "get"),
            (0, "();"),
        ],
    );
    line(
        5,
        746.,
        2,
        &[(1, "self"), (0, ".count."), (2, "set"), (0, "(n + 1);")],
    );
    line(6, 832., 0, &[(0, "}")]);
    tokens
}
