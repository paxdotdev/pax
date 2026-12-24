//! Keep a pooled DOM canvas reserved while initialization or a GPU surface owns it.
//! A timeout cannot establish this lifetime: adapter/device creation can outlive it.
#[cfg(target_arch = "wasm32")]
use web_sys::HtmlCanvasElement;

// A pooled DOM slot can hold one unconfigured source between leases.
// web-presentation.ts returns submitted sources only after the last read.
#[cfg(target_arch = "wasm32")]
const REUSABLE_SOURCE: &str = "paxReusableSource";

#[cfg(target_arch = "wasm32")]
fn take_source(canvas: &HtmlCanvasElement) -> Option<web_sys::OffscreenCanvas> {
    use js_sys::wasm_bindgen::JsCast;
    let key = REUSABLE_SOURCE.into();
    let source = js_sys::Reflect::get(canvas, &key).ok()?;
    if source.is_undefined() || !js_sys::Reflect::delete_property(canvas, &key).ok()? {
        return None;
    }
    source.dyn_into().ok()
}

// A read can wait for the GPU only while this submission still owns the
// drawing buffer. Abort listeners run synchronously, including on drop.
#[cfg(target_arch = "wasm32")]
#[derive(Default)]
pub(super) struct SnapshotDeadline(Option<web_sys::AbortController>);

#[cfg(target_arch = "wasm32")]
impl SnapshotDeadline {
    pub fn finish(&mut self) {
        if let Some(controller) = self.0.take() {
            controller.abort();
        }
    }

    fn offer(&mut self, event: &web_sys::CustomEvent) {
        debug_assert!(self.0.is_none());
        if let Ok(controller) = web_sys::AbortController::new() {
            let signal = controller.signal();
            self.0 = Some(controller);
            let _ = js_sys::Reflect::set(event, &"paxReadDeadline".into(), &signal);
        }
    }
}

#[cfg(target_arch = "wasm32")]
impl Drop for SnapshotDeadline {
    fn drop(&mut self) {
        self.finish();
    }
}

#[cfg(target_arch = "wasm32")]
pub(super) struct BrowserCanvasLease {
    pub canvas: HtmlCanvasElement,
    presentation: CanvasPresentation,
    private: Option<web_sys::OffscreenCanvas>,
    configured: bool,
    recycle: bool,
    defer_snapshot: bool,
}

#[cfg(target_arch = "wasm32")]
impl BrowserCanvasLease {
    pub fn acquire(
        canvas: HtmlCanvasElement,
        width: u32,
        height: u32,
    ) -> Result<Self, anyhow::Error> {
        let owners = owner_count(&canvas);
        let front = canvas.get_attribute("data-pax-bitmap-front");
        // A batch needs a deadline even on hosts that retire every source.
        let defer_snapshot = matches!(front.as_deref(), Some("defer" | "batch"));
        let recycle = matches!(front.as_deref(), Some("defer" | "recycle"));
        let private = if front.is_some() {
            let output = canvas
                .get_context("bitmaprenderer")
                .map_err(|error| anyhow::anyhow!("bitmap presentation context: {error:?}"))?;
            anyhow::ensure!(output.is_some(), "bitmap presentation context unavailable");
            let spare = if recycle && owners == 0 {
                take_source(&canvas)
            } else {
                None
            };
            let target = match spare {
                Some(source) => source,
                None => web_sys::OffscreenCanvas::new(width, height)
                    .map_err(|error| anyhow::anyhow!("private WebGPU canvas: {error:?}"))?,
            };
            anyhow::ensure!(
                js_sys::Reflect::get(&js_sys::global(), &"createImageBitmap".into())
                    .is_ok_and(|method| method.is_function()),
                "private canvas snapshot unavailable"
            );
            Some(target)
        } else {
            None
        };
        let presentation =
            CanvasPresentation::new(canvas.id(), canvas.get_attribute("data-surface-generation"));
        if private.is_none() {
            let _ = canvas.style().set_property("visibility", "hidden");
        }
        let _ = canvas.set_attribute("data-pax-surface-owners", &(owners + 1).to_string());
        super::record_browser_surface_event(&canvas, "initialization-start");
        Ok(Self {
            canvas,
            presentation,
            private,
            configured: false,
            recycle,
            defer_snapshot,
        })
    }

    pub fn configured(mut self) -> Self {
        self.configured = true;
        self
    }

    pub fn target(&self) -> wgpu::SurfaceTarget<'static> {
        match &self.private {
            Some(canvas) => wgpu::SurfaceTarget::OffscreenCanvas(canvas.clone()),
            None => wgpu::SurfaceTarget::Canvas(self.canvas.clone()),
        }
    }

    pub fn resize(&self, width: u32, height: u32) {
        if let Some(canvas) = &self.private {
            // The visible backing retains its displayed dimensions until the
            // host installs this image. Report configuration of the GPU target.
            let _ = self
                .canvas
                .set_attribute("data-pax-prepared-width", &width.to_string());
            let _ = self
                .canvas
                .set_attribute("data-pax-prepared-height", &height.to_string());
            if canvas.width() != width {
                canvas.set_width(width);
            }
            if canvas.height() != height {
                canvas.set_height(height);
            }
        } else {
            super::sync_browser_canvas_backing_size(&self.canvas, width, height);
        }
    }

    pub fn present(&mut self, transparent_clear: bool, deadline: &mut SnapshotDeadline) {
        if let Some(private) = &self.private {
            if !self.presentation.handoff(
                &self.canvas.id(),
                self.canvas
                    .get_attribute("data-surface-generation")
                    .as_deref(),
            ) {
                return;
            }
            // Without an explicit deadline the host must start its copy during dispatch.
            let options = web_sys::CustomEventInit::new();
            options.set_detail(private);
            options.set_bubbles(true);
            let event =
                web_sys::CustomEvent::new_with_event_init_dict("pax-tile-submission", &options)
                    .expect("create tile submission");
            if transparent_clear {
                // Older hosts can still snapshot the real drawing buffer in detail.
                let _ = js_sys::Reflect::set(&event, &"paxTransparentClear".into(), &true.into());
            } else if self.defer_snapshot {
                deadline.offer(&event);
            }
            self.canvas
                .dispatch_event(&event)
                .expect("announce submitted tile");
            return;
        }
        // No per-frame DOM reads/writes after first presentation. Queue submission
        // precedes this call on both ordinary and deferred rendering paths; no GPU
        // wait or extra clear submission is needed to replace the previous image.
        if self.presentation.pending
            && self.presentation.submit(
                &self.canvas.id(),
                self.canvas
                    .get_attribute("data-surface-generation")
                    .as_deref(),
            )
        {
            let _ = self.canvas.style().remove_property("visibility");
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn owner_count(canvas: &HtmlCanvasElement) -> u32 {
    canvas
        .get_attribute("data-pax-surface-owners")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0)
}

#[cfg(target_arch = "wasm32")]
impl Drop for BrowserCanvasLease {
    fn drop(&mut self) {
        let remaining = owner_count(&self.canvas).saturating_sub(1);
        // A quick reversal can retire a prepared target before the host sees
        // its first submission. Only that target has no snapshot readers.
        // Once handed off, the host owns the asynchronous bitmap lifetime.
        if self.configured && self.presentation.pending {
            if let Some(source) = &self.private {
                if release_unsubmitted_source(source) && self.recycle && remaining == 0 {
                    let _ = js_sys::Reflect::set(&self.canvas, &REUSABLE_SOURCE.into(), source);
                }
            }
        }
        let _ = self
            .canvas
            .set_attribute("data-pax-surface-owners", &remaining.to_string());
        if remaining == 0 {
            super::record_browser_surface_event(&self.canvas, "lease-released");
            let options = web_sys::EventInit::new();
            options.set_bubbles(true);
            if let Ok(event) =
                web_sys::Event::new_with_event_init_dict("pax-surface-released", &options)
            {
                let _ = self.canvas.dispatch_event(&event);
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn release_unsubmitted_source(source: &web_sys::OffscreenCanvas) -> bool {
    use js_sys::wasm_bindgen::JsCast;
    let Ok(Some(context)) = source.get_context("webgpu") else {
        return false;
    };
    let Ok(method) = js_sys::Reflect::get(&context, &"unconfigure".into()) else {
        return false;
    };
    method
        .dyn_ref::<js_sys::Function>()
        .is_some_and(|unconfigure| unconfigure.call0(&context).is_ok())
}

// The owner identity is captured before async initialization, not at completion.
// Retirement clears the id; reuse changes the generation, even for the same id.
struct CanvasPresentation {
    id: String,
    generation: Option<String>,
    pending: bool,
}

impl CanvasPresentation {
    fn new(id: String, generation: Option<String>) -> Self {
        Self {
            id,
            generation,
            pending: true,
        }
    }

    fn submit(&mut self, id: &str, generation: Option<&str>) -> bool {
        self.pending && self.handoff(id, generation)
    }

    fn handoff(&mut self, id: &str, generation: Option<&str>) -> bool {
        if self.id != id || self.generation.as_deref() != generation {
            return false;
        }
        self.pending = false;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::CanvasPresentation;

    #[test]
    fn only_a_matching_private_submission_transfers_snapshot_ownership() {
        let mut owner = CanvasPresentation::new("tile".into(), Some("1".into()));
        assert!(!owner.handoff("tile", Some("2")));
        assert!(owner.pending);
        assert!(owner.handoff("tile", Some("1")));
        assert!(!owner.pending);
        assert!(
            owner.handoff("tile", Some("1")),
            "later snapshots still dispatch"
        );
        assert!(!owner.handoff("", None));
        assert!(
            !owner.pending,
            "retirement cannot revoke a pending bitmap read"
        );
    }

    #[test]
    fn reveal_once_after_current_owner_submits() {
        let mut owner = CanvasPresentation::new("tile".into(), Some("1".into()));
        assert!(
            owner.pending,
            "initialization alone must not reveal old pixels"
        );
        assert!(owner.submit("tile", Some("1")));
        assert!(
            !owner.submit("tile", Some("1")),
            "retain same-owner coverage without style churn"
        );
    }

    #[test]
    fn retired_or_reassigned_owner_cannot_reveal() {
        let mut owner = CanvasPresentation::new("tile".into(), Some("1".into()));
        assert!(
            !owner.submit("", Some("1")),
            "retirement clears the logical id"
        );
        assert!(!owner.submit("other", Some("1")));
        assert!(
            !owner.submit("tile", Some("2")),
            "same-id reuse is a new owner"
        );
        assert!(!owner.submit("tile", None));
        assert!(owner.pending);
        let mut replacement = CanvasPresentation::new("tile".into(), Some("2".into()));
        assert!(replacement.submit("tile", Some("2")));
    }

    #[test]
    fn standalone_canvas_without_pool_generation_can_present() {
        let mut owner = CanvasPresentation::new(String::new(), None);
        assert!(owner.submit("", None));
        assert!(!owner.submit("", None));
    }
}
