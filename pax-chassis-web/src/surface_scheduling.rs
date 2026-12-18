//! Batched Web adapter for the shared policy. DOM measurement/installation stay
//! in the browser; activity, coverage ranking, and admission do not.
use pax_message::serde::{Deserialize, Serialize};
use pax_runtime::engine::surface_preparation::{self, PreparationHost, PreparedHost};
use pax_runtime::engine::surface_scheduling::{
    self as shared, Coverage, CoverageRect, HostObservation, ScrollActivityTracker, SurfaceBudget,
    SurfaceCandidate,
};
use std::cell::Cell;
use std::collections::{BTreeMap, HashSet};

// Admission and the mobile tiler must agree on the largest single loan.
pub(crate) const MOBILE_TILE_PIXELS: u64 = 2 * 1024 * 1024;
const PHONE_STRIP_PIXELS: u64 = MOBILE_TILE_PIXELS / 16;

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

impl Snapshot {
    fn density_layers(&self, admitted: Option<&[usize]>) -> HashSet<usize> {
        let mut keep: HashSet<_> = self.layers.iter().copied().collect();
        if let Some(admitted) = admitted {
            // A scroller with no canvas and no reusable bitmap has nothing
            // to keep at its earlier, larger scale. Do not recreate it at
            // that scale only to resize it again during the same gesture.
            for c in &self.candidates {
                if let (Some(layer), Some(_)) = (c.layer_id, c.owner) {
                    if layer != 0 {
                        keep.remove(&layer);
                    }
                }
            }
            // Include new winners before installation. Resetting their scale
            // mid-allocation would invalidate the first drawing immediately.
            keep.extend(admitted.iter().filter_map(|&i| self.candidates[i].layer_id));
            keep.extend(
                self.candidates
                    .iter()
                    .filter_map(|c| c.layer_id.filter(|_| c.displayed || c.retained)),
            );
        }
        keep
    }
}

#[derive(Deserialize)]
#[serde(crate = "pax_message::serde", rename_all = "camelCase")]
pub(crate) struct Resources {
    viewport_pixels: u64,
    unreleased_pixels: u64,
    #[serde(default)]
    pub unavailable_surfaces: usize,
    #[serde(skip)]
    pub optional_pixel_limit: Option<u64>,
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
pub(crate) struct PreparationSnapshot<H = Host> {
    version: u32,
    now: f64,
    viewport: [f64; 4],
    hosts: Vec<H>,
    #[serde(default)]
    track_mount_exposure: bool,
    #[serde(default)]
    idle_before_scroll: bool,
    #[serde(default)]
    readiness: Vec<(String, f64)>,
}

impl PreparationSnapshot<String> {
    // observeSurfaceHosts sends one geometry key per row. Only transport
    // errors invalidate the entire observation. Keep invalid geometry intact
    // so prepare_hosts can quarantine a single branch and recover next time.
    pub(crate) fn with_rows(self, rows: &[f64]) -> Result<PreparationSnapshot, &'static str> {
        fn id(value: f64) -> Result<u32, &'static str> {
            let id = value as u32;
            (f64::from(id) == value)
                .then_some(id)
                .ok_or("invalid preparation host id")
        }
        fn present(value: f64) -> Result<bool, &'static str> {
            match value {
                0. => Ok(false),
                1. => Ok(true),
                _ => Err("invalid preparation host presence flag"),
            }
        }

        let rows = rows.chunks_exact(41);
        if !rows.remainder().is_empty() || rows.len() != self.hosts.len() {
            return Err("invalid preparation host row count");
        }
        let mut hosts = Vec::with_capacity(rows.len());
        for (geometry, row) in self.hosts.into_iter().zip(rows) {
            // Browser observations always use the measured presentation
            // offset for both placement and motion, including fractional input.
            let offset = [row[13], row[14]];
            hosts.push(Host {
                id: id(row[0])?,
                parent: present(row[1])?.then_some(id(row[2])?),
                bounds: row[3..7].try_into().unwrap(),
                visible: None,
                viewport: [row[7], row[8]],
                content: Some([row[9], row[10]]),
                content_origin: [row[11], row[12]],
                offset,
                observed: offset,
                basis: row[15..19].try_into().unwrap(),
                intermediate_clip: present(row[19])?.then(|| row[20..24].try_into().unwrap()),
                projection: present(row[24])?.then(|| row[25..41].try_into().unwrap()),
                active: true,
                geometry,
            });
        }
        Ok(PreparationSnapshot {
            version: self.version,
            now: self.now,
            viewport: self.viewport,
            hosts,
            track_mount_exposure: self.track_mount_exposure,
            idle_before_scroll: self.idle_before_scroll,
            readiness: self.readiness,
        })
    }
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
    kind: ReturnKind,
}

#[derive(Clone, Copy, PartialEq)]
enum ReturnKind {
    LatestJump,
    EarlierJump,
    Overlap,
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

#[derive(Clone, Copy)]
struct InitialRows {
    owner: u32,
    layer: usize,
    bottom: f64,
}

pub(crate) struct PreparedTransaction {
    pub policy: surface_preparation::PreparationPolicy,
    pub demand: Option<std::rc::Rc<pax_runtime::engine::selection_policy::ViewportDemand>>,
    pub now: f64,
    pub hosts: BTreeMap<u32, PreparationHost>,
    pub plans: BTreeMap<u32, PreparedHost>,
    prioritize_parent_scroll: bool,
    pub defer_sideways_startup: bool,
    pub prime_page_rows: bool,
    initial_rows: Cell<Option<InitialRows>>,
    disjoint_scrolls: HashSet<u32>,
    // Time of a vertical direction change, only at its original scroll offset.
    page_turns: BTreeMap<u32, f64>,
    // Kept only for moving, visible hosts while mounting awaits its first foreground grant.
    mount_origins: BTreeMap<u32, ScrollView>,
    // The last jumped-from viewport or a recently scrolled-out child strip.
    // Its rectangle suggests reuse. Current tile descriptors and submission
    // state decide whether any backing is actually eligible.
    return_regions: BTreeMap<u32, ReturnRegion>,
    nested_reserve: BTreeMap<u32, NestedReserve>,
}

struct NestedReserve {
    distance: f64,
    can_start: bool,
}

#[derive(Serialize)]
#[serde(crate = "pax_message::serde", rename_all = "camelCase")]
pub(crate) struct PreparedSummary {
    id: u32,
    // The browser only needs the visible intersection. Keep exact nonzero
    // content coordinates for tracing and for the layer plan cache key.
    #[serde(skip_serializing_if = "no_intersection")]
    visible: [f64; 4],
    #[serde(skip_serializing_if = "zero_rect")]
    required: [f64; 4],
    #[serde(skip_serializing_if = "zero_rect")]
    prepared: [f64; 4],
    #[serde(skip_serializing_if = "Option::is_none")]
    return_region: Option<[f64; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    disjoint_scroll: Option<bool>,
    horizon_ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    unavailable_reason: Option<&'static str>,
}

fn no_intersection(edges: &[f64; 4]) -> bool {
    !rect(*edges).has_area()
}

fn zero_rect(edges: &[f64; 4]) -> bool {
    *edges == [0.; 4]
}

impl PreparedTransaction {
    // Preparation quarantines malformed branches, including cycles. Keep
    // those hosts out of ancestry queries even before layout installation.
    fn lineage(&self, id: u32) -> impl Iterator<Item = u32> + '_ {
        let valid = self
            .plans
            .get(&id)
            .is_some_and(|p| p.unavailable_reason.is_none());
        std::iter::successors(valid.then_some(id), |i| self.hosts.get(i)?.geometry.parent)
            .take(self.hosts.len())
    }

    pub(crate) fn defer_nested_shrink(&self, id: u32, activity: &ScrollActivityTracker) -> bool {
        self.lineage(id)
            .skip(1)
            .any(|parent| activity.get(parent, self.now).direction != [0., 0.])
    }

    pub fn return_region(&self, id: u32) -> Option<CoverageRect> {
        self.return_regions.get(&id).map(|region| region.bounds)
    }

    fn single_cross_axis(
        &self,
        parent: &HostObservation,
        child: &PreparationHost,
        axis: usize,
    ) -> bool {
        let g = &child.geometry;
        let cross = 1 - axis;
        let aligned =
            |h: &HostObservation| h.projection.is_none() && h.basis[1] == 0. && h.basis[2] == 0.;
        aligned(parent)
            && aligned(g)
            && !self.disjoint_scrolls.contains(&parent.id)
            && !self.disjoint_scrolls.contains(&g.id)
            && child.content[axis] <= g.viewport[axis]
            && child.content[cross] > g.viewport[cross]
    }

    fn stationary_cross_axis(
        &self,
        parent: &HostObservation,
        child: &PreparationHost,
        axis: usize,
        activity: &ScrollActivityTracker,
    ) -> bool {
        self.single_cross_axis(parent, child, axis)
            && activity.get(child.geometry.id, self.now).direction == [0., 0.]
    }

    // A pane row stops counting against the iPad's optional allowance while
    // visible. If it's about to leave, its return reservation can immediately
    // evict a new page tile. Leave that temporary space unspent.
    fn defer_transient_page_starts(
        &self,
        result: &mut shared::SurfaceSchedule,
        candidates: &[SurfaceCandidate],
        input: &[Candidate],
        activity: &ScrollActivityTracker,
        limit: u64,
    ) {
        for slot in (0..result.admitted.len()).rev() {
            let i = result.admitted[slot];
            let tile = &candidates[i];
            // Match the shared policy's immediate reversal band.
            if !(tile.coverage == Coverage::ForwardReserve
                || (tile.coverage == Coverage::ReversalNear && tile.distance > 0.25))
                || tile.retained
                || tile.ready
                || input[i].displayed
            {
                continue;
            }
            let Some(page) = input[i].owner else { continue };
            let root = &self.hosts[&page];
            if root.geometry.parent.is_some()
                || root.content[0] > root.geometry.viewport[0]
                || activity.get(page, self.now).direction != [0., 0.]
            {
                continue;
            }
            let spare = limit.saturating_sub(result.optional_pixels);
            let leaving = result.admitted.iter().any(|&j| {
                let row = &input[j];
                if candidates[j].coverage != Coverage::Visible
                    || !row.retained
                    || row.pixels <= spare
                    || row.pixels > limit
                {
                    return false;
                }
                let Some(id) = row.owner else { return false };
                let pane = &self.hosts[&id];
                let g = &pane.geometry;
                let view = self.plans[&id].required;
                if g.parent != Some(page)
                    || !self.single_cross_axis(&root.geometry, pane, 0)
                    || row.rect[0] > view.left
                    || row.rect[2] < view.right
                {
                    return false;
                }
                let motion = activity.get(id, self.now);
                let offset = g.offset[1] - pane.content_origin[1];
                let (distance, remaining) = if motion.direction[1] > 0. {
                    (
                        row.rect[3] - view.top,
                        pane.content[1] - g.viewport[1] - offset,
                    )
                } else if motion.direction[1] < 0. {
                    (view.bottom - row.rect[1], offset)
                } else {
                    return false;
                };
                distance > 0. && distance <= remaining.min(motion.speed[1] * self.policy.horizon_ms)
            });
            if leaving {
                result.admitted.remove(slot);
                result
                    .denied
                    .push((i, shared::DenialReason::OptionalPixels));
                result.optional_pixels -= tile.backing_pixels;
                result.backing_pixels -= tile.backing_pixels;
            }
        }
    }

    // A simultaneous pan keeps normal deadline order. The phone can
    // redirect its reservation during the page velocity tail. Tablets only
    // cede another branch's return once that tail has expired.
    fn sideways_lead(
        &self,
        child: &PreparationHost,
        cell: CoverageRect,
        activity: &ScrollActivityTracker,
        phone: bool,
    ) -> bool {
        const RECENT_MS: f64 = 1000. / 30.;
        let g = &child.geometry;
        let Some(id) = g.parent else { return false };
        let parent = &self.hosts[&id].geometry;
        let required = self.plans[&g.id].required;
        let page_motion = activity.get(id, self.now).direction;
        let dx = if phone {
            if page_motion[1] == 0.
                || activity.recent(id, self.now, RECENT_MS).direction != [0., 0.]
            {
                return false;
            }
            activity.recent(g.id, self.now, RECENT_MS).direction[0]
        } else {
            if page_motion != [0., 0.] {
                return false;
            }
            activity.get(g.id, self.now).direction[0]
        };
        parent.parent.is_none()
            && self.single_cross_axis(parent, child, 1)
            && required.has_area()
            && cell.top < required.bottom
            && cell.bottom > required.top
            && ((dx > 0. && cell.left >= required.right)
                || (dx < 0. && cell.right <= required.left))
    }

    // At a content edge the stationary plan normally lends the unused reach
    // to the other side. A moving parent can defer that extra reach. During
    // startup, a fast sweep can also outrun mounting along the parent's axis.
    fn beyond_cross_axis_margin(
        &self,
        child: &PreparationHost,
        cell: CoverageRect,
        activity: &ScrollActivityTracker,
    ) -> bool {
        let g = &child.geometry;
        let Some(id) = g.parent else { return false };
        let parent = &self.hosts[&id];
        let p = &parent.geometry;
        let scroll = activity.get(id, self.now);
        let motion = scroll.direction;
        let axis = match motion {
            [0., y] if y != 0. => 1,
            [x, 0.] if x != 0. => 0,
            _ => return false,
        };
        let cross = 1 - axis;
        if !self.stationary_cross_axis(p, child, axis, activity) {
            return false;
        }
        let position = p.offset[axis] - parent.content_origin[axis];
        if (motion[axis] > 0. && position + p.viewport[axis] >= parent.content[axis])
            || (motion[axis] < 0. && position <= 0.)
        {
            return false;
        }
        let margin = if self.defer_sideways_startup
            && scroll.speed[axis] * self.policy.horizon_ms >= p.viewport[axis]
        {
            0.
        } else {
            self.policy.safety_viewports * g.viewport[cross]
        };
        let start = g.offset[cross];
        let (lo, hi) = if cross == 0 {
            (cell.left, cell.right)
        } else {
            (cell.top, cell.bottom)
        };
        hi <= start - margin || lo >= start + g.viewport[cross] + margin
    }

    // A full-height horizontal strip can cost a viewport of backing per tile.
    // A long startup queue can push even a brief scroll's predicted reach
    // several screens ahead. Bound cold starts even when latency is high.
    fn defer_distant_strip(
        &self,
        child: &PreparationHost,
        activity: &ScrollActivityTracker,
    ) -> bool {
        let g = &child.geometry;
        let Some(id) = g.parent else { return false };
        let p = &self.hosts[&id].geometry;
        let height = p.bounds.bottom - p.bounds.top;
        let scroll = activity.get(id, self.now);
        // After motion expires the reserve still knows which side was ahead.
        // Only live motion can extend the distance for a new tile.
        let travel = if scroll.direction[1] == 0. {
            0.
        } else {
            scroll.speed[1]
                * p.basis[3].abs()
                * surface_preparation::PreparationPolicy::default().horizon_ms
        };
        // A short pause before another flick can leave too little time to
        // prepare both halves of a strip. Allow one extra screen only ahead
        // of recent page motion. Never extrapolate a paused velocity.
        let recent = activity.recent(id, self.now, self.policy.reserve_tail_ms);
        let direction = recent.direction[1] * p.basis[3];
        let ahead = (direction > 0. && g.bounds.top > p.bounds.bottom)
            || (direction < 0. && g.bounds.bottom < p.bounds.top);
        let screens = if ahead { 3. } else { 2. };
        let reach = (screens * self.policy.safety_viewports * height).max(travel);
        p.parent.is_none()
            && self.stationary_cross_axis(p, child, 1, activity)
            && g.bounds.bottom - g.bounds.top >= height
            && (g.bounds.top > p.bounds.bottom + reach || g.bounds.bottom < p.bounds.top - reach)
            && scroll.direction[0] == 0.
    }

    // A small drift can open the entire forward reserve on a marquee.
    // While normal safety coverage spans its predicted travel, don't start
    // additional full-height tiles merely because we know its direction.
    fn defer_strip_reserve(
        &self,
        child: &PreparationHost,
        cell: CoverageRect,
        activity: &ScrollActivityTracker,
    ) -> bool {
        let g = &child.geometry;
        let Some(id) = g.parent else { return false };
        let parent = &self.hosts[&id].geometry;
        let required = self.plans[&g.id].required;
        let motion = activity.get(g.id, self.now);
        parent.parent.is_none()
            && self.single_cross_axis(parent, child, 1)
            && g.bounds.bottom - g.bounds.top >= parent.bounds.bottom - parent.bounds.top
            && required.has_area()
            // A moving page may reveal more of a wide, clipped strip
            // without any movement in the strip itself.
            && (cell.right <= g.offset[0] || cell.left >= g.offset[0] + g.viewport[0])
            && (motion.direction[0] == 0.
                || motion.speed[0] * self.policy.horizon_ms
                    < self.policy.safety_viewports * g.viewport[0])
    }

    // A sideways turn can expose a neighbor on a visible strip long before
    // the page reaches the end of an extended preparation sweep. Reassign
    // only the optional first draw. Admission and required coverage stand.
    fn exposed_strip_neighbor(
        &self,
        page: u32,
        admitted: &[usize],
        candidates: &[SurfaceCandidate],
        observations: &[Candidate],
        activity: &ScrollActivityTracker,
    ) -> Option<usize> {
        let parent = &self.hosts[&page].geometry;
        if !self.prioritize_parent_scroll
            || parent.parent.is_some()
            || activity.get(page, self.now).direction[0] != 0.
        {
            return None;
        }
        admitted.iter().copied().find(|&i| {
            let c = &candidates[i];
            c.coverage == Coverage::StationaryNear
                && c.distance <= 0.5
                && !c.ready
                && !observations[i].displayed
                && observations[i].owner.is_some_and(|id| {
                    let child = &self.hosts[&id];
                    let required = self.plans[&id].required;
                    let cell = rect(observations[i].rect);
                    child.geometry.parent == Some(page)
                        && required.has_area()
                        // A sideways turn cannot expose another vertical band
                        // of a shelf that is taller than the page viewport.
                        && cell.top < required.bottom
                        && cell.bottom > required.top
                        && (cell.right <= required.left || cell.left >= required.right)
                        && self.stationary_cross_axis(parent, child, 1, activity)
                })
        })
    }

    // A standing pane can move vertically before the outer page reaches
    // its predicted destination. Order the pane's own tiles and the strips
    // it would uncover together. Sideways neighbors need a separate gesture.
    fn nested_pane_lead(
        &self,
        selected: usize,
        admitted: &[usize],
        candidates: &[SurfaceCandidate],
        input: &[Candidate],
        activity: &ScrollActivityTracker,
    ) -> Option<usize> {
        if !self.prioritize_parent_scroll {
            return None;
        }
        let id = input[selected].owner?;
        let root = self.lineage(id).last()?;
        if candidates[selected].coverage == Coverage::MovingAhead {
            if id != root {
                // A pane and its stationary shelf can have different spatial
                // priorities even though the same gesture exposes both. Only
                // the pane's own earlier arrival can go before that shelf.
                let child = &self.hosts[&id];
                let pane = &self.hosts[&child.geometry.parent?];
                let p = &pane.geometry;
                let motion = activity.get(p.id, self.now).direction;
                if p.parent.is_none()
                    || pane.content[0] > p.viewport[0]
                    || motion[1] == 0.
                    || motion[0] != 0.
                    || !self.plans[&p.id].visible.has_area()
                    || !self.stationary_cross_axis(p, child, 1, activity)
                {
                    return None;
                }
                return admitted
                    .iter()
                    .copied()
                    .filter(|&i| {
                        let c = &candidates[i];
                        input[i].owner == Some(p.id)
                            && !input[i].displayed
                            && !c.ready
                            && c.coverage == Coverage::MovingAhead
                            && c.distance < candidates[selected].distance
                    })
                    .min_by(|&a, &b| candidates[a].distance.total_cmp(&candidates[b].distance));
            }
            if candidates[selected].distance
                <= surface_preparation::PreparationPolicy::default().horizon_ms / 2.
            {
                return None;
            }
        }
        admitted
            .iter()
            .copied()
            .filter(|&i| {
                let tile = &candidates[i];
                if tile.coverage != Coverage::StationaryNear || tile.ready || input[i].displayed {
                    return false;
                }
                let Some(id) = input[i].owner else {
                    return false;
                };
                let host = &self.hosts[&id];
                let g = &host.geometry;
                let Some(parent) = g.parent else { return false };
                let pane = if host.content[1] > g.viewport[1] {
                    host
                } else {
                    let pane = &self.hosts[&parent];
                    if !self.stationary_cross_axis(&pane.geometry, host, 1, activity) {
                        return false;
                    }
                    pane
                };
                let p = &pane.geometry;
                let visible = self.plans[&p.id].visible;
                if p.parent.is_none()
                    || pane.content[1] <= p.viewport[1]
                    || pane.content[0] > p.viewport[0]
                    || p.projection.is_some()
                    || p.basis[1] != 0.
                    || p.basis[2] != 0.
                    || !visible.has_area()
                    || self.disjoint_scrolls.contains(&p.id)
                    || activity.get(p.id, self.now).direction != [0., 0.]
                    || self.lineage(p.id).last() != Some(root)
                {
                    return false;
                }
                let cell = shared::project_surface(rect(input[i].rect), g);
                let (left, right) = if p.id == id {
                    (cell.left, cell.right)
                } else {
                    (cell.left.max(g.bounds.left), cell.right.min(g.bounds.right))
                };
                left.max(visible.left) < right.min(visible.right)
                    && (cell.top >= visible.bottom || cell.bottom <= visible.top)
            })
            .min_by(|&a, &b| candidates[a].distance.total_cmp(&candidates[b].distance))
    }

    // The moving page can expose a whole horizontal strip at once. Only the
    // columns under its stationary aperture can be needed on that crossing.
    fn approaching_strip(
        &self,
        observation: &Candidate,
        activity: &ScrollActivityTracker,
    ) -> Option<u32> {
        self.crossing_strip(observation, activity, false)
            .map(|(id, _)| id)
            .filter(|id| self.hosts[id].geometry.parent.is_none())
    }

    fn crossing_strip(
        &self,
        observation: &Candidate,
        activity: &ScrollActivityTracker,
        trailing: bool,
    ) -> Option<(u32, CoverageRect)> {
        let child = &self.hosts[&observation.owner?];
        let g = &child.geometry;
        let page = &self.hosts[&g.parent?].geometry;
        let [x, y] = activity.get(page.id, self.now).direction;
        // Direction is local to the page. The clipped aperture is in the
        // viewport, where a reflected scroll axis reverses the approach.
        let y = y * page.basis[3] * if trailing { -1. } else { 1. };
        let cell = rect(observation.rect);
        // Use the same aperture as trajectory prediction. A scrollbar
        // clipped by an intermediate Frame can cross the page before any
        // of its content and must not retire the columns at that instant.
        let clip = child.intermediate_clip.unwrap_or(g.bounds);
        let top = g.bounds.top.max(clip.top);
        let bottom = g.bounds.bottom.min(clip.bottom);
        let visible = self.plans[&page.id].visible;
        (self.stationary_cross_axis(page, child, 1, activity)
            && !self.plans[&g.id].required.has_area()
            && x == 0.
            && bottom > top
            && visible.has_area()
            && ((y > 0. && top >= visible.bottom) || (y < 0. && bottom <= visible.top))
            && cell.right > g.offset[0]
            && cell.left < g.offset[0] + g.viewport[0])
            .then_some((
                page.id,
                CoverageRect {
                    left: g.bounds.left.max(clip.left),
                    top,
                    right: g.bounds.right.min(clip.right),
                    bottom,
                },
            ))
    }

    // A moving pane can expose a strip and its own background on the same
    // step. Keep one submitted strip only after the normal loans have settled.
    fn keep_tablet_strip(
        &self,
        result: &mut shared::SurfaceSchedule,
        candidates: &[SurfaceCandidate],
        input: &[Candidate],
        activity: &ScrollActivityTracker,
        budget: SurfaceBudget,
    ) {
        let Some((slots, pixels)) = budget.borrowing_limit else {
            return;
        };
        if result.admitted.len() >= slots {
            return;
        }
        let borrowed = result.optional_pixels > budget.optional_pixels;
        let strip = |c: &Candidate, trailing| {
            let crossing = self.crossing_strip(c, activity, trailing)?;
            let g = &self.hosts[&c.owner?].geometry;
            let [x, y] = g.offset;
            (c.rect[0] <= x
                && c.rect[2] >= x + g.viewport[0]
                && c.rect[1] <= y
                && c.rect[3] >= y + g.viewport[1])
                .then_some(crossing)
        };
        for (pos, &(i, reason)) in result.denied.iter().enumerate() {
            let next = &input[i];
            let total = result.optional_pixels.saturating_add(next.pixels);
            if reason != shared::DenialReason::OptionalPixels
                || candidates[i].coverage != Coverage::MovingAhead
                || !next.retained
                || !next.ready
                || next.pixels > pixels.saturating_sub(result.backing_pixels)
                || total > budget.optional_pixels.saturating_mul(2)
            {
                continue;
            }
            let Some((id, aperture)) = strip(next, false) else {
                continue;
            };
            let pane = &self.hosts[&id];
            let Some(page) = pane.geometry.parent else {
                continue;
            };
            let root = &self.hosts[&page].geometry;
            // A clipped pane can inherit a reversal rank from the outer
            // page even when the pane cannot scroll back to that tile.
            let visible = self.plans[&id].visible;
            if root.parent.is_some()
                || !self.single_cross_axis(root, pane, 0)
                || activity.get(page, self.now).direction != [0., 0.]
                || visible.top > pane.geometry.bounds.top
                || visible.bottom < pane.geometry.bounds.bottom
            {
                continue;
            }
            let view = self.plans[&id].required;
            let down = activity.get(id, self.now).direction[1] > 0.;
            let mut paired_row = false;
            let mut row_credit = 0;
            let mut strip_credit = 0;
            for &j in &result.admitted {
                let c = &input[j];
                let rank = &candidates[j];
                // Another pane can have borrowed space on this frame. Only
                // pair the strip with its own pane's prepared crossing.
                if c.owner == Some(id) {
                    if rank.coverage == Coverage::Visible && !c.retained {
                        paired_row = false;
                        break;
                    }
                    // The row under the entering shelf can still be visible.
                    // In that case keep the strip only without another loan.
                    paired_row |= rank.coverage == Coverage::MovingAhead
                        || (!borrowed
                            && rank.coverage == Coverage::Visible
                            && c.ready
                            && shared::project_surface(rect(c.rect), &pane.geometry)
                                .intersects(aperture));
                }
                if rank.coverage != Coverage::ReversalNear
                    || rank.distance > 0.25
                    || !c.retained
                    || !c.ready
                {
                    continue;
                }
                if c.owner == Some(id)
                    && ((down && c.rect[3] <= view.top) || (!down && c.rect[1] >= view.bottom))
                {
                    row_credit = row_credit.max(c.pixels);
                } else if strip(c, true).is_some_and(|(owner, _)| owner == id) {
                    strip_credit = strip_credit.max(c.pixels);
                }
            }
            // The departing strip can cover the first loan by itself.
            // Extending a loan also needs a retained row in this pane.
            if paired_row
                && (!borrowed || row_credit > 0)
                && strip_credit > 0
                && total.saturating_sub(budget.optional_pixels) <= row_credit + strip_credit
            {
                result.denied.remove(pos);
                result.admitted.push(i);
                result.optional_pixels = total;
                result.backing_pixels += next.pixels;
                break;
            }
        }
    }

    // Keep the shared reserve for visible demand.
    // One strip can keep two columns, starting the second only after the
    // first has submitted. Reconsider pending leases before new allocations.
    fn fund_phone_strip(
        &self,
        result: &mut shared::SurfaceSchedule,
        candidates: &[SurfaceCandidate],
        input: &[Candidate],
        activity: &ScrollActivityTracker,
        available: SurfaceBudget,
    ) -> Option<(usize, u32)> {
        // The ordinary incoming slot may already belong to this strip.
        let mut owner = None;
        let mut columns = 0;
        for &i in &result.admitted {
            let c = &candidates[i];
            if c.coverage == Coverage::Visible
                || self.approaching_strip(&input[i], activity).is_none()
            {
                continue;
            }
            if !c.ready || columns != 0 {
                return None;
            }
            owner = input[i].owner;
            columns += 1;
        }
        for _ in columns..2 {
            let (pos, i, page) = result
                .denied
                .iter()
                .enumerate()
                .filter_map(|(pos, &(i, reason))| {
                    let c = &candidates[i];
                    let keep = c.retained
                        && matches!(
                            c.coverage,
                            Coverage::StationaryNear
                                | Coverage::ForwardReserve
                                | Coverage::FartherPreparation
                        );
                    if reason != shared::DenialReason::OptionalPixels
                        || !(c.coverage == Coverage::MovingAhead || keep)
                        || (owner.is_some() && input[i].owner != owner)
                    {
                        return None;
                    }
                    Some((pos, i, self.approaching_strip(&input[i], activity)?))
                })
                .min_by(|&(_, a, _), &(_, b, _)| {
                    // Only MovingAhead has a deadline in milliseconds.
                    candidates[a]
                        .coverage
                        .cmp(&candidates[b].coverage)
                        .then(candidates[b].retained.cmp(&candidates[a].retained))
                        .then(candidates[a].distance.total_cmp(&candidates[b].distance))
                })?;
            if !Self::fund_phone_cell(result, candidates, available, pos, i) {
                // Both columns can enter at once. Avoid evicting a complete
                // pair just to allocate a fresh speculative return tile.
                if owner.is_some()
                    && candidates[i].coverage == Coverage::MovingAhead
                    && candidates[i].ready
                    && candidates[i].retained
                {
                    Self::keep_phone_column(result, candidates, input, available, pos, i);
                }
                break;
            }
            if !candidates[i].ready {
                return (candidates[i].coverage == Coverage::MovingAhead && !input[i].displayed)
                    .then_some((i, page));
            }
            owner = input[i].owner;
        }
        None
    }

    fn keep_phone_column(
        result: &mut shared::SurfaceSchedule,
        candidates: &[SurfaceCandidate],
        input: &[Candidate],
        available: SurfaceBudget,
        pos: usize,
        i: usize,
    ) {
        let Some((slots, pixels)) = available.borrowing_limit else {
            return;
        };
        let cost = candidates[i].backing_pixels;
        if result.admitted.len() > slots || cost == 0 || cost > MOBILE_TILE_PIXELS {
            return;
        }
        // An existing lease may already be drawing. Leave it and any
        // reusable front intact, even if it has no submission yet.
        let Some(slot) = result.admitted.iter().rposition(|&j| {
            let c = &candidates[j];
            c.coverage == Coverage::ReversalNear
                && !c.retained
                && !c.ready
                && !input[j].displayed
                && cost <= pixels.saturating_sub(result.backing_pixels - c.backing_pixels)
                && cost
                    <= available
                        .optional_pixels
                        .saturating_sub(result.optional_pixels - c.backing_pixels)
        }) else {
            return;
        };
        let saved = candidates[result.admitted[slot]].backing_pixels;
        std::mem::swap(&mut result.denied[pos].0, &mut result.admitted[slot]);
        result.backing_pixels = result.backing_pixels - saved + cost;
        result.optional_pixels = result.optional_pixels - saved + cost;
    }

    pub(crate) fn moving_shelf_lead(
        &self,
        owner: u32,
        bounds: [f64; 4],
        activity: &ScrollActivityTracker,
    ) -> bool {
        self.hosts
            .get(&owner)
            .is_some_and(|host| self.sideways_lead(host, rect(bounds), activity, false))
    }

    // An ancestor's last direction can also give a shelf cell a reverse
    // rank. Only prefer whole columns behind the current horizontal swipe.
    fn shelf_return(&self, input: &Candidate, activity: &ScrollActivityTracker) -> bool {
        let Some(id) = input.owner else { return false };
        let shelf = &self.hosts[&id];
        let Some(page) = shelf.geometry.parent else {
            return false;
        };
        let parent = &self.hosts[&page].geometry;
        let required = self.plans[&id].required;
        let dx = activity.recent(id, self.now, 1000. / 30.).direction[0];
        let cell = rect(input.rect);
        parent.parent.is_none()
            && self.single_cross_axis(parent, shelf, 1)
            && required.has_area()
            && activity.get(page, self.now).direction == [0., 0.]
            && cell.top <= shelf.content_origin[1]
            && cell.bottom >= shelf.content_origin[1] + shelf.content[1]
            && ((dx > 0. && cell.right <= required.left)
                || (dx < 0. && cell.left >= required.right))
    }

    fn slow_shelf_can_draw(
        result: &shared::SurfaceSchedule,
        candidates: &[SurfaceCandidate],
    ) -> bool {
        result.admitted.iter().all(|&i| candidates[i].ready)
            && !candidates
                .iter()
                .any(|c| c.coverage == Coverage::MovingAhead)
    }

    // At slow speeds the next column can be beyond the prediction horizon.
    // Keep the ordinary grants and only start new work during actual motion.
    fn extend_slow_shelf(
        &self,
        result: &mut shared::SurfaceSchedule,
        candidates: &[SurfaceCandidate],
        input: &[Candidate],
        activity: &ScrollActivityTracker,
        available: SurfaceBudget,
    ) {
        if !Self::slow_shelf_can_draw(result, candidates) {
            return;
        }
        let next = result
            .denied
            .iter()
            .enumerate()
            .filter_map(|(pos, &(i, reason))| {
                let c = &candidates[i];
                let owner = input[i].owner?;
                let host = &self.hosts[&owner];
                let cell = rect(input[i].rect);
                (reason == shared::DenialReason::OptionalPixels
                    && c.coverage == Coverage::StationaryNear
                    && (c.retained
                        || activity.recent(owner, self.now, 1000. / 30.).direction[0] != 0.)
                    && self.sideways_lead(host, cell, activity, false)
                    && cell.top <= host.content_origin[1]
                    && cell.bottom >= host.content_origin[1] + host.content[1]
                    && !result.admitted.iter().any(|&j| {
                        input[j].owner == Some(owner) && candidates[j].coverage != Coverage::Visible
                    }))
                .then_some((pos, i))
            })
            .min_by(|&(_, a), &(_, b)| candidates[a].distance.total_cmp(&candidates[b].distance));
        if let Some((pos, i)) = next {
            Self::fund_phone_cell(result, candidates, available, pos, i);
        }
    }

    // A stationary pane can take the ordinary slot just as a page crosses
    // a row boundary. Preserve the adjacent row if it has already submitted.
    // A cold row must still compete for preparation in the ordinary order.
    fn keep_phone_page_row(
        &self,
        result: &mut shared::SurfaceSchedule,
        candidates: &[SurfaceCandidate],
        input: &[Candidate],
        activity: &ScrollActivityTracker,
        available: SurfaceBudget,
        coverage: Coverage,
    ) {
        let Some(&lead) = result
            .admitted
            .iter()
            .find(|&&i| candidates[i].coverage == coverage)
        else {
            return;
        };
        let Some(child) = input[lead].owner else {
            return;
        };
        let Some(page) = self.hosts[&child].geometry.parent else {
            return;
        };
        let host = &self.hosts[&page];
        let g = &host.geometry;
        if activity.get(child, self.now).direction != [0., 0.]
            || g.parent.is_some()
            || g.projection.is_some()
            || host.content[0] > g.viewport[0]
            || host.content[1] <= g.viewport[1]
            || self.disjoint_scrolls.contains(&page)
        {
            return;
        }
        if coverage == Coverage::ReversalNear {
            // At either page end an exiting pane can take the return slot.
            // A visible shelf's own sideways history does not qualify.
            let y = g.offset[1] - host.content_origin[1];
            if !input[lead].retained
                || !input[lead].ready
                || self.plans[&child].required.has_area()
                || (y > 0. && y + g.viewport[1] < host.content[1])
            {
                return;
            }
        }
        let x = host.content_origin[0];
        let horizon = surface_preparation::PreparationPolicy::default().horizon_ms;
        let full = |row: &Candidate| {
            row.owner == Some(page) && row.rect[0] <= x && row.rect[2] >= x + host.content[0]
        };
        let next = result.denied.iter().enumerate().find(|&(_, &(i, reason))| {
            let row = &input[i];
            reason == shared::DenialReason::OptionalPixels
                && candidates[i].coverage == coverage
                && (coverage == Coverage::ReversalNear || candidates[i].distance <= horizon)
                && row.retained
                && row.ready
                && row.layer_id.is_some()
                && full(row)
                && result.admitted.iter().any(|&j| {
                    let visible = &input[j];
                    candidates[j].coverage == Coverage::Visible
                        && visible.layer_id == row.layer_id
                        && full(visible)
                        && (row.rect[3] == visible.rect[1] || row.rect[1] == visible.rect[3])
                })
        });
        if let Some((pos, &(i, _))) = next {
            Self::fund_phone_cell(result, candidates, available, pos, i);
        }
    }

    // Once the nearest row or column has submitted, its next neighbor can
    // use spare pixels. A return must already have a complete image.
    fn extend_phone_run(
        &self,
        result: &mut shared::SurfaceSchedule,
        candidates: &[SurfaceCandidate],
        input: &[Candidate],
        activity: &ScrollActivityTracker,
        available: SurfaceBudget,
    ) {
        let mut leads = result.admitted.iter().copied().filter(|&i| {
            let c = &candidates[i];
            matches!(c.coverage, Coverage::MovingAhead | Coverage::ReversalNear)
                && input[i].owner.is_some_and(|id| {
                    let host = &self.hosts[&id];
                    if host.geometry.parent.is_some() {
                        // Only a shelf moving on a stationary page gets extra
                        // space. During a handoff keep its ordinary slot.
                        return match c.coverage {
                            Coverage::MovingAhead => {
                                self.sideways_lead(host, rect(input[i].rect), activity, false)
                            }
                            _ => c.retained && c.ready && self.shelf_return(&input[i], activity),
                        };
                    }
                    host.content[0] <= host.geometry.viewport[0]
                        && host.content[1] > host.geometry.viewport[1]
                        && activity.get(id, self.now).direction[1] != 0.
                })
        });
        let Some(lead) = leads.next() else {
            self.extend_slow_shelf(result, candidates, input, activity, available);
            return;
        };
        let (Some(layer), Some(owner)) = (input[lead].layer_id, input[lead].owner) else {
            return;
        };
        if leads.next().is_some() {
            return;
        }
        let host = &self.hosts[&owner];
        let shelf = host.geometry.parent.is_some();
        let mut sharing_strip = false;
        if shelf {
            let other_pixels = result
                .optional_pixels
                .saturating_sub(candidates[lead].backing_pixels);
            // Small, already drawn controls can share the strip allowance
            // without evicting the last column. Don't start a second lead
            // or compete with pending work in another scroller.
            for &i in &result.admitted {
                let c = &candidates[i];
                if i == lead || c.coverage == Coverage::Visible {
                    continue;
                }
                if input[i].owner == Some(owner)
                    || !c.ready
                    || !c.retained
                    || other_pixels > PHONE_STRIP_PIXELS
                {
                    return;
                }
                sharing_strip = true;
            }
        }
        // A single column of a split page doesn't complete the row.
        let cross = usize::from(shelf);
        let start = host.content_origin[cross];
        let end = start + host.content[cross];
        let spans = |i: usize| {
            input[i].layer_id == Some(layer)
                && input[i].rect[cross] <= start
                && input[i].rect[cross + 2] >= end
        };
        if !spans(lead) {
            return;
        }
        // A small movement can put the return in the ordinary slot and the
        // next column beyond the horizon. Apply the same idle-work check as
        // a slow shelf without a return. shelf_return verified recent motion.
        let returning = shelf && candidates[lead].coverage == Coverage::ReversalNear;
        let start_neighbor = returning && Self::slow_shelf_can_draw(result, candidates);
        let horizon = surface_preparation::PreparationPolicy::default().horizon_ms;
        let mut fund_nearest = |band| {
            let nearest = result
                .denied
                .iter()
                .enumerate()
                .filter_map(|(pos, &(i, reason))| {
                    let c = &candidates[i];
                    (reason == shared::DenialReason::OptionalPixels
                        && input[i].owner == Some(owner)
                        && c.coverage == band
                        && spans(i)
                        && match band {
                            Coverage::MovingAhead if shelf => {
                                c.distance > candidates[lead].distance && c.distance <= horizon / 2.
                            }
                            Coverage::MovingAhead => c.distance <= horizon,
                            Coverage::StationaryNear => {
                                (c.retained || start_neighbor)
                                    && self.sideways_lead(
                                        host,
                                        rect(input[i].rect),
                                        activity,
                                        false,
                                    )
                            }
                            _ => c.retained && c.ready,
                        })
                    .then_some((pos, i))
                })
                .min_by(|&(_, a), &(_, b)| {
                    candidates[a].distance.total_cmp(&candidates[b].distance)
                });
            nearest.is_some_and(|(pos, i)| {
                Self::fund_phone_cell(result, candidates, available, pos, i)
            })
        };
        // A short turn can straddle two observations. Use the one neighbor
        // slot for the already submitted row just behind us until the page
        // actually moves again. Never fund a new surface on this path.
        if !shelf
            && candidates[lead].coverage == Coverage::MovingAhead
            && self.page_turns.contains_key(&owner)
            && fund_nearest(Coverage::ReversalNear)
        {
            return;
        }
        if returning {
            fund_nearest(Coverage::StationaryNear);
        } else {
            if candidates[lead].ready && !sharing_strip {
                fund_nearest(candidates[lead].coverage);
            }
            if shelf {
                fund_nearest(Coverage::ReversalNear);
            }
        }
    }

    // A vertical flick can land on a stationary horizontal scroller with
    // a ready page lead. Use spare capacity for its nearest side only
    // after both the visible content and that lead have submitted.
    fn fund_landed_shelf(
        &self,
        result: &mut shared::SurfaceSchedule,
        candidates: &[SurfaceCandidate],
        input: &[Candidate],
        activity: &ScrollActivityTracker,
        available: SurfaceBudget,
    ) {
        if result.admitted.iter().any(|&i| !candidates[i].ready) {
            return;
        }
        let Some((page, moving)) = result.admitted.iter().find_map(|&i| {
            let id = input[i].owner?;
            match candidates[i].coverage {
                Coverage::MovingAhead => Some((id, true)),
                Coverage::StationaryNear => Some((id, false)),
                _ => None,
            }
        }) else {
            return;
        };
        let parent = &self.hosts[&page].geometry;
        if parent.parent.is_some()
            || activity.recent(page, self.now, 1000. / 30.).direction != [0., 0.]
        {
            return;
        }
        let next = result
            .denied
            .iter()
            .enumerate()
            .filter_map(|(pos, &(i, reason))| {
                let c = &candidates[i];
                let owner = input[i].owner?;
                let shelf = &self.hosts[&owner];
                let g = &shelf.geometry;
                let view = self.plans[&owner].required;
                let cell = rect(input[i].rect);
                (reason == shared::DenialReason::OptionalPixels
                    && c.coverage == Coverage::StationaryNear
                    // A stationary sample must not evict the column between
                    // the page settling and the first sideways movement.
                    && (moving || (c.retained && c.ready))
                    && g.parent == Some(page)
                    && self.stationary_cross_axis(parent, shelf, 1, activity)
                    && view.has_area()
                    // The page must expose the shelf. Its own scrollbar
                    // can still clip the bottom of each full-height tile.
                    && self.plans[&page].visible.top <= g.bounds.top
                    && self.plans[&page].visible.bottom >= g.bounds.bottom
                    && cell.top <= shelf.content_origin[1]
                    && cell.bottom >= shelf.content_origin[1] + shelf.content[1]
                    && (cell.right <= view.left || cell.left >= view.right)
                    && !result.admitted.iter().any(|&j| {
                        input[j].owner == Some(owner) && candidates[j].coverage != Coverage::Visible
                    }))
                .then_some((pos, i))
            })
            .min_by(|&(_, a), &(_, b)| candidates[a].distance.total_cmp(&candidates[b].distance));
        if let Some((pos, i)) = next {
            Self::fund_phone_cell(result, candidates, available, pos, i);
        }
    }

    // The first gesture can reach a row and a nested scroller at once.
    // Start consecutive full-width rows one at a time behind the loader.
    // Through the fade and the first screen of travel, keep completed rows
    // only with space left after normal admission, including crossing strips.
    fn fund_initial_page_rows(
        &self,
        result: &mut shared::SurfaceSchedule,
        candidates: &[SurfaceCandidate],
        input: &[Candidate],
        available: SurfaceBudget,
    ) {
        let saved = self.initial_rows.get();
        if !self.prime_page_rows && saved.is_none() {
            return;
        }
        let Some(&lead) = result.admitted.iter().find(|&&i| {
            matches!(
                candidates[i].coverage,
                Coverage::StationaryNear | Coverage::MovingAhead
            ) && candidates[i].ready
        }) else {
            return;
        };
        let (Some(owner), Some(layer)) = (input[lead].owner, input[lead].layer_id) else {
            return;
        };
        let host = &self.hosts[&owner];
        let page = &host.geometry;
        let [x, y] = host.content_origin;
        let offset = page.offset[1] - y;
        if page.parent.is_some()
            || page.projection.is_some()
            || host.content[0] > page.viewport[0]
            || host.content[1] <= page.viewport[1]
            || offset < 0.
            || offset >= page.viewport[1]
            || !self.plans[&owner].required.has_area()
            || !self.disjoint_scrolls.is_empty()
        {
            return;
        }
        let full_row = |c: &Candidate| {
            c.owner == Some(owner)
                && c.layer_id == Some(layer)
                && c.rect[0] <= x
                && c.rect[2] >= x + host.content[0]
        };
        if !full_row(&input[lead]) {
            return;
        }
        let start = self.prime_page_rows
            && offset == 0.
            && result.admitted.iter().all(|&i| candidates[i].ready);
        let mut edge = input[lead].rect[3];
        for _ in 0..2 {
            // Ordinary forward preparation may have taken over the first
            // of the two rows. It still connects the lead to the second.
            if let Some(&i) = result
                .admitted
                .iter()
                .find(|&&i| full_row(&input[i]) && input[i].rect[1] == edge && candidates[i].ready)
            {
                edge = input[i].rect[3];
                continue;
            }
            let Some((pos, &(i, _))) =
                result.denied.iter().enumerate().find(|&(_, &(i, reason))| {
                    reason == shared::DenialReason::OptionalPixels
                        && full_row(&input[i])
                        && input[i].rect[1] == edge
                        && matches!(
                            candidates[i].coverage,
                            Coverage::StationaryNear | Coverage::MovingAhead
                        )
                        && (start
                            || (input[i].retained
                                && input[i].ready
                                && saved.is_some_and(|s| {
                                    s.owner == owner
                                        && s.layer == layer
                                        && input[i].rect[3] <= s.bottom
                                })))
                })
            else {
                break;
            };
            if !Self::fund_phone_cell(result, candidates, available, pos, i) {
                break;
            }
            edge = input[i].rect[3];
            if start {
                self.initial_rows.set(Some(InitialRows {
                    owner,
                    layer,
                    bottom: edge,
                }));
            }
            if !candidates[i].ready {
                break;
            }
        }
    }

    fn fund_phone_cell(
        result: &mut shared::SurfaceSchedule,
        candidates: &[SurfaceCandidate],
        available: SurfaceBudget,
        pos: usize,
        i: usize,
    ) -> bool {
        let Some((slots, pixels)) = available.borrowing_limit else {
            return false;
        };
        let cost = candidates[i].backing_pixels;
        if result.admitted.len() >= slots
            || cost == 0
            || cost > MOBILE_TILE_PIXELS
            || cost > pixels.saturating_sub(result.backing_pixels)
            || cost
                > available
                    .optional_pixels
                    .saturating_sub(result.optional_pixels)
        {
            return false;
        }
        result.denied.remove(pos);
        result.admitted.push(i);
        result.optional_pixels += cost;
        result.backing_pixels += cost;
        true
    }

    // A continuous scroll can take a nested host beyond normal retention
    // just before a reversal. Remember only its last exposed strip, for one
    // short interval from departure. Idle observations never renew it.
    fn overlap_return(&self, previous: &Self, id: u32) -> Option<ReturnRegion> {
        const OVERLAP_WINDOW_MS: f64 = 250.;
        let host = &self.hosts[&id];
        let parent = host.geometry.parent?;
        let required = previous.plans[&id].required;
        let region = if required.has_area() {
            if previous.hosts[&parent].geometry.offset == self.hosts[&parent].geometry.offset {
                return None;
            }
            ReturnRegion {
                bounds: required,
                left_at: self.now,
                kind: ReturnKind::Overlap,
            }
        } else {
            *previous.return_regions.get(&id).filter(|r| {
                r.kind == ReturnKind::Overlap && self.now - r.left_at <= OVERLAP_WINDOW_MS
            })?
        };

        // Only accept the translation explained by this parent's own
        // affine scroll. A layout, clip, or independent child scroll
        // invalidates the strip, even while the child is fully hidden.
        let old = &previous.hosts[&id];
        let before = &previous.hosts[&parent];
        let after = &self.hosts[&parent];
        let last = &previous.plans[&parent];
        let now = &self.plans[&parent];
        if !last.required.intersects(now.required)
            || last.visible != now.visible
            || !same_content_space(before, after)
            || before.geometry.bounds != after.geometry.bounds
            || before.intermediate_clip != after.intermediate_clip
            || before.geometry.basis != after.geometry.basis
            || before.geometry.projection.is_some()
            || after.geometry.projection.is_some()
            || old.geometry.offset != host.geometry.offset
            || old.geometry.basis != host.geometry.basis
            || old.geometry.projection.is_some()
            || host.geometry.projection.is_some()
        {
            return None;
        }
        let [a, b, c, d] = after.geometry.basis;
        let dx = before.geometry.offset[0] - after.geometry.offset[0];
        let dy = before.geometry.offset[1] - after.geometry.offset[1];
        let x = a * dx + c * dy;
        let y = b * dx + d * dy;
        let translated = |r: CoverageRect| CoverageRect {
            left: r.left + x,
            top: r.top + y,
            right: r.right + x,
            bottom: r.bottom + y,
        };
        (translated(old.geometry.bounds) == host.geometry.bounds
            && old.intermediate_clip.map(translated) == host.intermediate_clip)
            .then_some(region)
    }

    fn observe_scrolls(
        &mut self,
        previous: &Self,
        moved: HashSet<u32>,
        track_mount_exposure: bool,
        retain_overlap: bool,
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
                            kind: ReturnKind::LatestJump,
                        },
                    );
                }
                continue;
            }
            if let Some(mut region) = previous
                .return_regions
                .get(&id)
                .copied()
                .filter(|r| r.kind != ReturnKind::Overlap)
            {
                // Keep the most recent view while its submitted tiles fit. An
                // older nested view has only its original short return window.
                if new_jump {
                    region.kind = ReturnKind::EarlierJump;
                }
                if region.kind == ReturnKind::LatestJump
                    || self.now - region.left_at <= RETURN_WINDOW_MS
                {
                    self.return_regions.insert(id, region);
                    continue;
                }
            }
            if retain_overlap && !displaced && !plan.required.has_area() {
                if let Some(region) = self.overlap_return(previous, id) {
                    self.return_regions.insert(id, region);
                }
            }
        }
        self.disjoint_scrolls.extend(jumps);
    }

    // Let a slow approach prepare nested strips before the parent accelerates.
    // The parent keeps its normal range. Extra cells stay outside every ordinary
    // ranking path, including history, until we know the actual spare capacity.
    pub(crate) fn extend_nested_reserve(&mut self, activity: &ScrollActivityTracker) {
        if !self.prioritize_parent_scroll || self.policy.idle_forward_discovery {
            return;
        }
        const EXTRA_VIEWPORTS: f64 = 2.;
        for (&id, child) in &self.hosts {
            let Some(parent) = child.geometry.parent else {
                continue;
            };
            let g = &child.geometry;
            let plan = &self.plans[&id];
            if plan.unavailable_reason.is_some()
                || plan.prepared.has_area()
                || self.return_regions.contains_key(&id)
                || child.content[1] > g.viewport[1]
                || child.content[0] <= g.viewport[0]
                || self.disjoint_scrolls.contains(&id)
                || self.disjoint_scrolls.contains(&parent)
            {
                continue;
            }
            // A jump is reported only on its first observation. Its velocity
            // can outlive that event, even on an identical follow-up poll.
            if self
                .return_regions
                .get(&parent)
                .is_some_and(|region| self.now - region.left_at <= self.policy.horizon_ms)
            {
                continue;
            }
            let h = &self.hosts[&parent];
            let motion = activity.get(parent, self.now);
            let [x, y] = motion.direction;
            if h.geometry.parent.is_some()
                || x != 0.
                || y == 0.
                || activity.get(id, self.now).direction != [0., 0.]
            {
                continue;
            }
            let height = h.geometry.viewport[1];
            let travel = y * (self.policy.reserve_viewports + EXTRA_VIEWPORTS) * height;
            if let Some((rect, distance)) =
                self.plans[&parent].nested_vertical_sweep(h, child, travel)
            {
                let can_start = motion.speed[1] * self.policy.horizon_ms
                    <= EXTRA_VIEWPORTS * height
                    && !self.defer_distant_strip(child, activity);
                self.plans.get_mut(&id).unwrap().prepared = rect;
                self.nested_reserve.insert(
                    id,
                    NestedReserve {
                        distance,
                        can_start,
                    },
                );
            }
        }
    }

    fn fund_nested_reserve(
        &self,
        result: &mut shared::SurfaceSchedule,
        candidates: &mut [SurfaceCandidate],
        input: &[Candidate],
        resources: &Resources,
        budget: SurfaceBudget,
    ) {
        let Some((slots, pixels)) = budget.borrowing_limit else {
            return;
        };
        if self.nested_reserve.is_empty()
            || result.overloaded
            || result
                .denied
                .iter()
                .any(|(_, r)| *r != shared::DenialReason::OutsidePreparation)
        {
            return;
        }
        let mut may_assign = resources.unavailable_surfaces == 0
            && resources.unreleased_pixels == 0
            && result
                .admitted
                .iter()
                .all(|&i| candidates[i].ready && candidates[i].coverage != Coverage::ReadyReturn);
        let mut choices = Vec::new();
        for &(i, _) in &result.denied {
            let c = &input[i];
            let Some(id) = c.owner else { continue };
            let Some(reserve) = self.nested_reserve.get(&id) else {
                continue;
            };
            if !self.plans[&id].prepared.intersects(rect(c.rect))
                || (!c.retained && (!reserve.can_start || c.displayed || c.ready))
            {
                continue;
            }
            choices.push((i, reserve.distance));
        }
        // Keep matching leases first, including those waiting to initialize.
        // A pending assignment prevents a second cold assignment on the next poll.
        choices.sort_by(|&(a, da), &(b, db)| {
            candidates[b]
                .retained
                .cmp(&candidates[a].retained)
                .then(da.total_cmp(&db))
        });
        for (position, (i, distance)) in choices.into_iter().enumerate() {
            let c = &mut candidates[i];
            let cost = c.backing_pixels;
            // The next parent tile can consume a viewport in one step. Avoid
            // drawing several new strips only to evict them at that boundary.
            let margin = if position > 0 && !c.retained {
                resources.viewport_pixels
            } else {
                0
            };
            if (!c.retained && !may_assign)
                || cost == 0
                || result.admitted.len() >= slots
                || cost
                    > pixels
                        .saturating_sub(result.backing_pixels)
                        .saturating_sub(margin)
            {
                break;
            }
            if cost
                > budget
                    .optional_pixels
                    .saturating_sub(result.optional_pixels)
            {
                result.borrowed.push(i);
                result.borrowed_other_pixels += cost;
            }
            result.denied.retain(|(j, _)| i != *j);
            result.admitted.push(i);
            result.backing_pixels += cost;
            result.optional_pixels += cost;
            c.coverage = Coverage::FartherPreparation;
            c.distance = distance;
            may_assign &= c.retained && c.ready;
        }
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
    prioritize_parent_scroll: bool,
) -> Result<PreparedTransaction, &'static str> {
    if snapshot.version != 1
        || !snapshot.now.is_finite()
        || !snapshot.viewport.iter().all(|v| v.is_finite())
    {
        return Err("invalid preparation observation version/time/viewport");
    }
    let mut hosts = BTreeMap::new();
    let mut moved = HashSet::new();
    let mut page_turns = BTreeMap::new();
    for h in snapshot.hosts {
        let page = h.parent.is_none() && h.active;
        let previous_direction = page.then(|| activity.get(h.id, snapshot.now).direction[1]);
        activity.observe_viewport(h.id, h.observed, h.viewport, snapshot.now, &h.geometry);
        if previous
            .and_then(|p| p.hosts.get(&h.id))
            .is_some_and(|old| old.geometry.offset != h.offset)
        {
            moved.insert(h.id);
            if previous_direction
                .is_some_and(|dy| dy * activity.get(h.id, snapshot.now).direction[1] < 0.)
            {
                page_turns.insert(h.id, snapshot.now);
            }
        } else if page {
            // Bound the hold through stationary polls. Repeated polls must
            // not renew it if the gesture ended on this offset.
            const TURN_HOLD_MS: f64 = 50.;
            if let Some(&at) = previous.and_then(|p| p.page_turns.get(&h.id)) {
                if (0.0..=TURN_HOLD_MS).contains(&(snapshot.now - at)) {
                    page_turns.insert(h.id, at);
                }
            }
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
    // The loader lead is a one-way allowance, never a reason to prepare
    // again after a reversal, resize or replacement of the page.
    let initial_rows = previous.and_then(|prior| {
        let rows = prior.initial_rows.get()?;
        let old = prior.hosts.get(&rows.owner)?;
        let new = hosts.get(&rows.owner)?;
        (same_content_space(old, new)
            && plans[&rows.owner].required.has_area()
            && old.geometry.offset[1] <= new.geometry.offset[1]
            && new.geometry.offset[1] < new.content_origin[1] + new.geometry.viewport[1])
            .then_some(rows)
    });
    let mut prepared = PreparedTransaction {
        policy,
        prioritize_parent_scroll,
        defer_sideways_startup: false,
        prime_page_rows: false,
        initial_rows: Cell::new(initial_rows),
        demand: None,
        disjoint_scrolls: HashSet::new(),
        page_turns,
        mount_origins: BTreeMap::new(),
        return_regions: BTreeMap::new(),
        nested_reserve: BTreeMap::new(),
        now: snapshot.now,
        hosts,
        plans,
    };
    if let Some(prior) = previous {
        prepared.observe_scrolls(
            prior,
            moved,
            snapshot.track_mount_exposure,
            prioritize_parent_scroll,
        );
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
    #[serde(skip)]
    pub(crate) density_layers: HashSet<usize>,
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
    iphone_webgpu: bool,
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
    for h in snapshot.hosts.drain(..).filter(|_| snapshot.version == 1) {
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
    let mut overlap_returns = Vec::new();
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
                    let cell = rect(c.rect);
                    let submitted = c.retained && c.ready;
                    let has_pixels = submitted || c.displayed;
                    let returning = p
                        .return_regions
                        .get(&owner)
                        .filter(|r| r.bounds.intersects(cell));
                    // A rotated tile's projected bounds can touch the reverse
                    // sweep even though only the old strip enumerated the cell.
                    // Such a cell may keep pixels, never start cold work.
                    if returning.is_some_and(|r| r.kind == ReturnKind::Overlap)
                        && !plan.prepared.intersects(cell)
                    {
                        candidate.coverage = Coverage::OutsidePreparation;
                    } else {
                        let tile = shared::project_surface(cell, &host.geometry);
                        (candidate.coverage, candidate.distance) = plan.rank(tile, has_pixels);
                        if !snapshot.idle_before_scroll
                            && !c.retained
                            && !c.ready
                            && !c.displayed
                            && match candidate.coverage {
                                Coverage::StationaryNear => {
                                    (p.prioritize_parent_scroll || p.defer_sideways_startup)
                                        && p.beyond_cross_axis_margin(host, cell, activity)
                                }
                                Coverage::MovingAhead | Coverage::ForwardReserve => {
                                    p.prioritize_parent_scroll
                                        && (p.defer_distant_strip(host, activity)
                                            || (candidate.coverage == Coverage::ForwardReserve
                                                && p.defer_strip_reserve(host, cell, activity)))
                                }
                                _ => false,
                            }
                        {
                            candidate.coverage = Coverage::OutsidePreparation;
                        }
                    }
                    if candidate.coverage == Coverage::OutsidePreparation && has_pixels {
                        if let Some(region) = returning {
                            if region.kind != ReturnKind::Overlap {
                                candidate.coverage = Coverage::ReadyReturn;
                            } else if submitted {
                                // A detached front proves placement but not the
                                // current content revision. Extend only a live,
                                // matching submission beyond ordinary retention.
                                overlap_returns.push(candidates.len());
                            }
                        }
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
    let neighbor_viewport = snapshot.resources.as_ref().and_then(|r| {
        (r.optional_pixel_limit.is_some()
            && snapshot.version == 2
            && prepared.is_some_and(|p| p.disjoint_scrolls.is_empty()))
        .then_some(r.viewport_pixels)
    });
    let mut phone_headroom = None;
    let mut budget = match &snapshot.resources {
        Some(r) => {
            let mut budget =
                policy.available(snapshot.capacity, r.viewport_pixels, r.unreleased_pixels);
            if let Some(limit) = r.optional_pixel_limit {
                budget.optional_pixels = budget.optional_pixels.min(limit);
                if neighbor_viewport.is_none() {
                    budget.borrowing_limit = None;
                }
            }
            if limit_speculation {
                // Backing pixels undercount tile cost: each can also retain a
                // stencil, effect textures and a browser presentation buffer.
                // Spend on visible work first; do not fill spare slots with
                // speculative full-density tiles on constrained devices.
                // Keep the shared headroom for a crossing strip or for
                // neighbors along a single scroll axis.
                if iphone_webgpu
                    && snapshot.version == 2
                    && r.optional_pixel_limit.is_none()
                    && r.unavailable_surfaces == 0
                    && r.unreleased_pixels == 0
                {
                    phone_headroom = Some(budget);
                }
                // Leave room for a narrow incoming strip alongside a full
                // phone tile, without spending more than one viewport.
                let limit = if iphone_webgpu {
                    MOBILE_TILE_PIXELS + PHONE_STRIP_PIXELS
                } else {
                    MOBILE_TILE_PIXELS
                };
                budget.optional_pixels = budget.optional_pixels.min(r.viewport_pixels).min(limit);
                budget.borrowing_limit = None;
            }
            budget
        }
        None => SurfaceBudget::count_only(snapshot.capacity),
    };
    // Require explicit slot and pixel reserves for this extra history.
    // The shared history pass sorts by cost, so a cheap short return
    // must also stand aside when a jump return is competing.
    if !overlap_returns.is_empty()
        && neighbor_viewport.is_none()
        && budget.borrowing_limit.is_some()
        && !candidates
            .iter()
            .any(|c| c.coverage == Coverage::ReadyReturn)
    {
        for i in overlap_returns {
            candidates[i].coverage = Coverage::ReadyReturn;
        }
    }
    let phone_reserve = iphone_webgpu && limit_speculation && snapshot.resources.is_some();
    let sideways = prepared
        .filter(|_| {
            (phone_reserve || neighbor_viewport.is_some())
                && snapshot.version == 2
                && !snapshot.idle_before_scroll
        })
        .and_then(|p| {
            candidates
                .iter()
                .enumerate()
                .filter(|(i, tile)| {
                    let c = &snapshot.candidates[*i];
                    tile.coverage == Coverage::MovingAhead
                        && tile.backing_pixels <= budget.optional_pixels
                        && c.owner.is_some_and(|id| {
                            p.sideways_lead(&p.hosts[&id], rect(c.rect), activity, phone_reserve)
                        })
                })
                .min_by(|(_, a), (_, b)| a.distance.total_cmp(&b.distance))
                .map(|(index, _)| index)
        });
    if let Some(index) = sideways.filter(|_| phone_reserve) {
        // Only optional candidates compare these priorities. Keep the
        // shared demand, measured deadlines and pixel budget unchanged.
        let order = priorities.get_or_insert_with(|| vec![(1, 0); candidates.len()]);
        order[index] = (0, 0);
    }
    if let Some(p) = prepared.filter(|_| phone_headroom.is_some() && !snapshot.idle_before_scroll) {
        for (i, tile) in candidates.iter().enumerate() {
            if tile.coverage == Coverage::ReversalNear
                && tile.retained
                && tile.ready
                && p.shelf_return(&snapshot.candidates[i], activity)
            {
                let order = priorities.get_or_insert_with(|| vec![(1, 0); candidates.len()]);
                order[i] = (0, 0);
            }
        }
    }
    let mut result = if let Some(viewport) = neighbor_viewport {
        let available = budget;
        let mut result = shared::schedule_with_neighbor_lead(
            &candidates,
            &mut budget,
            priorities.as_deref(),
            viewport,
            sideways,
        );
        if let Some(plan) = prepared.filter(|_| !snapshot.idle_before_scroll && !result.overloaded)
        {
            plan.defer_transient_page_starts(
                &mut result,
                &candidates,
                &snapshot.candidates,
                activity,
                available.optional_pixels,
            );
            plan.keep_tablet_strip(
                &mut result,
                &candidates,
                &snapshot.candidates,
                activity,
                available,
            );
            budget.optional_pixels = available.optional_pixels.max(result.optional_pixels);
        }
        result
    } else {
        shared::schedule_surfaces_with_reserve(
            &candidates,
            budget,
            priorities.as_deref(),
            phone_reserve,
        )
    };
    let strip = phone_headroom
        .filter(|_| !result.overloaded && !snapshot.idle_before_scroll)
        .and_then(|available| {
            // A retained page row must not become a lead for another draw.
            let ordinary = result.admitted.len();
            prepared?.keep_phone_page_row(
                &mut result,
                &candidates,
                &snapshot.candidates,
                activity,
                available,
                Coverage::MovingAhead,
            );
            let lead = prepared?.fund_phone_strip(
                &mut result,
                &candidates,
                &snapshot.candidates,
                activity,
                available,
            );
            if result.admitted.len() == ordinary {
                prepared?.extend_phone_run(
                    &mut result,
                    &candidates,
                    &snapshot.candidates,
                    activity,
                    available,
                );
            }
            prepared?.fund_landed_shelf(
                &mut result,
                &candidates,
                &snapshot.candidates,
                activity,
                available,
            );
            // Let new work on a visible shelf use the reserve first.
            if result.admitted.len() == ordinary
                && !result
                    .admitted
                    .iter()
                    .any(|&i| candidates[i].coverage == Coverage::MovingAhead)
            {
                prepared?.keep_phone_page_row(
                    &mut result,
                    &candidates,
                    &snapshot.candidates,
                    activity,
                    available,
                    Coverage::ReversalNear,
                );
            }
            budget.optional_pixels = budget.optional_pixels.max(result.optional_pixels);
            lead
        });
    if let Some(available) = phone_headroom.filter(|_| !result.overloaded) {
        if let Some(plan) = prepared {
            plan.fund_initial_page_rows(&mut result, &candidates, &snapshot.candidates, available);
            budget.optional_pixels = budget.optional_pixels.max(result.optional_pixels);
        }
    }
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
    let nearby = unready.peek().copied().filter(|&i| {
        let tile = &candidates[i];
        // A pause preserves the last direction. A returning tile can therefore
        // stay in the reverse band even when there is no forward work left.
        // On iPhone finish its first image in the existing slot. This changes
        // neither admission nor which pixels are required for presentation.
        tile.coverage == Coverage::StationaryNear
            || (tile.coverage == Coverage::ReversalNear
                && iphone_webgpu
                && limit_speculation
                && snapshot.version == 2
                && !snapshot.idle_before_scroll
                && !result.overloaded
                && tile.retained
                && !snapshot.candidates[i].displayed
                && snapshot
                    .resources
                    .as_ref()
                    .is_some_and(|r| r.unavailable_surfaces == 0 && r.unreleased_pixels == 0)
                && !candidates
                    .iter()
                    .any(|c| c.coverage == Coverage::MovingAhead))
    });
    let forward = unready.find(|&i| candidates[i].coverage == Coverage::MovingAhead);
    let sideways = forward.and_then(|i| {
        if snapshot.version != 2
            || snapshot.idle_before_scroll
            || result.overloaded
            || candidates[i].distance
                <= surface_preparation::PreparationPolicy::default().horizon_ms
        {
            return None;
        }
        prepared?.exposed_strip_neighbor(
            snapshot.candidates[i].owner?,
            &result.admitted,
            &candidates,
            &snapshot.candidates,
            activity,
        )
    });
    let incoming_first_draw = sideways.or(forward).or(nearby).map(|i| {
        // Redirect only the selected optional draw. Admission, visible work
        // and reversal reservations remain unchanged.
        if !snapshot.idle_before_scroll
            && !result.overloaded
            && snapshot.version == 2
            && matches!(
                candidates[i].coverage,
                Coverage::StationaryNear | Coverage::MovingAhead
            )
        {
            if let Some(lead) = prepared.and_then(|p| {
                p.nested_pane_lead(
                    i,
                    &result.admitted,
                    &candidates,
                    &snapshot.candidates,
                    activity,
                )
            }) {
                return lead;
            }
        }
        // Reserve the last 35 ms for the page's own arrival. A longer lead
        // can lend the same first-draw opportunity to its approaching child.
        const PAGE_LEAD_MS: f64 = 35.;
        if let Some((child, page)) = strip {
            if candidates[i].coverage == Coverage::MovingAhead
                && candidates[i].distance >= PAGE_LEAD_MS
                && snapshot.candidates[i].owner == Some(page)
                && result.admitted.iter().any(|&j| {
                    candidates[j].coverage == Coverage::Visible
                        && snapshot.candidates[j].owner == Some(page)
                })
            {
                return child;
            }
        }
        i
    });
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
    if let (Some(p), Some(resources)) = (
        prepared.filter(|_| snapshot.version == 2 && !snapshot.idle_before_scroll),
        &snapshot.resources,
    ) {
        p.fund_nested_reserve(
            &mut result,
            &mut candidates,
            &snapshot.candidates,
            resources,
            budget,
        );
    }
    display_only.retain(|i| result.admitted.contains(i));
    let incoming_first_draw = incoming_first_draw.or(idle.filter(|&i| !candidates[i].ready));
    Ok(Decision {
        // Overload needs the old scale to detect a smaller, immediately
        // fundable plan, even when every cell of a layer was denied.
        density_layers: snapshot.density_layers(
            (iphone_webgpu && snapshot.version == 2 && !result.overloaded)
                .then_some(&result.admitted),
        ),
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

#[cfg(test)]
mod preparation_input_tests {
    use super::*;

    fn input() -> PreparationSnapshot<String> {
        PreparationSnapshot {
            version: 1,
            now: 5.,
            viewport: [0., 0., 100., 100.],
            hosts: vec!["parent".into(), "child".into()],
            track_mount_exposure: true,
            idle_before_scroll: false,
            readiness: vec![("tile".into(), 3.5)],
        }
    }

    fn rows() -> [f64; 82] {
        let mut rows = [0.; 82];
        for row in rows.chunks_exact_mut(41) {
            row[3..19].copy_from_slice(&[
                0., 0., 100., 100., 100., 100., 100., 500., 0., 0., 0., 0., 1., 0., 0., 1.,
            ]);
        }
        rows[41] = f64::from(u32::MAX);
        rows[42] = 1.; // Parent ID zero is valid.
        rows
    }

    #[test]
    fn host_rows_preserve_precision_optional_fields_and_motion_samples() {
        let mut data = rows();
        let x = 1. + f64::EPSILON;
        let projection: [f64; 16] = std::array::from_fn(|i| i as f64 + 0.25);
        let row = &mut data[41..];
        row[3..25].copy_from_slice(&[
            -2., 4., 101., 102., 103., 104., 105., 106., -3., -4., x, -0., 2., 3., 4., 5., 1., 8.,
            9., 10., 11., 1.,
        ]);
        row[25..].copy_from_slice(&projection);
        let observation = input().with_rows(&data).unwrap();
        let parent = &observation.hosts[0];
        assert_eq!(parent.parent, None);
        assert_eq!(parent.intermediate_clip, None);
        assert_eq!(parent.projection, None);
        let child = &observation.hosts[1];
        assert_eq!(child.id, u32::MAX);
        assert_eq!(child.parent, Some(0));
        assert_eq!(child.geometry, "child");
        assert_eq!(child.bounds, [-2., 4., 101., 102.]);
        assert_eq!(child.viewport, [103., 104.]);
        assert_eq!(child.content, Some([105., 106.]));
        assert_eq!(child.content_origin, [-3., -4.]);
        assert_eq!(child.offset, [x, -0.]);
        assert!(child.observed[1].is_sign_negative());
        assert_eq!(observation.mount_inputs().1[1], (u32::MAX, child.offset));
        assert_eq!(child.basis, [2., 3., 4., 5.]);
        assert_eq!(child.intermediate_clip, Some([8., 9., 10., 11.]));
        assert_eq!(child.projection, Some(projection));
        assert!(observation.track_mount_exposure);
        assert_eq!(observation.readiness, input().readiness);
    }

    #[test]
    fn malformed_rows_reject_the_snapshot_but_bad_geometry_only_rejects_its_branch() {
        for count in [0, 41, 81] {
            assert!(input().with_rows(&rows()[..count]).is_err());
        }
        for (field, value) in [
            (0, -1.),
            (0, 4294967296.),
            (2, 0.5),
            (1, 2.),
            (19, f64::NAN),
            (24, -1.),
        ] {
            let mut data = rows();
            data[41 + field] = value;
            assert!(input().with_rows(&data).is_err());
        }
        let mut data = rows();
        data[41 + 13] = f64::NAN;
        let prepared = prepare(
            input().with_rows(&data).unwrap(),
            &mut Default::default(),
            &mut Default::default(),
            None,
            false,
        )
        .unwrap();
        assert_eq!(prepared.plans[&0].unavailable_reason, None);
        assert_eq!(
            prepared.plans[&u32::MAX].unavailable_reason,
            Some("non-finite surface observation")
        );
    }
}

#[cfg(test)]
mod overlap_return_tests {
    use super::*;

    const PARENT: u32 = 1;
    const SHELF: u32 = 2;
    const SCREEN: [f64; 4] = [0., 0., 100., 100.];
    const TILE: [f64; 4] = [0., 0., 100., 40.];
    const EXIT: f64 = 20.;
    const FAR: f64 = 285.;

    fn host(id: u32, parent: Option<u32>, bounds: [f64; 4], y: f64, content: [f64; 2]) -> Host {
        Host {
            id,
            parent,
            bounds,
            visible: None,
            viewport: [bounds[2] - bounds[0], bounds[3] - bounds[1]],
            offset: [0., y],
            observed: [0., y],
            basis: [1., 0., 0., 1.],
            projection: None,
            active: true,
            geometry: format!("host-{id}"),
            content: Some(content),
            content_origin: [0.; 2],
            intermediate_clip: None,
        }
    }

    fn view(now: f64, y: f64) -> PreparationSnapshot {
        PreparationSnapshot {
            version: 1,
            now,
            viewport: SCREEN,
            hosts: vec![
                host(PARENT, None, SCREEN, y, [100., 3000.]),
                host(
                    SHELF,
                    Some(PARENT),
                    [0., 20. - y, 100., 60. - y],
                    0.,
                    [300., 40.],
                ),
            ],
            track_mount_exposure: false,
            idle_before_scroll: false,
            readiness: vec![],
        }
    }

    #[derive(Default)]
    struct Sequence {
        activity: ScrollActivityTracker,
        latency: surface_preparation::PreparationLatency,
    }

    impl Sequence {
        fn step(
            &mut self,
            previous: Option<&PreparedTransaction>,
            next: PreparationSnapshot,
        ) -> PreparedTransaction {
            prepare(next, &mut self.activity, &mut self.latency, previous, true).unwrap()
        }

        fn depart(&mut self) -> PreparedTransaction {
            let first = self.step(None, view(0., 0.));
            let clipped = self.step(Some(&first), view(10., 40.));
            assert_eq!(edges(clipped.plans[&SHELF].required), [0., 20., 100., 40.]);
            assert!(clipped.return_region(SHELF).is_none());
            let exit = self.step(Some(&clipped), view(EXIT, 60.));
            assert!(!exit.plans[&SHELF].required.has_area());
            assert!(exit.disjoint_scrolls.is_empty());
            assert!(exit.return_region(PARENT).is_none());
            exit
        }

        // Every parent step overlaps, even once the shelf is beyond the
        // normal 1.5-screen retention corridor.
        fn far(&mut self) -> PreparedTransaction {
            let mut last = self.depart();
            for (now, y) in [(30., 135.), (40., 210.), (50., FAR)] {
                last = self.step(Some(&last), view(now, y));
                assert!(last.disjoint_scrolls.is_empty());
            }
            assert!(!last.plans[&SHELF].prepared.has_area());
            last
        }
    }

    fn tile(retained: bool, ready: bool, displayed: bool) -> Candidate {
        Candidate {
            id: "shelf-0".into(),
            layer_id: None,
            owner: Some(SHELF),
            rect: TILE,
            retained,
            ready,
            displayed,
            published: false,
            pixels: 4_000,
        }
    }

    fn request(p: &PreparedTransaction, tile: Candidate) -> Snapshot {
        Snapshot {
            version: 2,
            now: p.now,
            capacity: 64,
            layers: vec![],
            hosts: vec![],
            candidates: vec![tile],
            idle_before_scroll: false,
            resources: Some(Resources {
                viewport_pixels: 10_000,
                unreleased_pixels: 0,
                unavailable_surfaces: 0,
                optional_pixel_limit: None,
            }),
        }
    }

    #[test]
    fn only_a_fully_released_phone_scroller_forgets_its_excess_density() {
        use pax_runtime::engine::surface_metrics::RasterDensityTracker;
        let p = Sequence::default().step(None, view(0., 0.));
        let mut s = request(&p, tile(false, false, false));
        s.layers = vec![0, 5, 6];
        s.candidates[0].layer_id = Some(5);
        let mut tracker = RasterDensityTracker::default();
        for layer in &s.layers {
            tracker.observe(*layer, Some(SHELF), [4.; 2], 0.);
            tracker.observe(*layer, Some(SHELF), [3.; 2], 20.);
        }
        // A new winner or a displayed sibling still benefits from reuse.
        tracker.retain(&s.density_layers(Some(&[0])));
        assert_eq!(
            tracker.observe(5, Some(SHELF), [3.; 2], 400.),
            ([4.; 2], true)
        );
        let mut sibling = tile(false, false, true);
        sibling.layer_id = Some(5);
        s.candidates.push(sibling);
        tracker.retain(&s.density_layers(Some(&[])));
        assert_eq!(
            tracker.observe(5, Some(SHELF), [3.; 2], 420.),
            ([4.; 2], true)
        );
        s.candidates.pop();
        tracker.retain(&s.density_layers(None));
        assert_eq!(
            tracker.observe(5, Some(SHELF), [3.; 2], 430.),
            ([4.; 2], true)
        );
        tracker.retain(&s.density_layers(Some(&[])));
        assert_eq!(
            tracker.observe(5, Some(SHELF), [3.; 2], 440.),
            ([3.; 2], false)
        );
        // The root and an unobserved layer keep their normal settling window.
        for layer in [0, 6] {
            assert_eq!(
                tracker.observe(layer, Some(SHELF), [3.; 2], 470.),
                ([4.; 2], true)
            );
        }
    }

    #[test]
    fn denied_visible_surface_can_retry_at_the_current_scale() {
        use pax_runtime::engine::surface_metrics::RasterDensityTracker;
        let mut seq = Sequence::default();
        let p = seq.step(None, view(0., 0.));
        let mut tracker = RasterDensityTracker::default();
        tracker.observe(5, Some(SHELF), [4.; 2], 0.);
        tracker.observe(5, Some(SHELF), [3.; 2], 20.);
        let mut plan = |pixels| {
            let mut s = request(&p, tile(false, false, false));
            s.layers.push(5);
            s.candidates[0].layer_id = Some(5);
            s.candidates[0].pixels = pixels;
            s.resources.as_mut().unwrap().unreleased_pixels = 64 * 1024 * 1024 - 45_000;
            schedule(s, &mut seq.activity, Some(&p), true, true).unwrap()
        };
        let over = plan(100 * 40 * 16);
        assert!(over.overloaded && over.admitted.is_empty());
        tracker.retain(&over.density_layers);
        assert!(tracker.release_excess_density());
        assert_eq!(tracker.observe(5, Some(SHELF), [3.; 2], 40.).0, [3.; 2]);
        let retry = plan(100 * 40 * 9);
        assert_eq!(retry.admitted, [0]);
        assert!(!retry.overloaded);
    }

    #[test]
    fn tablet_loader_limit_caps_only_speculation_and_disables_borrowing() {
        let p = Sequence::default().step(None, view(0., 0.));
        let mut snapshot = request(&p, tile(false, false, false));
        let resources = snapshot.resources.as_mut().unwrap();
        resources.viewport_pixels = 6_000_000;
        resources.optional_pixel_limit = Some(3_145_728);
        let result = decide(&p, snapshot);
        assert_eq!(result.optional_limit, 3_145_728);
        assert_eq!(result.borrowing_limit, None);
    }

    fn tablet_view(now: f64, y: f64) -> PreparationSnapshot {
        let screen = [0., 0., 1376., 946.];
        let mut plan = view(now, y);
        plan.viewport = screen;
        plan.hosts = vec![host(PARENT, None, screen, y, [1376., 9000.])];
        plan
    }

    impl Sequence {
        fn tablet_step(
            &mut self,
            previous: Option<&PreparedTransaction>,
            next: PreparationSnapshot,
        ) -> PreparedTransaction {
            prepare(next, &mut self.activity, &mut self.latency, previous, false).unwrap()
        }
    }

    fn tablet_pane(now: f64, page_y: f64, pane_y: f64) -> PreparationSnapshot {
        let mut plan = tablet_view(now, page_y);
        let top = 3051. - page_y;
        plan.hosts.push(host(
            SHELF,
            Some(PARENT),
            [176., top, 1200., top + 700.],
            pane_y,
            [1024., 7772.],
        ));
        plan
    }

    fn tablet_pane_request(p: &PreparedTransaction, row: f64) -> Snapshot {
        let page = Candidate {
            id: "page".into(),
            owner: Some(PARENT),
            rect: [0., 2048., 1024., 2560.],
            pixels: MOBILE_TILE_PIXELS,
            ..tile(false, false, false)
        };
        let mut s = request(p, page);
        s.candidates.push(Candidate {
            id: "pane".into(),
            rect: [0., row, 1024., row + 512.],
            pixels: MOBILE_TILE_PIXELS,
            ..tile(true, true, true)
        });
        let r = s.resources.as_mut().unwrap();
        r.viewport_pixels = 1376 * 946 * 4;
        r.optional_pixel_limit = Some(crate::TABLET_PREPARATION_PIXELS);
        s
    }

    fn tablet_strip_view(now: f64, page_y: f64, offset: f64) -> PreparationSnapshot {
        tablet_strips(now, page_y, offset, [810., 1845.])
    }

    fn tablet_strips(now: f64, page_y: f64, offset: f64, tops: [f64; 2]) -> PreparationSnapshot {
        let mut plan = tablet_pane(now, page_y, offset);
        for (id, y) in [(3, tops[0]), (4, tops[1])] {
            let top = 3051. - page_y + y - offset;
            plan.hosts.push(host(
                id,
                Some(SHELF),
                [176., top, 1200., top + 255.],
                0.,
                [4096., 255.],
            ));
        }
        plan
    }

    fn tablet_strip_request(p: &PreparedTransaction) -> Snapshot {
        let mut s = tablet_pane_request(p, 512.);
        s.candidates.remove(0);
        for y in [1024., 1536., 2048.] {
            s.candidates.push(Candidate {
                id: format!("pane-{y}"),
                rect: [0., y, 1024., y + 512.],
                pixels: MOBILE_TILE_PIXELS,
                ..tile(true, y < 2048., y < 2048.)
            });
        }
        for id in [3, 4] {
            s.candidates.push(Candidate {
                id: format!("shelf-{id}"),
                owner: Some(id),
                rect: [0., 0., 1024., 255.],
                pixels: 1024 * 255 * 4,
                ..tile(true, true, false)
            });
        }
        s
    }

    #[test]
    fn tablet_crossing_keeps_the_submitted_strip_and_both_return_tiles() {
        // A 1024 × 700 pane scrolled from 1058 to 1083. The preceding shelf
        // just left, while the next shelf is already on a prepared tile.
        let mut seq = Sequence::default();
        let a = seq.tablet_step(None, tablet_strip_view(0., 2931., 1058.));
        let p = seq.tablet_step(Some(&a), tablet_strip_view(10., 2931., 1083.));
        let strip = 1024 * 255 * 4;
        let crossing = || tablet_strip_request(&p);
        let mut run = |s| schedule(s, &mut seq.activity, Some(&p), false, false).unwrap();
        let d = run(crossing());
        for i in [0, 4] {
            assert_eq!(d.ranks[i].coverage, Coverage::ReversalNear as u8);
        }
        for i in [3, 5] {
            assert_eq!(d.ranks[i].coverage, Coverage::MovingAhead as u8);
        }
        assert_eq!(d.incoming_first_draw, Some(3));
        assert!(d.denied.is_empty(), "{:?}", d.denied);
        assert_eq!(d.optional_pixels, 2 * (MOBILE_TILE_PIXELS + strip));
        assert_eq!(d.backing_pixels, 2 * MOBILE_TILE_PIXELS + d.optional_pixels);
        assert!(d.optional_pixels <= 2 * crate::TABLET_PREPARATION_PIXELS);

        let mut cold = crossing();
        cold.candidates[5] = Candidate {
            owner: Some(4),
            rect: [0., 0., 1024., 255.],
            pixels: strip,
            ..tile(false, false, false)
        };
        assert_eq!(run(cold).denied, [(5, "optional-pixel-budget")]);
        let mut tight = crossing();
        tight.capacity = 9; // Leave four slots at the existing borrowing boundary.
        assert_eq!(run(tight).denied, [(5, "optional-pixel-budget")]);
        let mut busy = crossing();
        busy.candidates[5].ready = false;
        assert_eq!(run(busy).denied, [(5, "optional-pixel-budget")]);
        let mut limited = crossing();
        let r = limited.resources.as_mut().unwrap();
        r.unreleased_pixels = shared::ResidencyPolicy::default().backing_pixels
            - r.viewport_pixels
            - d.backing_pixels
            + 1;
        assert_eq!(run(limited).denied, [(5, "optional-pixel-budget")]);

        let back = seq.tablet_step(Some(&p), tablet_strip_view(20., 2931., 1058.));
        let s = tablet_strip_request(&back);
        let d = schedule(s, &mut seq.activity, Some(&back), false, false).unwrap();
        assert_eq!(d.ranks[4].coverage, Coverage::Visible as u8);
        assert_eq!(d.ranks[0].coverage, Coverage::MovingAhead as u8);
        assert!(d.admitted.contains(&4) && d.admitted.contains(&0));
        assert_ne!(d.incoming_first_draw, Some(3));
    }

    fn tablet_return_request(p: &PreparedTransaction) -> Snapshot {
        let mut s = tablet_strip_request(p);
        s.candidates.remove(3);
        for (c, top) in s.candidates.iter_mut().zip([4608., 5120., 5632.]) {
            c.rect = [0., top, 1024., top + 512.];
        }
        s
    }

    #[test]
    fn tablet_crossing_can_use_the_departing_strip_alone() {
        // Only the shelf has left the pane. Both background rows are
        // still visible, so neither counts against the optional allowance.
        let mut seq = Sequence::default();
        let frame = |t, y| tablet_strips(t, 2931., y, [4605., 5985.]);
        let mut p = seq.tablet_step(None, frame(0., 5270.));
        for (t, y) in [(17., 5246.), (40., 5210.), (60., 5181.)] {
            p = seq.tablet_step(Some(&p), frame(t, y));
        }
        let mut s = tablet_return_request(&p);
        s.candidates[0].retained = false;
        s.candidates[0].ready = false;
        s.candidates[0].displayed = false;
        let d = schedule(s, &mut seq.activity, Some(&p), false, false).unwrap();
        assert_eq!(d.ranks[4].coverage, Coverage::ReversalNear as u8);
        assert_eq!(d.ranks[3].coverage, Coverage::MovingAhead as u8);
        assert!(d.denied.is_empty(), "{:?}", d.denied);
        assert_eq!(d.incoming_first_draw, Some(0));
        assert_eq!(d.optional_pixels, MOBILE_TILE_PIXELS + 2 * 1024 * 255 * 4);
    }

    #[test]
    fn tablet_keeps_a_submitted_strip_when_its_background_row_is_already_visible() {
        // Scrolling back past a shelf ending at 4860, the pane row under
        // that edge is still visible. Both trailing tiles have just left.
        let frame = |time, offset| tablet_strips(time, 2931., offset, [4605., 5640.]);
        let mut seq = Sequence::default();
        let a = seq.tablet_step(None, frame(0., 4942.));
        let p = seq.tablet_step(Some(&a), frame(17., 4925.));
        let strip = 1024 * 255 * 4;
        let crossing = tablet_return_request;
        let mut run = |s| schedule(s, &mut seq.activity, Some(&p), false, false).unwrap();
        let d = run(crossing(&p));
        assert_eq!(d.ranks[0].coverage, Coverage::Visible as u8);
        assert_eq!(d.ranks[3].coverage, Coverage::MovingAhead as u8);
        for i in [2, 4] {
            assert_eq!(d.ranks[i].coverage, Coverage::ReversalNear as u8);
        }
        assert!(d.denied.is_empty(), "{:?}", d.denied);
        assert_eq!(d.incoming_first_draw, None);
        assert_eq!(d.optional_pixels, MOBILE_TILE_PIXELS + 2 * strip);
        assert_eq!(d.backing_pixels, 3 * MOBILE_TILE_PIXELS + 2 * strip);

        let mut busy = crossing(&p);
        busy.candidates[0].ready = false;
        assert_eq!(run(busy).denied, [(3, "optional-pixel-budget")]);
        let mut separate = crossing(&p);
        separate.candidates[0].rect[1] = 4860.;
        assert_eq!(run(separate).denied, [(3, "optional-pixel-budget")]);

        let reverse = seq.tablet_step(Some(&p), frame(34., 4942.));
        let d = schedule(
            crossing(&reverse),
            &mut seq.activity,
            Some(&reverse),
            false,
            false,
        )
        .unwrap();
        for i in [2, 4] {
            assert_eq!(d.ranks[i].coverage, Coverage::Visible as u8);
            assert!(d.admitted.contains(&i));
        }

        // The last ten pixels of the shelf are outside its enclosing Frame.
        let mut seq = Sequence::default();
        let clipped = |time, offset| {
            let mut v = frame(time, offset);
            let shelf = v.hosts.iter_mut().find(|h| h.id == 3).unwrap();
            let mut clip = shelf.bounds;
            clip[3] -= 10.;
            shelf.intermediate_clip = Some(clip);
            v
        };
        let a = seq.tablet_step(None, clipped(0., 4942.));
        let p = seq.tablet_step(Some(&a), clipped(17., 4925.));
        let mut s = crossing(&p);
        s.candidates[0].rect[1] = 4850.;
        let d = schedule(s, &mut seq.activity, Some(&p), false, false).unwrap();
        assert_eq!(d.ranks[3].coverage, Coverage::MovingAhead as u8);
        assert_eq!(d.denied, [(3, "optional-pixel-budget")]);
    }

    #[test]
    fn tablet_crossing_needs_the_full_pane_and_its_own_forward_row() {
        // The top of the pane sits just above the page aperture.
        let mut seq = Sequence::default();
        let start = seq.tablet_step(None, tablet_strip_view(0., 3052., 1058.));
        let p = seq.tablet_step(Some(&start), tablet_strip_view(10., 3052., 1083.));
        let s = tablet_strip_request(&p);
        let d = schedule(s, &mut seq.activity, Some(&p), false, false).unwrap();
        assert!(d.admitted.contains(&3));
        assert_eq!(d.denied, [(5, "optional-pixel-budget")]);

        // A second pane can borrow for its own row. That loan alone must
        // not let the first pane keep an extra shelf.
        let paired = |now, offset| {
            let mut plan = tablet_strip_view(now, 2931., offset);
            plan.hosts.push(host(
                5,
                Some(PARENT),
                [0., 120., 512., 820.],
                offset,
                [512., 7772.],
            ));
            plan
        };
        let mut seq = Sequence::default();
        let start = seq.tablet_step(None, paired(0., 1058.));
        let pair = seq.tablet_step(Some(&start), paired(10., 1083.));
        let mut s = tablet_strip_request(&pair);
        s.candidates[0].pixels = MOBILE_TILE_PIXELS / 2;
        s.candidates[3].owner = Some(5);
        s.candidates[3].rect[2] = 512.;
        s.candidates[3].pixels = MOBILE_TILE_PIXELS / 2;
        s.candidates.push(Candidate {
            id: "other-return".into(),
            owner: Some(5),
            rect: [0., 512., 512., 1024.],
            pixels: MOBILE_TILE_PIXELS / 2,
            ..tile(true, true, true)
        });
        let d = schedule(s, &mut seq.activity, Some(&pair), false, false).unwrap();
        assert!(d.admitted.contains(&3) && d.admitted.contains(&6));
        assert_eq!(d.denied, [(5, "optional-pixel-budget")]);
    }

    #[test]
    fn tablet_pane_crossing_leaves_room_for_the_row_it_will_release() {
        let mut seq = Sequence::default();
        let a = seq.tablet_step(None, tablet_pane(0., 2881., 4377.));
        let b = seq.tablet_step(Some(&a), tablet_pane(16., 2931., 4377.));
        let rest = seq.tablet_step(Some(&b), tablet_pane(500., 2931., 4377.));
        let p = seq.tablet_step(Some(&rest), tablet_pane(516., 2931., 4441.));
        let mut s = tablet_pane_request(&p, 4096.);
        let strip = 1024 * 255 * 4;
        s.candidates.push(Candidate {
            id: "incoming".into(),
            rect: [0., 5632., 1024., 5887.],
            pixels: strip,
            ..tile(false, false, false)
        });
        let d = schedule(s, &mut seq.activity, Some(&p), false, false).unwrap();
        assert_eq!(d.ranks[0].coverage, Coverage::ReversalNear as u8);
        assert_eq!(d.admitted, [1, 2]);
        assert_eq!(d.incoming_first_draw, Some(2));
        assert_eq!(d.denied, [(0, "optional-pixel-budget")]);
        assert_eq!(d.optional_pixels, strip);
        assert_eq!(d.backing_pixels, strip + MOBILE_TILE_PIXELS);

        let pause = seq.tablet_step(Some(&p), tablet_pane(900., 2931., 4441.));
        let s = tablet_pane_request(&pause, 4096.);
        let d = schedule(s, &mut seq.activity, Some(&pause), false, false).unwrap();
        assert_eq!(d.admitted, [1, 0]);
    }

    #[test]
    fn tablet_only_defers_distant_page_starts_during_a_predicted_pane_exit() {
        for (from, to, row, mode, defer) in [
            (4314., 4250., 4608., "reverse", true),
            (4377., 4441., 4096., "far-forward", true),
            (4440., 4441., 4096., "slow", false),
            (4441., 4441., 4096., "still", false),
            (6910., 6974., 6656., "content-end", false),
            (4377., 4441., 4096., "page-moving", false),
            (4377., 4441., 4096., "near", false),
            (4377., 4441., 4096., "retained", false),
            (4377., 4441., 4096., "displayed", false),
            (4377., 4441., 4096., "spare", false),
            (4377., 4441., 4096., "other-browser", false),
        ] {
            let mut seq = Sequence::default();
            let y = if mode == "page-moving" { 2911. } else { 2931. };
            let a = seq.tablet_step(None, tablet_pane(0., 2881., from));
            let b = seq.tablet_step(Some(&a), tablet_pane(16., y, from));
            let rest = seq.tablet_step(Some(&b), tablet_pane(500., y, from));
            let p = seq.tablet_step(Some(&rest), tablet_pane(516., 2931., to));
            let mut s = tablet_pane_request(&p, row);
            match mode {
                "near" => s.candidates[0].rect = [0., 2304., 1024., 2816.],
                "far-forward" => s.candidates[0].rect = [0., 6656., 1024., 7168.],
                "retained" => s.candidates[0].retained = true,
                "displayed" => s.candidates[0].displayed = true,
                "spare" => s.candidates[0].pixels = MOBILE_TILE_PIXELS / 2,
                "other-browser" => s.resources.as_mut().unwrap().optional_pixel_limit = None,
                _ => {}
            }
            let d = schedule(s, &mut seq.activity, Some(&p), false, false).unwrap();
            assert_eq!(d.ranks[1].coverage, Coverage::Visible as u8, "{mode}");
            assert_eq!(d.admitted.contains(&0), !defer, "{mode}");
            assert!(d.admitted.contains(&1), "{mode}");
        }
    }

    fn tablet_decision(p: &PreparedTransaction, status: impl Fn(usize) -> Candidate) -> Decision {
        let mut snapshot = request(p, tile(false, false, false));
        let resources = snapshot.resources.as_mut().unwrap();
        resources.viewport_pixels = 1376 * 946 * 4;
        resources.optional_pixel_limit = Some(3_145_728);
        snapshot.candidates.clear();
        for i in 0..12 {
            let (left, right) = if i % 2 == 0 {
                (0., 1024.)
            } else {
                (1024., 1376.)
            };
            let top = (i / 2) as f64 * 512.;
            snapshot.candidates.push(Candidate {
                id: format!("{}:{}", i % 2, i / 2),
                owner: Some(PARENT),
                rect: [left, top, right, top + 512.],
                pixels: ((right - left) * 512. * 4.) as u64,
                ..status(i)
            });
        }
        decide(p, snapshot)
    }

    #[test]
    fn tablet_swipe_can_replace_a_tile_kept_for_an_old_page_reversal() {
        let frame = |time, y, x| {
            let mut v = tablet_view(time, y);
            let top = 2300. - y;
            let mut shelf = host(
                SHELF,
                Some(PARENT),
                [0., top, 1376., top + 543.],
                0.,
                [6400., 543.],
            );
            shelf.offset = [x, 0.];
            shelf.observed = shelf.offset;
            v.hosts.push(shelf);
            let below = 3118. - y;
            v.hosts.push(host(
                3,
                Some(PARENT),
                [0., below, 1024., below + 512.],
                0.,
                [1024., 512.],
            ));
            v
        };
        for (owner, rect) in [
            (PARENT, [0., 3118., 1024., 3630.]),
            (3, [0., 0., 1024., 512.]),
        ] {
            for (initial, next, incoming, warm, simultaneous) in [
                (460., 530., 2, false, false),
                (1060., 990., 0, false, false),
                (460., 530., 2, true, false),
                (460., 460., 2, false, false),
                (460., 530., 2, false, true),
            ] {
                let mut seq = Sequence::default();
                let a = seq.step(None, frame(0., 2100., initial));
                let b = seq.step(Some(&a), frame(16., 2000., initial));
                let rest = seq.step(
                    Some(&b),
                    frame(900., if simultaneous { 2020. } else { 2000. }, initial),
                );
                let p = seq.step(Some(&rest), frame(916., 2000., next));
                let mut s = request(
                    &p,
                    Candidate {
                        id: "old-return".into(),
                        owner: Some(owner),
                        rect,
                        pixels: 2048 * 1024,
                        ..tile(true, true, true)
                    },
                );
                let r = s.resources.as_mut().unwrap();
                r.viewport_pixels = 1376 * 946 * 4;
                r.optional_pixel_limit = Some(3 * 1024 * 1024);
                for col in 0..3 {
                    let x = col as f64 * 964.;
                    let ready = warm || col != incoming;
                    s.candidates.push(Candidate {
                        id: format!("strip-{col}"),
                        rect: [x, 0., x + 964., 543.],
                        pixels: 1928 * 1086,
                        ..tile(ready, ready, ready)
                    });
                }
                let d = schedule(s, &mut seq.activity, Some(&p), false, false).unwrap();
                assert!(d.optional_pixels <= 3 * 1024 * 1024);
                let swipe = initial != next && !simultaneous;
                assert_eq!(
                    d.admitted.contains(&0),
                    !swipe,
                    "{owner} {next} {simultaneous}"
                );
                if swipe {
                    assert_eq!(
                        d.incoming_first_draw,
                        (!warm).then_some(1 + incoming),
                        "{next}"
                    );
                    assert_eq!(d.admitted.len(), 3);
                }
            }
        }
    }

    #[test]
    fn tablet_crossing_keeps_an_unfinished_lead_selected_through_a_reversal() {
        for (start, y, incoming, pause) in [
            (470., 512., 3, false),
            (510., 550., 3, false),
            (510., 550., 3, true),
            (549., 550., 3, false),
            (550., 590., 3, false),
            (630., 590., 0, false),
            (590., 550., 0, false),
            (590., 550., 0, true),
            (550., 512., 0, false),
        ] {
            let mut seq = Sequence::default();
            let first = seq.step(None, tablet_view(0., start));
            let mut p = seq.step(Some(&first), tablet_view(16., y));
            if pause {
                p = seq.step(Some(&p), tablet_view(500., y));
            }
            let result =
                tablet_decision(&p, |i| tile(i < 8, i < 8 && i != incoming * 2 + 1, false));
            let mut indices = result.admitted;
            indices.sort_unstable();
            assert_eq!(indices, (0..8).collect::<Vec<_>>(), "{start} -> {y}");
            assert_eq!(result.incoming_first_draw, Some(incoming * 2 + 1));
            assert_eq!(result.backing_pixels, 4 * 1376 * 512 * 4);
            assert_eq!(result.optional_pixels, 2 * 1376 * 512 * 4);
            assert!(result.borrowed.is_empty());
        }
    }

    #[test]
    fn tablet_motion_prepares_both_halves_before_entry_and_on_return() {
        // The viewport straddles three rows for most of the route. At the
        // narrower seam it sees just two. Carry installed leases through
        // each decision so an eviction costs the whole first draw again.
        for step in [10., 50.] {
            let mut seq = Sequence::default();
            let mut previous = None;
            let mut admitted_at = [None; 12];
            let steps = (1250. / step) as usize;
            for frame in 0..=steps * 2 {
                let y = frame.min(steps * 2 - frame) as f64 * step;
                let now = frame as f64 * 25.;
                let p = seq.step(previous.as_ref(), tablet_view(now, y));
                let result = tablet_decision(&p, |i| {
                    let start = admitted_at[i];
                    let ready = start.is_some_and(|at| now - at >= 100.);
                    tile(start.is_some(), ready, false)
                });
                assert!(result.backing_pixels <= 4 * 1376 * 512 * 4);
                for (i, start) in admitted_at.iter_mut().enumerate() {
                    if result.admitted.contains(&i) {
                        start.get_or_insert(if frame == 0 { -100. } else { now });
                    } else {
                        *start = None;
                    }
                    let top = (i / 2) as f64 * 512.;
                    if top < y + 946. && top + 512. > y {
                        assert!(
                            start.is_some_and(|at| now - at >= 100.),
                            "step {step} frame {frame} y={y}: tile {i} admitted at {start:?}"
                        );
                    }
                }
                previous = Some(p);
            }
        }
    }

    #[test]
    fn phone_strip_allowance_is_opt_in_and_capped_at_the_viewport() {
        let p = Sequence::default().step(None, view(0., 0.));
        let tile_pixels = 2 * 1024 * 1024;
        for (reserve, viewport_pixels, expected) in [
            (false, 3_152_160, tile_pixels),
            (true, 3_152_160, tile_pixels + 128 * 1024),
            (true, 2_100_000, 2_100_000),
            (true, 900_000, 900_000),
        ] {
            let mut snapshot = request(&p, tile(false, false, false));
            snapshot.resources.as_mut().unwrap().viewport_pixels = viewport_pixels;
            let decision = schedule(
                snapshot,
                &mut ScrollActivityTracker::default(),
                Some(&p),
                true,
                reserve,
            )
            .unwrap();
            assert_eq!(decision.optional_limit, expected);
            assert!(decision.borrowed.is_empty());
        }
    }

    fn phone_view(now: f64, y: f64) -> PreparationSnapshot {
        let screen = [0., 0., 440., 796.];
        let mut plan = view(now, y);
        plan.viewport = screen;
        plan.hosts = vec![host(PARENT, None, screen, y, [440., 9000.])];
        plan
    }

    fn phone_rows(p: &PreparedTransaction, rows: std::ops::RangeInclusive<u32>) -> Snapshot {
        let mut s = request(p, tile(false, false, false));
        s.resources.as_mut().unwrap().viewport_pixels = 440 * 796 * 9;
        s.candidates = rows
            .map(|i| {
                let top = f64::from(i * 529);
                Candidate {
                    id: format!("row-{i}"),
                    owner: Some(PARENT),
                    layer_id: Some(1),
                    rect: [0., top, 440., top + 529.],
                    pixels: 440 * 529 * 9,
                    ..tile(true, true, false)
                }
            })
            .collect();
        s
    }

    fn phone_crossing(y: f64, top: f64, x: f64) -> (Sequence, PreparedTransaction, Snapshot) {
        let frame = |now, y, x| {
            let mut s = phone_view(now, y);
            let mut strip = host(
                SHELF,
                Some(PARENT),
                [0., top - y, 440., top - y + 568.],
                0.,
                [4800., 568.],
            );
            strip.offset = [x, 0.];
            strip.observed = strip.offset;
            s.hosts.push(strip);
            s
        };
        let mut seq = Sequence::default();
        let start = seq.step(None, frame(0., y - 64., 200.));
        let p = seq.step(Some(&start), frame(16., y, x));
        let mut s = phone_rows(&p, 2..=4);
        s.candidates[2].retained = false;
        s.candidates[2].ready = false;
        for col in 0..2 {
            let left = col as f64 * 410.;
            s.candidates.push(Candidate {
                id: format!("strip-{col}"),
                rect: [left, 0., left + 410., 568.],
                pixels: 410 * 568 * 9,
                ..tile(false, false, false)
            });
        }
        (seq, p, s)
    }

    #[test]
    fn phone_loader_extends_full_page_rows_one_submission_at_a_time() {
        let mut seq = Sequence::default();
        let mut p = seq.step(None, phone_view(0., 0.));
        for (ready, priming, count, incoming) in [
            (2, true, 3, Some(2)),
            (3, true, 4, Some(3)),
            (4, true, 5, Some(4)),
            (5, true, 5, None),
            (3, false, 3, None),
            (4, false, 4, None),
            (5, false, 5, None),
        ] {
            p.prime_page_rows = priming;
            let mut s = phone_rows(&p, 0..=5);
            s.idle_before_scroll = priming;
            for (i, c) in s.candidates.iter_mut().enumerate() {
                c.ready = i < ready;
                c.retained = i < ready;
                c.published = i < ready;
            }
            let decision = schedule(s, &mut seq.activity, Some(&p), true, true).unwrap();
            assert_eq!(
                decision.admitted,
                (0..count).collect::<Vec<_>>(),
                "{ready}, {priming}"
            );
            assert_eq!(decision.incoming_first_draw, incoming);
            assert_eq!(decision.optional_pixels, (count as u64 - 2) * 440 * 529 * 9);
            assert!(decision.optional_pixels <= decision.optional_limit);
            assert!(decision.borrowed.is_empty());
        }
    }

    #[test]
    fn only_an_opted_in_first_descent_keeps_the_loader_rows() {
        let mut seq = Sequence::default();
        let mut start = seq.step(None, phone_view(0., 0.));
        let rows = |p: &PreparedTransaction, activity: &mut ScrollActivityTracker| {
            schedule(phone_rows(p, 0..=5), activity, Some(p), true, true)
                .unwrap()
                .admitted
        };
        assert_eq!(rows(&start, &mut seq.activity), vec![0, 1, 2]);
        start.prime_page_rows = true;
        assert_eq!(rows(&start, &mut seq.activity), vec![0, 1, 2, 3, 4]);
        let mut resize = phone_view(16., 0.);
        resize.hosts[0].viewport[1] -= 1.;
        let mut longer = phone_view(16., 0.);
        longer.hosts[0].content = Some([440., 9500.]);
        for next in [resize, longer, phone_view(16., 796.)] {
            let changed = Sequence::default().step(Some(&start), next);
            assert!(changed.initial_rows.get().is_none());
        }
        let moving = seq.step(Some(&start), phone_view(16., 160.));
        assert!(rows(&moving, &mut seq.activity).contains(&4));
        let back = seq.step(Some(&moving), phone_view(32., 0.));
        assert!(back.initial_rows.get().is_none());
        let again = seq.step(Some(&back), phone_view(48., 160.));
        assert!(!rows(&again, &mut seq.activity).contains(&4));
    }

    #[test]
    fn phone_loader_page_rows_yield_to_reserves_and_other_layers() {
        let mut seq = Sequence::default();
        let mut p = seq.step(None, phone_view(0., 0.));
        p.prime_page_rows = true;
        for mode in [
            "retiring", "slots", "partial", "gap", "layer", "dirty", "renderer",
        ] {
            let mut s = phone_rows(&p, 0..=4);
            s.idle_before_scroll = true;
            for row in &mut s.candidates[3..] {
                row.retained = false;
                row.ready = false;
            }
            match mode {
                "retiring" => s.resources.as_mut().unwrap().unreleased_pixels = 1,
                "slots" => s.capacity = 7,
                "partial" => s.candidates[3].rect[2] = 220.,
                "gap" => s.candidates[3].rect[1] += 1.,
                "layer" => s.candidates[3].layer_id = Some(2),
                "dirty" => s.candidates[0].ready = false,
                _ => {}
            }
            let d = schedule(s, &mut seq.activity, Some(&p), true, mode != "renderer").unwrap();
            assert!(d.admitted.iter().all(|&i| i < 3), "{mode}");
        }
    }

    #[test]
    fn a_second_phone_row_uses_spare_room_only_after_the_first_submission() {
        let mut seq = Sequence::default();
        let start = seq.step(None, phone_view(0., 1022.));
        let p = seq.step(Some(&start), phone_view(16., 1150.));
        for mode in [
            "ready",
            "pending",
            "unreleased",
            "other",
            "idle",
            "split",
            "narrow",
            "other-layer",
        ] {
            let mut s = phone_rows(&p, 2..=5);
            s.candidates[2].ready = mode != "pending";
            s.candidates[3].retained = false;
            s.candidates[3].ready = false;
            s.idle_before_scroll = mode == "idle";
            match mode {
                "split" => {
                    s.candidates[2].rect[2] = 220.;
                    s.candidates[3].rect = [220., 2116., 440., 2645.];
                }
                "narrow" => s.candidates[3].rect[2] = 220.,
                "other-layer" => s.candidates[3].layer_id = Some(2),
                _ => {}
            }
            if mode == "unreleased" {
                s.resources.as_mut().unwrap().unreleased_pixels = 1;
            }
            let d = schedule(s, &mut seq.activity, Some(&p), true, mode != "other").unwrap();
            assert!(d.admitted.contains(&2));
            assert_eq!(d.admitted.contains(&3), mode == "ready", "{mode}");
            if mode == "ready" {
                assert_eq!(d.incoming_first_draw, Some(3));
            }
        }
    }

    #[test]
    fn full_phone_rows_follow_the_rebased_content_interval() {
        let frame = |now, y| {
            let mut s = phone_view(now, y);
            let page = &mut s.hosts[0];
            page.content_origin[0] = -80.;
            page.offset[0] = -80.;
            s
        };
        let mut seq = Sequence::default();
        let start = seq.step(None, frame(0., 1022.));
        let p = seq.step(Some(&start), frame(16., 1150.));
        for left in [-80., 0.] {
            let mut s = phone_rows(&p, 2..=5);
            for row in &mut s.candidates {
                row.rect[0] = left;
                row.rect[2] = left + 440.;
            }
            let d = schedule(s, &mut seq.activity, Some(&p), true, true).unwrap();
            assert_eq!(d.admitted.contains(&3), left == -80.);
        }
    }

    #[test]
    fn a_phone_reversal_can_keep_both_prepared_rows_without_starting_a_cold_return() {
        let mut seq = Sequence::default();
        let view = |now, y| {
            let mut s = phone_view(now, y);
            s.hosts[0].content = Some([440., 7270.]);
            s
        };
        let p = seq.step(None, view(0., 6346.));
        let bottom = seq.step(Some(&p), view(16., 6474.));
        for prepared in [false, true] {
            let mut s = phone_rows(&bottom, 10..=13);
            s.candidates[0].ready = prepared;
            s.candidates[0].retained = prepared;
            let d = schedule(s, &mut seq.activity, Some(&bottom), true, true).unwrap();
            assert_eq!(d.ranks[0].coverage, Coverage::ReversalNear as u8);
            assert!(d.admitted.contains(&1));
            assert_eq!(d.admitted.contains(&0), prepared);
            assert_eq!(d.incoming_first_draw, None);
        }
    }

    #[test]
    fn phone_turn_keeps_a_submitted_row_while_the_new_lead_is_blank() {
        let mut seq = Sequence::default();
        let a = seq.step(None, phone_view(0., 1750.));
        let b = seq.step(Some(&a), phone_view(16., 1905.));
        let turn = seq.step(Some(&b), phone_view(23., 1727.));
        for mode in [
            "ready",
            "cold",
            "pending",
            "other-layer",
            "retiring",
            "other",
        ] {
            let mut s = phone_rows(&turn, 2..=5);
            s.candidates[0].retained = false;
            s.candidates[0].ready = false;
            s.candidates[3].retained = mode != "cold";
            s.candidates[3].ready = !matches!(mode, "cold" | "pending");
            if mode == "other-layer" {
                s.candidates[3].layer_id = Some(2);
            }
            if mode == "retiring" {
                s.resources.as_mut().unwrap().unreleased_pixels = 1;
            }
            let d = schedule(s, &mut seq.activity, Some(&turn), true, mode != "other").unwrap();
            if mode == "other" {
                // With only the shared reserve the return still wins the slot.
                assert_eq!(d.incoming_first_draw, None);
                assert!(d.admitted.contains(&3));
                assert!(!d.admitted.contains(&0));
                continue;
            }
            assert_eq!(d.incoming_first_draw, Some(0), "{mode}");
            assert_eq!(d.admitted.contains(&3), mode == "ready", "{mode}");
        }
    }

    #[test]
    fn a_continuing_phone_scroll_restores_the_second_forward_row() {
        let mut seq = Sequence::default();
        let a = seq.step(None, phone_view(0., 1750.));
        let b = seq.step(Some(&a), phone_view(16., 1905.));
        let mut view = b;
        for (now, offset, keep_return) in [(23., 1727., true), (31., 1660., false)] {
            view = seq.step(Some(&view), phone_view(now, offset));
            // Row 2 already has pixels. The second neighbor slot can cover
            // either a return to 5 or the first draw of row 1.
            let mut rows = phone_rows(&view, 1..=5);
            rows.candidates[0].retained = false;
            rows.candidates[0].ready = false;
            let d = schedule(rows, &mut seq.activity, Some(&view), true, true).unwrap();
            assert!(d.admitted.contains(&1));
            assert_eq!(d.admitted.contains(&4), keep_return, "offset {offset}");
            assert_eq!(d.admitted.contains(&0), !keep_return, "offset {offset}");
        }
    }

    #[test]
    fn a_phone_turn_preserves_the_submitted_return_through_repeated_polls() {
        let mut seq = Sequence::default();
        let a = seq.step(None, phone_view(0., 1750.));
        let b = seq.step(Some(&a), phone_view(16., 1905.));
        let turn = seq.step(Some(&b), phone_view(129., 1727.));
        let poll = seq.step(Some(&turn), phone_view(165., 1727.));
        assert!(turn.page_turns.contains_key(&PARENT));
        assert_eq!(turn.page_turns, poll.page_turns);
        let rows = phone_rows(&poll, 2..=5);
        let held = schedule(rows, &mut seq.activity, Some(&poll), true, true).unwrap();
        assert!(held.admitted.contains(&0) && held.admitted.contains(&3));
        let expired = seq.step(Some(&poll), phone_view(186., 1727.));
        assert!(expired.page_turns.is_empty());
        let rows = phone_rows(&expired, 2..=5);
        let after = schedule(rows, &mut seq.activity, Some(&expired), true, true).unwrap();
        assert!(after.admitted.contains(&0) && !after.admitted.contains(&3));
        let next_turn = seq.step(Some(&expired), phone_view(191., 1780.));
        assert!(next_turn.page_turns.contains_key(&PARENT));
        let continuing = seq.step(Some(&next_turn), phone_view(196., 1820.));
        assert!(continuing.page_turns.is_empty());
    }

    #[test]
    fn phone_keeps_the_next_page_lease_when_a_nested_tile_arrives_first() {
        let frame = |now, y| {
            let mut view = phone_view(now, y);
            view.hosts.push(host(
                SHELF,
                Some(PARENT),
                [0., 1280. - y, 440., 2076. - y],
                0.,
                [440., 796.],
            ));
            view
        };
        let mut seq = Sequence::default();
        let before = seq.step(None, frame(0., 2239.));
        let p = seq.step(Some(&before), frame(16., 2111.));
        for mode in [
            "pending",
            "ready",
            "cold",
            "split",
            "other-layer",
            "slots",
            "pixels",
            "retiring",
            "other",
        ] {
            // The viewport has just entered row 3. Row 2 was already leased,
            // but the nested pane's bottom tile will enter before it.
            let mut s = phone_rows(&p, 1..=5);
            let row = &mut s.candidates[1];
            row.retained = mode != "cold";
            row.ready = !matches!(mode, "pending" | "cold");
            let resources = s.resources.as_mut().unwrap();
            match mode {
                "split" => row.rect[2] = 220.,
                "other-layer" => row.layer_id = Some(2),
                "slots" => s.capacity = 8,
                "pixels" => resources.viewport_pixels = 1_500_000,
                "retiring" => resources.unavailable_surfaces = 1,
                _ => {}
            }
            s.candidates.push(Candidate {
                rect: [0., 482., 440., 796.],
                pixels: 440 * 314 * 9,
                ..tile(false, false, false)
            });
            let d = schedule(s, &mut seq.activity, Some(&p), true, mode != "other").unwrap();
            assert_eq!(d.ranks[1].coverage, Coverage::MovingAhead as u8);
            assert_eq!(d.incoming_first_draw, Some(5), "{mode}");
            assert!((2..=5).all(|i| d.admitted.contains(&i)), "{mode}");
            assert!(!d.admitted.contains(&0));
            let keep = mode == "ready";
            assert_eq!(d.admitted.contains(&1), keep, "{mode}");
            assert_eq!(d.optional_pixels, 440 * (314 + u64::from(keep) * 529) * 9);
            assert_eq!(d.backing_pixels, 3 * 440 * 529 * 9 + d.optional_pixels);
            assert!(d.optional_pixels <= d.optional_limit);
            assert!(d.borrowed.is_empty());
        }
    }

    #[test]
    fn phone_page_edge_retains_the_drawn_row_beside_a_returning_pane() {
        for mode in [
            "top", "paused", "bottom", "middle", "cold", "pending", "retiring", "other",
        ] {
            let (stop, pane, rows, adjacent) = match mode {
                "bottom" => (8204., 6875., 14..=17, 0),
                "middle" => (529., 1325., 1..=4, 2),
                _ => (0., 796., 0..=3, 2),
            };
            let frame = |now, y| {
                let mut view = phone_view(now, y);
                view.hosts.push(host(
                    SHELF,
                    Some(PARENT),
                    [0., pane - y, 440., pane + 1329. - y],
                    0.,
                    [440., 1329.],
                ));
                view
            };
            let bottom = mode == "bottom";
            let mut seq = Sequence::default();
            let before = seq.step(None, frame(0., stop + if bottom { -104. } else { 104. }));
            let landed = seq.step(Some(&before), frame(16., stop));
            let p = if mode == "paused" {
                seq.step(Some(&landed), frame(576., stop))
            } else {
                landed
            };
            let mut s = phone_rows(&p, rows);
            let row = &mut s.candidates[adjacent];
            row.retained = mode != "cold";
            row.ready = !matches!(mode, "cold" | "pending");
            row.displayed = row.ready;
            if mode == "retiring" {
                s.resources.as_mut().unwrap().unavailable_surfaces = 1;
            }
            let y = if bottom { 847. } else { 0. };
            s.candidates.push(Candidate {
                rect: [0., y, 440., y + 482.],
                pixels: 440 * 482 * 9,
                ..tile(true, true, true)
            });
            let d = schedule(s, &mut seq.activity, Some(&p), true, mode != "other").unwrap();
            assert_eq!(
                d.ranks[adjacent].coverage,
                Coverage::ReversalNear as u8,
                "{mode}"
            );
            assert_eq!(d.ranks[4].coverage, Coverage::ReversalNear as u8, "{mode}");
            assert!(d.admitted.contains(&4), "{mode}");
            let keep = matches!(mode, "top" | "paused" | "bottom");
            assert_eq!(d.admitted.contains(&adjacent), keep, "{mode}");
            assert_eq!(
                d.optional_pixels,
                440 * (482 + u64::from(keep) * 529) * 9,
                "{mode}"
            );
            assert!(d.optional_pixels <= d.optional_limit);
            assert!(d.borrowed.is_empty());
        }
    }

    #[test]
    fn keeping_a_ready_phone_row_does_not_request_a_second_cold_row() {
        let frame = |now, y| {
            let mut view = phone_view(now, y);
            view.hosts.push(host(
                SHELF,
                Some(PARENT),
                [0., 840. - y, 440., 1636. - y],
                0.,
                [440., 796.],
            ));
            view
        };
        let mut seq = Sequence::default();
        let before = seq.step(None, frame(0., 1788.));
        let p = seq.step(Some(&before), frame(16., 1660.));
        let mut s = phone_rows(&p, 1..=4);
        s.candidates[0].retained = false;
        s.candidates[0].ready = false;
        s.candidates.push(Candidate {
            rect: [0., 482., 440., 796.],
            pixels: 440 * 314 * 9,
            ..tile(false, false, false)
        });
        let d = schedule(s, &mut seq.activity, Some(&p), true, true).unwrap();
        assert_eq!(d.incoming_first_draw, Some(4));
        assert_eq!(d.ranks[0].coverage, Coverage::MovingAhead as u8);
        assert_eq!(d.ranks[1].coverage, Coverage::MovingAhead as u8);
        assert!(d.admitted.contains(&1));
        assert!(!d.admitted.contains(&0));
    }

    #[test]
    fn phone_crossing_prepares_one_column_at_a_time_without_displacing_the_page() {
        for (retained, ready, displayed, expected) in [
            (false, false, false, 3),
            (true, false, false, 3),
            (true, false, true, 2),
            (true, true, false, 4),
        ] {
            let (mut seq, p, mut s) = phone_crossing(1150., 2200., 200.);
            let first = &mut s.candidates[3];
            first.retained = retained;
            first.ready = ready;
            first.displayed = displayed;
            let d = schedule(s, &mut seq.activity, Some(&p), true, true).unwrap();
            assert!(d.ranks[2].distance > 35.);
            assert_eq!(d.incoming_first_draw, Some(expected));
            assert_eq!(&d.admitted[..4], &[0, 1, 2, 3]);
            assert_eq!(d.admitted.contains(&4), ready);
            assert_eq!(d.denied.len(), usize::from(!ready));
            let columns = if ready { 2 } else { 1 };
            assert_eq!(d.optional_pixels, (440 * 529 + columns * 410 * 568) * 9);
            assert_eq!(d.optional_limit, d.optional_pixels);
            assert_eq!(d.backing_pixels, 2 * 440 * 529 * 9 + d.optional_pixels);
            assert!(d.borrowed.is_empty());
        }
    }

    #[test]
    fn phone_crossing_keeps_submitted_pair_over_a_new_return() {
        for mode in ["new", "retained", "front", "pending", "budget"] {
            let (mut seq, p, mut s) = phone_crossing(1150., 2200., 200.);
            for column in &mut s.candidates[3..] {
                column.retained = true;
                column.ready = mode != "pending";
            }
            s.candidates.push(Candidate {
                id: "return".into(),
                owner: Some(PARENT),
                layer_id: Some(5),
                rect: [0., 1022., 320., 1058.],
                pixels: 320 * 36 * 9,
                ..tile(mode == "retained", false, mode == "front")
            });
            if mode == "budget" {
                s.resources.as_mut().unwrap().viewport_pixels -= 15_000;
            }
            let d = schedule(s, &mut seq.activity, Some(&p), true, true).unwrap();
            assert_eq!(d.ranks[5].coverage, 2);
            assert_eq!(
                d.admitted.contains(&4),
                mode == "new",
                "{mode} {:?}",
                d.admitted
            );
            assert_eq!(d.admitted.contains(&5), mode != "new", "{mode}");
            assert_eq!(
                d.incoming_first_draw,
                Some(if mode == "pending" { 3 } else { 2 })
            );
            assert!(d.borrowed.is_empty());
            let last = if mode == "new" { 410 * 568 } else { 320 * 36 };
            assert_eq!(d.optional_pixels, (440 * 529 + 410 * 568 + last) * 9);
            assert_eq!(d.backing_pixels, 2 * 440 * 529 * 9 + d.optional_pixels);
            assert!(d.optional_pixels <= d.optional_limit);
        }
    }

    #[test]
    fn phone_counts_pending_strip_columns_in_the_ordinary_reserve() {
        for ready in [false, true] {
            let (mut seq, p, mut s) = phone_crossing(1150., 2050., 200.);
            s.candidates[3].ready = ready;
            s.candidates[3].retained = ready;
            let d = schedule(s, &mut seq.activity, Some(&p), true, true).unwrap();
            assert!(d.admitted.contains(&3));
            assert_eq!(d.admitted.contains(&4), ready);
        }
        let (mut seq, p, mut s) = phone_crossing(1150., 2600., 200.);
        s.candidates[3].retained = true;
        let d = schedule(s, &mut seq.activity, Some(&p), true, true).unwrap();
        assert_eq!(d.incoming_first_draw, Some(2));
    }

    #[test]
    fn mirrored_page_motion_uses_the_visible_approach_edge() {
        let frame = |now, y| {
            let mut s = phone_view(now, y);
            s.hosts[0].basis[3] = -1.;
            let bottom = y - 1220.;
            s.hosts.push(host(
                SHELF,
                Some(PARENT),
                [0., bottom - 568., 440., bottom],
                0.,
                [4800., 568.],
            ));
            s
        };
        let mut seq = Sequence::default();
        let start = seq.step(None, frame(0., 1086.));
        let p = seq.step(Some(&start), frame(16., 1150.));
        assert_eq!(
            p.approaching_strip(&tile(false, false, false), &seq.activity),
            Some(PARENT)
        );
    }

    #[test]
    fn clipped_scrollbar_crossing_keeps_both_prepared_columns() {
        let frame = |now, y| {
            let mut s = phone_view(now, y);
            let top = 3730. - y;
            let mut strip = host(
                SHELF,
                Some(PARENT),
                [0., top, 440., top + 580.],
                0.,
                [4800., 568.],
            );
            strip.intermediate_clip = Some([0., top, 440., top + 568.]);
            strip.offset = [200., 0.];
            strip.observed = strip.offset;
            s.hosts.push(strip);
            s
        };
        let mut seq = Sequence::default();
        let start = seq.step(None, frame(0., 4368.));
        let p = seq.step(Some(&start), frame(16., 4304.));
        assert!(!p.plans[&SHELF].required.has_area());
        let mut s = phone_rows(&p, 7..=9);
        for col in 0..2 {
            let left = col as f64 * 410.;
            s.candidates.push(Candidate {
                id: format!("strip-{col}"),
                rect: [left, 0., left + 410., 568.],
                pixels: 410 * 568 * 9,
                ..tile(true, true, true)
            });
        }
        let d = schedule(s, &mut seq.activity, Some(&p), true, true).unwrap();
        assert!(d.admitted.contains(&3) && d.admitted.contains(&4));
    }

    #[test]
    fn phone_crossing_keeps_imminent_page_work_and_visible_or_moving_strips_in_order() {
        // The first 64 px in 16 ms establishes a 2 px/ms prediction.
        for (y, top, x, count) in [
            (1252., 2200., 200., 4), // Page row in 34 ms.
            (1150., 2200., 240., 3), // Simultaneous sideways gesture.
            (1150., 1920., 200., 5), // Both columns already visible.
        ] {
            let (mut seq, p, s) = phone_crossing(y, top, x);
            let d = schedule(s, &mut seq.activity, Some(&p), true, true).unwrap();
            assert_eq!(d.incoming_first_draw, Some(2));
            assert_eq!(d.admitted.len(), count);
        }
    }

    #[test]
    fn phone_crossing_requires_spare_slots_and_pixels_after_all_ordinary_grants() {
        for mode in [
            "slots",
            "pixels",
            "optional",
            "retiring",
            "unreleased",
            "startup",
            "other",
        ] {
            let (mut seq, p, mut s) = phone_crossing(1150., 2200., 200.);
            let r = s.resources.as_mut().unwrap();
            match mode {
                "slots" => s.capacity = 7,
                "pixels" => s.candidates[0].pixels = 56 * 1024 * 1024,
                "optional" => r.optional_pixel_limit = Some(MOBILE_TILE_PIXELS),
                "retiring" => r.unavailable_surfaces = 1,
                "unreleased" => r.unreleased_pixels = 1,
                "startup" => s.idle_before_scroll = true,
                _ => {}
            }
            let d = schedule(s, &mut seq.activity, Some(&p), true, mode != "other").unwrap();
            assert_eq!(d.admitted, [0, 1, 2], "{mode}");
            assert_eq!(d.incoming_first_draw, Some(2), "{mode}");
            assert!(d.borrowed.is_empty());
        }

        let (mut seq, p, mut s) = phone_crossing(1150., 2200., 200.);
        s.resources = None;
        let d = schedule(s, &mut seq.activity, Some(&p), true, true).unwrap();
        assert_eq!(d.admitted.len(), 5);
        assert_eq!(d.incoming_first_draw, Some(2));

        let (mut seq, p, mut s) = phone_crossing(1150., 2200., 200.);
        s.capacity = 1;
        let d = schedule(s, &mut seq.activity, Some(&p), true, true).unwrap();
        assert!(d.overloaded);
        assert_eq!(d.incoming_first_draw, None);
        assert_eq!(d.optional_pixels, 0);
    }

    #[test]
    fn a_landed_shelf_can_prepare_the_closest_side_after_page_work() {
        for mode in [
            "ready", "clipped", "pressure", "pending", "moving", "budget", "tablet", "partial",
            "parked", "cold",
        ] {
            let frame = |now, y| {
                let mut view = phone_view(now, y);
                let top = if mode == "partial" { -1. } else { 100. };
                let mut shelf = host(
                    SHELF,
                    Some(PARENT),
                    [0., top, 440., top + 568.],
                    0.,
                    [4800., 568.],
                );
                if mode == "clipped" {
                    shelf.intermediate_clip = Some([0., top, 440., top + 556.]);
                }
                shelf.offset[0] = 610.;
                shelf.observed[0] = 610.;
                view.hosts.push(shelf);
                view
            };
            let mut seq = Sequence::default();
            let a = seq.step(None, frame(0., 1086.));
            let b = seq.step(Some(&a), frame(16., 1150.));
            let now = match mode {
                "moving" => 25.,
                "parked" | "cold" => 500.,
                _ => 54.,
            };
            let p = seq.step(Some(&b), frame(now, 1150.));
            let mut s = phone_rows(&p, 2..=5);
            for col in 0..4 {
                let x = f64::from(col * 410);
                let visible = col == 1 || col == 2;
                s.candidates.push(Candidate {
                    id: format!("strip-{col}"),
                    rect: [x, 0., x + 410., 568.],
                    pixels: 410 * 568 * 9,
                    ..tile(visible, visible, visible)
                });
            }
            match mode {
                "pressure" => s.resources.as_mut().unwrap().unreleased_pixels = 1,
                "budget" => s.capacity = 9,
                "parked" => {
                    s.candidates[7].retained = true;
                    s.candidates[7].ready = true;
                }
                "pending" => s.candidates[2].ready = false,
                _ => {}
            }
            let d = schedule(s, &mut seq.activity, Some(&p), true, mode != "tablet").unwrap();
            assert!(d.admitted.contains(&2));
            assert!(!d.admitted.contains(&4), "{mode}");
            assert_eq!(
                d.admitted.contains(&7),
                matches!(mode, "ready" | "clipped" | "parked"),
                "{mode}: {:?}",
                d.admitted
            );
            if matches!(mode, "ready" | "clipped") {
                assert_eq!(d.incoming_first_draw, Some(7));
            }
        }
    }

    #[test]
    fn a_fast_phone_shelf_can_keep_its_return_while_drawing_the_next_column() {
        let frame = |now, x| {
            let mut s = phone_view(now, 1150.);
            let mut shelf = host(
                SHELF,
                Some(PARENT),
                [0., 100., 440., 668.],
                0.,
                [4800., 568.],
            );
            shelf.offset[0] = x;
            shelf.observed[0] = x;
            s.hosts.push(shelf);
            s
        };
        for mode in [
            "fast", "slow", "pending", "split", "cold", "pressure", "cap", "button", "busy",
            "limit", "over",
        ] {
            let mut seq = Sequence::default();
            let first = seq.step(None, frame(0., if mode == "slow" { 938. } else { 780. }));
            let p = seq.step(Some(&first), frame(16., 980.));
            let mut s = phone_rows(&p, 2..=3);
            for col in 1..=6 {
                let left = col as f64 * 410.;
                let ready = match col {
                    1 => mode != "cold",
                    2 | 3 => true,
                    4 => mode != "pending",
                    _ => false,
                };
                s.candidates.push(Candidate {
                    id: format!("column-{col}"),
                    layer_id: Some(2),
                    rect: [
                        left,
                        0.,
                        left + 410.,
                        if mode == "split" { 284. } else { 568. },
                    ],
                    pixels: 410 * 568 * 9,
                    ..tile(ready, ready, false)
                });
            }
            let controls = match mode {
                "button" | "busy" => vec![112 * 34 * 9],
                "limit" | "over" => vec![
                    PHONE_STRIP_PIXELS / 2,
                    PHONE_STRIP_PIXELS / 2 + u64::from(mode == "over"),
                ],
                _ => vec![],
            };
            for (i, &pixels) in controls.iter().enumerate() {
                s.candidates.push(Candidate {
                    id: format!("button-{i}"),
                    owner: Some(PARENT),
                    layer_id: Some(3 + i),
                    rect: [0., 1100., 112., 1134.],
                    pixels,
                    ..tile(true, mode != "busy", false)
                });
            }
            let r = s.resources.as_mut().unwrap();
            if mode == "pressure" {
                r.unreleased_pixels = 1;
            }
            if mode == "cap" {
                r.optional_pixel_limit = Some(MOBILE_TILE_PIXELS);
            }
            let d = schedule(s, &mut seq.activity, Some(&p), true, true).unwrap();
            for i in 0..controls.len() {
                assert!(d.admitted.contains(&(8 + i)), "{mode} missing button");
            }
            if mode == "cap" {
                // An explicit platform limit keeps its own neighbor order.
                assert!(d.optional_pixels <= MOBILE_TILE_PIXELS);
                assert!(!d.admitted.contains(&6));
                assert!(d.admitted.contains(&2) || d.admitted.contains(&5));
                continue;
            }
            assert!(d.admitted.contains(&5), "{mode} missing nearest");
            assert_eq!(
                d.admitted.contains(&6),
                matches!(mode, "fast" | "cold"),
                "{mode} forward"
            );
            assert_eq!(
                d.admitted.contains(&2),
                matches!(mode, "fast" | "slow" | "pending" | "button" | "limit"),
                "{mode} return"
            );
            assert!(!d.admitted.contains(&7));
            if mode == "fast" {
                assert_eq!(d.incoming_first_draw, Some(6));
                assert_eq!(d.optional_pixels, 3 * 410 * 568 * 9);
            }
        }
    }

    fn phone_shelf_view(now: f64, y: f64, x: f64) -> PreparationSnapshot {
        let mut s = phone_view(now, y);
        let top = 1250. - y;
        let mut shelf = host(
            SHELF,
            Some(PARENT),
            [0., top, 440., top + 568.],
            0.,
            [4800., 568.],
        );
        shelf.offset = [x, 0.];
        shelf.observed = shelf.offset;
        s.hosts.push(shelf);
        s
    }

    fn phone_column(col: u32, ready: bool) -> Candidate {
        let left = f64::from(col * 410);
        Candidate {
            id: format!("column-{col}"),
            layer_id: Some(2),
            rect: [left, 0., left + 410., 568.],
            pixels: 410 * 568 * 9,
            ..tile(ready, ready, false)
        }
    }

    #[test]
    fn slow_phone_swipe_uses_spare_room_after_ordinary_work() {
        for (pause, ready, page_pending, pressure, expected) in [
            (0., false, false, false, true),
            (0., true, false, false, true),
            (0., false, true, false, false),
            (0., false, false, true, false),
            (64., false, false, false, false),
            (64., true, false, false, true),
        ] {
            let mut seq = Sequence::default();
            let start = seq.step(None, phone_shelf_view(0., 1150., 974.));
            let mut p = seq.step(Some(&start), phone_shelf_view(16., 1150., 980.));
            if pause > 0. {
                p = seq.step(Some(&p), phone_shelf_view(16. + pause, 1150., 980.));
            }
            let mut s = phone_rows(&p, 2..=4);
            s.candidates[2].ready = !page_pending;
            s.resources.as_mut().unwrap().unreleased_pixels = u64::from(pressure);
            s.candidates
                .extend((2..=5).map(|col| phone_column(col, col < 4 || ready)));
            let d = schedule(s, &mut seq.activity, Some(&p), true, true).unwrap();
            assert_eq!(d.ranks[5].coverage, Coverage::StationaryNear as u8);
            assert!(d.admitted.contains(&2));
            assert_eq!(
                d.admitted.contains(&5),
                expected,
                "pause={pause} ready={ready} page_pending={page_pending} pressure={pressure}"
            );
            assert!(!d.admitted.contains(&6));
            assert_eq!(d.incoming_first_draw == Some(5), expected && !ready);
        }
    }

    #[test]
    fn a_slow_phone_shelf_can_prepare_a_column_while_keeping_its_return() {
        for (busy, button) in [(false, false), (false, true), (true, true)] {
            let mut seq = Sequence::default();
            let start = seq.step(None, phone_shelf_view(0., 1150., 1159.));
            let p = seq.step(Some(&start), phone_shelf_view(16., 1150., 1160.));
            let mut s = phone_rows(&p, 2..=3);
            s.candidates[0].ready = !busy;
            s.candidates
                .extend((1..=5).map(|col| phone_column(col, col < 4)));
            if button {
                s.candidates.push(Candidate {
                    id: "button".into(),
                    owner: Some(PARENT),
                    layer_id: Some(3),
                    rect: [0., 1100., 112., 1134.],
                    pixels: 112 * 34 * 9,
                    ..tile(true, true, false)
                });
            }
            let d = schedule(s, &mut seq.activity, Some(&p), true, true).unwrap();
            assert_eq!(d.ranks[2].coverage, Coverage::ReversalNear as u8);
            assert_eq!(d.ranks[5].coverage, Coverage::StationaryNear as u8);
            assert!(d.admitted.contains(&2));
            assert_eq!(d.admitted.contains(&5), !busy);
            assert!(!d.admitted.contains(&6));
            assert_eq!(d.incoming_first_draw == Some(5), !busy);
        }
    }

    #[test]
    fn active_phone_shelf_keeps_both_neighbors_across_a_prediction_dip() {
        let mut seq = Sequence::default();
        let start = seq.step(None, phone_shelf_view(0., 1100., 942.));
        let page = seq.step(Some(&start), phone_shelf_view(16., 1150., 942.));
        let mut p = seq.step(Some(&page), phone_shelf_view(320., 1150., 942.));

        // A slower sample puts the next column just beyond the 250 ms
        // horizon. The closer page return should win only when the page moves.
        for (now, y, x, expected) in [
            (336., 1150., 974., Coverage::MovingAhead),
            (352., 1150., 980., Coverage::StationaryNear),
            (368., 1160., 980., Coverage::StationaryNear),
        ] {
            p = seq.step(Some(&p), phone_shelf_view(now, y, x));
            for page_ready in [true, false] {
                let mut s = phone_rows(&p, 1..=3);
                s.candidates[0].retained = page_ready;
                s.candidates[0].ready = page_ready;
                s.candidates
                    .extend((1..=4).map(|col| phone_column(col, true)));
                let d = schedule(s, &mut seq.activity, Some(&p), true, true).unwrap();
                assert_eq!(d.ranks[0].coverage, Coverage::ReversalNear as u8);
                assert_eq!(d.ranks[3].coverage, Coverage::ReversalNear as u8);
                assert!(d.ranks[0].distance < d.ranks[3].distance);
                assert_eq!(d.ranks[6].coverage, expected as u8);
                let page_moving = y != 1150.;
                assert_eq!(
                    p.moving_shelf_lead(SHELF, phone_column(4, false).rect, &seq.activity),
                    !page_moving
                );
                assert!(!p.moving_shelf_lead(SHELF, phone_column(1, true).rect, &seq.activity));
                assert_eq!(d.admitted.contains(&0), page_moving, "{now}");
                assert_eq!(d.admitted.contains(&3), !page_moving, "{now}");
                assert_eq!(d.admitted.contains(&6), !page_moving, "{now}");
            }
        }
    }

    #[test]
    fn phone_turn_funds_the_moving_strip_while_the_page_prediction_lingers() {
        // At 3x density the reserve fits either the approaching page row or
        // one more column of the strip. The last page move was 48 ms ago.
        for mode in [
            "turn",
            "ready-page",
            "reverse",
            "both",
            "rest",
            "same-axis",
            "startup",
            "other",
            "tablet",
        ] {
            let mut seq = Sequence::default();
            let mut previous = None;
            let vertical = mode == "same-axis";
            for i in 0..=8usize {
                let step = i.saturating_sub(5);
                let y = if mode == "both" {
                    3400. - (8 - i) as f64 * 16.
                } else {
                    3400. - 5usize.saturating_sub(i) as f64 * 36.8
                };
                let mut s = phone_view(i as f64 * 16., y);
                let top = 3671. - y;
                let mut strip = host(
                    SHELF,
                    Some(PARENT),
                    [0., top, 440., top + 556.],
                    0.,
                    if vertical {
                        [440., 4800.]
                    } else {
                        [4800., 556.]
                    },
                );
                let dx = step as f64 * 19.2;
                strip.offset = match mode {
                    "rest" => [686.5, 0.],
                    "reverse" => [[686.5, 705.7, 665., 615.][step], 0.],
                    "same-axis" => [0., 360. + dx],
                    _ => [686.5 + dx, 0.],
                };
                strip.observed = strip.offset;
                s.hosts.push(strip);
                previous = Some(
                    prepare(
                        s,
                        &mut seq.activity,
                        &mut seq.latency,
                        previous.as_ref(),
                        false,
                    )
                    .unwrap(),
                );
            }
            let p = previous.unwrap();
            let mut s = phone_rows(&p, 6..=8);
            s.candidates[2].retained = mode == "ready-page";
            s.candidates[2].ready = mode == "ready-page";
            s.idle_before_scroll = mode == "startup";
            if mode == "tablet" {
                s.resources.as_mut().unwrap().optional_pixel_limit = Some(3 * 1024 * 1024);
            }
            for i in 0..4 {
                let start = i as f64 * if vertical { 529. } else { 419. };
                let ready = if vertical { i <= 1 } else { i == 1 || i == 2 };
                s.candidates.push(Candidate {
                    id: format!("strip-{i}"),
                    layer_id: Some(2),
                    rect: if vertical {
                        [0., start, 440., start + 529.]
                    } else {
                        [start, 0., start + 419., 556.]
                    },
                    pixels: if vertical {
                        440 * 529 * 9
                    } else {
                        419 * 556 * 9
                    },
                    ..tile(ready, ready, false)
                });
            }
            let d = schedule(
                s,
                &mut seq.activity,
                Some(&p),
                mode != "tablet",
                !matches!(mode, "tablet" | "other"),
            )
            .unwrap();
            for (i, rank) in d.ranks.iter().enumerate() {
                if rank.coverage == Coverage::Visible as u8 {
                    assert!(d.admitted.contains(&i), "{mode}");
                }
            }
            let expected = match mode {
                "turn" | "ready-page" => Some(6),
                "reverse" => Some(3),
                "other" => None, // Both tiles exceed the smaller optional limit.
                _ => Some(2),
            };
            assert_eq!(d.incoming_first_draw, expected, "{mode}");
            if let Some(i @ (3 | 6)) = expected {
                assert_eq!(d.ranks[2].coverage, Coverage::MovingAhead as u8);
                assert!(d.ranks[2].distance < d.ranks[i].distance);
                assert!(!d.admitted.contains(&2));
                assert_eq!(d.optional_pixels, 419 * 556 * 9);
                assert_eq!(d.optional_limit, 2 * 1024 * 1024 + 128 * 1024);
                assert!(d.borrowed.is_empty());
            }
        }
    }

    #[test]
    fn phone_pause_finishes_a_blank_return_only_at_the_head_of_idle_work() {
        let mut seq = Sequence::default();
        let first = seq.step(None, phone_view(0., 940.));
        let motion = seq.step(Some(&first), phone_view(50., 1353.));
        let pause = seq.step(Some(&motion), phone_view(350., 1353.));
        let blank = |p: &PreparedTransaction| {
            let mut s = phone_rows(p, 1..=4);
            s.candidates[0].ready = false;
            s
        };
        let mut run = |p: &PreparedTransaction, s, phone| {
            schedule(s, &mut seq.activity, Some(p), true, phone).unwrap()
        };
        let paused = run(&pause, blank(&pause), true);
        assert_eq!(paused.ranks[0].coverage, Coverage::ReversalNear as u8);
        assert_eq!(paused.incoming_first_draw, Some(0));
        assert_eq!(paused.admitted, run(&pause, blank(&pause), false).admitted);
        assert!(paused.borrowed.is_empty());
        assert!(run(&pause, blank(&pause), false)
            .incoming_first_draw
            .is_none());

        for mode in [
            "visible",
            "front",
            "cold",
            "startup",
            "retiring",
            "submitted",
        ] {
            let mut s = blank(&pause);
            match mode {
                "visible" => s.candidates[2].ready = false,
                "front" => s.candidates[0].displayed = true,
                "cold" => s.candidates[0].retained = false,
                "startup" => s.idle_before_scroll = true,
                "retiring" => s.resources.as_mut().unwrap().unavailable_surfaces = 1,
                "submitted" => s.candidates[0].ready = true,
                _ => unreachable!(),
            }
            assert!(run(&pause, s, true).incoming_first_draw.is_none(), "{mode}");
        }
        let mut moving = phone_rows(&motion, 1..=5);
        moving.candidates[0].ready = false;
        moving.candidates[4].ready = false;
        let forward = run(&motion, moving, true);
        assert_eq!(forward.ranks[4].coverage, Coverage::MovingAhead as u8);
        assert_eq!(forward.incoming_first_draw, Some(4));
    }

    fn decide(p: &PreparedTransaction, s: Snapshot) -> Decision {
        schedule(
            s,
            &mut ScrollActivityTracker::default(),
            Some(p),
            false,
            false,
        )
        .unwrap()
    }

    fn shelf_admission(
        seq: &mut Sequence,
        plan: &PreparedTransaction,
        left: f64,
        retained: bool,
        displayed: bool,
    ) -> bool {
        let mut cell = tile(retained, retained, displayed);
        cell.rect = [left, 0., (left + 100.).min(300.), 40.];
        let snapshot = request(plan, cell);
        let result = schedule(snapshot, &mut seq.activity, Some(plan), false, false).unwrap();
        !result.admitted.is_empty()
    }

    // The farther shelf has the lower ID and is listed first. At y=166 both
    // shelves are outside the six-screen reserve but within the next two.
    const NEAR_SHELF: u32 = 3;

    fn reserve_view(now: f64, y: f64) -> PreparationSnapshot {
        let mut s = view(now, y);
        s.hosts[1].bounds = [0., 1000. - y, 100., 1040. - y];
        s.hosts.push(host(
            NEAR_SHELF,
            Some(PARENT),
            [0., 920. - y, 100., 960. - y],
            0.,
            [300., 40.],
        ));
        s
    }

    fn reserve_plan(seq: &mut Sequence, delta: f64) -> PreparedTransaction {
        let first = seq.step(None, reserve_view(0., 150.));
        let mut p = seq.step(Some(&first), reserve_view(10., 150. + delta));
        assert!(!p.plans[&NEAR_SHELF].prepared.has_area());
        p.extend_nested_reserve(&seq.activity);
        p
    }

    fn reserve_request(p: &PreparedTransaction) -> Snapshot {
        let mut s = request(p, tile(false, false, false));
        s.candidates.push(Candidate {
            id: "near".into(),
            owner: Some(NEAR_SHELF),
            ..tile(false, false, false)
        });
        s.candidates.push(Candidate {
            id: "root".into(),
            owner: None,
            rect: SCREEN,
            pixels: 10_000,
            ..tile(true, true, false)
        });
        s
    }

    #[test]
    fn nested_reserve_waits_for_each_submission_and_never_takes_first_draw() {
        let mut seq = Sequence::default();
        // The first sample uses half the measured speed. 0.8 px/ms over
        // 250 ms is exactly two screen heights.
        let p = reserve_plan(&mut seq, 16.);
        assert_eq!(p.plans[&NEAR_SHELF].prepared, rect(TILE));
        assert!(!p.plans[&NEAR_SHELF].required.has_area());
        let mut run = |s| schedule(s, &mut seq.activity, Some(&p), false, false).unwrap();
        let first = run(reserve_request(&p));
        assert_eq!(first.admitted, [2, 1]);
        assert_eq!(first.ranks[1].coverage, Coverage::FartherPreparation as u8);
        assert!(first.incoming_first_draw.is_none());

        for ready in [false, true] {
            let mut s = reserve_request(&p);
            s.candidates[1].retained = true;
            s.candidates[1].ready = ready;
            let d = run(s);
            assert_eq!(d.admitted, if ready { vec![2, 1, 0] } else { vec![2, 1] });
            assert!(d.incoming_first_draw.is_none());
        }

        let mut s = reserve_request(&p);
        s.candidates[1].displayed = true;
        let d = run(s);
        assert!(!d.admitted.contains(&1));
        assert!(d.display_only.is_empty());
    }

    #[test]
    fn nested_reserve_yields_to_ordinary_work_and_keeps_existing_leases_first() {
        let mut seq = Sequence::default();
        let p = reserve_plan(&mut seq, 16.);
        for case in ["unready", "retiring", "one slot", "denied", "borrow"] {
            let mut s = reserve_request(&p);
            s.candidates[0].retained = true;
            s.candidates[0].ready = true;
            match case {
                "unready" => s.candidates[2].ready = false,
                "retiring" => s.resources.as_mut().unwrap().unavailable_surfaces = 1,
                "one slot" => s.capacity = 6,
                _ => s.candidates.push(Candidate {
                    id: "ordinary".into(),
                    owner: Some(PARENT),
                    rect: [0., 266., 100., 366.],
                    pixels: if case == "denied" {
                        shared::ResidencyPolicy::default().backing_pixels
                    } else {
                        20_000
                    },
                    ..tile(true, true, false)
                }),
            }
            let d = schedule(s, &mut seq.activity, Some(&p), false, false).unwrap();
            assert_eq!(d.admitted[0], 2, "{case}");
            assert_eq!(d.admitted.contains(&1), case == "borrow", "{case}");
            if case == "borrow" {
                assert_eq!(&d.admitted[..2], &[2, 3]);
                assert_eq!(d.borrowed.len(), 2);
                assert_eq!(d.borrowed_other_pixels, 8_000);
                assert_eq!((d.backing_pixels, d.optional_pixels), (38_000, 28_000));
            } else if case != "denied" {
                assert_eq!(d.admitted, [2, 0], "{case}");
            }
        }
    }

    #[test]
    fn nested_reserve_preserves_headroom_even_inside_the_optional_allowance() {
        let mut seq = Sequence::default();
        let p = reserve_plan(&mut seq, 16.);
        for (slots, pixels, fits) in [(6, 24_000, true), (5, 24_000, false), (6, 23_999, false)] {
            let mut s = reserve_request(&p);
            // Unreleased pixels already block new leases. A retained strip
            // still has to fit inside the four-slot and one-screen reserves.
            s.candidates[1].retained = true;
            s.candidates[1].ready = true;
            s.capacity = slots;
            s.resources.as_mut().unwrap().unreleased_pixels =
                shared::ResidencyPolicy::default().backing_pixels - pixels;
            let d = schedule(s, &mut seq.activity, Some(&p), false, false).unwrap();
            assert_eq!(d.admitted.contains(&1), fits, "{slots} {pixels}");
            assert_eq!(d.backing_pixels, if fits { 14_000 } else { 10_000 });
            assert!(d.borrowed.is_empty());
        }
    }

    #[test]
    fn another_cold_strip_needs_room_for_the_next_parent_tile() {
        let mut seq = Sequence::default();
        let p = reserve_plan(&mut seq, 16.);
        for (remaining, fits) in [(10_000, true), (9_999, false)] {
            let mut s = reserve_request(&p);
            s.candidates[1].retained = true;
            s.candidates[1].ready = true;
            // Leave exactly the two strips plus the specified margin below the
            // borrowing ceiling. Only a new assignment needs this extra room.
            s.candidates[2].pixels =
                shared::ResidencyPolicy::default().backing_pixels - 10_000 - 8_000 - remaining;
            let d = decide(&p, s);
            assert_eq!(&d.admitted[..2], &[2, 1]);
            assert_eq!(d.admitted.contains(&0), fits);
        }
    }

    #[test]
    fn fast_motion_keeps_a_submitted_strip_but_reversal_releases_it() {
        let mut seq = Sequence::default();
        let fast = reserve_plan(&mut seq, 17.);
        let mut s = reserve_request(&fast);
        s.candidates[0].retained = true;
        s.candidates[0].ready = true;
        let d = schedule(s, &mut seq.activity, Some(&fast), false, false).unwrap();
        assert_eq!(d.admitted, [2, 0]);

        let mut back = seq.step(Some(&fast), reserve_view(40., 150.));
        back.extend_nested_reserve(&seq.activity);
        assert!(!back.plans[&SHELF].prepared.has_area());
        let mut s = reserve_request(&back);
        s.candidates[0].retained = true;
        s.candidates[0].ready = true;
        let d = schedule(s, &mut seq.activity, Some(&back), false, false).unwrap();
        assert_eq!(d.admitted, [2]);
    }

    #[test]
    fn nested_reserve_waits_for_a_simultaneous_return_on_another_branch() {
        let scene = |now, y, other_y| {
            let mut s = reserve_view(now, y);
            s.hosts.push(host(4, None, SCREEN, other_y, [100., 3000.]));
            s
        };
        let mut seq = Sequence::default();
        let prior = seq.step(None, scene(0., 150., 1300.));
        let mut p = seq.step(Some(&prior), scene(10., 166., 0.));
        p.extend_nested_reserve(&seq.activity);
        assert!(p.plans[&NEAR_SHELF].prepared.has_area());
        let mut s = reserve_request(&p);
        s.candidates.push(Candidate {
            id: "return".into(),
            owner: Some(4),
            rect: [0., 1300., 100., 1400.],
            pixels: 10_000,
            ..tile(true, true, false)
        });
        let d = schedule(s, &mut seq.activity, Some(&p), false, false).unwrap();
        assert_eq!(d.ranks[3].coverage, Coverage::ReadyReturn as u8);
        assert_eq!(d.admitted, [2, 3]);
    }

    #[test]
    fn nested_reserve_excludes_disjoint_motion_and_returning_shelves() {
        let mut seq = Sequence::default();
        let first = seq.step(None, reserve_view(0., 0.));
        let moving = seq.step(Some(&first), reserve_view(100., 60.));
        let mut jump = seq.step(Some(&moving), reserve_view(250., 165.));
        // The preceding advance corroborates forward motion even though
        // the two visible rectangles are disjoint.
        assert_eq!(seq.activity.get(PARENT, jump.now).direction, [0., 1.]);
        assert!(jump.disjoint_scrolls.contains(&PARENT));
        jump.extend_nested_reserve(&seq.activity);
        assert!(!jump.plans[&NEAR_SHELF].prepared.has_area());
        let mut repeated = seq.step(Some(&jump), reserve_view(251., 165.));
        repeated.extend_nested_reserve(&seq.activity);
        assert!(!repeated.plans[&NEAR_SHELF].prepared.has_area());

        let mut seq = Sequence::default();
        let prior = seq.step(None, reserve_view(0., 1000.));
        let jump = seq.step(Some(&prior), reserve_view(10., 150.));
        let mut moving = seq.step(Some(&jump), reserve_view(300., 166.));
        assert!(moving.return_region(SHELF).is_some());
        moving.extend_nested_reserve(&seq.activity);
        assert!(moving.plans[&NEAR_SHELF].prepared.has_area());
        assert!(!moving.plans[&SHELF].prepared.has_area());
    }

    #[test]
    fn visible_shelf_neighbor_can_precede_distant_page_work() {
        for case in [
            "nearby",
            "imminent",
            "far",
            "displayed",
            "ready",
            "startup",
            "jump",
            "other",
        ] {
            let mut seq = Sequence::default();
            seq.latency.observe(&[("queued".into(), 350.)]);
            let first = seq.step(None, view(0., 0.));
            let mut p = seq.step(Some(&first), view(10., 10.));
            let mut s = request(&p, tile(true, true, true));
            let top = if case == "imminent" { 160. } else { 360. };
            let left = if case == "far" { 220. } else { 120. };
            s.candidates.push(Candidate {
                owner: Some(PARENT),
                id: "page-next".into(),
                rect: [0., top, 100., top + 40.],
                ..tile(false, false, false)
            });
            s.candidates.push(Candidate {
                id: "shelf-next".into(),
                rect: [left, 0., left + 100., 40.],
                ..tile(case == "ready", case == "ready", case == "displayed")
            });
            match case {
                "startup" => s.idle_before_scroll = true,
                "jump" => {
                    p.disjoint_scrolls.insert(PARENT);
                }
                "other" => p.prioritize_parent_scroll = false,
                _ => {}
            }
            let d = schedule(s, &mut seq.activity, Some(&p), false, false).unwrap();
            assert_eq!(d.ranks[1].coverage, Coverage::MovingAhead as u8, "{case}");
            assert_eq!(
                d.admitted.len(),
                if case == "far" { 2 } else { 3 },
                "{case}"
            );
            let expected = if case == "nearby" { 2 } else { 1 };
            assert_eq!(
                d.incoming_first_draw,
                Some(expected),
                "{case} page={:?} side={:?}",
                d.ranks[1].distance,
                d.ranks[2].distance
            );
        }
    }

    #[test]
    fn sideways_turn_does_not_expose_the_next_vertical_tile_of_a_tall_shelf() {
        let scene = |now, y| {
            let mut s = view(now, y);
            s.hosts[1] = host(
                SHELF,
                Some(PARENT),
                [0., 20. - y, 100., 220. - y],
                0.,
                [300., 200.],
            );
            s
        };
        let mut seq = Sequence::default();
        seq.latency.observe(&[("queued".into(), 350.)]);
        let first = seq.step(None, scene(0., 0.));
        let p = seq.step(Some(&first), scene(10., 1.));
        let mut s = request(&p, tile(true, true, true));
        s.candidates.push(Candidate {
            owner: Some(PARENT),
            id: "page-next".into(),
            rect: [0., 131., 100., 171.],
            ..tile(false, false, false)
        });
        s.candidates.push(Candidate {
            id: "shelf-below".into(),
            rect: [0., 130., 100., 170.],
            ..tile(false, false, false)
        });
        let d = schedule(s, &mut seq.activity, Some(&p), false, false).unwrap();
        assert_eq!(d.ranks[2].coverage, Coverage::StationaryNear as u8);
        assert_eq!(d.incoming_first_draw, Some(1));
    }

    #[test]
    fn a_wide_stationary_strip_keeps_its_horizontal_parents_reserve() {
        let scene = |now, x: f64| {
            let mut s = view(now, 0.);
            s.hosts[0].content = Some([1000., 100.]);
            s.hosts[0].offset[0] = x;
            s.hosts[0].observed[0] = x;
            // The page exposes only a fraction of the strip, which cannot
            // scroll farther right. Its parent can still expose this tile.
            s.hosts[1] = host(
                SHELF,
                Some(PARENT),
                [-x, 0., 500. - x, 100.],
                0.,
                [600., 100.],
            );
            s.hosts[1].offset[0] = 100.;
            s.hosts[1].observed[0] = 100.;
            s
        };
        let mut seq = Sequence::default();
        let first = seq.step(None, scene(0., 0.));
        let moving = seq.step(Some(&first), scene(10., 4.));
        let paused = seq.step(Some(&moving), scene(500., 4.));
        for p in [&moving, &paused] {
            let mut cell = tile(false, false, false);
            cell.rect = [450., 0., 550., 100.];
            let s = request(p, cell);
            let d = schedule(s, &mut seq.activity, Some(p), false, false).unwrap();
            assert_eq!(d.ranks[0].coverage, Coverage::ForwardReserve as u8);
        }
    }

    #[test]
    fn the_extra_strip_screen_follows_the_page_basis_during_a_short_pause() {
        for sign in [1., -1.] {
            let scene = |now, y: f64| {
                let mut s = view(now, y);
                let top = sign * (1350. - y);
                s.hosts[0].basis[3] = sign;
                s.hosts[1] = host(
                    SHELF,
                    Some(PARENT),
                    [0., top, 100., top + 100.],
                    0.,
                    [300., 100.],
                );
                s.hosts[1].basis[3] = sign;
                s
            };
            let mut seq = Sequence::default();
            let first = seq.step(None, scene(0., 996.));
            let moving = seq.step(Some(&first), scene(10., 1000.));
            let mut previous = moving;
            for (now, expected) in [
                (500., Coverage::ForwardReserve),
                (1600., Coverage::OutsidePreparation),
            ] {
                let p = seq.step(Some(&previous), scene(now, 1000.));
                let mut cell = tile(false, false, false);
                cell.rect = SCREEN;
                let s = request(&p, cell);
                let d = schedule(s, &mut seq.activity, Some(&p), false, false).unwrap();
                assert_eq!(d.ranks[0].coverage, expected as u8, "basis {sign}, t={now}");
                previous = p;
            }
        }
    }

    #[test]
    fn slow_drift_on_a_tall_strip_does_not_start_the_whole_forward_reserve() {
        let scene = |now, x, height| {
            let mut s = view(now, 0.);
            s.hosts[1] = host(
                SHELF,
                Some(PARENT),
                [0., 0., 100., height],
                0.,
                [2000., height],
            );
            s.hosts[1].offset[0] = x;
            s.hosts[1].observed[0] = x;
            s
        };
        let rank = |dx: f64, height, left, case: &str| {
            let mut seq = Sequence::default();
            let start = seq.step(None, scene(0., 800., height));
            let mut p = seq.step(Some(&start), scene(10., 800. + dx, height));
            let mut c = tile(false, false, false);
            c.rect = [left, 0., left + 100., height];
            match case {
                "paused" => p = seq.step(Some(&p), scene(500., 800. + dx, height)),
                "other" => p.prioritize_parent_scroll = false,
                "retained" => c.retained = true,
                "displayed" => c.displayed = true,
                "jump" => {
                    p.disjoint_scrolls.insert(SHELF);
                }
                _ => {}
            }
            let d = schedule(request(&p, c), &mut seq.activity, Some(&p), false, false).unwrap();
            d.ranks[0].coverage
        };
        let outside = Coverage::OutsidePreparation as u8;
        let reserve = Coverage::ForwardReserve as u8;
        for case in ["slow", "paused"] {
            assert_eq!(rank(0.5, 100., 1100., case), outside, "{case}");
            assert_eq!(rank(-0.5, 100., 500., case), outside, "{case}");
        }
        for case in ["other", "retained", "displayed", "jump"] {
            assert_eq!(rank(0.5, 100., 1100., case), reserve, "{case}");
        }
        assert_eq!(rank(0.5, 99., 1100., "short"), reserve);
        assert_eq!(rank(0.5, 100., 800., "visible"), Coverage::Visible as u8);
        assert_eq!(
            rank(0.5, 100., 700., "reverse"),
            Coverage::ReversalNear as u8
        );
        assert_eq!(rank(0.5, 100., 900., "sliver"), Coverage::Visible as u8);
        assert_eq!(
            rank(0.5, 100., 950., "near"),
            Coverage::StationaryNear as u8
        );
        assert_eq!(rank(10., 100., 1000., "fast"), Coverage::MovingAhead as u8);
        assert_eq!(rank(10., 100., 1100., "fast"), reserve);
    }

    #[test]
    fn full_height_strips_defer_only_distant_cold_starts() {
        let plan = |top: f64, height: f64, dy: f64, dx: f64| {
            let scene = |now, y, x| {
                let mut s = view(now, y);
                let t = 1000. + top - y;
                s.hosts[1] = host(
                    SHELF,
                    Some(PARENT),
                    [0., t, 100., t + height],
                    0.,
                    [300., height],
                );
                s.hosts[1].offset[0] = x;
                s.hosts[1].observed[0] = x;
                s
            };
            let mut seq = Sequence::default();
            seq.latency.observe(&[("queued".into(), 200.)]);
            let first = seq.step(None, scene(0., 1000. - dy, 0.));
            let mut p = seq.step(Some(&first), scene(10., 1000., dx));
            p.extend_nested_reserve(&seq.activity);
            (p, seq.activity)
        };
        let rank = |(p, mut activity): (PreparedTransaction, ScrollActivityTracker),
                    mut c: Candidate| {
            c.rect[3] = p.hosts[&SHELF].geometry.viewport[1];
            let d = schedule(request(&p, c), &mut activity, Some(&p), false, false).unwrap();
            d.ranks[0].coverage
        };
        let cold = || tile(false, false, false);
        let outside = Coverage::OutsidePreparation as u8;
        let reserve = Coverage::ForwardReserve as u8;
        let ahead = Coverage::MovingAhead as u8;
        // A 100px page ends at 100. A recent approach covers a 300px gap.
        // Even an extended horizon must preserve fast approaches in either direction.
        // The first observation halves the measured velocity.
        assert_eq!(rank(plan(401., 100., 30., 0.), cold()), ahead);
        assert_eq!(rank(plan(-401., 100., -30., 0.), cold()), ahead);
        for (dy, class) in [(4., reserve), (16., ahead)] {
            assert_eq!(rank(plan(401., 100., dy, 0.), cold()), outside);
            assert_eq!(rank(plan(-401., 100., -dy, 0.), cold()), outside);
            assert_eq!(rank(plan(400., 100., dy, 0.), cold()), class);
            assert_eq!(rank(plan(-400., 100., -dy, 0.), cold()), class);
            assert_eq!(rank(plan(401., 99., dy, 0.), cold()), class);
            assert_eq!(rank(plan(401., 100., dy, 1.), cold()), class);
            for c in [
                tile(true, false, false),
                tile(true, true, false),
                tile(false, false, true),
            ] {
                assert_eq!(rank(plan(401., 100., dy, 0.), c), class);
            }
            for id in [PARENT, SHELF] {
                let mut jump = plan(401., 100., dy, 0.);
                jump.0.disjoint_scrolls.insert(id);
                assert_eq!(rank(jump, cold()), class);
            }
            let mut other = plan(401., 100., dy, 0.);
            other.0.prioritize_parent_scroll = false;
            other.0.defer_sideways_startup = true;
            assert_eq!(rank(other, cold()), class);
        }
        // A paused axis remembers its direction for reserve coverage, but an
        // old fling must not keep extending the reach for new backing.
        let (moving, mut activity) = plan(301., 100., 20., 0.);
        let mut still = view(5_010., 1000.);
        still.hosts[1] = host(
            SHELF,
            Some(PARENT),
            [0., 301., 100., 401.],
            0.,
            [300., 100.],
        );
        let paused = prepare(
            still,
            &mut activity,
            &mut Default::default(),
            Some(&moving),
            true,
        )
        .unwrap();
        assert_eq!(rank((paused, activity), cold()), outside);
        // The extra two screens after startup must not bypass the same limit.
        assert_eq!(rank(plan(800., 100., 4., 0.), cold()), outside);
        assert_eq!(
            rank(plan(800., 100., 4., 0.), tile(true, false, false)),
            Coverage::FartherPreparation as u8
        );
    }

    #[test]
    fn nested_stationary_pane_prepares_the_next_strip_before_sideways_neighbors() {
        let scene = |now: f64, y: f64| {
            let mut s = view(now, y);
            s.hosts[1] = host(SHELF, Some(PARENT), [0., 10., 100., 90.], 0., [100., 500.]);
            s.hosts.push(host(
                NEAR_SHELF,
                Some(SHELF),
                [0., 100., 100., 140.],
                0.,
                [300., 40.],
            ));
            s
        };
        for mode in ["still", "imminent", "other", "retained", "outside"] {
            let mut seq = Sequence::default();
            let start = seq.step(None, scene(0., 0.));
            let y = if mode == "imminent" { 10. } else { 0. };
            let mut p = seq.step(Some(&start), scene(10., y));
            p.prioritize_parent_scroll = mode != "other";
            let mut s = request(
                &p,
                Candidate {
                    id: "parent".into(),
                    owner: Some(PARENT),
                    rect: [0., 111., 100., 200.],
                    pixels: 8_900,
                    ..tile(false, false, false)
                },
            );
            s.candidates.push(Candidate {
                id: "shelf".into(),
                owner: Some(NEAR_SHELF),
                rect: if mode == "outside" {
                    [100., 0., 200., 40.]
                } else {
                    TILE
                },
                ..tile(false, false, mode == "retained")
            });
            let d = schedule(s, &mut seq.activity, Some(&p), false, false).unwrap();
            assert_eq!(
                d.incoming_first_draw,
                Some(usize::from(mode == "still")),
                "{mode}"
            );
        }
    }

    #[test]
    fn moving_nested_pane_keeps_its_turn_when_a_sibling_is_still() {
        let scene = |now, offset| {
            let mut s = view(now, 0.);
            s.hosts[1] = host(SHELF, Some(PARENT), [0., 0., 50., 80.], offset, [50., 500.]);
            s.hosts.push(host(
                NEAR_SHELF,
                Some(PARENT),
                [50., 0., 100., 80.],
                0.,
                [50., 500.],
            ));
            s
        };
        let mut seq = Sequence::default();
        let start = seq.step(None, scene(0., 0.));
        let p = seq.step(Some(&start), scene(10., 10.));
        let mut s = request(
            &p,
            Candidate {
                id: "moving".into(),
                rect: [0., 165., 50., 245.],
                pixels: 4000,
                ..tile(false, false, false)
            },
        );
        s.candidates.push(Candidate {
            id: "still".into(),
            owner: Some(NEAR_SHELF),
            rect: [0., 80., 50., 160.],
            pixels: 4000,
            ..tile(false, false, false)
        });
        let d = schedule(s, &mut seq.activity, Some(&p), false, false).unwrap();
        assert_eq!(d.ranks[0].coverage, Coverage::MovingAhead as u8);
        assert!(d.ranks[0].distance > 125.);
        assert_eq!(d.ranks[1].coverage, Coverage::StationaryNear as u8);
        assert_eq!(d.admitted.len(), 2);
        assert_eq!(d.incoming_first_draw, Some(0));
    }

    #[test]
    fn moving_pane_can_precede_a_later_shelf_on_the_same_path() {
        let scene = |now, y, x| {
            let mut s = view(now, 0.);
            s.hosts[1] = host(SHELF, Some(PARENT), [0., 0., 100., 80.], y, [100., 500.]);
            let mut strip = host(
                NEAR_SHELF,
                Some(SHELF),
                [0., 150. - y, 100., 190. - y],
                0.,
                [300., 40.],
            );
            strip.offset[0] = x;
            strip.observed[0] = x;
            s.hosts.push(strip);
            s
        };
        let approaching = |distance| SurfaceCandidate {
            id: String::new(),
            branch: 0,
            coverage: Coverage::MovingAhead,
            distance,
            ready: false,
            retained: false,
            backing_pixels: 4000,
        };
        let input = [
            Candidate {
                owner: Some(NEAR_SHELF),
                ..tile(false, false, false)
            },
            tile(false, false, false),
        ];
        for (x, arrival, expected) in [(0., 95., Some(1)), (0., 105., None), (10., 95., None)] {
            let mut seq = Sequence::default();
            let start = seq.step(None, scene(0., 0., 0.));
            let p = seq.step(Some(&start), scene(10., 10., x));
            let ranks = [approaching(100.), approaching(arrival)];
            assert_eq!(
                p.nested_pane_lead(0, &[0, 1], &ranks, &input, &seq.activity),
                expected
            );
            assert_eq!(
                p.nested_pane_lead(0, &[0], &ranks, &input, &seq.activity),
                None
            );
        }
    }

    #[test]
    fn nested_pane_orders_its_background_with_clipped_strips_in_the_same_branch() {
        let mut scene = view(0., 0.);
        scene.hosts[1] = host(SHELF, Some(PARENT), [0., 10., 100., 90.], 0., [100., 500.]);
        scene.hosts.push(host(
            NEAR_SHELF,
            Some(SHELF),
            [0., 110., 100., 150.],
            0.,
            [300., 40.],
        ));
        scene.hosts.push(host(99, None, SCREEN, 0., [100., 3000.]));
        let p = Sequence::default().step(None, scene);
        for (root, expected) in [(PARENT, 2), (99, 0)] {
            let mut s = request(
                &p,
                Candidate {
                    id: "parent".into(),
                    owner: Some(root),
                    rect: [0., 101., 100., 200.],
                    pixels: 9900,
                    ..tile(false, false, false)
                },
            );
            s.candidates.push(Candidate {
                id: "poster".into(),
                owner: Some(NEAR_SHELF),
                ..tile(false, false, false)
            });
            s.candidates.push(Candidate {
                id: "background".into(),
                rect: [0., 86., 100., 172.],
                ..tile(false, false, false)
            });
            let d = decide(&p, s);
            assert_eq!(d.admitted.len(), 3);
            assert_eq!(d.incoming_first_draw, Some(expected));
        }
    }

    #[test]
    fn quarantined_ancestry_never_delays_a_density_change() {
        let mut seq = Sequence::default();
        let mut frame = view(0., 0.);
        frame.hosts.push(host(4, Some(5), SCREEN, 0., [100., 200.]));
        frame.hosts.push(host(5, Some(4), SCREEN, 0., [100., 200.]));
        let p = seq.step(None, frame);
        assert!(p.plans[&4].unavailable_reason.is_some());
        assert!(!p.defer_nested_shrink(4, &seq.activity));
        assert_eq!(p.lineage(4).last(), None);
        assert_eq!(p.lineage(SHELF).last(), Some(PARENT));
    }

    #[test]
    fn nested_density_tracks_parent_motion_only_until_it_expires() {
        let mut seq = Sequence::default();
        let still = seq.step(None, view(0., 0.));
        assert!(!still.defer_nested_shrink(SHELF, &seq.activity));
        assert!(!still.defer_nested_shrink(PARENT, &seq.activity));
        let moving = seq.step(Some(&still), view(10., 10.));
        assert!(moving.defer_nested_shrink(SHELF, &seq.activity));
        assert!(!moving.defer_nested_shrink(PARENT, &seq.activity));
        let paused = seq.step(Some(&moving), view(510., 10.));
        assert!(!paused.defer_nested_shrink(SHELF, &seq.activity));
    }

    #[test]
    fn vertical_parent_motion_preserves_the_next_horizontal_strip() {
        let mut seq = Sequence::default();
        let first = seq.step(None, view(0., 0.));
        assert!(shelf_admission(&mut seq, &first, 200., false, false));
        let moving = seq.step(Some(&first), view(10., 10.));
        assert!(shelf_admission(&mut seq, &moving, 0., false, false));
        assert!(shelf_admission(&mut seq, &moving, 100., false, false));
        assert!(!shelf_admission(&mut seq, &moving, 200., false, false));
        assert!(shelf_admission(&mut seq, &moving, 200., true, false));
        assert!(shelf_admission(&mut seq, &moving, 200., false, true));

        // Keep this cell beyond the margin even after the four-pixel turn.
        assert!(!shelf_admission(&mut seq, &moving, 220., false, false));
        let mut sideways = view(20., 15.);
        sideways.hosts[1].offset[0] = 4.;
        sideways.hosts[1].observed[0] = 4.;
        let turning = seq.step(Some(&moving), sideways);
        assert!(shelf_admission(&mut seq, &turning, 220., false, false));
    }

    #[test]
    fn startup_can_limit_sideways_work_without_changing_return_or_reserve_policy() {
        let mut seq = Sequence::default();
        let first = seq.step(None, view(0., 0.));
        let mut plan = prepare(
            view(10., 10.),
            &mut seq.activity,
            &mut seq.latency,
            Some(&first),
            false,
        )
        .unwrap();
        assert!(shelf_admission(&mut seq, &plan, 200., false, false));
        plan.defer_sideways_startup = true;
        assert!(!plan.prioritize_parent_scroll);
        assert!(shelf_admission(&mut seq, &plan, 0., false, false));
        assert!(shelf_admission(&mut seq, &plan, 99., false, false));
        assert!(!shelf_admission(&mut seq, &plan, 100., false, false));
        assert!(!shelf_admission(&mut seq, &plan, 200., false, false));
        assert!(shelf_admission(&mut seq, &plan, 200., true, false));
        assert!(shelf_admission(&mut seq, &plan, 200., false, true));
        let mut sideways = view(20., 15.);
        sideways.hosts[1].offset[0] = 4.;
        sideways.hosts[1].observed[0] = 4.;
        let mut turning = seq.step(Some(&plan), sideways);
        turning.defer_sideways_startup = true;
        assert!(shelf_admission(&mut seq, &turning, 200., false, false));
    }

    #[test]
    fn slow_parent_motion_keeps_adjacent_cells_during_startup() {
        let mut seq = Sequence::default();
        let first = seq.step(None, view(0., 0.));
        let mut plan = seq.step(Some(&first), view(100., 10.));
        plan.defer_sideways_startup = true;
        assert!(shelf_admission(&mut seq, &plan, 100., false, false));
        assert!(!shelf_admission(&mut seq, &plan, 200., false, false));
    }

    #[test]
    fn stationary_reach_returns_on_pause_and_ignores_diagonal_or_rotated_motion() {
        for case in ["pause", "diagonal", "rotated", "default"] {
            let mut seq = Sequence::default();
            let first = seq.step(None, view(0., 0.));
            let mut next = view(10., 10.);
            if case == "diagonal" {
                next.hosts[0].content = Some([300., 3000.]);
                next.hosts[0].observed[0] = 1.;
                next.hosts[0].offset[0] = 1.;
            }
            if case == "rotated" {
                next.hosts[1].basis = [1., 0.01, 0., 1.];
            }
            let mut plan = prepare(
                next,
                &mut seq.activity,
                &mut seq.latency,
                Some(&first),
                case != "default",
            )
            .unwrap();
            if case == "pause" {
                plan = seq.step(Some(&plan), view(300., 10.));
            }
            assert!(
                shelf_admission(&mut seq, &plan, 200., false, false),
                "{case}"
            );
        }
    }

    #[test]
    fn overlap_requires_host_opt_in() {
        let mut sequence = Sequence::default();
        let first = sequence.step(None, view(0., 0.));
        let clipped = sequence.step(Some(&first), view(10., 40.));
        let exit = prepare(
            view(EXIT, 60.),
            &mut sequence.activity,
            &mut sequence.latency,
            Some(&clipped),
            false,
        )
        .unwrap();
        assert!(exit.return_region(SHELF).is_none());
    }

    #[test]
    fn rotated_overlap_cannot_turn_a_cold_cell_into_reversal_work() {
        let rotated = |now, y| {
            let mut s = view(now, y);
            s.viewport = [0., 0., 640., 480.];
            s.hosts[0] = host(PARENT, None, [0., 0., 50., 50.], y, [50., 1000.]);
            let child = &mut s.hosts[1];
            child.bounds = [-238., -53. - y, 162., 347. - y];
            child.viewport = [200., 200.];
            child.content = Some([512., 200.]);
            child.offset = [56., 0.];
            child.observed = child.offset;
            child.basis = [1., 1., -1., 1.];
            s
        };
        let mut seq = Sequence::default();
        let first = seq.step(None, rotated(0., 300.));
        let exit = seq.step(Some(&first), rotated(10., 348.));
        let far = seq.step(Some(&exit), rotated(20., 388.));
        assert!(far.disjoint_scrolls.is_empty());

        // At DPR 1 the first column ends at x=256. Only the old strip
        // overlaps it, but its projected bounding box reaches the reverse sweep.
        let cell = rect([0., 0., 256., 200.]);
        let plan = &far.plans[&SHELF];
        assert!(first.plans[&SHELF].required.intersects(cell));
        assert!(plan.prepared.has_area() && !plan.prepared.intersects(cell));
        let projected = shared::project_surface(cell, &far.hosts[&SHELF].geometry);
        assert_eq!(plan.rank(projected, false).0, Coverage::ReversalNear);

        assert!(far.return_region(SHELF).unwrap().intersects(cell));
        for ready in [false, true] {
            let mut c = tile(ready, ready, false);
            c.rect = edges(cell);
            c.pixels = 256 * 200;
            let mut s = request(&far, c);
            s.resources.as_mut().unwrap().viewport_pixels = 640 * 480;
            let d = decide(&far, s);
            assert!(d.incoming_first_draw.is_none());
            if ready {
                assert_eq!(d.ranks[0].coverage, Coverage::ReadyReturn as u8);
                assert_eq!(d.admitted.len(), 1);
            } else {
                assert_eq!(d.ranks[0].coverage, Coverage::OutsidePreparation as u8);
                assert!(d.admitted.is_empty());
            }
        }
    }

    #[test]
    fn only_the_last_exposed_strip_survives_until_the_original_deadline() {
        let mut seq = Sequence::default();
        let far = seq.far();
        let strip = rect([0., 20., 100., 40.]);
        assert_eq!(far.return_region(SHELF), Some(strip));
        let exact = seq.step(Some(&far), view(EXIT + 250., FAR));
        assert_eq!(exact.return_region(SHELF), Some(strip));
        let d = decide(&exact, request(&exact, tile(true, true, false)));
        assert_eq!(d.admitted, [0]);
        assert_eq!(d.ranks[0].coverage, Coverage::ReadyReturn as u8);
        assert_eq!((d.backing_pixels, d.optional_pixels), (4_000, 4_000));
        assert!(d.incoming_first_draw.is_none());
        let expired = seq.step(Some(&exact), view(EXIT + 250.01, FAR));
        assert!(expired.return_region(SHELF).is_none());
        assert!(decide(&expired, request(&expired, tile(true, true, false)))
            .admitted
            .is_empty());
    }

    #[test]
    fn reentry_restores_visible_rank_and_only_a_new_exit_renews_history() {
        let mut seq = Sequence::default();
        let exit = seq.depart();
        let held = seq.step(Some(&exit), view(70., 60.));
        assert_eq!(held.return_regions[&SHELF].left_at, EXIT);
        let back = seq.step(Some(&held), view(75., 59.));
        assert_eq!(edges(back.plans[&SHELF].required), [0., 39., 100., 40.]);
        assert!(back.return_region(SHELF).is_none());
        let visible = decide(&back, request(&back, tile(false, false, false)));
        assert_eq!(visible.ranks[0].coverage, Coverage::Visible as u8);
        let again = seq.step(Some(&back), view(80., 60.));
        assert_eq!(again.return_regions[&SHELF].left_at, 80.);
        assert_eq!(
            again.return_region(SHELF),
            Some(back.plans[&SHELF].required)
        );
        let reset = seq.step(Some(&again), view(79., 60.));
        assert!(reset.return_region(SHELF).is_none());
    }

    #[test]
    fn clip_must_travel_with_the_child_and_parent_scroll() {
        let clipped = |now, y| {
            let mut s = view(now, y);
            s.hosts[1].intermediate_clip = Some([5., 25. - y, 95., 55. - y]);
            s
        };
        let mut seq = Sequence::default();
        let first = seq.step(None, clipped(0., 0.));
        let exit = seq.step(Some(&first), clipped(EXIT, 60.));
        assert_eq!(exit.return_region(SHELF), Some(rect([5., 5., 95., 35.])));
        let mut changed = clipped(30., 70.);
        changed.hosts[1].intermediate_clip.as_mut().unwrap()[0] += 1.;
        let invalid = seq.step(Some(&exit), changed);
        assert!(invalid.return_region(SHELF).is_none());
        let hidden = seq.step(Some(&invalid), clipped(40., 70.));
        assert!(hidden.return_region(SHELF).is_none());
    }

    #[test]
    fn changed_geometry_cannot_seed_or_carry_a_region() {
        for before_exit in [true, false] {
            for change in [
                "child offset",
                "basis",
                "projection",
                "singular",
                "origin",
                "extent",
                "parent",
                "viewport",
                "placement",
                "clip",
                "parent clip",
                "parent basis",
                "parent extent",
            ] {
                let mut seq = Sequence::default();
                let prior = if before_exit {
                    seq.step(None, view(0., 0.))
                } else {
                    seq.depart()
                };
                let mut next = view(30., 70.);
                let h = &mut next.hosts[1];
                match change {
                    "child offset" => h.offset[0] = 20.,
                    "basis" => h.basis[0] = 2.,
                    "projection" => {
                        h.projection = Some([
                            1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., -50., 0., 1.,
                        ])
                    }
                    "singular" => h.basis[0] = 0.,
                    "origin" => h.content_origin[0] = -10.,
                    "extent" => h.content = Some([400., 40.]),
                    "parent" => h.parent = Some(999),
                    "viewport" => h.viewport[0] = 90.,
                    "placement" => h.bounds[0] += 1.,
                    "clip" => h.intermediate_clip = Some(h.bounds),
                    "parent clip" => next.hosts[0].intermediate_clip = Some([0., 0., 90., 100.]),
                    "parent basis" => next.hosts[0].basis[0] = 2.,
                    "parent extent" => next.hosts[0].content = Some([100., 4000.]),
                    _ => unreachable!(),
                }
                let changed = seq.step(Some(&prior), next);
                assert!(
                    changed.return_region(SHELF).is_none(),
                    "{change} {before_exit}"
                );
                assert!(changed.plans[&PARENT].unavailable_reason.is_none());
                if matches!(change, "singular" | "parent") {
                    let s = request(&changed, tile(true, true, true));
                    assert!(decide(&changed, s).admitted.is_empty());
                }
            }
        }
    }

    #[test]
    fn only_current_submissions_intersecting_the_strip_get_extra_lifetime() {
        let far = Sequence::default().far();
        for mut c in [
            tile(false, false, false),
            tile(false, false, true),
            tile(true, false, true),
            tile(false, true, false),
            Candidate {
                rect: [100., 0., 200., 40.],
                ..tile(true, true, true)
            },
            Candidate {
                rect: [0., 0., 100., 20.],
                ..tile(true, true, true)
            },
        ] {
            c.published = true;
            let d = decide(&far, request(&far, c));
            assert_eq!(d.ranks[0].coverage, Coverage::OutsidePreparation as u8);
            assert!(d.admitted.is_empty());
            assert!(d.display_only.is_empty());
            assert!(d.incoming_first_draw.is_none());
            assert_eq!(d.backing_pixels, 0);
        }
    }

    #[test]
    fn ordinary_retention_and_jump_history_keep_their_display_only_semantics() {
        let mut seq = Sequence::default();
        let exit = seq.depart();
        let near = seq.step(Some(&exit), view(30., 135.));
        let near = seq.step(Some(&near), view(40., 195.));
        let d = decide(&near, request(&near, tile(false, false, true)));
        assert_eq!(d.ranks[0].coverage, Coverage::FartherPreparation as u8);
        assert_eq!(d.display_only, [0]);

        let mut seq = Sequence::default();
        let start = seq.step(None, view(0., 0.));
        let jump = seq.step(Some(&start), view(10., FAR));
        assert!(jump.disjoint_scrolls.contains(&PARENT));
        assert_eq!(jump.return_region(SHELF), Some(rect(TILE)));
        let held = seq.step(Some(&jump), view(6_000., FAR));
        let d = decide(&held, request(&held, tile(false, false, true)));
        assert_eq!(d.ranks[0].coverage, Coverage::ReadyReturn as u8);
        assert_eq!(d.display_only, [0]);
        let displaced = seq.step(Some(&held), view(6_010., 450.));
        assert!(displaced.return_region(SHELF).is_none());
    }

    #[test]
    fn a_cheaper_short_return_cannot_evict_a_jump() {
        let mut seq = Sequence::default();
        let mut current = seq.step(None, view(0., 1500.));
        for (i, y) in [0., 40., 60., 135., 210., FAR].into_iter().enumerate() {
            current = seq.step(Some(&current), view(10. * (i + 1) as f64, y));
        }
        let jumped_from = [0., 1500., 100., 1600.];
        assert_eq!(current.return_region(PARENT), Some(rect(jumped_from)));
        assert!(current.return_region(SHELF).is_some());
        let mut s = request(&current, tile(true, true, false));
        s.capacity = 5; // One spare slot after the visible reserve.
        s.candidates.push(Candidate {
            id: "jump".into(),
            owner: Some(PARENT),
            rect: jumped_from,
            pixels: 10_000,
            ..tile(false, false, true)
        });
        let d = decide(&current, s);
        assert_eq!(d.admitted, [1]);
        assert_eq!(d.display_only, [1]);
    }

    #[test]
    fn no_extra_history_without_slot_and_pixel_reserves() {
        let far = Sequence::default().far();
        let mut count_only = request(&far, tile(true, true, false));
        count_only.resources = None;
        assert!(decide(&far, count_only).admitted.is_empty());
        let constrained = schedule(
            request(&far, tile(true, true, false)),
            &mut ScrollActivityTracker::default(),
            Some(&far),
            true,
            true,
        )
        .unwrap();
        assert!(constrained.admitted.is_empty());
    }

    #[test]
    fn returns_yield_to_ordinary_grants_and_cannot_spend_reserves_or_exceed_history_cap() {
        let far = Sequence::default().far();
        for (limit, reason) in [
            ("slots", "preparation-budget"),
            ("backing", "backing-pixel-budget"),
            ("history", "optional-pixel-budget"),
        ] {
            let mut s = request(&far, tile(true, true, false));
            s.candidates.push(Candidate {
                id: "required".into(),
                owner: Some(PARENT),
                rect: [0., FAR, 100., FAR + 100.],
                pixels: 10_000,
                ..tile(false, false, false)
            });
            match limit {
                "slots" => s.capacity = 5,
                "backing" => {
                    let cap = shared::ResidencyPolicy::default().backing_pixels;
                    s.resources.as_mut().unwrap().unreleased_pixels = cap - 23_999;
                }
                "history" => s.candidates[0].pixels = 20_001,
                _ => unreachable!(),
            }
            let d = decide(&far, s);
            assert_eq!(d.admitted, [1]);
            assert_eq!(d.denied, [(0, reason)]);
            assert_eq!(d.backing_pixels, 10_000);
            assert!(d.display_only.is_empty());
            assert!(!d.overloaded);
        }
    }
}
