use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

use pax_language::interpreter::{PaxExpression, PaxPrimary, PaxUnit};

use crate::{
    constants::{COMMON_PROPERTIES, COMMON_PROPERTIES_TYPE},
    LiteralBlockDefinition, PaxManifest, PropertyDefinition, SelectorExpr, SettingElement,
    SettingsBlockElement, TemplateNodeDefinition, TemplateNodeId, TimelineBlockElement,
    TimelineDefinition, TimelineSelectorBlockDefinition, TimelineSelectorElement,
    TransitionDefinition, TypeId, UniqueTemplateNodeIdentifier, ValueDefinition,
};

pub const TRANSITION_PHASE_IDLE: u64 = 0;
pub const TRANSITION_PHASE_ENTER: u64 = 1;
pub const TRANSITION_PHASE_EXIT: u64 = 2;
pub const TRANSITION_PLAYHEAD_SYMBOL: &str = "@transition_playhead";
pub const TRANSITION_PLAYHEAD_MILLIS_SYMBOL: &str = "@transition_playhead_millis";
pub const TRANSITION_PHASE_SYMBOL: &str = "@transition_phase";
pub const TRANSITION_GENERATION_SYMBOL: &str = "@transition_generation";
pub const TRANSITION_TAKEOVER_SYMBOL: &str = "@transition_takeover";
pub const DEFAULT_OUT_TRANSITION_TIMEOUT_MS: u64 = 5_000;

#[derive(Clone, Default, Debug)]
pub struct ComponentTransitionBindingInfo {
    pub enter: Option<String>,
    pub exit: Option<String>,
}

#[derive(Clone, Debug)]
enum ElementTransitionBinding {
    Named(String),
    Inline(LiteralBlockDefinition),
}

#[derive(Clone, Default, Debug)]
struct ElementTransitionBindingInfo {
    enter: Option<ElementTransitionBinding>,
    exit: Option<ElementTransitionBinding>,
}

#[derive(Clone, Default, Debug)]
pub struct ComponentTransitionConfig {
    pub has_enter: bool,
    pub enter_frame_count: u64,
    pub enter_millis_count: Option<u64>,
    pub enter_dynamic_durations: Vec<ValueDefinition>,
    pub enter_sources: Vec<UniqueTemplateNodeIdentifier>,
    pub has_exit: bool,
    pub exit_frame_count: u64,
    pub exit_millis_count: Option<u64>,
    pub exit_dynamic_durations: Vec<ValueDefinition>,
    pub exit_sources: Vec<UniqueTemplateNodeIdentifier>,
    pub timeout_ms: u64,
}

impl ComponentTransitionConfig {
    pub fn merge_from(&mut self, other: ComponentTransitionConfig) {
        self.has_enter |= other.has_enter;
        self.enter_frame_count = self.enter_frame_count.max(other.enter_frame_count);
        self.enter_millis_count =
            max_optional_u64(self.enter_millis_count, other.enter_millis_count);
        self.enter_dynamic_durations
            .extend(other.enter_dynamic_durations);
        self.has_exit |= other.has_exit;
        self.exit_frame_count = self.exit_frame_count.max(other.exit_frame_count);
        self.exit_millis_count = max_optional_u64(self.exit_millis_count, other.exit_millis_count);
        self.exit_dynamic_durations
            .extend(other.exit_dynamic_durations);
        self.timeout_ms = self.timeout_ms.max(other.timeout_ms);

        for source in other.enter_sources {
            if !self.enter_sources.contains(&source) {
                self.enter_sources.push(source);
            }
        }
        for source in other.exit_sources {
            if !self.exit_sources.contains(&source) {
                self.exit_sources.push(source);
            }
        }
    }
}

fn max_optional_u64(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TimelineClockUnit {
    Frames,
    Millis,
}

#[derive(Serialize, Debug)]
/// Template context for generating a component's cartridge code.
pub struct ComponentInfo {
    pub type_id: TypeId,
    pub pascal_identifier: String,
    /// Collision-free Rust helper prefix derived from the complete component type identity.
    pub symbol_identifier: String,
    pub primitive_instance_import_path: Option<String>,
    pub properties: Vec<PropertyInfo>,
    pub handlers: Vec<HandlerInfo>,
}

fn component_symbol_identifier(type_id: &TypeId) -> String {
    use std::fmt::Write;

    // Encoding every byte avoids both same-leaf names across crates/modules and
    // collisions between punctuation escapes and literal text in an identifier.
    // This names generated Rust only; runtime and baked type IDs stay unchanged.
    let mut symbol = String::from("PaxComponent_");
    for byte in type_id.get_unique_identifier().bytes() {
        write!(&mut symbol, "{byte:02x}").unwrap();
    }
    symbol
}

#[derive(Serialize, Debug)]
/// Property entry passed into cartridge codegen templates.
pub struct PropertyInfo {
    pub name: String,
    pub property_type: PropertyDefinition,
}

#[derive(Serialize, Debug)]
/// Event handler entry passed into cartridge codegen templates.
pub struct HandlerInfo {
    pub name: String,
    pub args_type: Option<String>,
}

impl PaxManifest {
    pub fn get_component_handlers(&self, type_id: &TypeId) -> Vec<(String, Vec<String>)> {
        let mut handlers = Vec::new();
        if let Some(component) = self.components.get(type_id) {
            if let Some(settings) = &component.settings {
                for setting in settings {
                    if let SettingsBlockElement::Handler(key, values) = setting {
                        handlers.push((
                            key.token_value.clone(),
                            values
                                .iter()
                                .map(|v| self.clean_handler(v.token_value.clone()))
                                .collect(),
                        ));
                    }
                }
            }
        }
        handlers
    }

    pub fn event_to_args_map(&self) -> HashMap<String, Option<String>> {
        let mut map = HashMap::new();
        let mut add = |from: &str, to: &str| {
            map.insert(from.to_owned(), Some(to.to_owned()));
        };
        add("scroll", "Scroll");
        add("touch_start", "TouchStart");
        add("touch_move", "TouchMove");
        add("touch_end", "TouchEnd");
        add("touch_cancel", "TouchCancel");
        add("key_down", "KeyDown");
        add("key_up", "KeyUp");
        add("key_press", "KeyPress");
        add("checkbox_change", "CheckboxChange");
        add("slider_change", "SliderChange");
        add("button_click", "ButtonClick");
        add("submit", "Submit");
        add("photo_picker_change", "PhotoPickerChange");
        add("textbox_change", "TextboxChange");
        add("text_input", "TextInput");
        add("textbox_input", "TextboxInput");
        add("click", "Click");
        add("click_outside", "Click");
        add("tap", "Click");
        add("mouse_down", "MouseDown");
        add("mouse_up", "MouseUp");
        add("mouse_cancel", "MouseCancel");
        add("mouse_move", "MouseMove");
        add("mouse_over", "MouseOver");
        add("mouse_out", "MouseOut");
        add("viewport_proximity_enter", "ViewportProximityEnter");
        add("viewport_proximity_change", "ViewportProximityChange");
        add("viewport_proximity_exit", "ViewportProximityExit");
        add("double_click", "DoubleClick");
        add("context_menu", "ContextMenu");
        add("wheel", "Wheel");
        add("drop", "Drop");
        add("gyro", "Gyro");
        add("accel", "Accel");
        add("focused", "Focus");
        add("select_start", "SelectStart");

        map.insert("pre_render".to_string(), None);
        map.insert("mount".to_string(), None);
        map.insert("unmount".to_string(), None);
        map.insert("pre_unmount".to_string(), None);
        map.insert("tick".to_string(), None);
        map
    }

    fn clean_handler(&self, handler: String) -> String {
        handler.replace("self.", "").replace("this.", "")
    }

    pub fn generate_codegen_component_info(&self) -> Vec<ComponentInfo> {
        let mut component_infos = Vec::new();
        let event_map = self.event_to_args_map();

        // get all the properties for this commonent type
        for (type_id, component) in &self.components {
            // No need to generate helpers on simple types
            if component.is_struct_only_component {
                continue;
            }

            let mut properties = Vec::new();
            for property in &self.type_table[type_id].property_definitions {
                properties.push(PropertyInfo {
                    name: property.name.clone(),
                    property_type: property.clone(),
                });
            }

            let mut handler_data = Vec::new();

            // pull all handlers from the component settings
            if let Some(settings) = &component.settings {
                for setting in settings {
                    if let SettingsBlockElement::Handler(key, values) = setting {
                        for value in values {
                            let event_args = event_map
                                .get(key.token_value.as_str())
                                .expect("custom handlers not supported in settings block")
                                .as_ref();
                            handler_data.push(HandlerInfo {
                                name: self.clean_handler(value.token_value.clone()),
                                args_type: event_args.map(|t| format!("Event<{}>", &t)),
                            });
                        }
                    }
                }
            }

            // pull all handlers from the template inline settings
            if let Some(template) = &component.template {
                for tnd in template.get_nodes() {
                    if let Some(settings) = &tnd.settings {
                        for setting in settings {
                            if let SettingElement::Setting(key, value) = setting {
                                if let ValueDefinition::EventBindingTarget(e) = value {
                                    let event_args = event_map
                                        .get(key.token_value.as_str())
                                        .and_then(|v| v.as_ref());
                                    handler_data.push(HandlerInfo {
                                        name: self.clean_handler(e.name.clone()),
                                        args_type: event_args.map(|t| format!("Event<{}>", &t)),
                                    });
                                }
                            }
                        }
                    }
                }
            }

            component_infos.push(ComponentInfo {
                type_id: component.type_id.clone(),
                pascal_identifier: component.type_id.get_pascal_identifier().unwrap(),
                symbol_identifier: component_symbol_identifier(&component.type_id),
                primitive_instance_import_path: component.primitive_instance_import_path.clone(),
                properties,
                handlers: handler_data,
            });
        }
        component_infos
    }

    pub fn get_inline_properties(
        &self,
        containing_component_type_id: &TypeId,
        node_id: &TemplateNodeId,
        tnd: &TemplateNodeDefinition,
    ) -> BTreeMap<String, ValueDefinition> {
        let component = self.components.get(&containing_component_type_id).unwrap();
        let settings = Self::merge_inline_settings_with_settings_block(tnd, &component.settings);
        let mut map = BTreeMap::new();
        if let Some(settings) = settings {
            for setting in settings {
                if let SettingElement::Setting(key, value) = setting {
                    if Self::is_transition_setting_key(&key.token_value) {
                        continue;
                    }
                    match value {
                        ValueDefinition::LiteralValue(_)
                        | ValueDefinition::List(_)
                        | ValueDefinition::Block(_)
                        | ValueDefinition::Timeline(_)
                        | ValueDefinition::Transition(_)
                        | ValueDefinition::Gradient(_)
                        | ValueDefinition::Expression(_)
                        | ValueDefinition::Identifier(_)
                        | ValueDefinition::DoubleBinding(_) => {
                            map.insert(key.token_value, value);
                        }
                        ValueDefinition::EventBindingTarget(_) | ValueDefinition::Undefined => {}
                    }
                }
            }
        }
        Self::merge_inline_timelines_with_timeline_blocks(
            &mut map,
            &tnd.settings,
            &component.timelines,
            &component.settings,
        );
        self.merge_element_level_transitions_with_timeline_blocks(
            &mut map,
            containing_component_type_id,
            node_id,
            tnd,
        );
        map
    }

    pub fn get_inline_common_properties(
        &self,
        containing_component_type_id: &TypeId,
        node_id: &TemplateNodeId,
        tnd: &TemplateNodeDefinition,
    ) -> BTreeMap<String, ValueDefinition> {
        let component = self.components.get(containing_component_type_id).unwrap();
        let settings = Self::merge_inline_settings_with_settings_block(tnd, &component.settings);
        let mut map = BTreeMap::new();
        if let Some(settings) = &settings {
            for setting in settings {
                if let SettingElement::Setting(key, value) = setting {
                    if Self::is_transition_setting_key(&key.token_value) {
                        continue;
                    }
                    match value {
                        ValueDefinition::LiteralValue(_)
                        | ValueDefinition::List(_)
                        | ValueDefinition::Block(_)
                        | ValueDefinition::Timeline(_)
                        | ValueDefinition::Transition(_)
                        | ValueDefinition::Gradient(_)
                        | ValueDefinition::Expression(_)
                        | ValueDefinition::Identifier(_) => {
                            if CommonProperty::get_common_properties().contains(&key.token_value) {
                                map.insert(key.token_value.clone(), value.clone());
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        Self::merge_inline_timelines_with_timeline_blocks(
            &mut map,
            &tnd.settings,
            &component.timelines,
            &component.settings,
        );
        self.merge_element_level_transitions_with_timeline_blocks(
            &mut map,
            containing_component_type_id,
            node_id,
            tnd,
        );
        map.retain(|key, _| CommonProperty::get_common_properties().contains(key));
        map
    }

    pub fn get_inline_event_handlers(&self, tnd: &TemplateNodeDefinition) -> Vec<(String, String)> {
        let mut handlers = Vec::new();
        if let Some(settings) = &tnd.settings {
            for setting in settings {
                if let SettingElement::Setting(key, value) = setting {
                    match value {
                        ValueDefinition::EventBindingTarget(e) => {
                            if matches!(key.token_value.as_str(), "in" | "out") {
                                continue;
                            }
                            handlers.push((
                                key.token_value.clone(),
                                self.clean_handler(e.name.clone()),
                            ));
                        }
                        _ => {}
                    }
                }
            }
        }
        handlers
    }

    fn pull_matched_identifiers_from_inline(
        inline_settings: &Option<Vec<SettingElement>>,
        s: String,
    ) -> Vec<String> {
        let mut ret = Vec::new();
        if let Some(val) = inline_settings {
            let matched_settings = val.iter().filter(|e| match e {
                SettingElement::Setting(token, _) => token.token_value == s.as_str(),
                _ => false,
            });
            for e in matched_settings {
                if let SettingElement::Setting(_, value) = e {
                    match value {
                        ValueDefinition::Identifier(s) => ret.push(s.name.clone()),
                        _ => {}
                    };
                }
            }
        }
        ret
    }

    fn pull_settings_with_selector(
        settings: &Option<Vec<SettingsBlockElement>>,
        selector: &SelectorExpr,
    ) -> Vec<SettingElement> {
        settings
            .as_ref()
            .map(|val| {
                let mut merged_setting = Vec::new();
                for settings_value in val.iter() {
                    let SettingsBlockElement::SelectorBlock(token, value) = settings_value else {
                        continue;
                    };
                    let Ok(candidate) = SelectorExpr::parse(&token.token_value) else {
                        continue;
                    };
                    if &candidate == selector {
                        merged_setting.extend(value.elements.clone());
                    }
                }
                merged_setting
            })
            .unwrap_or_default()
    }

    fn pull_type_settings_for_node(
        settings: &Option<Vec<SettingsBlockElement>>,
        tnd: &TemplateNodeDefinition,
    ) -> Vec<SettingElement> {
        settings
            .as_ref()
            .map(|val| {
                let mut merged_setting = Vec::new();
                for settings_value in val.iter() {
                    let SettingsBlockElement::SelectorBlock(token, value) = settings_value else {
                        continue;
                    };
                    let Ok(selector) = SelectorExpr::parse(&token.token_value) else {
                        continue;
                    };
                    if matches!(selector, SelectorExpr::Type(_))
                        && tnd.selector_info.matches(&tnd.type_id, &selector)
                    {
                        merged_setting.extend(value.elements.clone());
                    }
                }
                merged_setting
            })
            .unwrap_or_default()
    }

    fn has_inline_property(
        inline_settings: &Option<Vec<SettingElement>>,
        property_name: &str,
    ) -> bool {
        inline_settings
            .as_ref()
            .map(|settings| {
                settings.iter().any(|setting| match setting {
                    SettingElement::Setting(token, _) => token.token_value == property_name,
                    SettingElement::Comment(_) => false,
                })
            })
            .unwrap_or(false)
    }

    fn is_transition_setting_key(key: &str) -> bool {
        matches!(key, "in" | "out")
    }

    fn timeline_target_matches_node(target: &str, ids: &[String]) -> bool {
        if let Some(id) = target.strip_prefix('#') {
            return ids.iter().any(|candidate| candidate == id);
        }
        false
    }

    fn timeline_target_is_local(target: &str) -> bool {
        matches!(target, "self" | "this")
    }

    fn timeline_label(timeline_definition: &TimelineDefinition, ordinal: usize) -> String {
        timeline_definition
            .name
            .as_ref()
            .map(|token| token.token_value.clone())
            .unwrap_or_else(|| format!("#{}", ordinal + 1))
    }

    fn timeline_name(timeline_definition: &TimelineDefinition) -> Option<&str> {
        timeline_definition
            .name
            .as_ref()
            .map(|token| token.token_value.as_str())
    }

    fn transition_bindings_from_settings(
        settings: &Option<Vec<SettingsBlockElement>>,
    ) -> ComponentTransitionBindingInfo {
        let mut bindings = ComponentTransitionBindingInfo::default();
        if let Some(settings) = settings {
            for setting in settings {
                if let SettingsBlockElement::Transition(key, value) = setting {
                    match key.token_value.as_str() {
                        "in" => bindings.enter = Some(value.token_value.clone()),
                        "out" => bindings.exit = Some(value.token_value.clone()),
                        _ => {}
                    }
                }
            }
        }
        bindings
    }

    fn transition_bindings_from_inline_settings(
        settings: &Option<Vec<SettingElement>>,
    ) -> ElementTransitionBindingInfo {
        let mut bindings = ElementTransitionBindingInfo::default();
        if let Some(settings) = settings {
            for setting in settings {
                let SettingElement::Setting(key, value) = setting else {
                    continue;
                };
                if !matches!(key.token_value.as_str(), "in" | "out") {
                    continue;
                }
                let binding = match value {
                    ValueDefinition::Identifier(identifier)
                    | ValueDefinition::EventBindingTarget(identifier) => {
                        Some(ElementTransitionBinding::Named(identifier.name.clone()))
                    }
                    ValueDefinition::Block(block) => {
                        Some(ElementTransitionBinding::Inline(block.clone()))
                    }
                    _ => None,
                };
                match (key.token_value.as_str(), binding) {
                    ("in", Some(binding)) => bindings.enter = Some(binding),
                    ("out", Some(binding)) => bindings.exit = Some(binding),
                    _ => {}
                }
            }
        }
        bindings
    }

    pub fn get_component_transition_bindings(
        &self,
        component_type_id: &TypeId,
    ) -> ComponentTransitionBindingInfo {
        self.components
            .get(component_type_id)
            .map(|component| Self::transition_bindings_from_settings(&component.settings))
            .unwrap_or_default()
    }

    fn timeline_track_frame_count(
        timeline_definition: &TimelineDefinition,
        track: &crate::TimelineTrackDefinition,
    ) -> u64 {
        // Non-looping playback clamps to an authored duration. Completion must
        // use that same clock, rather than also waiting for nominally converted
        // ticks or for a marker beyond the reachable playhead.
        if let Some(duration) = Self::timeline_track_literal_duration(timeline_definition, track) {
            return Some(duration)
                .filter(|duration| duration.is_frame_based())
                .map(|duration| duration.as_frames_f64().max(0.0).ceil() as u64)
                .unwrap_or_default();
        }
        // Dynamic durations still use the existing marker gates. Removing them
        // also removes the fallback when an expression cannot be evaluated;
        // separating those cases requires per-track runtime fallback metadata.
        let dynamic = Self::timeline_track_duration_value(timeline_definition, track).is_some();
        if !dynamic
            && Self::timeline_duration_clock_unit(timeline_definition, track)
                == TimelineClockUnit::Millis
        {
            return 0;
        }
        let mut max_frame = 0;
        let mut uses_percent_markers = false;
        for keyframe in track.keyframes() {
            match keyframe.marker {
                crate::TimelineMarker::Frame(frame) => max_frame = max_frame.max(frame),
                crate::TimelineMarker::Duration(duration) => {
                    max_frame = max_frame.max(duration.as_frames_f64().max(0.0).ceil() as u64)
                }
                crate::TimelineMarker::Percent(_) => uses_percent_markers = true,
            }
        }
        if uses_percent_markers && !dynamic {
            max_frame.max(100)
        } else {
            max_frame
        }
    }

    fn duration_value_definition_clock_unit(value: &ValueDefinition) -> Option<TimelineClockUnit> {
        match value {
            ValueDefinition::LiteralValue(pax_runtime_api::PaxValue::Duration(duration)) => {
                if duration.is_frame_based() {
                    Some(TimelineClockUnit::Frames)
                } else {
                    Some(TimelineClockUnit::Millis)
                }
            }
            ValueDefinition::LiteralValue(pax_runtime_api::PaxValue::Numeric(_)) => {
                Some(TimelineClockUnit::Frames)
            }
            ValueDefinition::Expression(info) => Self::expression_clock_unit(&info.expression),
            _ => None,
        }
    }

    fn literal_duration_value(value: &ValueDefinition) -> Option<pax_runtime_api::Duration> {
        match value {
            ValueDefinition::LiteralValue(pax_runtime_api::PaxValue::Duration(duration)) => {
                Some(*duration)
            }
            ValueDefinition::LiteralValue(pax_runtime_api::PaxValue::Numeric(value)) => {
                Some(pax_runtime_api::Duration::Frames(*value))
            }
            _ => None,
        }
    }

    fn timeline_track_duration_value<'a>(
        timeline_definition: &'a TimelineDefinition,
        track: &'a crate::TimelineTrackDefinition,
    ) -> Option<&'a ValueDefinition> {
        track
            .duration
            .as_deref()
            .or(timeline_definition.duration.as_ref())
    }

    fn timeline_track_dynamic_duration(
        timeline_definition: &TimelineDefinition,
        track: &crate::TimelineTrackDefinition,
    ) -> Option<ValueDefinition> {
        Self::timeline_track_duration_value(timeline_definition, track)
            .filter(|value| Self::literal_duration_value(value).is_none())
            .cloned()
    }

    fn timeline_track_literal_duration(
        timeline_definition: &TimelineDefinition,
        track: &crate::TimelineTrackDefinition,
    ) -> Option<pax_runtime_api::Duration> {
        Self::timeline_track_duration_value(timeline_definition, track)
            .and_then(Self::literal_duration_value)
    }

    fn expression_clock_unit(expression: &PaxExpression) -> Option<TimelineClockUnit> {
        match expression {
            PaxExpression::Primary(primary) => match primary.as_ref() {
                PaxPrimary::Grouped(_, Some(PaxUnit::Milliseconds | PaxUnit::Seconds)) => {
                    Some(TimelineClockUnit::Millis)
                }
                PaxPrimary::Grouped(_, Some(PaxUnit::Frames)) => Some(TimelineClockUnit::Frames),
                PaxPrimary::Grouped(inner, _) => Self::expression_clock_unit(inner),
                PaxPrimary::Literal(pax_runtime_api::PaxValue::Duration(duration)) => {
                    if duration.is_frame_based() {
                        Some(TimelineClockUnit::Frames)
                    } else {
                        Some(TimelineClockUnit::Millis)
                    }
                }
                PaxPrimary::Literal(pax_runtime_api::PaxValue::Numeric(_)) => {
                    Some(TimelineClockUnit::Frames)
                }
                _ => None,
            },
            _ => None,
        }
    }

    fn timeline_duration_clock_unit(
        timeline_definition: &TimelineDefinition,
        track: &crate::TimelineTrackDefinition,
    ) -> TimelineClockUnit {
        if let Some(duration) = Self::timeline_track_duration_value(timeline_definition, track) {
            return Self::duration_value_definition_clock_unit(duration)
                .unwrap_or(TimelineClockUnit::Frames);
        }
        // Match runtime timeline_scale when no duration is authored. Dynamic
        // durations are resolved by the runtime and retain their existing path.
        if track.keyframes().any(|keyframe| {
            matches!(
                keyframe.marker,
                crate::TimelineMarker::Duration(duration) if !duration.is_frame_based()
            )
        }) {
            TimelineClockUnit::Millis
        } else {
            TimelineClockUnit::Frames
        }
    }

    fn timeline_track_millis_count(
        timeline_definition: &TimelineDefinition,
        track: &crate::TimelineTrackDefinition,
    ) -> Option<u64> {
        if let Some(duration) = Self::timeline_track_literal_duration(timeline_definition, track) {
            return Some(duration)
                .filter(|duration| !duration.is_frame_based())
                .map(|duration| duration.as_milliseconds_f64().max(0.0).ceil() as u64);
        }
        let dynamic = Self::timeline_track_duration_value(timeline_definition, track).is_some();
        if !dynamic
            && Self::timeline_duration_clock_unit(timeline_definition, track)
                == TimelineClockUnit::Frames
        {
            return None;
        }
        let mut max_millis: Option<f64> = None;

        for keyframe in track.keyframes() {
            if let crate::TimelineMarker::Duration(duration) = keyframe.marker {
                if !duration.is_frame_based() {
                    max_millis = Some(
                        max_millis
                            .unwrap_or_default()
                            .max(duration.as_milliseconds_f64()),
                    );
                }
            } else if !dynamic && matches!(keyframe.marker, crate::TimelineMarker::Percent(_)) {
                max_millis = Some(max_millis.unwrap_or_default().max(100.0));
            }
        }

        max_millis.map(|value| value.max(0.0).ceil() as u64)
    }

    fn timeline_millis_count(timeline_definition: &TimelineDefinition) -> Option<u64> {
        let mut max_millis: Option<u64> = None;
        let mut has_tracks = false;

        for element in &timeline_definition.elements {
            if let TimelineBlockElement::SelectorBlock(_, block) = element {
                for selector_element in &block.elements {
                    if let TimelineSelectorElement::Track(_, track) = selector_element {
                        has_tracks = true;
                        if let Some(track_millis) =
                            Self::timeline_track_millis_count(timeline_definition, track)
                        {
                            max_millis = Some(max_millis.unwrap_or_default().max(track_millis));
                        }
                    }
                }
            }
        }

        if has_tracks {
            max_millis
        } else {
            // A trackless transition can still declare a duration. Otherwise
            // the block duration is only a default: overridden tracks must not
            // inherit an additional completion gate in the other clock.
            timeline_definition
                .duration
                .as_ref()
                .and_then(Self::literal_duration_value)
                .filter(|duration| !duration.is_frame_based())
                .map(|duration| duration.as_milliseconds_f64().max(0.0).ceil() as u64)
        }
    }

    fn timeline_frame_count(timeline_definition: &TimelineDefinition) -> u64 {
        let mut max_frame = 0;
        let mut has_tracks = false;
        for element in &timeline_definition.elements {
            if let TimelineBlockElement::SelectorBlock(_, block) = element {
                for selector_element in &block.elements {
                    if let TimelineSelectorElement::Track(_, track) = selector_element {
                        has_tracks = true;
                        max_frame = max_frame
                            .max(Self::timeline_track_frame_count(timeline_definition, track));
                    }
                }
            }
        }
        if has_tracks {
            max_frame
        } else {
            timeline_definition
                .duration
                .as_ref()
                .and_then(Self::literal_duration_value)
                .filter(|duration| duration.is_frame_based())
                .map(|duration| duration.as_frames_f64().max(0.0).ceil() as u64)
                .unwrap_or_default()
        }
    }

    fn timeline_dynamic_durations(
        timeline_definition: &TimelineDefinition,
    ) -> Vec<ValueDefinition> {
        let mut durations = Vec::new();
        for element in &timeline_definition.elements {
            if let TimelineBlockElement::SelectorBlock(_, block) = element {
                for selector_element in &block.elements {
                    if let TimelineSelectorElement::Track(_, track) = selector_element {
                        if let Some(duration) =
                            Self::timeline_track_dynamic_duration(timeline_definition, track)
                        {
                            durations.push(duration);
                        }
                    }
                }
            }
        }
        durations
    }

    fn add_dynamic_durations_to_transition_config(
        config: &mut ComponentTransitionConfig,
        timeline: &TimelineDefinition,
        transition_kind: u64,
    ) {
        let durations = Self::timeline_dynamic_durations(timeline);
        match transition_kind {
            TRANSITION_PHASE_ENTER => config.enter_dynamic_durations.extend(durations),
            TRANSITION_PHASE_EXIT => config.exit_dynamic_durations.extend(durations),
            _ => {}
        }
    }

    pub fn get_component_transition_config(
        &self,
        component_type_id: &TypeId,
    ) -> ComponentTransitionConfig {
        let Some(component) = self.components.get(component_type_id) else {
            return ComponentTransitionConfig::default();
        };
        let bindings = Self::transition_bindings_from_settings(&component.settings);
        let mut config = ComponentTransitionConfig {
            timeout_ms: DEFAULT_OUT_TRANSITION_TIMEOUT_MS,
            ..Default::default()
        };

        for timeline in &component.timelines {
            match Self::timeline_transition_kind(timeline, &bindings) {
                Some(TRANSITION_PHASE_ENTER) => {
                    config.has_enter = true;
                    config.enter_frame_count = config
                        .enter_frame_count
                        .max(Self::timeline_frame_count(timeline));
                    if let Some(millis) = Self::timeline_millis_count(timeline) {
                        config.enter_millis_count =
                            Some(config.enter_millis_count.unwrap_or_default().max(millis));
                    }
                    Self::add_dynamic_durations_to_transition_config(
                        &mut config,
                        timeline,
                        TRANSITION_PHASE_ENTER,
                    );
                }
                Some(TRANSITION_PHASE_EXIT) => {
                    config.has_exit = true;
                    config.exit_frame_count = config
                        .exit_frame_count
                        .max(Self::timeline_frame_count(timeline));
                    if let Some(millis) = Self::timeline_millis_count(timeline) {
                        config.exit_millis_count =
                            Some(config.exit_millis_count.unwrap_or_default().max(millis));
                    }
                    Self::add_dynamic_durations_to_transition_config(
                        &mut config,
                        timeline,
                        TRANSITION_PHASE_EXIT,
                    );
                }
                _ => {}
            }
        }

        config
    }

    fn add_timeline_to_transition_config(
        config: &mut ComponentTransitionConfig,
        timeline: &TimelineDefinition,
        transition_kind: u64,
        source: &UniqueTemplateNodeIdentifier,
    ) {
        config.timeout_ms = config.timeout_ms.max(DEFAULT_OUT_TRANSITION_TIMEOUT_MS);
        match transition_kind {
            TRANSITION_PHASE_ENTER => {
                config.has_enter = true;
                config.enter_frame_count = config
                    .enter_frame_count
                    .max(Self::timeline_frame_count(timeline));
                if let Some(millis) = Self::timeline_millis_count(timeline) {
                    config.enter_millis_count =
                        Some(config.enter_millis_count.unwrap_or_default().max(millis));
                }
                Self::add_dynamic_durations_to_transition_config(config, timeline, transition_kind);
                if !config.enter_sources.contains(source) {
                    config.enter_sources.push(source.clone());
                }
            }
            TRANSITION_PHASE_EXIT => {
                config.has_exit = true;
                config.exit_frame_count = config
                    .exit_frame_count
                    .max(Self::timeline_frame_count(timeline));
                if let Some(millis) = Self::timeline_millis_count(timeline) {
                    config.exit_millis_count =
                        Some(config.exit_millis_count.unwrap_or_default().max(millis));
                }
                Self::add_dynamic_durations_to_transition_config(config, timeline, transition_kind);
                if !config.exit_sources.contains(source) {
                    config.exit_sources.push(source.clone());
                }
            }
            _ => {}
        }
    }

    // Only a named timeline can target another element. Most templates have
    // none, so visiting every sibling for each target would do quadratic work.
    fn transition_sources<'a>(
        template: &'a crate::ComponentTemplate,
        timelines: &[TimelineDefinition],
        target: &TemplateNodeId,
    ) -> impl Iterator<Item = (&'a TemplateNodeId, ElementTransitionBindingInfo)> {
        let (own, all) = if timelines.is_empty() {
            (template.nodes.get_key_value(target), None)
        } else {
            (None, Some(&template.nodes))
        };
        own.into_iter()
            .chain(all.into_iter().flatten())
            .filter_map(|(id, node)| {
                let bindings = Self::transition_bindings_from_inline_settings(&node.settings);
                (bindings.enter.is_some() || bindings.exit.is_some()).then_some((id, bindings))
            })
    }

    pub fn get_template_node_transition_config(
        &self,
        containing_component_type_id: &TypeId,
        target_node_id: &TemplateNodeId,
    ) -> ComponentTransitionConfig {
        let mut config = ComponentTransitionConfig {
            timeout_ms: DEFAULT_OUT_TRANSITION_TIMEOUT_MS,
            ..Default::default()
        };
        let Some(component) = self.components.get(containing_component_type_id) else {
            return config;
        };
        let Some(template) = component.template.as_ref() else {
            return config;
        };
        let Some(target_tnd) = template.get_node(target_node_id) else {
            return config;
        };

        for (source_node_id, bindings) in
            Self::transition_sources(template, &component.timelines, target_node_id)
        {
            let source = UniqueTemplateNodeIdentifier::build(
                containing_component_type_id.clone(),
                source_node_id.clone(),
            );
            for transition_kind in [TRANSITION_PHASE_ENTER, TRANSITION_PHASE_EXIT] {
                let Some(binding) = Self::transition_binding_for_kind(&bindings, transition_kind)
                else {
                    continue;
                };
                match binding {
                    ElementTransitionBinding::Named(name) => {
                        let Some((_, timeline)) = Self::named_timeline(&component.timelines, name)
                        else {
                            continue;
                        };
                        if source_node_id == target_node_id
                            || Self::timeline_targets_template_node(
                                timeline,
                                source_node_id,
                                target_node_id,
                                target_tnd,
                            )
                        {
                            Self::add_timeline_to_transition_config(
                                &mut config,
                                timeline,
                                transition_kind,
                                &source,
                            );
                        }
                    }
                    ElementTransitionBinding::Inline(block) => {
                        if source_node_id != target_node_id {
                            continue;
                        }
                        let Some(timeline) = Self::inline_transition_timeline_definition(block)
                        else {
                            continue;
                        };
                        Self::add_timeline_to_transition_config(
                            &mut config,
                            &timeline,
                            transition_kind,
                            &source,
                        );
                    }
                }
            }
        }

        config
    }

    fn timeline_transition_kind(
        timeline_definition: &TimelineDefinition,
        bindings: &ComponentTransitionBindingInfo,
    ) -> Option<u64> {
        let name = Self::timeline_name(timeline_definition)?;
        if bindings.enter.as_deref() == Some(name) {
            return Some(TRANSITION_PHASE_ENTER);
        }
        if bindings.exit.as_deref() == Some(name) {
            return Some(TRANSITION_PHASE_EXIT);
        }
        None
    }

    pub fn prepare_timeline_track(
        timeline_definition: &TimelineDefinition,
        track: &crate::TimelineTrackDefinition,
    ) -> crate::TimelineTrackDefinition {
        let mut track = track.clone();
        if track.duration.is_none() {
            track.duration = timeline_definition.duration.clone().map(Box::new);
        }
        if track.repeat.is_none() {
            track.repeat = Some(timeline_definition.repeat);
        }
        if track.playhead.is_none() {
            track.playhead = timeline_definition.playhead.clone().map(Box::new);
        }
        track.interruption = timeline_definition.interruption;
        track
    }

    pub fn prepare_transition_track(
        timeline_definition: &TimelineDefinition,
        track: &crate::TimelineTrackDefinition,
        base_map: &BTreeMap<String, ValueDefinition>,
        property_name: &str,
    ) -> crate::TimelineTrackDefinition {
        let mut track = track.clone();
        if track.duration.is_none() {
            track.duration = timeline_definition.duration.clone().map(Box::new);
        }
        track.interruption = timeline_definition.interruption;
        track.repeat = Some(false);
        let playhead_symbol = match Self::timeline_duration_clock_unit(timeline_definition, &track)
        {
            TimelineClockUnit::Frames => TRANSITION_PLAYHEAD_SYMBOL,
            TimelineClockUnit::Millis => TRANSITION_PLAYHEAD_MILLIS_SYMBOL,
        };
        track.playhead = Some(Box::new(ValueDefinition::Identifier(
            crate::PaxIdentifier::new(playhead_symbol),
        )));
        if track.starting_value.is_none() {
            track.starting_value = base_map.get(property_name).cloned().map(Box::new);
        }
        track
    }

    fn merge_timeline_track_into_map(
        map: &mut BTreeMap<String, ValueDefinition>,
        base_map: &BTreeMap<String, ValueDefinition>,
        timeline_definition: &TimelineDefinition,
        timeline_ordinal: usize,
        property_name: &str,
        track: &crate::TimelineTrackDefinition,
        use_local_property_scope: bool,
    ) {
        let mut track = Self::prepare_timeline_track(timeline_definition, track);
        if track.starting_value.is_none() {
            track.starting_value = base_map.get(property_name).cloned().map(Box::new);
        }
        track.use_local_property_scope = use_local_property_scope;

        if let Some(ValueDefinition::Timeline(existing_track)) = map.get(property_name) {
            let winner = Self::timeline_label(timeline_definition, timeline_ordinal);
            log::warn!(
                "timeline conflict on property '{}'; later timeline '{}' overrides an earlier timeline",
                property_name,
                winner,
            );
            if existing_track.use_local_property_scope && !track.use_local_property_scope {
                track.use_local_property_scope = false;
            }
        }

        map.insert(property_name.to_string(), ValueDefinition::Timeline(track));
    }

    fn merge_transition_track_into_map(
        map: &mut BTreeMap<String, ValueDefinition>,
        base_map: &BTreeMap<String, ValueDefinition>,
        timeline_definition: &TimelineDefinition,
        timeline_ordinal: usize,
        property_name: &str,
        track: &crate::TimelineTrackDefinition,
        transition_kind: u64,
    ) {
        let track =
            Self::prepare_transition_track(timeline_definition, track, base_map, property_name);
        let mut transition = match map.remove(property_name) {
            Some(ValueDefinition::Transition(existing)) => existing,
            Some(existing) => TransitionDefinition {
                starting_value: Some(Box::new(existing)),
                ..Default::default()
            },
            None => TransitionDefinition {
                starting_value: base_map.get(property_name).cloned().map(Box::new),
                ..Default::default()
            },
        };

        let slot = match transition_kind {
            TRANSITION_PHASE_ENTER => &mut transition.enter,
            TRANSITION_PHASE_EXIT => &mut transition.exit,
            _ => return,
        };
        if slot.is_some() {
            let winner = Self::timeline_label(timeline_definition, timeline_ordinal);
            log::warn!(
                "transition conflict on property '{}'; later transition timeline '{}' overrides an earlier transition track",
                property_name,
                winner,
            );
        }
        *slot = Some(track);

        map.insert(
            property_name.to_string(),
            ValueDefinition::Transition(transition),
        );
    }

    fn merge_inline_timelines_with_timeline_blocks(
        map: &mut BTreeMap<String, ValueDefinition>,
        inline_settings: &Option<Vec<SettingElement>>,
        timelines: &[TimelineDefinition],
        component_settings: &Option<Vec<SettingsBlockElement>>,
    ) {
        let ids = Self::pull_matched_identifiers_from_inline(inline_settings, "id".to_string());
        if ids.len() > 1 {
            panic!("Specified more than one id inline!");
        }
        if timelines.is_empty() {
            return;
        }
        let base_map = map.clone();
        let transition_bindings = Self::transition_bindings_from_settings(component_settings);

        for (timeline_ordinal, timeline_definition) in timelines.iter().enumerate() {
            for timeline_value in timeline_definition.elements.iter() {
                if let TimelineBlockElement::SelectorBlock(token, value) = timeline_value {
                    if !Self::timeline_target_matches_node(&token.token_value, &ids) {
                        continue;
                    }
                    let transition_kind =
                        Self::timeline_transition_kind(timeline_definition, &transition_bindings);

                    for element in value.elements.iter() {
                        if let TimelineSelectorElement::Track(property, track) = element {
                            if let Some(transition_kind) = transition_kind {
                                Self::merge_transition_track_into_map(
                                    map,
                                    &base_map,
                                    timeline_definition,
                                    timeline_ordinal,
                                    &property.token_value,
                                    track,
                                    transition_kind,
                                );
                                continue;
                            }
                            if Self::has_inline_property(inline_settings, &property.token_value) {
                                continue;
                            }
                            Self::merge_timeline_track_into_map(
                                map,
                                &base_map,
                                timeline_definition,
                                timeline_ordinal,
                                &property.token_value,
                                track,
                                false,
                            );
                        }
                    }
                }
            }
        }
    }

    fn inline_transition_timeline_definition(
        block: &LiteralBlockDefinition,
    ) -> Option<TimelineDefinition> {
        let mut timeline = TimelineDefinition::default();
        let mut selector_elements = Vec::new();

        for element in &block.elements {
            let SettingElement::Setting(key, value) = element else {
                continue;
            };
            match (key.token_value.as_str(), value) {
                ("duration", value) => timeline.duration = Some(value.clone()),
                ("loop", ValueDefinition::LiteralValue(pax_runtime_api::PaxValue::Bool(value))) => {
                    timeline.repeat = *value;
                }
                ("playhead", value) => timeline.playhead = Some(value.clone()),
                ("interruption", ValueDefinition::Identifier(identifier)) => {
                    timeline.interruption = crate::InOutInterruption::from_symbol(&identifier.name)
                        .unwrap_or_else(|| {
                            panic!(
                                "unknown timeline interruption `{}`; expected `Takeover` or `Restart`",
                                identifier.name
                            )
                        });
                }
                ("interruption", _) => {
                    panic!("timeline setting `interruption` expects `Takeover` or `Restart`")
                }
                (_, ValueDefinition::Timeline(track)) => selector_elements
                    .push(TimelineSelectorElement::Track(key.clone(), track.clone())),
                _ => {}
            }
        }

        if selector_elements.is_empty() {
            return None;
        }

        timeline.elements.push(TimelineBlockElement::SelectorBlock(
            crate::Token::new_without_location("self".to_string()),
            TimelineSelectorBlockDefinition {
                elements: selector_elements,
            },
        ));
        Some(timeline)
    }

    fn transition_binding_for_kind(
        bindings: &ElementTransitionBindingInfo,
        transition_kind: u64,
    ) -> Option<&ElementTransitionBinding> {
        match transition_kind {
            TRANSITION_PHASE_ENTER => bindings.enter.as_ref(),
            TRANSITION_PHASE_EXIT => bindings.exit.as_ref(),
            _ => None,
        }
    }

    fn named_timeline<'a>(
        timelines: &'a [TimelineDefinition],
        name: &str,
    ) -> Option<(usize, &'a TimelineDefinition)> {
        timelines.iter().enumerate().find(|(_, timeline)| {
            timeline
                .name
                .as_ref()
                .map(|token| token.token_value.as_str() == name)
                .unwrap_or(false)
        })
    }

    fn timeline_target_matches_template_node(
        target: &str,
        source_node_id: &TemplateNodeId,
        target_node_id: &TemplateNodeId,
        tnd: &TemplateNodeDefinition,
    ) -> bool {
        if Self::timeline_target_is_local(target) {
            return source_node_id == target_node_id;
        }
        if let Some(class) = target.strip_prefix('.') {
            if matches!(
                tnd.selector_info.class_binding,
                Some(ValueDefinition::Expression(_))
            ) {
                // Dynamic membership is resolved by the runtime. Conservatively retain the
                // transition clock metadata so a class that becomes active can participate.
                return true;
            }
            return tnd
                .selector_info
                .literal_classes()
                .iter()
                .any(|candidate| candidate == class);
        }
        if let Some(id) = target.strip_prefix('#') {
            return tnd
                .selector_info
                .id
                .as_ref()
                .map(|candidate| candidate.token_value == id)
                .unwrap_or(false);
        }
        false
    }

    fn timeline_targets_template_node(
        timeline_definition: &TimelineDefinition,
        source_node_id: &TemplateNodeId,
        target_node_id: &TemplateNodeId,
        tnd: &TemplateNodeDefinition,
    ) -> bool {
        timeline_definition.elements.iter().any(|timeline_value| {
            let TimelineBlockElement::SelectorBlock(token, value) = timeline_value else {
                return false;
            };
            Self::timeline_target_matches_template_node(
                &token.token_value,
                source_node_id,
                target_node_id,
                tnd,
            ) && value
                .elements
                .iter()
                .any(|element| matches!(element, TimelineSelectorElement::Track(_, _)))
        })
    }

    fn merge_element_transition_timeline_for_target(
        map: &mut BTreeMap<String, ValueDefinition>,
        base_map: &BTreeMap<String, ValueDefinition>,
        timeline_definition: &TimelineDefinition,
        timeline_ordinal: usize,
        source_node_id: &TemplateNodeId,
        target_node_id: &TemplateNodeId,
        target_tnd: &TemplateNodeDefinition,
        transition_kind: u64,
    ) {
        for timeline_value in timeline_definition.elements.iter() {
            let TimelineBlockElement::SelectorBlock(token, value) = timeline_value else {
                continue;
            };
            if !Self::timeline_target_matches_template_node(
                &token.token_value,
                source_node_id,
                target_node_id,
                target_tnd,
            ) {
                continue;
            }

            for element in value.elements.iter() {
                if let TimelineSelectorElement::Track(property, track) = element {
                    Self::merge_transition_track_into_map(
                        map,
                        base_map,
                        timeline_definition,
                        timeline_ordinal,
                        &property.token_value,
                        track,
                        transition_kind,
                    );
                }
            }
        }
    }

    fn merge_element_level_transitions_with_timeline_blocks(
        &self,
        map: &mut BTreeMap<String, ValueDefinition>,
        containing_component_type_id: &TypeId,
        target_node_id: &TemplateNodeId,
        target_tnd: &TemplateNodeDefinition,
    ) {
        let Some(component) = self.components.get(containing_component_type_id) else {
            return;
        };
        let Some(template) = component.template.as_ref() else {
            return;
        };

        // Every transition reads the same unmodified base. Take the snapshot
        // just before the first merge to avoid cloning unrelated properties.
        let mut base_map = None;
        for (source_node_id, bindings) in
            Self::transition_sources(template, &component.timelines, target_node_id)
        {
            for transition_kind in [TRANSITION_PHASE_ENTER, TRANSITION_PHASE_EXIT] {
                let Some(binding) = Self::transition_binding_for_kind(&bindings, transition_kind)
                else {
                    continue;
                };
                match binding {
                    ElementTransitionBinding::Named(name) => {
                        let Some((timeline_ordinal, timeline_definition)) =
                            Self::named_timeline(&component.timelines, name)
                        else {
                            continue;
                        };
                        let base = base_map.get_or_insert_with(|| map.clone());
                        Self::merge_element_transition_timeline_for_target(
                            map,
                            base,
                            timeline_definition,
                            timeline_ordinal,
                            source_node_id,
                            target_node_id,
                            target_tnd,
                            transition_kind,
                        );
                    }
                    ElementTransitionBinding::Inline(block) => {
                        if source_node_id != target_node_id {
                            continue;
                        }
                        let Some(timeline_definition) =
                            Self::inline_transition_timeline_definition(block)
                        else {
                            continue;
                        };
                        let base = base_map.get_or_insert_with(|| map.clone());
                        Self::merge_element_transition_timeline_for_target(
                            map,
                            base,
                            &timeline_definition,
                            component.timelines.len(),
                            source_node_id,
                            target_node_id,
                            target_tnd,
                            transition_kind,
                        );
                    }
                }
            }
        }
    }

    pub fn merge_component_self_timelines_with_properties(
        &self,
        component_type_id: &TypeId,
        map: &mut BTreeMap<String, ValueDefinition>,
    ) {
        let Some(component) = self.components.get(component_type_id) else {
            return;
        };
        if component.timelines.is_empty() {
            return;
        }

        let base_map = map.clone();
        let transition_bindings = Self::transition_bindings_from_settings(&component.settings);
        for (timeline_ordinal, timeline_definition) in component.timelines.iter().enumerate() {
            for timeline_value in timeline_definition.elements.iter() {
                if let TimelineBlockElement::SelectorBlock(token, value) = timeline_value {
                    if !Self::timeline_target_is_local(&token.token_value) {
                        continue;
                    }
                    let transition_kind =
                        Self::timeline_transition_kind(timeline_definition, &transition_bindings);

                    for element in value.elements.iter() {
                        if let TimelineSelectorElement::Track(property, track) = element {
                            if let Some(transition_kind) = transition_kind {
                                Self::merge_transition_track_into_map(
                                    map,
                                    &base_map,
                                    timeline_definition,
                                    timeline_ordinal,
                                    &property.token_value,
                                    track,
                                    transition_kind,
                                );
                                continue;
                            }
                            Self::merge_timeline_track_into_map(
                                map,
                                &base_map,
                                timeline_definition,
                                timeline_ordinal,
                                &property.token_value,
                                track,
                                true,
                            );
                        }
                    }
                }
            }
        }
    }

    fn merge_settings_layer_into_map(
        map: &mut BTreeMap<String, SettingElement>,
        tnd: &TemplateNodeDefinition,
        settings_block: &Option<Vec<SettingsBlockElement>>,
    ) {
        let type_settings = Self::pull_type_settings_for_node(settings_block, tnd);

        let mut id_settings = Vec::new();
        if let Some(id) = &tnd.selector_info.id {
            id_settings.extend(Self::pull_settings_with_selector(
                settings_block,
                &SelectorExpr::Id(id.token_value.clone()),
            ));
        }

        for e in type_settings.into_iter() {
            if let SettingElement::Setting(key, _) = e.clone() {
                map.insert(key.token_value.clone(), e);
            }
        }

        for e in id_settings.into_iter() {
            if let SettingElement::Setting(key, _) = e.clone() {
                map.insert(key.token_value.clone(), e);
            }
        }
    }

    pub fn merge_inline_settings_with_settings_layers(
        tnd: &TemplateNodeDefinition,
        settings_layers: &[Option<Vec<SettingsBlockElement>>],
    ) -> Option<Vec<SettingElement>> {
        let inline_settings = &tnd.settings;
        let mut map = BTreeMap::new();
        for settings_block in settings_layers {
            Self::merge_settings_layer_into_map(&mut map, tnd, settings_block);
        }

        let mut merged = Vec::new();
        if let Some(inline) = inline_settings {
            for e in inline {
                if let SettingElement::Setting(key, _) = e {
                    map.remove(&key.token_value);
                }
            }
            merged.extend_from_slice(inline);
        }
        merged.extend(map.into_values());

        if merged.len() > 0 {
            Some(merged)
        } else {
            None
        }
    }

    pub fn merge_inline_settings_with_settings_block(
        tnd: &TemplateNodeDefinition,
        settings_block: &Option<Vec<SettingsBlockElement>>,
    ) -> Option<Vec<SettingElement>> {
        Self::merge_inline_settings_with_settings_layers(tnd, std::slice::from_ref(settings_block))
    }
}

#[derive(Serialize, Deserialize)]
/// Common property metadata passed into cartridge codegen templates.
pub struct CommonProperty {
    name: String,
    property_type: TypeId,
    is_optional: bool,
}

impl CommonProperty {
    pub fn get_common_properties() -> Vec<String> {
        COMMON_PROPERTIES.iter().map(|e| e.to_string()).collect()
    }

    pub fn get_property_types() -> Vec<(String, String)> {
        COMMON_PROPERTIES_TYPE
            .iter()
            .map(|(c, t)| (c.to_string(), t.to_string()))
            .collect()
    }

    pub fn get_as_common_property() -> Vec<CommonProperty> {
        let mut common_properties = Vec::new();
        for (name, property_type) in CommonProperty::get_property_types() {
            common_properties.push(CommonProperty {
                name: name.clone(),
                property_type: TypeId::build_singleton(&property_type, None),
                is_optional: (name != "transform" && name != "width" && name != "height"),
            });
        }
        common_properties
    }
}
