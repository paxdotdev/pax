use crate::SiteTheme;
use pax_kit::*;

#[pax]
#[file("charcoal_panel.pax")]
pub struct CharcoalPanel {
    pub light_mode: Property<bool>,
    pub printed: Property<bool>,
}
