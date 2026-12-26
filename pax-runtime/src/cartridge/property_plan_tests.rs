use super::*;
use pax_manifest::{ComponentTemplate, PaxManifest, Token};

fn selector(name: &str) -> SettingsBlockElement {
    SettingsBlockElement::SelectorBlock(
        Token::new_without_location(name.into()),
        LiteralBlockDefinition::new(vec![setting("value", literal(44.))]),
    )
}

fn page(mut settings: Vec<SettingElement>) -> PaxManifest {
    let page = TypeId::build_singleton("test::Page", Some("Page"));
    settings.push(setting("width", expression("40px")));
    let node = plan(settings, Some(expression("classes")), None)
        .node
        .clone();
    let leaf = node.type_id.clone();
    let mut calls = ComponentTemplate::new(page.clone(), None);
    calls.add_root_node_back(node);
    let mut manifest = probe_manifest(&page, [(page.clone(), Some(calls)), (leaf, None)]);
    manifest.components.get_mut(&page).unwrap().settings = Some(vec![selector(".active")]);
    manifest
}

fn traversers(manifest: PaxManifest) -> [Traverser; 2] {
    let bytes = pax_manifest::binary::to_vec(&manifest).unwrap();
    [manifest, pax_manifest::binary::from_slice(&bytes).unwrap()]
        .map(|m| Traverser(RefCell::new(m), TemplatePlans::for_generated_program()))
}

fn build(t: &Traverser) -> (InstanceNodePtr, Rc<TemplatePropertyPlan>) {
    let root = t.get_main_component("root");
    let leaf = root.get_template().unwrap().borrow()[0].clone();
    let PropertiesInit::Template { plan, .. } = &leaf.base().instance_prototypical_properties
    else {
        panic!("expected a template plan");
    };
    (leaf.clone(), Rc::clone(plan))
}

#[test]
fn class_only_plan_binds_dynamic_classes_and_two_way_handles_without_a_static_map() {
    let binding = ValueDefinition::DoubleBinding(PaxIdentifier::new("shared"));
    for t in traversers(page(vec![setting("untouched", binding)])) {
        let (leaf, plan) = build(&t);
        assert!(plan.base_defined_properties.is_empty());
        let (engine, root) = fixture();
        let ctx = &engine.runtime_context;
        let classes = LocalProperty::new("active".to_string());
        let shared = LocalProperty::new(9.);
        let node = child(
            &root,
            ctx,
            leaf,
            HashMap::from([
                (
                    "classes".into(),
                    Variable::new_from_typed_property(classes.clone()),
                ),
                (
                    "shared".into(),
                    Variable::new_from_typed_property(shared.clone()),
                ),
            ]),
        );
        ctx.drain_node_effects();
        assert_eq!(values(&node), (44., 9.));
        classes.set(String::new());
        ctx.drain_node_effects();
        assert_eq!(values(&node), (7., 9.));
        node.with_properties_unwrapped(|p: &mut Probe| p.untouched.set(17.));
        assert_eq!(shared.get(), 17.);
        classes.set("active".into());
        ctx.drain_node_effects();
        assert_eq!(values(&node), (44., 17.));
    }
}

fn id() -> SettingElement {
    setting(
        "id",
        ValueDefinition::Identifier(PaxIdentifier::new("subject")),
    )
}

#[test]
fn repeated_traversal_checks_the_original_selectors_before_flattening() {
    let conditional = SettingsBlockElement::Conditional(pax_manifest::SettingsConditionalBlock {
        branches: vec![pax_manifest::SettingsConditionalBranch {
            condition_expression: None,
            elements: vec![selector(".active")],
        }],
    });
    for t in traversers(page(vec![id()])) {
        let owner = t.get_manifest().main_component_type_id.clone();
        for (settings, inline_only) in [
            (vec![selector(".active")], true),
            (vec![selector(".bad!"), selector(".active")], false),
            (vec![conditional.clone()], false),
            (vec![selector("Probe")], false),
            (vec![selector("#subject")], false),
            (vec![], true),
        ] {
            t.0.borrow_mut()
                .components
                .get_mut(&owner)
                .unwrap()
                .settings = Some(settings);
            let (_, plan) = build(&t);
            assert_eq!(plan.base_defined_properties.is_empty(), inline_only);
        }
    }
}

#[test]
fn inline_and_component_tracks_keep_static_binding_and_scope() {
    let track = || TimelineTrackDefinition {
        elements: vec![TimelineTrackElement::Keyframe(TimelineKeyframe {
            marker: TimelineMarker::Frame(1),
            value: literal(12.),
            easing: None,
        })],
        use_local_property_scope: true,
        ..Default::default()
    };
    let block = || {
        ValueDefinition::Block(LiteralBlockDefinition::new(vec![setting(
            "opacity",
            ValueDefinition::Timeline(track()),
        )]))
    };
    let transition = ValueDefinition::Transition(TransitionDefinition {
        enter: Some(track()),
        ..Default::default()
    });
    for inline in [
        setting("in", block()),
        setting("out", block()),
        setting("opacity", ValueDefinition::Timeline(track())),
        setting("opacity", transition),
    ] {
        for t in traversers(page(vec![inline])) {
            let (_, plan) = build(&t);
            assert!(!plan.base_defined_properties.is_empty());
        }
    }
    for selector in ["#subject", "self"] {
        let mut manifest = page(vec![id()]);
        let target = if selector == "self" {
            TypeId::build_singleton("test::Probe", Some("Probe"))
        } else {
            manifest.main_component_type_id.clone()
        };
        manifest.components.get_mut(&target).unwrap().timelines =
            vec![selector_timeline("clock", selector, "opacity", track())];
        for t in traversers(manifest) {
            let (_, plan) = build(&t);
            assert!(matches!(
                plan.base_defined_properties.get("opacity"),
                Some(ValueDefinition::Timeline(_))
            ));
        }
    }
    for t in traversers(page(vec![setting(
        "items",
        ValueDefinition::List(vec![block()]),
    )])) {
        let (_, plan) = build(&t);
        assert!(plan.base_defined_properties.is_empty() && plan.requires_pre_node_binding);
    }
}

#[test]
#[should_panic(expected = "Specified more than one id inline!")]
fn malformed_inline_settings_keep_the_duplicate_id_diagnostic() {
    let mut manifest = page(vec![id()]);
    // Simulate an edit after the normal insertion check.
    let owner = manifest
        .components
        .get_mut(&manifest.main_component_type_id)
        .unwrap();
    let node = owner
        .template
        .as_mut()
        .unwrap()
        .get_nodes_mut()
        .pop()
        .unwrap();
    node.settings.as_mut().unwrap().push(id());
    let _ = build(&Traverser(
        RefCell::new(manifest),
        TemplatePlans::for_generated_program(),
    ));
}
