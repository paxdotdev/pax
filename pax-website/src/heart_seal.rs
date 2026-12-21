use pax_kit::*;

/// A heart in relief on a pool of pink sealing wax.
#[pax]
#[has_helpers]
#[file("heart_seal.pax")]
pub struct HeartSeal {}

#[helpers]
impl HeartSeal {
    // Let the moving key catch the bevel without washing out the pigment.
    pub fn wax() -> Material {
        Material::custom(MaterialParams {
            ambient: Property::new(0.82),
            diffuse: Property::new(0.28),
            specular: Property::new(0.36),
            roughness: Property::new(0.18),
            frosted: Property::new(0.32),
            ..Default::default()
        })
    }
}
