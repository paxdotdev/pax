//! The Web host has an inert, measurable native tree and acknowledges first
//! content. Other hosts receive detached measurement requests and install their
//! native peers in the same frame that admits the canvas tree.
mod updates;
use super::{DeferredMounts, Group, Priority};
use crate::{ExpandedNode, RuntimeContext};
use pax_message::NativeMessage;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::{Rc, Weak},
};

#[derive(Default)]
pub(super) struct Staging {
    web: Cell<bool>,
    held: RefCell<BTreeMap<u32, Vec<NativeMessage>>>,
    resources: RefCell<BTreeMap<u32, Resource>>,
}

struct Resource {
    group: Weak<Group>,
    plain_label: bool,
}

impl Resource {
    // Web already laid out this label in its inert tree. The next fixed-box
    // string can arrive with the reveal batch. Waiting on each clock sample
    // would starve the whole route. Intrinsic edits carry a new generation.
    fn live_label_update(&mut self, message: &NativeMessage) -> bool {
        let NativeMessage::TextUpdate(patch) = message else {
            return false;
        };
        let Some(text) = &patch.content else {
            return false;
        };
        let previous = self.plain_label;
        self.plain_label = patch.markdown == Some(false) && !text.is_empty();
        previous
            && self.plain_label
            && patch.measure_generation.is_none()
            && patch.wrap.is_none()
            && patch.style.is_none()
            && patch.style_link.is_none()
    }
}

impl Staging {
    pub(super) fn reset(&self) {
        self.held.borrow_mut().clear();
        self.resources.borrow_mut().clear();
    }
}

#[derive(Default)]
pub(super) struct Content {
    request: Cell<Option<u64>>,
    ready: Cell<bool>,
    resources: RefCell<Vec<u32>>,
}

impl DeferredMounts {
    pub(in crate::engine) fn stage(&self, node: &ExpandedNode) {
        let Some(number) = node.preparing.get() else {
            return;
        };
        let id = node.id.to_u32();
        if !self.native.web.get() {
            self.native.held.borrow_mut().insert(id, Vec::new());
        } else if node.instance_node.borrow().awaits_native_first_content()
            && !node.is_render_source()
        {
            if let Some(group) = self.groups.borrow().get(&number) {
                self.native.resources.borrow_mut().insert(
                    id,
                    Resource {
                        group: Rc::downgrade(group),
                        plain_label: false,
                    },
                );
                group.content.invalidate();
            }
        }
    }

    pub(crate) fn filter_message(&self, message: NativeMessage) -> Option<NativeMessage> {
        if self.native.web.get() {
            let change = match &message {
                NativeMessage::TextUpdate(p)
                    if p.content.is_some()
                        || p.style.is_some()
                        || p.style_link.is_some()
                        || p.measure_generation.is_some()
                        || p.wrap.is_some()
                        || p.markdown.is_some() =>
                {
                    Some(p.id)
                }
                NativeMessage::NativeImageUpdate(p) if p.url.is_some() => Some(p.id),
                _ => None,
            };
            if let Some(id) = change {
                if let Some(resource) = self.native.resources.borrow_mut().get_mut(&id) {
                    let live_label = resource.live_label_update(&message);
                    if let Some(group) = resource.group.upgrade() {
                        group.content.resource_changed(id, live_label);
                    }
                }
            }
        } else if !self.native.held.borrow().is_empty() {
            if let Some(id) = message.surface_id() {
                if let Some(batch) = self.native.held.borrow_mut().get_mut(&id) {
                    updates::push(batch, message);
                    return None;
                }
            }
        }
        Some(message)
    }

    pub(in crate::engine) fn discard_surface(&self, id: u32) -> Option<Vec<NativeMessage>> {
        if let Some(group) = self
            .native
            .resources
            .borrow_mut()
            .remove(&id)
            .and_then(|resource| resource.group.upgrade())
        {
            group.content.invalidate();
        }
        self.native.held.borrow_mut().remove(&id)
    }

    pub(in crate::engine) fn append_candidates(&self, out: &mut Vec<(u32, u64, Vec<u32>)>) {
        for group in self.groups.borrow().values() {
            if let Some(epoch) = group.content.request.get() {
                out.push((
                    group.root.key.2.to_u32(),
                    epoch,
                    group.content.resources.borrow().clone(),
                ));
            }
        }
    }

    pub(in crate::engine) fn accept_content(&self, id: u32, epoch: u64) -> bool {
        for group in self.groups.borrow().values() {
            if group.root.key.2.to_u32() == id && group.content.request.get() == Some(epoch) {
                group.content.request.set(None);
                group.content.ready.set(true);
                // The next grant rechecks attachment, input changes, native
                // content and measurement before making the subtree visible.
                return true;
            }
        }
        false
    }
}

impl Content {
    fn resource_changed(&self, id: u32, live_label: bool) {
        // A parked leaf can keep updating after it scrolls out. Only a
        // resource in this request can make its acknowledgement stale.
        if (self.request.get().is_some() || (self.ready.get() && !live_label))
            && self.resources.borrow().contains(&id)
        {
            self.invalidate();
        }
    }

    fn invalidate(&self) {
        self.request.set(None);
        self.ready.set(false);
    }
}

impl Group {
    pub(super) fn native_ready(&self, ctx: &RuntimeContext) -> bool {
        let state = &ctx.deferred;
        if !state.native.web.get() {
            return true;
        }
        let needed = self
            .members
            .borrow()
            .iter()
            .filter_map(|m| m.current(self.number))
            .filter(|node| {
                node.preparing.get() == Some(self.number)
                    && !node.is_render_source()
                    && node.instance_node.borrow().awaits_native_first_content()
                    && ctx.preparation_priority(node, None) == Priority::Visible
            })
            .map(|node| node.id.to_u32())
            .collect::<Vec<_>>();
        if needed != *self.content.resources.borrow() {
            self.content.resources.replace(needed);
            self.content.invalidate();
        }
        if self.content.resources.borrow().is_empty() || self.content.ready.get() {
            return true;
        }
        if self.content.request.get().is_none() {
            let publication = ctx.visible_groups.borrow_mut().reserve_publication();
            self.content.request.set(Some(publication));
        }
        false
    }
}

impl RuntimeContext {
    /// Hosts with an inert native staging tree acknowledge its resources through
    /// the same first-content protocol as incremental startup.
    #[doc(hidden)]
    pub fn enable_native_staging(&self) {
        self.deferred.native.web.set(true);
    }

    #[doc(hidden)]
    pub fn is_holding_native_patches(&self, id: u32) -> bool {
        self.deferred.native.held.borrow().contains_key(&id)
    }

    #[doc(hidden)]
    pub fn has_deferred_mounts(&self) -> bool {
        !self.deferred.groups.borrow().is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pax_message::{AnyCreatePatch, TextboxPatch};

    #[test]
    fn a_waiting_surface_keeps_the_latest_values_without_replaying_every_frame() {
        let state = DeferredMounts::default();
        state.native.held.borrow_mut().insert(17, Vec::new());
        let send = |p| assert!(state.filter_message(p).is_none());
        send(NativeMessage::TextboxCreate(AnyCreatePatch {
            id: 17,
            parent_frame: Some(10),
            render_layer_id: 0,
        }));
        send(NativeMessage::TextboxUpdate(TextboxPatch {
            id: 17,
            text: Some("keep".into()),
            focus_on_mount: Some(true),
            parent_frame: Some(Some(10)),
            ..Default::default()
        }));
        for i in 1..=120 {
            send(NativeMessage::TextboxUpdate(TextboxPatch {
                id: 17,
                size_x: Some(i as f64),
                ..Default::default()
            }));
        }
        send(NativeMessage::TextboxUpdate(TextboxPatch {
            id: 17,
            focus_on_mount: Some(false),
            parent_frame: Some(None),
            ..Default::default()
        }));
        let messages = state.discard_surface(17).unwrap();
        assert_eq!(messages.len(), 2);
        assert!(matches!(messages[0], NativeMessage::TextboxCreate(_)));
        let NativeMessage::TextboxUpdate(final_state) = &messages[1] else {
            panic!()
        };
        assert_eq!(final_state.size_x, Some(120.));
        assert_eq!(final_state.text.as_deref(), Some("keep"));
        assert_eq!(final_state.parent_frame, Some(None));
        assert_eq!(final_state.focus_on_mount, Some(false));
    }
}
