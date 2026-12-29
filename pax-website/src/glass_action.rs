use crate::{SiteTheme, WaveAction};
use pax_kit::*;

/// Hero and footer links swap the solid white and tinted glass faces with the panel theme.
#[pax]
#[file("glass_action.pax")]
pub struct GlassAction {
    pub light_mode: Property<bool>,
    pub label: Property<String>,
    pub url: Property<String>,
    pub primary: Property<bool>,
    pub github: Property<bool>,
}
