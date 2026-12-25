//! Platform-independent surface admission and observed scroll activity.
//!
//! Chassis supply presentation observations, physical costs, and an explicit
//! monotonic clock. This module neither allocates surfaces nor owns GPU leases.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashSet};

/// Movement in local content units per millisecond. Direction is unsmoothed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollActivity {
    pub direction: [f64; 2],
    pub speed: [f64; 2],
}

#[derive(Debug)]
struct ScrollSample {
    offset: [f64; 2],
    at: f64,
    moved_at: [f64; 2],
    velocity: [f64; 2],
    onset_delta: [Option<f64>; 2],
    geometry: String,
    activity: ScrollActivity,
}

/// Per-engine activity history, independent of input devices and platform focus.
#[derive(Debug)]
pub struct ScrollActivityTracker {
    samples: BTreeMap<u32, ScrollSample>,
    tail_ms: f64,
}

impl Default for ScrollActivityTracker {
    fn default() -> Self {
        Self::new(250.0)
    }
}

impl ScrollActivityTracker {
    pub fn new(tail_ms: f64) -> Self {
        Self {
            samples: BTreeMap::new(),
            tail_ms: tail_ms.max(0.0),
        }
    }

    /// Geometry changes and movement across long sampling gaps are not velocity
    /// evidence. An unchanged idle observation preserves the last direction for
    /// opportunistic coverage, without refreshing its movement timestamp.
    pub fn observe(&mut self, id: u32, offset: [f64; 2], now: f64, geometry: &str) {
        self.observe_viewport(id, offset, [f64::INFINITY; 2], now, geometry);
    }

    /// Returns true if the offset moved more than one viewport on either axis
    /// within the same geometry. Directional preparation across that distance
    /// requires corroborating motion on each axis that exceeded its viewport.
    pub fn observe_viewport(
        &mut self,
        id: u32,
        offset: [f64; 2],
        viewport: [f64; 2],
        now: f64,
        geometry: &str,
    ) -> bool {
        if !now.is_finite() || !offset.iter().all(|v| v.is_finite()) {
            self.samples.remove(&id);
            return false;
        }
        let jumped = self.samples.get(&id).is_some_and(|old| {
            old.geometry == geometry
                && (0..2)
                    .any(|axis| (offset[axis] - old.offset[axis]).abs() > viewport[axis].max(1.0))
        });
        let reset = self.samples.get(&id).map_or(true, |old| {
            old.geometry != geometry
                || now < old.at
                || (now - old.at > 1000.0 && old.offset != offset)
        });
        if reset {
            self.samples.insert(
                id,
                ScrollSample {
                    offset,
                    at: now,
                    moved_at: [f64::NEG_INFINITY; 2],
                    velocity: [0.0; 2],
                    onset_delta: [None; 2],
                    geometry: geometry.into(),
                    activity: ScrollActivity::default(),
                },
            );
            return jumped;
        }
        let old = self.samples.get_mut(&id).unwrap();
        let dt = (now - old.at).max(1.0);
        let mut discontinuity = false;
        for axis in 0..2 {
            let delta = offset[axis] - old.offset[axis];
            if delta.abs() <= 0.1 {
                continue;
            }
            let elapsed = now - old.moved_at[axis];
            let fresh = elapsed > self.tail_ms;
            // A stationary poll can fall just before input delivery. Once moving,
            // measure continuity between changes on this axis.
            let velocity = delta / if fresh { dt } else { elapsed.max(1.0) };
            let disjoint = delta.abs() > viewport[axis].max(1.0);
            if disjoint {
                let ratio = velocity / old.velocity[axis];
                let corroborated = match old.onset_delta[axis] {
                    // An idle poll can inflate the onset speed. Accept a slower
                    // reading when the signed displacements also agree.
                    Some(first) => ratio > 0.0 && ratio <= 2.0
                        && (0.5..=2.0).contains(&(delta / first)),
                    None => (0.5..=2.0).contains(&ratio),
                };
                discontinuity |= fresh || elapsed <= 0.0 || !corroborated;
            }
            old.onset_delta[axis] = (fresh && !disjoint).then_some(delta);
            old.velocity[axis] = velocity;
            old.moved_at[axis] = now;
            let direction = delta.signum();
            // Sample-to-sample time includes stationary polls and changes to
            // the other axis. Use the same movement interval as jump detection.
            let speed = velocity.abs();
            old.activity.speed[axis] = if fresh {
                0.5 * speed
            } else if direction != old.activity.direction[axis] {
                speed
            } else {
                0.5 * (old.activity.speed[axis] + speed)
            };
            old.activity.direction[axis] = direction;
        }
        if discontinuity {
            old.activity = ScrollActivity::default();
            // The new pose can seed the next measurement. A stationary axis
            // cannot carry evidence from the other side of a jump.
            for axis in 0..2 {
                if (offset[axis] - old.offset[axis]).abs() <= 0.1 {
                    old.moved_at[axis] = f64::NEG_INFINITY;
                    old.velocity[axis] = 0.0;
                    old.onset_delta[axis] = None;
                }
            }
        }
        old.offset = offset;
        old.at = now;
        jumped
    }

    pub fn get(&self, id: u32, now: f64) -> ScrollActivity {
        self.recent(id, now, self.tail_ms)
    }

    /// Last observed local direction within a bounded tail. A longer tail may
    /// retain opportunistic coverage, but must not extend urgent scroll intent.
    pub fn recent(&self, id: u32, now: f64, tail_ms: f64) -> ScrollActivity {
        let Some(s) = self.samples.get(&id) else {
            return ScrollActivity::default();
        };
        let mut activity = s.activity;
        for axis in 0..2 {
            if !now.is_finite() || now < s.at || now - s.moved_at[axis] > tail_ms {
                activity.direction[axis] = 0.0;
            }
        }
        activity
    }

    pub fn retain(&mut self, ids: &HashSet<u32>) {
        self.samples.retain(|id, _| ids.contains(id));
    }
}

/// Lexicographic coverage classes; these are not visual z-order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Coverage {
    Visible,
    MovingAhead,
    /// One-axis reverse coverage. By default its space is reserved before
    /// forward speculation. Preparation still follows current incoming work.
    /// Cold tiles are eligible too.
    ReversalNear,
    ReadyTrailing,
    StationaryNear,
    /// Deeper coverage on a recently moving axis; yields to all near coverage.
    ForwardReserve,
    FartherPreparation,
    OutsidePreparation,
    /// A submitted tile from an earlier viewport or a recently exited child strip.
    /// These returns use spare capacity after ordinary preparation.
    ReadyReturn,
}

#[derive(Clone, Debug)]
pub struct SurfaceCandidate {
    pub id: String,
    pub branch: i64,
    pub coverage: Coverage,
    /// Exposure time for directional preparation, distance for stationary work.
    pub distance: f64,
    pub retained: bool,
    pub ready: bool,
    pub backing_pixels: u64,
}

/// Axis-aligned conservative bounds in one explicitly chosen coordinate space.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CoverageRect {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl CoverageRect {
    pub fn has_area(self) -> bool {
        self.right > self.left && self.bottom > self.top
    }
    pub fn intersects(self, b: Self) -> bool {
        self.has_area()
            && b.has_area()
            && self.left < b.right
            && self.right > b.left
            && self.top < b.bottom
            && self.bottom > b.top
    }
}

/// A chassis observation, not a request to allocate a surface for this host.
pub struct HostObservation {
    pub id: u32,
    pub parent: Option<u32>,
    pub bounds: CoverageRect,
    pub visible: CoverageRect,
    pub viewport: [f64; 2],
    pub offset: [f64; 2],
    pub basis: [f64; 4],
    /// Camera-clipped host plane in window coordinates, before its own scroll offset.
    pub projection: Option<pax_runtime_api::math::ProjectedPlane>,
    pub active: bool,
}

/// Project a content-local rectangle using its affine basis and measured host
/// bounds. Browser scroll translation never becomes a scale estimate.
pub fn project_surface(rect: CoverageRect, host: &HostObservation) -> CoverageRect {
    if let Some(plane) = host.projection {
        let local = kurbo::Rect::new(
            rect.left - host.offset[0],
            rect.top - host.offset[1],
            rect.right - host.offset[0],
            rect.bottom - host.offset[1],
        );
        return plane
            .coverage(local, None)
            .map(|r| CoverageRect {
                left: r.x0,
                top: r.y0,
                right: r.x1,
                bottom: r.y1,
            })
            .unwrap_or_default();
    }
    let [a, b, c, d] = host.basis;
    let transform = |r: CoverageRect| {
        let points = [
            [r.left, r.top],
            [r.right, r.top],
            [r.left, r.bottom],
            [r.right, r.bottom],
        ]
        .map(|[x, y]| [a * x + c * y, b * x + d * y]);
        CoverageRect {
            left: points.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min),
            top: points.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min),
            right: points
                .iter()
                .map(|p| p[0])
                .fold(f64::NEG_INFINITY, f64::max),
            bottom: points
                .iter()
                .map(|p| p[1])
                .fold(f64::NEG_INFINITY, f64::max),
        }
    };
    let origin = transform(CoverageRect {
        left: 0.0,
        top: 0.0,
        right: host.viewport[0],
        bottom: host.viewport[1],
    });
    let p = transform(CoverageRect {
        left: rect.left - host.offset[0],
        right: rect.right - host.offset[0],
        top: rect.top - host.offset[1],
        bottom: rect.bottom - host.offset[1],
    });
    let x = host.bounds.left - origin.left;
    let y = host.bounds.top - origin.top;
    CoverageRect {
        left: p.left + x,
        right: p.right + x,
        top: p.top + y,
        bottom: p.bottom + y,
    }
}

/// Rank inherited exposure using actual ancestor movement. Child screen motion
/// caused by its parent must not claim independent child-axis scroll intent.
pub fn rank_surface(
    candidate: &mut SurfaceCandidate,
    rect: CoverageRect,
    owner: Option<u32>,
    hosts: &BTreeMap<u32, HostObservation>,
    activity: &ScrollActivityTracker,
    now: f64,
) {
    let Some(host) = owner.and_then(|id| hosts.get(&id)) else {
        return;
    };
    let tile = project_surface(rect, host);
    if tile.intersects(host.visible) {
        candidate.coverage = Coverage::Visible;
        candidate.distance = 0.0;
        return;
    }
    let mut branch = Some(host);
    let mut seen = HashSet::new();
    let mut moving = false;
    let mut ahead = false;
    let mut separation: f64 = 0.0;
    while let Some(host) = branch {
        if !seen.insert(host.id) {
            break;
        }
        let view = host.bounds;
        let dx = if tile.right < view.left {
            tile.right - view.left
        } else if tile.left > view.right {
            tile.left - view.right
        } else {
            0.0
        };
        let dy = if tile.bottom < view.top {
            tile.bottom - view.top
        } else if tile.top > view.bottom {
            tile.top - view.bottom
        } else {
            0.0
        };
        separation = separation.max(dx.hypot(dy));
        let motion = activity.get(host.id, now);
        if motion.direction != [0.0, 0.0] {
            moving = true;
            let [a, b, c, d] = host.basis;
            let vx = motion.direction[0] * motion.speed[0];
            let vy = motion.direction[1] * motion.speed[1];
            let px = a * vx + c * vy;
            let py = b * vx + d * vy;
            ahead |= dx * px > 0.0 || dy * py > 0.0;
            if ahead {
                separation = dx.hypot(dy) / px.hypot(py).max(0.1);
            }
        }
        branch = host.parent.and_then(|id| hosts.get(&id));
    }
    candidate.coverage = if moving && ahead {
        Coverage::MovingAhead
    } else if moving && candidate.ready {
        Coverage::ReadyTrailing
    } else if host.active {
        Coverage::StationaryNear
    } else {
        Coverage::FartherPreparation
    };
    candidate.distance = separation;
}

/// Available capacity after the adapter has accounted for unreleased resources.
#[derive(Clone, Copy, Debug)]
pub struct SurfaceBudget {
    pub surfaces: usize,
    pub backing_pixels: u64,
    pub optional_pixels: u64,
    /// Optional second-pass ceiling (total surfaces, total backing pixels).
    /// All eligible preparation borrows in residency order after ordinary
    /// admission finishes. This ceiling preserves headroom for visible demand.
    pub borrowing_limit: Option<(usize, u64)>,
}

impl SurfaceBudget {
    /// Compatibility policy for adopting the shared scheduler before calibration.
    pub fn count_only(surfaces: usize) -> Self {
        Self {
            surfaces,
            backing_pixels: u64::MAX,
            optional_pixels: u64::MAX,
            borrowing_limit: None,
        }
    }
}

/// Physical residency policy. The viewport allowance limits speculation, not
/// mandatory composition. Chassis report unreleased backings/reservations that
/// are not already represented by candidates (including unknown preserved plans).
#[derive(Clone, Copy, Debug)]
pub struct ResidencyPolicy {
    pub backing_pixels: u64,
    pub optional_viewports: f64,
}

impl Default for ResidencyPolicy {
    fn default() -> Self {
        Self {
            backing_pixels: 64 * 1024 * 1024,
            optional_viewports: 2.0,
        }
    }
}

impl ResidencyPolicy {
    pub fn available(
        self,
        surfaces: usize,
        viewport_pixels: u64,
        unreleased_pixels: u64,
    ) -> SurfaceBudget {
        let backing_pixels = self.backing_pixels.saturating_sub(unreleased_pixels);
        SurfaceBudget {
            surfaces,
            backing_pixels,
            optional_pixels: ((viewport_pixels as f64 * self.optional_viewports) as u64)
                .min(backing_pixels),
            // Keep one screen of pixels and four slots free for new visible
            // demand. These are borrowing limits, never limits on visibility.
            borrowing_limit: Some((
                surfaces.saturating_sub(4),
                backing_pixels.saturating_sub(viewport_pixels),
            )),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DenialReason {
    VisibleCapacity,
    PreparationCapacity,
    BackingPixels,
    OptionalPixels,
    OutsidePreparation,
}

#[derive(Debug, Default)]
pub struct SurfaceSchedule {
    /// Indices into the immutable input snapshot, in preparation order.
    pub admitted: Vec<usize>,
    /// Admitted indices which exceeded the ordinary optional pixel allowance.
    /// Their retained output may borrow residency without reserving GPU scratch.
    pub borrowed: Vec<usize>,
    pub denied: Vec<(usize, DenialReason)>,
    pub overloaded: bool,
    pub backing_pixels: u64,
    pub optional_pixels: u64,
    pub borrowed_forward_pixels: u64,
    /// Reverse coverage admitted above the ordinary optional allowance.
    pub borrowed_reverse_pixels: u64,
    /// Near/safety and retained preparation admitted using spare capacity.
    pub borrowed_other_pixels: u64,
}

// A retained trailing band can free space for a neighboring row on
// the same scroller. During a pause preserve existing tiles only.
fn can_share_reversal_buffer(
    candidates: &[SurfaceCandidate],
    admitted: &[usize],
    next: &SurfaceCandidate,
    used: u64,
    allowance: u64,
    viewport: u64,
) -> bool {
    if next.coverage != Coverage::MovingAhead
        && !(next.retained && next.coverage == Coverage::StationaryNear)
    {
        return false;
    }
    let cost = used.saturating_add(next.backing_pixels);
    let max_cost = allowance.saturating_mul(2);
    if cost > max_cost {
        return false;
    }
    let mut reverse = 0;
    let mut visible = 0u64;
    for &i in admitted {
        let tile = &candidates[i];
        if tile.branch != next.branch {
            continue;
        }
        match tile.coverage {
            Coverage::Visible if !tile.retained => return false,
            Coverage::ReversalNear if tile.retained => reverse += tile.backing_pixels,
            Coverage::Visible => visible += tile.backing_pixels,
            _ => {}
        }
    }
    // A partially visible row already extends past the viewport.
    // Charge this overhang before creating additional backing.
    reverse > 0
        && cost.saturating_sub(allowance) <= reverse
        && (next.retained || visible.saturating_sub(viewport) <= max_cost - cost)
}

impl SurfaceSchedule {
    /// Fund one cold tile from otherwise unused capacity after every ordinary
    /// admission has displayed pixels. Its first draw uses the existing slot.
    pub fn admit_idle_tile(
        &mut self,
        candidates: &[SurfaceCandidate],
        budget: SurfaceBudget,
        published: impl Fn(usize) -> bool,
        distance: impl Fn(usize) -> Option<f64>,
    ) -> Option<usize> {
        if self.overloaded
            || self.admitted.len() >= budget.surfaces
            || self.denied.is_empty()
            || self
                .denied
                .iter()
                .any(|(_, reason)| *reason != DenialReason::OutsidePreparation)
            || self.admitted.iter().any(|&i| !published(i))
        {
            return None;
        }
        let (position, _) = self
            .denied
            .iter()
            .enumerate()
            .filter(|(_, (i, _))| !published(*i))
            .filter_map(|(pos, &(i, _))| Some((pos, distance(i)?)))
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        let index = self.denied[position].0;
        let cost = candidates[index].backing_pixels;
        if cost == 0 || cost > budget.backing_pixels.saturating_sub(self.backing_pixels) {
            return None;
        }
        if cost > budget.optional_pixels.saturating_sub(self.optional_pixels) {
            let (slots, pixels) = budget.borrowing_limit?;
            if self.admitted.len() >= slots || cost > pixels.saturating_sub(self.backing_pixels) {
                return None;
            }
            self.borrowed.push(index);
            self.borrowed_other_pixels += cost;
        }
        self.denied.remove(position);
        self.admitted.push(index);
        self.backing_pixels += cost;
        self.optional_pixels += cost;
        Some(index)
    }
}

fn distance(value: f64) -> f64 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        f64::MAX
    }
}

/// Visible coverage precedes all speculation. Reverse-buffer residency is
/// funded next, before forward work can consume the optional allowance.
/// Execution still follows coverage/deadline order. Equal-ranked branches
/// interleave; visible survivors win genuine overload without rotating evictions.
pub fn schedule_surfaces(
    candidates: &[SurfaceCandidate],
    budget: SurfaceBudget,
) -> SurfaceSchedule {
    schedule_surfaces_with_demand(candidates, budget, None)
}

/// Apply a common spatial order to eligible speculative work. Actual visible
/// coverage, reverse residency, and the pixel and surface limits remain binding.
pub fn schedule_surfaces_with_demand(
    candidates: &[SurfaceCandidate],
    budget: SurfaceBudget,
    demand: Option<&[(u8, u64)]>,
) -> SurfaceSchedule {
    schedule_surfaces_with_reserve(candidates, budget, demand, false)
}

/// Share optional storage between the incoming and reverse directions.
///
/// With `reserve_incoming` enabled, the first moving-ahead tile that fits
/// the offscreen allowance follows visible coverage in admission order.
/// If it uses at most one sixteenth of that allowance, a second incoming
/// tile can share the reservation when both fit. They still draw in rank order.
/// On a pause, prefer keeping a prepared neighbor to starting a cold return.
/// Prepared returns still win at rest. Capacity limits, overload handling
/// and execution order stay the same as in `schedule_surfaces_with_demand`.
pub fn schedule_surfaces_with_reserve(
    candidates: &[SurfaceCandidate],
    budget: SurfaceBudget,
    demand: Option<&[(u8, u64)]>,
    reserve_incoming: bool,
) -> SurfaceSchedule {
    schedule_residency(candidates, budget, demand, reserve_incoming, None, None)
}

// A narrow optional allowance can be smaller than the two rows either
// side of a viewport. When one visible row leaves just before another
// enters, account for the trailing band against available viewport space.
#[doc(hidden)]
pub fn schedule_with_retained_neighbors(
    candidates: &[SurfaceCandidate],
    budget: &mut SurfaceBudget,
    demand: Option<&[(u8, u64)]>,
    viewport_pixels: u64,
) -> SurfaceSchedule {
    schedule_with_neighbor_lead(candidates, budget, demand, viewport_pixels, None)
}

/// Prefer one approaching tile over returns on other scrollers. Its own
/// scroller still has first claim on space for an immediate reversal.
#[doc(hidden)]
pub fn schedule_with_neighbor_lead(
    candidates: &[SurfaceCandidate],
    budget: &mut SurfaceBudget,
    demand: Option<&[(u8, u64)]>,
    viewport_pixels: u64,
    lead: Option<usize>,
) -> SurfaceSchedule {
    let headroom = budget
        .borrowing_limit
        .take()
        .map(|(slots, pixels)| (slots, pixels, viewport_pixels));
    let result = schedule_residency(candidates, *budget, demand, false, headroom, lead);
    budget.optional_pixels = budget.optional_pixels.max(result.optional_pixels);
    result
}

fn schedule_residency(
    candidates: &[SurfaceCandidate],
    budget: SurfaceBudget,
    demand: Option<&[(u8, u64)]>,
    reserve_incoming: bool,
    neighbor_limit: Option<(usize, u64, u64)>,
    neighbor_lead: Option<usize>,
) -> SurfaceSchedule {
    debug_assert!(demand.is_none_or(|ranks| ranks.len() == candidates.len()));
    let mut required_count = 0usize;
    let mut required_pixels = 0u64;
    for c in candidates
        .iter()
        .filter(|c| c.coverage == Coverage::Visible)
    {
        required_count += 1;
        required_pixels = required_pixels.saturating_add(c.backing_pixels);
    }
    let overloaded = required_count > budget.surfaces || required_pixels > budget.backing_pixels;
    let compare = |i: usize, j: usize| {
        let a = &candidates[i];
        let b = &candidates[j];
        let optional = |c: Coverage| c > Coverage::Visible && c < Coverage::OutsidePreparation;
        let shared = demand
            .filter(|_| optional(a.coverage) && optional(b.coverage))
            .map_or(Ordering::Equal, |ranks| ranks[i].cmp(&ranks[j]));
        shared.then_with(|| a.coverage.cmp(&b.coverage))
            .then_with(|| {
                if overloaded {
                    b.retained.cmp(&a.retained)
                } else {
                    Ordering::Equal
                }
            })
            .then_with(|| distance(a.distance).total_cmp(&distance(b.distance)))
            .then_with(|| b.ready.cmp(&a.ready))
    };
    let mut sorted: Vec<_> = (0..candidates.len()).collect();
    sorted.sort_by(|&a, &b| {
        compare(a, b)
            .then_with(|| candidates[a].branch.cmp(&candidates[b].branch))
            .then_with(|| candidates[a].id.cmp(&candidates[b].id))
    });
    // Equal-rank candidates are already grouped by branch and ordered by ID.
    // Consume each run one tile per round, keeping the remaining runs in order.
    let mut ordered = Vec::with_capacity(sorted.len());
    let mut branches = Vec::new();
    for peers in sorted.chunk_by(|&a, &b| compare(a, b) == Ordering::Equal) {
        branches.extend(peers.chunk_by(|&a, &b| candidates[a].branch == candidates[b].branch));
        while !branches.is_empty() {
            branches.retain_mut(|run| {
                ordered.push(run[0]);
                *run = &run[1..];
                !run.is_empty()
            });
        }
    }
    let mut out = SurfaceSchedule {
        overloaded,
        ..Default::default()
    };
    let mut admission_order = sorted;
    admission_order.copy_from_slice(&ordered);
    // Reserve space for a reversal without drawing trailing tiles before
    // incoming ones. A narrow budget can share that space with one lead tile.
    // Stable sorting preserves distance and sibling fairness within each tier.
    let incoming = if reserve_incoming && !overloaded {
        let moving = ordered.iter().copied().find(|&i| {
            let tile = &candidates[i];
            tile.coverage == Coverage::MovingAhead && tile.backing_pixels <= budget.optional_pixels
        });
        moving.or_else(|| {
            // When motion expires, avoid discarding the prepared neighbor just to
            // start a cold return. Already prepared returns retain their priority.
            if candidates
                .iter()
                .any(|tile| tile.coverage == Coverage::ReversalNear && tile.retained && tile.ready)
            {
                return None;
            }
            ordered.iter().copied().find(|&i| {
                let tile = &candidates[i];
                tile.coverage == Coverage::StationaryNear
                    && tile.retained
                    && tile.ready
                    && tile.backing_pixels <= budget.optional_pixels
            })
        })
    } else {
        None
    };
    // A thin strip on a nested scroller can reach the viewport just before
    // the page tile behind it. Give them one shared reservation.
    let paired = incoming.and_then(|lead| {
        let first = &candidates[lead];
        if first.coverage != Coverage::MovingAhead
            || first.backing_pixels > budget.optional_pixels / 16
        {
            return None;
        }
        ordered.iter().copied().find(|&i| {
            i != lead
                && candidates[i].coverage == Coverage::MovingAhead
                && candidates[i].backing_pixels <= budget.optional_pixels - first.backing_pixels
        })
    });
    let lead = neighbor_lead.filter(|&i| {
        neighbor_limit.is_some()
            && candidates.get(i).is_some_and(|c| {
                c.coverage == Coverage::MovingAhead && c.backing_pixels <= budget.optional_pixels
            })
    });
    admission_order.sort_by_key(|&i| {
        let c = &candidates[i];
        match c.coverage {
            Coverage::Visible => 0,
            _ if Some(i) == incoming || Some(i) == paired => 1,
            _ if Some(i) == lead => 2,
            // Keep a recently exited tile for an immediate reversal. Once
            // it lies beyond the first quarter of the reverse sweep, let
            // velocity-predicted arrivals claim the ordinary allowance.
            Coverage::ReversalNear
                if neighbor_limit.is_none() || (c.retained && c.distance <= 0.25) =>
            {
                if lead.is_some_and(|l| candidates[l].branch == c.branch) {
                    1
                } else {
                    3
                }
            }
            Coverage::MovingAhead if neighbor_limit.is_some() => 4,
            Coverage::StationaryNear if neighbor_limit.is_some() && c.retained => 5,
            Coverage::ReversalNear => 6,
            _ => 7,
        }
    });
    let mut returns = Vec::new();
    for &index in &admission_order {
        let c = &candidates[index];
        let visible = c.coverage == Coverage::Visible;
        if c.coverage == Coverage::ReadyReturn {
            returns.push(index);
            continue;
        }
        let reason = if c.coverage == Coverage::OutsidePreparation {
            Some(DenialReason::OutsidePreparation)
        } else if out.admitted.len() >= budget.surfaces || (overloaded && !visible) {
            Some(if visible {
                DenialReason::VisibleCapacity
            } else {
                DenialReason::PreparationCapacity
            })
        } else if c.backing_pixels > budget.backing_pixels.saturating_sub(out.backing_pixels) {
            Some(DenialReason::BackingPixels)
        } else if !visible
            && c.backing_pixels > budget.optional_pixels.saturating_sub(out.optional_pixels)
        {
            Some(DenialReason::OptionalPixels)
        } else {
            None
        };
        if let Some(reason) = reason {
            out.denied.push((index, reason));
        } else {
            out.admitted.push(index);
            out.backing_pixels = out.backing_pixels.saturating_add(c.backing_pixels);
            if !visible {
                out.optional_pixels = out.optional_pixels.saturating_add(c.backing_pixels);
            }
        }
    }
    // The soft allowance is not a second eligibility test. Reuse the same
    // residency order for every otherwise eligible denial, so expiring scroll
    // intent cannot evict prepared near pixels while farther work borrows.
    // Unaffordable candidates may still be skipped for smaller safety tiles.
    let extra = budget
        .borrowing_limit
        .or(neighbor_limit.map(|(slots, pixels, _)| (slots, pixels)));
    if let Some((surfaces, pixels)) = extra.filter(|_| !overloaded) {
        out.denied.retain(|&(index, reason)| {
            let c = &candidates[index];
            let forward = matches!(c.coverage, Coverage::MovingAhead | Coverage::ForwardReserve);
            let reverse = c.coverage == Coverage::ReversalNear;
            if reason != DenialReason::OptionalPixels
                || out.admitted.len() >= surfaces.min(budget.surfaces)
                || c.backing_pixels
                    > pixels
                        .min(budget.backing_pixels)
                        .saturating_sub(out.backing_pixels)
            {
                return true;
            }
            if let Some((_, _, viewport)) = neighbor_limit {
                if !can_share_reversal_buffer(
                    candidates,
                    &out.admitted,
                    c,
                    out.optional_pixels,
                    budget.optional_pixels,
                    viewport,
                ) {
                    return true;
                }
            }
            out.admitted.push(index);
            out.backing_pixels += c.backing_pixels;
            out.optional_pixels += c.backing_pixels;
            if neighbor_limit.is_some() {
                return false;
            }
            out.borrowed.push(index);
            if reverse {
                out.borrowed_reverse_pixels += c.backing_pixels;
            } else if forward {
                out.borrowed_forward_pixels += c.backing_pixels;
            } else {
                out.borrowed_other_pixels += c.backing_pixels;
            }
            false
        });
    }
    // Keep previously visible pixels only after all ordinary work is funded.
    // Reuse the existing optional allowance and borrowing headroom; these
    // extra candidates must never allocate a cold surface or displace a grant.
    let (return_slots, return_pixels) = budget
        .borrowing_limit
        .unwrap_or((budget.surfaces, budget.backing_pixels));
    let mut history_pixels = 0u64;
    // At equal priority preserve more submitted tiles inside the same allowance.
    returns.sort_by_key(|&i| candidates[i].backing_pixels);
    for index in returns {
        let c = &candidates[index];
        let cost = c.backing_pixels;
        let reason = if !c.retained || !c.ready || cost == 0 {
            Some(DenialReason::OutsidePreparation)
        } else if overloaded || out.admitted.len() >= return_slots.min(budget.surfaces) {
            Some(DenialReason::PreparationCapacity)
        } else if cost
            > return_pixels
                .min(budget.backing_pixels)
                .saturating_sub(out.backing_pixels)
        {
            Some(DenialReason::BackingPixels)
        } else if cost > budget.optional_pixels.saturating_sub(history_pixels)
            || (budget.borrowing_limit.is_none()
                && cost > budget.optional_pixels.saturating_sub(out.optional_pixels))
        {
            Some(DenialReason::OptionalPixels)
        } else {
            None
        };
        if let Some(reason) = reason {
            out.denied.push((index, reason));
        } else {
            let available = budget.optional_pixels.saturating_sub(out.optional_pixels);
            if cost > available {
                out.borrowed.push(index);
                out.borrowed_other_pixels += cost;
            }
            out.admitted.push(index);
            out.backing_pixels += cost;
            out.optional_pixels += cost;
            history_pixels += cost;
        }
    }
    // Admission is complete. Reuse its scratch space as a membership table
    // indexed by candidate, then restore execution order without hashing.
    let mut admitted = admission_order;
    admitted.fill(0);
    for index in out.admitted.drain(..) {
        admitted[index] = 1;
    }
    out.admitted
        .extend(ordered.into_iter().filter(|&index| admitted[index] != 0));
    out
}

/// Raster density for the local affine basis, not the rotated bounding box.
/// Orthogonal axes retain their separate scales; shear uses a conservative
/// singular-value bound. Pure presentation rotation cannot change the result.
pub fn projected_density(basis: [f64; 4], display_scale: f64) -> Option<[f64; 2]> {
    if !basis.iter().all(|v| v.is_finite()) || !display_scale.is_finite() || display_scale <= 0.0 {
        return None;
    }
    let [a, b, c, d] = basis;
    let xx = a * a + b * b;
    let yy = c * c + d * d;
    let dot = a * c + b * d;
    if (a * d - b * c).abs() <= 1e-12 {
        return None;
    }
    let scale = if dot.abs() <= 1e-9 * (xx * yy).sqrt() {
        [xx.sqrt(), yy.sqrt()]
    } else {
        let maximum = ((xx + yy + ((xx - yy).powi(2) + 4.0 * dot * dot).sqrt()) * 0.5).sqrt();
        [maximum, maximum]
    };
    let density = scale.map(|s| s * display_scale);
    density
        .iter()
        .all(|v| v.is_finite() && *v > 0.0)
        .then_some(density)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: f64, top: f64, right: f64, bottom: f64) -> CoverageRect {
        CoverageRect {
            left,
            top,
            right,
            bottom,
        }
    }

    fn host(id: u32, bounds: CoverageRect, viewport: [f64; 2], basis: [f64; 4]) -> HostObservation {
        HostObservation {
            id,
            parent: None,
            bounds,
            visible: bounds,
            viewport,
            offset: [0.0; 2],
            basis,
            projection: None,
            active: true,
        }
    }

    #[test]
    fn scaled_nested_tiles_and_scroll_offsets_share_one_basis() {
        let mut h = host(
            1,
            rect(100.0, 50.0, 600.0, 400.0),
            [1000.0, 700.0],
            [0.5, 0.0, 0.0, 0.5],
        );
        h.offset = [300.0, 100.0];
        assert_eq!(
            project_surface(rect(400.0, 200.0, 600.0, 300.0), &h),
            rect(150.0, 100.0, 250.0, 150.0)
        );
    }

    #[test]
    fn rotation_and_reflection_do_not_treat_the_bounding_box_as_scale() {
        let rotated = host(
            1,
            rect(10.0, 20.0, 110.0, 220.0),
            [200.0, 100.0],
            [0.0, 1.0, -1.0, 0.0],
        );
        assert_eq!(
            project_surface(rect(50.0, 0.0, 100.0, 40.0), &rotated),
            rect(70.0, 70.0, 110.0, 120.0)
        );
        let reflected = host(
            1,
            rect(10.0, 20.0, 210.0, 120.0),
            [200.0, 100.0],
            [-1.0, 0.0, 0.0, 1.0],
        );
        assert_eq!(
            project_surface(rect(0.0, 0.0, 50.0, 40.0), &reflected),
            rect(160.0, 20.0, 210.0, 60.0)
        );
    }

    #[test]
    fn parent_motion_prioritizes_exposure_without_claiming_child_axis_motion() {
        let parent = host(
            1,
            rect(0.0, 0.0, 100.0, 100.0),
            [100.0; 2],
            [1.0, 0.0, 0.0, 1.0],
        );
        let mut child = host(
            2,
            rect(0.0, 200.0, 100.0, 300.0),
            [100.0; 2],
            [1.0, 0.0, 0.0, 1.0],
        );
        child.parent = Some(1);
        child.visible = CoverageRect::default();
        child.active = false;
        let hosts = BTreeMap::from([(1, parent), (2, child)]);
        let mut activity = ScrollActivityTracker::default();
        activity.observe(1, [0.0, 0.0], 0.0, "same");
        activity.observe(1, [0.0, 50.0], 20.0, "same");
        let mut c = candidate("child", 2, Coverage::Visible);
        rank_surface(
            &mut c,
            rect(0.0, 0.0, 100.0, 100.0),
            Some(2),
            &hosts,
            &activity,
            20.0,
        );
        assert_eq!(c.coverage, Coverage::MovingAhead);
        assert_eq!(activity.get(2, 20.0).direction, [0.0; 2]);
        rank_surface(
            &mut c,
            rect(0.0, 0.0, 100.0, 100.0),
            Some(2),
            &hosts,
            &activity,
            300.0,
        );
        assert_eq!(c.coverage, Coverage::FartherPreparation);
    }

    fn candidate(id: &str, branch: i64, coverage: Coverage) -> SurfaceCandidate {
        SurfaceCandidate {
            id: id.into(),
            branch,
            coverage,
            distance: 0.0,
            retained: false,
            ready: false,
            backing_pixels: 20_000,
        }
    }

    #[test]
    fn neighbor_lead_only_displaces_another_scrollers_return() {
        let mut tiles = [
            candidate("visible", 1, Coverage::Visible),
            candidate("page", 2, Coverage::ReversalNear),
            candidate("next", 1, Coverage::MovingAhead),
        ];
        for tile in &mut tiles[..2] {
            tile.ready = true;
            tile.retained = true;
        }
        let decide = |tiles: &[SurfaceCandidate], lead, slots| {
            let mut budget = SurfaceBudget {
                surfaces: 8,
                backing_pixels: 100_000,
                optional_pixels: 20_000,
                borrowing_limit: Some((slots, 60_000)),
            };
            schedule_with_neighbor_lead(tiles, &mut budget, None, 20_000, lead).admitted
        };
        assert_eq!(decide(&tiles, None, 3), [0, 1]);
        assert_eq!(decide(&tiles, Some(2), 3), [0, 2]);
        tiles[1].branch = 1;
        assert_eq!(decide(&tiles, Some(2), 2), [0, 1]);
        assert_eq!(decide(&tiles, Some(2), 3), [0, 2, 1]);
    }

    #[test]
    fn existing_neighbors_can_span_a_boundary_without_funding_new_tiles() {
        let mut tiles = [
            candidate("visible", 1, Coverage::Visible),
            candidate("previous", 1, Coverage::ReversalNear),
            candidate("next", 1, Coverage::MovingAhead),
            candidate("edge", 1, Coverage::MovingAhead),
            candidate("far", 1, Coverage::MovingAhead),
        ];
        for tile in &mut tiles[..4] {
            tile.retained = true;
            tile.ready = true;
        }
        tiles[1].distance = 0.25;
        tiles[2].backing_pixels = 15_000;
        tiles[3].backing_pixels = 5_000;
        tiles[3].ready = false;
        tiles[4].distance = 200.;
        let decide = |tiles: &[SurfaceCandidate], slots, pixels| {
            let mut budget = SurfaceBudget {
                surfaces: 8,
                backing_pixels: 100_000,
                optional_pixels: 20_000,
                borrowing_limit: Some((slots, pixels)),
            };
            let result = schedule_with_retained_neighbors(tiles, &mut budget, None, 20_000);
            assert!(budget.borrowing_limit.is_none());
            assert!(result.borrowed.is_empty());
            assert!(result.optional_pixels <= budget.optional_pixels);
            result
        };

        let result = decide(&tiles, 4, 60_000);
        assert_eq!(result.optional_pixels, 40_000);
        assert_eq!(result.admitted, [0, 2, 3, 1]);
        assert_eq!(result.denied, [(4, DenialReason::OptionalPixels)]);
        assert_eq!(decide(&tiles, 3, 60_000).optional_pixels, 35_000);
        assert_eq!(decide(&tiles, 4, 59_999).optional_pixels, 35_000);
        tiles[1].distance = 0.26;
        assert_eq!(decide(&tiles, 4, 60_000).admitted, [0, 2, 3]);
        tiles[1].distance = 0.25;
        tiles[0].retained = false;
        assert_eq!(decide(&tiles, 4, 60_000).optional_pixels, 20_000);
        tiles[0].retained = true;

        let mut nested = tiles.to_vec();
        let mut navigation = candidate("nav", 2, Coverage::Visible);
        navigation.backing_pixels = 1_000;
        nested.push(navigation);
        let result = decide(&nested, 5, 61_000);
        assert_eq!(result.backing_pixels, 61_000);
        assert_eq!(result.optional_pixels, 40_000);
        assert_eq!(decide(&nested, 5, 60_999).optional_pixels, 35_000);

        // A cold row behind a reversal cannot evict the two installed
        // tiles ahead, even with one of them still awaiting its first draw.
        tiles[1].retained = false;
        tiles[1].ready = false;
        assert_eq!(decide(&tiles, 4, 60_000).admitted, [0, 2, 3]);

        // During a turn, mount demand can still put the cold trailing
        // row first. Preserve that execution order for funded work, but
        // keep both incoming halves ahead of the unallocated row.
        let mut budget = SurfaceBudget {
            surfaces: 8,
            backing_pixels: 100_000,
            optional_pixels: 20_000,
            borrowing_limit: Some((4, 60_000)),
        };
        let demand = [(0, 0), (2, 150), (2, 300), (2, 300), (5, 400)];
        let turn = schedule_with_retained_neighbors(&tiles, &mut budget, Some(&demand), 20_000);
        assert_eq!(turn.admitted, [0, 2, 3]);
        tiles[1].coverage = Coverage::Visible;
        assert_eq!(decide(&tiles, 4, 60_000).admitted, [0, 1, 2, 3]);

        // Retention must not reorder two competing forward arrivals.
        tiles[4].distance = 15.;
        tiles[4].branch = 2;
        tiles[2].distance = 190.;
        tiles[3].distance = 190.;
        assert_eq!(decide(&tiles, 4, 60_000).admitted, [0, 1, 4]);
    }

    #[test]
    fn cold_lead_can_use_the_seam_after_a_pause_or_change_of_direction() {
        let mut tiles = [
            candidate("visible", 1, Coverage::Visible),
            candidate("navigation", 2, Coverage::ReversalNear),
            candidate("behind", 1, Coverage::ReversalNear),
            candidate("incoming", 1, Coverage::MovingAhead),
            candidate("right-edge", 1, Coverage::MovingAhead),
        ];
        for tile in &mut tiles[..3] {
            tile.retained = true;
            tile.ready = true;
        }
        tiles[1].backing_pixels = 1_000;
        tiles[2].backing_pixels = 18_000;
        tiles[2].distance = 0.1;
        tiles[3].backing_pixels = 14_000;
        tiles[4].backing_pixels = 4_000;
        let decide = |tiles: &[SurfaceCandidate], viewport| {
            let mut budget = SurfaceBudget {
                surfaces: 9,
                backing_pixels: 100_000,
                optional_pixels: 20_000,
                borrowing_limit: Some((5, 60_000)),
            };
            schedule_with_retained_neighbors(tiles, &mut budget, None, viewport)
        };
        // A narrower sibling wins its own reversal. It must neither donate
        // to nor disqualify the existing coverage on the parent.
        assert_eq!(decide(&tiles, 18_000).admitted, [0, 3, 4, 1, 2]);
        tiles[2].branch = 2;
        assert_eq!(decide(&tiles, 18_000).admitted, [0, 1, 2]);
        tiles[2].branch = 1;
        // A partially visible tile already occupies the extra room.
        assert_eq!(decide(&tiles, 2_000).admitted, [0, 1, 2]);
        tiles[3].coverage = Coverage::StationaryNear;
        tiles[4].coverage = Coverage::StationaryNear;
        assert_eq!(decide(&tiles, 18_000).admitted, [0, 1, 2]);
        // Between turns an installed lead survives a pause even when the
        // competing rear would itself need a new lease.
        tiles[2].retained = false;
        tiles[2].ready = false;
        tiles[3].retained = true;
        tiles[4].retained = true;
        assert_eq!(decide(&tiles, 18_000).admitted, [0, 1, 3, 4]);
    }

    #[test]
    fn cheaper_cold_rear_cannot_evict_a_partly_installed_lead() {
        let mut cells = Vec::new();
        let row = (2048 + 704) * 768;
        for r in 0..=5 {
            for (col, pixels) in [(0, 2048 * 768), (1, 704 * 768)] {
                let coverage = match r {
                    0 | 1 => Coverage::ReversalNear,
                    5 => Coverage::MovingAhead,
                    _ => Coverage::Visible,
                };
                let mut c = candidate(&format!("{col}:{r}"), 1, coverage);
                c.backing_pixels = pixels;
                c.distance = if r == 0 { 0.5 } else { 0. };
                c.retained = r != 0 && (r != 5 || col == 0);
                c.ready = c.retained && r != 5;
                cells.push(c);
            }
        }
        let pixels = 1376 * 946 * 4;
        let mut budget = ResidencyPolicy::default().available(64, pixels, 0);
        budget.optional_pixels = 3 * 1024 * 1024;
        let result = schedule_with_retained_neighbors(&cells, &mut budget, None, pixels);
        assert!(
            result.admitted.contains(&10) && result.admitted.contains(&11),
            "missing the next row in {:?}",
            result.admitted
        );
        assert!(result.admitted.contains(&2) && result.admitted.contains(&3));
        assert!(result.backing_pixels >= 5 * row);
    }

    #[test]
    fn incoming_reserve_splits_a_tight_budget_with_a_return() {
        let mut tiles = [
            candidate("visible", 1, Coverage::Visible),
            candidate("previous", 2, Coverage::ReversalNear),
            candidate("older", 3, Coverage::ReversalNear),
            candidate("next", 4, Coverage::MovingAhead),
            candidate("later", 5, Coverage::MovingAhead),
        ];
        let budget = SurfaceBudget {
            surfaces: 4,
            backing_pixels: 80_000,
            optional_pixels: 40_000,
            borrowing_limit: None,
        };
        assert_eq!(schedule_surfaces(&tiles, budget).admitted, [0, 1, 2]);
        let run = |tiles: &[SurfaceCandidate], budget| {
            schedule_surfaces_with_reserve(tiles, budget, None, true)
        };
        let split = run(&tiles, budget);
        assert_eq!(split.admitted, [0, 3, 1]);
        assert_eq!(split.optional_pixels, 40_000);
        assert_eq!(split.backing_pixels, 60_000);
        tiles[3].backing_pixels = budget.optional_pixels;
        let full = run(&tiles, budget);
        assert_eq!(full.admitted, [0, 3]);
        assert_eq!(full.optional_pixels, budget.optional_pixels);
        assert!(full.borrowed.is_empty());
        tiles[3].backing_pixels += 1;
        assert_eq!(run(&tiles, budget).admitted, [0, 4, 1]);
        tiles[4].backing_pixels = budget.optional_pixels + 1;
        assert_eq!(run(&tiles, budget).admitted, [0, 1, 2]);
        tiles[3].backing_pixels = 20_000;
        let visible = SurfaceBudget {
            surfaces: 1,
            ..budget
        };
        assert_eq!(run(&tiles, visible).admitted, [0]);
    }

    #[test]
    fn nested_strip_and_page_share_the_incoming_reservation_only_when_they_fit() {
        let mut tiles = [
            candidate("current", 1, Coverage::Visible),
            candidate("tabs", 2, Coverage::MovingAhead),
            candidate("page", 1, Coverage::MovingAhead),
            candidate("previous", 1, Coverage::ReversalNear),
        ];
        tiles[1].backing_pixels = 103_680;
        tiles[1].distance = 44.;
        tiles[2].distance = 76.;
        tiles[2].backing_pixels = 2_094_840;
        tiles[3].backing_pixels = 2_094_840;
        let budget = SurfaceBudget {
            surfaces: 3,
            backing_pixels: 10_000_000,
            optional_pixels: 2_228_224,
            borrowing_limit: None,
        };
        let run = |tiles: &[SurfaceCandidate], limit| {
            schedule_surfaces_with_reserve(tiles, limit, None, true)
        };
        let pair = run(&tiles, budget);
        assert_eq!(pair.admitted, [0, 1, 2]);
        assert_eq!(pair.optional_pixels, 2_198_520);
        assert!(pair.borrowed.is_empty());
        assert_eq!(schedule_surfaces(&tiles, budget).admitted, [0, 1, 3]);
        for limit in [
            SurfaceBudget {
                optional_pixels: 2_097_152,
                ..budget
            },
            SurfaceBudget {
                surfaces: 2,
                ..budget
            },
            SurfaceBudget {
                backing_pixels: 2_200_000,
                ..budget
            },
        ] {
            assert_eq!(run(&tiles, limit).admitted, [0, 1]);
        }
        tiles[2].coverage = Coverage::StationaryNear;
        assert_eq!(run(&tiles, budget).admitted, [0, 1, 3]);
    }

    #[test]
    fn incoming_reserve_keeps_ready_neighbor_on_pause_until_a_direction_wins() {
        let mut tiles = [
            candidate("previous", 1, Coverage::ReversalNear),
            candidate("next", 1, Coverage::StationaryNear),
        ];
        let run = |tiles: &[SurfaceCandidate]| {
            let budget = SurfaceBudget {
                surfaces: 3,
                backing_pixels: 80_000,
                optional_pixels: 20_000,
                borrowing_limit: None,
            };
            schedule_surfaces_with_reserve(tiles, budget, None, true).admitted
        };
        assert_eq!(run(&tiles), [0]);
        tiles[1].retained = true;
        assert_eq!(run(&tiles), [0]);
        tiles[1].ready = true;
        assert_eq!(run(&tiles), [1]);
        tiles[0].retained = true;
        tiles[0].ready = true;
        assert_eq!(run(&tiles), [0]);
        tiles[1].coverage = Coverage::MovingAhead;
        assert_eq!(run(&tiles), [1]);
        tiles[1].coverage = Coverage::ReversalNear;
        tiles[0].coverage = Coverage::MovingAhead;
        assert_eq!(run(&tiles), [0]);
    }

    #[test]
    fn spare_draw_requires_publication_and_preserves_visible_headroom() {
        let tiles = [
            candidate("near", 1, Coverage::StationaryNear),
            candidate("far", 2, Coverage::OutsidePreparation),
            candidate("next", 1, Coverage::OutsidePreparation),
        ];
        let mut budget = SurfaceBudget {
            surfaces: 4,
            backing_pixels: 80_000,
            optional_pixels: 20_000,
            borrowing_limit: Some((2, 40_000)),
        };
        let mut plan = schedule_surfaces(&tiles, budget);
        let distance = |i| Some(if i == 1 { 600. } else { 400. });
        assert_eq!(plan.admit_idle_tile(&tiles, budget, |_| false, distance), None);
        assert_eq!(plan.admit_idle_tile(&tiles, budget, |i| i == 0, distance), Some(2));
        assert_eq!(plan.admitted, [0, 2]);
        assert_eq!(plan.borrowed, [2]);
        assert_eq!(plan.borrowed_other_pixels, 20_000);
        budget.borrowing_limit = Some((1, 40_000));
        let mut full = schedule_surfaces(&tiles, budget);
        assert_eq!(full.admit_idle_tile(&tiles, budget, |i| i == 0, distance), None);
        assert_eq!(full.admitted, [0]);
    }

    #[test]
    fn shared_demand_orders_optional_tiles_inside_the_existing_residency_limits() {
        let candidates = [
            candidate("current", 1, Coverage::Visible),
            candidate("other shelf", 3, Coverage::MovingAhead),
            candidate("active shelf", 2, Coverage::StationaryNear),
            candidate("unavailable", 4, Coverage::OutsidePreparation),
        ];
        let demand = [(7, 0), (4, 0), (1, 1), (0, 0)];
        let schedule =
            schedule_surfaces_with_demand(&candidates, SurfaceBudget::count_only(2), Some(&demand));
        assert_eq!(schedule.admitted, [0, 2]);
        assert_eq!(schedule.backing_pixels, 40_000);
        assert_eq!(schedule.denied.len(), 2);
        let reversed = [(7, 0), (1, 1), (4, 0), (0, 0)];
        assert_eq!(
            schedule_surfaces_with_demand(
                &candidates,
                SurfaceBudget::count_only(2),
                Some(&reversed)
            )
            .admitted,
            [0, 1]
        );
    }

    #[test]
    fn prepared_near_residency_survives_pause_resume_and_reversal() {
        let mut input = vec![
            candidate("visible", 0, Coverage::Visible),
            candidate("ready-near", 1, Coverage::MovingAhead),
            candidate("cold-far", 2, Coverage::ForwardReserve),
        ];
        for c in &mut input {
            c.backing_pixels = 6;
        }
        input[1].retained = true;
        input[1].ready = true;
        let budget = SurfaceBudget {
            surfaces: 64,
            backing_pixels: 100,
            optional_pixels: 5,
            borrowing_limit: Some((60, 90)),
        };
        for coverage in [
            Coverage::MovingAhead,
            Coverage::StationaryNear,
            Coverage::ReadyTrailing,
            Coverage::ReversalNear,
            Coverage::Visible,
        ] {
            input[1].coverage = coverage;
            let out = schedule_surfaces(&input, budget);
            assert!(
                out.admitted.contains(&1),
                "lost prepared tile on {coverage:?}"
            );
            assert_eq!(out.admitted.len(), 3);
            // With room for only one optional tile, near wins over far.
            let constrained = schedule_surfaces(
                &input,
                SurfaceBudget {
                    borrowing_limit: Some((2, 12)),
                    ..budget
                },
            );
            assert!(constrained.admitted.contains(&1));
            assert!(!constrained.admitted.contains(&2));
        }
        input[1].coverage = Coverage::OutsidePreparation;
        assert!(!schedule_surfaces(&input, budget).admitted.contains(&1));
        input[1].coverage = Coverage::StationaryNear;
        assert!(schedule_surfaces(&input, budget).admitted.contains(&1));
    }

    #[test]
    fn equal_ranks_interleave_uneven_branches_in_id_order() {
        use Coverage::{MovingAhead, Visible};

        let input = [
            candidate("b", 5, Visible),
            candidate("c", 2, Visible),
            candidate("b", 2, MovingAhead),
            candidate("a", 9, Visible),
            candidate("a", 5, Visible),
            candidate("a", 2, Visible),
            candidate("a", 2, MovingAhead),
            candidate("b", 2, Visible),
            candidate("a", 5, MovingAhead),
        ];
        let full = schedule_surfaces(&input, SurfaceBudget::count_only(input.len()));
        assert_eq!(full.admitted, [5, 4, 3, 7, 0, 1, 6, 8, 2]);

        let tight = schedule_surfaces(&input, SurfaceBudget::count_only(4));
        assert!(tight.overloaded);
        assert_eq!(tight.admitted, [5, 4, 3, 7]);
    }

    #[test]
    fn globally_visible_siblings_beat_all_speculation() {
        let mut input = vec![candidate("a", 1, Coverage::Visible)];
        input.extend((0..64).map(|i| candidate(&format!("warm-{i}"), 1, Coverage::MovingAhead)));
        input.push(candidate("b", 2, Coverage::Visible));
        input.push(candidate("root", 0, Coverage::Visible));
        let out = schedule_surfaces(&input, SurfaceBudget::count_only(4));
        assert_eq!(&out.admitted[..3], &[66, 0, 65]);
        assert_eq!(out.backing_pixels, 80_000);
        assert!(!out.overloaded);
    }

    #[test]
    fn overload_preserves_visible_survivors() {
        let mut input = vec![
            candidate("a1", 1, Coverage::Visible),
            candidate("a2", 1, Coverage::Visible),
            candidate("b1", 2, Coverage::Visible),
            candidate("b2", 2, Coverage::Visible),
        ];
        let out = schedule_surfaces(&input, SurfaceBudget::count_only(2));
        assert_eq!(out.admitted, [0, 2]);
        for i in out.admitted {
            input[i].retained = true;
        }
        input.reverse();
        let out = schedule_surfaces(&input, SurfaceBudget::count_only(2));
        assert_eq!(
            out.admitted
                .iter()
                .map(|i| input[*i].id.as_str())
                .collect::<Vec<_>>(),
            ["a1", "b1"]
        );
    }

    #[test]
    fn pixel_budget_counts_area_and_skips_unaffordable_optional_work() {
        let mut input = vec![
            candidate("visible", 1, Coverage::Visible),
            candidate("large", 1, Coverage::MovingAhead),
            candidate("small", 2, Coverage::MovingAhead),
        ];
        input[1].backing_pixels = 1_000_000;
        let out = schedule_surfaces(
            &input,
            SurfaceBudget {
                surfaces: 64,
                backing_pixels: 60_000,
                optional_pixels: 20_000,
                borrowing_limit: None,
            },
        );
        assert_eq!(out.admitted, [0, 2]);
        assert_eq!(out.denied, [(1, DenialReason::BackingPixels)]);
        assert_eq!(out.optional_pixels, 20_000);
    }

    #[test]
    fn visible_pixel_overload_preserves_survivors_and_rejects_speculation() {
        let mut input = vec![
            candidate("new", 1, Coverage::Visible),
            candidate("retained", 2, Coverage::Visible),
            candidate("warm", 1, Coverage::MovingAhead),
        ];
        input[1].retained = true;
        let result = schedule_surfaces(
            &input,
            SurfaceBudget {
                surfaces: 64,
                backing_pixels: 20_000,
                optional_pixels: 20_000,
                borrowing_limit: None,
            },
        );
        assert!(result.overloaded);
        assert_eq!(result.admitted, [1]);
    }

    #[test]
    fn activity_tracks_local_axes_reversal_expiry_and_discontinuities() {
        let mut t = ScrollActivityTracker::default();
        t.observe(1, [0.0, 0.0], 0.0, "a");
        t.observe(2, [0.0, 0.0], 0.0, "a");
        t.observe(1, [0.0, 100.0], 20.0, "a");
        assert_eq!(t.get(1, 20.0).direction, [0.0, 1.0]);
        assert_eq!(t.get(2, 20.0).direction, [0.0, 0.0]);
        t.observe(1, [0.0, 99.0], 30.0, "a");
        assert_eq!(t.get(1, 30.0).direction[1], -1.0);
        assert_eq!(t.get(1, 30.0).speed[1], 0.1);
        t.observe(2, [30.0, 0.0], 40.0, "a");
        assert_eq!(t.get(1, 281.0).direction[1], 0.0);
        assert_eq!(t.get(2, 281.0).direction[0], 1.0);
        t.observe(2, [40.0, 0.0], 300.0, "b");
        assert_eq!(t.get(2, 300.0).direction[0], 0.0);
        t.observe(1, [0.0, 400.0], 5000.0, "a");
        assert_eq!(t.get(1, 5000.0).direction[1], 0.0);
    }

    #[test]
    fn submitted_return_tiles_only_use_capacity_left_after_normal_preparation() {
        let mut past = candidate("past", 1, Coverage::ReadyReturn);
        past.retained = true;
        past.ready = true;
        past.backing_pixels = 12;
        let mut input = [
            candidate("ahead", 1, Coverage::MovingAhead),
            candidate("visible", 1, Coverage::Visible),
            candidate("reverse", 1, Coverage::ReversalNear),
            past.clone(),
            past.clone(),
        ];
        input[..3].iter_mut().for_each(|c| c.backing_pixels = 10);
        input[4].id = "past2".into();
        let mut budget = SurfaceBudget {
            surfaces: 8,
            backing_pixels: 100,
            optional_pixels: 20,
            borrowing_limit: Some((6, 85)),
        };
        let room = schedule_surfaces(&input, budget);
        assert_eq!(room.admitted, [1, 0, 2, 3]);
        assert_eq!((room.backing_pixels, room.optional_pixels), (42, 32));
        budget.borrowing_limit = Some((3, 85));
        assert_eq!(schedule_surfaces(&input, budget).admitted, [1, 0, 2]);
        budget.borrowing_limit = Some((6, 41));
        assert_eq!(schedule_surfaces(&input, budget).admitted, [1, 0, 2]);
        budget.borrowing_limit = None;
        assert_eq!(schedule_surfaces(&input, budget).admitted, [1, 0, 2]);
        budget.optional_pixels = 45;
        input[3].ready = false;
        input[4].retained = false;
        assert_eq!(schedule_surfaces(&input, budget).admitted, [1, 0, 2]);
    }

    #[test]
    fn nonoverlapping_scroll_samples_restart_prediction_only_for_the_moving_host() {
        let mut t = ScrollActivityTracker::default();
        let viewport = [200.0, 100.0];
        for id in [1, 2] {
            t.observe_viewport(id, [0., 0.], viewport, 0., "host");
            t.observe_viewport(id, [10., 100.], viewport, 16., "host");
            assert_eq!(t.get(id, 16.).direction, [1., 1.]);
        }
        t.observe_viewport(1, [11., 201.], viewport, 24., "host");
        assert_eq!(t.get(1, 24.), ScrollActivity::default());
        assert_eq!(t.recent(1, 24., 1000.), ScrollActivity::default());
        assert_eq!(t.get(2, 24.).direction, [1., 1.]);
        t.observe_viewport(1, [9., 198.], viewport, 32., "host");
        assert_eq!(t.get(1, 32.).direction, [-1., -1.]);
        t.observe_viewport(1, [250., 198.], viewport, 40., "host");
        assert_eq!(t.get(1, 40.), ScrollActivity::default());
    }

    #[test]
    fn fast_onset_survives_idle_polling_without_accepting_arbitrary_jumps() {
        let viewport = [640.; 2];
        for (next, at, direction) in [
            (1539., 67., 1.),   // two 513 px inputs coalesced
            (4310., 67., 0.),   // distant destination
            (-513., 67., 0.),   // abrupt reversal
            (1539., 375., 0.),  // a new gesture after rest
            (1539., 2000., 0.), // stale observation
        ] {
            let mut tracker = ScrollActivityTracker::default();
            for (y, t) in [(0., 0.), (0., 8.), (513., 17.), (513., 65.)] {
                tracker.observe_viewport(1, [0., y], viewport, t, "host");
            }
            assert!(tracker.observe_viewport(1, [0., next], viewport, at, "host"));
            assert_eq!(tracker.get(1, at).direction, [0., direction]);
        }
    }

    #[test]
    fn discontinuity_drops_other_axis_history_and_reversal_can_reestablish_motion() {
        let mut tracker = ScrollActivityTracker::default();
        for (x, y, t, direction) in [
            (0., 0., 0., [0., 0.]),
            (0., 500., 25., [0., 1.]),
            (0., 1500., 75., [0., 1.]),
            (0., 500., 125., [0., 0.]),
            (0., -500., 175., [0., -1.]),
            (1000., -500., 195., [0., 0.]),
            (1000., -1500., 225., [0., 0.]),
        ] {
            tracker.observe_viewport(1, [x, y], [640.; 2], t, "host");
            assert_eq!(tracker.get(1, t).direction, direction);
        }
    }

    #[test]
    fn unchanged_idle_sampling_gap_preserves_only_opportunistic_direction() {
        let mut t = ScrollActivityTracker::default();
        t.observe(1, [0.0, 0.0], 0.0, "a");
        t.observe(1, [0.0, 100.0], 20.0, "a");
        t.observe(1, [0.0, 100.0], 5000.0, "a");
        assert_eq!(t.get(1, 5000.0).direction, [0.0; 2]);
        assert_eq!(t.recent(1, 5000.0, 1500.0).direction, [0.0; 2]);
        assert_eq!(t.recent(1, 5000.0, f64::INFINITY).direction, [0.0, 1.0]);
        t.observe(1, [0.0, 100.0], 5010.0, "resized");
        assert_eq!(t.recent(1, 5010.0, f64::INFINITY).direction, [0.0; 2]);
    }

    #[test]
    fn unchanged_polls_do_not_inflate_velocity_or_reversals() {
        let mut sparse = ScrollActivityTracker::default();
        let mut frequent = ScrollActivityTracker::default();
        for t in [&mut sparse, &mut frequent] {
            t.observe(1, [0., 0.], 0., "host");
            t.observe(1, [0., 12.], 36., "host");
        }
        // A continuation can remeasure the same pose right before a wheel.
        frequent.observe(1, [0., 12.], 71., "host");
        for t in [&mut sparse, &mut frequent] {
            t.observe(1, [0., 24.], 72., "host");
        }
        assert_eq!(sparse.get(1, 72.), frequent.get(1, 72.));
        assert_eq!(frequent.get(1, 72.).speed[1], 0.25);

        frequent.observe(1, [0., 24.], 107., "host");
        for t in [&mut sparse, &mut frequent] {
            t.observe(1, [0., 6.], 108., "host");
        }
        assert_eq!(sparse.get(1, 108.), frequent.get(1, 108.));
        assert_eq!(frequent.get(1, 108.).direction, [0., -1.]);
        assert_eq!(frequent.get(1, 108.).speed[1], 0.5);
    }

    #[test]
    fn motion_on_one_axis_does_not_shorten_the_other_axis_interval() {
        let mut tracker = ScrollActivityTracker::default();
        tracker.observe(1, [0., 0.], 0., "host");
        tracker.observe(1, [0., 10.], 20., "host");
        tracker.observe(1, [20., 10.], 39., "host");
        tracker.observe(1, [20., 20.], 40., "host");
        assert_eq!(tracker.get(1, 40.).speed[1], 0.375);
    }

    #[test]
    fn resumed_motion_uses_fresh_speed_per_axis() {
        let mut tracker = ScrollActivityTracker::default();
        // Two hosts approach the stationary control from opposite directions.
        for step in 0..=10 {
            let time = f64::from(16 * step);
            tracker.observe(1, [0.0, f64::from(1000 + 48 * step)], time, "same");
            tracker.observe(2, [0.0, 1480.0], time, "same");
            tracker.observe(3, [0.0, f64::from(1960 - 48 * step)], time, "same");
        }
        // X resumes on all hosts while Y has been idle for five seconds.
        for (time, x) in [(5144.0, 0.0), (5160.0, 32.0), (5176.0, 64.0)] {
            let y = if time == 5176.0 { 1479.0 } else { 1480.0 };
            for id in [1, 2, 3] {
                tracker.observe(id, [x, y], time, "same");
            }
        }
        let resumed = tracker.get(1, 5176.0);
        assert_eq!(resumed.direction, [1.0, -1.0]);
        assert_eq!(resumed.speed, tracker.get(2, 5176.0).speed);
        assert_eq!(resumed.speed, tracker.get(3, 5176.0).speed);
        assert!(resumed.speed[0] > 1.0);
    }

    #[test]
    fn borrowed_receipts_follow_residency_credit_not_execution_rank() {
        let surface = |id, coverage, cost| {
            let mut s = candidate(id, 1, coverage);
            s.backing_pixels = cost;
            s.retained = true;
            s.ready = true;
            s
        };
        let candidates = [
            surface("visible", Coverage::Visible, 8),
            surface("leading", Coverage::MovingAhead, 11),
            surface("return", Coverage::ReadyReturn, 3),
            surface("reverse", Coverage::ReversalNear, 9),
        ];
        let result = schedule_surfaces(
            &candidates,
            SurfaceBudget {
                surfaces: 7,
                backing_pixels: 100,
                optional_pixels: 10,
                borrowing_limit: Some((7, 90)),
            },
        );
        // The leading tile executes first, but the reverse tile gets the
        // ordinary optional credit. The retained return also borrows.
        assert_eq!(result.admitted, [0, 1, 3, 2]);
        assert_eq!(result.borrowed, [1, 2]);
        assert_eq!(result.borrowed_forward_pixels, 11);
        assert_eq!(result.borrowed_other_pixels, 3);
    }

    #[test]
    fn forward_borrowing_preserves_safety_and_restores_execution_order() {
        let input = vec![
            candidate("visible", 1, Coverage::Visible),
            candidate("near", 1, Coverage::MovingAhead),
            candidate("neighbor", 2, Coverage::StationaryNear),
            candidate("forward", 1, Coverage::ForwardReserve),
            candidate("retained", 2, Coverage::FartherPreparation),
        ];
        let result = schedule_surfaces(
            &input,
            SurfaceBudget {
                surfaces: 8,
                backing_pixels: 200_000,
                optional_pixels: 40_000,
                borrowing_limit: Some((4, 180_000)),
            },
        );
        assert_eq!(result.admitted, [0, 1, 2, 3]);
        assert_eq!(result.borrowed_forward_pixels, 20_000);
        assert_eq!(result.denied, [(4, DenialReason::OptionalPixels)]);
        // A forward tile too large for the base allowance may borrow later,
        // but must still execute ahead of the reserve and stationary safety.
        let result = schedule_surfaces(
            &input,
            SurfaceBudget {
                surfaces: 8,
                backing_pixels: 200_000,
                optional_pixels: 0,
                borrowing_limit: Some((4, 180_000)),
            },
        );
        assert_eq!(result.admitted, [0, 1, 2, 3]);
    }

    #[test]
    fn reverse_residency_precedes_forward_but_execution_remains_incoming_first() {
        let mut input = vec![
            candidate("visible", 1, Coverage::Visible),
            candidate("incoming", 1, Coverage::MovingAhead),
            candidate("reverse", 1, Coverage::ReversalNear),
            candidate("deep-forward", 1, Coverage::ForwardReserve),
        ];
        let budget = SurfaceBudget {
            surfaces: 4,
            backing_pixels: 80_000,
            optional_pixels: 20_000,
            borrowing_limit: None,
        };
        let protected = schedule_surfaces(&input, budget);
        assert_eq!(protected.admitted, [0, 2]);
        let borrowed = schedule_surfaces(
            &input,
            SurfaceBudget {
                borrowing_limit: Some((3, 60_000)),
                ..budget
            },
        );
        assert_eq!(borrowed.admitted, [0, 1, 2]);
        assert_eq!(borrowed.borrowed_forward_pixels, 20_000);
        assert_eq!(borrowed.backing_pixels, 60_000);
        // Reversal transfers membership and rank without a new identity or
        // permission for distant old-direction work to keep its former rank.
        input[1].coverage = Coverage::OutsidePreparation;
        input[2].coverage = Coverage::MovingAhead;
        input[3].coverage = Coverage::ReversalNear;
        let reversed = schedule_surfaces(
            &input,
            SurfaceBudget {
                borrowing_limit: Some((3, 60_000)),
                ..budget
            },
        );
        assert_eq!(reversed.admitted, [0, 2, 3]);
        assert_eq!(reversed.denied, [(1, DenialReason::OutsidePreparation)]);
        // Mandatory demand always wins even when no reverse buffer fits.
        input[1].coverage = Coverage::Visible;
        let exhausted = schedule_surfaces(
            &input,
            SurfaceBudget {
                surfaces: 2,
                ..budget
            },
        );
        assert_eq!(exhausted.admitted, [1, 0]);
    }

    #[test]
    fn reverse_coverage_borrows_before_cold_forward_within_existing_caps() {
        let mut input = vec![
            candidate("visible", 1, Coverage::Visible),
            candidate("near-reverse", 2, Coverage::ReversalNear),
            candidate("ready-reverse", 3, Coverage::ReversalNear),
            candidate("forward", 1, Coverage::ForwardReserve),
        ];
        for (c, pixels) in input.iter_mut().zip([20, 15, 10, 40]) {
            c.backing_pixels = pixels;
        }
        input[1].ready = true;
        input[2].ready = true;
        input[2].distance = 1.0;
        let budget = SurfaceBudget {
            surfaces: 8,
            backing_pixels: 100,
            optional_pixels: 20,
            borrowing_limit: Some((6, 90)),
        };
        let result = schedule_surfaces(&input, budget);
        assert_eq!(result.admitted, [0, 1, 2, 3]);
        assert!(result.denied.is_empty());
        assert_eq!(result.backing_pixels, 85);
        assert_eq!(result.borrowed_reverse_pixels, 10);
        assert_eq!(result.borrowed_forward_pixels, 40);

        // Limited spare pixels fund the reverse footprint, not colder forward
        // speculation. This also prepares missing reverse content proactively.
        input[2].ready = false;
        let result = schedule_surfaces(
            &input,
            SurfaceBudget {
                borrowing_limit: Some((6, 80)),
                ..budget
            },
        );
        assert_eq!(result.admitted, [0, 1, 2]);
        assert_eq!(result.denied, [(3, DenialReason::OptionalPixels)]);
        assert_eq!(result.borrowed_reverse_pixels, 10);

        // Borrowing never exceeds either hard caps or visible headroom, even
        // when the caller supplies a more permissive second-pass ceiling.
        for limits in [
            (2, 100, (6, 90)),
            (8, 40, (6, 90)),
            (8, 100, (2, 90)),
            (8, 100, (6, 40)),
        ] {
            let result = schedule_surfaces(
                &input,
                SurfaceBudget {
                    surfaces: limits.0,
                    backing_pixels: limits.1,
                    borrowing_limit: Some(limits.2),
                    ..budget
                },
            );
            assert_eq!(result.admitted, [0, 1]);
            assert_eq!(result.borrowed_reverse_pixels, 0);
        }
        input[3].coverage = Coverage::Visible;
        let result = schedule_surfaces(
            &input,
            SurfaceBudget {
                backing_pixels: 50,
                ..budget
            },
        );
        assert!(result.overloaded);
        assert!(result
            .admitted
            .iter()
            .all(|&i| input[i].coverage == Coverage::Visible));
        assert_eq!(result.borrowed_reverse_pixels, 0);
    }

    #[test]
    fn reverse_borrowing_preserves_safety_ready_ties_and_current_membership() {
        let mut input = vec![
            candidate("visible", 1, Coverage::Visible),
            candidate("cold-reverse", 2, Coverage::ReversalNear),
            candidate("ready-reverse", 3, Coverage::ReversalNear),
            candidate("neighbor", 4, Coverage::StationaryNear),
            candidate("forward", 1, Coverage::MovingAhead),
        ];
        input[1].backing_pixels = 30_000;
        input[2].backing_pixels = 30_000;
        input[2].ready = true;
        input[4].backing_pixels = 30_000;
        let budget = SurfaceBudget {
            surfaces: 8,
            backing_pixels: 200_000,
            optional_pixels: 20_000,
            borrowing_limit: Some((3, 100_000)),
        };
        let result = schedule_surfaces(&input, budget);
        assert_eq!(result.admitted, [0, 2, 3]);
        assert_eq!(result.borrowed_reverse_pixels, 30_000);
        assert_eq!(result.borrowed_forward_pixels, 0);
        // A new observation invalidates the old reverse entitlement immediately.
        input[2].coverage = Coverage::OutsidePreparation;
        let result = schedule_surfaces(&input, budget);
        assert_eq!(result.admitted, [0, 1, 3]);
        assert!(result
            .denied
            .contains(&(2, DenialReason::OutsidePreparation)));
        // When capacity permits, execution still services incoming work first.
        let result = schedule_surfaces(
            &input,
            SurfaceBudget {
                borrowing_limit: Some((4, 120_000)),
                ..budget
            },
        );
        assert_eq!(result.admitted, [0, 4, 1, 3]);
    }

    #[test]
    fn borrowed_forward_respects_visible_headroom_and_retires_on_new_demand() {
        let mut input = vec![candidate("visible", 1, Coverage::Visible)];
        input.extend(
            (0..10).map(|i| candidate(&format!("forward-{i}"), 1, Coverage::ForwardReserve)),
        );
        let budget = SurfaceBudget {
            surfaces: 8,
            backing_pixels: 200_000,
            optional_pixels: 20_000,
            borrowing_limit: Some((4, 100_000)),
        };
        let result = schedule_surfaces(&input, budget);
        assert_eq!(result.admitted.len(), 4);
        assert_eq!(result.backing_pixels, 80_000);
        // New visible work displaces speculation without increasing either cap.
        input.extend((0..3).map(|i| candidate(&format!("visible-{i}"), 2, Coverage::Visible)));
        let result = schedule_surfaces(&input, budget);
        assert_eq!(result.admitted.len(), 5); // visible + ordinary near allowance
        assert_eq!(result.borrowed_forward_pixels, 0);
        assert!(result
            .admitted
            .iter()
            .take(4)
            .all(|&i| input[i].coverage == Coverage::Visible));
        let b = ResidencyPolicy::default().available(64, 4_000_000, 10_000_000);
        assert_eq!(b.borrowing_limit, Some((60, 64 * 1024 * 1024 - 14_000_000)));
    }

    #[test]
    fn raster_density_matches_scaled_rotated_and_sheared_screen_basis() {
        assert_eq!(
            projected_density([0.5, 0.0, 0.0, 0.5], 2.0),
            Some([1.0, 1.0])
        );
        assert_eq!(
            projected_density([0.0, 0.5, -2.0, 0.0], 2.0),
            Some([1.0, 4.0])
        );
        assert_eq!(
            projected_density([2.0, 0.0, 0.0, 2.0], 2.0),
            Some([4.0, 4.0])
        );
        let shear = projected_density([1.0, 0.0, 1.0, 1.0], 2.0).unwrap();
        assert!((shear[0] - 3.2360679775).abs() < 1e-8);
        assert_eq!(shear[0], shear[1]);
        assert!(projected_density([0.0; 4], 2.0).is_none());
    }
}
