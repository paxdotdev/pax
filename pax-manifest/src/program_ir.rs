use std::collections::{BTreeMap, HashMap, VecDeque};

use pax_message::serde::{Deserialize, Serialize};

use crate::{
    ComponentDefinition, ComponentTemplate, GradientDefinition, GradientElement,
    GradientShapeDefinition, GradientStopDefinition, LiteralBlockDefinition, PaxManifest,
    RouteBranchDescriptor, SettingElement, SettingsBlockElement, SettingsConditionalBlock,
    SettingsConditionalBranch, TemplateNodeDefinition, TemplateNodeId, TimelineBlockElement,
    TimelineDefinition, TimelineSelectorBlockDefinition, TimelineSelectorElement,
    TimelineTrackDefinition, TimelineTrackElement, Token, TransitionDefinition, TypeDefinition,
    TypeId, ValueDefinition,
};

const MAGIC: &[u8; 8] = b"PAXP\x00IR\x00";
// Version 9 preserves the selected route's scheduling policy.
// Version 8 adds the inputs needed to install per-instance defaults in a baked program.
const VERSION: u8 = 9;

/// Runtime-facing semantic program model derived from a rich `PaxManifest`.
///
/// `ProgramIR` is a transitional intermediate representation: it preserves the
/// semantic program structure while stripping obviously source-only and
/// compiler-only manifest data. Debug/designtime flows may continue to mount
/// rich manifests directly until later phases cut execution over to `ProgramIR`.
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(crate = "pax_message::serde")]
pub struct ProgramIR {
    pub components: BTreeMap<TypeId, ProgramComponent>,
    pub main_component_type_id: TypeId,
    pub type_table: BTreeMap<TypeId, TypeDefinition>,
    pub assets_dirs: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(crate = "pax_message::serde")]
pub struct ProgramComponent {
    #[serde(default)]
    pub has_root_initializer: bool,
    #[serde(default)]
    pub defaults: Vec<crate::defaults::PropertyDefault>,
    pub type_id: TypeId,
    pub is_main_component: bool,
    pub is_primitive: bool,
    pub is_struct_only_component: bool,
    pub template: Option<ComponentTemplate>,
    pub settings: Option<Vec<SettingsBlockElement>>,
    #[serde(default)]
    pub timelines: Vec<TimelineDefinition>,
    /// Default view configuration; active only on the mounted application root.
    #[serde(default)]
    pub camera: Option<LiteralBlockDefinition>,
    #[serde(default)]
    pub route_branch: Option<RouteBranchDescriptor>,
}

impl ProgramIR {
    pub fn from_manifest(manifest: &PaxManifest) -> Self {
        manifest.into()
    }
}

impl From<&PaxManifest> for ProgramIR {
    fn from(manifest: &PaxManifest) -> Self {
        Self {
            components: manifest
                .components
                .iter()
                .map(|(type_id, definition)| (type_id.clone(), ProgramComponent::from(definition)))
                .collect(),
            main_component_type_id: manifest.main_component_type_id.clone(),
            type_table: manifest
                .type_table
                .iter()
                .map(|(type_id, definition)| {
                    let mut definition = definition.clone();
                    for property in &mut definition.property_definitions {
                        property.flags.is_content = false;
                    }
                    (type_id.clone(), definition)
                })
                .collect(),
            assets_dirs: manifest.assets_dirs.clone(),
        }
    }
}

impl From<&ComponentDefinition> for ProgramComponent {
    fn from(definition: &ComponentDefinition) -> Self {
        Self {
            has_root_initializer: definition.has_root_initializer,
            defaults: definition
                .defaults
                .iter()
                .map(|d| crate::defaults::PropertyDefault {
                    name: d.name.clone(),
                    value: sanitize_value_definition(&d.value),
                })
                .collect(),
            type_id: definition.type_id.clone(),
            is_main_component: definition.is_main_component,
            is_primitive: definition.is_primitive,
            is_struct_only_component: definition.is_struct_only_component,
            template: definition
                .template
                .as_ref()
                .map(sanitize_component_template),
            settings: definition
                .settings
                .as_ref()
                .map(sanitize_settings_block_elements),
            timelines: definition.timelines.iter().map(sanitize_timeline).collect(),
            camera: definition.camera.as_ref().map(sanitize_literal_block),
            route_branch: definition.route_branch.clone(),
        }
    }
}

fn sanitize_component_template(template: &ComponentTemplate) -> ComponentTemplate {
    let root: VecDeque<_> = template
        .get_root()
        .into_iter()
        .filter(|id| should_keep_template_node(template, id))
        .collect();

    let mut children = HashMap::new();
    let mut nodes = HashMap::new();
    for id in root.iter() {
        collect_sanitized_template_parts(template, id, &mut children, &mut nodes);
    }

    ComponentTemplate::from_parts(
        template.get_containing_component_type_id(),
        root,
        children,
        nodes,
        template.get_next_id(),
        None,
    )
}

fn collect_sanitized_template_parts(
    template: &ComponentTemplate,
    id: &TemplateNodeId,
    children: &mut HashMap<TemplateNodeId, VecDeque<TemplateNodeId>>,
    nodes: &mut HashMap<TemplateNodeId, TemplateNodeDefinition>,
) {
    let Some(node) = template.get_node(id) else {
        return;
    };
    let Some(node) = sanitize_template_node(node) else {
        return;
    };
    nodes.insert(id.clone(), node);

    let filtered_children: VecDeque<_> = template
        .get_children(id)
        .unwrap_or_default()
        .into_iter()
        .filter(|child_id| should_keep_template_node(template, child_id))
        .collect();

    if !filtered_children.is_empty() {
        children.insert(id.clone(), filtered_children.clone());
    }

    for child_id in filtered_children {
        collect_sanitized_template_parts(template, &child_id, children, nodes);
    }
}

fn should_keep_template_node(template: &ComponentTemplate, id: &TemplateNodeId) -> bool {
    template
        .get_node(id)
        .map(|node| node.raw_comment_string.is_none())
        .unwrap_or(false)
}

fn sanitize_template_node(node: &TemplateNodeDefinition) -> Option<TemplateNodeDefinition> {
    if node.raw_comment_string.is_some() {
        return None;
    }

    let mut control_flow_settings = node.control_flow_settings.clone();
    if let Some(settings) = &mut control_flow_settings {
        for route in &mut settings.route_branches {
            route.metadata = None;
        }
    }

    Some(TemplateNodeDefinition {
        type_id: node.type_id.clone(),
        control_flow_settings,
        settings: node.settings.as_ref().map(sanitize_setting_elements),
        selector_info: crate::TemplateNodeSelectorInfo {
            source_location: node.selector_info.source_location.clone(),
            id: node.selector_info.id.as_ref().map(strip_token),
            class_binding: node.selector_info.class_binding.clone(),
        },
        body_property: None,
        raw_comment_string: None,
    })
}

fn sanitize_settings_block_elements(
    elements: &Vec<SettingsBlockElement>,
) -> Vec<SettingsBlockElement> {
    elements
        .iter()
        .filter_map(|element| match element {
            SettingsBlockElement::SelectorBlock(token, block) => {
                Some(SettingsBlockElement::SelectorBlock(
                    strip_token(token),
                    sanitize_literal_block(block),
                ))
            }
            SettingsBlockElement::Handler(token, handlers) => Some(SettingsBlockElement::Handler(
                strip_token(token),
                handlers.iter().map(strip_token).collect(),
            )),
            SettingsBlockElement::Transition(token, value) => Some(
                SettingsBlockElement::Transition(strip_token(token), strip_token(value)),
            ),
            SettingsBlockElement::Conditional(block) => Some(SettingsBlockElement::Conditional(
                SettingsConditionalBlock {
                    branches: block
                        .branches
                        .iter()
                        .map(|branch| SettingsConditionalBranch {
                            condition_expression: branch.condition_expression.clone(),
                            elements: sanitize_settings_block_elements(&branch.elements),
                        })
                        .collect(),
                },
            )),
            SettingsBlockElement::Comment(_) => None,
        })
        .collect()
}

fn sanitize_setting_elements(elements: &Vec<SettingElement>) -> Vec<SettingElement> {
    elements
        .iter()
        .filter_map(|element| match element {
            SettingElement::Setting(token, value) => Some(SettingElement::Setting(
                strip_token(token),
                sanitize_value_definition(value),
            )),
            SettingElement::Comment(_) => None,
        })
        .collect()
}

fn sanitize_literal_block(block: &LiteralBlockDefinition) -> LiteralBlockDefinition {
    LiteralBlockDefinition {
        explicit_type_pascal_identifier: block
            .explicit_type_pascal_identifier
            .as_ref()
            .map(strip_token),
        elements: sanitize_setting_elements(&block.elements),
    }
}

fn sanitize_timeline(definition: &TimelineDefinition) -> TimelineDefinition {
    TimelineDefinition {
        name: definition.name.as_ref().map(strip_token),
        playhead: definition.playhead.as_ref().map(sanitize_value_definition),
        duration: definition.duration.as_ref().map(sanitize_value_definition),
        repeat: definition.repeat,
        interruption: definition.interruption,
        elements: definition
            .elements
            .iter()
            .filter_map(|element| match element {
                TimelineBlockElement::SelectorBlock(token, selector) => {
                    Some(TimelineBlockElement::SelectorBlock(
                        strip_token(token),
                        sanitize_timeline_selector(selector),
                    ))
                }
                TimelineBlockElement::Comment(_) => None,
            })
            .collect(),
    }
}

fn sanitize_timeline_selector(
    selector: &TimelineSelectorBlockDefinition,
) -> TimelineSelectorBlockDefinition {
    TimelineSelectorBlockDefinition {
        elements: selector
            .elements
            .iter()
            .filter_map(|element| match element {
                TimelineSelectorElement::Track(token, track) => {
                    Some(TimelineSelectorElement::Track(
                        strip_token(token),
                        sanitize_timeline_track(track),
                    ))
                }
                TimelineSelectorElement::Comment(_) => None,
            })
            .collect(),
    }
}

fn sanitize_timeline_track(track: &TimelineTrackDefinition) -> TimelineTrackDefinition {
    TimelineTrackDefinition {
        elements: track
            .elements
            .iter()
            .filter_map(|element| match element {
                TimelineTrackElement::Keyframe(keyframe) => {
                    Some(TimelineTrackElement::Keyframe(crate::TimelineKeyframe {
                        marker: keyframe.marker.clone(),
                        value: sanitize_value_definition(&keyframe.value),
                        easing: keyframe.easing.as_ref().map(strip_token),
                    }))
                }
                TimelineTrackElement::Comment(_) => None,
            })
            .collect(),
        playhead: track
            .playhead
            .as_ref()
            .map(|value| Box::new(sanitize_value_definition(value))),
        duration: track
            .duration
            .as_ref()
            .map(|value| Box::new(sanitize_value_definition(value))),
        repeat: track.repeat,
        starting_value: track
            .starting_value
            .as_ref()
            .map(|value| Box::new(sanitize_value_definition(value))),
        interruption: track.interruption,
        use_local_property_scope: track.use_local_property_scope,
    }
}

fn sanitize_gradient(definition: &GradientDefinition) -> GradientDefinition {
    GradientDefinition {
        shape: sanitize_gradient_shape(&definition.shape),
        elements: definition
            .elements
            .iter()
            .filter_map(|element| match element {
                GradientElement::Stop(stop) => {
                    Some(GradientElement::Stop(GradientStopDefinition {
                        position: stop.position.clone(),
                        color: sanitize_value_definition(&stop.color),
                    }))
                }
                GradientElement::Comment(_) => None,
            })
            .collect(),
    }
}

fn sanitize_gradient_shape(shape: &GradientShapeDefinition) -> GradientShapeDefinition {
    match shape {
        GradientShapeDefinition::Mesh { rows } => GradientShapeDefinition::Mesh {
            rows: Box::new(sanitize_value_definition(rows)),
        },
        GradientShapeDefinition::Linear { start, end } => GradientShapeDefinition::Linear {
            start: start
                .as_ref()
                .map(|value| Box::new(sanitize_value_definition(value))),
            end: end
                .as_ref()
                .map(|value| Box::new(sanitize_value_definition(value))),
        },
        GradientShapeDefinition::Radial { start, end, radius } => GradientShapeDefinition::Radial {
            start: Box::new(sanitize_value_definition(start)),
            end: Box::new(sanitize_value_definition(end)),
            radius: Box::new(sanitize_value_definition(radius)),
        },
    }
}

fn sanitize_value_definition(value: &ValueDefinition) -> ValueDefinition {
    match value {
        ValueDefinition::Undefined => ValueDefinition::Undefined,
        ValueDefinition::LiteralValue(value) => ValueDefinition::LiteralValue(value.clone()),
        ValueDefinition::List(values) => {
            ValueDefinition::List(values.iter().map(sanitize_value_definition).collect())
        }
        ValueDefinition::Block(block) => ValueDefinition::Block(sanitize_literal_block(block)),
        ValueDefinition::Timeline(track) => {
            ValueDefinition::Timeline(sanitize_timeline_track(track))
        }
        ValueDefinition::Gradient(gradient) => {
            ValueDefinition::Gradient(sanitize_gradient(gradient))
        }
        ValueDefinition::Transition(transition) => {
            ValueDefinition::Transition(sanitize_transition_definition(transition))
        }
        ValueDefinition::Expression(info) => ValueDefinition::Expression(info.clone()),
        ValueDefinition::Identifier(identifier) => ValueDefinition::Identifier(identifier.clone()),
        ValueDefinition::DoubleBinding(identifier) => {
            ValueDefinition::DoubleBinding(identifier.clone())
        }
        ValueDefinition::EventBindingTarget(identifier) => {
            ValueDefinition::EventBindingTarget(identifier.clone())
        }
    }
}

fn sanitize_transition_definition(transition: &TransitionDefinition) -> TransitionDefinition {
    TransitionDefinition {
        enter: transition.enter.as_ref().map(sanitize_timeline_track),
        exit: transition.exit.as_ref().map(sanitize_timeline_track),
        starting_value: transition
            .starting_value
            .as_ref()
            .map(|value| Box::new(sanitize_value_definition(value))),
    }
}

fn strip_token(token: &Token) -> Token {
    Token::new_without_location(token.token_value.clone())
}

pub mod binary {
    use super::{ProgramIR, MAGIC, VERSION};
    use crate::binary::{decode_with_header, encode_with_header, Result};

    pub fn to_vec(program: &ProgramIR) -> Result<Vec<u8>> {
        encode_with_header(MAGIC, VERSION, program)
    }

    pub fn from_slice(bytes: &[u8]) -> Result<ProgramIR> {
        decode_with_header(bytes, MAGIC, VERSION)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, HashMap};

    use pax_runtime_api::{Color, Numeric, PaxValue, Size};

    use super::ProgramIR;
    use crate::{
        binary::Result as BinaryResult, ComponentDefinition, ComponentTemplate, GradientDefinition,
        GradientElement, GradientShapeDefinition, GradientStopDefinition, LiteralBlockDefinition,
        LocationInfo, PaxIdentifier, PaxManifest, SettingsBlockElement, TemplateNodeDefinition,
        TimelineBlockElement, TimelineDefinition, TimelineKeyframe, TimelineMarker,
        TimelineSelectorBlockDefinition, TimelineSelectorElement, TimelineTrackDefinition,
        TimelineTrackElement, Token, TypeId, ValueDefinition,
    };

    fn test_location() -> LocationInfo {
        LocationInfo {
            start_line_col: (1, 1),
            end_line_col: (1, 5),
        }
    }

    fn build_manifest() -> PaxManifest {
        let component_type_id = TypeId::build_singleton("example::Main", Some("Main"));
        let child_type_id = TypeId::build_singleton("example::Child", Some("Child"));
        let mut template =
            ComponentTemplate::new(component_type_id.clone(), Some("src/main.pax".to_string()));

        template.add(TemplateNodeDefinition {
            type_id: TypeId::build_comment(),
            control_flow_settings: None,
            settings: None,
            selector_info: Default::default(),
            body_property: None,
            raw_comment_string: Some("// comment".to_string()),
        });

        template.add(TemplateNodeDefinition {
            type_id: child_type_id,
            control_flow_settings: None,
            settings: Some(vec![
                crate::SettingElement::Comment("inline comment".to_string()),
                crate::SettingElement::Setting(
                    Token::new("fill".to_string(), test_location()),
                    ValueDefinition::Block(LiteralBlockDefinition {
                        explicit_type_pascal_identifier: Some(Token::new(
                            "Color".to_string(),
                            test_location(),
                        )),
                        elements: vec![
                            crate::SettingElement::Comment("nested comment".to_string()),
                            crate::SettingElement::Setting(
                                Token::new("value".to_string(), test_location()),
                                ValueDefinition::LiteralValue(PaxValue::Numeric(1.into())),
                            ),
                        ],
                    }),
                ),
            ]),
            selector_info: Default::default(),
            body_property: None,
            raw_comment_string: None,
        });

        let mut components = BTreeMap::new();
        components.insert(
            component_type_id.clone(),
            ComponentDefinition {
                has_root_initializer: false,
                defaults: Vec::new(),
                default_source: None,
                document: None,
                type_id: component_type_id.clone(),
                is_main_component: true,
                is_primitive: false,
                is_struct_only_component: false,
                module_path: "example::main".to_string(),
                primitive_instance_import_path: Some("example::instance".to_string()),
                template: Some(template),
                settings: Some(vec![
                    SettingsBlockElement::Comment("settings comment".to_string()),
                    SettingsBlockElement::Handler(
                        Token::new("click".to_string(), test_location()),
                        vec![Token::new("handle_click".to_string(), test_location())],
                    ),
                    SettingsBlockElement::SelectorBlock(
                        Token::new("#id".to_string(), test_location()),
                        LiteralBlockDefinition {
                            explicit_type_pascal_identifier: None,
                            elements: vec![
                                crate::SettingElement::Comment("selector comment".to_string()),
                                crate::SettingElement::Setting(
                                    Token::new("value".to_string(), test_location()),
                                    ValueDefinition::Identifier(PaxIdentifier::new("self.value")),
                                ),
                                crate::SettingElement::Setting(
                                    Token::new("fill".to_string(), test_location()),
                                    ValueDefinition::Gradient(GradientDefinition {
                                        shape: GradientShapeDefinition::Linear {
                                            start: None,
                                            end: None,
                                        },
                                        elements: vec![
                                            GradientElement::Comment(
                                                "gradient comment".to_string(),
                                            ),
                                            GradientElement::Stop(GradientStopDefinition {
                                                position: Size::Percent(Numeric::F64(0.0)),
                                                color: ValueDefinition::LiteralValue(
                                                    PaxValue::Color(Box::new(Color::RED)),
                                                ),
                                            }),
                                            GradientElement::Stop(GradientStopDefinition {
                                                position: Size::Percent(Numeric::F64(100.0)),
                                                color: ValueDefinition::LiteralValue(
                                                    PaxValue::Color(Box::new(Color::BLUE)),
                                                ),
                                            }),
                                        ],
                                    }),
                                ),
                            ],
                        },
                    ),
                ]),
                timelines: vec![TimelineDefinition {
                    name: Some(Token::new("spin".to_string(), test_location())),
                    playhead: Some(ValueDefinition::Identifier(PaxIdentifier::new(
                        "self.elapsed_frames",
                    ))),
                    duration: Some(ValueDefinition::LiteralValue(PaxValue::Numeric(120.into()))),
                    repeat: true,
                    interruption: crate::InOutInterruption::Restart,
                    elements: vec![
                        TimelineBlockElement::Comment("timeline comment".to_string()),
                        TimelineBlockElement::SelectorBlock(
                            Token::new("#id".to_string(), test_location()),
                            TimelineSelectorBlockDefinition {
                                elements: vec![
                                    TimelineSelectorElement::Comment(
                                        "selector comment".to_string(),
                                    ),
                                    TimelineSelectorElement::Track(
                                        Token::new("rotate".to_string(), test_location()),
                                        TimelineTrackDefinition {
                                            elements: vec![
                                                TimelineTrackElement::Comment(
                                                    "track comment".to_string(),
                                                ),
                                                TimelineTrackElement::Keyframe(TimelineKeyframe {
                                                    marker: TimelineMarker::Frame(0),
                                                    value: ValueDefinition::LiteralValue(
                                                        PaxValue::Numeric(0.into()),
                                                    ),
                                                    easing: Some(Token::new(
                                                        "Linear".to_string(),
                                                        test_location(),
                                                    )),
                                                }),
                                            ],
                                            playhead: None,
                                            duration: None,
                                            repeat: None,
                                            starting_value: None,
                                            interruption: crate::InOutInterruption::Restart,
                                            use_local_property_scope: false,
                                        },
                                    ),
                                ],
                            },
                        ),
                    ],
                }],
                camera: None,
                route_branch: None,
            },
        );

        PaxManifest {
            components,
            main_component_type_id: component_type_id,
            type_table: HashMap::new(),
            assets_dirs: vec!["assets".to_string()],
            engine_import_path: "pax_engine".to_string(),
        }
    }

    #[test]
    fn program_ir_strips_source_and_comment_metadata() {
        let manifest = build_manifest();
        let ir = ProgramIR::from_manifest(&manifest);

        assert_eq!(ir.assets_dirs, vec!["assets".to_string()]);
        assert_eq!(ir.components.len(), 1);

        let component = ir
            .components
            .get(&manifest.main_component_type_id)
            .expect("component should exist");

        let template = component.template.as_ref().expect("template should exist");
        assert_eq!(template.get_file_path(), None);
        assert_eq!(template.get_root().len(), 1);

        let only_root = template.get_root().into_iter().next().unwrap();
        let root_node = template
            .get_node(&only_root)
            .expect("root node should exist");
        let settings = root_node.settings.as_ref().expect("settings should remain");
        assert_eq!(settings.len(), 1);
        match &settings[0] {
            crate::SettingElement::Setting(token, ValueDefinition::Block(block)) => {
                assert_eq!(token.token_location, None);
                assert_eq!(block.elements.len(), 1);
                assert_eq!(
                    block
                        .explicit_type_pascal_identifier
                        .as_ref()
                        .and_then(|token| token.token_location.clone()),
                    None
                );
            }
            _ => panic!("expected sanitized block setting"),
        }

        let component_settings = component.settings.as_ref().expect("settings should remain");
        assert_eq!(component_settings.len(), 2);
        match &component_settings[0] {
            SettingsBlockElement::Handler(token, handlers) => {
                assert_eq!(token.token_location, None);
                assert!(handlers
                    .iter()
                    .all(|handler| handler.token_location.is_none()));
            }
            _ => panic!("expected handler setting"),
        }
        match &component_settings[1] {
            SettingsBlockElement::SelectorBlock(token, block) => {
                assert_eq!(token.token_location, None);
                assert_eq!(block.elements.len(), 2);
                let Some(crate::SettingElement::Setting(_, ValueDefinition::Gradient(gradient))) =
                    block.elements.get(1)
                else {
                    panic!("expected sanitized gradient setting");
                };
                assert!(matches!(
                    &gradient.shape,
                    GradientShapeDefinition::Linear {
                        start: None,
                        end: None
                    }
                ));
                assert_eq!(gradient.elements.len(), 2);
            }
            _ => panic!("expected selector setting"),
        }

        let timeline = component.timelines.first().expect("timeline should remain");
        assert_eq!(
            timeline
                .name
                .as_ref()
                .and_then(|token| token.token_location.clone()),
            None
        );
        assert_eq!(timeline.elements.len(), 1);
        match &timeline.elements[0] {
            TimelineBlockElement::SelectorBlock(token, selector) => {
                assert_eq!(token.token_location, None);
                assert_eq!(selector.elements.len(), 1);
                match &selector.elements[0] {
                    TimelineSelectorElement::Track(track_token, track) => {
                        assert_eq!(track_token.token_location, None);
                        assert_eq!(track.elements.len(), 1);
                        match &track.elements[0] {
                            TimelineTrackElement::Keyframe(keyframe) => {
                                assert_eq!(
                                    keyframe
                                        .easing
                                        .as_ref()
                                        .and_then(|token| token.token_location.clone()),
                                    None
                                );
                            }
                            _ => panic!("expected sanitized keyframe"),
                        }
                    }
                    _ => panic!("expected sanitized track"),
                }
            }
            _ => panic!("expected sanitized timeline selector"),
        }
    }

    #[test]
    #[cfg(feature = "parsing")]
    fn pax995_program_binary_preserves_ast_dependencies_and_results() -> BinaryResult<()> {
        let graph = pax_runtime_api::properties::PropertyGraph::new(|| {});
        let _entered = graph.enter();
        use pax_language::{parse_pax_expression, Computable, DependencyCollector};
        use pax_runtime_api::{Functions, ToPaxValue};
        use std::rc::Rc;
        let graph = pax_runtime_api::PropertyGraph::new(|| {});
        let _graph = graph.enter();
        Functions::register_all_functions();
        for source in [
            "items[indices[index]]",
            "[items[index], items[indices[index]], items[index]]",
            "1 + 2 > 2",
            "true || false && false",
            "2 * 3 %% 2",
            "false && items[9]",
            "true || items[9]",
            "None ?? (false ? items[9] : items[index])",
            "2 ^ 3 ^ 2",
        ] {
            let expr = crate::ExpressionInfo::new(parse_pax_expression(source).unwrap());
            let mut manifest = build_manifest();
            manifest
                .components
                .get_mut(&manifest.main_component_type_id)
                .unwrap()
                .settings = Some(vec![SettingsBlockElement::SelectorBlock(
                Token::new_without_location("#probe".into()),
                LiteralBlockDefinition {
                    explicit_type_pascal_identifier: None,
                    elements: vec![crate::SettingElement::Setting(
                        Token::new_without_location("value".into()),
                        ValueDefinition::Expression(expr.clone()),
                    )],
                },
            )]);
            let manifest = crate::binary::from_slice(&crate::binary::to_vec(&manifest)?)?;
            let ir = ProgramIR::from_manifest(&manifest);
            let decoded = super::binary::from_slice(&super::binary::to_vec(&ir)?)?;
            let settings = decoded.components[&decoded.main_component_type_id]
                .settings
                .as_ref()
                .unwrap();
            let SettingsBlockElement::SelectorBlock(_, values) = &settings[0] else {
                panic!("selector")
            };
            let crate::SettingElement::Setting(_, ValueDefinition::Expression(actual)) =
                &values.elements[0]
            else {
                panic!("expression")
            };
            assert_eq!(actual.expression, expr.expression, "{source}");
            assert_eq!(actual.dependencies, expr.dependencies, "{source}");
            let regenerated = crate::ExpressionInfo::new(parse_pax_expression(source).unwrap());
            assert_eq!(actual.dependencies, regenerated.dependencies, "{source}");
            let mut expected_deps = expr.expression.collect_dependencies();
            let mut actual_deps = actual.dependencies.clone();
            expected_deps.sort();
            actual_deps.sort();
            assert_eq!(actual_deps, expected_deps);
            let idr = Rc::new(HashMap::from([
                ("items".into(), vec![10_i64, 20].to_pax_value()),
                ("indices".into(), vec![0_i64, 1].to_pax_value()),
                ("index".into(), 1_i64.to_pax_value()),
            ]));
            assert_eq!(
                actual.expression.compute(idr.clone()),
                expr.expression.compute(idr),
                "{source}"
            );
        }
        Ok(())
    }

    #[test]
    fn input_and_proximity_bindings_survive_rich_and_release_program_paths() -> BinaryResult<()> {
        let mut manifest = build_manifest();
        let events = [
            ("submit", "Submit"),
            ("click_outside", "Click"),
            ("mouse_cancel", "MouseCancel"),
            ("viewport_proximity_enter", "ViewportProximityEnter"),
            ("viewport_proximity_change", "ViewportProximityChange"),
            ("viewport_proximity_exit", "ViewportProximityExit"),
        ];
        let component = manifest
            .components
            .get_mut(&manifest.main_component_type_id)
            .unwrap();
        let template = component.template.as_mut().unwrap();
        let id = template
            .get_root()
            .into_iter()
            .find(|id| template.get_node(id).unwrap().raw_comment_string.is_none())
            .unwrap();
        let mut node = template.get_node(&id).unwrap().clone();
        for (event, _) in events {
            component
                .settings
                .as_mut()
                .unwrap()
                .push(SettingsBlockElement::Handler(
                    Token::new(event.into(), test_location()),
                    vec![Token::new(format!("handle_{event}"), test_location())],
                ));
            node.settings
                .as_mut()
                .unwrap()
                .push(crate::SettingElement::Setting(
                    Token::new(event.into(), test_location()),
                    ValueDefinition::EventBindingTarget(PaxIdentifier::new(&format!(
                        "self.handle_{event}"
                    ))),
                ));
        }
        template.set_node(id, node);
        let rich = crate::binary::from_slice(&crate::binary::to_vec(&manifest)?)?;
        let ir = ProgramIR::from_manifest(&rich);
        let decoded = super::binary::from_slice(&super::binary::to_vec(&ir)?)?;
        #[cfg(feature = "compiler")]
        let generated_rust = crate::rust_manifest::to_rust_expression(&rich);
        let component = &decoded.components[&decoded.main_component_type_id];
        let template = component.template.as_ref().unwrap();
        let node = template.get_node(&template.get_root()[0]).unwrap();
        for (event, payload) in events {
            assert_eq!(rich.event_to_args_map()[event].as_deref(), Some(payload));
            assert!(component.settings.as_ref().unwrap().iter().any(|setting| matches!(setting,
                SettingsBlockElement::Handler(key, handlers) if key.token_value == event && handlers[0].token_value == format!("handle_{event}"))));
            assert!(node.settings.as_ref().unwrap().iter().any(|setting| matches!(setting,
                crate::SettingElement::Setting(key, ValueDefinition::EventBindingTarget(_)) if key.token_value == event)));
            #[cfg(feature = "compiler")]
            {
                assert!(generated_rust.contains(event));
                assert!(generated_rust.contains(&format!("handle_{event}")));
            }
        }
        Ok(())
    }

    #[test]
    fn spatial_common_values_survive_rich_baked_and_rust_manifest_paths() -> BinaryResult<()> {
        let mut manifest = build_manifest();
        let component = manifest
            .components
            .get_mut(&manifest.main_component_type_id)
            .unwrap();
        let template = component.template.as_mut().unwrap();
        let id = template
            .get_root()
            .into_iter()
            .find(|id| template.get_node(id).unwrap().raw_comment_string.is_none())
            .unwrap();
        let mut node = template.get_node(&id).unwrap().clone();
        let settings = [
            (
                "rotate_x",
                PaxValue::Rotation(pax_runtime_api::Rotation::Degrees(25.into())),
            ),
            (
                "rotate_y",
                PaxValue::Rotation(pax_runtime_api::Rotation::Degrees((-40).into())),
            ),
            ("z", PaxValue::Size(Size::Pixels(80.into()))),
            (
                "position",
                PaxValue::Vec(vec![
                    PaxValue::Size(Size::Percent(50.into())),
                    PaxValue::Size(Size::Pixels(20.into())),
                    PaxValue::Size(Size::Pixels(40.into())),
                ]),
            ),
            // Older baked programs retain the alias until runtime resolution.
            ("translate_z", PaxValue::Numeric(10.into())),
        ];
        for (name, value) in &settings {
            node.settings
                .as_mut()
                .unwrap()
                .push(crate::SettingElement::Setting(
                    Token::new((*name).into(), test_location()),
                    ValueDefinition::LiteralValue(value.clone()),
                ));
        }
        template.set_node(id, node);
        let rich = crate::binary::from_slice(&crate::binary::to_vec(&manifest)?)?;
        assert!(manifest.requires_3d());
        assert!(rich.requires_3d());
        assert!(rich.validate_runtime_capabilities(true).is_ok());
        assert!(rich.validate_runtime_capabilities(false).is_err());
        let ir = ProgramIR::from_manifest(&rich);
        let decoded = super::binary::from_slice(&super::binary::to_vec(&ir)?)?;
        let template = decoded.components[&decoded.main_component_type_id]
            .template
            .as_ref()
            .unwrap();
        let node = template.get_node(&template.get_root()[0]).unwrap();
        for (name, value) in settings {
            assert!(node.settings.as_ref().unwrap().iter().any(|setting| matches!(setting,
                crate::SettingElement::Setting(key, ValueDefinition::LiteralValue(actual)) if key.token_value == name && *actual == value)));
            #[cfg(feature = "compiler")]
            assert!(crate::rust_manifest::to_rust_expression(&rich).contains(name));
        }
        Ok(())
    }

    #[test]
    fn program_ir_binary_round_trips() -> BinaryResult<()> {
        let manifest = build_manifest();
        let ir = ProgramIR::from_manifest(&manifest);

        let bytes = super::binary::to_vec(&ir)?;
        let decoded = super::binary::from_slice(&bytes)?;

        assert_eq!(decoded.main_component_type_id, ir.main_component_type_id);
        assert_eq!(decoded.assets_dirs, ir.assets_dirs);
        assert_eq!(decoded.components.len(), ir.components.len());
        assert_eq!(decoded.type_table.len(), ir.type_table.len());

        let component = decoded
            .components
            .get(&decoded.main_component_type_id)
            .expect("decoded component should exist");
        assert!(component.template.is_some());
        assert_eq!(
            component.timelines[0].interruption,
            crate::InOutInterruption::Restart
        );
        let TimelineBlockElement::SelectorBlock(_, selector) = &component.timelines[0].elements[0]
        else {
            panic!("expected decoded selector block")
        };
        let TimelineSelectorElement::Track(_, track) = &selector.elements[0] else {
            panic!("expected decoded timeline track")
        };
        assert_eq!(track.interruption, crate::InOutInterruption::Restart);
        assert_eq!(
            component
                .template
                .as_ref()
                .expect("decoded template should exist")
                .get_root()
                .len(),
            1
        );

        Ok(())
    }

    #[test]
    fn node_inspection_spans_survive_release_baking_without_source_paths() -> BinaryResult<()> {
        let mut manifest = build_manifest();
        let template = manifest.components.get_mut(&manifest.main_component_type_id)
            .unwrap().template.as_mut().unwrap();
        let id = template.get_root().into_iter()
            .find(|id| template.get_node(id).unwrap().raw_comment_string.is_none()).unwrap();
        let mut node = template.get_node(&id).unwrap().clone();
        node.selector_info.source_location = Some(test_location());
        template.set_node(id.clone(), node);
        let rich = crate::binary::from_slice(&crate::binary::to_vec(&manifest)?)?;
        let program = ProgramIR::from_manifest(&rich);
        let decoded = super::binary::from_slice(&super::binary::to_vec(&program)?)?;
        let template = decoded.components[&decoded.main_component_type_id].template.as_ref().unwrap();
        assert_eq!(template.get_file_path(), None);
        assert_eq!(template.get_node(&id).unwrap().selector_info.source_location, Some(test_location()));
        #[cfg(feature = "compiler")]
        assert!(crate::rust_manifest::to_rust_expression(&rich).contains("source_location: Some("));
        Ok(())
    }

    #[test]
    fn imported_settings_policy_and_blended_paint_survive_rich_and_baked_programs(
    ) -> BinaryResult<()> {
        let policy = PaxValue::Enum(Box::new((
            "SettingsTransition".into(),
            "Ease".into(),
            vec![
                PaxValue::Duration(pax_runtime_api::Duration::Milliseconds(400.into())),
                PaxValue::Enum(Box::new((
                    "TransitionCurve".into(),
                    "InOutQuad".into(),
                    vec![],
                ))),
            ],
        )));
        use pax_runtime_api::{
            CoercionRules, Color, GradientStop, Interpolatable, Paint, Size, ToPaxValue,
        };
        let paint = Paint::linearGradient(
            (Size::Percent(0.into()), Size::Percent(0.into())),
            (Size::Percent(100.into()), Size::Percent(100.into())),
            vec![GradientStop::get(Color::BLACK, Size::Percent(0.into()))],
        )
        .interpolate(
            &Paint::RadialGradient(pax_runtime_api::RadialGradient {
                start: (Size::Percent(60.into()), Size::Percent(40.into())),
                end: (Size::Percent(50.into()), Size::Percent(50.into())),
                radius: 68.0,
                stops: vec![GradientStop::get(Color::WHITE, Size::Percent(100.into()))],
            }),
            0.375,
        );
        let paint_value = paint.clone().to_pax_value();
        let mut manifest = build_manifest();
        manifest
            .components
            .get_mut(&manifest.main_component_type_id)
            .unwrap()
            .settings = Some(vec![SettingsBlockElement::SelectorBlock(
            Token::new("#import".into(), test_location()),
            LiteralBlockDefinition {
                explicit_type_pascal_identifier: None,
                elements: vec![
                    crate::SettingElement::Setting(
                        Token::new("transition".into(), test_location()),
                        ValueDefinition::LiteralValue(policy.clone()),
                    ),
                    crate::SettingElement::Setting(
                        Token::new("fill".into(), test_location()),
                        ValueDefinition::LiteralValue(paint_value.clone()),
                    ),
                ],
            },
        )]);
        let rich = crate::binary::from_slice(&crate::binary::to_vec(&manifest)?)?;
        let decoded =
            super::binary::from_slice(&super::binary::to_vec(&ProgramIR::from_manifest(&rich))?)?;
        let settings = decoded.components[&decoded.main_component_type_id]
            .settings
            .as_ref()
            .unwrap();
        let SettingsBlockElement::SelectorBlock(_, block) = &settings[0] else {
            panic!("missing import settings");
        };
        let crate::SettingElement::Setting(_, ValueDefinition::LiteralValue(value)) =
            &block.elements[0]
        else {
            panic!("missing transition policy");
        };
        assert_eq!(value, &policy);
        let crate::SettingElement::Setting(_, ValueDefinition::LiteralValue(value)) =
            &block.elements[1]
        else {
            panic!("missing paint mixture");
        };
        assert_eq!(value, &paint_value);
        assert_eq!(Paint::try_coerce(value.clone()).unwrap(), paint);

        #[cfg(feature = "compiler")]
        {
            let rust = crate::rust_manifest::to_rust_expression(&manifest);
            assert!(rust.contains("SettingsTransition"));
            assert!(rust.contains("Blend"));
            assert!(rust.contains("InOutQuad"));
            assert!(rust.contains("Duration::Milliseconds"));
        }
        Ok(())
    }

    #[test]
    fn omitted_and_explicit_materials_survive_rich_and_baked_programs() -> BinaryResult<()> {
        use pax_runtime_api::{CoercionRules, Color, Fill, Material, Stroke, ToPaxValue};

        for (value, expected) in [
            (Color::BLUE.to_pax_value(), Material::Unlit),
            (
                PaxValue::Object(vec![("paint".into(), Color::BLUE.to_pax_value())]),
                Material::Unlit,
            ),
            (
                PaxValue::Object(vec![
                    ("paint".into(), Color::BLUE.to_pax_value()),
                    ("material".into(), Material::matte().to_pax_value()),
                ]),
                Material::matte(),
            ),
            (Fill::from(Color::BLUE).to_pax_value(), Material::Unlit),
        ] {
            let mut manifest = build_manifest();
            manifest
                .components
                .get_mut(&manifest.main_component_type_id)
                .unwrap()
                .settings = Some(vec![SettingsBlockElement::SelectorBlock(
                Token::new("#surface".into(), test_location()),
                LiteralBlockDefinition {
                    explicit_type_pascal_identifier: None,
                    elements: vec![crate::SettingElement::Setting(
                        Token::new("fill".into(), test_location()),
                        ValueDefinition::LiteralValue(value.clone()),
                    )],
                },
            )]);
            let rich = crate::binary::from_slice(&crate::binary::to_vec(&manifest)?)?;
            let baked = super::binary::from_slice(&super::binary::to_vec(
                &ProgramIR::from_manifest(&rich),
            )?)?;
            let SettingsBlockElement::SelectorBlock(_, block) = &baked.components
                [&baked.main_component_type_id]
                .settings
                .as_ref()
                .unwrap()[0]
            else {
                panic!("missing surface settings")
            };
            let crate::SettingElement::Setting(_, ValueDefinition::LiteralValue(decoded)) =
                &block.elements[0]
            else {
                panic!("missing paint")
            };
            assert_eq!(decoded, &value);
            assert_eq!(
                Fill::try_coerce(decoded.clone()).unwrap().material.get(),
                expected
            );
            // Structured Fill values are not Stroke shorthand; colors and literal
            // objects share the same per-layer default on both paths.
            if !matches!(decoded, PaxValue::Enum(_)) {
                assert_eq!(
                    Stroke::try_coerce(decoded.clone()).unwrap().material.get(),
                    expected
                );
            }
            #[cfg(feature = "compiler")]
            assert_eq!(
                crate::rust_manifest::to_rust_expression(&rich),
                crate::rust_manifest::to_rust_expression(&manifest)
            );
        }
        Ok(())
    }
}
