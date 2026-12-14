use crate::{NavLogo, SiteTheme, WaveAction};
use pax_kit::*;

/// Shared navigation for the full website and the static blog's embedded header.
/// The owning shell supplies positioning and the homepage's portal-logo twin.
#[pax]
#[has_helpers]
#[file("site_header.pax")]
pub struct SiteHeader {
    pub light_mode: Property<bool>,
    /// Standalone blog headers own the preference; routed site headers inherit it.
    pub owns_theme: Property<bool>,
    pub updates_open: Property<bool>,
    pub compact: Property<bool>,
    pub show_logo: Property<bool>,
    pub controls_visible: Property<bool>,
    /// Prepare the links while the shell parks its navigation clip offscreen.
    pub prepare_links: Property<bool>,
    pub font_url: Property<String>,
}

#[helpers]
impl SiteHeader {
    pub fn logo_height(compact: bool) -> f64 {
        if compact { 26.0 } else { 32.0 }
    }

    pub fn logo_width(compact: bool) -> f64 {
        Self::logo_height(compact) * 920.72 / 463.95
    }
}

impl SiteHeader {
    const COMPACT_LINKS_BREAKPOINT: f64 = 390.0;

    pub fn updates(&mut self, ctx: &NodeContext, _: Event<ButtonClick>) {
        if self.owns_theme.get() {
            // The blog hosts only the nav-sized island. Open the full website dialog.
            ctx.navigate_to("/?updates", NavigationTarget::Current);
        } else {
            self.updates_open.set(true);
        }
    }

    pub fn handle_mount(&mut self, ctx: &NodeContext) {
        if self.owns_theme.get() {
            crate::site_theme::connect_preference(ctx, &self.light_mode);
        }
        let bounds = ctx.bounds_self.clone();
        let compact = self.compact.local();
        let deps = [bounds.untyped()];
        let update = move || {
            compact.set_if_neq(bounds.get().0 <= Self::COMPACT_LINKS_BREAKPOINT);
        };
        update();
        ctx.subscribe(&deps, update);
    }
}
