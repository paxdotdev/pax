#![cfg(feature = "parsing")]

use pax_language::{parse_pax_str, Rule};
use pax_manifest::{parsing::*, *};
use std::collections::HashMap;

fn parse(source: &str, loader_path: &str) -> ComponentTemplate {
    let group = TypeId::build_singleton("test::Group", None);
    let mut context = TemplateNodeParseContext {
        template: ComponentTemplate::new(group.clone(), None),
        pascal_identifier_to_type_id_map: HashMap::from([
            ("Loader".into(), TypeId::build_singleton(loader_path, None)),
            (
                "Deferred".into(),
                TypeId::build_singleton("pax_std::core::deferred::Deferred", None),
            ),
            ("Group".into(), group),
        ]),
        route_branch_descriptors: HashMap::new(),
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
