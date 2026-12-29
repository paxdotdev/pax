use crate::{NavLogo, SiteTheme, WaveAction};
use pax_kit::*;

pub(crate) const DESKTOP_NAV_WIDTH: f64 = 474.0;

#[pax]
#[file("nav_link.pax")]
pub struct NavLink {
    pub url: Property<String>,
    pub target: Property<Target>,
    pub light_mode: Property<bool>,
    pub hovered: Property<bool>,
}

impl NavLink {
    pub fn enter(&mut self, _: &NodeContext, _: Event<MouseOver>) {
        self.hovered.set(true);
    }

    pub fn leave(&mut self, _: &NodeContext, _: Event<MouseOut>) {
        self.hovered.set(false);
    }
}

/// Shared navigation for the full website and the static blog's embedded header.
/// The owning shell supplies positioning and the homepage's portal-logo twin.
#[pax]
#[has_helpers]
#[file("site_header.pax")]
pub struct SiteHeader {
    /// The full site supplies a lens behind the foreground scroller.
    pub glass_backing: Property<bool>,
    pub light_mode: Property<bool>,
    /// Standalone blog headers own the preference; routed site headers inherit it.
    pub owns_theme: Property<bool>,
    pub updates_open: Property<bool>,
    pub menu_open: Property<bool>,
    pub menu_progress: Property<f64>,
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
    pub fn toggle_menu(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.menu_open.set(!self.menu_open.get());
    }

    pub fn dismiss_menu(&mut self, _: &NodeContext, _: Event<Click>) {
        self.menu_open.set_if_neq(false);
    }

    pub fn updates(&mut self, ctx: &NodeContext, _: Event<ButtonClick>) {
        self.menu_open.set_if_neq(false);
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
            compact.set_if_neq(bounds.get().0 < DESKTOP_NAV_WIDTH);
        };
        update();
        ctx.subscribe(&deps, update);

        let open = self.menu_open.local();
        let progress = self.menu_progress.local();
        ctx.subscribe(&[open.untyped()], move || {
            progress.cancel_transitions();
            progress.ease_to(
                if open.get() { 1.0 } else { 0.0 },
                Duration::Milliseconds(190.into()),
                EasingCurve::OutQuad,
            );
        });
    }
}
