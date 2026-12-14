use pax_kit::*;

#[pax]
#[file("close.pax")]
pub struct Close {
    pub frame: Property<f64>,
    pub flourish: Property<f64>,
    pub rail: Property<f64>,
    pub wash: Property<f64>,
    pub proof: Property<f64>,
    pub address: Property<f64>,
    pub dot_x: Property<f64>,
    pub dot_y: Property<f64>,
    pub diameter: Property<f64>,
    pub exchange: Property<f64>,
}
