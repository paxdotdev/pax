//! Per-application residency and in-flight requests for shared, packaged mesh assets.
use crate::{ExpandedNodeIdentifier, RuntimeContext};
use pax_message::NativeMessage;
use pax_runtime_api::mesh3::{glb::decode_glb, TriangleMesh};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// A shared mesh revision. Pending and failed reads have no geometry.
pub struct MeshAsset {
    path: String,
    pending_request: Cell<Option<u32>>,
    users: RefCell<HashSet<u32>>,
    geometry: OnceCell<Rc<TriangleMesh>>,
}
impl MeshAsset {
    /// Returns geometry once the host read and validation have succeeded.
    pub fn mesh(&self) -> Option<&Rc<TriangleMesh>> {
        self.geometry.get()
    }
}
#[derive(Default)]
pub(crate) struct MeshAssets {
    next: Cell<u32>,
    paths: RefCell<HashMap<String, Rc<MeshAsset>>>,
    pending: RefCell<HashMap<u32, Rc<MeshAsset>>>,
}
impl RuntimeContext {
    /// Shares a packaged GLB read and decode across all currently mounted users.
    pub fn acquire_mesh_asset(&self, path: &str, node: u32) -> Result<Rc<MeshAsset>, &'static str> {
        let relative = path
            .strip_prefix("assets/")
            .ok_or("expected an assets/ path")?;
        if !relative.to_ascii_lowercase().ends_with(".glb")
            || relative.contains(['\\', ':', '?', '#'])
            || relative.chars().any(char::is_control)
            || relative.split('/').any(|p| matches!(p, "" | "." | ".."))
        {
            return Err("expected a relative .glb file inside assets/");
        }
        let cache = &self.mesh_assets;
        let asset = cache.paths.borrow().get(path).cloned().unwrap_or_else(|| {
            Rc::new(MeshAsset {
                path: path.to_owned(),
                pending_request: Cell::new(None),
                users: RefCell::default(),
                geometry: OnceCell::new(),
            })
        });
        // A new subscriber retries a failed read for everyone still using the
        // path. Drawing or picking an empty node never starts a retry loop.
        if asset.pending_request.get().is_none() && asset.geometry.get().is_none() {
            let request = cache
                .next
                .get()
                .checked_add(1)
                .ok_or("mesh request IDs exhausted")?;
            cache.next.set(request);
            asset.pending_request.set(Some(request));
            cache
                .paths
                .borrow_mut()
                .insert(path.to_owned(), asset.clone());
            cache.pending.borrow_mut().insert(request, asset.clone());
            self.enqueue_native_message(NativeMessage::MeshLoad {
                request,
                path: path.to_owned(),
            });
        }
        asset.users.borrow_mut().insert(node);
        Ok(asset)
    }

    /// Retires a node's subscription, cancelling an unfinished read when its last user leaves.
    pub fn release_mesh_asset(&self, asset: &Rc<MeshAsset>, node: u32) {
        let mut users = asset.users.borrow_mut();
        if !users.remove(&node) || !users.is_empty() {
            return;
        }
        self.mesh_assets.paths.borrow_mut().remove(&asset.path);
        if let Some(request) = asset.pending_request.take() {
            self.mesh_assets.pending.borrow_mut().remove(&request);
            self.enqueue_native_message(NativeMessage::MeshCancel(request));
        }
    }
}
impl MeshAssets {
    pub(super) fn finish(
        &self,
        ctx: &RuntimeContext,
        request: u32,
        data: &[u8],
        error: Option<&str>,
    ) {
        let Some(asset) = self.pending.borrow_mut().remove(&request) else {
            return;
        };
        let result = match error {
            Some(e) => Err(e.to_owned()),
            None => decode_glb(data),
        };
        asset.pending_request.set(None);
        match result {
            Ok(mesh) => {
                let _ = asset.geometry.set(mesh);
            }
            Err(error) => log::warn!("Mesh3D {}: {error}", asset.path),
        }
        for &id in asset.users.borrow().iter() {
            if let Some(node) = ctx.get_expanded_node_by_eid(ExpandedNodeIdentifier(id)) {
                ctx.mark_canvas_node_dirty(node.id);
                ctx.mark_node_input_dirty(id);
                ctx.mark_node_occlusion_dirty(id);
                ctx.set_canvas_dirty(node.occlusion.get().render_layer_id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pax_runtime_api::{Platform, OS};

    fn context() -> Rc<RuntimeContext> {
        crate::test_support::empty_engine(
            (200., 100.),
            Platform::Web,
            OS::Unknown,
            Box::new(|| 0),
            Default::default(),
        )
        .runtime_context
        .clone()
    }

    #[test]
    fn sharing_cancel_and_late_completion_are_scoped_to_the_current_read() {
        let ctx = context();
        let path = "assets/models/shared.glb";
        let a = ctx.acquire_mesh_asset(path, 10).unwrap();
        let b = ctx.acquire_mesh_asset(path, 11).unwrap();
        assert!(Rc::ptr_eq(&a, &b));
        let initial_request = a.pending_request.get().unwrap();
        assert!(matches!(ctx.take_native_messages().as_slice(),
            [NativeMessage::MeshLoad { request, path: loaded }] if *request == initial_request && loaded == path));
        ctx.release_mesh_asset(&a, 10);
        assert!(ctx.take_native_messages().is_empty());
        ctx.release_mesh_asset(&b, 11);
        assert!(
            matches!(ctx.take_native_messages().as_slice(), [NativeMessage::MeshCancel(id)] if *id == initial_request)
        );
        let next = ctx.acquire_mesh_asset(path, 11).unwrap();
        assert_ne!(next.pending_request.get(), Some(initial_request));
        ctx.finish_mesh_load(initial_request, &[], Some("stale"));
        assert!(a.mesh().is_none());
        assert!(next.mesh().is_none());
        assert_eq!(ctx.mesh_assets.pending.borrow().len(), 1);
    }

    #[test]
    fn retry_keeps_all_subscribers_and_ignores_the_previous_completion() {
        let ctx = context();
        let path = "assets/one.glb";
        let old = ctx.acquire_mesh_asset(path, 1).unwrap();
        let first = old.pending_request.get().unwrap();
        ctx.finish_mesh_load(first, &[], Some("missing file"));
        assert!(old.mesh().is_none() && old.pending_request.get().is_none());
        let next = ctx.acquire_mesh_asset(path, 2).unwrap();
        assert!(Rc::ptr_eq(&old, &next));
        let retry = next.pending_request.get().unwrap();
        assert_ne!(retry, first);
        ctx.finish_mesh_load(first, &[], None);
        assert_eq!(next.pending_request.get(), Some(retry));
        ctx.release_mesh_asset(&old, 1);
        assert!(Rc::ptr_eq(&next, &ctx.acquire_mesh_asset(path, 3).unwrap()));
        assert_eq!(ctx.mesh_assets.pending.borrow().len(), 1);
    }

    #[test]
    fn paths_are_packaged_files_and_never_resolved_relative_to_the_host_filesystem() {
        let ctx = context();
        for path in [
            "",
            "/assets/a.glb",
            "assets/../a.glb",
            "assets/a//b.glb",
            "assets/./b.glb",
            "assets/a.glb?x",
            "assets/external.gltf",
            "https://example.test/a.glb",
        ] {
            assert!(ctx.acquire_mesh_asset(path, 0).is_err(), "{path}");
        }
        assert!(ctx.take_native_messages().is_empty());
        assert!(ctx
            .acquire_mesh_asset("assets/Model studies/épreuve.GLB", 0)
            .is_ok());
    }
}
