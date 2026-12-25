use std::{ops::Range, rc::Rc};
use_RefCell!();

use pax_runtime_api::pax_value::ImplToFromPaxAny;
use pax_runtime_api::{borrow, borrow_mut, use_RefCell, LocalProperty, PaxValue, ToPaxValue};

use crate::api::Layer;
use crate::{
    BaseInstance, ExpandedNode, InstanceFlags, InstanceNode, InstantiationArgs, RuntimeContext,
};

mod first_expansion;
pub(crate) use first_expansion::FirstExpansion;

/// A special "control-flow" primitive, Conditional (`if`) allows for a
/// subtree of a component template to be rendered conditionally,
/// based on the value of the property `boolean_expression`.
/// The Pax compiler handles ConditionalInstance specially
/// with the `if` syntax in templates.
pub struct ConditionalInstance {
    base: BaseInstance,
    branch_child_ranges: Vec<Range<usize>>,
}

impl ImplToFromPaxAny for ConditionalProperties {}

///Contains the expression of a conditional, evaluated as an expression.
#[derive(Default)]
pub struct ConditionalProperties {
    pub boolean_expression: LocalProperty<bool>,
    pub conditional_branches: Vec<LocalProperty<bool>>,
}

impl ToPaxValue for ConditionalProperties {
    fn to_pax_value(self) -> PaxValue {
        PaxValue::Object(
            vec![
                (
                    "boolean_expression".to_string(),
                    self.boolean_expression.to_pax_value(),
                ),
                (
                    "conditional_branches".to_string(),
                    self.conditional_branches.to_pax_value(),
                ),
            ]
            .into_iter()
            .collect(),
        )
    }
}

impl InstanceNode for ConditionalInstance {
    fn selects_admission_branch(&self) -> bool {
        true
    }

    fn may_supply_clip(&self) -> bool {
        false
    }

    fn supports_retained_motion(&self) -> bool {
        true
    }

    fn geometry_is_scroller_local(&self) -> bool {
        true
    }

    fn property_requires_input_recompute(&self, _property_name: &str) -> bool {
        false
    }

    fn property_requires_occlusion_recompute(&self, _property_name: &str) -> bool {
        // The child list already reports changes to the active branch.
        false
    }

    fn instantiate(args: InstantiationArgs) -> Rc<Self>
    where
        Self: Sized,
    {
        Rc::new(Self {
            base: BaseInstance::with_authored_children(
                args,
                InstanceFlags {
                    invisible_to_slot: true,
                    invisible_to_raycasting: true,
                    layer: Layer::DontCare,
                    is_component: false,
                    is_slot: false,
                },
            ),
            branch_child_ranges: vec![],
        })
    }

    fn handle_mount(
        self: Rc<Self>,
        expanded_node: &Rc<ExpandedNode>,
        context: &Rc<RuntimeContext>,
    ) {
        self.handle_setup(expanded_node, context, true);
    }

    fn handle_control_flow_node_expansion(
        self: Rc<Self>,
        expanded_node: &Rc<ExpandedNode>,
        context: &Rc<RuntimeContext>,
    ) {
        self.handle_setup(expanded_node, context, false);
    }

    fn resolve_debug(
        &self,
        f: &mut std::fmt::Formatter,
        _expanded_node: Option<&ExpandedNode>,
    ) -> std::fmt::Result {
        f.debug_struct("Conditional").finish()
    }

    fn base(&self) -> &BaseInstance {
        &self.base
    }
}

impl ConditionalInstance {
    fn selected_range(&self, branch: Option<usize>, len: usize) -> Range<usize> {
        match branch {
            Some(0) if self.branch_child_ranges.is_empty() => 0..len,
            Some(i) => self
                .branch_child_ranges
                .get(i)
                .map_or(0..0, |r| r.start.min(len)..r.end.min(len)),
            None => 0..0,
        }
    }

    pub fn instantiate_with_branch_child_ranges(
        args: InstantiationArgs,
        branch_child_ranges: Vec<Range<usize>>,
    ) -> Rc<Self> {
        Rc::new(Self {
            base: BaseInstance::with_authored_children(
                args,
                InstanceFlags {
                    invisible_to_slot: true,
                    invisible_to_raycasting: true,
                    layer: Layer::DontCare,
                    is_component: false,
                    is_slot: false,
                },
            ),
            branch_child_ranges,
        })
    }

    fn handle_setup(
        self: Rc<Self>,
        expanded_node: &Rc<ExpandedNode>,
        context: &Rc<RuntimeContext>,
        is_mount: bool,
    ) {
        let weak_ref_self = Rc::downgrade(expanded_node);
        let cloned_self = Rc::clone(&self);
        let cloned_context = Rc::clone(context);

        let boolean_expression =
            expanded_node.with_properties_unwrapped(|properties: &mut ConditionalProperties| {
                properties.boolean_expression.clone()
            });
        let conditional_branches =
            expanded_node.with_properties_unwrapped(|properties: &mut ConditionalProperties| {
                properties.conditional_branches.clone()
            });
        let branch_conditions = if conditional_branches.is_empty() {
            vec![boolean_expression]
        } else {
            conditional_branches
        };

        let mut deps = branch_conditions
            .iter()
            .map(|condition| condition.untyped())
            .collect::<Vec<_>>();
        let mut gate = None;
        let first = RefCell::new(if is_mount && expanded_node.can_slice_expansion() {
            let work = FirstExpansion::new(expanded_node, &self, &branch_conditions);
            let ready = LocalProperty::new(false);
            deps.push(ready.untyped());
            gate = Some(ready.clone());
            let cursor = Rc::downgrade(&work);
            context.queue_expansion(expanded_node, move |owner, ctx| {
                let Some(cursor) = cursor.upgrade() else {
                    return true;
                };
                if !cursor.prepare_one(ctx) {
                    return false;
                }
                ready.set(true);
                owner.children.read(|_| ());
                true
            });
            Some(work)
        } else if is_mount {
            context.schedule_first_expansion(expanded_node, || {
                FirstExpansion::new(expanded_node, &self, &branch_conditions)
            })
        } else {
            None
        });

        let old_active_branch = RefCell::new(None::<Option<usize>>);
        let cached_children = RefCell::new(Vec::new());
        expanded_node
            .children
            .replace_with(LocalProperty::computed_with_name(
                move || {
                    let Some(cloned_expanded_node) = weak_ref_self.upgrade() else {
                        panic!("ran evaluator after expanded node dropped (conditional elem)")
                    };
                    if gate.as_ref().is_some_and(|ready| !ready.get()) {
                        return Vec::new();
                    }
                    let active_branch = branch_conditions
                        .iter()
                        .enumerate()
                        .find_map(|(index, condition)| condition.get().then_some(index));
                    if *borrow!(old_active_branch) == Some(active_branch) {
                        return if cloned_expanded_node.attached.get() > 0 {
                            cloned_expanded_node.current_attached_children()
                        } else {
                            borrow!(cached_children).clone()
                        };
                    }
                    *borrow_mut!(old_active_branch) = Some(active_branch);

                    let children = borrow!(cloned_self.base().get_instance_children());
                    let range = cloned_self.selected_range(active_branch, children.len());
                    let mut prepared = first
                        .borrow_mut()
                        .take()
                        .map(|work| work.take_children(active_branch))
                        .unwrap_or_default()
                        .into_iter();
                    let mut selected_children = Vec::with_capacity(range.len());
                    for template in &children[range] {
                        let candidate = prepared
                            .next()
                            .filter(|child| Rc::ptr_eq(&child.instance_node.borrow(), template));
                        let rescued = (is_mount && cloned_expanded_node.attached.get() > 0)
                            .then(|| {
                                cloned_expanded_node.rescue_exiting_child_matching(|child| {
                                    let child_template = borrow!(child.instance_node).clone();
                                    Rc::ptr_eq(&child_template, template)
                                })
                            })
                            .flatten();
                        let child = rescued.or(candidate).unwrap_or_else(|| {
                            cloned_expanded_node.create_conditional_child(template, &cloned_context)
                        });
                        if !is_mount && child.attached.get() == 0 {
                            child.recurse_control_flow_expansion(&cloned_context);
                        }
                        selected_children.push(child);
                    }
                    let ret = if is_mount {
                        cloned_expanded_node.attach_children(
                            selected_children,
                            &cloned_context,
                            &cloned_expanded_node.parent_frame,
                        )
                    } else {
                        selected_children
                    };
                    *borrow_mut!(cached_children) = ret.clone();
                    ret
                },
                &deps,
                &format!("conditional_children (node id: {})", expanded_node.id.0),
            ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::math::Transform2;
    use crate::api::CommonProperties;
    use crate::{
        BaseInstance, ComponentInstance, Globals, InstanceFlags, RouteLocation,
        RuntimePropertiesStackFrame, TransformAndBounds,
    };
    use pax_manifest::cartridge_generation::{
        ComponentTransitionConfig, TRANSITION_PHASE_ENTER, TRANSITION_PHASE_EXIT,
    };
    use pax_runtime_api::pax_value::{PaxAny, ToFromPaxAny};
    use pax_runtime_api::{LocalProperty, Platform, TargetInfo, OS};
    use std::cell::RefCell;

    fn test_globals() -> Globals {
        Globals {
            elapsed_frames: LocalProperty::new(0),
            elapsed_millis: LocalProperty::new(0),
            viewport: LocalProperty::new(TransformAndBounds {
                transform: Transform2::identity(),
                bounds: (100.0, 100.0),
            }),
            gyro: LocalProperty::new(Default::default()),
            accel: LocalProperty::new(Default::default()),
            route_location: LocalProperty::new(RouteLocation::root()),
            browser_allows_scroller_vector_layers: LocalProperty::new(true),
            browser_allows_nested_scroller_vector_layers: LocalProperty::new(true),
            platform: Platform::Unknown,
            os: OS::Unknown,
            renderer_is_gpu: true,
            target: TargetInfo::new(Platform::Unknown, OS::Unknown),
            #[cfg(feature = "designtime")]
            designtime: crate::test_support::designtime(),
            get_elapsed_millis: Rc::new(|| 0),
        }
    }

    fn default_properties_factory() -> Box<
        dyn Fn(
            Rc<RuntimePropertiesStackFrame>,
            Option<Rc<ExpandedNode>>,
        ) -> Option<Rc<RefCell<PaxAny>>>,
    > {
        Box::new(|_, expanded_node| {
            expanded_node
                .is_none()
                .then(|| Rc::new(RefCell::new(PaxAny::Builtin(Default::default()))))
        })
    }

    fn default_common_properties_factory() -> Box<
        dyn Fn(
            Rc<RuntimePropertiesStackFrame>,
            Option<Rc<ExpandedNode>>,
        ) -> Option<Rc<RefCell<CommonProperties>>>,
    > {
        Box::new(|_, expanded_node| {
            expanded_node
                .is_none()
                .then(|| Rc::new(RefCell::new(CommonProperties::default())))
        })
    }

    fn component_args(template: Option<Vec<Rc<dyn InstanceNode>>>) -> InstantiationArgs {
        InstantiationArgs {
            prototypical_common_properties: crate::CommonPropertiesInit::Factory(
                default_common_properties_factory(),
            ),
            prototypical_properties: crate::PropertiesInit::Factory(default_properties_factory()),
            handler_registry: None,
            children: None,
            component_template: template.map(RefCell::new),
            component_settings: None,
            component_camera: None,
            template_node_identifier: None,
            template_node_type_id: None,
            template_node_selector_info: None,
            transition_config: Default::default(),
            properties_scope: crate::PropertiesScopeInit::None,
        }
    }

    fn transition_leaf() -> Rc<dyn InstanceNode> {
        transition_leaf_with_exit_duration(10)
    }

    fn transition_leaf_with_exit_duration(exit_frame_count: u64) -> Rc<dyn InstanceNode> {
        let mut args = component_args(Some(Vec::new()));
        args.transition_config = ComponentTransitionConfig {
            has_enter: true,
            enter_frame_count: 10,
            has_exit: true,
            exit_frame_count,
            timeout_ms: 5_000,
            ..Default::default()
        };
        ComponentInstance::instantiate(args)
    }

    fn mounted_conditional(
        condition: LocalProperty<bool>,
    ) -> (Rc<ExpandedNode>, Rc<ExpandedNode>, Rc<RuntimeContext>) {
        let conditional: Rc<dyn InstanceNode> =
            ConditionalInstance::instantiate(conditional_args(condition, vec![transition_leaf()]));
        let root_component =
            ComponentInstance::instantiate(component_args(Some(vec![conditional])));
        let context = Rc::new(crate::test_support::runtime_context(test_globals()));
        let root = ExpandedNode::initialize_root(root_component, &context);
        root.recurse_update(&context);
        let conditional_node = root.children.get().remove(0);
        (root, conditional_node, context)
    }

    fn conditional_args(
        condition: LocalProperty<bool>,
        children: Vec<Rc<dyn InstanceNode>>,
    ) -> InstantiationArgs {
        InstantiationArgs {
            prototypical_common_properties: crate::CommonPropertiesInit::Factory(
                default_common_properties_factory(),
            ),
            prototypical_properties: crate::PropertiesInit::Factory(Box::new(
                move |_, expanded_node| {
                    expanded_node.is_none().then(|| {
                        Rc::new(RefCell::new(
                            ConditionalProperties {
                                boolean_expression: condition.clone(),
                                conditional_branches: Vec::new(),
                            }
                            .to_pax_any(),
                        ))
                    })
                },
            )),
            handler_registry: None,
            children: Some(RefCell::new(children)),
            component_template: None,
            component_settings: None,
            component_camera: None,
            template_node_identifier: None,
            template_node_type_id: None,
            template_node_selector_info: None,
            transition_config: Default::default(),
            properties_scope: crate::PropertiesScopeInit::None,
        }
    }

    struct TestLeaf {
        base: BaseInstance,
    }

    impl InstanceNode for TestLeaf {
        fn instantiate(args: InstantiationArgs) -> Rc<Self>
        where
            Self: Sized,
        {
            Rc::new(Self {
                base: BaseInstance::new(
                    args,
                    InstanceFlags {
                        invisible_to_slot: false,
                        invisible_to_raycasting: true,
                        layer: Layer::DontCare,
                        is_component: false,
                        is_slot: false,
                    },
                ),
            })
        }

        fn resolve_debug(
            &self,
            f: &mut std::fmt::Formatter,
            _expanded_node: Option<&ExpandedNode>,
        ) -> std::fmt::Result {
            f.debug_struct("TestLeaf").finish()
        }

        fn base(&self) -> &BaseInstance {
            &self.base
        }
    }

    #[test]
    fn detached_conditional_keeps_cached_children_on_same_branch_recompute() {
        let condition = LocalProperty::new(true);
        let leaf: Rc<dyn InstanceNode> = TestLeaf::instantiate(component_args(Some(Vec::new())));
        let conditional =
            ConditionalInstance::instantiate(conditional_args(condition.clone(), vec![leaf]));
        let root_component = ComponentInstance::instantiate(component_args(None));
        let context = Rc::new(crate::test_support::runtime_context(test_globals()));
        let root = ExpandedNode::initialize_root(root_component, &context);

        let detached = root
            .create_children_detached(
                vec![(
                    conditional.clone() as Rc<dyn InstanceNode>,
                    Rc::clone(&root.stack),
                )],
                &context,
                &Rc::downgrade(&root),
            )
            .remove(0);

        conditional.clone().handle_setup(&detached, &context, false);

        let initial = detached.children.get();
        assert_eq!(initial.len(), 1);
        let initial_id = initial[0].id;

        condition.set(true);
        let recomputed = detached.children.get();
        assert_eq!(recomputed.len(), 1);
        assert_eq!(recomputed[0].id, initial_id);
    }

    #[test]
    fn conditional_prunes_completed_exit_and_can_reenter_during_exit() {
        let condition = LocalProperty::new(true);
        let (root, conditional_node, context) = mounted_conditional(condition.clone());
        let initial_id = borrow!(conditional_node.active_children)[0].id;

        condition.set(false);
        root.recurse_update(&context);
        assert!(borrow!(conditional_node.active_children).is_empty());
        assert_eq!(borrow!(conditional_node.exiting_children).len(), 1);
        assert_eq!(
            borrow!(conditional_node.exiting_children)[0]
                .transition_phase
                .get(),
            TRANSITION_PHASE_EXIT
        );

        context.globals().elapsed_frames.set(5);
        condition.set(true);
        root.recurse_update(&context);

        let active = borrow!(conditional_node.active_children).clone();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].id, initial_id);
        assert_eq!(active[0].transition_phase.get(), TRANSITION_PHASE_ENTER);
        assert!(borrow!(conditional_node.exiting_children).is_empty());

        context.globals().elapsed_frames.set(10);
        context.drain_node_effects();
        assert!(borrow!(conditional_node.exiting_children).is_empty());
        assert_eq!(conditional_node.children.get().len(), 1);
    }

    #[test]
    fn conditional_survives_repeated_rapid_toggles_during_transitions() {
        let condition = LocalProperty::new(true);
        let (root, conditional_node, context) = mounted_conditional(condition.clone());
        let stable_id = borrow!(conditional_node.active_children)[0].id;

        for frame in 1..=6 {
            context.globals().elapsed_frames.set(frame);
            condition.set(frame % 2 == 0);
            root.recurse_update(&context);

            let expected_active = usize::from(frame % 2 == 0);
            assert_eq!(
                borrow!(conditional_node.active_children).len(),
                expected_active
            );
            assert_eq!(borrow!(conditional_node.mounted_children).len(), 1);
            assert_eq!(borrow!(conditional_node.mounted_children)[0].id, stable_id);
        }

        context.globals().elapsed_frames.set(20);
        context.drain_node_effects();
        assert_eq!(borrow!(conditional_node.active_children).len(), 1);
        assert!(borrow!(conditional_node.exiting_children).is_empty());
    }

    #[test]
    fn conditional_refreshes_computed_children_after_exit_cleanup() {
        let condition = LocalProperty::new(true);
        let (_root, conditional_node, context) = mounted_conditional(condition.clone());

        condition.set(false);
        let _ = conditional_node.children.get();
        context.globals().elapsed_frames.set(10);
        context.drain_node_effects();

        assert!(borrow!(conditional_node.active_children).is_empty());
        assert!(borrow!(conditional_node.exiting_children).is_empty());
        assert!(conditional_node.children.get().is_empty());
    }

    #[test]
    fn exit_cleanup_removes_only_completed_children_and_keeps_its_clock() {
        let condition = LocalProperty::new(true);
        let conditional = ConditionalInstance::instantiate(conditional_args(
            condition.clone(),
            vec![
                transition_leaf_with_exit_duration(3),
                transition_leaf_with_exit_duration(6),
            ],
        ));
        let context = Rc::new(crate::test_support::runtime_context(test_globals()));
        let root = ExpandedNode::initialize_root(
            ComponentInstance::instantiate(component_args(Some(vec![conditional]))),
            &context,
        );
        root.recurse_update(&context);
        let conditional_node = root.children.get()[0].clone();
        let children = conditional_node.children.get();
        condition.set(false);
        root.recurse_update(&context);

        for frame in 1..=6 {
            context.occlusion_state.borrow_mut().structural = false;
            context.globals().elapsed_frames.set(frame);
            context.drain_node_effects();
            let expected_count = if frame < 3 {
                2
            } else if frame < 6 {
                1
            } else {
                0
            };
            assert_eq!(conditional_node.children.get().len(), expected_count);
            assert_eq!(
                borrow!(conditional_node.mounted_children).len(),
                expected_count
            );
            assert_eq!(
                conditional_node.exiting_children_view.get().len(),
                expected_count
            );
            assert_eq!(conditional_node.exit_cleanup_active.get(), frame < 6);
            assert_eq!(children[0].attached.get() > 0, frame < 3);
            assert_eq!(children[1].attached.get() > 0, frame < 6);
            assert_eq!(
                context.occlusion_state.borrow().structural,
                frame == 3 || frame == 6
            );
        }
        context.occlusion_state.borrow_mut().structural = false;
        context.globals().elapsed_frames.set(7);
        context.drain_node_effects();
        assert!(!context.occlusion_state.borrow().structural);
    }

    #[test]
    fn exit_cleanup_preserves_pending_branch_selection_before_and_at_completion() {
        for frame in [5, 10] {
            let condition = LocalProperty::new(true);
            let (root, conditional_node, context) = mounted_conditional(condition.clone());
            let initial_id = conditional_node.children.get()[0].id;
            condition.set(false);
            root.recurse_update(&context);

            context.globals().elapsed_frames.set(frame);
            condition.set(true);
            // Exercise cleanup before the pending control-flow evaluation.
            conditional_node.exit_cleanup_listener.get();
            let selected = conditional_node.children.get();
            assert_eq!(selected.len(), 1);
            assert_eq!(selected[0].id == initial_id, frame < 10);
            assert!(borrow!(conditional_node.exiting_children).is_empty());
            assert_eq!(
                borrow!(conditional_node.active_children)[0].id,
                selected[0].id
            );
            assert_eq!(borrow!(conditional_node.mounted_children).len(), 1);

            context.globals().elapsed_frames.set(20);
            context.drain_node_effects();
            assert!(
                selected[0].attached.get() > 0,
                "old exit cleanup must not unmount the selection"
            );
            assert!(!conditional_node.exit_cleanup_active.get());
        }
    }
}
