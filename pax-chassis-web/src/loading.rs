//! Host-owned presentation and loading state, independent of application lifetime.
use crate::PaxChassisWeb;
use pax_runtime::api::loading::{LoadingAttempt, LoadingController, LoadingRequest};
use pax_runtime::api::{LoaderDownload, LoaderMount, LoaderStage, LoaderState, Percent};
use std::cell::Cell;
use wasm_bindgen::prelude::*;

pub(crate) struct PresentationClock {
    source: Box<dyn Fn() -> u128>,
    origin: Cell<Option<u128>>,
}
impl PresentationClock {
    pub fn new(source: Box<dyn Fn() -> u128>, held: bool) -> Self {
        Self {
            source,
            origin: Cell::new((!held).then_some(0)),
        }
    }
    pub fn now(&self) -> u128 {
        self.origin
            .get()
            .map_or(0, |origin| (self.source)().saturating_sub(origin))
    }
    pub fn publish(&self) {
        if self.origin.get().is_none() {
            self.origin.set(Some((self.source)()));
        }
    }
}

pub(crate) struct LoadingOwner {
    pub controller: LoadingController,
    attempt: Option<(u32, LoadingAttempt)>,
}
impl LoadingOwner {
    pub fn new(controller: LoadingController) -> Self {
        let attempt = controller
            .begin(LoaderState::default())
            .map(|token| (0, token));
        Self {
            controller,
            attempt,
        }
    }
}

#[wasm_bindgen]
impl PaxChassisWeb {
    /// Observe this application's cleanup, independently of other hosted scenes.
    pub fn application_closed(&self) -> js_sys::Promise {
        let closed = self
            .engine
            .borrow()
            .runtime_context
            .application
            .context()
            .closed();
        wasm_bindgen_futures::future_to_promise(async move {
            closed.await;
            Ok(JsValue::UNDEFINED)
        })
    }

    /// Start presentation after native/canvas readiness; the host gates input separately.
    pub fn publish_application(&mut self) {
        self.presentation_clock.publish();
        self.engine.borrow_mut().publish_presentation();
    }

    /// Begin the loader's authored root/subtree exit timelines.
    pub fn begin_presentation_exit(&mut self) {
        self.engine.borrow_mut().begin_presentation_exit();
    }

    pub fn presentation_exit_complete(&self) -> bool {
        self.engine.borrow().presentation_exit_complete()
    }

    /// Retire the hidden loader's render targets while its loading context
    /// continues to receive handoff status. Other scenes own their own layers.
    pub fn retire_loader_render_layers(&mut self) {
        if self.loading.is_some() {
            let dirty = self.engine.borrow().runtime_context.dirty_canvases.clone();
            self.render_context.resize_layers_to(0, dirty);
        }
    }

    /// Update the read-only context of this loading application only.
    pub fn loading_update(
        &mut self,
        stage: &str,
        received: f64,
        total: Option<f64>,
        error: Option<String>,
        retry: bool,
        cancel: bool,
        attempt: u32,
        mount_percent: Option<f64>,
    ) -> Result<(), JsValue> {
        let stage = match stage {
            "downloading" => LoaderStage::Downloading,
            "preparing" => LoaderStage::Preparing,
            "ready" => LoaderStage::Ready,
            "revealing" => LoaderStage::Revealing,
            "active" => LoaderStage::Active,
            "failed" => LoaderStage::Failed,
            "cancelled" => LoaderStage::Cancelled,
            _ => return Err(JsValue::from_str("unknown loading stage")),
        };
        if !received.is_finite()
            || received < 0.0
            || total.is_some_and(|v| !v.is_finite() || v < 0.0)
        {
            return Err(JsValue::from_str("invalid loading byte counters"));
        }
        let owner = self
            .loading
            .as_mut()
            .ok_or_else(|| JsValue::from_str("not a loading application"))?;
        let _graph = self.engine.borrow().runtime_context.property_graph.enter();
        owner
            .controller
            .advance(self.presentation_clock.now() as u64);
        let state = LoaderState {
            stage,
            attempt: u64::from(attempt),
            mount: LoaderMount {
                percent: mount_percent.map(|v| Percent(v.into())),
            },
            download: LoaderDownload {
                received_bytes: received as u64,
                total_bytes: total.map(|v| v as u64),
            },
            error,
            can_retry: retry,
            can_cancel: cancel,
            ..Default::default()
        };
        // A replacement loader after a failed handoff can first see an
        // attempt above zero. Keep the host number independent of its token.
        match &owner.attempt {
            Some((number, token)) if *number == attempt => {
                owner.controller.publish(token, state);
            }
            Some((number, _)) if *number > attempt => {}
            _ => owner.attempt = owner.controller.begin(state).map(|token| (attempt, token)),
        }
        Ok(())
    }

    /// Drain after returning from the user's event handler, never reentrantly.
    pub fn take_loading_request(&mut self) -> Option<String> {
        let owner = self.loading.as_mut()?;
        let _graph = self.engine.borrow().runtime_context.property_graph.enter();
        owner
            .controller
            .advance(self.presentation_clock.now() as u64);
        let request = owner.controller.take_request()?;
        owner.attempt = None;
        Some(
            match request {
                LoadingRequest::Retry => "retry",
                LoadingRequest::Cancel => "cancel",
            }
            .into(),
        )
    }
}

/// Check cancellation after the split boundary, before invoking user initialization.
#[doc(hidden)]
pub fn web_check_open(host: &JsValue) -> Result<(), JsValue> {
    let callback = js_sys::Reflect::get(host, &JsValue::from_str("checkOpen"))?;
    if let Some(callback) = callback.dyn_ref::<js_sys::Function>() {
        callback.call0(&JsValue::NULL)?;
    }
    Ok(())
}
