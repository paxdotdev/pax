//! Release-cartridge extensions for projected children whose code is
//! installed on first use. Module code is shared by the Wasm instance. A
//! definition graph and its decoded fragments belong to one Pax application.
use super::{
    resolve_component_descriptor, ComponentDescriptorRegistryEntry, DefinitionToInstanceTraverser,
    ErasedComponentDescriptor,
};
use crate::rendering::{BaseInstance, InstanceNodePtr};
use pax_manifest::{PaxManifest, TemplateNodeId, TypeId};
use pax_runtime_api::LoaderDownload;
use std::{
    cell::{Ref, RefCell},
    collections::BTreeMap,
    future::Future,
    pin::Pin,
    rc::Rc,
    task::{Context, Poll, Waker},
};

/// One disjoint set of definitions emitted once for all consumers in a
/// linker group. An already decoded fragment can be reused without parsing.
#[doc(hidden)]
pub struct SplitFragment {
    pub id: usize,
    pub bytes: &'static [u8],
    pub descriptors: &'static [ComponentDescriptorRegistryEntry],
}

#[doc(hidden)]
pub type SplitFuture = Pin<Box<dyn Future<Output = Result<Vec<SplitFragment>, String>>>>;

#[doc(hidden)]
pub struct SplitSite {
    pub component: &'static str,
    pub node: usize,
    pub name: &'static str,
    pub request: fn() -> SplitFuture,
}

/// Transport operations emitted only for cartridges that use split delivery.
/// Each mounted occurrence owns a separate lease, even for concurrent calls
/// to a shared generated Rust function.
#[doc(hidden)]
pub struct SplitTransport {
    pub retain: fn(&str),
    pub release: fn(&str),
    pub progress: fn(&str) -> LoaderDownload,
    pub retryable: fn(&str) -> bool,
}

#[doc(hidden)]
pub struct SplitProgram {
    manifest: RefCell<PaxManifest>,
    installed: RefCell<BTreeMap<usize, &'static [ComponentDescriptorRegistryEntry]>>,
    sites: &'static [SplitSite],
    transport: SplitTransport,
    build: fn(Rc<Self>) -> Box<dyn DefinitionToInstanceTraverser>,
}

impl SplitProgram {
    pub fn new(
        manifest: PaxManifest,
        sites: &'static [SplitSite],
        transport: SplitTransport,
        build: fn(Rc<Self>) -> Box<dyn DefinitionToInstanceTraverser>,
    ) -> Rc<Self> {
        Rc::new(Self {
            manifest: RefCell::new(manifest),
            installed: Default::default(),
            sites,
            transport,
            build,
        })
    }

    pub fn manifest(&self) -> Ref<'_, PaxManifest> {
        self.manifest.borrow()
    }

    pub fn descriptor(&self, ty: &TypeId) -> Option<&'static ErasedComponentDescriptor> {
        self.installed
            .borrow()
            .values()
            .find_map(|entries| resolve_component_descriptor(entries, ty))
    }

    pub(super) fn boundary(
        self: &Rc<Self>,
        component: &TypeId,
        node: &TemplateNodeId,
    ) -> Option<Rc<SplitBody>> {
        let site = self.sites.iter().find(|s| {
            s.node == node.as_usize() && s.component == component.get_unique_identifier()
        })?;
        Some(Rc::new(SplitBody {
            program: self.clone(),
            site,
            component: component.clone(),
            node: node.clone(),
        }))
    }

    fn install(&self, parts: Vec<SplitFragment>) -> Result<(), String> {
        for part in parts {
            if self.installed.borrow().contains_key(&part.id) {
                continue;
            }
            let fragment =
                pax_manifest::binary::from_slice(part.bytes).map_err(|e| e.to_string())?;
            let mut manifest = self.manifest.borrow_mut();
            manifest.components.extend(fragment.components);
            manifest.type_table.extend(fragment.type_table);
            self.installed
                .borrow_mut()
                .insert(part.id, part.descriptors);
        }
        Ok(())
    }
}

pub(crate) struct SplitBody {
    program: Rc<SplitProgram>,
    site: &'static SplitSite,
    component: TypeId,
    node: TemplateNodeId,
}

impl SplitBody {
    fn children(&self) -> Vec<InstanceNodePtr> {
        // A temporary traversal owns its own immutable template caches.
        // Keeping that cache on the program would retain its nested bodies.
        let traversal = (self.program.build)(self.program.clone());
        traversal.build_selected_children(&self.component, &self.node, Some(false))
    }

    pub(crate) fn request(self: &Rc<Self>) -> PendingSplit {
        (self.program.transport.retain)(self.site.name);
        PendingSplit {
            body: self.clone(),
            future: (self.site.request)(),
        }
    }
}

pub(crate) struct PendingSplit {
    body: Rc<SplitBody>,
    future: SplitFuture,
}

impl Drop for PendingSplit {
    fn drop(&mut self) {
        (self.body.program.transport.release)(self.body.site.name);
    }
}

impl PendingSplit {
    pub(crate) fn failure_template(&self) -> InstanceNodePtr {
        let program = &self.body.program;
        let mut traversal = (program.build)(program.clone());
        traversal.get_component(&TypeId::build_singleton(TypeId::SPLIT_FAILURE, None))
    }

    pub(crate) fn progress(&self) -> LoaderDownload {
        (self.body.program.transport.progress)(self.body.site.name)
    }

    pub(crate) fn retryable(&self) -> bool {
        (self.body.program.transport.retryable)(self.body.site.name)
    }

    pub(crate) fn poll(&mut self, base: &BaseInstance) -> Poll<Result<(), String>> {
        // The preparation queue revisits a blocked request on the next
        // grant. A network callback never mounts a stale or cancelled view.
        let mut cx = Context::from_waker(Waker::noop());
        let parts = std::task::ready!(self.future.as_mut().poll(&mut cx))?;
        self.body.program.install(parts)?;
        if base.get_instance_children().borrow().is_empty() {
            *base.get_instance_children().borrow_mut() = self.body.children();
        }
        Poll::Ready(Ok(()))
    }
}
