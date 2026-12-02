//! Static font-source discovery shared by the target packagers and direct Cargo builds.
use pax_manifest::{
    GradientElement, GradientShapeDefinition, LiteralBlockDefinition, PaxExpression, PaxManifest,
    SettingElement, SettingsBlockElement, ValueDefinition,
};
use pax_runtime_api::PaxValue;
use serde_json::Value as JsonValue;
use std::collections::HashSet;

/// Authored source identity collected from a Pax font value.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct WebFontSource {
    pub family: String,
    pub url: String,
}

/// Collect literal font declarations from the compiled component catalog.
pub fn collect_web_font_sources(manifest: &PaxManifest) -> Vec<WebFontSource> {
    collect_components(manifest.components.values())
}

/// Native package inputs come from reachable runnable trees. Auxiliary component
/// definitions can contain third-party fonts the application never instantiates.
pub fn collect_native_font_sources(
    manifest: &PaxManifest,
    roots: impl IntoIterator<Item = pax_manifest::TypeId>,
) -> Vec<WebFontSource> {
    let mut pending: Vec<_> = roots.into_iter().collect();
    let mut visited = HashSet::new();
    let mut used = Vec::new();
    while let Some(id) = pending.pop() {
        if !visited.insert(id.clone()) {
            continue;
        }
        if let Some(component) = manifest.components.get(&id) {
            if let Some(template) = &component.template {
                pending.extend(template.get_nodes().into_iter().map(|n| n.type_id.clone()));
            }
            used.push(component);
        }
    }
    collect_components(used)
}

fn collect_components<'a>(
    components: impl IntoIterator<Item = &'a pax_manifest::ComponentDefinition>,
) -> Vec<WebFontSource> {
    let mut seen = HashSet::new();
    let mut collected = Vec::new();

    for component in components {
        if let Some(template) = &component.template {
            for node in template.get_nodes() {
                if let Some(settings) = &node.settings {
                    collect_setting_elements(settings, &mut seen, &mut collected);
                }
            }
        }

        if let Some(settings) = &component.settings {
            collect_settings_block_elements(settings, &mut seen, &mut collected);
        }

        for timeline in &component.timelines {
            if let Some(playhead) = &timeline.playhead {
                collect_value_definition(playhead, &mut seen, &mut collected);
            }
            for element in &timeline.elements {
                if let pax_manifest::TimelineBlockElement::SelectorBlock(_, selector_block) =
                    element
                {
                    for element in &selector_block.elements {
                        if let pax_manifest::TimelineSelectorElement::Track(_, track) = element {
                            if let Some(playhead) = &track.playhead {
                                collect_value_definition(playhead, &mut seen, &mut collected);
                            }
                            if let Some(starting_value) = &track.starting_value {
                                collect_value_definition(starting_value, &mut seen, &mut collected);
                            }
                            for element in &track.elements {
                                if let pax_manifest::TimelineTrackElement::Keyframe(keyframe) =
                                    element
                                {
                                    collect_value_definition(
                                        &keyframe.value,
                                        &mut seen,
                                        &mut collected,
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    collected
}

fn collect_settings_block_elements(
    settings: &[SettingsBlockElement],
    seen: &mut HashSet<WebFontSource>,
    collected: &mut Vec<WebFontSource>,
) {
    for setting in settings {
        match setting {
            SettingsBlockElement::SelectorBlock(_, block) => {
                collect_literal_block_definition(block, seen, collected);
            }
            SettingsBlockElement::Conditional(block) => {
                for branch in &block.branches {
                    collect_settings_block_elements(&branch.elements, seen, collected);
                }
            }
            SettingsBlockElement::Handler(_, _)
            | SettingsBlockElement::Transition(_, _)
            | SettingsBlockElement::Comment(_) => {}
        }
    }
}

fn collect_setting_elements(
    settings: &[SettingElement],
    seen: &mut HashSet<WebFontSource>,
    collected: &mut Vec<WebFontSource>,
) {
    for setting in settings {
        match setting {
            SettingElement::Setting(key, value) => {
                if key.token_value == "font" {
                    collect_font_object_sources(value, seen, collected);
                }
                collect_value_definition(value, seen, collected);
            }
            SettingElement::Comment(_) => {}
        }
    }
}

fn collect_literal_block_definition(
    block: &LiteralBlockDefinition,
    seen: &mut HashSet<WebFontSource>,
    collected: &mut Vec<WebFontSource>,
) {
    collect_setting_elements(&block.elements, seen, collected);
}

fn collect_value_definition(
    value: &ValueDefinition,
    seen: &mut HashSet<WebFontSource>,
    collected: &mut Vec<WebFontSource>,
) {
    match value {
        ValueDefinition::List(values) => {
            for value in values {
                collect_value_definition(value, seen, collected);
            }
        }
        ValueDefinition::Block(block) => collect_literal_block_definition(block, seen, collected),
        ValueDefinition::Timeline(track) => {
            if let Some(duration) = &track.duration {
                collect_value_definition(duration, seen, collected);
            }
            if let Some(starting_value) = &track.starting_value {
                collect_value_definition(starting_value, seen, collected);
            }
            for element in &track.elements {
                if let pax_manifest::TimelineTrackElement::Keyframe(keyframe) = element {
                    collect_value_definition(&keyframe.value, seen, collected);
                }
            }
        }
        ValueDefinition::Transition(transition) => {
            if let Some(starting_value) = &transition.starting_value {
                collect_value_definition(starting_value, seen, collected);
            }
            for track in [&transition.enter, &transition.exit].into_iter().flatten() {
                if let Some(duration) = &track.duration {
                    collect_value_definition(duration, seen, collected);
                }
                if let Some(starting_value) = &track.starting_value {
                    collect_value_definition(starting_value, seen, collected);
                }
                for element in &track.elements {
                    if let pax_manifest::TimelineTrackElement::Keyframe(keyframe) = element {
                        collect_value_definition(&keyframe.value, seen, collected);
                    }
                }
            }
        }
        ValueDefinition::Gradient(gradient) => {
            match &gradient.shape {
                GradientShapeDefinition::Mesh { rows } => {
                    collect_value_definition(rows, seen, collected);
                }
                GradientShapeDefinition::Linear { start, end } => {
                    if let Some(start) = start {
                        collect_value_definition(start, seen, collected);
                    }
                    if let Some(end) = end {
                        collect_value_definition(end, seen, collected);
                    }
                }
                GradientShapeDefinition::Radial { start, end, radius } => {
                    collect_value_definition(start, seen, collected);
                    collect_value_definition(end, seen, collected);
                    collect_value_definition(radius, seen, collected);
                }
            }
            for element in &gradient.elements {
                if let GradientElement::Stop(stop) = element {
                    collect_value_definition(&stop.color, seen, collected);
                }
            }
        }
        ValueDefinition::Expression(expression_info) => {
            collect_font_sources_from_expression(&expression_info.expression, seen, collected);
        }
        ValueDefinition::LiteralValue(literal_value) => {
            let Ok(serialized) = serde_json::to_value(literal_value) else {
                return;
            };
            collect_font_sources_from_serialized_json(&serialized, seen, collected);
        }
        ValueDefinition::Undefined
        | ValueDefinition::Identifier(_)
        | ValueDefinition::DoubleBinding(_)
        | ValueDefinition::EventBindingTarget(_) => {}
    }
}

fn collect_font_sources_from_expression(
    expression: &PaxExpression,
    seen: &mut HashSet<WebFontSource>,
    collected: &mut Vec<WebFontSource>,
) {
    let Ok(serialized) = serde_json::to_value(expression) else {
        return;
    };
    collect_font_sources_from_serialized_json(&serialized, seen, collected);
}

fn collect_font_object_sources(
    value: &ValueDefinition,
    seen: &mut HashSet<WebFontSource>,
    collected: &mut Vec<WebFontSource>,
) {
    if let Some(font_source) = parse_font_object_source(value) {
        if seen.insert(font_source.clone()) {
            collected.push(font_source);
        }
    }

    let Ok(serialized) = serde_json::to_value(value) else {
        return;
    };
    collect_font_object_sources_from_serialized_json(&serialized, seen, collected);
}

fn collect_font_object_sources_from_serialized_json(
    value: &JsonValue,
    seen: &mut HashSet<WebFontSource>,
    collected: &mut Vec<WebFontSource>,
) {
    match value {
        JsonValue::Object(map) => {
            if let Some(JsonValue::Array(fields)) = map.get("Object") {
                if let Some(font_source) = parse_font_object_fields(fields) {
                    if seen.insert(font_source.clone()) {
                        collected.push(font_source);
                    }
                }
            }

            for child in map.values() {
                collect_font_object_sources_from_serialized_json(child, seen, collected);
            }
        }
        JsonValue::Array(items) => {
            for item in items {
                collect_font_object_sources_from_serialized_json(item, seen, collected);
            }
        }
        JsonValue::Null | JsonValue::Bool(_) | JsonValue::Number(_) | JsonValue::String(_) => {}
    }
}

fn collect_font_sources_from_serialized_json(
    value: &JsonValue,
    seen: &mut HashSet<WebFontSource>,
    collected: &mut Vec<WebFontSource>,
) {
    match value {
        JsonValue::Object(map) => {
            if let Some(JsonValue::Array(fields)) = map.get("Object") {
                for field in fields {
                    let JsonValue::Array(pair) = field else {
                        continue;
                    };
                    if pair.first().and_then(JsonValue::as_str) == Some("font") {
                        if let Some(font_value) = pair.get(1) {
                            collect_font_object_sources_from_serialized_json(
                                font_value, seen, collected,
                            );
                        }
                    }
                }
            }

            if let Some(function_or_enum) = map.get("FunctionOrEnum") {
                if let Some(font_source) = parse_font_web_source(function_or_enum) {
                    if seen.insert(font_source.clone()) {
                        collected.push(font_source);
                    }
                }
            }
            if let Some(enum_value) = map.get("Enum") {
                if let Some(font_source) = parse_font_web_source(enum_value) {
                    if seen.insert(font_source.clone()) {
                        collected.push(font_source);
                    }
                }
            }

            for child in map.values() {
                collect_font_sources_from_serialized_json(child, seen, collected);
            }
        }
        JsonValue::Array(items) => {
            for item in items {
                collect_font_sources_from_serialized_json(item, seen, collected);
            }
        }
        JsonValue::Null | JsonValue::Bool(_) | JsonValue::Number(_) | JsonValue::String(_) => {}
    }
}

fn parse_font_web_source(value: &JsonValue) -> Option<WebFontSource> {
    let JsonValue::Array(parts) = value else {
        return None;
    };
    if parts.len() != 3 {
        return None;
    }

    let name = parts.first()?.as_str()?;
    let enum_variant = parts.get(1)?.as_str()?;
    if name != "Font" || enum_variant != "Web" {
        return None;
    }

    let JsonValue::Array(args) = parts.get(2)? else {
        return None;
    };
    if args.len() < 2 {
        return None;
    }

    let family = extract_string_literal(&args[0])?;
    let url = extract_string_literal(&args[1])?;

    Some(WebFontSource { family, url })
}

fn parse_font_object_source(value: &ValueDefinition) -> Option<WebFontSource> {
    let (family, url) = match value {
        ValueDefinition::LiteralValue(PaxValue::Object(fields)) => {
            let string_field = |expected_key: &str| {
                fields.iter().find_map(|(key, value)| match value {
                    PaxValue::String(value) if key == expected_key => Some(value.clone()),
                    _ => None,
                })
            };
            let family = string_field("family");
            let url = string_field("url");
            (family, url)
        }
        ValueDefinition::Block(block) => {
            let mut family = None;
            let mut url = None;
            for element in &block.elements {
                let SettingElement::Setting(key, value) = element else {
                    continue;
                };
                let ValueDefinition::LiteralValue(PaxValue::String(value)) = value else {
                    continue;
                };
                match key.token_value.as_str() {
                    "family" => family = Some(value.clone()),
                    "url" => url = Some(value.clone()),
                    _ => {}
                }
            }
            (family, url)
        }
        _ => return None,
    };

    let family = family?;
    let url = url?;
    (!url.is_empty()).then_some(WebFontSource { family, url })
}

fn parse_font_object_fields(fields: &[JsonValue]) -> Option<WebFontSource> {
    let mut family = None;
    let mut url = None;
    for field in fields {
        let JsonValue::Array(pair) = field else {
            continue;
        };
        let key = pair.first()?.as_str()?;
        let value = pair.get(1)?;
        match key {
            "family" => family = extract_string_literal(value),
            "url" => url = extract_string_literal(value),
            _ => {}
        }
    }

    let family = family?;
    let url = url?;
    (!url.is_empty()).then_some(WebFontSource { family, url })
}

fn extract_string_literal(value: &JsonValue) -> Option<String> {
    match value {
        JsonValue::String(value) => Some(value.clone()),
        JsonValue::Object(map) => {
            if let Some(string_value) = map.get("String") {
                return string_value.as_str().map(ToString::to_string);
            }
            if let Some(primary) = map.get("Primary") {
                return extract_string_literal(primary);
            }
            if let Some(literal) = map.get("Literal") {
                return literal.as_str().map(ToString::to_string);
            }
            None
        }
        JsonValue::Array(items) => items.iter().find_map(extract_string_literal),
        JsonValue::Null | JsonValue::Bool(_) | JsonValue::Number(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::static_analysis;
    use serde_json::json;
    use std::path::Path;
    #[test]
    fn parses_font_web_literal_enum_shape() {
        let value = json!([
            "Font",
            "Web",
            [
                { "String": "Oxanium" },
                { "String": "https://fonts.googleapis.com/css2?family=Oxanium:wght@400;600;700;800&display=swap" },
                { "Enum": ["FontStyle", "Normal", []] },
                { "Enum": ["FontWeight", "Bold", []] }
            ]
        ]);

        let source = parse_font_web_source(&value).expect("expected font source");
        assert_eq!(source.family, "Oxanium");
        assert_eq!(
            source.url,
            "https://fonts.googleapis.com/css2?family=Oxanium:wght@400;600;700;800&display=swap"
        );
    }

    #[test]
    fn parses_font_object_shape() {
        let value = json!([
            ["family", { "String": "Oxanium" }],
            ["url", { "String": "https://fonts.googleapis.com/css2?family=Oxanium:wght@400;600;700;800&display=swap" }],
            ["weight", { "Numeric": { "I64": 700 } }]
        ]);

        let source = parse_font_object_fields(value.as_array().unwrap())
            .expect("expected object font source");
        assert_eq!(source.family, "Oxanium");
        assert_eq!(
            source.url,
            "https://fonts.googleapis.com/css2?family=Oxanium:wght@400;600;700;800&display=swap"
        );
    }

    #[test]
    fn collects_font_web_sources_from_literal_value_json() {
        let value = json!({
            "LiteralValue": {
                "Object": [
                    [
                        "font",
                        {
                            "Enum": [
                                "Font",
                                "Web",
                                [
                                    { "String": "Space Mono" },
                                    { "String": "https://fonts.googleapis.com/css2?family=Space+Mono:wght@400;700&display=swap" }
                                ]
                            ]
                        }
                    ]
                ]
            }
        });

        let mut seen = HashSet::new();
        let mut collected = Vec::new();
        collect_font_sources_from_serialized_json(&value, &mut seen, &mut collected);

        assert_eq!(collected.len(), 1);
        assert_eq!(collected[0].family, "Space Mono");
        assert_eq!(
            collected[0].url,
            "https://fonts.googleapis.com/css2?family=Space+Mono:wght@400;700&display=swap"
        );
    }

    #[test]
    fn collects_font_web_sources_from_contextual_object_json() {
        let value = json!({
            "LiteralValue": {
                "Object": [
                    ["family", { "String": "Space Mono" }],
                    ["url", { "String": "https://fonts.googleapis.com/css2?family=Space+Mono:wght@400;700&display=swap" }],
                    ["weight", { "Enum": ["FontWeight", "Bold", []] }]
                ]
            }
        });

        let mut seen = HashSet::new();
        let mut collected = Vec::new();
        collect_font_object_sources_from_serialized_json(&value, &mut seen, &mut collected);

        assert_eq!(collected.len(), 1);
        assert_eq!(collected[0].family, "Space Mono");
        assert_eq!(
            collected[0].url,
            "https://fonts.googleapis.com/css2?family=Space+Mono:wght@400;700&display=swap"
        );
    }

    #[test]
    fn collects_object_font_source_from_static_manifest() {
        let manifest = static_analysis::build_manifest(Path::new("../examples/fixtures/increment"))
            .expect("increment manifest should build");
        let collected = collect_web_font_sources(&manifest);

        assert!(collected.iter().any(|source| {
            source.family == "Roboto"
                && source.url
                    == "https://fonts.googleapis.com/css2?family=Roboto:wght@300&display=swap"
        }));
    }
}
