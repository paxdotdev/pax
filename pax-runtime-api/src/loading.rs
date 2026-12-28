//! Read-only progress and actions scoped to a loader and its descendants.

use crate::{Interpolatable, LocalProperty, PaxValue, Percent, ToPaxValue, Variable};
use std::cell::Cell;
use std::rc::{Rc, Weak};

/// The owner whose first presentation this loader accompanies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoaderKind {
    /// Initial application startup.
    #[default]
    Application,
    /// A deferred route, including its first presentation on a deep link.
    Route,
    /// A live Deferred boundary.
    Deferred,
}

impl LoaderKind {
    /// Stable lowercase spelling exposed as `@loader.kind`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Application => "application",
            Self::Route => "route",
            Self::Deferred => "deferred",
        }
    }
}

/// Current stage of one loading attempt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoaderStage {
    /// Fetching and compiling the required Web modules.
    #[default]
    Downloading,
    /// Mounting, measuring and preparing the visible content.
    Preparing,
    /// The first presentation is ready, including any requested preflight.
    Ready,
    /// The loader is exiting. Input in the new subtree waits for its exit.
    Revealing,
    /// The content has been presented and activated.
    Active,
    /// Loading failed. Consult the error and retry capability.
    Failed,
    /// This attempt was cancelled.
    Cancelled,
}

impl LoaderStage {
    /// Stable lowercase spelling exposed as `@loader.stage` in Pax.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Downloading => "downloading",
            Self::Preparing => "preparing",
            Self::Ready => "ready",
            Self::Revealing => "revealing",
            Self::Active => "active",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }
}

/// Web module transfer counters for the current boundary. Unknown totals remain `None`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LoaderDownload {
    /// Decoded bytes received during the current attempt.
    pub received_bytes: u64,
    /// Expected decoded size, when the build manifest or transport provides it.
    pub total_bytes: Option<u64>,
}

impl LoaderDownload {
    /// Decoded byte progress in 0%..=100%, or `None` without a positive total.
    pub fn percent(&self) -> Option<Percent> {
        self.total_bytes.filter(|total| *total > 0).map(|total| {
            Percent((100.0 * self.received_bytes.min(total) as f64 / total as f64).into())
        })
    }
}

/// Preparation of the initial presentation, excluding independent background work.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LoaderMount {
    /// Estimate from discovered work. Unknown while the denominator is unavailable.
    pub percent: Option<Percent>,
}

/// One loader snapshot. Editing a snapshot never changes the host.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LoaderState {
    /// What is being prepared.
    pub kind: LoaderKind,
    /// Current loading stage.
    pub stage: LoaderStage,
    /// Zero-based attempt number. A retry starts a new attempt.
    pub attempt: u64,
    /// Monotonic estimate for this attempt. Only readiness can report 100%.
    pub percent: Option<Percent>,
    /// Milliseconds since this attempt began.
    pub elapsed_ms: u64,
    /// Milliseconds since the current stage began.
    pub stage_elapsed_ms: u64,
    /// Decoded download counters, independent of presentation readiness.
    pub download: LoaderDownload,
    /// Progress toward the first usable presentation.
    pub mount: LoaderMount,
    /// Human-readable failure information, when available.
    pub error: Option<String>,
    /// Whether the owner can safely retry.
    pub can_retry: bool,
    /// Whether the owner currently accepts cancellation.
    pub can_cancel: bool,
}

impl Interpolatable for LoaderState {}
impl ToPaxValue for LoaderState {
    fn to_pax_value(self) -> PaxValue {
        let download = PaxValue::Object(
            [
                (
                    "received_bytes".into(),
                    self.download.received_bytes.to_pax_value(),
                ),
                (
                    "total_bytes".into(),
                    self.download.total_bytes.to_pax_value(),
                ),
                ("percent".into(), self.download.percent().to_pax_value()),
            ]
            .into_iter()
            .collect(),
        );
        let mount = PaxValue::Object(
            [("percent".into(), self.mount.percent.to_pax_value())]
                .into_iter()
                .collect(),
        );
        PaxValue::Object(
            [
                ("kind".into(), self.kind.as_str().to_string().to_pax_value()),
                (
                    "stage".into(),
                    self.stage.as_str().to_string().to_pax_value(),
                ),
                ("attempt".into(), self.attempt.to_pax_value()),
                ("percent".into(), self.percent.to_pax_value()),
                ("elapsed_ms".into(), self.elapsed_ms.to_pax_value()),
                (
                    "stage_elapsed_ms".into(),
                    self.stage_elapsed_ms.to_pax_value(),
                ),
                ("download".into(), download),
                ("mount".into(), mount),
                ("error".into(), self.error.to_pax_value()),
                ("can_retry".into(), self.can_retry.to_pax_value()),
                ("can_cancel".into(), self.can_cancel.to_pax_value()),
            ]
            .into_iter()
            .collect(),
        )
    }
}

// Estimates may stall when the queue expands. Only the owner's explicit
// readiness signal may complete them, even when all known work is done.
fn estimate(previous: Option<&Percent>, value: Option<f64>) -> Option<Percent> {
    let previous = previous.map(|p| p.0.to_float());
    let value = value.filter(|v| v.is_finite()).map(|v| v.clamp(0., 99.));
    value
        .or(previous)
        .map(|v| Percent(v.max(previous.unwrap_or(0.)).into()))
}

impl LoaderState {
    fn update_progress(&mut self, previous: Option<&Self>) {
        if matches!(
            self.stage,
            LoaderStage::Ready | LoaderStage::Revealing | LoaderStage::Active
        ) {
            self.mount.percent = Some(Percent(100.0.into()));
            self.percent = self.mount.percent.clone();
            return;
        }
        self.mount.percent = estimate(
            previous.and_then(|state| state.mount.percent.as_ref()),
            self.mount.percent.as_ref().map(|p| p.0.to_float()),
        );
        let mount = self.mount.percent.as_ref().map(|p| p.0.to_float());
        // Applications and split subtrees have a transfer stage. Keep its share in sync
        // with the built-in bar and leave the static preview to the view.
        let value = match (self.kind, self.stage) {
            (_, LoaderStage::Downloading) => self.download.percent().map(|p| 0.67 * p.0.to_float()),
            (kind, LoaderStage::Preparing)
                if kind == LoaderKind::Application || self.download.total_bytes.is_some() =>
            {
                Some(67. + 0.33 * mount.unwrap_or(0.))
            }
            (_, LoaderStage::Preparing) => mount,
            _ => None,
        };
        self.percent = estimate(previous.and_then(|state| state.percent.as_ref()), value);
    }
}

struct LoadingInner {
    state: LocalProperty<LoaderState>,
    closed: LocalProperty<bool>,
    request: Cell<Option<LoadingRequest>>,
    generation: Cell<u64>,
    clock: Cell<u64>,
}

/// Loader-scoped, UI-thread handle returned by `NodeContext::loader()`.
/// It does not retain the host or expose its writable state property.
#[derive(Clone)]
pub struct LoaderContext {
    inner: Weak<LoadingInner>,
}

impl LoaderContext {
    /// Read the current snapshot; `None` means the loading experience has closed.
    pub fn snapshot(&self) -> Option<LoaderState> {
        let inner = self.inner.upgrade()?;
        (!inner.closed.get()).then(|| inner.state.get())
    }

    /// Observe state through a one-way property suitable for `ctx.watch`.
    /// Writes to the returned property never mutate the host's loading state.
    /// The observation becomes `None` when the host closes the experience.
    pub fn observe(&self) -> LocalProperty<Option<LoaderState>> {
        let Some(inner) = self.inner.upgrade() else {
            return LocalProperty::new(None);
        };
        let dependencies = [inner.state.untyped(), inner.closed.untyped()];
        let context = self.clone();
        // Retain graph inputs, but never the host owner or its action queue.
        let inputs = (inner.state.clone(), inner.closed.clone());
        LocalProperty::computed(
            move || {
                let _ = &inputs;
                context.snapshot()
            },
            &dependencies,
        )
    }

    /// Request a supported retry. Returns false after close, when unsupported,
    /// or while another action is already queued. The host services it later.
    pub fn retry(&self) -> bool {
        self.request(LoadingRequest::Retry)
    }

    /// Request cancellation without re-entering the host from an event handler.
    pub fn cancel(&self) -> bool {
        self.request(LoadingRequest::Cancel)
    }

    fn request(&self, request: LoadingRequest) -> bool {
        let Some(inner) = self.inner.upgrade() else {
            return false;
        };
        if inner.closed.get() || inner.request.get().is_some() {
            return false;
        }
        let mut state = inner.state.get();
        if !match request {
            LoadingRequest::Retry => state.can_retry,
            LoadingRequest::Cancel => state.can_cancel,
        } {
            return false;
        }
        inner.request.set(Some(request));
        state.can_retry = false;
        state.can_cancel = false;
        inner.state.set(state);
        true
    }

    /// Expression-scope adapter. Each scope receives a one-way derived value.
    #[doc(hidden)]
    pub fn as_variable(&self) -> Variable {
        let observation = self.observe();
        let dependencies = [observation.untyped()];
        Variable::new_from_typed_property(LocalProperty::computed(
            move || {
                observation.get().unwrap_or_else(|| LoaderState {
                    stage: LoaderStage::Cancelled,
                    ..Default::default()
                })
            },
            &dependencies,
        ))
    }
}

/// Command queued by a loader for its owner.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadingRequest {
    Retry,
    Cancel,
}

/// Identity of one attempt. A completion from a retired attempt cannot publish.
#[doc(hidden)]
#[derive(Clone)]
pub struct LoadingAttempt {
    generation: u64,
    owner: Weak<LoadingInner>,
}

/// Host-side owner of a loading experience. Create it in the engine's property
/// graph; keep it alive until the loader has actually unmounted.
#[doc(hidden)]
pub struct LoadingController {
    inner: Rc<LoadingInner>,
}

impl Default for LoadingController {
    fn default() -> Self {
        Self::new()
    }
}

impl LoadingController {
    pub fn new() -> Self {
        Self {
            inner: Rc::new(LoadingInner {
                state: LocalProperty::new(LoaderState::default()),
                closed: LocalProperty::new(false),
                request: Cell::new(None),
                generation: Cell::new(0),
                clock: Cell::new(0),
            }),
        }
    }

    pub fn context(&self) -> LoaderContext {
        LoaderContext {
            inner: Rc::downgrade(&self.inner),
        }
    }

    /// Start an attempt, invalidating every earlier publication token.
    pub fn begin(&self, mut state: LoaderState) -> Option<LoadingAttempt> {
        if self.inner.closed.get() {
            return None;
        }
        let generation = self.inner.generation.get().checked_add(1)?;
        self.inner.generation.set(generation);
        self.inner.request.set(None);
        // Cancellation invalidates the old publication token, while the
        // elapsed time and high-water marks still belong to this attempt.
        let previous = (state.stage == LoaderStage::Cancelled)
            .then(|| self.inner.state.get())
            .filter(|previous| previous.attempt == state.attempt);
        if let Some(previous) = &previous {
            state.elapsed_ms = previous.elapsed_ms;
        }
        state.update_progress(previous.as_ref());
        self.inner.state.set(state);
        Some(LoadingAttempt {
            generation,
            owner: Rc::downgrade(&self.inner),
        })
    }

    /// Publish one host snapshot. Pending actions fence off late async progress.
    pub fn publish(&self, attempt: &LoadingAttempt, mut state: LoaderState) -> bool {
        if self.inner.closed.get()
            || self.inner.request.get().is_some()
            || self.inner.generation.get() != attempt.generation
            || !Weak::ptr_eq(&attempt.owner, &Rc::downgrade(&self.inner))
        {
            return false;
        }
        let previous = self.inner.state.get();
        state.elapsed_ms = previous.elapsed_ms;
        if previous.stage == state.stage {
            state.stage_elapsed_ms = previous.stage_elapsed_ms;
        } else {
            state.stage_elapsed_ms = 0;
        }
        state.attempt = previous.attempt;
        state.update_progress(Some(&previous));
        if previous != state {
            self.inner.state.set(state);
        }
        true
    }

    /// Advance on the owner's monotonic clock, including frames without byte updates.
    pub fn advance(&self, now_ms: u64) {
        let delta = now_ms.saturating_sub(self.inner.clock.get());
        if delta == 0 || self.inner.closed.get() {
            return;
        }
        self.inner.clock.set(now_ms);
        if self.inner.generation.get() == 0 {
            return;
        }
        let mut state = self.inner.state.get();
        state.elapsed_ms = state.elapsed_ms.saturating_add(delta);
        state.stage_elapsed_ms = state.stage_elapsed_ms.saturating_add(delta);
        self.inner.state.set(state);
    }

    /// Retire the attempt before servicing an action, so stale completions stay
    /// invalid even after this single queued request has been taken.
    pub fn take_request(&self) -> Option<LoadingRequest> {
        let request = self.inner.request.take()?;
        if let Some(next) = self.inner.generation.get().checked_add(1) {
            self.inner.generation.set(next);
        } else {
            self.close();
        }
        Some(request)
    }

    pub fn close(&self) {
        self.inner.request.set(None);
        self.inner.closed.set(true);
    }
}

impl Drop for LoadingController {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests;
