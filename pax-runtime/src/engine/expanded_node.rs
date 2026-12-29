use crate::api::TextInput;
use crate::node_interface::NodeLocal;
use pax_language::Computable;
use pax_runtime_api::pax_value::{ImplToFromPaxAny, PaxAny, ToFromPaxAny};
use pax_runtime_api::{
    borrow, borrow_mut, use_RefCell, AsyncError, AsyncScope, Focus, Interpolatable, Layer,
    LocalProperty, NativeLiquidGlassScope, OpacityScope, PaxValue, Percent, SelectStart, Submit,
    SubmitTrigger, Variable,
};

use crate::constants::{
    ACCEL_HANDLERS, BUTTON_CLICK_HANDLERS, CHECKBOX_CHANGE_HANDLERS, CLICK_HANDLERS,
    CONTEXT_MENU_HANDLERS, DOUBLE_CLICK_HANDLERS, DROP_HANDLERS, FOCUSED_HANDLERS, GYRO_HANDLERS,
    KEY_DOWN_HANDLERS, KEY_PRESS_HANDLERS, KEY_UP_HANDLERS, MOUSE_CANCEL_HANDLERS,
    MOUSE_DOWN_HANDLERS, MOUSE_MOVE_HANDLERS, MOUSE_OUT_HANDLERS, MOUSE_OVER_HANDLERS,
    MOUSE_UP_HANDLERS, PHOTO_PICKER_CHANGE_HANDLERS, SCROLL_HANDLERS, SELECT_START_HANDLERS,
    SLIDER_CHANGE_HANDLERS, SUBMIT_HANDLERS, TAP_HANDLERS, TEXTBOX_CHANGE_HANDLERS,
    TEXTBOX_INPUT_HANDLERS, TEXT_INPUT_HANDLERS, TOUCH_CANCEL_HANDLERS, TOUCH_END_HANDLERS,
    TOUCH_MOVE_HANDLERS, TOUCH_START_HANDLERS, WHEEL_HANDLERS,
};
use_RefCell!();
use crate::cartridge::{evaluate_timeline_duration, CommonPropertiesBindMode};
use crate::{ExpandedNodeIdentifier, Globals, LayoutHull, LayoutProperties, TransformAndBounds};
use core::fmt;
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::{Rc, Weak};

// Keep the source handles alive, not the parent node. Equality of current
// values is insufficient: a different source must establish a new subscription.
#[derive(Clone)]
struct ParentBindingSources {
    parent: ExpandedNodeIdentifier,
    properties: Vec<pax_runtime_api::properties::UntypedProperty>,
}

impl ParentBindingSources {
    fn same_as(&self, other: &Self) -> bool {
        self.parent == other.parent
            && self.properties.len() == other.properties.len()
            && self
                .properties
                .iter()
                .zip(&other.properties)
                .all(|(a, b)| a.get_id() == b.get_id())
    }
}

// Detached inputs inherit their owner's coordinate space through Groups,
// conditionals and repeats. A nested consumer starts its own source tree.
#[derive(Clone, Copy)]
struct RenderSourceOwner {
    id: ExpandedNodeIdentifier,
    #[cfg(feature = "3d")]
    local_geometry: bool,
}

#[derive(PartialEq)]
struct ChildStructure {
    binding_generation: u64,
    rendered: Vec<ExpandedNodeIdentifier>,
    active: Vec<ExpandedNodeIdentifier>,
    exiting: Vec<ExpandedNodeIdentifier>,
}

impl ChildStructure {
    fn has_children(&self) -> bool {
        !self.rendered.is_empty() || !self.active.is_empty() || !self.exiting.is_empty()
    }
}

fn received_children_signature(
    nodes: &[Rc<ExpandedNode>],
) -> Vec<(ExpandedNodeIdentifier, u64, u64)> {
    nodes
        .iter()
        .map(|node| {
            (
                node.id,
                node.mount_epoch.get(),
                node.layout_binding_generation.get(),
            )
        })
        .collect()
}

use crate::api::{
    Accel, ButtonClick, CheckboxChange, Click, CommonProperties, ContextMenu, DoubleClick,
    Drop, Event, Gyro, KeyDown, KeyPress, KeyUp, LayoutRole, MouseCancel, MouseDown, MouseMove,
    MouseOut, MouseOver, MouseUp, NodeContext, PhotoPickerChange, RenderContext, Scroll, Size,
    SliderChange, TextboxChange, TextboxInput, TouchCancel, TouchEnd, TouchMove, TouchStart, Wheel,
    Window,
};
use pax_manifest::cartridge_generation::{
    TRANSITION_GENERATION_SYMBOL, TRANSITION_PHASE_ENTER, TRANSITION_PHASE_EXIT,
    TRANSITION_PHASE_IDLE, TRANSITION_PHASE_SYMBOL, TRANSITION_PLAYHEAD_MILLIS_SYMBOL,
    TRANSITION_PLAYHEAD_SYMBOL, TRANSITION_TAKEOVER_SYMBOL,
};
use pax_manifest::{
    ExpressionInfo, LocationInfo, SelectorExpr, TypeId, UniqueTemplateNodeIdentifier,
    ValueDefinition,
};

#[cfg(feature = "3d")]
use crate::ComputableTransform;
use crate::{
    add_symmetric_padding_to_content_layout_hull, apply_container_frame, apply_padding_frame,
    ComponentInstance, ContainerPlacement, HandlerLocation, InstanceNode, InstanceNodePtr,
    ReceivedChildrenSource, RuntimeContext, RuntimePropertiesStackFrame,
};

#[derive(Clone)]
pub struct RuntimeSettingsLayer {
    pub provider_id: ExpandedNodeIdentifier,
    pub provider_type_id: TypeId,
    /// The provider component's lexical scope. Imported settings expressions
    /// must resolve `self` and provider properties here, even though their
    /// resulting values are applied to a different node.
    pub provider_stack: Rc<RuntimePropertiesStackFrame>,
    /// Immutable definitions shared with the provider template. Convert manifest
    /// settings with `PreparedRuntimeSettings::from` when constructing a layer.
    pub settings: crate::PreparedRuntimeSettings,
    pub transition: Option<LocalProperty<Option<crate::SettingsTransitionConfig>>>,
}

impl fmt::Debug for RuntimeSettingsLayer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RuntimeSettingsLayer")
            .field("provider_id", &self.provider_id)
            .field("provider_type_id", &self.provider_type_id)
            .field("provider_stack", &"<runtime scope>")
            .field("settings", &self.settings)
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeSettingsSignatureEntry {
    pub transition_enabled: bool,
    pub provider_id: ExpandedNodeIdentifier,
    pub provider_type_id: TypeId,
    /// Runtime template/sidecar revision; ordinary provider values are reactive
    /// inputs, not changes to the imported layer's identity.
    pub provider_revision: u64,
}

// Keep only handles until the ordered provider
// signature changes; copying settings also copies their entire expression trees.
struct DiscoveredSettingsProvider {
    node: Rc<ExpandedNode>,
    transition: Option<LocalProperty<Option<crate::SettingsTransitionConfig>>>,
}

impl DiscoveredSettingsProvider {
    fn signature(&self) -> RuntimeSettingsSignatureEntry {
        RuntimeSettingsSignatureEntry {
            transition_enabled: self
                .transition
                .as_ref()
                .and_then(|policy| policy.get())
                .is_some(),
            provider_id: self.node.id,
            provider_revision: self
                .node
                .settings_source_revision
                .borrow()
                .as_ref()
                .map_or(0, LocalProperty::get),
            provider_type_id: borrow!(self.node.instance_node)
                .base()
                .template_node_type_id
                .clone()
                .unwrap_or_default(),
        }
    }

    fn has_same_transition(&self, layer: &RuntimeSettingsLayer) -> bool {
        match (&self.transition, &layer.transition) {
            (None, None) => true,
            (Some(a), Some(b)) => a.untyped().get_id() == b.untyped().get_id(),
            _ => false,
        }
    }

    fn materialize(self) -> RuntimeSettingsLayer {
        let instance = borrow!(self.node.instance_node);
        #[cfg(test)]
        self.node
            .settings_layer_materializations
            .set(self.node.settings_layer_materializations.get() + 1);
        RuntimeSettingsLayer {
            provider_id: self.node.id,
            provider_type_id: instance
                .base()
                .template_node_type_id
                .clone()
                .unwrap_or_default(),
            provider_stack: self
                .node
                .stack
                .push(borrow!(self.node.properties_scope).clone()),
            settings: instance
                .base()
                .component_settings
                .as_ref()
                .expect("discovered provider has settings")
                .clone(),
            transition: self.transition,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeSettingsSource {
    ComponentDefault,
    ComponentSettings,
    ImportedLayer {
        provider_id: ExpandedNodeIdentifier,
        provider_type_id: TypeId,
    },
    Inline,
}

#[derive(Clone, Debug, Default)]
pub struct RuntimeSettingsCondition {
    pub positive: Vec<ExpressionInfo>,
    pub negative: Vec<ExpressionInfo>,
}

/// Immutable syntax and provenance shared by resolved settings entries.
/// Replacing a template prepares new definitions; values are evaluated per node.
#[derive(Clone, Debug)]
pub struct RuntimePropertyDefinition {
    pub selector: Option<SelectorExpr>,
    pub source_location: Option<LocationInfo>,
    pub value: ValueDefinition,
    pub condition: Option<RuntimeSettingsCondition>,
    pub axis_index: Option<usize>,
}

#[derive(Clone)]
pub struct RuntimeResolvedPropertyEntry {
    pub transition: Option<LocalProperty<Option<crate::SettingsTransitionConfig>>>,
    pub source: RuntimeSettingsSource,
    /// Overrides the receiving node's scope for imported settings.
    pub source_stack: Option<Rc<RuntimePropertiesStackFrame>>,
    pub definition: Rc<RuntimePropertyDefinition>,
}

impl std::ops::Deref for RuntimeResolvedPropertyEntry {
    type Target = RuntimePropertyDefinition;
    fn deref(&self) -> &Self::Target {
        &self.definition
    }
}

impl fmt::Debug for RuntimeResolvedPropertyEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RuntimeResolvedPropertyEntry")
            .field("source", &self.source)
            .field("selector", &self.selector)
            .field("source_location", &self.source_location)
            .field(
                "source_stack",
                &self.source_stack.as_ref().map(|_| "<runtime scope>"),
            )
            .field("value", &self.value)
            .field("condition", &self.condition)
            .field("axis_index", &self.axis_index)
            .finish()
    }
}

pub type RuntimeResolvedPropertyColumns = BTreeMap<String, Vec<RuntimeResolvedPropertyEntry>>;

#[derive(Clone, Copy)]
enum PointerActivationSource {
    Mouse,
    Touch,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FilteredRenderStats {
    pub path_nodes_visited: usize,
    pub dirty_nodes_rendered: usize,
    pub skipped_subtrees: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum UnmountMode {
    Immediate,
    PreserveRecovery,
    RetireBindings,
}

/// This runtime owner stays on the UI thread. Transfer properties or delivery
/// handles to workers instead.
///
/// ```compile_fail
/// fn requires_send<T: Send>() {}
/// requires_send::<pax_runtime::ExpandedNode>();
/// ```
#[derive(Clone)]
pub struct ExpandedNode {
    pub(crate) move_origin: LocalProperty<Option<crate::presentation::MoveOrigin>>,
    pub(crate) move_progress: LocalProperty<f64>,
    pub(crate) move_in_flight: Cell<bool>,
    pub(crate) reference_epoch: Cell<u64>,
    /// Presentation ordering domain: ordinary scene (0) or a ranked viewport contribution.
    pub presentation_layer: LocalProperty<u32>,
    pub(crate) authored_attachment: RefCell<Option<crate::presentation::AuthoredAttachment>>,
    property_binding_scope: RefCell<pax_runtime_api::properties::BindingScope>,
    async_scope: RefCell<Option<AsyncScope>>,
    #[allow(dead_code)]
    /// Unique ID of this expanded node, roughly encoding an address in the tree, where the first u32 is the instance ID
    /// and the subsequent u32s represent addresses within an expanded tree via Repeat.
    pub id: ExpandedNodeIdentifier,

    /// Pointer to the unexpanded `instance_node` underlying this ExpandedNode
    pub instance_node: RefCell<InstanceNodePtr>,

    /// Pointer (`Weak` to avoid Rc cycle memory leaks) to the ExpandedNode
    /// rendered directly above this one.
    pub render_parent: RefCell<Weak<ExpandedNode>>,

    /// Pointer (`Weak` to avoid Rc cycle memory leaks) to the ExpandedNode
    /// in the template directly above this one.
    pub template_parent: Weak<ExpandedNode>,

    /// Id of closest frame present in the node tree.
    /// included as a parameter on AnyCreatePatch when
    /// creating a native element to know what clipping context
    /// to attach to
    pub parent_frame: LocalProperty<Option<ExpandedNodeIdentifier>>,

    /// Nearest active native liquid-glass scope inherited by descendants.
    pub liquid_glass_scope: LocalProperty<Option<NativeLiquidGlassScope>>,

    /// Reference to the _component for which this `ExpandedNode` is a template member._ Used at least for
    /// resolving projected children for `slot`. `Option`al because the very root instance node (root component, root instance node)
    /// has a corollary "root component expanded node."  That very root expanded node _does not have_ a containing ExpandedNode component,
    /// thus `containing_component` is `Option`al.
    pub containing_component: Weak<ExpandedNode>,

    /// Persistent clone of the state of the `PropertiesTreeShared#runtime_properties_stack` at the time that this node was expanded (this is expected to remain immutable
    /// through the lifetime of the program after the initial expansion; however, if that constraint changes, this should be
    /// explicitly updated to accommodate.)
    pub stack: Rc<RuntimePropertiesStackFrame>,
    pub(crate) stores: crate::store::NodeStores,

    /// Pointers to the ExpandedNode beneath this one. Used for rendering
    /// recursion and other render-tree traversals.
    pub children: LocalProperty<Vec<Rc<ExpandedNode>>>,

    /// The concrete render-tree children currently attached beneath this node.
    ///
    /// This may temporarily include children retained for exit transitions, so
    /// it should not be confused with the semantic payload exposed through
    /// `NodeContext::received_children`.
    pub mounted_children: RefCell<Vec<Rc<ExpandedNode>>>,

    /// Children that represent the currently selected control-flow/template output.
    ///
    /// When this node's received-child source is `Owned`, this is the internal
    /// source for `NodeContext::received_children`.
    pub active_children: RefCell<Vec<Rc<ExpandedNode>>>,
    /// Reactive mirror of `active_children` for consumers that need the active
    /// semantic set.
    pub active_children_view: LocalProperty<Vec<Rc<ExpandedNode>>>,
    // Placement can change effective membership without changing authored children.
    pub(crate) presentation_children_generation: LocalProperty<u64>,
    pub(crate) projected_placement_generation: LocalProperty<u64>,
    pub(crate) projected_membership_owner: Cell<Option<ExpandedNodeIdentifier>>,

    /// Children retained only so exit transitions can finish before unmount.
    ///
    /// When this node's received-child source is `Owned`, this is the internal
    /// source for `NodeContext::retained_received_children`.
    pub exiting_children: RefCell<Vec<Rc<ExpandedNode>>>,
    /// Retention token captured when each exiting child is queued. Rescuing a
    /// child advances its token so stale cleanup work cannot unmount it.
    exiting_child_generations: RefCell<HashMap<ExpandedNodeIdentifier, u64>>,
    /// Reactive mirror of `exiting_children` for consumers that need retained exits.
    pub exiting_children_view: LocalProperty<Vec<Rc<ExpandedNode>>>,

    /// Auxiliary children are not presented directly. Mask sources have a normal
    /// logical mount lifetime; other sidecar consumers choose their own lifetime.
    pub sidecar_children: RefCell<Vec<Rc<ExpandedNode>>>,

    // The identifier avoids keeping the owner alive through its descendants.
    render_source_owner: Cell<Option<RenderSourceOwner>>,

    /// Each ExpandedNode has a unique "stamp" of computed properties
    pub properties: RefCell<Rc<RefCell<PaxAny>>>,

    /// Each ExpandedNode has unique, computed `CommonProperties`
    pub common_properties: RefCell<Rc<RefCell<CommonProperties>>>,
    /// Measured bounds reported by chassis/native layout or by container-owned bottom-up layout.
    /// When width/height are omitted, these values are used as the fallback concrete size.
    pub measured_size: LocalProperty<Option<(f64, f64)>>,
    /// Selector-facing metadata used by runtime and designtime queries.
    pub selector_metadata: RefCell<RuntimeSelectorMetadata>,

    /// Unprojected world footprint used for layout measurement.
    /// Camera-aware paint and input use `presentation_projection`.
    pub transform_and_bounds: LocalProperty<TransformAndBounds<NodeLocal, Window>>,
    pub(crate) scroll_state: LocalProperty<crate::scene_geometry::presentation::ScrollState>,
    pub(crate) local_clip_geometry:
        LocalProperty<crate::scene_geometry::presentation::ClipGeometry>,
    pub(crate) world_clip_geometry:
        LocalProperty<crate::scene_geometry::presentation::ClipGeometry>,
    pub(crate) local_coverage_alpha: Cell<Option<f64>>,
    pub(crate) local_occlusion_geometry:
        LocalProperty<crate::scene_geometry::presentation::ClipGeometry>,
    /// Camera-projected geometry used by paint, native presentation and input.
    pub presentation_transform_and_bounds: LocalProperty<TransformAndBounds<NodeLocal, Window>>,
    /// Paint placement in the owning canvas. Affine scroller descendants compose
    /// local placement without observing their owner's world pose. Projection,
    /// detached sources, and presentation flights retain world dependencies.
    pub canvas_transform_and_bounds: LocalProperty<TransformAndBounds<NodeLocal, Window>>,
    pub(crate) canvas_owner: LocalProperty<Option<u32>>,
    pub(crate) affine_canvas_domain: LocalProperty<bool>,
    pub(crate) native_local_placement:
        LocalProperty<crate::scene_geometry::native_placement::NativeLocalPlacement>,
    pub(crate) local_compositing: LocalProperty<bool>,
    pub(crate) canvas_local_placement:
        LocalProperty<crate::scene_geometry::canvas_placement::CanvasLocalPlacement>,
    #[cfg(feature = "3d")]
    pub(crate) presentation_geometry: LocalProperty<crate::SpatialGeometry>,
    #[cfg(feature = "3d")]
    pub(crate) presentation_view: LocalProperty<crate::camera::PresentationView>,
    #[cfg(feature = "3d")]
    pub(crate) own_camera_view: LocalProperty<Option<crate::camera::PresentationView>>,
    // A local 2D placement preserves its ancestor's infinite support plane.
    // Keep this proof in the reactive placement chain, not a rounded depth key.
    #[cfg(feature = "3d")]
    pub(crate) support_node: LocalProperty<Option<u32>>,
    /// Placement relative to the render parent, including padding and assigned frames.
    pub(crate) local_transform_and_bounds: LocalProperty<TransformAndBounds<NodeLocal, NodeLocal>>,
    // Dimensions have their own dependency chain so ancestor pose cannot dirty
    // local layout, and immediate reads do not depend on an effect-queue cutoff.
    pub(crate) layout_bounds: LocalProperty<(f64, f64)>,
    /// Unprojected geometry retained independently of presentation and scrolling.
    #[cfg(feature = "3d")]
    pub(crate) spatial_geometry: LocalProperty<crate::SpatialGeometry>,
    #[cfg(feature = "3d")]
    pub(crate) local_spatial_geometry: LocalProperty<crate::SpatialGeometry>,
    #[cfg(feature = "3d")]
    pub(crate) motion_listener: LocalProperty<()>,
    #[cfg(feature = "3d")]
    pub(crate) motion_retained: Cell<bool>,
    #[cfg(feature = "3d")]
    opaque_mesh_content_allowed: LocalProperty<bool>,
    /// Engine-owned subtree hull used by container measurement.
    pub subtree_layout_hull: LocalProperty<LayoutHull>,
    /// Container-assigned frame applied before this node's own layout. Custom
    /// containers that retain a typed `LocalProperty` can clone `as_property()`.
    pub container_frame: Rc<ContainerPlacement>,

    /// The accumulated opacity inherited from render ancestors and this node's
    /// own common opacity value.
    pub computed_opacity: LocalProperty<f64>,
    /// Authored opacity scopes retained independently of their multiplied world opacity.
    /// Keeping the factors avoids division by zero and detects changes under a hidden ancestor.
    pub computed_opacity_scopes: LocalProperty<Vec<OpacityScope>>,

    /// For nodes that own projection, tracks projected children in their
    /// expanded, non-collapsed form.
    ///
    /// Projection is a transport detail used to deliver received payload into a
    /// node's encapsulated implementation, typically for `slot(...)`.
    /// Repeat/conditional descendants are still present here.
    pub expanded_projected_children: RefCell<Option<Vec<Rc<ExpandedNode>>>>,
    /// Flattened version of the projected children above, where repeat and
    /// conditionals are recursively replaced by their current outputs.
    ///
    /// This is the raw projected family, not necessarily the same thing as the
    /// semantic `received_children` view seen by all consumers.
    pub expanded_and_flattened_projected_children: LocalProperty<Vec<Rc<ExpandedNode>>>,
    /// Number of expanded and flattened projected children.
    pub flattened_projected_children_count: LocalProperty<usize>,

    /// Flag that is > 0 if this node is part of the root tree. If it is,
    /// updates to this nodes children also marks them as attached (+1), triggering
    /// mount and dismount on addition/removal. This is needed mainly for slot,
    /// since an entire "shadow tree" needs to be expanded and updated for
    /// each slot child, but only the ones that have a "connected" slot should
    /// trigger mount/dismount updates
    pub attached: Cell<u32>,
    pub(crate) admission_parked: Cell<bool>,
    // Shared by the pending root and its descendants, including projected nodes
    // and overlays whose presentation ancestry differs from their lifetime.
    pub(crate) preparing: Cell<Option<u64>>,
    pub(crate) deferred_route: Cell<bool>,
    retirement_pending: Cell<bool>,
    // The authored mount handler runs before the primitive creates its peer.
    // It may synchronously remove this node before handle_mount is reached.
    instance_started: Cell<bool>,
    pub(crate) mount_epoch: Cell<u64>,

    /// Logical render-layer assignment plus z-order for the current render tree pass.
    ///
    /// Layer 0 is the root surface stack, and non-root layers are reserved for scroller-owned
    /// vector islands.
    pub occlusion: LocalProperty<Occlusion>,

    /// Hash of the last native occlusion mask emitted for this node.
    pub native_mask_hash: Cell<u64>,

    /// Last browser-owned descendant content layer published for scroller-style native hosts.
    pub browser_content_layer_id: Cell<Option<u32>>,

    /// Hash of the last presentation metadata emitted for clipping/scrolling chassis consumers.
    pub presentation_cache_hash: Cell<u64>,

    /// A map of all properties available on this expanded node.
    /// Used by the RuntimePropertiesStackFrame to resolve symbols.
    pub properties_scope: RefCell<HashMap<String, Variable>>,

    /// The flattened index of this node in its container (if this container
    /// cares about slot children, ex: component, path).
    pub slot_index: LocalProperty<Option<usize>>,

    /// property used to "freeze" (stop firing tick) on a node and all it's children
    pub suspended: LocalProperty<bool>,

    /// used by native elements to trigger sending of native messages
    /// used by canvas elements to dirtify their canvas
    pub changed_listener: LocalProperty<()>,
    input_listener: LocalProperty<()>,
    selector_classes_listener: LocalProperty<()>,

    /// Tracks whether this node's occlusion-affecting inputs changed.
    pub occlusion_listener: LocalProperty<()>,

    /// Pulls the node's children property only when its upstream dependencies changed.
    pub children_listener: LocalProperty<()>,
    /// Rebinds `subtree_layout_hull` when the child list changes.
    pub subtree_layout_hull_listener: LocalProperty<()>,
    parent_binding_sources: RefCell<Option<ParentBindingSources>>,
    layout_binding_generation: Cell<u64>,
    #[cfg(test)]
    pub(crate) parent_binding_rebuilds: Cell<usize>,
    #[cfg(test)]
    pub(crate) layout_hull_rebuilds: Cell<usize>,
    #[cfg(test)]
    pub(crate) layout_hull_listener_evaluations: Cell<usize>,
    #[cfg(test)]
    pub(crate) structural_children_updates: Cell<usize>,
    /// Reactive content-measurement effect used by autosize-style container features.
    pub content_measurement_listener: LocalProperty<()>,
    /// Rebinds `content_measurement_listener` when the content child list changes.
    pub content_measurement_rebind_listener: LocalProperty<()>,
    /// Guards one-time setup of the reactive content-measurement listener pair.
    pub content_measurement_bound: Cell<bool>,
    #[cfg(feature = "shaders")]
    pub(crate) shader_effect_bound: Cell<bool>,
    // A backing draws behind the children without capturing or replacing them.
    // It belongs to this occurrence, not the instance shared by a repeat.
    #[cfg(feature = "shaders")]
    shader_backing: Cell<bool>,
    #[cfg(feature = "shaders")]
    pub(crate) compositor_backing: Cell<bool>,
    /// Cached update traversal state. Structural effects mark ancestors dirty when child
    /// ownership changes; the update pass clears this for subtrees with no remaining
    /// imperative update work.
    subtree_requires_non_reactive_update: Cell<bool>,

    /// Dirty signal emitted when the projected child set changes structurally.
    pub projected_children_changed: LocalProperty<()>,

    /// Dirty signal emitted when active slot sites or slot-index expressions
    /// may change the component-local projection resolution.
    pub slot_projection_changed: LocalProperty<()>,

    /// subscription properties: added to this expanded node by calling ctx.subscribe in a node event handler
    pub subscriptions: RefCell<Vec<LocalProperty<()>>>,

    /// Current lifecycle transition phase for this node.
    pub transition_phase: LocalProperty<u64>,
    /// Monotonic identity for each lifecycle transition run.
    pub transition_generation: LocalProperty<u64>,
    /// Whether the current run directly reversed the opposite lifecycle phase.
    pub transition_takeover: LocalProperty<bool>,
    /// Class membership captured at lifecycle-transition start. Ordinary settings continue to
    /// follow live classes, while transition tracks keep the selector membership that launched
    /// the current run.
    pub transition_selector_classes: RefCell<Option<Vec<String>>>,
    /// Parent-owned exit retention generation for stale cleanup protection.
    exit_retention_generation: Cell<u64>,
    /// Frame at which the active lifecycle transition began.
    pub transition_origin_frame: LocalProperty<u64>,
    /// Millisecond clock value at which the active lifecycle transition began.
    pub transition_origin_millis: LocalProperty<u64>,
    /// Local playhead, in frames, for the active lifecycle transition.
    pub transition_playhead: LocalProperty<f64>,
    /// Local playhead, in milliseconds, for the active lifecycle transition.
    pub transition_playhead_millis: LocalProperty<f64>,
    /// Effect property used to stop enter-transition clock dependencies.
    pub enter_cleanup_listener: LocalProperty<()>,
    /// Whether enter cleanup should do work on frame ticks.
    pub enter_cleanup_active: Cell<bool>,
    /// Wall-clock start for exit timeout enforcement.
    pub exit_started_millis: Cell<Option<u128>>,
    /// Whether this node has already warned about truncating its current exit transition.
    exit_timeout_warning_emitted: Cell<bool>,
    /// Effect property used to release deferred exit children.
    pub exit_cleanup_listener: LocalProperty<()>,
    /// Whether exit cleanup should do work on frame ticks.
    pub exit_cleanup_active: Cell<bool>,
    /// Imported provider layers currently active for this component instance.
    pub imported_settings_layers: RefCell<Vec<RuntimeSettingsLayer>>,
    // Allocated only for nodes visited by import discovery. Ordinary nodes do
    // not need another graph edge until an importing component observes them.
    settings_source_revision: RefCell<Option<LocalProperty<u64>>>,
    // A partial reload or a runtime attachment can introduce an import outside
    // the original template. Widen only the path back to its component.
    extra_import_path: Cell<bool>,
    import_children: RefCell<Option<LocalProperty<Vec<Rc<ExpandedNode>>>>>,
    imported_settings_observer: RefCell<
        Option<(
            LocalProperty<()>,
            Vec<pax_runtime_api::properties::UntypedProperty>,
        )>,
    >,
    #[cfg(test)]
    pub(crate) settings_discoveries: Cell<usize>,
    #[cfg(test)]
    pub(crate) settings_layer_materializations: Cell<usize>,
    pub import_settings_transition:
        RefCell<Option<LocalProperty<Option<crate::SettingsTransitionConfig>>>>,
    pub(crate) settings_motion:
        Rc<RefCell<HashMap<String, Box<dyn crate::settings_motion::BoundSettingsMotion>>>>,
    pub(crate) settings_birth_frame: u64,
    /// Ordered provider-node ids used to detect when the imported layer stack changed.
    pub imported_settings_signature: RefCell<Vec<RuntimeSettingsSignatureEntry>>,
    /// Layered property entries ordered from lowest to highest precedence.
    /// Instances may share an immutable snapshot of inline definitions. A rebind
    /// replaces this node's snapshot and preserves earlier readers and other instances.
    pub resolved_property_columns: RefCell<Rc<RuntimeResolvedPropertyColumns>>,
    /// Winning property entry per key after layering and inline override.
    pub resolved_property_provenance: RefCell<BTreeMap<String, RuntimeResolvedPropertyEntry>>,
    /// Requests a materialization pass that resets properties removed from the prior columns.
    pub reset_removed_runtime_properties: Cell<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Occlusion {
    /// Logical render layer: 0 for the root surface stack, >0 for scroller-owned vector islands.
    pub render_layer_id: usize,
    pub z_index: i32,
    // this is used to perform last patches logic,
    // and is updated to reflect this nodes parent_frame
    // when occlusion is calculated
    pub parent_frame: Option<u32>,
}

impl Interpolatable for Occlusion {}

impl ImplToFromPaxAny for ExpandedNode {}
impl Interpolatable for ExpandedNode {}

#[derive(Clone)]
/// Live selector identity for one expanded runtime node.
pub struct RuntimeSelectorMetadata {
    /// Concrete element/component type used by type selectors.
    pub type_id: TypeId,
    /// Reactive node id used by id selectors.
    pub id: LocalProperty<Option<String>>,
    /// Reactive, normalized class names in left-to-right cascade order.
    pub classes: LocalProperty<Vec<String>>,
}

impl RuntimeSelectorMetadata {
    fn from_base(
        base: &crate::rendering::BaseInstance,
        common_properties: &Rc<RefCell<CommonProperties>>,
        stack: &Rc<RuntimePropertiesStackFrame>,
    ) -> Self {
        let classes = base
            .template_node_selector_info
            .as_ref()
            .and_then(|info| {
                info.class_binding.as_ref().map(|binding| {
                    build_selector_classes_property(binding, info.source_location.as_ref(), stack)
                })
            })
            .unwrap_or_else(|| LocalProperty::new_with_name(Vec::new(), "selector classes"));

        Self {
            type_id: base.template_node_type_id.clone().unwrap_or_default(),
            id: common_properties.borrow().id.clone(),
            classes,
        }
    }

    pub fn matches(&self, selector: &SelectorExpr) -> bool {
        match selector {
            SelectorExpr::Id(id) => self.id.get().as_deref() == Some(id.as_str()),
            SelectorExpr::Class(class_name) => self
                .classes
                .get()
                .into_iter()
                .any(|node_class| node_class == *class_name),
            SelectorExpr::Type(type_name) => {
                self.type_id.to_string() == *type_name
                    || self.type_id.get_pascal_identifier().as_deref() == Some(type_name.as_str())
            }
        }
    }
}

fn warn_selector_class_once(
    warnings: &Rc<RefCell<HashSet<String>>>,
    key: String,
    message: impl FnOnce() -> String,
) {
    if warnings.borrow_mut().insert(key) {
        log::warn!("{}", message());
    }
}

fn normalize_selector_classes(
    value: PaxValue,
    warnings: &Rc<RefCell<HashSet<String>>>,
    source_location: Option<&LocationInfo>,
) -> Vec<String> {
    let location = source_location
        .map(|location| {
            format!(
                " at {}:{}",
                location.start_line_col.0, location.start_line_col.1
            )
        })
        .unwrap_or_default();
    let candidates = match value {
        PaxValue::String(value) => vec![value],
        PaxValue::Vec(values) => values
            .into_iter()
            .filter_map(|value| match value {
                PaxValue::String(value) => Some(value),
                other => {
                    warn_selector_class_once(warnings, format!("list-type:{other}"), || {
                        format!("ignoring non-string value in class list{location}: {other}")
                    });
                    None
                }
            })
            .collect(),
        other => {
            warn_selector_class_once(warnings, format!("binding-type:{other}"), || {
                format!(
                    "class binding{location} must evaluate to String or Vec<String>; received {other}"
                )
            });
            return Vec::new();
        }
    };

    let mut seen = HashSet::new();
    let mut normalized = candidates
        .into_iter()
        .rev()
        .filter(|class_name| {
            if class_name.is_empty() {
                return false;
            }
            if !matches!(
                SelectorExpr::parse(&format!(".{class_name}")),
                Ok(SelectorExpr::Class(_))
            ) {
                warn_selector_class_once(warnings, format!("invalid-name:{class_name}"), || {
                    format!("ignoring invalid class name '{class_name}'{location}")
                });
                return false;
            }
            seen.insert(class_name.clone())
        })
        .collect::<Vec<_>>();
    normalized.reverse();
    normalized
}

fn build_selector_classes_property(
    binding: &ValueDefinition,
    source_location: Option<&LocationInfo>,
    stack: &Rc<RuntimePropertiesStackFrame>,
) -> LocalProperty<Vec<String>> {
    let warnings = Rc::new(RefCell::new(HashSet::new()));
    let source_location = source_location.cloned();
    match binding {
        ValueDefinition::LiteralValue(value) => LocalProperty::new_with_name(
            normalize_selector_classes(value.clone(), &warnings, source_location.as_ref()),
            "selector classes",
        ),
        ValueDefinition::Expression(info) => {
            let dependencies = info
                .dependencies
                .iter()
                .filter_map(|dependency| {
                    stack
                        .resolve_symbol_as_erased_property(dependency)
                        .or_else(|| {
                            log::warn!("failed to resolve class binding symbol {dependency}");
                            None
                        })
                })
                .collect::<Vec<_>>();
            let expression = info.expression.clone();
            let expression_label = expression.to_string();
            let stack = Rc::clone(stack);
            let warnings = Rc::clone(&warnings);
            LocalProperty::computed_with_name(
                move || match expression.compute(stack.clone()) {
                    Ok(value) => {
                        normalize_selector_classes(value, &warnings, source_location.as_ref())
                    }
                    Err(error) => {
                        warn_selector_class_once(
                            &warnings,
                            format!("evaluation:{expression_label}:{error:?}"),
                            || {
                                let location = source_location
                                    .as_ref()
                                    .map(|location| {
                                        format!(
                                            " at {}:{}",
                                            location.start_line_col.0, location.start_line_col.1
                                        )
                                    })
                                    .unwrap_or_default();
                                format!(
                                    "failed to evaluate class binding `{expression_label}`{location}: {error:?}"
                                )
                            },
                        );
                        Vec::new()
                    }
                },
                &dependencies,
                "selector classes",
            )
        }
        other => {
            log::warn!("unsupported class binding definition: {other}");
            LocalProperty::new_with_name(Vec::new(), "selector classes")
        }
    }
}

#[cfg(test)]
mod selector_class_tests {
    use super::{build_selector_classes_property, normalize_selector_classes};
    use crate::RuntimePropertiesStackFrame;
    use pax_language::parse_pax_expression;
    use pax_manifest::{ExpressionInfo, ValueDefinition};
    use pax_runtime_api::{LocalProperty, PaxValue, Variable};
    use std::cell::RefCell;
    use std::collections::{HashMap, HashSet};
    use std::rc::Rc;

    #[test]
    fn normalizes_order_duplicates_and_invalid_names() {
        let warnings = Rc::new(RefCell::new(HashSet::new()));
        let classes = normalize_selector_classes(
            PaxValue::Vec(vec![
                PaxValue::String("base".to_string()),
                PaxValue::String("bad name".to_string()),
                PaxValue::String("active".to_string()),
                PaxValue::String("base".to_string()),
                PaxValue::Numeric(1.into()),
            ]),
            &warnings,
            None,
        );

        assert_eq!(classes, vec!["active", "base"]);
        assert_eq!(warnings.borrow().len(), 2);
    }

    #[test]
    fn expression_backed_classes_track_string_and_vector_properties() {
        let constant_binding = ValueDefinition::Expression(ExpressionInfo::new(
            parse_pax_expression(r#""temporary""#).unwrap(),
        ));
        let constant_classes = build_selector_classes_property(
            &constant_binding,
            None,
            &RuntimePropertiesStackFrame::new(HashMap::new()),
        );
        assert_eq!(constant_classes.get(), vec!["temporary"]);

        let scalar = LocalProperty::new("base".to_string());
        let stack = RuntimePropertiesStackFrame::new(HashMap::from([(
            "current_class".to_string(),
            Variable::new_from_typed_property(scalar.clone()),
        )]));
        let scalar_binding = ValueDefinition::Expression(ExpressionInfo::new(
            parse_pax_expression("current_class").unwrap(),
        ));
        let scalar_classes = build_selector_classes_property(&scalar_binding, None, &stack);
        assert_eq!(scalar_classes.get(), vec!["base"]);
        scalar.set("active".to_string());
        assert_eq!(scalar_classes.get(), vec!["active"]);

        let vector = LocalProperty::new(vec!["base".to_string(), "selected".to_string()]);
        let stack = RuntimePropertiesStackFrame::new(HashMap::from([(
            "current_classes".to_string(),
            Variable::new_from_typed_property(vector.clone()),
        )]));
        let vector_binding = ValueDefinition::Expression(ExpressionInfo::new(
            parse_pax_expression("current_classes").unwrap(),
        ));
        let vector_classes = build_selector_classes_property(&vector_binding, None, &stack);
        assert_eq!(vector_classes.get(), vec!["base", "selected"]);
        vector.set(Vec::new());
        assert!(vector_classes.get().is_empty());
    }
}

macro_rules! dispatch_event_handler {
    ($fn_name:ident, $arg_type:ty, $handler_key:ident, $recurse:expr) => {
        pub fn $fn_name(
            self: &Rc<Self>,
            event: Event<$arg_type>,
            globals: &Globals,
            ctx: &Rc<RuntimeContext>,
        ) -> bool {
            if let Some(routing) = ctx.active_captured_input() {
                return routing.dispatch(ctx, self, $handler_key, &event, $recurse);
            }
            if self.is_render_source() || ctx.input_suspended(self) {
                return event.cancelled();
            }
            self.run_event_handlers_for_key($handler_key, &event, ctx);

            if $recurse && !event.propagation_stopped() {
                if let Some(parent) = self.template_parent.upgrade() {
                    return parent.$fn_name(event, globals, ctx);
                }
            }
            event.cancelled()
        }
    };
}

impl ExpandedNode {
    /// Bind a primitive's size to local layout. During an animated transfer,
    /// follow the dimensions selected by the presentation geometry.
    pub fn presentation_bounds(&self) -> LocalProperty<(f64, f64)> {
        let layout = self.layout_bounds.clone();
        let presented = self.presentation_transform_and_bounds.clone();
        let origin = self.move_origin.clone();
        LocalProperty::computed_with_optional_inputs(
            &[origin.untyped()],
            [layout.untyped(), presented.untyped()],
            move |[use_layout, use_presentation]| {
                // A flight can fall back to its destination pose at a collapsed size.
                // Its native clip and text constraints must match the drawn footprint.
                let moving = origin.get().is_some();
                use_layout(!moving);
                use_presentation(moving);
                if moving {
                    presented.get().bounds
                } else {
                    layout.get()
                }
            },
        )
    }

    /// Engine-owned unprojected geometry in unscrolled world coordinates.
    /// Primitives may inspect or subscribe to this property; do not replace its binding.
    #[cfg(feature = "3d")]
    pub fn spatial_geometry(&self) -> LocalProperty<crate::SpatialGeometry> {
        self.spatial_geometry.clone()
    }

    /// Local layout and pose in the render parent's coordinate space, before projection.
    #[cfg(feature = "3d")]
    pub fn local_spatial_geometry(&self) -> LocalProperty<crate::SpatialGeometry> {
        self.local_spatial_geometry.clone()
    }

    /// Camera-projected geometry before native scroll displacement.
    #[cfg(feature = "3d")]
    pub fn presentation_geometry(&self) -> LocalProperty<crate::SpatialGeometry> {
        self.presentation_geometry.clone()
    }

    /// Projects a world-space solid through this node's camera, before ancestor
    /// scrolling. Runtime presentation queries additionally account for scrollers.
    #[cfg(feature = "3d")]
    pub fn project_convex_mesh(
        &self,
        solid: &pax_runtime_api::mesh3::PosedMesh,
    ) -> Option<Rc<pax_runtime_api::mesh3::ProjectedMesh>> {
        Some(solid.projected(self.presentation_view.get().mesh(solid.transform)?))
    }

    /// Homogeneous presentation of this plane, before ancestor scrolling.
    /// Use this for camera-aware geometry; layout remains in `spatial_geometry`.
    pub fn presentation_projection(&self) -> Option<pax_runtime_api::math::ProjectedPlane> {
        #[cfg(feature = "3d")]
        {
            self.presentation_view
                .get()
                .plane(self.spatial_geometry.get())
        }
        #[cfg(not(feature = "3d"))]
        {
            Some(pax_runtime_api::math::ProjectedPlane::affine(
                self.transform_and_bounds.get().transform.into(),
            ))
        }
    }

    /// Native matrix transport: six coefficients for exact affine presentation,
    /// otherwise a column-major 4x4 plane homography. Camera clipping is separate.
    pub fn presentation_matrix(&self) -> Vec<f64> {
        let Some(plane) = self.presentation_projection() else {
            return vec![0.; 6];
        };
        plane.mapping().as_affine().map_or_else(
            || plane.mapping().matrix3d().to_vec(),
            |affine| affine.as_coeffs().to_vec(),
        )
    }

    pub fn has_perspective_camera(&self) -> bool {
        #[cfg(feature = "3d")]
        {
            self.presentation_view.get().is_perspective()
        }
        #[cfg(not(feature = "3d"))]
        {
            false
        }
    }

    /// Whether this node supplies a detached mask or an extrusion cross section.
    pub fn is_render_source(&self) -> bool {
        self.render_source_owner.get().is_some()
    }

    /// Initialize a detached source using ordinary component lifetime machinery.
    /// Presentation and native-resource allocation remain disabled for this tree.
    pub fn mount_as_render_source(self: &Rc<Self>, owner: &Rc<Self>, context: &Rc<RuntimeContext>) {
        self.mount_source(
            RenderSourceOwner {
                id: owner.id,
                #[cfg(feature = "3d")]
                local_geometry: false,
            },
            context,
        );
    }

    // Extrusions read their cross sections in local coordinates. The generated
    // bodies follow the owner's world pose independently of the source paths.
    #[cfg(feature = "3d")]
    #[doc(hidden)]
    pub fn mount_as_geometry_source(
        self: &Rc<Self>,
        owner: &Rc<Self>,
        context: &Rc<RuntimeContext>,
    ) {
        self.mount_source(
            RenderSourceOwner {
                id: owner.id,
                local_geometry: true,
            },
            context,
        );
    }

    fn mount_source(self: &Rc<Self>, owner: RenderSourceOwner, context: &Rc<RuntimeContext>) {
        assert_eq!(
            self.attached.get(),
            0,
            "a render source cannot borrow a mounted scene node"
        );
        self.render_source_owner.set(Some(owner));
        #[cfg(feature = "3d")]
        self.bind_opaque_mesh_content();
        self.bind_occlusion_listener(context);
        self.recurse_mount(context);
    }

    pub(crate) fn render_source_owner(&self) -> Option<ExpandedNodeIdentifier> {
        self.render_source_owner.get().map(|owner| owner.id)
    }

    #[cfg(feature = "3d")]
    #[doc(hidden)]
    pub fn is_geometry_source(&self) -> bool {
        self.render_source_owner
            .get()
            .is_some_and(|owner| owner.local_geometry)
    }

    #[doc(hidden)]
    #[inline]
    pub fn has_shader_backing(&self) -> bool {
        #[cfg(feature = "shaders")]
        return self.shader_backing.get();
        #[cfg(not(feature = "shaders"))]
        false
    }

    #[doc(hidden)]
    #[inline]
    pub fn has_compositor_backing(&self) -> bool {
        #[cfg(feature = "shaders")]
        return self.compositor_backing.get();
        #[cfg(not(feature = "shaders"))]
        false
    }

    #[inline]
    pub(crate) fn has_canvas_drawing(&self) -> bool {
        !self.has_compositor_backing()
            && (self.has_shader_backing() || borrow!(self.instance_node).has_canvas_drawing())
    }

    #[inline]
    pub(crate) fn uses_canvas_layer(&self) -> bool {
        !self.has_compositor_backing()
            && (self.has_shader_backing()
                || borrow!(self.instance_node).base().flags().layer == Layer::Canvas)
    }

    /// Publish an optional shader backing for a layout-only primitive. A live
    /// switch changes its position in the draw order and surface replay index.
    #[doc(hidden)]
    #[cfg(feature = "shaders")]
    pub fn set_shader_backing(&self, context: &RuntimeContext, active: bool) {
        if self.shader_backing.replace(active) == active {
            return;
        }
        context.mark_occlusion_dirty_for_node(self.id.to_u32());
        if !active {
            let layer = self.occlusion.get().render_layer_id;
            context.invalidate_scene_geometry(self.id.to_u32());
            context.clear_canvas_node_dirty(&self.id);
            context.enqueue_canvas_node_removal(layer, self.id.to_u32());
            context.set_canvas_dirty(layer);
        }
    }

    fn suppresses_native_presentation(&self) -> bool {
        self.is_render_source() && borrow!(self.instance_node).base().flags().layer == Layer::Native
    }

    pub fn initialize_root(template: Rc<ComponentInstance>, ctx: &Rc<RuntimeContext>) -> Rc<Self> {
        Self::initialize_root_in_scope(template, ctx, ctx.shared_globals().stack_frame())
    }

    pub(crate) fn initialize_root_in_scope(
        template: Rc<ComponentInstance>,
        ctx: &Rc<RuntimeContext>,
        scope: Rc<RuntimePropertiesStackFrame>,
    ) -> Rc<Self> {
        let root_node = Self::new(template, scope, ctx, Weak::new(), Weak::new());
        root_node.bind_to_parent_bounds(ctx);
        Rc::clone(&root_node).recurse_mount(ctx);
        root_node
    }

    pub(crate) fn has_event_handlers(&self, handler_key: &str) -> bool {
        borrow!(self.instance_node)
            .base()
            .get_handler_registry()
            .is_some_and(|registry| {
                borrow!(*registry)
                    .handlers
                    .get(handler_key)
                    .is_some_and(|handlers| !handlers.is_empty())
            })
    }

    // A descendant can mount or rebind while an ancestor is kept for @out.
    pub(crate) fn retained_for_input_exit(&self) -> bool {
        if self.transition_phase.get() == TRANSITION_PHASE_EXIT {
            return true;
        }
        let mut child = self.id;
        let mut parent = self.template_parent.upgrade();
        while let Some(node) = parent {
            if node.transition_phase.get() == TRANSITION_PHASE_EXIT
                || node.exiting_child_generations.borrow().contains_key(&child)
            {
                return true;
            }
            child = node.id;
            parent = node.template_parent.upgrade();
        }
        false
    }

    fn handler_owner(self: &Rc<Self>, location: &HandlerLocation) -> Rc<Self> {
        // Ownership follows the authored component, not the render parent.
        // Resolve current state at dispatch time so reload cannot leave a stale handle.
        match location {
            HandlerLocation::Component => self.clone(),
            HandlerLocation::Inline => self
                .containing_component
                .upgrade()
                .unwrap_or_else(|| self.clone()),
        }
    }

    pub(crate) fn run_event_handlers_for_key<T: Clone + 'static>(
        self: &Rc<Self>,
        handler_key: &str,
        event: &Event<T>,
        ctx: &Rc<RuntimeContext>,
    ) {
        self.run_event_handlers_with_context(
            handler_key,
            event,
            ctx,
            || self.get_node_context(ctx),
            || true,
        );
    }

    pub(crate) fn run_event_handlers_with_context<T: Clone + 'static>(
        self: &Rc<Self>,
        handler_key: &str,
        event: &Event<T>,
        ctx: &Rc<RuntimeContext>,
        make_context: impl FnOnce() -> NodeContext,
        recipient_current: impl Fn() -> bool,
    ) {
        if self.is_render_source() || !ctx.accepts_startup_input(self) {
            return;
        }
        // Input can retain a hover/focus target across a tree replacement. Its
        // final platform event must not re-enter a detached binding lifetime.
        if self.attached.get() == 0 {
            return;
        }
        let _graph = ctx.property_graph.enter();
        if let Some(registry) = borrow!(self.instance_node).base().get_handler_registry() {
            let borrowed_registry = &borrow!(*registry);
            if let Some(handlers) = borrowed_registry.handlers.get(handler_key) {
                let context = make_context();
                for handler in handlers {
                    if !recipient_current() {
                        break;
                    }
                    let owner = self.handler_owner(&handler.location);
                    if owner.attached.get() == 0 || !ctx.accepts_startup_input(&owner) {
                        continue;
                    }
                    // LocalProperty bindings created by a handler belong to the
                    // component whose state it mutates. The context's async
                    // lifetime still identifies the exact event target node.
                    let _scope = owner.property_binding_scope.borrow().enter();
                    let properties = Rc::clone(&*borrow!(owner.properties));
                    (handler.function)(properties, &context, Some(event.clone().to_pax_any()));
                }
            }
        }
    }

    fn run_lifecycle_handlers_for_key(
        self: &Rc<Self>,
        handler_key: &str,
        context: &Rc<RuntimeContext>,
    ) {
        let registry = borrow!(self.instance_node).base().get_handler_registry();
        if let Some(registry) = registry {
            if let Some(handlers) = borrow!(registry).handlers.get(handler_key) {
                let epoch = self.reference_epoch.get();
                for handler in handlers {
                    if self.reference_epoch.get() != epoch {
                        break;
                    }
                    let phase = match handler_key {
                        "tick" => Some("tick"),
                        "pre_render" => Some("pre_render"),
                        _ => None,
                    };
                    let started = (phase.is_some() && context.work_profile_active())
                        .then(web_time::Instant::now);
                    // Refresh target-local layout for each callback, then enter
                    // the authored owner's scope for any bindings it creates.
                    let target_context = self.get_node_context(context);
                    let owner = self.handler_owner(&handler.location);
                    let _scope = owner.property_binding_scope.borrow().enter();
                    let body_started = started.map(|_| web_time::Instant::now());
                    // Final unmount marks ancestors detached before invoking
                    // children; their state and binding scopes are still live here.
                    // A handler can resolve a new parent selection, disposing
                    // this very mount. Hold the data, not its slot in the node.
                    let properties = Rc::clone(&borrow!(owner.properties));
                    let invoke = || (handler.function)(properties, &target_context, None);
                    if self.is_preparing() || self.stack.loader().is_some() {
                        context.deferred.run_callback(context, self, invoke);
                        // A loader may remove its boundary before the marker
                        // has committed this child's attachment. In that case
                        // the parent balances the unpublished prefix on return.
                        if handlers.len() > 1
                            && handler_key == "mount"
                            && self.stack.loader().is_some_and(|l| l.snapshot().is_none())
                        {
                            break;
                        }
                    } else {
                        invoke();
                    }
                    let body_finished = started.map(|_| web_time::Instant::now());
                    drop(_scope);
                    drop(owner);
                    drop(target_context);
                    if let (Some(started), Some(body_started), Some(phase)) =
                        (started, body_started, phase)
                    {
                        let body_finished = body_finished.unwrap();
                        context.record_lifecycle_work(
                            self.id.to_u32(),
                            phase,
                            (body_started - started).as_secs_f64() * 1000.,
                            (body_finished - body_started).as_secs_f64() * 1000.,
                            body_finished.elapsed().as_secs_f64() * 1000.,
                        );
                    }
                }
            }
        }
    }

    fn run_viewport_event_handlers<T: Clone + 'static>(
        self: &Rc<Self>,
        key: &str,
        event: Event<T>,
        ctx: &Rc<RuntimeContext>,
    ) {
        let handlers: Vec<_> = borrow!(self.instance_node)
            .base()
            .get_handler_registry()
            .map(|registry| {
                borrow!(registry)
                    .handlers
                    .get(key)
                    .map(|handlers| {
                        handlers
                            .iter()
                            .map(|h| (h.function, matches!(h.location, HandlerLocation::Component)))
                            .collect()
                    })
                    .unwrap_or_default()
            })
            .unwrap_or_default();
        for (function, component) in handlers {
            if self.attached.get() == 0 || self.suspended.get() {
                break;
            }
            let properties = if component {
                Rc::clone(&borrow!(self.properties))
            } else {
                self.containing_component
                    .upgrade()
                    .map(|owner| Rc::clone(&borrow!(owner.properties)))
                    .unwrap_or_else(|| Rc::clone(&borrow!(self.properties)))
            };
            function(
                properties,
                &self.get_node_context(ctx),
                Some(event.clone().to_pax_any()),
            );
        }
    }

    pub(crate) fn dispatch_viewport_proximity_enter(
        self: &Rc<Self>,
        event: Event<crate::api::ViewportProximityEnter>,
        ctx: &Rc<RuntimeContext>,
    ) {
        self.run_viewport_event_handlers(
            crate::constants::VIEWPORT_PROXIMITY_ENTER_HANDLERS,
            event,
            ctx,
        );
    }
    pub(crate) fn dispatch_viewport_proximity_change(
        self: &Rc<Self>,
        event: Event<crate::api::ViewportProximityChange>,
        ctx: &Rc<RuntimeContext>,
    ) {
        self.run_viewport_event_handlers(
            crate::constants::VIEWPORT_PROXIMITY_CHANGE_HANDLERS,
            event,
            ctx,
        );
    }
    pub(crate) fn dispatch_viewport_proximity_exit(
        self: &Rc<Self>,
        event: Event<crate::api::ViewportProximityExit>,
        ctx: &Rc<RuntimeContext>,
    ) {
        self.run_viewport_event_handlers(
            crate::constants::VIEWPORT_PROXIMITY_EXIT_HANDLERS,
            event,
            ctx,
        );
    }

    pub(crate) fn new(
        template: Rc<dyn InstanceNode>,
        env: Rc<RuntimePropertiesStackFrame>,
        context: &Rc<RuntimeContext>,
        containing_component: Weak<ExpandedNode>,
        parent: Weak<ExpandedNode>,
    ) -> Rc<Self> {
        let _phase = context.startup_phase("node.create");
        let allocation_phase = context.startup_phase("node.allocate");
        let _graph = context.property_graph.enter();
        let property_binding_scope = context.property_graph.binding_scope();
        let _scope = property_binding_scope.enter();
        let globals = context.shared_globals();
        let transition_config = template.base().transition_config().clone();
        let has_transition_bindings = transition_config.has_enter || transition_config.has_exit;
        let transition_phase =
            LocalProperty::new_with_name(TRANSITION_PHASE_IDLE, "transition phase");
        let transition_generation = LocalProperty::new_with_name(0, "transition generation");
        let transition_takeover = LocalProperty::new_with_name(false, "transition takeover");
        let transition_origin_frame = LocalProperty::new_with_name(
            globals.elapsed_frames.get(),
            "transition origin",
        );
        let transition_origin_millis = LocalProperty::new_with_name(
            globals.elapsed_millis.get(),
            "transition origin millis",
        );
        let transition_playhead = LocalProperty::new_with_name(0.0, "transition playhead");
        let transition_playhead_millis =
            LocalProperty::new_with_name(0.0, "transition playhead millis");

        let env = if has_transition_bindings {
            env.push(
                vec![
                    (
                        TRANSITION_PHASE_SYMBOL.to_string(),
                        Variable::new_from_typed_property(transition_phase.clone()),
                    ),
                    (
                        TRANSITION_GENERATION_SYMBOL.to_string(),
                        Variable::new_from_typed_property(transition_generation.clone()),
                    ),
                    (
                        TRANSITION_TAKEOVER_SYMBOL.to_string(),
                        Variable::new_from_typed_property(transition_takeover.clone()),
                    ),
                    (
                        TRANSITION_PLAYHEAD_SYMBOL.to_string(),
                        Variable::new_from_typed_property(transition_playhead.clone()),
                    ),
                    (
                        TRANSITION_PLAYHEAD_MILLIS_SYMBOL.to_string(),
                        Variable::new_from_typed_property(transition_playhead_millis.clone()),
                    ),
                ]
                .into_iter()
                .collect(),
            )
        } else {
            env
        };

        // Legacy callbacks may inspect pre-bound state. Local self-timelines
        // also need sibling double-binding aliases installed before capturing
        // their scope. Keep their pre-node phase until alias installation is a
        // separate descriptor operation; ordinary structured nodes just allocate.
        let legacy_initialization = template.base().requires_pre_node_binding();
        let properties_init = &template.base().instance_prototypical_properties;
        let common_init = &template.base().instance_prototypical_common_properties;
        let properties = if legacy_initialization {
            properties_init.materialize(env.clone(), None).unwrap()
        } else {
            properties_init.allocate(env.clone())
        };
        let common_properties = if legacy_initialization {
            common_init.materialize(env.clone(), None).unwrap()
        } else {
            common_init.allocate(env.clone())
        };
        let selector_metadata =
            RuntimeSelectorMetadata::from_base(template.base(), &common_properties, &env);

        let property_scope = if legacy_initialization {
            let mut scope = borrow!(*common_properties).retrieve_property_scope();
            scope.extend(template.base().properties_scope.build(properties.clone()));
            scope
        } else {
            // Publish after binding so double-binding aliases are final and
            // conversion-adapter properties are allocated only once.
            HashMap::new()
        };

        let id = context.gen_uid();
        let render_source_owner = parent
            .upgrade()
            .and_then(|parent| parent.render_source_owner.get());
        let transform_and_bounds = LocalProperty::new(TransformAndBounds::default());
        #[cfg(not(feature = "3d"))]
        let presentation_transform_and_bounds = transform_and_bounds.clone();
        #[cfg(feature = "3d")]
        let (presentation_transform_and_bounds, spatial_geometry, presentation_geometry) = {
            let world_tab = transform_and_bounds.clone();
            let deps = [world_tab.untyped()];
            let presentation_transform_and_bounds =
                LocalProperty::computed(move || world_tab.get(), &deps);
            let spatial_geometry = LocalProperty::new(crate::SpatialGeometry::default());
            let world_geometry = spatial_geometry.clone();
            let deps = [world_geometry.untyped()];
            let presentation_geometry =
                LocalProperty::computed(move || world_geometry.get(), &deps);
            (
                presentation_transform_and_bounds,
                spatial_geometry,
                presentation_geometry,
            )
        };
        let res = Rc::new(ExpandedNode {
            move_origin: LocalProperty::new(None),
            move_progress: LocalProperty::new(1.0),
            move_in_flight: Cell::new(false),
            reference_epoch: Cell::new(0),
            presentation_layer: LocalProperty::new(0),
            authored_attachment: Default::default(),
            property_binding_scope: RefCell::new(property_binding_scope),
            async_scope: RefCell::new(None),
            id,
            stores: crate::store::NodeStores::new(parent.upgrade().as_deref()),
            stack: env,
            instance_node: RefCell::new(Rc::clone(&template)),
            attached: Cell::new(0),
            admission_parked: Cell::new(false),
            preparing: Cell::new(None),
            deferred_route: Cell::new(false),
            retirement_pending: Cell::new(false),
            instance_started: Cell::new(false),
            mount_epoch: Cell::new(0),
            properties: RefCell::new(properties),
            common_properties: RefCell::new(common_properties),
            measured_size: LocalProperty::default(),
            selector_metadata: RefCell::new(selector_metadata),

            // these two refer to their rendering parent, not their
            // template parent
            render_parent: Default::default(),
            parent_frame: Default::default(),
            liquid_glass_scope: Default::default(),
            template_parent: parent,

            containing_component,
            children: LocalProperty::new_with_name(
                Vec::new(),
                &format!("node children (node id: {})", id.0),
            ),
            mounted_children: RefCell::new(Vec::new()),
            active_children: RefCell::new(Vec::new()),
            active_children_view: LocalProperty::new(Vec::new()),
            presentation_children_generation: LocalProperty::new(0),
            projected_placement_generation: LocalProperty::new(0),
            projected_membership_owner: Cell::new(None),
            exiting_children: RefCell::new(Vec::new()),
            exiting_child_generations: RefCell::new(HashMap::new()),
            exiting_children_view: LocalProperty::new(Vec::new()),
            sidecar_children: RefCell::new(Vec::new()),
            render_source_owner: Cell::new(render_source_owner),
            transform_and_bounds,
            scroll_state: LocalProperty::default(),
            local_clip_geometry: LocalProperty::default(),
            local_coverage_alpha: Cell::new(None),
            local_occlusion_geometry: LocalProperty::default(),
            world_clip_geometry: LocalProperty::default(),
            presentation_transform_and_bounds,
            canvas_transform_and_bounds: LocalProperty::default(),
            canvas_owner: LocalProperty::default(),
            affine_canvas_domain: LocalProperty::new(true),
            native_local_placement: Default::default(),
            local_compositing: Default::default(),
            canvas_local_placement: LocalProperty::default(),
            #[cfg(feature = "3d")]
            presentation_geometry,
            #[cfg(feature = "3d")]
            presentation_view: LocalProperty::default(),
            #[cfg(feature = "3d")]
            own_camera_view: LocalProperty::default(),
            #[cfg(feature = "3d")]
            support_node: LocalProperty::default(),
            local_transform_and_bounds: LocalProperty::new(TransformAndBounds::default()),
            layout_bounds: LocalProperty::new((100.0, 100.0)),
            #[cfg(feature = "3d")]
            spatial_geometry,
            #[cfg(feature = "3d")]
            local_spatial_geometry: Default::default(),
            #[cfg(feature = "3d")]
            motion_listener: Default::default(),
            #[cfg(feature = "3d")]
            motion_retained: Cell::new(false),
            #[cfg(feature = "3d")]
            opaque_mesh_content_allowed: LocalProperty::new(true),
            subtree_layout_hull: LocalProperty::new(LayoutHull::default()),
            container_frame: Rc::default(),
            computed_opacity: LocalProperty::new(1.0),
            computed_opacity_scopes: LocalProperty::new(Vec::new()),
            expanded_projected_children: Default::default(),
            expanded_and_flattened_projected_children: Default::default(),
            flattened_projected_children_count: LocalProperty::new(0),
            occlusion: LocalProperty::new(Occlusion::default()),
            native_mask_hash: Cell::new(0),
            browser_content_layer_id: Cell::new(None),
            presentation_cache_hash: Cell::new(0),
            properties_scope: RefCell::new(property_scope),
            slot_index: LocalProperty::default(),
            suspended: LocalProperty::new(false),
            changed_listener: LocalProperty::default(),
            input_listener: LocalProperty::default(),
            selector_classes_listener: LocalProperty::default(),
            occlusion_listener: LocalProperty::default(),
            children_listener: LocalProperty::default(),
            subtree_layout_hull_listener: LocalProperty::default(),
            parent_binding_sources: RefCell::new(None),
            layout_binding_generation: Cell::new(0),
            #[cfg(test)]
            parent_binding_rebuilds: Cell::new(0),
            #[cfg(test)]
            layout_hull_rebuilds: Cell::new(0),
            #[cfg(test)]
            layout_hull_listener_evaluations: Cell::new(0),
            #[cfg(test)]
            structural_children_updates: Cell::new(0),
            content_measurement_listener: LocalProperty::default(),
            content_measurement_rebind_listener: LocalProperty::default(),
            content_measurement_bound: Cell::new(false),
            #[cfg(feature = "shaders")]
            shader_effect_bound: Cell::new(false),
            #[cfg(feature = "shaders")]
            shader_backing: Cell::new(false),
            #[cfg(feature = "shaders")]
            compositor_backing: Cell::new(false),
            subtree_requires_non_reactive_update: Cell::new(true),
            projected_children_changed: LocalProperty::default(),
            slot_projection_changed: LocalProperty::default(),
            subscriptions: Default::default(),
            transition_phase,
            transition_generation,
            transition_takeover,
            transition_selector_classes: RefCell::new(None),
            exit_retention_generation: Cell::new(0),
            transition_origin_frame,
            transition_origin_millis,
            transition_playhead,
            transition_playhead_millis,
            enter_cleanup_listener: LocalProperty::default(),
            enter_cleanup_active: Cell::new(false),
            exit_started_millis: Cell::new(None),
            exit_timeout_warning_emitted: Cell::new(false),
            exit_cleanup_listener: LocalProperty::default(),
            exit_cleanup_active: Cell::new(false),
            imported_settings_layers: RefCell::new(Vec::new()),
            settings_source_revision: RefCell::new(None),
            extra_import_path: Cell::new(false),
            import_children: RefCell::new(None),
            imported_settings_observer: RefCell::new(None),
            #[cfg(test)]
            settings_discoveries: Cell::new(0),
            #[cfg(test)]
            settings_layer_materializations: Cell::new(0),
            import_settings_transition: RefCell::new(None),
            settings_motion: Rc::new(RefCell::new(HashMap::new())),
            settings_birth_frame: globals.elapsed_frames.get(),
            imported_settings_signature: RefCell::new(Vec::new()),
            resolved_property_columns: RefCell::new(Rc::default()),
            resolved_property_provenance: RefCell::new(BTreeMap::new()),
            reset_removed_runtime_properties: Cell::new(false),
        });
        drop(allocation_phase);
        let binding_phase = context.startup_phase("node.bind.properties");
        // Only the allocation-only path guarantees that absent common slots
        // are untouched defaults. Full rebinds clear omitted values and their
        // dependencies; sparse imported-settings patches carry explicit resets.
        template.base().bind_properties_with_mode(
            &res,
            if legacy_initialization {
                CommonPropertiesBindMode::Existing
            } else {
                CommonPropertiesBindMode::FreshDefaults
            },
        );
        if legacy_initialization {
            let common_properties = Rc::clone(&*borrow!(res.common_properties));
            *res.selector_metadata.borrow_mut() =
                RuntimeSelectorMetadata::from_base(template.base(), &common_properties, &res.stack);
        }
        drop(binding_phase);
        let scope_phase = context.startup_phase("node.scope");
        res.refresh_properties_scope(&template);
        drop(scope_phase);
        let _listeners_phase = context.startup_phase("node.bind.listeners");
        res.bind_selector_classes_listener(context);
        res.bind_occlusion_listener(context);
        res.bind_children_listener(context);
        res.bind_subtree_layout_hull(context);
        res
    }

    pub fn recreate_with_new_data(
        self: &Rc<Self>,
        template: Rc<dyn InstanceNode>,
        context: &Rc<RuntimeContext>,
    ) {
        let _graph = context.property_graph.enter();
        let _scope = self.property_binding_scope.borrow().enter();
        // A replacement may change bindings or clipping dependencies. Revoke the
        // old generation before it can receive more of a frozen event batch.
        context.outside_clicks.borrow_mut().remove(self.id);
        context.unregister_viewport_proximity(self.id.to_u32());
        let previous = self.stores.has_providers().then(|| {
            borrow!(self.properties_scope)
                .iter()
                .filter(|(name, _)| !name.starts_with('@'))
                .map(|(name, value)| (name.clone(), value.get_untyped_property().get_id()))
                .collect::<HashMap<_, _>>()
        });
        self.replace_instance_for_settings(Rc::clone(&template), context);
        template.base().bind_properties(self);
        self.refresh_properties_scope(&template);
        if let Some(previous) = previous {
            // Stores can retain any exposed property handle. Recreate the
            // provider and its consumers if a template edit changes an alias.
            let current: HashMap<_, _> = borrow!(self.properties_scope)
                .iter()
                .filter(|(name, _)| !name.starts_with('@'))
                .map(|(name, value)| (name.clone(), value.get_untyped_property().get_id()))
                .collect();
            if current != previous {
                self.fully_recreate_with_new_data(template, context);
                return;
            }
        }
        let common_properties = Rc::clone(&*borrow!(self.common_properties));
        *self.selector_metadata.borrow_mut() =
            RuntimeSelectorMetadata::from_base(template.base(), &common_properties, &self.stack);
        self.refresh_properties_scope(&template);
        self.bind_selector_classes_listener(context);
        self.reapply_runtime_settings(context);
        context.rebind_root_camera(self);
        self.bind_to_parent_bounds(context);
        self.bind_occlusion_listener(context);
        self.mark_non_reactive_update_subtree_dirty();
        if self.attached.get() > 0 {
            context.mark_occlusion_dirty_for_node(self.id.to_u32());
            context.set_canvas_dirty(self.occlusion.get().render_layer_id);
            context.refresh_scene_lighting_node(self);
            context.viewport_structure_changed();
            context.outside_clicks.borrow_mut().register(self);
            context.register_viewport_proximity(self);
            context.invalidate_scene_geometry(self.id.to_u32());
        }
    }

    pub fn fully_recreate_with_new_data(
        self: &Rc<Self>,
        template: Rc<dyn InstanceNode>,
        context: &Rc<RuntimeContext>,
    ) {
        let _graph = context.property_graph.enter();
        let _scope = self.property_binding_scope.borrow().enter();
        let restart = context.preparation_for(self);
        Rc::clone(self).recurse_unmount(context);
        self.replace_instance_for_settings(template, context);
        self.prepare_remount(context);
        let _scope = self.property_binding_scope.borrow().enter();

        self.bind_to_parent_bounds(context);
        self.mark_non_reactive_update_subtree_dirty();
        context.mark_occlusion_dirty_for_node(self.id.to_u32());
        if let Some(restart) = restart {
            restart.schedule(self, context);
            return;
        }
        Rc::clone(self).recurse_mount(context);
        context.rebind_root_camera(self);
        context.drain_node_effects();
        self.recurse_emit_mount_updates();
    }

    fn prepare_remount(self: &Rc<Self>, context: &Rc<RuntimeContext>) {
        // A projected node may be reused before its previous graph has drained.
        self.finish_retirement(self.mount_epoch.get());
        let template = Rc::clone(&*borrow!(self.instance_node));
        let new_expanded_node = Self::new(
            template.clone(),
            Rc::clone(&self.stack),
            context,
            Weak::clone(&self.containing_component),
            Weak::clone(&self.template_parent),
        );
        *self.property_binding_scope.borrow_mut() =
            new_expanded_node.property_binding_scope.borrow().clone();
        let _scope = self.property_binding_scope.borrow().enter();
        *borrow_mut!(self.instance_node) = Rc::clone(&*borrow!(new_expanded_node.instance_node));
        *borrow_mut!(self.properties) = Rc::clone(&*borrow!(new_expanded_node.properties));
        *borrow_mut!(self.properties_scope) = borrow!(new_expanded_node.properties_scope).clone();
        *borrow_mut!(self.common_properties) =
            Rc::clone(&*borrow!(new_expanded_node.common_properties));
        *self.selector_metadata.borrow_mut() = new_expanded_node.selector_metadata.borrow().clone();
        self.occlusion.set(Default::default());

        self.bind_to_parent_bounds(context);
        self.bind_selector_classes_listener(context);
        self.bind_occlusion_listener(context);
        self.bind_children_listener(context);
        self.bind_subtree_layout_hull(context);
        self.stores.mount(self.template_parent.upgrade().as_deref());
    }

    fn recurse_emit_mount_updates(self: &Rc<Self>) {
        // `fully_recreate_with_new_data` can remount native-backed nodes after the main
        // update traversal has already consumed `changed_listener`. Emit the initial
        // native updates here so the chassis does not paint a frame with skeletal defaults.
        self.changed_listener.get();
        self.occlusion_listener.get();
        for child in self.children.get().iter() {
            child.recurse_emit_mount_updates();
        }
        for child in borrow!(self.sidecar_children).iter() {
            child.recurse_emit_mount_updates();
        }
    }

    fn refresh_properties_scope(self: &Rc<Self>, template: &Rc<dyn InstanceNode>) {
        let common_properties = Rc::clone(&*borrow!(self.common_properties));
        let mut refreshed_scope = borrow!(*common_properties).retrieve_property_scope();
        refreshed_scope.extend(
            template
                .base()
                .properties_scope
                .build(Rc::clone(&*borrow!(self.properties))),
        );
        *borrow_mut!(self.properties_scope) = refreshed_scope;
    }

    /// Returns whether this node is a descendant of the ExpandedNode described by `other_expanded_node_id` (id)
    /// Currently requires traversing linked list of ancestry, incurring a O(log(n)) cost for a tree of `n` elements.
    /// This could be mitigated with caching/memoization, perhaps by storing a HashSet on each ExpandedNode describing its ancestry chain.
    pub fn is_descendant_of(&self, other_expanded_node_id: &ExpandedNodeIdentifier) -> bool {
        if let Some(parent) = borrow!(self.render_parent).upgrade() {
            // We have a parent — if it matches the ID, this node is indeed an ancestor of other_expanded_node_id.  Otherwise, recurse upward.
            if parent.id.eq(other_expanded_node_id) {
                true
            } else {
                parent.is_descendant_of(other_expanded_node_id)
            }
        } else {
            false
        }
    }

    pub fn create_children_detached(
        self: &Rc<Self>,
        templates: impl IntoIterator<Item = (Rc<dyn InstanceNode>, Rc<RuntimePropertiesStackFrame>)>,
        context: &Rc<RuntimeContext>,
        template_parent: &Weak<ExpandedNode>,
    ) -> Vec<Rc<ExpandedNode>> {
        let containing_component = if borrow!(self.instance_node).base().flags().is_component {
            Rc::downgrade(&self)
        } else {
            Weak::clone(&self.containing_component)
        };

        let mut children = Vec::new();

        for (template, env) in templates {
            children.push(Self::new(
                template,
                env,
                context,
                Weak::clone(&containing_component),
                Weak::clone(&template_parent),
            ));
        }
        children
    }

    pub(crate) fn create_conditional_child(
        self: &Rc<Self>,
        template: &Rc<dyn InstanceNode>,
        context: &Rc<RuntimeContext>,
    ) -> Rc<Self> {
        let _work = context.profile_node_work(self.id.to_u32(), "conditional child construction");
        Self::new(
            Rc::clone(template),
            Rc::clone(&self.stack),
            context,
            self.containing_component.clone(),
            Rc::downgrade(self),
        )
    }

    pub(crate) fn current_attached_children(&self) -> Vec<Rc<ExpandedNode>> {
        borrow!(self.mounted_children).clone()
    }

    /// Presentation/dirty-walk children. During incremental startup this reads
    /// only mounted attachments, without forcing reactive structural expansion.
    pub fn presentation_children(&self, context: &RuntimeContext) -> Vec<Rc<ExpandedNode>> {
        let mut children = self.placed_children(context);
        context.deferred.project_loaders(&mut children);
        let mut children = context.flight_children(self, children);
        children.retain(|child| {
            !child.admission_parked.get() && !child.is_preparing() && !context.interrupted(child)
        });
        children
    }

    // Occlusion owns the coverage records while it walks. Resolving reactive
    // children here could unmount a branch and re-enter those same records.
    pub(crate) fn mounted_presentation_children(
        &self,
        context: &RuntimeContext,
    ) -> Vec<Rc<ExpandedNode>> {
        let mut children = context.placed_children_with(
            self,
            self.mounted_presentation_candidates(context),
            Self::mounted_presentation_children,
        );
        context.deferred.project_loaders(&mut children);
        let mut children = context.flight_children(self, children);
        children.retain(|child| !child.admission_parked.get() && !child.is_preparing());
        children
    }

    fn mounted_presentation_candidates(&self, context: &RuntimeContext) -> Vec<Rc<ExpandedNode>> {
        borrow!(self.mounted_children)
            .iter()
            // A split owner has a position before it has code. Keep that
            // position until project_loaders inserts its attached indicator.
            // Presentation filters out the preparing owner itself below.
            .filter(|child| {
                child.attached.get() > 0
                    || (child.is_preparing() && context.deferred.has_indicator(child.id))
            })
            .cloned()
            .collect()
    }

    fn placed_children(&self, context: &RuntimeContext) -> Vec<Rc<ExpandedNode>> {
        let children = if context.startup.borrow().is_active() {
            self.mounted_presentation_candidates(context)
        } else {
            self.children.get()
        };
        context.placed_children(self, children)
    }

    /// Current destination tree, independent of temporary animation presentation.
    pub(crate) fn logical_children(&self, context: &RuntimeContext) -> Vec<Rc<ExpandedNode>> {
        let mut children = self.placed_children(context);
        // A pending route has neither an intrinsic nor an explicit layout
        // reservation in the current outlet. Its own descendants still get
        // top-down bounds. An authored Deferred may reserve explicit axes.
        if !self.is_preparing() && context.has_deferred_mounts() {
            children.retain(|child| !child.is_pending_route(context));
        }
        children
    }

    pub(crate) fn rescue_exiting_child_matching(
        self: &Rc<Self>,
        predicate: impl Fn(&Rc<ExpandedNode>) -> bool,
    ) -> Option<Rc<ExpandedNode>> {
        let position = borrow!(self.exiting_children).iter().position(predicate)?;
        let child = borrow_mut!(self.exiting_children).remove(position);
        child
            .exit_retention_generation
            .set(child.exit_retention_generation.get().wrapping_add(1));
        borrow_mut!(self.exiting_child_generations).remove(&child.id);
        if borrow!(self.exiting_children).is_empty() {
            self.exit_cleanup_active.set(false);
            self.exit_cleanup_listener
                .replace_with(LocalProperty::new_with_name((), "exit transition cleanup"));
        }
        Some(child)
    }

    fn sync_mounted_children_from_active_and_exiting(
        &self,
        context: &RuntimeContext,
    ) -> Vec<Rc<ExpandedNode>> {
        let active_children = borrow!(self.active_children).clone();
        let exiting_children = borrow!(self.exiting_children).clone();
        if !self
            .active_children_view
            .read(|old| Self::same_children(old, &active_children))
        {
            self.active_children_view.set(active_children.clone());
        }
        if !self
            .exiting_children_view
            .read(|old| Self::same_children(old, &exiting_children))
        {
            self.exiting_children_view.set(exiting_children.clone());
        }
        let has_exits = !exiting_children.is_empty();
        let mut combined = exiting_children;
        combined.extend(active_children);
        if has_exits {
            context.deferred.order_route_exits(&mut combined);
        }
        let mut mounted = borrow_mut!(self.mounted_children);
        context.overlay_children_changing(&mounted, &combined);
        // A deferred mount can run before the next cutoff drain. Wake
        // discovery when the order of possible imports changes, including
        // keyed reorders. Leave pending child selection to its evaluator.
        if self.import_children.borrow().is_some()
            && (context.startup.borrow().is_active() || context.has_deferred_mounts())
            && Self::import_branches(&mounted)
                .map(Rc::as_ptr)
                .ne(Self::import_branches(&combined).map(Rc::as_ptr))
        {
            self.invalidate_settings_source();
        }
        *mounted = combined.clone();
        combined
    }

    pub(crate) fn accepts_pending_child(&self, child: &Rc<Self>) -> bool {
        self.attached.get() > 0 && Self::has_child(&borrow!(self.active_children), child)
    }

    pub(crate) fn finish_pending_child(
        self: &Rc<Self>,
        child: &Rc<Self>,
        context: &Rc<RuntimeContext>,
    ) {
        // attach_children already installed this child's place in the active
        // and exiting lists. Only its eligibility for presentation changes here.
        context.authored_order_changed(self);
        child.trigger_bound_enter_transitions_for_mounted_sources_recursive(context);
        context.mark_occlusion_dirty_for_branch(self.id, child);
    }

    fn has_child(children: &[Rc<ExpandedNode>], target: &Rc<ExpandedNode>) -> bool {
        children.iter().any(|child| Rc::ptr_eq(child, target))
    }

    fn same_children(a: &[Rc<ExpandedNode>], b: &[Rc<ExpandedNode>]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| Rc::ptr_eq(a, b))
    }

    fn detach_child_for_reparent(&self, target: &Rc<ExpandedNode>, context: &RuntimeContext) {
        let mut removed = false;
        {
            let active_children = &mut *borrow_mut!(self.active_children);
            let old_len = active_children.len();
            active_children.retain(|child| !Rc::ptr_eq(child, target));
            removed |= active_children.len() != old_len;
        }
        {
            let exiting_children = &mut *borrow_mut!(self.exiting_children);
            let old_len = exiting_children.len();
            exiting_children.retain(|child| !Rc::ptr_eq(child, target));
            removed |= exiting_children.len() != old_len;
        }
        if removed {
            self.sync_mounted_children_from_active_and_exiting(context);
            context.authored_order_changed(self);
            self.mark_non_reactive_update_subtree_dirty();
        }
    }

    fn template_node_identifier(&self) -> Option<UniqueTemplateNodeIdentifier> {
        borrow!(self.instance_node)
            .base()
            .template_node_identifier
            .clone()
    }

    fn transition_source_matches(
        sources: &[UniqueTemplateNodeIdentifier],
        own_identifier: Option<&UniqueTemplateNodeIdentifier>,
        requested_source: Option<&UniqueTemplateNodeIdentifier>,
    ) -> bool {
        if let Some(source) = requested_source {
            return sources.contains(source);
        }
        if sources.is_empty() {
            return true;
        }
        own_identifier
            .map(|identifier| sources.contains(identifier))
            .unwrap_or(false)
    }

    fn has_exit_transition_for_source(
        &self,
        requested_source: Option<&UniqueTemplateNodeIdentifier>,
    ) -> bool {
        let instance_node = borrow!(self.instance_node);
        let transition_config = instance_node.base().transition_config();
        transition_config.has_exit
            && Self::transition_source_matches(
                &transition_config.exit_sources,
                instance_node.base().template_node_identifier.as_ref(),
                requested_source,
            )
    }

    fn mark_non_reactive_update_subtree_dirty(&self) {
        if self.subtree_requires_non_reactive_update.replace(true) {
            return;
        }
        self.wake_update_parent();
    }

    fn wake_update_parent(&self) {
        // Updates traverse authored children even when an overlay escapes
        // its parent's geometry. Sidecars have only a render parent.
        let parent = self
            .authored_attachment
            .borrow()
            .as_ref()
            .and_then(|attachment| attachment.parent.upgrade())
            .or_else(|| self.render_parent_node());
        if let Some(parent) = parent {
            parent.mark_non_reactive_update_subtree_dirty();
        }
    }

    fn start_self_enter_transition_for_source(
        self: &Rc<Self>,
        context: &Rc<RuntimeContext>,
        requested_source: Option<&UniqueTemplateNodeIdentifier>,
    ) -> bool {
        // After the first viewport is staged, later mounts also need their
        // initial @in pose. The held presentation clock prevents advancement.
        if self.is_preparing()
            || (context.presentation_held.get() && !context.presentation_entry_prepared.get())
        {
            return false;
        }
        let instance_node = borrow!(self.instance_node);
        let transition_config = instance_node.base().transition_config();
        if !transition_config.has_enter
            || !Self::transition_source_matches(
                &transition_config.enter_sources,
                instance_node.base().template_node_identifier.as_ref(),
                requested_source,
            )
        {
            return false;
        }
        drop(instance_node);
        self.begin_transition_run(context, TRANSITION_PHASE_ENTER);
        self.exit_started_millis.set(None);
        self.exit_timeout_warning_emitted.set(false);
        self.enable_enter_cleanup_listener(context);
        true
    }

    fn start_self_enter_transition(self: &Rc<Self>, context: &Rc<RuntimeContext>) {
        let started = self.start_self_enter_transition_for_source(context, None);
        if started {
            if let Some(source) = self.template_node_identifier() {
                self.start_bound_enter_transitions(context, &source);
            }
        }
    }

    fn start_self_exit_transition_for_source(
        self: &Rc<Self>,
        context: &Rc<RuntimeContext>,
        requested_source: Option<&UniqueTemplateNodeIdentifier>,
    ) -> bool {
        if !self.has_exit_transition_for_source(requested_source) {
            return false;
        }
        self.begin_transition_run(context, TRANSITION_PHASE_EXIT);
        self.disable_enter_cleanup_listener();
        self.exit_started_millis
            .set(Some((context.shared_globals().get_elapsed_millis)()));
        self.exit_timeout_warning_emitted.set(false);
        true
    }

    fn start_self_exit_transition(self: &Rc<Self>, context: &Rc<RuntimeContext>) -> bool {
        let started = self.start_self_exit_transition_for_source(context, None);
        if started {
            if let Some(source) = self.template_node_identifier() {
                self.start_bound_exit_transitions(context, &source);
            }
        }
        started
    }

    fn begin_transition_run(self: &Rc<Self>, context: &Rc<RuntimeContext>, phase: u64) {
        let previous_phase = self.transition_phase.get();
        let is_takeover = matches!(
            (previous_phase, phase),
            (TRANSITION_PHASE_ENTER, TRANSITION_PHASE_EXIT)
                | (TRANSITION_PHASE_EXIT, TRANSITION_PHASE_ENTER)
        );
        self.transition_origin_frame
            .set(context.shared_globals().elapsed_frames.get());
        self.transition_origin_millis
            .set(context.shared_globals().elapsed_millis.get());
        self.transition_takeover.set(is_takeover);
        self.transition_generation
            .set(self.transition_generation.get().wrapping_add(1));
        self.activate_transition_clock(context);
        self.transition_phase.set(phase);
        let classes = self.selector_metadata.borrow().classes.get();
        if is_takeover && self.transition_selector_classes.borrow().as_ref() == Some(&classes) {
            // The bound tracks already observe phase and generation. Rebuilding
            // them here loses their last sampled value before a reversal.
            return;
        }
        *self.transition_selector_classes.borrow_mut() = Some(classes);
        self.reset_removed_runtime_properties.set(true);
        self.reapply_runtime_settings(context);
    }

    fn activate_transition_clock(&self, context: &Rc<RuntimeContext>) {
        let elapsed_frames = context.shared_globals().elapsed_frames.clone();
        let origin_frame = self.transition_origin_frame.clone();
        let elapsed_frames_for_playhead = elapsed_frames.clone();
        let origin_frame_for_playhead = origin_frame.clone();
        self.transition_playhead
            .replace_with(LocalProperty::computed_with_name(
                move || {
                    elapsed_frames_for_playhead
                        .get()
                        .saturating_sub(origin_frame_for_playhead.get()) as f64
                },
                &[elapsed_frames.untyped(), origin_frame.untyped()],
                "transition playhead",
            ));

        let elapsed_millis = context.shared_globals().elapsed_millis.clone();
        let origin_millis = self.transition_origin_millis.clone();
        let elapsed_millis_for_playhead = elapsed_millis.clone();
        let origin_millis_for_playhead = origin_millis.clone();
        self.transition_playhead_millis
            .replace_with(LocalProperty::computed_with_name(
                move || {
                    elapsed_millis_for_playhead
                        .get()
                        .saturating_sub(origin_millis_for_playhead.get()) as f64
                },
                &[elapsed_millis.untyped(), origin_millis.untyped()],
                "transition playhead millis",
            ));
    }

    fn deactivate_transition_clock(&self) {
        self.transition_playhead
            .replace_with_literal(0.0, Some("transition playhead"));
        self.transition_playhead_millis
            .replace_with_literal(0.0, Some("transition playhead millis"));
    }

    fn start_bound_enter_transitions(
        self: &Rc<Self>,
        context: &Rc<RuntimeContext>,
        source: &UniqueTemplateNodeIdentifier,
    ) {
        if let Some(containing_component) = self.containing_component.upgrade() {
            containing_component.start_descendant_enter_transitions_for_source(context, source);
        }
    }

    fn start_bound_exit_transitions(
        self: &Rc<Self>,
        context: &Rc<RuntimeContext>,
        source: &UniqueTemplateNodeIdentifier,
    ) {
        if let Some(containing_component) = self.containing_component.upgrade() {
            containing_component.start_descendant_exit_transitions_for_source(context, source);
        }
    }

    fn start_descendant_enter_transitions_for_source(
        self: &Rc<Self>,
        context: &Rc<RuntimeContext>,
        source: &UniqueTemplateNodeIdentifier,
    ) {
        for child in borrow!(self.mounted_children).iter() {
            child.start_enter_transition_for_source_recursive(context, source);
        }
        for child in borrow!(self.sidecar_children).iter() {
            child.start_enter_transition_for_source_recursive(context, source);
        }
    }

    fn start_descendant_exit_transitions_for_source(
        self: &Rc<Self>,
        context: &Rc<RuntimeContext>,
        source: &UniqueTemplateNodeIdentifier,
    ) {
        for child in borrow!(self.mounted_children).iter() {
            child.start_exit_transition_for_source_recursive(context, source);
        }
        for child in borrow!(self.sidecar_children).iter() {
            child.start_exit_transition_for_source_recursive(context, source);
        }
    }

    fn start_enter_transition_for_source_recursive(
        self: &Rc<Self>,
        context: &Rc<RuntimeContext>,
        source: &UniqueTemplateNodeIdentifier,
    ) {
        if self.template_node_identifier().as_ref() != Some(source) {
            self.start_self_enter_transition_for_source(context, Some(source));
        }
        for child in borrow!(self.mounted_children).iter() {
            child.start_enter_transition_for_source_recursive(context, source);
        }
        for child in borrow!(self.sidecar_children).iter() {
            child.start_enter_transition_for_source_recursive(context, source);
        }
    }

    fn trigger_bound_enter_transitions_for_mounted_sources_recursive(
        self: &Rc<Self>,
        context: &Rc<RuntimeContext>,
    ) {
        if let Some(source) = self.template_node_identifier() {
            let should_trigger = {
                let instance_node = borrow!(self.instance_node);
                instance_node
                    .base()
                    .transition_config()
                    .enter_sources
                    .contains(&source)
            };
            if should_trigger {
                self.start_bound_enter_transitions(context, &source);
            }
        }
        for child in borrow!(self.mounted_children).iter() {
            child.trigger_bound_enter_transitions_for_mounted_sources_recursive(context);
        }
        for child in borrow!(self.sidecar_children).iter() {
            child.trigger_bound_enter_transitions_for_mounted_sources_recursive(context);
        }
    }

    fn start_exit_transition_for_source_recursive(
        self: &Rc<Self>,
        context: &Rc<RuntimeContext>,
        source: &UniqueTemplateNodeIdentifier,
    ) {
        if self.template_node_identifier().as_ref() != Some(source) {
            self.start_self_exit_transition_for_source(context, Some(source));
        }
        for child in borrow!(self.mounted_children).iter() {
            child.start_exit_transition_for_source_recursive(context, source);
        }
        for child in borrow!(self.sidecar_children).iter() {
            child.start_exit_transition_for_source_recursive(context, source);
        }
    }

    pub(crate) fn start_exit_transition_tree(
        self: &Rc<Self>,
        context: &Rc<RuntimeContext>,
    ) -> bool {
        let mode = self.exit_mode(context);
        let _batch = (mode == UnmountMode::RetireBindings).then(|| context.batch_mask_removals());
        self.start_branch_exit(context, mode)
    }

    fn start_branch_exit(self: &Rc<Self>, context: &Rc<RuntimeContext>, mode: UnmountMode) -> bool {
        if self.is_preparing() || self.attached.get() == 0 {
            return false;
        }
        let mut started = self.start_self_exit_transition(context);
        for child in borrow!(self.mounted_children).iter() {
            if child.is_preparing() {
                // Cancel unseen work now. A large offscreen prefix can cost as
                // much to dispose as the visible part of the departing page.
                context.interrupt_preparation(child, mode);
                continue;
            }
            started |= child.start_branch_exit(context, mode);
        }
        started
    }

    pub(crate) fn start_enter_transition_tree(
        self: &Rc<Self>,
        context: &Rc<RuntimeContext>,
    ) -> bool {
        if self.is_preparing() || self.attached.get() == 0 {
            return false;
        }
        let was_exiting = self.transition_phase.get() == TRANSITION_PHASE_EXIT;
        let started_here = self.start_self_enter_transition_for_source(context, None);
        if was_exiting && !started_here {
            self.transition_phase.set(TRANSITION_PHASE_IDLE);
            self.transition_takeover.set(false);
            self.deactivate_transition_clock();
            self.exit_started_millis.set(None);
            self.transition_selector_classes.borrow_mut().take();
            self.reset_removed_runtime_properties.set(true);
            self.reapply_runtime_settings(context);
        }
        context.outside_clicks.borrow_mut().register(self);
        let mut started = started_here;
        for child in borrow!(self.mounted_children).iter() {
            if child.attached.get() == 0 {
                if let Some(restart) = context.take_interrupted(child) {
                    if child.stores.is_closed() {
                        child.prepare_remount(context);
                    }
                    restart.schedule(child, context);
                    continue;
                }
            }
            started |= child.start_enter_transition_tree(context);
        }
        if started_here {
            if let Some(source) = self.template_node_identifier() {
                self.start_bound_enter_transitions(context, &source);
            }
        }
        started
    }

    fn retain_exiting_child(
        self: &Rc<Self>,
        child: Rc<ExpandedNode>,
        context: &Rc<RuntimeContext>,
    ) {
        if Self::has_child(&borrow!(self.exiting_children), &child) {
            return;
        }
        let generation = child.exit_retention_generation.get().wrapping_add(1);
        child.exit_retention_generation.set(generation);
        borrow_mut!(self.exiting_child_generations).insert(child.id, generation);
        context.outside_clicks.borrow_mut().retire_subtree(&child);
        borrow_mut!(self.exiting_children).push(child);
        self.enable_exit_cleanup_listener(context);
    }

    fn self_exit_transition_complete(&self, context: &Rc<RuntimeContext>) -> bool {
        if self.transition_phase.get() != TRANSITION_PHASE_EXIT {
            return true;
        }
        let instance_node = borrow!(self.instance_node);
        let base = instance_node.base();
        let transition_config = base.transition_config().clone();
        let template_node_identifier = base.template_node_identifier.clone();
        let template_node_type_id = base.template_node_type_id.clone();
        drop(instance_node);
        let duration_complete = self.transition_duration_complete(
            transition_config.exit_frame_count,
            transition_config.exit_millis_count,
            &transition_config.exit_dynamic_durations,
        );
        let timeout_complete = self
            .exit_started_millis
            .get()
            .map(|started| {
                (context.shared_globals().get_elapsed_millis)().saturating_sub(started)
                    >= transition_config.timeout_ms as u128
            })
            .unwrap_or(false);
        if timeout_complete
            && !duration_complete
            && !self.exit_timeout_warning_emitted.replace(true)
        {
            log::warn!(
                "Exit transition timed out after {}ms and will be truncated for node {:?}{}{}. Check @out/@transition duration, percent keyframes, and dynamic duration expressions.",
                transition_config.timeout_ms,
                self.id,
                template_node_identifier
                    .as_ref()
                    .map(|identifier| format!(" template={}", identifier))
                    .unwrap_or_default(),
                template_node_type_id
                    .as_ref()
                    .map(|type_id| format!(" type={}", type_id))
                    .unwrap_or_default(),
            );
        }
        duration_complete || timeout_complete
    }

    fn transition_duration_complete(
        &self,
        frame_count: u64,
        millis_count: Option<u64>,
        dynamic_durations: &[ValueDefinition],
    ) -> bool {
        let mut frame_count = frame_count as f64;
        let mut millis_count = millis_count.map(|value| value as f64).unwrap_or_default();
        let mut unresolved_dynamic_duration = false;

        for duration_definition in dynamic_durations {
            match evaluate_timeline_duration(duration_definition, &self.stack) {
                Some(duration) if duration.is_frame_based() => {
                    frame_count = frame_count.max(duration.as_frames_f64().max(0.0).ceil());
                }
                Some(duration) => {
                    millis_count = millis_count.max(duration.as_milliseconds_f64().max(0.0).ceil());
                }
                None => unresolved_dynamic_duration = true,
            }
        }

        if unresolved_dynamic_duration
            && frame_count <= f64::EPSILON
            && millis_count <= f64::EPSILON
        {
            frame_count = 100.0;
        }

        let frame_complete =
            frame_count <= f64::EPSILON || self.transition_playhead.get() >= frame_count;
        let millis_complete =
            millis_count <= f64::EPSILON || self.transition_playhead_millis.get() >= millis_count;
        frame_complete && millis_complete
    }

    fn self_enter_transition_complete(&self) -> bool {
        if self.transition_phase.get() != TRANSITION_PHASE_ENTER {
            return true;
        }
        let instance_node = borrow!(self.instance_node);
        let transition_config = instance_node.base().transition_config().clone();
        drop(instance_node);
        self.transition_duration_complete(
            transition_config.enter_frame_count,
            transition_config.enter_millis_count,
            &transition_config.enter_dynamic_durations,
        )
    }

    fn enable_enter_cleanup_listener(self: &Rc<Self>, context: &Rc<RuntimeContext>) {
        if self.enter_cleanup_active.get() {
            return;
        }
        self.enter_cleanup_active.set(true);
        let weak_self = Rc::downgrade(self);
        let runtime_context = Rc::clone(context);
        let elapsed_frames = context.shared_globals().elapsed_frames.clone();
        let elapsed_frames_dep = elapsed_frames.untyped();
        self.enter_cleanup_listener
            .replace_with(LocalProperty::computed_with_name(
                move || {
                    let _ = elapsed_frames.get();
                    if let Some(node) = weak_self.upgrade() {
                        node.complete_self_enter_transition_if_needed(&runtime_context);
                    }
                },
                &[elapsed_frames_dep],
                "enter transition cleanup",
            ));
        context.register_expanded_node_effect_property_named(
            self,
            &self.enter_cleanup_listener,
            "enter transition cleanup",
        );
    }

    fn complete_self_enter_transition_if_needed(self: &Rc<Self>, context: &Rc<RuntimeContext>) {
        if !self.enter_cleanup_active.get() {
            return;
        }
        if self.transition_phase.get() != TRANSITION_PHASE_ENTER {
            self.disable_enter_cleanup_listener();
            return;
        }
        if self.self_enter_transition_complete() {
            self.transition_phase.set(TRANSITION_PHASE_IDLE);
            self.deactivate_transition_clock();
            self.disable_enter_cleanup_listener();
            self.transition_selector_classes.borrow_mut().take();
            self.reset_removed_runtime_properties.set(true);
            self.reapply_runtime_settings(context);
        }
    }

    fn disable_enter_cleanup_listener(&self) {
        self.enter_cleanup_active.set(false);
        self.enter_cleanup_listener
            .replace_with(LocalProperty::new_with_name((), "enter transition cleanup"));
    }

    pub(crate) fn exit_transition_tree_complete(
        self: &Rc<Self>,
        context: &Rc<RuntimeContext>,
    ) -> bool {
        self.self_exit_transition_complete(context)
            && borrow!(self.mounted_children)
                .iter()
                .all(|child| child.exit_transition_tree_complete(context))
    }

    fn enable_exit_cleanup_listener(self: &Rc<Self>, context: &Rc<RuntimeContext>) {
        if self.exit_cleanup_active.get() {
            return;
        }
        self.exit_cleanup_active.set(true);
        let weak_self = Rc::downgrade(self);
        let cloned_context = Rc::clone(context);
        let elapsed_frames = context.shared_globals().elapsed_frames.clone();
        let elapsed_frames_dep = elapsed_frames.untyped();
        self.exit_cleanup_listener
            .replace_with(LocalProperty::computed_with_name(
                move || {
                    let _ = elapsed_frames.get();
                    if let Some(node) = weak_self.upgrade() {
                        node.prune_completed_exit_children(&cloned_context);
                    }
                },
                &[elapsed_frames_dep],
                "exit transition cleanup",
            ));
        context.register_expanded_node_effect_property_named(
            self,
            &self.exit_cleanup_listener,
            "exit transition cleanup",
        );
    }

    fn prune_completed_exit_children(self: &Rc<Self>, context: &Rc<RuntimeContext>) {
        let exiting = std::mem::take(&mut *borrow_mut!(self.exiting_children));
        if exiting.is_empty() {
            self.exit_cleanup_active.set(false);
            self.exit_cleanup_listener
                .replace_with(LocalProperty::new_with_name((), "exit transition cleanup"));
            return;
        }

        let previous_count = exiting.len();
        let mut retained = Vec::with_capacity(previous_count);
        let active = borrow!(self.active_children).clone();
        for child in exiting {
            let expected_generation = borrow_mut!(self.exiting_child_generations).remove(&child.id);
            if Self::has_child(&active, &child)
                || expected_generation != Some(child.exit_retention_generation.get())
            {
                continue;
            }
            if child.exit_transition_tree_complete(context) {
                child.release_exited_branch(context);
            } else {
                borrow_mut!(self.exiting_child_generations)
                    .insert(child.id, child.exit_retention_generation.get());
                retained.push(child);
            }
        }
        // This pass only filters the existing list, preserving identity and order.
        // Advancing an exit clock alone must not invalidate scene topology.
        let membership_changed = retained.len() != previous_count;
        *borrow_mut!(self.exiting_children) = retained;
        if membership_changed {
            self.sync_mounted_children_from_active_and_exiting(context);
            // `children` is computed for control-flow nodes. A direct write here can
            // mark a pending branch update clean if cleanup and selection change in
            // the same frame, so invalidate it and let its evaluator reconcile.
            self.children.invalidate();
            context.mark_occlusion_dirty_for_node(self.id.to_u32());
        }

        if borrow!(self.exiting_children).is_empty() {
            self.exit_cleanup_active.set(false);
            self.exit_cleanup_listener
                .replace_with(LocalProperty::new_with_name((), "exit transition cleanup"));
        }
    }

    pub fn attach_children(
        self: &Rc<Self>,
        new_children: Vec<Rc<ExpandedNode>>,
        context: &Rc<RuntimeContext>,
        parent_frame: &LocalProperty<Option<ExpandedNodeIdentifier>>,
    ) -> Vec<Rc<ExpandedNode>> {
        self.attach_children_with_liquid_glass_scope(
            new_children,
            context,
            parent_frame,
            &self.liquid_glass_scope,
        )
    }

    pub fn attach_children_with_liquid_glass_scope(
        self: &Rc<Self>,
        new_children: Vec<Rc<ExpandedNode>>,
        context: &Rc<RuntimeContext>,
        parent_frame: &LocalProperty<Option<ExpandedNodeIdentifier>>,
        liquid_glass_scope: &LocalProperty<Option<NativeLiquidGlassScope>>,
    ) -> Vec<Rc<ExpandedNode>> {
        let mut bindings_changed = false;
        for child in new_children.iter() {
            let previous_authored = child
                .authored_attachment
                .borrow()
                .as_ref()
                .and_then(|a| a.parent.upgrade());
            *child.authored_attachment.borrow_mut() =
                Some(crate::presentation::AuthoredAttachment {
                    parent: Rc::downgrade(self),
                    frame: parent_frame.clone(),
                    glass: liquid_glass_scope.clone(),
                });
            if child.instance_node.borrow().is_overlay() {
                if previous_authored.is_none() || child.attached.get() == 0 {
                    child.bind_overlay_root(context);
                }
                continue;
            }
            if context.is_transferred(child.id) {
                if let Some(previous) = previous_authored.filter(|p| p.id != self.id) {
                    previous.detach_child_for_reparent(child, context);
                }
                // Structural updates still own this child's lifetime and scope;
                // its current presentation attachment survives reconciliation.
                continue;
            }
            let previous_parent = borrow!(child.render_parent).upgrade();
            let parent_changed = previous_parent
                .as_ref()
                .is_some_and(|parent| parent.id != self.id);
            let is_reparented = child.attached.get() > 0 && parent_changed;
            if is_reparented {
                child.mark_canvas_subtree_dirty_for_reparent(context, true);
            }
            // Pending slot children also have one render parent. Leaving them in
            // the previous parent's list would publish them twice after mounting.
            if parent_changed {
                if let Some(previous_parent) = previous_parent.as_ref() {
                    previous_parent.detach_child_for_reparent(child, context);
                }
            }

            bindings_changed |=
                child.ensure_parent_bindings(self, context, parent_frame, liquid_glass_scope);
            if is_reparented {
                child.rebind_parent_bounds_for_mounted_subtree(context);
                child.mark_canvas_subtree_dirty_for_reparent(context, false);
            }
        }
        let initial_list =
            self.attached.get() != 0 && context.startup.borrow_mut().take_initial_list(self);
        // Reconciliation still evaluates item data and parent context before
        // this fast path. Exiting children remain managed by their cleanup lane.
        if Self::same_children(&borrow!(self.active_children), &new_children)
            && (self.attached.get() == 0
                || new_children
                    .iter()
                    .all(|child| child.attached.get() > 0 || context.is_detached(child.id)))
        {
            if bindings_changed {
                self.mark_non_reactive_update_subtree_dirty();
            }
            return self.current_attached_children();
        }
        let mut newly_mounted_children = Vec::new();
        if self.attached.get() > 0 {
            let epoch = self.mount_epoch.get();
            let old_active_children = borrow!(self.active_children).clone();
            for child in old_active_children.iter() {
                if Self::has_child(&new_children, child) {
                    continue;
                }
                if context.is_detached(child.id) {
                    Rc::clone(child).recurse_unmount(context);
                    continue;
                }
                if child.transition_phase.get() == TRANSITION_PHASE_EXIT {
                    if child.exit_transition_tree_complete(context) {
                        Rc::clone(child).release_exited_branch(context);
                    } else {
                        self.retain_exiting_child(Rc::clone(child), context);
                    }
                    continue;
                }
                if child.start_exit_transition_tree(context) {
                    self.retain_exiting_child(Rc::clone(child), context);
                } else {
                    Rc::clone(child).release_exited_branch(context);
                }
            }
            context.visible_groups.borrow_mut().branch_changed(self, &new_children);
            for child in new_children.iter() {
                if self.attached.get() == 0 || self.mount_epoch.get() != epoch {
                    break;
                }
                if context.is_detached(child.id) {
                    continue;
                }
                if !Self::has_child(&old_active_children, child) || child.attached.get() == 0 {
                    if child.attached.get() > 0 && !context.is_transferred(child.id) {
                        child.start_enter_transition_tree(context);
                    } else if child.attached.get() == 0 {
                        if !context.defer_initial_mount(self, child, initial_list)
                            && !context.defer_live_mount(self, child)
                        {
                            context.visible_groups.borrow_mut().immediate(self, child);
                            Rc::clone(child).recurse_mount(context);
                            newly_mounted_children.push(Rc::clone(child));
                        }
                    }
                }
            }
            // Setup can resolve an outer conditional and unmount this owner.
            // Its cleanup walked the previous list. Balance the unpublished
            // prefix here without overwriting a new lifetime or a slot transfer.
            if self.attached.get() == 0 || self.mount_epoch.get() != epoch {
                for child in new_children {
                    let ours = child
                        .authored_attachment
                        .borrow()
                        .as_ref()
                        .is_some_and(|a| a.parent.as_ptr() == Rc::as_ptr(self));
                    if ours && !self.accepts_pending_child(&child) {
                        child.recurse_unmount(context);
                    }
                }
                return self.current_attached_children();
            }
        }
        *borrow_mut!(self.active_children) = new_children;
        #[cfg(feature = "profiling")]
        crate::engine::startup::selection_capture::installed(context, self.id.to_u32());
        let mounted = self.sync_mounted_children_from_active_and_exiting(context);
        for child in newly_mounted_children {
            child.trigger_bound_enter_transitions_for_mounted_sources_recursive(context);
        }
        self.mark_non_reactive_update_subtree_dirty();
        context.authored_order_changed(self);
        mounted
    }

    pub fn attach_sidecar_children(
        self: &Rc<Self>,
        new_children: Vec<Rc<ExpandedNode>>,
        context: &Rc<RuntimeContext>,
        parent_frame: &LocalProperty<Option<ExpandedNodeIdentifier>>,
    ) -> Vec<Rc<ExpandedNode>> {
        for child in new_children.iter() {
            child.ensure_parent_bindings(self, context, parent_frame, &self.liquid_glass_scope);
        }
        *borrow_mut!(self.sidecar_children) = new_children.clone();
        self.invalidate_settings_source();
        self.mark_non_reactive_update_subtree_dirty();
        new_children
    }

    pub(crate) fn ensure_parent_bindings(
        self: &Rc<Self>,
        parent: &Rc<Self>,
        context: &Rc<RuntimeContext>,
        frame: &LocalProperty<Option<ExpandedNodeIdentifier>>,
        glass: &LocalProperty<Option<NativeLiquidGlassScope>>,
    ) -> bool {
        if let Some(owner) = parent.render_source_owner.get() {
            self.render_source_owner.set(Some(owner));
        }
        let properties = {
            let parent_cp = parent.get_common_properties();
            let parent_cp = borrow!(parent_cp);
            let cp = self.get_common_properties();
            let cp = borrow!(cp);
            vec![
                frame.untyped(),
                glass.untyped(),
                parent.suspended.untyped(),
                parent.transform_and_bounds.untyped(),
                #[cfg(feature = "3d")]
                parent.spatial_geometry.untyped(),
                parent.layout_bounds.untyped(),
                parent.computed_opacity.untyped(),
                parent.computed_opacity_scopes.untyped(),
                parent_cp.padding_x.untyped(),
                parent_cp.padding_y.untyped(),
                self.container_frame.frame().untyped(),
                self.measured_size.untyped(),
                cp._suspended.untyped(),
                cp.opacity.untyped(),
                cp.transform.untyped(),
                cp.width.untyped(),
                cp.height.untyped(),
                cp.x.untyped(),
                cp.y.untyped(),
                cp.anchor_x.untyped(),
                cp.anchor_y.untyped(),
                cp.scale_x.untyped(),
                cp.scale_y.untyped(),
                cp.skew_x.untyped(),
                cp.skew_y.untyped(),
                cp.rotate.untyped(),
                #[cfg(feature = "3d")]
                cp.rotate_x.untyped(),
                #[cfg(feature = "3d")]
                cp.rotate_y.untyped(),
                cp.z.untyped(),
            ]
        };
        let sources = ParentBindingSources {
            parent: parent.id,
            properties,
        };
        let same_parent = borrow!(self.render_parent)
            .upgrade()
            .is_some_and(|old| Rc::ptr_eq(&old, parent));
        if same_parent
            && borrow!(self.parent_binding_sources)
                .as_ref()
                .is_some_and(|old| old.same_as(&sources))
        {
            return false;
        }
        if self.attached.get() > 0 && context.viewport_dependency(self.id.to_u32()) {
            context.viewport_structure_changed();
        }
        if !same_parent && self.attached.get() != 0 {
            context.forget_admission_owner(self.id.to_u32());
        }
        *borrow_mut!(self.render_parent) = Rc::downgrade(parent);
        if !same_parent && self.branch_may_import() {
            let parent_may_import = if parent.instance_node.borrow().base().flags().is_component {
                parent.scope_may_import()
            } else {
                parent.branch_may_import()
            };
            if !parent_may_import {
                parent.widen_import_path(context);
            }
        }
        let frame = frame.clone();
        let deps = [frame.untyped()];
        self.parent_frame
            .replace_with_computed(move || frame.get(), &deps, None);
        let glass = glass.clone();
        let deps = [glass.untyped()];
        self.liquid_glass_scope
            .replace_with_computed(move || glass.get(), &deps, None);
        self.inherit_suspend(parent);
        self.bind_to_parent_bounds(context);
        *borrow_mut!(self.parent_binding_sources) = Some(sources);
        true
    }

    pub(super) fn bind_overlay_root(self: &Rc<Self>, context: &Rc<RuntimeContext>) {
        *self.render_parent.borrow_mut() = Weak::new();
        self.parent_frame.replace_with_literal(None, None);
        self.liquid_glass_scope.replace_with_literal(None, None);
        self.container_frame.set(None);
        let suspended = self.get_common_properties().borrow()._suspended.clone();
        let deps = [suspended.untyped()];
        self.suspended
            .replace_with_computed(move || suspended.get().unwrap_or(false), &deps, None);
        self.bind_to_parent_bounds(context);
    }

    pub(crate) fn rebind_parent_bounds_for_mounted_subtree(
        self: &Rc<Self>,
        context: &Rc<RuntimeContext>,
    ) {
        self.bind_to_parent_bounds(context);
        self.bind_occlusion_listener(context);
        let mounted_children =
            context.placed_children(self, borrow!(self.mounted_children).clone());
        for child in mounted_children {
            child.rebind_parent_bounds_for_mounted_subtree(context);
        }
        let sidecar_children = borrow!(self.sidecar_children).clone();
        for child in sidecar_children {
            child.rebind_parent_bounds_for_mounted_subtree(context);
        }
    }

    pub(crate) fn mark_canvas_subtree_dirty_for_reparent(
        self: &Rc<Self>,
        context: &Rc<RuntimeContext>,
        queue_retained_removal: bool,
    ) {
        let layer = self.occlusion.get().render_layer_id;
        context.set_canvas_dirty(layer);
        if self.uses_canvas_layer() {
            if queue_retained_removal {
                context.enqueue_canvas_node_removal(layer, self.id.to_u32());
            }
            context.mark_canvas_node_dirty(self.id);
        }
        context.mark_occlusion_dirty_for_node(self.id.to_u32());

        let mounted_children =
            context.placed_children(self, borrow!(self.mounted_children).clone());
        for child in mounted_children {
            child.mark_canvas_subtree_dirty_for_reparent(context, queue_retained_removal);
        }
        let sidecar_children = borrow!(self.sidecar_children).clone();
        for child in sidecar_children {
            child.mark_canvas_subtree_dirty_for_reparent(context, queue_retained_removal);
        }
    }

    fn bind_to_parent_bounds(self: &Rc<Self>, ctx: &Rc<RuntimeContext>) {
        let _phase = ctx.startup_phase("node.bind.parent");
        // Explicit reload/reparent rebuilds invalidate the attachment fast path.
        self.parent_binding_sources.borrow_mut().take();
        self.layout_binding_generation
            .set(self.layout_binding_generation.get().wrapping_add(1));
        #[cfg(feature = "3d")]
        if self.attached.get() > 0 {
            self.bind_motion_listener(ctx);
        }
        if let Some(parent) = self.render_parent_node() {
            ctx.logical_children_changed(&parent);
        }
        ctx.projected_membership_changed(self);
        self.subtree_layout_hull_listener.invalidate();
        self.children_listener.invalidate();
        #[cfg(test)]
        self.parent_binding_rebuilds
            .set(self.parent_binding_rebuilds.get() + 1);
        // A loader occupies its owner's bounds without entering the owner's
        // content, input or native staging tree. Ordinary children use their
        // presentation parent for both geometry and attachment.
        let render_parent = ctx
            .deferred
            .indicator_owner(self)
            .or_else(|| borrow!(self.render_parent).upgrade());
        #[cfg(feature = "3d")]
        self.bind_opaque_mesh_content();
        let is_overlay = self.instance_node.borrow().is_overlay();
        #[cfg(feature = "3d")]
        if is_overlay {
            // Escape the owner's transforms and scroll, not the camera. Bind at
            // this root so paint, native placement and input share one view.
            let screen_space = self.instance_node.borrow().overlay_screen_space(self);
            let camera = ctx.presentation.borrow().root_camera.clone();
            let deps = [screen_space.untyped(), camera.untyped()];
            self.own_camera_view.replace_with_computed_cutoff(
                move || {
                    if screen_space.get() {
                        None
                    } else {
                        camera.get()
                    }
                },
                &deps,
                PartialEq::eq,
                "overlay camera",
            );
        }
        if is_overlay || self.move_in_flight.get() {
            let context = Rc::downgrade(ctx);
            let id = self.id;
            let deps = [ctx.presentation_order_generation.untyped()];
            self.presentation_layer.replace_with_computed_cutoff(
                move || {
                    context
                        .upgrade()
                        .map(|ctx| ctx.presentation_domain(id))
                        .unwrap_or(0)
                },
                &deps,
                u32::eq,
                &format!("presentation domain (node id: {})", self.id.0),
            );
        } else {
            let domain = render_parent
                .as_ref()
                .map(|p| p.presentation_layer.clone())
                .unwrap_or_default();
            let deps = [domain.untyped()];
            self.presentation_layer
                .replace_with_computed(move || domain.get(), &deps, None);
        }
        #[cfg(feature = "3d")]
        let parent_geometry = render_parent
            .as_ref()
            .map(|n| n.spatial_geometry.clone())
            .unwrap_or_else(|| {
                let viewport = ctx.shared_globals().viewport.clone();
                let deps = [viewport.untyped()];
                LocalProperty::computed(move || viewport.get().into(), &deps)
            });
        // Local layout depends on dimensions, not ancestor pose. Keep placement
        // available even when the ancestor's projected matrix is singular.
        let parent_bounds = render_parent
            .as_ref()
            .map(|n| n.layout_bounds.clone())
            .unwrap_or_else(|| {
                let viewport = ctx.shared_globals().viewport.clone();
                let deps = [viewport.untyped()];
                LocalProperty::computed(move || viewport.get().bounds, &deps)
            });
        let (parent_padding_x, parent_padding_y) = render_parent
            .as_ref()
            .map(|n| {
                let common_props = n.get_common_properties();
                let common_props = borrow!(common_props);
                (
                    common_props.padding_x.clone(),
                    common_props.padding_y.clone(),
                )
            })
            .unwrap_or_default();
        let container_frame = self.container_frame.frame().clone();
        let deps = [
            parent_bounds.untyped(),
            parent_padding_x.untyped(),
            parent_padding_y.untyped(),
            container_frame.untyped(),
        ];
        let effective_parent_transform_and_bounds = LocalProperty::computed(
            move || {
                apply_container_frame(
                    apply_padding_frame(
                        TransformAndBounds {
                            transform: Default::default(),
                            bounds: parent_bounds.get(),
                        },
                        parent_padding_x.get(),
                        parent_padding_y.get(),
                    ),
                    container_frame.get(),
                )
            },
            &deps,
        );
        let common_props = borrow!(self.common_properties);
        let extra_transform = borrow!(common_props).transform.clone();

        let target_bounds = self
            .container_frame
            .bind_target_bounds(self, &effective_parent_transform_and_bounds);
        let origin = self.move_origin.clone();
        let progress = self.move_progress.clone();
        let deps = [
            target_bounds.untyped(),
            origin.untyped(),
            progress.untyped(),
        ];
        self.layout_bounds.replace_with_computed(
            move || {
                let target = target_bounds.get();
                match origin.get() {
                    Some(origin) => {
                        let t = progress.get();
                        (
                            (origin.bounds.0 + (target.0 - origin.bounds.0) * t).max(0.0),
                            (origin.bounds.1 + (target.1 - origin.bounds.1) * t).max(0.0),
                        )
                    }
                    None => target,
                }
            },
            &deps,
            None,
        );

        let layout = self.layout_properties();
        let (local, deps) = crate::layout::tab_binding(
            layout.clone(),
            extra_transform.clone(),
            effective_parent_transform_and_bounds.clone(),
        );
        self.local_transform_and_bounds.replace_with_computed(
            move || local().cast_spaces(),
            &deps,
            None,
        );
        #[cfg(feature = "3d")]
        {
            let parent_support = self
                .presentation_parent_node()
                .as_ref()
                .map(|parent| parent.support_node.clone())
                .unwrap_or_default();
            let own_view = self.own_camera_view.clone();
            let rotate_x = borrow!(common_props).rotate_x.clone();
            let rotate_y = borrow!(common_props).rotate_y.clone();
            let z = borrow!(common_props).z.clone();
            let id = self.id.to_u32();
            let deps = [
                parent_support.untyped(),
                own_view.untyped(),
                rotate_x.untyped(),
                rotate_y.untyped(),
                z.untyped(),
            ];
            self.support_node.replace_with_computed(
                move || {
                    if own_view.get().is_none()
                        && rotate_x.get().unwrap_or_default().get_as_radians() == 0.
                        && rotate_y.get().unwrap_or_default().get_as_radians() == 0.
                        && z.get().unwrap_or_default().to_float() == 0.
                    {
                        parent_support.get().or(Some(id))
                    } else {
                        Some(id)
                    }
                },
                &deps,
                None,
            );
            let local = self.local_transform_and_bounds.clone();
            let rotate_x = borrow!(common_props).rotate_x.clone();
            let rotate_y = borrow!(common_props).rotate_y.clone();
            let z = borrow!(common_props).z.clone();
            let deps = [
                local.untyped(),
                layout.untyped(),
                effective_parent_transform_and_bounds.untyped(),
                extra_transform.untyped(),
                rotate_x.untyped(),
                rotate_y.untyped(),
                z.untyped(),
            ];
            // Trigonometry and authored layout belong to local pose. Only the
            // parent/local matrix product changes when an ancestor animates.
            self.local_spatial_geometry.replace_with_computed(
                move || {
                    let local = local.get();
                    let rx = rotate_x.get().unwrap_or_default().get_as_radians();
                    let ry = rotate_y.get().unwrap_or_default().get_as_radians();
                    let z = z.get().unwrap_or_default().to_float();
                    if rx == 0. && ry == 0. && z == 0. {
                        return crate::SpatialGeometry::from(local.cast_spaces());
                    }
                    let mut transform = crate::layout::calculate_spatial_transform(
                        &layout.get(),
                        effective_parent_transform_and_bounds.get(),
                        rx,
                        ry,
                        z,
                    );
                    if let Some(extra) = extra_transform.get() {
                        let extra = extra.apply(TransformAndBounds {
                            transform: Default::default(),
                            bounds: local.bounds,
                        });
                        transform = transform
                            * pax_runtime_api::math::Transform3::from(
                                extra.transform.cast_spaces::<NodeLocal, NodeLocal>(),
                            );
                    }
                    crate::SpatialGeometry::new(
                        pax_runtime_api::math::Transform3::new(transform.coeffs()),
                        local.bounds,
                    )
                },
                &deps,
                None,
            );
            let local_geometry = self.local_spatial_geometry.clone();
            let deps = [parent_geometry.untyped(), local_geometry.untyped()];
            let target_geometry = LocalProperty::computed(
                move || parent_geometry.get().append_geometry(local_geometry.get()),
                &deps,
            );
            crate::presentation::bind_move_geometry(
                self,
                ctx,
                target_geometry,
                &self.spatial_geometry,
            );
            let geometry = self.spatial_geometry.clone();
            let deps = [geometry.untyped()];
            self.transform_and_bounds.replace_with_computed(
                move || {
                    let geometry = geometry.get();
                    // Invalid authored poses paint no area, but keep mounted state and
                    // local layout so a later finite value can recover the same subtree.
                    geometry
                        .orthographic_projection()
                        .unwrap_or(TransformAndBounds {
                            transform: pax_runtime_api::math::Transform2::new([0.0; 6]),
                            bounds: geometry.bounds,
                        })
                },
                &deps,
                None,
            );
        }
        #[cfg(not(feature = "3d"))]
        {
            let parent = render_parent
                .as_ref()
                .map(|node| node.transform_and_bounds.clone())
                .unwrap_or_else(|| ctx.shared_globals().viewport.clone());
            let local = self.local_transform_and_bounds.clone();
            let z = self.get_common_properties().borrow().z.clone();
            let depth_is_light_height = borrow!(self.instance_node).has_scene_lighting();
            let deps = [parent.untyped(), local.untyped(), z.untyped()];
            let target = LocalProperty::computed(
                move || {
                    // Two-axis position remains a 2D API. A reactive third axis
                    // must not silently become an inert setting in a 2D build.
                    assert!(
                        depth_is_light_height || z.get().unwrap_or_default().to_float() == 0.,
                        "{}",
                        pax_manifest::capabilities::REQUIRES_3D
                    );
                    let local = local.get();
                    TransformAndBounds {
                        transform: parent.get().transform * local.transform,
                        bounds: local.bounds,
                    }
                },
                &deps,
            );
            crate::presentation::bind_move_geometry(self, ctx, target, &self.transform_and_bounds);
        }

        #[cfg(feature = "3d")]
        {
            let inherited_view = render_parent
                .as_ref()
                .map(|parent| parent.presentation_view.clone())
                .unwrap_or_default();
            let own_view = self.own_camera_view.clone();
            let deps = [inherited_view.untyped(), own_view.untyped()];
            self.presentation_view.replace_with_computed(
                move || own_view.get().unwrap_or_else(|| inherited_view.get()),
                &deps,
                None,
            );
            let view = self.presentation_view.clone();
            let geometry = self.spatial_geometry.clone();
            let deps = [view.untyped(), geometry.untyped()];
            self.presentation_geometry.replace_with_computed(
                move || view.get().project(geometry.get()),
                &deps,
                None,
            );
            let geometry = self.presentation_geometry.clone();
            let deps = [geometry.untyped()];
            self.presentation_transform_and_bounds
                .replace_with_computed(
                    move || {
                        let geometry = geometry.get();
                        geometry
                            .orthographic_projection()
                            .unwrap_or(TransformAndBounds {
                                transform: pax_runtime_api::math::Transform2::new([0.0; 6]),
                                bounds: geometry.bounds,
                            })
                    },
                    &deps,
                    None,
                );
        }

        self.bind_canvas_placement(ctx);
        self.bind_native_placement();
        self.bind_presentation_inputs(ctx);
        self.bind_presentation_opacity(ctx);
    }

    pub(crate) fn bind_presentation_opacity(&self, _ctx: &RuntimeContext) {
        let presentation_parent = self.presentation_parent_node();
        let parent_opacity = presentation_parent
            .as_ref()
            .map(|n| n.computed_opacity.clone())
            .unwrap_or_else(|| LocalProperty::new(1.0));
        let common_props = self.get_common_properties();
        let self_opacity = borrow!(common_props).opacity.clone();
        #[cfg(feature = "designtime")]
        let self_opacity = if presentation_parent.as_ref().is_some_and(|p| {
            crate::designtime_support::scene::hidden_branch(
                &_ctx.design_scope_path.borrow(),
                p.id.to_u32(),
                self.id.to_u32(),
            )
        }) {
            LocalProperty::new(Some(0.0.into()))
        } else {
            self_opacity
        };
        let parent_scopes = presentation_parent
            .as_ref()
            .map(|n| n.computed_opacity_scopes.clone())
            .unwrap_or_else(|| LocalProperty::new(Vec::new()));
        let local_opacity = self_opacity.clone();
        let node_id = self.id.to_u32();
        let scope_deps = [parent_scopes.untyped(), local_opacity.untyped()];
        self.computed_opacity_scopes.replace_with_computed(
            move || {
                let mut scopes = parent_scopes.get();
                if let Some(opacity) = local_opacity.get() {
                    scopes.push(OpacityScope {
                        node_id,
                        opacity: opacity.to_float_0_1().clamp(0.0, 1.0) as f32,
                    });
                }
                scopes
            },
            &scope_deps,
            None,
        );
        let deps = [parent_opacity.untyped(), self_opacity.untyped()];
        self.computed_opacity.replace_with_computed(
            move || {
                let parent = parent_opacity.get().clamp(0.0, 1.0);
                let local = self_opacity
                    .get()
                    .unwrap_or_default()
                    .to_float_0_1()
                    .clamp(0.0, 1.0);
                (parent * local).clamp(0.0, 1.0)
            },
            &deps,
            None,
        );
    }

    /// Refreshes native coverage after a paint alpha change that preserves its outline.
    /// Use `RuntimeContext::mark_node_occlusion_dirty` if the covered shape also changes.
    pub fn invalidate_coverage_opacity(&self) {
        self.local_coverage_alpha.set(None);
        self.occlusion_listener.invalidate();
    }

    fn bind_occlusion_listener(self: &Rc<Self>, ctx: &Rc<RuntimeContext>) {
        // A settings rebind can replace paint property handles on the same occurrence.
        self.local_coverage_alpha.set(None);
        #[cfg(feature = "3d")]
        self.refresh_retained_motion_mode(ctx);
        self.bind_presentation_inputs(ctx);
        self.bind_input_listener(ctx);
        let wheel_events = self.get_common_properties().borrow().wheel_events.clone();
        let instance_node = borrow!(self.instance_node);
        let mut deps: Vec<_> = borrow!(self.properties_scope)
            .iter()
            .filter(|(name, _)| instance_node.property_requires_occlusion_recompute(name))
            .map(|(_, v)| v.get_untyped_property().clone())
            .collect();
        if instance_node.local_occlusion_path_is_retained()
            && instance_node.local_occlusion_path_is_placement_independent()
        {
            // The exposed scope merges common properties with typed properties.
            // Only the latter describe local shape; layout bounds track sizing.
            let common = self.get_common_properties();
            let common = common.borrow();
            let mut local_deps: Vec<_> = self
                .properties_scope
                .borrow()
                .iter()
                .filter(|(name, value)| {
                    instance_node.property_requires_occlusion_recompute(name)
                        && !common.is_common_slot(name, value)
                })
                .map(|(_, value)| value.get_untyped_property().clone())
                .collect();
            local_deps.push(self.layout_bounds.untyped());
            let weak = Rc::downgrade(self);
            let context = Rc::downgrade(ctx);
            self.local_occlusion_geometry.replace_with_computed(
                move || {
                    crate::scene_geometry::presentation::ClipGeometry(weak.upgrade().and_then(
                        |node| {
                            let context = context.upgrade()?;
                            let _work = context
                                .profile_node_work(node.id.to_u32(), "local occlusion geometry");
                            // Resolve the sizing dependency even when a primitive reads
                            // bounds through its presentation geometry, so later resizes propagate.
                            node.layout_bounds.get();
                            let instance = node.instance_node.borrow();
                            instance.resolve_retained_local_occlusion_path(&node, &context)
                        },
                    ))
                },
                &local_deps,
                None,
            );
        } else {
            self.local_occlusion_geometry
                .replace_with_literal(Default::default(), None);
        }
        drop(instance_node);

        // Structural child changes are handled by children_listener after
        // reconciliation; data-only repeat invalidation is not an occlusion change.
        let placement = self
            .retained_placement_dependency(self.local_compositing.clone())
            .for_presentation_listener(&self.occlusion_listener);
        let clip = if self.instance_node.borrow().may_supply_clip() {
            let eligible = self.local_compositing.clone();
            let local_placement = self.native_local_placement.clone();
            let local_clip = self.local_clip_geometry.clone();
            let world_clip = self.world_clip_geometry.clone();
            LocalProperty::computed_with_optional_inputs_and_cutoff(
                &[eligible.untyped()],
                [
                    local_placement.untyped(),
                    local_clip.untyped(),
                    world_clip.untyped(),
                ],
                move |[observe_placement, observe_local, observe_world]| {
                    let eligible = eligible.get();
                    observe_placement(eligible);
                    let local = eligible && local_placement.get().retained().is_some();
                    observe_local(local);
                    observe_world(!local);
                    if local {
                        local_clip.get()
                    } else {
                        world_clip.get()
                    }
                },
                |a, b| a.0 == b.0,
                "occlusion clip",
            )
            .for_presentation_listener(&self.occlusion_listener)
        } else {
            self.world_clip_geometry.clone()
        };
        deps.extend([
            self.presentation_layer.untyped(),
            placement.untyped(),
            // Clip-only nodes need not consume the general projected paint
            // geometry. Their retained clip is the dependency reconciliation
            // actually reads, including custom clips during overlay flights.
            clip.untyped(),
            self.computed_opacity.untyped(),
            self.liquid_glass_scope.untyped(),
            self.get_common_properties().borrow().unclippable.untyped(),
            wheel_events.untyped(),
        ]);

        let context = Rc::clone(ctx);
        let id = self.id.to_u32();
        self.occlusion_listener.replace_with_presentation_effect(
            move || {
                placement.get();
                clip.get();
                context.set_wheel_scope(id, wheel_events.get());
                // Typed inputs already invalidate the local coverage property.
                // Placement/opacity still repair coverage without rebuilding its shape.
                context.mark_node_occlusion_placement_dirty(id);
            },
            &deps,
            Some("occlusion listener"),
        );
        ctx.register_expanded_node_effect_property_named(
            self,
            &self.occlusion_listener,
            "occlusion listener",
        );
    }

    fn bind_input_listener(self: &Rc<Self>, ctx: &Rc<RuntimeContext>) {
        let instance = borrow!(self.instance_node);
        let placement = self
            .retained_placement_dependency(LocalProperty::new(
                instance.geometry_is_scroller_local(),
            ))
            .for_presentation_listener(&self.input_listener);
        let mut deps: Vec<_> = borrow!(self.properties_scope)
            .iter()
            .filter(|(name, _)| instance.property_requires_input_recompute(name))
            .map(|(_, value)| value.get_untyped_property().clone())
            .collect();
        let placement_only = deps.is_empty() && instance.geometry_is_scroller_local();
        deps.push(placement.untyped());
        let context = ctx.clone();
        let id = self.id.to_u32();
        self.input_listener.replace_with_computed(
            move || {
                placement.get();
                if placement_only {
                    context.invalidate_input_placement(id);
                } else {
                    context.mark_node_input_dirty(id);
                }
            },
            &deps,
            Some("input geometry listener"),
        );
        ctx.register_expanded_node_effect_property_named(
            self,
            &self.input_listener,
            "input geometry listener",
        );
    }

    fn reapply_runtime_settings(self: &Rc<Self>, context: &Rc<RuntimeContext>) {
        let instance = Rc::clone(&*borrow!(self.instance_node));
        instance.base().bind_properties(self);
        self.reset_removed_runtime_properties.set(false);
        self.refresh_properties_scope(&instance);
        self.mark_non_reactive_update_subtree_dirty();
        // A detached prototype has no displayed occurrence. Registration
        // invalidates its first placement after these bindings are installed.
        if self.attached.get() > 0 {
            context.mark_occlusion_dirty_for_node(self.id.to_u32());
            context.set_canvas_dirty(self.occlusion.get().render_layer_id);
        }
    }

    fn bind_selector_classes_listener(self: &Rc<Self>, context: &Rc<RuntimeContext>) {
        let classes = self.selector_metadata.borrow().classes.clone();
        let previous = Rc::new(RefCell::new(classes.get()));
        let weak_self = Rc::downgrade(self);
        let runtime_context = Rc::clone(context);
        self.selector_classes_listener.replace_with_computed(
            move || {
                let current = classes.get();
                if *previous.borrow() == current {
                    return;
                }
                *previous.borrow_mut() = current;
                let Some(node) = weak_self.upgrade() else {
                    return;
                };
                node.reset_removed_runtime_properties.set(true);
                node.reapply_runtime_settings(&runtime_context);
            },
            &[self.selector_metadata.borrow().classes.untyped()],
            Some("selector classes listener"),
        );
        context.register_expanded_node_effect_property_named(
            self,
            &self.selector_classes_listener,
            "selector classes listener",
        );
    }

    fn bind_children_listener(self: &Rc<Self>, ctx: &Rc<RuntimeContext>) {
        let deps = [self.children.untyped()];
        let weak_self = Rc::downgrade(self);
        let context = Rc::clone(ctx);
        let previous = RefCell::new(None);
        self.children_listener.replace_with_computed(
            move || {
                let Some(node) = weak_self.upgrade() else {
                    return;
                };
                // During admission logical_children exposes only mounted nodes.
                // Settle the authored list so lazy control flow can enqueue
                // its children. A parked conditional already has a grant
                // responsible for its first list.
                if node.attached.get() > 0 && context.startup.borrow().needs_child_list(&node) {
                    node.children.read(|_| ());
                }
                let has_children = || {
                    previous
                        .borrow()
                        .as_ref()
                        .is_some_and(ChildStructure::has_children)
                };
                let had_children = has_children();
                // A projected control has no render parent and never mounts.
                // Its authored children drive the receiver's slot even while
                // ordinary presentation walks can see only mounted children.
                let children = if node.attached.get() == 0
                    && node.instance_node.borrow().base().flags().invisible_to_slot
                    && node.render_parent_node().is_none()
                {
                    node.children.get()
                } else {
                    node.logical_children(&context)
                };
                if !node.child_structure_changed(&previous, &children) {
                    return;
                }
                #[cfg(test)]
                node.structural_children_updates
                    .set(node.structural_children_updates.get() + 1);
                if borrow!(node.instance_node).base().flags().is_component
                    || borrow!(node.expanded_projected_children).is_some()
                {
                    node.compute_flattened_projected_children();
                }
                // Projected if/for nodes are flattened out of the render
                // tree. Their structural changes must refresh the receiving
                // component's input list, even when it was previously empty.
                if borrow!(node.instance_node).base().flags().invisible_to_slot {
                    let mut ancestor = node.template_parent.upgrade();
                    while let Some(parent) = ancestor {
                        if borrow!(parent.expanded_projected_children).is_some() {
                            parent.compute_flattened_projected_children();
                            break;
                        }
                        if !borrow!(parent.instance_node)
                            .base()
                            .flags()
                            .invisible_to_slot
                        {
                            break;
                        }
                        ancestor = parent.template_parent.upgrade();
                    }
                }
                // Mount registers visible occurrences. Detached controllers
                // and rebound leaves still notify their slots below. Empty
                // lists on both sides cannot change displayed membership.
                if node.attached.get() > 0 && (had_children || has_children()) {
                    context.mark_occlusion_dirty_for_branch(node.id, &node);
                }

                let (is_slot, is_component) = {
                    let instance = borrow!(node.instance_node);
                    let flags = instance.base().flags();
                    (flags.is_slot, flags.is_component)
                };
                if !is_slot {
                    if is_component {
                        node.slot_projection_changed.set(());
                    } else if let Some(containing_component) = node.containing_component.upgrade() {
                        containing_component.slot_projection_changed.set(());
                    }
                }
            },
            &deps,
            Some("children listener"),
        );
        ctx.register_expanded_node_effect_property_named(
            self,
            &self.children_listener,
            "children listener",
        );
    }

    fn bind_subtree_layout_hull(self: &Rc<Self>, ctx: &Rc<RuntimeContext>) {
        let own_sources = Cell::new(None);
        let refresh = move |node: &Rc<Self>, children: &[Rc<Self>]| {
            let own_only =
                children.is_empty() || borrow!(node.instance_node).is_layout_measurement_boundary();
            // Local bounds and measured size keep their slots through reparenting.
            // Common properties can acquire new aliases, even with equal values.
            let sources = own_only.then(|| {
                let common = node.get_common_properties();
                let common = borrow!(common);
                (
                    children.is_empty(),
                    node.holds_layout_extent(),
                    [
                        common.width.untyped().get_id(),
                        common.height.untyped().get_id(),
                        common.x.untyped().get_id(),
                        common.y.untyped().get_id(),
                    ],
                )
            });
            let previous = own_sources.replace(sources);
            if sources.is_some() && previous == sources {
                return;
            }
            node.rebind_subtree_layout_hull(children, own_only);
        };
        refresh(self, &self.layout_hull_children(ctx));
        let deps = [
            self.children.untyped(),
            self.presentation_children_generation.untyped(),
        ];
        let weak_self = Rc::downgrade(self);
        let context = Rc::clone(ctx);
        let previous = RefCell::new(None);
        self.subtree_layout_hull_listener.replace_with_computed(
            move || {
                let Some(node) = weak_self.upgrade() else {
                    return;
                };
                #[cfg(test)]
                node.layout_hull_listener_evaluations
                    .set(node.layout_hull_listener_evaluations.get() + 1);
                let children = node.logical_children(&context);
                if node.child_structure_changed(&previous, &children) {
                    let measured = if borrow!(node.instance_node).layout_measurement_uses_bounds()
                        || node.holds_layout_extent()
                    {
                        &[][..]
                    } else {
                        &children
                    };
                    refresh(&node, measured);
                }
            },
            &deps,
            Some("subtree layout hull listener"),
        );
        ctx.register_expanded_node_effect_property_named(
            self,
            &self.subtree_layout_hull_listener,
            "subtree layout hull listener",
        );
    }
    fn child_structure_changed(
        &self,
        previous: &RefCell<Option<ChildStructure>>,
        children: &[Rc<Self>],
    ) -> bool {
        // Resolve logical children first so reconciliation can rescue an exit or
        // update repeat data even when the source keys are unchanged.
        let ids = |children: &[Rc<ExpandedNode>]| {
            children.iter().map(|child| child.id).collect::<Vec<_>>()
        };
        // Slot projection distinguishes active from exiting children even when
        // their combined render order is unchanged at the start of an exit.
        let current = ChildStructure {
            binding_generation: self.layout_binding_generation.get(),
            rendered: ids(children),
            active: ids(&borrow!(self.active_children)),
            exiting: ids(&borrow!(self.exiting_children)),
        };
        let mut previous = previous.borrow_mut();
        if previous.as_ref() == Some(&current) {
            return false;
        }
        *previous = Some(current);
        true
    }

    // A flow container measures itself. Its provisional cells depend on
    // available space and cannot contribute intrinsic content extents.
    fn layout_hull_children(&self, context: &RuntimeContext) -> Vec<Rc<Self>> {
        if borrow!(self.instance_node).layout_measurement_uses_bounds()
            || self.holds_layout_extent()
        {
            Vec::new()
        } else {
            self.logical_children(context)
        }
    }

    pub(crate) fn refresh_layout_hull(self: &Rc<Self>, context: &RuntimeContext) {
        let children = self.layout_hull_children(context);
        let own_only =
            children.is_empty() || borrow!(self.instance_node).is_layout_measurement_boundary();
        self.rebind_subtree_layout_hull(&children, own_only);
    }

    fn rebind_subtree_layout_hull(self: &Rc<Self>, children: &[Rc<Self>], own_only: bool) {
        #[cfg(test)]
        self.layout_hull_rebuilds
            .set(self.layout_hull_rebuilds.get() + 1);
        let common_props = self.get_common_properties();
        let (width, height, x, y, padding_x, padding_y) = {
            let common = borrow!(common_props);
            (
                common.width.clone(),
                common.height.clone(),
                common.x.clone(),
                common.y.clone(),
                common.padding_x.clone(),
                common.padding_y.clone(),
            )
        };
        let has_children = !children.is_empty();
        let bounds_name = format!("layout bounds (node id: {})", self.id.0);
        let layout_bounds = self.layout_bounds.clone();
        let bounds = LocalProperty::computed_with_cutoff_and_name(
            move || layout_bounds.get(),
            &[self.layout_bounds.untyped()],
            <(f64, f64)>::eq,
            &bounds_name,
        );
        let measured_size =
            (!has_children && !self.holds_layout_extent()).then(|| self.measured_size.clone());
        let mut own_deps = vec![
            bounds.untyped(),
            width.untyped(),
            height.untyped(),
            x.untyped(),
            y.untyped(),
        ];
        if let Some(measured) = &measured_size {
            own_deps.push(measured.untyped());
        }

        let measure_own = move || {
            let bounds = bounds.get();
            let measured = measured_size
                .as_ref()
                .is_some_and(|size| size.get().is_some());
            let contributes_x = layout_axis_can_contribute(width.get(), x.get(), measured);
            let contributes_y = layout_axis_can_contribute(height.get(), y.get(), measured);
            LayoutHull::from_axis_ranges(
                contributes_x.then_some((0.0, bounds.0)),
                contributes_y.then_some((0.0, bounds.1)),
            )
        };
        let own_hull_name = format!("own layout hull (node id: {})", self.id.0);
        // A viewport exports its own size. Its internal content measurement is
        // independent of the hull used by ancestors.
        if own_only {
            self.subtree_layout_hull.replace_with_computed_cutoff(
                measure_own,
                &own_deps,
                crate::layout_hulls_equivalent,
                &own_hull_name,
            );
            return;
        }
        let own_hull = LocalProperty::computed_with_cutoff_and_name(
            measure_own,
            &own_deps,
            crate::layout_hulls_equivalent,
            &own_hull_name,
        );

        let mut projected_child_hulls = Vec::with_capacity(children.len());
        for child in children.iter() {
            let child_cp = child.get_common_properties();
            let child_layout_role = borrow!(child_cp).layout_role.clone();
            let projection_name = format!(
                "projected child layout hull (parent id: {}, child id: {})",
                self.id.0, child.id.0
            );
            projected_child_hulls.push(crate::projected_child_layout_hull_property(
                self.transform_and_bounds.clone(),
                padding_x.clone(),
                padding_y.clone(),
                child.transform_and_bounds.clone(),
                child.subtree_layout_hull.clone(),
                child_layout_role,
                (Rc::downgrade(self), Rc::downgrade(child)),
                &projection_name,
            ));
        }

        let mut deps = vec![own_hull.untyped(), padding_x.untyped(), padding_y.untyped()];
        deps.extend(projected_child_hulls.iter().map(LocalProperty::untyped));

        let property_name = format!("subtree layout hull (node id: {})", self.id.0);
        self.subtree_layout_hull.replace_with_computed_cutoff(
            move || {
                let mut hull = own_hull.get();
                let mut children_hull = LayoutHull::default();
                for projected_hull in &projected_child_hulls {
                    children_hull = children_hull.union(projected_hull.get());
                }
                hull = hull.union(add_symmetric_padding_to_content_layout_hull(
                    children_hull,
                    padding_x.get(),
                    padding_y.get(),
                ));

                hull
            },
            &deps,
            crate::layout_hulls_equivalent,
            &property_name,
        );
    }

    pub(crate) fn transform_to_ancestor_content_space(
        self: &Rc<Self>,
        ancestor: &Rc<Self>,
    ) -> Option<crate::api::math::Transform2<NodeLocal, NodeLocal>> {
        use crate::api::math::Transform2;
        let mut node = Rc::clone(self);
        let mut relative = Transform2::identity();
        while node.id != ancestor.id {
            let parent = node.render_parent_node()?;
            // Retained local placement survives a collapsed ancestor without
            // inverting its world transform or reconstructing authored layout.
            relative = node.local_transform_and_bounds.get().transform * relative;
            if parent.id == ancestor.id {
                let parent_common = parent.get_common_properties();
                let common = borrow!(parent_common);
                let padded = apply_padding_frame(
                    TransformAndBounds {
                        transform: Transform2::identity(),
                        bounds: parent.layout_bounds.get(),
                    },
                    common.padding_x.get(),
                    common.padding_y.get(),
                );
                return Some(padded.transform.inverse().cast_spaces() * relative);
            }
            node = parent;
        }
        Some(relative)
    }

    pub fn inherit_suspend(self: &Rc<Self>, node: &Rc<Self>) {
        self.parent_binding_sources.borrow_mut().take();
        let cp = self.get_common_properties();
        let self_suspended = borrow!(cp)._suspended.clone();
        let parent_suspended = node.suspended.clone();
        let deps = [parent_suspended.untyped(), self_suspended.untyped()];
        self.suspended.replace_with_computed(
            move || {
                self_suspended
                    .get()
                    .unwrap_or_else(|| parent_suspended.get())
            },
            &deps,
            None,
        );
    }

    pub fn generate_children(
        self: &Rc<Self>,
        templates: impl IntoIterator<Item = (Rc<dyn InstanceNode>, Rc<RuntimePropertiesStackFrame>)>,
        context: &Rc<RuntimeContext>,
        parent_frame: &LocalProperty<Option<ExpandedNodeIdentifier>>,
        is_mount: bool,
    ) -> Vec<Rc<ExpandedNode>> {
        self.generate_children_with_liquid_glass_scope(
            templates,
            context,
            parent_frame,
            &self.liquid_glass_scope,
            is_mount,
        )
    }

    pub fn generate_children_with_liquid_glass_scope(
        self: &Rc<Self>,
        templates: impl IntoIterator<Item = (Rc<dyn InstanceNode>, Rc<RuntimePropertiesStackFrame>)>,
        context: &Rc<RuntimeContext>,
        parent_frame: &LocalProperty<Option<ExpandedNodeIdentifier>>,
        liquid_glass_scope: &LocalProperty<Option<NativeLiquidGlassScope>>,
        is_mount: bool,
    ) -> Vec<Rc<ExpandedNode>> {
        let mut templates = templates.into_iter();
        if is_mount && self.can_slice_expansion() {
            let mut list = templates.by_ref().collect::<Vec<_>>();
            if list.len() > 1 {
                let mut prefix = Vec::with_capacity(list.len());
                let mut pending = list.into_iter();
                let frame = parent_frame.clone();
                let glass = liquid_glass_scope.clone();
                context.queue_expansion(self, move |owner, ctx| {
                    if let Some(pair) = pending.next() {
                        let child = owner
                            .create_children_detached(
                                std::iter::once(pair),
                                ctx,
                                &Rc::downgrade(owner),
                            )
                            .pop()
                            .unwrap();
                        if !child.instance_node.borrow().is_overlay() {
                            child.ensure_parent_bindings(owner, ctx, &frame, &glass);
                        }
                        prefix.push(child);
                        return false;
                    }
                    let children = owner.attach_children_with_liquid_glass_scope(
                        std::mem::take(&mut prefix),
                        ctx,
                        &frame,
                        &glass,
                    );
                    owner.children.set(children);
                    true
                });
                return Vec::new();
            }
            let children =
                self.create_children_detached(list.drain(..), context, &Rc::downgrade(self));
            return self.attach_children_with_liquid_glass_scope(
                children,
                context,
                parent_frame,
                liquid_glass_scope,
            );
        }
        let new_children = self.create_children_detached(templates, context, &Rc::downgrade(&self));
        let res = if is_mount {
            self.attach_children_with_liquid_glass_scope(
                new_children,
                context,
                parent_frame,
                liquid_glass_scope,
            )
        } else {
            for child in new_children.iter() {
                child.recurse_control_flow_expansion(context);
            }

            new_children
        };
        res
    }

    /// Run tick or pre-render handlers on this node unless it is detached or suspended.
    /// Inline handlers receive their authored component's state and this node's context.
    pub fn run_lifecycle_handlers(
        self: &Rc<Self>,
        handler_key: &str,
        context: &Rc<RuntimeContext>,
    ) {
        if self.attached.get() == 0 || self.suspended.get() {
            return;
        }
        let _graph = context.property_graph.enter();
        let _scope = self.property_binding_scope.borrow().enter();
        self.run_lifecycle_handlers_for_key(handler_key, context);
    }

    pub fn recurse_update(self: &Rc<Self>, context: &Rc<RuntimeContext>) {
        self.recurse_update_with_observer(context, |_| {});
    }

    pub(crate) fn recurse_update_with_observer(
        self: &Rc<Self>,
        context: &Rc<RuntimeContext>,
        mut completed: impl FnMut(&'static str),
    ) {
        // Settle queued reactive effects before checking which subtrees still need
        // imperative work, then flush any effects produced by that non-reactive pass.
        context.drain_node_effects_with_observer(&mut completed);
        self.recurse_update_mounted(context);
        completed("imperative_update");
        context.drain_node_effects_with_observer(&mut completed);
    }

    // Return whether the mounted branch needs another pass. A deferred child
    // keeps its own first-update flag, but cannot keep its ancestors awake.
    // Some sidecars, such as imported settings, never mount at all.
    pub(crate) fn recurse_update_mounted(self: &Rc<Self>, context: &Rc<RuntimeContext>) -> bool {
        if self.attached.get() == 0 || !self.subtree_requires_non_reactive_update.get() {
            return false;
        }
        let _graph = context.property_graph.enter();
        let _scope = self.property_binding_scope.borrow().enter();
        let instance_node = Rc::clone(&*borrow!(self.instance_node));
        if !self.suppresses_native_presentation()
            && instance_node.requires_non_reactive_update(self)
        {
            instance_node.update(&self, context);
        }
        let mut subtree_requires_non_reactive_update = !self.suppresses_native_presentation()
            && Rc::clone(&*borrow!(self.instance_node)).requires_non_reactive_update(self);
        let children = borrow!(self.mounted_children).clone();
        for child in children.iter() {
            subtree_requires_non_reactive_update |= child.recurse_update_mounted(context);
        }
        let sidecar_children = borrow!(self.sidecar_children).clone();
        for child in sidecar_children.iter() {
            subtree_requires_non_reactive_update |= child.recurse_update_mounted(context);
        }
        self.subtree_requires_non_reactive_update
            .set(subtree_requires_non_reactive_update);
        subtree_requires_non_reactive_update
    }

    fn rebind_imported_settings(self: &Rc<Self>, context: &Rc<RuntimeContext>) {
        let _phase = context.startup_phase("settings.rebind");
        let instance = Rc::clone(&*borrow!(self.instance_node));
        self.reset_removed_runtime_properties.set(true);
        if self.stores.has_providers() || !instance.base().can_rebind_settings_in_place() {
            // A store may retain an alias that changes when the settings change.
            // Recreation detects that case and remounts the provider/consumers;
            // custom factories also retain their existing callback ordering.
            self.recreate_with_new_data(instance, context);
            return;
        }

        let _graph = context.property_graph.enter();
        let _scope = self.property_binding_scope.borrow().enter();
        let changed = instance.base().apply_imported_settings_patch(self);
        self.reset_removed_runtime_properties.set(false);
        if !changed {
            return;
        }
        context.outside_clicks.borrow_mut().remove(self.id);
        context.unregister_viewport_proximity(self.id.to_u32());
        self.refresh_properties_scope(&instance);
        self.mark_non_reactive_update_subtree_dirty();
        context.set_canvas_dirty(self.occlusion.get().render_layer_id);
        // The template, parent, class binding, and common-property handles are
        // unchanged. Their existing subscriptions observe the new bindings.
        // Typed properties can still change aliases, so refresh their consumers.
        self.bind_occlusion_listener(context);
        if self.attached.get() > 0 {
            context.mark_occlusion_dirty_for_node(self.id.to_u32());
            context.refresh_scene_lighting_node(self);
            context.viewport_structure_changed();
            context.outside_clicks.borrow_mut().register(self);
            context.register_viewport_proximity(self);
            context.invalidate_scene_geometry(self.id.to_u32());
        }
    }

    fn recurse_reapply_runtime_settings_for_component_owner(
        self: &Rc<Self>,
        owner_component_id: ExpandedNodeIdentifier,
        context: &Rc<RuntimeContext>,
    ) {
        if self.is_import_settings_node() {
            return;
        }

        let owned_by_component = self
            .containing_component
            .upgrade()
            .map(|component| component.id == owner_component_id)
            .unwrap_or(false);

        if owned_by_component {
            self.rebind_imported_settings(context);
        }

        let children = self.children.get();
        for child in children.iter() {
            child.recurse_reapply_runtime_settings_for_component_owner(owner_component_id, context);
        }

        let sidecar_children = borrow!(self.sidecar_children).clone();
        for child in sidecar_children.iter() {
            child.recurse_reapply_runtime_settings_for_component_owner(owner_component_id, context);
        }
    }

    pub fn recurse_control_flow_expansion(self: &Rc<Self>, context: &Rc<RuntimeContext>) {
        borrow!(self.instance_node)
            .clone()
            .handle_control_flow_node_expansion(&self, context);
    }

    pub fn recurse_mount(self: &Rc<Self>, context: &Rc<RuntimeContext>) {
        let _phase = context.startup_phase("node.mount");
        let _graph = context.property_graph.enter();
        if self.attached.get() == 0 && self.stores.is_closed() {
            self.prepare_remount(context);
        }
        self.property_binding_scope.borrow().resume();
        let _scope = self.property_binding_scope.borrow().enter();
        if self.attached.get() == 0 {
            let reference_epoch = self.reference_epoch.get();
            let owner = self
                .authored_attachment
                .borrow()
                .as_ref()
                .and_then(|a| a.parent.upgrade())
                .map(|parent| (parent.mount_epoch.get(), parent));
            // A binding read can resolve an enclosing conditional. A queued
            // child loses its reference epoch on removal. An inline child is
            // still outside the owner's list, so check its owner as well.
            let cancelled = || {
                if self.reference_epoch.get() == reference_epoch
                    && owner.as_ref().is_none_or(|(epoch, p)| {
                        p.attached.get() != 0 && p.mount_epoch.get() == *epoch
                    })
                {
                    return false;
                }
                if self.attached.get() == 0 {
                    self.dispose_bindings();
                }
                true
            };
            // Only now is a missing render parent a viewport root. Projected
            // children can be constructed well before their attachment is known.
            #[cfg(feature = "3d")]
            self.bind_motion_listener(context);
            let settings_phase = context.startup_phase("mount.imported_settings");
            if context.startup.borrow().is_active() || self.is_preparing() {
                // A projected child can have been constructed before its owner's
                // ImportSettings subtree was prepared. Refresh that dependency
                // before creating mount-time subscriptions or running user code.
                if let Some(owner) = self
                    .containing_component
                    .upgrade()
                    .filter(|owner| owner.scope_may_import())
                {
                    let discovery = owner
                        .imported_settings_observer
                        .borrow()
                        .as_ref()
                        .map(|(effect, _)| effect.clone());
                    if let Some(discovery) = discovery {
                        discovery.get();
                    } else {
                        owner.sync_imported_settings(context);
                    }
                    if cancelled() {
                        return;
                    }
                    self.rebind_imported_settings(context);
                }
                // Deferred bindings may have changed for several frames. Until
                // the first mount the receiver has no displayed start value.
                if self.mount_epoch.get() == 0 {
                    crate::settings_motion::settle_initial_settings(self);
                }
            }
            drop(settings_phase);
            if cancelled() {
                return;
            }
            let prepare_phase = context.startup_phase("mount.prepare_properties");
            self.stores.mount(self.template_parent.upgrade().as_deref());
            // All bindings are installed before mount. Prepare values so shared
            // snapshots seen by handlers are initialized; common properties do
            // not need an expression-conversion cache for this typed read.
            let scope: Vec<_> = borrow!(self.properties_scope).values().cloned().collect();
            for property in scope {
                property.prepare();
                if cancelled() {
                    return;
                }
            }
            drop(prepare_phase);
            let projected_phase = context.startup_phase("mount.projected_children");
            // Materialize projected children before mount so Slot can resolve them.
            borrow!(self.instance_node)
                .clone()
                .handle_setup_projected_children(&self, context);

            // Pre-mount pass to make sure projected children are expanded and we compute the correct flattened list.
            if let Some(projected_children) = borrow!(self.expanded_projected_children).as_ref() {
                for projected_child in projected_children {
                    projected_child.recurse_control_flow_expansion(context);
                }
                // This is needed to resolve slot connections in a single tick.
                self.compute_flattened_projected_children();
            }
            drop(projected_phase);
            if cancelled() {
                return;
            }
            let lifecycle_phase = context.startup_phase("mount.lifecycle");
            let epoch = self.mount_epoch.get().wrapping_add(1);
            self.mount_epoch.set(epoch);
            self.attached.set(self.attached.get() + 1);
            self.subtree_requires_non_reactive_update.set(true);
            context.deferred.stage(self);
            if !self.is_preparing() && self.instance_node.borrow().is_overlay() {
                context.set_overlay_membership(self, true);
            }
            self.start_self_enter_transition(context);
            context.add_to_cache(&self);
            self.run_lifecycle_handlers_for_key("mount", context);
            drop(lifecycle_phase);
            if self.stack.loader().is_some() && cancelled() {
                return;
            }
            let still_mounted = || self.attached.get() > 0 && self.mount_epoch.get() == epoch;
            if !still_mounted() {
                return;
            }
            let instance_phase = context.startup_phase("mount.instance");
            // Native source leaves have no GPU coverage. Keep their properties
            // available to component logic, but create no native surfaces or
            // native update subscriptions.
            if !self.suppresses_native_presentation() {
                self.instance_started.set(true);
                borrow!(self.instance_node)
                    .clone()
                    .handle_mount(&self, context);
            }
            drop(instance_phase);
            if !still_mounted() {
                return;
            }
            context.register_expanded_node_effect_property_named(
                self,
                &self.changed_listener,
                "changed listener",
            );
            context.outside_clicks.borrow_mut().register(self);
            context.register_viewport_proximity(self);
            // A deferred node or sidecar can start its lifetime after
            // the parent has already gone idle. Wake the path on mount.
            self.wake_update_parent();
            if let Some(parent) = self.render_parent_node() {
                context.logical_children_changed(&parent);
            }
            context.projected_membership_changed(self);
        }
    }

    pub fn async_scope(&self, context: &Rc<RuntimeContext>) -> Result<AsyncScope, AsyncError> {
        if self.attached.get() == 0 {
            return Err(AsyncError::Closed);
        }
        if let Some(scope) = self.async_scope.borrow().as_ref() {
            return Ok(scope.clone());
        }
        let scope = context.application.context().async_scope()?.child()?;
        let binding = self.property_binding_scope.borrow().clone();
        scope.set_callback_context(move |callback| binding.with_graph(callback));
        *self.async_scope.borrow_mut() = Some(scope.clone());
        Ok(scope)
    }

    pub fn recurse_unmount(self: Rc<Self>, context: &Rc<RuntimeContext>) {
        // Mask sources and settings providers leave through their owner's
        // handle_unmount. Share that owner's retirement policy, without
        // changing unrelated removals an application callback may trigger.
        let mode = if self
            .render_parent_node()
            .is_some_and(|parent| parent.retirement_pending.get())
        {
            UnmountMode::RetireBindings
        } else {
            UnmountMode::Immediate
        };
        self.unmount_internal(context, mode);
    }

    fn exit_mode(&self, context: &RuntimeContext) -> UnmountMode {
        if self.deferred_route.get() && context.deferred.live.get() {
            UnmountMode::RetireBindings
        } else {
            UnmountMode::Immediate
        }
    }

    fn release_exited_branch(self: Rc<Self>, context: &Rc<RuntimeContext>) {
        let mode = self.exit_mode(context);
        let _batch = (mode == UnmountMode::RetireBindings).then(|| context.batch_mask_removals());
        self.unmount_internal(context, mode);
    }

    pub(crate) fn unmount_for_recovery(self: Rc<Self>, context: &Rc<RuntimeContext>) {
        self.unmount_internal(context, UnmountMode::PreserveRecovery);
    }

    pub(super) fn unmount_internal(
        self: Rc<Self>,
        context: &Rc<RuntimeContext>,
        mode: UnmountMode,
    ) {
        if context.deferred.removing_callback_owner(&self, mode) {
            return;
        }
        let preserve_recovery = mode == UnmountMode::PreserveRecovery;
        context.cancel_deferred_node(&self);
        context
            .visible_groups
            .borrow_mut()
            .discard(self.id.to_u32());
        self.admission_parked.set(false);
        if self.attached.get() != 1 {
            if !preserve_recovery {
                self.reference_epoch
                    .set(self.reference_epoch.get().wrapping_add(1));
                context.remove_presentation(&self, false);
                self.authored_attachment.borrow_mut().take();
            }
            if mode == UnmountMode::RetireBindings && !self.retirement_pending.get() {
                // A detached provider never ran mount. Release its last strong
                // reference on the queue without inventing lifecycle hooks.
                context.deferred.retire(&self);
            }
            return;
        }
        let _graph = context.property_graph.enter();
        let _scope = self.property_binding_scope.borrow().enter();
        // WARNING: do NOT make recurse_unmount result in expr evaluation,
        // in this case: do not refer to self.children expression.
        // expr evaluation in this context can trigger get's of "old data", ie try to get
        // an index of a for loop source that doesn't exist anymore
        if self.attached.get() == 1 {
            self.run_lifecycle_handlers_for_key("pre_unmount", context);
            if let Some(scope) = self.async_scope.borrow_mut().take() {
                scope.cancel();
            }
            context.overlay_branch_unmounting(self.id);
            self.attached.set(self.attached.get() - 1);
            self.retirement_pending
                .set(mode == UnmountMode::RetireBindings);
            if self.move_origin.get().is_some() {
                self.move_progress.cancel_transitions();
                self.move_origin.set(None);
            }
            if !preserve_recovery {
                self.reference_epoch
                    .set(self.reference_epoch.get().wrapping_add(1));
            }
            context.remove_presentation(&self, preserve_recovery);
            context.remove_from_cache(&self);
            let child_mode = if preserve_recovery {
                UnmountMode::Immediate
            } else {
                mode
            };
            for child in borrow!(self.mounted_children).iter() {
                Rc::clone(child).unmount_internal(context, child_mode);
            }
            if self.instance_started.replace(false) {
                borrow!(self.instance_node).handle_unmount(&self, context);
            }
            #[cfg(feature = "shaders")]
            if self.compositor_backing.replace(false) {
                context.enqueue_native_message(pax_message::NativeMessage::CompositorSurfaceDelete(
                    self.id.to_u32(),
                ));
            }
            self.run_lifecycle_handlers_for_key("unmount", context);
            context.deferred.discard_surface(self.id.to_u32());

            if !self.is_render_source() && self.uses_canvas_layer() {
                #[cfg(feature = "shaders")]
                self.shader_backing.set(false);
                context.enqueue_canvas_node_removal(
                    self.occlusion.get().render_layer_id,
                    self.id.to_u32(),
                );
                context.set_canvas_dirty(self.occlusion.get().render_layer_id);
            }

            if mode == UnmountMode::RetireBindings {
                // The branch is absent from the scene, including native peers,
                // input, async scopes and hook dispatch. No queued listener may
                // read a removed repeat item while its graph awaits disposal.
                self.property_binding_scope.borrow().suspend_effects();
                self.subscriptions.borrow_mut().clear();
                self.stores.close();
                context.deferred.retire(&self);
            } else {
                self.dispose_bindings();
            }
            if !preserve_recovery {
                self.authored_attachment.borrow_mut().take();
            }
        }
    }

    pub(super) fn finish_retirement(self: &Rc<Self>, epoch: u64) {
        if self.mount_epoch.get() == epoch && self.retirement_pending.replace(false) {
            debug_assert_eq!(self.attached.get(), 0);
            self.with_binding_scope(|| self.dispose_bindings());
        }
    }

    fn dispose_bindings(self: &Rc<Self>) {
        // Needed because occlusion updates are only sent on diffs so we reset it when unmounting
        self.occlusion.set(Default::default());
        self.browser_content_layer_id.set(None);
        self.changed_listener
            .replace_with_literal(Default::default(), None);
        self.selector_classes_listener
            .replace_with_literal(Default::default(), None);
        borrow_mut!(self.subscriptions).clear();
        borrow_mut!(self.active_children).clear();
        borrow_mut!(self.exiting_children).clear();
        borrow_mut!(self.exiting_child_generations).clear();
        borrow_mut!(self.mounted_children).clear();
        borrow_mut!(self.settings_motion).clear();
        borrow_mut!(self.import_settings_transition).take();
        borrow_mut!(self.imported_settings_layers).clear();
        borrow_mut!(self.imported_settings_signature).clear();
        self.import_children.borrow_mut().take();
        if let Some((observer, dependencies)) =
            self.imported_settings_observer.borrow_mut().as_mut()
        {
            observer.replace_with_literal(Default::default(), None);
            dependencies.clear();
        }
        self.invalidate_settings_source();
        *borrow_mut!(self.resolved_property_columns) = Rc::default();
        borrow_mut!(self.resolved_property_provenance).clear();
        self.reset_removed_runtime_properties.set(false);
        self.active_children_view.set(Vec::new());
        self.exiting_children_view.set(Vec::new());
        self.transition_phase.set(TRANSITION_PHASE_IDLE);
        self.transition_takeover.set(false);
        self.transition_selector_classes.borrow_mut().take();
        self.deactivate_transition_clock();
        self.enter_cleanup_active.set(false);
        self.enter_cleanup_listener
            .replace_with_literal((), Some("enter transition cleanup"));
        self.exit_cleanup_active.set(false);
        self.exit_cleanup_listener
            .replace_with_literal(Default::default(), None);
        if !self.stores.is_closed() {
            self.stores.close();
        }
        // Final unmount releases component-owned state without evaluating
        // bindings against potentially removed repeat items. Remount allocates
        // fresh properties; externally shared handles remain their owner's.
        self.children.replace_with_literal(Vec::new(), None);
        self.children_listener
            .replace_with_literal(Default::default(), None);
        self.occlusion_listener
            .replace_with_literal(Default::default(), None);
        self.input_listener
            .replace_with_literal(Default::default(), None);
        self.subtree_layout_hull_listener
            .replace_with_literal(Default::default(), None);
        self.content_measurement_listener
            .replace_with_literal(Default::default(), None);
        self.content_measurement_rebind_listener
            .replace_with_literal(Default::default(), None);
        self.content_measurement_bound.set(false);
        borrow_mut!(self.sidecar_children).clear();
        borrow_mut!(self.expanded_projected_children).take();
        self.clear_projected_membership_index();
        self.expanded_and_flattened_projected_children
            .set(Vec::new());
        self.flattened_projected_children_count.set(0);
        self.parent_binding_sources.borrow_mut().take();
        self.transform_and_bounds
            .replace_with_literal(Default::default(), None);
        self.presentation_transform_and_bounds
            .replace_with_literal(Default::default(), None);
        #[cfg(feature = "3d")]
        {
            self.support_node
                .replace_with_literal(Default::default(), None);
            self.presentation_geometry
                .replace_with_literal(Default::default(), None);
            self.presentation_view
                .replace_with_literal(Default::default(), None);
            self.own_camera_view
                .replace_with_literal(Default::default(), None);
        }
        self.scroll_state
            .replace_with_literal(Default::default(), None);
        self.local_clip_geometry
            .replace_with_literal(Default::default(), None);
        self.world_clip_geometry
            .replace_with_literal(Default::default(), None);
        self.local_occlusion_geometry
            .replace_with_literal(Default::default(), None);
        self.computed_opacity.replace_with_literal(1.0, None);
        self.subtree_layout_hull
            .replace_with_literal(Default::default(), None);
        self.measured_size.set(None);
        *borrow_mut!(self.common_properties) = Rc::new(RefCell::new(CommonProperties::default()));
        self.selector_metadata.borrow_mut().id = LocalProperty::default();
        self.selector_metadata.borrow_mut().classes = LocalProperty::default();
        borrow_mut!(self.properties_scope).clear();
        *borrow_mut!(self.properties) = Rc::new(RefCell::new(PaxAny::Builtin(PaxValue::default())));
        self.property_binding_scope.borrow().close();
    }

    pub fn is_import_settings_node(&self) -> bool {
        self.instance_node.borrow().base().is_import_settings
    }

    pub fn is_in_import_settings_subtree(&self) -> bool {
        let mut current = borrow!(self.render_parent).upgrade();
        while let Some(node) = current {
            if node.is_import_settings_node() {
                return true;
            }
            current = borrow!(node.render_parent).upgrade();
        }
        false
    }

    fn resolve_import_reach(&self, reach: crate::rendering::ImportReach) -> bool {
        use crate::rendering::ImportReach::*;
        match reach {
            Empty => false,
            Possible => true,
            Projected => self.containing_component.upgrade().is_some_and(|owner| {
                let projected = owner.instance_node.borrow().base().projected_import_reach;
                owner.resolve_import_reach(projected)
            }),
        }
    }

    pub(crate) fn can_slice_expansion(&self) -> bool {
        self.is_preparing()
            && self.attached.get() != 0
            && self.active_children.borrow().is_empty()
            && self.exiting_children.borrow().is_empty()
            && if self.instance_node.borrow().base().flags().is_component {
                !self.scope_may_import()
            } else {
                !self.branch_may_import()
            }
    }

    fn scope_may_import(&self) -> bool {
        self.extra_import_path.get()
            || self.resolve_import_reach(self.instance_node.borrow().base().scope_import_reach)
    }

    fn branch_may_import(&self) -> bool {
        let instance = self.instance_node.borrow();
        instance.base().is_import_settings
            || !instance.base().flags().is_component
                && (self.extra_import_path.get()
                    || self.resolve_import_reach(instance.base().import_reach))
    }

    fn replace_instance_for_settings(
        self: &Rc<Self>,
        replacement: Rc<dyn InstanceNode>,
        context: &Rc<RuntimeContext>,
    ) {
        let previous = self.instance_node.replace(replacement.clone());
        if Rc::ptr_eq(&previous, &replacement) {
            return;
        }
        if self.attached.get() > 0 && previous.is_overlay() != replacement.is_overlay() {
            #[cfg(feature = "3d")]
            if previous.is_overlay() {
                self.own_camera_view.replace_with_literal(None, None);
            }
            context.set_overlay_membership(self, replacement.is_overlay());
        }
        let old = previous.base();
        let new = replacement.base();
        if old.import_reach != new.import_reach || old.is_import_settings != new.is_import_settings
        {
            if let Some(parent) = self.render_parent.borrow().upgrade() {
                parent.widen_import_path(context);
            }
        }
        if new.flags().is_component
            && (old.scope_import_reach != new.scope_import_reach
                || old.projected_import_reach != new.projected_import_reach)
        {
            self.widen_import_path(context);
        } else {
            self.invalidate_settings_source();
        }
    }

    fn widen_import_path(self: &Rc<Self>, context: &Rc<RuntimeContext>) {
        let mut next = Some(Rc::clone(self));
        while let Some(node) = next {
            node.extra_import_path.set(true);
            if node.instance_node.borrow().base().flags().is_component {
                let needs_observer = node.imported_settings_observer.borrow().as_ref()
                    .is_none_or(|(_, dependencies)| dependencies.is_empty());
                if node.attached.get() > 0 && needs_observer {
                    // A replacement can be running in the departing child's binding scope.
                    // The newly observed structural signal belongs to the still-mounted owner.
                    let _scope = node.property_binding_scope.borrow().enter();
                    node.bind_imported_settings_observer(
                        context,
                        vec![node.settings_revision().untyped()],
                    );
                }
                node.invalidate_settings_source();
                break;
            }
            node.invalidate_settings_source();
            next = node.render_parent.borrow().upgrade();
        }
    }

    fn settings_revision(&self) -> LocalProperty<u64> {
        self.settings_source_revision
            .borrow_mut()
            .get_or_insert_with(|| LocalProperty::new(0))
            .clone()
    }

    fn import_branches(children: &[Rc<Self>]) -> impl Iterator<Item = &Rc<Self>> {
        children.iter().filter(|child| child.branch_may_import())
    }

    // Observe ordered active branches. Adding an ordinary sibling cannot
    // invalidate discovery. The slot/if/repeat continues to own selection.
    fn scoped_import_children(self: &Rc<Self>) -> LocalProperty<Vec<Rc<Self>>> {
        if let Some(children) = self.import_children.borrow().as_ref() {
            return children.clone();
        }
        let children = self.children.clone();
        let deps = [children.untyped(), self.settings_revision().untyped()];
        let filtered = LocalProperty::computed_with_cutoff_and_name(
            move || {
                children
                    .read(|children| Self::import_branches(children).cloned().collect::<Vec<_>>())
            },
            &deps,
            |left, right| Self::same_children(left, right),
            "children with imported settings",
        );
        *self.import_children.borrow_mut() = Some(filtered.clone());
        filtered
    }

    fn collect_imported_settings_from_node(
        node: &Rc<Self>,
        in_import_settings: bool,
        descend_components: bool,
        providers: &mut Vec<DiscoveredSettingsProvider>,
        transition: Option<LocalProperty<Option<crate::SettingsTransitionConfig>>>,
        dependencies: &mut Vec<pax_runtime_api::properties::UntypedProperty>,
    ) {
        // Inside a provider we also discover nested imports across component
        // boundaries. The outer-scope template summary stops at those boundaries.
        let children = if descend_components || node.is_import_settings_node() {
            node.children.clone()
        } else {
            node.scoped_import_children()
        };
        dependencies.push(children.untyped());
        dependencies.push(node.settings_revision().untyped());
        if node.is_import_settings_node() {
            if let Some(policy) = node.import_settings_transition.borrow().as_ref() {
                dependencies.push(policy.untyped());
            }
            let sidecar_children = borrow!(node.sidecar_children).clone();
            for child in sidecar_children.iter() {
                Self::collect_imported_settings_from_node(
                    child,
                    true,
                    true,
                    providers,
                    transition
                        .clone()
                        .or_else(|| node.import_settings_transition.borrow().clone()),
                    dependencies,
                );
            }
            return;
        }

        if borrow!(node.instance_node).base().flags().is_component {
            if in_import_settings {
                if borrow!(node.instance_node)
                    .base()
                    .component_settings
                    .as_ref()
                    .is_some_and(|settings| !settings.is_empty())
                {
                    providers.push(DiscoveredSettingsProvider {
                        node: Rc::clone(node),
                        transition: transition.clone(),
                    });
                }
                let children = children.get();
                for child in children.iter() {
                    Self::collect_imported_settings_from_node(
                        child,
                        false,
                        true,
                        providers,
                        transition.clone(),
                        dependencies,
                    );
                }
                let sidecar_children = borrow!(node.sidecar_children).clone();
                for child in sidecar_children.iter() {
                    Self::collect_imported_settings_from_node(
                        child,
                        false,
                        true,
                        providers,
                        transition.clone(),
                        dependencies,
                    );
                }
                return;
            }
            if !descend_components {
                return;
            }
        }

        let children = children.get();
        for child in children.iter() {
            Self::collect_imported_settings_from_node(
                child,
                in_import_settings,
                descend_components,
                providers,
                transition.clone(),
                dependencies,
            );
        }
        let sidecar_children = borrow!(node.sidecar_children).clone();
        for child in sidecar_children.iter() {
            if !descend_components && !child.branch_may_import() {
                continue;
            }
            Self::collect_imported_settings_from_node(
                child,
                in_import_settings,
                descend_components,
                providers,
                transition.clone(),
                dependencies,
            );
        }
    }

    pub fn sync_imported_settings(self: &Rc<Self>, context: &Rc<RuntimeContext>) {
        if !self.scope_may_import() && self.imported_settings_signature.borrow().is_empty() {
            return;
        }
        let _phase = context.startup_phase("settings.discover");
        #[cfg(test)]
        self.settings_discoveries
            .set(self.settings_discoveries.get() + 1);
        let children = self.scoped_import_children();
        let mut dependencies = vec![children.untyped(), self.settings_revision().untyped()];
        let mut providers = Vec::new();
        let children = children.get();
        for child in children.iter() {
            Self::collect_imported_settings_from_node(
                child,
                false,
                false,
                &mut providers,
                None,
                &mut dependencies,
            );
        }
        let sidecar_children = borrow!(self.sidecar_children).clone();
        for child in sidecar_children
            .iter()
            .filter(|child| child.branch_may_import())
        {
            Self::collect_imported_settings_from_node(
                child,
                false,
                false,
                &mut providers,
                None,
                &mut dependencies,
            );
        }
        self.bind_imported_settings_observer(context, dependencies);

        let signature = providers
            .iter()
            .map(DiscoveredSettingsProvider::signature)
            .collect::<Vec<_>>();
        let mut previous = self.imported_settings_signature.borrow_mut();
        let mut layers = self.imported_settings_layers.borrow_mut();
        if *previous == signature
            && providers
                .iter()
                .zip(layers.iter())
                .all(|(provider, layer)| provider.has_same_transition(layer))
        {
            return;
        }

        // Retain lexical stacks when another import is added, removed or
        // reordered. Their identity is also how receivers recognize a binding
        // whose inputs are unchanged.
        let mut retained: HashMap<_, _> = previous
            .drain(..)
            .zip(layers.drain(..))
            .map(|(entry, layer)| (entry.provider_id, (entry, layer)))
            .collect();
        layers.extend(
            providers
                .into_iter()
                .zip(&signature)
                .map(|(provider, entry)| {
                    retained
                        .remove(&entry.provider_id)
                        .filter(|(old, layer)| old == entry && provider.has_same_transition(layer))
                        .map_or_else(|| provider.materialize(), |(_, layer)| layer)
                }),
        );
        *previous = signature;
        drop(layers);
        drop(previous);

        let root_children = self.children.get();
        for child in root_children.iter() {
            if child.is_import_settings_node() {
                continue;
            }
            child.recurse_reapply_runtime_settings_for_component_owner(self.id, context);
            child.recurse_emit_mount_updates();
        }
    }

    fn invalidate_settings_source(&self) {
        if let Some(revision) = self.settings_source_revision.borrow().as_ref() {
            revision.set(revision.get().wrapping_add(1));
        }
    }

    fn bind_imported_settings_observer(
        self: &Rc<Self>,
        context: &Rc<RuntimeContext>,
        dependencies: Vec<pax_runtime_api::properties::UntypedProperty>,
    ) {
        let mut observer = self.imported_settings_observer.borrow_mut();
        if observer.as_ref().is_some_and(|(_, previous)| {
            previous.len() == dependencies.len()
                && previous
                    .iter()
                    .zip(&dependencies)
                    .all(|(a, b)| a.get_id() == b.get_id())
        }) {
            return;
        }
        let weak_self = Rc::downgrade(self);
        let ctx = Rc::clone(context);
        let computation = LocalProperty::computed_with_name(
            move || {
                if let Some(node) = weak_self.upgrade() {
                    node.sync_imported_settings(&ctx);
                }
            },
            &dependencies,
            "imported settings discovery",
        );
        // Preserve identity when a structural change replaces the dependencies,
        // even when discovery is executing inside this effect. The replacement
        // settles once; unchanged inputs never enqueue it again.
        let effect = if let Some((effect, _)) = observer.as_ref() {
            effect.replace_with(computation);
            effect.clone()
        } else {
            computation
        };
        context.register_expanded_node_effect_property_named(
            self,
            &effect,
            "imported settings discovery",
        );
        *observer = Some((effect, dependencies));
    }

    pub fn recurse_render_queue(
        self: &Rc<Self>,
        ctx: &Rc<RuntimeContext>,
        rcs: &mut dyn RenderContext,
    ) {
        if self.is_render_source() {
            return;
        }
        let cp = self.get_common_properties();
        let cp = borrow!(cp);
        if cp.unclippable.get().unwrap_or(false) {
            ctx.queue_render(Rc::clone(&self));
        } else {
            self.recurse_render(ctx, rcs);
        }
    }

    pub(crate) fn render_parent_node(&self) -> Option<Rc<ExpandedNode>> {
        borrow!(self.render_parent).upgrade()
    }

    /// Flights have viewport presentation while retaining a logical layout parent.
    pub(crate) fn presentation_parent_node(&self) -> Option<Rc<ExpandedNode>> {
        if self.move_in_flight.get() {
            None
        } else {
            self.render_parent_node()
        }
    }

    pub(crate) fn rebind_move_presentation(self: &Rc<Self>, context: &Rc<RuntimeContext>) {
        context.forget_admission_owner(self.id.to_u32());
        if let Some(parent) = self.render_parent_node() {
            if self.move_in_flight.get() {
                self.ensure_parent_bindings(
                    &parent,
                    context,
                    &LocalProperty::new(None),
                    &LocalProperty::new(None),
                );
            } else {
                self.ensure_parent_bindings(
                    &parent,
                    context,
                    &parent.parent_frame,
                    &parent.liquid_glass_scope,
                );
            }
        }
        self.rebind_parent_bounds_for_mounted_subtree(context);
    }

    pub(crate) fn is_unclippable(&self) -> bool {
        let cp = self.get_common_properties();
        let cp = borrow!(cp);
        cp.unclippable.get().unwrap_or(false)
    }

    pub(crate) fn recurse_render_filtered(
        self: &Rc<Self>,
        ctx: &Rc<RuntimeContext>,
        rcs: &mut dyn RenderContext,
        render_path_nodes: &HashSet<ExpandedNodeIdentifier>,
        dirty_nodes: &HashSet<ExpandedNodeIdentifier>,
        stats: &mut FilteredRenderStats,
    ) {
        if self.is_render_source() {
            return;
        }
        stats.path_nodes_visited += 1;
        #[cfg(feature = "shaders")]
        if self.render_shader_effect(ctx, rcs) {
            return;
        }
        borrow!(self.instance_node).handle_pre_render(&self, ctx, rcs);
        for child in self.presentation_children(ctx).iter().rev() {
            if render_path_nodes.contains(&child.id) {
                child.recurse_render_filtered(ctx, rcs, render_path_nodes, dirty_nodes, stats);
            } else {
                stats.skipped_subtrees += 1;
            }
        }
        if dirty_nodes.contains(&self.id) {
            borrow!(self.instance_node).render(&self, ctx, rcs);
            stats.dirty_nodes_rendered += 1;
        }
        borrow!(self.instance_node).handle_post_render(&self, ctx, rcs);
    }

    pub fn recurse_render(self: &Rc<Self>, ctx: &Rc<RuntimeContext>, rcs: &mut dyn RenderContext) {
        if self.is_render_source() {
            return;
        }
        #[cfg(feature = "shaders")]
        if self.render_shader_effect(ctx, rcs) {
            return;
        }
        borrow!(self.instance_node).handle_pre_render(&self, ctx, rcs);
        for child in self.presentation_children(ctx).iter().rev() {
            child.recurse_render_queue(ctx, rcs);
        }
        borrow!(self.instance_node).render(&self, ctx, rcs);
        borrow!(self.instance_node).handle_post_render(&self, ctx, rcs);
    }

    /// Records a detached source using ordinary vector hooks without presenting it or allocating
    /// native surfaces. Structural components retain their normal back-to-front child order.
    pub fn recurse_render_alpha_source(
        self: &Rc<Self>,
        ctx: &Rc<RuntimeContext>,
        rcs: &mut dyn RenderContext,
    ) {
        assert!(self.is_render_source() && rcs.alpha_source_layer().is_some());
        let mut deferred = Vec::new();
        self.render_alpha_source_inner(ctx, rcs, &mut deferred);
        let mut next = 0;
        while next < deferred.len() {
            let node = Rc::clone(&deferred[next]);
            next += 1;
            node.render_alpha_source_inner(ctx, rcs, &mut deferred);
        }
    }

    fn render_alpha_source_inner(
        self: &Rc<Self>,
        ctx: &Rc<RuntimeContext>,
        rcs: &mut dyn RenderContext,
        deferred: &mut Vec<Rc<ExpandedNode>>,
    ) {
        #[cfg(feature = "shaders")]
        assert!(
            borrow!(self.instance_node).shader_effect(self).is_none(),
            "shader effects inside detached mask sources are unsupported"
        );
        let supported = borrow!(self.instance_node).supports_alpha_source_render();
        let structural = {
            let instance = borrow!(self.instance_node);
            let flags = instance.base().flags();
            flags.layer == Layer::DontCare || flags.is_component
        };
        if !supported && !structural {
            return;
        }
        if supported {
            borrow!(self.instance_node).handle_pre_render(self, ctx, rcs);
        }
        for child in self.presentation_children(ctx).iter().rev() {
            if child.is_unclippable() {
                deferred.push(Rc::clone(child));
            } else {
                child.render_alpha_source_inner(ctx, rcs, deferred);
            }
        }
        if supported {
            borrow!(self.instance_node).render(self, ctx, rcs);
            borrow!(self.instance_node).handle_post_render(self, ctx, rcs);
        }
    }

    pub(crate) fn with_binding_scope<R>(&self, callback: impl FnOnce() -> R) -> R {
        self.property_binding_scope.borrow().with_graph(callback)
    }

    /// Manages unpacking an `Rc<RefCell<PaxValue>>`, downcasting into
    /// the parameterized `target_type`, and executing a provided closure `body` in the
    /// context of that unwrapped variant (including support for mutable operations),
    /// the closure is executed.  Used at least by calculating properties in `expand_node` and
    /// passing `&mut self` into event handlers (where the typed `self` is retrieved from an instance of `PaxValue`)
    pub fn with_properties_unwrapped<T: ToFromPaxAny, R>(
        &self,
        callback: impl FnOnce(&mut T) -> R,
    ) -> R {
        self.try_with_properties_unwrapped(callback)
            .expect("properties not of expected type")
    }

    pub fn try_with_properties_unwrapped<T: ToFromPaxAny, R>(
        &self,
        callback: impl FnOnce(&mut T) -> R,
    ) -> Option<R> {
        // Borrow the contents of the RefCell mutably.
        let properties = borrow_mut!(self.properties);
        let mut borrowed = borrow_mut!(properties);
        // Downcast the unwrapped value to the specified `target_type` (or panic)
        let Ok(mut val) = T::mut_from_pax_any(&mut *borrowed) else {
            return None;
        };
        self.property_binding_scope
            .borrow()
            .with_graph(|| Some(callback(&mut val)))
    }

    pub fn recurse_visit_postorder(self: &Rc<Self>, func: &mut impl FnMut(&Rc<Self>)) {
        if self.attached.get() == 0 || self.is_preparing() {
            return;
        }
        // NOTE: This is to make sure the projected children list is updated before trying to access children,
        // to make stacker/scroller behave correctly when the number of children is dynamic.
        self.compute_flattened_projected_children();
        for child in self.children.get().iter().rev() {
            child.recurse_visit_postorder(func)
        }
        func(self);
    }

    pub fn get_node_context(self: &Rc<Self>, ctx: &Rc<RuntimeContext>) -> NodeContext {
        let _phase = ctx.startup_phase("node.context");
        let globals = ctx.shared_globals();
        let viewport = super::viewport_info_property(&globals.viewport);
        let target = LocalProperty::new(globals.target);
        let layout_bounds = self.layout_bounds.clone();
        let deps = [layout_bounds.untyped()];
        let bounds_name = format!("node context bounds (node id: {})", self.id.0);
        let bounds_self = LocalProperty::computed_with_cutoff_and_name(
            move || layout_bounds.get(),
            &deps,
            <(f64, f64)>::eq,
            &bounds_name,
        );
        let render_parent = borrow!(self.render_parent).upgrade();
        let parent_bounds = render_parent
            .as_ref()
            .map(|parent| parent.layout_bounds.clone())
            .unwrap_or_else(|| {
                let viewport = globals.viewport.clone();
                let deps = [viewport.untyped()];
                LocalProperty::computed(move || viewport.get().bounds, &deps)
            });
        let (parent_padding_x, parent_padding_y) = render_parent
            .as_ref()
            .map(|parent| {
                let common_props = parent.get_common_properties();
                let common_props = borrow!(common_props);
                (
                    common_props.padding_x.clone(),
                    common_props.padding_y.clone(),
                )
            })
            .unwrap_or_default();
        let deps = [
            parent_bounds.untyped(),
            parent_padding_x.untyped(),
            parent_padding_y.untyped(),
        ];
        let bounds_parent = LocalProperty::computed(
            move || {
                apply_padding_frame(
                    TransformAndBounds {
                        transform: Default::default(),
                        bounds: parent_bounds.get(),
                    },
                    parent_padding_x.get(),
                    parent_padding_y.get(),
                )
                .bounds
            },
            &deps,
        );

        let owns_projected_children = borrow!(self.instance_node).base().flags().is_component
            || borrow!(self.expanded_projected_children).is_some();

        let projected_children_count = if owns_projected_children {
            self.flattened_projected_children_count.clone()
        } else {
            self.containing_component
                .upgrade()
                .map(|v| v.flattened_projected_children_count.clone())
                .unwrap_or_default()
        };

        let projected_children = if owns_projected_children {
            self.expanded_and_flattened_projected_children.clone()
        } else {
            self.containing_component
                .upgrade()
                .map(|v| v.expanded_and_flattened_projected_children.clone())
                .unwrap_or_default()
        };

        let projected_children_changed = if owns_projected_children {
            self.projected_children_changed.clone()
        } else {
            self.containing_component
                .upgrade()
                .map(|v| v.projected_children_changed.clone())
                .unwrap_or_default()
        };
        // Normalize semantic payload for container consumers. This hides the
        // engine transport distinction (`Owned` vs `Projected`) behind the
        // single concept "received children".
        let received_children = match borrow!(self.instance_node).received_children_source() {
            ReceivedChildrenSource::Owned => self.active_children_view.clone(),
            ReceivedChildrenSource::Projected => {
                if owns_projected_children {
                    self.expanded_and_flattened_projected_children.clone()
                } else {
                    self.containing_component
                        .upgrade()
                        .map(|v| v.expanded_and_flattened_projected_children.clone())
                        .unwrap_or_default()
                }
            }
        };
        let owned =
            borrow!(self.instance_node).received_children_source() == ReceivedChildrenSource::Owned;
        let membership_generation = if owned {
            self.presentation_children_generation.clone()
        } else if owns_projected_children {
            self.projected_placement_generation.clone()
        } else {
            self.containing_component
                .upgrade()
                .map(|owner| owner.projected_placement_generation.clone())
                .unwrap_or_default()
        };
        let deps = [received_children.untyped(), membership_generation.untyped()];
        let weak_node = Rc::downgrade(self);
        let context = Rc::clone(ctx);
        // Keep generations by value: old Rc values observe a later remount too.
        // Put the cutoff directly on the public property so an immediate get()
        // after a move resolves it without waiting for queued propagation.
        let identities = Rc::new(RefCell::new(None));
        let initial_identities = identities.clone();
        let received_children = LocalProperty::computed_with_cutoff_and_name(
            move || {
                let children = received_children.get();
                let children = if owned {
                    weak_node
                        .upgrade()
                        .map(|node| context.placed_children(&node, children))
                        .unwrap_or_default()
                } else {
                    children
                        .into_iter()
                        .filter(|child| !context.is_transferred(child.id))
                        .collect()
                };
                if initial_identities.borrow().is_none() {
                    *initial_identities.borrow_mut() = Some(received_children_signature(&children));
                }
                children
            },
            &deps,
            move |_, new| {
                let current = received_children_signature(new);
                let mut previous = identities.borrow_mut();
                let unchanged = previous.as_ref() == Some(&current);
                *previous = Some(current);
                unchanged
            },
            &format!("received children membership (node id: {})", self.id.0),
        );
        let received_children_count_source = received_children.clone();
        // Share the raw membership dependencies so direct count reads also
        // resolve a pending change before the reactive queue is drained.
        let received_children_count = LocalProperty::computed_with_cutoff_and_name(
            move || received_children_count_source.get().len(),
            &[
                received_children.untyped(),
                deps[0].clone(),
                deps[1].clone(),
            ],
            usize::eq,
            &format!("received children count (node id: {})", self.id.0),
        );
        let received_children_signal = received_children.clone();
        let received_children_changed = LocalProperty::computed(
            move || {
                let _ = received_children_signal.get();
            },
            &[received_children.untyped()],
        );
        // Normalize the corresponding exit-retained payload set. These nodes
        // are no longer active content, but containers may still need them for
        // ghosting or overlay placement while `@out` transitions finish.
        let retained_received_children =
            match borrow!(self.instance_node).received_children_source() {
                ReceivedChildrenSource::Owned => self.exiting_children_view.clone(),
                ReceivedChildrenSource::Projected
                    if borrow!(self.expanded_projected_children).is_some() =>
                {
                    self.exiting_children_view.clone()
                }
                ReceivedChildrenSource::Projected => LocalProperty::default(),
            };
        let retained_received_children_signal = retained_received_children.clone();
        let retained_received_children_changed = LocalProperty::computed(
            move || {
                let _ = retained_received_children_signal.get();
            },
            &[retained_received_children.untyped()],
        );

        let last_frame = Rc::new(RefCell::new(globals.elapsed_frames.get()));
        let suspended = self.suspended.clone();
        let elapsed_frames = globals.elapsed_frames.clone();
        let elapsed_millis = globals.elapsed_millis.clone();
        let deps = [elapsed_frames.untyped(), suspended.untyped()];
        // TODO: this still triggers the dirty dag dependencies of elapsed
        // frames even if the value is the same. Try to make it not trigger
        // dependencides when frozen
        let elapsed_frames_frozen_if_suspended = LocalProperty::computed(
            move || {
                if suspended.get() {
                    *borrow!(last_frame)
                } else {
                    let val = elapsed_frames.get();
                    *borrow_mut!(last_frame) = val;
                    val
                }
            },
            &deps,
        );
        // PREF: possibly change this to just take a reference to expanded node, and
        // expose methods to retrieve these values from the expanded noe when
        // needed, instead of re-creating/copying
        NodeContext {
            slot_index: self.slot_index.clone(),
            expression_stack: Rc::clone(&self.stack),
            store_generation: self.stores.generation(),
            expanded_node: Rc::downgrade(&self),
            containing_component: Weak::clone(&self.containing_component),
            elapsed_frames: elapsed_frames_frozen_if_suspended,
            elapsed_millis,
            gyro: globals.gyro.clone(),
            accel: globals.accel.clone(),
            bounds_self,
            bounds_parent,
            measured_size: self.measured_size.clone(),
            subtree_layout_hull: self.subtree_layout_hull.clone(),
            runtime_context: ctx.clone(),
            platform: globals.platform.clone(),
            os: globals.os.clone(),
            target,
            viewport,
            get_elapsed_millis: globals.get_elapsed_millis.clone(),
            projected_children_count,
            projected_children,
            node_transform_and_bounds: self.transform_and_bounds.get(),
            captured_event_geometry: None,
            projected_children_changed,
            received_children,
            received_children_count,
            received_children_changed,
            retained_received_children,
            retained_received_children_changed,
            #[cfg(feature = "designtime")]
            designtime: globals.designtime.clone(),
        }
    }

    /// Drawing placement inputs for primitives opting into retained motion.
    /// Content effects still observe paint, shape and opacity. The runtime
    /// independently schedules pose-only replay without invalidating local paint.
    pub fn canvas_placement_dependencies(&self) -> Vec<pax_runtime_api::properties::UntypedProperty> {
        #[cfg(feature = "3d")]
        if self.is_geometry_source() {
            return vec![self.local_spatial_geometry.untyped()];
        }
        #[cfg(feature = "3d")]
        if self.motion_retained.get() {
            return vec![self.layout_bounds.untyped(), self.canvas_local_placement.untyped()];
        }
        vec![
            self.canvas_transform_and_bounds.untyped(),
            #[cfg(feature = "3d")]
            self.presentation_geometry.untyped(),
        ]
    }

    pub fn get_common_properties(&self) -> Rc<RefCell<CommonProperties>> {
        Rc::clone(&*borrow!(self.common_properties))
    }

    pub fn is_layout_breakout(&self) -> bool {
        let common_props = self.get_common_properties();
        let is_breakout = borrow!(common_props).layout_role.get() == Some(LayoutRole::Breakout);
        is_breakout
    }

    /// Whether the ancestor composition supports opaque mesh content.
    #[cfg(feature = "3d")]
    pub fn permits_opaque_mesh_content(&self) -> bool {
        self.opaque_mesh_content_allowed.get()
    }

    /// Reactive ancestor eligibility, independent of placement changes. Components
    /// can use this to switch rendering strategies when a mask changes mode.
    #[cfg(feature = "3d")]
    pub fn opaque_mesh_content_allowed(&self) -> LocalProperty<bool> {
        self.opaque_mesh_content_allowed.clone()
    }

    #[cfg(feature = "3d")]
    fn bind_opaque_mesh_content(&self) {
        let Some(parent) = self
            .render_parent_node()
            .filter(|p| self.render_source_owner() != Some(p.id))
        else {
            self.opaque_mesh_content_allowed
                .replace_with_literal(true, None);
            return;
        };
        let instance = parent.instance_node.borrow().clone();
        let mut deps = instance.opaque_mesh_content_dependencies(&parent);
        // Captures resolve internal depth before ancestor masks apply to their
        // flattened output. Detached mask sources likewise start a fresh scope.
        #[cfg(feature = "shaders")]
        let capture = instance.shader_effect(&parent).is_some();
        #[cfg(not(feature = "shaders"))]
        let capture = false;
        let inherited = parent.opaque_mesh_content_allowed.clone();
        if !capture {
            deps.push(inherited.untyped());
        }
        let parent = Rc::downgrade(&parent);
        self.opaque_mesh_content_allowed
            .replace_with_computed_cutoff(
                move || {
                    parent.upgrade().is_none_or(|parent| {
                        instance.permits_opaque_mesh_content(&parent)
                            && (capture || inherited.get())
                    })
                },
                &deps,
                bool::eq,
                "opaque mesh permission",
            );
    }

    fn clear_projected_membership_index(&self) {
        self.expanded_and_flattened_projected_children.read(|old| {
            for child in old {
                if child.projected_membership_owner.get() == Some(self.id) {
                    child.projected_membership_owner.set(None);
                }
            }
        });
    }

    pub fn compute_flattened_projected_children(&self) {
        // All of this should ideally be reactively updated,
        // but currently doesn't exist a way to "listen to"
        // an entire node tree, and generate the flattened list
        // only when changed.
        if let Some(projected_children) = borrow!(self.expanded_projected_children).as_ref() {
            let new_flattened = flatten_expanded_nodes_for_projection(projected_children);
            let old_and_new_filtered_same =
                self.expanded_and_flattened_projected_children
                    .read(|flattened| {
                        flattened
                            .iter()
                            .map(|n| n.id)
                            .eq(new_flattened.iter().map(|n| n.id))
                    });

            if !old_and_new_filtered_same {
                // Index the semantic source once when projection changes. A
                // later move/remount can notify its consumers without scanning
                // their children or forcing structural work during teardown.
                self.clear_projected_membership_index();
                for child in &new_flattened {
                    child.projected_membership_owner.set(Some(self.id));
                }
                self.flattened_projected_children_count
                    .set(new_flattened.len());
                self.expanded_and_flattened_projected_children
                    .set(new_flattened);
                for (i, projected_child) in self
                    .expanded_and_flattened_projected_children
                    .get()
                    .iter()
                    .enumerate()
                {
                    if projected_child.slot_index.get() != Some(i) {
                        projected_child.slot_index.set(Some(i));
                    };
                }
            }
        }
    }

    dispatch_event_handler!(dispatch_scroll, Scroll, SCROLL_HANDLERS, true);
    dispatch_event_handler!(dispatch_touch_start, TouchStart, TOUCH_START_HANDLERS, true);

    dispatch_event_handler!(dispatch_touch_move, TouchMove, TOUCH_MOVE_HANDLERS, true);
    dispatch_event_handler!(dispatch_touch_end, TouchEnd, TOUCH_END_HANDLERS, true);
    dispatch_event_handler!(
        dispatch_touch_cancel,
        TouchCancel,
        TOUCH_CANCEL_HANDLERS,
        true
    );
    dispatch_event_handler!(dispatch_key_down, KeyDown, KEY_DOWN_HANDLERS, false);
    dispatch_event_handler!(dispatch_key_up, KeyUp, KEY_UP_HANDLERS, false);
    dispatch_event_handler!(dispatch_key_press, KeyPress, KEY_PRESS_HANDLERS, false);
    dispatch_event_handler!(
        dispatch_checkbox_change,
        CheckboxChange,
        CHECKBOX_CHANGE_HANDLERS,
        true
    );
    dispatch_event_handler!(
        dispatch_slider_change,
        SliderChange,
        SLIDER_CHANGE_HANDLERS,
        true
    );
    dispatch_event_handler!(
        dispatch_textbox_change,
        TextboxChange,
        TEXTBOX_CHANGE_HANDLERS,
        true
    );
    dispatch_event_handler!(dispatch_text_input, TextInput, TEXT_INPUT_HANDLERS, true);
    dispatch_event_handler!(
        dispatch_textbox_input,
        TextboxInput,
        TEXTBOX_INPUT_HANDLERS,
        true
    );
    dispatch_event_handler!(
        dispatch_button_click_handlers,
        ButtonClick,
        BUTTON_CLICK_HANDLERS,
        true
    );
    dispatch_event_handler!(dispatch_submit, Submit, SUBMIT_HANDLERS, true);

    /// Dispatches activation, then the originating primitive's default action.
    /// Stopping propagation does not cancel that action; preventing default does.
    pub fn dispatch_button_click(
        self: &Rc<Self>,
        event: Event<ButtonClick>,
        globals: &Globals,
        ctx: &Rc<RuntimeContext>,
    ) -> bool {
        if self.is_render_source() || self.attached.get() == 0 || !ctx.accepts_startup_input(self) {
            return event.cancelled();
        }
        if self.dispatch_button_click_handlers(event, globals, ctx) {
            return true;
        }
        if self.attached.get() == 0 {
            return false;
        }
        borrow!(self.instance_node).handle_button_click_default(self, ctx)
    }

    /// Starts a submission at this node. Detached and non-interactive sources are ignored.
    pub fn emit_submit(self: &Rc<Self>, trigger: SubmitTrigger, ctx: &Rc<RuntimeContext>) -> bool {
        if self.is_render_source() || self.attached.get() == 0 || !ctx.accepts_startup_input(self) {
            return false;
        }
        self.dispatch_submit(
            Event::new(Submit {
                origin: self.id.to_u32(),
                trigger,
            }),
            &ctx.shared_globals(),
            ctx,
        )
    }
    dispatch_event_handler!(
        dispatch_photo_picker_change,
        PhotoPickerChange,
        PHOTO_PICKER_CHANGE_HANDLERS,
        true
    );
    dispatch_event_handler!(dispatch_mouse_down, MouseDown, MOUSE_DOWN_HANDLERS, true);
    dispatch_event_handler!(dispatch_mouse_up, MouseUp, MOUSE_UP_HANDLERS, true);
    dispatch_event_handler!(
        dispatch_mouse_cancel,
        MouseCancel,
        MOUSE_CANCEL_HANDLERS,
        true
    );
    dispatch_event_handler!(dispatch_mouse_move, MouseMove, MOUSE_MOVE_HANDLERS, true);
    dispatch_event_handler!(dispatch_mouse_over, MouseOver, MOUSE_OVER_HANDLERS, false);
    dispatch_event_handler!(dispatch_mouse_out, MouseOut, MOUSE_OUT_HANDLERS, false);
    dispatch_event_handler!(
        dispatch_double_click,
        DoubleClick,
        DOUBLE_CLICK_HANDLERS,
        true
    );
    dispatch_event_handler!(
        dispatch_context_menu,
        ContextMenu,
        CONTEXT_MENU_HANDLERS,
        true
    );
    fn dispatch_pointer_activation(
        self: &Rc<Self>,
        event: Event<Click>,
        source: PointerActivationSource,
        ctx: &Rc<RuntimeContext>,
    ) -> bool {
        if ctx.input_suspended(self) {
            return event.cancelled();
        }
        let touch = matches!(source, PointerActivationSource::Touch);
        if let Some(routing) = ctx.active_captured_input() {
            return routing.activation(ctx, self, &event, touch);
        }
        let outside = ctx.outside_clicks.borrow().snapshot(self);
        let cancelled = self.bubble_pointer_activation(&event, touch, ctx);
        if let Some(recipients) = outside {
            ctx.notify_click_outside(recipients, &event.args);
        }
        cancelled
    }

    fn bubble_pointer_activation(
        self: &Rc<Self>,
        event: &Event<Click>,
        touch: bool,
        ctx: &Rc<RuntimeContext>,
    ) -> bool {
        if ctx.input_suspended(self) {
            return event.cancelled();
        }
        let handler_key = self.pointer_activation_handler(touch);

        if let Some(handler_key) = handler_key {
            self.run_event_handlers_for_key(handler_key, event, ctx);
        }

        if !event.propagation_stopped() {
            if let Some(parent) = self.template_parent.upgrade() {
                return parent.bubble_pointer_activation(event, touch, ctx);
            }
        }
        event.cancelled()
    }

    pub(crate) fn pointer_activation_handler(&self, touch: bool) -> Option<&'static str> {
        match (
            self.has_event_handlers(CLICK_HANDLERS),
            self.has_event_handlers(TAP_HANDLERS),
            touch,
        ) {
            (true, true, false) | (true, false, _) => Some(CLICK_HANDLERS),
            (true, true, true) | (false, true, _) => Some(TAP_HANDLERS),
            (false, false, _) => None,
        }
    }

    pub fn dispatch_click(
        self: &Rc<Self>,
        event: Event<Click>,
        _globals: &Globals,
        ctx: &Rc<RuntimeContext>,
    ) -> bool {
        self.dispatch_pointer_activation(event, PointerActivationSource::Mouse, ctx)
    }

    pub fn dispatch_tap(
        self: &Rc<Self>,
        event: Event<Click>,
        _globals: &Globals,
        ctx: &Rc<RuntimeContext>,
    ) -> bool {
        self.dispatch_pointer_activation(event, PointerActivationSource::Touch, ctx)
    }

    dispatch_event_handler!(dispatch_wheel, Wheel, WHEEL_HANDLERS, true);
    dispatch_event_handler!(dispatch_drop, Drop, DROP_HANDLERS, true);
    dispatch_event_handler!(dispatch_gyro, Gyro, GYRO_HANDLERS, false);
    dispatch_event_handler!(dispatch_accel, Accel, ACCEL_HANDLERS, false);
    dispatch_event_handler!(dispatch_focus, Focus, FOCUSED_HANDLERS, false);
    dispatch_event_handler!(
        dispatch_select_start,
        SelectStart,
        SELECT_START_HANDLERS,
        false
    );

    pub fn dispatch_custom_event(
        self: &Rc<Self>,
        identifier: &str,
        ctx: &Rc<RuntimeContext>,
    ) -> Result<(), String> {
        if self.attached.get() == 0 {
            return Ok(());
        }
        let _graph = ctx.property_graph.enter();
        let component_origin_instance = borrow!(self.instance_node);
        let registry = component_origin_instance
            .base()
            .handler_registry
            .as_ref()
            .ok_or_else(|| "no registry present".to_owned())?;

        let parent_component = self
            .containing_component
            .upgrade()
            .ok_or_else(|| "can't dispatch from root (has no parent)".to_owned())?;
        if parent_component.attached.get() == 0 {
            return Ok(());
        }
        let _scope = parent_component.property_binding_scope.borrow().enter();
        let properties = borrow!(parent_component.properties);

        for handler in borrow!(registry)
            .handlers
            .get(identifier)
            .expect("presence should have been checked when added to custom_event_queue")
        {
            (handler.function)(Rc::clone(&*properties), &self.get_node_context(ctx), None)
        }
        Ok(())
    }

    // Sets measured bounds when the chassis or container layout resolves them empirically.
    pub fn set_measured_size(self: &Rc<ExpandedNode>, width: f64, height: f64) {
        self.measured_size.set(Some((width, height)));
    }

    // Backward-compatible alias used by chassis interrupt plumbing.
    pub fn chassis_resize_request(self: &Rc<ExpandedNode>, width: f64, height: f64) {
        self.set_measured_size(width, height);
    }

    /// Helper method that returns a collection of common properties
    /// related to layout (position, size, scale, anchor, etc),
    pub fn layout_properties(self: &Rc<ExpandedNode>) -> LocalProperty<LayoutProperties> {
        let common_props = self.get_common_properties();
        let common_props = borrow!(common_props);
        let cp_width = common_props.width.clone();
        let cp_height = common_props.height.clone();
        let cp_transform = common_props.transform.clone();
        let cp_anchor_x = common_props.anchor_x.clone();
        let cp_anchor_y = common_props.anchor_y.clone();
        let cp_scale_x = common_props.scale_x.clone();
        let cp_scale_y = common_props.scale_y.clone();
        let cp_skew_x = common_props.skew_x.clone();
        let cp_skew_y = common_props.skew_y.clone();
        let cp_rotate = common_props.rotate.clone();
        let cp_x = common_props.x.clone();
        let cp_y = common_props.y.clone();
        let measured_size = self.measured_size.clone();
        let deps = [
            cp_width.untyped(),
            cp_height.untyped(),
            cp_transform.untyped(),
            cp_anchor_x.untyped(),
            cp_anchor_y.untyped(),
            cp_scale_x.untyped(),
            cp_scale_y.untyped(),
            cp_skew_x.untyped(),
            cp_skew_y.untyped(),
            cp_rotate.untyped(),
            cp_x.untyped(),
            cp_y.untyped(),
            measured_size.untyped(),
        ];

        LocalProperty::computed(
            move || {
                // Used for auto sized text, might be used for other things later
                let fallback = measured_size.get();
                let (w_fallback, h_fallback) = match fallback {
                    Some((wf, hf)) => (Some(wf), Some(hf)),
                    None => (None, None),
                };

                LayoutProperties {
                    x: cp_x.get(),
                    y: cp_y.get(),
                    width: cp_width
                        .get()
                        .or(w_fallback.map(|v| Size::Pixels(v.into()))),
                    height: cp_height
                        .get()
                        .or(h_fallback.map(|v| Size::Pixels(v.into()))),
                    rotate: cp_rotate.get(),
                    // TODO make the common prop only accept percent
                    scale_x: cp_scale_x
                        .get()
                        .map(|v| Percent((100.0 * v.expect_percent()).into())),
                    scale_y: cp_scale_y
                        .get()
                        .map(|v| Percent((100.0 * v.expect_percent()).into())),
                    anchor_x: cp_anchor_x.get(),
                    anchor_y: cp_anchor_y.get(),
                    skew_x: cp_skew_x.get(),
                    skew_y: cp_skew_y.get(),
                }
            },
            &deps,
        )
    }
}

#[cfg(test)]
mod import_settings_identity_tests {
    use crate::rendering::is_import_settings_type_id;
    use pax_manifest::{binary, PaxManifest, TypeId};

    #[test]
    fn borrowed_import_settings_identity_matches_owned_identity_and_binary_roundtrip() {
        let mut cases = vec![
            (TypeId::default(), false),
            (TypeId::build_if(), false),
            (TypeId::build_router(), false),
            (TypeId::build_slot(), false),
            (TypeId::build_repeat(), false),
            (TypeId::build_comment(), false),
            (TypeId::build_range("ImportSettings"), false),
            (TypeId::build_option("ImportSettings"), false),
            (TypeId::build_vector("ImportSettings"), false),
            (TypeId::build_map("ImportSettings", "ImportSettings"), false),
            (
                TypeId::build_singleton("pax_std::ImportSettings", None),
                true,
            ),
            // The authored Pascal name, rather than the Rust import path, is the contract.
            (
                TypeId::build_singleton("test::Other", Some("ImportSettings")),
                true,
            ),
            (
                TypeId::build_singleton("test::ImportSettings", Some("Other")),
                false,
            ),
        ];
        for name in [
            "ImportSettings",
            "importsettings",
            "ImportSettings ",
            "",
            "Theme",
            "ÍmportSettings",
        ] {
            let expected = name == "ImportSettings";
            cases.extend([
                (TypeId::build_primitive(name), expected),
                (
                    TypeId::build_singleton("test::Component", Some(name)),
                    expected,
                ),
                (TypeId::build_blank_component(name), expected),
            ]);
        }
        assert!(!is_import_settings_type_id(None));
        for (type_id, expected) in cases {
            let manifest = PaxManifest {
                main_component_type_id: type_id.clone(),
                components: Default::default(),
                type_table: Default::default(),
                assets_dirs: vec![],
                engine_import_path: "pax_engine".into(),
            };
            let decoded = binary::from_slice(&binary::to_vec(&manifest).unwrap()).unwrap();
            for candidate in [&type_id, &decoded.main_component_type_id] {
                assert_eq!(
                    candidate.get_pascal_identifier().as_deref() == Some("ImportSettings"),
                    expected,
                    "owned identity: {candidate:?}"
                );
                assert_eq!(
                    is_import_settings_type_id(Some(candidate)),
                    expected,
                    "{candidate:?}"
                );
            }
        }
    }
}

fn layout_axis_can_contribute(size: Option<Size>, position: Option<Size>, measured: bool) -> bool {
    size.map_or(measured, |size| !size_depends_on_parent(size))
        && !position.is_some_and(size_depends_on_parent)
}

fn size_depends_on_parent(size: Size) -> bool {
    match size {
        Size::Pixels(_) => false,
        Size::Percent(percent) => percent.to_float().abs() > f64::EPSILON,
        Size::Combined(_, percent) => percent.to_float().abs() > f64::EPSILON,
    }
}

/// Given a projected child list, flatten away "slot-invisible" nodes (namely, `if` and `for`)
/// and return a top-level list of renderable projected children.
fn flatten_expanded_nodes_for_projection(nodes: &[Rc<ExpandedNode>]) -> Vec<Rc<ExpandedNode>> {
    let mut result: Vec<Rc<ExpandedNode>> = vec![];
    for node in nodes {
        if borrow!(node.instance_node).base().flags().invisible_to_slot {
            result.extend(flatten_expanded_nodes_for_projection(
                node.children
                    .get()
                    .clone()
                    .into_iter()
                    .collect::<Vec<_>>()
                    .as_slice(),
            ));
        } else {
            result.push(Rc::clone(&node))
        }
    }
    result
}

impl std::fmt::Debug for ExpandedNode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        //see: https://users.rust-lang.org/t/reusing-an-fmt-formatter/8531/4
        //maybe this utility should be moved to a more accessible place?
        pub struct Fmt<F>(pub F)
        where
            F: Fn(&mut fmt::Formatter) -> fmt::Result;

        impl<F> fmt::Debug for Fmt<F>
        where
            F: Fn(&mut fmt::Formatter) -> fmt::Result,
        {
            fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
                (self.0)(f)
            }
        }

        f.debug_struct("ExpandedNode")
            .field(
                "instance_node",
                &Fmt(|f| borrow!(self.instance_node).resolve_debug(f, Some(self))),
            )
            .field("id", &self.id)
            .field("common_properties", &borrow!(self.common_properties))
            .field("transform_and_bounds", &self.transform_and_bounds)
            .field("children", &self.children.get().iter().collect::<Vec<_>>())
            .field(
                "projected_children",
                &self
                    .expanded_and_flattened_projected_children
                    .get()
                    .iter()
                    .map(|v| v.id)
                    .collect::<Vec<_>>(),
            )
            .field("render_placement", &self.occlusion.get())
            .field(
                "containing_component",
                &self.containing_component.upgrade().map(|v| v.id.clone()),
            )
            .finish()
    }
}
