//! The admitted unit is still an ordinary detached child attachment. The
//! selector owns weak identities and observations, never a displayed scene.
use super::{
    activity::{Activity, Gesture},
    geometry::{footprint, indexed_bounds},
    indexed::{Indexed, Next},
    *,
};
use crate::engine::startup::{projected_height::Loans, MountKey, PendingMount};
use crate::engine::surface_preparation::PreparationHost;
use crate::viewport_proximity::{admission_cache::Watched, RankStats};
use crate::{ExpandedNode, RuntimeContext};
use pax_runtime_api::properties::DependencyEventQueue;
use std::collections::{BTreeSet, VecDeque};
use std::rc::{Rc, Weak};
use web_time::Instant;

// Do not renew this window from momentum or programmatic offset changes.
const INTERACTIVE_INPUT_MS: f64 = 100.;

#[derive(Default, Clone, serde::Serialize)]
pub(crate) struct Counts {
    registered: u32,
    selected: u32,
    discarded: u32,
    geometry_reads: u32,
    pub(in crate::engine) maintenance: u32,
    cycles: u32,
    pub grant_count: u32,
    pub grants_with_mount: u32,
    pub conditional_units: u32,
    pub peak_frontier: usize,
    pub max_unit_ms: f64,
    pub max_selection_ms: f64,
    pub mounted: u32,
    pub slices_all_maintenance: u32,
    checked: u32,
    disagreements: u32,
    first_disagreement: Option<(u32, Choice, Choice, usize)>,
}
struct Anchor {
    node: Weak<ExpandedNode>,
    users: usize,
    observation: Option<Watched<Owner>>,
}
struct Ticket {
    work: PendingMount,
    owner: Id,
    age: u32,
    borrowers: Vec<Id>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::engine) enum MountScope {
    Viewport,
    Loader,
    Background,
}

#[derive(Clone, Copy)]
pub(in crate::engine) struct Grant {
    scope: MountScope,
    interactive_at: Option<f64>,
}

pub(in crate::engine) enum Unit {
    Maintenance,
    Mount(PendingMount),
    Deferred,
    Empty,
}
pub(in crate::engine) struct Mounts {
    index: Indexed,
    meter: Service,
    pending_hosts: super::pending_hosts::PendingHosts,
    base: Scene,
    demand: Rc<ViewportDemand>,
    activity: Activity,
    gestures: Vec<Gesture>,
    last_input_at: Option<f64>,
    initial_mount_radius: f64,
    remote_wait_since: Option<f64>,
    epoch_clock: Instant,
    base_time: f64,
    #[cfg(test)]
    pub(in crate::engine) frozen_time: Option<f64>,
    policy: PreparationPolicy,
    new_scene: bool,
    jobs: BTreeMap<Id, Ticket>,
    anchors: BTreeMap<Id, Anchor>,
    ready_geometry: VecDeque<Id>,
    dirty: BTreeSet<Id>,
    overflow: BTreeSet<Id>,
    signals: DependencyEventQueue,
    heights_enabled: bool,
    height_revision: u64,
    height_observed_this_cycle: bool,
    height_signals: DependencyEventQueue,
    height_loans: Option<Watched<Loans>>,
    structure: u64,
    cycle: bool,
    watch_stats: RankStats,
    chosen: Option<Choice>,
    #[cfg(any(test, feature = "profiling"))]
    check_limit: u32,
    #[cfg(any(test, feature = "profiling"))]
    check_stride: u32,
    pub counts: Counts,
}
impl Mounts {
    pub(in crate::engine) fn new(at: f64) -> Self {
        let base = Scene::new(Rect::ZERO);
        Self {
            index: Indexed::new(base.clone()),
            demand: Rc::new(ViewportDemand::new(base.clone())),
            base,
            activity: Default::default(),
            gestures: Vec::new(),
            last_input_at: None,
            initial_mount_radius: INITIAL_MOUNT_RADIUS_VIEWPORTS,
            remote_wait_since: None,
            epoch_clock: Instant::now(),
            base_time: at,
            #[cfg(test)]
            frozen_time: None,
            policy: PreparationPolicy::default(),
            new_scene: false,
            jobs: Default::default(),
            anchors: Default::default(),
            ready_geometry: Default::default(),
            dirty: Default::default(),
            signals: Default::default(),
            heights_enabled: true,
            height_revision: 0,
            height_observed_this_cycle: false,
            height_signals: Default::default(),
            height_loans: None,
            structure: 0,
            cycle: false,
            watch_stats: Default::default(),
            chosen: None,
            #[cfg(any(test, feature = "profiling"))]
            check_limit: 0,
            #[cfg(any(test, feature = "profiling"))]
            check_stride: 1,
            meter: Default::default(),
            pending_hosts: Default::default(),
            counts: Default::default(),
            overflow: Default::default(),
        }
    }
    pub(in crate::engine) fn len(&self) -> usize {
        self.jobs.len()
    }
    pub(in crate::engine) fn needs_first_observation(&self) -> bool {
        self.base.viewport == Rect::ZERO || !self.gestures.is_empty()
    }
    pub(in crate::engine) fn nearby_work_pending(
        &self,
        ctx: &RuntimeContext,
        height_revision: u64,
    ) -> bool {
        !self.jobs.is_empty()
            && (self.new_scene
                || self.needs_first_observation()
                || self.structure != ctx.admission_changes.borrow().revision
                || !self.dirty.is_empty()
                || !self.signals.is_empty()
                || (self.heights_enabled
                    && (self.height_revision != height_revision
                        || !self.height_signals.is_empty()))
                || self.index.nearby_work_pending(0))
    }
    pub(in crate::engine) fn any_legal(&self) -> bool {
        self.jobs.values().any(|t| t.work.legal_now())
    }
    fn now(&self) -> f64 {
        #[cfg(test)]
        if let Some(at) = self.frozen_time {
            return at;
        }
        self.base_time + self.epoch_clock.elapsed().as_secs_f64() * 1000.
    }
    fn grant(&mut self, scope: MountScope, now: f64) -> Grant {
        let fresh_input = self
            .last_input_at
            .is_some_and(|t| (0.0..INTERACTIVE_INPUT_MS).contains(&(now - t)));
        let interactive =
            scope == MountScope::Background && fresh_input && self.index.scene.direction != [0, 0];
        if !interactive {
            self.remote_wait_since = None;
        }
        Grant {
            scope,
            interactive_at: interactive.then_some(now),
        }
    }
    fn defer_remote(&mut self, now: f64) -> bool {
        // Even uninterrupted input must let a distant ancestor discover its
        // children. Allow one normal winner after a full activity tail. Neither
        // a new gesture nor a change of winner can restart that wait.
        let since = *self.remote_wait_since.get_or_insert(now);
        if (0.0..self.activity.tail_ms).contains(&(now - since)) {
            return true;
        }
        self.remote_wait_since = None;
        false
    }
    fn mark(&mut self, id: Id) {
        if self.anchors.contains_key(&id) && self.dirty.insert(id) {
            self.ready_geometry.push_back(id);
        }
    }
    fn observe(
        &mut self,
        now: f64,
        viewport: [f64; 4],
        hosts: &BTreeMap<Id, PreparationHost>,
        observed: &[(Id, [f64; 2])],
        policy: PreparationPolicy,
    ) {
        self.pending_hosts.observed(hosts);
        let mut scene = Scene::new(rect(viewport));
        scene.safety = policy.safety_viewports;
        scene.reverse = policy.reversal_viewports;
        for (&id, h) in hosts {
            let g = &h.geometry;
            let edges = |r: crate::engine::surface_scheduling::CoverageRect| {
                Rect::new(r.left, r.top, r.right, r.bottom)
            };
            scene.hosts.insert(
                id,
                Host {
                    id,
                    parent: g.parent,
                    bounds: edges(g.bounds),
                    clip: h.intermediate_clip.map(edges),
                    viewport: g.viewport,
                    offset: g.offset,
                    content: h.content,
                    origin: h.content_origin,
                    basis: g.basis,
                    projective: g.projection.is_some(),
                    travel: [0.; 2],
                },
            );
        }
        if scene == self.base && self.gestures.is_empty() && self.policy == policy {
            return;
        }
        self.activity.update(
            &scene,
            &observed.iter().copied().collect(),
            &self.gestures,
            now,
        );
        self.gestures.clear();
        self.base = scene;
        self.policy = policy;
        self.new_scene = true;
    }
    pub(in crate::engine) fn settle_hosts(ctx: &RuntimeContext) {
        let ids = {
            let mut state = ctx.startup.borrow_mut();
            if !state.accepts_mount_input() {
                return;
            }
            let Some(live) = state.live_mounts.as_mut() else {
                return;
            };
            let mut signals = ctx.admission_changes.borrow_mut();
            if let Some(changes) = &mut signals.scroller_lifetimes {
                for id in std::mem::take(changes) {
                    let pending = !live.base.hosts.contains_key(&id)
                        && ctx.get_scroller_surface_state(id).is_some();
                    live.new_scene |= live.pending_hosts.lifetime_changed(id, pending);
                }
            }
            live.pending_hosts.ids().collect::<Vec<_>>()
        };
        // A clip provider may synchronously read other properties. Keep the
        // live scheduler available during those reads, as it is during mount.
        for id in ids {
            let sample = super::pending_hosts::Sample::capture(ctx, id);
            if let Some(live) = ctx.startup.borrow_mut().live_mounts.as_mut() {
                live.new_scene |= live.pending_hosts.update(id, sample);
            }
        }
    }
    pub(in crate::engine) fn begin_grant(&mut self, scope: MountScope) -> Grant {
        self.meter.begin_grant();
        self.counts.grant_count += 1;
        let now = self.now();
        // Time alone can expire momentum between two identical host observations.
        // A longer speculative lead must not extend a nearby-only input hold.
        let radius = if scope != MountScope::Viewport && self.last_input_at.is_none() {
            self.initial_mount_radius
        } else {
            0.
        };
        if self.new_scene
            || self.index.scene.initial_mount_radius != radius
            || self.index.scene.active != self.activity.active_at(now)
            || self.index.scene.direction != [0, 0]
            || self
                .index
                .scene
                .hosts
                .values()
                .any(|h| h.travel != [0., 0.])
        {
            let demand = self.demand_at(now);
            let mut next = self.pending_hosts.mount_scene(&demand.scene);
            // Both loader scopes retain the stationary nested preparation
            // region, even if a gesture was observed before input handoff.
            if scope != MountScope::Background && next.direction != [0, 0] {
                next.to_mut().loader = true;
            }
            if radius > 0. {
                next.to_mut().initial_mount_radius = radius;
            }
            if self.index.scene != *next {
                self.index.observe(next.into_owned());
                self.meter.observe(&self.index.scene);
            }
            self.new_scene = false;
        }
        self.grant(scope, now)
    }
    fn begin_cycle(&mut self, ctx: &RuntimeContext) {
        if !self.cycle {
            self.cycle = true;
            self.counts.cycles += 1;
            for id in self.overflow.iter().copied().collect::<Vec<_>>() {
                self.mark(id);
            }
        }
        // A budget can interrupt index maintenance before a mount is chosen.
        // Observe writes from the intervening foreground tick before resuming.
        let revision = ctx.admission_changes.borrow().revision;
        if self.structure != revision {
            self.structure = revision;
            for id in self.anchors.keys().copied().collect::<Vec<_>>() {
                self.mark(id);
            }
        }
        while let Some(id) = self.signals.pop() {
            self.mark(id as Id);
        }
    }
    fn demand_at(&mut self, at: f64) -> Rc<ViewportDemand> {
        let scene = self.activity.project(self.base.clone(), at, self.policy);
        if scene != self.demand.scene {
            self.demand = Rc::new(ViewportDemand::new(scene));
        }
        self.demand.clone()
    }
    fn add_anchor(&mut self, a: &Rc<ExpandedNode>) {
        let id = a.id.to_u32();
        if let Some(old) = self.anchors.get_mut(&id) {
            old.users += 1;
            return;
        }
        self.anchors.insert(
            id,
            Anchor {
                node: Rc::downgrade(a),
                users: 1,
                observation: None,
            },
        );
        self.mark(id);
    }
    fn drop_anchor(&mut self, id: Id) {
        let anchor = self.anchors.get_mut(&id).expect("ticket has an anchor");
        anchor.users -= 1;
        if anchor.users == 0 {
            self.anchors.remove(&id);
            self.dirty.remove(&id);
            self.overflow.remove(&id);
            self.index.remove_owner(id);
        }
    }
    fn refresh(&mut self, id: Id, ctx: &RuntimeContext) {
        let Some(a) = self.anchors.get_mut(&id) else {
            return;
        };
        let Some(node) = a.node.upgrade() else {
            self.index.put_owner(
                id,
                Owner {
                    domain: None,
                    bounds: None,
                    epoch: 0,
                },
            );
            return;
        };
        let fp = Watched::observe(
            a.observation.as_mut(),
            || {
                let (domain, bounds) = indexed_bounds(ctx, &node);
                Owner {
                    domain,
                    bounds,
                    epoch: node.mount_epoch.get(),
                }
            },
            &self.signals,
            u64::from(id),
            &mut self.watch_stats,
        );
        if fp.reusable() {
            self.overflow.remove(&id);
        } else {
            self.overflow.insert(id);
        }
        self.index.put_owner(id, fp.value.clone());
        a.observation = Some(fp);
        self.counts.geometry_reads += 1;
    }
    fn input_job(&mut self, id: Id, epoch: u64, age: u32, owner: Id, borrowers: &[Id]) {
        let mut owners = vec![owner];
        owners.extend_from_slice(borrowers);
        self.index.put_job(
            id,
            Job {
                age: if borrowers.is_empty() { age } else { 0 },
                lifetime: epoch,
                content: 0,
                resource: 0,
                owners,
                status: Status::Runnable,
            },
        );
    }

    // A scroll changes the owners' ranks in Indexed. Only a change to a
    // measurement path, allocation or selected branch changes this set of edges.
    fn refresh_height_loans(&mut self, ctx: &RuntimeContext) -> bool {
        if !self.heights_enabled {
            return false;
        }
        let revision = ctx.startup.borrow().height_revision;
        let mut dirty = self.height_revision != revision;
        while self.height_signals.pop().is_some() {
            dirty = true;
        }
        if !dirty
            && (self.height_observed_this_cycle
                || self.height_loans.as_ref().is_none_or(Watched::reusable))
        {
            return false;
        }
        self.height_revision = revision;
        self.height_observed_this_cycle = true;
        let next = Watched::observe(
            self.height_loans.as_mut(),
            || ctx.height_loans(),
            &self.height_signals,
            0,
            &mut self.watch_stats,
        );
        let old = self.height_loans.take();
        let changed = |child: &MountKey| {
            let prior = old.as_ref().and_then(|p| p.value.get(child));
            let after = next.value.get(child);
            !match (prior, after) {
                (None, None) => true,
                (Some(a), Some(b)) => a.keys().eq(b.keys()),
                _ => false,
            }
        };
        let ids: Vec<_> = self
            .jobs
            .iter()
            .filter_map(|(&id, t)| changed(&t.work.key).then_some(id))
            .collect();
        for id in ids {
            let t = self.jobs.get_mut(&id).unwrap();
            let (child, owner, age, epoch) = (t.work.key, t.owner, t.age, t.work.child_epoch);
            let old = std::mem::take(&mut t.borrowers);
            let owners = next.value.get(&child);
            let borrowers = self.retain_borrowers(owner, owners);
            for b in old {
                self.drop_anchor(b);
            }
            self.input_job(id, epoch, age, owner, &borrowers);
            self.jobs.get_mut(&id).unwrap().borrowers = borrowers;
        }
        self.height_loans = Some(next);
        true
    }
    fn retain_borrowers(
        &mut self,
        base: Id,
        nodes: Option<&BTreeMap<Id, Rc<ExpandedNode>>>,
    ) -> Vec<Id> {
        let mut ids = Vec::new();
        if let Some(nodes) = nodes {
            for (&id, node) in nodes {
                if id != base {
                    self.add_anchor(node);
                    ids.push(id);
                }
            }
        }
        ids
    }
    #[cfg(feature = "profiling")]
    pub(in crate::engine) fn pending_capture_jobs(&self) -> impl Iterator<Item = &PendingMount> {
        self.jobs.values().map(|ticket| &ticket.work)
    }
    fn register(&mut self, ctx: &RuntimeContext, work: PendingMount) -> Unit {
        let (Some(parent), Some(child)) = (work.parent.upgrade(), work.child.upgrade()) else {
            return Unit::Mount(work);
        };
        if !work.runnable(&parent, &child) {
            return Unit::Mount(work);
        }
        let (_, a, age) =
            ctx.visible_groups
                .borrow()
                .scheduling_anchor(&parent, &child, work.arrival);
        let owner = a.id.to_u32();
        let id = work.arrival;
        self.add_anchor(&a);
        let loans = self
            .height_loans
            .as_ref()
            .and_then(|l| l.value.get(&work.key))
            .cloned();
        let borrowers = self.retain_borrowers(owner, loans.as_ref());
        self.input_job(id, work.child_epoch, age, owner, &borrowers);
        assert!(
            self.jobs
                .insert(
                    id,
                    Ticket {
                        work,
                        owner,
                        age,
                        borrowers
                    }
                )
                .is_none(),
            "duplicate live mount ticket"
        );
        self.counts.registered += 1;
        self.counts.peak_frontier = self.counts.peak_frontier.max(self.jobs.len());
        Unit::Maintenance
    }
    pub(in crate::engine) fn step(
        &mut self,
        ctx: &RuntimeContext,
        incoming: Option<PendingMount>,
        grant: Grant,
    ) -> Unit {
        if let Some(work) = incoming {
            return self.register(ctx, work);
        }
        if self.jobs.is_empty() {
            return Unit::Empty;
        }
        if self.refresh_height_loans(ctx) {
            return Unit::Maintenance;
        }
        self.begin_cycle(ctx);
        while let Some(id) = self.ready_geometry.pop_front() {
            if self.dirty.remove(&id) {
                self.refresh(id, ctx);
                return Unit::Maintenance;
            }
        }
        let next = match grant.scope {
            MountScope::Viewport => self.index.next_near(0, &self.meter),
            MountScope::Loader | MountScope::Background => self.index.next(0, &self.meter),
        };
        match next {
            Next::Refresh => {
                self.index.settle(1);
                Unit::Maintenance
            }
            Next::Selected(Some(choice)) => {
                #[cfg(any(test, feature = "profiling"))]
                if self.counts.checked < self.check_limit
                    && self.counts.selected % self.check_stride == 0
                {
                    self.check_choice(ctx, choice);
                }
                // Leave the ticket and its service turn intact. Every grant
                // reselects from the full frontier, including both far lanes.
                if choice.tier == Tier::Remote
                    && grant.interactive_at.is_some_and(|at| {
                        self.jobs[&choice.id].work.legal_now() && self.defer_remote(at)
                    })
                {
                    self.cycle = false;
                    self.height_observed_this_cycle = false;
                    return Unit::Deferred;
                }
                let ticket = self
                    .jobs
                    .remove(&choice.id)
                    .expect("indexed ticket remains live");
                self.index.remove_job(choice.id);
                self.drop_anchor(ticket.owner);
                for id in ticket.borrowers {
                    self.drop_anchor(id);
                }
                self.cycle = false;
                self.chosen = Some(choice);
                self.counts.selected += 1;
                Unit::Mount(ticket.work)
            }
            Next::Selected(None) if grant.scope == MountScope::Viewport => Unit::Empty,
            Next::Selected(None) => {
                panic!("live mount frontier has no reachable runnable ticket")
            }
        }
    }
    // Only a separately requested checked run reads the full live frontier.
    // Reconstruct owner, inherited age and footprint from source identities so
    // a ticket omitted or left stale by the spatial index is still a contender.
    #[cfg(any(test, feature = "profiling"))]
    fn check_choice(&mut self, ctx: &RuntimeContext, actual: Choice) {
        if !self.jobs[&actual.id].work.legal_now() {
            return;
        }
        let mut jobs = BTreeMap::new();
        let mut owners = BTreeMap::new();
        let loans = if self.heights_enabled {
            ctx.height_loans()
        } else {
            Loans::new()
        };
        let groups = ctx.visible_groups.borrow();
        for (&id, ticket) in &self.jobs {
            let w = &ticket.work;
            let (Some(parent), Some(child)) = (w.parent.upgrade(), w.child.upgrade()) else {
                continue;
            };
            if !w.runnable(&parent, &child) {
                continue;
            }
            let (_, node, age) = groups.scheduling_anchor(&parent, &child, w.arrival);
            let mut candidates = vec![node.clone()];
            if let Some(extra) = loans.get(&w.key) {
                candidates.extend(extra.values().filter(|n| n.id != node.id).cloned());
            }
            let age = if candidates.len() > 1 { 0 } else { age };
            let owner_ids = candidates.iter().map(|n| n.id.0).collect();
            for n in candidates {
                owners.entry(n.id.0).or_insert_with(|| {
                    let f = footprint(ctx, &n);
                    Owner {
                        domain: f.host,
                        bounds: f.host_bounds(),
                        epoch: f.epoch,
                    }
                });
            }
            jobs.insert(
                id,
                Job {
                    age,
                    lifetime: w.child_epoch,
                    content: 0,
                    resource: 0,
                    status: Status::Runnable,
                    owners: owner_ids,
                },
            );
        }
        let choices = super::reference::Reference::new(&self.index.scene).enumerate(
            &jobs,
            &owners,
            0,
            &self.meter,
        );
        let expected = choices
            .values()
            .min_by_key(|&&c| self.meter.order(c))
            .copied()
            .expect("checked a live mount");
        self.counts.checked += 1;
        if expected != actual {
            self.counts.disagreements += 1;
            self.counts.first_disagreement.get_or_insert((
                self.counts.selected,
                actual,
                expected,
                jobs.len(),
            ));
        }
    }
    pub(in crate::engine) fn finish_mount(&mut self, key: MountKey, mounted: bool, micros: u32) {
        let child = key.2.to_u32();
        if let Some(c) = self.chosen.take() {
            if mounted {
                self.meter.charge(c.tier, c.host, micros);
            }
        }
        self.height_observed_this_cycle = false;
        if let Some(loans) = self.height_loans.as_mut() {
            if loans.value.contains_key(&key) {
                loans.invalidate();
            }
        }
        if !mounted {
            self.counts.discarded += 1;
            return;
        }
        self.counts.mounted += 1;
        // Attachment changes the lifetime and can replace a parent's discovery
        // rectangle. These cells do not emit property invalidations.
        if let Some(anchor) = self.anchors.get_mut(&child) {
            if let Some(observation) = &mut anchor.observation {
                observation.invalidate();
            }
            self.mark(child);
        }
    }
    #[cfg(feature = "profiling")]
    pub(in crate::engine) fn counted(&mut self, ms: f64, maintenance: bool) {
        self.counts.max_unit_ms = self.counts.max_unit_ms.max(ms);
        if maintenance {
            self.counts.max_selection_ms = self.counts.max_selection_ms.max(ms);
        }
    }
}
impl crate::PaxEngine {
    #[cfg(any(test, feature = "profiling"))]
    pub fn check_mount_selection(&self, limit: u32, stride: u32) {
        if let Some(live) = self
            .runtime_context
            .startup
            .borrow_mut()
            .live_mounts
            .as_mut()
        {
            live.check_limit = limit;
            live.check_stride = stride.max(1);
        }
    }
    #[cfg(any(test, feature = "profiling"))]
    pub fn configure_projected_heights(&self, enabled: bool) {
        if let Some(live) = self
            .runtime_context
            .startup
            .borrow_mut()
            .live_mounts
            .as_mut()
        {
            live.heights_enabled = enabled;
        }
    }
    pub fn enable_indexed_mounts(&self, at: f64) {
        let ctx = &self.runtime_context;
        let mut state = ctx.startup.borrow_mut();
        if state.accepts_mount_input() {
            ctx.track_mount_scroller_lifetimes();
        }
        state.live_mounts = Some(Mounts::new(at));
    }
    // Longer batches behind an opaque loader can exhaust the usual page
    // lead and start filling hidden columns. Only expand the mount frontier.
    #[doc(hidden)]
    pub fn extend_loader_mount_lead(&self) {
        if let Some(live) = self
            .runtime_context
            .startup
            .borrow_mut()
            .live_mounts
            .as_mut()
        {
            live.initial_mount_radius = EXTENDED_MOUNT_RADIUS_VIEWPORTS;
        }
    }

    pub fn mount_scroll_intent(&self, host: Option<u32>, dx: f64, dy: f64) {
        let mut state = self.runtime_context.startup.borrow_mut();
        let mounting = state.accepts_mount_input();
        if !mounting && !state.share_viewport_demand {
            return;
        }
        if let Some(l) = state.live_mounts.as_mut() {
            if mounting && dx.is_finite() && dy.is_finite() && (dx != 0. || dy != 0.) {
                l.last_input_at = Some(l.now());
            }
            l.gestures.push(Gesture {
                host,
                delta: [dx, dy],
            });
        }
    }
    pub fn observe_mount_hosts(
        &self,
        now: f64,
        viewport: [f64; 4],
        hosts: &BTreeMap<u32, PreparationHost>,
        observed: &[(u32, [f64; 2])],
        horizon: f64,
    ) -> Option<Rc<ViewportDemand>> {
        self.observe_mount_hosts_with_policy(
            now,
            viewport,
            hosts,
            observed,
            PreparationPolicy::with_horizon_ms(horizon),
        )
    }

    /// Rank pending mounts with the policy used to prepare surfaces for this observation.
    pub fn observe_mount_hosts_with_policy(
        &self,
        now: f64,
        viewport: [f64; 4],
        hosts: &BTreeMap<u32, PreparationHost>,
        observed: &[(u32, [f64; 2])],
        policy: PreparationPolicy,
    ) -> Option<Rc<ViewportDemand>> {
        let mut state = self.runtime_context.startup.borrow_mut();
        let shared = state.share_viewport_demand;
        let live = state.live_mounts.as_mut()?;
        live.observe(now, viewport, hosts, observed, policy);
        shared.then(|| live.demand_at(now))
    }
    pub fn share_viewport_demand(&self) {
        self.runtime_context
            .startup
            .borrow_mut()
            .share_viewport_demand = true;
    }
    pub fn ordered_visible_groups(&self) -> Vec<(u32, u64, Vec<u32>)> {
        let ctx = &self.runtime_context;
        let mut ready = ctx.ready_visible_groups();
        if ready.len() > 1 {
            let state = ctx.startup.borrow();
            let demand = state
                .live_mounts
                .as_ref()
                .filter(|_| state.share_viewport_demand)
                .map(|live| live.demand.clone());
            drop(state);
            if let Some(demand) = demand {
                ready.sort_by_cached_key(|(id, _, _)| {
                    ctx.get_expanded_node_by_eid(crate::ExpandedNodeIdentifier(*id))
                        .and_then(|node| {
                            let f = footprint(ctx, &node);
                            Some(demand.plan(f.host).priority(f.host_bounds()?))
                        })
                        .unwrap_or((Tier::Remote as u8, u64::MAX))
                });
            }
        }
        ready
    }
    pub fn live_mount_counts(&self) -> impl serde::Serialize {
        self.runtime_context
            .startup
            .borrow()
            .live_mounts
            .as_ref()
            .map(|v| v.counts.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initial_mount_lead_excludes_nearby_only_grants_and_expires_at_first_input() {
        let mut live = Mounts::new(0.);
        live.begin_grant(MountScope::Loader);
        assert_eq!(
            live.index.scene.initial_mount_radius,
            INITIAL_MOUNT_RADIUS_VIEWPORTS
        );
        live.initial_mount_radius = EXTENDED_MOUNT_RADIUS_VIEWPORTS;
        for (scope, expected) in [
            (MountScope::Loader, EXTENDED_MOUNT_RADIUS_VIEWPORTS),
            (MountScope::Viewport, 0.),
            (MountScope::Background, EXTENDED_MOUNT_RADIUS_VIEWPORTS),
        ] {
            live.begin_grant(scope);
            assert_eq!(live.index.scene.initial_mount_radius, expected);
        }
        live.last_input_at = Some(0.);
        live.begin_grant(MountScope::Background);
        assert_eq!(live.index.scene.initial_mount_radius, 0.);
    }

    fn deferred(live: &mut Mounts, scope: MountScope, now: f64) -> bool {
        live.grant(scope, now)
            .interactive_at
            .is_some_and(|at| live.defer_remote(at))
    }

    #[test]
    fn remote_deferral_expires_with_input_even_during_momentum() {
        let mut live = Mounts::new(0.);
        let scope = MountScope::Background;
        live.index.scene.direction = [0, 1];
        assert!(!deferred(&mut live, scope, 0.));
        live.last_input_at = Some(10.);
        assert!(!deferred(&mut live, scope, 9.));
        assert!(!deferred(&mut live, MountScope::Viewport, 10.));
        assert!(!deferred(&mut live, MountScope::Loader, 10.));
        live.index.scene.direction = [0, 0];
        assert!(!deferred(&mut live, scope, 10.));
        live.index.scene.direction = [0, 1];
        assert!(deferred(&mut live, scope, 10.));
        assert!(deferred(&mut live, scope, 109.9));
        assert!(!deferred(&mut live, scope, 110.));
        assert_eq!(live.remote_wait_since, None);
    }

    #[test]
    fn continuous_input_and_reversals_do_not_renew_a_remote_wait() {
        let mut live = Mounts::new(0.);
        let scope = MountScope::Background;
        live.index.scene.direction = [0, 1];
        for now in [0., 80., 160., 240.] {
            live.last_input_at = Some(now);
            assert!(deferred(&mut live, scope, now));
            live.index.scene.direction[1] *= -1;
        }
        let release = live.activity.tail_ms;
        assert!(deferred(&mut live, scope, release - 0.1));
        assert!(!deferred(&mut live, scope, release));
        assert!(deferred(&mut live, scope, release));
    }
}
