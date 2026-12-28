//! Admission of a split body's code uses the same cancellation and attachment
//! epochs as mounting. Only the work at the head of the queue holds a lease.
use super::Group;
use crate::{ExpandedNode, PendingSplit, RuntimeContext};
use std::{rc::Rc, task::Poll};

pub(super) struct Download {
    request: PendingSplit,
    failure: Option<String>,
}

impl Group {
    pub(super) fn code_ready(
        &self,
        ctx: &Rc<RuntimeContext>,
        parent: &Rc<ExpandedNode>,
        root: &Rc<ExpandedNode>,
    ) -> bool {
        let body = root.instance_node.borrow().base().pending_split();
        let Some(body) = body else {
            // A sibling may just have installed the same immutable definition.
            if let Some(previous) = self.download.take() {
                let loader = ctx.deferred.loaders.borrow().get(&root.id).cloned();
                if let Some(view) = loader {
                    view.transfer(ctx, previous.request.progress(), true, None, false);
                }
            }
            return true;
        };
        let mut loader = ctx.deferred.loaders.borrow().get(&root.id).cloned();
        let mut download = self.download.take();
        if let Some(waiting) = &download {
            if waiting.failure.is_some() {
                if !loader.as_ref().is_some_and(|view| view.take_retry()) {
                    self.download.replace(download);
                    return false;
                }
                download = None;
            }
        }
        let mut download = download.unwrap_or_else(|| Download {
            request: body.request(),
            failure: None,
        });
        // The guards are scoped to the poll. Publishing can call back into
        // routing, including synchronously removing this owner.
        let result = download.request.poll(root.instance_node.borrow().base());
        let progress = download.request.progress();
        let ready = match result {
            Poll::Ready(Ok(())) => true,
            Poll::Ready(Err(error)) => {
                if loader.is_none() {
                    // An absent or empty loader suppresses progress, not recovery.
                    self.configure_loader(
                        ctx,
                        parent,
                        root,
                        Some(download.request.failure_template()),
                    );
                    loader = ctx.deferred.loaders.borrow().get(&root.id).cloned();
                }
                download.failure = Some(error);
                false
            }
            Poll::Pending => false,
        };
        if let Some(loader) = loader {
            loader.transfer(
                ctx,
                progress,
                ready,
                download.failure.clone(),
                download.request.retryable(),
            );
        }
        if !ready {
            self.download.replace(Some(download));
        }
        ready
    }
}
