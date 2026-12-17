//! Cooperative admission for drawing capture and surface submission. A drawing
//! capture or GPU submission is atomic; the allowance limits starting more work.

/// CPU-time allowance for preparing settled drawings between application ticks.
/// Actual elapsed CPU time limits further work; at least one eligible job can
/// make progress. Unrelated expensive jobs do not predict the next job's cost.
pub struct SurfaceWorkBudget {
    allowance_ms: f64,
}

impl SurfaceWorkBudget {
    pub fn new(allowance_ms: f64) -> Self {
        Self {
            allowance_ms: allowance_ms.max(0.0),
        }
    }

    pub fn admits(&self, completed: usize, elapsed_ms: f64) -> bool {
        completed == 0 || elapsed_ms < self.allowance_ms
    }
}

#[derive(Clone, Default, serde::Serialize)]
pub struct PreparationStageTiming {
    pub count: usize,
    pub total_ms: f64,
    pub max_ms: f64,
}

/// Fixed-stage, opt-in CPU attribution for cold preparation. Image replay is a
/// subphase of replay; neither submission nor presentation measures GPU completion.
#[derive(Clone, Default, serde::Serialize)]
pub struct PreparationDiagnostics {
    pub stages: std::collections::BTreeMap<&'static str, PreparationStageTiming>,
    pub targeted_surfaces: usize,
    /// Already-presented dirty surfaces included alongside the selected targets.
    pub additional_surfaces: usize,
    pub image_uploads: usize,
    pub image_upload_bytes: usize,
}

impl PreparationDiagnostics {
    fn accumulate(&mut self, next: Self) {
        for (name, sample) in next.stages {
            let current = self.stages.entry(name).or_default();
            current.count += sample.count;
            current.total_ms += sample.total_ms;
            current.max_ms = current.max_ms.max(sample.max_ms);
        }
        self.targeted_surfaces += next.targeted_surfaces;
        self.additional_surfaces += next.additional_surfaces;
        self.image_uploads += next.image_uploads;
        self.image_upload_bytes += next.image_upload_bytes;
    }
}

/// Prerequisite for retrying a selected first-paint job on its current assignment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceWait {
    Region,
    DirtyLayer,
    RenderPath(&'static str),
    Settlement(&'static str),
    Allowance,
    FallbackTarget,
    ReplayTarget,
}

#[derive(Clone, Default, serde::Serialize)]
pub struct SurfaceWorkReport {
    pub initializations: usize,
    pub recorded: usize,
    pub fallbacks: usize,
    pub submitted: usize,
    /// Visible initialization/submission units serviced in this display epoch.
    /// Diagnostic only: starting initialization is not presented content.
    pub urgent_units: usize,
    pub deferred: usize,
    pub cache_misses: usize,
    pub dirty_layers: usize,
    pub unfiltered_layers: usize,
    /// First deferred visible layer and its prerequisite at the most recent selection.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visible_wait: Option<(usize, SurfaceWait)>,
    pub blocked: bool,
    pub blocker: Option<&'static str>,
    pub elapsed_ms: f64,
    /// Absent unless runtime diagnostics are enabled. Fixed-size stage aggregates,
    /// never per-node or per-command logs; no effect on admission or readiness.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diagnostics: Option<PreparationDiagnostics>,
}

impl SurfaceWorkReport {
    pub(super) fn accumulate(&mut self, next: Self) {
        self.initializations += next.initializations;
        self.recorded += next.recorded;
        self.fallbacks += next.fallbacks;
        self.submitted += next.submitted;
        self.urgent_units += next.urgent_units;
        // Deferred is the queue snapshot from the latest opportunity, not work
        // completed; the other counts describe attempts across opportunities.
        self.deferred = next.deferred;
        self.visible_wait = next.visible_wait;
        self.cache_misses += next.cache_misses;
        self.dirty_layers += next.dirty_layers;
        self.unfiltered_layers += next.unfiltered_layers;
        self.blocked |= next.blocked;
        self.blocker = next.blocker.or(self.blocker);
        self.elapsed_ms += next.elapsed_ms;
        if let Some(diagnostics) = next.diagnostics {
            self.diagnostics
                .get_or_insert_with(Default::default)
                .accumulate(diagnostics);
        }
    }
}

/// Replay rank reserved for one admitted, unsubmitted tile selected for an optional first draw.
#[doc(hidden)]
pub const INCOMING_FIRST_DRAW_RANK: i32 = 1;

/// Optional retained submissions allowed to precede a first draw during loading.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoaderRepaint {
    #[default]
    Disabled,
    Any,
    OffscreenLead,
    InitialRow {
        max_pixels: u64,
        latest_start_ms: u32,
        fallback_to_any: bool,
    },
}

/// Per-display-frame accounting for cooperative rendering. This is not a scene
/// snapshot or work queue: pending nodes, layers and surfaces remain authoritative
/// in the runtime/backend and are selected again at every service boundary.
#[derive(Default)]
pub struct RenderWorkState {
    epoch: Option<u32>,
    incoming_selected: bool,
    incoming_attempted: bool,
    pub(super) loader_repaint: LoaderRepaint,
    loader_epoch: Option<u32>,
    pub(super) loader_repainted: bool,
    // Shared across display epochs and publication paths. Unconfigured hosts get one row.
    initial_rows_remaining: Option<u8>,
    pub(super) setup_complete: bool,
    // Backend initialization can defer a removal while application ticks are
    // held. Retry that reconciliation in the next display epoch.
    pub(super) retry_reconciliation: bool,
    pub(super) urgent_complete: bool,
    // A previous publication fell behind changing visible demand. Recheck
    // visible work before extending the next fence with optional draws.
    pub(super) publication_requested: bool,
    // A draw may exhaust its CPU slice before the renderer can seal visible
    // work. Give the host that opportunity before submitting offscreen pixels.
    pub(super) yield_after_visible_draw: bool,
    pub(super) yield_after_visible_replay: bool,
    // A cheap initialization may leave time for its selected first draw.
    pub(super) finish_incoming: bool,
    // A frame boundary must not repeatedly put animation redraws ahead of
    // admitted incoming tiles. This is a turn, not a saved surface selection.
    pub(super) prefer_preparation: bool,
    pub(super) preparation: SurfaceWorkReport,
    // Failed layers wait for a later tick rather than spinning between host tasks.
    pub(super) attempted_layers: std::collections::HashSet<usize>,
    // Lighting uniforms can need submission without any canvas-content redraw.
    // Keep unsubmitted layer IDs across ticks; they are not captured scene data.
    pub(super) pending_lighting_flushes: std::collections::HashSet<usize>,
}

impl RenderWorkState {
    #[doc(hidden)]
    pub fn set_yield_after_visible_replay(&mut self, enabled: bool) {
        self.yield_after_visible_replay = enabled;
    }

    #[doc(hidden)]
    pub fn request_publication_boundary(&mut self) {
        self.publication_requested = true;
    }

    /// Allow the current host grant to service the selected optional tile once this epoch.
    #[doc(hidden)]
    pub fn set_incoming_surface_selected(&mut self, selected: bool) {
        self.incoming_selected = selected;
    }

    #[doc(hidden)]
    pub fn set_finish_incoming(&mut self, enabled: bool) {
        self.finish_incoming = enabled;
    }

    #[doc(hidden)]
    pub fn set_loader_repaint_enabled(&mut self, enabled: bool) {
        self.set_loader_repaint(if enabled {
            LoaderRepaint::Any
        } else {
            LoaderRepaint::Disabled
        });
    }

    #[doc(hidden)]
    pub fn set_loader_repaint(&mut self, policy: LoaderRepaint) {
        self.loader_repaint = policy;
    }

    /// A publication can precede this refresh's ordinary tick. Share its
    /// loader turn without renewing preparation or disturbing the current draw.
    #[doc(hidden)]
    pub fn advance_loader_epoch(&mut self, epoch: u32) {
        if self.loader_epoch != Some(epoch) {
            self.loader_epoch = Some(epoch);
            self.loader_repainted = false;
        }
    }

    /// Configure the initial hold once. Repeated setup cannot replenish spent rows.
    #[doc(hidden)]
    pub fn set_initial_row_repaint_limit(&mut self, rows: u8) {
        self.initial_rows_remaining.get_or_insert(rows.min(3));
    }

    pub(super) fn initial_row_available(&self) -> bool {
        self.initial_rows_remaining != Some(0)
    }

    pub(super) fn record_initial_row_repaint(&mut self) {
        debug_assert!(self.initial_row_available());
        *self.initial_rows_remaining.get_or_insert(1) -= 1;
    }

    pub(super) fn take_incoming_turn(&mut self) -> bool {
        if !self.incoming_selected || self.incoming_attempted {
            return false;
        }
        self.incoming_attempted = true;
        true
    }

    /// Begin drawing after a settled tick. Multiple ticks/completions in one
    /// display epoch share preparation accounting, including its first-job grant.
    pub fn begin(&mut self, epoch: u32) {
        self.continue_epoch(epoch);
        self.setup_complete = false;
        self.urgent_complete = false;
        self.yield_after_visible_draw = false;
        self.attempted_layers.clear();
    }

    /// Continue the same settled scene in a new display epoch. Preparation gets
    /// a fresh allowance, but expensive completed setup must not restart merely
    /// because it consumed an entire previous slice.
    pub fn continue_epoch(&mut self, epoch: u32) {
        if self.epoch != Some(epoch) {
            if self.retry_reconciliation {
                self.setup_complete = false;
            }
            self.incoming_attempted = false;
            self.advance_loader_epoch(epoch);
            self.preparation = SurfaceWorkReport::default();
            self.attempted_layers.clear();
            self.epoch = Some(epoch);
        }
    }
}

/// One synchronous service result. `pending` requests another host task;
/// `blocked` waits for a normal settlement/completion opportunity, not a busy loop.
/// CPU times include atomic overruns and do not measure GPU completion.
#[derive(Default, serde::Serialize)]
pub struct RenderWorkReport {
    pub pending: bool,
    /// Required visible drawing has not completed. A host may publish when this
    /// is false and its visible surface submissions are acknowledged, even if
    /// `pending` or `blocked` still describes optional offscreen work.
    pub visible_pending: bool,
    pub blocked: bool,
    pub blocker: Option<&'static str>,
    pub allowance_exhausted: bool,
    pub ordinary_layers: usize,
    pub ordinary_drawn_layers: usize,
    pub ordinary_flush_only_layers: usize,
    pub atomic_fallbacks: usize,
    pub units: usize,
    pub elapsed_ms: f64,
    /// Setup and ordinary drawing are measured, not charged to preparation.
    pub setup_ms: f64,
    pub ordinary_ms: f64,
    pub ordinary_drawn_ms: f64,
    pub ordinary_flush_only_ms: f64,
    pub max_unit_ms: f64,
    pub preparation: SurfaceWorkReport,
    /// Opt-in setup attribution: (layer, dirty before reconciliation, pending nodes).
    /// At most 32 layers per service; empty when runtime diagnostics are disabled.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub layer_reconciliation: Vec<(usize, bool, usize)>,
    /// Opt-in draw attribution: (layer, current priority, selected nodes, still dirty).
    /// At most 32 units per service, without retaining scene nodes between calls.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub layer_draws: Vec<(usize, Option<i32>, usize, usize)>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn publication_before_tick_only_advances_the_loader_turn() {
        let mut state = RenderWorkState::default();
        state.begin(50);
        state.loader_repainted = true;
        state.incoming_attempted = true;
        state.preparation.submitted = 1;
        state.attempted_layers.insert(2);
        state.retry_reconciliation = true;
        state.setup_complete = true;

        state.advance_loader_epoch(52);
        assert!(!state.loader_repainted);
        assert_eq!(state.epoch, Some(50));
        assert!(state.incoming_attempted && state.setup_complete);
        assert_eq!(state.preparation.submitted, 1);
        assert!(state.attempted_layers.contains(&2));

        state.loader_repainted = true;
        state.advance_loader_epoch(52);
        state.begin(52);
        assert!(state.loader_repainted);
        assert_eq!(state.preparation.submitted, 0);
        assert!(!state.incoming_attempted);
        state.continue_epoch(53);
        assert!(!state.loader_repainted);
    }

    #[test]
    fn continuation_and_extra_ticks_do_not_replenish_frame_allowance() {
        let mut state = RenderWorkState::default();
        state.begin(7);
        state.preparation.submitted = 1;
        state.preparation.elapsed_ms = 6.0;
        state.setup_complete = true;
        state.loader_repainted = true;
        state.begin(7);
        assert!(state.loader_repainted);
        assert_eq!(state.preparation.submitted, 1);
        assert_eq!(state.preparation.elapsed_ms, 6.0);
        assert!(!state.setup_complete);
        assert!(!SurfaceWorkBudget::new(4.0).admits(1, state.preparation.elapsed_ms));
        state.begin(8);
        assert!(!state.loader_repainted);
        assert_eq!(state.preparation.submitted, 0);
        assert_eq!(state.preparation.elapsed_ms, 0.0);
    }
    #[test]
    fn incoming_turn_is_revocable_and_shared_across_ticks_in_one_epoch() {
        let mut state = RenderWorkState::default();
        state.begin(10);
        assert!(!state.take_incoming_turn());
        state.set_incoming_surface_selected(true);
        state.set_incoming_surface_selected(false);
        assert!(!state.take_incoming_turn());
        state.set_incoming_surface_selected(true);
        assert!(state.take_incoming_turn());
        state.begin(10);
        assert!(!state.take_incoming_turn());
        state.continue_epoch(11);
        assert!(state.take_incoming_turn());
    }

    #[test]
    fn atomic_overrun_stops_more_work_but_never_starves_first_job() {
        let budget = SurfaceWorkBudget::new(4.0);
        assert!(budget.admits(0, 0.0));
        assert!(!budget.admits(1, 8.0));
        assert!(budget.admits(0, 0.0));
        // A later epoch with cheap work is not poisoned by the overrun.
        assert!(budget.admits(1, 0.5));
        assert!(!budget.admits(2, 4.0));
    }
}

#[cfg(test)]
mod continuation_tests {
    use super::*;
    #[test]
    fn new_display_epoch_preserves_completed_startup_setup() {
        let mut state = RenderWorkState::default();
        state.begin(1);
        state.setup_complete = true;
        state.preparation.submitted = 1;
        state.continue_epoch(2);
        assert!(state.setup_complete);
        assert_eq!(state.preparation.submitted, 0);
        state.begin(2);
        assert!(!state.setup_complete, "a new scene must still reconcile");
    }
}
