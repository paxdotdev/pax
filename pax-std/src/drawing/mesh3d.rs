use super::mesh_paint::MeshPaint;
use pax_engine::{
    api::{Color, Fill, Layer, LocalProperty, Material, Property, RenderContext},
    pax,
};
use pax_runtime::{
    api as pax_runtime_api, mesh_assets::MeshAsset, BaseInstance, ExpandedNode, InstanceFlags,
    InstanceNode, InstantiationArgs, RuntimeContext,
};
use pax_runtime_api::{
    math::{Generic, Transform3, Vector3},
    mesh3::PosedMesh,
    use_RefCell, HitShape,
};
use std::{
    collections::HashMap,
    rc::{Rc, Weak},
};
use_RefCell!();

/// A static opaque triangle mesh loaded from a packaged glTF 2.0 binary.
/// The transformed geometry is centered at local Z=0 and fitted uniformly
/// inside width and height. The Pax color and material apply to its surfaces.
/// Requires the 3D feature and GPU rendering. See the 2D & 3D guide for supported files.
#[pax]
#[custom(Default)]
#[engine_import_path("pax_engine")]
#[primitive("pax_std::drawing::mesh3d::Mesh3DInstance")]
pub struct Mesh3D {
    /// Application-relative GLB path such as `assets/models/ring.glb`. May be bound.
    pub source: Property<String>,
    /// Opaque surface color, white by default.
    pub color: Property<Color>,
    /// Surface response to Pax lights, unlit by default.
    pub material: Property<Material>,
}
impl Default for Mesh3D {
    fn default() -> Self {
        Self {
            source: Property::new(String::new()),
            color: Property::new(Color::WHITE),
            material: Property::new(Material::default()),
        }
    }
}
type Matrix = Transform3<Generic>;
#[derive(Default)]
struct Mounted {
    context: Weak<RuntimeContext>,
    source: String,
    asset: Option<Rc<MeshAsset>>,
    pose: Option<Rc<PosedMesh>>,
}
impl Mounted {
    fn sync_source(&mut self, node: &ExpandedNode, ctx: &RuntimeContext) {
        let changed = node.with_properties_unwrapped(|p: &mut Mesh3D| {
            p.source
                .local()
                .read(|path| (path != &self.source).then(|| path.clone()))
        });
        let Some(source) = changed else { return };
        self.release(node, ctx);
        self.source = source;
        if self.source.is_empty() {
            return;
        }
        if !(cfg!(any(
            target_arch = "wasm32",
            target_os = "macos",
            target_os = "ios"
        )) && ctx.globals().renderer_is_gpu)
        {
            static WARN: std::sync::Once = std::sync::Once::new();
            WARN.call_once(|| log::warn!("Mesh3D requires the Web or Apple GPU renderer"));
            return;
        }
        match ctx.acquire_mesh_asset(&self.source, node.id.to_u32()) {
            Ok(asset) => self.asset = Some(asset),
            Err(e) => log::warn!("Mesh3D {}: {e}", self.source),
        }
    }
    fn release(&mut self, node: &ExpandedNode, ctx: &RuntimeContext) {
        self.pose = None;
        if let Some(asset) = self.asset.take() {
            ctx.release_mesh_asset(&asset, node.id.to_u32());
        }
    }
}
pub struct Mesh3DInstance {
    base: BaseInstance,
    mounted: RefCell<HashMap<u32, Mounted>>,
    paint: MeshPaint,
}
fn opaque_color(node: &ExpandedNode) -> Option<Color> {
    let c = node.with_properties_unwrapped(|p: &mut Mesh3D| p.color.local().get());
    (c.to_rgba_0_1()[3] == 1. && node.permits_opaque_mesh_content()).then_some(c)
}
impl InstanceNode for Mesh3DInstance {
    fn instantiate(args: InstantiationArgs) -> Rc<Self> {
        Rc::new(Self {
            base: BaseInstance::with_authored_children(
                args,
                InstanceFlags {
                    invisible_to_slot: false,
                    invisible_to_raycasting: false,
                    layer: Layer::Canvas,
                    is_component: false,
                    is_slot: false,
                },
            ),
            mounted: Default::default(),
            paint: Default::default(),
        })
    }
    fn base(&self) -> &BaseInstance {
        &self.base
    }
    fn resolve_debug(
        &self,
        f: &mut std::fmt::Formatter,
        _: Option<&ExpandedNode>,
    ) -> std::fmt::Result {
        f.debug_struct("Mesh3D").finish()
    }
    fn may_supply_clip(&self) -> bool {
        false
    }
    fn supports_retained_motion(&self) -> bool {
        true
    }
    fn canvas_geometry_is_local(&self) -> bool {
        true
    }
    fn supports_alpha_source_render(&self) -> bool {
        true
    }
    fn occlusion_is_mesh_silhouette(&self) -> bool {
        true
    }
    fn handle_mount(self: Rc<Self>, node: &Rc<ExpandedNode>, ctx: &Rc<RuntimeContext>) {
        let mut state = Mounted {
            context: Rc::downgrade(ctx),
            ..Default::default()
        };
        state.sync_source(node, ctx);
        self.mounted.borrow_mut().insert(node.id.to_u32(), state);
        let (source, color, material) = node.with_properties_unwrapped(|p: &mut Mesh3D| {
            (p.source.local(), p.color.local(), p.material.clone())
        });
        let appearance = crate::common::watch_appearance(
            node,
            ctx,
            LocalProperty::new(vec![Fill {
                material,
                ..Default::default()
            }]),
            LocalProperty::new(Vec::new()),
        );
        let mut deps = node.canvas_placement_dependencies();
        deps.extend([
            source.untyped(),
            color.untyped(),
            appearance.untyped(),
            node.opaque_mesh_content_allowed().untyped(),
            node.computed_opacity.untyped(),
            node.computed_opacity_scopes.untyped(),
        ]);
        let weak = Rc::downgrade(node);
        let ctx = ctx.clone();
        node.changed_listener.replace_with(LocalProperty::computed(
            move || {
                let Some(n) = weak.upgrade() else { return };
                appearance.get();
                if let Some(state) = self.mounted.borrow_mut().get_mut(&n.id.to_u32()) {
                    state.sync_source(&n, &ctx);
                }
                ctx.mark_canvas_node_dirty(n.id);
                ctx.mark_node_occlusion_dirty(n.id.to_u32());
                ctx.mark_node_input_dirty(n.id.to_u32());
                ctx.set_canvas_dirty(n.occlusion.get().render_layer_id);
            },
            &deps,
        ));
    }
    fn handle_unmount(&self, node: &Rc<ExpandedNode>, ctx: &Rc<RuntimeContext>) {
        if let Some(mut s) = self.mounted.borrow_mut().remove(&node.id.to_u32()) {
            s.release(node, ctx);
        }
        self.paint.remove(node.id.to_u32());
    }
    fn resolve_opaque_mesh(&self, node: &ExpandedNode) -> Option<Rc<PosedMesh>> {
        let mut mounted = self.mounted.borrow_mut();
        let state = mounted.get_mut(&node.id.to_u32())?;
        let ctx = state.context.upgrade()?;
        // A pick may arrive between a source write and the following paint.
        state.sync_source(node, &ctx);
        opaque_color(node)?;
        let mesh = state.asset.as_ref()?.mesh()?;
        let geometry = node.spatial_geometry().get();
        let (w, h) = geometry.bounds;
        let [[x0, x1], [y0, y1], [z0, z1]] = mesh.local_bounds();
        if !(w > 0. && h > 0.) {
            return None;
        }
        let scale = (w / (x1 - x0)).min(h / (y1 - y0));
        if !scale.is_finite() || scale <= 0. {
            return None;
        }
        let origin = Vector3::new(
            (w - scale * (x0 + x1)) / 2.,
            (h - scale * (y0 + y1)) / 2.,
            -scale * (z0 + z1) / 2.,
        );
        let local = Matrix::translate(origin) * Matrix::scale(Vector3::new(scale, scale, scale));
        let world = (Matrix::new(geometry.world_transform().coeffs()) * local).coeffs();
        if let Some(pose) = &state.pose {
            if pose.transform == world {
                return Some(pose.clone());
            }
        }
        state.pose = mesh.posed(world);
        state.pose.clone()
    }
    fn resolve_coverage_path(&self, node: &ExpandedNode) -> Option<kurbo::BezPath> {
        self.resolve_opaque_mesh(node)
            .and_then(|s| node.project_convex_mesh(&s))
            .map(|s| s.coverage_path().as_ref().clone())
    }
    fn resolve_coverage_opacity(&self, node: &ExpandedNode) -> f64 {
        if self.resolve_opaque_mesh(node).is_some() {
            node.computed_opacity.get().clamp(0., 1.)
        } else {
            0.
        }
    }
    fn prepare_hit_shape(&self, node: &ExpandedNode) -> HitShape {
        self.resolve_opaque_mesh(node)
            .map(HitShape::Mesh)
            .unwrap_or(HitShape::Empty)
    }
    fn render(&self, node: &ExpandedNode, ctx: &Rc<RuntimeContext>, rc: &mut dyn RenderContext) {
        self.paint.render(
            node,
            ctx,
            rc,
            || opaque_color(node),
            || {
                node.with_properties_unwrapped(|p: &mut Mesh3D| {
                    p.material.local().get().resolve_in_graph()
                })
            },
            || {
                static WARN: std::sync::Once = std::sync::Once::new();
                if ctx.globals().renderer_is_gpu {
                    WARN.call_once(|| log::warn!("Mesh3D requires an opaque color and hard clips"));
                }
            },
        );
    }
}
