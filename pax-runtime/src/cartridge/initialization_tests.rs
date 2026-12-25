use super::*;
use crate::*;
use pax_runtime_api::pax_value::ImplToFromPaxAny;
use pax_runtime_api::{Layer, Platform, OS};
use std::cell::Cell;

#[path = "property_plan_tests.rs"]
mod property_plan_tests;

#[path = "store_tests.rs"]
mod store_tests;

thread_local! {
    static DEFAULTS: Cell<usize> = const { Cell::new(0) };
    static CREATES: Cell<usize> = const { Cell::new(0) };
    static BINDS: Cell<usize> = const { Cell::new(0) };
    static SCOPES: Cell<usize> = const { Cell::new(0) };
    static MOUNTS: RefCell<Vec<(f64, f64)>> = const { RefCell::new(Vec::new()) };
}

struct Probe {
    value: LocalProperty<f64>,
    untouched: LocalProperty<f64>,
}
impl Default for Probe {
    fn default() -> Self {
        DEFAULTS.with(|c| c.set(c.get() + 1));
        Self {
            value: LocalProperty::new(7.0),
            untouched: LocalProperty::new(19.0),
        }
    }
}
impl ImplToFromPaxAny for Probe {}

static SCOPE: [PropertyScopeDescriptor<Probe>; 2] = [
    PropertyScopeDescriptor::new("value", |p| {
        Variable::new_from_typed_property(p.value.clone())
    }),
    PropertyScopeDescriptor::new("untouched", |p| {
        Variable::new_from_typed_property(p.untouched.clone())
    }),
];
static FIELDS: [ComponentPropertyDescriptor<Probe>; 2] = [
    ComponentPropertyDescriptor::new("value", |p, entries, stack, node| {
        let (mut layered, remaining) = initial_component_property(
            "value",
            entries,
            stack,
            || Probe::default().value.get(),
            |_, _| unreachable!(),
        );
        for entry in remaining {
            let source = entry.source_stack.as_ref().unwrap_or(stack);
            let base_stack = stack_with_base(source, layered.clone());
            let timeline_stack = if matches!(&entry.value, ValueDefinition::Timeline(track) if track.use_local_property_scope)
            {
                let mut local = build_property_scope(p, &SCOPE);
                local.insert(
                    "value".into(),
                    Variable::new_from_typed_property(layered.clone()),
                );
                base_stack.push(local)
            } else {
                base_stack.clone()
            };
            let candidate = build_component_property(
                "value",
                &entry.value,
                &base_stack,
                timeline_stack,
                |_, _| unreachable!(),
            );
            layered = apply_runtime_settings_condition(
                "value",
                entry.condition.as_ref(),
                source,
                layered,
                candidate,
            );
        }
        if entries.last().is_some_and(|entry| {
            entry.condition.is_none() && matches!(entry.value, ValueDefinition::DoubleBinding(_))
        }) {
            clear_settings_motion(node, "value");
            p.value = layered;
        } else {
            crate::bind_settings_property(&p.value, layered, "value", entries, stack, node);
        }
    }),
    ComponentPropertyDescriptor::new("untouched", |p, entries, stack, node| {
        if let Some(entry) = entries.last() {
            let source = entry.source_stack.as_ref().unwrap_or(stack);
            let candidate = build_component_property(
                "untouched",
                &entry.value,
                source,
                source.clone(),
                |_, _| unreachable!(),
            );
            if matches!(entry.value, ValueDefinition::DoubleBinding(_)) {
                p.untouched = candidate;
            } else {
                bind_settings_property(&p.untouched, candidate, "untouched", entries, stack, node);
            }
        }
    }),
];
static HANDLERS: [HandlerDescriptor; 1] = [HandlerDescriptor::new("count_mount", |props, _, _| {
    let props = props.as_ref().borrow();
    let count = &Probe::ref_from_pax_any(&props).unwrap().untouched;
    count.set(count.get() + 1.);
})];
fn instantiate_probe(args: InstantiationArgs) -> Rc<dyn InstanceNode> {
    if args.component_template.is_some() {
        ComponentInstance::instantiate(args)
    } else {
        Leaf::instantiate(args)
    }
}
static TYPED: ComponentDescriptor<Probe> =
    ComponentDescriptor::new("test::Probe", &SCOPE, &FIELDS, &HANDLERS, instantiate_probe);
static ERASED: ErasedComponentDescriptor = ErasedComponentDescriptor::new(
    "test::Probe",
    &TYPED,
    || {
        CREATES.with(|c| c.set(c.get() + 1));
        erased_create_properties::<Probe>()
    },
    |descriptor, props, columns, stack, node| {
        BINDS.with(|c| c.set(c.get() + 1));
        erased_apply_defined_properties::<Probe>(descriptor, props, columns, stack, node);
    },
    |descriptor, props| {
        SCOPES.with(|c| c.set(c.get() + 1));
        erased_build_property_scope::<Probe>(descriptor, props)
    },
    &HANDLERS,
    instantiate_probe,
);

struct Leaf {
    base: BaseInstance,
}
impl InstanceNode for Leaf {
    fn instantiate(args: InstantiationArgs) -> Rc<Self> {
        Rc::new(Self {
            base: BaseInstance::new(
                args,
                InstanceFlags {
                    layer: Layer::DontCare,
                    invisible_to_slot: false,
                    invisible_to_raycasting: true,
                    is_component: false,
                    is_slot: false,
                },
            ),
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
        f.write_str("Probe")
    }
    fn handle_mount(self: Rc<Self>, node: &Rc<ExpandedNode>, _: &Rc<RuntimeContext>) {
        let values = values(node);
        MOUNTS.with(|seen| seen.borrow_mut().push(values));
    }
}

fn args() -> InstantiationArgs {
    InstantiationArgs {
        prototypical_common_properties: CommonPropertiesInit::Default,
        prototypical_properties: PropertiesInit::DescriptorDefault(&ERASED),
        handler_registry: None,
        children: None,
        component_template: None,
        component_settings: None,
        component_camera: None,
        template_node_identifier: None,
        template_node_type_id: None,
        template_node_selector_info: None,
        transition_config: Default::default(),
        properties_scope: PropertiesScopeInit::Descriptor(&ERASED),
    }
}
fn fixture() -> (PaxEngine, Rc<ExpandedNode>) {
    let mut engine = crate::test_support::empty_engine(
        (320.0, 240.0),
        Platform::Web,
        OS::Mac,
        Box::new(|| 0),
        Default::default(),
    );
    let root = engine.mount_root_component(ComponentInstance::instantiate(args()));
    CREATES.with(|c| c.set(0));
    BINDS.with(|c| c.set(0));
    SCOPES.with(|c| c.set(0));
    MOUNTS.with(|m| m.borrow_mut().clear());
    (engine, root)
}
fn expression(raw: &str) -> ValueDefinition {
    Functions::register_all_functions();
    ValueDefinition::Expression(ExpressionInfo::new(
        pax_language::parse_pax_expression(raw).unwrap(),
    ))
}
fn setting(name: &str, value: ValueDefinition) -> SettingElement {
    SettingElement::Setting(
        pax_manifest::Token::new_without_location(name.into()),
        value,
    )
}
fn literal(value: f64) -> ValueDefinition {
    ValueDefinition::LiteralValue(value.to_pax_value())
}
fn plan(
    settings: Vec<SettingElement>,
    classes: Option<ValueDefinition>,
    selectors: Option<Vec<SettingsBlockElement>>,
) -> Rc<TemplatePropertyPlan> {
    let mut node = TemplateNodeDefinition {
        type_id: TypeId::build_singleton("test::Probe", Some("Probe")),
        control_flow_settings: None,
        settings: Some(settings),
        selector_info: pax_manifest::TemplateNodeSelectorInfo {
            class_binding: classes,
            ..Default::default()
        },
        body_property: None,
        raw_comment_string: None,
    };
    node.normalize_selector_info();
    Rc::new(TemplatePropertyPlan::new(
        node,
        BTreeMap::new(),
        selectors.map(PreparedRuntimeSettings::from),
        &[],
    ))
}
fn template(plan: &Rc<TemplatePropertyPlan>) -> Rc<Leaf> {
    let mut args = args();
    args.template_node_type_id = Some(plan.node.type_id.clone());
    args.template_node_selector_info = Some(plan.node.selector_info.clone());
    args.prototypical_common_properties = CommonPropertiesInit::Template(plan.clone());
    args.prototypical_properties = PropertiesInit::Template {
        descriptor: &ERASED,
        plan: plan.clone(),
    };
    Leaf::instantiate(args)
}
fn child(
    root: &Rc<ExpandedNode>,
    ctx: &Rc<RuntimeContext>,
    instance: Rc<dyn InstanceNode>,
    vars: HashMap<String, Variable>,
) -> Rc<ExpandedNode> {
    root.create_children_detached(
        [(instance, ctx.globals().stack_frame().push(vars))],
        ctx,
        &Rc::downgrade(root),
    )
    .remove(0)
}
fn values(node: &Rc<ExpandedNode>) -> (f64, f64) {
    let props = Rc::clone(&node.properties.borrow());
    let props = props.as_ref().borrow();
    let p = Probe::ref_from_pax_any(&props).unwrap();
    (p.value.get(), p.untouched.get())
}

#[test]
fn independent_component_values_skip_rust_defaults_and_preserve_the_next_base() {
    let (_engine, root) = fixture();
    let mut p = Probe::default();
    let apply = FIELDS[0].apply_entries;
    let entry = |value| {
        runtime_property_entry(
            RuntimeSettingsSource::Inline,
            None,
            None,
            None,
            value,
            None,
            None,
        )
    };
    let source = LocalProperty::new(12.0_f64);
    let provider = root.stack.push(HashMap::from([(
        "theme".into(),
        Variable::new_from_typed_property(source.clone()),
    )]));
    let mut first = entry(expression("theme"));
    first.source_stack = Some(provider);
    DEFAULTS.with(|c| c.set(0));
    apply(&mut p, &[entry(literal(2.0))], &root.stack, None);
    assert_eq!(p.value.get(), 2.0);
    apply(
        &mut p,
        &[first, entry(expression("@base + 1"))],
        &root.stack,
        None,
    );
    assert_eq!(p.value.get(), 13.0);
    source.set(15.0);
    assert_eq!(p.value.get(), 16.0);
    assert_eq!(DEFAULTS.with(Cell::get), 0);

    apply(&mut p, &[entry(expression("@base + 3"))], &root.stack, None);
    assert_eq!(p.value.get(), 10.0);
    let mut conditional = entry(literal(29.0));
    Rc::make_mut(&mut conditional.definition).condition = Some(RuntimeSettingsCondition {
        positive: vec![ExpressionInfo::new(
            pax_language::parse_pax_expression("false").unwrap(),
        )],
        negative: vec![],
    });
    apply(&mut p, &[conditional], &root.stack, None);
    assert_eq!(p.value.get(), 7.0);
    p.value.set(42.0);
    apply(&mut p, &[], &root.stack, None);
    assert_eq!(p.value.get(), 7.0);
    assert_eq!(DEFAULTS.with(Cell::get), 3);
}

#[test]
fn component_field_scopes_preserve_explicit_and_implicit_base_reads() {
    let block =
        |value| ValueDefinition::Block(LiteralBlockDefinition::new(vec![setting("x", value)]));
    assert!(!component_value_needs_base(&block(expression(
        "movie.title"
    ))));
    assert!(!component_value_needs_base(&block(literal(1.0))));
    assert!(component_value_needs_base(&block(expression(
        "items[@base]"
    ))));
    assert!(component_value_needs_base(&block(expression(
        "enabled ? @base : 2"
    ))));
    assert!(component_value_needs_base(&ValueDefinition::Timeline(
        Default::default()
    )));
    assert!(component_value_needs_base(&ValueDefinition::Transition(
        Default::default()
    )));

    let ValueDefinition::Expression(mut info) = expression("@base") else {
        unreachable!()
    };
    info.dependencies.clear();
    assert!(component_value_needs_base(&ValueDefinition::Expression(
        info
    )));
    let ValueDefinition::Expression(mut info) = expression("source") else {
        unreachable!()
    };
    info.dependencies.push(BASE_SYMBOL.into());
    assert!(component_value_needs_base(&ValueDefinition::Expression(
        info
    )));
}

#[test]
fn supplied_root_keeps_its_allocation_and_local_bindings_without_defaulting() {
    let (mut engine, _) = fixture();
    let source = LocalProperty::new(41.0);
    let observed = source.clone();
    let computed = LocalProperty::computed(move || observed.get() + 1.0, &[source.untyped()]);
    let supplied = Rc::new(RefCell::new(
        Probe {
            value: computed,
            untouched: LocalProperty::new(99.0),
        }
        .to_pax_any(),
    ));
    let mut init = args();
    init.prototypical_properties = init.prototypical_properties.adopt(supplied.clone());
    let node = engine.mount_root_component(ComponentInstance::instantiate(init));
    assert!(Rc::ptr_eq(&supplied, &node.properties.borrow()));
    assert_eq!(CREATES.with(Cell::get), 0);
    assert_eq!(values(&node), (42.0, 99.0));
    source.set(50.0);
    assert_eq!(values(&node), (51.0, 99.0));
}

#[test]
fn supplied_root_applies_declared_bindings_and_preserves_unspecified_values() {
    let (mut engine, _) = fixture();
    let supplied = Rc::new(RefCell::new(
        Probe {
            value: LocalProperty::new(41.0),
            untouched: LocalProperty::new(99.0),
        }
        .to_pax_any(),
    ));
    let mut init = args();
    init.prototypical_properties = PropertiesInit::DescriptorInline {
        descriptor: &ERASED,
        defined_properties: BTreeMap::from([("value".into(), expression("12"))]),
    }
    .adopt(supplied.clone());
    let node = engine.mount_root_component(ComponentInstance::instantiate(init));
    assert!(Rc::ptr_eq(&supplied, &node.properties.borrow()));
    assert_eq!(CREATES.with(Cell::get), 0);
    assert_eq!(values(&node), (12.0, 99.0));
}

#[test]
fn fresh_common_defaults_preserve_slots_without_invalidating_unset_properties() {
    fn watch<T: PropertyValue>(property: &LocalProperty<T>) -> (LocalProperty<T>, Rc<Cell<usize>>) {
        let reads = Rc::new(Cell::new(0));
        let counter = reads.clone();
        let source = property.clone();
        let observed = LocalProperty::computed(
            move || {
                counter.set(counter.get() + 1);
                source.get()
            },
            &[property.untyped()],
        );
        (observed, reads)
    }

    let (_engine, root) = fixture();
    let mut common = CommonProperties::default();
    let width_id = common.width.untyped().get_id();
    let (id, id_reads) = watch(&common.id);
    assert_eq!(id.get(), None);
    let (width, width_reads) = watch(&common.width);
    let (height, height_reads) = watch(&common.height);
    assert_eq!(width.get(), None);
    assert_eq!(height.get(), None);
    let mut columns = property_columns_from_defined_properties(&BTreeMap::from([(
        "x".into(),
        expression("80px"),
    )]));
    columns.insert("height".into(), vec![]);
    update_common_properties(
        &mut common,
        &columns,
        &root.stack,
        None,
        CommonPropertiesBindMode::FreshDefaults,
    );
    assert_eq!(common.x.get(), Some(Size::Pixels(80.into())));
    assert_eq!(width.get(), None);
    assert_eq!(height.get(), None);
    assert_eq!(common.width.untyped().get_id(), width_id);
    assert_eq!(id.get(), None);
    assert_eq!(id_reads.get(), 1, "an absent id keeps its default binding");
    assert_eq!(
        width_reads.get(),
        1,
        "an absent fresh slot does not invalidate its readers"
    );
    assert_eq!(
        height_reads.get(),
        2,
        "an explicit reset still installs its target"
    );
    common.width.set(Some(Size::Pixels(40.into())));
    assert_eq!(width.get(), Some(Size::Pixels(40.into())));
    assert_eq!(width_reads.get(), 2, "the original handle remains reactive");
}

#[test]
fn fresh_inline_common_scalars_keep_slots_without_retaining_base_properties() {
    use pax_runtime_api::properties::{
        property_table_total_properties_count as count, DependencyEventQueue,
    };

    let (_engine, root) = fixture();
    let mut common = CommonProperties::default();
    let x = common.anchor_x.clone();
    let width = common.width.clone();
    let columns = property_columns_from_defined_properties(&BTreeMap::from([
        (
            "anchor".into(),
            ValueDefinition::LiteralValue(PaxValue::Percent(pax_runtime_api::Percent(25.into()))),
        ),
        ("width".into(), literal(120.0)),
        (
            "_raycastable".into(),
            ValueDefinition::LiteralValue(PaxValue::Bool(false)),
        ),
    ]));
    let literal_stack = root.stack.push(HashMap::new());
    let before = count();
    update_common_properties(
        &mut common,
        &columns,
        &literal_stack,
        None,
        CommonPropertiesBindMode::FreshDefaults,
    );
    assert_eq!(
        Rc::strong_count(&literal_stack),
        1,
        "neither anchor axis should capture the evaluation stack"
    );
    // A pending computation wakes a new subscriber before its first read.
    let events = DependencyEventQueue::default();
    let _watch = events.watch(&[x.untyped(), common.anchor_y.untyped()], 1);
    assert!(events.is_empty(), "both axes should already be literals");
    assert_eq!(x.get(), Some(Size::Percent(25.into())));
    assert_eq!(common.anchor_y.get(), x.get());
    assert_eq!(width.get(), Some(Size::Pixels(120.into())));
    assert_eq!(common._raycastable.get(), Some(false));
    assert_eq!(
        count(),
        before,
        "a scalar anchor needs no retained @base graph"
    );

    let offset = LocalProperty::new(Size::Pixels(12.into()));
    let stack = root.stack.push(HashMap::from([(
        "offset".into(),
        Variable::new_from_typed_property(offset.clone()),
    )]));
    let patch = property_columns_from_defined_properties(&BTreeMap::from([(
        "anchor_x".into(),
        expression("offset"),
    )]));
    update_common_properties(
        &mut common,
        &patch,
        &stack,
        None,
        CommonPropertiesBindMode::Patch,
    );
    assert_eq!(x.get(), Some(offset.get()));
    offset.set(Size::Pixels(35.into()));
    assert_eq!(x.get(), Some(offset.get()));
    assert_eq!(common.anchor_y.get(), Some(Size::Percent(25.into())));
}

#[test]
fn fresh_inline_expressions_preserve_local_scope_and_existing_observers() {
    use pax_runtime_api::properties::property_has_direct_outbound;

    let (_engine, root) = fixture();
    let left = LocalProperty::new(7.0);
    let right = LocalProperty::new(16.0);
    let scope = |value: &LocalProperty<f64>| {
        root.stack.push(HashMap::from([(
            "value".into(),
            Variable::new_from_typed_property(value.clone()),
        )]))
    };
    let columns = property_columns_from_defined_properties(&BTreeMap::from([(
        "x".into(),
        expression("(value + 3)px"),
    )]));
    let definition = &columns["x"][0].definition;
    let references = Rc::strong_count(definition);
    let mut a = CommonProperties::default();
    let mut b = CommonProperties::default();
    let x = a.x.clone();
    let observer = LocalProperty::computed(move || x.get(), &[a.x.untyped()]);
    assert_eq!(observer.get(), None);
    let bind = |common: &mut CommonProperties, value: &LocalProperty<f64>| {
        update_common_properties(
            common,
            &columns,
            &scope(value),
            None,
            CommonPropertiesBindMode::FreshDefaults,
        );
    };
    bind(&mut a, &left);
    bind(&mut b, &right);
    assert_eq!(Rc::strong_count(definition), references + 2);
    assert!(property_has_direct_outbound(
        &left.untyped(),
        &a.x.untyped()
    ));
    assert_eq!(observer.get(), Some(Size::Pixels(10.into())));
    left.set(9.0);
    assert_eq!(observer.get(), Some(Size::Pixels(12.into())));
    assert_eq!(b.x.get(), Some(Size::Pixels(19.into())));

    let patch =
        property_columns_from_defined_properties(&BTreeMap::from([("x".into(), literal(82.0))]));
    update_common_properties(
        &mut a,
        &patch,
        &root.stack,
        None,
        CommonPropertiesBindMode::Patch,
    );
    assert!(!property_has_direct_outbound(
        &left.untyped(),
        &a.x.untyped()
    ));
    assert_eq!(Rc::strong_count(definition), references + 1);
    left.set(11.0);
    right.set(22.0);
    assert_eq!(observer.get(), Some(Size::Pixels(82.into())));
    assert_eq!(b.x.get(), Some(Size::Pixels(25.into())));
    drop(b);
    assert_eq!(Rc::strong_count(definition), references);
}

#[test]
fn fresh_inline_expressions_honor_source_scope_and_preserve_base_and_axis_bindings() {
    let (_engine, root) = fixture();
    let value = LocalProperty::new(Size::Pixels(15.into()));
    let stack = root.stack.push(HashMap::from([(
        "offset".into(),
        Variable::new_from_typed_property(value.clone()),
    )]));
    let shadow = LocalProperty::new(Size::Pixels(72.into()));
    let receiver = root.stack.push(HashMap::from([(
        "offset".into(),
        Variable::new_from_typed_property(shadow.clone()),
    )]));
    let mut common = CommonProperties::default();
    let mut columns = property_columns_from_defined_properties(&BTreeMap::from([
        ("width".into(), expression("offset + 5px")),
        ("x".into(), expression("@base + 5px")),
        ("anchor".into(), expression("offset + 2px")),
    ]));
    for name in ["width", "anchor_x", "anchor_y"] {
        columns.get_mut(name).unwrap()[0].source_stack = Some(stack.clone());
    }
    update_common_properties(
        &mut common,
        &columns,
        &receiver,
        None,
        CommonPropertiesBindMode::FreshDefaults,
    );
    assert_eq!(common.x.get(), Some(Size::Combined(5.into(), 0.into())));
    assert_eq!(
        common.width.get(),
        Some(Size::Combined(20.into(), 0.into()))
    );
    assert_eq!(
        common.anchor_x.get(),
        Some(Size::Combined(17.into(), 0.into()))
    );
    assert_eq!(common.anchor_y.get(), common.anchor_x.get());
    assert!(!pax_runtime_api::properties::property_has_direct_outbound(
        &shadow.untyped(),
        &common.width.untyped()
    ));
    shadow.set(Size::Pixels(97.into()));
    assert_eq!(
        common.width.get(),
        Some(Size::Combined(20.into(), 0.into()))
    );
    value.set(Size::Pixels(10.into()));
    assert_eq!(
        common.width.get(),
        Some(Size::Combined(15.into(), 0.into()))
    );
    assert_eq!(
        common.anchor_y.get(),
        Some(Size::Combined(12.into(), 0.into()))
    );
}

#[test]
fn fresh_inline_common_scalars_preserve_group_validation_and_layered_overrides() {
    let (_engine, root) = fixture();
    let mut common = CommonProperties::default();
    let columns = property_columns_from_defined_properties(&BTreeMap::from([
        ("position".into(), literal(40.0)),
        (
            "scale".into(),
            ValueDefinition::LiteralValue(PaxValue::Size(Size::Percent(20.into()))),
        ),
        ("scale_y".into(), expression("@base + 5")),
        (
            "width".into(),
            ValueDefinition::LiteralValue(PaxValue::Bool(false)),
        ),
    ]));
    update_common_properties(
        &mut common,
        &columns,
        &root.stack,
        None,
        CommonPropertiesBindMode::FreshDefaults,
    );
    assert_eq!(common.x.get(), None, "position requires a pair or triple");
    assert_eq!(common.y.get(), None);
    assert_eq!(common.z.get(), None);
    assert_eq!(common.width.get(), None);
    assert_eq!(common.scale_x.get(), Some(Size::Percent(20.into())));
    assert_eq!(common.scale_y.get(), Some(Size::Percent(25.into())));
}

#[test]
fn absent_common_properties_still_clear_imperative_values_and_dependencies_on_rebind() {
    let (engine, root) = fixture();
    let plan = plan(vec![], None, None);
    let instance = template(&plan);
    let node = child(
        &root,
        &engine.runtime_context,
        instance.clone(),
        HashMap::new(),
    );
    let common = node.get_common_properties();
    let width = common.as_ref().borrow().width.clone();
    let width_id = width.untyped().get_id();
    assert_eq!(width.get(), None);
    assert_eq!(common.as_ref().borrow().opacity.get(), None);
    let source = LocalProperty::new(Some(Size::Pixels(40.into())));
    let dependency = source.clone();
    width.replace_with(LocalProperty::computed(
        move || dependency.get(),
        &[source.untyped()],
    ));
    common
        .as_ref()
        .borrow()
        .height
        .set(Some(Size::Pixels(80.into())));
    assert_eq!(width.get(), source.get());
    node.recreate_with_new_data(instance, &engine.runtime_context);
    assert_eq!(width.get(), None);
    assert_eq!(common.as_ref().borrow().height.get(), None);
    source.set(Some(Size::Pixels(60.into())));
    assert_eq!(width.get(), None, "rebind disconnects the old computation");
    assert_eq!(common.as_ref().borrow().width.untyped().get_id(), width_id);
}

#[test]
fn initially_inactive_common_settings_remain_reactive_and_reset_when_removed() {
    use pax_manifest::{SettingsConditionalBlock, SettingsConditionalBranch, Token};
    let (engine, root) = fixture();
    let enabled = LocalProperty::new(false);
    let classes = LocalProperty::new("active".to_string());
    let ValueDefinition::Expression(condition) = expression("enabled") else {
        unreachable!()
    };
    let plan = plan(
        vec![],
        Some(expression("classes")),
        Some(vec![SettingsBlockElement::Conditional(
            SettingsConditionalBlock {
                branches: vec![SettingsConditionalBranch {
                    condition_expression: Some(condition),
                    elements: vec![SettingsBlockElement::SelectorBlock(
                        Token::new_without_location(".active".into()),
                        LiteralBlockDefinition::new(vec![setting("width", expression("80px"))]),
                    )],
                }],
            },
        )]),
    );
    let node = child(
        &root,
        &engine.runtime_context,
        template(&plan),
        HashMap::from([
            (
                "enabled".into(),
                Variable::new_from_typed_property(enabled.clone()),
            ),
            (
                "classes".into(),
                Variable::new_from_typed_property(classes.clone()),
            ),
        ]),
    );
    let width = node.get_common_properties().as_ref().borrow().width.clone();
    assert_eq!(width.get(), None);
    enabled.set(true);
    assert_eq!(width.get(), Some(Size::Pixels(80.into())));
    assert_eq!(plan.resolutions.get(), 1);
    enabled.set(false);
    assert_eq!(width.get(), None);
    enabled.set(true);
    engine.runtime_context.drain_node_effects();
    classes.set(String::new());
    engine.runtime_context.drain_node_effects();
    assert_eq!(width.get(), None);
    assert!(node.resolved_property_columns.borrow()["width"].is_empty());
    classes.set("active".into());
    engine.runtime_context.drain_node_effects();
    assert_eq!(width.get(), Some(Size::Pixels(80.into())));
}

#[test]
fn template_allocates_binds_and_publishes_scope_once_before_mount() {
    let (engine, root) = fixture();
    let source = LocalProperty::new(31.0);
    let plan = plan(
        vec![
            setting("value", expression("source + 1")),
            setting("width", expression("80px")),
            setting(
                "id",
                ValueDefinition::Identifier(PaxIdentifier::new("probe")),
            ),
        ],
        None,
        None,
    );
    let node = child(
        &root,
        &engine.runtime_context,
        template(&plan),
        HashMap::from([(
            "source".into(),
            Variable::new_from_typed_property(source.clone()),
        )]),
    );
    assert_eq!(
        (
            CREATES.with(Cell::get),
            BINDS.with(Cell::get),
            SCOPES.with(Cell::get),
            plan.resolutions.get()
        ),
        (1, 1, 1, 1)
    );
    assert_eq!(values(&node), (32.0, 19.0));
    assert_eq!(
        node.selector_metadata.borrow().id.get().as_deref(),
        Some("probe")
    );
    node.recurse_mount(&engine.runtime_context);
    assert_eq!(MOUNTS.with(|m| m.borrow().clone()), vec![(32.0, 19.0)]);
    source.set(55.0);
    assert_eq!(values(&node), (56.0, 19.0));
    node.recurse_unmount(&engine.runtime_context);
}

#[test]
fn common_values_are_prepared_before_mount_handlers() {
    thread_local! {
        static PREPARATIONS: Cell<usize> = const { Cell::new(0) };
        static HANDLED: Cell<bool> = const { Cell::new(false) };
    }
    fn on_mount(_: Rc<RefCell<PaxAny>>, _: &NodeContext, _: Option<PaxAny>) {
        assert_eq!(PREPARATIONS.with(Cell::get), 1);
        HANDLED.with(|handled| handled.set(true));
    }

    let (engine, root) = fixture();
    let mut registry = HandlerRegistry::default();
    registry
        .handlers
        .insert("mount".into(), vec![Handler::new_inline_handler(on_mount)]);
    let mut args = args();
    args.handler_registry = Some(Rc::new(RefCell::new(registry)));
    let node = child(
        &root,
        &engine.runtime_context,
        Leaf::instantiate(args),
        HashMap::new(),
    );
    PREPARATIONS.with(|count| count.set(0));
    HANDLED.with(|handled| handled.set(false));
    node.get_common_properties()
        .as_ref()
        .borrow()
        .width
        .replace_with(LocalProperty::computed(
            || {
                PREPARATIONS.with(|count| count.set(count.get() + 1));
                Some(Size::Pixels(80.into()))
            },
            &[],
        ));
    node.recurse_mount(&engine.runtime_context);
    assert!(HANDLED.with(Cell::get));
    node.recurse_unmount(&engine.runtime_context);
}

#[test]
fn sibling_components_isolate_state_and_their_template_scopes() {
    let (engine, root) = fixture();
    let child_plan = plan(vec![setting("value", expression("self.value"))], None, None);
    let mut component_args = args();
    component_args.component_template = Some(RefCell::new(vec![template(&child_plan)]));
    let component = ComponentInstance::instantiate(component_args);
    let shared_incoming_scope = root.stack.clone();
    let siblings = root.generate_children(
        [
            (
                component.clone() as Rc<dyn InstanceNode>,
                shared_incoming_scope.clone(),
            ),
            (component as Rc<dyn InstanceNode>, shared_incoming_scope),
        ],
        &engine.runtime_context,
        &root.parent_frame,
        true,
    );
    let first = &siblings[0];
    let second = &siblings[1];
    assert!(Rc::ptr_eq(&first.stack, &second.stack));
    assert_ne!(
        first.properties_scope.borrow()["value"]
            .get_untyped_property()
            .get_id(),
        second.properties_scope.borrow()["value"]
            .get_untyped_property()
            .get_id()
    );
    let first_child = first.children.get()[0].clone();
    let second_child = second.children.get()[0].clone();
    assert!(!Rc::ptr_eq(&first_child.stack, &second_child.stack));
    first.with_properties_unwrapped(|p: &mut Probe| p.value.set(42.0));
    assert_eq!(values(first).0, 42.0);
    assert_eq!(values(&first_child).0, 42.0);
    assert_eq!(values(second).0, 7.0);
    assert_eq!(values(&second_child).0, 7.0);
    assert_eq!(values(&root).0, 7.0);
}

#[test]
fn shared_plan_keeps_nodes_independent_and_publishes_final_double_binding_alias() {
    let (engine, root) = fixture();
    let plan = plan(
        vec![setting(
            "value",
            ValueDefinition::DoubleBinding(PaxIdentifier::new("source")),
        )],
        None,
        None,
    );
    let a = LocalProperty::new(10.0);
    let b = LocalProperty::new(20.0);
    let first = child(
        &root,
        &engine.runtime_context,
        template(&plan),
        HashMap::from([(
            "source".into(),
            Variable::new_from_typed_property(a.clone()),
        )]),
    );
    let second = child(
        &root,
        &engine.runtime_context,
        template(&plan),
        HashMap::from([(
            "source".into(),
            Variable::new_from_typed_property(b.clone()),
        )]),
    );
    assert_eq!(plan.resolutions.get(), 2);
    assert_eq!(
        first.properties_scope.borrow()["value"]
            .get_untyped_property()
            .get_id(),
        a.untyped().get_id()
    );
    assert_eq!(
        second.properties_scope.borrow()["value"]
            .get_untyped_property()
            .get_id(),
        b.untyped().get_id()
    );
    a.set(30.0);
    assert_eq!(values(&first).0, 30.0);
    assert_eq!(values(&second).0, 20.0);
    // A tab-like child write must go back only to its explicitly bound owner.
    first.with_properties_unwrapped(|p: &mut Probe| p.value.set(2.0));
    assert_eq!(a.get(), 2.0);
    assert_eq!(b.get(), 20.0);
    second.with_properties_unwrapped(|p: &mut Probe| p.value.set(3.0));
    assert_eq!(a.get(), 2.0);
    assert_eq!(b.get(), 3.0);
    assert_eq!(values(&first).0, 2.0);
}

#[test]
fn definitions_prepare_on_first_use_and_keep_node_values_independent() {
    let (engine, root) = fixture();
    let selectors = [".active", ".unused"].map(|selector| {
        SettingsBlockElement::SelectorBlock(
            pax_manifest::Token::new_without_location(selector.into()),
            LiteralBlockDefinition::new(vec![setting("value", expression("amount"))]),
        )
    });
    let plan = plan(
        vec![setting("width", expression("40px"))],
        Some(expression("classes")),
        Some(selectors.into()),
    );
    let blocks = &plan.component_settings.as_ref().unwrap().0.selectors;
    let instance = template(&plan);
    assert!(plan.inline_columns.get().is_none());
    assert!(blocks.iter().all(|block| block.columns.get().is_none()));
    let classes = LocalProperty::new(String::new());
    let amount = LocalProperty::new(11.0);
    let scope = |classes: LocalProperty<String>, amount: LocalProperty<f64>| {
        HashMap::from([
            ("classes".into(), Variable::new_from_typed_property(classes)),
            ("amount".into(), Variable::new_from_typed_property(amount)),
        ])
    };
    let ctx = &engine.runtime_context;
    let first = child(
        &root,
        ctx,
        instance.clone(),
        scope(classes.clone(), amount.clone()),
    );
    ctx.drain_node_effects();
    assert!(plan.inline_columns.get().is_some());
    assert!(blocks.iter().all(|block| block.columns.get().is_none()));
    assert_eq!(values(&first).0, 7.0);
    classes.set("active".into());
    ctx.drain_node_effects();
    assert!(blocks[0].columns.get().is_some());
    assert!(blocks[1].columns.get().is_none());
    let definition = first.resolved_property_columns.borrow()["value"][0]
        .definition
        .clone();
    let second = child(
        &root,
        ctx,
        instance,
        scope(
            LocalProperty::new("active".into()),
            LocalProperty::new(22.0),
        ),
    );
    assert!(Rc::ptr_eq(
        &definition,
        &second.resolved_property_columns.borrow()["value"][0].definition
    ));
    assert!(Rc::ptr_eq(
        &first.resolved_property_columns.borrow()["width"][0].definition,
        &second.resolved_property_columns.borrow()["width"][0].definition,
    ));
    amount.set(33.0);
    assert_eq!((values(&first).0, values(&second).0), (33.0, 22.0));
    classes.set(String::new());
    ctx.drain_node_effects();
    assert_eq!(values(&first).0, 7.0);
    classes.set("active".into());
    ctx.drain_node_effects();
    assert!(Rc::ptr_eq(
        &definition,
        &first.resolved_property_columns.borrow()["value"][0].definition
    ));
    assert!(blocks[1].columns.get().is_none());
    root.recurse_unmount(ctx);
}

#[test]
fn replacement_template_has_fresh_definition_caches() {
    let (engine, root) = fixture();
    let make_plan = |value| {
        plan(
            vec![setting("value", literal(value))],
            None,
            Some(vec![SettingsBlockElement::SelectorBlock(
                pax_manifest::Token::new_without_location("Probe".into()),
                LiteralBlockDefinition::new(vec![setting("width", expression("40px"))]),
            )]),
        )
    };
    let old = make_plan(11.0);
    let node = child(
        &root,
        &engine.runtime_context,
        template(&old),
        HashMap::new(),
    );
    let previous = node.resolved_property_columns.borrow().clone();
    let replacement = make_plan(22.0);
    assert!(replacement.inline_columns.get().is_none());
    assert!(
        replacement.component_settings.as_ref().unwrap().0.selectors[0]
            .columns
            .get()
            .is_none()
    );
    node.recreate_with_new_data(template(&replacement), &engine.runtime_context);
    assert_eq!(values(&node).0, 22.0);
    let current = node.resolved_property_columns.borrow();
    for name in ["value", "width"] {
        assert!(!Rc::ptr_eq(
            &previous[name][0].definition,
            &current[name][0].definition
        ));
    }
    assert!(old.inline_columns.get().is_some());
    assert!(replacement.inline_columns.get().is_some());
    drop(current);
    root.recurse_unmount(&engine.runtime_context);
}

#[test]
fn selector_changes_resolve_once_per_rebind_and_reset_removed_component_properties() {
    let (engine, root) = fixture();
    let classes = LocalProperty::new("active".to_string());
    let plan = plan(
        vec![],
        Some(expression("classes")),
        Some(vec![SettingsBlockElement::SelectorBlock(
            pax_manifest::Token::new_without_location(".active".into()),
            LiteralBlockDefinition::new(vec![
                setting("value", literal(44.0)),
                setting("width", expression("80px")),
            ]),
        )]),
    );
    let node = child(
        &root,
        &engine.runtime_context,
        template(&plan),
        HashMap::from([(
            "classes".into(),
            Variable::new_from_typed_property(classes.clone()),
        )]),
    );
    assert_eq!(values(&node), (44.0, 19.0));
    let original_columns = node.resolved_property_columns.borrow().clone();
    engine.runtime_context.drain_node_effects();
    assert_eq!(plan.resolutions.get(), 1);
    classes.set(String::new());
    engine.runtime_context.drain_node_effects();
    assert_eq!(plan.resolutions.get(), 2);
    assert_eq!(values(&node), (7.0, 19.0));
    assert!(node.resolved_property_columns.borrow()["value"].is_empty());
    assert_eq!(
        original_columns["value"].len(),
        1,
        "retained snapshots are immutable"
    );
    assert_eq!(
        node.get_common_properties().as_ref().borrow().width.get(),
        None
    );
    classes.set("active".into());
    engine.runtime_context.drain_node_effects();
    assert_eq!(plan.resolutions.get(), 3);
    assert_eq!(values(&node).0, 44.0);
}

#[test]
fn prepared_conditional_selectors_keep_values_and_matching_node_local() {
    use pax_manifest::{SettingsConditionalBlock, SettingsConditionalBranch, Token};
    let (engine, root) = fixture();
    let block = |value| {
        SettingsBlockElement::SelectorBlock(
            Token::new_without_location(".active".into()),
            LiteralBlockDefinition::new(vec![setting("value", literal(value))]),
        )
    };
    let branch = |condition: Option<&str>, elements| SettingsConditionalBranch {
        condition_expression: condition.map(|text| {
            let ValueDefinition::Expression(expression) = expression(text) else {
                unreachable!()
            };
            expression
        }),
        elements,
    };
    let selectors = vec![SettingsBlockElement::Conditional(
        SettingsConditionalBlock {
            branches: vec![
                branch(
                    Some("wide"),
                    vec![SettingsBlockElement::Conditional(
                        SettingsConditionalBlock {
                            branches: vec![
                                branch(Some("selected"), vec![block(10.0)]),
                                branch(None, vec![block(20.0)]),
                            ],
                        },
                    )],
                ),
                branch(Some("selected"), vec![block(30.0)]),
                branch(None, vec![block(40.0)]),
            ],
        },
    )];
    let plan = plan(vec![], Some(expression("classes")), Some(selectors));
    let instance = template(&plan);
    let wide = LocalProperty::new(true);
    let selected = LocalProperty::new(true);
    let classes = LocalProperty::new("active".to_string());
    let first = child(
        &root,
        &engine.runtime_context,
        instance.clone(),
        HashMap::from([
            (
                "wide".into(),
                Variable::new_from_typed_property(wide.clone()),
            ),
            (
                "selected".into(),
                Variable::new_from_typed_property(selected.clone()),
            ),
            (
                "classes".into(),
                Variable::new_from_typed_property(classes.clone()),
            ),
        ]),
    );
    let second = child(
        &root,
        &engine.runtime_context,
        instance,
        HashMap::from([
            (
                "wide".into(),
                Variable::new_from_typed_property(LocalProperty::new(false)),
            ),
            (
                "selected".into(),
                Variable::new_from_typed_property(LocalProperty::new(true)),
            ),
            (
                "classes".into(),
                Variable::new_from_typed_property(LocalProperty::new("active".to_string())),
            ),
        ]),
    );
    engine.runtime_context.drain_node_effects();
    assert_eq!((values(&first).0, values(&second).0), (10.0, 30.0));
    let resolutions = plan.resolutions.get();
    selected.set(false);
    assert_eq!((values(&first).0, values(&second).0), (20.0, 30.0));
    wide.set(false);
    assert_eq!(values(&first).0, 40.0);
    selected.set(true);
    assert_eq!(values(&first).0, 30.0);
    assert_eq!(
        plan.resolutions.get(),
        resolutions,
        "conditions remain reactive without re-resolving selectors"
    );
    classes.set(String::new());
    engine.runtime_context.drain_node_effects();
    assert_eq!((values(&first).0, values(&second).0), (7.0, 30.0));
    assert!(!Rc::ptr_eq(
        &first.resolved_property_columns.borrow(),
        &second.resolved_property_columns.borrow()
    ));
}

#[test]
fn reload_rebinds_again_without_reallocating_component_slots() {
    let (engine, root) = fixture();
    let first = plan(vec![setting("value", literal(4.0))], None, None);
    let node = child(
        &root,
        &engine.runtime_context,
        template(&first),
        HashMap::new(),
    );
    let slot = node.properties_scope.borrow()["value"]
        .get_untyped_property()
        .get_id();
    let second = plan(vec![setting("value", literal(12.0))], None, None);
    node.recreate_with_new_data(template(&second), &engine.runtime_context);
    assert_eq!(values(&node), (12.0, 19.0));
    assert_eq!(
        node.properties_scope.borrow()["value"]
            .get_untyped_property()
            .get_id(),
        slot
    );
    assert_eq!(CREATES.with(Cell::get), 1);
    assert!(second.resolutions.get() > 0);
}

#[test]
fn legacy_factories_and_scope_callbacks_keep_both_phases_in_mixed_initializers() {
    let (engine, root) = fixture();
    let calls = Rc::new(RefCell::new(vec![]));
    let mut args = args();
    args.prototypical_common_properties = CommonPropertiesInit::Inline {
        defined_properties: BTreeMap::from([("width".into(), expression("80px"))]),
    };
    let events = calls.clone();
    args.prototypical_properties = PropertiesInit::Factory(Box::new(move |_, node| {
        if let Some(node) = node {
            events.borrow_mut().push("bind");
            assert!(node.properties_scope.borrow().contains_key("value"));
            assert_eq!(
                node.get_common_properties().as_ref().borrow().width.get(),
                Some(Size::Pixels(80.into()))
            );
            None
        } else {
            events.borrow_mut().push("allocate");
            Some(Rc::new(RefCell::new(Probe::default().to_pax_any())))
        }
    }));
    let events = calls.clone();
    args.properties_scope = PropertiesScopeInit::Factory(Box::new(move |properties| {
        events.borrow_mut().push("scope");
        let props = properties.as_ref().borrow();
        build_property_scope(Probe::ref_from_pax_any(&props).unwrap(), &SCOPE)
    }));
    let node = child(
        &root,
        &engine.runtime_context,
        Leaf::instantiate(args),
        HashMap::new(),
    );
    assert_eq!(
        *calls.as_ref().borrow(),
        ["allocate", "scope", "bind", "scope"]
    );
    assert_eq!(values(&node), (7.0, 19.0));
}

#[test]
fn local_timeline_preserves_forward_double_binding_and_clock() {
    for use_template_plan in [false, true] {
        let (engine, root) = fixture();
        let mut args = args();
        args.prototypical_properties = PropertiesInit::DescriptorInline {
            descriptor: &ERASED,
            defined_properties: BTreeMap::from([(
                "value".into(),
                ValueDefinition::Timeline(TimelineTrackDefinition {
                    elements: vec![
                        TimelineTrackElement::Keyframe(TimelineKeyframe {
                            marker: TimelineMarker::Frame(0),
                            value: expression("self.untouched"),
                            easing: Some(pax_manifest::Token::new_without_location(
                                "Linear".into(),
                            )),
                        }),
                        TimelineTrackElement::Keyframe(TimelineKeyframe {
                            marker: TimelineMarker::Frame(100),
                            value: expression("self.untouched + 100"),
                            easing: None,
                        }),
                    ],
                    playhead: None,
                    duration: None,
                    repeat: Some(false),
                    starting_value: None,
                    interruption: Default::default(),
                    use_local_property_scope: true,
                }),
            )]),
        };
        if let PropertiesInit::DescriptorInline {
            defined_properties, ..
        } = &mut args.prototypical_properties
        {
            defined_properties.insert(
                "untouched".into(),
                ValueDefinition::DoubleBinding(PaxIdentifier::new("source")),
            );
        }
        let source = LocalProperty::new(31.0);
        let instance: Rc<dyn InstanceNode> = if use_template_plan {
            let PropertiesInit::DescriptorInline {
                defined_properties, ..
            } = args.prototypical_properties
            else {
                unreachable!()
            };
            let settings = defined_properties
                .into_iter()
                .map(|(name, value)| setting(&name, value))
                .collect();
            template(&plan(settings, None, None))
        } else {
            Leaf::instantiate(args)
        };
        let node = child(
            &root,
            &engine.runtime_context,
            instance,
            HashMap::from([(
                "source".into(),
                Variable::new_from_typed_property(source.clone()),
            )]),
        );
        assert_eq!(
            (
                CREATES.with(Cell::get),
                BINDS.with(Cell::get),
                SCOPES.with(Cell::get)
            ),
            (1, 2, 2)
        );
        assert_eq!(values(&node).0, 31.0);
        engine.runtime_context.globals().elapsed_frames.set(50);
        assert_eq!(values(&node).0, 81.0);
        source.set(40.0);
        assert_eq!(values(&node).0, 90.0);
    }
}

#[test]
fn unmount_releases_inline_expressions_with_a_pending_cutoff() {
    use pax_runtime_api::properties::{
        property_has_direct_outbound, property_outbound_debug_names,
        property_table_total_properties_count,
    };

    let (engine, root) = fixture();
    let ctx = &engine.runtime_context;
    let source = LocalProperty::new(1.0);
    let read = source.clone();
    let offset =
        LocalProperty::computed_with_cutoff(move || read.get(), &[source.untyped()], f64::eq);
    let plan = plan(vec![setting("x", expression("(offset + 3)px"))], None, None);
    ctx.drain_node_effects();
    let count = property_table_total_properties_count();
    for n in 1..=4 {
        let node = child(
            &root,
            ctx,
            template(&plan),
            HashMap::from([(
                "offset".into(),
                Variable::new_from_typed_property(offset.clone()),
            )]),
        );
        node.recurse_mount(ctx);
        {
            let common = node.common_properties.borrow().clone();
            let x = common.as_ref().borrow().x.clone();
            assert_eq!(x.get(), Some(Size::Pixels((n as f64 + 3.0).into())));
            assert!(property_has_direct_outbound(
                &offset.untyped(),
                &x.untyped()
            ));
        }
        source.set(n as f64 + 1.0);
        node.recurse_unmount(ctx);
        ctx.drain_node_effects();
        assert!(property_outbound_debug_names(&offset.untyped()).is_empty());
        assert_eq!(property_table_total_properties_count(), count);
    }
}

#[test]
fn remount_prepares_the_current_inline_expression_and_retires_the_old_slot() {
    use pax_runtime_api::properties::DependencyEventQueue;

    let (engine, root) = fixture();
    let ctx = &engine.runtime_context;
    let offset = LocalProperty::new(1.0);
    let plan = plan(vec![setting("x", expression("(offset + 3)px"))], None, None);
    let node = child(
        &root,
        ctx,
        template(&plan),
        HashMap::from([(
            "offset".into(),
            Variable::new_from_typed_property(offset.clone()),
        )]),
    );
    let events = DependencyEventQueue::default();
    node.recurse_mount(ctx);
    let first = node.get_common_properties().as_ref().borrow().x.clone();
    let _old = events.watch(&[first.untyped()], 1);
    assert!(events.is_empty());
    assert_eq!(first.get(), Some(Size::Pixels(4.into())));
    offset.set(2.0);
    assert_eq!(events.pop(), Some(1));
    assert_eq!(first.get(), Some(Size::Pixels(5.into())));

    // Keep the non-owning subscription alive across remount, but release the slot.
    drop(first);
    node.clone().recurse_unmount(ctx);
    offset.set(11.0);
    assert!(events.is_empty());
    node.recurse_mount(ctx);
    let current = node.get_common_properties().as_ref().borrow().x.clone();
    let _new = events.watch(&[current.untyped()], 2);
    assert!(
        events.is_empty(),
        "mount must prepare x before its first read"
    );
    assert_eq!(current.get(), Some(Size::Pixels(14.into())));
    offset.set(20.0);
    assert_eq!(events.pop(), Some(2));
    assert!(events.is_empty());
    assert_eq!(current.get(), Some(Size::Pixels(23.into())));
    node.recurse_unmount(ctx);
}

#[test]
fn repeated_plan_instantiation_releases_node_local_properties() {
    let (engine, root) = fixture();
    engine.runtime_context.drain_node_effects();
    let initial = pax_runtime_api::properties::property_table_total_properties_count();
    let plan = plan(vec![setting("value", literal(42.0))], None, None);
    for _ in 0..64 {
        let node = child(
            &root,
            &engine.runtime_context,
            template(&plan),
            HashMap::new(),
        );
        assert_eq!(values(&node).0, 42.0);
        drop(node);
        engine.runtime_context.drain_node_effects();
    }
    assert_eq!(
        pax_runtime_api::properties::property_table_total_properties_count(),
        initial
    );
    assert_eq!(Rc::strong_count(&plan), 1);
    assert_eq!(plan.resolutions.get(), 64);
}

#[test]
fn imported_provider_scope_and_inline_base_remain_reactive() {
    let (engine, root) = fixture();
    let theme = LocalProperty::new(8.0);
    root.imported_settings_layers
        .borrow_mut()
        .push(RuntimeSettingsLayer {
            transition: None,
            provider_id: root.id,
            provider_type_id: TypeId::build_singleton("test::Theme", Some("Theme")),
            provider_stack: engine
                .runtime_context
                .globals()
                .stack_frame()
                .push(HashMap::from([(
                    "theme".into(),
                    Variable::new_from_typed_property(theme.clone()),
                )])),
            settings: vec![SettingsBlockElement::SelectorBlock(
                pax_manifest::Token::new_without_location("Probe".into()),
                LiteralBlockDefinition::new(vec![setting("value", expression("theme"))]),
            )]
            .into(),
        });
    let plan = plan(vec![setting("value", expression("@base + 1"))], None, None);
    let node = child(
        &root,
        &engine.runtime_context,
        template(&plan),
        HashMap::new(),
    );
    assert_eq!(values(&node).0, 9.0);
    theme.set(13.0);
    assert_eq!(values(&node).0, 14.0);
    assert_eq!(plan.resolutions.get(), 1);
}

struct Traverser(RefCell<pax_manifest::PaxManifest>, TemplatePlans);

#[test]
fn unwinding_a_nested_walk_releases_shared_definitions() {
    let cache = TemplatePlans::default();
    let id = TypeId::build_singleton("test::Outer", Some("Outer"));
    let mut previous = std::rc::Weak::new();
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _outer = cache.enter().unwrap();
        previous = Rc::downgrade(&cache.component(&id).unwrap());
        let nested = cache.enter();
        assert!(nested.is_none());
        assert_eq!(previous.strong_count(), 1);
        panic!("interrupted traversal");
    }));
    assert_eq!(
        failed.unwrap_err().downcast_ref::<&str>(),
        Some(&"interrupted traversal")
    );
    assert!(previous.upgrade().is_none());
    assert!(cache.component(&id).is_none());
    assert!(cache.enter().is_some());
}

fn settings_import(root: &Rc<ExpandedNode>, ctx: &Rc<RuntimeContext>) -> Rc<ExpandedNode> {
    let mut args = args();
    args.template_node_type_id = Some(TypeId::build_singleton(
        "test::ImportSettings",
        Some("ImportSettings"),
    ));
    child(root, ctx, Leaf::instantiate(args), HashMap::new())
}

fn settings_provider(
    root: &Rc<ExpandedNode>,
    ctx: &Rc<RuntimeContext>,
    theme: &LocalProperty<f64>,
) -> Rc<ExpandedNode> {
    let mut args = args();
    args.template_node_type_id = Some(TypeId::build_singleton("test::Theme", Some("Theme")));
    args.component_settings = Some(vec![SettingsBlockElement::SelectorBlock(
        pax_manifest::Token::new_without_location("Probe".into()),
        LiteralBlockDefinition::new(vec![setting("value", expression("theme"))]),
    )]);
    child(
        root,
        ctx,
        ComponentInstance::instantiate(args),
        HashMap::from([(
            "theme".into(),
            Variable::new_from_typed_property(theme.clone()),
        )]),
    )
}

fn selector_timeline(
    name: &str,
    selector: &str,
    property: &str,
    track: TimelineTrackDefinition,
) -> TimelineDefinition {
    let token = |s: &str| pax_manifest::Token::new_without_location(s.into());
    TimelineDefinition {
        name: Some(token(name)),
        elements: vec![TimelineBlockElement::SelectorBlock(
            token(selector),
            pax_manifest::TimelineSelectorBlockDefinition {
                elements: vec![TimelineSelectorElement::Track(token(property), track)],
            },
        )],
        ..Default::default()
    }
}

#[test]
fn imported_theme_keeps_selector_timeline_binding_and_each_instances_playhead() {
    let (engine, root) = fixture();
    let ctx = &engine.runtime_context;
    let mut timeline = selector_timeline(
        "slide",
        "#card",
        "untouched",
        TimelineTrackDefinition {
            elements: [0, 100]
                .into_iter()
                .map(|frame| {
                    TimelineTrackElement::Keyframe(TimelineKeyframe {
                        marker: TimelineMarker::Frame(frame),
                        value: literal(frame as f64),
                        easing: None,
                    })
                })
                .collect(),
            ..Default::default()
        },
    );
    timeline.playhead = Some(expression("progress"));
    timeline.repeat = false;
    let mut node = TemplateNodeDefinition::default();
    node.type_id = TypeId::build_singleton("test::Probe", Some("Probe"));
    node.selector_info.id = Some(pax_manifest::Token::new_without_location("card".into()));
    let plan = Rc::new(TemplatePropertyPlan::new(
        node,
        BTreeMap::new(),
        None,
        &[timeline],
    ));
    let template = template(&plan);
    let make_card = |progress: &LocalProperty<f64>| {
        child(
            &root,
            ctx,
            template.clone(),
            HashMap::from([(
                "progress".into(),
                Variable::new_from_typed_property(progress.clone()),
            )]),
        )
    };
    let early = LocalProperty::new(15.0);
    let late = LocalProperty::new(80.0);
    let first = make_card(&early);
    let second = make_card(&late);
    let import = settings_import(&root, ctx);
    root.children.set(root.attach_children(
        vec![import.clone(), first.clone(), second.clone()],
        ctx,
        &root.parent_frame,
    ));
    ctx.drain_node_effects();
    let before = first.resolved_property_columns.borrow().clone();
    assert_eq!((values(&first).1, values(&second).1), (15., 80.));
    let theme = LocalProperty::new(4.);
    let provider = settings_provider(&root, ctx, &theme);
    import.attach_sidecar_children(vec![provider], ctx, &import.parent_frame);
    ctx.drain_node_effects();
    let patch = SettingsPatch::between(&before, &first.resolved_property_columns.borrow());
    assert_eq!(patch.columns.keys().collect::<Vec<_>>(), ["value"]);
    assert!(Rc::ptr_eq(
        &before["untouched"][0].definition,
        &second.resolved_property_columns.borrow()["untouched"][0].definition
    ));
    early.set(45.);
    theme.set(9.);
    assert_eq!((values(&first), values(&second)), ((9., 45.), (9., 80.)));
}

#[test]
fn selector_timeline_identity_follows_winning_tracks_and_template_revision() {
    let token = |s: &str| pax_manifest::Token::new_without_location(s.into());
    let node = TemplateNodeDefinition::default();
    let settings = Some(PreparedRuntimeSettings::from(vec![
        SettingsBlockElement::Transition(token("in"), token("enter")),
        SettingsBlockElement::Transition(token("out"), token("exit")),
    ]));
    let timelines = [
        ("base", ".a"),
        ("enter", ".b"),
        ("exit", ".c"),
        ("override", ".d"),
    ]
    .map(|(name, selector)| selector_timeline(name, selector, "x", Default::default()));
    let prepared = TimelineSelectors::new(&node, &timelines, settings.as_ref());
    let resolve = |plan: &TimelineSelectors, classes: &[&str], captured: &[&str]| {
        let classes = classes.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let captured = captured.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mut cols = BTreeMap::new();
        plan.append(&mut cols, &classes, Some(&captured));
        cols
    };
    let both = resolve(&prepared, &["a"], &["b", "c"]);
    let entry = &both["x"][0];
    assert_eq!(entry.selector, Some(SelectorExpr::Class("c".into())));
    let ValueDefinition::Transition(track) = &entry.value else {
        panic!("expected merged lifecycle tracks")
    };
    assert!(matches!(
        track.starting_value.as_deref(),
        Some(ValueDefinition::Timeline(_))
    ));
    assert!(track.enter.is_some() && track.exit.is_some());
    let enter = resolve(&prepared, &["a", "c"], &["b"]);
    assert!(
        matches!(&enter["x"][0].value, ValueDefinition::Transition(t) if t.exit.is_none() && t.enter.is_some())
    );
    assert!(SettingsPatch::between(&both, &enter)
        .columns
        .contains_key("x"));
    let override_track = resolve(&prepared, &["d", "a"], &["b", "c"]);
    assert!(matches!(
        override_track["x"][0].value,
        ValueDefinition::Timeline(_)
    ));
    assert!(
        SettingsPatch::between(&override_track, &resolve(&prepared, &["d"], &[]))
            .columns
            .is_empty()
    );
    assert!(
        SettingsPatch::between(&both, &resolve(&prepared, &["other", "a"], &["c", "b"]))
            .columns
            .is_empty()
    );
    assert!(SettingsPatch::between(&both, &resolve(&prepared, &[], &[])).columns["x"].is_empty());
    let replacement = TimelineSelectors::new(&node, &timelines, settings.as_ref());
    assert!(
        SettingsPatch::between(&both, &resolve(&replacement, &["a"], &["b", "c"]))
            .columns
            .contains_key("x")
    );
}

#[test]
fn imported_settings_rebind_once_and_preserve_live_selector_layout_and_state() {
    let (engine, root) = fixture();
    let ctx = &engine.runtime_context;
    let classes = LocalProperty::new(String::new());
    let receiver = plan(
        vec![setting("value", expression("@base + 1"))],
        Some(expression("classes")),
        Some(vec![SettingsBlockElement::SelectorBlock(
            pax_manifest::Token::new_without_location(".wide".into()),
            LiteralBlockDefinition::new(vec![setting("width", expression("80px"))]),
        )]),
    );
    let import = settings_import(&root, ctx);
    let node = child(
        &root,
        ctx,
        template(&receiver),
        HashMap::from([(
            "classes".into(),
            Variable::new_from_typed_property(classes.clone()),
        )]),
    );
    let children =
        root.attach_children(vec![import.clone(), node.clone()], ctx, &root.parent_frame);
    root.children.set(children);
    ctx.drain_node_effects();
    node.with_properties_unwrapped(|p: &mut Probe| p.untouched.set(55.0));
    let slot = node.properties_scope.borrow()["value"]
        .get_untyped_property()
        .get_id();
    let selector = node.selector_metadata.borrow().classes.untyped().get_id();
    let layout_rebuilds = node.parent_binding_rebuilds.get();
    let mounts = MOUNTS.with(|m| m.borrow().len());
    let resolutions = receiver.resolutions.get();
    let theme = LocalProperty::new(8.0);
    let mut theme_args = args();
    theme_args.component_settings = Some(vec![SettingsBlockElement::SelectorBlock(
        pax_manifest::Token::new_without_location("Probe".into()),
        LiteralBlockDefinition::new(vec![
            setting("value", expression("theme")),
            setting("height", expression("(theme)px")),
        ]),
    )]);
    let provider = child(
        &root,
        ctx,
        ComponentInstance::instantiate(theme_args),
        HashMap::from([(
            "theme".into(),
            Variable::new_from_typed_property(theme.clone()),
        )]),
    );
    import.attach_sidecar_children(vec![provider], ctx, &import.parent_frame);
    ctx.drain_node_effects();
    assert_eq!(receiver.resolutions.get(), resolutions + 1);
    assert_eq!(values(&node), (9.0, 55.0));
    assert_eq!(node.transform_and_bounds.get().bounds.1, 8.0);
    assert_eq!(
        node.properties_scope.borrow()["value"]
            .get_untyped_property()
            .get_id(),
        slot
    );
    assert_eq!(
        node.selector_metadata.borrow().classes.untyped().get_id(),
        selector
    );
    assert_eq!(node.parent_binding_rebuilds.get(), layout_rebuilds);
    assert_eq!(MOUNTS.with(|m| m.borrow().len()), mounts);

    theme.set(13.0);
    classes.set("wide".into());
    ctx.drain_node_effects();
    assert_eq!(values(&node), (14.0, 55.0));
    assert_eq!(node.transform_and_bounds.get().bounds, (80.0, 13.0));
    import.attach_sidecar_children(vec![], ctx, &import.parent_frame);
    ctx.drain_node_effects();
    assert_eq!(values(&node), (8.0, 55.0));
    classes.set(String::new());
    ctx.drain_node_effects();
    assert_eq!(
        node.get_common_properties().as_ref().borrow().width.get(),
        None
    );
    assert_eq!(node.parent_binding_rebuilds.get(), layout_rebuilds);
    root.recurse_unmount(ctx);
    ctx.drain_node_effects();
}

#[test]
fn imported_settings_keep_custom_factory_rebind_order() {
    let (engine, root) = fixture();
    let ctx = &engine.runtime_context;
    let calls = Rc::new(RefCell::new(Vec::new()));
    let mut custom = args();
    let events = calls.clone();
    custom.prototypical_properties = PropertiesInit::Factory(Box::new(move |_, node| {
        if node.is_some() {
            events.borrow_mut().push("bind");
            None
        } else {
            Some(Rc::new(RefCell::new(Probe::default().to_pax_any())))
        }
    }));
    let events = calls.clone();
    custom.properties_scope = PropertiesScopeInit::Factory(Box::new(move |properties| {
        events.borrow_mut().push("scope");
        let properties = properties.as_ref().borrow();
        build_property_scope(Probe::ref_from_pax_any(&properties).unwrap(), &SCOPE)
    }));
    let import = settings_import(&root, ctx);
    let node = child(&root, ctx, Leaf::instantiate(custom), HashMap::new());
    root.children.set(vec![import.clone(), node]);
    calls.borrow_mut().clear();
    let provider = settings_provider(&root, ctx, &LocalProperty::new(8.0));
    import.attach_sidecar_children(vec![provider], ctx, &import.parent_frame);
    root.sync_imported_settings(ctx);
    assert_eq!(
        *calls.as_ref().borrow(),
        ["bind", "scope", "scope", "bind", "scope"]
    );
    root.recurse_unmount(ctx);
    ctx.drain_node_effects();
}

#[test]
fn imported_settings_refresh_typed_alias_scope_and_occlusion_dependencies() {
    let (engine, root) = fixture();
    let ctx = &engine.runtime_context;
    let receiver = plan(vec![], None, None);
    let node = child(&root, ctx, template(&receiver), HashMap::new());
    let import = settings_import(&root, ctx);
    root.children.set(vec![import.clone(), node.clone()]);
    // Occlusion dirtiness applies only to mounted, registered scene nodes.
    // Exercise rebinding in that lifetime, not on a detached template instance.
    node.recurse_mount(ctx);
    let make_provider = |source: &LocalProperty<f64>| {
        let mut provider = args();
        provider.component_settings = Some(vec![SettingsBlockElement::SelectorBlock(
            pax_manifest::Token::new_without_location("Probe".into()),
            LiteralBlockDefinition::new(vec![setting(
                "value",
                ValueDefinition::DoubleBinding(pax_manifest::PaxIdentifier::new("theme")),
            )]),
        )]);
        child(
            &root,
            ctx,
            ComponentInstance::instantiate(provider),
            HashMap::from([(
                "theme".into(),
                Variable::new_from_typed_property(source.clone()),
            )]),
        )
    };
    let first = LocalProperty::new(11.0);
    let second = LocalProperty::new(22.0);
    for (index, source) in [&first, &second].into_iter().enumerate() {
        import.attach_sidecar_children(vec![make_provider(source)], ctx, &import.parent_frame);
        ctx.drain_node_effects();
        assert_eq!(receiver.resolutions.get(), index + 2);
        assert_eq!(
            node.properties_scope.borrow()["value"]
                .get_untyped_property()
                .get_id(),
            source.untyped().get_id()
        );
        assert_eq!(values(&node).0, source.get());
        ctx.take_occlusion_dirty();
        source.set(source.get() + 1.0);
        ctx.drain_node_effects();
        assert!(
            ctx.take_occlusion_dirty(),
            "occlusion observes the replacement alias"
        );
    }
    first.set(90.0);
    ctx.drain_node_effects();
    assert_eq!(values(&node).0, 23.0);
    root.recurse_unmount(ctx);
    ctx.drain_node_effects();
}

#[test]
fn unchanged_import_discovery_does_not_copy_settings_or_rebind() {
    let (engine, root) = fixture();
    let ctx = &engine.runtime_context;
    let theme = LocalProperty::new(8.0);
    let import = settings_import(&root, ctx);
    let provider = settings_provider(&root, ctx, &theme);
    *import.sidecar_children.borrow_mut() = vec![provider.clone()];
    root.children.set(vec![import.clone()]);
    root.sync_imported_settings(ctx);
    let receiver_plan = plan(vec![setting("value", expression("@base + 1"))], None, None);
    let node = child(&root, ctx, template(&receiver_plan), HashMap::new());
    root.children.set(vec![import, node.clone()]);
    assert_eq!(values(&node).0, 9.0);
    let binds = BINDS.with(Cell::get);
    let copies = provider.settings_layer_materializations.get();
    let scope = root.imported_settings_layers.borrow()[0]
        .provider_stack
        .clone();
    let definition = provider
        .instance_node
        .borrow()
        .base()
        .component_settings
        .clone()
        .unwrap();
    assert!(Rc::ptr_eq(
        &definition.0,
        &root.imported_settings_layers.borrow()[0].settings.0
    ));
    let cloned_layer = root.imported_settings_layers.borrow()[0].clone();
    assert!(Rc::ptr_eq(&definition.0, &cloned_layer.settings.0));
    for _ in 0..100 {
        root.sync_imported_settings(ctx);
    }
    assert_eq!(provider.settings_layer_materializations.get(), copies);
    assert_eq!(BINDS.with(Cell::get), binds);
    assert!(Rc::ptr_eq(
        &scope,
        &root.imported_settings_layers.borrow()[0].provider_stack
    ));
    theme.set(13.0);
    root.sync_imported_settings(ctx);
    assert_eq!(values(&node).0, 14.0);
    assert_eq!(provider.settings_layer_materializations.get(), copies);

    let reloaded = plan(vec![setting("value", expression("@base + 2"))], None, None);
    node.recreate_with_new_data(template(&reloaded), ctx);
    root.sync_imported_settings(ctx);
    assert_eq!(values(&node).0, 15.0);
    theme.set(20.0);
    assert_eq!(values(&node).0, 22.0);
    assert_eq!(provider.settings_layer_materializations.get(), copies);
    root.recurse_unmount(ctx);
    ctx.drain_node_effects();
}

#[test]
fn imported_settings_discovery_is_dependency_driven() {
    let (mut engine, root) = fixture();
    let ctx = engine.runtime_context.clone();
    let theme = LocalProperty::new(8.0);
    let import = settings_import(&root, &ctx);
    let provider = settings_provider(&root, &ctx, &theme);
    import.attach_sidecar_children(vec![provider.clone()], &ctx, &import.parent_frame);
    root.children.set(vec![import.clone()]);
    root.sync_imported_settings(&ctx);
    let node = child(
        &root,
        &ctx,
        template(&plan(vec![], None, None)),
        HashMap::new(),
    );
    root.children.set(vec![import.clone(), node.clone()]);
    ctx.drain_node_effects();
    let discoveries = root.settings_discoveries.get();
    let copies = provider.settings_layer_materializations.get();
    for _ in 0..100 {
        engine.tick();
    }
    assert_eq!(
        root.settings_discoveries.get(),
        discoveries,
        "steady ticks do not traverse imports"
    );
    theme.set(13.0);
    ctx.drain_node_effects();
    assert_eq!(values(&node).0, 13.0);
    assert_eq!(
        root.settings_discoveries.get(),
        discoveries,
        "provider values use their existing DAG edges"
    );
    assert_eq!(provider.settings_layer_materializations.get(), copies);

    let replacement = settings_provider(&root, &ctx, &LocalProperty::new(21.0));
    import.attach_sidecar_children(vec![replacement], &ctx, &import.parent_frame);
    ctx.drain_node_effects();
    assert_eq!(values(&node).0, 21.0);
    // A source retained outside the tree must no longer invalidate this owner.
    let discoveries = root.settings_discoveries.get();
    provider.children.set(vec![]);
    ctx.drain_node_effects();
    assert_eq!(root.settings_discoveries.get(), discoveries);
    import.attach_sidecar_children(vec![], &ctx, &import.parent_frame);
    ctx.drain_node_effects();
    assert_eq!(values(&node).0, 7.0);
    root.recurse_unmount(&ctx);
    ctx.drain_node_effects();
}

#[test]
fn import_observer_follows_nested_structure_and_same_identity_provider_reload() {
    let (engine, root) = fixture();
    let ctx = &engine.runtime_context;
    let import = settings_import(&root, ctx);
    let branch = child(&root, ctx, Leaf::instantiate(args()), HashMap::new());
    import.attach_sidecar_children(vec![branch.clone()], ctx, &import.parent_frame);
    root.children.set(vec![import.clone()]);
    root.sync_imported_settings(ctx);
    let node = child(
        &root,
        ctx,
        template(&plan(vec![], None, None)),
        HashMap::new(),
    );
    root.children.set(vec![import, node.clone()]);
    ctx.drain_node_effects();
    assert_eq!(values(&node).0, 7.0);
    let theme = LocalProperty::new(5.0);
    let provider = settings_provider(&root, ctx, &theme);
    branch.children.set(vec![provider.clone()]);
    ctx.drain_node_effects();
    assert_eq!(values(&node).0, 5.0);
    let old_definition = root.imported_settings_layers.borrow()[0].settings.clone();
    let mut replacement = args();
    replacement.template_node_type_id = Some(TypeId::build_singleton("test::Theme", Some("Theme")));
    replacement.component_settings = Some(vec![SettingsBlockElement::SelectorBlock(
        pax_manifest::Token::new_without_location("Probe".into()),
        LiteralBlockDefinition::new(vec![setting("value", expression("theme * 2"))]),
    )]);
    provider.recreate_with_new_data(ComponentInstance::instantiate(replacement), ctx);
    ctx.drain_node_effects();
    assert!(!Rc::ptr_eq(
        &old_definition.0,
        &root.imported_settings_layers.borrow()[0].settings.0
    ));
    assert_eq!(
        values(&node).0,
        10.0,
        "same provider id and type must still refresh edited settings"
    );
    let reloaded = provider.instance_node.borrow().clone();
    provider.fully_recreate_with_new_data(reloaded, ctx);
    ctx.drain_node_effects();
    assert_eq!(values(&node).0, 10.0, "remount retains import observation");
    theme.set(6.0);
    ctx.drain_node_effects();
    assert_eq!(values(&node).0, 12.0);
    branch.children.set(vec![]);
    ctx.drain_node_effects();
    assert_eq!(values(&node).0, 7.0);
    root.recurse_unmount(ctx);
    ctx.drain_node_effects();
}

#[test]
fn import_discovery_preserves_provider_order_replacement_and_removal() {
    let (engine, root) = fixture();
    let ctx = &engine.runtime_context;
    let first = settings_provider(&root, ctx, &LocalProperty::new(10.0));
    let second = settings_provider(&root, ctx, &LocalProperty::new(20.0));
    let import = settings_import(&root, ctx);
    *import.sidecar_children.borrow_mut() = vec![first.clone(), second.clone()];
    root.children.set(vec![import.clone()]);
    root.sync_imported_settings(ctx);
    let plan = plan(vec![], None, None);
    let node = child(&root, ctx, template(&plan), HashMap::new());
    root.children.set(vec![import.clone(), node.clone()]);
    assert_eq!(values(&node).0, 20.0);
    let first_stack = root.imported_settings_layers.borrow()[0]
        .provider_stack
        .clone();
    let second_stack = root.imported_settings_layers.borrow()[1]
        .provider_stack
        .clone();
    import.attach_sidecar_children(vec![second, first], ctx, &import.parent_frame);
    ctx.drain_node_effects();
    assert_eq!(values(&node).0, 10.0);
    assert!(Rc::ptr_eq(
        &root.imported_settings_layers.borrow()[0].provider_stack,
        &second_stack
    ));
    assert!(Rc::ptr_eq(
        &root.imported_settings_layers.borrow()[1].provider_stack,
        &first_stack
    ));
    let replacement = settings_provider(&root, ctx, &LocalProperty::new(30.0));
    import.attach_sidecar_children(vec![replacement], ctx, &import.parent_frame);
    ctx.drain_node_effects();
    assert_eq!(values(&node).0, 30.0);
    import.attach_sidecar_children(vec![], ctx, &import.parent_frame);
    ctx.drain_node_effects();
    assert_eq!(values(&node).0, 7.0);
    assert!(root.imported_settings_layers.borrow().is_empty());
    root.recurse_unmount(ctx);
    ctx.drain_node_effects();
}

#[test]
fn fixed_import_ignores_admission_of_siblings_with_their_own_scope() {
    let (engine, root) = fixture();
    let ctx = &engine.runtime_context;
    let import = settings_import(&root, ctx);
    let palette = LocalProperty::new(12.0);
    let provider = settings_provider(&root, ctx, &palette);
    import.attach_sidecar_children(vec![provider.clone()], ctx, &import.parent_frame);
    root.children.set(vec![import.clone()]);
    ctx.drain_node_effects();
    let discoveries = root.settings_discoveries.get();
    let copies = provider.settings_layer_materializations.get();
    assert_eq!(copies, 1);
    let nested = child(
        &root,
        ctx,
        ComponentInstance::instantiate(args()),
        HashMap::new(),
    );
    root.children.set(vec![import.clone(), nested]);
    ctx.drain_node_effects();
    assert_eq!(root.settings_discoveries.get(), discoveries);

    let receiver = child(
        &root,
        ctx,
        template(&plan(vec![], None, None)),
        HashMap::new(),
    );
    receiver.recurse_mount(ctx);
    assert_eq!(
        MOUNTS.with(|seen| seen.borrow().last().copied()),
        Some((12.0, 19.0))
    );
    palette.set(24.0);
    assert_eq!(values(&receiver).0, 24.0);
    assert_eq!(provider.settings_layer_materializations.get(), copies);
    assert_eq!(root.settings_discoveries.get(), discoveries);
    root.recurse_unmount(ctx);
}

#[test]
fn import_discovery_keeps_transition_policy_reactive() {
    let (engine, root) = fixture();
    let ctx = &engine.runtime_context;
    let theme = LocalProperty::new(0.0);
    let policy = LocalProperty::new(None);
    let import = settings_import(&root, ctx);
    *import.import_settings_transition.borrow_mut() = Some(policy.clone());
    let provider = settings_provider(&root, ctx, &theme);
    *import.sidecar_children.borrow_mut() = vec![provider.clone()];
    root.children.set(vec![import.clone()]);
    root.sync_imported_settings(ctx);
    let node = child(
        &root,
        ctx,
        template(&plan(vec![], None, None)),
        HashMap::new(),
    );
    root.children.set(vec![import, node.clone()]);
    ctx.drain_node_effects();
    assert_eq!(values(&node).0, 0.0);

    policy.set(Some(SettingsTransitionConfig {
        duration: Duration::Milliseconds(100.into()),
        curve: "Linear",
    }));
    ctx.drain_node_effects();
    let copies = provider.settings_layer_materializations.get();
    assert_eq!(copies, 2);
    theme.set(10.0);
    ctx.drain_node_effects();
    ctx.globals().elapsed_millis.set(40);
    assert_eq!(values(&node).0, 4.0);

    policy.set(Some(SettingsTransitionConfig {
        duration: Duration::Milliseconds(200.into()),
        curve: "Linear",
    }));
    theme.set(20.0);
    ctx.drain_node_effects();
    ctx.globals().elapsed_millis.set(140);
    assert_eq!(values(&node).0, 12.0);
    assert_eq!(provider.settings_layer_materializations.get(), copies);

    policy.set(None);
    ctx.drain_node_effects();
    assert_eq!(values(&node).0, 20.0);
    assert_eq!(provider.settings_layer_materializations.get(), copies + 1);
    theme.set(30.0);
    ctx.drain_node_effects();
    assert_eq!(values(&node).0, 30.0);
    root.recurse_unmount(ctx);
    ctx.drain_node_effects();
}

fn animated_layer(
    root: &ExpandedNode,
    theme: &LocalProperty<f64>,
    settings: Vec<SettingElement>,
) -> RuntimeSettingsLayer {
    RuntimeSettingsLayer {
        provider_id: root.id,
        provider_type_id: TypeId::build_singleton("test::Theme", Some("Theme")),
        provider_stack: RuntimePropertiesStackFrame::new(HashMap::from([(
            "theme".into(),
            Variable::new_from_typed_property(theme.clone()),
        )])),
        settings: vec![SettingsBlockElement::SelectorBlock(
            pax_manifest::Token::new_without_location("Probe".into()),
            LiteralBlockDefinition::new(settings),
        )]
        .into(),
        transition: Some(LocalProperty::new(Some(SettingsTransitionConfig {
            duration: Duration::Milliseconds(100.into()),
            curve: "Linear",
        }))),
    }
}

// Models the ImportSettings primitive's sidecar provider without depending on
// pax-std (which itself depends on this crate).
struct ThemeImport {
    base: BaseInstance,
    settings: Vec<SettingElement>,
}
impl InstanceNode for ThemeImport {
    fn instantiate(mut args: InstantiationArgs) -> Rc<Self> {
        args.template_node_type_id = Some(TypeId::build_singleton(
            "test::ImportSettings",
            Some("ImportSettings"),
        ));
        Rc::new(Self {
            settings: vec![setting("value", expression("untouched"))],
            base: BaseInstance::new(
                args,
                InstanceFlags {
                    layer: Layer::DontCare,
                    invisible_to_slot: true,
                    invisible_to_raycasting: true,
                    is_component: false,
                    is_slot: false,
                },
            ),
        })
    }
    fn base(&self) -> &BaseInstance {
        &self.base
    }
    fn handle_mount(self: Rc<Self>, node: &Rc<ExpandedNode>, ctx: &Rc<RuntimeContext>) {
        *node.import_settings_transition.borrow_mut() =
            Some(LocalProperty::new(Some(SettingsTransitionConfig {
                duration: Duration::Milliseconds(100.into()),
                curve: "Linear",
            })));
        let mut provider_args = args();
        provider_args.template_node_type_id =
            Some(TypeId::build_singleton("test::Theme", Some("Theme")));
        provider_args.component_settings = Some(vec![SettingsBlockElement::SelectorBlock(
            pax_manifest::Token::new_without_location("Probe".into()),
            LiteralBlockDefinition::new(self.settings.clone()),
        )]);
        let provider = child(
            node,
            ctx,
            ComponentInstance::instantiate(provider_args),
            HashMap::new(),
        );
        node.attach_sidecar_children(vec![provider], ctx, &node.parent_frame);
    }
    fn resolve_debug(
        &self,
        f: &mut std::fmt::Formatter,
        _: Option<&ExpandedNode>,
    ) -> std::fmt::Result {
        f.write_str("ThemeImport")
    }
}

// Reference walk over settled children. It deliberately ignores template
// reachability and the cached projection. Never use it to drive admission.
fn full_import_order(owner: &ExpandedNode) -> Vec<ExpandedNodeIdentifier> {
    fn visit(
        node: &ExpandedNode,
        inside: bool,
        transitive: bool,
        ids: &mut Vec<ExpandedNodeIdentifier>,
    ) {
        if node.is_import_settings_node() {
            for provider in node.sidecar_children.borrow().iter() {
                visit(provider, true, true, ids);
            }
            return;
        }
        let instance = node.instance_node.borrow();
        let component = instance.base().flags().is_component;
        if component && !transitive {
            return;
        }
        if component
            && inside
            && instance
                .base()
                .component_settings
                .as_ref()
                .is_some_and(|s| !s.is_empty())
        {
            ids.push(node.id);
        }
        for child in node
            .children
            .get()
            .iter()
            .chain(node.sidecar_children.borrow().iter())
        {
            visit(child, inside && !component, transitive, ids);
        }
    }
    let mut ids = Vec::new();
    for child in owner
        .children
        .get()
        .iter()
        .chain(owner.sidecar_children.borrow().iter())
    {
        visit(child, false, false, &mut ids);
    }
    ids
}

fn assert_import_order(owner: &ExpandedNode) -> Vec<ExpandedNodeIdentifier> {
    let actual: Vec<_> = owner
        .imported_settings_layers
        .borrow()
        .iter()
        .map(|layer| layer.provider_id)
        .collect();
    assert_eq!(actual, full_import_order(owner));
    actual
}

#[test]
fn subtree_reload_can_add_the_first_import_to_an_empty_scope() {
    let (mut engine, _) = fixture();
    engine.unmount();
    let mut outer = args();
    let boundary = ComponentInstance::instantiate(args());
    outer.component_template = Some(RefCell::new(vec![boundary.clone()]));
    let root = engine.mount_root_component(ComponentInstance::instantiate(outer));
    let ctx = &engine.runtime_context;
    let node = root.children.get()[0].clone();
    assert_eq!(root.settings_discoveries.get(), 0);
    node.fully_recreate_with_new_data(ThemeImport::instantiate(args()), ctx);
    ctx.drain_node_effects();
    assert_eq!(assert_import_order(&root).len(), 1);
    node.fully_recreate_with_new_data(boundary, ctx);
    ctx.drain_node_effects();
    assert!(assert_import_order(&root).is_empty());
    engine.unmount();
}

#[test]
fn nested_provider_exports_cross_component_boundaries_only_inside_an_import() {
    let (engine, root) = fixture();
    let ctx = &engine.runtime_context;
    let source = LocalProperty::new(14.);
    let outer = settings_import(&root, ctx);
    let theme = settings_provider(&root, ctx, &source);
    let wrapper = child(
        &theme,
        ctx,
        ComponentInstance::instantiate(args()),
        HashMap::new(),
    );
    let nested = settings_import(&wrapper, ctx);
    let transitive = settings_provider(&wrapper, ctx, &source);
    nested.attach_sidecar_children(vec![transitive.clone()], ctx, &nested.parent_frame);
    wrapper.children.set(vec![nested]);
    theme.children.set(vec![wrapper]);
    outer.attach_sidecar_children(vec![theme.clone()], ctx, &outer.parent_frame);
    root.children.set(vec![outer.clone()]);
    ctx.drain_node_effects();
    assert_eq!(assert_import_order(&root), [theme.id, transitive.id]);
    outer.attach_sidecar_children(vec![], ctx, &outer.parent_frame);
    ctx.drain_node_effects();
    assert!(assert_import_order(&root).is_empty());
    root.recurse_unmount(ctx);
}

#[test]
fn startup_settles_an_import_free_branch_before_reporting_full_mount() {
    let (mut engine, _) = fixture();
    engine.unmount();
    engine.enable_resumable_startup();
    let mut inner = args();
    inner.component_template = Some(RefCell::new(vec![Leaf::instantiate(args())]));
    let mut branch = args();
    branch.children = Some(RefCell::new(vec![ComponentInstance::instantiate(inner)]));
    branch.properties_scope = PropertiesScopeInit::None;
    branch.prototypical_properties = PropertiesInit::ControlFlow {
        allocate: || ConditionalProperties::default().to_pax_any(),
        bind: Box::new(|_, node| {
            node.with_properties_unwrapped(|p: &mut ConditionalProperties| {
                p.boolean_expression.set(true)
            })
        }),
    };
    let mut outer = args();
    outer.component_template = Some(RefCell::new(vec![ConditionalInstance::instantiate(branch)]));
    let root = engine.mount_root_component(ComponentInstance::instantiate(outer));
    for _ in 0..1_000 {
        if !engine.startup_pending() {
            break;
        }
        if engine.accept_startup_measurements() {
            engine.resume_startup_after_presentation();
        }
        engine.service_startup(0., || 0.);
    }
    assert!(!engine.startup_pending());
    // Reading the branch here would itself expand it and conceal lost admission work.
    assert_eq!(MOUNTS.with(|seen| seen.borrow().clone()), [(7., 19.)]);
    assert_eq!(root.settings_discoveries.get(), 0);
    engine.unmount();
}

fn probe_with_mount(on_mount: fn(Rc<RefCell<PaxAny>>, &NodeContext, Option<PaxAny>)) -> Rc<Leaf> {
    let mut receiver = template(&plan(vec![], None, None));
    let mut registry = HandlerRegistry::default();
    registry.handlers.insert(
        "mount".into(),
        vec![Handler::new_component_handler(on_mount)],
    );
    Rc::get_mut(&mut receiver).unwrap().base.handler_registry =
        Some(Rc::new(RefCell::new(registry)));
    receiver
}

fn set_import_value(import: &ExpandedNode, value: f64) -> Rc<ExpandedNode> {
    import
        .import_settings_transition
        .borrow()
        .as_ref()
        .unwrap()
        .set(None);
    let provider = import.sidecar_children.borrow()[0].clone();
    provider.with_properties_unwrapped(|p: &mut Probe| p.untouched.set(value));
    provider
}

fn keyed_theme_imports(source: LocalProperty<PaxValue>) -> Rc<RepeatInstance> {
    let mut repeat = args();
    repeat.children = Some(RefCell::new(vec![ThemeImport::instantiate(args())]));
    repeat.properties_scope = PropertiesScopeInit::None;
    repeat.prototypical_properties = PropertiesInit::ControlFlow {
        allocate: || RepeatProperties::default().to_pax_any(),
        bind: Box::new(move |_, node| {
            node.with_properties_unwrapped(|p: &mut RepeatProperties| {
                p.source_expression = source.clone();
                p.iterator_elem_symbol.set(Some("item".into()));
                p.repeat_key_expression = Some(ExpressionInfo::new(
                    pax_language::parse_pax_expression("item").unwrap(),
                ));
            })
        }),
    };
    RepeatInstance::instantiate(repeat)
}

fn import_branch(
    visible: LocalProperty<bool>,
    children: Vec<Rc<dyn InstanceNode>>,
) -> Rc<dyn InstanceNode> {
    let mut branch = args();
    branch.children = Some(RefCell::new(children));
    branch.properties_scope = PropertiesScopeInit::None;
    branch.prototypical_properties = PropertiesInit::ControlFlow {
        allocate: || ConditionalProperties::default().to_pax_any(),
        bind: Box::new(move |_, node| {
            node.with_properties_unwrapped(|p: &mut ConditionalProperties| {
                p.boolean_expression = visible.clone()
            })
        }),
    };
    ConditionalInstance::instantiate(branch)
}

#[test]
fn adjacent_imports_apply_before_deferred_mount_handlers() {
    thread_local! {
        static HANDLED: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) };
    }
    fn on_mount(props: Rc<RefCell<PaxAny>>, _: &NodeContext, _: Option<PaxAny>) {
        let props = props.as_ref().borrow();
        let value = Probe::ref_from_pax_any(&props).unwrap().value.get();
        HANDLED.with(|v| v.borrow_mut().push(value));
    }
    fn branch() -> Rc<dyn InstanceNode> {
        import_branch(
            LocalProperty::new(true),
            vec![ThemeImport::instantiate(args()), probe_with_mount(on_mount)],
        )
    }
    let (mut engine, _) = fixture();
    engine.unmount();
    engine.enable_resumable_startup();
    let mut outer = args();
    outer.component_template = Some(RefCell::new(vec![branch(), branch()]));
    let root = engine.mount_root_component(ComponentInstance::instantiate(outer));
    let ctx = engine.runtime_context.clone();
    ctx.drain_node_effects();
    for _ in 0..2 {
        assert_eq!(engine.service_startup(0., || 0.).mounted, 1);
    }
    // Both lazy branches get a turn before either receiver. Mounting the
    // second import can pull discovery while its child list is still empty.
    let branches = root.children.get();
    let mut providers = Vec::new();
    let mut receivers = Vec::new();
    for (branch, value) in branches.iter().zip([23., 27.]) {
        let children = branch.children.get();
        providers.push(set_import_value(&children[0], value));
        receivers.push(children[1].clone());
    }
    for _ in 0..2 {
        assert_eq!(engine.service_startup(0., || 0.).mounted, 1);
    }
    let ids = providers.iter().map(|p| p.id).collect::<Vec<_>>();
    assert_eq!(HANDLED.with(|v| v.borrow().clone()), [27., 27.]);
    assert_eq!(assert_import_order(&root), ids);
    assert_eq!(
        MOUNTS.with(|seen| seen.borrow().clone()),
        [(27., 19.), (27., 19.)]
    );
    ctx.drain_node_effects();
    providers[1].with_properties_unwrapped(|p: &mut Probe| p.untouched.set(31.));
    ctx.drain_node_effects();
    for receiver in receivers {
        assert_eq!(values(&receiver).0, 31.);
    }
    engine.unmount();
}

#[test]
fn a_reselected_slot_updates_the_receiving_scope_before_the_next_mount() {
    let (mut engine, _) = fixture();
    engine.unmount();
    engine.enable_resumable_startup();

    let mut slot = args();
    slot.properties_scope = PropertiesScopeInit::None;
    slot.prototypical_properties = PropertiesInit::Factory(Box::new(|_, node| {
        node.is_none()
            .then(|| Rc::new(RefCell::new(crate::slot::Slot::default().to_pax_any())))
    }));
    let mut receiver = args();
    receiver.children = Some(RefCell::new(vec![Leaf::instantiate(args())]));
    receiver.component_template = Some(RefCell::new(vec![
        SlotInstance::instantiate(slot),
        template(&plan(vec![], None, None)),
    ]));
    let mut outer = args();
    outer.component_template = Some(RefCell::new(vec![ComponentInstance::instantiate(receiver)]));
    let root = engine.mount_root_component(ComponentInstance::instantiate(outer));
    let ctx = engine.runtime_context.clone();
    let receiver = root.children.get()[0].clone();
    ctx.drain_node_effects();
    assert_eq!(engine.service_startup(0., || 0.).mounted, 1);
    ctx.drain_node_effects();
    assert_eq!(engine.service_startup(0., || 0.).mounted, 1);

    // The same projected node can retain a revision after the receiving
    // component has stopped observing it.
    let slot = receiver.children.get()[0].clone();
    let index = slot.with_properties_unwrapped(|p: &mut crate::slot::Slot| p.index.clone());
    let projected = slot.children.get()[0].clone();
    ctx.drain_node_effects();
    index.set(1.into());
    assert!(slot.children.get().is_empty());
    ctx.drain_node_effects();
    index.set(0.into());
    assert!(Rc::ptr_eq(&projected, &slot.children.get()[0]));
    assert_eq!(engine.service_startup(0., || 0.).mounted, 1);
    assert_eq!(projected.attached.get(), 1);
    assert_eq!(receiver.children.get()[1].attached.get(), 0);

    // Model a custom primitive synthesizing an import in its mount step.
    let children = projected.generate_children(
        [(
            ThemeImport::instantiate(args()) as Rc<dyn InstanceNode>,
            projected.stack.clone(),
        )],
        &ctx,
        &projected.parent_frame,
        true,
    );
    children[0]
        .import_settings_transition
        .borrow()
        .as_ref()
        .unwrap()
        .set(None);
    projected.children.set(children);
    assert_eq!(engine.service_startup(0., || 0.).mounted, 1);
    assert_eq!(
        MOUNTS.with(|seen| seen.borrow().clone()),
        [(7., 19.), (19., 19.)]
    );
    assert_eq!(assert_import_order(&receiver).len(), 1);
    assert_eq!(root.settings_discoveries.get(), 0);
    engine.unmount();
}

#[test]
fn deferred_mount_sees_reordered_imports_before_effects_drain() {
    thread_local! {
        static ITEMS: RefCell<Option<LocalProperty<PaxValue>>> = const { RefCell::new(None) };
    }
    fn keys(a: &str, b: &str) -> PaxValue {
        PaxValue::Vec(vec![PaxValue::String(a.into()), PaxValue::String(b.into())])
    }
    fn reverse_themes(_: Rc<RefCell<PaxAny>>, _: &NodeContext, _: Option<PaxAny>) {
        if let Some(items) = ITEMS.with(|next| next.borrow_mut().take()) {
            items.set(keys("b", "a"));
        }
    }
    let (mut engine, _) = fixture();
    engine.unmount();
    engine.enable_resumable_startup();
    let items = LocalProperty::new(keys("a", "b"));
    let receiver = probe_with_mount(reverse_themes);
    let mut outer = args();
    outer.component_template = Some(RefCell::new(vec![
        keyed_theme_imports(items.clone()),
        receiver.clone(),
        receiver,
    ]));
    let root = engine.mount_root_component(ComponentInstance::instantiate(outer));
    let ctx = engine.runtime_context.clone();
    ctx.drain_node_effects();
    assert_eq!(engine.service_startup(0., || 0.).mounted, 1);
    let siblings = root.children.get();
    let imports = siblings[0].children.get();
    assert_eq!(imports.len(), 2);
    for (import, value) in imports.iter().zip([23., 27.]) {
        set_import_value(import, value);
    }
    ctx.drain_node_effects();
    let order = assert_import_order(&root);
    assert_eq!(order.len(), 2);

    ITEMS.with(|next| *next.borrow_mut() = Some(items));
    assert_eq!(engine.service_startup(0., || 0.).mounted, 1);
    assert_eq!(MOUNTS.with(|seen| seen.borrow().clone()), [(27., 19.)]);
    // A structural read reconciles the repeat between startup slices.
    // Both provider nodes survive. No effect drain precedes the next mount.
    let reordered = siblings[0].children.get();
    assert!(Rc::ptr_eq(&reordered[0], &imports[1]));
    assert!(Rc::ptr_eq(&reordered[1], &imports[0]));
    assert_eq!(siblings[2].attached.get(), 0);
    assert_eq!(engine.service_startup(0., || 0.).mounted, 1);
    let at_mount = MOUNTS.with(|seen| seen.borrow().clone());
    ctx.drain_node_effects();
    assert_eq!(assert_import_order(&root), [order[1], order[0]]);
    assert_eq!(values(&siblings[2]).0, 23.);
    assert_eq!(at_mount, [(27., 19.), (23., 19.)]);
    engine.unmount();
}

#[test]
fn a_deferred_mount_reads_the_new_sibling_target_through_base() {
    use pax_manifest::defaults::PropertyDefault;

    let (mut engine, _) = fixture();
    engine.unmount();
    engine.enable_resumable_startup();
    let mut import = ThemeImport::instantiate(args());
    Rc::get_mut(&mut import).unwrap().settings = vec![
        setting("untouched", expression("untouched")),
        setting("value", expression("@base + 1")),
    ];
    let mut receiver = plan(vec![], None, None);
    Rc::get_mut(&mut receiver).unwrap().defaults = vec![
        PropertyDefault {
            name: "untouched".into(),
            value: literal(1.),
        },
        PropertyDefault {
            name: "value".into(),
            value: expression("self.untouched * 0.5"),
        },
    ];
    let mut outer = args();
    outer.component_template = Some(RefCell::new(vec![import, template(&receiver)]));
    let root = engine.mount_root_component(ComponentInstance::instantiate(outer));
    let ctx = engine.runtime_context.clone();
    ctx.drain_node_effects();
    let siblings = root.children.get();
    let pending = &siblings[1];
    assert_eq!(pending.attached.get(), 0);
    assert_eq!(values(pending), (10.5, 19.));

    ctx.globals().elapsed_frames.set(1);
    let provider = siblings[0].sidecar_children.borrow()[0].clone();
    provider.with_properties_unwrapped(|p: &mut Probe| p.untouched.set(4.));
    ctx.drain_node_effects();
    assert_eq!(values(pending), (10.5, 19.));
    assert_eq!(engine.service_startup(0., || 0.).mounted, 1);
    assert_eq!(MOUNTS.with(|m| m.borrow().clone()), [(3., 4.)]);
    ctx.drain_node_effects();
    ctx.globals().elapsed_millis.set(50);
    assert_eq!(values(pending), (3., 4.));
    engine.unmount();
}

#[test]
fn a_deferred_receiver_starts_at_its_target_while_a_mounted_sibling_eases() {
    let (mut engine, _) = fixture();
    engine.unmount();
    engine.enable_resumable_startup();
    let mut outer = args();
    let receiver = template(&plan(vec![], None, None));
    outer.component_template = Some(RefCell::new(vec![
        ThemeImport::instantiate(args()),
        receiver.clone(),
        receiver,
    ]));
    let root = engine.mount_root_component(ComponentInstance::instantiate(outer));
    let ctx = engine.runtime_context.clone();
    ctx.drain_node_effects();
    let siblings = root.children.get();
    // The import mounts with its owner. Mount just the first receiver.
    assert_eq!(siblings[0].attached.get(), 1);
    assert_eq!(siblings[1].attached.get(), 0);
    assert_eq!(engine.service_startup(0., || 0.).mounted, 1);
    ctx.drain_node_effects();
    assert_eq!(siblings[1].attached.get(), 1);
    assert_eq!(siblings[2].attached.get(), 0);
    assert_eq!(values(&siblings[1]).0, 19.);
    let provider = siblings[0].sidecar_children.borrow()[0].clone();
    let set = |value| provider.with_properties_unwrapped(|p: &mut Probe| p.untouched.set(value));
    ctx.globals().elapsed_frames.set(1);
    set(39.);
    ctx.drain_node_effects();
    ctx.globals().elapsed_millis.set(50);
    assert_eq!(values(&siblings[1]).0, 29.);
    assert_eq!(engine.service_startup(0., || 0.).mounted, 1);
    assert_eq!(
        MOUNTS.with(|m| m.borrow().clone()),
        [(19., 19.), (39., 19.)]
    );
    assert_eq!(values(&siblings[1]).0, 29.);
    assert_eq!(values(&siblings[2]).0, 39.);
    ctx.globals().elapsed_millis.set(100);
    assert_eq!(values(&siblings[1]).0, 39.);
    ctx.globals().elapsed_frames.set(2);
    set(49.);
    ctx.drain_node_effects();
    ctx.globals().elapsed_millis.set(150);
    assert_eq!(values(&siblings[1]).0, 44.);
    assert_eq!(values(&siblings[2]).0, 44.);
    engine.unmount();
}

#[test]
fn deferred_mount_after_exit_cleanup_observes_the_reselected_import() {
    let (mut engine, _) = fixture();
    engine.unmount();
    engine.enable_resumable_startup();
    let enabled = LocalProperty::new(true);
    let mut theme = args();
    theme.transition_config.has_exit = true;
    theme.transition_config.exit_frame_count = 10;
    theme.transition_config.timeout_ms = 5000;
    let mut outer = args();
    outer.component_template = Some(RefCell::new(vec![
        import_branch(enabled.clone(), vec![ThemeImport::instantiate(theme)]),
        template(&plan(vec![], None, None)),
    ]));
    let root = engine.mount_root_component(ComponentInstance::instantiate(outer));
    let ctx = engine.runtime_context.clone();
    ctx.drain_node_effects();
    assert_eq!(engine.service_startup(0., || 0.).mounted, 1);
    let siblings = root.children.get();
    let branch = &siblings[0];
    let old = branch.children.get()[0].clone();
    set_import_value(&old, 23.);
    ctx.drain_node_effects();
    assert_eq!(assert_import_order(&root).len(), 1);
    enabled.set(false);
    ctx.drain_node_effects();
    assert!(branch.active_children.borrow().is_empty());
    assert_eq!(branch.exiting_children.borrow().len(), 1);

    // The old exit completes after a new choice is pending, before its
    // evaluator runs. Cleanup must leave the new choice observable.
    ctx.globals().elapsed_frames.set(10);
    enabled.set(true);
    branch.exit_cleanup_listener.get();
    assert!(branch.exiting_children.borrow().is_empty());
    assert_eq!(old.attached.get(), 0);
    assert_eq!(siblings[1].attached.get(), 0);
    assert_eq!(engine.service_startup(0., || 0.).mounted, 1);

    // Inspect installed children only. A reactive read here could itself
    // reconcile the pending choice and mask the error.
    let active = branch.active_children.borrow().clone();
    assert_eq!(active.len(), 1);
    assert_ne!(active[0].id, old.id);
    let new_provider = active[0].sidecar_children.borrow()[0].id;
    let at_mount: Vec<_> = root
        .imported_settings_layers
        .borrow()
        .iter()
        .map(|layer| layer.provider_id)
        .collect();
    assert_eq!(MOUNTS.with(|m| m.borrow().clone()), [(19., 19.)]);
    ctx.drain_node_effects();
    assert_eq!(assert_import_order(&root), [new_provider]);
    assert_eq!(at_mount, [new_provider]);
    engine.unmount();
}

#[test]
fn conditional_keyed_imports_reuse_layers_in_active_order() {
    let (mut engine, _) = fixture();
    engine.unmount();
    let keys = |values: &[&str]| {
        PaxValue::Vec(
            values
                .iter()
                .map(|value| PaxValue::String(value.to_string()))
                .collect(),
        )
    };
    let items = LocalProperty::new(keys(&["a", "b"]));
    let enabled = LocalProperty::new(true);
    let mut outer = args();
    outer.component_template = Some(RefCell::new(vec![
        ThemeImport::instantiate(args()),
        import_branch(enabled.clone(), vec![keyed_theme_imports(items.clone())]),
    ]));
    let root = engine.mount_root_component(ComponentInstance::instantiate(outer));
    let ctx = &engine.runtime_context;
    ctx.drain_node_effects();
    let layers = root.imported_settings_layers.borrow().clone();
    assert_eq!(layers.len(), 3);
    items.set(keys(&["b", "a"]));
    ctx.drain_node_effects();
    let order = || assert_import_order(&root);
    assert_eq!(
        order(),
        [
            layers[0].provider_id,
            layers[2].provider_id,
            layers[1].provider_id
        ]
    );
    enabled.set(false);
    ctx.drain_node_effects();
    assert_eq!(order(), [layers[0].provider_id]);
    enabled.set(true);
    ctx.drain_node_effects();
    assert_eq!(order().len(), 3);
    assert!(Rc::ptr_eq(
        &layers[0].provider_stack,
        &root.imported_settings_layers.borrow()[0].provider_stack
    ));
    engine.unmount();
}

#[test]
fn late_mounted_components_resolve_their_theme_before_the_first_presentation() {
    use crate::constants::{PRE_RENDER_HANDLERS, TICK_HANDLERS};

    fn open_detail(properties: Rc<RefCell<PaxAny>>, _: &NodeContext, _: Option<PaxAny>) {
        Probe::ref_from_pax_any(&properties.as_ref().borrow())
            .unwrap()
            .value
            .set(1.0);
    }

    for resumable in [false, true] {
        for phase in [TICK_HANDLERS, PRE_RENDER_HANDLERS, "frame", "millis"] {
            let clock = Rc::new(Cell::new(0_u128));
            let clock_read = clock.clone();
            let mut engine = crate::test_support::empty_engine(
                (320.0, 240.0),
                Platform::Web,
                OS::Mac,
                Box::new(move || clock_read.get()),
                Default::default(),
            );
            if resumable {
                engine.enable_resumable_startup();
            }
            let mut root_args = args();
            let mut registry = HandlerRegistry::default();
            registry
                .handlers
                .insert(phase.into(), vec![Handler::new_inline_handler(open_detail)]);
            root_args.handler_registry = Some(Rc::new(RefCell::new(registry)));
            let root = engine.mount_root_component(ComponentInstance::instantiate(root_args));
            let context = engine.runtime_context.clone();
            let open = match phase {
                "frame" => {
                    let frames = context.globals().elapsed_frames;
                    let dependencies = [frames.untyped()];
                    LocalProperty::computed(
                        move || if frames.get() > 0 { 1.0 } else { 0.0 },
                        &dependencies,
                    )
                }
                "millis" => {
                    let millis = context.globals().elapsed_millis;
                    let dependencies = [millis.untyped()];
                    LocalProperty::computed(
                        move || if millis.get() > 0 { 1.0 } else { 0.0 },
                        &dependencies,
                    )
                }
                _ => root.with_properties_unwrapped(|p: &mut Probe| p.value.clone()),
            };
            let detail = Rc::new(RefCell::new(None));
            let effect = {
                let root = Rc::downgrade(&root);
                let weak_context = Rc::downgrade(&context);
                let detail = detail.clone();
                let dependencies = [open.untyped()];
                context.register_node_effect(root.upgrade().unwrap().id, &dependencies, move || {
                    if open.get() != 1.0 || detail.as_ref().borrow().is_some() {
                        return;
                    }
                    let (Some(root), Some(context)) = (root.upgrade(), weak_context.upgrade())
                    else {
                        return;
                    };
                    let mut detail_args = args();
                    detail_args.component_template = Some(RefCell::new(vec![
                        ThemeImport::instantiate(args()) as Rc<dyn InstanceNode>,
                        template(&plan(vec![], None, None)),
                    ]));
                    let nodes = root.generate_children(
                        [(
                            ComponentInstance::instantiate(detail_args) as Rc<dyn InstanceNode>,
                            context.globals().stack_frame(),
                        )],
                        &context,
                        &root.parent_frame,
                        true,
                    );
                    *detail.as_ref().borrow_mut() = Some(Rc::downgrade(&nodes[0]));
                    root.children.set(nodes);
                })
            };
            clock.set(10);
            if resumable {
                for _ in 0..10000 {
                    if !engine.startup_pending() {
                        break;
                    }
                    engine.service_startup(0., || 0.);
                }
                assert!(!engine.startup_pending());
            } else {
                engine.tick();
            }
            let detail = detail
                .as_ref()
                .borrow()
                .as_ref()
                .and_then(std::rc::Weak::upgrade)
                .expect("late handler mounted detail");
            let children = detail.children.get();
            let receiver = &children[1];
            assert_eq!(values(receiver).0, 19.0, "first presentation after {phase}");
            engine.tick();
            assert_eq!(
                values(receiver).0,
                19.0,
                "no default-to-theme fade after {phase}"
            );

            // A later provider update must retain the ordinary animated behavior.
            children[0].sidecar_children.borrow()[0]
                .with_properties_unwrapped(|p: &mut Probe| p.untouched.set(27.0));
            context.drain_node_effects();
            assert_eq!(values(receiver).0, 19.0);
            context.globals().elapsed_millis.set(60);
            assert_eq!(
                values(receiver).0,
                23.0,
                "theme changes still animate after {phase}"
            );
            drop(effect);
            engine.unmount();
        }
    }
}

#[test]
fn imported_motion_survives_rebinding_and_removal_for_common_and_component_properties() {
    let (engine, root) = fixture();
    let context = &engine.runtime_context;
    let theme = LocalProperty::new(0.0);
    root.imported_settings_layers
        .borrow_mut()
        .push(animated_layer(
            &root,
            &theme,
            vec![
                setting("value", expression("theme")),
                setting("x", expression("(theme)px")),
            ],
        ));
    let plan = plan(vec![], None, None);
    let before = DEFAULTS.with(Cell::get);
    let node = child(&root, context, template(&plan), HashMap::new());
    assert_eq!(values(&node).0, 0.0);
    assert_eq!(DEFAULTS.with(Cell::get), before + 1, "only the receiver");
    let common = node.common_properties.borrow().clone();
    let x = common.as_ref().borrow().x.clone();
    let value_id = node.with_properties_unwrapped(|p: &mut Probe| p.value.untyped().get_id());
    theme.set(10.0);
    context.drain_node_effects();
    context.globals().elapsed_millis.set(40);
    theme.set(20.0);
    node.instance_node.borrow().base().bind_properties(&node);
    context.drain_node_effects();
    assert_eq!(values(&node).0, 4.0);
    assert_eq!(x.get().unwrap().get_pixels(100.0), 4.0);
    assert_eq!(
        value_id,
        node.with_properties_unwrapped(|p: &mut Probe| p.value.untyped().get_id())
    );
    context.globals().elapsed_millis.set(90);
    assert_eq!(values(&node).0, 12.0);
    assert_eq!(x.get().unwrap().get_pixels(100.0), 12.0);
    assert_eq!(
        DEFAULTS.with(Cell::get),
        before + 1,
        "retarget without defaults"
    );
    root.imported_settings_layers.borrow_mut().clear();
    node.reset_removed_runtime_properties.set(true);
    node.instance_node.borrow().base().bind_properties(&node);
    context.drain_node_effects();
    context.globals().elapsed_millis.set(140);
    assert_eq!(values(&node).0, 9.5); // Probe's default is 7.
    assert_eq!(x.get().unwrap().get_pixels(100.0), 6.0); // Unset x resolves to zero.
    context.globals().elapsed_millis.set(190);
    assert_eq!(values(&node).0, 7.0);
    assert_eq!(DEFAULTS.with(Cell::get), before + 2, "restore the default");
    assert!(x.get().is_none());
}

#[test]
fn explicit_settings_win_without_allocating_motion_and_animated_nodes_release_state() {
    let (engine, root) = fixture();
    let context = &engine.runtime_context;
    let theme = LocalProperty::new(10.0);
    root.imported_settings_layers
        .borrow_mut()
        .push(animated_layer(
            &root,
            &theme,
            vec![setting("value", expression("theme"))],
        ));
    let explicit = plan(vec![setting("value", literal(42.0))], None, None);
    let node = child(&root, context, template(&explicit), HashMap::new());
    assert_eq!(values(&node).0, 42.0);
    assert!(node.settings_motion.as_ref().borrow().is_empty());
    drop(node);
    context.drain_node_effects();
    let initial = pax_runtime_api::properties::property_table_total_properties_count();
    let animated = plan(vec![], None, None);
    for _ in 0..8 {
        let node = child(&root, context, template(&animated), HashMap::new());
        theme.update(|value| *value += 1.0);
        context.drain_node_effects();
        assert!(!node.settings_motion.as_ref().borrow().is_empty());
        drop(node);
        context.drain_node_effects();
    }
    assert_eq!(
        pax_runtime_api::properties::property_table_total_properties_count(),
        initial
    );
}
impl DefinitionToInstanceTraverser for Traverser {
    #[cfg(feature = "designtime")]
    fn get_designtime_manager(
        &self,
        _: String,
    ) -> Option<Rc<RefCell<pax_designtime::DesigntimeManager>>> {
        Some(Rc::new(RefCell::new(
            pax_designtime::DesigntimeManager::new_offline(self.0.borrow().clone()),
        )))
    }
    fn new(manifest: pax_manifest::PaxManifest) -> Self {
        Self(RefCell::new(manifest), TemplatePlans::default())
    }
    fn template_plans(&self) -> Option<&TemplatePlans> {
        Some(&self.1)
    }
    fn get_manifest(&self) -> std::cell::Ref<'_, pax_manifest::PaxManifest> {
        self.0.borrow()
    }
    fn get_component_descriptor(&self, _: &TypeId) -> Option<&'static ErasedComponentDescriptor> {
        Some(&ERASED)
    }
}

#[test]
fn root_exit_opacity_binds_and_reaches_children_in_rich_and_binary_manifests() {
    use pax_manifest::{
        ComponentDefinition, ComponentTemplate, PaxManifest, TimelineSelectorBlockDefinition, Token,
    };
    let token = |value: &str| Token::new_without_location(value.into());
    let root_type = TypeId::build_singleton("test::Root", Some("Root"));
    let leaf_type = TypeId::build_singleton("test::Probe", Some("Probe"));
    let mut template = ComponentTemplate::new(root_type.clone(), None);
    template.add_root_node_back(TemplateNodeDefinition {
        type_id: leaf_type.clone(),
        ..Default::default()
    });
    let component = |type_id, template, is_main_component| ComponentDefinition {
        has_root_initializer: false,
        defaults: Vec::new(),
        default_source: None,
        document: None,
        type_id,
        template,
        is_main_component,
        is_primitive: false,
        is_struct_only_component: false,
        module_path: "test".into(),
        primitive_instance_import_path: None,
        settings: None,
        camera: None,
        timelines: vec![],
        route_branch: None,
    };
    let mut root = component(root_type.clone(), Some(template), true);
    root.settings = Some(vec![SettingsBlockElement::Transition(
        token("out"),
        token("fade"),
    )]);
    root.timelines = vec![TimelineDefinition {
        name: Some(token("fade")),
        duration: Some(expression("250ms")),
        elements: vec![TimelineBlockElement::SelectorBlock(
            token("self"),
            TimelineSelectorBlockDefinition {
                elements: vec![TimelineSelectorElement::Track(
                    token("opacity"),
                    TimelineTrackDefinition {
                        elements: vec![
                            TimelineTrackElement::Keyframe(TimelineKeyframe {
                                marker: TimelineMarker::Percent(0.0),
                                value: literal(1.0),
                                easing: Some(token("Linear")),
                            }),
                            TimelineTrackElement::Keyframe(TimelineKeyframe {
                                marker: TimelineMarker::Percent(100.0),
                                value: literal(0.0),
                                easing: None,
                            }),
                        ],
                        ..Default::default()
                    },
                )],
            },
        )],
        ..Default::default()
    }];
    root.defaults.push(pax_manifest::defaults::PropertyDefault {
        name: "value".into(),
        value: literal(23.0),
    });
    root.has_root_initializer = true;
    let mut leaf = component(leaf_type.clone(), None, false);
    leaf.defaults.push(pax_manifest::defaults::PropertyDefault {
        name: "value".into(),
        value: literal(17.0),
    });
    leaf.has_root_initializer = true;
    let rich = PaxManifest {
        components: BTreeMap::from([(root_type.clone(), root), (leaf_type, leaf)]),
        main_component_type_id: root_type,
        type_table: HashMap::new(),
        assets_dirs: vec![],
        engine_import_path: "pax_engine".into(),
    };
    let binary =
        pax_manifest::binary::from_slice(&pax_manifest::binary::to_vec(&rich).unwrap()).unwrap();
    for manifest in [rich, binary] {
        for supplied_properties in [false, true] {
            let (mut engine, _) = fixture();
            let traverser = Traverser::new(manifest.clone());
            let instance = if supplied_properties {
                traverser.get_main_component_with_properties(
                    "root",
                    Rc::new(RefCell::new(Probe::default().to_pax_any())),
                )
            } else {
                traverser.get_main_component("root")
            };
            let root = engine.mount_root_component(instance);
            let leaf = root.children.get()[0].clone();
            assert_eq!(
                values(&root).0,
                if supplied_properties { 7.0 } else { 23.0 }
            );
            assert_eq!(
                values(&leaf).0,
                17.0,
                "nested runnable uses its declaration"
            );
            assert_eq!(leaf.computed_opacity.get(), 1.0);
            // A slow application frame can hold up the host between the loader's
            // last tick and its exit request. None of that time belongs to the fade.
            let now = Rc::new(std::cell::Cell::new(100_u128));
            engine.runtime_context.edit_globals(|g| {
                let now = now.clone();
                g.get_elapsed_millis = Rc::new(move || now.get());
            });
            engine.tick();
            let frames = engine.runtime_context.globals().elapsed_frames;
            let before = frames.get();
            now.set(459);
            engine.begin_presentation_exit();
            assert_eq!(frames.get(), before);
            assert!(!engine.presentation_exit_complete());
            for (millis, opacity) in [(0, 1.0), (16, 0.936), (125, 0.5), (249, 0.004), (250, 0.0)] {
                now.set(459 + millis);
                engine.tick();
                assert!(
                    (root.computed_opacity.get() - opacity).abs() < 1e-6,
                    "root at {millis}ms"
                );
                assert!(
                    (leaf.computed_opacity.get() - opacity).abs() < 1e-6,
                    "child at {millis}ms"
                );
                assert_eq!(engine.presentation_exit_complete(), millis == 250);
            }
        }
    }
}

#[test]
fn component_defaults_capture_caller_handles_and_reveal_the_next_layer() {
    use pax_manifest::defaults::PropertyDefault;
    let (engine, root) = fixture();
    let source = LocalProperty::new(0.8);
    let bind = setting(
        "untouched",
        ValueDefinition::DoubleBinding(PaxIdentifier::new("source")),
    );
    let mount = |coefficient, caller: Option<ValueDefinition>| {
        let mut settings = vec![bind.clone()];
        if let Some(value) = caller {
            settings.push(setting("value", value));
        }
        let mut plan = plan(settings, None, None);
        Rc::get_mut(&mut plan).unwrap().defaults = vec![
            PropertyDefault {
                name: "untouched".into(),
                value: literal(1.0),
            },
            PropertyDefault {
                name: "value".into(),
                value: expression(&format!("self.untouched * {coefficient}")),
            },
        ];
        child(
            &root,
            &engine.runtime_context,
            template(&plan),
            HashMap::from([(
                "source".into(),
                Variable::new_from_typed_property(source.clone()),
            )]),
        )
    };
    let inherited = mount(0.65, None);
    let explicit = mount(0.65, Some(literal(0.9)));
    assert_eq!(values(&inherited), (0.52, 0.8));
    assert_eq!(values(&explicit), (0.9, 0.8));
    drop((inherited, explicit));
    let inherited = mount(0.5, None);
    let explicit = mount(0.5, Some(literal(0.9)));
    let layered = mount(0.5, Some(expression("@base + 1")));
    assert_eq!(values(&inherited), (0.4, 0.8));
    assert_eq!(values(&layered), (1.4, 0.8));
    source.set(0.6);
    assert_eq!(values(&inherited), (0.3, 0.6));
    assert_eq!(values(&explicit), (0.9, 0.6));
    assert_eq!(values(&layered), (1.3, 0.6));
    assert_eq!(values(&mount(0.5, None)).0, 0.3);
}

#[cfg(feature = "designtime")]
#[test]
fn retained_root_applies_only_changed_defaults_and_restores_the_original_rust_evaluator() {
    use pax_manifest::defaults::PropertyDefault;
    let (mut engine, _) = fixture();
    let input = LocalProperty::new(4.0);
    let input_copy = input.clone();
    let rust_value = LocalProperty::computed(move || input_copy.get() * 2.0, &[input.untyped()]);
    let rust_slot = rust_value.untyped().get_id();
    let props = Rc::new(RefCell::new(
        Probe {
            value: rust_value,
            ..Default::default()
        }
        .to_pax_any(),
    ));
    let root_args = |value: Option<f64>, previous: Option<&PropertiesInit>| {
        let mut args = args();
        if let Some(value) = value {
            let mut plan = plan(vec![], None, None);
            Rc::get_mut(&mut plan).unwrap().defaults = vec![PropertyDefault {
                name: "value".into(),
                value: literal(value),
            }];
            args.prototypical_properties = PropertiesInit::Template {
                descriptor: &ERASED,
                plan,
            };
        }
        args.prototypical_properties = args
            .prototypical_properties
            .adopt_for_mount(props.clone(), previous);
        ComponentInstance::instantiate(args)
    };
    let instance = root_args(Some(3.0), None);
    let root = engine.mount_root_component(instance.clone());
    assert_eq!(values(&root).0, 3.0);
    root.with_properties_unwrapped(|p: &mut Probe| p.value.set(42.0));
    let next = root_args(
        Some(3.0),
        Some(&instance.base().instance_prototypical_properties),
    );
    let root = engine.mount_root_component(next.clone());
    assert_eq!(values(&root).0, 42.0);
    let changed = root_args(
        Some(5.0),
        Some(&next.base().instance_prototypical_properties),
    );
    let root = engine.mount_root_component(changed.clone());
    assert_eq!(values(&root).0, 5.0);
    let reset = root_args(None, Some(&changed.base().instance_prototypical_properties));
    let root = engine.mount_root_component(reset);
    assert_eq!(values(&root).0, 8.0);
    input.set(6.0);
    assert_eq!(values(&root).0, 12.0);
    assert_eq!(
        root.with_properties_unwrapped(|p: &mut Probe| p.value.untyped().get_id()),
        rust_slot
    );
}

#[test]
fn rich_json_and_binary_manifests_build_the_same_shared_node_local_plan() {
    use pax_manifest::{
        ComponentDefinition, ComponentTemplate, PaxManifest, SettingsConditionalBlock,
        SettingsConditionalBranch, Token,
    };
    let root_type = TypeId::build_singleton("test::Root", Some("Root"));
    let leaf_plan = plan(
        vec![
            setting("value", literal(42.0)),
            setting("width", expression("80px")),
        ],
        None,
        None,
    );
    let leaf_type = leaf_plan.node.type_id.clone();
    let mut template = ComponentTemplate::new(root_type.clone(), None);
    let leaf_id = template.add_root_node_back(leaf_plan.node.clone());
    let branch = template.add_root_node_back(TemplateNodeDefinition {
        type_id: TypeId::build_if(),
        control_flow_settings: Some(pax_manifest::ControlFlowSettingsDefinition {
            condition_expression: Some(ExpressionInfo::new(
                pax_language::parse_pax_expression("true").unwrap(),
            )),
            ..Default::default()
        }),
        ..Default::default()
    });
    template.add_child_back(branch.get_template_node_id(), leaf_plan.node.clone());
    let component = |type_id, template, is_main_component| ComponentDefinition {
        has_root_initializer: false,
        defaults: Vec::new(),
        default_source: None,
        document: None,
        type_id,
        template,
        is_main_component,
        is_primitive: false,
        is_struct_only_component: false,
        module_path: "test".into(),
        primitive_instance_import_path: None,
        settings: None,
        timelines: vec![],
        camera: None,
        route_branch: None,
    };
    let mut rich = PaxManifest {
        components: BTreeMap::from([
            (
                root_type.clone(),
                component(root_type.clone(), Some(template), true),
            ),
            (leaf_type.clone(), component(leaf_type, None, false)),
        ]),
        main_component_type_id: root_type.clone(),
        type_table: HashMap::new(),
        assets_dirs: vec![],
        engine_import_path: "pax_engine".into(),
    };
    let height_selector = |height| {
        SettingsBlockElement::SelectorBlock(
            Token::new_without_location("Probe".into()),
            LiteralBlockDefinition::new(vec![setting("height", expression(height))]),
        )
    };
    let ValueDefinition::Expression(enabled) = expression("enabled") else {
        unreachable!()
    };
    rich.components.get_mut(&root_type).unwrap().settings =
        Some(vec![SettingsBlockElement::Conditional(
            SettingsConditionalBlock {
                branches: vec![
                    SettingsConditionalBranch {
                        condition_expression: Some(enabled),
                        elements: vec![height_selector("50px")],
                    },
                    SettingsConditionalBranch {
                        condition_expression: None,
                        elements: vec![height_selector("70px")],
                    },
                ],
            },
        )]);
    let other = TypeId::build_singleton("test::Other", Some("Other"));
    let mut other_template = ComponentTemplate::new(other.clone(), None);
    other_template.add_root_node_back(leaf_plan.node.clone());
    let mut variant = component(other.clone(), Some(other_template), false);
    variant.settings = Some(vec![height_selector("31px")]);
    rich.components.insert(other.clone(), variant);
    // Designtime enables the manifest's JSON map-key encoding.
    #[cfg(feature = "designtime")]
    let json = serde_json::from_slice(&serde_json::to_vec(&rich).unwrap()).unwrap();
    let binary =
        pax_manifest::binary::from_slice(&pax_manifest::binary::to_vec(&rich).unwrap()).unwrap();
    for manifest in [
        rich,
        #[cfg(feature = "designtime")]
        json,
        binary,
    ] {
        let (engine, root) = fixture();
        let traverser = Traverser::new(manifest);
        let roots = |id| {
            traverser
                .build_component_args(id)
                .component_template
                .unwrap()
                .into_inner()
        };
        let plan_of = |instance: &InstanceNodePtr| {
            let PropertiesInit::Template { plan, .. } =
                &instance.base().instance_prototypical_properties
            else {
                panic!("expected shared template plan")
            };
            plan.clone()
        };
        // Simulate two call sites for the same component under one parent.
        let (instances, repeated, variant) = {
            let _manifest = traverser.get_manifest();
            let _outer = traverser.1.enter().unwrap();
            (
                roots(&root_type),
                roots(&root_type)[0].clone(),
                roots(&other)[0].clone(),
            )
        };
        assert!(traverser.1.active.borrow().is_none());
        let instance = instances[0].clone();
        let nested = instances[1].base().get_instance_children().borrow()[0].clone();
        let plan = plan_of(&instance);
        let shares_settings = |other: &InstanceNodePtr| {
            Rc::ptr_eq(
                &plan.component_settings.as_ref().unwrap().0,
                &plan_of(other).component_settings.as_ref().unwrap().0,
            )
        };
        assert!(shares_settings(&nested));
        assert!(!Rc::ptr_eq(&plan, &plan_of(&nested)));
        assert!(!Rc::ptr_eq(&instance, &repeated));
        assert!(Rc::ptr_eq(&plan, &plan_of(&repeated)));
        assert!(!shares_settings(&variant));
        let rebuilt = roots(&root_type);
        assert!(!shares_settings(&rebuilt[0]));
        let rebuilt_child = rebuilt[1].base().get_instance_children().borrow()[0].clone();
        assert!(Rc::ptr_eq(
            &plan_of(&rebuilt[0]).component_settings.as_ref().unwrap().0,
            &plan_of(&rebuilt_child)
                .component_settings
                .as_ref()
                .unwrap()
                .0,
        ));
        assert!(traverser.1.active.borrow().is_none());
        let enabled = LocalProperty::new(true);
        let node = child(
            &root,
            &engine.runtime_context,
            instance,
            HashMap::from([(
                "enabled".into(),
                Variable::new_from_typed_property(enabled.clone()),
            )]),
        );
        assert_eq!(
            (
                CREATES.with(Cell::get),
                BINDS.with(Cell::get),
                SCOPES.with(Cell::get),
                plan.resolutions.get()
            ),
            (1, 1, 1, 1)
        );
        assert_eq!(values(&node), (42.0, 19.0));
        assert_eq!(
            node.get_common_properties().as_ref().borrow().height.get(),
            Some(Size::Pixels(50.into()))
        );
        enabled.set(false);
        assert_eq!(
            node.get_common_properties().as_ref().borrow().height.get(),
            Some(Size::Pixels(70.into()))
        );
        assert_eq!(
            node.get_common_properties().as_ref().borrow().width.get(),
            Some(Size::Pixels(80.into()))
        );
        let ctx = &engine.runtime_context;
        // The shared selector syntax still resolves each child's own caller stack.
        let local = LocalProperty::new(true);
        let repeated = child(
            &root,
            ctx,
            repeated,
            HashMap::from([(
                "enabled".into(),
                Variable::new_from_typed_property(local.clone()),
            )]),
        );
        let variant = child(&root, ctx, variant, HashMap::new());
        let height =
            |node: &Rc<ExpandedNode>| node.get_common_properties().as_ref().borrow().height.get();
        assert_eq!(height(&repeated), Some(Size::Pixels(50.into())));
        assert_eq!(height(&variant), Some(Size::Pixels(31.into())));
        local.set(false);
        enabled.set(true);
        assert_eq!(height(&repeated), Some(Size::Pixels(70.into())));
        assert_eq!(height(&node), Some(Size::Pixels(50.into())));
        let before_import = plan.resolutions.get();
        let import = settings_import(&root, ctx);
        let provider = settings_provider(&root, ctx, &LocalProperty::new(20.0));
        import.attach_sidecar_children(vec![provider], ctx, &import.parent_frame);
        root.children.set(vec![import, node.clone()]);
        root.sync_imported_settings(ctx);
        assert_eq!(plan.resolutions.get(), before_import + 1);
        assert_eq!(values(&node), (42.0, 19.0), "inline values still win");
        assert_eq!(height(&repeated), Some(Size::Pixels(70.into())));
        traverser
            .0
            .borrow_mut()
            .components
            .get_mut(&root_type)
            .unwrap()
            .settings = Some(vec![height_selector("90px")]);
        let replacement =
            traverser.build_template_node(&root_type, &leaf_id.get_template_node_id(), None);
        assert!(!shares_settings(&replacement));
        node.recreate_with_new_data(replacement, ctx);
        assert_eq!(
            node.get_common_properties().as_ref().borrow().height.get(),
            Some(Size::Pixels(90.into()))
        );
        assert_eq!(values(&node), (42.0, 19.0));
        root.recurse_unmount(ctx);
        ctx.drain_node_effects();
    }
}

#[test]
fn unrelated_import_preserves_bindings_scopes_and_written_common_state() {
    let (engine, root) = fixture();
    let ctx = &engine.runtime_context;
    let import = settings_import(&root, ctx);
    let receiver = plan(vec![setting("width", expression("40px"))], None, None);
    let node = child(&root, ctx, template(&receiver), HashMap::new());
    root.children.set(vec![import.clone(), node.clone()]);
    ctx.drain_node_effects();
    let mut provider_args = args();
    provider_args.component_settings = Some(vec![SettingsBlockElement::SelectorBlock(
        pax_manifest::Token::new_without_location("OtherType".into()),
        LiteralBlockDefinition::new(vec![setting("value", literal(9.))]),
    )]);
    let provider = child(
        &root,
        ctx,
        ComponentInstance::instantiate(provider_args),
        HashMap::new(),
    );
    let common = node.get_common_properties();
    common
        .as_ref()
        .borrow()
        .width
        .set(Some(pax_runtime_api::Size::Pixels(88.into())));
    let binds = BINDS.with(Cell::get);
    let scopes = SCOPES.with(Cell::get);
    import.attach_sidecar_children(vec![provider], ctx, &import.parent_frame);
    ctx.drain_node_effects();
    assert_eq!(BINDS.with(Cell::get), binds);
    assert_eq!(SCOPES.with(Cell::get), scopes);
    assert_eq!(
        common
            .as_ref()
            .borrow()
            .width
            .get()
            .unwrap()
            .get_pixels(100.),
        88.
    );
    root.recurse_unmount(ctx);
}

#[test]
fn changed_import_preserves_unmodified_common_bindings_and_defaults() {
    let (engine, root) = fixture();
    let ctx = &engine.runtime_context;
    let import = settings_import(&root, ctx);
    let receiver = plan(vec![setting("width", expression("40px"))], None, None);
    let node = child(&root, ctx, template(&receiver), HashMap::new());
    root.children.set(vec![import.clone(), node.clone()]);
    ctx.drain_node_effects();
    let common = node.get_common_properties();
    common
        .as_ref()
        .borrow()
        .width
        .set(Some(pax_runtime_api::Size::Pixels(88.into())));
    common
        .as_ref()
        .borrow()
        .x
        .set(Some(pax_runtime_api::Size::Pixels(12.into())));
    let theme = LocalProperty::new(9.);
    let provider = settings_provider(&root, ctx, &theme);
    import.attach_sidecar_children(vec![provider], ctx, &import.parent_frame);
    ctx.drain_node_effects();
    assert_eq!(values(&node).0, 9.);
    assert_eq!(
        common
            .as_ref()
            .borrow()
            .width
            .get()
            .unwrap()
            .get_pixels(100.),
        88.
    );
    assert_eq!(
        common.as_ref().borrow().x.get().unwrap().get_pixels(100.),
        12.
    );
    theme.set(15.);
    assert_eq!(values(&node).0, 15.);
    import.attach_sidecar_children(vec![], ctx, &import.parent_frame);
    ctx.drain_node_effects();
    assert_eq!(values(&node).0, 7.);
    assert_eq!(
        common
            .as_ref()
            .borrow()
            .width
            .get()
            .unwrap()
            .get_pixels(100.),
        88.
    );
    root.recurse_unmount(ctx);
}

fn probe_manifest(
    root: &TypeId,
    definitions: impl IntoIterator<Item = (TypeId, Option<pax_manifest::ComponentTemplate>)>,
) -> pax_manifest::PaxManifest {
    let mut components = BTreeMap::new();
    for (type_id, template) in definitions {
        let component = pax_manifest::ComponentDefinition {
            is_main_component: &type_id == root,
            type_id: type_id.clone(),
            template,
            has_root_initializer: false,
            defaults: Vec::new(),
            default_source: None,
            document: None,
            is_primitive: false,
            is_struct_only_component: false,
            module_path: "test".into(),
            primitive_instance_import_path: None,
            settings: None,
            camera: None,
            timelines: vec![],
            route_branch: None,
        };
        components.insert(type_id, component);
    }
    pax_manifest::PaxManifest {
        components,
        main_component_type_id: root.clone(),
        type_table: HashMap::new(),
        assets_dirs: vec![],
        engine_import_path: "pax_engine".into(),
    }
}

#[test]
fn generated_calls_share_only_unprojected_template_bodies_within_one_build() {
    use pax_manifest::ComponentTemplate;
    let page = TypeId::build_singleton("test::Page", Some("Page"));
    let panel = TypeId::build_singleton("test::Panel", Some("Panel"));
    let host = TypeId::build_singleton("test::Host", Some("Host"));
    let leaf = plan(vec![setting("value", expression("self.value"))], None, None);
    let mut body = ComponentTemplate::new(panel.clone(), None);
    body.add_root_node_back(leaf.node.clone());
    let mut slotted = ComponentTemplate::new(host.clone(), None);
    slotted.add_root_node_back(TemplateNodeDefinition {
        type_id: TypeId::build_slot(),
        control_flow_settings: Some(Default::default()),
        ..Default::default()
    });

    let mut calls = ComponentTemplate::new(page.clone(), None);
    for value in 1..=4 {
        let mut settings = vec![setting("value", literal(f64::from(value)))];
        if value == 1 {
            settings.push(setting(
                "mount",
                ValueDefinition::EventBindingTarget(PaxIdentifier::new("self.count_mount")),
            ));
        }
        let site = calls.add_root_node_back(TemplateNodeDefinition {
            type_id: panel.clone(),
            settings: Some(settings),
            ..Default::default()
        });
        if value > 2 {
            calls.add_child_back(site.get_template_node_id(), leaf.node.clone());
        }
    }
    for _ in 0..2 {
        calls.add_root_node_back(TemplateNodeDefinition {
            type_id: host.clone(),
            ..Default::default()
        });
    }
    let rich = probe_manifest(
        &page,
        [
            (page.clone(), Some(calls)),
            (panel, Some(body)),
            (host, Some(slotted)),
            (leaf.node.type_id.clone(), None),
        ],
    );
    let baked =
        pax_manifest::binary::from_slice(&pax_manifest::binary::to_vec(&rich).unwrap()).unwrap();
    for manifest in [rich, baked] {
        let traverser = Traverser(
            RefCell::new(manifest),
            TemplatePlans::for_generated_program(),
        );
        let build = || {
            let root = traverser.get_main_component("root");
            let calls = root.get_template().unwrap().borrow().clone();
            (root, calls)
        };
        let (root, calls) = build();
        let interior = |site: &InstanceNodePtr| site.get_template().unwrap().borrow()[0].clone();
        assert!(!Rc::ptr_eq(&calls[0], &calls[1]));
        assert!(!Rc::ptr_eq(
            calls[0].base().handler_registry.as_ref().unwrap(),
            calls[1].base().handler_registry.as_ref().unwrap(),
        ));
        assert!(Rc::ptr_eq(&interior(&calls[0]), &interior(&calls[1])));
        // Supplied children and empty calls to a slot host both require fresh roots.
        assert!(!Rc::ptr_eq(&interior(&calls[2]), &interior(&calls[3])));
        assert!(!Rc::ptr_eq(&interior(&calls[4]), &interior(&calls[5])));
        let (_, rebuilt) = build();
        assert!(!Rc::ptr_eq(&interior(&calls[0]), &interior(&rebuilt[0])));

        let (mut engine, _) = fixture();
        let root = engine.mount_root_component(root);
        assert_eq!(values(&root).1, 20., "only the first call has @mount");
        let panels = root.children.get();
        let read = |index: usize| values(&panels[index].children.get()[0]).0;
        assert_eq!((read(0), read(1)), (1., 2.));
        panels[0].with_properties_unwrapped(|p: &mut Probe| p.value.set(42.));
        assert_eq!((read(0), read(1)), (42., 2.));
    }
}

#[test]
fn prepared_conditions_share_syntax_but_bind_each_owner_and_keep_profile_names() {
    use pax_manifest::ControlFlowConditionalBranchKind::{Else, ElseIf, If};
    use pax_runtime_api::properties::{
        drain_effects_profiled, property_names_enabled, ReactiveWorkProfile,
    };
    let graph = pax_runtime_api::PropertyGraph::new(|| {});
    let _entered = graph.enter();
    let ValueDefinition::Expression(expr) = expression(r#"self.kind == "Mesh""#) else {
        unreachable!()
    };
    let condition = PreparedCondition::new(&ElseIf, Some(&expr));
    let owner = |kind: &str| {
        let value = LocalProperty::new(kind.to_owned());
        let stack = RuntimePropertiesStackFrame::new(HashMap::from([(
            "kind".into(),
            Variable::new_from_typed_property(value.clone()),
        )]));
        let prop = condition.bind(&stack, property_names_enabled());
        (value, prop)
    };
    let (a, first) = owner("Mesh");
    graph.set_diagnostic_names_enabled(true);
    let (b, second) = owner("Paper");
    assert!(first.get());
    assert!(!second.get());
    a.set("Paper".to_owned());
    assert!(!first.get());
    assert!(!second.get());
    b.set("Mesh".to_owned());
    let mut profile = ReactiveWorkProfile::default();
    drain_effects_profiled(32, &mut profile, || 0.);
    assert_eq!(
        profile.into_report(32).top_properties[0].0,
        format!("conditional (if) expr ({expr})")
    );
    assert!(second.get());
    assert!(!first.get());

    let stack = RuntimePropertiesStackFrame::new(HashMap::new());
    assert!(PreparedCondition::new(&Else, None)
        .bind(&stack, false)
        .get());
    assert!(!PreparedCondition::new(&If, None).bind(&stack, false).get());
    drop((first, second));
    let PreparedCondition::Expression(syntax) = &condition else {
        unreachable!()
    };
    assert_eq!(Rc::strong_count(syntax), 1);
    graph.close();
}

#[test]
fn shared_conditional_dispatches_to_each_owner_and_refreshes_on_reload() {
    use pax_manifest::{ComponentTemplate, ControlFlowSettingsDefinition};
    let page = TypeId::build_singleton("test::Page", Some("Page"));
    let panel = TypeId::build_singleton("test::Panel", Some("Panel"));
    let probe = TypeId::build_singleton("test::Probe", Some("Probe"));
    let mut calls = ComponentTemplate::new(page.clone(), None);
    for value in [1., 0.] {
        calls.add_root_node_back(TemplateNodeDefinition {
            type_id: panel.clone(),
            settings: Some(vec![
                setting("value", literal(value)),
                setting("untouched", literal(0.)),
            ]),
            ..Default::default()
        });
    }
    let mut body = ComponentTemplate::new(panel.clone(), None);
    let branch = body.add_root_node_back(TemplateNodeDefinition {
        type_id: TypeId::build_if(),
        control_flow_settings: Some(ControlFlowSettingsDefinition {
            condition_expression: Some(ExpressionInfo::new(
                pax_language::parse_pax_expression("self.value > 0").unwrap(),
            )),
            ..Default::default()
        }),
        ..Default::default()
    });
    let leaf = |source| TemplateNodeDefinition {
        type_id: probe.clone(),
        settings: Some(vec![
            setting("value", expression(source)),
            setting(
                "mount",
                ValueDefinition::EventBindingTarget(PaxIdentifier::new("self.count_mount")),
            ),
        ]),
        ..Default::default()
    };
    let id = body.add_child_back(branch.get_template_node_id(), leaf("self.value"));
    let rich = probe_manifest(
        &page,
        [
            (page.clone(), Some(calls)),
            (panel.clone(), Some(body)),
            (probe.clone(), None),
        ],
    );
    #[cfg(feature = "designtime")]
    let json = serde_json::from_slice(&serde_json::to_vec(&rich).unwrap()).unwrap();
    let baked =
        pax_manifest::binary::from_slice(&pax_manifest::binary::to_vec(&rich).unwrap()).unwrap();
    for manifest in [
        rich,
        #[cfg(feature = "designtime")]
        json,
        baked,
    ] {
        let traverser = Traverser(
            RefCell::new(manifest),
            TemplatePlans::for_generated_program(),
        );
        let (mut engine, _) = fixture();
        let root = engine.mount_root_component(traverser.get_main_component("root"));
        let ctx = &engine.runtime_context;
        ctx.drain_node_effects();
        let panels = root.children.get();
        let first = panels[0].children.get()[0].clone();
        let second = panels[1].children.get()[0].clone();
        assert!(Rc::ptr_eq(
            &first.instance_node.borrow(),
            &second.instance_node.borrow()
        ));
        assert_eq!(values(&first.children.get()[0]).0, 1.);
        assert!(second.children.get().is_empty());

        let set = |index: usize, value| {
            panels[index].with_properties_unwrapped(|p: &mut Probe| p.value.set(value));
            ctx.drain_node_effects();
        };
        set(1, 2.);
        let sibling = second.children.get()[0].clone();
        set(0, 0.);
        assert!(first.children.get().is_empty());
        set(0, 3.);
        assert!(Rc::ptr_eq(&second.children.get()[0], &sibling));
        assert_eq!(
            (values(&first.children.get()[0]).0, values(&sibling).0),
            (3., 2.)
        );
        assert_eq!((values(&panels[0]).1, values(&panels[1]).1), (2., 1.));

        traverser
            .0
            .borrow_mut()
            .components
            .get_mut(&panel)
            .unwrap()
            .template
            .as_mut()
            .unwrap()
            .set_node(id.get_template_node_id(), leaf("self.value * 10"));
        let replacement = traverser.get_main_component("root");
        assert_eq!(values(&sibling).0, 2.);
        root.fully_recreate_with_new_data(replacement, ctx);
        let reloaded = root.children.get()[0].children.get()[0].clone();
        assert_eq!(values(&reloaded.children.get()[0]).0, 10.);
    }
}

#[test]
fn compiled_control_flow_keeps_bindings_during_startup_in_rich_and_binary_manifests() {
    use pax_manifest::{
        ComponentTemplate, ControlFlowRepeatPredicateDefinition,
        ControlFlowSettingsDefinition as Flow,
    };
    let expr = |source| ExpressionInfo::new(pax_language::parse_pax_expression(source).unwrap());
    let root_type = TypeId::build_singleton("test::Root", Some("Root"));
    let leaf_type = TypeId::build_singleton("test::Probe", Some("Probe"));
    let mut template = ComponentTemplate::new(root_type.clone(), None);
    let mut controls = Vec::new();
    for (type_id, settings, has_child) in [
        (
            TypeId::build_if(),
            Flow {
                condition_expression: Some(expr("value > 0")),
                ..Default::default()
            },
            true,
        ),
        (
            TypeId::build_repeat(),
            Flow {
                repeat_source_expression: Some(expr("value > 7 ? [\"b\", \"c\"] : [\"a\", \"b\"]")),
                repeat_predicate_definition: Some(ControlFlowRepeatPredicateDefinition::ElemId(
                    "item".into(),
                )),
                repeat_key_expression: Some(expr("item")),
                ..Default::default()
            },
            true,
        ),
        (
            TypeId::build_slot(),
            Flow {
                slot_index_expression: Some(expr("value")),
                ..Default::default()
            },
            false,
        ),
        (TypeId::build_slot(), Flow::default(), false),
        (TypeId::build_router(), Flow::default(), false),
    ] {
        let id = template.add_root_node_back(TemplateNodeDefinition {
            type_id,
            control_flow_settings: Some(settings),
            ..Default::default()
        });
        let id = id.get_template_node_id();
        if has_child {
            template.add_child_back(
                id.clone(),
                TemplateNodeDefinition {
                    type_id: leaf_type.clone(),
                    settings: Some(vec![setting("value", expression("value * 2"))]),
                    ..Default::default()
                },
            );
        }
        controls.push(id);
    }
    let rich = probe_manifest(
        &root_type,
        [(root_type.clone(), Some(template)), (leaf_type, None)],
    );
    let baked =
        pax_manifest::binary::from_slice(&pax_manifest::binary::to_vec(&rich).unwrap()).unwrap();
    for manifest in [rich, baked] {
        for resumable in [false, true] {
            let (mut engine, _) = fixture();
            engine.unmount();
            if resumable {
                engine.enable_resumable_startup();
            }
            let traverser = Traverser::new(manifest.clone());
            let root = engine.mount_root_component(traverser.get_main_component("root"));
            let nodes = root.children.get();
            // The indexed slot still has an expression to evaluate. This root
            // supplies no payload to its separate remainder site.
            assert_eq!(nodes.len(), 4);
            let bindings: Vec<_> = nodes
                .iter()
                .map(|node| node.parent_binding_rebuilds.get())
                .collect();
            for _ in 0..10_000 {
                if !engine.startup_pending() {
                    break;
                }
                if engine.accept_startup_measurements() {
                    engine.resume_startup_after_presentation();
                }
                engine.service_startup(0., || 0.);
            }
            assert!(!engine.startup_pending());
            assert_eq!(
                nodes
                    .iter()
                    .map(|node| node.parent_binding_rebuilds.get())
                    .collect::<Vec<_>>(),
                bindings,
                "settings refresh must not rebuild control-flow parent bindings"
            );
            assert_eq!(nodes[0].children.get().len(), 1);
            let original_child = nodes[0].children.get()[0].id;
            assert_eq!(values(&nodes[0].children.get()[0]).0, 14.);
            let child_list = nodes[0].children.clone();
            let branch_reads = Rc::new(Cell::new(0));
            let reads = branch_reads.clone();
            let branch_observer = LocalProperty::computed(
                move || {
                    reads.set(reads.get() + 1);
                    child_list.get().len()
                },
                &[nodes[0].children.untyped()],
            );
            assert_eq!(branch_observer.get(), 1);
            let before = nodes[1].children.get();
            assert_eq!(before.len(), 2);
            nodes[2].with_properties_unwrapped(|slot: &mut crate::Slot| {
                assert_eq!(slot.index.get(), Numeric::from(7))
            });
            let remainder = child(
                &root,
                &engine.runtime_context,
                traverser.build_control_flow(&root_type, &controls[3], None),
                HashMap::new(),
            );
            remainder.with_properties_unwrapped(|slot: &mut crate::Slot| {
                assert!(slot.is_remainder.get())
            });
            let location = RouteLocation::root().with_path_segments(vec!["changed".into()]);
            engine
                .runtime_context
                .globals()
                .route_location
                .set(location.clone());
            root.with_properties_unwrapped(|props: &mut Probe| props.value.set(8.));
            engine.runtime_context.drain_node_effects();
            let after = nodes[1].children.get();
            assert_eq!(branch_observer.get(), 1);
            assert_eq!(
                branch_reads.get(),
                1,
                "unchanged condition must not wake child-list consumers"
            );
            assert_eq!(nodes[0].children.get()[0].id, original_child);
            assert_eq!(
                values(&nodes[0].children.get()[0]).0,
                16.,
                "bindings inside the retained branch must still update"
            );
            assert_eq!(after.len(), 2);
            assert_eq!(
                after[0].id, before[1].id,
                "repeat keys keep overlapping row identity"
            );
            nodes[2].with_properties_unwrapped(|slot: &mut crate::Slot| {
                assert_eq!(slot.index.get(), Numeric::from(8))
            });
            nodes[3].with_properties_unwrapped(|router: &mut crate::RouterProperties| {
                assert_eq!(router.input_location.get(), location);
                assert_eq!(router.global_location.get(), location);
            });
            root.with_properties_unwrapped(|props: &mut Probe| props.value.set(0.));
            engine.runtime_context.drain_node_effects();
            assert!(nodes[0].children.get().is_empty());
            assert_eq!(branch_observer.get(), 0);
            assert_eq!(branch_reads.get(), 2);
            for (value, expected_children, expected_reads) in [
                (0.0, 0, 2),
                (7.0, 1, 3),
                (9.0, 1, 3),
                (0.0, 0, 4),
            ] {
                root.with_properties_unwrapped(|props: &mut Probe| props.value.set(value));
                engine.runtime_context.drain_node_effects();
                assert_eq!(branch_observer.get(), expected_children);
                assert_eq!(branch_reads.get(), expected_reads);
            }
            // Explicit template replacement must still install the new structural expression.
            let mut edited = manifest.clone();
            let template = edited
                .components
                .get_mut(&root_type)
                .unwrap()
                .template
                .as_mut()
                .unwrap();
            let mut conditional = template.get_node(&controls[0]).unwrap().clone();
            conditional
                .control_flow_settings
                .as_mut()
                .unwrap()
                .condition_expression = Some(expr("value == 0"));
            template.set_node(controls[0].clone(), conditional);
            let edited = Traverser::new(edited);
            nodes[0].fully_recreate_with_new_data(
                edited.build_control_flow(&root_type, &controls[0], None),
                &engine.runtime_context,
            );
            engine.runtime_context.drain_node_effects();
            assert_eq!(nodes[0].children.get().len(), 1);
            engine.unmount();
        }
    }
}

#[test]
fn live_preparation_uses_current_imports_without_advancing_a_hidden_transition() {
    let (mut engine, _) = fixture();
    engine.unmount();
    let receiver = template(&plan(vec![], None, None));
    let mut outer = args();
    outer.component_template = Some(RefCell::new(vec![
        ThemeImport::instantiate(args()),
        receiver.clone(),
    ]));
    let root = engine.mount_root_component(ComponentInstance::instantiate(outer));
    engine.tick();
    let ctx = engine.runtime_context.clone();
    let mut siblings = root.children.get();
    let shown = siblings[1].clone();
    let provider = siblings[0].sidecar_children.borrow()[0].clone();
    let set = |value| provider.with_properties_unwrapped(|p: &mut Probe| p.untouched.set(value));
    let incoming = child(&root, &ctx, receiver, HashMap::new());
    ctx.prepare_route(&root, &incoming);
    siblings.push(incoming.clone());
    root.children
        .set(root.attach_children(siblings, &ctx, &root.parent_frame));
    ctx.drain_node_effects();
    assert_eq!(values(&shown).0, 19.);
    set(39.);
    ctx.drain_node_effects();
    ctx.globals().elapsed_millis.set(50);
    assert_eq!(values(&shown).0, 29.);
    let _graph = ctx.property_graph.enter();
    let mut now = 0.;
    ctx.service_preparations(1., || {
        now += 1.;
        now
    });
    ctx.drain_node_effects();
    assert!(incoming.is_preparing());
    assert_eq!(incoming.attached.get(), 1);
    assert_eq!(
        MOUNTS.with(|m| m.borrow().last().copied()),
        Some((39., 19.))
    );
    set(59.);
    ctx.drain_node_effects();
    ctx.service_preparations(100., || 0.);
    ctx.drain_node_effects();
    assert!(!incoming.is_preparing());
    assert_eq!(values(&incoming).0, 59.);
    assert_eq!(values(&shown).0, 29.);
    set(79.);
    ctx.drain_node_effects();
    ctx.globals().elapsed_millis.set(100);
    assert_eq!(values(&incoming).0, 69.);
}

#[test]
fn mounted_drawer_takes_over_the_visible_edge_on_both_reversals() {
    use pax_manifest::{InOutInterruption, PaxIdentifier};
    use pax_runtime_api::Size;

    for mode in [InOutInterruption::Takeover, InOutInterruption::Restart] {
        let (engine, root) = fixture();
        let ctx = &engine.runtime_context;
        let track = |start: f64, end: f64| TimelineTrackDefinition {
            elements: [(0, start), (10, end)]
                .into_iter()
                .map(|(frame, value)| {
                    TimelineTrackElement::Keyframe(TimelineKeyframe {
                        marker: TimelineMarker::Frame(frame),
                        value: ValueDefinition::LiteralValue(
                            Size::Pixels(value.into()).to_pax_value(),
                        ),
                        easing: None,
                    })
                })
                .collect(),
            playhead: Some(Box::new(ValueDefinition::Identifier(PaxIdentifier::new(
                TRANSITION_PLAYHEAD_SYMBOL,
            )))),
            repeat: Some(false),
            interruption: mode,
            ..Default::default()
        };
        let transition = ValueDefinition::Transition(TransitionDefinition {
            enter: Some(track(100., 0.)),
            exit: Some(track(0., 100.)),
            starting_value: None,
        });
        let mut instance = template(&plan(vec![setting("x", transition)], None, None));
        let config = &mut Rc::get_mut(&mut instance).unwrap().base.transition_config;
        config.has_enter = true;
        config.has_exit = true;
        config.enter_frame_count = 10;
        config.exit_frame_count = 10;
        config.timeout_ms = 5_000;
        let drawer = child(&root, ctx, instance, HashMap::new());
        root.children
            .set(root.attach_children(vec![drawer.clone()], ctx, &root.parent_frame));
        let x = drawer.get_common_properties().borrow().x.clone();
        let edge = || x.get().unwrap().get_pixels(100.);
        assert_eq!(edge(), 100.);
        ctx.globals().elapsed_frames.set(4);
        assert_eq!(edge(), 60.);
        assert!(drawer.start_exit_transition_tree(ctx));
        let takeover = mode == InOutInterruption::Takeover;
        assert_eq!(edge(), if takeover { 60. } else { 0. });
        ctx.globals().elapsed_frames.set(9);
        assert_eq!(edge(), if takeover { 80. } else { 50. });
        assert!(drawer.start_enter_transition_tree(ctx));
        assert_eq!(edge(), if takeover { 80. } else { 100. });
        ctx.globals().elapsed_frames.set(14);
        assert_eq!(edge(), if takeover { 40. } else { 50. });
    }
}
