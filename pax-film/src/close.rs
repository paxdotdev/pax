use pax_kit::*;

#[pax]
#[file("close.pax")]
pub struct Close {
    pub frame: Property<f64>,
    pub diameter: Property<f64>,
    pub stretch: Property<f64>,
}
