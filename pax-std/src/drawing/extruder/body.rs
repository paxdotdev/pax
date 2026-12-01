use super::*;
use pax_runtime::{CommonPropertiesInit, PropertiesInit, PropertiesScopeInit};
use pax_runtime_api::{pax_value::ToFromPaxAny, ImplToFromPaxAny};

#[derive(Clone)]
struct Binding {
    body: Rc<RefCell<Rc<Body>>>,
    owner: Weak<ExpandedNode>,
}

impl ImplToFromPaxAny for Binding {}

/// Each body is an ordinary retained draw with its own material, projection,
/// native coverage and lifetime. The assembly owns the shared input target.
pub(super) struct ExtrudedBody {
    base: BaseInstance,
    paint: super::super::mesh_paint::MeshPaint,
}

impl ExtrudedBody {
    pub(super) fn new(body: Rc<RefCell<Rc<Body>>>, owner: Weak<ExpandedNode>) -> Rc<Self> {
        let binding = Binding { body, owner };
        Self::instantiate(InstantiationArgs {
            prototypical_common_properties: CommonPropertiesInit::Default,
            prototypical_properties: PropertiesInit::Factory(Box::new(move |_, node| {
                node.is_none()
                    .then(|| Rc::new(RefCell::new(binding.clone().to_pax_any())))
            })),
            properties_scope: PropertiesScopeInit::None,
            component_camera: None,
            component_template: None,
            component_settings: None,
            handler_registry: None,
            children: None,
            template_node_identifier: None,
            template_node_type_id: None,
            template_node_selector_info: None,
            transition_config: Default::default(),
        })
    }

    fn body(&self, node: &ExpandedNode) -> Option<(Rc<Body>, Rc<ExpandedNode>)> {
        node.with_properties_unwrapped(|binding: &mut Binding| {
            Some((binding.body.borrow().clone(), binding.owner.upgrade()?))
        })
    }
}

impl InstanceNode for ExtrudedBody {
    fn instantiate(args: InstantiationArgs) -> Rc<Self> {
        Rc::new(Self {
            base: BaseInstance::with_authored_children(
                args,
                InstanceFlags {
                    layer: Layer::Canvas,
                    invisible_to_slot: true,
                    invisible_to_raycasting: true,
                    is_component: false,
                    is_slot: false,
                },
            ),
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
        f.write_str("ExtrudedBody")
    }
    fn occlusion_is_mesh_silhouette(&self) -> bool {
        true
    }
    fn may_supply_clip(&self) -> bool {
        false
    }
    fn canvas_geometry_is_local(&self) -> bool {
        true
    }
    fn supports_retained_motion(&self) -> bool {
        true
    }
    fn supports_alpha_source_render(&self) -> bool {
        true
    }

    fn handle_mount(self: Rc<Self>, node: &Rc<ExpandedNode>, ctx: &Rc<RuntimeContext>) {
        let mut deps = node.canvas_placement_dependencies();
        deps.extend([
            node.computed_opacity.untyped(),
            node.computed_opacity_scopes.untyped(),
        ]);
        let weak = Rc::downgrade(node);
        let ctx = ctx.clone();
        node.changed_listener.replace_with(LocalProperty::computed(
            move || {
                if let Some(node) = weak.upgrade() {
                    ctx.mark_canvas_node_dirty(node.id);
                    ctx.mark_node_occlusion_dirty(node.id.to_u32());
                    ctx.set_canvas_dirty(node.occlusion.get().render_layer_id);
                }
            },
            &deps,
        ));
    }
    fn handle_unmount(&self, node: &Rc<ExpandedNode>, _: &Rc<RuntimeContext>) {
        self.paint.remove(node.id.to_u32());
    }
    fn resolve_opaque_mesh(&self, node: &ExpandedNode) -> Option<Rc<PosedMesh>> {
        let (body, owner) = self.body(node)?;
        body.posed(&owner)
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
    fn prepare_hit_shape(&self, _: &ExpandedNode) -> pax_runtime_api::HitShape {
        pax_runtime_api::HitShape::Empty
    }
    fn render(&self, node: &ExpandedNode, ctx: &Rc<RuntimeContext>, rc: &mut dyn RenderContext) {
        let Some((body, _)) = self.body(node) else {
            return;
        };
        self.paint.render(
            node,
            ctx,
            rc,
            || Some(body.section.color.clone()),
            || body.section.material.clone(),
            || {},
        );
    }
}
