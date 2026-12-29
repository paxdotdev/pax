#![allow(unused_imports)]

use pax_kit::*;

const DARK_INK: &str = "11110F";
const LIGHT_INK: &str = "FCF9F2";

const PANEL_ALPHA: i32 = 194;

fn glass_tint(light: bool, alpha: i32) -> Option<Color> {
    let [r, g, b] = if light { [252, 249, 242] } else { [37, 37, 37] };
    Some(Color::rgba(r.into(), g.into(), b.into(), alpha.into()))
}

#[pax]
#[has_helpers]
#[file("site_theme.pax")]
pub struct SiteTheme {
    pub light_mode: Property<bool>,
    pub editorial_align: Property<TextAlignHorizontal>,
    pub on_glass: Property<bool>,
}

#[helpers]
impl SiteTheme {
    /// Monochrome foundation, matching Living Quilt's warm logo and gray tiles.
    pub fn ink(light: bool) -> Color {
        Color::from_hex(if light { LIGHT_INK } else { DARK_INK })
    }
    pub fn surface(light: bool) -> Color {
        Color::from_hex(if light { "F1EEE7" } else { "191919" })
    }
    pub fn raised(light: bool) -> Color {
        Color::from_hex(if light { "E4E1D9" } else { "242424" })
    }
    pub fn paper(light: bool) -> Color {
        Color::from_hex(if light { "171715" } else { "FCF9F2" })
    }
    pub fn muted(light: bool) -> Color {
        Color::from_hex(if light { "555550" } else { "B3B3B3" })
    }
    pub fn rule(light: bool) -> Color {
        if light {
            return Color::rgba(23.into(), 23.into(), 21.into(), 52.into());
        }
        Color::rgba(252.into(), 249.into(), 242.into(), 42.into())
    }

    /// Neutral action color; chromatic accents belong to contours and proof.
    pub fn signal(light: bool) -> Color {
        Self::paper(light)
    }
    // Paired face and emission inks: the face carries contrast on ivory; the
    // brighter tints are reserved for narrow rims, glints and scattered light.
    pub fn daylight_ink(hue: usize) -> Color {
        Color::from_hex(["007F9E", "C22181", "A86D00"][hue % 3])
    }
    pub fn daylight_light(hue: usize) -> Color {
        Color::from_hex(["00D8F4", "FF38A6", "FFD129"][hue % 3])
    }
    /// Satin-white glass: leave headroom for both the moving sheen and the colored rim.
    pub fn frosted_face() -> Fill {
        Fill {
            paint: Property::new(Paint::Solid(Color::from_hex("ECF0F2"))),
            material: Property::new(Material::frosted(0.58)),
            opacity: Property::new(0.64.into()),
        }
    }

    pub fn action_face(light: bool) -> Fill {
        if light {
            Self::signal(true).into()
        } else {
            Self::frosted_face()
        }
    }

    pub fn action_effects(gpu: bool) -> bool {
        gpu && cfg!(feature = "app")
    }

    pub fn white_action(strength: f64) -> Fill {
        let press = (strength.clamp(0.0, 1.0) * 42.).round() as u8;
        let shade = |r: u8, g: u8, b: u8| (r - press, g - press, b - press);
        Fill {
            paint: Property::new(polished_paint([
                (0.0, shade(245, 244, 243)),
                (0.22, shade(255, 255, 254)),
                (0.50, shade(252, 251, 249)),
                (0.89, shade(224, 225, 228)),
                (1.0, shade(235, 235, 236)),
            ])),
            material: Property::new(Material::unlit()),
            ..Default::default()
        }
    }

    pub fn action_label(primary: bool, light: bool, gpu: bool) -> Color {
        // The light theme's primary button still uses a black fallback without glass.
        if !primary || (light && Self::action_effects(gpu)) {
            Self::paper(light)
        } else {
            Self::ink(light)
        }
    }

    pub fn source_tab_face(light: bool, gpu: bool) -> Option<Fill> {
        if !Self::action_effects(gpu) {
            return Some(Self::action_face(light));
        }
        (!light).then(|| Self::white_action(0.0))
    }

    pub fn source_tab_tint(light: bool) -> Option<Color> {
        light.then(|| Self::action_tint(true, 0.0))
    }

    pub fn panel_glass(light: bool, shader: bool) -> Option<Color> {
        // The shader reserves 20% of the face for transmitted light.
        glass_tint(light, if shader { 242 } else { PANEL_ALPHA })
    }

    pub fn nav_glass(light: bool) -> Option<Color> {
        // Keep the dark links legible even over the darkest artwork.
        glass_tint(light, if light { PANEL_ALPHA } else { PANEL_ALPHA / 2 })
    }

    pub fn secondary_ink(light: bool, glass: bool) -> Color {
        if glass {
            Color::from_hex(if light { "343430" } else { "E5E5E2" })
        } else {
            Self::muted(light)
        }
    }

    pub fn action_tint(light: bool, strength: f64) -> Color {
        let shift = 24.0 * strength.clamp(0.0, 1.0);
        let [r, g, b] = if light {
            [255.0 - shift, 254.0 - shift, 250.0 - shift]
        } else {
            [14.0 + shift, 18.0 + shift, 28.0 + shift]
        };
        Color::rgba(r.into(), g.into(), b.into(), 242.into())
    }

    pub fn cta_fill(surface: Fill) -> Fill {
        Fill {
            opacity: Property::new(1.0.into()),
            ..surface
        }
    }

    /// A narrow reflection on dark glass keeps the white label readable during the hero sweep.
    pub fn obsidian() -> Material {
        Material::custom(MaterialParams {
            ambient: Property::new(0.65),
            diffuse: Property::new(0.08),
            specular: Property::new(0.55),
            roughness: Property::new(0.025),
            metallic: Property::new(0.0),
            ..Default::default()
        })
    }

    /// Subtle cut planes beneath the real strip reflection, not a chrome bevel.
    /// This remains opaque paint; edge refraction is intentionally separate.
    pub fn obsidian_paint() -> Paint {
        polished_paint([
            (0.0, (43, 47, 54)),
            (0.43, (31, 35, 42)),
            (0.44, (23, 26, 32)),
            (0.85, (28, 32, 39)),
            (1.0, (36, 40, 47)),
        ])
    }

    pub fn glass_face(white: bool) -> Fill {
        if white {
            return Self::frosted_face();
        }
        Fill {
            paint: Property::new(Self::obsidian_paint()),
            material: Property::new(Self::obsidian()),
            ..Default::default()
        }
    }
}

// The Pax property is authoritative while mounted, including changes from Paxflix.
// Document routes and the blog's independent header restore the same preference.
pub(crate) fn connect_preference(ctx: &NodeContext, light_mode: &Property<bool>) {
    #[cfg(target_arch = "wasm32")]
    {
        let Some(window) = web_sys::window() else {
            return;
        };
        let storage = window.local_storage().ok().flatten();
        let root = window.document().and_then(|doc| doc.document_element());
        // Safari reveals the document beyond the fixed canvas as its toolbar
        // collapses. Keep the loader's black backdrop until the page takes over.
        if let Some(doc) = window
            .document()
            .filter(|d| d.get_element_by_id("mount").is_some())
        {
            if let (Some(el), Ok(style)) = (&root, doc.create_element("style")) {
                style.set_text_content(Some(&format!(
                    "html[data-pax-theme=dark] {{ --site-ink: #{DARK_INK}; }}
                     html[data-pax-theme=light] {{ --site-ink: #{LIGHT_INK}; color-scheme: light; }}
                     html[data-pax-theme]:has(#mount > .pax-mount[data-pax-loading=active]) {{
                         background-color: var(--site-ink);
                     }}
                     html[data-pax-theme] body, html[data-pax-theme] #mount {{ background-color: inherit; }}"
                )));
                let _ = el.append_child(&style);
            }
        }
        let mode = light_mode.local();
        if let Some(saved) = storage
            .as_ref()
            .and_then(|s| s.get_item("pax-site-theme").ok().flatten())
        {
            // The first DOM/storage sync below reads this graph immediately;
            // a shared write would not reach it until the next import.
            mode.set_if_neq(saved == "light");
        }
        let update = move || {
            let value = if mode.get() { "light" } else { "dark" };
            if let Some(el) = &root {
                let _ = el.set_attribute("data-pax-theme", value);
                if el.has_attribute("data-theme") {
                    let _ = el.set_attribute("data-theme", value);
                }
            }
            if let Some(s) = &storage {
                let _ = s.set_item("pax-site-theme", value);
            }
        };
        update();
        ctx.subscribe(&[light_mode.untyped()], update);
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (ctx, light_mode);
}

fn polished_paint(stops: [(f64, (u8, u8, u8)); 5]) -> Paint {
    Paint::LinearGradient(LinearGradient {
        start: (Size::Percent(0.0.into()), Size::Percent(0.0.into())),
        end: (Size::Percent(0.0.into()), Size::Percent(100.0.into())),
        stops: stops
            .into_iter()
            .map(|(position, (r, g, b))| GradientStop {
                position: Size::Percent((position * 100.0).into()),
                color: Color::from_rgba_0_1([
                    r as f64 / 255.0,
                    g as f64 / 255.0,
                    b as f64 / 255.0,
                    1.0,
                ]),
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "app")]
    #[test]
    fn nav_light_clock_keeps_thirty_samples_and_a_twelve_second_sweep() {
        let mut samples = (0..120)
            .map(|tick| nav_light_sample(tick * 1000 / 120))
            .collect::<Vec<_>>();
        samples.dedup();
        assert_eq!(samples.len(), 30);
        assert_eq!(nav_light_sample(12_000), 12_000.0);
    }

    #[cfg(feature = "app")]
    #[test]
    fn restored_scroll_is_quiet_but_movement_before_first_delivery_counts() {
        crate::scroll_story::with_scroll_context(|ctx, settle| {
            let offset = Property::new(896.);
            let motion = IdleMotion::default();
            ctx.elapsed_millis.set(100);
            motion.observe_scroll(ctx, &offset);
            settle();
            assert_eq!(motion.0.borrow().until, 0);
            let moving = IdleMotion::default();
            moving.observe_scroll(ctx, &offset);
            offset.set(897.);
            settle();
            assert_eq!(motion.0.borrow().until, 100 + SCROLL_SETTLE_MS);
            assert_eq!(moving.0.borrow().until, 100 + SCROLL_SETTLE_MS);
            ctx.elapsed_millis.set(200);
            offset.set(897.);
            settle();
            assert_eq!(motion.0.borrow().until, 100 + SCROLL_SETTLE_MS);
        });
    }

    #[cfg(feature = "app")]
    #[test]
    fn idle_effects_resume_without_replaying_scrolled_time() {
        let mut clock = IdleClock::default();
        clock.hold(100);
        assert_eq!(clock.elapsed(220), 100);
        clock.hold(220);
        assert_eq!(clock.elapsed(370), 100);
        assert_eq!(clock.elapsed(405), 135);
        clock.hold(410);
        assert_eq!(clock.elapsed(500), 140);
    }

    fn luminance(color: Color) -> f64 {
        let rgba = color.to_rgba_0_1();
        let linear = |c: f64| {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        linear(rgba[0]) * 0.2126 + linear(rgba[1]) * 0.7152 + linear(rgba[2]) * 0.0722
    }

    #[test]
    fn cta_opacity_is_absolute_and_does_not_change_the_source_tab_fill() {
        for dark_face in [false, true] {
            let source = SiteTheme::action_face(dark_face);
            let original = source.opacity.get();
            let cta = SiteTheme::cta_fill(source.clone());
            assert!((cta.opacity.get().to_float_0_1() - 1.0).abs() < 1e-6);
            assert_eq!(source.opacity.get(), original);
        }
    }

    #[cfg(feature = "app")]
    #[test]
    fn action_labels_follow_the_face_on_glass_and_fallbacks() {
        assert_eq!(
            SiteTheme::action_label(true, true, false),
            SiteTheme::ink(true)
        );
        assert_eq!(
            SiteTheme::action_label(true, false, true),
            SiteTheme::ink(false)
        );
        assert_eq!(
            SiteTheme::source_tab_tint(true),
            Some(SiteTheme::action_tint(true, 0.))
        );
        assert_eq!(SiteTheme::source_tab_tint(false), None);
        for light in [false, true] {
            let ink = SiteTheme::action_label(light, light, true);
            assert_eq!(ink, SiteTheme::paper(light));
            let label = luminance(ink);
            for strength in [0., 1.] {
                let face = luminance(SiteTheme::action_tint(light, strength));
                assert!((face.max(label) + 0.05) / (face.min(label) + 0.05) >= 4.5);
            }
        }
    }

    #[test]
    fn white_actions_share_frost_and_leave_headroom_above_the_base_paint() {
        for face in [SiteTheme::glass_face(true), SiteTheme::action_face(false)] {
            let Paint::Solid(color) = face.paint.get() else {
                panic!("expected a single glass color")
            };
            // Even over pure black the translucent face must carry its dark label.
            let alpha = face.opacity.get().to_float_0_1();
            assert!((0.55..0.70).contains(&alpha));
            let [r, g, b, _] = color.to_rgba_0_1();
            let base = luminance(Color::from_rgba_0_1([r * alpha, g * alpha, b * alpha, 1.0]));
            assert!((base + 0.05) / (luminance(SiteTheme::ink(false)) + 0.05) >= 4.5);
            let Material::Lit(material) = face.material.get() else {
                panic!("expected frosted glass")
            };
            assert!(material.frosted.get() > 0.0);
            assert_eq!(material.specular.get(), 0.0);
        }
    }

    #[test]
    fn daylight_letter_faces_contrast_with_ivory_and_curtain_folds() {
        for hue in 0..3 {
            let ink = luminance(SiteTheme::daylight_ink(hue));
            assert!(luminance(SiteTheme::daylight_light(hue)) > ink);
            for surface in [SiteTheme::ink(true), Color::from_hex("DFDCD6")] {
                assert!((luminance(surface) + 0.05) / (ink + 0.05) >= 3.0);
            }
        }
    }

    #[test]
    fn text_palette_has_readable_contrast_in_both_modes() {
        for light in [false, true] {
            for foreground in [SiteTheme::paper(light), SiteTheme::muted(light)] {
                for background in [
                    SiteTheme::ink(light),
                    SiteTheme::surface(light),
                    SiteTheme::raised(light),
                ] {
                    let (a, b) = (luminance(foreground.clone()), luminance(background));
                    assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5);
                }
            }
        }
    }
}

#[cfg(feature = "app")]
pub(crate) struct ReducedMotion(pub LocalProperty<bool>);
#[cfg(feature = "app")]
impl Store for ReducedMotion {}

// Animating a light can force a full tile copy. Freeze decorative motion
// across overlapping scroll samples and resume without jumping ahead.
#[cfg(feature = "app")]
pub(crate) const SCROLL_SETTLE_MS: u64 = 150;

#[cfg(feature = "app")]
#[derive(Default)]
struct IdleClock {
    until: u64,
    paused: u64,
}

#[cfg(feature = "app")]
impl IdleClock {
    fn hold(&mut self, now: u64) {
        let end = now + SCROLL_SETTLE_MS;
        self.paused += end.saturating_sub(self.until.max(now));
        self.until = self.until.max(end);
    }

    fn elapsed(&self, now: u64) -> u64 {
        self.until.max(now).saturating_sub(self.paused)
    }
}

#[cfg(feature = "app")]
#[derive(Default, Clone)]
pub(crate) struct IdleMotion(std::rc::Rc<std::cell::RefCell<IdleClock>>);

// Restoring a stationary scroller is quiet. A move between registration
// and the first scheduled observation still counts as movement.
#[cfg(feature = "app")]
pub(crate) fn watch_scroll(ctx: &NodeContext, offset: &Property<f64>, moved: impl Fn() + 'static) {
    let initial = offset.local().get();
    ctx.watch(offset, move |previous, position| {
        if previous.is_some() || position != initial {
            moved();
        }
    });
}

#[cfg(feature = "app")]
impl IdleMotion {
    pub(crate) fn hold(&self, now: u64) {
        self.0.borrow_mut().hold(now);
    }

    pub(crate) fn observe_scroll(&self, ctx: &NodeContext, offset: &Property<f64>) {
        let motion = self.clone();
        let now = ctx.elapsed_millis.clone();
        watch_scroll(ctx, offset, move || motion.hold(now.get()));
    }

    fn elapsed(&self, now: u64) -> u64 {
        self.0.borrow().elapsed(now)
    }
}

#[cfg(feature = "app")]
impl Store for IdleMotion {}

// Read the same frame time for all visible consumers. Standalone components
// outside the website root have no shared pause.
#[cfg(feature = "app")]
pub(crate) fn idle_millis(ctx: &NodeContext) -> f64 {
    let now = ctx.elapsed_millis.get();
    ctx.with_store(|clock: &mut IdleMotion| clock.elapsed(now))
        .unwrap_or(now) as f64
}

#[cfg(feature = "app")]
pub(crate) fn idle_paused(ctx: &NodeContext) -> bool {
    let now = ctx.elapsed_millis.get();
    ctx.with_store(|clock: &mut IdleMotion| now < clock.0.borrow().until)
        .unwrap_or(false)
}

#[cfg(feature = "app")]
struct NavLightClock(LocalProperty<f64>);
#[cfg(feature = "app")]
impl Store for NavLightClock {}

#[cfg(feature = "app")]
fn nav_light_sample(elapsed_ms: u64) -> f64 {
    (elapsed_ms * 30 / 1000) as f64 * (1000. / 30.)
}

// Quantize the logo sweep so it invalidates the navigation tile at most 30 times per second.
#[cfg(feature = "app")]
pub(crate) fn nav_light_millis(ctx: &NodeContext) -> f64 {
    ctx.with_store(|clock: &mut NavLightClock| clock.0.get())
        .unwrap_or_else(|_| idle_millis(ctx))
}

/// Share the OS motion preference and freeze the navigation light when motion is reduced.
#[cfg(feature = "app")]
pub(crate) fn connect_motion(ctx: &NodeContext, scroll_y: &Property<f64>) {
    let phase = LocalProperty::new(0.);
    let millis = ctx.elapsed_millis.clone();
    let idle = IdleMotion::default();
    ctx.provide_store(idle.clone())
        .expect("website owns its idle motion");
    idle.observe_scroll(ctx, scroll_y);
    let reduced_motion = LocalProperty::new(false);
    ctx.provide_store(ReducedMotion(reduced_motion.clone()))
        .expect("website owns its motion preference");
    let set_motion = {
        let phase = phase.clone();
        move |reduced: bool| {
            reduced_motion.set_if_neq(reduced);
            let held = phase.get();
            if reduced {
                phase.replace_with(LocalProperty::new(held));
            } else {
                let millis = millis.clone();
                let clock = idle.clone();
                let start = clock.elapsed(millis.get());
                let deps = [millis.untyped()];
                // A plain computed phase is lazy while there are no visible consumers.
                phase.replace_with(LocalProperty::computed(
                    move || {
                        let elapsed = clock.elapsed(millis.get());
                        held + nav_light_sample(elapsed.saturating_sub(start))
                    },
                    &deps,
                ));
            }
        }
    };
    ctx.provide_store(NavLightClock(phase))
        .expect("website owns its navigation light clock");
    #[cfg(target_arch = "wasm32")]
    if let Some(query) = web_sys::window()
        .and_then(|window| window.match_media("(prefers-reduced-motion: reduce)").ok())
        .flatten()
    {
        use wasm_bindgen::{closure::Closure, JsCast};
        struct MotionPreference(web_sys::MediaQueryList, Closure<dyn FnMut()>);
        impl Store for MotionPreference {}
        impl std::ops::Drop for MotionPreference {
            fn drop(&mut self) {
                let _ = self
                    .0
                    .remove_event_listener_with_callback("change", self.1.as_ref().unchecked_ref());
            }
        }
        set_motion(query.matches());
        let media = query.clone();
        let changed =
            Closure::wrap(Box::new(move || set_motion(media.matches())) as Box<dyn FnMut()>);
        if query
            .add_event_listener_with_callback("change", changed.as_ref().unchecked_ref())
            .is_ok()
        {
            let _ = ctx.provide_store(MotionPreference(query, changed));
        }
        return;
    }
    set_motion(false);
}
