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

fn selected_page(inline: Vec<SettingElement>, settings: Vec<SettingsBlockElement>) -> PaxManifest {
    let mut m = page(inline);
    let owner = m.components.get_mut(&m.main_component_type_id).unwrap();
    owner.settings = Some(settings);
    m
}

fn when_wide(elements: Vec<SettingsBlockElement>) -> SettingsBlockElement {
    let ValueDefinition::Expression(wide) = expression("wide") else {
        unreachable!()
    };
    SettingsBlockElement::Conditional(pax_manifest::SettingsConditionalBlock {
        branches: vec![pax_manifest::SettingsConditionalBranch {
            condition_expression: Some(wide),
            elements,
        }],
    })
}

#[test]
fn id_selectors_skip_only_nodes_without_an_id() {
    for name in [None, Some(""), Some("other"), Some("subject")] {
        let inline = name
            .map(|s| setting("id", ValueDefinition::Identifier(PaxIdentifier::new(s))))
            .into_iter()
            .collect();
        let m = selected_page(inline, vec![selector("#subject")]);
        for t in traversers(m) {
            let (_, plan) = build(&t);
            let id = plan.node.selector_info.id.as_ref();
            assert_eq!(id.map(|id| id.token_value.as_str()), name);
            assert_eq!(plan.base_defined_properties.is_empty(), name.is_none());
        }
    }
}

#[test]
fn nested_selectors_keep_the_full_path_for_type_transition_or_invalid_settings() {
    for blocked in [
        selector("Probe"),
        selector("#"),
        SettingsBlockElement::Transition(
            Token::new_without_location("in".into()),
            Token::new_without_location("show".into()),
        ),
    ] {
        let m = selected_page(vec![], vec![when_wide(vec![blocked]), selector("#other")]);
        for t in traversers(m) {
            let (_, plan) = build(&t);
            assert!(!plan.base_defined_properties.is_empty());
        }
    }
}

#[test]
fn anonymous_plan_preserves_local_scope_and_rechecks_type_fallback_on_rebuild() {
    let local = ValueDefinition::Timeline(TimelineTrackDefinition {
        use_local_property_scope: true,
        ..Default::default()
    });
    let mut settings = vec![selector("#other"), when_wide(vec![selector(".active")])];
    let m = selected_page(
        vec![setting("items", ValueDefinition::List(vec![local]))],
        settings.clone(),
    );
    // A type selector applies before the class even when declared last.
    settings.push(SettingsBlockElement::SelectorBlock(
        Token::new_without_location("Probe".into()),
        LiteralBlockDefinition::new(vec![setting("value", literal(22.))]),
    ));
    for t in traversers(m) {
        let (engine, root) = fixture();
        let ctx = &engine.runtime_context;
        let classes = LocalProperty::new("active".to_string());
        let wide = LocalProperty::new(true);
        let class_binding = Variable::new_from_typed_property(classes.clone());
        let condition = Variable::new_from_typed_property(wide.clone());
        let vars = HashMap::from([
            ("classes".into(), class_binding),
            ("wide".into(), condition),
        ]);
        let (leaf, plan) = build(&t);
        assert!(plan.base_defined_properties.is_empty() && plan.requires_pre_node_binding);
        let original_plan = plan;
        let original = child(&root, ctx, leaf, vars.clone());

        let owner = t.get_manifest().main_component_type_id.clone();
        t.0.borrow_mut()
            .components
            .get_mut(&owner)
            .unwrap()
            .settings = Some(settings.clone());
        let (leaf, plan) = build(&t);
        assert!(plan.base_defined_properties.contains_key("value"));
        let revised = child(&root, ctx, leaf, vars);
        let pair = || (values(&original).0, values(&revised).0);
        ctx.drain_node_effects();
        assert_eq!(pair(), (44., 44.));
        let resolutions = original_plan.resolutions.get();
        wide.set(false);
        assert_eq!(pair(), (7., 22.));
        wide.set(true);
        assert_eq!(pair(), (44., 44.));
        assert_eq!(original_plan.resolutions.get(), resolutions);
        classes.set(String::new());
        ctx.drain_node_effects();
        assert_eq!(pair(), (7., 22.));
        classes.set("active".into());
        ctx.drain_node_effects();
        assert_eq!(pair(), (44., 44.));
    }
}

#[test]
fn inline_peers_keep_independent_bindings_when_a_selector_disappears() {
    let binding = ValueDefinition::DoubleBinding(PaxIdentifier::new("shared"));
    let selected = SettingsBlockElement::SelectorBlock(
        Token::new_without_location(".active".into()),
        LiteralBlockDefinition::new(vec![
            setting("value", expression("amount")),
            setting("height", expression("55px")),
        ]),
    );
    let m = selected_page(
        vec![setting("untouched", binding)],
        vec![when_wide(vec![selected])],
    );
    for t in traversers(m) {
        let (leaf, plan) = build(&t);
        let (engine, root) = fixture();
        let ctx = &engine.runtime_context;
        let classes = LocalProperty::new(String::new());
        let wide = LocalProperty::new(true);
        let amount = LocalProperty::new(23.);
        let a = LocalProperty::new(9.);
        let b = LocalProperty::new(17.);
        let spawn = |classes: LocalProperty<String>, shared: LocalProperty<f64>| {
            child(
                &root,
                ctx,
                leaf.clone(),
                HashMap::from([
                    ("classes".into(), Variable::new_from_typed_property(classes)),
                    ("shared".into(), Variable::new_from_typed_property(shared)),
                    (
                        "amount".into(),
                        Variable::new_from_typed_property(amount.clone()),
                    ),
                    (
                        "wide".into(),
                        Variable::new_from_typed_property(wide.clone()),
                    ),
                ]),
            )
        };
        let first = spawn(classes.clone(), a.clone());
        let peer = spawn(LocalProperty::new(String::new()), b.clone());
        ctx.drain_node_effects();
        let columns = |n: &Rc<ExpandedNode>| n.resolved_property_columns.borrow().clone();
        let bare = columns(&first);
        assert!(Rc::ptr_eq(&bare, &columns(&peer)));
        assert_eq!((values(&first), values(&peer)), ((7., 9.), (7., 17.)));

        // Sharing a definition never suppresses this node's provenance update.
        peer.resolved_property_provenance.borrow_mut().clear();
        peer.reset_removed_runtime_properties.set(true);
        let repeated = plan.resolve(Some(&peer));
        peer.reset_removed_runtime_properties.set(false);
        assert!(Rc::ptr_eq(&bare, &repeated));
        assert!(peer
            .resolved_property_provenance
            .borrow()
            .contains_key("untouched"));

        classes.set("active".into());
        ctx.drain_node_effects();
        let layered = columns(&first);
        assert_eq!(values(&first).0, 23.);
        wide.set(false);
        assert_eq!(values(&first).0, 7.);
        amount.set(31.);
        wide.set(true);
        assert_eq!(values(&first).0, 31.);
        classes.set(String::new());
        ctx.drain_node_effects();
        let reset = columns(&first);
        for key in ["value", "height"] {
            assert_eq!(layered[key].len(), 1);
            assert!(reset[key].is_empty());
            assert!(!first
                .resolved_property_provenance
                .borrow()
                .contains_key(key));
            assert!(!bare.contains_key(key));
        }
        assert!(Rc::ptr_eq(&bare, &columns(&peer)));
        assert!(Rc::ptr_eq(&bare, plan.inline_columns()));
        first.with_properties_unwrapped(|p: &mut Probe| p.untouched.set(51.));
        assert_eq!((a.get(), b.get()), (51., 17.));
        b.set(71.);
        assert_eq!((values(&first), values(&peer)), ((7., 51.), (7., 71.)));
        classes.set("active".into());
        ctx.drain_node_effects();
        assert_eq!((values(&first), values(&peer)), ((31., 51.), (7., 71.)));
        assert!(reset["value"].is_empty());
    }
}
