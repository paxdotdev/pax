//! Resumable first presentation for a subtree of a running application.
//!
//! Attachment owns the nodes, just as it does at startup. The queue owns weak
//! continuations. A request number distinguishes successive preparations of the
//! same attachment (including interrupted navigation to the same location).
mod delivery;
mod loader;
mod native;
mod preparation;
use super::expanded_node::UnmountMode;
use super::startup::{admission::Priority, PendingMount, StartupAxes};
use crate::{
    constants::{PRE_RENDER_HANDLERS, TICK_HANDLERS},
    ExpandedNode, PaxEngine, RuntimeContext,
};
use pax_runtime_api::properties;
pub(crate) use preparation::{Preparation, PreparationState};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashSet, VecDeque},
    rc::{Rc, Weak},
};

/// A native host gives the live graph one shared slice per tick. A host with a
/// render-work scheduler can instead supply the remainder of its own allowance.
const DEFAULT_SLICE_MS: f64 = 2.;

#[derive(Default)]
pub(crate) struct DeferredMounts {
    next: Cell<u64>,
    loaders: RefCell<BTreeMap<crate::ExpandedNodeIdentifier, Rc<loader::Presentation>>>,
    // Old matches kept for Back have no pending mount of their own.
    waiting_routes: RefCell<HashSet<crate::ExpandedNodeIdentifier>>,
    groups: RefCell<BTreeMap<u64, Rc<Group>>>,
    foreground: RefCell<VecDeque<u64>>,
    nearby: RefCell<VecDeque<u64>>,
    background: RefCell<VecDeque<u64>>,
    viewport_changed: Cell<bool>,
    to_refresh: RefCell<[VecDeque<u64>; 2]>,
    interrupted: RefCell<BTreeMap<crate::ExpandedNodeIdentifier, Restart>>,
    turns: Cell<u32>,
    retired: RefCell<VecDeque<(Rc<ExpandedNode>, u64)>>,
    callbacks: RefCell<Vec<PreparingCallback>>,
    cleanup_turn: Cell<u32>,
    pub(crate) live: Cell<bool>,
    allowance: Cell<Option<f64>>,
    elapsed: Cell<f64>,
    native: native::Staging,
}

// Reading a conditional inside @mount can remove the branch that owns the
// handler. Keep its cleanup in this turn, outside the Rust state borrow.
struct PreparingCallback {
    node: Rc<ExpandedNode>,
    removals: Vec<(Rc<ExpandedNode>, u64, UnmountMode)>,
}

impl DeferredMounts {
    // Ordinary exits paint in front. A retained route is already behind
    // its replacement during preparation. Keep it there through @out,
    // including when an unrelated descendant has a longer exit timeline.
    pub(super) fn order_route_exits(&self, children: &mut [Rc<ExpandedNode>]) {
        let waiting = self.waiting_routes.borrow();
        if !waiting.is_empty() {
            children.sort_by_key(|child| waiting.contains(&child.id));
        }
    }

    pub(crate) fn wait_for_replacement(&self, node: &ExpandedNode, waiting: bool) {
        if waiting {
            self.waiting_routes.borrow_mut().insert(node.id);
        } else if !self.waiting_routes.borrow().is_empty() {
            self.waiting_routes.borrow_mut().remove(&node.id);
        }
    }

    pub(super) fn run_callback(
        &self,
        ctx: &Rc<RuntimeContext>,
        node: &Rc<ExpandedNode>,
        callback: impl FnOnce(),
    ) {
        self.callbacks.borrow_mut().push(PreparingCallback {
            node: node.clone(),
            removals: Vec::new(),
        });
        callback();
        let finished = self.callbacks.borrow_mut().pop().unwrap();
        for (removed, epoch, mode) in finished.removals {
            if removed.mount_epoch.get() == epoch && removed.attached.get() != 0 {
                removed.unmount_internal(ctx, mode);
            }
        }
    }

    pub(super) fn removing_callback_owner(
        &self,
        node: &Rc<ExpandedNode>,
        mode: UnmountMode,
    ) -> bool {
        let mut callbacks = self.callbacks.borrow_mut();
        // Queue the entire branch on the outermost affected callback. Parents
        // must still receive pre_unmount first and unmount last.
        for callback in callbacks.iter_mut() {
            if crate::presentation::authored_within(&callback.node, node.id) {
                callback
                    .removals
                    .push((node.clone(), node.mount_epoch.get(), mode));
                return true;
            }
        }
        false
    }

    fn next_number(&self) -> u64 {
        let number = self
            .next
            .get()
            .checked_add(1)
            .expect("mount request identity exhausted");
        self.next.set(number);
        number
    }

    pub(super) fn retire(&self, node: &Rc<ExpandedNode>) {
        self.retired
            .borrow_mut()
            .push_back((Rc::clone(node), node.mount_epoch.get()));
    }

    fn release_one(&self) {
        let entry = self.retired.borrow_mut().pop_front();
        if let Some((node, epoch)) = entry {
            node.finish_retirement(epoch);
        }
    }

    pub(super) fn finish_retirements(&self) {
        while !self.retired.borrow().is_empty() {
            self.release_one();
        }
    }

    pub(super) fn reset(&self) {
        debug_assert!(self.retired.borrow().is_empty());
        self.live.set(false);
        self.groups.borrow_mut().clear();
        self.loaders.borrow_mut().clear();
        self.waiting_routes.borrow_mut().clear();
        self.foreground.borrow_mut().clear();
        self.nearby.borrow_mut().clear();
        self.background.borrow_mut().clear();
        self.viewport_changed.set(false);
        self.to_refresh.take();
        self.interrupted.borrow_mut().clear();
        self.native.reset();
        self.allowance.set(None);
        self.elapsed.set(0.);
    }

    fn enqueue(&self, number: u64, priority: Priority) {
        let queue = match priority {
            Priority::Visible => &self.foreground,
            Priority::Nearby => &self.nearby,
            Priority::Background => &self.background,
        };
        queue.borrow_mut().push_back(number);
    }

    pub(crate) fn request_viewport_refresh(&self) {
        self.viewport_changed.set(true);
    }

    // A jump can move the last unmounted row directly into view. Revisit
    // waiting bounds without first paying to mount each preceding row.
    // Like startup's discovery pass, advance a few tickets per choice, even
    // during a continuous scroll. Finish a pass before starting another.
    fn refresh_priorities(&self, ctx: &RuntimeContext, ranks: &mut BTreeMap<u64, Priority>) {
        {
            let mut waiting = self.to_refresh.borrow_mut();
            if waiting.iter().all(VecDeque::is_empty) && self.viewport_changed.replace(false) {
                std::mem::swap(&mut waiting[0], &mut self.nearby.borrow_mut());
                std::mem::swap(&mut waiting[1], &mut self.background.borrow_mut());
            }
        }
        for _ in 0..4 {
            let ticket = self
                .to_refresh
                .borrow_mut()
                .iter_mut()
                .find_map(VecDeque::pop_front);
            let Some(number) = ticket else { break };
            let group = self.groups.borrow().get(&number).cloned();
            if let Some(group) = group {
                self.enqueue(number, group.priority(ctx, ranks));
            }
        }
    }

    fn pop(&self, focus_visible: bool) -> Option<(Rc<Group>, bool)> {
        // Match startup's discovery turn. The queue holds only numbers, so
        // canceling a request never needs a linear scan to release its tree.
        let mut queues = [
            (&self.foreground, false),
            (&self.nearby, true),
            (&self.background, false),
        ];
        let turn = if focus_visible { 0 } else { self.turns.get() };
        match turn % 8 {
            3 => queues.swap(0, 1),
            7 => queues.rotate_right(1),
            _ => {}
        }
        for (queue, nearby) in queues {
            let mut tickets = queue.borrow_mut();
            // Like startup, finish a branch before spreading work across
            // every sibling. The first nearby ticket keeps the next turn.
            // Alternate the reserved nearby turn between that row and the
            // oldest sibling, even if visible work takes every other turn.
            while !tickets.is_empty() {
                let sibling = nearby && turn % 16 == 3 && tickets.len() > 1;
                let number = tickets.remove(usize::from(sibling)).unwrap();
                if let Some(group) = self.groups.borrow().get(&number).cloned() {
                    if !focus_visible {
                        self.turns.set(turn.wrapping_add(1));
                    }
                    return Some((group, nearby && !sibling));
                }
            }
        }
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Boundary,
    Route,
    // Use the visible pass's classification until the first turn or
    // a viewport change, whichever comes first.
    Offscreen(Priority),
}

// Keep the original slot, frame and glass bindings through a retained shell's
// exit. The old request itself is canceled immediately and cannot be resumed.
pub(super) struct Restart {
    attachment: crate::presentation::AuthoredAttachment,
    owner_epoch: u64,
    kind: Option<Kind>,
}

impl Restart {
    pub(super) fn schedule(self, node: &Rc<ExpandedNode>, ctx: &Rc<RuntimeContext>) {
        let Some(parent) = self.attachment.parent.upgrade() else {
            return;
        };
        if parent.mount_epoch.get() != self.owner_epoch || !parent.accepts_pending_child(node) {
            return;
        }
        if node.instance_node.borrow().is_overlay() {
            node.bind_overlay_root(ctx);
        } else {
            node.ensure_parent_bindings(
                &parent,
                ctx,
                &self.attachment.frame,
                &self.attachment.glass,
            );
        }
        node.authored_attachment.replace(Some(self.attachment));
        if let Some(kind) = self.kind {
            ctx.begin_preparation(&parent, node, kind);
        } else {
            ctx.defer_live_mount(&parent, node);
        }
    }
}

struct Group {
    download: RefCell<Option<delivery::Download>>,
    loader_configured: Cell<bool>,
    number: u64,
    root: PendingMount,
    kind: Kind,
    offscreen: RefCell<Vec<(PendingMount, Priority)>>,
    pending: RefCell<VecDeque<PendingMount>>,
    expansions: RefCell<VecDeque<Expansion>>,
    members: RefCell<Vec<Member>>,
    measuring_content: RefCell<HashSet<(crate::ExpandedNodeIdentifier, u64)>>,
    measuring: Cell<bool>,
    tick: Cell<usize>,
    pre_render: Cell<usize>,
    needs_update: Cell<bool>,
    root_scroller: Cell<Option<(u32, u64)>>,
    content: native::Content,
    // Allocated only for opted-in boundaries. Ordinary background rows need no timer.
    progress: std::cell::OnceCell<Rc<Preparation>>,
    parked: Cell<bool>,
}

// A projected node can leave and rejoin the same preparation. A weak pointer
// alone would run the old lifetime's callbacks on its replacement.
struct Member {
    node: Weak<ExpandedNode>,
    epoch: u64,
}

impl Member {
    fn current(&self, group: u64) -> Option<Rc<ExpandedNode>> {
        self.node.upgrade().filter(|node| {
            node.attached.get() != 0
                && node.mount_epoch.get() == self.epoch
                && node.preparing.get() == Some(group)
        })
    }
}

type PrepareOne = dyn FnMut(&Rc<ExpandedNode>, &Rc<RuntimeContext>) -> bool;

struct Expansion {
    owner: Weak<ExpandedNode>,
    epoch: u64,
    step: Box<PrepareOne>,
}

impl ExpandedNode {
    /// Content can own bindings and accept measurements before its first display.
    pub fn is_preparing(&self) -> bool {
        self.preparing.get().is_some()
    }

    /// Bind intrinsic layout only after the complete set of children has
    /// supplied its initial measurements. Never sample an expansion prefix.
    #[doc(hidden)]
    pub fn can_measure_content(&self, ctx: &RuntimeContext) -> bool {
        self.preparing.get().is_none_or(|number| {
            ctx.deferred
                .groups
                .borrow()
                .get(&number)
                .is_some_and(|g| g.measuring.get())
        })
    }

    pub(super) fn holds_layout_extent(&self) -> bool {
        let Some(number) = self.preparing.get() else {
            return false;
        };
        self.instance_node.borrow().defers_mount()
            && (!self.content_measurement_bound.get()
                || !self
                    .render_parent_node()
                    .is_some_and(|p| p.preparing.get() == Some(number)))
    }

    pub(super) fn is_pending_route(&self, ctx: &RuntimeContext) -> bool {
        self.preparing.get().is_some_and(|number| {
            ctx.deferred
                .groups
                .borrow()
                .get(&number)
                .is_some_and(|g| g.kind == Kind::Route)
        })
    }
}

impl RuntimeContext {
    /// The Web host must also disable native editing on a visible outgoing
    /// page, including controls with no patch in the current frame.
    #[doc(hidden)]
    pub fn has_inert_content(&self) -> bool {
        !self.deferred.waiting_routes.borrow().is_empty()
            || !self.deferred.loaders.borrow().is_empty()
    }

    #[doc(hidden)]
    pub fn inert_native_group_members(&self, ids: &[u32]) -> Vec<u32> {
        ids.iter()
            .copied()
            .filter(|id| {
                self.get_expanded_node_by_eid(crate::ExpandedNodeIdentifier(*id))
                    .is_some_and(|node| self.input_suspended(&node))
            })
            .collect()
    }

    // A loader is a presentation sibling of its owner. Walk render ancestry
    // so its own controls and everything outside the boundary remain live.
    // The loader entry survives reveal until its last exit frame.
    pub(crate) fn input_suspended(&self, node: &ExpandedNode) -> bool {
        if !self.has_inert_content() {
            return false;
        }
        let waiting = self.deferred.waiting_routes.borrow();
        let loaders = self.deferred.loaders.borrow();
        let blocked = |id| waiting.contains(&id) || loaders.contains_key(&id);
        if blocked(node.id) {
            return true;
        }
        let mut current = node.render_parent_node();
        while let Some(parent) = current {
            if blocked(parent.id) {
                return true;
            }
            current = parent.render_parent_node();
        }
        false
    }

    // Hosts must keep granting turns after the last handoff, even when the
    // replacement is static and the only work is releasing inactive bindings.
    #[doc(hidden)]
    pub fn has_deferred_work(&self) -> bool {
        self.has_deferred_mounts()
            || !self.deferred.retired.borrow().is_empty()
            || !self.deferred.loaders.borrow().is_empty()
    }

    pub(super) fn register_deferred_measurement(&self, node: &ExpandedNode, axes: StartupAxes) {
        let Some(number) = node.preparing.get() else {
            return;
        };
        if let Some(group) = self.deferred.groups.borrow().get(&number) {
            let key = (node.id, node.mount_epoch.get());
            if axes.any() {
                group.measuring_content.borrow_mut().insert(key);
            } else {
                group.measuring_content.borrow_mut().remove(&key);
            }
        }
    }

    // Keep the outgoing page's viewport and scroll ownership through staging.
    // A cancelled group drops its claim without disturbing the displayed page.
    pub(crate) fn defer_root_scroller(&self, id: u32) -> bool {
        let Some(node) = self.get_expanded_node_by_eid(crate::ExpandedNodeIdentifier(id)) else {
            return false;
        };
        let Some(number) = node.preparing.get() else {
            return false;
        };
        if let Some(group) = self.deferred.groups.borrow().get(&number) {
            group.root_scroller.set(Some((id, node.mount_epoch.get())));
        }
        true
    }

    pub(super) fn preparation_for(&self, node: &ExpandedNode) -> Option<Restart> {
        let number = node.preparing.get()?;
        let attachment = node.authored_attachment.borrow().clone()?;
        let owner_epoch = attachment.parent.upgrade()?.mount_epoch.get();
        let kind = self
            .deferred
            .groups
            .borrow()
            .get(&number)
            .filter(|g| g.root.key.2 == node.id)
            .map(|g| g.kind);
        Some(Restart {
            attachment,
            owner_epoch,
            kind,
        })
    }

    pub(super) fn interrupt_preparation(
        self: &Rc<Self>,
        node: &Rc<ExpandedNode>,
        mode: UnmountMode,
    ) {
        let restart = self.preparation_for(node);
        node.clone().unmount_internal(self, mode);
        if let Some(restart) = restart {
            self.deferred
                .interrupted
                .borrow_mut()
                .insert(node.id, restart);
        }
    }

    pub(super) fn take_interrupted(&self, node: &ExpandedNode) -> Option<Restart> {
        self.deferred.interrupted.borrow_mut().remove(&node.id)
    }

    pub(super) fn interrupted(&self, node: &ExpandedNode) -> bool {
        node.attached.get() == 0 && self.deferred.interrupted.borrow().contains_key(&node.id)
    }

    // For a row already scheduled offscreen, prepare its own viewport. An
    // outer clip would defer every child again. Inner clips (such as a
    // horizontal scroller) can still exclude independently placed cells.
    fn preparation_priority(&self, node: &ExpandedNode, within: Option<u64>) -> Priority {
        let Some(bounds) = self.fixed_mount_bounds(node) else {
            return Priority::Visible;
        };
        let mut page = None;
        let mut escapes = node
            .get_common_properties()
            .borrow()
            .unclippable
            .get()
            .unwrap_or(false);
        let mut region: Option<kurbo::Rect> = None;
        let mut ancestor = node.render_parent_node();
        while let Some(parent) = ancestor {
            if within.is_some() && parent.preparing.get() != within {
                break;
            }
            // Only descendants of the current page use document coordinates.
            // An incoming route must not inherit the outgoing page's scroll.
            if self.get_root_scroller_id() == Some(parent.id.to_u32())
                && self.get_visual_viewport_state().is_some()
            {
                page = Some(self.viewport_observation_rect());
                break;
            }
            if !escapes && parent.instance_node.borrow().clips_content(&parent) {
                if let Some(clip) = self
                    .startup_bounds(&parent)
                    .filter(|r| r.width() > 0. && r.height() > 0.)
                {
                    region = Some(region.map_or(clip, |bounds| bounds.intersect(clip)));
                }
            }
            escapes |= parent
                .get_common_properties()
                .borrow()
                .unclippable
                .get()
                .unwrap_or(false);
            ancestor = parent.render_parent_node();
        }
        if within.is_some() {
            return if region.is_some_and(|clip| !bounds.overlaps(clip)) {
                Priority::Background
            } else {
                Priority::Visible
            };
        }
        let viewport = page.unwrap_or_else(|| {
            let (w, h) = self.globals().viewport.get().bounds;
            kurbo::Rect::new(0., 0., w, h)
        });
        let visible = region.map_or(viewport, |clip| viewport.intersect(clip));
        if bounds.overlaps(visible) {
            Priority::Visible
        } else if bounds.overlaps(viewport.inflate(viewport.width(), viewport.height())) {
            Priority::Nearby
        } else {
            Priority::Background
        }
    }

    /// The completed list is installed by the owner's usual structural path.
    /// A cursor owns its detached prefix, never its parent or a borrowed list.
    pub(crate) fn queue_expansion(
        &self,
        owner: &Rc<ExpandedNode>,
        step: impl FnMut(&Rc<ExpandedNode>, &Rc<RuntimeContext>) -> bool + 'static,
    ) {
        let number = owner
            .preparing
            .get()
            .expect("expansion outside a preparation");
        let groups = self.deferred.groups.borrow();
        let group = groups.get(&number).expect("expansion without a live owner");
        group.expansions.borrow_mut().push_back(Expansion {
            owner: Rc::downgrade(owner),
            epoch: owner.mount_epoch.get(),
            step: Box::new(step),
        });
    }

    pub(crate) fn prepare_route(&self, parent: &Rc<ExpandedNode>, root: &Rc<ExpandedNode>) {
        self.begin_preparation(parent, root, Kind::Route);
    }

    fn begin_preparation(&self, parent: &Rc<ExpandedNode>, root: &Rc<ExpandedNode>, kind: Kind) {
        let state = &self.deferred;
        let number = state.next_number();
        let first = PendingMount::new(parent, root, 0);
        let group = Rc::new(Group {
            download: Default::default(),
            loader_configured: Cell::new(false),
            number,
            root: first.clone(),
            kind,
            offscreen: Default::default(),
            pending: RefCell::new(VecDeque::from([first])),
            expansions: Default::default(),
            members: Default::default(),
            measuring_content: Default::default(),
            measuring: Cell::new(false),
            tick: Cell::new(0),
            pre_render: Cell::new(0),
            needs_update: Cell::new(false),
            root_scroller: Cell::new(None),
            content: Default::default(),
            progress: Default::default(),
            parked: Cell::new(false),
        });
        root.preparing.set(Some(number));
        state.groups.borrow_mut().insert(number, group);
        state.enqueue(
            number,
            match kind {
                Kind::Offscreen(rank) => rank,
                _ => Priority::Visible,
            },
        );
    }

    pub(super) fn defer_live_mount(
        self: &Rc<Self>,
        parent: &Rc<ExpandedNode>,
        child: &Rc<ExpandedNode>,
    ) -> bool {
        if child.is_import_settings_node() {
            return false;
        }
        // Route selection can reserve the root before attach_children. A repeated
        // reconciliation of the same siblings must not create a second request.
        if let Some(number) = child.preparing.get() {
            let group = self.deferred.groups.borrow().get(&number).cloned();
            if let Some(group) = group {
                if group.root.key.2 == child.id && group.root.key.0 == parent.id {
                    return true;
                }
                if parent.preparing.get() == Some(number) {
                    // A projected child can be rebound to another slot while queued.
                    // The stale continuation fails PendingMount::runnable.
                    if !group
                        .pending
                        .borrow()
                        .iter()
                        .any(|w| w.key.0 == parent.id && w.key.2 == child.id)
                    {
                        group
                            .pending
                            .borrow_mut()
                            .push_back(PendingMount::new(parent, child, 0));
                    }
                    return true;
                }
            }
            self.cancel_deferred_node(child);
        }
        // A split boundary must own its request and retry UI, even when
        // nested in an autosized or offscreen row. A row can be parked
        // before presentation and has no indicator of its own.
        if child.instance_node.borrow().base().is_split_boundary() {
            let kind = if child.deferred_route.get() {
                Kind::Route
            } else {
                Kind::Boundary
            };
            self.begin_preparation(parent, child, kind);
            return true;
        }
        // A nested group with unresolved axes may be needed to place visible
        // siblings. Settle it within the same presentation as its ancestor.
        if child.instance_node.borrow().defers_mount()
            && (parent.preparing.get().is_none() || {
                let common = child.get_common_properties();
                let common = common.borrow();
                common.width.get().is_some() && common.height.get().is_some()
            })
        {
            self.begin_preparation(parent, child, Kind::Boundary);
            return true;
        }
        let Some(number) = parent.preparing.get() else {
            return false;
        };
        let Some(group) = self.deferred.groups.borrow().get(&number).cloned() else {
            return false;
        };
        child.preparing.set(Some(number));
        group
            .pending
            .borrow_mut()
            .push_back(PendingMount::new(parent, child, 0));
        true
    }

    pub(super) fn cancel_deferred_node(self: &Rc<Self>, node: &Rc<ExpandedNode>) {
        self.deferred.wait_for_replacement(node, false);
        if !self.deferred.loaders.borrow().is_empty() {
            self.remove_loader(node.id);
        }
        if node.attached.get() == 0 {
            self.take_interrupted(node);
        }
        let Some(number) = node.preparing.take() else {
            return;
        };
        let mut groups = self.deferred.groups.borrow_mut();
        if groups.get(&number).is_some_and(|g| g.root.key.2 == node.id) {
            groups.remove(&number);
        }
    }

    pub(crate) fn service_preparations(
        self: &Rc<Self>,
        allowance: f64,
        mut now: impl FnMut() -> f64,
    ) {
        let state = &self.deferred;
        let deadline = now() + allowance;
        // Sample each row's rank once per grant. Publication always rechecks
        // live geometry, even if a handler scrolled the page in this turn.
        let mut ranks = BTreeMap::new();
        // A measurement that needs host feedback is checked once per grant.
        // Recheck foreground work at every unit so a list cannot starve a drawer.
        let mut blocked = Vec::new();
        let mut started = false;
        loop {
            // While visible work is runnable, age the other queues once per
            // grant. Otherwise a string of cheap visible steps can start many
            // expensive distant mounts and destructors in a single frame.
            let focus_visible = started && !state.foreground.borrow().is_empty();
            // A destructor can cost more than a mount unit. Reserve a cleanup
            // turn even during interaction, then alternate with distant work.
            if !focus_visible && !state.retired.borrow().is_empty() {
                let turn = state.cleanup_turn.get();
                state.cleanup_turn.set(turn.wrapping_add(1));
                let urgent =
                    !state.foreground.borrow().is_empty() || !state.nearby.borrow().is_empty();
                if turn % 8 == 7 || (!urgent && turn % 2 == 1) || state.groups.borrow().is_empty() {
                    state.release_one();
                    started = true;
                    if now() >= deadline {
                        break;
                    }
                    continue;
                }
            }
            // Settle the previous unit before choosing the next row. Draining
            // effects must not rotate an unstarted row behind a long catalog.
            // No reactive read or queue borrow crosses a handler or yield.
            if !state.groups.borrow().is_empty() && properties::pending_effect_count() > 0 {
                properties::drain_effects(16);
            } else if let Some((group, continue_row)) = {
                state.refresh_priorities(self, &mut ranks);
                state.pop(focus_visible)
            } {
                started = true;
                let progressed = group.step(self);
                if state.groups.borrow().contains_key(&group.number) {
                    let rank = group.priority(self, &mut ranks);
                    if !progressed {
                        blocked.push((group.number, rank));
                    } else if continue_row && rank == Priority::Nearby {
                        state.nearby.borrow_mut().push_front(group.number);
                    } else {
                        state.enqueue(group.number, rank);
                    }
                }
            } else if state.retired.borrow().is_empty()
                && state.to_refresh.borrow().iter().all(VecDeque::is_empty)
            {
                break;
            }
            if now() >= deadline {
                break;
            }
        }
        for (number, priority) in blocked {
            state.enqueue(number, priority);
        }
    }
}

impl Group {
    fn priority(&self, ctx: &RuntimeContext, ranks: &mut BTreeMap<u64, Priority>) -> Priority {
        let Kind::Offscreen(initial) = self.kind else {
            return Priority::Visible;
        };
        // Use the same margin as discovery. An outer frame clips the current
        // pixels, but nested scrolling can still bring the next shelf into it.
        *ranks.entry(self.number).or_insert_with(|| {
            self.root
                .child
                .upgrade()
                .filter(|r| {
                    r.preparing.get() == Some(self.number)
                        && (r.attached.get() != 0 || self.root.legal_now())
                })
                .map_or(initial, |root| ctx.preparation_priority(&root, None))
        })
    }

    fn step(&self, ctx: &Rc<RuntimeContext>) -> bool {
        self.parked.set(false);
        let Some((parent, root)) = self.root.parent.upgrade().zip(self.root.child.upgrade()) else {
            ctx.deferred.groups.borrow_mut().remove(&self.number);
            return true;
        };
        if root.preparing.get() != Some(self.number)
            || parent.mount_epoch.get() != self.root.parent_epoch
            || !parent.accepts_pending_child(&root)
            || root.mount_epoch.get()
                != self
                    .root
                    .child_epoch
                    .wrapping_add(u64::from(root.attached.get() != 0))
        {
            ctx.deferred.groups.borrow_mut().remove(&self.number);
            return true;
        }
        let expansion = self.expansions.borrow_mut().pop_front();
        if let Some(mut expansion) = expansion {
            if let Some(owner) = expansion.owner.upgrade().filter(|n| {
                n.attached.get() > 0
                    && n.mount_epoch.get() == expansion.epoch
                    && n.preparing.get() == Some(self.number)
            }) {
                let finished = owner.with_binding_scope(|| (expansion.step)(&owner, ctx));
                if !finished {
                    self.expansions.borrow_mut().push_back(expansion);
                } else {
                    self.needs_update.set(true);
                }
            }
            return true;
        }
        let work = self.pending.borrow_mut().pop_front();
        if let Some(work) = work {
            if let Some((owner, child)) = work.parent.upgrade().zip(work.child.upgrade()) {
                if child.preparing.get() == Some(self.number) && work.runnable(&owner, &child) {
                    // As at startup, unknown dimensions and required measurement
                    // are never culled. Defer only independently placed cells.
                    if child.id != root.id
                        && !child.is_render_source()
                        && !child.instance_node.borrow().is_overlay()
                    {
                        if let Some(rank) = self.wait_priority(ctx, &child) {
                            self.offscreen.borrow_mut().push((work, rank));
                            return true;
                        }
                    }
                    if child.id == root.id
                        && (self.download.borrow().is_some()
                            || root.instance_node.borrow().base().pending_split().is_some())
                    {
                        if !self.loader_configured.replace(true) {
                            self.configure_loader(ctx, &parent, &root, None);
                        }
                        if child.preparing.get() != Some(self.number) {
                            return true;
                        }
                        if !self.code_ready(ctx, &parent, &root) {
                            self.pending.borrow_mut().push_front(work);
                            return false;
                        }
                        if child.preparing.get() != Some(self.number)
                            || !work.runnable(&owner, &child)
                        {
                            return true;
                        }
                    }
                    self.members.borrow_mut().push(Member {
                        node: Rc::downgrade(&child),
                        epoch: work.child_epoch.wrapping_add(1),
                    });
                    child.recurse_mount(ctx);
                    if child.attached.get() != 0 && child.preparing.get() == Some(self.number) {
                        owner.finish_pending_child(&child, ctx);
                        if child.id == root.id && !self.loader_configured.replace(true) {
                            self.configure_loader(ctx, &owner, &child, None);
                        }
                        self.needs_update.set(true);
                    }
                }
            }
            return true;
        }
        if self.needs_update.replace(false) {
            root.recurse_update_mounted(ctx);
            return true;
        }
        // Initial callbacks have separate cursors. Feedback and late child
        // expansion can add work without replaying a previous callback.
        for (cursor, name) in [
            (&self.tick, TICK_HANDLERS),
            (&self.pre_render, PRE_RENDER_HANDLERS),
        ] {
            while cursor.get() < self.members.borrow().len() {
                let i = cursor.get();
                cursor.set(i + 1);
                let node = self.members.borrow()[i].current(self.number);
                if let Some(node) = node {
                    if node.has_event_handlers(name) {
                        node.run_lifecycle_handlers(name, ctx);
                        return true;
                    }
                }
            }
        }
        // Imported settings may have changed since mount or during a native
        // measurement. Only visible siblings have a displayed value to ease from.
        for member in self.members.borrow().iter() {
            if let Some(node) = member.current(self.number) {
                if !node.settings_motion.borrow().is_empty() {
                    crate::settings_motion::settle_initial_settings(&node);
                }
            }
        }
        if properties::pending_effect_count() > 0 {
            return true;
        }
        if !self.measured() {
            return false;
        }
        // A resize or an ancestor scroll can promote a previously independent
        // cell before presentation. Keep that cell with the visible prefix.
        self.offscreen.borrow_mut().retain_mut(|(work, rank)| {
            let Some(child) = work.child.upgrade() else {
                return false;
            };
            if child.preparing.get() != Some(self.number) || !work.legal_now() {
                return false;
            }
            if let Some(current) = self.wait_priority(ctx, &child) {
                *rank = current;
                true
            } else {
                self.pending.borrow_mut().push_back(work.clone());
                false
            }
        });
        if !self.pending.borrow().is_empty() {
            return true;
        }
        if !self.measuring.replace(true) {
            // Let measurements propagate from nested groups to their parents.
            // Recheck native generations after the changed constraints settle.
            root.recurse_update_mounted(ctx);
            for member in self.members.borrow().iter().rev() {
                if let Some(node) = member.current(self.number) {
                    if node.instance_node.borrow().defers_mount() && !node.holds_layout_extent() {
                        node.refresh_layout_hull(ctx);
                    }
                }
            }
            return true;
        }
        if parent.is_preparing() {
            // Only preflight can start a parked row. It must not start @in,
            // receive input or release held native messages before its owner.
            if matches!(self.kind, Kind::Offscreen(_)) && self.native_ready(ctx) {
                self.parked.set(true);
            }
            return false;
        }
        if !self.native_ready(ctx) {
            return false;
        }
        if let Some(progress) = self.progress.get() {
            if progress.wait_for_nearby(self, ctx) {
                return false;
            }
        }
        self.reveal(ctx, &parent, &root);
        true
    }

    fn wait_priority(&self, ctx: &RuntimeContext, child: &Rc<ExpandedNode>) -> Option<Priority> {
        let within = matches!(self.kind, Kind::Offscreen(_)).then_some(self.number);
        let rank = ctx.preparation_priority(child, within);
        (rank != Priority::Visible && !self.needed_for_layout(child)).then_some(rank)
    }

    // A fixed box can contribute more than its own bounds through a child's
    // overflow. Follow the same projection path as the content hull. A breakout
    // or a scroller viewport stops that dependency.
    fn needed_for_layout(&self, node: &Rc<ExpandedNode>) -> bool {
        if self.measuring_content.borrow().is_empty() {
            return false;
        }
        let mut child = Rc::clone(node);
        while let Some(parent) = child.render_parent_node() {
            if parent.preparing.get() != Some(self.number)
                || child.is_layout_breakout()
                || child
                    .instance_node
                    .borrow()
                    .is_layout_measurement_boundary()
            {
                return false;
            }
            if self
                .measuring_content
                .borrow()
                .contains(&(parent.id, parent.mount_epoch.get()))
            {
                return true;
            }
            child = parent;
        }
        false
    }

    fn measured(&self) -> bool {
        self.members
            .borrow()
            .iter()
            .filter_map(|m| m.current(self.number))
            .all(|node| {
                if node.preparing.get() != Some(self.number) || node.is_render_source() {
                    return true;
                }
                let instance = node.instance_node.borrow();
                instance.defers_mount()
                    || instance.has_current_extent(&node, StartupAxes { x: true, y: true })
            })
    }

    fn publish_members(&self, ctx: &Rc<RuntimeContext>) {
        ctx.deferred.groups.borrow_mut().remove(&self.number);
        for (deferred, rank) in self.offscreen.take() {
            if let Some((owner, child)) = deferred.parent.upgrade().zip(deferred.child.upgrade()) {
                ctx.begin_preparation(&owner, &child, Kind::Offscreen(rank));
            }
        }
        for node in self
            .members
            .borrow()
            .iter()
            .filter_map(|m| m.current(self.number))
        {
            if node.preparing.get() != Some(self.number) {
                continue;
            }
            node.preparing.set(None);
            if self.root_scroller.get() == Some((node.id.to_u32(), node.mount_epoch.get())) {
                ctx.set_root_scroller_id(Some(node.id.to_u32()));
            }
            if let Some(batch) = ctx.deferred.discard_surface(node.id.to_u32()) {
                for patch in batch {
                    ctx.enqueue_native_message(patch);
                }
            }
            if node.instance_node.borrow().is_overlay() {
                ctx.set_overlay_membership(&node, true);
            }
            ctx.refresh_scene_lighting_node(&node);
            ctx.register_viewport_proximity(&node);
        }
    }

    fn reveal(&self, ctx: &Rc<RuntimeContext>, parent: &Rc<ExpandedNode>, root: &Rc<ExpandedNode>) {
        if let Some(progress) = self.progress.get() {
            progress.release_nearby(ctx);
        }
        self.publish_members(ctx);
        if self.kind == Kind::Route {
            // Reconcile with the *current* selection. This releases the outgoing
            // branch through its normal exit/retention path.
            parent.children.invalidate();
            parent.children.read(|_| ());
            ctx.logical_children_changed(parent);
        }
        root.recurse_update_mounted(ctx);
        root.refresh_layout_hull(ctx);
        root.start_enter_transition_tree(ctx);
        ctx.mark_presentation_membership_dirty(parent.id.to_u32());
        ctx.mark_presentation_membership_dirty(root.id.to_u32());
        ctx.mark_canvas_node_dirty(root.id);
    }
}

impl PaxEngine {
    /// Supply this tick's share of the host's preparation budget.
    #[doc(hidden)]
    pub fn set_deferred_mount_budget(&self, ms: f64) {
        self.runtime_context
            .deferred
            .allowance
            .set(Some(ms.max(0.)));
    }

    /// Mount groups issued and still pending, including offscreen work
    /// admitted after a route's first viewport. Independent of startup counts.
    #[doc(hidden)]
    pub fn deferred_mount_counts(&self) -> [u32; 2] {
        let state = &self.runtime_context.deferred;
        [
            state.next.get().min(u32::MAX as u64) as u32,
            state.groups.borrow().len().min(u32::MAX as usize) as u32,
        ]
    }

    /// Time charged to local preparation during the last ordinary tick.
    #[doc(hidden)]
    pub fn deferred_mount_elapsed_ms(&self) -> f64 {
        self.runtime_context.deferred.elapsed.get()
    }

    pub(super) fn advance_deferred_mounts(&self) -> bool {
        let ctx = &self.runtime_context;
        let state = &ctx.deferred;
        if !ctx.presentation_held.get() {
            state.live.set(true);
        }
        state.elapsed.set(0.);
        let allowance = state.allowance.take().unwrap_or(DEFAULT_SLICE_MS);
        if !ctx.has_deferred_work() {
            return false;
        }
        let start = web_time::Instant::now();
        let elapsed = || start.elapsed().as_secs_f64() * 1000.;
        if allowance > 0. {
            ctx.service_preparations(allowance, elapsed);
        }
        ctx.advance_loaders();
        ctx.drain_node_effects();
        state.elapsed.set(elapsed());
        true
    }
}
