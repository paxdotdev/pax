#![cfg(feature = "parsing")]

use pax_language::{parse_pax_str, Rule};
use pax_manifest::{parsing::*, *};
use std::collections::HashMap;

fn parse(source: &str, loader_path: &str) -> ComponentTemplate {
    let group = TypeId::build_singleton("test::Group", None);
    let route = TypeId::build_singleton("pax_std::core::router::Route", None);
    let mut context = TemplateNodeParseContext {
        template: ComponentTemplate::new(group.clone(), None),
        pascal_identifier_to_type_id_map: HashMap::from([
            ("Loader".into(), TypeId::build_singleton(loader_path, None)),
            (
                "Deferred".into(),
                TypeId::build_singleton("pax_std::core::deferred::Deferred", None),
            ),
            ("Group".into(), group),
            ("Route".into(), route.clone()),
            (
                "Brand".into(),
                TypeId::build_singleton("pax_std::loading_screen::LoaderPax", None),
            ),
            (
                "Bar".into(),
                TypeId::build_singleton("pax_std::loading_screen::LoaderBasic", None),
            ),
        ]),
        route_branch_descriptors: HashMap::from([(
            route,
            RouteBranchDescriptor {
                path_property: "path".into(),
                default_property: "default".into(),
                modal: false,
                deferred_property: Some("deferred".into()),
            },
        )]),
        content_properties: HashMap::new(),
    };
    parse_template_from_component_definition_string(
        &mut context,
        source,
        parse_pax_str(Rule::pax_component_definition, source).unwrap(),
    );
    context.template
}

const SLOT: &str = "pax_std::core::deferred::Loader";

#[test]
fn loader_keeps_its_children_and_allows_same_named_user_components() {
    let template = parse(
        "<Deferred><Group/><Loader><Group/><Group/></Loader></Deferred>",
        SLOT,
    );
    assert_eq!(template.get_nodes().len(), 5);
    assert_eq!(
        parse("<Group><Loader/></Group>", "custom::Loader")
            .get_nodes()
            .len(),
        2
    );
}

#[test]
#[should_panic(expected = "must be a direct child")]
fn nested_slot_is_diagnosed() {
    parse("<Deferred><Group><Loader/></Group></Deferred>", SLOT);
}

#[test]
#[should_panic(expected = "Only one <Loader>")]
fn duplicate_slot_is_diagnosed() {
    parse(
        "<Deferred><Loader><Group/></Loader><Loader/></Deferred>",
        SLOT,
    );
}

#[test]
fn router_defaults_keep_branch_order_and_explicit_zero() {
    let tree = parse(
        r#"<Router preflight=120ms>
        <Route path="/a"><Group/></Route>
        <Brand/>
        <Route path="/b" preflight=0ms><Loader/><Group/></Route>
        <Route default=true/>
    </Router>"#,
        SLOT,
    );
    let root = tree.get_root().remove(0);
    let branches = &tree
        .get_node(&root)
        .unwrap()
        .control_flow_settings
        .as_ref()
        .unwrap()
        .route_branches;
    assert_eq!(branches.len(), 3);
    assert_eq!(branches[0].path.as_deref(), Some("/a"));
    assert_eq!(branches[1].path.as_deref(), Some("/b"));
    let allowance = |index: usize| {
        let node = tree.get_node(&branches[index].child_ids[0]).unwrap();
        let mut entries = node.settings.iter().flatten().filter_map(|s| match s {
            SettingElement::Setting(key, value) if key.token_value == "preflight" => {
                Some(value.clone())
            }
            _ => None,
        });
        let result = entries.next().unwrap();
        assert!(entries.next().is_none());
        let ValueDefinition::LiteralValue(pax_runtime_api::pax_value::PaxValue::Duration(duration)) =
            result
        else {
            panic!("expected a literal duration")
        };
        duration.as_milliseconds_f64()
    };
    assert_eq!([allowance(0), allowance(1), allowance(2)], [120., 0., 120.]);
    parse("<Group><Bar/><Brand/></Group>", SLOT);
}

#[test]
#[should_panic(expected = "Only one <Loader>")]
fn router_rejects_builtin_plus_explicit_slot() {
    parse("<Router><Loader/><Brand/></Router>", SLOT);
}

#[test]
#[should_panic(expected = "Only one <Loader>")]
fn boundary_rejects_two_aliased_indicators() {
    parse("<Deferred><Brand/><Bar/></Deferred>", SLOT);
}

#[test]
fn split_is_a_literal_default_only_for_deferred_ordinary_routes() {
    let tree = parse(
        r#"<Router split=true>
            <Route path="/a"><Group/></Route>
            <Route path="/b" split=false/>
            <Route path="/c" deferred=false/>
            <Route default=true split=true/>
        </Router><Deferred split=true/><Group split=true/>"#,
        SLOT,
    );
    let roots = tree.get_root();
    let branches = &tree
        .get_node(&roots[0])
        .unwrap()
        .control_flow_settings
        .as_ref()
        .unwrap()
        .route_branches;
    let enabled = |i: usize| {
        tree.get_node(&branches[i].child_ids[0])
            .unwrap()
            .splits_subtree()
    };
    assert_eq!(
        [enabled(0), enabled(1), enabled(2), enabled(3)],
        [true, false, false, true]
    );
    assert!(tree.get_node(&roots[1]).unwrap().splits_subtree());
    assert!(!tree.get_node(&roots[2]).unwrap().splits_subtree());
}

#[test]
#[should_panic(expected = "split must be a boolean literal")]
fn split_rejects_dynamic_properties() {
    parse("<Deferred split={self.enabled}><Group/></Deferred>", SLOT);
}

#[test]
#[should_panic(expected = "split must be a boolean literal")]
fn split_rejects_dynamic_router_defaults() {
    parse(
        "<Router split={self.enabled}><Route default=true/></Router>",
        SLOT,
    );
}

#[test]
#[should_panic(expected = "split may only be declared once")]
fn split_rejects_duplicates() {
    parse(
        "<Router><Route default=true split=true split=false/></Router>",
        SLOT,
    );
}

#[test]
#[should_panic(expected = "requires deferred=true")]
fn synchronous_routes_cannot_request_network_code() {
    parse(
        "<Router><Route default=true split=true deferred=false/></Router>",
        SLOT,
    );
}
