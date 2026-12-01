use pax_kit::*;

// Shared print stock, type, and control treatment for the pocket-sized instruments.
#[pax]
#[file("feature_gallery/instrument_ink.pax")]
pub struct InstrumentInk {}

#[pax]
#[file("feature_gallery/mesh_postcard.pax")]
pub struct MeshPostcard {
    pub sun_x: Property<f64>,
    pub sun_y: Property<f64>,
    #[pax(rust)]
    pub dragging: Option<i64>,
}

impl MeshPostcard {
    pub fn mount(&mut self, _: &NodeContext) {
        self.sun_x.set(0.44);
        self.sun_y.set(0.48);
    }

    fn local(ctx: &NodeContext, x: f64, y: f64) -> (f64, f64) {
        let p = ctx.local_point(pax_kit::math::Point2::new(x, y));
        (p.x, p.y)
    }

    fn grab(&mut self, id: i64, point: (f64, f64)) -> bool {
        // Only the sun claims a drag. A swipe elsewhere belongs to the native rail.
        if self.dragging.is_none()
            && ((point.0 - self.sun_x.get()) * 258.).hypot((point.1 - self.sun_y.get()) * 96.) < 19.
        {
            self.dragging = Some(id);
            return true;
        }
        false
    }

    fn drag(&self, id: i64, point: (f64, f64)) -> bool {
        if self.dragging != Some(id) {
            return false;
        }
        self.sun_x.set_if_neq(point.0.clamp(0.14, 0.86));
        self.sun_y.set_if_neq(point.1.clamp(0.18, 0.72));
        true
    }

    pub fn down(&mut self, ctx: &NodeContext, e: Event<MouseDown>) {
        if e.mouse.button == MouseButton::Left
            && self.grab(-1, Self::local(ctx, e.mouse.x, e.mouse.y))
        {
            e.prevent_default();
        }
    }
    pub fn moved(&mut self, ctx: &NodeContext, e: Event<MouseMove>) {
        if self.drag(-1, Self::local(ctx, e.mouse.x, e.mouse.y)) {
            e.prevent_default();
        }
    }
    pub fn up(&mut self, _: &NodeContext, _: Event<MouseUp>) {
        self.dragging = None;
    }
    pub fn cancel_mouse(&mut self, _: &NodeContext, _: Event<MouseCancel>) {
        self.dragging = None;
    }
    pub fn touch(&mut self, ctx: &NodeContext, e: Event<TouchStart>) {
        if let Some(t) = e.touches.first() {
            if self.grab(t.identifier, Self::local(ctx, t.x, t.y)) {
                e.prevent_default();
            }
        }
    }
    pub fn touch_move(&mut self, ctx: &NodeContext, e: Event<TouchMove>) {
        for t in &e.touches {
            if self.drag(t.identifier, Self::local(ctx, t.x, t.y)) {
                e.prevent_default();
            }
        }
    }
    pub fn end_touch(&mut self, _: &NodeContext, e: Event<TouchEnd>) {
        if e.touches
            .iter()
            .any(|t| Some(t.identifier) == self.dragging)
        {
            self.dragging = None;
        }
    }
    pub fn cancel_touch(&mut self, _: &NodeContext, _: Event<TouchCancel>) {
        self.dragging = None;
    }
    pub fn shift(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        let left = self.sun_x.get() >= 0.5;
        self.sun_x.set(if left { 0.23 } else { 0.77 });
        self.sun_y.set(if left { 0.40 } else { 0.61 });
    }
}

#[pax]
#[file("feature_gallery/field_tag.pax")]
pub struct FieldTag {
    pub angle: Property<f64>,
    pub name: Property<String>,
}
impl FieldTag {
    pub fn mount(&mut self, _: &NodeContext) {
        self.angle.set(-24.);
    }
    pub fn tilt(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.angle.set(match self.angle.get() {
            x if x < 0. => 32.,
            x if x > 0. => 0.,
            _ => -24.,
        });
    }
}

#[pax]
#[file("feature_gallery/watch_cradle.pax")]
pub struct WatchCradle {}

#[pax]
#[file("feature_gallery/pocket_watch.pax")]
pub struct PocketWatch {
    pub running: Property<bool>,
    pub floating: Property<bool>,
    pub visible: Property<bool>,
    pub readout: Property<String>,
    #[pax(rust)]
    pub accumulated_ms: u64,
    #[pax(rust)]
    pub started_ms: u64,
    #[pax(rust)]
    pub last_tenth: u64,
}

fn timecode(tenths: u64) -> String {
    format!(
        "{:02}:{:02}.{}",
        tenths / 600,
        tenths / 10 % 60,
        tenths % 10
    )
}

impl PocketWatch {
    pub fn mount(&mut self, _: &NodeContext) {
        self.readout.set(timecode(0));
    }
    fn elapsed(&self, now: u64) -> u64 {
        self.accumulated_ms
            + if self.running.get() {
                now.saturating_sub(self.started_ms)
            } else {
                0
            }
    }
    pub fn run(&mut self, ctx: &NodeContext, _: Event<ButtonClick>) {
        let now = ctx.elapsed_time_millis() as u64;
        if self.running.get() {
            self.accumulated_ms = self.elapsed(now);
        } else {
            self.started_ms = now;
        }
        self.running.set(!self.running.get());
        self.sample(ctx);
    }
    pub fn visibility(&mut self, _: &NodeContext, e: Event<ViewportProximityChange>) {
        self.visible.set_if_neq(e.current.is_in_viewport());
    }
    pub fn sample(&mut self, ctx: &NodeContext) {
        let tenth = self.elapsed(ctx.elapsed_time_millis() as u64) / 100;
        if self.last_tenth != tenth {
            self.last_tenth = tenth;
            self.readout.set(timecode(tenth));
        }
    }
    pub fn transfer(&mut self, ctx: &NodeContext, _: Event<ButtonClick>) {
        let move_watch = || -> Result<(), NodeError> {
            let root = ctx.app_root()?;
            let watch = root.query("#gallery_watch").one()?;
            if self.floating.get() {
                watch.move_to_home()?;
            } else {
                watch.move_to_append_child(&root.query("#gallery_watch_berth").one()?)?;
            }
            Ok(())
        };
        if move_watch().is_ok() {
            self.floating.set(!self.floating.get());
        }
    }
}

#[pax]
#[file("feature_gallery/departure_board.pax")]
pub struct DepartureBoard {
    pub status: Property<String>,
}
struct BoardRequests {
    owner: AsyncScope,
    previous: Option<AsyncScope>,
}
impl Store for BoardRequests {}
impl DepartureBoard {
    pub fn mount(&mut self, ctx: &NodeContext) {
        if let Ok(owner) = ctx.async_scope() {
            let _ = ctx.provide_store(BoardRequests {
                owner,
                previous: None,
            });
        }
        self.status.set("Choose a service".into());
    }
    fn request(&mut self, ctx: &NodeContext, express: bool) {
        let (service, result, delay) = if express {
            ("Express", "Express  •  Track 2", 240)
        } else {
            ("Local", "Local  •  Track 7", 1600)
        };
        let Ok(Ok(publisher)) = ctx.with_store::<BoardRequests, _>(|requests| {
            requests
                .owner
                .replace(
                    &mut requests.previous,
                    &self.status,
                    format!("Calling {service}…"),
                )?
                .publisher(&self.status)
        }) else {
            return;
        };
        // A simulated timetable still completes out of order. Only the current
        // request has authority to publish, including after the card unmounts.
        let finish = move || {
            let _ = publisher.set(result.to_owned());
        };
        #[cfg(target_arch = "wasm32")]
        {
            use wasm_bindgen::{closure::Closure, JsCast};
            if let Some(window) = web_sys::window() {
                let callback = Closure::once_into_js(finish);
                let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
                    callback.unchecked_ref(),
                    delay,
                );
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(delay as u64));
            finish();
        });
    }
    pub fn local(&mut self, ctx: &NodeContext, _: Event<ButtonClick>) {
        self.request(ctx, false);
    }
    pub fn express(&mut self, ctx: &NodeContext, _: Event<ButtonClick>) {
        self.request(ctx, true);
    }
    pub fn cancel(&mut self, ctx: &NodeContext, _: Event<ButtonClick>) {
        if let Ok(Some(scope)) =
            ctx.with_store::<BoardRequests, _>(|requests| requests.previous.take())
        {
            scope.cancel();
            self.status.set("Cancelled".into());
        }
    }
}

#[pax]
#[file("feature_gallery/feature_poster.pax")]
pub struct FeaturePoster {}

#[pax]
#[file("feature_gallery/poster_reader.pax")]
pub struct PosterReader {
    pub reading: Property<bool>,
    pub markup: Property<String>,
}
const ARTICLE_UNAVAILABLE: &str = "Could not load the article. Switch back, then try again.";
impl PosterReader {
    pub fn flip(&mut self, ctx: &NodeContext, _: Event<ButtonClick>) {
        self.reading.set(!self.reading.get());
        let cached = self.markup.get();
        if !self.reading.get() || (!cached.is_empty() && cached != ARTICLE_UNAVAILABLE) {
            return;
        }
        #[cfg(target_arch = "wasm32")]
        {
            let Ok(result) = ctx.async_scope().and_then(|s| s.publisher(&self.markup)) else {
                return;
            };
            self.markup.set("Reading the build output…".into());
            wasm_bindgen_futures::spawn_local(async move {
                let text = extracted_poster()
                    .await
                    .unwrap_or_else(|| ARTICLE_UNAVAILABLE.into());
                let _ = result.set(text);
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = ctx;
            self.markup
                .set("The web build contains the extracted HTML.".into());
        }
    }
}

#[cfg(target_arch = "wasm32")]
async fn extracted_poster() -> Option<String> {
    use wasm_bindgen::{JsCast, JsValue};
    use wasm_bindgen_futures::JsFuture;
    let response: web_sys::Response =
        JsFuture::from(web_sys::window()?.fetch_with_str("/route-metadata.json"))
            .await
            .ok()?
            .dyn_into()
            .ok()?;
    if !response.ok() {
        return None;
    }
    let manifest = JsFuture::from(response.json().ok()?).await.ok()?;
    let documents = js_sys::Reflect::get(&manifest, &JsValue::from_str("documents")).ok()?;
    js_sys::Reflect::get(&documents, &JsValue::from_str("/print-room"))
        .ok()?
        .as_string()
        .filter(|s| !s.is_empty())
}

#[pax]
#[file("feature_gallery/pear.pax")]
pub struct PearStillLife {}

#[pax]
#[file("feature_gallery/painter_study.pax")]
pub struct PainterStudy {
    pub artist: Property<usize>,
    pub compact: Property<bool>,
    pub live: Property<bool>,
    pub visible: Property<bool>,
    pub phase: Property<f64>,
    #[pax(rust)]
    pub last_ms: u64,
}
impl PainterStudy {
    pub fn gauguin(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.artist.set(0);
    }
    pub fn seurat(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.artist.set(1);
    }
    pub fn van_gogh(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.artist.set(2);
    }
    pub fn switch_live(&mut self, ctx: &NodeContext, _: Event<ButtonClick>) {
        self.last_ms = ctx.elapsed_time_millis() as u64;
        self.live.set(!self.live.get());
    }
    pub fn advance(&mut self, ctx: &NodeContext) {
        let now = ctx.elapsed_time_millis() as u64;
        let dt = now.saturating_sub(self.last_ms);
        if dt >= 100 {
            // Brush drift needs only ten updates a second; scrolling keeps its own cadence.
            self.phase
                .set(self.phase.get() + dt.min(150) as f64 / 1000.);
            self.last_ms = now;
        }
    }
    pub fn visibility(&mut self, _: &NodeContext, e: Event<ViewportProximityChange>) {
        self.visible.set_if_neq(e.current.is_in_viewport());
        if !self.visible.get() {
            self.live.set_if_neq(false);
            self.phase.set_if_neq(0.);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stopwatch_minutes_dont_wrap_and_digits_dont_jump() {
        assert_eq!(timecode(599), "00:59.9");
        assert_eq!(timecode(600), "01:00.0");
    }
    #[test]
    fn only_a_grabbed_sun_reshapes_the_mesh() {
        let mut mesh = MeshPostcard::default();
        mesh.sun_x.set(0.5);
        mesh.sun_y.set(0.5);
        assert!(!mesh.grab(1, (0.85, 0.5)));
        assert!(mesh.grab(1, (0.5, 0.5)));
        assert!(!mesh.drag(2, (0.75, 0.4)));
        assert!(mesh.drag(1, (-2., 4.)));
        assert_eq!((mesh.sun_x.get(), mesh.sun_y.get()), (0.14, 0.72));
    }
}
