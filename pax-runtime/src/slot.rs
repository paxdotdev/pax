use std::collections::HashSet;
use std::rc::{Rc, Weak};
use_RefCell!();

use pax_runtime_api::{borrow, use_RefCell, ImplToFromPaxAny, LocalProperty, Numeric};

use crate::api::Layer;
use crate::{
    BaseInstance, ExpandedNode, InstanceFlags, InstanceNode, InstantiationArgs, RuntimeContext,
};

/// A special "control-flow" primitive (a la `yield` or perhaps `goto`) that
/// renders projected payload into a node's encapsulated implementation.
///
/// `Slot` relies on raw `projected_children` being present on the runtime stack
/// and will not render any content if there are none. Projection is the engine
/// transport mechanism; semantic container logic should usually reason in terms
/// of `received_children` instead.
///
/// Consider a Stacker:  the owner of a Stacker passes the Stacker some nodes to render
/// inside the cells of the Stacker.  To the owner of the Stacker, those nodes might seem like
/// received children. Inside Stacker's encapsulated implementation, those
/// received children travel as projected children until `Slot` becomes their
/// rendered home. This same technique is portable and applicable elsewhere via
/// `Slot`.
pub struct SlotInstance {
    base: BaseInstance,
}

impl SlotInstance {
    pub(crate) fn from_template(args: InstantiationArgs, is_remainder: bool) -> Rc<Self> {
        let mut base = BaseInstance::new(
            args,
            InstanceFlags {
                invisible_to_slot: false,
                invisible_to_raycasting: true,
                layer: Layer::DontCare,
                is_component: false,
                is_slot: true,
            },
        );
        base.is_remainder_slot = is_remainder;
        Rc::new(Self { base })
    }
}

impl ImplToFromPaxAny for Slot {}

///Contains the index value for slot, either a literal or an expression.
#[derive(Default)]
pub struct Slot {
    // HACK: these two properties are being used in update:
    pub index: LocalProperty<Numeric>,
    pub is_remainder: LocalProperty<bool>,
    pub last_node_id: LocalProperty<usize>,
    // to compute this:
    pub showing_node: LocalProperty<Weak<ExpandedNode>>,
}

#[derive(Clone, Copy)]
enum SlotProjection {
    Index(i64),
    Remainder,
}

impl InstanceNode for SlotInstance {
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

    fn instantiate(args: InstantiationArgs) -> Rc<Self>
    where
        Self: Sized,
    {
        Self::from_template(args, false)
    }

    fn handle_mount(
        self: Rc<Self>,
        expanded_node: &Rc<ExpandedNode>,
        context: &Rc<RuntimeContext>,
    ) {
        let weak_ref_self = Rc::downgrade(expanded_node);
        let cloned_context = Rc::clone(context);

        let containing = expanded_node
            .containing_component
            .upgrade()
            .expect("slot to have a containing component");

        let nodes = containing.expanded_and_flattened_projected_children.clone();
        let projected_children_listener = containing.projected_children_changed.clone();
        let slot_projection_listener = containing.slot_projection_changed.clone();

        let (index, is_remainder) =
            expanded_node.with_properties_unwrapped(|properties: &mut Slot| {
                (properties.index.clone(), properties.is_remainder.clone())
            });

        if !is_remainder.get() {
            let index_for_listener = index.clone();
            let slot_projection_listener = slot_projection_listener.clone();
            expanded_node
                .changed_listener
                .replace_with(LocalProperty::computed_with_name(
                    move || {
                        let _ = index_for_listener.get();
                        slot_projection_listener.set(());
                    },
                    &[index.untyped()],
                    &format!("slot index listener (node id: {})", expanded_node.id.0),
                ));
        }

        let deps = vec![
            index.untyped(),
            is_remainder.untyped(),
            nodes.untyped(),
            slot_projection_listener.untyped(),
        ];

        expanded_node
            .children
            .replace_with(LocalProperty::computed_with_name(
                move || {
                    let Some(cloned_expanded_node) = weak_ref_self.upgrade() else {
                        panic!("ran evaluator after expanded node dropped (repeat elem)")
                    };
                    let children =
                        compute_slot_projection(&cloned_expanded_node, &containing, nodes.get());
                    let ret = cloned_expanded_node.attach_children(
                        children,
                        &cloned_context,
                        &cloned_expanded_node.parent_frame,
                    );
                    projected_children_listener.set(());
                    ret
                },
                &deps,
                &format!("projected_children (node id: {})", expanded_node.id.0),
            ));
    }

    fn resolve_debug(
        &self,
        f: &mut std::fmt::Formatter,
        _expanded_node: Option<&ExpandedNode>,
    ) -> std::fmt::Result {
        f.debug_struct("Slot").finish()
    }

    fn base(&self) -> &BaseInstance {
        &self.base
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::math::Transform2;
    use crate::api::CommonProperties;
    use crate::{
        ComponentInstance, Globals, ReceivedChildrenSource, RouteLocation,
        RuntimePropertiesStackFrame, TransformAndBounds,
    };
    use pax_runtime_api::borrow_mut;
    use pax_runtime_api::pax_value::{PaxAny, PaxValue, ToFromPaxAny};
    use pax_runtime_api::{Platform, TargetInfo, OS};
    use std::cell::RefCell;
    use std::iter;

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

    fn empty_properties_factory() -> Box<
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

    fn component_args(
        template: Option<Vec<Rc<dyn InstanceNode>>>,
        children: Option<Vec<Rc<dyn InstanceNode>>>,
    ) -> InstantiationArgs {
        InstantiationArgs {
            prototypical_common_properties: crate::CommonPropertiesInit::Factory(
                default_common_properties_factory(),
            ),
            prototypical_properties: crate::PropertiesInit::Factory(empty_properties_factory()),
            handler_registry: None,
            children: children.map(RefCell::new),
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

    fn leaf_args(label: &'static str) -> InstantiationArgs {
        InstantiationArgs {
            prototypical_common_properties: crate::CommonPropertiesInit::Factory(
                default_common_properties_factory(),
            ),
            prototypical_properties: crate::PropertiesInit::Factory(Box::new(
                move |_, expanded_node| {
                    expanded_node.is_none().then(|| {
                        Rc::new(RefCell::new(PaxAny::Builtin(PaxValue::String(
                            label.to_string(),
                        ))))
                    })
                },
            )),
            handler_registry: None,
            children: None,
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

    fn slot_args(index: Option<LocalProperty<Numeric>>) -> InstantiationArgs {
        InstantiationArgs {
            prototypical_common_properties: crate::CommonPropertiesInit::Factory(
                default_common_properties_factory(),
            ),
            prototypical_properties: crate::PropertiesInit::Factory(Box::new(
                move |_, expanded_node| {
                    expanded_node.is_none().then(|| {
                        let mut slot = Slot::default();
                        match &index {
                            Some(index) => slot.index = index.clone(),
                            None => slot.is_remainder = LocalProperty::new(true),
                        }
                        Rc::new(RefCell::new(slot.to_pax_any()))
                    })
                },
            )),
            handler_registry: None,
            children: None,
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

    fn container_args(children: Vec<Rc<dyn InstanceNode>>) -> InstantiationArgs {
        InstantiationArgs {
            prototypical_common_properties: crate::CommonPropertiesInit::Factory(
                default_common_properties_factory(),
            ),
            prototypical_properties: crate::PropertiesInit::Factory(empty_properties_factory()),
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

    struct TestContainer {
        base: BaseInstance,
    }

    impl InstanceNode for TestContainer {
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

        fn handle_mount(
            self: Rc<Self>,
            expanded_node: &Rc<ExpandedNode>,
            context: &Rc<RuntimeContext>,
        ) {
            let env = Rc::clone(&expanded_node.stack);
            let children = borrow!(self.base().get_instance_children());
            let children_with_env = children.iter().cloned().zip(iter::repeat(env));
            let new_children = expanded_node.generate_children(
                children_with_env,
                context,
                &expanded_node.parent_frame,
                true,
            );
            expanded_node.children.set(new_children);
        }

        fn resolve_debug(
            &self,
            f: &mut std::fmt::Formatter,
            _expanded_node: Option<&ExpandedNode>,
        ) -> std::fmt::Result {
            f.debug_struct("TestContainer").finish()
        }

        fn base(&self) -> &BaseInstance {
            &self.base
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
                        invisible_to_raycasting: false,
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

    struct TestProjectedContainer {
        base: BaseInstance,
    }

    impl InstanceNode for TestProjectedContainer {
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

        fn received_children_source(&self) -> ReceivedChildrenSource {
            ReceivedChildrenSource::Projected
        }

        fn handle_setup_projected_children(
            self: Rc<Self>,
            expanded_node: &Rc<ExpandedNode>,
            context: &Rc<RuntimeContext>,
        ) {
            if let Some(containing_component) = expanded_node.containing_component.upgrade() {
                let env = Rc::clone(&expanded_node.stack);
                let children = borrow!(self.base().get_instance_children());
                let children_with_env = children.iter().cloned().zip(iter::repeat(env));
                let new_projected_children = containing_component.create_children_detached(
                    children_with_env,
                    context,
                    &Rc::downgrade(expanded_node),
                );
                *borrow_mut!(expanded_node.expanded_projected_children) =
                    Some(new_projected_children);
            }
        }

        fn handle_mount(
            self: Rc<Self>,
            expanded_node: &Rc<ExpandedNode>,
            context: &Rc<RuntimeContext>,
        ) {
            let weak_ref_self = Rc::downgrade(expanded_node);
            let cloned_context = Rc::clone(context);
            let parent_frame = expanded_node.parent_frame.clone();
            let projected_children = expanded_node
                .expanded_and_flattened_projected_children
                .clone();
            let deps = [projected_children.untyped()];
            expanded_node
                .children
                .replace_with(LocalProperty::computed_with_name(
                    move || {
                        let Some(node) = weak_ref_self.upgrade() else {
                            panic!("ran evaluator after expanded node dropped")
                        };
                        node.attach_children(
                            projected_children.get(),
                            &cloned_context,
                            &parent_frame,
                        )
                    },
                    &deps,
                    &format!(
                        "test_projected_container_children (node id: {})",
                        expanded_node.id.0
                    ),
                ));
            let _ = expanded_node.children.get();
        }

        fn update(self: Rc<Self>, expanded_node: &Rc<ExpandedNode>, _context: &Rc<RuntimeContext>) {
            expanded_node.compute_flattened_projected_children();
        }

        fn resolve_debug(
            &self,
            f: &mut std::fmt::Formatter,
            _expanded_node: Option<&ExpandedNode>,
        ) -> std::fmt::Result {
            f.debug_struct("TestProjectedContainer").finish()
        }

        fn base(&self) -> &BaseInstance {
            &self.base
        }
    }

    fn labels(nodes: &[Rc<ExpandedNode>]) -> Vec<String> {
        nodes
            .iter()
            .map(|node| {
                node.with_properties_unwrapped(|label: &mut PaxValue| match label {
                    PaxValue::String(label) => label.clone(),
                    _ => panic!("expected string label"),
                })
            })
            .collect()
    }

    #[test]
    fn indexed_slot_forwards_through_a_component() {
        let slot: Rc<dyn InstanceNode> =
            SlotInstance::instantiate(slot_args(Some(LocalProperty::new(Numeric::I64(0)))));
        let forwarding = forwarding_component(vec![slot]);
        let (root, context) = projection_fixture(vec![forwarding]);
        root.recurse_update(&context);

        let owner = root.children.get()[0].clone();
        let sites = active_slot_sites(&owner);
        assert_eq!(sites.len(), 1, "discover the caller's forwarded slot");
        assert_eq!(labels(&sites[0].children.get()), vec!["red"]);
    }

    fn forwarding_component(children: Vec<Rc<dyn InstanceNode>>) -> Rc<dyn InstanceNode> {
        // Like Scroller, this component has its own projection sites, distinct
        // from any caller-owned slots passed as its content.
        let own_slot: Rc<dyn InstanceNode> = SlotInstance::from_template(slot_args(None), true);
        ComponentInstance::instantiate(component_args(Some(vec![own_slot]), Some(children)))
    }

    fn projection_fixture(
        template: Vec<Rc<dyn InstanceNode>>,
    ) -> (Rc<ExpandedNode>, Rc<RuntimeContext>) {
        let content = ["red", "orange", "yellow"]
            .into_iter()
            .map(|label| TestLeaf::instantiate(leaf_args(label)) as Rc<dyn InstanceNode>)
            .collect();
        let owner = ComponentInstance::instantiate(component_args(Some(template), Some(content)));
        let root = ComponentInstance::instantiate(component_args(Some(vec![owner]), None));
        let context = Rc::new(crate::test_support::runtime_context(test_globals()));
        (ExpandedNode::initialize_root(root, &context), context)
    }

    #[test]
    fn empty_remainder_does_not_expand_unrelated_children() {
        let site = SlotInstance::instantiate(slot_args(None));
        let branch = TestContainer::instantiate(container_args(Vec::new()));
        let (root, context) = projection_fixture(vec![site, branch]);
        root.recurse_update(&context);
        let owner = root.children.get()[0].clone();
        let children = owner.children.get();
        let reads = Rc::new(std::cell::Cell::new(0));
        let counter = reads.clone();
        children[1].children.replace_with(LocalProperty::computed(
            move || {
                counter.set(counter.get() + 1);
                Vec::new()
            },
            &[],
        ));

        assert!(compute_slot_projection(&children[0], &owner, Vec::new()).is_empty());
        assert_eq!(reads.get(), 0);
        let payload = owner.expanded_and_flattened_projected_children.get();
        assert_eq!(
            labels(&compute_slot_projection(&children[0], &owner, payload)),
            vec!["red", "orange", "yellow"]
        );
        assert_eq!(reads.get(), 1);
    }

    #[test]
    fn empty_root_slot_projects_new_payload_and_signals_both_reload_directions() {
        let component = |children| {
            let slot: Rc<dyn InstanceNode> = SlotInstance::from_template(slot_args(None), true);
            ComponentInstance::instantiate(component_args(Some(vec![slot]), Some(children)))
        };
        let root =
            ComponentInstance::instantiate(component_args(Some(vec![component(Vec::new())]), None));
        let ctx = Rc::new(crate::test_support::runtime_context(test_globals()));
        let root = ExpandedNode::initialize_root(root, &ctx);
        let owner = root.children.get()[0].clone();
        let signal = owner.get_node_context(&ctx).projected_children_changed;
        let visits = Rc::new(std::cell::Cell::new(0));
        let seen = visits.clone();
        let observer =
            LocalProperty::computed(move || seen.set(seen.get() + 1), &[signal.untyped()]);
        assert!(owner.children.get().is_empty());
        assert_eq!(
            owner
                .instance_node
                .borrow()
                .get_template()
                .unwrap()
                .borrow()
                .len(),
            1
        );
        observer.get();
        assert_eq!(visits.get(), 1);

        let payload = TestLeaf::instantiate(leaf_args("new"));
        owner.fully_recreate_with_new_data(component(vec![payload]), &ctx);
        let new_site = owner.children.get()[0].clone();
        assert_eq!(labels(&new_site.children.get()), vec!["new"]);
        observer.get();
        assert_eq!(visits.get(), 2);
        owner.fully_recreate_with_new_data(component(Vec::new()), &ctx);
        assert!(owner.children.get().is_empty());
        assert_eq!(new_site.attached.get(), 0);
        assert_eq!(owner.flattened_projected_children_count.get(), 0);
        observer.get();
        assert_eq!(visits.get(), 3);
    }

    #[test]
    fn forwarded_slots_preserve_owner_remainder_and_dynamic_index() {
        let index = LocalProperty::new(Numeric::I64(1));
        let selected: Rc<dyn InstanceNode> =
            SlotInstance::instantiate(slot_args(Some(index.clone())));
        let remainder: Rc<dyn InstanceNode> = SlotInstance::instantiate(slot_args(None));
        let nested = forwarding_component(vec![forwarding_component(vec![selected, remainder])]);
        let (root, context) = projection_fixture(vec![nested]);
        root.recurse_update(&context);

        let owner = root.children.get()[0].clone();
        let sites = active_slot_sites(&owner);
        assert_eq!(sites.len(), 2, "nested components' own slots are excluded");
        let original = owner.expanded_and_flattened_projected_children.get();
        assert_eq!(labels(&sites[0].children.get()), vec!["orange"]);
        assert_eq!(labels(&sites[1].children.get()), vec!["red", "yellow"]);

        index.set(Numeric::I64(0));
        root.recurse_update(&context);
        assert_eq!(labels(&sites[0].children.get()), vec!["red"]);
        assert_eq!(labels(&sites[1].children.get()), vec!["orange", "yellow"]);
        assert_eq!(sites[0].children.get()[0].id, original[0].id);
        for child in &original {
            assert_eq!(child.attached.get(), 1, "forwarding must not double mount");
            assert_eq!(
                child.containing_component.upgrade().unwrap().id,
                root.id,
                "content retains the lexical owner that supplied it"
            );
        }
    }

    fn conditional_child(
        condition: LocalProperty<bool>,
        child: Rc<dyn InstanceNode>,
    ) -> Rc<dyn InstanceNode> {
        let mut args = container_args(vec![child]);
        args.prototypical_properties =
            crate::PropertiesInit::Factory(Box::new(move |_, expanded_node| {
                expanded_node.is_none().then(|| {
                    Rc::new(RefCell::new(
                        crate::conditional::ConditionalProperties {
                            boolean_expression: condition.clone(),
                            conditional_branches: vec![],
                        }
                        .to_pax_any(),
                    ))
                })
            }));
        crate::conditional::ConditionalInstance::instantiate(args)
    }

    #[test]
    fn root_slot_with_an_initially_empty_conditional_keeps_its_site() {
        let show = LocalProperty::new(false);
        let label = TestLeaf::instantiate(leaf_args("late"));
        let owner = forwarding_component(Vec::new());
        owner
            .base()
            .get_instance_children()
            .borrow_mut()
            .push(conditional_child(show.clone(), label));
        let root = ComponentInstance::instantiate(component_args(Some(vec![owner]), None));
        let ctx = Rc::new(crate::test_support::runtime_context(test_globals()));
        let root = ExpandedNode::initialize_root(root, &ctx);
        let owner = root.children.get()[0].clone();
        let site = owner.children.get()[0].clone();
        assert!(site.children.get().is_empty());
        show.set(true);
        root.recurse_update(&ctx);
        assert_eq!(labels(&site.children.get()), vec!["late"]);
        show.set(false);
        root.recurse_update(&ctx);
        assert!(site.children.get().is_empty());
        assert!(Rc::ptr_eq(&owner.children.get()[0], &site));
    }

    #[test]
    fn displayed_press_bubbles_through_a_conditional_in_a_forwarded_slot() {
        use pax_runtime_api::{Event, MouseButton, MouseDown, MouseEventArgs};
        let visible = LocalProperty::new(true);
        let projected =
            conditional_child(visible.clone(), TestLeaf::instantiate(leaf_args("face")));
        let mut receiver = component_args(
            Some(vec![forwarding_component(vec![SlotInstance::instantiate(
                slot_args(None),
            )])]),
            Some(vec![projected]),
        );
        receiver.handler_registry = Some(Rc::new(RefCell::new(crate::HandlerRegistry {
            handlers: [(
                "mouse_down".into(),
                vec![crate::Handler::new_component_handler(|_, _, args| {
                    Event::<MouseDown>::from_pax_any(args.unwrap())
                        .unwrap()
                        .prevent_default()
                })],
            )]
            .into_iter()
            .collect(),
        })));
        let mut engine = crate::test_support::empty_engine(
            (100., 100.),
            Platform::Web,
            OS::Mac,
            Box::new(|| 0),
            Default::default(),
        );
        let root = engine.mount_root_component(ComponentInstance::instantiate(component_args(
            Some(vec![ComponentInstance::instantiate(receiver)]),
            None,
        )));
        engine.tick();
        let ctx = engine.runtime_context.clone();
        let receiver = root.children.get()[0].clone();
        let slot = active_slot_sites(&receiver).pop().unwrap();
        let face = slot.children.get()[0].clone();
        assert_eq!(face.render_parent_node().unwrap().id, slot.id);
        let controller = face.template_parent.upgrade().unwrap();
        assert_eq!(controller.attached.get(), 0);
        assert!(ctx.get_expanded_node_by_eid(controller.id).is_none());
        let press = |face: &Rc<ExpandedNode>| {
            face.dispatch_mouse_down(
                Event::new(MouseDown {
                    mouse: MouseEventArgs {
                        x: 50.,
                        y: 50.,
                        button: MouseButton::Left,
                        modifiers: vec![],
                    },
                }),
                &ctx.globals(),
                &ctx,
            )
        };
        assert!(press(&face), "live routing reaches the receiver");
        let mut publisher = crate::properties::input_capture::InputPublisher::default();
        let front = publisher.capture(&ctx).unwrap();
        ctx.mark_node_input_dirty(controller.id.to_u32());
        let explicit = publisher.capture(&ctx).unwrap();
        assert!(front.shares_record(&explicit, root.id));
        controller.measured_size.set(Some((12., 18.)));
        let refreshed = publisher.capture(&ctx).unwrap();
        assert!(!refreshed.shares_record(&front, controller.id));
        assert!(refreshed.shares_record(&front, face.id));
        controller.presentation_transform_and_bounds.invalidate();
        engine.settle_render_feedback();
        let next = publisher.capture(&ctx).unwrap();
        assert!(next.shares_record(&refreshed, face.id));
        {
            let _displayed = next.enter(&ctx, &Default::default()).unwrap();
            assert!(press(&face), "displayed routing must reach the same receiver");
        }
        visible.set(false);
        engine.tick();
        assert!(slot.children.get().is_empty());
        {
            let _displayed = front.enter(&ctx, &Default::default()).unwrap();
            assert!(!press(&face), "the old displayed face can no longer activate its receiver");
        }
        publisher.capture(&ctx).unwrap();
        visible.set(true);
        engine.tick();
        let new_face = slot.children.get()[0].clone();
        let next = publisher.capture(&ctx).unwrap();
        {
            let _displayed = front.enter(&ctx, &Default::default()).unwrap();
            assert!(!press(&new_face), "the old snapshot cannot dispatch to a new incarnation");
        }
        let _displayed = next.enter(&ctx, &Default::default()).unwrap();
        assert!(press(&new_face), "the new face bubbles via its current lexical route");
    }

    #[test]
    fn conditional_forwarded_slot_releases_content_to_remainder() {
        let visible = LocalProperty::new(true);
        let selected: Rc<dyn InstanceNode> =
            SlotInstance::instantiate(slot_args(Some(LocalProperty::new(Numeric::I64(0)))));
        let conditional = conditional_child(visible.clone(), selected);
        let forwarding = forwarding_component(vec![conditional]);
        let remainder: Rc<dyn InstanceNode> = SlotInstance::instantiate(slot_args(None));
        let (root, context) = projection_fixture(vec![forwarding, remainder]);
        root.recurse_update(&context);
        let owner = root.children.get()[0].clone();
        let sites = active_slot_sites(&owner);
        assert_eq!(sites.len(), 2);
        let remainder = sites[1].clone();
        assert_eq!(labels(&remainder.children.get()), vec!["orange", "yellow"]);

        visible.set(false);
        root.recurse_update(&context);
        assert_eq!(active_slot_sites(&owner).len(), 1);
        assert_eq!(
            labels(&remainder.children.get()),
            vec!["red", "orange", "yellow"]
        );

        visible.set(true);
        root.recurse_update(&context);
        let sites = active_slot_sites(&owner);
        assert_eq!(sites.len(), 2);
        assert_eq!(labels(&sites[0].children.get()), vec!["red"]);
        assert_eq!(labels(&remainder.children.get()), vec!["orange", "yellow"]);
    }

    #[test]
    fn import_scope_follows_a_projected_provider_and_skips_a_component_boundary() {
        let index = LocalProperty::new(Numeric::I64(0));
        let mut marker = leaf_args("import");
        marker.template_node_type_id = Some(pax_manifest::TypeId::build_singleton(
            "test::ImportSettings",
            Some("ImportSettings"),
        ));
        let boundary = ComponentInstance::instantiate(component_args(Some(vec![]), None));
        let owner = ComponentInstance::instantiate(component_args(
            Some(vec![SlotInstance::instantiate(slot_args(Some(
                index.clone(),
            )))]),
            Some(vec![TestLeaf::instantiate(marker), boundary.clone()]),
        ));
        let empty = forwarding_component(vec![boundary]);
        let root = ComponentInstance::instantiate(component_args(Some(vec![owner, empty]), None));
        let ctx = Rc::new(crate::test_support::runtime_context(test_globals()));
        let root = ExpandedNode::initialize_root(root, &ctx);
        root.recurse_update(&ctx);
        let owners = root.children.get();
        let importer = owners[0].children.get()[0].children.get()[0].clone();
        let mut theme = component_args(Some(vec![]), None);
        theme.component_settings = Some(vec![pax_manifest::SettingsBlockElement::SelectorBlock(
            pax_manifest::Token::new_without_location(".card".into()),
            pax_manifest::LiteralBlockDefinition::new(vec![]),
        )]);
        let providers = importer.create_children_detached(
            [(
                ComponentInstance::instantiate(theme) as Rc<dyn InstanceNode>,
                importer.stack.clone(),
            )],
            &ctx,
            &Rc::downgrade(&importer),
        );
        importer.attach_sidecar_children(providers, &ctx, &importer.parent_frame);
        ctx.drain_node_effects();
        assert_eq!(owners[0].imported_settings_layers.borrow().len(), 1);
        assert_eq!(owners[1].settings_discoveries.get(), 0);
        index.set(Numeric::I64(1));
        root.recurse_update(&ctx);
        ctx.drain_node_effects();
        assert!(owners[0].imported_settings_layers.borrow().is_empty());
        assert_eq!(owners[1].settings_discoveries.get(), 0);
        root.recurse_unmount(&ctx);
    }

    #[test]
    fn forwarded_duplicate_does_not_steal_an_earlier_slot() {
        let first: Rc<dyn InstanceNode> =
            SlotInstance::instantiate(slot_args(Some(LocalProperty::new(Numeric::I64(0)))));
        let duplicate: Rc<dyn InstanceNode> =
            SlotInstance::instantiate(slot_args(Some(LocalProperty::new(Numeric::I64(0)))));
        let remainder: Rc<dyn InstanceNode> = SlotInstance::instantiate(slot_args(None));
        let nested = forwarding_component(vec![duplicate, remainder]);
        let (root, context) = projection_fixture(vec![first, nested]);
        root.recurse_update(&context);

        let owner = root.children.get()[0].clone();
        let sites = active_slot_sites(&owner);
        assert_eq!(sites.len(), 3);
        assert_eq!(labels(&sites[0].children.get()), vec!["red"]);
        assert!(sites[1].children.get().is_empty());
        assert!(sites[1].mounted_children.borrow().is_empty());
        assert_eq!(labels(&sites[2].children.get()), vec!["orange", "yellow"]);
    }

    #[test]
    fn remainder_slot_receives_unconsumed_projected_children() {
        let slot_zero: Rc<dyn InstanceNode> =
            SlotInstance::instantiate(slot_args(Some(LocalProperty::new(Numeric::I64(0)))));
        let remainder_slot: Rc<dyn InstanceNode> = SlotInstance::instantiate(slot_args(None));
        let nested: Rc<dyn InstanceNode> =
            TestContainer::instantiate(container_args(vec![remainder_slot]));
        let host: Rc<dyn InstanceNode> =
            TestContainer::instantiate(container_args(vec![slot_zero, nested]));
        let projected_children = ["red", "orange", "yellow", "green"]
            .into_iter()
            .map(|label| TestLeaf::instantiate(leaf_args(label)) as Rc<dyn InstanceNode>)
            .collect::<Vec<_>>();
        let slotted_component: Rc<dyn InstanceNode> = ComponentInstance::instantiate(
            component_args(Some(vec![host]), Some(projected_children)),
        );
        let root_component =
            ComponentInstance::instantiate(component_args(Some(vec![slotted_component]), None));
        let context = Rc::new(crate::test_support::runtime_context(test_globals()));
        let root = ExpandedNode::initialize_root(root_component, &context);

        root.recurse_update(&context);

        let component = root.children.get()[0].clone();
        let host = component.children.get()[0].clone();
        let slot_zero = host.children.get()[0].clone();
        let nested = host.children.get()[1].clone();
        let remainder_slot = nested.children.get()[0].clone();

        assert_eq!(labels(&slot_zero.children.get()), vec!["red"]);
        assert_eq!(
            labels(&remainder_slot.children.get()),
            vec!["orange", "yellow", "green"]
        );
    }

    #[test]
    fn remainder_slot_reacts_to_dynamic_prior_index() {
        let selected = LocalProperty::new(Numeric::I64(2));
        let featured_slot: Rc<dyn InstanceNode> =
            SlotInstance::instantiate(slot_args(Some(selected.clone())));
        let remainder_slot: Rc<dyn InstanceNode> = SlotInstance::instantiate(slot_args(None));
        let host: Rc<dyn InstanceNode> =
            TestContainer::instantiate(container_args(vec![featured_slot, remainder_slot]));
        let projected_children = ["red", "orange", "yellow", "green"]
            .into_iter()
            .map(|label| TestLeaf::instantiate(leaf_args(label)) as Rc<dyn InstanceNode>)
            .collect::<Vec<_>>();
        let slotted_component: Rc<dyn InstanceNode> = ComponentInstance::instantiate(
            component_args(Some(vec![host]), Some(projected_children)),
        );
        let root_component =
            ComponentInstance::instantiate(component_args(Some(vec![slotted_component]), None));
        let context = Rc::new(crate::test_support::runtime_context(test_globals()));
        let root = ExpandedNode::initialize_root(root_component, &context);

        root.recurse_update(&context);
        let component = root.children.get()[0].clone();
        let host = component.children.get()[0].clone();
        let featured_slot = host.children.get()[0].clone();
        let remainder_slot = host.children.get()[1].clone();
        assert_eq!(labels(&featured_slot.children.get()), vec!["yellow"]);
        assert_eq!(
            labels(&remainder_slot.children.get()),
            vec!["red", "orange", "green"]
        );

        selected.set(Numeric::I64(0));
        root.recurse_update(&context);

        assert_eq!(labels(&featured_slot.children.get()), vec!["red"]);
        assert_eq!(
            labels(&remainder_slot.children.get()),
            vec!["orange", "yellow", "green"]
        );
    }

    #[test]
    fn duplicate_explicit_slot_renders_empty_and_remainder_excludes_consumed_child() {
        let first_slot: Rc<dyn InstanceNode> =
            SlotInstance::instantiate(slot_args(Some(LocalProperty::new(Numeric::I64(1)))));
        let duplicate_slot: Rc<dyn InstanceNode> =
            SlotInstance::instantiate(slot_args(Some(LocalProperty::new(Numeric::I64(1)))));
        let remainder_slot: Rc<dyn InstanceNode> = SlotInstance::instantiate(slot_args(None));
        let host: Rc<dyn InstanceNode> = TestContainer::instantiate(container_args(vec![
            first_slot,
            duplicate_slot,
            remainder_slot,
        ]));
        let projected_children = ["red", "orange", "yellow", "green"]
            .into_iter()
            .map(|label| TestLeaf::instantiate(leaf_args(label)) as Rc<dyn InstanceNode>)
            .collect::<Vec<_>>();
        let slotted_component: Rc<dyn InstanceNode> = ComponentInstance::instantiate(
            component_args(Some(vec![host]), Some(projected_children)),
        );
        let root_component =
            ComponentInstance::instantiate(component_args(Some(vec![slotted_component]), None));
        let context = Rc::new(crate::test_support::runtime_context(test_globals()));
        let root = ExpandedNode::initialize_root(root_component, &context);

        root.recurse_update(&context);

        let component = root.children.get()[0].clone();
        let host = component.children.get()[0].clone();
        let first_slot = host.children.get()[0].clone();
        let duplicate_slot = host.children.get()[1].clone();
        let remainder_slot = host.children.get()[2].clone();

        assert_eq!(labels(&first_slot.children.get()), vec!["orange"]);
        assert!(duplicate_slot.children.get().is_empty());
        assert_eq!(
            labels(&remainder_slot.children.get()),
            vec!["red", "yellow", "green"]
        );
    }

    #[test]
    fn duplicate_slot_toggle_rehomes_projected_child_once() {
        let first_index = LocalProperty::new(Numeric::I64(0));
        let second_index = LocalProperty::new(Numeric::I64(0));
        let first_slot: Rc<dyn InstanceNode> =
            SlotInstance::instantiate(slot_args(Some(first_index)));
        let duplicate_slot: Rc<dyn InstanceNode> =
            SlotInstance::instantiate(slot_args(Some(second_index.clone())));
        let remainder_slot: Rc<dyn InstanceNode> = SlotInstance::instantiate(slot_args(None));
        let host: Rc<dyn InstanceNode> = TestContainer::instantiate(container_args(vec![
            first_slot,
            duplicate_slot,
            remainder_slot,
        ]));
        let projected_children = ["green", "blue"]
            .into_iter()
            .map(|label| TestLeaf::instantiate(leaf_args(label)) as Rc<dyn InstanceNode>)
            .collect::<Vec<_>>();
        let slotted_component: Rc<dyn InstanceNode> = ComponentInstance::instantiate(
            component_args(Some(vec![host]), Some(projected_children)),
        );
        let root_component =
            ComponentInstance::instantiate(component_args(Some(vec![slotted_component]), None));
        let context = Rc::new(crate::test_support::runtime_context(test_globals()));
        let root = ExpandedNode::initialize_root(root_component, &context);
        root.recurse_update(&context);

        let component = root.children.get()[0].clone();
        let host = component.children.get()[0].clone();
        let first_slot = host.children.get()[0].clone();
        let duplicate_slot = host.children.get()[1].clone();
        let remainder_slot = host.children.get()[2].clone();

        assert_eq!(labels(&first_slot.children.get()), vec!["green"]);
        assert!(duplicate_slot.children.get().is_empty());
        assert_eq!(labels(&remainder_slot.children.get()), vec!["blue"]);

        second_index.set(Numeric::I64(1));
        root.recurse_update(&context);

        assert_eq!(labels(&first_slot.children.get()), vec!["green"]);
        assert_eq!(labels(&duplicate_slot.children.get()), vec!["blue"]);
        assert!(remainder_slot.children.get().is_empty());

        second_index.set(Numeric::I64(0));
        root.recurse_update(&context);

        assert_eq!(labels(&first_slot.children.get()), vec!["green"]);
        assert!(duplicate_slot.children.get().is_empty());
        assert_eq!(labels(&remainder_slot.children.get()), vec!["blue"]);
        assert!(duplicate_slot.mounted_children.borrow().is_empty());
        assert_eq!(remainder_slot.mounted_children.borrow().len(), 1);
    }

    #[test]
    fn reparenting_slot_child_clears_previous_owner_lists_before_previous_owner_recomputes() {
        let first_slot: Rc<dyn InstanceNode> =
            SlotInstance::instantiate(slot_args(Some(LocalProperty::new(Numeric::I64(0)))));
        let second_slot: Rc<dyn InstanceNode> =
            SlotInstance::instantiate(slot_args(Some(LocalProperty::new(Numeric::I64(0)))));
        let remainder_slot: Rc<dyn InstanceNode> = SlotInstance::instantiate(slot_args(None));
        let host: Rc<dyn InstanceNode> = TestContainer::instantiate(container_args(vec![
            first_slot,
            second_slot,
            remainder_slot,
        ]));
        let projected_children = ["green", "blue"]
            .into_iter()
            .map(|label| TestLeaf::instantiate(leaf_args(label)) as Rc<dyn InstanceNode>)
            .collect::<Vec<_>>();
        let slotted_component: Rc<dyn InstanceNode> = ComponentInstance::instantiate(
            component_args(Some(vec![host]), Some(projected_children)),
        );
        let root_component =
            ComponentInstance::instantiate(component_args(Some(vec![slotted_component]), None));
        let context = Rc::new(crate::test_support::runtime_context(test_globals()));
        let root = ExpandedNode::initialize_root(root_component, &context);
        root.recurse_update(&context);

        let component = root.children.get()[0].clone();
        let host = component.children.get()[0].clone();
        let second_slot = host.children.get()[1].clone();
        let remainder_slot = host.children.get()[2].clone();
        let projected_child = remainder_slot.children.get()[0].clone();

        second_slot.attach_children(
            vec![Rc::clone(&projected_child)],
            &context,
            &second_slot.parent_frame,
        );

        assert!(remainder_slot.active_children.borrow().is_empty());
        assert!(remainder_slot.mounted_children.borrow().is_empty());
        assert_eq!(second_slot.mounted_children.borrow().len(), 1);
        assert_eq!(projected_child.attached.get(), 1);

        remainder_slot.attach_children(Vec::new(), &context, &remainder_slot.parent_frame);

        assert_eq!(second_slot.mounted_children.borrow().len(), 1);
        assert_eq!(projected_child.attached.get(), 1);
    }

    #[test]
    fn out_of_range_explicit_slot_renders_empty_without_consuming_remainder() {
        let out_of_range_slot: Rc<dyn InstanceNode> =
            SlotInstance::instantiate(slot_args(Some(LocalProperty::new(Numeric::I64(8)))));
        let remainder_slot: Rc<dyn InstanceNode> = SlotInstance::instantiate(slot_args(None));
        let host: Rc<dyn InstanceNode> =
            TestContainer::instantiate(container_args(vec![out_of_range_slot, remainder_slot]));
        let projected_children = ["red", "orange", "yellow", "green"]
            .into_iter()
            .map(|label| TestLeaf::instantiate(leaf_args(label)) as Rc<dyn InstanceNode>)
            .collect::<Vec<_>>();
        let slotted_component: Rc<dyn InstanceNode> = ComponentInstance::instantiate(
            component_args(Some(vec![host]), Some(projected_children)),
        );
        let root_component =
            ComponentInstance::instantiate(component_args(Some(vec![slotted_component]), None));
        let context = Rc::new(crate::test_support::runtime_context(test_globals()));
        let root = ExpandedNode::initialize_root(root_component, &context);

        root.recurse_update(&context);

        let component = root.children.get()[0].clone();
        let host = component.children.get()[0].clone();
        let out_of_range_slot = host.children.get()[0].clone();
        let remainder_slot = host.children.get()[1].clone();

        assert!(out_of_range_slot.children.get().is_empty());
        assert_eq!(
            labels(&remainder_slot.children.get()),
            vec!["red", "orange", "yellow", "green"]
        );
    }

    #[test]
    fn remainder_slot_before_explicit_slot_consumes_all_remaining_children() {
        let remainder_slot: Rc<dyn InstanceNode> = SlotInstance::instantiate(slot_args(None));
        let later_explicit_slot: Rc<dyn InstanceNode> =
            SlotInstance::instantiate(slot_args(Some(LocalProperty::new(Numeric::I64(0)))));
        let host: Rc<dyn InstanceNode> =
            TestContainer::instantiate(container_args(vec![remainder_slot, later_explicit_slot]));
        let projected_children = ["red", "orange", "yellow", "green"]
            .into_iter()
            .map(|label| TestLeaf::instantiate(leaf_args(label)) as Rc<dyn InstanceNode>)
            .collect::<Vec<_>>();
        let slotted_component: Rc<dyn InstanceNode> = ComponentInstance::instantiate(
            component_args(Some(vec![host]), Some(projected_children)),
        );
        let root_component =
            ComponentInstance::instantiate(component_args(Some(vec![slotted_component]), None));
        let context = Rc::new(crate::test_support::runtime_context(test_globals()));
        let root = ExpandedNode::initialize_root(root_component, &context);

        root.recurse_update(&context);

        let component = root.children.get()[0].clone();
        let host = component.children.get()[0].clone();
        let remainder_slot = host.children.get()[0].clone();
        let later_explicit_slot = host.children.get()[1].clone();

        assert_eq!(
            labels(&remainder_slot.children.get()),
            vec!["red", "orange", "yellow", "green"]
        );
        assert!(later_explicit_slot.children.get().is_empty());
    }

    #[test]
    fn remainder_slot_is_discovered_inside_projected_container_children() {
        let remainder_slot: Rc<dyn InstanceNode> = SlotInstance::instantiate(slot_args(None));
        let projected_container: Rc<dyn InstanceNode> =
            TestProjectedContainer::instantiate(container_args(vec![remainder_slot]));
        let projected_children = ["red", "orange", "yellow", "green"]
            .into_iter()
            .map(|label| TestLeaf::instantiate(leaf_args(label)) as Rc<dyn InstanceNode>)
            .collect::<Vec<_>>();
        let slotted_component: Rc<dyn InstanceNode> = ComponentInstance::instantiate(
            component_args(Some(vec![projected_container]), Some(projected_children)),
        );
        let root_component =
            ComponentInstance::instantiate(component_args(Some(vec![slotted_component]), None));
        let context = Rc::new(crate::test_support::runtime_context(test_globals()));
        let root = ExpandedNode::initialize_root(root_component, &context);

        root.recurse_update(&context);

        let component = root.children.get()[0].clone();
        let projected_container = component.children.get()[0].clone();
        let remainder_slot = projected_container.children.get()[0].clone();

        assert_eq!(
            labels(&remainder_slot.children.get()),
            vec!["red", "orange", "yellow", "green"]
        );
    }
}

fn compute_slot_projection(
    current_slot: &Rc<ExpandedNode>,
    containing_component: &Rc<ExpandedNode>,
    projected_children: Vec<Rc<ExpandedNode>>,
) -> Vec<Rc<ExpandedNode>> {
    // No earlier site can change an empty remainder. The caller still attaches
    // the result and notifies projection observers when the payload changes.
    if projected_children.is_empty()
        && matches!(slot_projection(current_slot), SlotProjection::Remainder)
    {
        return projected_children;
    }
    let slot_sites = active_slot_sites(containing_component);
    let mut consumed = HashSet::new();

    for slot_site in slot_sites {
        let is_current = slot_site.id == current_slot.id;
        match slot_projection(&slot_site) {
            SlotProjection::Index(index) => {
                let Some(index) = normalize_slot_index(index) else {
                    if is_current {
                        log::warn!("slot index {} is negative; rendering no slot child", index);
                        return Vec::new();
                    }
                    continue;
                };

                if index >= projected_children.len() {
                    if is_current {
                        log::warn!(
                            "slot index {} is out of range for {} projected children; rendering no slot child",
                            index,
                            projected_children.len()
                        );
                        return Vec::new();
                    }
                    continue;
                }

                if consumed.contains(&index) {
                    if is_current {
                        log::warn!(
                            "slot index {} was already consumed by an earlier slot projection; rendering no slot child",
                            index
                        );
                        return Vec::new();
                    }
                    continue;
                }

                consumed.insert(index);
                if is_current {
                    return vec![Rc::clone(&projected_children[index])];
                }
            }
            SlotProjection::Remainder => {
                let remainder_indices = (0..projected_children.len())
                    .filter(|index| !consumed.contains(index))
                    .collect::<Vec<_>>();
                if is_current {
                    return remainder_indices
                        .into_iter()
                        .map(|index| Rc::clone(&projected_children[index]))
                        .collect();
                }
                consumed.extend(remainder_indices);
            }
        }
    }

    Vec::new()
}

fn normalize_slot_index(index: i64) -> Option<usize> {
    (index >= 0).then_some(index as usize)
}

fn slot_projection(slot_node: &ExpandedNode) -> SlotProjection {
    slot_node.with_properties_unwrapped(|properties: &mut Slot| {
        if properties.is_remainder.get() {
            SlotProjection::Remainder
        } else {
            SlotProjection::Index(properties.index.get().to_int())
        }
    })
}

fn active_slot_sites(containing_component: &Rc<ExpandedNode>) -> Vec<Rc<ExpandedNode>> {
    let mut slot_sites = Vec::new();
    for child in containing_component.children.get() {
        collect_active_slot_sites(&child, containing_component.id, &mut slot_sites);
    }
    slot_sites
}

fn collect_active_slot_sites(
    node: &Rc<ExpandedNode>,
    containing_component_id: crate::ExpandedNodeIdentifier,
    slot_sites: &mut Vec<Rc<ExpandedNode>>,
) {
    let instance = borrow!(node.instance_node);
    let flags = instance.base().flags();
    if flags.is_slot {
        if node
            .containing_component
            .upgrade()
            .is_some_and(|component| component.id == containing_component_id)
        {
            slot_sites.push(Rc::clone(node));
        }
        return;
    }

    if flags.is_component && node.id != containing_component_id {
        drop(instance);
        // A nested component owns its implementation, but not the content the
        // caller passed to it. Forwarded slot sites keep that caller's lexical
        // ownership (e.g. Carousel -> Scroller -> slot(i)). Walk the projected
        // input, not the nested template or its own projection sites.
        let projected = borrow!(node.expanded_projected_children).clone();
        for child in projected.iter().flatten() {
            collect_active_slot_sites(child, containing_component_id, slot_sites);
        }
        return;
    }
    drop(instance);

    for child in node.children.get() {
        collect_active_slot_sites(&child, containing_component_id, slot_sites);
    }
}
