use pax_kit::pax_engine::pax_runtime::{
    BaseInstance, ExpandedNode, InstanceFlags, InstanceNode, InstantiationArgs,
};
use pax_kit::*;
use std::rc::Rc;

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
    pub shade: Property<f64>,
    // Local depth scale divided by relative camera distance.
    pub parallax: Property<f64>,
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

// Solid inputs skip subtree capture, so the spines keep their native text.
// Only the rear pass is occluded by the moving book.
#[pax]
#[primitive("pax_film::book::LibraryLightInstance")]
pub struct LibraryLight {
    pub frame: Property<f64>,
    pub shelf: Property<f64>,
    pub foreground: Property<bool>,
}

static LIBRARY_LIGHT: ShaderProgram = ShaderProgram {
    label: "LibraryLight",
    passes: &[ShaderPass {
        label: "Window light",
        source: concat!(
            "const warm_window = true; const light_divisor = 1.0;\n",
            include_str!("book_light.wgsl"),
        ),
        parameters: &[
            ShaderParameter {
                name: "seconds",
                ty: ShaderParameterType::Float,
            },
            ShaderParameter {
                name: "shelf",
                ty: ShaderParameterType::Float,
            },
            ShaderParameter {
                name: "foreground",
                ty: ShaderParameterType::Float,
            },
            ShaderParameter {
                name: "window_origin",
                ty: ShaderParameterType::Vec2,
            },
        ],
        inputs: [ShaderInput::SolidColor([0; 4]); 2],
        downsample: 1,
    }],
};

pub struct LibraryLightInstance {
    base: BaseInstance,
}

impl InstanceNode for LibraryLightInstance {
    fn instantiate(args: InstantiationArgs) -> Rc<Self> {
        Rc::new(Self {
            base: BaseInstance::new(
                args,
                InstanceFlags {
                    invisible_to_slot: false,
                    invisible_to_raycasting: true,
                    layer: Layer::Canvas,
                    is_component: false,
                    is_slot: false,
                },
            ),
        })
    }

    fn base(&self) -> &BaseInstance {
        &self.base
    }

    fn resolve_debug(
        &self,
        f: &mut std::fmt::Formatter,
        _: Option<&ExpandedNode>,
    ) -> std::fmt::Result {
        f.debug_struct("LibraryLight").finish()
    }

    fn shader_effect(&self, node: &ExpandedNode) -> Option<ShaderEffect> {
        let parameters = node.with_properties_unwrapped(|light: &mut LibraryLight| {
            vec![
                ShaderValue::Float((light.frame.get() / 60.0) as f32),
                ShaderValue::Float(light.shelf.get() as f32),
                ShaderValue::Float(u8::from(light.foreground.get()) as f32),
                ShaderValue::Vec2([0., 0.]),
            ]
        });
        Some(ShaderEffect {
            program: &LIBRARY_LIGHT,
            parameters: vec![parameters],
            outset: 0.0,
            lighting: None,
        })
    }

    fn property_requires_occlusion_recompute(&self, _: &str) -> bool {
        false
    }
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
                x: 95. + col as f64 * 39.6,
                y,
                ink,
                word: word.into(),
            });
            col += word.chars().count();
        }
    };
    line(0, 174., 0, &[(1, "<NumberCube")]);
    line(1, 260., 2, &[(0, "value={"), (1, "self"), (0, ".count}")]);
    line(
        2,
        346.,
        2,
        &[
            (2, "@tap"),
            (0, "="),
            (1, "self"),
            (0, ".increment "),
            (1, "/>"),
        ],
    );
    line(3, 612., 0, &[(1, "pub fn "), (0, "increment(…) {")]);
    line(
        4,
        698.,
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
        784.,
        2,
        &[(1, "self"), (0, ".count."), (2, "set"), (0, "(n + 1);")],
    );
    line(6, 870., 0, &[(0, "}")]);
    tokens
}
