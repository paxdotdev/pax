use pax_kit::*;

pub mod primitive;
pub use primitive::WaveReading;

pax_kit::runnable! { root: crate::Samples }

#[pax]
#[file("samples.pax")]
pub struct Samples {
    pub density: Property<f64>,
    pub reading: Property<f64>,
    pub pinned_reading: Property<f64>,
}

impl Samples {
    pub fn increase(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.density.update(|density| *density += 1.0);
    }
}

#[pax]
#[file("wave.pax")]
pub struct WaveSample {
    pub label: Property<String>,
    pub density: Property<f64>,
    pub amplitude: Property<f64>,
}
