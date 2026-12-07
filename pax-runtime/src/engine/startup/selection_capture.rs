//! Release-optimized admission diagnostics, owned by one application and one capture window.
use super::{admission::AdmissionQueue, PendingMount};
use crate::engine::selection_policy::geometry::{footprint, Footprint};
use crate::viewport_proximity::{admission_cache::Watched, RankStats};
use crate::{ExpandedNode, RuntimeContext};
use pax_runtime_api::properties::DependencyEventQueue;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use web_time::Instant;

const EVENT_LIMIT: usize = 32768;
const FRONTIER_LIMIT: usize = 2048;

type Life = (u32, u64, u32, u64);
fn life(p: &PendingMount) -> Life {
    (
        p.key.0.to_u32(),
        p.parent_epoch,
        p.key.2.to_u32(),
        p.child_epoch,
    )
}
#[derive(Clone, PartialEq, Serialize)]
struct Job {
    age: u32,
    priority_age: u32,
    life: Life,
    owner: u32,
    group: Option<u32>,
    kind: String,
    component: String,
}
#[derive(Serialize)]
struct Choice {
    at: f64,
    observation: u32,
    add: Vec<Job>,
    remove: Vec<u32>,
    geometry: Vec<Footprint>,
    signal_geometry: Vec<Footprint>,
    discarded: Option<&'static str>,
    eligible: usize,
    selected: Option<u32>,
}
#[derive(Serialize)]
struct Event {
    at: f64,
    frame: u32,
    grant: Option<u32>,
    phase: &'static str,
    arrival: u32,
    parent: u32,
    node: u32,
    parent_epoch: u64,
    child_epoch: u64,
}

#[derive(Serialize)]
struct Grant {
    id: u32,
    frame: u32,
    start: f64,
    end: Option<f64>,
    allowance_ms: f64,
}

#[derive(Default, Serialize)]
pub struct Report {
    // Mount receipts can be joined to the granting interval and subsequent
    // publication without paying for exhaustive geometry in a timing run.
    mounts: Vec<(f64, u32, u32, u64, Option<u32>, u32)>,
    nodes: Vec<crate::node_inspection::NodeInspection>,
    events: Vec<Event>,
    grants: Vec<Grant>,
    dropped: usize,
    frontier_truncated: bool,
    signal_reads: u64,
    full_reads: u64,
    dependency_overflows: u32,
    signal_disagreements: u32,
    choices: Vec<Choice>,
    // Actual selections continue after expensive frontier capture ends so an
    // earlier alternative can be followed to its real selection.
    receipts: Vec<(f64, u32)>,
}
pub(crate) struct Capture {
    frame: u32,
    next_grant: u32,
    grant: Option<u32>,
    waiting: BTreeMap<u32, Vec<PendingMount>>,
    clock: Instant,
    base: f64,
    maximum: usize,
    previous: BTreeMap<u32, Job>,
    footprints: BTreeMap<u32, Footprint>,
    report: Report,
    recording: bool,
    changes: DependencyEventQueue,
    watches: BTreeMap<u32, Watched<Footprint>>,
    structure_revision: u64,
    watch_stats: RankStats,
}
impl Capture {
    fn now(&self) -> f64 {
        self.base + self.clock.elapsed().as_secs_f64() * 1000.
    }

    fn event(&mut self, phase: &'static str, w: &PendingMount) -> bool {
        if self.report.events.len() >= EVENT_LIMIT {
            self.report.dropped += 1;
            return false;
        }
        self.report.events.push(Event {
            at: self.now(),
            frame: self.frame,
            grant: self.grant,
            phase,
            arrival: w.arrival,
            parent: w.key.0.to_u32(),
            node: w.key.2.to_u32(),
            parent_epoch: w.parent_epoch,
            child_epoch: w.child_epoch,
        });
        true
    }

    fn observe_pending(&mut self, w: &PendingMount, existing: bool) {
        if self.report.events.len() >= EVENT_LIMIT {
            self.report.dropped += 1;
            return;
        }
        let ready = w.legal_now();
        let phase = match (existing, ready) {
            (true, true) => "existing-ready",
            (true, false) => "existing-blocked",
            (false, true) => "queued-ready",
            (false, false) => "queued-blocked",
        };
        if self.event(phase, w) && !ready {
            self.waiting
                .entry(w.key.0.to_u32())
                .or_default()
                .push(w.clone());
        }
    }
}

/// Start a fresh window in this engine. `base` aligns times with the browser's
/// monotonic clock. Zero skips the optional full-frontier audit.
pub fn start(ctx: &RuntimeContext, base: f64, maximum: usize) {
    let mut capture = Capture {
        clock: Instant::now(),
        base,
        maximum: maximum.min(128),
        frame: 0,
        grant: None,
        next_grant: 0,
        waiting: Default::default(),
        previous: Default::default(),
        footprints: Default::default(),
        report: Report::default(),
        recording: false,
        changes: Default::default(),
        watches: Default::default(),
        structure_revision: 0,
        watch_stats: Default::default(),
    };
    // These jobs predate the window. Their observed readiness is a lower bound on
    // how long they have been ready, never a reconstructed enqueue timestamp.
    let startup = ctx.startup.borrow();
    for w in startup
        .incoming
        .iter()
        .chain(&startup.stack)
        .chain(&startup.deferred)
        .chain(startup.spatial.all_pending())
        .chain(
            startup
                .live_mounts
                .iter()
                .flat_map(|live| live.pending_capture_jobs()),
        )
    {
        capture.observe_pending(w, true);
    }
    *ctx.mount_capture.borrow_mut() = Some(capture);
}
/// Associate subsequent events with this host frame.
pub fn observation(ctx: &RuntimeContext, serial: u32) {
    if let Some(c) = ctx.mount_capture.borrow_mut().as_mut() {
        c.frame = serial;
    }
}
/// Stop the window and resolve the remaining live node IDs for offline inspection.
pub fn finish(ctx: &RuntimeContext) -> Option<Report> {
    let mut report = ctx.mount_capture.borrow_mut().take()?.report;
    // Resolve names after the timed window, while the app still owns its node cache.
    let mut nodes = BTreeSet::new();
    for event in &report.events {
        nodes.insert(event.parent);
        nodes.insert(event.node);
    }
    report.nodes = nodes
        .into_iter()
        .filter_map(|id| ctx.inspect_node(id))
        .collect();
    Some(report)
}
pub(super) fn queued(ctx: &RuntimeContext, w: &PendingMount) {
    if let Some(c) = ctx.mount_capture.borrow_mut().as_mut() {
        c.observe_pending(w, false);
    }
}
pub(in crate::engine) fn installed(ctx: &RuntimeContext, parent: u32) {
    if let Some(c) = ctx.mount_capture.borrow_mut().as_mut() {
        if let Some(jobs) = c.waiting.remove(&parent) {
            for w in jobs {
                if w.legal_now() {
                    c.event("eligible", &w);
                } else if w.child.upgrade().is_some() && w.parent.upgrade().is_some() {
                    // A second installation can make a still-pending job runnable.
                    if ctx.startup.borrow().queued.contains(&w.key) {
                        c.waiting.entry(parent).or_default().push(w);
                    }
                }
            }
        }
    }
}
pub(in crate::engine) fn selected(ctx: &RuntimeContext, work: &PendingMount) {
    if let Some(c) = ctx.mount_capture.borrow_mut().as_mut() {
        c.event("selected", work);
    }
}
pub(super) fn begin_grant(ctx: &RuntimeContext, allowance_ms: f64) {
    if let Some(c) = ctx.mount_capture.borrow_mut().as_mut() {
        c.next_grant += 1;
        c.grant = Some(c.next_grant);
        if c.report.grants.len() < EVENT_LIMIT {
            c.report.grants.push(Grant {
                id: c.next_grant,
                frame: c.frame,
                start: c.now(),
                end: None,
                allowance_ms,
            });
        } else {
            c.report.dropped += 1;
        }
    }
}
pub(super) fn end_grant(ctx: &RuntimeContext) {
    if let Some(c) = ctx.mount_capture.borrow_mut().as_mut() {
        let end = c.now();
        if let Some(last) = c.report.grants.last_mut() {
            if Some(last.id) == c.grant {
                last.end = Some(end);
            }
        }
        c.grant = None;
    }
}
pub(super) fn mounted(ctx: &RuntimeContext, work: &PendingMount, child: &ExpandedNode) {
    let mut state = ctx.mount_capture.borrow_mut();
    let Some(c) = state.as_mut() else { return };
    if !c.event("mounted", work) {
        return;
    }
    let group = ctx
        .visible_groups
        .borrow()
        .capture_anchor(child.id.to_u32())
        .map(|(id, _)| id);
    c.report.mounts.push((
        c.base + c.clock.elapsed().as_secs_f64() * 1000.,
        child.id.to_u32(),
        work.key.0.to_u32(),
        child.mount_epoch.get(),
        group,
        work.arrival,
    ));
}

pub(super) fn before(ctx: &RuntimeContext, q: &AdmissionQueue) {
    let mut state = ctx.mount_capture.borrow_mut();
    let Some(s) = state.as_mut() else { return };
    s.recording =
        !s.report.frontier_truncated && s.report.choices.len() < s.maximum && s.frame != 0;
    if !s.recording {
        return;
    }
    let at = s.base + s.clock.elapsed().as_secs_f64() * 1000.;
    let mut jobs = BTreeMap::new();
    let mut anchors = BTreeSet::new();
    let mut geometry = Vec::new();
    let mut signal_geometry = Vec::new();
    while let Some(key) = s.changes.pop() {
        if let Some(w) = s.watches.get_mut(&(key as u32)) {
            w.invalidate();
        }
    }
    let revision = ctx.admission_changes.borrow().revision;
    let ancestry_changed = s.structure_revision != revision;
    s.structure_revision = revision;
    let startup = ctx.startup.borrow();
    let groups = ctx.visible_groups.borrow();
    for work in q
        .all_pending()
        .chain(startup.stack.iter())
        .chain(startup.deferred.iter())
        .chain(startup.incoming.iter())
    {
        let (Some(parent), Some(child)) = (work.parent.upgrade(), work.child.upgrade()) else {
            continue;
        };
        if !work.runnable(&parent, &child) {
            continue;
        }
        if jobs.len() == FRONTIER_LIMIT {
            s.report.frontier_truncated = true;
            s.recording = false;
            return;
        }
        let id = work.arrival;
        let (group, anchor, priority_age) = groups.scheduling_anchor(&parent, &child, id);
        let owner = anchor.id.to_u32();
        if anchors.insert(owner) {
            if ancestry_changed
                || s.watches
                    .get(&owner)
                    .is_none_or(|w| !w.reusable() || w.value.epoch != anchor.mount_epoch.get())
            {
                let old_value = s.watches.get(&owner).map(|w| w.value.clone());
                let next = Watched::observe(
                    s.watches.get_mut(&owner),
                    || footprint(ctx, &anchor),
                    &s.changes,
                    u64::from(owner),
                    &mut s.watch_stats,
                );
                s.report.signal_reads += 1;
                if old_value.as_ref() != Some(&next.value) {
                    signal_geometry.push(next.value.clone());
                }
                s.watches.insert(owner, next);
            }
            let fp = footprint(ctx, &anchor);
            s.report.full_reads += 1;
            if s.watches[&owner].value != fp {
                s.report.signal_disagreements += 1;
            }
            s.report.dependency_overflows = s.watch_stats.overflows;
            if s.footprints.get(&owner) != Some(&fp) {
                geometry.push(fp.clone());
                s.footprints.insert(owner, fp);
            }
        }
        let job = if let Some(old) = s.previous.get(&id).filter(|old| {
            old.owner == owner && old.group == group && old.priority_age == priority_age
        }) {
            old.clone()
        } else {
            let instance = child.instance_node.borrow();
            let base = instance.base();
            let short = |s: String| s.rsplit("::").next().unwrap_or("").to_owned();
            Job {
                age: id,
                priority_age,
                life: life(work),
                owner,
                group,
                kind: base
                    .template_node_type_id
                    .as_ref()
                    .map(|id| short(id.to_string()))
                    .unwrap_or_default(),
                component: base
                    .template_node_identifier
                    .as_ref()
                    .map(|id| short(id.get_containing_component_type_id().to_string()))
                    .unwrap_or_default(),
            }
        };
        jobs.insert(id, job);
    }
    s.watches.retain(|id, _| anchors.contains(id));
    let add = jobs
        .iter()
        .filter(|(id, j)| s.previous.get(id) != Some(j))
        .map(|(_, j)| j.clone())
        .collect();
    let remove = s
        .previous
        .keys()
        .filter(|k| !jobs.contains_key(k))
        .copied()
        .collect();
    s.report.choices.push(Choice {
        at,
        observation: s.frame,
        add,
        remove,
        geometry,
        signal_geometry,
        discarded: None,
        eligible: jobs.len(),
        selected: None,
    });
    s.previous = jobs;
}

pub(super) fn after(ctx: &RuntimeContext, selected: Option<&PendingMount>) {
    let mut state = ctx.mount_capture.borrow_mut();
    let Some(s) = state.as_mut() else { return };
    if let Some(id) = selected.map(|p| p.arrival) {
        if s.report.receipts.len() < EVENT_LIMIT {
            s.report
                .receipts
                .push((s.base + s.clock.elapsed().as_secs_f64() * 1000., id));
        } else {
            s.report.dropped += 1;
        }
        if s.recording {
            let decision = s.report.choices.last_mut().unwrap();
            decision.selected = Some(id);
            if !s.previous.contains_key(&id) {
                let work = selected.unwrap();
                decision.discarded = Some(match (work.parent.upgrade(), work.child.upgrade()) {
                    (None, _) => "retired parent",
                    (_, None) => "retired child",
                    (Some(p), Some(c))
                        if p.mount_epoch.get() != work.parent_epoch
                            || c.mount_epoch.get() != work.child_epoch =>
                    {
                        "retired lifetime"
                    }
                    (_, Some(c)) if c.attached.get() != 0 => "already mounted",
                    (Some(p), Some(c)) if !p.accepts_pending_child(&c) => "replaced attachment",
                    _ => "changed presentation parent",
                });
            }
        }
    }
    s.recording = false;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        api::{Platform, OS},
        ExpandedNodeIdentifier,
    };

    #[test]
    fn windows_are_per_engine_bounded_and_reset_on_stop() {
        let engine = || {
            crate::test_support::empty_engine(
                (100., 100.),
                Platform::Web,
                OS::Mac,
                Box::new(|| 0),
                Default::default(),
            )
        };
        let a = engine();
        let b = engine();
        let a = &a.runtime_context;
        let b = &b.runtime_context;
        let stale = PendingMount {
            arrival: 1,
            parent: Default::default(),
            child: Default::default(),
            parent_epoch: 0,
            child_epoch: 0,
            key: (ExpandedNodeIdentifier(1), 0, ExpandedNodeIdentifier(2), 0),
        };
        start(a, 100., 0);
        start(b, 200., 0);
        observation(a, 4);
        begin_grant(a, 2.);
        for _ in 0..EVENT_LIMIT + 2 {
            selected(a, &stale);
        }
        end_grant(a);
        let report = finish(a).unwrap();
        assert_eq!(report.events.len(), EVENT_LIMIT);
        assert_eq!(report.dropped, 2);
        assert_eq!(report.events[0].frame, 4);
        assert_eq!(report.events[0].grant, Some(report.grants[0].id));
        assert!(report.grants[0].end.unwrap() >= report.grants[0].start);
        assert!(finish(a).is_none());
        assert!(finish(b).unwrap().events.is_empty());
    }
}
