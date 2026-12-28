use crate::*;
use pax_language::interpreter::parse_pax_expression_from_pair;
use pax_language::{from_pax, parse_pax_expression, parse_pax_str, Pair, Pairs, Rule};
use pax_runtime_api::{CoercionRules, PaxValue, Size};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::Path;
use syn::{FnArg, ImplItem, ImplItemMethod, Item, Type, Visibility};

/// Parse template nodes out of a component-definition AST into a mutable template context.
pub fn parse_template_from_component_definition_string(
    ctx: &mut TemplateNodeParseContext,
    pax: &str,
    pax_component_definition: Pair<Rule>,
) {
    crate::document::validate_directives(pax_component_definition.clone(), pax)
        .unwrap_or_else(|error| panic!("{error}"));
    pax_component_definition
        .into_inner()
        .for_each(|pair| match pair.as_rule() {
            Rule::root_tag_pair => {
                recurse_visit_tag_pairs_for_template(
                    ctx,
                    pair.into_inner().next().unwrap(),
                    pax,
                    TreeLocation::Root,
                );
            }
            _ => {}
        });
}

/// Mutable state used while parsing template nodes for one component.
pub struct TemplateNodeParseContext {
    pub template: ComponentTemplate,
    pub pascal_identifier_to_type_id_map: HashMap<String, TypeId>,
    pub route_branch_descriptors: HashMap<TypeId, RouteBranchDescriptor>,
    pub content_properties: HashMap<TypeId, String>,
}

impl TemplateNodeParseContext {
    #[doc(hidden)]
    pub fn for_component(
        types: &TypeTable,
        tags: HashMap<String, TypeId>,
        route_branch_descriptors: HashMap<TypeId, RouteBranchDescriptor>,
        owner: TypeId,
        path: String,
    ) -> Self {
        // Scalar bodies occur only on matched tags. Unrelated declarations in
        // the larger application (vs. its loader) cannot affect this template.
        let content_properties = tags
            .iter()
            .filter_map(|(tag, binding)| {
                let id = matched_tag_type(tag, binding);
                let receiver = types
                    .get(&id)?
                    .property_definitions
                    .iter()
                    .find(|p| p.flags.is_content)?;
                Some((id, receiver.name.clone()))
            })
            .collect();
        Self {
            template: ComponentTemplate::new(owner, Some(path)),
            pascal_identifier_to_type_id_map: tags,
            route_branch_descriptors,
            content_properties,
        }
    }
}

fn matched_tag_type(tag: &str, binding: &TypeId) -> TypeId {
    TypeId::build_singleton(&binding.to_string(), Some(tag))
}

/// Identify explicitly declared scalar-body receivers for template parsing and
/// hot reload. These are compile-time declarations, not extra runtime values.
pub fn content_properties(types: &TypeTable) -> HashMap<TypeId, String> {
    types
        .iter()
        .filter_map(|(id, definition)| {
            definition
                .property_definitions
                .iter()
                .find(|p| p.flags.is_content)
                .map(|p| (id.clone(), p.name.clone()))
        })
        .collect()
}

/// Validate the shared Rust declaration contract used by both static analysis
/// and macro expansion. A receiver is one named `Property<String>` field on
/// a component or primitive, never a struct-only value or Rust-only field.
pub fn validate_content_receiver(
    fields: &syn::Fields,
    is_component: bool,
) -> Result<Option<String>, syn::Error> {
    let mut receiver = None;
    for field in fields {
        let attributes: Vec<_> = field
            .attrs
            .iter()
            .filter(|a| a.path.is_ident("pax"))
            .collect();
        let content = attributes.iter().any(|a| {
            a.parse_args::<syn::Ident>()
                .map(|i| i == "content")
                .unwrap_or(false)
        });
        if !content {
            continue;
        }
        let error = |message| syn::Error::new_spanned(field, message);
        if !is_component {
            return Err(error(
                "#[pax(content)] requires a component template or primitive",
            ));
        }
        if attributes.len() != 1 || receiver.is_some() {
            return Err(error(
                "declare exactly one #[pax(content)] receiver, without #[pax(rust)]",
            ));
        }
        let valid = match &field.ty {
            Type::Path(path) if path.qself.is_none() => path.path.segments.last().map(|segment| {
                segment.ident == "Property" && match &segment.arguments {
                    syn::PathArguments::AngleBracketed(args) if args.args.len() == 1 => matches!(args.args.first(), Some(syn::GenericArgument::Type(Type::Path(inner))) if inner.qself.is_none() && inner.path.segments.last().is_some_and(|s| s.ident == "String" && matches!(s.arguments, syn::PathArguments::None))),
                    _ => false,
                }
            }).unwrap_or(false),
            _ => false,
        };
        if !valid {
            return Err(error("#[pax(content)] requires Property<String>"));
        }
        receiver = Some(
            field
                .ident
                .as_ref()
                .ok_or_else(|| error("content receivers require named fields"))?
                .to_string(),
        );
    }
    Ok(receiver)
}

fn split_setting(settings: &Option<Vec<SettingElement>>) -> Option<&SettingElement> {
    let mut entries = settings
        .iter()
        .flatten()
        .filter(|s| matches!(s, SettingElement::Setting(key, _) if key.token_value == "split"));
    let value = entries.next()?;
    assert!(entries.next().is_none(), "split may only be declared once");
    assert!(
        matches!(
            value,
            SettingElement::Setting(_, ValueDefinition::LiteralValue(PaxValue::Bool(_)))
        ),
        "split must be a boolean literal (true or false)"
    );
    Some(value)
}

fn validate_loader_slot(ctx: &TemplateNodeParseContext, location: &TreeLocation, tag: &TypeId) {
    if !tag.is_loader_declaration() {
        return;
    }
    let parent = match location {
        // Startup declarations are resolved after the compiler has selected
        // the runnable roots. A built-in in a normal component is still UI.
        TreeLocation::Root => return,
        TreeLocation::Parent(id) if ctx.template.get_node(id).is_some_and(|node| node.type_id.accepts_loader_slot()) => id,
        _ if !tag.is_loader_slot() => return,
        _ => panic!("<Loader> must be a direct child of <Deferred>, <Router> or <Route>. Put conditions and custom components inside <Loader>."),
    };
    if ctx
        .template
        .get_children(parent)
        .into_iter()
        .flatten()
        .any(|id| {
            ctx.template
                .get_node(&id)
                .is_some_and(|node| node.type_id.is_loader_declaration())
        })
    {
        panic!("Only one <Loader>, <LoaderBasic> or <LoaderPax> is allowed per boundary. Combine its children inside one <Loader>.");
    }
}

fn recurse_visit_tag_pairs_for_template(
    ctx: &mut TemplateNodeParseContext,
    any_tag_pair: Pair<Rule>,
    pax: &str,
    location: TreeLocation,
) {
    match any_tag_pair.as_rule() {
        Rule::matched_tag => {
            //matched_tag => open_tag > pascal_identifier
            let matched_tag = any_tag_pair;
            let open_tag_pair = matched_tag.clone().into_inner().next().unwrap();
            let source_location = Some(pair_location(&open_tag_pair));
            let mut open_tag = open_tag_pair.into_inner();
            let pascal_identifier = open_tag.next().unwrap().as_str();
            let settings = parse_inline_attribute_from_final_pairs_of_tag(open_tag);
            let (settings, selector_info) =
                split_selector_bindings_from_inline_settings(source_location, settings);

            if pascal_identifier == "Router" {
                parse_router_matched_tag(ctx, matched_tag, pax, location, settings);
                return;
            }

            let mut template_node = TemplateNodeDefinition {
                type_id: matched_tag_type(
                    pascal_identifier,
                    ctx.pascal_identifier_to_type_id_map
                        .get(pascal_identifier)
                        .expect(&format!("Template key not found {}", &pascal_identifier)),
                ),
                settings,
                selector_info,
                body_property: None,
                raw_comment_string: None,
                control_flow_settings: None,
            };

            validate_loader_slot(ctx, &location, &template_node.type_id);
            if template_node.type_id.accepts_loader_slot() {
                split_setting(&template_node.settings);
            }
            let inner_nodes = matched_tag.clone().into_inner().nth(1).unwrap();
            if let Some(body) = inner_nodes
                .clone()
                .into_inner()
                .find(|p| p.as_rule() == Rule::node_inner_content)
            {
                lower_body(ctx, &mut template_node, body);
            }

            let id = match location {
                TreeLocation::Root => ctx.template.add_root_node_back(template_node),
                TreeLocation::Parent(id) => ctx.template.add_child_back(id, template_node),
            };

            //recurse into inner_nodes
            let prospective_inner_nodes = matched_tag.into_inner().nth(1).unwrap();
            match prospective_inner_nodes.as_rule() {
                Rule::inner_nodes => {
                    let inner_nodes = prospective_inner_nodes;
                    inner_nodes.into_inner().for_each(|sub_tag_pair| {
                        if sub_tag_pair.as_rule() == Rule::node_inner_content {
                            return;
                        }
                        recurse_visit_tag_pairs_for_template(
                            ctx,
                            sub_tag_pair,
                            pax,
                            TreeLocation::Parent(id.clone().get_template_node_id()),
                        );
                    })
                }
                _ => {
                    panic!("wrong prospective inner nodes (or nth)")
                }
            }
        }
        Rule::self_closing_tag => {
            let source_location = Some(pair_location(&any_tag_pair));
            let mut tag_pairs = any_tag_pair.into_inner();
            let pascal_identifier = tag_pairs.next().unwrap().as_str();

            if pascal_identifier == "Router" {
                parse_router_self_closing_tag(ctx, location);
                return;
            }

            let type_id = if let Some(type_id) =
                ctx.pascal_identifier_to_type_id_map.get(pascal_identifier)
            {
                type_id.clone()
            } else {
                TypeId::build_blank_component(pascal_identifier)
            };
            validate_loader_slot(ctx, &location, &type_id);
            let settings = parse_inline_attribute_from_final_pairs_of_tag(tag_pairs);
            let (settings, selector_info) =
                split_selector_bindings_from_inline_settings(source_location, settings);
            if type_id.accepts_loader_slot() {
                split_setting(&settings);
            }
            let template_node = TemplateNodeDefinition {
                type_id,
                settings,
                selector_info,
                body_property: None,
                raw_comment_string: None,
                control_flow_settings: None,
            };
            let _ = match location {
                TreeLocation::Root => ctx.template.add_root_node_back(template_node),
                TreeLocation::Parent(id) => ctx.template.add_child_back(id, template_node),
            };
        }
        Rule::statement_control_flow => {
            /* statement_control_flow = {(statement_if | statement_for | statement_slot)} */

            let any_tag_pair = any_tag_pair.into_inner().next().unwrap();
            let _template_node_definition = match any_tag_pair.as_rule() {
                Rule::statement_if => {
                    //`if` TemplateNodeDefinition
                    let template_node = TemplateNodeDefinition {
                        control_flow_settings: Some(ControlFlowSettingsDefinition::default()),
                        type_id: TypeId::build_if(),
                        settings: None,
                        selector_info: Default::default(),
                        body_property: None,
                        raw_comment_string: None,
                    };

                    let id = match location {
                        TreeLocation::Root => ctx.template.add_root_node_back(template_node),
                        TreeLocation::Parent(id) => ctx.template.add_child_back(id, template_node),
                    };
                    let if_node_id = id.get_template_node_id();
                    let mut first_condition_expression = None;
                    let mut conditional_branches = Vec::new();

                    for branch in any_tag_pair.into_inner() {
                        let branch_rule = branch.as_rule();
                        let mut branch_inner = branch.into_inner();
                        let (branch_kind, condition_expression, prospective_inner_nodes) =
                            match branch_rule {
                                Rule::statement_if_branch => {
                                    let expression_body = branch_inner.next().unwrap();
                                    let expression_info = ExpressionInfo::new(
                                        parse_pax_expression(expression_body.as_str()).unwrap(),
                                    );
                                    (
                                        ControlFlowConditionalBranchKind::If,
                                        Some(expression_info),
                                        branch_inner.next(),
                                    )
                                }
                                Rule::statement_else_if_branch => {
                                    let expression_body = branch_inner.next().unwrap();
                                    let expression_info = ExpressionInfo::new(
                                        parse_pax_expression(expression_body.as_str()).unwrap(),
                                    );
                                    (
                                        ControlFlowConditionalBranchKind::ElseIf,
                                        Some(expression_info),
                                        branch_inner.next(),
                                    )
                                }
                                Rule::statement_else_branch => (
                                    ControlFlowConditionalBranchKind::Else,
                                    None,
                                    branch_inner.next(),
                                ),
                                _ => unreachable!("Parsing error: {:?}", branch_rule),
                            };

                        if first_condition_expression.is_none() {
                            first_condition_expression = condition_expression.clone();
                        }

                        let existing_children_count = ctx
                            .template
                            .get_children(&if_node_id)
                            .unwrap_or_default()
                            .len();

                        if let Some(inner_nodes) = prospective_inner_nodes {
                            inner_nodes.into_inner().for_each(|sub_tag_pair| {
                                recurse_visit_tag_pairs_for_template(
                                    ctx,
                                    sub_tag_pair,
                                    pax,
                                    TreeLocation::Parent(if_node_id.clone()),
                                );
                            })
                        }

                        let child_ids = ctx
                            .template
                            .get_children(&if_node_id)
                            .unwrap_or_default()
                            .into_iter()
                            .skip(existing_children_count)
                            .collect();
                        conditional_branches.push(ControlFlowConditionalBranchDefinition {
                            branch_kind,
                            condition_expression,
                            child_ids,
                        });
                    }

                    let mut if_node = ctx.template.get_node(&if_node_id).unwrap().clone();
                    if let Some(control_flow_settings) = &mut if_node.control_flow_settings {
                        control_flow_settings.condition_expression = first_condition_expression;
                        control_flow_settings.conditional_branches = conditional_branches;
                    }
                    ctx.template.set_node(if_node_id, if_node);
                }
                Rule::statement_for => {
                    let mut cfavd = ControlFlowSettingsDefinition::default();
                    let mut for_statement = any_tag_pair.clone().into_inner();
                    let mut predicate_declaration = for_statement.next().unwrap().into_inner();

                    if predicate_declaration.clone().count() > 1 {
                        //tuple, like the `elem, i` in `for (elem, i) in self.some_list`
                        let elem = predicate_declaration.next().unwrap();
                        let index = predicate_declaration.next().unwrap();
                        cfavd.repeat_predicate_definition =
                            Some(ControlFlowRepeatPredicateDefinition::ElemIdIndexId(
                                elem.as_str().to_owned(),
                                index.as_str().to_owned(),
                            ));
                    } else {
                        let elem = predicate_declaration.next().unwrap();
                        //single identifier, like the `elem` in `for elem in self.some_list`
                        cfavd.repeat_predicate_definition = Some(
                            ControlFlowRepeatPredicateDefinition::ElemId(elem.as_str().to_owned()),
                        );
                    }

                    let mut prospective_inner_nodes = None;
                    for for_statement_child in for_statement {
                        match for_statement_child.as_rule() {
                            Rule::statement_for_source => {
                                let inner_source = for_statement_child.into_inner().next().unwrap();
                                /* statement_for_source = { xo_range | xo_symbol } */
                                let repeat_source_definition = ExpressionInfo::new(
                                    parse_pax_expression(inner_source.as_str()).unwrap(),
                                );
                                cfavd.repeat_source_expression = Some(repeat_source_definition);
                            }
                            Rule::statement_for_key => {
                                let key_expression =
                                    for_statement_child.into_inner().next().unwrap();
                                cfavd.repeat_key_expression = Some(ExpressionInfo::new(
                                    parse_pax_expression(key_expression.as_str()).unwrap(),
                                ));
                            }
                            Rule::inner_nodes => {
                                prospective_inner_nodes = Some(for_statement_child);
                            }
                            _ => unreachable!(),
                        }
                    }

                    //`for` TemplateNodeDefinition
                    let template_node = TemplateNodeDefinition {
                        type_id: TypeId::build_repeat(),
                        control_flow_settings: Some(cfavd),
                        settings: None,
                        selector_info: Default::default(),
                        body_property: None,
                        raw_comment_string: None,
                    };

                    let id = match location {
                        TreeLocation::Root => ctx.template.add_root_node_back(template_node),
                        TreeLocation::Parent(id) => ctx.template.add_child_back(id, template_node),
                    };

                    if let Some(inner_nodes) = prospective_inner_nodes {
                        inner_nodes.into_inner().for_each(|sub_tag_pair| {
                            recurse_visit_tag_pairs_for_template(
                                ctx,
                                sub_tag_pair,
                                pax,
                                TreeLocation::Parent(id.clone().get_template_node_id()),
                            );
                        })
                    }
                }
                Rule::statement_slot => {
                    let mut statement_slot = any_tag_pair.into_inner();
                    let slot_expression = statement_slot.next().map(|expression_body| {
                        ExpressionInfo::new(parse_pax_expression(expression_body.as_str()).unwrap())
                    });
                    let template_node = TemplateNodeDefinition {
                        control_flow_settings: Some(ControlFlowSettingsDefinition {
                            condition_expression: None,
                            slot_index_expression: slot_expression,
                            repeat_predicate_definition: None,
                            repeat_source_expression: None,
                            repeat_key_expression: None,
                            conditional_branches: vec![],
                            route_branches: vec![],
                        }),
                        type_id: TypeId::build_slot(),
                        settings: None,
                        selector_info: Default::default(),
                        body_property: None,
                        raw_comment_string: None,
                    };

                    let _ = match location {
                        TreeLocation::Root => ctx.template.add_root_node_back(template_node),
                        TreeLocation::Parent(id) => ctx.template.add_child_back(id, template_node),
                    };
                }
                _ => {
                    unreachable!("Parsing error: {:?}", any_tag_pair.as_rule());
                }
            };
        }
        Rule::comment => {
            let template_node = TemplateNodeDefinition {
                control_flow_settings: None,
                type_id: TypeId::build_comment(),
                settings: None,
                selector_info: Default::default(),
                body_property: None,
                raw_comment_string: Some(any_tag_pair.as_str().to_string()),
            };
            let _ = match location {
                TreeLocation::Root => ctx.template.add_root_node_back(template_node),
                TreeLocation::Parent(id) => ctx.template.add_child_back(id, template_node),
            };
        }
        Rule::node_inner_content => {
            panic!("scalar text requires an element with a #[pax(content)] receiving property");
        }
        _ => {
            unreachable!("Parsing error: {:?}", any_tag_pair.as_rule());
        }
    }
}

fn lower_body(ctx: &TemplateNodeParseContext, node: &mut TemplateNodeDefinition, body: Pair<Rule>) {
    let location = pair_location(&body);
    let fail = |message: &str| -> ! {
        panic!(
            "{}:{}: {message}",
            location.start_line_col.0 + 1,
            location.start_line_col.1 + 1
        )
    };
    let value = body.into_inner().next().unwrap();
    let value = match value.as_rule() {
        Rule::body_text => match pax_language::text::decode_body_text(value.as_str()) {
            Ok(Some(text)) => ValueDefinition::LiteralValue(PaxValue::String(text)),
            Ok(None) => return,
            Err(error) => fail(&error.to_string()),
        },
        Rule::body_expression => {
            let expression = value
                .into_inner()
                .next()
                .unwrap()
                .into_inner()
                .next()
                .unwrap();
            ValueDefinition::Expression(ExpressionInfo::new(
                parse_pax_expression_from_pair(expression).unwrap(),
            ))
        }
        _ => unreachable!(),
    };
    let Some(property) = ctx.content_properties.get(&node.type_id) else {
        fail("this component has no #[pax(content)] Property<String> receiver; use child components or declare a receiver");
    };
    let settings = node.settings.get_or_insert_with(Vec::new);
    if let Some(token) = settings.iter().find_map(|setting| match setting {
        SettingElement::Setting(token, _) if &token.token_value == property => Some(token),
        _ => None,
    }) {
        fail(&format!(
            "body content duplicates inline property `{property}` at {:?}; provide it once",
            token.token_location
        ));
    }
    settings.push(SettingElement::Setting(
        Token::new(property.clone(), location),
        value,
    ));
    node.body_property = Some(property.clone());
}

fn parse_router_matched_tag(
    ctx: &mut TemplateNodeParseContext,
    matched_tag: Pair<Rule>,
    pax: &str,
    location: TreeLocation,
    settings: Option<Vec<SettingElement>>,
) {
    let split = split_setting(&settings);
    let is_preflight = |s: &SettingElement| matches!(s, SettingElement::Setting(key, _) if key.token_value == "preflight");
    let mut defaults = settings.iter().flatten().filter(|s| is_preflight(s));
    let preflight = defaults.next();
    assert!(
        defaults.next().is_none(),
        "Router preflight may only be declared once"
    );
    let template_node = TemplateNodeDefinition {
        type_id: TypeId::build_router(),
        settings: None,
        selector_info: Default::default(),
        body_property: None,
        raw_comment_string: None,
        control_flow_settings: Some(ControlFlowSettingsDefinition::default()),
    };

    let id = match location {
        TreeLocation::Root => ctx.template.add_root_node_back(template_node),
        TreeLocation::Parent(id) => ctx.template.add_child_back(id, template_node),
    };
    let router_node_id = id.get_template_node_id();
    let prospective_inner_nodes = matched_tag.into_inner().nth(1).unwrap();
    let mut route_branches = Vec::new();

    match prospective_inner_nodes.as_rule() {
        Rule::inner_nodes => {
            for sub_tag_pair in prospective_inner_nodes.into_inner() {
                match sub_tag_pair.as_rule() {
                    Rule::matched_tag | Rule::self_closing_tag => {
                        let matched = sub_tag_pair.as_rule() == Rule::matched_tag;
                        let first = sub_tag_pair.clone().into_inner().next().unwrap();
                        let name = if matched {
                            first.into_inner().next().unwrap()
                        } else {
                            first
                        }
                        .as_str();
                        let ty = type_id_for_pascal(ctx, name);
                        if ty.is_loader_declaration() {
                            // Keep the template once, outside the route index space.
                            recurse_visit_tag_pairs_for_template(
                                ctx,
                                sub_tag_pair,
                                pax,
                                TreeLocation::Parent(router_node_id.clone()),
                            );
                            continue;
                        }
                        let descriptor = route_branch_descriptor_for_pascal(ctx, name)
                            .unwrap_or_else(|| {
                                panic!("Router expects direct route branch children or one loader")
                            });
                        let branch = if matched {
                            parse_route_branch_from_matched_tag(
                                ctx,
                                sub_tag_pair,
                                pax,
                                &router_node_id,
                                name,
                                &descriptor,
                            )
                        } else {
                            parse_route_branch_from_self_closing_tag(
                                ctx,
                                sub_tag_pair,
                                &router_node_id,
                                name,
                                &descriptor,
                            )
                        };
                        // Lower into the ordinary Route property so expressions and
                        // literal 0ms use the same path in debug and baked cartridges.
                        if ty.accepts_loader_slot() {
                            let id = &branch.child_ids[0];
                            let mut route = ctx.template.get_node(id).unwrap().clone();
                            let local = split_setting(&route.settings);
                            if !branch.deferred && route.splits_subtree() {
                                panic!("Route split=true requires deferred=true");
                            }
                            let inherited = split.filter(|_| local.is_none() && branch.deferred);
                            let settings = route.settings.get_or_insert_with(Vec::new);
                            if let Some(value) = inherited {
                                settings.push(value.clone());
                            }
                            if let Some(value) =
                                preflight.filter(|_| !settings.iter().any(is_preflight))
                            {
                                settings.push(value.clone());
                            }
                            ctx.template.set_node(id.clone(), route);
                        }
                        route_branches.push(branch);
                    }
                    Rule::comment => recurse_visit_tag_pairs_for_template(
                        ctx,
                        sub_tag_pair,
                        pax,
                        TreeLocation::Parent(router_node_id.clone()),
                    ),
                    _ => panic!("Router expects direct route branch children"),
                }
            }
        }
        _ => panic!("wrong prospective inner nodes (or nth)"),
    }

    let mut router_node = ctx.template.get_node(&router_node_id).unwrap().clone();
    if let Some(control_flow_settings) = &mut router_node.control_flow_settings {
        control_flow_settings.route_branches = route_branches;
    }
    ctx.template.set_node(router_node_id, router_node);
}

fn parse_router_self_closing_tag(ctx: &mut TemplateNodeParseContext, location: TreeLocation) {
    let template_node = TemplateNodeDefinition {
        type_id: TypeId::build_router(),
        settings: None,
        selector_info: Default::default(),
        body_property: None,
        raw_comment_string: None,
        control_flow_settings: Some(ControlFlowSettingsDefinition::default()),
    };

    match location {
        TreeLocation::Root => {
            ctx.template.add_root_node_back(template_node);
        }
        TreeLocation::Parent(id) => {
            ctx.template.add_child_back(id, template_node);
        }
    };
}

fn route_branch_descriptor_for_pascal(
    ctx: &TemplateNodeParseContext,
    pascal_identifier: &str,
) -> Option<RouteBranchDescriptor> {
    ctx.pascal_identifier_to_type_id_map
        .get(pascal_identifier)
        .and_then(|type_id| ctx.route_branch_descriptors.get(type_id))
        .cloned()
}

fn type_id_for_pascal(ctx: &TemplateNodeParseContext, pascal_identifier: &str) -> TypeId {
    ctx.pascal_identifier_to_type_id_map
        .get(pascal_identifier)
        .cloned()
        .unwrap_or_else(|| TypeId::build_blank_component(pascal_identifier))
}

fn parse_route_branch_from_matched_tag(
    ctx: &mut TemplateNodeParseContext,
    matched_tag: Pair<Rule>,
    pax: &str,
    router_node_id: &TemplateNodeId,
    route_tag: &str,
    descriptor: &RouteBranchDescriptor,
) -> ControlFlowRouteBranchDefinition {
    let open_tag_pair = matched_tag.clone().into_inner().next().unwrap();
    let source_location = Some(pair_location(&open_tag_pair));
    let mut open_tag = open_tag_pair.into_inner();
    let _ = open_tag.next().unwrap();
    let route_settings = parse_inline_attribute_from_final_pairs_of_tag(open_tag);
    let (route_settings, selector_info) =
        split_selector_bindings_from_inline_settings(source_location, route_settings);

    let template_node = TemplateNodeDefinition {
        type_id: type_id_for_pascal(ctx, route_tag),
        settings: route_settings.clone(),
        selector_info,
        body_property: None,
        raw_comment_string: None,
        control_flow_settings: None,
    };
    let route_node_id = ctx
        .template
        .add_child_back(router_node_id.clone(), template_node)
        .get_template_node_id();

    if let Some(inner_nodes) = matched_tag.into_inner().nth(1) {
        inner_nodes.into_inner().for_each(|sub_tag_pair| {
            recurse_visit_tag_pairs_for_template(
                ctx,
                sub_tag_pair,
                pax,
                TreeLocation::Parent(route_node_id.clone()),
            );
        });
    }

    parse_route_branch_settings(descriptor, route_settings, vec![route_node_id])
}

fn parse_route_branch_from_self_closing_tag(
    ctx: &mut TemplateNodeParseContext,
    self_closing_tag: Pair<Rule>,
    router_node_id: &TemplateNodeId,
    route_tag: &str,
    descriptor: &RouteBranchDescriptor,
) -> ControlFlowRouteBranchDefinition {
    let source_location = Some(pair_location(&self_closing_tag));
    let mut tag_pairs = self_closing_tag.into_inner();
    let _ = tag_pairs.next().unwrap();
    let route_settings = parse_inline_attribute_from_final_pairs_of_tag(tag_pairs);
    let (route_settings, selector_info) =
        split_selector_bindings_from_inline_settings(source_location, route_settings);

    let template_node = TemplateNodeDefinition {
        type_id: type_id_for_pascal(ctx, route_tag),
        settings: route_settings.clone(),
        selector_info,
        body_property: None,
        raw_comment_string: None,
        control_flow_settings: None,
    };
    let route_node_id = ctx
        .template
        .add_child_back(router_node_id.clone(), template_node)
        .get_template_node_id();

    parse_route_branch_settings(descriptor, route_settings, vec![route_node_id])
}

fn parse_route_branch_settings(
    descriptor: &RouteBranchDescriptor,
    settings: Option<Vec<SettingElement>>,
    child_ids: Vec<TemplateNodeId>,
) -> ControlFlowRouteBranchDefinition {
    let mut path = None;
    let mut is_default = false;
    let mut deferred = None;
    let mut metadata = None;

    for setting in settings.unwrap_or_default() {
        let SettingElement::Setting(token, value) = setting else {
            continue;
        };

        match token.token_value.as_str() {
            key if key == descriptor.path_property => {
                path = Some(parse_route_path_setting(&value));
            }
            key if key == descriptor.default_property => {
                is_default = parse_route_default_setting(&value);
            }
            key if descriptor.deferred_property.as_deref() == Some(key) => {
                let ValueDefinition::LiteralValue(PaxValue::Bool(value)) = value else {
                    panic!("route branch {key} must be a boolean literal");
                };
                if deferred.replace(value).is_some() {
                    panic!("route branch {key} may only be declared once");
                }
            }
            "metadata" => {
                if metadata.is_some() {
                    panic!("Route metadata may only be declared once");
                }
                metadata = Some(parse_route_metadata_setting(&value));
            }
            _ => {}
        }
    }

    if is_default && path.is_some() {
        panic!("default route branch cannot also declare path");
    }

    if !is_default && path.is_none() {
        panic!("route branch requires path or default=true");
    }
    if is_default
        && metadata
            .as_ref()
            .map(|metadata| metadata.index)
            .unwrap_or(false)
    {
        panic!("default Route metadata cannot set index: true");
    }

    ControlFlowRouteBranchDefinition {
        path,
        default: is_default,
        modal: descriptor.modal,
        deferred: !descriptor.modal && deferred.unwrap_or(descriptor.deferred_property.is_some()),
        child_ids,
        metadata,
    }
}

fn parse_route_path_setting(value: &ValueDefinition) -> String {
    match value {
        ValueDefinition::LiteralValue(PaxValue::String(path)) => {
            if path.is_empty() {
                panic!("route branch path must not be empty");
            }
            path.clone()
        }
        _ => panic!("route branch path must be a string literal"),
    }
}

fn parse_route_default_setting(value: &ValueDefinition) -> bool {
    match value {
        ValueDefinition::LiteralValue(PaxValue::Bool(value)) => *value,
        _ => panic!("route branch default must be a boolean literal"),
    }
}

fn parse_route_metadata_setting(value: &ValueDefinition) -> RouteMetadataDefinition {
    let ValueDefinition::Block(block) = value else {
        panic!("Route metadata must be a RouteMetadata literal object");
    };
    let Some(type_name) = block
        .explicit_type_pascal_identifier
        .as_ref()
        .map(|token| token.token_value.as_str())
    else {
        panic!("Route metadata must use RouteMetadata {{ ... }}");
    };
    if type_name != "RouteMetadata" {
        panic!("Route metadata must use RouteMetadata {{ ... }}");
    }

    let mut title = None;
    let mut description = None;
    let mut index = None;
    let mut social_image = None;
    let mut social_image_alt = None;
    let mut markdown = None;

    for element in &block.elements {
        let SettingElement::Setting(token, value) = element else {
            continue;
        };
        match token.token_value.as_str() {
            "title" => {
                set_route_metadata_field(
                    &mut title,
                    parse_route_metadata_string(value, "title"),
                    "title",
                );
            }
            "description" => {
                set_route_metadata_field(
                    &mut description,
                    parse_route_metadata_string(value, "description"),
                    "description",
                );
            }
            "index" => {
                set_route_metadata_field(
                    &mut index,
                    parse_route_metadata_bool(value, "index"),
                    "index",
                );
            }
            "social_image" => {
                set_route_metadata_field(
                    &mut social_image,
                    parse_route_metadata_string(value, "social_image"),
                    "social_image",
                );
            }
            "markdown" => set_route_metadata_field(
                &mut markdown,
                parse_route_metadata_string(value, "markdown"),
                "markdown",
            ),
            "social_image_alt" => {
                set_route_metadata_field(
                    &mut social_image_alt,
                    parse_route_metadata_string(value, "social_image_alt"),
                    "social_image_alt",
                );
            }
            other => panic!("Unsupported RouteMetadata field {other}"),
        }
    }

    if social_image.is_some() && social_image_alt.is_none() {
        panic!("RouteMetadata social_image requires social_image_alt");
    }
    if social_image.is_none() && social_image_alt.is_some() {
        panic!("RouteMetadata social_image_alt requires social_image");
    }

    RouteMetadataDefinition {
        title: title.unwrap_or_else(|| panic!("RouteMetadata requires title")),
        description: description.unwrap_or_else(|| panic!("RouteMetadata requires description")),
        index: index.unwrap_or_else(|| panic!("RouteMetadata requires index")),
        social_image,
        social_image_alt,
        markdown,
    }
}

fn parse_route_metadata_string(value: &ValueDefinition, field: &str) -> String {
    match value {
        ValueDefinition::LiteralValue(PaxValue::String(value)) if !value.trim().is_empty() => {
            value.clone()
        }
        _ => panic!("RouteMetadata {field} must be a non-empty string literal"),
    }
}

fn set_route_metadata_field<T>(slot: &mut Option<T>, value: T, field: &str) {
    if slot.replace(value).is_some() {
        panic!("RouteMetadata {field} may only be declared once");
    }
}

fn parse_route_metadata_bool(value: &ValueDefinition, field: &str) -> bool {
    match value {
        ValueDefinition::LiteralValue(PaxValue::Bool(value)) => *value,
        _ => panic!("RouteMetadata {field} must be a boolean literal"),
    }
}

fn parse_literal_function(literal_function_full: Pair<Rule>) -> Token {
    let literal_function = literal_function_full.clone().into_inner().next().unwrap();

    let location_info = pair_location(&literal_function);
    let literal_function_token = Token::new(literal_function.as_str().to_string(), location_info);
    literal_function_token
}

fn parse_event_id(event_id_full: Pair<Rule>) -> Token {
    let event_id = event_id_full.clone().into_inner().next().unwrap();

    let event_id_location = pair_location(&event_id);
    let event_id_token = Token::new(event_id.as_str().to_string(), event_id_location);
    event_id_token
}

fn parse_transition_id(transition_id_full: Pair<Rule>) -> Token {
    let location_info = pair_location(&transition_id_full);
    Token::new(
        transition_id_full
            .as_str()
            .trim_start_matches('@')
            .to_string(),
        location_info,
    )
}

fn parse_inline_attribute_from_final_pairs_of_tag(
    final_pairs_of_tag: Pairs<Rule>,
) -> Option<Vec<SettingElement>> {
    let vec: Vec<SettingElement> = final_pairs_of_tag
        .flat_map(|attribute_key_value_pair| {
            match attribute_key_value_pair
                .clone()
                .into_inner()
                .next()
                .unwrap()
                .as_rule()
            {
                Rule::double_binding => {
                    let mut kv = attribute_key_value_pair.into_inner();
                    let mut double_binding = kv.next().unwrap().into_inner();

                    let setting: Pair<Rule> = double_binding.next().unwrap();
                    let property = double_binding.next().unwrap();
                    let setting_location = pair_location(&setting);
                    let setting_token = Token::new(setting.as_str().to_string(), setting_location);

                    vec![SettingElement::Setting(
                        setting_token,
                        ValueDefinition::DoubleBinding(PaxIdentifier::new(property.as_str())),
                    )]
                }
                Rule::attribute_event_binding => {
                    // attribute_event_binding = {event_id ~ "=" ~ literal_function}
                    let mut kv = attribute_key_value_pair.into_inner();
                    let mut attribute_event_binding = kv.next().unwrap().into_inner();

                    let event_id_token = parse_event_id(attribute_event_binding.next().unwrap());

                    let literal_function = attribute_event_binding.next().unwrap().as_str();
                    vec![SettingElement::Setting(
                        event_id_token,
                        ValueDefinition::EventBindingTarget(PaxIdentifier::new(literal_function)),
                    )]
                }
                Rule::attribute_transition_binding => {
                    let mut kv = attribute_key_value_pair.into_inner();
                    let mut attribute_transition_binding = kv.next().unwrap().into_inner();

                    let transition_id_token =
                        parse_transition_id(attribute_transition_binding.next().unwrap());
                    let transition_value = attribute_transition_binding
                        .next()
                        .unwrap()
                        .into_inner()
                        .next()
                        .unwrap();
                    let transition_value_definition = match transition_value.as_rule() {
                        Rule::literal_function => {
                            let token = parse_literal_function(transition_value);
                            ValueDefinition::Identifier(PaxIdentifier::new(&token.token_value))
                        }
                        Rule::transition_inline_timeline_value => ValueDefinition::Block(
                            derive_inline_transition_timeline_block(transition_value),
                        ),
                        _ => unreachable!(
                            "Unexpected transition binding value: {:?}",
                            transition_value.as_rule()
                        ),
                    };

                    vec![SettingElement::Setting(
                        transition_id_token,
                        transition_value_definition,
                    )]
                }
                Rule::class_attribute => {
                    let class_attribute = attribute_key_value_pair.into_inner().next().unwrap();
                    let key_location = pair_location(&class_attribute);
                    let class_value = class_attribute.into_inner().next().unwrap();
                    let value = class_value.into_inner().next().unwrap();
                    let value_definition = match value.as_rule() {
                        Rule::string | Rule::class_string_list => ValueDefinition::LiteralValue(
                            from_pax(value.as_str()).expect("class literals must be strings"),
                        ),
                        Rule::expression_body => parse_value_definition(value),
                        _ => unreachable!("unexpected class value"),
                    };
                    vec![SettingElement::Setting(
                        Token::new("class".to_string(), key_location),
                        value_definition,
                    )]
                }
                _ => {
                    //Vanilla `key=value` setting pair

                    let mut kv = attribute_key_value_pair.into_inner();
                    let key = kv.next().unwrap();
                    let key_location = pair_location(&key);
                    let key_token = Token::new(key.as_str().to_string(), key_location);
                    let value_outer =
                        kv.next()
                            .expect(&format!("key: {}, kvs: {}", key.as_str(), kv));
                    let value = value_outer.clone().into_inner().next().expect(&format!(
                        "key: {}, value: {}",
                        key.as_str(),
                        value_outer.as_str()
                    ));
                    let value_definition = parse_value_definition(value);
                    vec![SettingElement::Setting(key_token, value_definition)]
                }
            }
        })
        .collect();

    if vec.len() > 0 {
        Some(vec)
    } else {
        None
    }
}

fn split_selector_bindings_from_inline_settings(
    source_location: Option<LocationInfo>,
    mut settings: Option<Vec<SettingElement>>,
) -> (Option<Vec<SettingElement>>, TemplateNodeSelectorInfo) {
    let selector_info = TemplateNodeSelectorInfo::from_inline_settings(source_location, &settings);
    if let Some(settings) = &mut settings {
        settings.retain(|setting| {
            !matches!(setting, SettingElement::Setting(token, _) if token.token_value == "class")
        });
        if settings.is_empty() {
            return (None, selector_info);
        }
    }
    (settings, selector_info)
}

pub fn parse_value_definition(value: Pair<Rule>) -> ValueDefinition {
    match value.as_rule() {
        Rule::template_list_value
        | Rule::expression_wrapped
        | Rule::timeline_keyframe_value
        | Rule::timeline_block_setting_value
        | Rule::gradient_shape_setting_value
        | Rule::gradient_stop_value => parse_value_definition(value.into_inner().next().unwrap()),
        Rule::timeline_symbol => ValueDefinition::Identifier(PaxIdentifier::new(value.as_str())),
        Rule::timeline_inline_value => {
            let timeline_track = value.into_inner().next().unwrap();
            ValueDefinition::Timeline(derive_timeline_track_definition(timeline_track))
        }
        Rule::gradient_inline_value => ValueDefinition::Gradient(derive_gradient_definition(value)),
        Rule::literal_value => {
            let inner = value.into_inner().next().unwrap();
            match inner.as_rule() {
                Rule::literal_list => {
                    let entries: Vec<_> = inner.into_inner().map(parse_value_definition).collect();
                    if entries
                        .iter()
                        .all(|v| matches!(v, ValueDefinition::LiteralValue(_)))
                    {
                        ValueDefinition::LiteralValue(PaxValue::Vec(
                            entries
                                .into_iter()
                                .map(|v| {
                                    let ValueDefinition::LiteralValue(v) = v else {
                                        unreachable!()
                                    };
                                    v
                                })
                                .collect(),
                        ))
                    } else {
                        ValueDefinition::List(entries)
                    }
                }
                Rule::literal_object => {
                    let has_explicit_type = inner
                        .clone()
                        .into_inner()
                        .next()
                        .map(|pair| pair.as_rule() == Rule::pascal_identifier)
                        .unwrap_or(false);
                    if has_explicit_type {
                        return ValueDefinition::Block(
                            derive_value_definition_from_literal_object_pair(inner),
                        );
                    }
                    let literal = from_pax(inner.as_str());
                    match literal {
                        Ok(value) => ValueDefinition::LiteralValue(value),
                        Err(_) => ValueDefinition::Block(
                            derive_value_definition_from_literal_object_pair(inner),
                        ),
                    }
                }
                _ => {
                    let literal = from_pax(inner.as_str())
                        .expect(&format!("Unable to parse literal: {:?}", inner));
                    ValueDefinition::LiteralValue(literal)
                }
            }
        }
        Rule::expression_body => {
            let expression =
                parse_pax_expression_from_pair(value).expect("Unable to parse expression");
            ValueDefinition::Expression(ExpressionInfo::new(expression))
        }
        Rule::identifier => {
            let identifier = PaxIdentifier::new(value.as_str());
            ValueDefinition::Identifier(identifier)
        }
        _ => {
            unreachable!(
                "Unexpected attribute value pair rule: {:?}",
                value.as_rule()
            );
        }
    }
}

fn parse_gradient_stop_marker(marker: Pair<Rule>) -> Size {
    match marker.as_rule() {
        Rule::gradient_stop_marker => {
            parse_gradient_stop_marker(marker.into_inner().next().unwrap())
        }
        Rule::literal_number_with_unit => {
            let literal = from_pax(marker.as_str())
                .expect("gradient stop positions must be valid Pax size literals");
            Size::try_coerce(literal).expect("gradient stop positions must use px or % units")
        }
        _ => unreachable!(
            "Unexpected gradient stop marker rule: {:?}",
            marker.as_rule()
        ),
    }
}

fn derive_gradient_stop_definition(gradient_stop: Pair<Rule>) -> GradientStopDefinition {
    let mut pairs = gradient_stop.into_inner();
    let position = parse_gradient_stop_marker(pairs.next().unwrap());
    let color = parse_value_definition(pairs.next().unwrap());
    GradientStopDefinition { position, color }
}

fn derive_gradient_shape_definition(gradient_shape_block: Pair<Rule>) -> GradientShapeDefinition {
    let mut pairs = gradient_shape_block.into_inner();
    let shape_key = pairs.next().unwrap();
    let shape_settings = pairs.next().unwrap();

    let mut start = None;
    let mut end = None;
    let mut radius = None;
    let mut rows = None;

    for setting in shape_settings.into_inner() {
        match setting.as_rule() {
            Rule::gradient_shape_setting => {
                let mut setting_pairs = setting.into_inner();
                let key = setting_pairs.next().unwrap().into_inner().next().unwrap();
                let value = parse_value_definition(setting_pairs.next().unwrap());
                match key.as_str() {
                    "rows" => {
                        assert!(rows.is_none(), "mesh gradients accept `rows` only once");
                        rows = Some(Box::new(value));
                    }
                    "start" => start = Some(Box::new(value)),
                    "end" => end = Some(Box::new(value)),
                    "radius" => radius = Some(Box::new(value)),
                    unknown => panic!(
                        "Unsupported {} gradient setting `{}`",
                        shape_key.as_str(),
                        unknown
                    ),
                }
            }
            Rule::comment => {}
            _ => unreachable!(
                "Unexpected gradient shape setting rule: {:?}",
                setting.as_rule()
            ),
        }
    }

    match shape_key.as_str() {
        "mesh" => {
            assert!(
                start.is_none() && end.is_none() && radius.is_none(),
                "mesh gradients accept only `rows`"
            );
            let rows = rows.expect("mesh gradients require `rows`");
            validate_static_mesh_rows(&rows);
            GradientShapeDefinition::Mesh { rows }
        }
        "linear" => {
            assert!(rows.is_none(), "linear gradients do not support `rows`");
            if radius.is_some() {
                panic!("linear gradients do not support `radius`");
            }
            GradientShapeDefinition::Linear { start, end }
        }
        "radial" => {
            assert!(rows.is_none(), "radial gradients do not support `rows`");
            GradientShapeDefinition::Radial {
                start: start.expect("radial gradients require `start`"),
                end: end.expect("radial gradients require `end`"),
                radius: radius.expect("radial gradients require `radius`"),
            }
        }
        _ => unreachable!("Unexpected gradient shape key: {}", shape_key.as_str()),
    }
}

fn derive_gradient_definition(gradient_inline_value: Pair<Rule>) -> GradientDefinition {
    let gradient_body = gradient_inline_value.into_inner().next().unwrap();
    let mut shape = None;
    let mut elements = Vec::new();
    let mut stop_count = 0;

    for pair in gradient_body.into_inner() {
        match pair.as_rule() {
            Rule::gradient_shape_block => {
                if shape.is_some() {
                    panic!("@gradient supports only one shape block");
                }
                shape = Some(derive_gradient_shape_definition(pair));
            }
            Rule::gradient_stop => {
                stop_count += 1;
                elements.push(GradientElement::Stop(derive_gradient_stop_definition(pair)));
            }
            Rule::comment => elements.push(GradientElement::Comment(pair.as_str().to_string())),
            _ => unreachable!("Unexpected gradient body rule: {:?}", pair.as_rule()),
        }
    }

    if matches!(shape, Some(GradientShapeDefinition::Mesh { .. })) {
        assert_eq!(stop_count, 0, "mesh gradients do not accept stops");
    } else if stop_count < 2 {
        panic!("@gradient requires at least two stops");
    }

    GradientDefinition {
        shape: shape.unwrap_or_default(),
        elements,
    }
}

fn validate_static_mesh_rows(rows: &ValueDefinition) {
    if let ValueDefinition::LiteralValue(value) = rows {
        let mesh = pax_runtime_api::MeshGradient::try_coerce(PaxValue::Object(vec![(
            "rows".into(),
            value.clone(),
        )]))
        .expect("invalid literal mesh gradient");
        mesh.validate().expect("invalid literal mesh gradient");
    }
    // Validate visible list dimensions even when individual coordinates/colors are reactive.
    let lengths = match rows {
        ValueDefinition::List(rows) => {
            assert!(
                (2..=8).contains(&rows.len()),
                "mesh gradients require 2–8 rows"
            );
            rows.iter()
                .map(|row| match row {
                    ValueDefinition::List(points) => Some(points.len()),
                    ValueDefinition::LiteralValue(PaxValue::Vec(points)) => Some(points.len()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        }
        ValueDefinition::LiteralValue(PaxValue::Vec(rows)) => {
            assert!(
                (2..=8).contains(&rows.len()),
                "mesh gradients require 2–8 rows"
            );
            rows.iter()
                .map(|row| match row {
                    PaxValue::Vec(points) => Some(points.len()),
                    _ => None,
                })
                .collect()
        }
        _ => return,
    };
    let known: Vec<_> = lengths.into_iter().flatten().collect();
    assert!(
        known.iter().all(|n| (2..=8).contains(n)),
        "mesh rows require 2–8 anchors"
    );
    assert!(
        known.windows(2).all(|n| n[0] == n[1]),
        "mesh rows must have equal length"
    );
}

fn parse_timeline_marker(marker: Pair<Rule>) -> TimelineMarker {
    match marker.as_rule() {
        Rule::timeline_marker => parse_timeline_marker(marker.into_inner().next().unwrap()),
        Rule::literal_number_integer => TimelineMarker::Frame(
            marker
                .as_str()
                .parse()
                .expect("timeline frame markers must be integers"),
        ),
        Rule::timeline_duration => match from_pax(marker.as_str())
            .expect("timeline duration markers must be valid Pax duration literals")
        {
            PaxValue::Duration(duration) => TimelineMarker::Duration(duration),
            _ => unreachable!("timeline duration markers must parse to Duration"),
        },
        Rule::timeline_percent => {
            let raw = marker.as_str().trim_end_matches('%');
            TimelineMarker::Percent(
                raw.parse()
                    .expect("timeline percent markers must be numeric"),
            )
        }
        _ => unreachable!("Unexpected timeline marker rule: {:?}", marker.as_rule()),
    }
}

fn derive_timeline_keyframe_definition(timeline_keyframe: Pair<Rule>) -> TimelineKeyframe {
    let mut pairs = timeline_keyframe.into_inner();
    let marker = parse_timeline_marker(pairs.next().unwrap());
    let value = parse_value_definition(pairs.next().unwrap());
    let easing = pairs.next().map(|easing| {
        let location = pair_location(&easing);
        Token::new(easing.as_str().to_string(), location)
    });
    TimelineKeyframe {
        marker,
        value,
        easing,
    }
}

fn apply_timeline_setting_to_track(track: &mut TimelineTrackDefinition, setting: Pair<Rule>) {
    let mut pairs = setting.into_inner();
    let key = pairs.next().unwrap().into_inner().next().unwrap();
    let value = pairs.next().unwrap();
    let parsed_value = parse_value_definition(value);

    match key.as_str() {
        "frames" => {
            panic!(
                "timeline setting `frames` has been removed; use `duration` with a unitless frame count or `f` unit"
            )
        }
        "duration" => {
            track.duration = Some(Box::new(parsed_value));
        }
        "loop" => {
            if let ValueDefinition::LiteralValue(PaxValue::Bool(value)) = parsed_value {
                track.repeat = Some(value);
            }
        }
        "playhead" => {
            track.playhead = Some(Box::new(parsed_value));
        }
        "interruption" => {
            panic!("timeline setting `interruption` is only valid at the timeline level")
        }
        _ => {}
    }
}

fn derive_timeline_track_definition(timeline_track: Pair<Rule>) -> TimelineTrackDefinition {
    let mut track = TimelineTrackDefinition {
        elements: vec![],
        playhead: None,
        duration: None,
        repeat: None,
        starting_value: None,
        interruption: Default::default(),
        use_local_property_scope: false,
    };

    for pair in timeline_track.into_inner() {
        match pair.as_rule() {
            Rule::timeline_block_setting => apply_timeline_setting_to_track(&mut track, pair),
            Rule::timeline_keyframe => track.elements.push(TimelineTrackElement::Keyframe(
                derive_timeline_keyframe_definition(pair),
            )),
            Rule::comment => track
                .elements
                .push(TimelineTrackElement::Comment(pair.as_str().to_string())),
            _ => unreachable!("Unexpected timeline track rule: {:?}", pair.as_rule()),
        }
    }

    track
}

fn derive_inline_transition_timeline_block(
    transition_inline_timeline_value: Pair<Rule>,
) -> LiteralBlockDefinition {
    let transition_inline_timeline_body = transition_inline_timeline_value
        .into_inner()
        .next()
        .unwrap();

    LiteralBlockDefinition {
        explicit_type_pascal_identifier: None,
        elements: transition_inline_timeline_body
            .into_inner()
            .map(|pair| match pair.as_rule() {
                Rule::timeline_block_setting => {
                    let mut pairs = pair.into_inner();
                    let setting_key = pairs.next().unwrap().into_inner().next().unwrap();
                    let setting_key_location = pair_location(&setting_key);
                    let setting_key_token =
                        Token::new(setting_key.as_str().to_string(), setting_key_location);
                    let value = pairs.next().unwrap();
                    let setting_value_definition = parse_value_definition(value);

                    SettingElement::Setting(setting_key_token, setting_value_definition)
                }
                Rule::timeline_property_key_value_pair => {
                    let mut pairs = pair.into_inner();
                    let property_key = pairs.next().unwrap().into_inner().next().unwrap();
                    if property_key.as_str() == "class" {
                        panic!("class cannot be assigned by a timeline");
                    }
                    let property_key_location = pair_location(&property_key);
                    let property_key_token =
                        Token::new(property_key.as_str().to_string(), property_key_location);
                    let track = derive_timeline_track_definition(pairs.next().unwrap());

                    SettingElement::Setting(property_key_token, ValueDefinition::Timeline(track))
                }
                Rule::comment => SettingElement::Comment(pair.as_str().to_string()),
                _ => unreachable!(
                    "Unexpected inline transition timeline rule: {:?}",
                    pair.as_rule()
                ),
            })
            .collect(),
    }
}

fn derive_timeline_selector_block_definition(
    timeline_selector_body: Pair<Rule>,
) -> TimelineSelectorBlockDefinition {
    TimelineSelectorBlockDefinition {
        elements: timeline_selector_body
            .into_inner()
            .map(|pair| match pair.as_rule() {
                Rule::timeline_property_key_value_pair => {
                    let mut pairs = pair.into_inner();
                    let property_key = pairs.next().unwrap().into_inner().next().unwrap();
                    if property_key.as_str() == "class" {
                        panic!("class cannot be assigned by a timeline");
                    }
                    let property_key_location = pair_location(&property_key);
                    let property_key_token =
                        Token::new(property_key.as_str().to_string(), property_key_location);
                    let track = derive_timeline_track_definition(pairs.next().unwrap());
                    TimelineSelectorElement::Track(property_key_token, track)
                }
                Rule::comment => TimelineSelectorElement::Comment(pair.as_str().to_string()),
                _ => unreachable!("Unexpected timeline selector rule: {:?}", pair.as_rule()),
            })
            .collect(),
    }
}

/// Parse the single default camera declaration, preserving value/source metadata.
pub fn parse_camera_from_component_definition_string(
    ast: Pair<Rule>,
) -> Option<LiteralBlockDefinition> {
    let mut camera = None;
    for block in ast
        .into_inner()
        .filter(|p| p.as_rule() == Rule::camera_block_declaration)
    {
        let location = block.line_col();
        assert!(
            camera.is_none(),
            "duplicate @camera at {}:{}",
            location.0,
            location.1
        );
        let object = block.into_inner().next().unwrap();
        let mut keys = HashSet::new();
        let mut elements = Vec::new();
        for setting in object.into_inner() {
            if setting.as_rule() == Rule::comment {
                elements.push(SettingElement::Comment(setting.as_str().to_owned()));
                continue;
            }
            assert_eq!(
                setting.as_rule(),
                Rule::settings_key_value_pair,
                "@camera cannot have a type name"
            );
            let mut pair = setting.into_inner();
            let key = pair.next().unwrap().into_inner().next().unwrap();
            let location = key.line_col();
            let name = key.as_str();
            assert!(
                matches!(
                    name,
                    "position"
                        | "x"
                        | "y"
                        | "z"
                        | "rotate"
                        | "rotate_x"
                        | "rotate_y"
                        | "zoom"
                        | "projection"
                        | "vertical_fov"
                        | "near"
                        | "far"
                ),
                "unknown @camera setting `{name}` at {}:{}",
                location.0,
                location.1
            );
            assert!(
                keys.insert(name.to_owned()),
                "duplicate @camera setting `{name}` at {}:{}",
                location.0,
                location.1
            );
            elements.push(SettingElement::Setting(
                Token::new(name.to_owned(), pair_location(&key)),
                parse_value_definition(pair.next().unwrap().into_inner().next().unwrap()),
            ));
        }
        camera = Some(LiteralBlockDefinition::new(elements));
    }
    camera
}

pub fn parse_timeline_from_component_definition_string(
    pax_component_definition: Pair<Rule>,
) -> Vec<TimelineDefinition> {
    let mut timelines = Vec::new();

    pax_component_definition
        .into_inner()
        .for_each(|top_level_pair| {
            if top_level_pair.as_rule() != Rule::timeline_block_declaration {
                return;
            }

            let mut timeline = TimelineDefinition::default();
            let mut pairs = top_level_pair.into_inner().peekable();

            if matches!(
                pairs.peek().map(|pair| pair.as_rule()),
                Some(Rule::identifier)
            ) {
                let raw_name = pairs.next().unwrap();
                timeline.name = Some(Token::new(
                    raw_name.as_str().to_string(),
                    pair_location(&raw_name),
                ));
            }

            for timeline_entity in pairs {
                match timeline_entity.as_rule() {
                    Rule::timeline_block_setting => {
                        let mut pairs = timeline_entity.into_inner();
                        let key = pairs.next().unwrap().into_inner().next().unwrap();
                        let value = pairs.next().unwrap();
                        let parsed_value = parse_value_definition(value);
                        match key.as_str() {
                            "frames" => {
                                panic!(
                                    "timeline setting `frames` has been removed; use `duration` with a unitless frame count or `f` unit"
                                )
                            }
                            "duration" => {
                                timeline.duration = Some(parsed_value);
                            }
                            "loop" => {
                                if let ValueDefinition::LiteralValue(PaxValue::Bool(value)) =
                                    parsed_value
                                {
                                    timeline.repeat = value;
                                }
                            }
                            "playhead" => {
                                timeline.playhead = Some(parsed_value);
                            }
                            "interruption" => {
                                let ValueDefinition::Identifier(identifier) = parsed_value else {
                                    panic!(
                                        "timeline setting `interruption` expects `Takeover` or `Restart`"
                                    )
                                };
                                timeline.interruption =
                                    crate::InOutInterruption::from_symbol(&identifier.name)
                                        .unwrap_or_else(|| {
                                            panic!(
                                                "unknown timeline interruption `{}`; expected `Takeover` or `Restart`",
                                                identifier.name
                                            )
                                        });
                            }
                            _ => {}
                        }
                    }
                    Rule::timeline_selector_block => {
                        let mut selector_block_pairs = timeline_entity.into_inner();
                        let raw_target = selector_block_pairs.next().unwrap();
                        let raw_value_location = pair_location(&raw_target);
                        let target: String = raw_target
                            .as_str()
                            .chars()
                            .filter(|c| !c.is_whitespace())
                            .collect();
                        let token = Token::new(target, raw_value_location);
                        let selector_body = selector_block_pairs.next().unwrap();
                        timeline.elements.push(TimelineBlockElement::SelectorBlock(
                            token,
                            derive_timeline_selector_block_definition(selector_body),
                        ));
                    }
                    Rule::comment => {
                        timeline.elements.push(TimelineBlockElement::Comment(
                            timeline_entity.as_str().to_string(),
                        ));
                    }
                    _ => {
                        unreachable!(
                            "Unexpected timeline block rule: {:?}",
                            timeline_entity.as_rule()
                        );
                    }
                }
            }

            if !timeline.elements.is_empty()
                || timeline.duration.is_some()
                || timeline.playhead.is_some()
                || !timeline.repeat
                || timeline.interruption != crate::InOutInterruption::default()
                || timeline.name.is_some()
            {
                timelines.push(timeline);
            }
        });

    timelines
}

fn derive_value_definition_from_literal_object_pair(
    literal_object: Pair<Rule>,
) -> LiteralBlockDefinition {
    let mut literal_object_pairs = literal_object.into_inner();

    if let None = literal_object_pairs.peek() {
        return LiteralBlockDefinition {
            explicit_type_pascal_identifier: None,
            elements: vec![],
        };
    }

    let explicit_type_pascal_identifier = match literal_object_pairs.peek().unwrap().as_rule() {
        Rule::pascal_identifier => {
            let raw_value = literal_object_pairs.next().unwrap();
            let raw_value_location = pair_location(&raw_value);
            let token = Token::new(raw_value.as_str().to_string(), raw_value_location);
            Some(token)
        }
        _ => None,
    };

    LiteralBlockDefinition {
        explicit_type_pascal_identifier,
        elements: literal_object_pairs
            .map(
                |settings_key_value_pair| match settings_key_value_pair.as_rule() {
                    Rule::settings_key_value_pair => {
                        let mut pairs = settings_key_value_pair.into_inner();

                        let setting_key = pairs.next().unwrap().into_inner().next().unwrap();
                        let setting_key_location = pair_location(&setting_key);
                        let setting_key_token =
                            Token::new(setting_key.as_str().to_string(), setting_key_location);
                        let value = pairs.next().unwrap().into_inner().next().unwrap();
                        let setting_value_definition = parse_value_definition(value);

                        SettingElement::Setting(setting_key_token, setting_value_definition)
                    }
                    Rule::comment => {
                        let comment = settings_key_value_pair.as_str().to_string();
                        SettingElement::Comment(comment)
                    }
                    _ => {
                        unreachable!(
                            "Parsing error 2314314145: {:?}",
                            settings_key_value_pair.as_rule()
                        );
                    }
                },
            )
            .collect(),
    }
}

fn parse_settings_event_binding(pair: Pair<Rule>) -> SettingsBlockElement {
    //event handler binding in the form of `@pre_render: handle_pre_render`
    let mut settings_event_binding_pairs = pair.into_inner();
    let event_id_token = parse_event_id(settings_event_binding_pairs.next().unwrap());
    let literal_function_token =
        parse_literal_function(settings_event_binding_pairs.next().unwrap());
    let event_name = event_id_token.token_value.as_str();
    if matches!(event_name, "in" | "out") {
        SettingsBlockElement::Transition(event_id_token, literal_function_token)
    } else {
        SettingsBlockElement::Handler(event_id_token, vec![literal_function_token])
    }
}

fn parse_selector_block(pair: Pair<Rule>) -> SettingsBlockElement {
    let mut selector_block_pairs = pair.into_inner();
    let raw_selector = selector_block_pairs.next().unwrap();
    let raw_value_location = pair_location(&raw_selector);
    let selector: String = raw_selector
        .as_str()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let token = Token::new(selector, raw_value_location);
    let literal_object = selector_block_pairs.next().unwrap();

    let block = derive_value_definition_from_literal_object_pair(literal_object);
    if block.elements.iter().any(
        |element| matches!(element, SettingElement::Setting(key, _) if key.token_value == "class"),
    ) {
        panic!("class cannot be assigned from a selector or settings block");
    }

    SettingsBlockElement::SelectorBlock(token, block)
}

fn parse_settings_conditional(pair: Pair<Rule>) -> SettingsBlockElement {
    let mut branches = Vec::new();

    for branch in pair.into_inner() {
        let branch_rule = branch.as_rule();
        let mut branch_inner = branch.into_inner();
        let condition_expression = match branch_rule {
            Rule::settings_if_branch | Rule::settings_else_if_branch => {
                let expression_body = branch_inner.next().unwrap();
                Some(ExpressionInfo::new(
                    parse_pax_expression(expression_body.as_str()).unwrap(),
                ))
            }
            Rule::settings_else_branch => None,
            _ => unreachable!("Parsing error: {:?}", branch_rule),
        };
        let elements = parse_settings_block_elements(branch_inner);
        branches.push(SettingsConditionalBranch {
            condition_expression,
            elements,
        });
    }

    SettingsBlockElement::Conditional(SettingsConditionalBlock { branches })
}

fn parse_settings_block_elements(pairs: Pairs<Rule>) -> Vec<SettingsBlockElement> {
    pairs
        .filter_map(|settings_entity| match settings_entity.as_rule() {
            Rule::settings_event_binding => Some(parse_settings_event_binding(settings_entity)),
            Rule::selector_block => Some(parse_selector_block(settings_entity)),
            Rule::settings_conditional => Some(parse_settings_conditional(settings_entity)),
            Rule::comment => Some(SettingsBlockElement::Comment(
                settings_entity.as_str().to_string(),
            )),
            _ => None,
        })
        .collect()
}

pub fn parse_settings_from_component_definition_string(
    pax_component_definition: Pair<Rule>,
) -> Vec<SettingsBlockElement> {
    let mut settings: Vec<SettingsBlockElement> = vec![];

    pax_component_definition
        .into_inner()
        .for_each(|top_level_pair| match top_level_pair.as_rule() {
            Rule::settings_block_declaration => {
                settings.extend(parse_settings_block_elements(top_level_pair.into_inner()));
            }
            _ => {}
        });
    settings
}

/// Accumulator for manifest parsing across components and reflected types.
pub struct ParsingContext {
    /// Used to track which files/sources have been visited during parsing,
    /// to prevent duplicate parsing
    pub visited_type_ids: HashSet<TypeId>,

    pub main_component_type_id: TypeId,

    pub component_definitions: BTreeMap<TypeId, ComponentDefinition>,

    pub template_map: HashMap<String, TypeId>,

    pub template_node_definitions: ComponentTemplate,

    pub type_table: TypeTable,

    pub assets_dirs: Vec<String>,
}

impl Default for ParsingContext {
    fn default() -> Self {
        Self {
            main_component_type_id: TypeId::default(),
            visited_type_ids: HashSet::new(),
            component_definitions: BTreeMap::new(),
            template_map: HashMap::new(),
            type_table: get_primitive_type_table(),
            template_node_definitions: ComponentTemplate::default(),
            assets_dirs: vec![],
        }
    }
}

#[derive(Debug)]
/// Source-mapped parsing error payload used by authoring and editor integrations.
pub struct ParsingError {
    pub error_name: String,
    pub error_message: String,
    pub matched_string: String,
    pub start: (usize, usize),
    pub end: (usize, usize),
}

const IMPLICIT_LIFECYCLE_HANDLER_CANDIDATES: [(&str, [&str; 2]); 5] = [
    ("mount", ["on_mount", "mount"]),
    ("tick", ["on_tick", "tick"]),
    ("pre_render", ["on_pre_render", "pre_render"]),
    ("unmount", ["on_unmount", "unmount"]),
    ("pre_unmount", ["on_pre_unmount", "pre_unmount"]),
];

fn add_implicit_lifecycle_handlers(
    settings: &mut Vec<SettingsBlockElement>,
    module_path: &str,
    self_type_id: &TypeId,
    rust_source_file_path: &str,
) {
    let explicit_events = settings
        .iter()
        .filter_map(|setting| match setting {
            SettingsBlockElement::Handler(key, _) => Some(key.token_value.clone()),
            _ => None,
        })
        .collect::<HashSet<_>>();

    let available_handlers =
        collect_component_lifecycle_handler_names(module_path, self_type_id, rust_source_file_path);

    for (event_name, candidates) in IMPLICIT_LIFECYCLE_HANDLER_CANDIDATES {
        if explicit_events.contains(event_name) {
            continue;
        }

        if let Some(handler_name) = candidates
            .iter()
            .find(|candidate| available_handlers.contains(**candidate))
        {
            settings.push(SettingsBlockElement::Handler(
                Token::new_without_location(event_name.to_string()),
                vec![Token::new_without_location((*handler_name).to_string())],
            ));
        }
    }
}

pub fn augment_settings_with_implicit_lifecycle_handlers(
    settings: &mut Vec<SettingsBlockElement>,
    module_path: &str,
    self_type_id: &TypeId,
    rust_source_file_path: &str,
) {
    let modified_module_path = clean_module_path(module_path);
    add_implicit_lifecycle_handlers(
        settings,
        &modified_module_path,
        self_type_id,
        rust_source_file_path,
    );
}

fn collect_component_lifecycle_handler_names(
    target_module_path: &str,
    self_type_id: &TypeId,
    rust_source_file_path: &str,
) -> HashSet<String> {
    let source = match fs::read_to_string(rust_source_file_path) {
        Ok(source) => source,
        Err(err) => {
            log::warn!(
                "Failed to read Rust source `{}` while inferring implicit lifecycle handlers: {}",
                rust_source_file_path,
                err
            );
            return HashSet::new();
        }
    };

    let parsed_file = match syn::parse_file(&source) {
        Ok(parsed_file) => parsed_file,
        Err(err) => {
            log::warn!(
                "Failed to parse Rust source `{}` while inferring implicit lifecycle handlers: {}",
                rust_source_file_path,
                err
            );
            return HashSet::new();
        }
    };

    let root_module_path = source_root_module_path(rust_source_file_path, target_module_path)
        .unwrap_or_else(|| target_module_path.to_string());
    let target_import_path = self_type_id
        .import_path()
        .unwrap_or_else(|| self_type_id.to_string());
    let target_ident = self_type_id
        .get_pascal_identifier()
        .unwrap_or_else(|| self_type_id.to_string());
    let mut handlers = HashSet::new();

    collect_component_lifecycle_handler_names_from_items(
        &parsed_file.items,
        &root_module_path,
        target_module_path,
        &target_import_path,
        &target_ident,
        &mut handlers,
    );

    handlers
}

fn collect_component_lifecycle_handler_names_from_items(
    items: &[Item],
    current_module_path: &str,
    target_module_path: &str,
    target_import_path: &str,
    target_ident: &str,
    handlers: &mut HashSet<String>,
) {
    for item in items {
        match item {
            Item::Impl(item_impl)
                if impl_targets_component(
                    item_impl,
                    current_module_path,
                    target_module_path,
                    target_import_path,
                    target_ident,
                ) =>
            {
                for impl_item in &item_impl.items {
                    if let ImplItem::Method(method) = impl_item {
                        if is_valid_implicit_lifecycle_method(method) {
                            handlers.insert(method.sig.ident.to_string());
                        }
                    }
                }
            }
            Item::Mod(item_mod) => {
                if let Some((_, module_items)) = &item_mod.content {
                    let child_module_path = format!("{}::{}", current_module_path, item_mod.ident);
                    collect_component_lifecycle_handler_names_from_items(
                        module_items,
                        &child_module_path,
                        target_module_path,
                        target_import_path,
                        target_ident,
                        handlers,
                    );
                }
            }
            _ => {}
        }
    }
}

fn impl_targets_component(
    item_impl: &syn::ItemImpl,
    current_module_path: &str,
    target_module_path: &str,
    target_import_path: &str,
    target_ident: &str,
) -> bool {
    if item_impl.trait_.is_some() {
        return false;
    }

    let Type::Path(type_path) = item_impl.self_ty.as_ref() else {
        return false;
    };

    let canonical_path = canonicalize_path(&type_path.path, current_module_path);
    if canonical_path == target_import_path {
        return true;
    }

    type_path.path.segments.len() == 1
        && type_path
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == target_ident)
        && current_module_path == target_module_path
}

fn canonicalize_path(path: &syn::Path, current_module_path: &str) -> String {
    let segments = path
        .segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect::<Vec<_>>();

    if segments.is_empty() {
        return current_module_path.to_string();
    }

    match segments[0].as_str() {
        "crate" => segments.join("::"),
        "self" => {
            if segments.len() == 1 {
                current_module_path.to_string()
            } else {
                format!("{}::{}", current_module_path, segments[1..].join("::"))
            }
        }
        "super" => {
            let mut module_segments = current_module_path
                .split("::")
                .map(str::to_string)
                .collect::<Vec<_>>();
            let mut index = 0;
            while index < segments.len() && segments[index] == "super" {
                if module_segments.len() > 1 {
                    module_segments.pop();
                }
                index += 1;
            }
            module_segments.extend(segments[index..].iter().cloned());
            module_segments.join("::")
        }
        _ => format!("{}::{}", current_module_path, segments.join("::")),
    }
}

fn is_valid_implicit_lifecycle_method(method: &ImplItemMethod) -> bool {
    matches!(method.vis, Visibility::Public(_))
        && method.sig.inputs.len() == 2
        && matches!(method.sig.inputs.first(), Some(FnArg::Receiver(_)))
        && method
            .sig
            .inputs
            .iter()
            .nth(1)
            .is_some_and(is_node_context_arg)
}

fn is_node_context_arg(arg: &FnArg) -> bool {
    match arg {
        FnArg::Typed(arg) => type_ends_with_ident(arg.ty.as_ref(), "NodeContext"),
        FnArg::Receiver(_) => false,
    }
}

fn type_ends_with_ident(ty: &Type, ident: &str) -> bool {
    match ty {
        Type::Reference(reference) => type_ends_with_ident(reference.elem.as_ref(), ident),
        Type::Path(type_path) => type_path
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == ident),
        _ => false,
    }
}

fn source_root_module_path(
    rust_source_file_path: &str,
    target_module_path: &str,
) -> Option<String> {
    let path = Path::new(rust_source_file_path);
    let components = path
        .components()
        .map(|component| component.as_os_str().to_string_lossy().to_string())
        .collect::<Vec<_>>();
    let src_index = components
        .iter()
        .rposition(|component| component == "src")?;
    let relative_components = &components[(src_index + 1)..];
    let file_name = relative_components.last()?;

    // A dependency's source still lives under its own src/, but its manifest
    // identity is qualified by the library import name in this cartridge.
    let mut module_segments = vec![target_module_path.split("::").next()?.to_string()];
    module_segments.extend(
        relative_components[..relative_components.len().saturating_sub(1)]
            .iter()
            .cloned(),
    );

    match file_name.as_str() {
        "lib.rs" | "main.rs" | "mod.rs" => {}
        file_name if file_name.ends_with(".rs") => {
            module_segments.push(file_name.trim_end_matches(".rs").to_string());
        }
        _ => return None,
    }

    Some(module_segments.join("::"))
}

/// From a raw string of Pax representing a single component, parse a complete ComponentDefinition
pub fn assemble_component_definition(
    mut ctx: ParsingContext,
    pax: &str,
    is_main_component: bool,
    template_map: HashMap<String, TypeId>,
    route_branch_descriptors: HashMap<TypeId, RouteBranchDescriptor>,
    route_branch: Option<RouteBranchDescriptor>,
    module_path: &str,
    self_type_id: TypeId,
    template_source_file_path: &str,
    rust_source_file_path: &str,
) -> (ParsingContext, ComponentDefinition) {
    let tpc = TemplateNodeParseContext::for_component(
        &ctx.type_table,
        template_map,
        route_branch_descriptors,
        self_type_id.clone(),
        template_source_file_path.to_owned(),
    );

    let lowered = LoweredTemplate::parse(pax, tpc);
    let types = ctx
        .type_table
        .get(&self_type_id)
        .map(|t| t.property_definitions.as_slice())
        .unwrap_or_default();
    let defaults = lowered
        .component_defaults(pax, None, types)
        .unwrap_or_else(|err| panic!("{template_source_file_path}: {err}"));
    let new_def = lowered.link(
        defaults,
        &mut ctx,
        is_main_component,
        route_branch,
        module_path,
        self_type_id,
        rust_source_file_path,
    );
    (ctx, new_def)
}

/// Authored template data only. Rust handlers and component metadata are linked
/// from the current build, even when the compiler reuses this intermediate.
#[doc(hidden)]
#[derive(Serialize, Deserialize)]
pub struct LoweredTemplate {
    default_ranges: Result<BTreeMap<String, crate::defaults::DeclarationRange>, String>,
    template: ComponentTemplate,
    settings: Vec<SettingsBlockElement>,
    timelines: Vec<TimelineDefinition>,
    camera: Option<LiteralBlockDefinition>,
}

impl LoweredTemplate {
    pub fn parse(pax: &str, mut context: TemplateNodeParseContext) -> Self {
        let ast = parse_pax_str(Rule::pax_component_definition, pax).expect("Unsuccessful parse");
        parse_template_from_component_definition_string(&mut context, pax, ast.clone());
        Self {
            default_ranges: crate::defaults::parsing::source_block(ast.clone())
                .map(|block| block.entries),
            template: context.template,
            settings: parse_settings_from_component_definition_string(ast.clone()),
            camera: parse_camera_from_component_definition_string(ast.clone()),
            timelines: parse_timeline_from_component_definition_string(ast),
        }
    }

    pub fn component_defaults(
        &self,
        source: &str,
        public_fields: Option<&BTreeMap<String, crate::defaults::FieldSource>>,
        types: &[PropertyDefinition],
    ) -> Result<Vec<crate::defaults::PropertyDefault>, String> {
        let ranges = self.default_ranges.as_ref().map_err(Clone::clone)?;
        if ranges.is_empty() {
            return Ok(Vec::new());
        }
        let inferred;
        let fields = if let Some(fields) = public_fields {
            fields
        } else {
            inferred = types
                .iter()
                .filter(|field| field.flags.is_property_wrapped)
                .map(|field| (field.name.clone(), crate::defaults::FieldSource::default()))
                .collect();
            &inferred
        };
        crate::defaults::parsing::lower(source, ranges, fields, types)
    }

    pub fn link(
        mut self,
        defaults: Vec<crate::defaults::PropertyDefault>,
        ctx: &mut ParsingContext,
        is_main_component: bool,
        route_branch: Option<RouteBranchDescriptor>,
        module_path: &str,
        self_type_id: TypeId,
        rust_source_file_path: &str,
    ) -> ComponentDefinition {
        let module_path = clean_module_path(module_path);
        add_implicit_lifecycle_handlers(
            &mut self.settings,
            &module_path,
            &self_type_id,
            rust_source_file_path,
        );
        ctx.template_node_definitions = self.template.clone();
        ComponentDefinition {
            has_root_initializer: false,
            defaults,
            default_source: None,
            document: None,
            is_primitive: false,
            is_struct_only_component: false,
            is_main_component,
            primitive_instance_import_path: None,
            type_id: self_type_id,
            template: Some(self.template),
            settings: Some(self.settings),
            timelines: self.timelines,
            camera: self.camera,
            route_branch,
            module_path,
        }
    }
}

/// Convert macro-parser module roots into crate-relative paths.
pub fn clean_module_path(module_path: &str) -> String {
    if module_path.starts_with("parser") {
        module_path.replacen("parser", "crate", 1)
    } else {
        module_path.to_string()
    }
}

/// Build a component definition for a `#[pax]` data struct with no template.
pub fn assemble_struct_only_component_definition(
    ctx: ParsingContext,
    module_path: &str,
    self_type_id: TypeId,
    route_branch: Option<RouteBranchDescriptor>,
) -> (ParsingContext, ComponentDefinition) {
    let modified_module_path = clean_module_path(module_path);

    let new_def = ComponentDefinition {
        has_root_initializer: false,
        defaults: Vec::new(),
        default_source: None,
        document: None,
        type_id: self_type_id,
        is_main_component: false,
        is_primitive: false,
        is_struct_only_component: true,
        module_path: modified_module_path,
        primitive_instance_import_path: None,
        template: None,
        settings: None,
        timelines: vec![],
        camera: None,
        route_branch,
    };
    (ctx, new_def)
}

/// Build a component definition for a built-in primitive.
pub fn assemble_primitive_definition(
    module_path: &str,
    primitive_instance_import_path: String,
    self_type_id: TypeId,
    route_branch: Option<RouteBranchDescriptor>,
) -> ComponentDefinition {
    let modified_module_path = clean_module_path(module_path);

    ComponentDefinition {
        has_root_initializer: false,
        defaults: Vec::new(),
        default_source: None,
        document: None,
        is_primitive: true,
        is_struct_only_component: false,
        primitive_instance_import_path: Some(primitive_instance_import_path),
        is_main_component: false,
        type_id: self_type_id,
        template: None,
        settings: None,
        timelines: vec![],
        camera: None,
        route_branch,
        module_path: modified_module_path,
    }
}

/// Insert and return a reflected type definition.
pub fn assemble_type_definition(
    mut ctx: ParsingContext,
    property_definitions: Vec<PropertyDefinition>,
    inner_iterable_type_id: Option<TypeId>,
    self_type_id: TypeId,
) -> (ParsingContext, TypeDefinition) {
    let new_def = TypeDefinition {
        type_id: self_type_id.clone(),
        inner_iterable_type_id,
        property_definitions,
    };

    ctx.type_table.insert(self_type_id, new_def.clone());

    (ctx, new_def)
}

fn pair_location(pair: &Pair<Rule>) -> LocationInfo {
    // Pair shares the parser's line index. Asking either Span position for its
    // line/column instead walks the entire template prefix for every token.
    let (line, col) = pair.line_col();
    let start = (line - 1, col - 1);
    let text = pair.as_str();
    let end = match text.rsplit_once('\n') {
        None => (start.0, start.1 + text.chars().count()),
        Some((before, last_line)) => (
            line + before.bytes().filter(|&b| b == b'\n').count(),
            last_line.chars().count(),
        ),
    };
    LocationInfo {
        start_line_col: start,
        end_line_col: end,
    }
}

pub fn clean_and_split_symbols(possibly_nested_symbols: &str) -> Vec<String> {
    let entire_symbol = if possibly_nested_symbols.starts_with("self.") {
        possibly_nested_symbols.replacen("self.", "", 1)
    } else if possibly_nested_symbols.starts_with("this.") {
        possibly_nested_symbols.replacen("this.", "", 1)
    } else {
        possibly_nested_symbols.to_string()
    };

    let trimmed_symbol = entire_symbol.trim();

    trimmed_symbol
        .split(".")
        .map(|atomic_symbol| atomic_symbol.to_string())
        .collect::<Vec<_>>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexed_token_locations_match_original_source_positions() {
        // Include non-ASCII columns, nonzero starting columns, CRLF, a bare
        // CR, a final newline, and the empty end-of-input pair.
        let source = "<Group>\r\n  <Text>é🚀 first\nsecond\r third</Text>\n</Group>\r\n";
        let root = parse_pax_str(Rule::pax_component_definition, source).unwrap();
        for pair in std::iter::once(root.clone()).chain(root.into_inner().flatten()) {
            let span = pair.as_span();
            let zero_based = |(line, col)| (line - 1, col - 1);
            let location = pair_location(&pair);
            assert_eq!(
                location.start_line_col,
                zero_based(span.start_pos().line_col())
            );
            assert_eq!(location.end_line_col, zero_based(span.end_pos().line_col()));
        }
    }

    #[test]
    fn parses_top_level_settings_conditionals() {
        let ast = parse_pax_str(
            Rule::pax_component_definition,
            r#"
<Group />

@settings {
    .card {
        width: 100%
    }

    if @ios && @landscape {
        .card {
            width: 50%
        }
    } else if @macos {
        .card {
            width: 75%
        }
    } else {
        .card {
            width: 90%
        }
    }
}
"#,
        )
        .expect("settings conditional should parse");

        let settings = parse_settings_from_component_definition_string(ast);
        assert_eq!(settings.len(), 2);
        let SettingsBlockElement::Conditional(block) = &settings[1] else {
            panic!("expected conditional settings element");
        };
        assert_eq!(block.branches.len(), 3);
        assert!(block.branches[0].condition_expression.is_some());
        assert!(block.branches[1].condition_expression.is_some());
        assert!(block.branches[2].condition_expression.is_none());
        assert!(matches!(
            block.branches[0].elements.first(),
            Some(SettingsBlockElement::SelectorBlock(token, _)) if token.token_value == ".card"
        ));
    }
}
