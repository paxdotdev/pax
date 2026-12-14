use pax_kit::*;

#[pax]
#[file("ink_dot.pax")]
pub struct InkDot {
    pub base: Property<Color>,
    pub ink: Property<Color>,
    pub amount: Property<f64>,
    pub angle: Property<f64>,
}
