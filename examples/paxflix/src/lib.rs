use pax_kit::math::Point2;
use pax_kit::pax_engine::api::cursor::CursorStyle;
use pax_kit::*;
pub mod catalog;
pub mod film_artwork;
pub mod movie_card;
pub mod movie_detail;
pub mod movie_shelf;
pub mod profile_menu;
pub use catalog::*;
pub use film_artwork::*;
pub use movie_card::*;
pub use movie_detail::*;
pub use movie_shelf::*;
pub use profile_menu::*;

pax_kit::runnable! { root: crate::Paxflix }

#[pax]
#[file("lib.pax")]
pub struct Paxflix {
    /// Let a host supply safe-area insets instead of reading the native window.
    pub embedded: Property<bool>,
    /// Embedded copies should leave global keyboard events to their host.
    pub disable_keyboard: Property<bool>,
    /// Show cards fully opaque with their captions in place, without viewport observers or entrance scheduling.
    /// Defaults to false; hosts can disable decorative reveals independently of embedding.
    pub disable_card_entrances: Property<bool>,
    /// Use the host's pointer light instead of creating one inside Paxflix.
    pub inherit_pointer_light: Property<bool>,
    pub lights_visible: Property<bool>,
    pub sweep_phase: Property<f64>,
    pub pointer_active: Property<bool>,
    pub pointer_x: Property<f64>,
    pub pointer_y: Property<f64>,
    pub view_width: Property<f64>,
    pub view_height: Property<f64>,
    // The default false value starts the app in dark mode.
    pub light_mode: Property<bool>,
    pub shelves: Property<Vec<Shelf>>,
    pub shelf_count: Property<usize>,
    pub selected_id: Property<usize>,
    pub selected: Property<Movie>,
    pub modal_open: Property<bool>,
    pub profile_open: Property<bool>,
    pub scroll_y: Property<f64>,
    pub compact: Property<bool>,
    pub gutter: Property<f64>,
    pub top_inset: Property<f64>,
    pub safe_left: Property<f64>,
    pub safe_right: Property<f64>,
    pub safe_bottom: Property<f64>,
    pub hero_height: Property<f64>,
    pub card_width: Property<f64>,
    pub row_height: Property<f64>,
}

impl Paxflix {
    pub fn light_visibility(&mut self, _: &NodeContext, event: Event<ViewportProximityChange>) {
        self.lights_visible
            .set_if_neq(event.current.is_in_viewport());
    }

    pub fn sweep(&mut self, ctx: &NodeContext) {
        const PERIOD_MS: u128 = 16_000;
        let cycle = (ctx.elapsed_time_millis() % PERIOD_MS) as f64 / PERIOD_MS as f64;
        self.sweep_phase
            .set((1.0 - (std::f64::consts::TAU * cycle).cos()) * 0.5);
    }

    fn place_light(&self, ctx: &NodeContext, x: f64, y: f64) {
        if self.inherit_pointer_light.get() || !self.lights_visible.get() {
            return;
        }
        let p = ctx.local_point(Point2::new(x, y));
        let (w, h) = ctx.bounds_self.get();
        self.pointer_x.local().set_if_neq(p.x * w);
        self.pointer_y.local().set_if_neq(p.y * h);
        self.pointer_active.local().set_if_neq(true);
    }

    pub fn move_light(&mut self, ctx: &NodeContext, event: Event<MouseMove>) {
        self.place_light(ctx, event.mouse.x, event.mouse.y);
    }

    pub fn touch_light(&mut self, ctx: &NodeContext, event: Event<TouchStart>) {
        if let Some(touch) = event.touches.first() {
            self.place_light(ctx, touch.x, touch.y);
        }
    }

    pub fn drag_light(&mut self, ctx: &NodeContext, event: Event<TouchMove>) {
        if let Some(touch) = event.touches.first() {
            self.place_light(ctx, touch.x, touch.y);
        }
    }

    pub fn release_light(&mut self, _: &NodeContext, _: Event<TouchEnd>) {
        self.pointer_active.local().set_if_neq(false);
    }

    pub fn cancel_light(&mut self, _: &NodeContext, _: Event<TouchCancel>) {
        self.pointer_active.local().set_if_neq(false);
    }

    pub fn button_over(&mut self, ctx: &NodeContext, _event: Event<MouseOver>) {
        ctx.set_cursor(CursorStyle::Pointer);
    }

    pub fn button_out(&mut self, ctx: &NodeContext, _event: Event<MouseOut>) {
        ctx.set_cursor(CursorStyle::Auto);
    }

    pub fn mount(&mut self, ctx: &NodeContext) {
        let bounds = ctx.bounds_self.clone();
        self.view_width.replace_with(LocalProperty::computed(
            move || bounds.get().0,
            &[ctx.bounds_self.untyped()],
        ));
        let bounds = ctx.bounds_self.clone();
        self.view_height.replace_with(LocalProperty::computed(
            move || bounds.get().1,
            &[ctx.bounds_self.untyped()],
        ));
        let bounds = ctx.bounds_self.clone();
        self.compact.replace_with(LocalProperty::computed(
            move || bounds.get().0 < 700.0,
            &[ctx.bounds_self.untyped()],
        ));
        let compact = self.compact.local();
        let safe_left = self.safe_left.local();
        let safe_right = self.safe_right.local();
        self.gutter.replace_with(LocalProperty::computed(
            move || {
                let base = if compact.get() { 20.0 } else { 48.0 };
                base + safe_left.get().max(safe_right.get())
            },
            &[
                self.compact.untyped(),
                self.safe_left.untyped(),
                self.safe_right.untyped(),
            ],
        ));
        let compact = self.compact.local();
        self.card_width.replace_with(LocalProperty::computed(
            move || if compact.get() { 236.0 } else { 292.0 },
            &[self.compact.untyped()],
        ));
        let bounds = ctx.bounds_self.clone();
        self.hero_height.replace_with(LocalProperty::computed(
            move || {
                let (width, height) = bounds.get();
                if width < 700.0 {
                    354.0
                } else {
                    (height * 0.52).clamp(360.0, 520.0)
                }
            },
            &[ctx.bounds_self.untyped()],
        ));
        let width = self.card_width.local();
        self.row_height.replace_with(LocalProperty::computed(
            move || width.get() * 0.75 + 126.0,
            &[self.card_width.untyped()],
        ));
        let movies = catalog();
        let rows = shelves(&movies);
        self.shelf_count.set(rows.len());
        self.shelves.set(rows);
        let id = self.selected_id.local();
        self.selected.replace_with(LocalProperty::computed(
            move || movies[id.get()].clone(),
            &[self.selected_id.untyped()],
        ));
    }

    pub fn open_feature(&mut self, _ctx: &NodeContext, _event: Event<Click>) {
        if !self.modal_open.get() {
            self.selected_id.set(0);
            self.modal_open.set(true);
        }
    }

    pub fn close(&mut self, _ctx: &NodeContext, _event: Event<Click>) {
        self.modal_open.set(false);
    }

    pub fn toggle_profile(&mut self, _ctx: &NodeContext, _event: Event<Click>) {
        self.profile_open.set(!self.profile_open.get());
    }

    pub fn close_profile(&mut self, _ctx: &NodeContext, _event: Event<Click>) {
        self.profile_open.set(false);
    }

    pub fn key_down(&mut self, _ctx: &NodeContext, event: Event<KeyDown>) {
        if self.disable_keyboard.get() {
            return;
        }
        if self.modal_open.get() || self.profile_open.get() {
            if event.keyboard.key == "Escape" {
                self.modal_open.set(false);
                self.profile_open.set(false);
            }
            event.prevent_default();
        }
    }
}

#[pax]
#[has_helpers]
#[file("theme.pax")]
pub struct CinemaTheme {
    pub is_dark: Property<bool>,
    pub compact: Property<bool>,
    pub short_landscape: Property<bool>,
}

#[helpers]
impl CinemaTheme {
    pub fn caption_glass(dark: bool, gpu: bool) -> Fill {
        let (r, g, b) = match (dark, gpu) {
            (true, true) => (76, 86, 100),
            (true, false) => (0, 0, 0),
            (false, _) => (248, 246, 242),
        };
        // Keep the artwork fade and the reflecting tab in one paint layer.
        let paint = Paint::LinearGradient(LinearGradient {
            start: (Size::Percent(0.into()), Size::Percent(0.into())),
            end: (Size::Percent(0.into()), Size::Percent(100.into())),
            stops: [(0, 0), (18, 130), (36, 255), (100, 255)]
                .into_iter()
                .map(|(position, alpha)| GradientStop {
                    position: Size::Percent(position.into()),
                    color: Color::rgba(r.into(), g.into(), b.into(), alpha.into()),
                })
                .collect(),
        });
        let material = if gpu {
            Material::custom(MaterialParams {
                ambient: Property::new(0.0),
                diffuse: Property::new(if dark { 0.62 } else { 0.048 }),
                specular: Property::new(if dark { 0.32 } else { 0.07 }),
                roughness: Property::new(0.17),
                // On ivory the unlit floor matches the page regardless of host ambient.
                emissive: Property::new(if dark {
                    Color::BLACK
                } else {
                    Color::rgb(r.into(), g.into(), b.into())
                }),
                emissive_intensity: Property::new(if dark { 0.0 } else { 1.0 }),
                ..Default::default()
            })
        } else {
            Material::unlit()
        };
        Fill {
            paint: Property::new(paint),
            material: Property::new(material),
            ..Default::default()
        }
    }
}
