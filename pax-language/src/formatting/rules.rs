use crate::{Pair, Rule};
use core::panic;
use std::{collections::VecDeque, vec};

const LINE_LIMIT: usize = 120;
const INDENTATION: usize = 4;

pub const PREFIX_OPERATORS: [Rule; 2] = [Rule::xo_neg, Rule::xo_bool_not];

pub const INFIX_OPERATORS: [Rule; 17] = [
    Rule::xo_add,
    Rule::xo_bool_and,
    Rule::xo_bool_or,
    Rule::xo_div,
    Rule::xo_exp,
    Rule::xo_mod,
    Rule::xo_mul,
    Rule::xo_rel_eq,
    Rule::xo_rel_gt,
    Rule::xo_rel_gte,
    Rule::xo_rel_lt,
    Rule::xo_rel_lte,
    Rule::xo_rel_neq,
    Rule::xo_sub,
    Rule::xo_tern_then,
    Rule::xo_tern_else,
    Rule::xo_null_coalesce,
];

pub fn format(component: Pair<Rule>) -> Result<String, eyre::Report> {
    // Layout is computed separately from literal payloads. Reattach the source
    // slices by AST order after layout, so ancestor indentation can never edit
    // a string's bytes and no sentinel can collide with authored content.
    let mut original = Vec::new();
    protected_spans(component.clone(), String::new(), None, &mut original);
    let laid_out = apply_formatting_rules(component);
    let parsed = crate::parse_pax_err(Rule::pax_component_definition, &laid_out)?;
    let mut destinations = Vec::new();
    protected_spans(parsed, String::new(), None, &mut destinations);
    if original.len() != destinations.len() {
        return Err(eyre::eyre!(
            "formatter changed the number of text/string literals"
        ));
    }
    let mut result = String::with_capacity(laid_out.len());
    let mut cursor = 0;
    let originals: std::collections::HashMap<_, _> = original
        .into_iter()
        .map(|(key, pair, _)| (key, pair))
        .collect();
    for (key, destination, tag_start) in destinations {
        let source = originals
            .get(&key)
            .ok_or_else(|| eyre::eyre!("formatter changed a literal owner: {key}"))?;
        if source.as_rule() != destination.as_rule() {
            return Err(eyre::eyre!("formatter changed a literal's syntax kind"));
        }
        let span = destination.as_span();
        result.push_str(&laid_out[cursor..span.start()]);
        if source.as_rule() == Rule::body_text {
            let raw = source.as_str();
            let normalized = crate::text::normalize_body_whitespace(raw);
            let line_endings = raw.replace("\r\n", "\n").replace('\r', "\n");
            if crate::text::block_framing(&line_endings).is_some() && !raw.trim().is_empty() {
                let line = laid_out[..tag_start.unwrap_or(span.start())]
                    .rsplit('\n')
                    .next()
                    .unwrap_or("");
                let prefix = line
                    .bytes()
                    .take_while(|b| matches!(b, b' ' | b'\t'))
                    .count();
                let closing_indent = &line[..prefix];
                let indent = format!("{closing_indent}{}", n_indentation_string(1));
                result.push('\n');
                for (i, line) in normalized.split('\n').enumerate() {
                    if i != 0 {
                        result.push('\n');
                    }
                    result.push_str(&indent);
                    result.push_str(line);
                }
                result.push('\n');
                result.push_str(closing_indent);
            } else {
                result.push_str(raw);
            }
        } else {
            result.push_str(source.as_str());
        }
        cursor = span.end();
    }
    result.push_str(&laid_out[cursor..]);
    Ok(result)
}

fn protected_spans<'a>(
    pair: Pair<'a, Rule>,
    key: String,
    tag_start: Option<usize>,
    output: &mut Vec<(String, Pair<'a, Rule>, Option<usize>)>,
) {
    let tag_start = if pair.as_rule() == Rule::matched_tag {
        Some(pair.as_span().start())
    } else {
        tag_start
    };
    if matches!(pair.as_rule(), Rule::string | Rule::body_text) {
        output.push((key, pair, tag_start));
    } else if pair.as_rule() == Rule::attribute_key_value_pair {
        // Attributes may be reordered and a one-item class list may become a
        // scalar. Identify literals by their owning attribute, not source order.
        let name = pair.as_str().split('=').next().unwrap().trim();
        fn leaves<'a>(pair: Pair<'a, Rule>, output: &mut Vec<Pair<'a, Rule>>) {
            if pair.as_rule() == Rule::string {
                output.push(pair);
            } else {
                for child in pair.into_inner() {
                    leaves(child, output);
                }
            }
        }
        let mut values = Vec::new();
        leaves(pair.clone(), &mut values);
        for (i, value) in values.into_iter().enumerate() {
            output.push((format!("{key}/{name}/{i}"), value, tag_start));
        }
    } else {
        let mut counts = std::collections::HashMap::new();
        for child in pair.into_inner() {
            let rule = child.as_rule();
            let identity = if rule == Rule::attribute_key_value_pair {
                format!(
                    "attribute/{}",
                    child.as_str().split('=').next().unwrap().trim()
                )
            } else {
                format!("{rule:?}")
            };
            let count = counts.entry(identity.clone()).or_insert(0usize);
            let child_key = format!("{key}/{identity}/{count}");
            *count += 1;
            protected_spans(child, child_key, tag_start, output);
        }
    }
}

pub fn apply_formatting_rules(pair: Pair<Rule>) -> String {
    if matches!(pair.as_rule(), Rule::string | Rule::body_text) {
        return pair.as_str().to_owned();
    }
    let children = pair.clone().into_inner();
    let mut formatted_children: Vec<Child> = Vec::new();

    for child in children {
        let child_formatted = apply_formatting_rules(child.clone());
        formatted_children.push(Child::new(child.as_rule(), child_formatted));
    }

    let formatting_rules = get_formatting_rules(pair.as_rule());
    for rule in formatting_rules {
        if rule.is_applicable(&formatted_children) {
            return rule.format(pair, formatted_children);
        }
    }
    panic!(
        "No applicable formatting rule found for {:?}",
        pair.as_rule()
    );
}

fn get_formatting_rules(pest_rule: Rule) -> Vec<Box<dyn FormattingRule>> {
    match pest_rule {
        Rule::pax_component_definition => vec![Box::new(PaxComponentDefinitionDefaultRule)],
        Rule::open_tag => vec![Box::new(OpenTagDefaultRule)],
        Rule::self_closing_tag => vec![Box::new(SelfClosingTagDefaultRule)],
        Rule::matched_tag => vec![Box::new(MatchTagDefaultRule)],
        Rule::inner_nodes => vec![Box::new(InnerNodesDefaultRule)],
        Rule::attribute_key_value_pair => vec![Box::new(AttributeKeyValuePairDefaultRule)],
        Rule::class_attribute => vec![Box::new(ClassAttributeDefaultRule)],
        Rule::class_string_list => vec![Box::new(ClassStringListDefaultRule)],
        Rule::attribute_transition_binding | Rule::attribute_event_binding => {
            vec![Box::new(AttributeEventBindingDefaultRule)]
        }
        Rule::double_binding => vec![Box::new(AttributeDoubleBindingDefaultRule)],
        Rule::defaults_block_declaration => vec![Box::new(DefaultsBlockRule)],
        Rule::settings_block_declaration => vec![Box::new(SettingsBlockDeclarationDefaultRule)],
        Rule::settings_event_binding => vec![Box::new(SettingsEventBindingDefaultRule)],
        Rule::settings_conditional => vec![Box::new(SettingsConditionalDefaultRule)],
        Rule::settings_if_branch => vec![Box::new(SettingsIfBranchDefaultRule)],
        Rule::settings_else_if_branch => vec![Box::new(SettingsElseIfBranchDefaultRule)],
        Rule::settings_else_branch => vec![Box::new(SettingsElseBranchDefaultRule)],
        Rule::selector_block => vec![Box::new(SelectorBlockDefaultRule)],
        Rule::camera_block_declaration => vec![Box::new(CameraBlockDeclarationDefaultRule)],
        Rule::timeline_block_declaration => vec![Box::new(TimelineBlockDeclarationDefaultRule)],
        Rule::timeline_block_setting => vec![Box::new(TimelineBlockSettingDefaultRule)],
        Rule::timeline_selector_block => vec![Box::new(TimelineSelectorBlockDefaultRule)],
        Rule::transition_inline_timeline_body
        | Rule::timeline_selector_body
        | Rule::timeline_track => {
            vec![Box::new(TimelineObjectDefaultRule)]
        }
        Rule::timeline_property_key_value_pair => {
            vec![Box::new(TimelinePropertyKeyValuePairDefaultRule)]
        }
        Rule::transition_inline_timeline_value | Rule::timeline_inline_value => {
            vec![Box::new(TimelineInlineValueDefaultRule)]
        }
        Rule::timeline_keyframe => vec![Box::new(TimelineKeyframeDefaultRule)],
        Rule::gradient_inline_value => vec![Box::new(GradientInlineValueDefaultRule)],
        Rule::gradient_body | Rule::gradient_shape_settings => {
            vec![Box::new(TimelineObjectDefaultRule)]
        }
        Rule::gradient_shape_block => vec![Box::new(GradientShapeBlockDefaultRule)],
        Rule::gradient_shape_setting => vec![Box::new(TimelineBlockSettingDefaultRule)],
        Rule::gradient_stop => vec![Box::new(GradientStopDefaultRule)],
        Rule::literal_object | Rule::xo_object => vec![Box::new(ObjectDefaultRule)],
        Rule::settings_key_value_pair => vec![Box::new(SettingsKeyValuePairDefaultRule)],
        Rule::literal_function => vec![Box::new(LiteralFunctionDefaultRule)],
        Rule::function_list | Rule::xo_list | Rule::literal_list => {
            vec![Box::new(ListMultiLineRule), Box::new(ListDefaultRule)]
        }
        Rule::literal_tuple | Rule::xo_tuple => {
            vec![Box::new(TupleMultiLineRule), Box::new(TupleDefaultRule)]
        }
        Rule::literal_enum_value | Rule::xo_enum_or_function_call => vec![
            Box::new(IdentifierCallMultiLineRule),
            Box::new(IdentifierCallDefaultRule),
        ],
        Rule::literal_color_space_func | Rule::xo_color_space_func => vec![
            Box::new(ColorFunctionMultiLineRule),
            Box::new(ColorFunctionDefaultRule),
        ],
        Rule::event_id => vec![Box::new(EventIdDefaultRule)],
        Rule::literal_enum_args_list
        | Rule::xo_enum_or_function_args_list
        | Rule::literal_color => vec![
            Box::new(ArgsListMultiLineRule),
            Box::new(ArgsListDefaultRule),
        ],
        Rule::expression_body
        | Rule::expression_ternary
        | Rule::expression_coalesce
        | Rule::expression_binary => vec![
            Box::new(ExpressionBodyMultiLineRule),
            Box::new(ExpressionBodyDefaultRule),
        ],
        Rule::expression_grouped => vec![Box::new(ExpressionGroupedDefaultRule)],
        Rule::xo_object_settings_key_value_pair => {
            vec![Box::new(XoObjectSettingsKeyValuePairDefaultRule)]
        }
        Rule::statement_for => vec![Box::new(StatementForDefaultRule)],
        Rule::statement_for_key => vec![Box::new(StatementForKeyDefaultRule)],
        Rule::statement_if => vec![Box::new(StatementIfDefaultRule)],
        Rule::statement_if_branch => vec![Box::new(StatementIfBranchDefaultRule)],
        Rule::statement_else_if_branch => vec![Box::new(StatementElseIfBranchDefaultRule)],
        Rule::statement_else_branch => vec![Box::new(StatementElseBranchDefaultRule)],
        Rule::statement_slot => vec![Box::new(StatementSlotDefaultRule)],
        Rule::class_value
        | Rule::transition_binding_value
        | Rule::any_template_value
        | Rule::node_inner_content
        | Rule::settings_value => {
            vec![Box::new(WrapExpressionRule), Box::new(ForwardRule)]
        }
        Rule::body_expression_value => vec![Box::new(WrapExpressionRule), Box::new(ForwardRule)],
        Rule::body_expression => vec![Box::new(ForwardRule)],
        Rule::body_text | Rule::raw_string | Rule::raw_string_content => {
            vec![Box::new(DoNotIndentRule)]
        }
        Rule::timeline_block_setting_value
        | Rule::timeline_keyframe_value
        | Rule::gradient_shape_setting_value
        | Rule::gradient_stop_value => {
            vec![Box::new(WrapExpressionRule), Box::new(ForwardRule)]
        }
        Rule::template_list_value => vec![Box::new(WrapExpressionRule), Box::new(ForwardRule)],
        Rule::default_value_input
        | Rule::root_tag_pair
        | Rule::xo_literal
        | Rule::literal_value
        | Rule::settings_block_element
        | Rule::settings_conditional_body
        | Rule::statement_control_flow => vec![Box::new(ForwardRule)],

        Rule::selector
        | Rule::timeline_target
        | Rule::timeline_local_target
        | Rule::timeline_marker
        | Rule::timeline_percent
        | Rule::timeline_duration
        | Rule::timeline_duration_unit
        | Rule::timeline_easing_curve
        | Rule::gradient_stop_marker
        | Rule::timeline_symbol
        | Rule::settings_key
        | Rule::expression_grouped_unit
        | Rule::literal_number_with_unit
        | Rule::literal_number
        | Rule::literal_number_integer
        | Rule::literal_number_float
        | Rule::literal_number_unit
        | Rule::literal_boolean
        | Rule::literal_tuple_access
        | Rule::literal_list_access
        | Rule::closing_tag
        | Rule::xo_symbol
        | Rule::literal_color_channel
        | Rule::literal_option
        | Rule::EOI => vec![Box::new(RemoveWhitespaceRule)],

        Rule::identifier
        | Rule::pascal_identifier
        | Rule::transition_id
        | Rule::statement_for_predicate_declaration
        | Rule::statement_for_source
        | Rule::gradient_shape_key
        | Rule::comment
        | Rule::xo_neg
        | Rule::xo_bool_not
        | Rule::xo_add
        | Rule::xo_bool_and
        | Rule::xo_bool_or
        | Rule::xo_div
        | Rule::xo_exp
        | Rule::xo_mod
        | Rule::xo_mul
        | Rule::xo_rel_eq
        | Rule::xo_rel_gt
        | Rule::xo_rel_gte
        | Rule::xo_rel_lt
        | Rule::xo_rel_lte
        | Rule::xo_rel_neq
        | Rule::xo_sub
        | Rule::xo_null_coalesce
        | Rule::xo_tern_then
        | Rule::xo_tern_else
        | Rule::xo_range
        | Rule::literal_color_const
        | Rule::literal_some
        | Rule::literal_none
        | Rule::xo_range_exclusive => vec![Box::new(PrintRule)],

        Rule::expression_wrapped
        | Rule::xo_primary
        | Rule::xo_prefix
        | Rule::xo_infix
        | Rule::inner
        | Rule::char
        | Rule::any_tag_pair
        | Rule::WHITESPACE
        | Rule::silent_comma => vec![Box::new(IgnoreRule)],

        Rule::string => vec![Box::new(DoNotIndentRule)],
    }
}

#[derive(Clone, Debug)]
struct Child {
    node_type: Rule,
    formatted_node: String,
}

impl Child {
    fn new(node_type: Rule, formatted_node: String) -> Self {
        Self {
            node_type,
            formatted_node,
        }
    }
}

trait FormattingRule {
    fn is_applicable(&self, _children: &[Child]) -> bool {
        true
    }
    fn format(&self, node: Pair<Rule>, children: Vec<Child>) -> String;
}

#[derive(Clone)]
struct PaxComponentDefinitionDefaultRule;

impl FormattingRule for PaxComponentDefinitionDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let tags = children
            .iter()
            .filter(|child| child.node_type == Rule::root_tag_pair);
        let settings = children
            .iter()
            .filter(|child| child.node_type == Rule::settings_block_declaration);
        let timelines = children
            .iter()
            .filter(|child| child.node_type == Rule::timeline_block_declaration);

        let mut component = vec![];

        let mut formatted_tags = String::new();
        for (i, tag) in tags.enumerate() {
            if i > 0 {
                formatted_tags.push_str("\n");
            }
            formatted_tags.push_str(&tag.formatted_node);
        }

        if formatted_tags.len() > 0 {
            component.push(formatted_tags)
        }

        component.extend(
            children
                .iter()
                .filter(|child| child.node_type == Rule::defaults_block_declaration)
                .map(|child| child.formatted_node.clone()),
        );

        let mut formatted_settings = String::new();
        for (i, setting) in settings.enumerate() {
            if i > 0 {
                formatted_settings.push_str("\n");
            }
            formatted_settings.push_str(&setting.formatted_node);
        }

        if formatted_settings.len() > 0 {
            component.push(formatted_settings)
        }

        let mut formatted_timelines = String::new();
        for (i, timeline) in timelines.enumerate() {
            if i > 0 {
                formatted_timelines.push_str("\n");
            }
            formatted_timelines.push_str(&timeline.formatted_node);
        }

        if formatted_timelines.len() > 0 {
            component.push(formatted_timelines)
        }

        for camera in children
            .iter()
            .filter(|child| child.node_type == Rule::camera_block_declaration)
        {
            component.push(camera.formatted_node.clone());
        }
        let formatted_component = component.join("\n\n");
        formatted_component
    }
}

#[derive(Clone)]
struct OpenTagDefaultRule;

impl FormattingRule for OpenTagDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let mut formatted_node = String::new();
        formatted_node.push_str("<");
        formatted_node.push_str(&children[0].formatted_node);
        if children.len() > 1 {
            formatted_node.push_str(" ");
            formatted_node.push_str(
                greedy_append_with_line_limit(
                    canonicalize_class_attribute_order(children[1..].to_vec()),
                    " ",
                )
                .as_str(),
            );
        }
        formatted_node.push_str(">");
        formatted_node
    }
}

#[derive(Clone)]
struct SelfClosingTagDefaultRule;

impl FormattingRule for SelfClosingTagDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let mut formatted_node = String::new();
        formatted_node.push_str("<");
        formatted_node.push_str(&children[0].formatted_node);
        formatted_node.push_str(" ");
        formatted_node.push_str(
            greedy_append_with_line_limit(
                canonicalize_class_attribute_order(children[1..].to_vec()),
                " ",
            )
            .as_str(),
        );
        formatted_node.push_str("/>");
        formatted_node
    }
}

#[derive(Clone)]
struct MatchTagDefaultRule;

impl FormattingRule for MatchTagDefaultRule {
    fn format(&self, node: Pair<Rule>, children: Vec<Child>) -> String {
        let mut formatted_node = String::new();
        let open_tag = &children[0].formatted_node;
        if node
            .into_inner()
            .nth(1)
            .unwrap()
            .into_inner()
            .any(|p| p.as_rule() == Rule::node_inner_content)
        {
            return format!(
                "{}{}{}",
                open_tag, children[1].formatted_node, children[2].formatted_node
            );
        }
        let inner_node = indent_every_line_of_string(children[1].formatted_node.clone());
        let close_tag = &children[2].formatted_node;
        formatted_node.push_str(&format!("{}\n{}\n{}", open_tag, inner_node, close_tag));
        formatted_node
    }
}

#[derive(Clone)]
struct InnerNodesDefaultRule;

impl FormattingRule for InnerNodesDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let mut formatted_node = String::new();
        let children = children
            .iter()
            .map(|child| child.formatted_node.clone())
            .collect::<Vec<String>>()
            .join("\n");
        formatted_node.push_str(&children);
        formatted_node
    }
}

#[derive(Clone)]
struct AttributeKeyValuePairDefaultRule;

impl FormattingRule for AttributeKeyValuePairDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let mut formatted_node = String::new();

        if children.len() == 1 {
            // Event Binding
            formatted_node.push_str(&children[0].formatted_node);
        } else {
            // Setting
            formatted_node.push_str(&children[0].formatted_node);
            formatted_node.push_str("=");
            formatted_node.push_str(&children[1].formatted_node);
        }
        formatted_node
    }
}

#[derive(Clone)]
struct ClassAttributeDefaultRule;

impl FormattingRule for ClassAttributeDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        format!("class={}", children[0].formatted_node)
    }
}

#[derive(Clone)]
struct ClassStringListDefaultRule;

impl FormattingRule for ClassStringListDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        if children.is_empty() {
            return "[]".to_string();
        }
        if children.len() == 1 {
            return children[0].formatted_node.clone();
        }
        format!(
            "[{}]",
            children
                .iter()
                .map(|child| child.formatted_node.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
}

fn canonicalize_class_attribute_order(mut children: Vec<Child>) -> Vec<Child> {
    if let Some(class_index) = children
        .iter()
        .position(|child| child.formatted_node.starts_with("class="))
    {
        let class_attribute = children.remove(class_index);
        children.insert(0, class_attribute);
    }
    children
}

#[derive(Clone)]
struct AttributeEventBindingDefaultRule;

impl FormattingRule for AttributeEventBindingDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let mut formatted_node = String::new();
        let key = children[0].formatted_node.clone();
        let value = children[1].formatted_node.clone();
        formatted_node.push_str(&format!("{}={}", key, value).as_str());
        formatted_node
    }
}

#[derive(Clone)]
struct AttributeDoubleBindingDefaultRule;

impl FormattingRule for AttributeDoubleBindingDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let mut formatted_node = String::new();
        let key = children[0].formatted_node.clone();
        let value = children[1].formatted_node.clone();
        formatted_node.push_str(&format!("{}=bind:{}", key, value).as_str());
        formatted_node
    }
}

#[derive(Clone)]
struct SettingsBlockDeclarationDefaultRule;

impl FormattingRule for SettingsBlockDeclarationDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let mut formatted_node = String::new();

        enum SettingType {
            Selector,
            Event,
            Unknown,
        }

        let mut current = SettingType::Unknown;
        let mut unknown_comments: VecDeque<Child> = VecDeque::new();
        let mut handlers: VecDeque<Child> = VecDeque::new();
        let mut selectors: VecDeque<Child> = VecDeque::new();

        for child in children.iter().rev() {
            if child.node_type == Rule::selector_block
                || child.node_type == Rule::settings_conditional
            {
                current = SettingType::Selector;
                selectors.push_front(child.clone());
            } else if child.node_type == Rule::settings_event_binding {
                current = SettingType::Event;
                handlers.push_front(child.clone());
            } else if child.node_type == Rule::comment {
                match current {
                    SettingType::Selector => selectors.push_front(child.clone()),
                    SettingType::Event => handlers.push_front(child.clone()),
                    SettingType::Unknown => unknown_comments.push_front(child.clone()),
                }
            }
        }

        if selectors.is_empty() {
            handlers.extend(unknown_comments);
        } else {
            selectors.extend(unknown_comments);
        }

        let mut settings: Vec<String> = Vec::new();

        if !handlers.is_empty() {
            settings.push(
                handlers
                    .iter()
                    .map(|child| child.formatted_node.clone())
                    .collect::<Vec<String>>()
                    .join("\n"),
            );
        }

        if !selectors.is_empty() {
            settings.push(
                selectors
                    .iter()
                    .map(|child| child.formatted_node.clone())
                    .collect::<Vec<String>>()
                    .join("\n"),
            );
        }

        let settings = settings.join("\n");
        let indented_settings = indent_every_line_of_string(settings);
        formatted_node.push_str(format!("@settings {{\n{}\n}}", indented_settings).as_str());
        formatted_node
    }
}

#[derive(Clone)]
struct SettingsConditionalDefaultRule;

impl FormattingRule for SettingsConditionalDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        children
            .iter()
            .map(|child| child.formatted_node.clone())
            .collect::<Vec<String>>()
            .join("")
    }
}

#[derive(Clone)]
struct SettingsIfBranchDefaultRule;

impl FormattingRule for SettingsIfBranchDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let exp = children[0].formatted_node.clone();
        let body = children[1..]
            .iter()
            .map(|child| child.formatted_node.clone())
            .collect::<Vec<String>>()
            .join("\n");
        let body = indent_every_line_of_string(body);
        format!("if {} {{\n{}\n}}", exp, body)
    }
}

#[derive(Clone)]
struct SettingsElseIfBranchDefaultRule;

impl FormattingRule for SettingsElseIfBranchDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let exp = children[0].formatted_node.clone();
        let body = children[1..]
            .iter()
            .map(|child| child.formatted_node.clone())
            .collect::<Vec<String>>()
            .join("\n");
        let body = indent_every_line_of_string(body);
        format!(" else if {} {{\n{}\n}}", exp, body)
    }
}

#[derive(Clone)]
struct SettingsElseBranchDefaultRule;

impl FormattingRule for SettingsElseBranchDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let body = children
            .iter()
            .map(|child| child.formatted_node.clone())
            .collect::<Vec<String>>()
            .join("\n");
        let body = indent_every_line_of_string(body);
        format!(" else {{\n{}\n}}", body)
    }
}

#[derive(Clone)]
struct SelectorBlockDefaultRule;

impl FormattingRule for SelectorBlockDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let mut formatted_node = String::new();
        let selector = children[0].formatted_node.clone();
        let object = children[1].formatted_node.clone();
        formatted_node.push_str(format!("{} {}", selector, object).as_str());
        formatted_node
    }
}

#[derive(Clone)]
struct RemoveWhitespaceRule;

impl FormattingRule for RemoveWhitespaceRule {
    fn format(&self, node: Pair<Rule>, _children: Vec<Child>) -> String {
        let trim_node: String = node
            .as_str()
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        trim_node
    }
}

#[derive(Clone)]
struct SettingsKeyValuePairDefaultRule;

impl FormattingRule for SettingsKeyValuePairDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let mut formatted_node = String::new();
        let setting = children
            .iter()
            .map(|child| child.formatted_node.clone())
            .collect::<Vec<String>>()
            .join(" ");
        formatted_node.push_str(setting.as_str());
        formatted_node
    }
}

#[derive(Clone)]
struct LiteralFunctionDefaultRule;

impl FormattingRule for LiteralFunctionDefaultRule {
    fn format(&self, node: Pair<Rule>, _children: Vec<Child>) -> String {
        node.as_str().trim_end_matches(",").trim().to_string()
    }
}

#[derive(Clone)]
struct EventIdDefaultRule;

impl FormattingRule for crate::formatting::rules::EventIdDefaultRule {
    fn format(&self, node: Pair<Rule>, _children: Vec<Child>) -> String {
        "@".to_string() + node.as_str().trim().trim_start_matches("@").trim()
    }
}

#[derive(Clone)]
struct SettingsEventBindingDefaultRule;

impl FormattingRule for crate::formatting::rules::SettingsEventBindingDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        children.get(0).unwrap().formatted_node.clone()
            + ": "
            + &children.get(1).unwrap().formatted_node
    }
}

#[derive(Clone)]
struct DefaultsBlockRule;
impl FormattingRule for DefaultsBlockRule {
    fn format(&self, _: Pair<Rule>, children: Vec<Child>) -> String {
        let body = children
            .into_iter()
            .map(|c| c.formatted_node)
            .collect::<Vec<_>>()
            .join("\n");
        format!("@defaults {{\n{}\n}}", indent_every_line_of_string(body))
    }
}

#[derive(Clone)]
struct CameraBlockDeclarationDefaultRule;

impl FormattingRule for CameraBlockDeclarationDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        format!("@camera {}", children[0].formatted_node)
    }
}

#[derive(Clone)]
struct TimelineBlockDeclarationDefaultRule;

impl FormattingRule for TimelineBlockDeclarationDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let (name, body_children) = if children
            .first()
            .map(|child| child.node_type == Rule::identifier)
            .unwrap_or(false)
        {
            (Some(children[0].formatted_node.clone()), &children[1..])
        } else {
            (None, &children[..])
        };

        let body = body_children
            .iter()
            .map(|child| child.formatted_node.clone())
            .collect::<Vec<String>>()
            .join("\n");
        let indented_body = indent_every_line_of_string(body);
        if let Some(name) = name {
            format!("@timeline {} {{\n{}\n}}", name, indented_body)
        } else {
            format!("@timeline {{\n{}\n}}", indented_body)
        }
    }
}

#[derive(Clone)]
struct TimelineBlockSettingDefaultRule;

impl FormattingRule for TimelineBlockSettingDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let setting = children
            .iter()
            .map(|child| child.formatted_node.clone())
            .collect::<Vec<String>>()
            .join(" ");
        format!("{setting},")
    }
}

#[derive(Clone)]
struct TimelineSelectorBlockDefaultRule;

impl FormattingRule for TimelineSelectorBlockDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        format!(
            "{} {}",
            children[0].formatted_node, children[1].formatted_node
        )
    }
}

#[derive(Clone)]
struct TimelineObjectDefaultRule;

impl FormattingRule for TimelineObjectDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let body = children
            .iter()
            .map(|child| child.formatted_node.clone())
            .collect::<Vec<String>>()
            .join("\n");
        let indented_body = indent_every_line_of_string(body);
        format!("{{\n{}\n}}", indented_body)
    }
}

#[derive(Clone)]
struct TimelinePropertyKeyValuePairDefaultRule;

impl FormattingRule for TimelinePropertyKeyValuePairDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        children
            .iter()
            .map(|child| child.formatted_node.clone())
            .collect::<Vec<String>>()
            .join(" ")
    }
}

#[derive(Clone)]
struct TimelineInlineValueDefaultRule;

impl FormattingRule for TimelineInlineValueDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        format!("@timeline {}", children[0].formatted_node)
    }
}

#[derive(Clone)]
struct TimelineKeyframeDefaultRule;

impl FormattingRule for TimelineKeyframeDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let marker = children[0].formatted_node.clone();
        let value = children[1].formatted_node.clone();
        if children.len() > 2 {
            format!("{}: {}, {},", marker, value, children[2].formatted_node)
        } else {
            format!("{}: {},", marker, value)
        }
    }
}

#[derive(Clone)]
struct GradientInlineValueDefaultRule;

impl FormattingRule for GradientInlineValueDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        format!("@gradient {}", children[0].formatted_node)
    }
}

#[derive(Clone)]
struct GradientShapeBlockDefaultRule;

impl FormattingRule for GradientShapeBlockDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        format!(
            "{}: {},",
            children[0].formatted_node, children[1].formatted_node
        )
    }
}

#[derive(Clone)]
struct GradientStopDefaultRule;

impl FormattingRule for GradientStopDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        format!(
            "{}: {},",
            children[0].formatted_node, children[1].formatted_node
        )
    }
}

#[derive(Clone)]
struct ListMultiLineRule;

impl FormattingRule for ListMultiLineRule {
    fn is_applicable(&self, children: &[Child]) -> bool {
        has_multi_line_children(&children) || children_longer_than_line_limit(&children)
    }

    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let mut formatted_node = String::new();
        let functions = children
            .iter()
            .map(|child| child.formatted_node.clone())
            .collect::<Vec<String>>()
            .join(",\n");
        let indented_functions = indent_every_line_of_string(functions);
        formatted_node.push_str(format!("[\n{}\n]", indented_functions).as_str());
        formatted_node
    }
}

#[derive(Clone)]
struct ListDefaultRule;

impl FormattingRule for ListDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let mut formatted_node = String::new();
        formatted_node.push_str("[");
        formatted_node.push_str(greedy_append_with_line_limit(children, ", ").as_str());
        formatted_node.push_str("]");
        formatted_node
    }
}

#[derive(Clone)]
struct TupleMultiLineRule;

impl FormattingRule for TupleMultiLineRule {
    fn is_applicable(&self, children: &[Child]) -> bool {
        has_multi_line_children(&children) || children_longer_than_line_limit(&children)
    }

    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let mut formatted_node = String::new();
        let elements = children
            .iter()
            .map(|child| child.formatted_node.clone())
            .collect::<Vec<String>>()
            .join(",\n");
        let indented_elements = indent_every_line_of_string(elements);
        formatted_node.push_str(format!("(\n{}\n)", indented_elements).as_str());
        formatted_node
    }
}

#[derive(Clone)]
struct TupleDefaultRule;

impl FormattingRule for TupleDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let mut formatted_node = String::new();
        formatted_node.push_str("(");
        formatted_node.push_str(greedy_append_with_line_limit(children, ", ").as_str());
        formatted_node.push_str(")");
        formatted_node
    }
}

#[derive(Clone)]
struct IdentifierCallMultiLineRule;

impl FormattingRule for IdentifierCallMultiLineRule {
    fn is_applicable(&self, children: &[Child]) -> bool {
        has_multi_line_children(&children) || children_longer_than_line_limit(&children)
    }

    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let mut formatted_node = String::new();
        for child in children {
            if child.node_type == Rule::pascal_identifier || child.node_type == Rule::identifier {
                if formatted_node.len() > 0 {
                    formatted_node.push_str("::");
                }
                formatted_node.push_str(&child.formatted_node);
            } else if child.node_type == Rule::literal_enum_args_list
                || child.node_type == Rule::xo_enum_or_function_args_list
            {
                formatted_node.push_str("(\n");
                let indented_child = indent_every_line_of_string(child.formatted_node.clone());
                formatted_node.push_str(&indented_child);
                formatted_node.push_str(")");
            }
        }
        formatted_node
    }
}

#[derive(Clone)]
struct IdentifierCallDefaultRule;

impl FormattingRule for IdentifierCallDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let mut formatted_node = String::new();
        for child in children {
            if child.node_type == Rule::pascal_identifier || child.node_type == Rule::identifier {
                if formatted_node.len() > 0 {
                    formatted_node.push_str("::");
                }
                formatted_node.push_str(&child.formatted_node);
            } else if child.node_type == Rule::literal_enum_args_list
                || child.node_type == Rule::xo_enum_or_function_args_list
            {
                formatted_node.push_str("(");
                formatted_node.push_str(&child.formatted_node);
                formatted_node.push_str(")");
            }
        }
        formatted_node
    }
}

#[derive(Clone)]
struct ColorFunctionMultiLineRule;

impl FormattingRule for ColorFunctionMultiLineRule {
    fn is_applicable(&self, children: &[Child]) -> bool {
        has_multi_line_children(&children) || children_longer_than_line_limit(&children)
    }

    fn format(&self, node: Pair<Rule>, children: Vec<Child>) -> String {
        let mut formatted_node = String::new();
        let func = node.as_str().trim().split("(").next().unwrap();

        formatted_node.push_str(func);
        formatted_node.push_str("(");
        let elements = children
            .iter()
            .map(|child| child.formatted_node.clone())
            .collect::<Vec<String>>()
            .join(",\n");

        formatted_node.push_str(&elements);

        formatted_node.push_str(")");

        formatted_node
    }
}

#[derive(Clone)]
struct ColorFunctionDefaultRule;

impl FormattingRule for ColorFunctionDefaultRule {
    fn format(&self, node: Pair<Rule>, children: Vec<Child>) -> String {
        let mut formatted_node = String::new();
        let func = node.as_str().trim().split("(").next().unwrap();

        formatted_node.push_str(func);
        formatted_node.push_str("(");
        let elements = children
            .iter()
            .map(|child| child.formatted_node.clone())
            .collect::<Vec<String>>()
            .join(", ");
        formatted_node.push_str(&elements);
        formatted_node.push_str(")");
        formatted_node
    }
}

#[derive(Clone)]
struct ArgsListMultiLineRule;

impl FormattingRule for ArgsListMultiLineRule {
    fn is_applicable(&self, children: &[Child]) -> bool {
        has_multi_line_children(&children) || children_longer_than_line_limit(&children)
    }

    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let mut formatted_node = String::new();
        let elements = children
            .iter()
            .map(|child| child.formatted_node.clone())
            .collect::<Vec<String>>()
            .join(",\n");
        formatted_node.push_str(&elements);
        formatted_node
    }
}

#[derive(Clone)]
struct ArgsListDefaultRule;

impl FormattingRule for ArgsListDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let mut formatted_node = String::new();
        formatted_node.push_str(greedy_append_with_line_limit(children, ", ").as_str());
        formatted_node
    }
}

#[derive(Clone)]
struct ExpressionBodyMultiLineRule;

impl FormattingRule for ExpressionBodyMultiLineRule {
    fn is_applicable(&self, children: &[Child]) -> bool {
        has_multi_line_children(&children) || children_longer_than_line_limit(&children)
    }

    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let mut formatted_node = String::new();
        let mut current_line = String::new();
        let mut first_line = true;
        for child in children {
            if is_prefix(&child) {
                current_line.push_str(&child.formatted_node);
            } else if is_infix(&child) {
                formatted_node.push_str("\n");
                current_line = String::new();
                current_line.push_str(&child.formatted_node);
                current_line.push_str(" ");
            } else {
                current_line.push_str(&child.formatted_node);
                if first_line {
                    formatted_node.push_str(&current_line);
                    first_line = false;
                } else {
                    let indented_current_line = indent_every_line_of_string(current_line);
                    formatted_node.push_str(&indented_current_line);
                }
                current_line = String::new();
            }
        }
        formatted_node
    }
}

#[derive(Clone)]
struct ExpressionBodyDefaultRule;

impl FormattingRule for ExpressionBodyDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let mut formatted_node = String::new();
        for child in children {
            if is_prefix(&child) {
                formatted_node.push_str(&child.formatted_node);
            } else if is_infix(&child) {
                formatted_node.push_str(" ");
                formatted_node.push_str(&child.formatted_node);
                formatted_node.push_str(" ");
            } else {
                formatted_node.push_str(&child.formatted_node);
            }
        }
        formatted_node
    }
}

#[derive(Clone)]
struct ExpressionGroupedDefaultRule;

impl FormattingRule for ExpressionGroupedDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let mut formatted_node = String::new();
        let literal_number_unit = if let Some(unit) = children.iter().find(|child| {
            child.node_type == Rule::literal_number_unit
                || child.node_type == Rule::expression_grouped_unit
        }) {
            unit.formatted_node.trim_start_matches(')').to_string()
        } else {
            String::new()
        };

        formatted_node
            .push_str(format!("({}){}", children[0].formatted_node, literal_number_unit).as_str());
        formatted_node
    }
}

#[derive(Clone)]
struct ObjectDefaultRule;

impl FormattingRule for ObjectDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let mut formatted_node = String::new();
        let pascal_identifier = if let Some(identifier) = children.iter().find(|child| {
            child.node_type == Rule::pascal_identifier || child.node_type == Rule::identifier
        }) {
            identifier.formatted_node.clone() + " "
        } else {
            String::new()
        };

        let settings_pairs = children
            .iter()
            .filter(|child| {
                child.node_type == Rule::xo_object_settings_key_value_pair
                    || child.node_type == Rule::settings_key_value_pair
                    || child.node_type == Rule::comment
            })
            .map(|child| child.formatted_node.clone())
            .collect::<Vec<String>>()
            .join("\n");
        let indented_settings_pairs = indent_every_line_of_string(settings_pairs);
        formatted_node
            .push_str(format!("{}{{\n{}\n}}", pascal_identifier, indented_settings_pairs).as_str());
        formatted_node
    }
}

#[derive(Clone)]
struct XoObjectSettingsKeyValuePairDefaultRule;

impl FormattingRule for XoObjectSettingsKeyValuePairDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let mut formatted_node = String::new();
        let setting = children
            .iter()
            .map(|child| child.formatted_node.clone())
            .collect::<Vec<String>>()
            .join(" ");
        formatted_node.push_str(setting.as_str());
        formatted_node
    }
}

#[derive(Clone)]
struct StatementForDefaultRule;

impl FormattingRule for StatementForDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let mut formatted_node = String::new();
        let sfpd = children
            .iter()
            .find(|child| child.node_type == Rule::statement_for_predicate_declaration)
            .map(|child| child.formatted_node.clone())
            .unwrap_or_default();
        let sfs = children
            .iter()
            .find(|child| child.node_type == Rule::statement_for_source)
            .map(|child| child.formatted_node.clone())
            .unwrap_or_default();
        let key = children
            .iter()
            .find(|child| child.node_type == Rule::statement_for_key)
            .map(|child| format!(" {}", child.formatted_node))
            .unwrap_or_default();
        let inner_nodes = children
            .iter()
            .find(|child| child.node_type == Rule::inner_nodes)
            .map(|child| child.formatted_node.clone())
            .unwrap_or_default();
        let inner_nodes_indented = indent_every_line_of_string(inner_nodes);
        formatted_node.push_str(
            format!(
                "for {} in {}{} {{\n{}\n}}",
                sfpd, sfs, key, inner_nodes_indented
            )
            .as_str(),
        );
        formatted_node
    }
}

#[derive(Clone)]
struct StatementForKeyDefaultRule;

impl FormattingRule for StatementForKeyDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let expression = children
            .iter()
            .find(|child| child.node_type == Rule::expression_body)
            .map(|child| child.formatted_node.clone())
            .unwrap_or_default();
        format!("key {}", expression)
    }
}

#[derive(Clone)]
struct StatementIfDefaultRule;

impl FormattingRule for StatementIfDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        children
            .iter()
            .map(|child| child.formatted_node.clone())
            .collect::<Vec<String>>()
            .join("")
    }
}

#[derive(Clone)]
struct StatementIfBranchDefaultRule;

impl FormattingRule for StatementIfBranchDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let exp = children[0].formatted_node.clone();
        let inner_nodes = children[1].formatted_node.clone();
        let inner_nodes_indented = indent_every_line_of_string(inner_nodes);
        format!("if {} {{\n{}\n}}", exp, inner_nodes_indented)
    }
}

#[derive(Clone)]
struct StatementElseIfBranchDefaultRule;

impl FormattingRule for StatementElseIfBranchDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let exp = children[0].formatted_node.clone();
        let inner_nodes = children[1].formatted_node.clone();
        let inner_nodes_indented = indent_every_line_of_string(inner_nodes);
        format!(" else if {} {{\n{}\n}}", exp, inner_nodes_indented)
    }
}

#[derive(Clone)]
struct StatementElseBranchDefaultRule;

impl FormattingRule for StatementElseBranchDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        let inner_nodes = children[0].formatted_node.clone();
        let inner_nodes_indented = indent_every_line_of_string(inner_nodes);
        format!(" else {{\n{}\n}}", inner_nodes_indented)
    }
}

#[derive(Clone)]
struct StatementSlotDefaultRule;

impl FormattingRule for StatementSlotDefaultRule {
    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        match children.first() {
            Some(exp) => format!("slot({})", exp.formatted_node),
            None => "slot()".to_string(),
        }
    }
}

#[derive(Clone)]
struct ForwardRule;

impl FormattingRule for ForwardRule {
    fn is_applicable(&self, _children: &[Child]) -> bool {
        _children.len() > 0
    }

    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        if children.len() == 1 {
            return children.into_iter().next().unwrap().formatted_node;
        }
        children
            .into_iter()
            .map(|child| child.formatted_node)
            .collect()
    }
}

#[derive(Clone)]
struct PrintRule;

impl FormattingRule for PrintRule {
    fn format(&self, node: Pair<Rule>, _children: Vec<Child>) -> String {
        return node.as_str().trim().to_string();
    }
}

#[derive(Clone)]
struct IgnoreRule;

impl FormattingRule for IgnoreRule {
    fn format(&self, _node: Pair<Rule>, _children: Vec<Child>) -> String {
        String::new()
    }
}

#[derive(Clone)]
#[allow(dead_code)]
struct PanicRule;

impl FormattingRule for PanicRule {
    fn format(&self, node: Pair<Rule>, _children: Vec<Child>) -> String {
        let (l, c) = node.as_span().start_pos().line_col();
        panic!(
            "Cannot format pax. {:?} issue at line: {} column: {}",
            node.as_rule(),
            l,
            c
        );
    }
}

#[derive(Clone)]
struct WrapExpressionRule;

impl FormattingRule for WrapExpressionRule {
    fn is_applicable(&self, children: &[Child]) -> bool {
        if children.len() == 1 {
            if children[0].node_type == Rule::expression_body {
                return true;
            }
        }
        return false;
    }

    fn format(&self, _node: Pair<Rule>, children: Vec<Child>) -> String {
        format!("{{{}}}", children[0].formatted_node)
    }
}

#[derive(Clone)]
struct DoNotIndentRule;

impl FormattingRule for DoNotIndentRule {
    fn format(&self, node: Pair<Rule>, _children: Vec<Child>) -> String {
        node.as_str().to_string()
    }
}

fn is_prefix(child: &Child) -> bool {
    PREFIX_OPERATORS.contains(&child.node_type)
}

fn is_infix(child: &Child) -> bool {
    INFIX_OPERATORS.contains(&child.node_type)
}

fn children_longer_than_line_limit(children: &[Child]) -> bool {
    let mut length = 0;
    for child in children {
        length += child.formatted_node.len();
    }
    length > LINE_LIMIT
}

fn has_multi_line_children(children: &[Child]) -> bool {
    for child in children {
        if child.formatted_node.contains('\n') {
            return true;
        }
    }
    false
}

fn greedy_append_with_line_limit(children: Vec<Child>, separator: &str) -> String {
    let mut formatted_node = String::new();
    let mut current_formatted_line = String::new();
    let mut first_line = true;
    for (i, child) in children.iter().enumerate() {
        let child_lines: Vec<&str> = child.formatted_node.split('\n').collect();
        let first_line_of_child = child_lines[0].len();
        if i > 0 {
            current_formatted_line.push_str(separator);
        }

        if current_formatted_line.len() + first_line_of_child > LINE_LIMIT {
            if current_formatted_line != "" {
                if !first_line {
                    current_formatted_line =
                        indent_every_line_of_string(current_formatted_line.clone());
                }
                formatted_node.push_str(&current_formatted_line);
                formatted_node.push_str("\n");
                first_line = false;
                current_formatted_line = String::new();
            }
            current_formatted_line.push_str(&child.formatted_node.clone());
        } else {
            current_formatted_line.push_str(&child.formatted_node);
        }
    }
    if !first_line {
        current_formatted_line = indent_every_line_of_string(current_formatted_line.clone());
    }
    formatted_node.push_str(&current_formatted_line);
    formatted_node
}

fn n_indentation_string(n: usize) -> String {
    " ".repeat(INDENTATION).repeat(n)
}

pub fn indent_every_line_of_string(string: String) -> String {
    let mut result = String::new();
    for line in string.lines() {
        result.push_str(&n_indentation_string(1));
        result.push_str(line);
        result.push_str("\n");
    }
    result.trim_end_matches("\n").to_string()
}
