use super::*;
use crate::split::SplitPlan;
use pax_language::{parse_pax_str, Rule};
use pax_manifest::{parsing::*, ComponentDefinition, RouteBranchDescriptor};
use std::collections::HashMap;

fn ty(label: &str) -> TypeId {
    TypeId::build_singleton(
        match label {
            "Loader" => "pax_std::core::deferred::Loader",
            "LoaderPax" => PAX,
            "LoaderBasic" => "pax_std::loading_screen::LoaderBasic",
            "Deferred" => "pax_std::core::deferred::Deferred",
            "Route" => "pax_std::core::router::Route",
            _ => return TypeId::build_singleton(&format!("crate::{label}"), None),
        },
        None,
    )
}

fn program(declarations: &[(&str, &str)]) -> PaxManifest {
    let mut result = PaxManifest {
        main_component_type_id: ty("Main"),
        components: BTreeMap::new(),
        type_table: Default::default(),
        assets_dirs: Vec::new(),
        engine_import_path: "pax_kit::pax_engine".into(),
    };
    let names = [
        "Loader",
        "LoaderPax",
        "LoaderBasic",
        "Deferred",
        "Route",
        "Boot",
        "Spinner",
        "Page",
        "Shared",
        "Demo",
        "Chart",
        "Card",
        "Main",
        "Preview",
        "Other",
    ];
    for name in names {
        let id = ty(name);
        let mut ctx = TemplateNodeParseContext {
            template: ComponentTemplate::new(id.clone(), None),
            pascal_identifier_to_type_id_map: names
                .iter()
                .map(|n| (n.to_string(), ty(n)))
                .collect(),
            route_branch_descriptors: HashMap::from([(
                ty("Route"),
                RouteBranchDescriptor {
                    path_property: "path".into(),
                    default_property: "default".into(),
                    modal: false,
                    deferred_property: Some("deferred".into()),
                },
            )]),
            content_properties: HashMap::new(),
        };
        if let Some((_, source)) = declarations.iter().find(|(key, _)| *key == name) {
            parse_template_from_component_definition_string(
                &mut ctx,
                source,
                parse_pax_str(Rule::pax_component_definition, source).unwrap(),
            );
        }
        result.components.insert(
            id.clone(),
            ComponentDefinition {
                has_root_initializer: false,
                defaults: Vec::new(),
                default_source: None,
                document: None,
                type_id: id,
                is_main_component: name == "Main",
                is_primitive: false,
                is_struct_only_component: false,
                module_path: String::new(),
                primitive_instance_import_path: None,
                template: Some(ctx.template),
                settings: None,
                timelines: vec![],
                camera: None,
                route_branch: None,
            },
        );
    }
    result
}

#[test]
fn root_router_and_route_choose_one_indicator_and_silence_is_explicit() {
    for (router, expected) in [("", true), ("<LoaderBasic/>", false), ("<Loader/>", false)] {
        let mut app = program(&[(
            "Main",
            &format!(
                r#"
            <LoaderPax/>
            <Router split=true>{router}
              <Route path="/"><Page/></Route>
              <Route path="/demo"><LoaderPax/><Demo/></Route>
              <Route path="/silent"><Loader/><Page/></Route>
              <Route path="/eager" split=false><LoaderPax/><Card/></Route>
              <Route path="/sync" deferred=false><Page/></Route>
              <Route path="/:id"><Page/></Route>
            </Router>"#
            ),
        )]);
        let roots = [ty("Main")];
        assert!(lower(&mut app, &roots).unwrap().is_none());
        let plan = SplitPlan::analyze(&app, &roots);
        let hints = WebDelivery::from_program(&app, &roots, None, Some(&plan));
        assert_eq!(hints.entries["/"].preview, expected);
        assert!(hints.entries["/demo"].preview);
        assert!(!hints.entries["/silent"].preview);
        assert!(hints.entries["/eager"].preview);
        assert!(hints.entries["/eager"].site.is_none());
        assert!(hints.entries["/demo"].site.is_some());
        assert!(!hints.entries.contains_key("/sync"));
        assert!(!hints.entries.contains_key("/:id"));
        assert!(!hints.application);
        assert!(!hints.preview);
        assert_eq!(
            app.components[&roots[0]]
                .template
                .as_ref()
                .unwrap()
                .get_root()
                .len(),
            1
        );
    }
}

#[test]
fn standalone_startup_screens_belong_to_the_selected_runnable() {
    let mut app = program(&[
        ("Main", "<Loader><Boot/></Loader><Page/>"),
        ("Boot", "<Spinner/>"),
        ("Page", "<Shared/>"),
        ("Spinner", "<Shared/>"),
        ("Other", "<LoaderBasic/><Chart/>"),
        ("Preview", "<Demo/>"),
    ]);
    let roots = [ty("Main"), ty("Other"), ty("Preview")];
    let startup = lower(&mut app, &roots).unwrap().unwrap();
    assert_eq!(
        startup.by_entry[&ty("Main").to_string()],
        ty("Boot").to_string()
    );
    assert_eq!(
        startup.by_entry[&ty("Other").to_string()],
        ty("LoaderBasic").to_string()
    );
    assert_eq!(startup.by_entry.len(), 2);
    for label in ["Boot", "Spinner", "LoaderBasic"] {
        assert!(startup.manifest.components.contains_key(&ty(label)));
        assert!(!app.components.contains_key(&ty(label)));
    }
    for label in ["Page", "Chart", "Main", "Preview", "Demo"] {
        assert!(!startup.manifest.components.contains_key(&ty(label)));
        assert!(app.components.contains_key(&ty(label)));
    }
    assert!(app.components.contains_key(&ty("Shared")));
    assert!(startup.manifest.components.contains_key(&ty("Shared")));
}

#[test]
fn reachability_keeps_indicator_dependencies_beside_their_owner_and_shares_exact_groups() {
    let mut app = program(&[
        (
            "Main",
            r#"<Deferred split=true><Shared/></Deferred><Shared/>
            <Router split=true>
                <Loader><Spinner/></Loader>
                <Route path="/"><Page/></Route>
                <Route path="/demo"><Demo/></Route>
            </Router>"#,
        ),
        (
            "Page",
            "<Card/><Deferred split=true><Loader><Boot/></Loader><Chart/></Deferred>",
        ),
        ("Demo", "<Card/><Shared/>"),
    ]);
    let roots = [ty("Main")];
    lower(&mut app, &roots).unwrap();
    // The same decisions must survive binary baking.
    let bytes = pax_manifest::binary::to_release_vec(&app).unwrap();
    let app = pax_manifest::binary::from_slice(&bytes).unwrap();
    let plan = SplitPlan::analyze(&app, &roots);
    let entries = WebDelivery::from_program(&app, &roots, None, Some(&plan)).entries;
    let home = entries["/"].site.unwrap();
    let demo = entries["/demo"].site.unwrap();
    assert_eq!(plan.sites.len(), 3);
    let eager = &plan.groups[&BTreeSet::new()];
    for label in ["Spinner", "Shared", "Loader", "Main", "Route"] {
        assert!(eager.contains(&ty(label)), "{label}");
    }
    let first = &plan.groups[&BTreeSet::from([home])];
    assert!(first.contains(&ty("Page")));
    assert!(first.contains(&ty("Boot")));
    assert!(!first.contains(&ty("Chart")));
    assert!(plan.groups[&BTreeSet::from([home, demo])].contains(&ty("Card")));
    let mut runtime = app.clone();
    let delivery = plan.partition(&mut runtime, &[]);
    assert_eq!(delivery.sites.len(), 3);
    assert!(!runtime.components.contains_key(&ty("Card")));
    assert!(runtime.components.contains_key(&ty("Spinner")));
}

#[test]
fn malformed_standalone_markers_are_rejected_before_linking() {
    for template in [
        "<LoaderPax/><LoaderBasic/>",
        "<Loader><Spinner/><Card/></Loader>",
        "<Loader><Spinner width=100%/></Loader>",
        "<Loader><Main/></Loader>",
    ] {
        assert!(
            lower(&mut program(&[("Main", template)]), &[ty("Main")]).is_err(),
            "{template}"
        );
    }
}

#[test]
fn partial_outlets_and_earlier_patterns_cannot_paint_a_misleading_splash() {
    let mut app = program(&[(
        "Main",
        r#"
        <Shared/>
        <Router split=true>
            <LoaderPax/>
            <Route path="/a/"><Card/></Route>
            <Route path="/:id"><LoaderBasic/><Demo/></Route>
            <Route path="/b"><Page/></Route>
        </Router>"#,
    )]);
    let roots = [ty("Main")];
    lower(&mut app, &roots).unwrap();
    let plan = SplitPlan::analyze(&app, &roots);
    let delivery = WebDelivery::from_program(&app, &roots, None, Some(&plan));
    assert!(!delivery.entries["/a"].preview);
    assert!(delivery.entries["/a"].site.is_some());
    assert!(!delivery.entries.contains_key("/b"));
}

#[test]
fn equivalent_bodies_share_a_transfer_without_sharing_their_bindings_or_loader() {
    let mut app = program(&[(
        "Main",
        r#"
        <Router split=true>
            <LoaderPax/>
            <Route path="/"><Page/></Route>
            <Route path="/quiet"><Loader/><Page/></Route>
        </Router>
    "#,
    )]);
    let roots = [ty("Main")];
    lower(&mut app, &roots).unwrap();
    let plan = SplitPlan::analyze(&app, &roots);
    let delivery = WebDelivery::from_program(&app, &roots, None, Some(&plan));
    assert_eq!(delivery.sites, 1);
    assert_eq!(plan.sites[0].len(), 2);
    assert_eq!(delivery.entries["/"].site, Some(0));
    assert_eq!(delivery.entries["/quiet"].site, Some(0));
    assert!(delivery.entries["/"].preview);
    assert!(!delivery.entries["/quiet"].preview);
}

#[test]
fn startup_and_nested_split_presentation_have_independent_dependencies() {
    let roots = [ty("Main")];
    let mut program = program(&[
        ("Main", "<Loader><Boot/></Loader><Page/>"),
        ("Boot", "<Spinner/>"),
        (
            "Page",
            "<Deferred split=true><LoaderBasic/><Chart/></Deferred>",
        ),
        ("Chart", "<Card/>"),
    ]);
    let screen = lower(&mut program, &roots).unwrap().unwrap();
    assert!(screen.manifest.components.contains_key(&ty("Spinner")));
    assert!(!screen.manifest.components.contains_key(&ty("Page")));
    assert!(!screen.manifest.components.contains_key(&ty("Chart")));
    assert!(!program.components.contains_key(&ty("Boot")));
    let plan = SplitPlan::analyze(&program, &roots);
    let delivery = WebDelivery::from_program(&program, &roots, Some(&screen), Some(&plan));
    assert!(delivery.application);
    assert_eq!(delivery.sites, 1);
    assert!(!delivery.preview);
    assert!(plan.groups[&BTreeSet::new()].contains(&ty("LoaderBasic")));
    assert_eq!(
        plan.groups[&BTreeSet::from([0])],
        BTreeSet::from([ty("Chart"), ty("Card")])
    );
}
