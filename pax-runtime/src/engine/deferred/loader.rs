//! A temporary presentation for a live boundary. Its layout comes from the
//! owner, but it is a sibling for paint and input. It must never join the
//! owner's mount queue, measure its parent or become a projected child.
use super::{DeferredMounts, Group, Kind, Preparation, PreparationState};
use crate::{ExpandedNode, ExpandedNodeIdentifier, RuntimeContext};
use pax_runtime_api::{
    loading::{LoadingAttempt, LoadingController, LoadingRequest},
    Duration, LoaderDownload, LoaderKind, LoaderMount, LoaderStage, LoaderState, Percent,
};
use std::{
    cell::{Cell, OnceCell, RefCell},
    rc::{Rc, Weak},
};

pub(super) struct Presentation {
    template: crate::rendering::InstanceNodePtr,
    owner: Weak<ExpandedNode>,
    node: OnceCell<Rc<ExpandedNode>>,
    progress: Rc<Preparation>,
    controller: LoadingController,
    attempt: RefCell<LoadingAttempt>,
    transfer: RefCell<LoaderDownload>,
    waiting_for_code: Cell<bool>,
    kind: LoaderKind,
}

impl ExpandedNode {
    pub(crate) fn loader_template(
        &self,
        parent: Option<&ExpandedNode>,
    ) -> Option<crate::rendering::InstanceNodePtr> {
        // An empty local <Loader/> consumes the slot and opts out of inheritance.
        self.instance_node
            .borrow()
            .base()
            .loader
            .clone()
            .or_else(|| parent.and_then(|node| node.instance_node.borrow().base().loader.clone()))
            .filter(|t| {
                !t.base()
                    .template_node_type_id
                    .as_ref()
                    .is_some_and(|ty| ty.is_loader_slot())
                    || !t.base().get_instance_children().borrow().is_empty()
            })
    }
}

impl Group {
    pub(super) fn configure_loader(
        &self,
        ctx: &Rc<RuntimeContext>,
        parent: &Rc<ExpandedNode>,
        owner: &Rc<ExpandedNode>,
        fallback: Option<crate::rendering::InstanceNodePtr>,
    ) {
        let kind = match self.kind {
            Kind::Offscreen(_) => return,
            Kind::Route => LoaderKind::Route,
            Kind::Boundary => LoaderKind::Deferred,
        };
        let preflight = owner
            .properties_scope
            .borrow()
            .get("preflight")
            .and_then(|v| v.typed_property::<Duration>());
        let cap = preflight.map_or(0, |p| p.get().as_milliseconds_f64().ceil() as u64);
        let template = fallback.or_else(|| {
            owner.loader_template(matches!(self.kind, Kind::Route).then_some(parent.as_ref()))
        });
        if cap == 0 && template.is_none() {
            return;
        }
        let Some(progress) = ctx.observe_preparation(owner, cap) else {
            return;
        };
        let Some(template) = template else { return };
        let split = owner
            .instance_node
            .borrow()
            .base()
            .pending_split()
            .is_some();
        let controller = LoadingController::new();
        controller.advance((ctx.shared_globals().get_elapsed_millis)() as u64);
        let attempt = controller
            .begin(LoaderState {
                kind,
                stage: if split {
                    LoaderStage::Downloading
                } else {
                    LoaderStage::Preparing
                },
                ..Default::default()
            })
            .unwrap();
        let loader = Rc::new(Presentation {
            template,
            owner: Rc::downgrade(owner),
            node: OnceCell::new(),
            progress,
            controller,
            attempt: RefCell::new(attempt),
            waiting_for_code: Cell::new(split),
            transfer: Default::default(),
            kind,
        });
        ctx.deferred
            .loaders
            .borrow_mut()
            .insert(owner.id, loader.clone());
        if !parent.is_preparing() {
            loader.mount(ctx, owner, parent);
        }
    }
}

impl Presentation {
    pub(super) fn take_retry(&self) -> bool {
        if self.controller.take_request() != Some(LoadingRequest::Retry) {
            return false;
        }
        let Some(previous) = self.controller.context().snapshot() else {
            return false;
        };
        let Some(attempt) = self.controller.begin(LoaderState {
            kind: self.kind,
            stage: LoaderStage::Downloading,
            attempt: previous.attempt + 1,
            ..Default::default()
        }) else {
            return false;
        };
        self.attempt.replace(attempt);
        true
    }

    pub(super) fn transfer(
        &self,
        ctx: &RuntimeContext,
        download: LoaderDownload,
        ready: bool,
        error: Option<String>,
        retryable: bool,
    ) {
        self.controller
            .advance((ctx.shared_globals().get_elapsed_millis)() as u64);
        self.transfer.replace(download.clone());
        self.waiting_for_code.set(!ready);
        let stage = if ready {
            LoaderStage::Preparing
        } else if error.is_some() {
            LoaderStage::Failed
        } else {
            LoaderStage::Downloading
        };
        self.controller.publish(
            &self.attempt.borrow(),
            LoaderState {
                kind: self.kind,
                stage,
                download,
                can_retry: error.is_some() && retryable,
                error,
                ..Default::default()
            },
        );
    }

    fn mount(&self, ctx: &Rc<RuntimeContext>, owner: &Rc<ExpandedNode>, parent: &Rc<ExpandedNode>) {
        let Some(attachment) = owner.authored_attachment.borrow().clone() else {
            return;
        };
        // Keep the caller's component and route bindings while giving only
        // this subtree the inherited, read-only progress scope.
        let node = ExpandedNode::new(
            self.template.clone(),
            owner.stack.push_loader(self.controller.context()),
            ctx,
            owner.containing_component.clone(),
            Rc::downgrade(owner),
        );
        node.ensure_parent_bindings(parent, ctx, &attachment.frame, &attachment.glass);
        node.authored_attachment.replace(Some(attachment));
        assert!(
            self.node.set(node.clone()).is_ok(),
            "a loader mounts only once"
        );
        node.recurse_mount(ctx);
        if node.attached.get() != 0 {
            node.recurse_update_mounted(ctx);
            parent.finish_pending_child(&node, ctx);
            ctx.mark_presentation_membership_dirty(parent.id.to_u32());
            ctx.mark_canvas_node_dirty(node.id);
        }
    }

    fn publish(&self, ctx: &RuntimeContext, stage: LoaderStage, percent: Option<f64>) {
        self.controller
            .advance((ctx.shared_globals().get_elapsed_millis)() as u64);
        self.controller.publish(
            &self.attempt.borrow(),
            LoaderState {
                kind: self.kind,
                stage,
                download: self.transfer.borrow().clone(),
                mount: LoaderMount {
                    percent: percent.map(|value| Percent(value.into())),
                },
                ..Default::default()
            },
        );
    }

    fn step(&self, ctx: &Rc<RuntimeContext>) -> bool {
        let Some(owner) = self.owner.upgrade() else {
            return false;
        };
        match self.progress.sample() {
            PreparationState::Cancelled => return false,
            PreparationState::Preparing(percent) => {
                if self.waiting_for_code.get() {
                    self.controller
                        .advance((ctx.shared_globals().get_elapsed_millis)() as u64);
                } else {
                    self.publish(ctx, LoaderStage::Preparing, percent);
                }
                // A nested boundary can make independent progress before the
                // parent is visible. Its native surfaces must wait for that parent.
                if self.node.get().is_none() {
                    if let Some(parent) = owner.render_parent_node().filter(|n| !n.is_preparing()) {
                        self.mount(ctx, &owner, &parent);
                    }
                }
            }
            PreparationState::Ready => {
                let Some(node) = self.node.get() else {
                    return false;
                };
                if self
                    .controller
                    .context()
                    .snapshot()
                    .is_some_and(|s| s.stage == LoaderStage::Preparing)
                {
                    self.publish(ctx, LoaderStage::Ready, None);
                    if !node.start_exit_transition_tree(ctx) {
                        return false;
                    }
                }
                if node.exit_transition_tree_complete(ctx) {
                    return false;
                }
                self.publish(ctx, LoaderStage::Revealing, None);
            }
        }
        if let Some(node) = self.node.get() {
            node.recurse_update_mounted(ctx);
        }
        true
    }
}

impl DeferredMounts {
    pub(in crate::engine) fn indicator_owner(
        &self,
        child: &ExpandedNode,
    ) -> Option<Rc<ExpandedNode>> {
        // Ordinary content needs no registry lookup even while a loader is on screen.
        child.stack.loader()?;
        let owner = child.template_parent.upgrade()?;
        let loaders = self.loaders.borrow();
        let view = loaders.get(&owner.id)?;
        Rc::ptr_eq(&view.template, &child.instance_node.borrow()).then_some(owner)
    }

    pub(in crate::engine) fn has_indicator(&self, id: ExpandedNodeIdentifier) -> bool {
        self.loaders.borrow().contains_key(&id)
    }

    pub(in crate::engine) fn project_loaders(&self, children: &mut Vec<Rc<ExpandedNode>>) {
        let loaders = self.loaders.borrow();
        if loaders.is_empty() {
            return;
        }
        for index in (0..children.len()).rev() {
            if let Some(node) = loaders
                .get(&children[index].id)
                .and_then(|loader| loader.node.get())
            {
                if node.attached.get() > 0 {
                    children.insert(index, node.clone());
                }
            }
        }
    }
}

impl RuntimeContext {
    pub(super) fn advance_loaders(self: &Rc<Self>) {
        if self.deferred.loaders.borrow().is_empty() {
            return;
        }
        // Mount, update and exit handlers may select a new route synchronously.
        let active: Vec<_> = self
            .deferred
            .loaders
            .borrow()
            .iter()
            .map(|(id, loader)| (*id, loader.clone()))
            .collect();
        for (id, loader) in active {
            let current = || {
                self.deferred
                    .loaders
                    .borrow()
                    .get(&id)
                    .is_some_and(|active| Rc::ptr_eq(active, &loader))
            };
            if current() && !loader.step(self) && current() {
                self.remove_loader(id);
            }
        }
    }

    pub(super) fn remove_loader(self: &Rc<Self>, id: ExpandedNodeIdentifier) {
        let loader = self.deferred.loaders.borrow_mut().remove(&id);
        let Some(loader) = loader else { return };
        let stage = if matches!(loader.progress.sample(), PreparationState::Ready) {
            LoaderStage::Active
        } else {
            LoaderStage::Cancelled
        };
        loader.publish(self, stage, None);
        if let Some(node) = loader.node.get() {
            if let Some(parent) = node.render_parent_node() {
                self.mark_presentation_membership_dirty(parent.id.to_u32());
                self.mark_occlusion_dirty_for_branch(parent.id, node);
            }
            node.clone().recurse_unmount(self);
        }
        loader.controller.close();
    }
}

impl crate::PaxEngine {
    // Only a direct outlet affects document loading. In-page routers and
    // charts have their own activation and input boundaries.
    #[doc(hidden)]
    pub fn document_route_stage(&self) -> Option<&'static str> {
        let root = self.root_expanded_node.as_ref()?;
        let ctx = &self.runtime_context;
        let _graph = ctx.property_graph.enter();
        let indicators = ctx.deferred.loaders.borrow();
        for outlet in root.active_children.borrow().iter() {
            for child in outlet
                .active_children
                .borrow()
                .iter()
                .filter(|n| n.deferred_route.get())
            {
                if let Some(view) = indicators.get(&child.id) {
                    let stage = view.controller.context().snapshot()?.stage;
                    return Some(if view.node.get().is_some() {
                        stage.as_str()
                    } else {
                        "pending"
                    });
                }
                if child.is_preparing() {
                    return Some("pending");
                }
            }
        }
        None
    }
}
