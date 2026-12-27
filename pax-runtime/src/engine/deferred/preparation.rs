//! Mount-only progress. The owning loader samples once per frame. No subtree
//! traversal, listener per member, or scheduler work triggered by a read.
use super::{Group, Kind, Priority};
use crate::{ExpandedNode, RuntimeContext};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PreparationState {
    Preparing(Option<f64>),
    Ready,
    Cancelled,
}

pub(crate) struct Preparation {
    owner: Weak<Group>,
    published: Cell<bool>,
    high_water: Cell<Option<f64>>,
    cap_ms: u64,
    began: Cell<Option<u128>>,
    now: Rc<dyn Fn() -> u128>,
    // Group numbers never alias a new lifetime, including A -> B -> A.
    borrowed: RefCell<Vec<u64>>,
    publish: RefCell<Vec<u64>>,
}

impl RuntimeContext {
    // Install on the root of this request before giving the scheduler its
    // first turn. Repeated observation does not restart or extend preflight.
    pub(crate) fn observe_preparation(
        &self,
        root: &ExpandedNode,
        cap_ms: u64,
    ) -> Option<Rc<Preparation>> {
        let groups = self.deferred.groups.borrow();
        let group = groups.get(&root.preparing.get()?)?;
        if root.id != group.root.key.2 || matches!(group.kind, Kind::Offscreen(_)) {
            return None;
        }
        Some(
            group
                .progress
                .get_or_init(|| {
                    Rc::new(Preparation {
                        owner: Rc::downgrade(group),
                        published: Cell::new(false),
                        high_water: Cell::new(None),
                        cap_ms,
                        began: Cell::new(None),
                        now: self.globals().get_elapsed_millis,
                        borrowed: RefCell::default(),
                        publish: RefCell::default(),
                    })
                })
                .clone(),
        )
    }
}

impl Preparation {
    fn elapsed(&self) -> u128 {
        self.began
            .get()
            .map_or(0, |t| (self.now)().saturating_sub(t))
    }
    pub(crate) fn sample(&self) -> PreparationState {
        if self.published.get() {
            return PreparationState::Ready;
        }
        let Some(g) = self.owner.upgrade() else {
            return PreparationState::Cancelled;
        };
        // Expanding repeats can add an arbitrary number of children. Until
        // the expansion closes, the previous estimate is a better signal.
        let done = g.members.borrow().len();
        let estimate = if self.began.get().is_some() && self.cap_ms > 0 {
            Some(90. + 9. * (self.elapsed() as f64 / self.cap_ms as f64).min(1.))
        } else if done == 0 || !g.expansions.borrow().is_empty() {
            None
        } else {
            // Count accepted mounts and work left in the two callback cursors.
            // Exclude offscreen tickets and reserve the tail for measurement
            // and native acknowledgement. Never infer readiness from counts.
            let pending = g.pending.borrow().len();
            let finished = done + g.tick.get().min(done) + g.pre_render.get().min(done);
            let total = 3. * (pending + done) as f64;
            Some(if g.measuring.get() && pending == 0 {
                89.
            } else {
                84. * finished as f64 / total
            })
        };
        if let Some(value) = estimate {
            self.high_water
                .set(Some(value.max(self.high_water.get().unwrap_or(0.))));
        }
        PreparationState::Preparing(self.high_water.get())
    }

    // The visible owner waits only while optional work can still help. A
    // partially prepared row has its own ordinary queue ticket, so expiry
    // never forces synchronous completion or a second mount of that row.
    pub(super) fn wait_for_nearby(&self, group: &Group, ctx: &Rc<RuntimeContext>) -> bool {
        if self.cap_ms == 0 {
            return false;
        }
        let mut optional_busy = false;
        let mut visible_busy = false;
        let mut publish = self.publish.borrow_mut();
        publish.clear();
        self.borrowed.borrow_mut().retain(|id| {
            let Some(row) = ctx.deferred.groups.borrow().get(id).cloned() else {
                return false;
            };
            let Some(root) = row.root.child.upgrade() else {
                return false;
            };
            let Some(parent) = row.root.parent.upgrade() else {
                return false;
            };
            if parent.preparing.get() != Some(group.number)
                || root.preparing.get() != Some(*id)
                || !parent.accepts_pending_child(&root)
                || parent.mount_epoch.get() != row.root.parent_epoch
                || root.mount_epoch.get()
                    != row
                        .root
                        .child_epoch
                        .wrapping_add(u64::from(root.attached.get() != 0))
            {
                return false;
            }
            // Revalidate a parked sibling. A late measurement, insertion,
            // scroll, or native generation can invalidate a completed pass.
            let rank = group.wait_priority(ctx, &root);
            let settled = row.parked.get()
                && !row.needs_update.get()
                && row.pending.borrow().is_empty()
                && row.expansions.borrow().is_empty()
                && row.measured()
                && !row.offscreen.borrow().iter().any(|(t, _)| {
                    t.child.upgrade().is_some_and(|n| {
                        n.preparing.get() == Some(*id)
                            && t.legal_now()
                            && row.wait_priority(ctx, &n).is_none()
                    })
                })
                && row.native_ready(ctx);
            if settled {
                publish.push(*id);
            } else if rank.is_none() {
                visible_busy = true;
            } else if rank == Some(Priority::Nearby) {
                optional_busy = true;
            }
            true
        });
        if visible_busy {
            return true;
        }
        if self.began.get().is_some() && self.elapsed() >= self.cap_ms as u128 {
            return false;
        }
        if optional_busy {
            return true;
        }
        let ticket = {
            let mut waiting = group.offscreen.borrow_mut();
            let Some(index) = waiting.iter().position(|(_, p)| *p == Priority::Nearby) else {
                return false;
            };
            waiting.remove(index).0
        };
        if let Some((parent, child)) = ticket.parent.upgrade().zip(ticket.child.upgrade()) {
            if self.began.get().is_none() {
                self.began.set(Some((self.now)()));
            }
            ctx.begin_preparation(&parent, &child, Kind::Offscreen(Priority::Nearby));
            if let Some(id) = child.preparing.get() {
                self.borrowed.borrow_mut().push(id);
            }
        }
        true
    }
    pub(super) fn release_nearby(&self, ctx: &Rc<RuntimeContext>) {
        // Only the owner starts entry, after the complete cohort is public.
        for id in self.publish.take() {
            let row = ctx.deferred.groups.borrow().get(&id).cloned();
            if let Some(row) = row {
                row.publish_members(ctx);
            }
        }
        self.published.set(true);
    }
}
