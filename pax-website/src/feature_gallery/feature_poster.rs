use super::instruments::InstrumentInk;
use pax_kit::*;

#[pax]
#[file("feature_gallery/feature_poster.pax")]
pub struct FeaturePoster {
    pub sleeve_only: Property<bool>,
}
