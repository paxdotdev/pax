//! Batched Web adapter for the shared policy. DOM measurement/installation stay
//! in the browser; activity, coverage ranking, and admission do not.
use pax_message::serde::{Deserialize, Serialize};
use pax_runtime::engine::surface_preparation::{self, PreparationHost, PreparedHost};
use pax_runtime::engine::surface_scheduling::{
    self as shared, Coverage, CoverageRect, HostObservation, ScrollActivityTracker, SurfaceBudget,
    SurfaceCandidate,
};
use std::collections::{BTreeMap, HashSet};

#[derive(Deserialize)]
#[serde(crate = "pax_message::serde", rename_all = "camelCase")]
pub(crate) struct Snapshot {
    pub version: u32,
    pub now: f64,
    pub capacity: usize,
    #[serde(default)]
    pub layers: Vec<usize>,
    #[serde(default)]
    pub hosts: Vec<Host>,
    pub candidates: Vec<Candidate>,
    #[serde(default)]
    idle_before_scroll: bool,
    #[serde(default)]
    pub resources: Option<Resources>,
}

#[derive(Deserialize)]
#[serde(crate = "pax_message::serde", rename_all = "camelCase")]
pub(crate) struct Resources {
    viewport_pixels: u64,
    unreleased_pixels: u64,
    #[serde(default)]
    pub unavailable_surfaces: usize,
}

#[derive(Deserialize)]
#[serde(crate = "pax_message::serde", rename_all = "camelCase")]
pub(crate) struct Host {
    id: u32,
    parent: Option<u32>,
    bounds: [f64; 4],
    // Only the legacy single-pass scheduler takes an independently supplied visible clip.
    visible: Option<[f64; 4]>,
    viewport: [f64; 2],
    offset: [f64; 2],
    observed: [f64; 2],
    basis: [f64; 4],
    #[serde(default)]
    projection: Option<[f64; 16]>,
    active: bool,
    geometry: String,
    #[serde(default)]
    content: Option<[f64; 2]>,
    #[serde(default)]
    content_origin: [f64; 2],
    #[serde(default)]
    intermediate_clip: Option<[f64; 4]>,
}

#[derive(Deserialize)]
#[serde(crate = "pax_message::serde", rename_all = "camelCase")]
pub(crate) struct PreparationSnapshot {
    version: u32,
    now: f64,
    viewport: [f64; 4],
    hosts: Vec<Host>,
    #[serde(default)]
    track_mount_exposure: bool,
    #[serde(default)]
    idle_before_scroll: bool,
    #[serde(default)]
    readiness: Vec<(String, f64)>,
}

impl PreparationSnapshot {
    pub(crate) fn mount_inputs(&self) -> ([f64; 4], Vec<(u32, [f64; 2])>) {
        (
            self.viewport,
            self.hosts.iter().map(|h| (h.id, h.observed)).collect(),
        )
    }
}

#[derive(Clone, Copy)]
struct ReturnRegion {
    bounds: CoverageRect,
    left_at: f64,
    latest_jump: bool,
}

fn same_content_space(old: &PreparationHost, new: &PreparationHost) -> bool {
    old.geometry.parent == new.geometry.parent
        && old.geometry.viewport == new.geometry.viewport
        && old.content == new.content
        && old.content_origin == new.content_origin
}

#[derive(Clone, Copy)]
struct ScrollView {
    required: CoverageRect,
    offset: [f64; 2],
}

impl ScrollView {
    fn replaced_by(self, next: Self) -> bool {
        // A parent can expose a different strip without scrolling this host.
        // The old aperture must reach the new one under the host's own motion.
        let dx = next.offset[0] - self.offset[0];
        let dy = next.offset[1] - self.offset[1];
        !self.required.intersects(next.required)
            && CoverageRect {
                left: self.required.left + dx,
                top: self.required.top + dy,
                right: self.required.right + dx,
                bottom: self.required.bottom + dy,
            }
            .intersects(next.required)
    }
}

pub(crate) struct PreparedTransaction {
    pub policy: surface_preparation::PreparationPolicy,
    pub demand: Option<std::rc::Rc<pax_runtime::engine::selection_policy::ViewportDemand>>,
    pub now: f64,
    pub hosts: BTreeMap<u32, PreparationHost>,
    pub plans: BTreeMap<u32, PreparedHost>,
    disjoint_scrolls: HashSet<u32>,
    // Kept only for moving, visible hosts while mounting awaits its first foreground grant.
    mount_origins: BTreeMap<u32, ScrollView>,
    // The last nonoverlapping viewport, in this host's content coordinates.
    // Its rectangle suggests reuse. Current tile descriptors and submission
    // state decide whether any backing is actually eligible.
    return_regions: BTreeMap<u32, ReturnRegion>,
}

#[derive(Serialize)]
#[serde(crate = "pax_message::serde", rename_all = "camelCase")]
pub(crate) struct PreparedSummary {
    id: u32,
    visible: [f64; 4],
    required: [f64; 4],
    prepared: [f64; 4],
    #[serde(skip_serializing_if = "Option::is_none")]
    return_region: Option<[f64; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    disjoint_scroll: Option<bool>,
    horizon_ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    unavailable_reason: Option<&'static str>,
}

impl PreparedTransaction {
    pub fn return_region(&self, id: u32) -> Option<CoverageRect> {
        self.return_regions.get(&id).map(|region| region.bounds)
    }

    fn observe_scrolls(
        &mut self,
        previous: &Self,
        moved: HashSet<u32>,
        track_mount_exposure: bool,
    ) {
        const RETURN_WINDOW_MS: f64 = 5_000.;
        if self.now < previous.now
            || (moved.is_empty()
                && previous.return_regions.is_empty()
                && (!track_mount_exposure || previous.mount_origins.is_empty()))
        {
            return;
        }
        let mut jumps = HashSet::new();
        let carried = previous
            .mount_origins
            .keys()
            .filter(|id| track_mount_exposure && !moved.contains(id));
        for &id in moved.iter().chain(carried) {
            let scrolled = moved.contains(&id);
            let Some(new) = self.hosts.get(&id) else {
                continue;
            };
            let old = &previous.hosts[&id];
            let last = ScrollView {
                required: previous.plans[&id].required,
                offset: old.geometry.offset,
            };
            let now = ScrollView {
                required: self.plans[&id].required,
                offset: new.geometry.offset,
            };
            if !same_content_space(old, new)
                || old.geometry.basis != new.geometry.basis
                || old.geometry.projection != new.geometry.projection
                || previous.plans[&id].unavailable_reason.is_some()
                || self.plans[&id].unavailable_reason.is_some()
                || !last.required.has_area()
                || !now.required.has_area()
            {
                continue;
            }
            if scrolled && last.replaced_by(now) {
                jumps.insert(id);
            }
            if track_mount_exposure {
                let start = previous.mount_origins.get(&id).copied().unwrap_or(last);
                if scrolled && start.replaced_by(now) {
                    self.disjoint_scrolls.insert(id);
                } else {
                    self.mount_origins.insert(id, start);
                }
            }
        }
        let new_jump = !jumps.is_empty();
        for (&id, plan) in &self.plans {
            let Some(old_plan) = previous.plans.get(&id) else {
                continue;
            };
            let host = &self.hosts[&id];
            let old = &previous.hosts[&id];
            if plan.unavailable_reason.is_some()
                || old_plan.unavailable_reason.is_some()
                || !same_content_space(old, host)
            {
                continue;
            }
            let mut ancestor = Some(id);
            let mut displaced = false;
            if new_jump {
                while let Some(owner) = ancestor {
                    if jumps.contains(&owner) {
                        displaced = true;
                        break;
                    }
                    ancestor = self.hosts[&owner].geometry.parent;
                }
            }
            if displaced && (old_plan.required.has_area() || plan.required.has_area()) {
                // A parent's jump can remove a shelf from view without changing
                // the shelf's own scroll offset. Its submitted pixels were part
                // of the same displayed viewport.
                if old_plan.required.has_area() && !plan.required.intersects(old_plan.required) {
                    self.return_regions.insert(
                        id,
                        ReturnRegion {
                            bounds: old_plan.required,
                            left_at: self.now,
                            latest_jump: true,
                        },
                    );
                }
            } else if let Some(mut region) = previous.return_regions.get(&id).copied() {
                // Keep the most recent view while its submitted tiles fit. An
                // older nested view has only its original short return window.
                region.latest_jump &= !new_jump;
                if region.latest_jump || self.now - region.left_at <= RETURN_WINDOW_MS {
                    self.return_regions.insert(id, region);
                }
            }
        }
        self.disjoint_scrolls.extend(jumps);
    }

    pub fn summaries(&self) -> Vec<PreparedSummary> {
        self.plans
            .iter()
            .map(|(&id, p)| PreparedSummary {
                id,
                visible: edges(p.visible),
                required: edges(p.required),
                prepared: edges(p.prepared),
                return_region: self.return_region(id).map(edges),
                disjoint_scroll: self.disjoint_scrolls.contains(&id).then_some(true),
                horizon_ms: p.horizon_ms(),
                unavailable_reason: p.unavailable_reason,
            })
            .collect()
    }
}

fn edges(r: CoverageRect) -> [f64; 4] {
    [r.left, r.top, r.right, r.bottom]
}

pub(crate) fn prepare(
    snapshot: PreparationSnapshot,
    activity: &mut ScrollActivityTracker,
    latency: &mut surface_preparation::PreparationLatency,
    previous: Option<&PreparedTransaction>,
) -> Result<PreparedTransaction, &'static str> {
    if snapshot.version != 1
        || !snapshot.now.is_finite()
        || !snapshot.viewport.iter().all(|v| v.is_finite())
    {
        return Err("invalid preparation observation version/time/viewport");
    }
    let mut hosts = BTreeMap::new();
    let mut moved = HashSet::new();
    for h in snapshot.hosts {
        activity.observe_viewport(h.id, h.observed, h.viewport, snapshot.now, &h.geometry);
        if previous
            .and_then(|p| p.hosts.get(&h.id))
            .is_some_and(|old| old.geometry.offset != h.offset)
        {
            moved.insert(h.id);
        }
        let content = h.content.ok_or("missing preparation content extent")?;
        let content_origin = h.content_origin;
        let clip = h.intermediate_clip.map(rect);
        let id = h.id;
        if hosts
            .insert(
                id,
                PreparationHost {
                    geometry: observation(h),
                    content,
                    content_origin,
                    intermediate_clip: clip,
                },
            )
            .is_some()
        {
            return Err("duplicate preparation host");
        }
    }
    activity.retain(&hosts.keys().copied().collect());
    latency.observe(&snapshot.readiness);
    let policy = surface_preparation::PreparationPolicy {
        idle_forward_discovery: snapshot.idle_before_scroll,
        ..latency.policy()
    };
    let plans = surface_preparation::prepare_hosts(
        &hosts,
        rect(snapshot.viewport),
        activity,
        snapshot.now,
        policy,
    )?;
    activity.retain(
        &plans
            .iter()
            .filter_map(|(&id, p)| p.unavailable_reason.is_none().then_some(id))
            .collect(),
    );
    let mut prepared = PreparedTransaction {
        policy,
        demand: None,
        disjoint_scrolls: HashSet::new(),
        mount_origins: BTreeMap::new(),
        return_regions: BTreeMap::new(),
        now: snapshot.now,
        hosts,
        plans,
    };
    if let Some(prior) = previous {
        prepared.observe_scrolls(prior, moved, snapshot.track_mount_exposure);
    }
    Ok(prepared)
}

fn validate_legacy_host(h: &Host) -> Result<(), &'static str> {
    let visible = h
        .visible
        .as_ref()
        .ok_or("missing legacy surface visibility")?;
    if !h
        .bounds
        .iter()
        .chain(visible.iter())
        .chain(h.viewport.iter())
        .chain(h.offset.iter())
        .chain(h.observed.iter())
        .chain(h.basis.iter())
        .chain(h.projection.iter().flatten())
        .chain(h.content.iter().flatten())
        .chain(h.intermediate_clip.iter().flatten())
        .all(|v| v.is_finite())
    {
        return Err("non-finite surface observation");
    }
    if h.viewport
        .iter()
        .chain(h.content.iter().flatten())
        .any(|v| *v < 0.0)
    {
        return Err("negative surface extent");
    }
    Ok(())
}

fn observation(h: Host) -> HostObservation {
    HostObservation {
        id: h.id,
        parent: h.parent,
        bounds: rect(h.bounds),
        visible: h.visible.map(rect).unwrap_or_default(),
        viewport: h.viewport,
        offset: h.offset,
        basis: h.basis,
        projection: h.projection.and_then(|m| {
            pax_runtime::api::math::ProjectedPlane::new(
                pax_runtime::api::math::Transform3::<pax_runtime::api::math::Generic>::new(m),
                true,
            )
        }),
        active: h.active,
    }
}

#[derive(Deserialize)]
#[serde(crate = "pax_message::serde", rename_all = "camelCase")]
pub(crate) struct Candidate {
    id: String,
    layer_id: Option<usize>,
    owner: Option<u32>,
    rect: [f64; 4],
    retained: bool,
    ready: bool,
    #[serde(default)]
    displayed: bool,
    #[serde(default)]
    published: bool,
    pixels: u64,
}

#[derive(Serialize)]
#[serde(crate = "pax_message::serde", rename_all = "camelCase")]
pub(crate) struct Decision {
    admitted: Vec<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    redraw_ordinals: Vec<usize>,
    display_only: Vec<usize>,
    borrowed: Vec<usize>,
    incoming_first_draw: Option<usize>,
    denied: Vec<(usize, &'static str)>,
    ranks: Vec<Rank>,
    pub(crate) overloaded: bool,
    pub(crate) density_replan: bool,
    backing_pixels: u64,
    backing_limit: u64,
    optional_pixels: u64,
    optional_limit: u64,
    borrowed_forward_pixels: u64,
    borrowed_reverse_pixels: u64,
    borrowed_other_pixels: u64,
    borrowing_limit: Option<(usize, u64)>,
}

#[derive(Serialize)]
#[serde(crate = "pax_message::serde", rename_all = "camelCase")]
struct Rank {
    coverage: u8,
    distance: f64,
    retained: bool,
    ready: bool,
}

fn rect([left, top, right, bottom]: [f64; 4]) -> CoverageRect {
    CoverageRect {
        left,
        top,
        right,
        bottom,
    }
}

// An ordinary redraw spends one indivisible unit per layer. Once every
// visible tile has pixels, let small layers finish before a large unit can
// exhaust the slice. Keep admission, first paint and optional work in order.
fn redraw_ordinals(
    admitted: &[usize],
    candidates: &[SurfaceCandidate],
    observed: &[Candidate],
) -> Vec<usize> {
    if admitted.len() < 2 {
        return Vec::new();
    }
    let mut pixels = BTreeMap::<usize, u64>::new();
    let mut order = Vec::new();
    // Visible coverage is the leading tier. A display-only bitmap can
    // belong only to farther preparation or return coverage.
    for (slot, &i) in admitted.iter().enumerate() {
        let c = &candidates[i];
        if c.coverage != Coverage::Visible {
            break;
        }
        let Some(layer) = observed[i].layer_id.filter(|_| c.ready && c.retained) else {
            return Vec::new();
        };
        let area = pixels.entry(layer).or_default();
        *area = area.saturating_add(c.backing_pixels);
        order.push((slot, layer));
    }
    if pixels.len() < 2 {
        return Vec::new();
    }
    order.sort_by_key(|&(_, layer)| pixels[&layer]);
    if order
        .iter()
        .enumerate()
        .all(|(rank, (slot, _))| *slot == rank)
    {
        return Vec::new();
    }
    let mut ordinals = vec![0; order.len()];
    for (rank, (slot, _)) in order.into_iter().enumerate() {
        ordinals[slot] = rank;
    }
    ordinals
}

pub(crate) fn schedule(
    mut snapshot: Snapshot,
    activity: &mut ScrollActivityTracker,
    prepared: Option<&PreparedTransaction>,
    limit_speculation: bool,
) -> Result<Decision, &'static str> {
    if ![1, 2].contains(&snapshot.version) || !snapshot.now.is_finite() {
        return Err("invalid surface observation version/time");
    }
    if snapshot.version == 2 && prepared.map(|p| p.now) != Some(snapshot.now) {
        return Err("missing or mismatched preparation transaction");
    }
    let mut hosts = BTreeMap::new();
    // Version 2 consumes the authoritative preparation transaction. Revalidating
    // a second copy of the DOM observations would reintroduce global rejection
    // when that transaction has already quarantined a malformed branch.
    for h in snapshot.hosts.into_iter().filter(|_| snapshot.version == 1) {
        validate_legacy_host(&h)?;
        activity.observe_viewport(h.id, h.observed, h.viewport, snapshot.now, &h.geometry);
        if hosts.insert(h.id, observation(h)).is_some() {
            return Err("duplicate surface host observation");
        }
    }
    if snapshot.version == 1 {
        activity.retain(&hosts.keys().copied().collect::<HashSet<_>>());
    }
    let mut candidates = Vec::new();
    let mut display_only = Vec::new();
    let demand = prepared
        .and_then(|p| p.demand.as_deref())
        .filter(|_| snapshot.version == 2);
    let mut priorities = demand.map(|_| Vec::with_capacity(snapshot.candidates.len()));
    for c in &mut snapshot.candidates {
        if !c.rect.iter().all(|v| v.is_finite()) {
            return Err("non-finite surface coverage");
        }
        let mut candidate = SurfaceCandidate {
            id: std::mem::take(&mut c.id),
            branch: c.owner.map_or(-1, i64::from),
            coverage: Coverage::Visible,
            distance: 0.0,
            retained: c.retained,
            ready: c.ready,
            backing_pixels: c.pixels,
        };
        if snapshot.version == 2 {
            if let Some(owner) = c.owner {
                let p = prepared.unwrap();
                let host = p.hosts.get(&owner).ok_or("missing prepared owner")?;
                let plan = &p.plans[&owner];
                if plan.unavailable_reason.is_some() {
                    candidate.coverage = Coverage::OutsidePreparation;
                } else {
                    let tile = shared::project_surface(rect(c.rect), &host.geometry);
                    let submitted = c.retained && c.ready;
                    let has_pixels = submitted || c.displayed;
                    (candidate.coverage, candidate.distance) = plan.rank(tile, has_pixels);
                    if candidate.coverage == Coverage::OutsidePreparation
                        && has_pixels
                        && p.return_region(owner)
                            .is_some_and(|r| r.intersects(rect(c.rect)))
                    {
                        candidate.coverage = Coverage::ReadyReturn;
                    }
                    if c.displayed
                        && !submitted
                        && matches!(
                            candidate.coverage,
                            Coverage::FartherPreparation | Coverage::ReadyReturn
                        )
                    {
                        // The funded resource is the previously published bitmap. No
                        // private lease is ready or needed solely to keep it on return.
                        candidate.retained = true;
                        candidate.ready = true;
                        display_only.push(candidates.len());
                    }
                }
            }
        } else {
            shared::rank_surface(
                &mut candidate,
                rect(c.rect),
                c.owner,
                &hosts,
                activity,
                snapshot.now,
            );
        }
        if let (Some(demand), Some(priorities)) = (demand, &mut priorities) {
            let projected = c
                .owner
                .and_then(|id| prepared?.hosts.get(&id))
                .map_or(rect(c.rect), |h| {
                    shared::project_surface(rect(c.rect), &h.geometry)
                });
            priorities.push(demand.priority(
                c.owner,
                [
                    projected.left,
                    projected.top,
                    projected.right,
                    projected.bottom,
                ],
            ));
        }
        candidates.push(candidate);
    }
    let policy = shared::ResidencyPolicy::default();
    let budget = match snapshot.resources {
        Some(r) => {
            let mut budget =
                policy.available(snapshot.capacity, r.viewport_pixels, r.unreleased_pixels);
            if limit_speculation {
                // Backing pixels undercount tile cost: each can also retain a
                // stencil, effect textures and a browser presentation buffer.
                // Spend on visible work first; do not fill spare slots with
                // speculative full-density tiles on constrained devices.
                budget.optional_pixels = budget
                    .optional_pixels
                    .min(r.viewport_pixels)
                    .min(2 * 1024 * 1024);
                budget.borrowing_limit = None;
            }
            budget
        }
        None => SurfaceBudget::count_only(snapshot.capacity),
    };
    let mut result =
        shared::schedule_surfaces_with_demand(&candidates, budget, priorities.as_deref());
    let mut unready = result
        .admitted
        .iter()
        .copied()
        .filter(|&i| {
            let c = &candidates[i];
            // A compatible front can cover this cell while its replacement is
            // pending. Reserve the optional first draw for a cell still blank.
            let displayed_offscreen = snapshot.idle_before_scroll
                && c.coverage != Coverage::Visible
                && snapshot.candidates[i].displayed;
            !c.ready && !displayed_offscreen
        })
        .peekable();
    // At rest an admitted tile can wait indefinitely behind a visible animation.
    // Give it the same bounded first draw only if it heads the pending work.
    let nearby = unready
        .peek()
        .copied()
        .filter(|&i| candidates[i].coverage == Coverage::StationaryNear);
    let incoming_first_draw = unready
        .find(|&i| candidates[i].coverage == Coverage::MovingAhead)
        .or(nearby);
    let idle = prepared
        .filter(|_| {
            snapshot.version == 2
                && snapshot.idle_before_scroll
                && !limit_speculation
                && incoming_first_draw.is_none()
        })
        .and_then(|p| {
            result.admit_idle_tile(
                &candidates,
                budget,
                |i| snapshot.candidates[i].published || snapshot.candidates[i].displayed,
                |i| {
                    let c = &snapshot.candidates[i];
                    let id = c.owner?;
                    let tile = shared::project_surface(rect(c.rect), &p.hosts[&id].geometry);
                    p.plans[&id].idle_outer_distance(tile)
                },
            )
        });
    if let Some(i) = idle {
        candidates[i].coverage = Coverage::FartherPreparation;
    }
    display_only.retain(|i| result.admitted.contains(i));
    let incoming_first_draw = incoming_first_draw.or(idle.filter(|&i| !candidates[i].ready));
    Ok(Decision {
        redraw_ordinals: redraw_ordinals(&result.admitted, &candidates, &snapshot.candidates),
        incoming_first_draw,
        display_only,
        admitted: result.admitted,
        borrowed: result.borrowed,
        denied: result
            .denied
            .into_iter()
            .map(|(i, reason)| {
                (
                    i,
                    match reason {
                        shared::DenialReason::VisibleCapacity => "visible-demand-exceeds-budget",
                        shared::DenialReason::PreparationCapacity => "preparation-budget",
                        shared::DenialReason::BackingPixels => "backing-pixel-budget",
                        shared::DenialReason::OptionalPixels => "optional-pixel-budget",
                        shared::DenialReason::OutsidePreparation => {
                            "outside-preparation-trajectory"
                        }
                    },
                )
            })
            .collect(),
        ranks: candidates
            .iter()
            .map(|c| Rank {
                coverage: c.coverage as u8,
                distance: c.distance,
                retained: c.retained,
                ready: c.ready,
            })
            .collect(),
        overloaded: result.overloaded,
        density_replan: false,
        backing_pixels: result.backing_pixels,
        backing_limit: policy.backing_pixels,
        optional_pixels: result.optional_pixels,
        optional_limit: budget.optional_pixels,
        borrowed_forward_pixels: result.borrowed_forward_pixels,
        borrowed_reverse_pixels: result.borrowed_reverse_pixels,
        borrowed_other_pixels: result.borrowed_other_pixels,
        borrowing_limit: budget.borrowing_limit,
    })
}
