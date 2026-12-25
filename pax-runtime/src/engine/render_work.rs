use super::{surface_work::*, *};

// Guard every render entry, including early returns and nested fallback paths.
// Refusing admission happens before consuming dirty state or replay work.
pub(super) struct RenderTurn<'a> {
    pub(super) context: &'a mut dyn RenderContext,
}
impl<'a> RenderTurn<'a> {
    pub(super) fn begin(
        context: &'a mut dyn RenderContext,
        runtime: &RuntimeContext,
    ) -> Result<Self, &'static str> {
        if matches!(
            runtime.application.context().phase(),
            pax_runtime_api::AppPhase::Closing | pax_runtime_api::AppPhase::Closed
        ) {
            return Err("app_closing");
        }
        let _graph = runtime.property_graph.enter();
        let frame = runtime.globals().elapsed_frames.get() as u64;
        if context.begin_render_turn(runtime.property_graph.id(), frame) {
            Ok(Self { context })
        } else {
            Err("gpu_backpressure")
        }
    }
}
impl Drop for RenderTurn<'_> {
    fn drop(&mut self) {
        self.context.end_render_turn();
    }
}

#[derive(PartialEq)]
enum PreparationTurn {
    Idle,
    Advanced,
    InitializedIncoming,
}

impl PaxEngine {
    // Changes spanning an empty row and an already visible neighbor must
    // finish recording before the presenter can check for replacements.
    #[doc(hidden)]
    pub fn first_scroll_surface_ready(
        &self,
        state: &RenderWorkState,
        context: &dyn RenderContext,
        id: u32,
        key: &str,
    ) -> bool {
        self.runtime_context
            .settled_scroll_layer(id)
            .is_some_and(|layer| {
                !state.pending_lighting_flushes.contains(&layer)
                    && context.first_surface_ready(layer, key)
                    && context.visible_submissions_drained()
            })
    }

    // Both ordinary drawing and first-paint prerequisites must update surviving
    // tiles, preserve failed removals, and let the backend retain failed flushes.
    pub(super) fn draw_and_flush_layer(
        &self,
        rcs: &mut dyn RenderContext,
        layer: usize,
        plan: Option<&FilteredRenderPlan>,
    ) {
        self.draw_layer(rcs, layer, plan);
        rcs.flush_visible_first(layer, Rc::clone(&self.runtime_context.dirty_canvases));
    }

    // A newly mounted drawing can leave its provisional layer dirty after
    // occlusion assigns its real layer. Finishing the last empty flush here
    // avoids a host turn without admitting any more drawing or submission.
    fn finish_empty_visible_layer(
        &self,
        rcs: &mut dyn RenderContext,
        state: &mut RenderWorkState,
    ) -> Option<(usize, i32)> {
        let dirty = self.runtime_context.dirty_canvas_layers();
        // Preserve the cheap single-layer rejection before looking up its layout.
        // Failed removals stay dirty until reconciliation retries them. Only
        // allow such a sibling (even if attempted) with a known offscreen rank.
        // The live surface check below still covers missing backends.
        let (layer, known_rank) = if let &[layer] = dirty.as_slice() {
            (layer, None)
        } else {
            let mut visible = None;
            for layer in dirty {
                let rank = rcs.ordinary_layer_priority(layer)?;
                if rank <= 0 {
                    if visible.is_some() {
                        return None;
                    }
                    visible = Some((layer, Some(rank)));
                }
            }
            visible?
        };
        if state.attempted_layers.contains(&layer)
            || state.pending_lighting_flushes.contains(&layer)
            || !rcs.retains_canvas_nodes()
            || !rcs.layer_flush_is_empty(layer)
            || !self
                .runtime_context
                .canvas_layer_has_no_drawings_pending(layer)
        {
            return None;
        }
        let rank = known_rank
            .or_else(|| rcs.ordinary_layer_priority(layer))
            .filter(|rank| *rank <= 0)?;
        // Keep the normal backend bookkeeping, including drawing retirement.
        self.draw_and_flush_layer(rcs, layer, None);
        state.attempted_layers.insert(layer);
        Some((layer, rank))
    }

    fn draw_layer(
        &self,
        rcs: &mut dyn RenderContext,
        layer: usize,
        plan: Option<&FilteredRenderPlan>,
    ) {
        if let Some(plan) = plan {
            self.draw_filtered_render_plan(rcs, self.root_expanded_node.as_ref().unwrap(), plan);
        }
        self.runtime_context.recurse_flush_queued_renders(rcs);
        self.runtime_context.dirty_canvases.borrow_mut()[layer] = false;
        if self
            .runtime_context
            .has_canvas_node_removals_on_layer(layer)
        {
            self.runtime_context.set_canvas_dirty(layer);
        }
    }

    pub(super) fn repair_visible_surface_layer(
        &self,
        rcs: &mut dyn RenderContext,
        layer: usize,
    ) -> bool {
        if !rcs.retains_canvas_nodes()
            || !self.runtime_context.is_canvas_dirty(&layer)
            || !self
                .runtime_context
                .canvas_layer_structure_is_settled(layer)
        {
            return false;
        }
        #[cfg(feature = "3d")]
        self.runtime_context
            .resolve_solid_tile_damage(rcs, Some(layer));
        let _repair =
            preparation_diagnostics::Span::new(preparation_diagnostics::Stage::Prerequisite);
        let Ok(plan) = self.build_layer_render_plan(layer) else {
            // Inseparable paths keep the ordinary full-tree fallback. A tile
            // request must not weaken inherited clipping or consume other layers.
            return false;
        };
        self.draw_and_flush_layer(rcs, layer, plan.as_ref());
        self.runtime_context.can_prepare_settled_layer(layer)
    }

    pub(super) fn build_layer_render_plan(
        &self,
        layer: usize,
    ) -> Result<Option<FilteredRenderPlan>, &'static str> {
        let mut selected = Vec::new();
        // Amortize creation of hints over successive plans. Untracked IDs
        // always take the ordinary live path, even when the budget is spent.
        let mut watches_left = 128;
        for id in self.runtime_context.dirty_canvas_layer_candidates(layer) {
            let node = self
                .runtime_context
                .get_expanded_node_by_eid(id)
                .ok_or("missing_dirty_node")?;
            let current = node.occlusion.get().render_layer_id;
            if current != layer {
                if watches_left > 0 {
                    self.runtime_context
                        .watch_deferred_canvas_layer(&node, current);
                    watches_left -= 1;
                }
                continue;
            }
            // A parked drawable can still carry its provisional layer. Keep its
            // dirty bit for the first draw after the group opens.
            if !self.runtime_context.is_undisplayed_parked_node(&node) {
                selected.push(id);
            }
        }
        if selected.is_empty() {
            // A removal-only layer still needs submission, but no traversal.
            return Ok(None);
        }
        let root = self.root_expanded_node.as_ref().ok_or("missing_root")?;
        self.build_filtered_render_plan(root, &selected).map(Some)
    }

    fn setup_render_work(
        &mut self,
        rcs: &mut dyn RenderContext,
        state: &mut RenderWorkState,
        report: &mut RenderWorkReport,
    ) {
        let diagnostics = self.runtime_context.occlusion_state.borrow().diagnostics;
        let dirty_before = diagnostics.then(|| self.runtime_context.dirty_canvas_layers());
        let (layers, failed_removals, flush_layers) =
            self.reconcile_render_work(rcs, &mut |_| {}, false);
        state.retry_reconciliation = !failed_removals.is_empty();
        if let Some(dirty_before) = dirty_before {
            let mut counts = HashMap::<usize, usize>::new();
            for id in self.runtime_context.dirty_canvas_node_ids() {
                if let Some(node) = self.runtime_context.get_expanded_node_by_eid(id) {
                    *counts
                        .entry(node.occlusion.get().render_layer_id)
                        .or_default() += 1;
                }
            }
            report.layer_reconciliation = layers
                .iter()
                .take(32)
                .map(|layer| {
                    (
                        *layer,
                        dirty_before.contains(layer),
                        counts.get(layer).copied().unwrap_or(0),
                    )
                })
                .collect();
        }
        state.pending_lighting_flushes.extend(
            flush_layers
                .into_iter()
                .filter(|layer| !layers.contains(layer)),
        );
        state
            .pending_lighting_flushes
            .retain(|layer| *layer < self.runtime_context.layer_count.get());
        // Removals-only layers also remain authoritative pending work until
        // their complete draw/flush attempt. No copied work queue is kept.
        for layer in layers {
            self.runtime_context.set_canvas_dirty(layer);
        }
        state.setup_complete = true;
    }

    /// Record a contested visible revision into its resident physical surfaces.
    /// The host captures its native prefix and hit view in this same turn. Once
    /// accepted, submission accesses only the renderer until publication or repair.
    #[doc(hidden)]
    pub fn retain_visible_frame(
        &mut self,
        rcs: &mut dyn RenderContext,
        state: &mut RenderWorkState,
    ) -> bool {
        let _graph = self.runtime_context.property_graph.enter();
        if !rcs.can_retain_visible_frame() {
            return false;
        }
        let Ok(turn) = RenderTurn::begin(rcs, &self.runtime_context) else {
            return false;
        };
        let rcs = &mut *turn.context;
        if self
            .runtime_context
            .settled_surface_blocker()
            .is_some_and(|b| b != "geometry")
        {
            return false;
        }
        if !state.setup_complete {
            self.setup_render_work(rcs, state, &mut RenderWorkReport::default());
        }
        if !self.runtime_context.can_present_settled_surfaces() {
            return false;
        }
        let visible = |layer: &usize| {
            rcs.ordinary_layer_priority(*layer)
                .is_none_or(|rank| rank <= 0)
        };
        let mut layers: Vec<_> = self
            .runtime_context
            .dirty_canvas_layers()
            .into_iter()
            .chain(state.pending_lighting_flushes.iter().copied())
            .filter(visible)
            .collect();
        layers.sort_unstable();
        layers.dedup();
        // Preflight every required path before consuming any draw. Cold first
        // paint and inseparable traversals remain owned by the ordinary service.
        let mut plans = Vec::with_capacity(layers.len());
        for layer in layers {
            let plan = if self.runtime_context.is_canvas_dirty(&layer) {
                let Ok(plan) = self.build_layer_render_plan(layer) else {
                    return false;
                };
                plan
            } else {
                None
            };
            plans.push((layer, plan));
        }
        for (layer, plan) in plans {
            self.draw_layer(rcs, layer, plan.as_ref());
            rcs.retain_layer_submission(layer, Rc::clone(&self.runtime_context.dirty_canvases));
            state.pending_lighting_flushes.remove(&layer);
            if !self.runtime_context.can_present_settled_surfaces() {
                return false;
            }
        }
        let retained = !self
            .runtime_context
            .dirty_canvas_layers()
            .into_iter()
            .any(|layer| {
                rcs.ordinary_layer_priority(layer)
                    .is_none_or(|rank| rank <= 0)
            })
            && rcs.can_retain_visible_frame();
        if retained {
            // Retention already separates visible submission from preparation.
            state.publication_requested = false;
        }
        retained
    }

    /// Submit resident visible tiles without inspecting the live scene. A later
    /// host turn resumes after an overrun or GPU backpressure.
    #[doc(hidden)]
    pub fn submit_retained_frame(
        &self,
        rcs: &mut dyn RenderContext,
        slice_ms: f64,
        now_ms: impl Fn() -> f64,
    ) -> bool {
        let Ok(turn) = RenderTurn::begin(rcs, &self.runtime_context) else {
            return false;
        };
        let start = now_ms();
        while turn.context.submit_deferred_surface(true) {
            if now_ms() - start >= slice_ms {
                // Completing the last tile also completes the slice. Inspect
                // demand without starting another submission past the deadline.
                return turn.context.visible_submissions_drained();
            }
        }
        true
    }

    /// Finish an already drawn row immediately after publishing its visible
    /// siblings. The ordinary loader service shares the same row budget.
    #[doc(hidden)]
    pub fn submit_loader_repaint(
        &self,
        rcs: &mut dyn RenderContext,
        state: &mut RenderWorkState,
        max_pixels: u64,
    ) -> bool {
        if !state.initial_row_available() {
            return false;
        }
        let submitted =
            self.try_loader_repaint(rcs, state, |c| c.submit_initial_row_repaint(max_pixels));
        if submitted {
            state.record_initial_row_repaint();
        }
        submitted
    }

    /// Use a spare turn after visible publication to submit one newly bound image.
    #[doc(hidden)]
    pub fn submit_loader_image_repaint(
        &self,
        rcs: &mut dyn RenderContext,
        state: &mut RenderWorkState,
        max_pixels: u64,
    ) -> bool {
        self.try_loader_repaint(rcs, state, |c| c.submit_loader_image_repaint(max_pixels))
    }

    /// A late decode can delay the initial clear repair, but another tile
    /// may already have a new image recorded in its retained scene.
    #[doc(hidden)]
    pub fn submit_loader_exit_row(
        &self,
        rcs: &mut dyn RenderContext,
        state: &mut RenderWorkState,
        max_pixels: u64,
        allow_clear_repair: bool,
    ) -> bool {
        let clear = allow_clear_repair && state.initial_row_available();
        let mut repaired = false;
        let submitted = self.try_loader_repaint(rcs, state, |c| {
            repaired = clear && c.submit_initial_row_repaint(max_pixels);
            repaired || c.submit_loader_image_row(max_pixels)
        });
        if repaired {
            state.record_initial_row_repaint();
        }
        submitted
    }

    fn try_loader_repaint(
        &self,
        rcs: &mut dyn RenderContext,
        state: &mut RenderWorkState,
        submit: impl FnOnce(&mut dyn RenderContext) -> bool,
    ) -> bool {
        if state.loader_repainted {
            return false;
        }
        let Ok(turn) = RenderTurn::begin(rcs, &self.runtime_context) else {
            return false;
        };
        state.loader_repainted = turn.context.visible_submissions_drained() && submit(turn.context);
        state.loader_repainted
    }

    /// Give one retained neighbor a spare submission after visible publication.
    #[doc(hidden)]
    pub fn submit_return_repaint(&self, rcs: &mut dyn RenderContext) -> bool {
        let Ok(turn) = RenderTurn::begin(rcs, &self.runtime_context) else {
            return false;
        };
        turn.context.visible_submissions_drained() && turn.context.submit_return_repaint()
    }

    // One ordinary preparation opportunity may complete one job. Recheck the
    // installed ranks even when a selected lease is still waiting on its GPU
    // target, so it cannot strand other runnable preparation.
    fn service_preparation_turn(
        &self,
        rcs: &mut dyn RenderContext,
        state: &mut RenderWorkState,
        budget: &mut SurfaceWorkBudget,
        now_ms: &impl Fn() -> f64,
        deadline: f64,
        report: &mut RenderWorkReport,
        allow_repaint: bool,
    ) -> PreparationTurn {
        let has_time = deadline - now_ms() >= 0.5;
        // During loading, decoded images can already have been drawn into
        // warm tiles but still need a submission. Let one finish per refresh
        // before preparing more tiles. Preserve the incoming grant for later.
        if has_time
            && !state.loader_repainted
            && match state.loader_repaint {
                LoaderRepaint::Disabled => false,
                LoaderRepaint::Any => rcs.submit_deferred_surface(false),
                LoaderRepaint::OffscreenLead => rcs.submit_offscreen_lead_repaint(),
                LoaderRepaint::InitialRow {
                    max_pixels,
                    latest_start_ms,
                    fallback_to_any,
                } => {
                    let latest = f64::from(latest_start_ms);
                    if state.initial_row_available()
                        && now_ms() < latest
                        && rcs.submit_initial_row_repaint(max_pixels)
                    {
                        state.record_initial_row_repaint();
                        true
                    } else if fallback_to_any {
                        // Preserve the ordinary loader turn. Prefer an image
                        // that bound after its tile was first drawn.
                        (now_ms() < latest && rcs.submit_loader_image_repaint(max_pixels))
                            || rcs.submit_deferred_surface(false)
                    } else {
                        false
                    }
                }
            }
        {
            state.loader_repainted = true;
            return PreparationTurn::Advanced;
        }
        let mut cutoff = if has_time && state.take_incoming_turn() {
            INCOMING_FIRST_DRAW_RANK + 1
        } else {
            i32::MAX
        };
        loop {
            // A selected first draw gets one chance before an optional repaint.
            // If it cannot advance, retain the usual ordering for the rest.
            if cutoff == i32::MAX && allow_repaint && rcs.submit_deferred_surface(false) {
                return PreparationTurn::Advanced;
            }
            let next = self.present_surfaces(rcs, budget, now_ms, cutoff, &state.preparation, true);
            let progress = if cutoff == INCOMING_FIRST_DRAW_RANK + 1 && next.initializations != 0 {
                PreparationTurn::InitializedIncoming
            } else if next.initializations + next.submitted > 0 {
                PreparationTurn::Advanced
            } else {
                PreparationTurn::Idle
            };
            report.preparation.accumulate(next.clone());
            state.preparation.accumulate(next);
            if progress != PreparationTurn::Idle || cutoff == i32::MAX {
                return progress;
            }
            cutoff = i32::MAX;
        }
    }

    /// Service complete rendering units from the current settled scene. No node
    /// list, render pass or property-graph guard survives this call. A chassis may
    /// drain synchronously or resume in a later host task, but must call
    /// `RenderWorkState::begin` after each ordinary tick before resuming drawing.
    /// Unsupported/unclippable paths remain one explicit atomic fallback.
    pub fn service_render_work(
        &mut self,
        rcs: &mut dyn RenderContext,
        state: &mut RenderWorkState,
        budget: &mut SurfaceWorkBudget,
        slice_ms: f64,
        now_ms: impl Fn() -> f64,
    ) -> RenderWorkReport {
        let start = now_ms();
        let mut report = RenderWorkReport {
            visible_pending: true,
            ..Default::default()
        };
        if matches!(
            self.runtime_context.application.context().phase(),
            pax_runtime_api::AppPhase::Closing | pax_runtime_api::AppPhase::Closed
        ) {
            report.blocked = true;
            report.blocker = Some("app_closing");
            return report;
        }
        let turn = match RenderTurn::begin(rcs, &self.runtime_context) {
            Ok(turn) => turn,
            Err(blocker) => {
                report.blocked = true;
                report.blocker = Some(blocker);
                return report;
            }
        };
        let rcs = &mut *turn.context;
        let _graph = self.runtime_context.property_graph.enter();
        let diagnostics = self.runtime_context.occlusion_state.borrow().diagnostics;
        // Geometry may need the ordinary frame's setup, but reactive/occlusion
        // settlement is never smuggled into a continuation. After setup, even a
        // geometry-only change requires the next normal settlement opportunity.
        if let Some(blocker) = self.runtime_context.settled_surface_blocker() {
            if blocker != "geometry" || state.setup_complete {
                report.blocked = true;
                report.blocker = Some(blocker);
                return report;
            }
        }
        if !state.setup_complete {
            let setup = now_ms();
            self.setup_render_work(rcs, state, &mut report);
            report.max_unit_ms = now_ms() - setup;
            report.setup_ms = report.max_unit_ms;
            if now_ms() - start >= slice_ms {
                report.pending = true;
                report.elapsed_ms = now_ms() - start;
                return report;
            }
        }

        // After a coverage repair, even an empty visible pass can end a long
        // chain of submitted frames that never reach the display. Reclassify
        // the live view first and preserve the epoch's preparation allowance.
        let publish = std::mem::take(&mut state.publication_requested);
        if publish {
            state.urgent_complete = false;
        }
        let mut finish_incoming = false;
        loop {
            if let Some(blocker) = self.runtime_context.settled_surface_blocker() {
                report.blocked = true;
                report.blocker = Some(blocker);
                break;
            }
            let unit_start = now_ms();
            // Finish visible surfaces before selecting ordinary or speculative
            // work. One tile (including missing captures) is atomic: a CPU
            // overrun is reported, never presented as a half-built replacement.
            let next = self.present_surfaces(rcs, budget, &now_ms, 1, &state.preparation, true);
            let visible_wait = next.visible_wait.is_some();
            // Submitting a visible replay can exhaust this slice. Give a
            // complete viewport the same boundary as an ordinary redraw,
            // even if the next grant could also start an offscreen job.
            state.yield_after_visible_draw |=
                state.yield_after_visible_replay && next.submitted != 0;
            let mut prepared = next.initializations + next.submitted > 0;
            let visible_needs_draw = next.dirty_layers > 0 || next.unfiltered_layers > 0;
            report.preparation.accumulate(next.clone());
            state.preparation.accumulate(next);
            // Configuration alone cannot cover the approaching edge.
            // Recheck urgent work before replaying the sole selected rank.
            // A pending initializer must yield to the competing redraw.
            if std::mem::take(&mut finish_incoming)
                && !prepared
                && !visible_wait
                && !visible_needs_draw
                && rcs.visible_submissions_drained()
                && start + slice_ms - now_ms() >= 0.5
                && budget.admits(
                    state.preparation.initializations
                        + state.preparation.recorded
                        + state.preparation.submitted,
                    state.preparation.elapsed_ms,
                )
            {
                let next = self.present_surfaces(
                    rcs,
                    budget,
                    &now_ms,
                    INCOMING_FIRST_DRAW_RANK + 1,
                    &state.preparation,
                    true,
                );
                prepared = next.initializations + next.submitted > 0;
                report.preparation.accumulate(next.clone());
                state.preparation.accumulate(next);
            }
            let tried_preparation = !prepared
                && !visible_needs_draw
                && !publish
                && !state.yield_after_visible_draw
                && state.prefer_preparation
                && report.units == 0;
            if tried_preparation {
                // Missing visible content always goes first. After an ordinary
                // redraw, give admitted preparation a turn before another one,
                // even if a new tick has dirtied that animation again. Only do
                // this at a service boundary: cheap visible layers can still
                // share a slice. Reselect current demand, not a saved job.
                let turn = self.service_preparation_turn(
                    rcs,
                    state,
                    budget,
                    &now_ms,
                    start + slice_ms,
                    &mut report,
                    false,
                );
                prepared = turn != PreparationTurn::Idle;
                finish_incoming =
                    state.finish_incoming && turn == PreparationTurn::InitializedIncoming;
                if prepared {
                    state.prefer_preparation = false;
                }
            }
            if prepared {
                state.urgent_complete = false;
                report.units += 1;
            } else {
                let mut layers: Vec<_> = self
                    .runtime_context
                    .dirty_canvas_layers()
                    .into_iter()
                    .chain(state.pending_lighting_flushes.iter().copied())
                    .filter(|l| !state.attempted_layers.contains(l))
                    .collect();
                layers.sort_unstable();
                layers.dedup();
                // A priority read can inspect every installed DOM canvas on the
                // layer. Sample once per candidate for this selection only.
                let selected = layers
                    .into_iter()
                    .map(|layer| (layer, rcs.ordinary_layer_priority(layer)))
                    .min_by_key(|(layer, rank)| (rank.unwrap_or(i32::MAX), *layer));
                let visible = selected.is_some_and(|(_, rank)| rank.is_some_and(|r| r <= 0));
                if !visible && rcs.submit_deferred_surface(true) {
                    // A scroll can expose a tile between service calls without
                    // dirtying any node in its logical layer.
                    state.urgent_complete = false;
                    state.yield_after_visible_draw = true;
                    report.units += 1;
                    report.max_unit_ms = report.max_unit_ms.max(now_ms() - unit_start);
                    if now_ms() - start >= slice_ms {
                        report.pending = true;
                        break;
                    }
                    continue;
                }
                // Always offer one host boundary between urgent and optional
                // work, even if urgent work happened to complete very cheaply.
                if visible_wait {
                    state.urgent_complete = false;
                } else if !visible && !state.urgent_complete {
                    state.urgent_complete = true;
                    // A preferred offscreen initialization submits no pixels.
                    // Once visible demand has been rechecked, let a ready tile
                    // use the rest of the same slice and preparation allowance.
                    let only_optional_init = report.units == 1
                        && report.preparation.initializations == 1
                        && report.preparation.urgent_units == 0;
                    if publish
                        || state.yield_after_visible_draw
                        || (report.units > 0 && !only_optional_init)
                    {
                        state.yield_after_visible_draw = false;
                        report.pending = true;
                        break;
                    }
                }
                if let Some((layer, rank)) = selected {
                    let ordinary_start = now_ms();
                    if visible {
                        state.urgent_complete = false;
                        state.yield_after_visible_draw = true;
                    }
                    let lighting_only = !self.runtime_context.is_canvas_dirty(&layer);
                    // Validate only this unit, then consume that exact plan.
                    // Unrelated warm layers need no ancestor walks here; their
                    // current paths are checked when they are actually selected.
                    let plan = if lighting_only {
                        Ok(None)
                    } else if rcs.retains_canvas_nodes() && rank.is_some() {
                        self.build_layer_render_plan(layer)
                    } else {
                        Err("inseparable_layer")
                    };
                    if let Ok(plan) = plan {
                        let draws_content = plan.is_some();
                        let traced_nodes = diagnostics.then(|| {
                            plan.as_ref()
                                .map(|plan| plan.dirty_nodes.iter().copied().collect::<Vec<_>>())
                                .unwrap_or_default()
                        });
                        self.draw_and_flush_layer(rcs, layer, plan.as_ref());
                        state.pending_lighting_flushes.remove(&layer);
                        state.attempted_layers.insert(layer);
                        if let Some(nodes) = traced_nodes {
                            if report.layer_draws.len() < 32 {
                                report.layer_draws.push((
                                    layer,
                                    rank,
                                    nodes.len(),
                                    nodes
                                        .iter()
                                        .filter(|id| self.runtime_context.is_canvas_node_dirty(id))
                                        .count(),
                                ));
                            }
                        }
                        report.ordinary_layers += 1;
                        if draws_content {
                            report.ordinary_drawn_layers += 1;
                            report.ordinary_drawn_ms += now_ms() - ordinary_start;
                        } else {
                            report.ordinary_flush_only_layers += 1;
                            report.ordinary_flush_only_ms += now_ms() - ordinary_start;
                        }
                    } else {
                        // Do not weaken inherited masks/groups/unclippable
                        // semantics to obtain a smaller scheduling unit.
                        // The synchronous fallback flushes dirty content layers;
                        // clean lighting-only layers still need their own turn.
                        let dirty = self.runtime_context.dirty_canvas_layers();
                        state.attempted_layers.extend(dirty.iter().copied());
                        for layer in dirty {
                            state.pending_lighting_flushes.remove(&layer);
                        }
                        self.render_with_callbacks(rcs, false, &mut |_| {}, &mut |_, _, _| {});
                        report.atomic_fallbacks += 1;
                    }
                    report.units += 1;
                    report.ordinary_ms += now_ms() - ordinary_start;
                    state.prefer_preparation = true;
                } else {
                    let prepared = if tried_preparation {
                        rcs.submit_deferred_surface(false)
                    } else {
                        let turn = self.service_preparation_turn(
                            rcs,
                            state,
                            budget,
                            &now_ms,
                            start + slice_ms,
                            &mut report,
                            true,
                        );
                        // An initializer can also win after ordinary work drains.
                        // Recheck its first draw before unrelated warm repaints,
                        // unless initialization exposed ordinary work again.
                        finish_incoming = state.finish_incoming
                            && turn == PreparationTurn::InitializedIncoming
                            && !self.runtime_context.has_dirty_canvas_layers()
                            && state.pending_lighting_flushes.is_empty();
                        turn != PreparationTurn::Idle
                    };
                    if !prepared {
                        let completed = state.preparation.initializations
                            + state.preparation.recorded
                            + state.preparation.submitted;
                        report.allowance_exhausted =
                            !budget.admits(completed, state.preparation.elapsed_ms);
                        report.blocked = self.runtime_context.has_canvas_render_work()
                            || !state.pending_lighting_flushes.is_empty()
                            || state.preparation.deferred > 0;
                        break;
                    }
                    report.units += 1;
                }
            }
            report.max_unit_ms = report.max_unit_ms.max(now_ms() - unit_start);
            if now_ms() - start >= slice_ms {
                report.pending = true;
                break;
            }
        }
        // A failed warm flush must not hold publication of an already-drawn
        // viewport. Failed visible (or unclassified fallback) layers still do.
        // A cold draw can also complete the viewport as a side effect of
        // replaying its layer. Recheck visible work before spending a second
        // host turn just to discover that the frame can already be sealed.
        let finished_draw = (state.yield_after_visible_draw
            || (state.yield_after_visible_replay && report.preparation.submitted != 0))
            && report.pending
            && report.units != 0
            && report.preparation.visible_wait.is_none()
            && self.runtime_context.can_present_settled_surfaces();
        // Most draws leave only offscreen work. Use the normal live check
        // once, and repeat it only if an empty flush changed the backend.
        let visible_layers_pending = |rcs: &dyn RenderContext, state: &RenderWorkState| {
            self.runtime_context
                .dirty_canvas_layers()
                .into_iter()
                .chain(state.pending_lighting_flushes.iter().copied())
                .any(|layer| {
                    rcs.ordinary_layer_priority(layer)
                        .is_none_or(|rank| rank <= 0)
                })
        };
        report.visible_pending = report.blocker.is_some()
            || !(state.urgent_complete || finished_draw)
            || visible_layers_pending(rcs, state);
        if report.visible_pending
            && finished_draw
            && !state.urgent_complete
            && report.ordinary_drawn_layers != 0
            && report.blocker.is_none()
        {
            let started = now_ms();
            if let Some((layer, rank)) = self.finish_empty_visible_layer(rcs, state) {
                if diagnostics && report.layer_draws.len() < 32 {
                    report.layer_draws.push((layer, Some(rank), 0, 0));
                }
                let elapsed = now_ms() - started;
                report.ordinary_layers += 1;
                report.ordinary_flush_only_layers += 1;
                report.ordinary_ms += elapsed;
                report.ordinary_flush_only_ms += elapsed;
                report.max_unit_ms = report.max_unit_ms.max(elapsed);
                report.units += 1;
                report.visible_pending = visible_layers_pending(rcs, state);
            }
        }
        report.visible_pending = report.visible_pending
            || (!state.urgent_complete && !rcs.ordinary_surface_work_drained());
        if !report.visible_pending && !state.urgent_complete {
            // The last visible draw consumed the slice. Keep the host boundary
            // before optional work without asking for an empty completion turn.
            state.urgent_complete = true;
            state.yield_after_visible_draw = false;
        }
        report.elapsed_ms = now_ms() - start;
        report
    }
}
