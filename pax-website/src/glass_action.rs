use crate::{SiteTheme, WaveAction};
use pax_kit::*;

/// Action surface lit by the shell lights and any direct light in its section.
#[pax]
#[file("glass_action.pax")]
pub struct GlassAction {
    pub light_mode: Property<bool>,
    pub label: Property<String>,
    pub url: Property<String>,
    pub primary: Property<bool>,
    pub github: Property<bool>,
}
