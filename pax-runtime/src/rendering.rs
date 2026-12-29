use std::collections::{BTreeMap, HashMap};

use std::iter;
use std::rc::Rc;
use_RefCell!();
use crate::api::{CommonProperties, RenderContext, SceneAmbientLight, SceneLight};
use pax_manifest::cartridge_generation::ComponentTransitionConfig;
use pax_manifest::{
    SettingsBlockElement, TemplateNodeSelectorInfo, TypeId, UniqueTemplateNodeIdentifier,
};
use pax_message::NativeInterrupt;
use pax_runtime_api::pax_value::PaxAny;
use pax_runtime_api::{borrow, use_RefCell, Variable};

use crate::api::{Layer, Scroll};

use crate::{
    bind_common_properties_from_columns, create_new_common_properties,
    create_new_common_properties_from_columns, property_columns_from_defined_properties,
    CommonPropertiesBindMode, ErasedComponentDescriptor, ExpandedNode, HandlerRegistry,
    ReceivedChildrenSource, RuntimeContext, RuntimePropertiesStackFrame, TemplatePropertyPlan,
};
use pax_manifest::ValueDefinition;

/// Type aliases to make it easier to work with nested Rcs and
/// RefCells for instance nodes.
pub type InstanceNodePtr = Rc<dyn InstanceNode>;
pub type InstanceNodePtrList = RefCell<Vec<InstanceNodePtr>>;
pub type CommonPropertiesFactory = Box<
    dyn Fn(
        Rc<RuntimePropertiesStackFrame>,
        Option<Rc<ExpandedNode>>,
    ) -> Option<Rc<RefCell<CommonProperties>>>,
>;
pub type PropertiesFactory = Box<
    dyn Fn(
        Rc<RuntimePropertiesStackFrame>,
        Option<Rc<ExpandedNode>>,
    ) -> Option<Rc<RefCell<PaxAny>>>,
>;
pub type PropertiesScopeFactory = Box<dyn Fn(Rc<RefCell<PaxAny>>) -> HashMap<String, Variable>>;

/// Structured initialization for node-local common properties.
pub enum CommonPropertiesInit {
    Default,
    Inline {
        defined_properties: BTreeMap<String, ValueDefinition>,
    },
    Template(Rc<TemplatePropertyPlan>),
    Factory(CommonPropertiesFactory),
}

impl CommonPropertiesInit {
    fn requires_pre_node_binding(&self) -> bool {
        match self {
            Self::Factory(_) => true,
            Self::Inline { defined_properties } => defined_properties
                .values()
                .any(crate::value_uses_local_property_scope),
            Self::Template(plan) => plan.requires_pre_node_binding,
            Self::Default => false,
        }
    }

    /// Allocate stable slots without binding structured template expressions.
    /// Legacy factories retain their existing pre-node callback contract.
    pub(crate) fn allocate(
        &self,
        stack: Rc<RuntimePropertiesStackFrame>,
    ) -> Rc<RefCell<CommonProperties>> {
        match self {
            Self::Factory(factory) => {
                factory(stack, None).expect("common properties factory must allocate properties")
            }
            _ => Rc::new(RefCell::new(CommonProperties::default())),
        }
    }

    pub fn materialize(
        &self,
        stack_frame: Rc<RuntimePropertiesStackFrame>,
        expanded_node: Option<Rc<ExpandedNode>>,
    ) -> Option<Rc<RefCell<CommonProperties>>> {
        self.materialize_with_mode(
            stack_frame,
            expanded_node,
            CommonPropertiesBindMode::Existing,
        )
    }

    fn materialize_with_mode(
        &self,
        stack_frame: Rc<RuntimePropertiesStackFrame>,
        expanded_node: Option<Rc<ExpandedNode>>,
        mode: CommonPropertiesBindMode,
    ) -> Option<Rc<RefCell<CommonProperties>>> {
        match self {
            CommonPropertiesInit::Default => expanded_node
                .is_none()
                .then(|| Rc::new(RefCell::new(CommonProperties::default()))),
            CommonPropertiesInit::Inline { defined_properties } => {
                if let Some(expanded_node) = expanded_node {
                    bind_common_properties_from_columns(
                        &expanded_node,
                        &property_columns_from_defined_properties(defined_properties),
                        &stack_frame,
                        mode,
                    );
                    None
                } else {
                    Some(create_new_common_properties(
                        defined_properties,
                        &stack_frame,
                    ))
                }
            }
            CommonPropertiesInit::Template(plan) => {
                let columns = plan.resolve(expanded_node.as_ref());
                if let Some(node) = expanded_node {
                    bind_common_properties_from_columns(&node, &columns, &stack_frame, mode);
                    None
                } else {
                    Some(create_new_common_properties_from_columns(
                        &columns,
                        &stack_frame,
                    ))
                }
            }
            CommonPropertiesInit::Factory(factory) => factory(stack_frame, expanded_node),
        }
    }
}

/// Structured initialization for node-local typed properties.
pub enum PropertiesInit {
    #[cfg(feature = "designtime")]
    AdoptedRoot {
        properties: Rc<RefCell<PaxAny>>,
        bindings: Box<Self>,
        declarations: std::collections::BTreeMap<String, (Vec<u8>, Rc<dyn Fn()>)>,
    },
    DescriptorDefault(&'static ErasedComponentDescriptor),
    DescriptorInline {
        descriptor: &'static ErasedComponentDescriptor,
        defined_properties: BTreeMap<String, ValueDefinition>,
    },
    Template {
        descriptor: &'static ErasedComponentDescriptor,
        plan: Rc<TemplatePropertyPlan>,
    },
    /// Compiler-owned structural inputs (if/repeat/slot/router). Allocate stable
    /// defaults before binding expressions. Imported settings affect common
    /// properties only; explicit template reloads still rebind these inputs.
    ControlFlow {
        allocate: fn() -> PaxAny,
        bind: Box<dyn Fn(Rc<RuntimePropertiesStackFrame>, &Rc<ExpandedNode>)>,
    },
    Factory(PropertiesFactory),
}

impl PropertiesInit {
    /// Use an already constructed root while preserving its settings bindings.
    /// The allocation is shared directly; no descriptor default or value
    /// conversion may replace its property identities or Rust dependencies.
    pub fn adopt(self, properties: Rc<RefCell<PaxAny>>) -> Self {
        self.adopt_for_mount(properties, None)
    }

    pub(crate) fn adopt_for_mount(
        self,
        properties: Rc<RefCell<PaxAny>>,
        prior_root: Option<&Self>,
    ) -> Self {
        #[cfg(feature = "designtime")]
        {
            use std::collections::BTreeMap;
            let mut bindings = self;
            let mut previous = match prior_root {
                Some(Self::AdoptedRoot { declarations, .. }) => declarations.clone(),
                _ => BTreeMap::new(),
            };
            let mut declarations = BTreeMap::new();
            if let Self::Template { descriptor, plan } = &mut bindings {
                let scope = std::cell::OnceCell::new();
                let mut unchanged = std::collections::BTreeSet::new();
                for declaration in &plan.defaults {
                    let signature = serde_json::to_vec(&declaration.value)
                        .expect("serializable component default");
                    let restore = if let Some((old, restore)) = previous.remove(&declaration.name) {
                        if old == signature {
                            unchanged.insert(declaration.name.clone());
                        }
                        restore
                    } else {
                        let scope = scope.get_or_init(|| (descriptor.build_property_scope)(
                            descriptor.typed_descriptor, &properties.borrow(),
                        ));
                        scope[&declaration.name].save_binding()
                    };
                    declarations.insert(declaration.name.clone(), (signature, restore));
                }
                if !unchanged.is_empty() {
                    // Only a reload filters the plan. Its traverser has just
                    // constructed a private plan for this mount.
                    Rc::get_mut(plan).expect("fresh root reload plan").defaults
                        .retain(|d| !unchanged.contains(&d.name));
                }
            }
            for (_, restore) in previous.into_values() {
                restore();
            }
            Self::AdoptedRoot {
                properties,
                bindings: Box::new(bindings),
                declarations,
            }
        }
        #[cfg(not(feature = "designtime"))]
        let _ = prior_root;
        #[cfg(not(feature = "designtime"))]
        Self::Factory(Box::new(move |stack, node| {
            if node.is_none() {
                Some(properties.clone())
            } else {
                self.materialize(stack, node)
            }
        }))
    }

    fn requires_pre_node_binding(&self) -> bool {
        match self {
            Self::Factory(_) => true,
            #[cfg(feature = "designtime")]
            Self::AdoptedRoot { .. } => true,
            Self::DescriptorInline {
                defined_properties, ..
            } => defined_properties
                .values()
                .any(crate::value_uses_local_property_scope),
            Self::Template { plan, .. } => plan.requires_pre_node_binding,
            Self::DescriptorDefault(_) | Self::ControlFlow { .. } => false,
        }
    }

    /// Allocate the component's own defaults once before node-local binding.
    pub(crate) fn allocate(&self, stack: Rc<RuntimePropertiesStackFrame>) -> Rc<RefCell<PaxAny>> {
        match self {
            #[cfg(feature = "designtime")]
            Self::AdoptedRoot { properties, .. } => properties.clone(),
            Self::DescriptorDefault(descriptor)
            | Self::DescriptorInline { descriptor, .. }
            | Self::Template { descriptor, .. } => {
                Rc::new(RefCell::new((descriptor.create_properties)()))
            }
            Self::Factory(factory) => {
                factory(stack, None).expect("properties factory must allocate properties")
            }
            Self::ControlFlow { allocate, .. } => Rc::new(RefCell::new(allocate())),
        }
    }

    pub fn materialize(
        &self,
        stack_frame: Rc<RuntimePropertiesStackFrame>,
        expanded_node: Option<Rc<ExpandedNode>>,
    ) -> Option<Rc<RefCell<PaxAny>>> {
        match self {
            #[cfg(feature = "designtime")]
            Self::AdoptedRoot {
                properties,
                bindings,
                ..
            } => {
                if expanded_node.is_none() {
                    Some(properties.clone())
                } else {
                    bindings.materialize(stack_frame, expanded_node)
                }
            }
            PropertiesInit::DescriptorDefault(descriptor) => expanded_node
                .is_none()
                .then(|| Rc::new(RefCell::new((descriptor.create_properties)()))),
            PropertiesInit::DescriptorInline {
                descriptor,
                defined_properties,
            } => {
                if let Some(expanded_node) = expanded_node {
                    let outer_ref = expanded_node.properties.borrow();
                    let rc = Rc::clone(&outer_ref);
                    let mut inner_ref = (*rc).borrow_mut();
                    (descriptor.apply_defined_properties)(
                        descriptor.typed_descriptor,
                        &mut inner_ref,
                        &property_columns_from_defined_properties(defined_properties),
                        &stack_frame,
                        Some(&expanded_node),
                    );
                    None
                } else {
                    let mut properties = (descriptor.create_properties)();
                    (descriptor.apply_defined_properties)(
                        descriptor.typed_descriptor,
                        &mut properties,
                        &property_columns_from_defined_properties(defined_properties),
                        &stack_frame,
                        None,
                    );
                    Some(Rc::new(RefCell::new(properties)))
                }
            }
            PropertiesInit::Template { descriptor, plan } => {
                let columns = plan.resolve(expanded_node.as_ref());
                if let Some(node) = expanded_node {
                    let properties = Rc::clone(&node.properties.borrow());
                    plan.bind_component(
                        descriptor,
                        &mut properties.borrow_mut(),
                        &columns,
                        None,
                        &stack_frame,
                        Some(&node),
                    );
                    None
                } else {
                    let mut properties = (descriptor.create_properties)();
                    plan.bind_component(
                        descriptor,
                        &mut properties,
                        &columns,
                        None,
                        &stack_frame,
                        None,
                    );
                    Some(Rc::new(RefCell::new(properties)))
                }
            }
            PropertiesInit::Factory(factory) => factory(stack_frame, expanded_node),
            PropertiesInit::ControlFlow { allocate, bind } => {
                if let Some(node) = expanded_node {
                    bind(stack_frame, &node);
                    None
                } else {
                    Some(Rc::new(RefCell::new(allocate())))
                }
            }
        }
    }
}

/// How an expanded node should expose component-local symbols into scope.
pub enum PropertiesScopeInit {
    None,
    Descriptor(&'static ErasedComponentDescriptor),
    Factory(PropertiesScopeFactory),
}

impl PropertiesScopeInit {
    pub fn build(&self, properties: Rc<RefCell<PaxAny>>) -> HashMap<String, Variable> {
        match self {
            PropertiesScopeInit::None => HashMap::new(),
            PropertiesScopeInit::Descriptor(descriptor) => {
                let props_ref = borrow!(properties.as_ref());
                (descriptor.build_property_scope)(descriptor.typed_descriptor, &props_ref)
            }
            PropertiesScopeInit::Factory(factory) => factory(properties),
        }
    }
}

/// Construction payload used when compiler-generated code instantiates an `InstanceNode`.
pub struct InstantiationArgs {
    pub prototypical_common_properties: CommonPropertiesInit,
    pub prototypical_properties: PropertiesInit,
    pub handler_registry: Option<Rc<RefCell<HandlerRegistry>>>,
    pub children: Option<InstanceNodePtrList>,
    pub component_template: Option<InstanceNodePtrList>,
    pub component_settings: Option<Vec<SettingsBlockElement>>,
    pub component_camera: Option<pax_manifest::LiteralBlockDefinition>,

    pub template_node_identifier: Option<UniqueTemplateNodeIdentifier>,
    pub template_node_type_id: Option<TypeId>,
    pub template_node_selector_info: Option<TemplateNodeSelectorInfo>,
    pub transition_config: ComponentTransitionConfig,
    // Used by RuntimePropertyStackFrame to pull out struct's properties based on their names
    pub properties_scope: PropertiesScopeInit,
}

/// Lightweight clone of reusable base-node data for helper constructors.
pub struct ReusableInstanceNodeArgs {
    pub handler_registry: Option<Rc<RefCell<HandlerRegistry>>>,
    pub children: InstanceNodePtrList,
    pub template_node_identifier: Option<UniqueTemplateNodeIdentifier>,
    pub template_node_type_id: Option<TypeId>,
    pub template_node_selector_info: Option<TemplateNodeSelectorInfo>,
}

impl ReusableInstanceNodeArgs {
    /// Capture the reusable portions of a `BaseInstance`.
    pub fn new(base: &BaseInstance) -> Self {
        ReusableInstanceNodeArgs {
            handler_registry: base.handler_registry.clone(),
            children: {
                let mut children = base.instance_children.clone();
                if let Some(loader) = &base.loader {
                    children.get_mut().push(loader.clone());
                }
                children
            },
            template_node_identifier: base.template_node_identifier.clone(),
            template_node_type_id: base.template_node_type_id.clone(),
            template_node_selector_info: base.template_node_selector_info.clone(),
        }
    }
}

#[derive(Clone)]
/// Coarse runtime category for an instance node.
pub enum NodeType {
    Component,
    Primitive,
}

impl std::fmt::Debug for dyn InstanceNode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.resolve_debug(f, None)
    }
}

/// Central runtime representation of a properties-computable and renderable node.
/// `InstanceNode`s are conceptually stateless, and rely on [`ExpandedNode`]s for stateful representations.
///
/// An `InstanceNode` sits in between a `pax_compiler::TemplateNodeDefinition`, the
/// compile-time `definition` analogue to this `instance`, and [`ExpandedNode`].
///
/// One template node can back many [`ExpandedNode`]s through a `for` loop
/// or multiple calls to the same component. Generated programs can share
/// the component's internal definitions across those calls. Keep mutable
/// occurrence state on the expanded node or in its attached effects.
///
/// `InstanceNode`s are architecturally "type-aware" — they can perform type-specific operations e.g. on the state stored in [`ExpandedNode`], while
/// [`ExpandedNode`]s are "type-blind".  The latter store polymorphic data but cannot operate on it without the type-aware assistance of their linked `InstanceNode`.
///
/// (See `RepeatInstance::expand_node` where we visit a singular `InstanceNode` several times, producing multiple [`ExpandedNode`]s.)
pub trait InstanceNode {
    /// Begin an independent first presentation when attached to a live tree.
    fn defers_mount(&self) -> bool {
        false
    }

    /// Whether intrinsic layout measurement uses this node's explicit or measured
    /// bounds without unioning descendants. Flow containers that assign child
    /// positions must opt in so provisional placements cannot feed back into
    /// ancestor autosizing. Unresolved axes remain unavailable for measurement.
    fn layout_measurement_uses_bounds(&self) -> bool {
        false
    }

    /// Whether the requested axes have a valid extent at the current constraints.
    /// Deferred presentation and settled-layout diagnostics use this to reject
    /// provisional sizes and feedback from an earlier measurement.
    fn has_current_extent(
        &self,
        _node: &Rc<ExpandedNode>,
        _axes: crate::engine::startup::StartupAxes,
    ) -> bool {
        true
    }

    /// Ordered cells when exactly one requested axis follows an intrinsic flow.
    /// Containers return the same fixed allocations used by ordinary layout.
    fn measurement_flow(
        &self,
        _node: &ExpandedNode,
        _axes: crate::engine::startup::StartupAxes,
    ) -> Option<crate::engine::startup::plan::MeasurementFlow> {
        None
    }

    /// Describe dependencies required for initial presentation. The default
    /// traverses visible children and conservatively resolves exact extents.
    /// Override in the component, not in the scheduler; the hook must not mount
    /// nodes or run lifecycle callbacks. Detached sources can require complete
    /// resolution while content keeps the incoming visible-region requirement.
    fn plan_startup(
        &self,
        _node: &ExpandedNode,
        plan: &mut crate::engine::startup::StartupPlan<'_>,
    ) {
        plan.forward_children();
    }

    /// Resolve a userland subtree filter from ordinary reactive properties. Returning `Some`
    /// replaces the subtree's GPU presentation, preserving original native coverage/hit testing.
    /// Effect primitives must be `Layer::Canvas`, subscribe their inputs to canvas dirtification,
    /// and exclude shader-only properties from `property_requires_occlusion_recompute`.
    /// A shader primitive returns `Some` throughout its mounted lifetime; use an identity
    /// recipe (or an identity parameter value) to disable filtering.
    /// Available with the opt-in `shaders` Cargo feature.
    #[cfg(feature = "shaders")]
    fn shader_effect(&self, _node: &ExpandedNode) -> Option<pax_runtime_api::ShaderEffect> {
        None
    }
    /// Offer a rounded backdrop to the Web compositor with the `shaders` feature.
    /// A flat surface can belong to a viewport Overlay or a Scroller, with no
    /// intervening Frame, Mask or subtree filter.
    /// Use a layout-only primitive (`Layer::DontCare`) or pair it with a
    /// `Layer::Canvas` leaf's backdrop shader. The default mount hook binds
    /// typed properties and local size. Keep the recipe independent of position.
    /// Return `None` to retain normal rendering. No scene pixels cross the API.
    #[cfg(feature = "shaders")]
    fn compositor_effect(&self, _node: &ExpandedNode) -> Option<pax_runtime_api::CompositorEffect> {
        None
    }

    /// Whether ordinary render hooks are valid inside a detached vector alpha source.
    /// Native surfaces and cross-surface containers require separate capture support.
    fn supports_alpha_source_render(&self) -> bool {
        false
    }
    ///Retrieves the base instance, containing common functionality that all instances share
    fn base(&self) -> &BaseInstance;

    fn instantiate(args: InstantiationArgs) -> Rc<Self>
    where
        Self: Sized;

    fn resolve_debug(
        &self,
        f: &mut std::fmt::Formatter,
        expanded_node: Option<&ExpandedNode>,
    ) -> std::fmt::Result;

    /// Whether this instance has per-frame update work that cannot be driven entirely through
    /// reactive property effects.
    fn requires_non_reactive_update(&self, _expanded_node: &ExpandedNode) -> bool {
        false
    }

    /// Whether this primitive can contribute direct or ambient scene lighting.
    ///
    /// Lighting primitives must return `true` even while disabled. The runtime uses
    /// this stable capability at mount/replacement to register contributors without
    /// polling every scene node during rendering.
    fn has_scene_lighting(&self) -> bool {
        false
    }

    /// Returns a resolved light contribution for a primitive with `has_scene_lighting()`.
    /// Positions and directions use unprojected world axes, before scrolling. The
    /// runtime applies source/target scroll displacement and layer reachability;
    /// primitives must not pre-project positions into canvas or tile coordinates.
    fn resolve_scene_light(
        &self,
        _expanded_node: &ExpandedNode,
        _context: &RuntimeContext,
    ) -> Option<SceneLight> {
        None
    }

    /// Returns a resolved ambient contribution for a primitive with `has_scene_lighting()`.
    fn resolve_scene_ambient_light(
        &self,
        _expanded_node: &ExpandedNode,
        _context: &RuntimeContext,
    ) -> Option<SceneAmbientLight> {
        None
    }

    /// Whether this node establishes a lexical boundary for descendant lights.
    fn establishes_light_frame(&self) -> bool {
        false
    }

    /// Updates the expanded node, recomputing its properties and possibly updating its children.
    fn update(self: Rc<Self>, _expanded_node: &Rc<ExpandedNode>, _context: &Rc<RuntimeContext>) {}

    /// Second lifecycle method during each render loop, occurs after
    /// properties have been computed, but before rendering
    /// Example use-case: perform side-effects to the drawing contexts.
    /// This is how `Frame` performs clipping, for example.
    /// Occurs in a pre-order traversal of the render tree.
    #[allow(unused_variables)]
    fn handle_pre_render(
        &self,
        expanded_node: &ExpandedNode,
        context: &Rc<RuntimeContext>,
        rcs: &mut dyn RenderContext,
    ) {
        //no-op default implementation
    }

    /// Whether the native occlusion path is exactly the projected mesh
    /// silhouette. Allows broad-phase indexing before computing that path.
    #[cfg(feature = "3d")]
    fn occlusion_is_mesh_silhouette(&self) -> bool {
        false
    }

    /// Opaque indexed geometry in unscrolled world coordinates. Existing convex
    /// primitives supply their mesh through the original convex hook.
    #[cfg(feature = "3d")]
    fn resolve_opaque_mesh(
        &self,
        node: &ExpandedNode,
    ) -> Option<Rc<pax_runtime_api::mesh3::PosedMesh>> {
        self.resolve_convex_mesh(node)
    }

    /// A closed opaque convex volume in unscrolled world coordinates, if present.
    #[cfg(feature = "3d")]
    fn resolve_convex_mesh(
        &self,
        _node: &ExpandedNode,
    ) -> Option<Rc<pax_runtime_api::mesh3::PosedConvexMesh>> {
        None
    }

    /// Mesh-local to node-local transform for a rigid opaque volume. A primitive
    /// supplying this must invalidate content when its mesh or local extent changes.
    /// Its topology and intrinsic pose must be independent of inherited motion.
    /// The mesh must fit the conservative unit box used by `ConvexMesh`.
    #[cfg(feature = "3d")]
    fn rigid_mesh_local_transform(
        &self,
        _node: &ExpandedNode,
        _bounds: (f64, f64),
    ) -> Option<[f64; 16]> {
        None
    }

    /// Whether descendants can use the initial opaque-volume rendering contract.
    #[cfg(feature = "3d")]
    fn permits_opaque_mesh_content(&self, _node: &ExpandedNode) -> bool {
        true
    }

    /// Properties that can change `permits_opaque_mesh_content` without reparenting.
    #[cfg(feature = "3d")]
    fn opaque_mesh_content_dependencies(
        &self,
        _node: &ExpandedNode,
    ) -> Vec<pax_runtime_api::properties::UntypedProperty> {
        Vec::new()
    }

    /// Whether placement-only changes may bypass this primitive's content effects.
    ///
    /// Opt-in primitives must use `ExpandedNode::canvas_placement_dependencies`
    /// for drawing placement, and retain all content/appearance dependencies.
    /// Their local shape hooks must not change with ancestor pose. Runtime batches
    /// placement invalidation before geometry preparation; native consumers and
    /// detached captures keep the conservative path. This is not GPU instancing.
    fn supports_retained_motion(&self) -> bool {
        false
    }

    /// Whether surface replay can request a drawing from this primitive. A
    /// resource may need a canvas layer for ordering and coordinates without
    /// emitting a drawing of its own.
    fn has_canvas_drawing(&self) -> bool {
        self.base().flags().layer == Layer::Canvas
    }

    /// Whether local paint geometry can survive movement or a change of canvas layer.
    ///
    /// Opting in promises that `prepare_canvas_geometry` depends only on local
    /// dimensions and primitive content, and that every content change calls
    /// `RuntimeContext::mark_canvas_node_dirty`. Custom world-dependent hooks
    /// retain the conservative default. This does not opt out of clipping,
    /// projection, lighting, or native-presentation updates.
    fn canvas_geometry_is_local(&self) -> bool {
        false
    }

    /// Prepare primitive-local paint geometry independently of surface readiness.
    ///
    /// The default is conservatively unbounded. Bounded primitives return their
    /// actual local coverage for drawing and replay selection. This must be a
    /// side-effect-free read of settled properties. Surface replay reuses it;
    /// `canvas_geometry_is_local` also permits reuse across motion and layer changes.
    /// Content changes must invalidate it with `RuntimeContext::mark_canvas_node_dirty`.
    fn prepare_canvas_geometry(
        &self,
        _node: &ExpandedNode,
    ) -> crate::scene_geometry::CanvasGeometry {
        Default::default()
    }

    /// Third lifecycle method during each render loop, occurs
    /// after all descendents have been rendered.
    /// Occurs in a post-order traversal of the render tree. Most primitives
    /// are expected to draw their contents to the rendering context during this event.
    #[allow(unused_variables)]
    fn render(
        &self,
        expanded_node: &ExpandedNode,
        context: &Rc<RuntimeContext>,
        rcs: &mut dyn RenderContext,
    ) {
    }

    /// Fourth and final lifecycle method during each render loop, occurs
    /// after all descendents have been rendered AND the current node has been rendered.
    /// Useful for clean-up, e.g. this is where `Frame` cleans up the drawing contexts
    /// to stop clipping.
    /// Occurs in a post-order traversal of the render tree.
    #[allow(unused_variables)]
    fn handle_post_render(
        &self,
        expanded_node: &ExpandedNode,
        context: &Rc<RuntimeContext>,
        rcs: &mut dyn RenderContext,
    ) {
        //no-op default implementation
    }

    /// Fires during the tick when a node is first attached to the render tree.  For example,
    /// this event fires by all nodes on the global first tick, and by all nodes in a subtree
    /// when a `Conditional` subsequently turns on a subtree (i.e. when the `Conditional`s criterion becomes `true` after being `false` through the end of at least 1 frame.)
    /// A use-case: send a message to native renderers that a `Text` element should be rendered and tracked
    #[allow(unused_variables)]
    fn handle_mount(
        self: Rc<Self>,
        expanded_node: &Rc<ExpandedNode>,
        context: &Rc<RuntimeContext>,
    ) {
        let env = Rc::clone(&expanded_node.stack);
        let children = borrow!(self.base().get_instance_children());
        let children_with_envs = children.iter().cloned().zip(iter::repeat(env));

        let new_children = expanded_node.generate_children(
            children_with_envs,
            context,
            &expanded_node.parent_frame,
            true,
        );
        expanded_node.children.set(new_children);
        #[cfg(feature = "shaders")]
        if let Some(_effect) = self.shader_effect(expanded_node) {
            crate::bind_shader_effect(expanded_node, context);
            #[cfg(any(target_arch = "wasm32", test))]
            if let Some(passes) = context.startup.borrow_mut().loader_passes.as_mut() {
                passes.register(_effect.program.passes);
            }
        } else if self.base().flags().layer == Layer::DontCare
            && !self.base().flags().is_component
            && context.gpu_target().is_some_and(|target| target.web)
            && !expanded_node.is_render_source()
        {
            crate::shader_effect::bind_compositor_effect(expanded_node, context);
        }
    }

    /// Fires during element unmount, when an element is about to be removed from the render tree (e.g. by a `Conditional`)
    /// A use-case: send a message to native renderers that a `Text` element should be removed
    #[allow(unused_variables)]
    fn handle_unmount(&self, expanded_node: &Rc<ExpandedNode>, context: &Rc<RuntimeContext>) {
        // let new_children =
        //     expanded_node.generate_children(vec![], context, &expanded_node.parent_frame);
        // expanded_node.children.set(new_children);
    }

    /// Invoked by event interrupts to pass scroll information to render node
    #[allow(unused_variables)]
    fn handle_scroll(&self, args_scroll: Scroll) {
        //no-op default implementation
    }

    // Repeated items create separate admission lifetimes. Conditional branches keep their owner.
    fn repeats_admission_items(&self) -> bool {
        false
    }
    /// Whether self-contained mixed components occupy independent layout cells
    /// in this container and may publish their first contents separately.
    fn separates_admission_cells(&self) -> bool {
        false
    }
    /// A change to the selected children replaces this node's presentation content.
    fn selects_admission_branch(&self) -> bool {
        false
    }

    // Native resources with asynchronous first content acknowledge readiness from the chassis.
    fn awaits_native_first_content(&self) -> bool {
        false
    }

    fn get_template(&self) -> Option<&InstanceNodePtrList> {
        None
    }

    /// Used by frame to control content clipping
    fn clips_content(&self, _expanded_node: &ExpandedNode) -> bool {
        false
    }

    /// Prepare immutable input geometry from the node's current reactive state.
    ///
    /// Exact shape tests never call back into the node. Custom primitives return local
    /// paths or world-posed meshes, not predicates with access to live state.
    /// Preparation must be side-effect free. Non-reactive shape changes require
    /// `RuntimeContext::mark_node_input_dirty`; typed properties and presentation
    /// changes are observed automatically. This replaces `local_hit_test`,
    /// `ray_cast_test`, and the separate conservative hit-bounds hook.
    fn prepare_hit_shape(&self, node: &ExpandedNode) -> pax_runtime_api::HitShape {
        #[cfg(feature = "3d")]
        if let Some(mesh) = self.resolve_opaque_mesh(node) {
            return pax_runtime_api::HitShape::Mesh(mesh);
        }
        let (w, h) = node.presentation_transform_and_bounds.get().bounds;
        pax_runtime_api::HitShape::Rect(kurbo::Rect::new(0., 0., w, h))
    }

    /// Whether a typed property can change input geometry or scroll behavior.
    /// The conservative default observes every typed property; primitives using
    /// only logical rectangular bounds can exclude their paint-only properties.
    fn property_requires_input_recompute(&self, _property_name: &str) -> bool {
        true
    }

    /// Whether hit shapes, local clips and coverage depend only on local content
    /// and dimensions, never the containing scroller's world pose. Opting in
    /// permits retained affine scroller charts for input and compositing.
    /// Custom world-dependent callbacks and posed meshes must keep the default.
    fn geometry_is_scroller_local(&self) -> bool {
        false
    }

    /// Used by scroller-like primitives to allocate a browser-owned presentation layer.
    fn scrolls_content(&self, _expanded_node: &ExpandedNode) -> bool {
        false
    }

    /// Returns whether changes to a named typed property invalidate native compositing.
    /// Leaf changes update indexed coverage; changes to clipping or layer ownership
    /// reconcile the inherited structure.
    ///
    /// Common geometry, transform, opacity, and child-list dependencies are tracked separately
    /// for every node. Override this for typed properties that only affect local content or
    /// native patches and cannot change occlusion coverage, clipping, z-order, or layer
    /// ownership.
    fn property_requires_occlusion_recompute(&self, _property_name: &str) -> bool {
        true
    }

    /// True when an otherwise layout-only primitive currently materializes a native surface.
    fn materializes_native_surface(&self, expanded_node: &ExpandedNode) -> bool {
        expanded_node.has_compositor_backing()
    }

    /// True when a materialized native surface should be projected before descendants.
    ///
    /// Most renderables are post-order so their own pixels sit above descendants in logical
    /// tree order. Native backing surfaces, such as liquid-glass Groups, need the opposite:
    /// the chassis should create/project the native surface before descendant content while
    /// still including the surface in native occlusion and vector-mask computation.
    fn materializes_native_surface_before_children(&self, expanded_node: &ExpandedNode) -> bool {
        expanded_node.has_compositor_backing()
    }

    /// Returns the current browser-owned scroll offset in local scroller coordinates.
    fn resolve_scroll_offset(&self, _expanded_node: &ExpandedNode) -> Option<(f64, f64)> {
        None
    }

    /// Move a designtime viewport by a wheel delta. Return the remainder for ancestor scrollers.
    #[cfg(feature = "designtime")]
    fn scroll_design_viewport(
        &self,
        _node: &ExpandedNode,
        _ctx: &RuntimeContext,
        delta: [f64; 2],
    ) -> [f64; 2] {
        delta
    }

    /// Whether ancestor layout measurement stops at this node's own bounds.
    ///
    /// Scroll viewports contain independently measured content: their descendants
    /// determine the internal scroll range, not the space reserved by an ancestor.
    /// This is a stable instance capability, independent of render clipping or
    /// scroll position. Parent-dependent axes retain the normal measurement-cycle
    /// safeguards. Containers can still measure their received children directly.
    fn is_layout_measurement_boundary(&self) -> bool {
        false
    }

    /// Selects which engine child family should be normalized into
    /// `received_children` for semantic container-style consumers.
    ///
    /// This hook is about provenance, not semantics:
    /// - `Owned` means the node's active child tree is already its received
    ///   payload
    /// - `Projected` means the node receives payload from its caller and the
    ///   runtime delivers that payload through projection so `slot(...)` can
    ///   consume it
    ///
    /// The default remains heuristic for now: components normalize projected
    /// children, while other nodes normalize owned children.
    fn received_children_source(&self) -> ReceivedChildrenSource {
        if self.base().flags().is_component {
            ReceivedChildrenSource::Projected
        } else {
            ReceivedChildrenSource::Owned
        }
    }

    /// Whether an application may move an existing instance into this node.
    /// Containers opting in must consume the effective received-child view.
    fn accepts_transferred_children(&self) -> bool {
        false
    }

    /// Starts a viewport presentation contribution, independent of its authored ancestors.
    fn is_overlay(&self) -> bool {
        false
    }

    /// A screen-space overlay bypasses the application camera for its entire contribution.
    fn overlay_screen_space(&self, _node: &ExpandedNode) -> pax_runtime_api::LocalProperty<bool> {
        Default::default()
    }

    /// Runs only on the originating native button after uncancelled activation.
    /// Returns whether a semantic event produced by the default action was cancelled.
    fn handle_button_click_default(
        &self,
        _expanded_node: &Rc<ExpandedNode>,
        _context: &Rc<RuntimeContext>,
    ) -> bool {
        false
    }

    fn handle_native_interrupt(
        &self,
        _expanded_node: &Rc<ExpandedNode>,
        _interrupt: &NativeInterrupt,
    ) {
        // no-op for many
    }

    fn handle_control_flow_node_expansion(
        self: Rc<Self>,
        _expanded_node: &Rc<ExpandedNode>,
        _context: &Rc<RuntimeContext>,
    ) {
    }

    fn handle_setup_projected_children(
        self: Rc<Self>,
        _expanded_node: &Rc<ExpandedNode>,
        _context: &Rc<RuntimeContext>,
    ) {
    }

    /// Painted coverage in local geometry, before camera projection.
    fn resolve_local_coverage_path(&self, _expanded_node: &ExpandedNode) -> Option<kurbo::BezPath> {
        None
    }

    fn resolve_coverage_path(&self, node: &ExpandedNode) -> Option<kurbo::BezPath> {
        let local = self.resolve_local_coverage_path(node)?;
        Some(node.presentation_projection()?.project_path(&local, None))
    }

    /// Resolves vector paint for an alpha-mask source without rendering or
    /// mutating the source's retained canvas state.
    /// Paint-local coverage without common node/ancestor opacity. The Mask consumer
    /// applies the source subtree's opacity factors relative to its own boundary.
    fn resolve_alpha_mask_paints(
        &self,
        _expanded_node: &ExpandedNode,
    ) -> Vec<pax_runtime_api::AlphaMaskPaint> {
        Vec::new()
    }

    /// Returns coverage used by the occlusion/native-mask/layer-partition pass.
    ///
    /// The default uses the same coverage path as masks and hit-style geometry, but primitives
    /// with render-side animation may return a conservative stable path here so animation-only
    /// properties do not force the occlusion pass to rebuild expensive geometry every frame.
    /// Occlusion coverage is indexed separately from canvas paint bounds.
    fn resolve_local_occlusion_path(&self, node: &ExpandedNode) -> Option<kurbo::BezPath> {
        self.resolve_local_coverage_path(node)
    }

    /// Supplies immutable local geometry to the per-node occlusion cache. Primitives
    /// may share an exact contour across instances while retaining independent placement.
    fn resolve_retained_local_occlusion_path(
        &self,
        node: &ExpandedNode,
        _context: &Rc<RuntimeContext>,
    ) -> Option<Rc<kurbo::BezPath>> {
        self.resolve_local_occlusion_path(node).map(Rc::new)
    }

    /// Optional conservative bounds for the local occlusion path, independent of paint bounds.
    ///
    /// `None` preserves conservative inclusion for custom predicates. Returning bounds
    /// opts into retained spatial selection: every path change that can exceed these
    /// bounds must invalidate native coverage with `mark_node_occlusion_dirty`.
    /// This hook does not replace the exact path callback or define input bounds.
    fn resolve_local_occlusion_bounds(&self, _node: &ExpandedNode) -> Option<kurbo::Rect> {
        None
    }

    /// Opts into retaining the local occlusion path until coverage is invalidated.
    ///
    /// Implementations must invalidate native coverage on every path change,
    /// including changes inside unchanged bounds. The default keeps the exact
    /// callback live; conservative bounds alone do not imply this guarantee.
    fn local_occlusion_path_is_retained(&self) -> bool {
        false
    }

    /// Opts into caching local coverage independently of common placement and opacity.
    ///
    /// Requires `local_occlusion_path_is_retained`. The path must depend only on
    /// layout bounds and typed properties selected by
    /// `property_requires_occlusion_recompute`, not world transforms, cameras,
    /// ancestor opacity, or scroll position. Changes to nested or non-reactive
    /// inputs that alter this local shape must call
    /// `RuntimeContext::mark_node_occlusion_dirty`.
    /// An empty local result means no coverage. Custom world-space coverage
    /// overrides should leave this disabled.
    fn local_occlusion_path_is_placement_independent(&self) -> bool {
        false
    }

    fn resolve_occlusion_path(&self, node: &ExpandedNode) -> Option<kurbo::BezPath> {
        if let Some(local) = self.resolve_local_occlusion_path(node) {
            Some(node.presentation_projection()?.project_path(&local, None))
        } else {
            self.resolve_coverage_path(node)
        }
    }

    /// Supplies the placement-independent paint alpha of a native coverage path.
    /// The runtime retains a supplied value per expanded node and multiplies it
    /// by current inherited opacity. On changes to contributing paint inputs,
    /// including nested properties, call `ExpandedNode::invalidate_coverage_opacity`
    /// or, for shape changes, `RuntimeContext::mark_node_occlusion_dirty`.
    /// Return `None` to use the live `resolve_coverage_opacity` hook.
    fn local_coverage_alpha(&self, _node: &ExpandedNode) -> Option<f64> {
        None
    }

    fn resolve_coverage_opacity(&self, node: &ExpandedNode) -> f64 {
        let opacity = node.computed_opacity.get();
        self.local_coverage_alpha(node)
            .map_or(opacity, |alpha| (alpha * opacity).clamp(0.0, 1.0))
    }

    /// Whether a property can change local or source-backed clip geometry.
    /// Layout bounds and placement are tracked separately. The conservative
    /// default follows occlusion dependencies; primitives can exclude paint-only
    /// properties. Non-reactive source changes call `mark_node_clip_dirty`.
    fn property_requires_clip_recompute(&self, name: &str) -> bool {
        self.property_requires_occlusion_recompute(name)
    }

    /// Set to false only when both local and world clip hooks always return
    /// `None`. This lets placement changes skip clip dependencies entirely.
    fn may_supply_clip(&self) -> bool {
        true
    }

    fn resolve_local_clip_path(&self, _node: &ExpandedNode) -> Option<kurbo::BezPath> {
        None
    }

    fn resolve_effect_clip_path(&self, node: &ExpandedNode) -> Option<kurbo::BezPath> {
        Some(
            node.presentation_projection()?
                .project_path(&self.resolve_local_clip_path(node)?, None),
        )
    }
}

pub(crate) fn is_import_settings_type_id(type_id: Option<&TypeId>) -> bool {
    use pax_manifest::PaxType;
    matches!(
        type_id.map(TypeId::get_pax_type),
        Some(
            PaxType::Primitive { pascal_identifier }
                | PaxType::Singleton { pascal_identifier }
                | PaxType::BlankComponent { pascal_identifier }
        ) if pascal_identifier == "ImportSettings"
    )
}

// Reachability within one component's import scope. A slot borrows the
// reachability of the children supplied at its call site.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ImportReach {
    Empty,
    Projected,
    Possible,
}

impl ImportReach {
    pub(crate) fn children(children: &InstanceNodePtrList) -> Self {
        children
            .borrow()
            .iter()
            .map(|child| child.base().import_reach)
            .max()
            .unwrap_or(Self::Empty)
    }

    pub(crate) fn with_projection(self, projected: Self) -> Self {
        if self == Self::Projected {
            projected
        } else {
            self
        }
    }
}

/// Shared storage carried by every concrete `InstanceNode`.
pub struct BaseInstance {
    pub handler_registry: Option<Rc<RefCell<HandlerRegistry>>>,
    pub instance_prototypical_properties: PropertiesInit,
    pub instance_prototypical_common_properties: CommonPropertiesInit,
    /// Prepared definitions shared by expanded instances. Instantiation inputs
    /// remain manifest settings; replacing a template prepares a new definition.
    pub component_settings: Option<crate::PreparedRuntimeSettings>,
    pub component_camera: Option<pax_manifest::LiteralBlockDefinition>,
    pub template_node_identifier: Option<UniqueTemplateNodeIdentifier>,
    pub template_node_type_id: Option<TypeId>,
    pub template_node_selector_info: Option<TemplateNodeSelectorInfo>,
    pub transition_config: ComponentTransitionConfig,
    pub properties_scope: PropertiesScopeInit,
    pub(crate) is_import_settings: bool,
    pub(crate) import_reach: ImportReach,
    pub(crate) scope_import_reach: ImportReach,
    pub(crate) projected_import_reach: ImportReach,
    instance_children: InstanceNodePtrList,
    // Structural child, excluded from content, slot counts and autosize.
    pub(crate) loader: Option<InstanceNodePtr>,
    // Only the built-in, unindexed projection site can disappear at an empty call site.
    pub(crate) is_remainder_slot: bool,
    flags: InstanceFlags,
}

#[derive(Clone)]
/// Static traversal/rendering flags for a concrete instance node.
pub struct InstanceFlags {
    /// Used for exotic tree traversals for `Slot`, e.g. for `Stacker` > `Repeat` > `Rectangle`
    /// where the repeated `Rectangle`s need to be be considered direct children of `Stacker`.
    /// `Repeat` and `Conditional` set this true so their active children can be
    /// considered direct projected children by slot-driven containers.
    pub invisible_to_slot: bool,
    /// Certain elements, such as Groups and Components, are invisible to ray-casting.
    /// Since these container elements are on top of the elements they contain,
    /// this is needed otherwise the containers would intercept rays that should hit their contents.
    pub invisible_to_raycasting: bool,
    /// The layer type (`Layer::Native`, `Layer::NativeNonOccluding`, or `Layer::Canvas`)
    /// for this RenderNode.
    /// Default is `Layer::Canvas`, and must be overwritten for `InstanceNode`s that manage native
    /// content.
    pub layer: Layer,

    /// Only true for ComponentInstance
    pub is_component: bool,

    /// Is this node a `Slot`?
    pub is_slot: bool,
}

impl BaseInstance {
    pub(crate) fn is_split_boundary(&self) -> bool {
        matches!(&self.instance_prototypical_properties,
            PropertiesInit::Template { plan, .. } if plan.splits_subtree())
    }

    pub(crate) fn pending_split(&self) -> Option<Rc<crate::SplitBody>> {
        match &self.instance_prototypical_properties {
            PropertiesInit::Template { plan, .. }
                if plan.split.is_some() && self.instance_children.borrow().is_empty() =>
            {
                plan.split.clone()
            }
            _ => None,
        }
    }

    pub(crate) fn requires_pre_node_binding(&self) -> bool {
        self.instance_prototypical_common_properties
            .requires_pre_node_binding()
            || self
                .instance_prototypical_properties
                .requires_pre_node_binding()
            || matches!(self.properties_scope, PropertiesScopeInit::Factory(_))
    }

    // These structured initializers retain the common-property handles used by
    // selector and layout subscriptions. Mixed/custom initialization and local
    // scope preparation keep the full recreation ordering.
    pub(crate) fn can_rebind_settings_in_place(&self) -> bool {
        let structured = match (
            &self.instance_prototypical_common_properties,
            &self.instance_prototypical_properties,
        ) {
            (CommonPropertiesInit::Template(common), PropertiesInit::Template { plan, .. }) => {
                Rc::ptr_eq(common, plan)
            }
            (CommonPropertiesInit::Template(_), PropertiesInit::ControlFlow { .. }) => true,
            (CommonPropertiesInit::Default, PropertiesInit::ControlFlow { .. }) => true,
            _ => false,
        };
        structured && !self.requires_pre_node_binding()
    }

    /// Bind after stable slots and selector identity exist, before publishing
    /// the final scope and activating listeners/lifecycle handlers.
    /// Paired template initializers share one fresh resolution per bind, including
    /// removal resets on reload. Custom factories keep their ordered callbacks.
    pub(crate) fn bind_properties(&self, node: &Rc<ExpandedNode>) {
        self.bind_properties_with_mode(node, CommonPropertiesBindMode::Existing);
    }

    pub(crate) fn bind_properties_with_mode(
        &self,
        node: &Rc<ExpandedNode>,
        mode: CommonPropertiesBindMode,
    ) {
        if let (
            CommonPropertiesInit::Template(common_plan),
            PropertiesInit::Template { descriptor, plan },
        ) = (
            &self.instance_prototypical_common_properties,
            &self.instance_prototypical_properties,
        ) {
            if Rc::ptr_eq(common_plan, plan) {
                let columns = plan.resolve(Some(node));
                bind_common_properties_from_columns(node, &columns, &node.stack, mode);
                let properties = Rc::clone(&node.properties.borrow());
                plan.bind_component(
                    descriptor,
                    &mut properties.borrow_mut(),
                    &columns,
                    None,
                    &node.stack,
                    Some(node),
                );
                return;
            }
        }
        self.instance_prototypical_common_properties
            .materialize_with_mode(Rc::clone(&node.stack), Some(Rc::clone(node)), mode);
        self.instance_prototypical_properties
            .materialize(Rc::clone(&node.stack), Some(Rc::clone(node)));
    }

    // Restricted to ordinary in-place imported-settings updates. Reloads,
    // custom factories, stores and local-scope timelines keep their full bind.
    pub(crate) fn apply_imported_settings_patch(&self, node: &Rc<ExpandedNode>) -> bool {
        let (plan, descriptor) = match (
            &self.instance_prototypical_common_properties,
            &self.instance_prototypical_properties,
        ) {
            // Compiler transport nodes have no authored/common settings plan.
            // Their structural expressions already observe their lexical inputs.
            (CommonPropertiesInit::Default, PropertiesInit::ControlFlow { .. }) => return false,
            (_, PropertiesInit::Template { descriptor, plan }) => (plan, Some(descriptor)),
            (CommonPropertiesInit::Template(plan), PropertiesInit::ControlFlow { .. }) => {
                (plan, None)
            }
            _ => unreachable!("patch requires structured template initializers"),
        };
        let previous = Rc::clone(&node.resolved_property_columns.borrow());
        let current = plan.resolve(Some(node));
        let patch = crate::SettingsPatch::between(&previous, &current);
        if patch.columns.is_empty() {
            return false;
        }
        bind_common_properties_from_columns(
            node,
            &patch.columns,
            &node.stack,
            CommonPropertiesBindMode::Patch,
        );
        if let Some(descriptor) = descriptor {
            let properties = Rc::clone(&node.properties.borrow());
            plan.bind_component(
                descriptor,
                &mut properties.borrow_mut(),
                &current,
                Some(&patch.columns),
                &node.stack,
                Some(node),
            );
        }
        true
    }

    /// Build shared instance state from compiler-generated instantiation args.
    pub fn new(mut args: InstantiationArgs, flags: InstanceFlags) -> Self {
        // Extract once at the call site, before either the primitive or
        // component projection sees the list. Preserve ordinary template IR
        // so a release cartridge and a reloaded template use the same path.
        let loader = args
            .template_node_type_id
            .as_ref()
            .filter(|ty| ty.accepts_loader_slot())
            .and_then(|_| args.children.as_mut())
            .and_then(|children| {
                let children = children.get_mut();
                let index = children.iter().position(|child| {
                    child
                        .base()
                        .template_node_type_id
                        .as_ref()
                        .is_some_and(TypeId::is_loader_declaration)
                })?;
                Some(children.remove(index))
            });
        // Before a split body arrives its projected settings providers are
        // unknown. Preserve the import boundary for the eventual children.
        let projected_import_reach = match &args.prototypical_properties {
            PropertiesInit::Template { plan, .. } if plan.split.is_some() => ImportReach::Possible,
            _ => args
                .children
                .as_ref()
                .map_or(ImportReach::Empty, ImportReach::children),
        };
        let is_import_settings = is_import_settings_type_id(args.template_node_type_id.as_ref());
        let import_reach = if is_import_settings {
            ImportReach::Possible
        } else if flags.is_component {
            ImportReach::Empty
        } else if flags.is_slot {
            ImportReach::Projected
        } else {
            // Custom primitives can synthesize children beyond their template.
            ImportReach::Possible
        };
        BaseInstance {
            handler_registry: args.handler_registry,
            instance_prototypical_common_properties: args.prototypical_common_properties,
            instance_prototypical_properties: args.prototypical_properties,
            component_camera: args.component_camera,
            component_settings: args
                .component_settings
                .map(crate::PreparedRuntimeSettings::from),
            is_import_settings,
            import_reach,
            scope_import_reach: ImportReach::Possible,
            projected_import_reach,
            instance_children: args.children.unwrap_or_default(),
            loader,
            is_remainder_slot: false,
            flags,
            template_node_identifier: args.template_node_identifier,
            template_node_type_id: args.template_node_type_id,
            template_node_selector_info: args.template_node_selector_info,
            transition_config: args.transition_config,
            properties_scope: args.properties_scope,
        }
    }

    /// Constructs a primitive whose settings imports can only come from its
    /// authored children, including those mounted as sidecars. Branching,
    /// repetition, filtering and generated import-free draw leaves are allowed.
    /// Use [Self::new] if generated children can introduce imports or slots.
    pub fn with_authored_children(args: InstantiationArgs, flags: InstanceFlags) -> Self {
        let mut base = Self::new(args, flags);
        if !base.is_import_settings && !base.flags.is_slot && !base.flags.is_component {
            base.import_reach = base.projected_import_reach;
        }
        base
    }

    /// Returns a handle to a node-managed HandlerRegistry, a mapping between event types and handlers.
    /// Each node that can handle events is responsible for implementing this; Component instances generate
    /// the necessary code to wire up userland events like `<SomeNode @click=self.handler>`. Primitives must handle
    /// this explicitly, see e.g. `[pax_std::drawing::rectangle::RectangleInstance#get_handler_registry]`.
    pub fn get_handler_registry(&self) -> Option<Rc<RefCell<HandlerRegistry>>> {
        match &self.handler_registry {
            Some(registry) => Some(Rc::clone(registry)),
            _ => None,
        }
    }

    /// Returns the children authored at this node's call site. A component
    /// projects them through its slots and stores its own roots separately.
    pub fn get_instance_children(&self) -> &InstanceNodePtrList {
        &self.instance_children
    }

    /// Static behavior flags for this instance.
    pub fn flags(&self) -> &InstanceFlags {
        &self.flags
    }

    pub fn transition_config(&self) -> &ComponentTransitionConfig {
        &self.transition_config
    }
}
