use pax_kit::*;

#[pax]
#[file("opening.pax")]
pub struct Opening {
    pub frame: Property<f64>,
    pub progress: Property<f64>,
    pub light_x: Property<f64>,
    pub light_y: Property<f64>,
    pub brightness: Property<f64>,
    pub reveal: Property<f64>,
    pub slide: Property<f64>,
    pub line: Property<f64>,
}
