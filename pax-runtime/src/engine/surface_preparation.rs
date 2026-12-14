//! Clip-aware, time-coupled exposure planning. All rectangles use presentation
//! coordinates until the final inverse mapping into owner content space.

use std::collections::{BTreeMap, HashSet};

use super::surface_scheduling::{
    project_surface, Coverage, CoverageRect, HostObservation, ScrollActivity, ScrollActivityTracker,
};

/// A host and the conservative clip between it and its nearest scrolling parent.
/// The intermediate clip moves with the parent's content, not its viewport.
pub struct PreparationHost {
    pub geometry: HostObservation,
    pub content: [f64; 2],
    /// Start of the finite pane in content coordinates; rebasing does not move content.
    pub content_origin: [f64; 2],
    pub intermediate_clip: Option<CoverageRect>,
}

/// Bounded prediction, independent of chassis event types. The horizon is an
/// initial calibration value, not a guarantee of content preparation latency.
#[derive(Clone, Copy, PartialEq)]
pub struct PreparationPolicy {
    pub horizon_ms: f64,
    pub max_viewports: f64,
    /// Independent first-interaction coverage on currently exposed scroll axes.
    pub safety_viewports: f64,
    /// Cold-capable coverage opposite the last movement on exposed axes.
    /// By default, admission reserves this before forward speculation.
    /// A host can instead give one incoming tile priority for storage.
    /// Execution remains visible-first, then predicted incoming work.
    pub reversal_viewports: f64,
    /// Base reach for keeping submitted assignments and discovering optional pre-scroll draws.
    pub retention_viewports: f64,
    /// Look one viewport farther down the outer scroller during pre-scroll preparation.
    pub idle_forward_discovery: bool,
    /// Opportunistic forward distance, admitted only when capacity permits.
    pub reserve_viewports: f64,
    /// Recent pauses precede older reserve work; this is not an expiry deadline.
    pub reserve_tail_ms: f64,
}

impl Default for PreparationPolicy {
    fn default() -> Self {
        Self {
            horizon_ms: 250.0,
            max_viewports: 6.0,
            safety_viewports: 1.0,
            reversal_viewports: 1.0,
            retention_viewports: 1.5,
            idle_forward_discovery: false,
            reserve_viewports: 6.0,
            reserve_tail_ms: 1500.0,
        }
    }
}

impl PreparationPolicy {
    pub(super) fn forward_travel(self, motion: ScrollActivity, viewport: [f64; 2]) -> [f64; 2] {
        [0, 1].map(|axis| {
            motion.direction[axis]
                * (motion.speed[axis] * self.horizon_ms).min(viewport[axis] * self.max_viewports)
        })
    }

    pub(super) fn with_horizon_ms(horizon_ms: f64) -> Self {
        Self {
            horizon_ms,
            ..Self::default()
        }
    }
}

/// Conservative end-to-end preparation latency, sampled once per current
/// assignment. Hosts supply monotonic durations from assignment to observed
/// submission, including queueing and first drawing, not just GPU allocation.
#[derive(Default)]
pub struct PreparationLatency {
    seen: HashSet<String>,
    estimate_ms: f64,
}

impl PreparationLatency {
    pub fn observe(&mut self, samples: &[(String, f64)]) {
        let live: HashSet<_> = samples.iter().map(|(id, _)| id.clone()).collect();
        self.seen.retain(|id| live.contains(id));
        for (id, ms) in samples {
            if !ms.is_finite() || *ms < 0.0 || !self.seen.insert(id.clone()) {
                continue;
            }
            // Startup stalls and background tabs cannot grow speculation
            // without bound. Faster samples lower the estimate gradually.
            self.estimate_ms = (self.estimate_ms * 0.95).max(ms.min(350.0));
        }
    }

    pub fn policy(&self) -> PreparationPolicy {
        let mut policy = PreparationPolicy::default();
        policy.horizon_ms = policy
            .horizon_ms
            .max(self.estimate_ms * 2.0 + 50.0)
            .min(750.0);
        policy
    }
}

#[derive(Clone, Copy)]
struct MovingClip {
    rect: CoverageRect,
    delta: [f64; 2],
}

/// Current and anticipated exposure in owner content coordinates. The private
/// clip trajectory lets admission reject corners introduced by a swept AABB.
pub struct PreparedHost {
    /// A malformed host (or ancestor) is unavailable for this observation only.
    /// Its empty plan must not preserve stale coverage or block valid siblings.
    pub unavailable_reason: Option<&'static str>,
    pub visible: CoverageRect,
    pub required: CoverageRect,
    /// Candidate enumeration bounds, including retain-only space. Admission
    /// must call `rank`; this AABB alone does not authorize cold preparation.
    pub prepared: CoverageRect,
    clips: Vec<MovingClip>,
    safety: Vec<Vec<MovingClip>>,
    reversal: Vec<Vec<MovingClip>>,
    retention: Vec<Vec<MovingClip>>,
    reserve: Vec<(Vec<MovingClip>, f64)>,
    outer_forward_retention: Option<(usize, f64)>,
    horizon_ms: f64,
}

impl PreparedHost {
    fn empty(unavailable_reason: Option<&'static str>, horizon_ms: f64) -> Self {
        Self {
            unavailable_reason,
            visible: CoverageRect::default(),
            required: CoverageRect::default(),
            prepared: CoverageRect::default(),
            clips: Vec::new(),
            safety: Vec::new(),
            reversal: Vec::new(),
            retention: Vec::new(),
            outer_forward_retention: None,
            reserve: Vec::new(),
            horizon_ms,
        }
    }

    /// Extend a stationary child's discovery rectangle along a single moving
    /// parent's axis. The ordinary trajectories and ranks stay unchanged.
    #[doc(hidden)]
    pub fn nested_vertical_sweep(
        &self,
        parent: &PreparationHost,
        child: &PreparationHost,
        travel: f64,
    ) -> Option<(CoverageRect, f64)> {
        let aligned =
            |h: &HostObservation| h.projection.is_none() && h.basis[1] == 0. && h.basis[2] == 0.;
        let g = &child.geometry;
        if !self.visible.has_area()
            || g.parent != Some(parent.geometry.id)
            || !aligned(&parent.geometry)
            || !aligned(g)
            || !travel.is_finite()
        {
            return None;
        }
        let delta = clamped_travel(parent, 1, travel);
        let path = trajectory(&[parent, child], self.visible, &[[0., delta], [0., 0.]]);
        let (start, _) = feasible_interval(&path)?;
        let [left, top] = child.content_origin;
        let content = CoverageRect {
            left,
            top,
            right: left + child.content[0],
            bottom: top + child.content[1],
        };
        // With axis-aligned clips and one moving axis, the sweep is a rectangle.
        let bounds = intersect(unproject(swept_intersection(&path), g, content)?, content);
        bounds
            .has_area()
            .then_some((bounds, start * (delta * parent.geometry.basis[3]).abs()))
    }

    pub fn horizon_ms(&self) -> f64 {
        self.horizon_ms
    }

    /// Earliest predicted intersection, in milliseconds; `None` is outside the
    /// trajectory. A tile already intersecting the current clips has deadline 0.
    pub fn deadline(&self, projected_tile: CoverageRect) -> Option<f64> {
        if self.unavailable_reason.is_some() {
            return None;
        }
        intersection_start(&self.clips, projected_tile).map(|start| start * self.horizon_ms)
    }

    /// Forward travel in window pixels before an outer vertical scroll can
    /// expose this tile with all nested scroll offsets held fixed. Only tiles
    /// the ordinary retention policy could keep after drawing are eligible.
    pub fn idle_outer_distance(&self, tile: CoverageRect) -> Option<f64> {
        let (index, length) = self.outer_forward_retention?;
        intersection_start(&self.retention[index], tile).map(|start| start * length)
    }

    /// Exact trajectory admission, not the enclosing candidate AABB. Retention
    /// is a lower-priority reuse opportunity, never permission to initialize a
    /// cold tile or to displace required/forward/safety coverage.
    pub fn rank(&self, tile: CoverageRect, retained_ready: bool) -> (Coverage, f64) {
        if self.unavailable_reason.is_some() {
            return (Coverage::OutsidePreparation, 0.0);
        }
        if tile.intersects(self.visible) {
            (Coverage::Visible, 0.0)
        } else if let Some(deadline) = self.deadline(tile) {
            (Coverage::MovingAhead, deadline)
        } else if let Some(distance) = nearest_intersection(&self.reversal, tile) {
            (Coverage::ReversalNear, distance)
        } else if let Some(distance) = nearest_intersection(&self.safety, tile) {
            (Coverage::StationaryNear, distance)
        } else if let Some(distance) = self
            .reserve
            .iter()
            .filter_map(|(path, age)| intersection_start(path, tile).map(|t| t + age))
            .min_by(f64::total_cmp)
        {
            (Coverage::ForwardReserve, distance)
        } else if retained_ready {
            nearest_intersection(&self.retention, tile)
                .map(|distance| (Coverage::FartherPreparation, distance))
                .unwrap_or((Coverage::OutsidePreparation, 0.0))
        } else {
            (Coverage::OutsidePreparation, 0.0)
        }
    }
}

fn intersection_start(trajectory: &[MovingClip], tile: CoverageRect) -> Option<f64> {
    let tile = MovingClip {
        rect: tile,
        delta: [0.0; 2],
    };
    // Most paths have just one moving scroller and an optional fixed clip.
    let interval = match trajectory {
        [] => None,
        [a] => feasible_interval(&[*a, tile]),
        [a, b] => feasible_interval(&[*a, *b, tile]),
        _ => {
            let mut clips = trajectory.to_vec();
            clips.push(tile);
            feasible_interval(&clips)
        }
    };
    interval.map(|(start, _)| start)
}

fn nearest_intersection(trajectories: &[Vec<MovingClip>], tile: CoverageRect) -> Option<f64> {
    trajectories
        .iter()
        .filter_map(|t| intersection_start(t, tile))
        .min_by(f64::total_cmp)
}

fn union(a: CoverageRect, b: CoverageRect) -> CoverageRect {
    if !a.has_area() {
        return b;
    }
    if !b.has_area() {
        return a;
    }
    CoverageRect {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

fn intersect(a: CoverageRect, b: CoverageRect) -> CoverageRect {
    CoverageRect {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    }
}

fn translated(r: CoverageRect, delta: [f64; 2], t: f64) -> CoverageRect {
    CoverageRect {
        left: r.left + delta[0] * t,
        right: r.right + delta[0] * t,
        top: r.top + delta[1] * t,
        bottom: r.bottom + delta[1] * t,
    }
}

// Intersections of translated rectangles are piecewise linear in time. Solve
// their feasible interval first: endpoint-only sampling misses a small child
// crossing the viewport entirely between samples.
fn feasible_interval(clips: &[MovingClip]) -> Option<(f64, f64)> {
    let mut start: f64 = 0.0;
    let mut end: f64 = 1.0;
    for a in clips {
        if !a.rect.has_area() {
            return None;
        }
        for b in clips {
            for (gap, slope) in [
                (a.rect.left - b.rect.right, a.delta[0] - b.delta[0]),
                (a.rect.top - b.rect.bottom, a.delta[1] - b.delta[1]),
            ] {
                if slope.abs() < 1e-12 {
                    if gap >= 0.0 {
                        return None;
                    }
                } else if slope > 0.0 {
                    end = end.min(-gap / slope);
                } else {
                    start = start.max(-gap / slope);
                }
            }
        }
    }
    (start < end).then_some((start, end))
}

fn swept_intersection(clips: &[MovingClip]) -> CoverageRect {
    let Some((start, end)) = feasible_interval(clips) else {
        return CoverageRect::default();
    };
    let mut times = vec![start, end];
    // Max(left/top) and min(right/bottom) can turn at any pairwise crossing.
    // Include those turns to obtain the complete conservative swept bounds.
    for (i, a) in clips.iter().enumerate() {
        for b in &clips[i + 1..] {
            for (origin, slope) in [
                (a.rect.left - b.rect.left, a.delta[0] - b.delta[0]),
                (a.rect.right - b.rect.right, a.delta[0] - b.delta[0]),
                (a.rect.top - b.rect.top, a.delta[1] - b.delta[1]),
                (a.rect.bottom - b.rect.bottom, a.delta[1] - b.delta[1]),
            ] {
                if slope.abs() > 1e-12 {
                    let t = -origin / slope;
                    if t > start && t < end {
                        times.push(t);
                    }
                }
            }
        }
    }
    let mut out = CoverageRect {
        left: f64::INFINITY,
        top: f64::INFINITY,
        right: f64::NEG_INFINITY,
        bottom: f64::NEG_INFINITY,
    };
    for t in times {
        let r = clips
            .iter()
            .map(|c| translated(c.rect, c.delta, t))
            .reduce(intersect)
            .unwrap();
        // The feasible interval already establishes overlap. Its endpoints
        // bound the adjacent visible pixels, even if evaluating a crossing
        // rounds the touching edges a fraction of a pixel apart.
        out.left = out.left.min(r.left);
        out.top = out.top.min(r.top);
        out.right = out.right.max(r.right);
        out.bottom = out.bottom.max(r.bottom);
    }
    if out.has_area() {
        out
    } else {
        CoverageRect::default()
    }
}

fn unproject(
    rect: CoverageRect,
    h: &HostObservation,
    content: CoverageRect,
) -> Option<CoverageRect> {
    if !rect.has_area() {
        return Some(CoverageRect::default());
    }
    if let Some(plane) = h.projection {
        // Clip bounded content against the window in homogeneous coordinates.
        // Inverting only the window's four corners fails across the eye plane.
        let plane = plane.pre_affine(kurbo::Affine::translate((-h.offset[0], -h.offset[1])));
        let polygon = plane.clip_polygon(
            vec![
                kurbo::Point::new(content.left, content.top),
                kurbo::Point::new(content.right, content.top),
                kurbo::Point::new(content.right, content.bottom),
                kurbo::Point::new(content.left, content.bottom),
            ],
            Some(kurbo::Rect::new(
                rect.left,
                rect.top,
                rect.right,
                rect.bottom,
            )),
        );
        if polygon.len() < 3 {
            return Some(CoverageRect::default());
        }
        let r = polygon
            .iter()
            .skip(1)
            .fold(kurbo::Rect::from_points(polygon[0], polygon[0]), |r, p| {
                r.union_pt(*p)
            });
        return Some(CoverageRect {
            left: r.x0,
            top: r.y0,
            right: r.x1,
            bottom: r.y1,
        });
    }
    let [a, b, c, d] = h.basis;
    let det = a * d - b * c;
    if det.abs() <= 1e-12 || !det.is_finite() {
        return None;
    }
    // Project a unit content origin through the same host anchor as admission.
    let origin = project_surface(
        CoverageRect {
            left: 0.0,
            top: 0.0,
            right: 0.0,
            bottom: 0.0,
        },
        h,
    );
    let points = [
        [rect.left, rect.top],
        [rect.right, rect.top],
        [rect.left, rect.bottom],
        [rect.right, rect.bottom],
    ]
    .map(|[x, y]| {
        let x = x - origin.left;
        let y = y - origin.top;
        [(d * x - c * y) / det, (-b * x + a * y) / det]
    });
    Some(CoverageRect {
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
    })
}

fn trajectory(
    chain: &[&PreparationHost],
    viewport: CoverageRect,
    deltas: &[[f64; 2]],
) -> Vec<MovingClip> {
    let mut motion = [0.0; 2];
    let mut clips = vec![MovingClip {
        rect: viewport,
        delta: motion,
    }];
    for (h, delta) in chain.iter().zip(deltas) {
        // Translation distributes over intersection. A host and its intervening
        // clip share the ancestor motion, as do adjacent nonmoving ancestors.
        let aperture = h
            .intermediate_clip
            .map_or(h.geometry.bounds, |clip| intersect(h.geometry.bounds, clip));
        let last = clips.last_mut().unwrap();
        if last.delta == motion {
            last.rect = intersect(last.rect, aperture);
        } else {
            clips.push(MovingClip {
                rect: aperture,
                delta: motion,
            });
        }
        let [a, b, c, d] = h.geometry.basis;
        motion[0] += a * delta[0] + c * delta[1];
        motion[1] += b * delta[0] + d * delta[1];
    }
    for clip in &mut clips {
        clip.delta = [motion[0] - clip.delta[0], motion[1] - clip.delta[1]];
    }
    clips
}

// A symmetric margin has a fixed total width. At an end of a finite pane,
// shift the unused part to the side that can scroll.
pub(super) fn stationary_reach(
    offset: f64,
    origin: f64,
    extent: f64,
    viewport: f64,
    radius: f64,
) -> [f64; 2] {
    let range = (extent - viewport).max(0.0);
    let before = (offset - origin).clamp(0.0, range);
    let after = range - before;
    [
        -before.min(radius + (radius - after).max(0.0)),
        after.min(radius + (radius - before).max(0.0)),
    ]
}

fn clamped_travel(host: &PreparationHost, axis: usize, travel: f64) -> f64 {
    let min = host.content_origin[axis];
    let max = min + (host.content[axis] - host.geometry.viewport[axis]).max(0.0);
    let offset = host.geometry.offset[axis].clamp(min, max);
    (offset + travel).clamp(min, max) - offset
}

fn validate_host(host: &PreparationHost) -> Result<(), &'static str> {
    let g = &host.geometry;
    let rect_values = |r: CoverageRect| [r.left, r.top, r.right, r.bottom];
    if !g
        .viewport
        .iter()
        .chain(g.offset.iter())
        .chain(g.basis.iter())
        .chain(host.content.iter())
        .chain(host.content_origin.iter())
        .copied()
        .chain(rect_values(g.bounds))
        .chain(rect_values(g.visible))
        .chain(host.intermediate_clip.into_iter().flat_map(rect_values))
        .all(f64::is_finite)
    {
        return Err("non-finite surface observation");
    }
    if g.viewport
        .iter()
        .chain(host.content.iter())
        .any(|v| *v < 0.0)
    {
        return Err("negative surface extent");
    }
    if let Some(projection) = g.projection {
        return projection
            .mapping()
            .inverse()
            .map(|_| ())
            .ok_or("singular projected surface");
    }
    let [a, b, c, d] = g.basis;
    let determinant = a * d - b * c;
    if !determinant.is_finite() || determinant.abs() <= 1e-12 {
        return Err("singular surface transform");
    }
    Ok(())
}

/// Plan exposure along one shared time axis. Actual ancestor/child movement is
/// composed. Safety and retention are separate one-axis alternatives for each
/// currently exposed host, not a Cartesian product of nested warm windows.
/// An offscreen shelf inherits parent exposure, not independent horizontal pad.
/// Invalid geometry or ancestry quarantines only that branch for the current
/// observation. Valid siblings continue; corrected observations recover normally.
pub fn prepare_hosts(
    hosts: &BTreeMap<u32, PreparationHost>,
    viewport: CoverageRect,
    activity: &ScrollActivityTracker,
    now: f64,
    policy: PreparationPolicy,
) -> Result<BTreeMap<u32, PreparedHost>, &'static str> {
    if !now.is_finite()
        || ![viewport.left, viewport.top, viewport.right, viewport.bottom]
            .into_iter()
            .all(f64::is_finite)
    {
        return Err("invalid preparation time/viewport");
    }
    let mut out = BTreeMap::<u32, PreparedHost>::new();
    for (&id, host) in hosts {
        let plan = (|| -> Result<PreparedHost, &'static str> {
            let content = CoverageRect {
                left: host.content_origin[0],
                top: host.content_origin[1],
                right: host.content_origin[0] + host.content[0],
                bottom: host.content_origin[1] + host.content[1],
            };
            // A stationary child adds a fixed clip to every parent trajectory.
            // Its own safety paths apply only while exposed. If even retention
            // cannot reach its bounds, all ordinary paths are empty. History
            // and extended reserve still run against the resulting plan.
            let g = &host.geometry;
            if let Some(parent) = g.parent.and_then(|id| out.get(&id)) {
                if parent.unavailable_reason.is_none()
                    && activity.get(g.id, now).direction == [0.; 2]
                    && parent.rank(g.bounds, true).0 == Coverage::OutsidePreparation
                {
                    validate_host(host)?;
                    let mut visible = intersect(parent.visible, g.bounds);
                    if let Some(clip) = host.intermediate_clip {
                        visible = intersect(visible, clip);
                    }
                    let empty = intersect(CoverageRect::default(), content);
                    return Ok(PreparedHost {
                        visible,
                        required: empty,
                        prepared: empty,
                        ..PreparedHost::empty(None, policy.horizon_ms)
                    });
                }
            }
            let mut chain = Vec::new();
            let mut seen = HashSet::new();
            let mut node = Some(id);
            while let Some(id) = node {
                if !seen.insert(id) {
                    return Err("cyclic surface ancestry");
                }
                let Some(h) = hosts.get(&id) else {
                    return Err("missing surface ancestor");
                };
                validate_host(h)?;
                chain.push(h);
                node = h.geometry.parent;
            }
            chain.reverse();
            let deltas: Vec<_> = chain
                .iter()
                .map(|h| {
                    let travel = policy
                        .forward_travel(activity.get(h.geometry.id, now), h.geometry.viewport);
                    [0, 1].map(|axis| clamped_travel(h, axis, travel[axis]))
                })
                .collect();
            let clips = trajectory(&chain, viewport, &deltas);
            let mut safety = Vec::new();
            let mut reversal = Vec::new();
            let mut retention = Vec::new();
            let mut outer_forward_retention = None;
            let mut reserve = Vec::new();
            let mut exposed = viewport;
            for (index, h) in chain.iter().enumerate() {
                exposed = intersect(exposed, h.geometry.bounds);
                if let Some(clip) = h.intermediate_clip {
                    exposed = intersect(exposed, clip);
                }
                if !exposed.has_area() {
                    continue;
                }
                let last = activity.recent(h.geometry.id, now, f64::INFINITY);
                let recent = activity.recent(h.geometry.id, now, policy.reserve_tail_ms);
                let active = activity.get(h.geometry.id, now);
                for axis in 0..2 {
                    if last.direction[axis] != 0.0 {
                        let mut deltas = vec![[0.0; 2]; chain.len()];
                        deltas[index][axis] = clamped_travel(
                            h,
                            axis,
                            -last.direction[axis]
                                * policy.reversal_viewports
                                * h.geometry.viewport[axis],
                        );
                        reversal.push(trajectory(&chain, viewport, &deltas));
                        deltas[index][axis] = clamped_travel(
                            h,
                            axis,
                            last.direction[axis]
                                * policy.reserve_viewports
                                * h.geometry.viewport[axis],
                        );
                        // A still-moving branch's reserve precedes a paused one.
                        let age = if recent.direction[axis] == 0.0 {
                            2.0
                        } else if active.direction[axis] == 0.0 {
                            1.0
                        } else {
                            0.0
                        };
                        reserve.push((trajectory(&chain, viewport, &deltas), age));
                    }
                    for (span, paths, retaining) in [
                        (policy.safety_viewports, &mut safety, false),
                        (policy.retention_viewports, &mut retention, true),
                    ] {
                        for travel in stationary_reach(
                            h.geometry.offset[axis],
                            h.content_origin[axis],
                            h.content[axis],
                            h.geometry.viewport[axis],
                            span * h.geometry.viewport[axis],
                        ) {
                            if travel.abs() <= 0.001 {
                                continue;
                            }
                            let mut deltas = vec![[0.0; 2]; chain.len()];
                            let mut distance = travel;
                            if retaining && index == 0 && axis == 1 && travel > 0.0 {
                                if policy.idle_forward_discovery {
                                    distance =
                                        clamped_travel(h, axis, travel + h.geometry.viewport[axis]);
                                }
                                let [_, _, c, d] = h.geometry.basis;
                                outer_forward_retention =
                                    Some((paths.len(), distance * c.hypot(d)));
                            }
                            deltas[index][axis] = distance;
                            paths.push(trajectory(&chain, viewport, &deltas));
                        }
                    }
                }
            }
            let visible = clips.iter().map(|c| c.rect).reduce(intersect).unwrap();
            let required =
                unproject(visible, &host.geometry, content).ok_or("singular surface transform")?;
            let coverage = safety
                .iter()
                .chain(&reversal)
                .chain(&retention)
                .chain(reserve.iter().map(|(path, _)| path))
                .fold(swept_intersection(&clips), |bounds, path| {
                    union(bounds, swept_intersection(path))
                });
            let prepared =
                unproject(coverage, &host.geometry, content).ok_or("singular surface transform")?;
            Ok(PreparedHost {
                unavailable_reason: None,
                visible,
                required: intersect(required, content),
                prepared: intersect(prepared, content),
                clips,
                safety,
                reversal,
                retention,
                outer_forward_retention,
                reserve,
                horizon_ms: policy.horizon_ms,
            })
        })();
        out.insert(
            id,
            plan.unwrap_or_else(|reason| PreparedHost::empty(Some(reason), policy.horizon_ms)),
        );
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn r(x: f64, y: f64, w: f64, h: f64) -> CoverageRect {
        CoverageRect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        }
    }
    #[test]
    fn projective_exposure_clips_bounded_content_across_the_near_plane() {
        use pax_runtime_api::{
            camera::{Camera, CameraProjection, CameraSpace},
            math::{Generic, Transform3, Vector3},
        };
        let camera: Camera = Camera::new(
            Transform3::<Generic, CameraSpace>::identity(),
            CameraProjection::perspective((100., 100.), 1.2, 1., 1000.).unwrap(),
        )
        .unwrap();
        let plane = camera
            .project_plane(
                Transform3::<Generic>::translate(Vector3::new(-10., -20., -30.))
                    * Transform3::<Generic>::rotate_y(-1.),
            )
            .unwrap();
        let mut h = host(1, None, r(0., 0., 100., 100.), [500., 100.]);
        h.geometry.projection = Some(plane);
        h.geometry.offset = [8., 0.];
        let visible = r(0., 0., 100., 100.);
        let required = unproject(visible, &h.geometry, r(0., 0., 500., 100.)).unwrap();
        assert!(required.has_area());
        assert!(required.left >= 0. && required.right <= 500.);
        assert!(required.top >= 0. && required.bottom <= 100.);
        let shifted = plane.pre_affine(kurbo::Affine::translate((-8., 0.)));
        let mut seen = 0;
        for x in 0..500 {
            for y in 0..100 {
                let p = kurbo::Point::new(x as f64 + 0.5, y as f64 + 0.5);
                if !shifted.contains_local(p) {
                    continue;
                }
                let Some(screen) = shifted.mapping().project(p) else {
                    continue;
                };
                if screen.x < 0. || screen.x > 100. || screen.y < 0. || screen.y > 100. {
                    continue;
                }
                seen += 1;
                assert!(p.x >= required.left - 1e-8 && p.x <= required.right + 1e-8);
                assert!(p.y >= required.top - 1e-8 && p.y <= required.bottom + 1e-8);
            }
        }
        assert!(seen > 0);
    }

    fn host(
        id: u32,
        parent: Option<u32>,
        bounds: CoverageRect,
        content: [f64; 2],
    ) -> PreparationHost {
        PreparationHost {
            geometry: HostObservation {
                id,
                parent,
                bounds,
                visible: bounds,
                viewport: [bounds.right - bounds.left, bounds.bottom - bounds.top],
                offset: [0.0; 2],
                basis: [1.0, 0.0, 0.0, 1.0],
                projection: None,
                active: true,
            },
            content,
            intermediate_clip: None,
            content_origin: [0.0; 2],
        }
    }
    #[test]
    fn translated_panes_preserve_preparation_and_bound_travel_in_content_space() {
        let viewport = r(0.0, 0.0, 1800.0, 534.0);
        let mut h = host(1, None, viewport, [50046.0, 534.0]);
        h.geometry.offset = [42000.25, 0.0];
        let activity = ScrollActivityTracker::default();
        let prepare = |h| {
            prepare_hosts(
                &BTreeMap::from([(1, h)]),
                viewport,
                &activity,
                0.0,
                PreparationPolicy::default(),
            )
            .unwrap()
            .remove(&1)
            .unwrap()
        };
        let before = prepare(host_with_offset(0.0));
        let after = prepare(host_with_offset(16082.0));
        assert_eq!(before.prepared, after.prepared);
        assert_eq!(before.required, after.required);
        h.content_origin = [-16082.0, 0.0];
        h.geometry.offset = [-16000.0, 0.0];
        assert_eq!(clamped_travel(&h, 0, -1000.0), -82.0);
        assert_eq!(clamped_travel(&h, 0, 1000.0), 1000.0);

        fn host_with_offset(origin: f64) -> PreparationHost {
            let mut h = host(1, None, r(0.0, 0.0, 1800.0, 534.0), [50046.0, 534.0]);
            h.geometry.offset = [42000.25, 0.0];
            h.content_origin = [origin, 0.0];
            h
        }
    }

    #[test]
    fn projected_pane_enumerates_visible_points_after_rebasing_its_origin() {
        use crate::engine::layer_tiling::scroller_canvas_plan_for_coverage_at_origin;
        use pax_runtime_api::math::{Generic, ProjectedPlane, Transform3};

        let viewport = r(0., 0., 100. / 1.1, 100.);
        let clip = r(4., 8., 80., 65.);
        let projection = ProjectedPlane::new(
            Transform3::<Generic>::new([
                1., 0., 0., 0.001, 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0.5, 1.,
            ]),
            true,
        )
        .unwrap();
        for origin in [[0., 0.], [-500., -90.], [500., 90.]] {
            let outer = host(1, None, viewport, [500., 500.]);
            let mut pane = host(2, Some(1), viewport, [1000., 100.]);
            pane.geometry.viewport = [100., 100.];
            pane.content_origin = origin;
            pane.geometry.offset = origin;
            pane.geometry.projection = Some(projection);
            pane.intermediate_clip = Some(clip);
            let hosts = BTreeMap::from([(1, outer), (2, pane)]);
            let plans = prepare_hosts(
                &hosts,
                viewport,
                &Default::default(),
                0.,
                Default::default(),
            )
            .unwrap();
            let plan = &plans[&2];
            let tiles = scroller_canvas_plan_for_coverage_at_origin(
                1,
                String::new(),
                hosts[&2].content,
                origin,
                [100., 100.],
                plan.prepared,
                1.,
                Default::default(),
            );
            // Directly project points through the clip, independently of candidate enumeration.
            let mut visible = 0;
            for x in (0..130).step_by(5) {
                for y in (0..100).step_by(5) {
                    let local = kurbo::Point::new(f64::from(x) + 0.5, f64::from(y) + 0.5);
                    let screen = projection.mapping().project(local).unwrap();
                    if !(clip.left..clip.right).contains(&screen.x)
                        || !(clip.top..clip.bottom).contains(&screen.y)
                    {
                        continue;
                    }
                    visible += 1;
                    let x = local.x + origin[0];
                    let y = local.y + origin[1];
                    assert!(
                        (plan.required.left..plan.required.right).contains(&x)
                            && (plan.required.top..plan.required.bottom).contains(&y),
                        "required coverage at {origin:?}"
                    );
                    assert!(
                        tiles
                            .surfaces
                            .iter()
                            .any(|tile| (tile.left..tile.left + tile.width).contains(&x)
                                && (tile.top..tile.top + tile.height).contains(&y)),
                        "enumerated coverage at {origin:?}"
                    );
                }
            }
            assert!(visible > 0);
        }
    }

    #[test]
    fn malformed_branches_do_not_freeze_valid_hosts_and_recover_on_next_observation() {
        let viewport = r(0.0, 0.0, 400.0, 300.0);
        let mut hosts = BTreeMap::from([
            (1, host(1, None, viewport, [400.0, 5000.0])),
            (2, host(2, Some(1), viewport, [400.0, 5000.0])),
            (3, host(3, Some(2), viewport, [400.0, 5000.0])),
            (4, host(4, Some(1), viewport, [400.0, 5000.0])),
        ]);
        let mut activity = ScrollActivityTracker::default();
        activity.observe(4, [0.0, 0.0], 0.0, "same");
        activity.observe(4, [0.0, 80.0], 50.0, "same");
        for defect in 0..5 {
            let bad = hosts.get_mut(&2).unwrap();
            match defect {
                0 => bad.geometry.viewport[0] = -28.0,
                1 => bad.content[1] = f64::NAN,
                2 => bad.geometry.basis = [0.0; 4],
                3 => bad.geometry.parent = Some(999),
                _ => bad.geometry.parent = Some(3),
            }
            let plans =
                prepare_hosts(&hosts, viewport, &activity, 50.0, Default::default()).unwrap();
            for id in [2, 3] {
                let p = &plans[&id];
                assert!(p.unavailable_reason.is_some());
                assert!(!p.prepared.has_area());
                assert_eq!(p.rank(viewport, true).0, Coverage::OutsidePreparation);
                assert_eq!(p.deadline(viewport), None);
            }
            for id in [1, 4] {
                assert!(plans[&id].unavailable_reason.is_none());
                assert_eq!(plans[&id].rank(viewport, false).0, Coverage::Visible);
            }
            assert_eq!(
                plans[&4].rank(r(0.0, 400.0, 400.0, 100.0), false).0,
                Coverage::MovingAhead
            );
            hosts.insert(2, host(2, Some(1), viewport, [400.0, 5000.0]));
            let recovered =
                prepare_hosts(&hosts, viewport, &activity, 60.0, Default::default()).unwrap();
            assert!(recovered.values().all(|p| p.unavailable_reason.is_none()));
            assert_eq!(recovered[&3].rank(viewport, false).0, Coverage::Visible);
        }
    }

    #[test]
    fn distant_shelves_match_full_planning_during_motion_pause_and_reversal() {
        let viewport = r(0., 0., 100., 100.);
        let plan = |id, y, direction, now| {
            let mut parent = host(id, None, viewport, [100., 5000.]);
            parent.geometry.offset[1] = 1200.;
            let mut child = host(2, Some(id), r(0., y, 100., 30.), [800., 30.]);
            child.content_origin = [-100., 10.];
            child.intermediate_clip = Some(r(0., y, 80., 30.));
            let mut activity = ScrollActivityTracker::default();
            activity.observe(id, [0., 1200. - 20. * direction], 0., "p");
            activity.observe(id, parent.geometry.offset, 10., "p");
            prepare_hosts(
                &BTreeMap::from([(id, parent), (2, child)]),
                viewport,
                &activity,
                now,
                Default::default(),
            )
            .unwrap()
            .remove(&2)
            .unwrap()
        };
        for (direction, now) in [(1., 10.), (1., 300.), (-1., 10.)] {
            for y in [-1100., -590., -125., -10., 80., 215., 699., 700., 1050.] {
                // A higher parent ID forces independent planning of the child.
                let actual = plan(1, y, direction, now);
                let full = plan(3, y, direction, now);
                assert_eq!(actual.unavailable_reason, None);
                assert_eq!(actual.visible, full.visible);
                assert_eq!(actual.required, full.required);
                assert_eq!(actual.prepared, full.prepared);
                if y.abs() > 1000. {
                    assert!(actual.clips.is_empty());
                    assert!(!full.clips.is_empty());
                }
                for x in [0., 75., 125.] {
                    let tile = r(x, y, 20., 30.);
                    assert_eq!(actual.rank(tile, false), full.rank(tile, false));
                    assert_eq!(actual.rank(tile, true), full.rank(tile, true));
                    assert_eq!(actual.deadline(tile), full.deadline(tile));
                    assert_eq!(
                        actual.idle_outer_distance(tile),
                        full.idle_outer_distance(tile)
                    );
                }
            }
        }
    }

    #[test]
    fn idle_safety_follows_parent_exposure_without_multiplying_child_axes() {
        let hosts = BTreeMap::from([
            (1, host(1, None, r(0.0, 0.0, 400.0, 300.0), [400.0, 5000.0])),
            (
                2,
                host(2, Some(1), r(0.0, 200.0, 400.0, 200.0), [5000.0, 200.0]),
            ),
            (
                3,
                host(3, Some(1), r(0.0, 1050.0, 400.0, 200.0), [5000.0, 200.0]),
            ),
        ]);
        let p = prepare_hosts(
            &hosts,
            r(0.0, 0.0, 400.0, 300.0),
            &Default::default(),
            0.0,
            Default::default(),
        )
        .unwrap();
        assert_eq!(
            p[&1].rank(r(0.0, 300.0, 400.0, 100.0), false).0,
            Coverage::StationaryNear
        );
        // A shelf beyond safety is enumerated only for retaining old content.
        assert_eq!(
            p[&3].rank(r(0.0, 1050.0, 400.0, 100.0), false).0,
            Coverage::OutsidePreparation
        );
        assert_eq!(
            p[&3].rank(r(0.0, 1050.0, 400.0, 100.0), true).0,
            Coverage::FartherPreparation
        );
        assert_eq!(
            p[&3].rank(r(450.0, 1050.0, 100.0, 100.0), true).0,
            Coverage::OutsidePreparation
        );
        assert_eq!(
            p[&2].rank(r(450.0, 200.0, 100.0, 80.0), false).0,
            Coverage::StationaryNear
        );
        assert_eq!(
            p[&3].idle_outer_distance(r(0., 1050., 400., 100.)),
            Some(750.)
        );
        assert_eq!(p[&3].idle_outer_distance(r(450., 1050., 100., 100.)), None);
        assert_eq!(p[&1].idle_outer_distance(r(0., 1400., 400., 100.)), None);
        // Parent Y safety + child X safety must not create a Cartesian corner.
        assert_eq!(
            p[&2].rank(r(450.0, 320.0, 100.0, 40.0), false).0,
            Coverage::OutsidePreparation
        );
    }
    #[test]
    fn moving_parent_exposes_child_but_not_its_idle_horizontal_axis() {
        let hosts = BTreeMap::from([
            (1, host(1, None, r(0.0, 0.0, 400.0, 300.0), [400.0, 5000.0])),
            (
                2,
                host(2, Some(1), r(0.0, 400.0, 400.0, 100.0), [5000.0, 100.0]),
            ),
        ]);
        let mut a = ScrollActivityTracker::default();
        a.observe(1, [0.0, 0.0], 0.0, "");
        a.observe(1, [0.0, 100.0], 50.0, "");
        let p = prepare_hosts(
            &hosts,
            r(0.0, 0.0, 400.0, 300.0),
            &a,
            50.0,
            Default::default(),
        )
        .unwrap();
        assert_eq!(p[&2].prepared, r(0.0, 0.0, 400.0, 100.0));
        assert_eq!(p[&2].deadline(r(0.0, 400.0, 100.0, 100.0)), Some(100.0));
        assert_eq!(p[&2].deadline(r(500.0, 400.0, 100.0, 100.0)), None);
    }
    #[test]
    fn equal_motion_clips_keep_the_full_sweep_and_tile_entry_times() {
        let viewport = r(0., 0., 100., 80.);
        let outer = host(1, None, viewport, [200., 300.]);
        let mut inner = host(2, Some(1), r(-12., 50., 180., 80.), [400., 400.]);
        inner.intermediate_clip = Some(r(10., 40., 110., 130.));
        let mut content = host(3, Some(2), r(15., 65., 160., 45.), [400., 400.]);
        for clip in [r(20., 60., 55., 35.), r(250., 60., 35., 35.)] {
            content.intermediate_clip = Some(clip);
            for travel in [[0., 0.], [0., 75.], [40., -20.]] {
                let compact = trajectory(
                    &[&outer, &inner, &content],
                    viewport,
                    &[travel, [0.; 2], [0.; 2]],
                );
                assert_eq!(compact.len(), if travel == [0.; 2] { 1 } else { 2 });
                let case = |rect, delta| MovingClip { rect, delta };
                let separate = [
                    case(viewport, travel),
                    case(outer.geometry.bounds, travel),
                    case(inner.geometry.bounds, [0.; 2]),
                    case(inner.intermediate_clip.unwrap(), [0.; 2]),
                    case(content.geometry.bounds, [0.; 2]),
                    case(clip, [0.; 2]),
                ];
                assert_eq!(swept_intersection(&compact), swept_intersection(&separate));
                for y in (0..160).step_by(7) {
                    for x in (0..160).step_by(7) {
                        let tile = r(f64::from(x), f64::from(y), 13., 11.);
                        assert_eq!(
                            intersection_start(&compact, tile),
                            intersection_start(&separate, tile)
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn nested_scroll_enumerates_tiles_exposed_just_before_the_shelf_leaves() {
        let viewport = r(0., 0., 320., 240.);
        let outer = host(1, None, viewport, [320., 2000.]);
        let shelf = host(2, Some(1), r(0., 269., 320., 120.), [2000., 120.]);
        let tile = r(512., 256., 256., 256.);
        let sweep =
            PreparedHost::observed_exposure(&[&outer, &shelf], viewport, &[[0., 750.], [400., 0.]]);
        // Halfway through the gesture, the exposed content reaches x=520
        // and the shelf still has 14 visible pixels of height.
        assert!(sweep.intersects(tile));
        assert!(sweep.bounds.intersects(tile), "{:?}", sweep.bounds);
        assert!(!sweep.intersects(r(768., 256., 256., 256.)));
    }

    #[test]
    fn thin_child_crossing_between_endpoints_is_not_missed() {
        let clips = [
            MovingClip {
                rect: r(0.0, 0.0, 10.0, 10.0),
                delta: [0.0, 100.0],
            },
            MovingClip {
                rect: r(0.0, 40.0, 10.0, 10.0),
                delta: [0.0; 2],
            },
        ];
        assert_eq!(swept_intersection(&clips), r(0.0, 40.0, 10.0, 10.0));
    }
    #[test]
    fn simultaneous_axes_do_not_admit_cartesian_sweep_corners() {
        let p = PreparedHost {
            unavailable_reason: None,
            visible: r(0.0, 0.0, 10.0, 10.0),
            required: Default::default(),
            prepared: Default::default(),
            clips: vec![MovingClip {
                rect: r(0.0, 0.0, 10.0, 10.0),
                delta: [100.0, 100.0],
            }],
            safety: vec![],
            reversal: vec![],
            retention: vec![],
            outer_forward_retention: None,
            reserve: vec![],
            horizon_ms: 100.0,
        };
        assert!(p.deadline(r(50.0, 50.0, 5.0, 5.0)).is_some());
        assert_eq!(p.deadline(r(0.0, 90.0, 5.0, 5.0)), None);
    }
    #[test]
    fn intermediate_clip_and_redundant_wrappers_stay_tight() {
        let mut child = host(2, Some(1), r(0.0, 0.0, 400.0, 300.0), [5000.0, 300.0]);
        child.intermediate_clip = Some(r(50.0, 20.0, 100.0, 100.0));
        let hosts = BTreeMap::from([
            (1, host(1, None, r(0.0, 0.0, 400.0, 300.0), [400.0, 5000.0])),
            (2, child),
        ]);
        let p = prepare_hosts(
            &hosts,
            r(0.0, 0.0, 400.0, 300.0),
            &Default::default(),
            0.0,
            Default::default(),
        )
        .unwrap();
        assert_eq!(p[&2].required, r(50.0, 20.0, 100.0, 100.0));
        assert_eq!(
            p[&2].rank(r(60.0, 130.0, 20.0, 20.0), false).0,
            Coverage::OutsidePreparation
        );
    }

    #[test]
    fn stationary_interval_moves_inside_a_finite_pane() {
        // A signed content origin and native overscroll use the nearest reachable pose.
        let reach = |at| stationary_reach(at, -100., 1100., 100., 100.);
        assert_eq!(reach(-140.), [0., 200.]);
        assert_eq!(reach(-90.), [-10., 190.]);
        assert_eq!(reach(400.), [-100., 100.]);
        assert_eq!(reach(890.), [-190., 10.]);
        assert_eq!(reach(950.), [-200., 0.]);
        assert_eq!(stationary_reach(15., 0., 150., 100., 100.), [-15., 35.]);
        assert_eq!(stationary_reach(12., 0., 90., 100., 100.), [0., 0.]);
    }

    #[test]
    fn exact_tile_boundary_has_idle_coverage_and_pause_does_not_remove_it() {
        let hosts =
            BTreeMap::from([(1, host(1, None, r(0.0, 0.0, 400.0, 640.0), [400.0, 5000.0]))]);
        let p = prepare_hosts(
            &hosts,
            r(0.0, 0.0, 400.0, 640.0),
            &Default::default(),
            5000.0,
            Default::default(),
        )
        .unwrap();
        assert_eq!(p[&1].required, r(0.0, 0.0, 400.0, 640.0));
        assert_eq!(
            p[&1].rank(r(0.0, 640.0, 400.0, 640.0), false).0,
            Coverage::StationaryNear
        );
        assert_eq!(
            p[&1].rank(r(0.0, 1280.0, 400.0, 640.0), false).0,
            Coverage::StationaryNear
        );
        let retained_edge = r(0.0, 1920.0, 400.0, 640.0);
        assert_eq!(
            p[&1].rank(retained_edge, false).0,
            Coverage::OutsidePreparation
        );
        assert_eq!(
            p[&1].rank(retained_edge, true).0,
            Coverage::FartherPreparation
        );
        assert_eq!(
            p[&1].rank(r(0.0, 2560.0, 400.0, 640.0), true).0,
            Coverage::OutsidePreparation
        );
    }

    #[test]
    fn reversal_buffer_prepares_cold_tiles_through_pauses_and_switches_immediately() {
        let mut h = host(1, None, r(0.0, 0.0, 400.0, 300.0), [400.0, 5000.0]);
        h.geometry.offset[1] = 600.0;
        let hosts = BTreeMap::from([(1, h)]);
        let mut activity = ScrollActivityTracker::default();
        activity.observe(1, [0.0, 500.0], 0.0, "same");
        activity.observe(1, [0.0, 600.0], 50.0, "same");
        let moving = prepare_hosts(
            &hosts,
            r(0.0, 0.0, 400.0, 300.0),
            &activity,
            50.0,
            Default::default(),
        )
        .unwrap();
        let paused = prepare_hosts(
            &hosts,
            r(0.0, 0.0, 400.0, 300.0),
            &activity,
            5000.0,
            Default::default(),
        )
        .unwrap();
        let near = r(0.0, 300.0, 400.0, 100.0);
        assert_eq!(moving[&1].rank(near, false).0, Coverage::MovingAhead);
        assert_eq!(paused[&1].rank(near, true).0, Coverage::StationaryNear);
        assert_eq!(
            paused[&1].rank(r(0.0, -100.0, 400.0, 50.0), false).0,
            Coverage::ReversalNear
        );
        let trailing = r(0.0, -250.0, 400.0, 50.0);
        assert_eq!(paused[&1].rank(trailing, false).0, Coverage::ReversalNear);
        assert_eq!(paused[&1].rank(trailing, true).0, Coverage::ReversalNear);
        assert_eq!(
            paused[&1].rank(r(0.0, -500.0, 400.0, 50.0), true).0,
            Coverage::OutsidePreparation
        );
        activity.observe(1, [0.0, 500.0], 100.0, "same");
        let reversed = prepare_hosts(
            &hosts,
            r(0.0, 0.0, 400.0, 300.0),
            &activity,
            100.0,
            Default::default(),
        )
        .unwrap();
        assert_eq!(reversed[&1].rank(trailing, false).0, Coverage::MovingAhead);
        assert_eq!(reversed[&1].rank(near, false).0, Coverage::ReversalNear);
        assert_eq!(moving[&1].rank(trailing, false).0, Coverage::ReversalNear);
    }

    #[test]
    fn reverse_coverage_inherits_parent_clip_without_warming_idle_child_axis() {
        let mut parent = host(1, None, r(0.0, 0.0, 200.0, 150.0), [400.0, 5000.0]);
        parent.geometry.viewport = [400.0, 300.0];
        parent.geometry.offset[1] = 600.0;
        parent.geometry.basis = [0.5, 0.0, 0.0, 0.5];
        let mut child = host(2, Some(1), r(0.0, -125.0, 200.0, 50.0), [5000.0, 100.0]);
        child.geometry.viewport = [400.0, 100.0];
        child.geometry.basis = parent.geometry.basis;
        let hosts = BTreeMap::from([(1, parent), (2, child)]);
        let mut activity = ScrollActivityTracker::default();
        activity.observe(1, [0.0, 500.0], 0.0, "");
        activity.observe(1, [0.0, 600.0], 50.0, "");
        // Historical child movement must not give this currently hidden shelf
        // its own reverse/forward horizontal footprint.
        activity.observe(2, [100.0, 0.0], 0.0, "");
        activity.observe(2, [200.0, 0.0], 50.0, "");
        let plans = prepare_hosts(
            &hosts,
            r(0.0, 0.0, 200.0, 150.0),
            &activity,
            5000.0,
            Default::default(),
        )
        .unwrap();
        assert_eq!(
            plans[&2].rank(r(0.0, -125.0, 200.0, 50.0), false).0,
            Coverage::ReversalNear
        );
        assert_eq!(
            plans[&2].rank(r(250.0, -125.0, 100.0, 50.0), false).0,
            Coverage::OutsidePreparation
        );
        assert_eq!(
            plans[&1].rank(r(0.0, -151.0, 200.0, 1.0), false).0,
            Coverage::OutsidePreparation
        );
    }

    #[test]
    fn readiness_samples_are_bounded_deduplicated_and_include_queue_latency() {
        let mut latency = PreparationLatency::default();
        assert_eq!(latency.policy().horizon_ms, 250.0);
        latency.observe(&[("a".into(), 200.0)]);
        assert_eq!(latency.policy().horizon_ms, 450.0);
        latency.observe(&[("a".into(), 900.0)]);
        assert_eq!(latency.policy().horizon_ms, 450.0);
        latency.observe(&[("b".into(), 10000.0)]);
        assert_eq!(latency.policy().horizon_ms, 750.0);
        latency.observe(&[("bad".into(), f64::NAN)]);
        assert_eq!(latency.policy().horizon_ms, 750.0);
        for i in 0..50 {
            latency.observe(&[(i.to_string(), 20.0)]);
        }
        assert_eq!(latency.policy().horizon_ms, 250.0);
        assert_eq!(latency.seen.len(), 1);
    }

    #[test]
    fn forward_reserve_survives_pauses_at_lower_priority_and_reverses() {
        let mut h = host(1, None, r(0.0, 0.0, 400.0, 300.0), [400.0, 10000.0]);
        h.geometry.offset[1] = 3000.0;
        let hosts = BTreeMap::from([(1, h)]);
        let mut a = ScrollActivityTracker::default();
        a.observe(1, [0.0, 2990.0], 0.0, "");
        a.observe(1, [0.0, 3000.0], 50.0, "");
        let plans = |a: &ScrollActivityTracker, now| {
            prepare_hosts(
                &hosts,
                r(0.0, 0.0, 400.0, 300.0),
                a,
                now,
                Default::default(),
            )
            .unwrap()
        };
        let far = r(0.0, 1500.0, 400.0, 100.0);
        let moving = plans(&a, 50.0);
        assert_eq!(moving[&1].rank(far, false).0, Coverage::ForwardReserve);
        assert_eq!(
            moving[&1].rank(r(0.0, 2100.0, 400.0, 100.0), false).0,
            Coverage::OutsidePreparation
        );
        let paused = plans(&a, 1000.0);
        assert_eq!(paused[&1].rank(far, false).0, Coverage::ForwardReserve);
        assert!(paused[&1].rank(far, false).1 > moving[&1].rank(far, false).1);
        assert_eq!(
            plans(&a, 1600.0)[&1].rank(far, false).0,
            Coverage::ForwardReserve
        );
        assert_eq!(
            plans(&a, 1600.0)[&1].rank(far, true).0,
            Coverage::ForwardReserve
        );
        assert!(plans(&a, 1600.0)[&1].rank(far, false).1 > paused[&1].rank(far, false).1);
        a.observe(1, [0.0, 2999.0], 100.0, "");
        let reversed = plans(&a, 100.0);
        assert_eq!(reversed[&1].rank(far, true).0, Coverage::OutsidePreparation);
        assert_eq!(
            reversed[&1].rank(r(0.0, -1500.0, 400.0, 100.0), false).0,
            Coverage::ForwardReserve
        );
    }

    #[test]
    fn distant_shelf_still_validates_and_preserves_emerging_descendants() {
        let viewport = r(0., 0., 120., 90.);
        let mut parent = host(1, None, viewport, [120., 6000.]);
        let mut shelf = host(2, Some(1), r(0., 950., 120., 40.), [800., 40.]);
        let leaf = host(3, Some(2), r(0., 950., 60., 40.), [60., 40.]);
        let mut activity = ScrollActivityTracker::default();
        activity.observe(1, [0., 0.], 0., "page");
        activity.observe(1, [0., 45.], 10., "page");
        parent.geometry.offset[1] = 45.;
        shelf.geometry.basis = [0.; 4];
        let mut hosts = BTreeMap::from([(1, parent), (2, shelf), (3, leaf)]);
        let plan = |hosts: &BTreeMap<u32, PreparationHost>| {
            prepare_hosts(hosts, viewport, &activity, 10., Default::default()).unwrap()
        };
        let invalid = plan(&hosts);
        for id in [2, 3] {
            assert_eq!(
                invalid[&id].unavailable_reason,
                Some("singular surface transform")
            );
        }
        hosts.get_mut(&2).unwrap().geometry.basis = [1., 0., 0., 1.];
        let hidden = plan(&hosts);
        for id in [2, 3] {
            assert!(hidden[&id].unavailable_reason.is_none());
            assert!(hidden[&id].clips.is_empty());
            assert!(!hidden[&id].prepared.has_area());
            assert_eq!(hidden[&id].deadline(viewport), None);
        }
        for id in [2, 3] {
            hosts.get_mut(&id).unwrap().geometry.bounds = r(0., 450., 60., 40.);
        }
        let incoming = plan(&hosts);
        for id in [2, 3] {
            assert!(incoming[&id].prepared.has_area());
            assert_eq!(
                incoming[&id].rank(hosts[&id].geometry.bounds, false).0,
                Coverage::MovingAhead
            );
        }
    }

    #[test]
    fn deep_parent_reserve_does_not_multiply_nested_idle_axes() {
        let hosts = BTreeMap::from([
            (
                1,
                host(1, None, r(0.0, 0.0, 400.0, 300.0), [400.0, 10000.0]),
            ),
            (
                2,
                host(2, Some(1), r(0.0, 1500.0, 400.0, 100.0), [5000.0, 100.0]),
            ),
        ]);
        let mut a = ScrollActivityTracker::default();
        a.observe(1, [0.0, 0.0], 0.0, "");
        a.observe(1, [0.0, 10.0], 50.0, "");
        // Even recently moved but now offscreen children cannot multiply pad.
        a.observe(2, [0.0, 0.0], 0.0, "");
        a.observe(2, [10.0, 0.0], 50.0, "");
        let p = prepare_hosts(
            &hosts,
            r(0.0, 0.0, 400.0, 300.0),
            &a,
            500.0,
            Default::default(),
        )
        .unwrap();
        assert_eq!(p[&2].prepared, r(0.0, 0.0, 400.0, 100.0));
        assert_eq!(
            p[&2].rank(r(0.0, 1500.0, 400.0, 100.0), false).0,
            Coverage::ForwardReserve
        );
        assert_eq!(
            p[&2].rank(r(500.0, 1500.0, 100.0, 100.0), false).0,
            Coverage::OutsidePreparation
        );
    }

    #[test]
    fn urgent_prediction_can_exceed_old_two_viewport_cap() {
        let hosts = BTreeMap::from([(
            1,
            host(1, None, r(0.0, 0.0, 400.0, 300.0), [400.0, 10000.0]),
        )]);
        let mut a = ScrollActivityTracker::default();
        a.observe(1, [0.0, 0.0], 0.0, "");
        a.observe(1, [0.0, 500.0], 50.0, "");
        let p = prepare_hosts(
            &hosts,
            r(0.0, 0.0, 400.0, 300.0),
            &a,
            50.0,
            Default::default(),
        )
        .unwrap();
        assert_eq!(
            p[&1].rank(r(0.0, 1000.0, 400.0, 100.0), false).0,
            Coverage::MovingAhead
        );
        assert_eq!(
            p[&1].rank(r(0.0, 1700.0, 400.0, 100.0), false).0,
            Coverage::ForwardReserve
        );
    }

    #[test]
    fn safety_is_local_scale_aware_and_content_bounded() {
        let mut h = host(1, None, r(20.0, 30.0, 200.0, 150.0), [400.0, 1000.0]);
        h.geometry.viewport = [400.0, 300.0];
        h.geometry.basis = [0.5, 0.0, 0.0, 0.5];
        let hosts = BTreeMap::from([(1, h)]);
        let p = prepare_hosts(
            &hosts,
            r(0.0, 0.0, 500.0, 500.0),
            &Default::default(),
            0.0,
            Default::default(),
        )
        .unwrap();
        assert_eq!(p[&1].required, r(0.0, 0.0, 400.0, 300.0));
        assert_eq!(
            p[&1].rank(r(20.0, 180.0, 200.0, 50.0), false).0,
            Coverage::StationaryNear
        );
        assert_eq!(
            p[&1].rank(r(20.0, 495.0, 200.0, 20.0), false).0,
            Coverage::OutsidePreparation
        );
        assert_eq!(
            p[&1].rank(r(20.0, 495.0, 200.0, 20.0), true).0,
            Coverage::FartherPreparation
        );
        assert_eq!(p[&1].prepared, r(0.0, 0.0, 400.0, 1000.0));
    }
}

/// Immutable input to the admission shadow. Use the tile planner's joint
/// motion interval so simultaneous ancestor and child scrolls share one clock.
pub(crate) struct ObservedExposure {
    clips: Vec<MovingClip>,
    pub(crate) bounds: CoverageRect,
}
impl PreparedHost {
    pub(crate) fn observed_exposure(
        chain: &[&PreparationHost],
        viewport: CoverageRect,
        deltas: &[[f64; 2]],
    ) -> ObservedExposure {
        let clips = trajectory(chain, viewport, deltas);
        let bounds = swept_intersection(&clips);
        ObservedExposure { clips, bounds }
    }
}
impl ObservedExposure {
    pub(crate) fn intersects(&self, target: CoverageRect) -> bool {
        intersection_start(&self.clips, target).is_some()
    }
}
