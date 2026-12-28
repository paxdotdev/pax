mod split;
pub(crate) use split::{PendingSplit, SplitBody};
pub use split::{SplitFragment, SplitFuture, SplitProgram, SplitSite, SplitTransport};

use_RefCell!();
use crate::api::NodeContext;
use crate::{
    ConditionalProperties, ExpandedNode, Handler, HandlerRegistry, InstanceNode, InstantiationArgs,
    ReusableInstanceNodeArgs, RouteLocation, RouteMatch, RuntimePropertiesStackFrame,
    RuntimeResolvedPropertyColumns, RuntimeResolvedPropertyEntry, RuntimeSettingsCondition,
    RuntimeSettingsLayer, RuntimeSettingsSource, INTERNAL_ROUTE_LOCATION_SYMBOL,
    INTERNAL_ROUTE_MATCH_SYMBOL,
};
use pax_language::Computable;
use pax_manifest::cartridge_generation::{
    TRANSITION_GENERATION_SYMBOL, TRANSITION_PHASE_ENTER, TRANSITION_PHASE_EXIT,
    TRANSITION_PHASE_SYMBOL, TRANSITION_PLAYHEAD_MILLIS_SYMBOL, TRANSITION_PLAYHEAD_SYMBOL,
    TRANSITION_TAKEOVER_SYMBOL,
};
use pax_manifest::{
    ExpressionInfo, GradientDefinition, GradientElement, GradientShapeDefinition,
    InOutInterruption, LiteralBlockDefinition, LocationInfo, PaxIdentifier, SelectorExpr,
    SettingElement, SettingsBlockElement, TemplateNodeDefinition, TimelineBlockElement,
    TimelineDefinition, TimelineKeyframe, TimelineMarker, TimelineSelectorElement,
    TimelineTrackDefinition, TimelineTrackElement, TransitionDefinition, TypeId, ValueDefinition,
};
use pax_message::{borrow, borrow_mut};
use pax_runtime_api::constants::{COMMON_PROPERTIES, COMMON_PROPERTIES_2D};
use pax_runtime_api::pax_value::functions::{call_function, Functions};
use pax_runtime_api::pax_value::{CoercionRules, PaxAny, ToFromPaxAny, ToPaxValue};
use pax_runtime_api::properties::{PropertyValue, UntypedProperty};
use pax_runtime_api::{
    use_RefCell, CommonProperties, Duration, EasingCurve, LocalProperty, Numeric, PaxValue,
    Rotation, Size, Variable,
};
use std::any::Any;
use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap};
use std::marker::PhantomData;
use std::rc::Rc;

mod timeline_selectors;
use timeline_selectors::TimelineSelectors;

pub trait PaxCartridge {}

#[cfg(test)]
mod initialization_tests;
#[cfg(test)]
mod settings_patch_tests;
#[cfg(test)]
mod typed_binding_tests;

/// PAXEL symbol bound while resolving a property layer to the value from the
/// preceding layer in that same property's precedence stack.
pub const BASE_SYMBOL: &str = "@base";

struct ResolvedRuntimeSettings {
    columns: Rc<RuntimeResolvedPropertyColumns>,
    provenance: BTreeMap<String, RuntimeResolvedPropertyEntry>,
}

fn imported_settings_layers_for_node(
    expanded_node: Option<&Rc<ExpandedNode>>,
) -> Vec<RuntimeSettingsLayer> {
    let mut layers = Vec::new();
    let Some(expanded_node) = expanded_node else {
        return layers;
    };
    if expanded_node.is_in_import_settings_subtree() {
        return layers;
    }
    let Some(containing_component) = expanded_node.containing_component.upgrade() else {
        return layers;
    };
    layers.extend(
        borrow!(containing_component.imported_settings_layers)
            .iter()
            .cloned(),
    );
    layers
}

fn append_resolved_property_entry(
    columns: &mut RuntimeResolvedPropertyColumns,
    key: &str,
    entry: RuntimeResolvedPropertyEntry,
) {
    columns.entry(key.to_string()).or_default().push(entry);
}

fn add_removed_property_resets(
    previous: &RuntimeResolvedPropertyColumns,
    current: &mut Rc<RuntimeResolvedPropertyColumns>,
) {
    for name in previous.keys() {
        // Reset markers belong only to this instance. Preserve the shared
        // definitions when no property disappeared.
        if !current.contains_key(name) {
            Rc::make_mut(current).insert(name.clone(), Vec::new());
        }
    }
}

fn runtime_property_entry(
    source: RuntimeSettingsSource,
    selector: Option<pax_manifest::SelectorExpr>,
    source_location: Option<LocationInfo>,
    source_stack: Option<Rc<RuntimePropertiesStackFrame>>,
    value: ValueDefinition,
    condition: Option<RuntimeSettingsCondition>,
    axis_index: Option<usize>,
) -> RuntimeResolvedPropertyEntry {
    RuntimeResolvedPropertyEntry {
        transition: None,
        source,
        source_stack,
        definition: Rc::new(crate::RuntimePropertyDefinition {
            selector,
            source_location,
            value,
            condition,
            axis_index,
        }),
    }
}

fn common_property_axes(name: &str) -> Option<&'static [&'static str]> {
    if name == "position" {
        return Some(&["x", "y", "z"]);
    }
    COMMON_PROPERTIES_2D
        .iter()
        .find_map(|(group_name, axes)| (*group_name == name).then_some(axes.as_slice()))
}

// Keep legacy authored/baked settings readable without reserving the old name
// for a future post-layout offset. Canonical z wins within the same layer.
fn canonical_common_property_name(name: &str, has_z: bool) -> Option<&str> {
    if name == "translate_z" {
        static WARNING: std::sync::Once = std::sync::Once::new();
        WARNING.call_once(|| log::warn!("translate_z is deprecated; use z for depth placement"));
        (!has_z).then_some("z")
    } else {
        Some(name)
    }
}

fn setting_value_can_define_property(value: &ValueDefinition) -> bool {
    matches!(
        value,
        ValueDefinition::LiteralValue(_)
            | ValueDefinition::List(_)
            | ValueDefinition::Block(_)
            | ValueDefinition::Timeline(_)
            | ValueDefinition::Gradient(_)
            | ValueDefinition::Transition(_)
            | ValueDefinition::Expression(_)
            | ValueDefinition::Identifier(_)
            | ValueDefinition::DoubleBinding(_)
    )
}

fn is_lifecycle_transition_setting_key(key: &str) -> bool {
    matches!(key, "in" | "out")
}

fn append_common_property_group_entries(
    columns: &mut RuntimeResolvedPropertyColumns,
    key: &str,
    value: &ValueDefinition,
    source: RuntimeSettingsSource,
    selector: Option<pax_manifest::SelectorExpr>,
    source_location: Option<LocationInfo>,
    source_stack: Option<Rc<RuntimePropertiesStackFrame>>,
    condition: Option<RuntimeSettingsCondition>,
) -> bool {
    let Some(axes) = common_property_axes(key) else {
        return false;
    };

    append_resolved_property_entry(
        columns,
        key,
        runtime_property_entry(
            source.clone(),
            selector.clone(),
            source_location.clone(),
            source_stack.clone(),
            value.clone(),
            condition.clone(),
            None,
        ),
    );
    for (axis_index, axis_name) in axes.iter().enumerate() {
        append_resolved_property_entry(
            columns,
            axis_name,
            runtime_property_entry(
                source.clone(),
                selector.clone(),
                source_location.clone(),
                source_stack.clone(),
                value.clone(),
                condition.clone(),
                Some(axis_index),
            ),
        );
    }
    true
}

/// Converts a flattened property map into one-entry columns for legacy callers
/// that do not participate in selector/import precedence layering.
pub fn property_columns_from_defined_properties(
    defined_properties: &BTreeMap<String, ValueDefinition>,
) -> RuntimeResolvedPropertyColumns {
    let mut columns = BTreeMap::new();
    for (key, value) in defined_properties {
        if setting_value_can_define_property(value) {
            append_common_property_group_entries(
                &mut columns,
                key,
                value,
                RuntimeSettingsSource::Inline,
                None,
                None,
                None,
                None,
            );
        }
    }
    for (key, value) in defined_properties {
        if common_property_axes(key).is_some() || !setting_value_can_define_property(value) {
            continue;
        }
        let Some(key) = canonical_common_property_name(key, defined_properties.contains_key("z"))
        else {
            continue;
        };
        append_resolved_property_entry(
            &mut columns,
            key,
            runtime_property_entry(
                RuntimeSettingsSource::Inline,
                None,
                None,
                None,
                value.clone(),
                None,
                None,
            ),
        );
    }
    columns
}

fn append_setting_elements(
    columns: &mut RuntimeResolvedPropertyColumns,
    elements: &[SettingElement],
    source: RuntimeSettingsSource,
    selector: Option<pax_manifest::SelectorExpr>,
    source_stack: Option<Rc<RuntimePropertiesStackFrame>>,
    condition: Option<RuntimeSettingsCondition>,
) {
    let has_z = elements.iter().any(|element| matches!(element,
        SettingElement::Setting(key, value) if key.token_value == "z" && setting_value_can_define_property(value)));
    for element in elements {
        let SettingElement::Setting(key, value) = element else {
            continue;
        };
        if is_lifecycle_transition_setting_key(&key.token_value) {
            continue;
        }
        if setting_value_can_define_property(value) {
            append_common_property_group_entries(
                columns,
                &key.token_value,
                value,
                source.clone(),
                selector.clone(),
                key.token_location.clone(),
                source_stack.clone(),
                condition.clone(),
            );
        }
    }

    for element in elements {
        let SettingElement::Setting(key, value) = element else {
            continue;
        };
        if is_lifecycle_transition_setting_key(&key.token_value) {
            continue;
        }
        if common_property_axes(&key.token_value).is_some()
            || !setting_value_can_define_property(value)
        {
            continue;
        }
        let Some(name) = canonical_common_property_name(&key.token_value, has_z) else {
            continue;
        };
        append_resolved_property_entry(
            columns,
            name,
            runtime_property_entry(
                source.clone(),
                selector.clone(),
                key.token_location.clone(),
                source_stack.clone(),
                value.clone(),
                condition.clone(),
                None,
            ),
        );
    }
}

/// Immutable selector definitions prepared once for a runtime template.
/// Cloning shares the definitions; matching, conditions, values, and provider
/// scopes are resolved separately for each expanded node. Construct a new
/// definition when replacing a template, including during hot reload.
#[derive(Clone, Debug)]
pub struct PreparedRuntimeSettings(Rc<PreparedRuntimeSettingsData>);

#[derive(Debug)]
struct PreparedRuntimeSettingsData {
    selectors: Vec<SelectorLayerBlock>,
    transitions: Vec<(String, u64)>,
    empty: bool,
    static_map_targets: StaticMapTargets,
}

// Each branch can only add reasons to keep the manifest's static property map.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum StaticMapTargets {
    None,
    WithId,
    All,
}

impl From<Vec<SettingsBlockElement>> for PreparedRuntimeSettings {
    fn from(settings: Vec<SettingsBlockElement>) -> Self {
        let empty = settings.is_empty();
        let transitions = settings
            .iter()
            .filter_map(|setting| {
                let SettingsBlockElement::Transition(kind, name) = setting else {
                    return None;
                };
                let phase = match kind.token_value.as_str() {
                    "in" => TRANSITION_PHASE_ENTER,
                    "out" => TRANSITION_PHASE_EXIT,
                    _ => return None,
                };
                Some((name.token_value.clone(), phase))
            })
            .collect();
        let mut selectors = Vec::new();
        let static_map_targets = collect_selector_layer_blocks(settings, None, &mut selectors);
        Self(Rc::new(PreparedRuntimeSettingsData {
            selectors,
            transitions,
            empty,
            static_map_targets,
        }))
    }
}

impl PreparedRuntimeSettings {
    /// Whether the source settings block was empty, including non-selector entries.
    pub fn is_empty(&self) -> bool {
        self.0.empty
    }
}

#[derive(Debug)]
struct SelectorLayerBlock {
    selector: SelectorExpr,
    elements: Vec<SettingElement>,
    condition: Option<RuntimeSettingsCondition>,
    columns: OnceCell<RuntimeResolvedPropertyColumns>,
}

impl SelectorLayerBlock {
    fn columns(&self) -> &RuntimeResolvedPropertyColumns {
        self.columns.get_or_init(|| {
            let mut columns = BTreeMap::new();
            // Cache only immutable syntax. Each match attaches its own provider scope.
            append_setting_elements(
                &mut columns,
                &self.elements,
                RuntimeSettingsSource::ComponentSettings,
                Some(self.selector.clone()),
                None,
                self.condition.clone(),
            );
            columns
        })
    }
}

fn combine_settings_conditions(
    parent: Option<&RuntimeSettingsCondition>,
    branch_condition: Option<&ExpressionInfo>,
    prior_branch_conditions: &[ExpressionInfo],
) -> Option<RuntimeSettingsCondition> {
    let mut condition = parent.cloned().unwrap_or_default();
    condition
        .negative
        .extend(prior_branch_conditions.iter().cloned());
    if let Some(branch_condition) = branch_condition {
        condition.positive.push(branch_condition.clone());
    }

    if condition.positive.is_empty() && condition.negative.is_empty() {
        None
    } else {
        Some(condition)
    }
}

fn collect_selector_layer_blocks(
    settings: Vec<SettingsBlockElement>,
    condition: Option<&RuntimeSettingsCondition>,
    blocks: &mut Vec<SelectorLayerBlock>,
) -> StaticMapTargets {
    let mut targets = StaticMapTargets::None;
    for setting in settings {
        match setting {
            SettingsBlockElement::SelectorBlock(token, block) => {
                let Ok(selector) = SelectorExpr::parse(&token.token_value) else {
                    targets = StaticMapTargets::All;
                    continue;
                };
                targets = targets.max(match &selector {
                    SelectorExpr::Class(_) => StaticMapTargets::None,
                    SelectorExpr::Id(_) => StaticMapTargets::WithId,
                    SelectorExpr::Type(_) => StaticMapTargets::All,
                });
                blocks.push(SelectorLayerBlock {
                    selector,
                    elements: block.elements,
                    condition: condition.cloned(),
                    columns: OnceCell::new(),
                });
            }
            SettingsBlockElement::Conditional(block) => {
                // Keep named nodes conservative even for a class-only branch.
                targets = targets.max(StaticMapTargets::WithId);
                let mut prior_branch_conditions = Vec::new();
                for branch in block.branches {
                    let branch_condition = combine_settings_conditions(
                        condition,
                        branch.condition_expression.as_ref(),
                        &prior_branch_conditions,
                    );
                    let nested = collect_selector_layer_blocks(
                        branch.elements,
                        branch_condition.as_ref(),
                        blocks,
                    );
                    targets = targets.max(nested);
                    if let Some(condition_expression) = branch.condition_expression {
                        prior_branch_conditions.push(condition_expression);
                    }
                }
            }
            SettingsBlockElement::Transition(_, _) => targets = StaticMapTargets::All,
            SettingsBlockElement::Handler(_, _) | SettingsBlockElement::Comment(_) => {}
        }
    }
    targets
}

fn append_prepared_settings(
    columns: &mut RuntimeResolvedPropertyColumns,
    prepared: &RuntimeResolvedPropertyColumns,
    imported: Option<&RuntimeSettingsLayer>,
) {
    for (name, entries) in prepared {
        // Most columns have a single large entry. Allocate for the matches
        // we know about and attach the provider only to matching selectors.
        let column = columns
            .entry(name.clone())
            .or_insert_with(|| Vec::with_capacity(entries.len()));
        if let Some(layer) = imported {
            column.extend(entries.iter().map(|entry| RuntimeResolvedPropertyEntry {
                transition: layer.transition.clone(),
                source: RuntimeSettingsSource::ImportedLayer {
                    provider_id: layer.provider_id,
                    provider_type_id: layer.provider_type_id.clone(),
                },
                source_stack: Some(Rc::clone(&layer.provider_stack)),
                definition: Rc::clone(&entry.definition),
            }));
        } else {
            column.extend_from_slice(entries);
        }
    }
}

fn append_selector_layer_entries(
    columns: &mut RuntimeResolvedPropertyColumns,
    tnd: &TemplateNodeDefinition,
    classes: &[String],
    settings_block: Option<&PreparedRuntimeSettings>,
    imported: Option<&RuntimeSettingsLayer>,
) {
    let Some(settings_block) = settings_block else {
        return;
    };

    let selector_blocks = &settings_block.0.selectors;

    for settings_value in selector_blocks {
        let selector = &settings_value.selector;
        if matches!(selector, pax_manifest::SelectorExpr::Type(_))
            && tnd.selector_info.matches(&tnd.type_id, selector)
        {
            append_prepared_settings(columns, settings_value.columns(), imported);
        }
    }

    for class in classes {
        for settings_value in selector_blocks {
            if matches!(&settings_value.selector, pax_manifest::SelectorExpr::Class(name) if name == class)
            {
                append_prepared_settings(columns, settings_value.columns(), imported);
            }
        }
    }
    if let Some(id) = &tnd.selector_info.id {
        for settings_value in selector_blocks {
            if matches!(&settings_value.selector, pax_manifest::SelectorExpr::Id(name) if name == &id.token_value)
            {
                append_prepared_settings(columns, settings_value.columns(), imported);
            }
        }
    }
}

fn overlay_static_runtime_properties(
    columns: &mut RuntimeResolvedPropertyColumns,
    base_defined_properties: &BTreeMap<String, ValueDefinition>,
) {
    for (key, value) in base_defined_properties {
        if matches!(
            value,
            ValueDefinition::Timeline(_) | ValueDefinition::Transition(_)
        ) {
            if append_common_property_group_entries(
                columns,
                key,
                value,
                RuntimeSettingsSource::Inline,
                None,
                None,
                None,
                None,
            ) {
                continue;
            }
            let Some(key) =
                canonical_common_property_name(key, base_defined_properties.contains_key("z"))
            else {
                continue;
            };
            append_resolved_property_entry(
                columns,
                key,
                runtime_property_entry(
                    RuntimeSettingsSource::Inline,
                    None,
                    None,
                    None,
                    value.clone(),
                    None,
                    None,
                ),
            );
        }
    }
}

#[cfg(test)]
fn resolve_runtime_settings_with_layers_for_node(
    tnd: &TemplateNodeDefinition,
    base_defined_properties: &BTreeMap<String, ValueDefinition>,
    containing_component_settings: &Option<PreparedRuntimeSettings>,
    imported_layers: &[RuntimeSettingsLayer],
    classes: &[String],
    transition_classes: Option<&[String]>,
    timelines: &[TimelineDefinition],
) -> ResolvedRuntimeSettings {
    resolve_runtime_settings_with_prepared_inline(
        tnd,
        base_defined_properties,
        containing_component_settings,
        imported_layers,
        classes,
        transition_classes,
        &TimelineSelectors::new(tnd, timelines, containing_component_settings.as_ref()),
        None,
    )
}

fn resolve_runtime_settings_with_prepared_inline(
    tnd: &TemplateNodeDefinition,
    base_defined_properties: &BTreeMap<String, ValueDefinition>,
    containing_component_settings: &Option<PreparedRuntimeSettings>,
    imported_layers: &[RuntimeSettingsLayer],
    classes: &[String],
    transition_classes: Option<&[String]>,
    timelines: &TimelineSelectors,
    prepared_inline: Option<&Rc<RuntimeResolvedPropertyColumns>>,
) -> ResolvedRuntimeSettings {
    let mut columns = BTreeMap::new();

    append_selector_layer_entries(
        &mut columns,
        tnd,
        classes,
        containing_component_settings.as_ref(),
        None,
    );
    for layer in imported_layers {
        append_selector_layer_entries(
            &mut columns,
            tnd,
            classes,
            Some(&layer.settings),
            Some(layer),
        );
    }
    timelines.append(&mut columns, classes, transition_classes);
    // Only immutable definitions can be shared. A selector, imported layer or
    // timeline contribution still needs its own ordered precedence columns.
    let columns = match prepared_inline {
        Some(prepared) if columns.is_empty() => Rc::clone(prepared),
        Some(prepared) => {
            append_prepared_settings(&mut columns, prepared, None);
            Rc::new(columns)
        }
        None => {
            if let Some(inline_settings) = &tnd.settings {
                append_setting_elements(
                    &mut columns,
                    inline_settings,
                    RuntimeSettingsSource::Inline,
                    None,
                    None,
                    None,
                );
            }
            overlay_static_runtime_properties(&mut columns, base_defined_properties);
            Rc::new(columns)
        }
    };

    let mut provenance = BTreeMap::new();
    for (key, entries) in columns.iter() {
        let Some(last_entry) = entries.last() else {
            continue;
        };
        provenance.insert(key.clone(), last_entry.clone());
    }

    ResolvedRuntimeSettings {
        columns,
        provenance,
    }
}

fn resolve_runtime_settings_for_node(
    tnd: &TemplateNodeDefinition,
    base_defined_properties: &BTreeMap<String, ValueDefinition>,
    containing_component_settings: &Option<PreparedRuntimeSettings>,
    timelines: &TimelineSelectors,
    expanded_node: Option<&Rc<ExpandedNode>>,
    prepared_inline: &Rc<RuntimeResolvedPropertyColumns>,
) -> ResolvedRuntimeSettings {
    let imported_layers = imported_settings_layers_for_node(expanded_node);
    let classes = expanded_node
        .map(|node| node.selector_metadata.borrow().classes.get())
        .unwrap_or_else(|| tnd.selector_info.literal_classes());
    let transition_classes =
        expanded_node.and_then(|node| node.transition_selector_classes.borrow().clone());
    resolve_runtime_settings_with_prepared_inline(
        tnd,
        base_defined_properties,
        containing_component_settings,
        &imported_layers,
        &classes,
        transition_classes.as_deref(),
        timelines,
        Some(prepared_inline),
    )
}

fn resolve_property_columns_for_node(
    tnd: &TemplateNodeDefinition,
    base_defined_properties: &BTreeMap<String, ValueDefinition>,
    containing_component_settings: &Option<PreparedRuntimeSettings>,
    timelines: &TimelineSelectors,
    expanded_node: Option<&Rc<ExpandedNode>>,
    prepared_inline: &Rc<RuntimeResolvedPropertyColumns>,
) -> Rc<RuntimeResolvedPropertyColumns> {
    let mut resolved = resolve_runtime_settings_for_node(
        tnd,
        base_defined_properties,
        containing_component_settings,
        timelines,
        expanded_node,
        prepared_inline,
    );
    if let Some(expanded_node) = expanded_node {
        if expanded_node.reset_removed_runtime_properties.get() {
            add_removed_property_resets(
                &expanded_node.resolved_property_columns.borrow(),
                &mut resolved.columns,
            );
        }
        *expanded_node.resolved_property_columns.borrow_mut() = Rc::clone(&resolved.columns);
        *expanded_node.resolved_property_provenance.borrow_mut() = resolved.provenance;
    }
    resolved.columns
}

/// Immutable template inputs shared by common and component property binding.
/// Selectors and conditional blocks are prepared once and shared by instances.
/// Instances share immutable definitions for matching selector timeline tracks.
/// Inline definitions can be shared when no other layer contributes.
/// Each resolution uses the current selectors and preserves node-local bindings.
pub struct TemplatePropertyPlan {
    pub(crate) split: Option<Rc<SplitBody>>,

    node: TemplateNodeDefinition,
    base_defined_properties: BTreeMap<String, ValueDefinition>,
    component_settings: Option<PreparedRuntimeSettings>,
    timelines: TimelineSelectors,
    pub(crate) defaults: Vec<pax_manifest::defaults::PropertyDefault>,
    inline_columns: OnceCell<Rc<RuntimeResolvedPropertyColumns>>,
    pub(crate) requires_pre_node_binding: bool,
    #[cfg(test)]
    resolutions: std::cell::Cell<usize>,
}

impl TemplatePropertyPlan {
    fn inline_settings_suffice(
        owner: &pax_manifest::ComponentDefinition,
        component: &pax_manifest::ComponentDefinition,
        node: &TemplateNodeDefinition,
        settings: Option<&PreparedRuntimeSettings>,
    ) -> bool {
        // The plan already checks inline values for local scope and binds them
        // in source order. Only type and ID selectors can contribute to the
        // static map. Classes resolve per instance, including imported layers.
        let mut id_count = 0;
        owner.timelines.is_empty()
            && component.timelines.is_empty()
            && settings.is_none_or(|s| match s.0.static_map_targets {
                StaticMapTargets::None => true,
                StaticMapTargets::WithId => node.selector_info.id.is_none(),
                StaticMapTargets::All => false,
            })
            && node.settings.iter().flatten().all(|setting| match setting {
                // Leave duplicate IDs to the manifest's existing diagnostic.
                SettingElement::Setting(key, ValueDefinition::Identifier(_))
                    if key.token_value == "id" =>
                {
                    id_count += 1;
                    id_count == 1
                }
                SettingElement::Setting(key, value) => {
                    !is_lifecycle_transition_setting_key(&key.token_value)
                        && !matches!(
                            value,
                            ValueDefinition::Timeline(_) | ValueDefinition::Transition(_)
                        )
                }
                SettingElement::Comment(_) => true,
            })
    }

    pub(crate) fn new(
        node: TemplateNodeDefinition,
        base_defined_properties: BTreeMap<String, ValueDefinition>,
        component_settings: Option<PreparedRuntimeSettings>,
        timelines: &[TimelineDefinition],
    ) -> Self {
        let requires_pre_node_binding = base_defined_properties
            .values()
            .any(value_uses_local_property_scope)
            || node.settings.iter().flatten().any(|setting| {
                matches!(setting,
                SettingElement::Setting(_, value) if value_uses_local_property_scope(value))
            });
        let timelines = TimelineSelectors::new(&node, timelines, component_settings.as_ref());
        Self {
            split: None,
            defaults: Vec::new(),
            inline_columns: OnceCell::new(),
            node,
            base_defined_properties,
            component_settings,
            timelines,
            requires_pre_node_binding,
            #[cfg(test)]
            resolutions: std::cell::Cell::new(0),
        }
    }

    pub(crate) fn splits_subtree(&self) -> bool {
        self.node.splits_subtree()
    }

    fn with_split(mut self, body: Option<Rc<SplitBody>>) -> Self {
        self.split = body;
        self
    }

    fn with_defaults(mut self, defaults: &[pax_manifest::defaults::PropertyDefault]) -> Self {
        self.defaults = defaults.to_vec();
        self
    }

    pub(crate) fn bind_component(
        &self,
        descriptor: &ErasedComponentDescriptor,
        props: &mut PaxAny,
        all: &RuntimeResolvedPropertyColumns,
        patch: Option<&RuntimeResolvedPropertyColumns>,
        stack: &Rc<RuntimePropertiesStackFrame>,
        node: Option<&ExpandedNode>,
    ) {
        let changed = patch.unwrap_or(all);
        let apply = |props: &mut PaxAny, columns: &RuntimeResolvedPropertyColumns| {
            (descriptor.apply_defined_properties)(
                descriptor.typed_descriptor,
                props,
                columns,
                stack,
                node,
            )
        };
        if self.defaults.is_empty() {
            apply(props, changed);
            return;
        }
        // A two-way caller binding may replace the sibling's handle. Install
        // independent caller columns first, then capture each default's actual
        // input handles in the dependency order established by the compiler.
        let mut ordinary = changed.clone();
        for d in &self.defaults {
            ordinary.remove(&d.name);
        }
        apply(props, &ordinary);
        let mut rebound: std::collections::HashSet<&str> =
            changed.keys().map(String::as_str).collect();
        for d in &self.defaults {
            let deps = d.siblings();
            if patch.is_some()
                && !rebound.contains(d.name.as_str())
                && !deps.iter().any(|name| rebound.contains(name))
            {
                continue;
            }
            let scope = if deps.is_empty() {
                None
            } else {
                let mut scope =
                    (descriptor.build_property_scope)(descriptor.typed_descriptor, props);
                scope.retain(|name, _| deps.contains(&name.as_str()));
                Some(RuntimePropertiesStackFrame::new(scope))
            };
            let mut entries = vec![runtime_property_entry(
                RuntimeSettingsSource::ComponentDefault,
                None,
                None,
                scope,
                d.value.clone(),
                None,
                None,
            )];
            if let Some(overrides) = all.get(&d.name) {
                entries.extend(overrides.iter().cloned());
            }
            apply(props, &BTreeMap::from([(d.name.clone(), entries)]));
            rebound.insert(d.name.as_str());
        }
    }

    fn inline_columns(&self) -> &Rc<RuntimeResolvedPropertyColumns> {
        self.inline_columns.get_or_init(|| {
            let mut columns = BTreeMap::new();
            if let Some(settings) = &self.node.settings {
                append_setting_elements(
                    &mut columns,
                    settings,
                    RuntimeSettingsSource::Inline,
                    None,
                    None,
                    None,
                );
            }
            overlay_static_runtime_properties(&mut columns, &self.base_defined_properties);
            Rc::new(columns)
        })
    }

    pub(crate) fn resolve(
        &self,
        node: Option<&Rc<ExpandedNode>>,
    ) -> Rc<RuntimeResolvedPropertyColumns> {
        #[cfg(test)]
        self.resolutions.set(self.resolutions.get() + 1);
        resolve_property_columns_for_node(
            &self.node,
            &self.base_defined_properties,
            &self.component_settings,
            &self.timelines,
            node,
            self.inline_columns(),
        )
    }
}

/// A sparse binding update: omitted columns retain their bindings; empty
/// columns reset removed settings. The node keeps its full resolved snapshot.
pub(crate) struct SettingsPatch {
    pub columns: RuntimeResolvedPropertyColumns,
}

impl SettingsPatch {
    pub fn between(
        previous: &RuntimeResolvedPropertyColumns,
        current: &RuntimeResolvedPropertyColumns,
    ) -> Self {
        let mut columns = BTreeMap::new();
        for (name, entries) in current {
            let unchanged = previous.get(name).is_some_and(|old| {
                old.len() == entries.len()
                    && old.iter().zip(entries).all(|(a, b)| {
                        Rc::ptr_eq(&a.definition, &b.definition)
                            && a.source == b.source
                            && match (&a.source_stack, &b.source_stack) {
                                (None, None) => true,
                                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                                _ => false,
                            }
                            && match (&a.transition, &b.transition) {
                                (None, None) => true,
                                (Some(a), Some(b)) => a.untyped().get_id() == b.untyped().get_id(),
                                _ => false,
                            }
                    })
            });
            if !unchanged && !(entries.is_empty() && !previous.contains_key(name)) {
                columns.insert(name.clone(), entries.clone());
            }
        }
        for (name, entries) in previous {
            if !entries.is_empty() && !current.contains_key(name) {
                columns.insert(name.clone(), Vec::new());
            }
        }
        Self { columns }
    }
}

pub(crate) fn value_uses_local_property_scope(value: &ValueDefinition) -> bool {
    match value {
        ValueDefinition::List(values) => values.iter().any(value_uses_local_property_scope),
        ValueDefinition::Block(block) => block.elements.iter().any(|setting| matches!(setting, SettingElement::Setting(_, value) if value_uses_local_property_scope(value))),
        ValueDefinition::Timeline(track) => track.use_local_property_scope,
        ValueDefinition::Transition(transition) => transition
            .enter
            .iter()
            .chain(transition.exit.iter())
            .any(|track| track.use_local_property_scope),
        _ => false,
    }
}

pub struct HandlerDescriptor {
    pub name: &'static str,
    pub function: fn(Rc<RefCell<PaxAny>>, &NodeContext, Option<PaxAny>),
}

impl HandlerDescriptor {
    pub const fn new(
        name: &'static str,
        function: fn(Rc<RefCell<PaxAny>>, &NodeContext, Option<PaxAny>),
    ) -> Self {
        Self { name, function }
    }
}

pub struct PropertyScopeDescriptor<T> {
    pub name: &'static str,
    pub variable: fn(&T) -> Variable,
    marker: PhantomData<fn(&T)>,
}

impl<T> PropertyScopeDescriptor<T> {
    pub const fn new(name: &'static str, variable: fn(&T) -> Variable) -> Self {
        Self {
            name,
            variable,
            marker: PhantomData,
        }
    }
}

/// Runtime descriptor for applying all resolved layers of a generated component
/// property.
pub struct ComponentPropertyDescriptor<T> {
    /// LocalProperty name as it appears in Pax templates and settings.
    pub name: &'static str,
    /// Generated applicator for all resolved layers of this property.
    pub apply_entries: fn(
        &mut T,
        &[RuntimeResolvedPropertyEntry],
        &Rc<RuntimePropertiesStackFrame>,
        Option<&ExpandedNode>,
    ),
    marker: PhantomData<fn(&T)>,
}

impl<T> ComponentPropertyDescriptor<T> {
    /// Creates a descriptor for a generated component property.
    pub const fn new(
        name: &'static str,
        apply_entries: fn(
            &mut T,
            &[RuntimeResolvedPropertyEntry],
            &Rc<RuntimePropertiesStackFrame>,
            Option<&ExpandedNode>,
        ),
    ) -> Self {
        Self {
            name,
            apply_entries,
            marker: PhantomData,
        }
    }
}

pub struct ComponentDescriptor<T: Default + ToFromPaxAny + 'static> {
    pub type_id: &'static str,
    pub property_scope_descriptors: &'static [PropertyScopeDescriptor<T>],
    pub property_descriptors: &'static [ComponentPropertyDescriptor<T>],
    pub handler_descriptors: &'static [HandlerDescriptor],
    pub instantiate: fn(InstantiationArgs) -> Rc<dyn InstanceNode>,
    marker: PhantomData<fn(&T)>,
}

impl<T: Default + ToFromPaxAny + 'static> ComponentDescriptor<T> {
    pub const fn new(
        type_id: &'static str,
        property_scope_descriptors: &'static [PropertyScopeDescriptor<T>],
        property_descriptors: &'static [ComponentPropertyDescriptor<T>],
        handler_descriptors: &'static [HandlerDescriptor],
        instantiate: fn(InstantiationArgs) -> Rc<dyn InstanceNode>,
    ) -> Self {
        Self {
            type_id,
            property_scope_descriptors,
            property_descriptors,
            handler_descriptors,
            instantiate,
            marker: PhantomData,
        }
    }
}

pub struct ErasedComponentDescriptor {
    pub type_id: &'static str,
    pub typed_descriptor: &'static (dyn Any + Sync),
    pub create_properties: fn() -> PaxAny,
    pub apply_defined_properties: fn(
        &'static (dyn Any + Sync),
        &mut PaxAny,
        &RuntimeResolvedPropertyColumns,
        &Rc<RuntimePropertiesStackFrame>,
        Option<&ExpandedNode>,
    ),
    pub build_property_scope: fn(&'static (dyn Any + Sync), &PaxAny) -> HashMap<String, Variable>,
    pub handler_descriptors: &'static [HandlerDescriptor],
    pub instantiate: fn(InstantiationArgs) -> Rc<dyn InstanceNode>,
}

impl ErasedComponentDescriptor {
    pub const fn new(
        type_id: &'static str,
        typed_descriptor: &'static (dyn Any + Sync),
        create_properties: fn() -> PaxAny,
        apply_defined_properties: fn(
            &'static (dyn Any + Sync),
            &mut PaxAny,
            &RuntimeResolvedPropertyColumns,
            &Rc<RuntimePropertiesStackFrame>,
            Option<&ExpandedNode>,
        ),
        build_property_scope: fn(&'static (dyn Any + Sync), &PaxAny) -> HashMap<String, Variable>,
        handler_descriptors: &'static [HandlerDescriptor],
        instantiate: fn(InstantiationArgs) -> Rc<dyn InstanceNode>,
    ) -> Self {
        Self {
            type_id,
            typed_descriptor,
            create_properties,
            apply_defined_properties,
            build_property_scope,
            handler_descriptors,
            instantiate,
        }
    }
}

pub struct ComponentDescriptorRegistryEntry {
    pub type_id: &'static str,
    pub descriptor: &'static ErasedComponentDescriptor,
}

impl ComponentDescriptorRegistryEntry {
    pub const fn new(
        type_id: &'static str,
        descriptor: &'static ErasedComponentDescriptor,
    ) -> Self {
        Self {
            type_id,
            descriptor,
        }
    }
}

pub struct TypeFieldDescriptor<T> {
    pub name: &'static str,
    pub apply: fn(&mut T, &ValueDefinition, &Rc<RuntimePropertiesStackFrame>),
    pub dependency: Option<fn(&T) -> UntypedProperty>,
    pub touch: Option<fn(&T)>,
    marker: PhantomData<fn(&T)>,
}

impl<T> TypeFieldDescriptor<T> {
    pub const fn new(
        name: &'static str,
        apply: fn(&mut T, &ValueDefinition, &Rc<RuntimePropertiesStackFrame>),
    ) -> Self {
        Self {
            name,
            apply,
            dependency: None,
            touch: None,
            marker: PhantomData,
        }
    }

    pub const fn with_property_dependency(
        name: &'static str,
        apply: fn(&mut T, &ValueDefinition, &Rc<RuntimePropertiesStackFrame>),
        dependency: fn(&T) -> UntypedProperty,
        touch: fn(&T),
    ) -> Self {
        Self {
            name,
            apply,
            dependency: Some(dependency),
            touch: Some(touch),
            marker: PhantomData,
        }
    }
}

pub struct TypeDescriptor<T: 'static> {
    pub name: &'static str,
    pub fields: &'static [TypeFieldDescriptor<T>],
    marker: PhantomData<fn(&T)>,
}

impl<T> TypeDescriptor<T> {
    pub const fn new(name: &'static str, fields: &'static [TypeFieldDescriptor<T>]) -> Self {
        Self {
            name,
            fields,
            marker: PhantomData,
        }
    }
}

fn missing_handler(_: Rc<RefCell<PaxAny>>, _: &NodeContext, _: Option<PaxAny>) {}

pub fn resolve_handler(
    descriptors: &[HandlerDescriptor],
    fn_name: &str,
) -> fn(Rc<RefCell<PaxAny>>, &NodeContext, Option<PaxAny>) {
    descriptors
        .iter()
        .find(|descriptor| descriptor.name == fn_name)
        .map(|descriptor| descriptor.function)
        .unwrap_or_else(|| {
            log::warn!("Unknown handler name {}", fn_name);
            missing_handler
        })
}

pub fn build_component_handler_registry(
    descriptors: &[HandlerDescriptor],
    handlers: Vec<(String, Vec<String>)>,
) -> Rc<RefCell<HandlerRegistry>> {
    let mut handler_registry = HandlerRegistry::default();
    for (event, functions) in handlers {
        handler_registry.handlers.insert(
            event,
            functions
                .iter()
                .map(|fn_name| {
                    Handler::new_component_handler(resolve_handler(descriptors, fn_name))
                })
                .collect(),
        );
    }
    Rc::new(RefCell::new(handler_registry))
}

pub fn add_inline_handlers_from_descriptors(
    descriptors: &[HandlerDescriptor],
    handlers: Vec<(String, String)>,
    registry: Rc<RefCell<HandlerRegistry>>,
) -> Rc<RefCell<HandlerRegistry>> {
    {
        let mut registry_mut = borrow_mut!(registry);
        for (event, fn_name) in handlers {
            let handler_vec = registry_mut.handlers.entry(event).or_insert_with(Vec::new);
            handler_vec.push(Handler::new_inline_handler(resolve_handler(
                descriptors,
                &fn_name,
            )));
        }
    }
    registry
}

pub fn build_property_scope<T>(
    properties: &T,
    descriptors: &[PropertyScopeDescriptor<T>],
) -> HashMap<String, Variable> {
    descriptors
        .iter()
        .map(|descriptor| {
            (
                descriptor.name.to_string(),
                (descriptor.variable)(properties),
            )
        })
        .collect()
}

pub fn apply_component_descriptor_properties<T: Default + ToFromPaxAny + 'static>(
    properties: &mut T,
    descriptor: &'static ComponentDescriptor<T>,
    property_columns: &RuntimeResolvedPropertyColumns,
    stack_frame: &Rc<RuntimePropertiesStackFrame>,
    node: Option<&ExpandedNode>,
) {
    thread_local! {
        static WARNED_INCOMPATIBLE_SELECTOR_PROPERTIES: RefCell<std::collections::HashSet<String>> =
            RefCell::new(std::collections::HashSet::new());
    }

    for (property_name, entries) in property_columns {
        let is_known = descriptor
            .property_descriptors
            .iter()
            .any(|property| property.name == property_name)
            || COMMON_PROPERTIES.contains(&property_name.as_str())
            || matches!(
                property_name.as_str(),
                "unclippable" | "_raycastable" | "_suspended"
            );
        if is_known {
            continue;
        }
        for entry in entries.iter().filter(|entry| entry.selector.is_some()) {
            let key = format!(
                "{}:{property_name}:{:?}",
                descriptor.type_id, entry.selector
            );
            WARNED_INCOMPATIBLE_SELECTOR_PROPERTIES.with(|warnings| {
                if warnings.borrow_mut().insert(key) {
                    let location = entry
                        .source_location
                        .as_ref()
                        .map(|location| {
                            format!(
                                " at {}:{}",
                                location.start_line_col.0, location.start_line_col.1
                            )
                        })
                        .unwrap_or_default();
                    log::warn!(
                        "selector {:?} assigns property '{}' which does not apply to {}{}; ignoring it",
                        entry.selector,
                        property_name,
                        descriptor.type_id,
                        location,
                    );
                }
            });
        }
    }

    for property_descriptor in descriptor.property_descriptors {
        if let Some(entries) = property_columns.get(property_descriptor.name) {
            (property_descriptor.apply_entries)(properties, entries, stack_frame, node);
        }
    }
}

pub fn resolve_component_descriptor(
    entries: &[ComponentDescriptorRegistryEntry],
    type_id: &TypeId,
) -> Option<&'static ErasedComponentDescriptor> {
    let identifier = type_id.get_unique_identifier();
    entries
        .iter()
        .find(|entry| entry.type_id == identifier)
        .map(|entry| entry.descriptor)
}

pub fn erased_create_properties<T: Default + ToFromPaxAny + 'static>() -> PaxAny {
    T::default().to_pax_any()
}

pub fn erased_apply_defined_properties<T: Default + ToFromPaxAny + 'static>(
    typed_descriptor: &'static (dyn Any + Sync),
    pax_any: &mut PaxAny,
    property_columns: &RuntimeResolvedPropertyColumns,
    stack_frame: &Rc<RuntimePropertiesStackFrame>,
    node: Option<&ExpandedNode>,
) {
    let descriptor = (typed_descriptor as &dyn Any)
        .downcast_ref::<ComponentDescriptor<T>>()
        .expect("Failed to downcast erased component descriptor");
    let properties = T::mut_from_pax_any(pax_any).unwrap_or_else(|err| {
        panic!(
            "Failed to downcast properties to {}: {}",
            descriptor.type_id, err
        )
    });
    apply_component_descriptor_properties(
        properties,
        descriptor,
        property_columns,
        stack_frame,
        node,
    );
}

pub fn erased_build_property_scope<T: Default + ToFromPaxAny + 'static>(
    typed_descriptor: &'static (dyn Any + Sync),
    pax_any: &PaxAny,
) -> HashMap<String, Variable> {
    let descriptor = (typed_descriptor as &dyn Any)
        .downcast_ref::<ComponentDescriptor<T>>()
        .expect("Failed to downcast erased component descriptor");
    let properties = T::ref_from_pax_any(pax_any).unwrap_or_else(|err| {
        panic!(
            "Failed to downcast properties to {}: {}",
            descriptor.type_id, err
        )
    });
    build_property_scope(properties, descriptor.property_scope_descriptors)
}

pub fn build_component_handler_registry_for_descriptor(
    descriptor: &'static ErasedComponentDescriptor,
    handlers: Vec<(String, Vec<String>)>,
) -> Rc<RefCell<HandlerRegistry>> {
    build_component_handler_registry(descriptor.handler_descriptors, handlers)
}

pub fn add_inline_handlers_from_component_descriptor(
    descriptor: &'static ErasedComponentDescriptor,
    handlers: Vec<(String, String)>,
    registry: Rc<RefCell<HandlerRegistry>>,
) -> Rc<RefCell<HandlerRegistry>> {
    add_inline_handlers_from_descriptors(descriptor.handler_descriptors, handlers, registry)
}

pub fn instantiate_component_from_descriptor(
    descriptor: &'static ErasedComponentDescriptor,
    args: InstantiationArgs,
) -> Rc<dyn InstanceNode> {
    (descriptor.instantiate)(args)
}

pub fn build_literal_block_property<T: PropertyValue>(
    descriptor: &'static TypeDescriptor<T>,
    args: &LiteralBlockDefinition,
    stack_frame: Rc<RuntimePropertiesStackFrame>,
) -> LocalProperty<T> {
    if descriptor.fields.is_empty() {
        for setting in &args.elements {
            if let SettingElement::Setting(k, _) = setting {
                panic!("Unknown property name {}", k.token_value);
            }
        }
        return LocalProperty::new_with_name(Default::default(), descriptor.name);
    }

    let mut properties = T::default();
    for setting in &args.elements {
        if let SettingElement::Setting(k, value_definition) = setting {
            let field_descriptor = descriptor
                .fields
                .iter()
                .find(|descriptor| descriptor.name == k.token_value)
                .unwrap_or_else(|| panic!("Unknown property name {}", k.token_value));
            (field_descriptor.apply)(&mut properties, value_definition, &stack_frame);
        }
    }

    let dependents: Vec<_> = descriptor
        .fields
        .iter()
        .filter_map(|descriptor| {
            descriptor
                .dependency
                .map(|dependency| dependency(&properties))
        })
        .collect();

    if dependents.is_empty() {
        return LocalProperty::new_with_name(properties, descriptor.name);
    }

    let touchers: Vec<_> = descriptor
        .fields
        .iter()
        .filter_map(|descriptor| descriptor.touch)
        .collect();
    let computed_properties = properties.clone();
    LocalProperty::computed_with_name(
        move || {
            let cloned_properties = computed_properties.clone();
            for touch in &touchers {
                touch(&cloned_properties);
            }
            cloned_properties
        },
        &dependents,
        descriptor.name,
    )
}

// The expression syntax is a template property. Its stack and subscriptions
// belong to each expansion, even when two expansions use the same template.
enum PreparedCondition {
    Constant(bool),
    Expression(Rc<ExpressionInfo>),
}

impl PreparedCondition {
    fn new(
        kind: &pax_manifest::ControlFlowConditionalBranchKind,
        expression: Option<&ExpressionInfo>,
    ) -> Self {
        match expression {
            Some(expr) => Self::Expression(Rc::new(expr.clone())),
            None => Self::Constant(matches!(
                kind,
                pax_manifest::ControlFlowConditionalBranchKind::Else
            )),
        }
    }

    fn bind(
        &self,
        stack: &Rc<RuntimePropertiesStackFrame>,
        name_properties: bool,
    ) -> LocalProperty<bool> {
        let expr = match self {
            Self::Constant(value) => return LocalProperty::new(*value),
            Self::Expression(expr) => expr.clone(),
        };
        let dependencies = expression_dependencies(&expr, stack);
        let stack = stack.clone();
        let name = name_properties.then(|| format!("conditional (if) expr ({})", expr.expression));
        let evaluate = move || {
            let new_value = expr
                .expression
                .compute(stack.clone())
                .unwrap_or_else(|err| {
                    log::warn!("Failed to compute expression: {:?}", err);
                    Default::default()
                });
            bool::try_coerce(new_value).unwrap_or_else(|_e| {
                log::warn!("Failed to parse boolean expression: {}", expr.expression);
                Default::default()
            })
        };
        // An animation can change every frame while selecting the same branch.
        // Stop invalidation at the branch. Its children still observe their own inputs.
        if let Some(name) = name {
            LocalProperty::computed_with_cutoff_and_name(evaluate, &dependencies, bool::eq, &name)
        } else {
            LocalProperty::computed_with_cutoff(evaluate, &dependencies, bool::eq)
        }
    }
}

/// Generated traversers share immutable template definitions only while walking
/// one borrowed manifest. Every instance still binds its own runtime scope.
#[doc(hidden)]
#[derive(Default)]
pub struct TemplatePlans {
    share_templates: bool,
    active: RefCell<Option<HashMap<TypeId, Rc<ComponentPlans>>>>,
}

#[derive(Default)]
struct ComponentPlans {
    roots: OnceCell<Vec<Rc<dyn InstanceNode>>>,
    settings: OnceCell<Option<PreparedRuntimeSettings>>,
    nodes: RefCell<HashMap<pax_manifest::TemplateNodeId, Rc<TemplatePropertyPlan>>>,
}

struct TemplateScope<'a>(&'a TemplatePlans);

impl Drop for TemplateScope<'_> {
    fn drop(&mut self) {
        drop(self.0.active.take());
    }
}

impl TemplatePlans {
    /// Generated components have stateless template nodes. Custom traversers
    /// using the default cache still build their own instances at each site.
    pub fn for_generated_program() -> Self {
        Self {
            share_templates: true,
            ..Self::default()
        }
    }

    fn enter(&self) -> Option<TemplateScope<'_>> {
        let mut active = self.active.borrow_mut();
        if active.is_some() {
            return None;
        }
        *active = Some(HashMap::new());
        Some(TemplateScope(self))
    }

    fn component(&self, id: &TypeId) -> Option<Rc<ComponentPlans>> {
        let mut active = self.active.borrow_mut();
        let plans = active.as_mut()?;
        if let Some(found) = plans.get(id) {
            return Some(Rc::clone(found));
        }
        let created = Rc::new(ComponentPlans::default());
        plans.insert(id.clone(), Rc::clone(&created));
        Some(created)
    }
}

pub trait DefinitionToInstanceTraverser {
    /// Generated Web programs can install disjoint parts of their definition graph.
    #[doc(hidden)]
    fn split_program(&self) -> Option<&Rc<SplitProgram>> {
        None
    }

    /// Generated traversers opt in. Custom recursive builders stay uncached by default.
    /// Opting in requires a private cache per traverser and a stable manifest
    /// for the lifetime of each immutable borrow, including recursive calls.
    #[doc(hidden)]
    fn template_plans(&self) -> Option<&TemplatePlans> {
        None
    }

    fn new(manifest: pax_manifest::PaxManifest) -> Self
    where
        Self: Sized;

    fn get_manifest(&self) -> std::cell::Ref<'_, pax_manifest::PaxManifest>;

    #[cfg(feature = "designtime")]
    fn get_designtime_manager(
        &self,
        project_query: String,
    ) -> std::option::Option<std::rc::Rc<RefCell<pax_designtime::DesigntimeManager>>>;

    /// Adopt the initializer's allocation without converting or defaulting it.
    /// Component settings and timeline bindings still apply to the supplied values.
    fn get_main_component_with_properties(
        &self,
        id: &str,
        properties: Rc<RefCell<PaxAny>>,
    ) -> Rc<crate::ComponentInstance> {
        self.adopt_main_component(id, properties, None)
    }

    fn adopt_main_component(
        &self,
        id: &str,
        properties: Rc<RefCell<PaxAny>>,
        prior_root: Option<&crate::PropertiesInit>,
    ) -> Rc<crate::ComponentInstance> {
        let main_component_type_id = self.get_manifest().main_component_type_id.clone();
        let apply_defaults =
            !self.get_manifest().components[&main_component_type_id].has_root_initializer;
        let mut args =
            self.build_component_args_with_defaults(&main_component_type_id, apply_defaults);
        args.template_node_identifier = Some(pax_manifest::UniqueTemplateNodeIdentifier::build(
            TypeId::build_singleton(id, Some("RootComponent")),
            pax_manifest::TemplateNodeId::build(0),
        ));
        args.prototypical_properties = args
            .prototypical_properties
            .adopt_for_mount(properties, prior_root);
        crate::ComponentInstance::instantiate(args)
    }

    fn get_main_component(&self, id: &str) -> std::rc::Rc<crate::ComponentInstance> {
        let main_component_type_id = {
            let manifest = self.get_manifest();
            manifest.main_component_type_id.clone()
        };

        let wrapper_type_id = TypeId::build_singleton(id, Some("RootComponent"));
        let mut args = self.build_component_args(&main_component_type_id);
        args.template_node_identifier = Some(pax_manifest::UniqueTemplateNodeIdentifier::build(
            wrapper_type_id,
            pax_manifest::TemplateNodeId::build(0),
        ));
        let main_component = crate::ComponentInstance::instantiate(args);
        main_component
    }

    fn get_component(
        &mut self,
        type_id: &pax_manifest::TypeId,
    ) -> std::rc::Rc<dyn crate::rendering::InstanceNode> {
        let descriptor = self
            .get_component_descriptor(type_id)
            .expect("Failed to get component descriptor");
        let args = self.build_component_args(type_id);
        instantiate_component_from_descriptor(descriptor, args)
    }

    fn get_component_descriptor(
        &self,
        type_id: &pax_manifest::TypeId,
    ) -> Option<&'static ErasedComponentDescriptor>;

    fn build_component_args(
        &self,
        type_id: &pax_manifest::TypeId,
    ) -> crate::rendering::InstantiationArgs {
        self.build_component_args_with_defaults(type_id, true)
    }

    fn build_component_args_with_defaults(
        &self,
        type_id: &TypeId,
        apply_defaults: bool,
    ) -> crate::rendering::InstantiationArgs {
        self.build_component_invocation(type_id, apply_defaults, false)
    }

    #[doc(hidden)]
    fn build_component_invocation(
        &self,
        type_id: &TypeId,
        apply_defaults: bool,
        share_template: bool,
    ) -> crate::rendering::InstantiationArgs {
        let manifest: std::cell::Ref<pax_manifest::PaxManifest> = self.get_manifest();
        // Drop the outer scope before the immutable manifest borrow ends, including on unwind.
        let _scope = self.template_plans().and_then(TemplatePlans::enter);
        let Some(component) = manifest.components.get(type_id) else {
            panic!("Components with type_id {} not found in manifest", type_id);
        };
        let descriptor = self
            .get_component_descriptor(type_id)
            .unwrap_or_else(|| panic!("No component descriptor for type: {}", type_id));
        let mut prototypical_common_properties = crate::CommonPropertiesInit::Default;
        let mut prototypical_properties = crate::PropertiesInit::DescriptorDefault(descriptor);

        // pull handlers for this component
        let handlers = manifest.get_component_handlers(type_id);
        let handler_registry = Some(build_component_handler_registry_for_descriptor(
            descriptor, handlers,
        ));

        let component_template = component.template.as_ref().map(|template| {
            let build = || {
                let root = template.get_root();
                let mut instances = Vec::new();
                for node_id in root {
                    let node = template.get_node(&node_id).unwrap();
                    match node.type_id.get_pax_type() {
                        pax_manifest::PaxType::If
                        | pax_manifest::PaxType::Router
                        | pax_manifest::PaxType::Slot
                        | pax_manifest::PaxType::Repeat => {
                            instances.push(self.build_control_flow(type_id, &node_id, None));
                        }
                        pax_manifest::PaxType::Comment => continue,
                        _ => {
                            instances.push(self.build_template_node(type_id, &node_id, None));
                        }
                    }
                }
                instances
            };
            // Share only the definition inside the component. Registries,
            // defaults, projection and the root list belong to the caller.
            if share_template && !template.contains_slots() {
                if let Some(plans) = self.template_plans().and_then(|p| p.component(type_id)) {
                    return RefCell::new(plans.roots.get_or_init(build).clone());
                }
            }
            RefCell::new(build())
        });

        let mut component_self_timeline_properties = BTreeMap::new();
        manifest.merge_component_self_timelines_with_properties(
            type_id,
            &mut component_self_timeline_properties,
        );
        if !component_self_timeline_properties.is_empty() {
            // Roots bypass build_template_node, so their self tracks need the
            // common-property binder too (for opacity, transforms, etc.).
            prototypical_common_properties = crate::CommonPropertiesInit::Inline {
                defined_properties: component_self_timeline_properties.clone(),
            };
            prototypical_properties = crate::PropertiesInit::DescriptorInline {
                descriptor,
                defined_properties: component_self_timeline_properties.clone(),
            };
        }

        if apply_defaults && !component.defaults.is_empty() {
            let plan = TemplatePropertyPlan::new(
                TemplateNodeDefinition::default(),
                component_self_timeline_properties,
                None,
                &[],
            )
            .with_defaults(&component.defaults);
            prototypical_properties = crate::PropertiesInit::Template {
                descriptor,
                plan: Rc::new(plan),
            };
        }
        crate::rendering::InstantiationArgs {
            prototypical_common_properties,
            prototypical_properties,
            handler_registry,
            component_template,
            children: None,
            component_settings: component.settings.clone(),
            component_camera: component.camera.clone(),
            template_node_identifier: None,
            template_node_type_id: None,
            template_node_selector_info: None,
            transition_config: manifest.get_component_transition_config(type_id),
            properties_scope: crate::PropertiesScopeInit::Descriptor(descriptor),
        }
    }

    fn build_control_flow(
        &self,
        containing_component_type_id: &pax_manifest::TypeId,
        node_id: &pax_manifest::TemplateNodeId,
        prior_node: Option<ReusableInstanceNodeArgs>,
    ) -> std::rc::Rc<dyn crate::rendering::InstanceNode> {
        let manifest = self.get_manifest();
        let prototypical_common_properties = crate::CommonPropertiesInit::Default;

        let containing_component = manifest
            .components
            .get(containing_component_type_id)
            .unwrap();
        let containing_template = containing_component.template.as_ref().unwrap();
        let tnd = containing_template.get_node(node_id).unwrap();
        let unique_identifier = pax_manifest::UniqueTemplateNodeIdentifier::build(
            containing_component_type_id.clone(),
            node_id.clone(),
        );

        let children: RefCell<Vec<Rc<dyn InstanceNode>>> = if let Some(prior_node) = prior_node {
            prior_node.children
        } else {
            RefCell::new(self.build_children(containing_component_type_id, &node_id))
        };
        match tnd.type_id.get_pax_type() {
            pax_manifest::PaxType::If => {
                let control_flow_settings = tnd.control_flow_settings.as_ref().unwrap();
                let conditions: Vec<_> = if control_flow_settings.conditional_branches.is_empty() {
                    control_flow_settings
                        .condition_expression
                        .iter()
                        .map(|expr| PreparedCondition::Expression(Rc::new(expr.clone())))
                        .collect()
                } else {
                    control_flow_settings
                        .conditional_branches
                        .iter()
                        .map(|branch| {
                            PreparedCondition::new(
                                &branch.branch_kind,
                                branch.condition_expression.as_ref(),
                            )
                        })
                        .collect()
                };
                let branch_child_ranges = if control_flow_settings.conditional_branches.is_empty() {
                    vec![]
                } else {
                    let mut start = 0;
                    control_flow_settings
                        .conditional_branches
                        .iter()
                        .map(|branch| {
                            let branch_instance_count = branch
                                .child_ids
                                .iter()
                                .filter(|child_id| {
                                    containing_template
                                        .get_node(child_id)
                                        .map(|child| {
                                            child.type_id.get_pax_type()
                                                != &pax_manifest::PaxType::Comment
                                        })
                                        .unwrap_or(false)
                                })
                                .count();
                            let end = start + branch_instance_count;
                            let range = start..end;
                            start = end;
                            range
                        })
                        .collect()
                };
                let bind = Box::new(
                    move |stack_frame: Rc<RuntimePropertiesStackFrame>,
                          expanded_node: &Rc<ExpandedNode>| {
                        let name_properties = pax_runtime_api::properties::property_names_enabled();
                        let conditional_branches = conditions
                            .iter()
                            .map(|condition| condition.bind(&stack_frame, name_properties))
                            .collect::<Vec<_>>();
                        let boolean_expression = conditional_branches
                            .first()
                            .cloned()
                            .unwrap_or_else(|| LocalProperty::new(false));
                        let properties = expanded_node.properties.borrow();
                        let mut properties = properties.borrow_mut();
                        let conditional =
                            ConditionalProperties::mut_from_pax_any(&mut properties).unwrap();
                        conditional
                            .boolean_expression
                            .replace_with(boolean_expression);
                        conditional.conditional_branches = conditional_branches;
                    },
                );
                crate::ConditionalInstance::instantiate_with_branch_child_ranges(
                    crate::rendering::InstantiationArgs {
                        prototypical_common_properties,
                        prototypical_properties: crate::PropertiesInit::ControlFlow {
                            allocate: || crate::ConditionalProperties::default().to_pax_any(),
                            bind,
                        },
                        handler_registry: None,
                        component_template: None,
                        children: Some(children),
                        component_settings: None,
                        component_camera: None,
                        template_node_identifier: Some(unique_identifier),
                        template_node_type_id: Some(tnd.type_id.clone()),
                        template_node_selector_info: Some(tnd.selector_info.clone()),
                        transition_config: Default::default(),
                        properties_scope: crate::PropertiesScopeInit::None,
                    },
                    branch_child_ranges,
                )
            }
            pax_manifest::PaxType::Router => {
                let control_flow_settings = tnd.control_flow_settings.as_ref().unwrap();
                let route_branch_definitions = control_flow_settings.route_branches.clone();
                let compiled_route_branches =
                    crate::compile_route_branches(&route_branch_definitions);
                let branch_child_ranges = if route_branch_definitions.is_empty() {
                    vec![]
                } else {
                    let mut start = 0;
                    route_branch_definitions
                        .iter()
                        .map(|branch| {
                            let branch_instance_count = branch
                                .child_ids
                                .iter()
                                .filter(|child_id| {
                                    containing_template
                                        .get_node(child_id)
                                        .map(|child| {
                                            child.type_id.get_pax_type()
                                                != &pax_manifest::PaxType::Comment
                                        })
                                        .unwrap_or(false)
                                })
                                .count();
                            let end = start + branch_instance_count;
                            let range = start..end;
                            start = end;
                            range
                        })
                        .collect()
                };

                let bind = Box::new(
                    move |stack_frame: Rc<RuntimePropertiesStackFrame>,
                          expanded_node: &Rc<ExpandedNode>| {
                        let global_location = stack_frame
                            .resolve_symbol_as_erased_property(INTERNAL_ROUTE_LOCATION_SYMBOL)
                            .map(LocalProperty::<RouteLocation>::new_from_untyped)
                            .unwrap_or_else(|| LocalProperty::new(RouteLocation::root()));
                        // Replacing a stable slot with a literal would snapshot
                        // the route. Keep navigation live through an input binding.
                        let dependency = global_location.untyped();
                        let global_location = LocalProperty::computed_with_name(
                            move || global_location.get(),
                            &[dependency],
                            "router global location",
                        );
                        let input_location = stack_frame
                            .resolve_symbol_as_erased_property(INTERNAL_ROUTE_MATCH_SYMBOL)
                            .map(LocalProperty::<RouteMatch>::new_from_untyped)
                            .map(|route_match| {
                                let dependency = route_match.untyped();
                                LocalProperty::computed_with_name(
                                    move || route_match.get().remainder_location(),
                                    &[dependency],
                                    "router input location",
                                )
                            })
                            .unwrap_or_else(|| global_location.clone());
                        let properties = expanded_node.properties.borrow();
                        let mut properties = properties.borrow_mut();
                        let router =
                            crate::RouterProperties::mut_from_pax_any(&mut properties).unwrap();
                        router.input_location.replace_with(input_location);
                        router.global_location.replace_with(global_location);
                    },
                );
                crate::RouterInstance::instantiate_with_branches(
                    crate::rendering::InstantiationArgs {
                        prototypical_common_properties,
                        prototypical_properties: crate::PropertiesInit::ControlFlow {
                            allocate: || crate::RouterProperties::default().to_pax_any(),
                            bind,
                        },
                        handler_registry: None,
                        component_template: None,
                        children: Some(children),
                        component_settings: None,
                        component_camera: None,
                        template_node_identifier: Some(unique_identifier),
                        template_node_type_id: Some(tnd.type_id.clone()),
                        template_node_selector_info: Some(tnd.selector_info.clone()),
                        transition_config: Default::default(),
                        properties_scope: crate::PropertiesScopeInit::None,
                    },
                    compiled_route_branches,
                    branch_child_ranges,
                )
            }
            pax_manifest::PaxType::Slot => {
                let expr_info = tnd
                    .control_flow_settings
                    .as_ref()
                    .unwrap()
                    .slot_index_expression
                    .clone();
                let is_remainder = expr_info.is_none();

                let bind = Box::new(
                    move |stack_frame: Rc<RuntimePropertiesStackFrame>,
                          expanded_node: &Rc<ExpandedNode>| {
                        let properties = expanded_node.properties.borrow();
                        let mut properties = properties.borrow_mut();
                        let slot = crate::Slot::mut_from_pax_any(&mut properties).unwrap();
                        let Some(expr_info) = expr_info.clone() else {
                            slot.is_remainder.set(true);
                            return;
                        };
                        let expr_ast = expr_info.expression.clone();
                        let mut dependencies = Vec::new();
                        for dependency in &expr_info.dependencies {
                            if let Some(p) =
                                stack_frame.resolve_symbol_as_erased_property(dependency)
                            {
                                dependencies.push(p);
                            } else {
                                log::warn!("Failed to resolve symbol {}", dependency);
                            }
                        }
                        slot.index.replace_with(LocalProperty::computed_with_name(
                            move || {
                                let value =
                                    expr_ast
                                        .compute(stack_frame.clone())
                                        .unwrap_or_else(|error| {
                                            log::warn!("Failed to compute expression: {:?}", error);
                                            Default::default()
                                        });
                                Numeric::try_coerce(value).unwrap_or_else(|_| {
                                    log::warn!(
                                        "Failed to parse slot index expression: {}",
                                        expr_ast
                                    );
                                    Default::default()
                                })
                            },
                            &dependencies,
                            "slot index",
                        ));
                    },
                );
                let args = crate::rendering::InstantiationArgs {
                    prototypical_common_properties,
                    prototypical_properties: crate::PropertiesInit::ControlFlow {
                        allocate: || crate::Slot::default().to_pax_any(),
                        bind,
                    },
                    handler_registry: None,
                    component_template: None,
                    children: Some(children),
                    component_settings: None,
                    component_camera: None,
                    template_node_identifier: Some(unique_identifier),
                    template_node_type_id: Some(tnd.type_id.clone()),
                    template_node_selector_info: Some(tnd.selector_info.clone()),
                    transition_config: Default::default(),
                    properties_scope: crate::PropertiesScopeInit::None,
                };
                crate::SlotInstance::from_template(args, is_remainder)
            }
            pax_manifest::PaxType::Repeat => {
                let source_expression_info = tnd
                    .control_flow_settings
                    .as_ref()
                    .unwrap()
                    .repeat_source_expression
                    .clone()
                    .unwrap();
                let repeat_key_expression = tnd
                    .control_flow_settings
                    .as_ref()
                    .unwrap()
                    .repeat_key_expression
                    .clone();
                let predictate_definition = tnd
                    .control_flow_settings
                    .as_ref()
                    .unwrap()
                    .repeat_predicate_definition
                    .clone()
                    .unwrap();
                let bind = Box::new(
                    move |stack_frame: Rc<RuntimePropertiesStackFrame>,
                          expanded_node: &Rc<ExpandedNode>| {
                        let expr = source_expression_info.expression.clone();
                        let mut dependencies = Vec::new();
                        for dependency in &source_expression_info.dependencies {
                            if let Some(p) =
                                stack_frame.resolve_symbol_as_erased_property(dependency)
                            {
                                dependencies.push(p);
                            } else {
                                log::warn!("Failed to resolve symbol {}", dependency);
                            }
                        }
                        let (elem, index) = match &predictate_definition {
                            pax_manifest::ControlFlowRepeatPredicateDefinition::ElemId(id) => {
                                (Some(id.clone()), None)
                            }
                            pax_manifest::ControlFlowRepeatPredicateDefinition::ElemIdIndexId(
                                elem,
                                index,
                            ) => (Some(elem.clone()), Some(index.clone())),
                        };
                        let properties = expanded_node.properties.borrow();
                        let mut properties = properties.borrow_mut();
                        let repeat =
                            crate::RepeatProperties::mut_from_pax_any(&mut properties).unwrap();
                        repeat
                            .source_expression
                            .replace_with(LocalProperty::computed_with_name(
                                move || {
                                    expr.compute(stack_frame.clone()).unwrap_or_else(|error| {
                                        log::warn!("Failed to compute expression: {:?}", error);
                                        Default::default()
                                    })
                                },
                                &dependencies,
                                "repeat source vec",
                            ));
                        repeat
                            .iterator_i_symbol
                            .replace_with(LocalProperty::new(index));
                        repeat
                            .iterator_elem_symbol
                            .replace_with(LocalProperty::new(elem));
                        repeat.repeat_key_expression = repeat_key_expression.clone();
                    },
                );
                crate::RepeatInstance::instantiate(crate::rendering::InstantiationArgs {
                    prototypical_common_properties,
                    prototypical_properties: crate::PropertiesInit::ControlFlow {
                        allocate: || crate::RepeatProperties::default().to_pax_any(),
                        bind,
                    },
                    handler_registry: None,
                    component_template: None,
                    children: Some(children),
                    component_settings: None,
                    component_camera: None,
                    template_node_identifier: Some(unique_identifier),
                    template_node_type_id: Some(tnd.type_id.clone()),
                    template_node_selector_info: Some(tnd.selector_info.clone()),
                    transition_config: Default::default(),
                    properties_scope: crate::PropertiesScopeInit::None,
                })
            }
            _ => {
                unreachable!("Unexpected control flow type {}", tnd.type_id)
            }
        }
    }

    fn build_children(
        &self,
        containing_component_type_id: &pax_manifest::TypeId,
        node_id: &pax_manifest::TemplateNodeId,
    ) -> Vec<std::rc::Rc<dyn crate::rendering::InstanceNode>> {
        self.build_selected_children(containing_component_type_id, node_id, None)
    }

    /// All children, only loader declarations, or only projected content.
    #[doc(hidden)]
    fn build_selected_children(
        &self,
        containing_component_type_id: &pax_manifest::TypeId,
        node_id: &pax_manifest::TemplateNodeId,
        loader: Option<bool>,
    ) -> Vec<Rc<dyn crate::rendering::InstanceNode>> {
        let manifest = self.get_manifest();
        let containing_component = manifest
            .components
            .get(containing_component_type_id)
            .unwrap();
        let containing_template = containing_component.template.as_ref().unwrap();
        let children = containing_template.get_children(node_id);

        let mut children_instances = Vec::new();
        for child_id in &children.unwrap_or_default() {
            let child = containing_template.get_node(&child_id).unwrap();
            if loader.is_some_and(|include| include != child.type_id.is_loader_declaration()) {
                continue;
            }
            match child.type_id.get_pax_type() {
                pax_manifest::PaxType::If
                | pax_manifest::PaxType::Router
                | pax_manifest::PaxType::Slot
                | pax_manifest::PaxType::Repeat => {
                    children_instances.push(self.build_control_flow(
                        containing_component_type_id,
                        &child_id,
                        None,
                    ));
                }
                pax_manifest::PaxType::Comment => continue,
                _ => {
                    children_instances.push(self.build_template_node(
                        containing_component_type_id,
                        child_id,
                        None,
                    ));
                }
            }
        }
        children_instances
    }

    fn build_template_node(
        &self,
        containing_component_type_id: &pax_manifest::TypeId,
        node_id: &pax_manifest::TemplateNodeId,
        prior_node: Option<ReusableInstanceNodeArgs>,
    ) -> std::rc::Rc<dyn crate::rendering::InstanceNode> {
        let manifest = self.get_manifest();

        let containing_component = manifest
            .components
            .get(containing_component_type_id)
            .unwrap();
        let containing_template = containing_component.template.as_ref().unwrap();
        let node = containing_template.get_node(node_id).unwrap();
        let containing_component_descriptor = self
            .get_component_descriptor(containing_component_type_id)
            .unwrap();

        let split = self
            .split_program()
            .filter(|_| node.splits_subtree())
            .and_then(|program| program.boundary(containing_component_type_id, node_id));

        // A projected-height route distinguishes the caller, its slot
        // bridges and the supplied content by definition identity. Keep
        // every invocation on either side of that boundary independent.
        let share_template = prior_node.is_none()
            && self
                .template_plans()
                .is_some_and(|plans| plans.share_templates)
            && containing_template
                .get_children(node_id)
                .is_none_or(|c| c.is_empty());
        let mut args = if share_template {
            self.build_component_invocation(&node.type_id, true, true)
        } else {
            self.build_component_args(&node.type_id)
        };
        let node_component_descriptor = self.get_component_descriptor(&node.type_id).unwrap();

        if let Some(prior_node) = prior_node {
            args.handler_registry = prior_node.handler_registry;
            args.children = Some(prior_node.children);
            args.template_node_identifier = prior_node.template_node_identifier;
            args.template_node_type_id = prior_node.template_node_type_id;
            args.template_node_selector_info = prior_node.template_node_selector_info;
        } else {
            let handlers_from_tnd = manifest.get_inline_event_handlers(node);
            let updated_registry = if let Some(registry) = args.handler_registry {
                add_inline_handlers_from_component_descriptor(
                    containing_component_descriptor,
                    handlers_from_tnd,
                    registry,
                )
            } else {
                add_inline_handlers_from_component_descriptor(
                    containing_component_descriptor,
                    handlers_from_tnd,
                    std::rc::Rc::new(RefCell::new(crate::HandlerRegistry::default())),
                )
            };
            // update handlers from tnd
            args.handler_registry = Some(updated_registry);

            // update children from tnd
            let children = if split.is_some() {
                self.build_selected_children(containing_component_type_id, node_id, Some(true))
            } else {
                self.build_children(containing_component_type_id, node_id)
            };
            args.children = Some(RefCell::new(children));

            // update id
            args.template_node_identifier =
                Some(pax_manifest::UniqueTemplateNodeIdentifier::build(
                    containing_component_type_id.clone(),
                    node_id.clone(),
                ));
            args.template_node_type_id = Some(node.type_id.clone());
            args.template_node_selector_info = Some(node.selector_info.clone());
        }

        let plans = self
            .template_plans()
            .and_then(|cache| cache.component(containing_component_type_id));
        let existing = plans
            .as_ref()
            .and_then(|plans| plans.nodes.borrow().get(node_id).cloned());
        let plan = existing.unwrap_or_else(|| {
            let prepare = || {
                containing_component
                    .settings
                    .clone()
                    .map(PreparedRuntimeSettings::from)
            };
            let settings = match &plans {
                Some(plans) => plans.settings.get_or_init(prepare).clone(),
                None => prepare(),
            };
            let component = &manifest.components[&node.type_id];
            // Without a static track or transition the flattened map duplicates
            // the settings in the node. Keep custom uncached traversals unchanged.
            let inline_properties = if plans.is_some()
                && TemplatePropertyPlan::inline_settings_suffice(
                    containing_component,
                    component,
                    node,
                    settings.as_ref(),
                ) {
                BTreeMap::new()
            } else {
                let mut properties =
                    manifest.get_inline_properties(containing_component_type_id, node_id, node);
                manifest
                    .merge_component_self_timelines_with_properties(&node.type_id, &mut properties);
                properties
            };
            let plan = Rc::new(
                TemplatePropertyPlan::new(
                    node.clone(),
                    inline_properties,
                    settings,
                    &containing_component.timelines,
                )
                .with_defaults(&component.defaults)
                .with_split(split),
            );
            if let Some(plans) = &plans {
                plans
                    .nodes
                    .borrow_mut()
                    .insert(node_id.clone(), Rc::clone(&plan));
            }
            plan
        });
        args.prototypical_properties = crate::PropertiesInit::Template {
            descriptor: node_component_descriptor,
            plan: Rc::clone(&plan),
        };
        args.prototypical_common_properties = crate::CommonPropertiesInit::Template(plan);

        args.transition_config.merge_from(
            manifest.get_template_node_transition_config(containing_component_type_id, node_id),
        );

        instantiate_component_from_descriptor(node_component_descriptor, args)
    }

    fn get_template_node_by_id(
        &self,
        id: &str,
    ) -> Option<std::rc::Rc<dyn crate::rendering::InstanceNode>> {
        let manifest = self.get_manifest();
        let main_component_type_id = manifest.main_component_type_id.clone();
        let main_component = manifest.components.get(&main_component_type_id).unwrap();
        let template = main_component.template.as_ref().unwrap();
        for node_id in template.get_ids() {
            if let Some(found) =
                self.recurse_get_template_node_by_id(id, &main_component_type_id, node_id)
            {
                return Some(self.build_template_node(&found.0, &found.1, None));
            }
        }
        None
    }

    fn check_for_id_in_template_node(
        &self,
        id: &str,
        tnd: &pax_manifest::TemplateNodeDefinition,
    ) -> bool {
        if let Some(settings) = &tnd.settings {
            for setting in settings {
                if let pax_manifest::SettingElement::Setting(token, value) = setting {
                    if &token.token_value == "id" {
                        if let pax_manifest::ValueDefinition::Identifier(ident) = value {
                            if ident.name == id {
                                return true;
                            }
                        }
                    }
                }
            }
        }
        false
    }

    fn recurse_get_template_node_by_id<'a>(
        &'a self,
        id: &str,
        containing_component_type_id: &'a pax_manifest::TypeId,
        node_id: &'a pax_manifest::TemplateNodeId,
    ) -> Option<(pax_manifest::TypeId, pax_manifest::TemplateNodeId)> {
        let manifest = self.get_manifest();
        let containing_component = manifest
            .components
            .get(containing_component_type_id)
            .unwrap();
        let containing_template = containing_component.template.as_ref().unwrap();
        let tnd = containing_template.get_node(node_id).unwrap();

        if self.check_for_id_in_template_node(id, tnd) {
            return Some((containing_component_type_id.clone(), node_id.clone()));
        }

        if let Some(component) = &manifest.components.get(&tnd.type_id) {
            if let Some(template) = &component.template {
                for node_id in template.get_ids() {
                    if let Some(found) =
                        self.recurse_get_template_node_by_id(id, &tnd.type_id, node_id)
                    {
                        return Some(found.clone());
                    }
                }
            }
        }
        None
    }
}

fn expression_dependencies(
    info: &ExpressionInfo,
    stack: &RuntimePropertiesStackFrame,
) -> Vec<UntypedProperty> {
    let mut properties = Vec::with_capacity(info.dependencies.len());
    for dependency in &info.dependencies {
        if let Some(property) = stack.resolve_symbol_as_erased_property(dependency) {
            properties.push(property);
        } else {
            log::warn!("Failed to resolve symbol {}", dependency);
        }
    }
    properties
}

fn evaluate_property_expression<T: CoercionRules + Default>(
    name: &str,
    expression: &pax_language::interpreter::PaxExpression,
    stack: &Rc<RuntimePropertiesStackFrame>,
) -> T {
    let value = expression.compute(stack.clone()).unwrap_or_else(|error| {
        log::warn!(
            "Failed to compute {name} expression {}: {}",
            expression,
            error
        );
        Default::default()
    });
    T::try_coerce(value).unwrap_or_else(|err| {
        log::warn!(
            "Failed to coerce new value for property {name}. Error: {:?}",
            err
        );
        Default::default()
    })
}

// Shared by rich and release-baked cartridges. Keep eligibility in the runtime
// rather than baking a second expression form or changing value serialization.
fn try_typed_property_binding<T: PropertyValue + CoercionRules>(
    name: &str,
    definition: &ValueDefinition,
    stack: &Rc<RuntimePropertiesStackFrame>,
) -> Option<LocalProperty<T>> {
    use pax_language::interpreter::{PaxExpression, PaxPrimary};
    fn identifier(expression: &PaxExpression) -> Option<&str> {
        match expression {
            PaxExpression::Primary(primary) => match primary.as_ref() {
                PaxPrimary::Identifier(id, accessors) if accessors.is_empty() => Some(&id.name),
                PaxPrimary::Grouped(expression, None) => identifier(expression),
                _ => None,
            },
            _ => None,
        }
    }
    let symbol = match definition {
        ValueDefinition::Identifier(id) => &id.name,
        ValueDefinition::Expression(info) => identifier(&info.expression)?,
        _ => return None,
    };
    let variable = stack.resolve_symbol_as_variable(symbol)?;
    if let ValueDefinition::Expression(info) = definition {
        // Preserve unusual/manual expression dependency metadata via fallback.
        if info.dependencies.len() != 1
            || stack
                .resolve_symbol_as_erased_property(&info.dependencies[0])?
                .get_id()
                != variable.get_untyped_property().get_id()
        {
            return None;
        }
    }
    variable.try_typed_binding(name)
}

pub(crate) fn build_common_property_value<T>(
    name: &str,
    value_definition: &ValueDefinition,
    stack: &Rc<RuntimePropertiesStackFrame>,
) -> LocalProperty<Option<T>>
where
    T: CoercionRules + PropertyValue + ToPaxValue,
{
    if let Some(property) = try_typed_property_binding(name, value_definition, stack) {
        return property;
    }
    let cloned_stack = stack.clone();
    match value_definition {
        pax_manifest::ValueDefinition::LiteralValue(lv) => {
            let val =
                Option::<T>::try_coerce(resolve_literal_value(lv.clone())).unwrap_or_else(|err| {
                    log::warn!(
                        "Failed to coerce new value for property {name}. Error: {:?}",
                        err
                    );
                    Default::default()
                });
            LocalProperty::new_with_name(val, name)
        }
        pax_manifest::ValueDefinition::Timeline(track) => {
            let track = timeline_track_with_base_starting_value(track);
            build_timeline_property(name, &track, cloned_stack.clone())
        }
        pax_manifest::ValueDefinition::Transition(transition) => {
            let transition = transition_with_base_starting_value(transition);
            build_transition_property(name, &transition, cloned_stack.clone())
        }
        pax_manifest::ValueDefinition::DoubleBinding(identifier) => {
            let untyped_property =
                if let Some(p) = stack.resolve_symbol_as_erased_property(&identifier.name) {
                    p
                } else {
                    log::warn!("Failed to resolve symbol {}", identifier.name);
                    return Default::default();
                };
            LocalProperty::new_from_untyped(untyped_property.clone())
        }
        pax_manifest::ValueDefinition::Expression(info) => {
            let dependents = expression_dependencies(info, stack);
            let cloned_ast = info.expression.clone();
            let property_name = name.to_string();
            LocalProperty::computed_with_name(
                move || evaluate_property_expression(&property_name, &cloned_ast, &cloned_stack),
                &dependents,
                name,
            )
        }
        pax_manifest::ValueDefinition::List(_) | pax_manifest::ValueDefinition::Gradient(_) => {
            let mut dependents = Vec::new();
            collect_value_definition_dependencies(value_definition, stack, &mut dependents);
            let value_definition = value_definition.clone();
            let property_name = name.to_string();
            LocalProperty::computed_with_name(
                move || {
                    evaluate_value_definition_to_pax_value(&value_definition, &cloned_stack)
                        .and_then(|new_value| {
                            Option::<T>::try_coerce(new_value)
                                .map_err(|err| {
                                    log::warn!(
                                        "Failed to coerce new value for property {property_name}. Error: {:?}",
                                        err
                                    );
                                    err
                                })
                                .ok()
                        })
                        .unwrap_or_default()
                },
                &dependents,
                name,
            )
        }
        pax_manifest::ValueDefinition::Identifier(ident) => {
            if let Some(variable) = stack.resolve_symbol_as_variable(&ident.name) {
                let property_name = name.to_string();
                let untyped = variable.get_untyped_property().clone();
                let cloned_variable = variable.clone();
                LocalProperty::computed_with_name(
                    move || {
                        let new_value = cloned_variable.get_as_pax_value();
                        Option::<T>::try_coerce(new_value).unwrap_or_else(|err| {
                            log::warn!(
                                "Failed to coerce new value for property {property_name}. Error: {:?}",
                                err
                            );
                            Default::default()
                        })
                    },
                    &[untyped],
                    &ident.name,
                )
            } else {
                log::warn!("Failed to resolve symbol {}", ident.name);
                LocalProperty::default()
            }
        }
        _ => unreachable!("Invalid value definition for {name}"),
    }
}

fn axis_component_value(
    value: PaxValue,
    axis_index: usize,
    name: &str,
) -> Result<PaxValue, String> {
    let position = matches!(name, "x" | "y" | "z");
    match value {
        PaxValue::Vec(values) => {
            if position {
                if !(2..=3).contains(&values.len()) {
                    return Err(format!(
                        "position expects [x, y] or [x, y, z], got {} elements",
                        values.len()
                    ));
                }
                return Ok(values
                    .get(axis_index)
                    .cloned()
                    .unwrap_or(PaxValue::Numeric(0.into())));
            }
            if values.len() != 2 {
                return Err(format!(
                    "expected 2 elements for multi-axis common property, got {}",
                    values.len()
                ));
            }
            Ok(values[axis_index].clone())
        }
        PaxValue::Option(value) => match *value {
            Some(value) => axis_component_value(value, axis_index, name),
            None => Ok(PaxValue::Option(Box::new(None))),
        },
        _ if position => {
            Err("position expects [x, y] or [x, y, z]; scalar values are not supported".into())
        }
        value => Ok(value),
    }
}

fn coerce_axis_component<T>(
    value: PaxValue,
    axis_index: usize,
    name: &str,
) -> Result<Option<T>, String>
where
    T: CoercionRules + PropertyValue,
{
    axis_component_value(value, axis_index, name)
        .and_then(Option::<T>::try_coerce)
        .map_err(|err| {
            let error = format!("failed to coerce axis {axis_index} for {name}: {err}");
            log::warn!("Failed to resolve multi-axis property: {error}");
            error
        })
}

fn sample_axis_timeline_track<T: CoercionRules + PropertyValue>(
    track: &TimelineTrackDefinition,
    stack: &Rc<RuntimePropertiesStackFrame>,
    axis_index: usize,
    name: &str,
    initial_override: Option<&T>,
) -> Option<T> {
    match resolve_timeline_sample(track, stack, |_| true)? {
        TimelineSample::Value { value, initial } => {
            if initial {
                if let Some(value) = initial_override {
                    return Some(value.clone());
                }
            }
            coerce_axis_component::<T>(resolve_literal_value(value), axis_index, name)
                .ok()
                .flatten()
        }
        TimelineSample::Interpolated {
            current,
            next,
            easing,
            progress,
            initial,
        } => {
            let current = if initial {
                initial_override.cloned()
            } else {
                None
            }
            .or_else(|| {
                coerce_axis_component::<T>(resolve_literal_value(current), axis_index, name)
                    .ok()
                    .flatten()
            })?;
            let next = coerce_axis_component::<T>(resolve_literal_value(next), axis_index, name)
                .ok()
                .flatten()?;
            let curve = easing_curve_from_name(easing.as_deref());
            Some(curve.interpolate(&current, &next, progress))
        }
    }
}

fn build_axis_timeline_property<T: CoercionRules + PropertyValue>(
    name: &str,
    track: &TimelineTrackDefinition,
    stack: Rc<RuntimePropertiesStackFrame>,
    axis_index: usize,
) -> LocalProperty<Option<T>> {
    let mut dependents = Vec::new();
    collect_value_definition_dependencies(
        &ValueDefinition::Timeline(track.clone()),
        &stack,
        &mut dependents,
    );

    let cloned_stack = stack.clone();
    let cloned_track = track.clone();
    let property_name = name.to_string();
    LocalProperty::computed_with_name(
        move || {
            sample_axis_timeline_track(
                &cloned_track,
                &cloned_stack,
                axis_index,
                &property_name,
                None,
            )
        },
        &dependents,
        name,
    )
}

fn coerce_axis_transition_starting_value<T: CoercionRules + PropertyValue>(
    transition: &TransitionDefinition,
    stack: &Rc<RuntimePropertiesStackFrame>,
    axis_index: usize,
    name: &str,
) -> Option<T> {
    transition
        .starting_value
        .as_ref()
        .and_then(|value| evaluate_value_definition_to_pax_value(value, stack))
        .and_then(|value| coerce_axis_component::<T>(value, axis_index, name).ok())
        .flatten()
}

fn sample_axis_transition_track<T: CoercionRules + PropertyValue>(
    transition: &TransitionDefinition,
    track: Option<&TimelineTrackDefinition>,
    stack: &Rc<RuntimePropertiesStackFrame>,
    axis_index: usize,
    name: &str,
    initial_override: Option<&T>,
) -> Option<T> {
    let mut track = track?.clone();
    if track.starting_value.is_none() {
        track.starting_value = transition.starting_value.clone();
    }
    align_transition_track_playhead_to_duration(&mut track, stack);
    sample_axis_timeline_track(&track, stack, axis_index, name, initial_override)
}

fn sample_axis_transition_property<T: CoercionRules + PropertyValue>(
    transition: &TransitionDefinition,
    stack: &Rc<RuntimePropertiesStackFrame>,
    axis_index: usize,
    name: &str,
    initial_override: Option<&T>,
) -> Option<T> {
    let phase = stack
        .resolve_symbol_as_variable(TRANSITION_PHASE_SYMBOL)
        .and_then(|variable| Numeric::try_coerce(variable.get_as_pax_value()).ok())
        .map(|value| value.to_int() as u64)
        .unwrap_or_default();

    match phase {
        TRANSITION_PHASE_ENTER => sample_axis_transition_track(
            transition,
            transition.enter.as_ref(),
            stack,
            axis_index,
            name,
            initial_override,
        )
        .or_else(|| coerce_axis_transition_starting_value(transition, stack, axis_index, name)),
        TRANSITION_PHASE_EXIT => sample_axis_transition_track(
            transition,
            transition.exit.as_ref(),
            stack,
            axis_index,
            name,
            initial_override,
        )
        .or_else(|| {
            sample_axis_transition_track(
                transition,
                transition.enter.as_ref(),
                stack,
                axis_index,
                name,
                initial_override,
            )
        })
        .or_else(|| coerce_axis_transition_starting_value(transition, stack, axis_index, name)),
        _ => coerce_axis_transition_starting_value(transition, stack, axis_index, name),
    }
}

fn build_axis_transition_property<T: CoercionRules + PropertyValue>(
    name: &str,
    transition: &TransitionDefinition,
    stack: Rc<RuntimePropertiesStackFrame>,
    axis_index: usize,
) -> LocalProperty<Option<T>> {
    let mut dependents = Vec::new();
    collect_value_definition_dependencies(
        &ValueDefinition::Transition(transition.clone()),
        &stack,
        &mut dependents,
    );

    let cloned_stack = stack.clone();
    let cloned_transition = transition.clone();
    let property_name = name.to_string();
    let takeover_state = RefCell::new(TransitionTakeoverState::<T>::default());
    LocalProperty::computed_with_name(
        move || {
            let generation = transition_generation(&cloned_stack);
            let mut state = borrow_mut!(takeover_state);
            if generation != state.generation {
                let should_take_over = transition_takeover(&cloned_stack)
                    && active_transition_track(&cloned_transition, &cloned_stack)
                        .map(|track| track.interruption == InOutInterruption::Takeover)
                        .unwrap_or(false);
                state.initial_override = should_take_over
                    .then(|| state.last_output.clone())
                    .flatten();
                state.generation = generation;
            }
            let output = sample_axis_transition_property(
                &cloned_transition,
                &cloned_stack,
                axis_index,
                &property_name,
                state.initial_override.as_ref(),
            );
            state.last_output = output.clone();
            output
        },
        &dependents,
        name,
    )
}

pub(crate) fn build_common_property_axis_component_value<T>(
    name: &str,
    value_definition: &ValueDefinition,
    stack: &Rc<RuntimePropertiesStackFrame>,
    axis_index: usize,
) -> LocalProperty<Option<T>>
where
    T: CoercionRules + PropertyValue + ToPaxValue,
{
    let cloned_stack = stack.clone();
    match value_definition {
        ValueDefinition::Timeline(track) => {
            let mut track = timeline_track_with_base_starting_value(track);
            expand_position_base(name, &mut track.starting_value);
            build_axis_timeline_property(name, &track, cloned_stack, axis_index)
        }
        ValueDefinition::Transition(transition) => {
            let mut transition = transition_with_base_starting_value(transition);
            expand_position_base(name, &mut transition.starting_value);
            for track in [&mut transition.enter, &mut transition.exit]
                .into_iter()
                .flatten()
            {
                expand_position_base(name, &mut track.starting_value);
            }
            build_axis_transition_property(name, &transition, cloned_stack, axis_index)
        }
        ValueDefinition::LiteralValue(_)
        | ValueDefinition::List(_)
        | ValueDefinition::Block(_)
        | ValueDefinition::Gradient(_)
        | ValueDefinition::Expression(_)
        | ValueDefinition::Identifier(_)
        | ValueDefinition::DoubleBinding(_) => {
            let mut dependents = Vec::new();
            collect_value_definition_dependencies(value_definition, stack, &mut dependents);
            let value_definition = value_definition.clone();
            let property_name = name.to_string();
            LocalProperty::computed_with_name(
                move || {
                    evaluate_value_definition_to_pax_value(&value_definition, &cloned_stack)
                        .and_then(|value| {
                            coerce_axis_component::<T>(value, axis_index, &property_name).ok()
                        })
                        .flatten()
                },
                &dependents,
                name,
            )
        }
        _ => unreachable!("Invalid value definition for {name}"),
    }
}

fn expand_position_base(name: &str, starting_value: &mut Option<Box<ValueDefinition>>) {
    // Axis columns bind @base to that axis's previous value. Supply a tuple for
    // implicit animation starts without allowing authored position scalars.
    if matches!(name, "x" | "y" | "z")
        && matches!(starting_value.as_deref(), Some(ValueDefinition::Identifier(id)) if id.name == BASE_SYMBOL)
    {
        *starting_value = Some(Box::new(ValueDefinition::List(vec![
            *base_identifier_value(
            );
            3
        ])));
    }
}

fn resolve_property<T>(
    name: &str,
    property_columns: &RuntimeResolvedPropertyColumns,
    stack: &Rc<RuntimePropertiesStackFrame>,
) -> LocalProperty<Option<T>>
where
    T: CoercionRules + PropertyValue + ToPaxValue,
{
    let Some(entries) = property_columns.get(name) else {
        return LocalProperty::default();
    };
    let mut layered_property = LocalProperty::default();
    for entry in entries {
        let previous_property = layered_property.clone();
        let source_stack = entry.source_stack.as_ref().unwrap_or(stack);
        // A computed axis retains its evaluation scope. Avoid retaining a
        // fallback property and its predecessor when the expression cannot
        // read @base. Timelines can still use it as an implicit start.
        let stack_with_base = if !component_value_needs_base(&entry.value) {
            Rc::clone(source_stack)
        } else {
            stack_with_optional_base_or(
                source_stack,
                previous_property.clone(),
                common_property_base_fallback(name),
            )
        };
        let candidate_property = if let Some(axis_index) = entry.axis_index {
            build_common_property_axis_component_value(
                name,
                &entry.value,
                &stack_with_base,
                axis_index,
            )
        } else {
            build_common_property_value(name, &entry.value, &stack_with_base)
        };
        layered_property = apply_runtime_settings_condition(
            name,
            entry.condition.as_ref(),
            source_stack,
            previous_property,
            candidate_property,
        );
    }
    layered_property
}

fn common_property_base_fallback<T>(name: &str) -> T
where
    T: CoercionRules + PropertyValue,
{
    // Optional common properties need the semantic layout fallback, not the Rust
    // type default. For example, unset `y` lays out at 0px while `Size::default()`
    // is 100%.
    let value = match name {
        "x" | "y" | "anchor_x" | "anchor_y" | "padding_x" | "padding_y" => {
            Some(PaxValue::Size(Size::ZERO()))
        }
        "rotate" | "rotate_x" | "rotate_y" | "skew_x" | "skew_y" => {
            Some(PaxValue::Rotation(Rotation::ZERO()))
        }
        "z" => Some(PaxValue::Numeric(0.0.into())),
        "opacity" => Some(PaxValue::Numeric(1.0.into())),
        _ => None,
    };

    value
        .and_then(|value| T::try_coerce(value).ok())
        .unwrap_or_default()
}

fn collect_value_definition_dependencies(
    value_definition: &ValueDefinition,
    stack: &Rc<RuntimePropertiesStackFrame>,
    dependents: &mut Vec<UntypedProperty>,
) {
    match value_definition {
        ValueDefinition::Expression(info) => {
            for dependency in &info.dependencies {
                if let Some(property) = stack.resolve_symbol_as_erased_property(dependency) {
                    dependents.push(property);
                }
            }
        }
        ValueDefinition::Identifier(identifier) | ValueDefinition::DoubleBinding(identifier) => {
            if let Some(property) = stack.resolve_symbol_as_erased_property(&identifier.name) {
                dependents.push(property);
            }
        }
        ValueDefinition::List(values) => {
            for value in values {
                collect_value_definition_dependencies(value, stack, dependents);
            }
        }
        ValueDefinition::Block(block) => {
            for element in &block.elements {
                if let SettingElement::Setting(_, value_definition) = element {
                    collect_value_definition_dependencies(value_definition, stack, dependents);
                }
            }
        }
        ValueDefinition::Gradient(gradient) => {
            match &gradient.shape {
                GradientShapeDefinition::Mesh { rows } => {
                    collect_value_definition_dependencies(rows, stack, dependents);
                }
                GradientShapeDefinition::Linear { start, end } => {
                    if let Some(start) = start {
                        collect_value_definition_dependencies(start, stack, dependents);
                    }
                    if let Some(end) = end {
                        collect_value_definition_dependencies(end, stack, dependents);
                    }
                }
                GradientShapeDefinition::Radial { start, end, radius } => {
                    collect_value_definition_dependencies(start, stack, dependents);
                    collect_value_definition_dependencies(end, stack, dependents);
                    collect_value_definition_dependencies(radius, stack, dependents);
                }
            }
            for element in &gradient.elements {
                if let GradientElement::Stop(stop) = element {
                    collect_value_definition_dependencies(&stop.color, stack, dependents);
                }
            }
        }
        ValueDefinition::Timeline(track) => {
            if let Some(playhead) = &track.playhead {
                collect_value_definition_dependencies(playhead, stack, dependents);
            } else {
                if let Some(property) = stack.resolve_symbol_as_erased_property("@frames") {
                    dependents.push(property);
                }
                if let Some(property) = stack.resolve_symbol_as_erased_property("@millis") {
                    dependents.push(property);
                }
            }
            if let Some(duration) = &track.duration {
                collect_value_definition_dependencies(duration, stack, dependents);
            }
            if let Some(starting_value) = &track.starting_value {
                collect_value_definition_dependencies(starting_value, stack, dependents);
            }
            for element in &track.elements {
                if let TimelineTrackElement::Keyframe(keyframe) = element {
                    collect_value_definition_dependencies(&keyframe.value, stack, dependents);
                }
            }
        }
        ValueDefinition::Transition(transition) => {
            if let Some(property) = stack.resolve_symbol_as_erased_property(TRANSITION_PHASE_SYMBOL)
            {
                dependents.push(property);
            }
            if let Some(property) =
                stack.resolve_symbol_as_erased_property(TRANSITION_PLAYHEAD_SYMBOL)
            {
                dependents.push(property);
            }
            if let Some(property) =
                stack.resolve_symbol_as_erased_property(TRANSITION_PLAYHEAD_MILLIS_SYMBOL)
            {
                dependents.push(property);
            }
            if let Some(property) =
                stack.resolve_symbol_as_erased_property(TRANSITION_GENERATION_SYMBOL)
            {
                dependents.push(property);
            }
            if let Some(property) =
                stack.resolve_symbol_as_erased_property(TRANSITION_TAKEOVER_SYMBOL)
            {
                dependents.push(property);
            }
            if let Some(starting_value) = &transition.starting_value {
                collect_value_definition_dependencies(starting_value, stack, dependents);
            }
            for track in [&transition.enter, &transition.exit].into_iter().flatten() {
                if let Some(playhead) = &track.playhead {
                    collect_value_definition_dependencies(playhead, stack, dependents);
                }
                if let Some(duration) = &track.duration {
                    collect_value_definition_dependencies(duration, stack, dependents);
                }
                if let Some(starting_value) = &track.starting_value {
                    collect_value_definition_dependencies(starting_value, stack, dependents);
                }
                for element in &track.elements {
                    if let TimelineTrackElement::Keyframe(keyframe) = element {
                        collect_value_definition_dependencies(&keyframe.value, stack, dependents);
                    }
                }
            }
        }
        ValueDefinition::LiteralValue(_)
        | ValueDefinition::EventBindingTarget(_)
        | ValueDefinition::Undefined => {}
    }
}

fn evaluate_literal_block_to_pax_value(
    block: &LiteralBlockDefinition,
    stack: &Rc<RuntimePropertiesStackFrame>,
) -> Option<PaxValue> {
    let mut values = Vec::new();
    for element in &block.elements {
        if let SettingElement::Setting(token, value_definition) = element {
            let value = evaluate_value_definition_to_pax_value(value_definition, stack)?;
            values.push((token.token_value.clone(), value));
        }
    }
    let object = PaxValue::Object(values);
    if let Some(name) = &block.explicit_type_pascal_identifier {
        if name.token_value == "Fill" || name.token_value == "Stroke" {
            return Some(PaxValue::Enum(Box::new((
                name.token_value.clone(),
                "__layer".into(),
                vec![object],
            ))));
        }
    }
    Some(object)
}

fn gradient_default_start() -> PaxValue {
    PaxValue::Vec(vec![
        PaxValue::Size(Size::Percent(Numeric::F64(0.0))),
        PaxValue::Size(Size::Percent(Numeric::F64(0.0))),
    ])
}

fn gradient_default_end() -> PaxValue {
    PaxValue::Vec(vec![
        PaxValue::Size(Size::Percent(Numeric::F64(100.0))),
        PaxValue::Size(Size::Percent(Numeric::F64(0.0))),
    ])
}

fn evaluate_gradient_to_pax_value(
    gradient: &GradientDefinition,
    stack: &Rc<RuntimePropertiesStackFrame>,
) -> Option<PaxValue> {
    if let GradientShapeDefinition::Mesh { rows } = &gradient.shape {
        // An invalid dynamic record must clear the field, rather than falling through
        // the generic property's default paint (which is an opaque solid).
        let mesh = evaluate_value_definition_to_pax_value(rows, stack)
            .and_then(|rows| pax_runtime_api::MeshGradient::try_coerce(PaxValue::Object(vec![("rows".into(), rows)])).ok())
            .unwrap_or_else(|| {
                static REPORTED: std::sync::Once = std::sync::Once::new();
                REPORTED.call_once(|| log::warn!("@gradient mesh rows must contain position/color anchor records; invalid value paints no field"));
                pax_runtime_api::MeshGradient::default()
            });
        return Some(pax_runtime_api::Paint::MeshGradient(mesh).to_pax_value());
    }
    let stops = gradient
        .elements
        .iter()
        .filter_map(|element| match element {
            GradientElement::Stop(stop) => {
                let color = evaluate_value_definition_to_pax_value(&stop.color, stack)?;
                Some(PaxValue::Enum(Box::new((
                    "GradientStop".to_string(),
                    "get".to_string(),
                    vec![color, PaxValue::Size(stop.position.clone())],
                ))))
            }
            GradientElement::Comment(_) => None,
        })
        .collect::<Vec<_>>();

    if stops.len() < 2 {
        log::warn!("@gradient requires at least two stops");
        return None;
    }

    let stops = PaxValue::Vec(stops);
    let (variant, args) = match &gradient.shape {
        GradientShapeDefinition::Mesh { .. } => unreachable!("mesh handled before stop evaluation"),
        GradientShapeDefinition::Linear { start, end } => {
            let start = start
                .as_ref()
                .and_then(|value| evaluate_value_definition_to_pax_value(value, stack))
                .unwrap_or_else(gradient_default_start);
            let end = end
                .as_ref()
                .and_then(|value| evaluate_value_definition_to_pax_value(value, stack))
                .unwrap_or_else(gradient_default_end);
            ("linearGradient", vec![start, end, stops])
        }
        GradientShapeDefinition::Radial { start, end, radius } => {
            let start = evaluate_value_definition_to_pax_value(start, stack)?;
            let end = evaluate_value_definition_to_pax_value(end, stack)?;
            let radius = evaluate_value_definition_to_pax_value(radius, stack)?;
            ("radialGradient", vec![start, end, stops, radius])
        }
    };

    Some(PaxValue::Enum(Box::new((
        "Paint".to_string(),
        variant.to_string(),
        args,
    ))))
}

fn resolve_literal_value(value: PaxValue) -> PaxValue {
    match value {
        PaxValue::Enum(contents) => {
            let (scope, name, args) = *contents;
            let resolved_args: Vec<_> = args.into_iter().map(resolve_literal_value).collect();
            if Functions::has_function(&scope, &name) {
                call_function(scope.clone(), name.clone(), resolved_args.clone()).unwrap_or_else(
                    |err| {
                        log::warn!(
                            "Failed to evaluate literal helper {}::{}: {}",
                            scope,
                            name,
                            err
                        );
                        PaxValue::Enum(Box::new((scope, name, resolved_args)))
                    },
                )
            } else {
                PaxValue::Enum(Box::new((scope, name, resolved_args)))
            }
        }
        PaxValue::Vec(values) => {
            PaxValue::Vec(values.into_iter().map(resolve_literal_value).collect())
        }
        PaxValue::Object(values) => PaxValue::Object(
            values
                .into_iter()
                .map(|(key, value)| (key, resolve_literal_value(value)))
                .collect(),
        ),
        PaxValue::Option(value) => PaxValue::Option(Box::new(value.map(resolve_literal_value))),
        PaxValue::Range(start, end) => PaxValue::Range(
            Box::new(resolve_literal_value(*start)),
            Box::new(resolve_literal_value(*end)),
        ),
        value => value,
    }
}

fn evaluate_value_definition_to_pax_value(
    value_definition: &ValueDefinition,
    stack: &Rc<RuntimePropertiesStackFrame>,
) -> Option<PaxValue> {
    match value_definition {
        ValueDefinition::LiteralValue(value) => Some(resolve_literal_value(value.clone())),
        ValueDefinition::List(values) => values
            .iter()
            .map(|value| evaluate_value_definition_to_pax_value(value, stack))
            .collect::<Option<Vec<_>>>()
            .map(PaxValue::Vec),
        ValueDefinition::Block(block) => evaluate_literal_block_to_pax_value(block, stack),
        ValueDefinition::Gradient(gradient) => evaluate_gradient_to_pax_value(gradient, stack),
        ValueDefinition::Expression(info) => info
            .expression
            .compute(stack.clone())
            .map_err(|error| {
                log::warn!(
                    "Failed to compute expression {}: {}",
                    info.expression,
                    error
                );
                error
            })
            .ok(),
        ValueDefinition::Identifier(identifier) | ValueDefinition::DoubleBinding(identifier) => {
            stack
                .resolve_symbol_as_variable(&identifier.name)
                .map(|variable| variable.get_as_pax_value())
        }
        ValueDefinition::Timeline(_) | ValueDefinition::Transition(_) => None,
        ValueDefinition::EventBindingTarget(_) | ValueDefinition::Undefined => None,
    }
}

fn evaluate_settings_condition_expression(
    condition: &ExpressionInfo,
    stack: &Rc<RuntimePropertiesStackFrame>,
) -> bool {
    match condition.expression.compute(stack.clone()) {
        Ok(value) => bool::try_coerce(value).unwrap_or_else(|err| {
            log::warn!(
                "Settings conditional `{}` did not evaluate to bool: {}",
                condition,
                err
            );
            false
        }),
        Err(err) => {
            log::warn!(
                "Failed to compute settings conditional `{}`: {}",
                condition,
                err
            );
            false
        }
    }
}

pub(crate) fn settings_condition_is_active(
    condition: &RuntimeSettingsCondition,
    stack: &Rc<RuntimePropertiesStackFrame>,
) -> bool {
    condition
        .negative
        .iter()
        .all(|expression| !evaluate_settings_condition_expression(expression, stack))
        && condition
            .positive
            .iter()
            .all(|expression| evaluate_settings_condition_expression(expression, stack))
}

pub(crate) fn collect_settings_condition_dependencies(
    condition: &RuntimeSettingsCondition,
    stack: &Rc<RuntimePropertiesStackFrame>,
    dependents: &mut Vec<UntypedProperty>,
) {
    for expression in condition.positive.iter().chain(condition.negative.iter()) {
        for dependency in &expression.dependencies {
            if let Some(property) = stack.resolve_symbol_as_erased_property(dependency) {
                dependents.push(property);
            }
        }
    }
}

pub fn apply_runtime_settings_condition<T>(
    name: &str,
    condition: Option<&RuntimeSettingsCondition>,
    stack: &Rc<RuntimePropertiesStackFrame>,
    previous_property: LocalProperty<T>,
    candidate_property: LocalProperty<T>,
) -> LocalProperty<T>
where
    T: PropertyValue,
{
    let Some(condition) = condition.cloned() else {
        return candidate_property;
    };

    let mut dependents = vec![previous_property.untyped(), candidate_property.untyped()];
    collect_settings_condition_dependencies(&condition, stack, &mut dependents);
    let cloned_stack = stack.clone();
    LocalProperty::computed_with_name(
        move || {
            if settings_condition_is_active(&condition, &cloned_stack) {
                candidate_property.get()
            } else {
                previous_property.get()
            }
        },
        &dependents,
        name,
    )
}

pub(crate) fn easing_curve_from_name(name: Option<&str>) -> EasingCurve {
    match name {
        Some("Linear") | None => EasingCurve::Linear,
        Some("Hold") => EasingCurve::Hold,
        Some("InQuad") => EasingCurve::InQuad,
        Some("OutQuad") => EasingCurve::OutQuad,
        Some("InOutQuad") => EasingCurve::InOutQuad,
        Some("InBack") => EasingCurve::InBack,
        Some("OutBack") => EasingCurve::OutBack,
        Some("InOutBack") => EasingCurve::InOutBack,
        Some(other) => {
            log::warn!("Unknown easing curve '{}', defaulting to Linear", other);
            EasingCurve::Linear
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TimelineClockUnit {
    Frames,
    Millis,
}

#[derive(Clone, Copy, Debug)]
struct TimelineScale {
    unit: TimelineClockUnit,
    total: f64,
}

fn duration_to_unit(duration: Duration, unit: TimelineClockUnit) -> f64 {
    match unit {
        TimelineClockUnit::Frames => duration.as_frames_f64(),
        TimelineClockUnit::Millis => duration.as_milliseconds_f64(),
    }
}

fn duration_unit(duration: Duration) -> TimelineClockUnit {
    if duration.is_frame_based() {
        TimelineClockUnit::Frames
    } else {
        TimelineClockUnit::Millis
    }
}

pub(crate) fn evaluate_timeline_duration(
    value_definition: &ValueDefinition,
    stack: &Rc<RuntimePropertiesStackFrame>,
) -> Option<Duration> {
    evaluate_value_definition_to_pax_value(value_definition, stack)
        .and_then(|value| Duration::try_coerce(value).ok())
}

fn timeline_duration(
    track: &TimelineTrackDefinition,
    stack: &Rc<RuntimePropertiesStackFrame>,
) -> Option<Duration> {
    track
        .duration
        .as_ref()
        .and_then(|duration| evaluate_timeline_duration(duration, stack))
}

fn timeline_scale(
    track: &TimelineTrackDefinition,
    stack: &Rc<RuntimePropertiesStackFrame>,
) -> TimelineScale {
    if let Some(duration) = timeline_duration(track, stack) {
        let unit = duration_unit(duration);
        return TimelineScale {
            unit,
            total: duration_to_unit(duration, unit).max(0.0),
        };
    }

    let mut max_frame: f64 = 0.0;
    let mut max_millis: f64 = 0.0;
    let mut uses_percent_markers = false;
    let mut uses_millis_markers = false;

    for keyframe in track.keyframes() {
        match keyframe.marker {
            TimelineMarker::Frame(frame) => max_frame = max_frame.max(frame as f64),
            TimelineMarker::Duration(duration) => {
                if duration.is_frame_based() {
                    max_frame = max_frame.max(duration.as_frames_f64());
                } else {
                    uses_millis_markers = true;
                    max_millis = max_millis.max(duration.as_milliseconds_f64());
                }
            }
            TimelineMarker::Percent(_) => uses_percent_markers = true,
        }
    }

    if uses_millis_markers {
        let total = if uses_percent_markers {
            max_millis.max(100.0)
        } else {
            max_millis
        };
        TimelineScale {
            unit: TimelineClockUnit::Millis,
            total,
        }
    } else {
        let total = if uses_percent_markers {
            max_frame.max(100.0)
        } else {
            max_frame
        };
        TimelineScale {
            unit: TimelineClockUnit::Frames,
            total,
        }
    }
}

fn timeline_marker_to_position(marker: &TimelineMarker, scale: TimelineScale) -> f64 {
    match marker {
        TimelineMarker::Frame(frame) => {
            duration_to_unit(Duration::Frames((*frame).into()), scale.unit)
        }
        TimelineMarker::Duration(duration) => duration_to_unit(*duration, scale.unit),
        TimelineMarker::Percent(percent) => scale.total * (*percent / 100.0),
    }
}

fn timeline_value_passes_coercion<T: CoercionRules>(value: &PaxValue) -> bool {
    T::try_coerce(resolve_literal_value(value.clone())).is_ok()
}

fn evaluate_valid_timeline_value(
    value_definition: &ValueDefinition,
    stack: &Rc<RuntimePropertiesStackFrame>,
    is_valid_value: fn(&PaxValue) -> bool,
) -> Option<PaxValue> {
    let value = evaluate_value_definition_to_pax_value(value_definition, stack)?;
    is_valid_value(&value).then_some(value)
}

fn loop_target_value(
    track: &TimelineTrackDefinition,
    first_keyframe: &ResolvedTimelineKeyframe,
    stack: &Rc<RuntimePropertiesStackFrame>,
    is_valid_value: fn(&PaxValue) -> bool,
) -> PaxValue {
    if first_keyframe.frame == 0.0 {
        first_keyframe.value.clone()
    } else {
        track
            .starting_value
            .as_ref()
            .and_then(|value| evaluate_valid_timeline_value(value, stack, is_valid_value))
            .unwrap_or_else(|| first_keyframe.value.clone())
    }
}

struct ResolvedTimelineKeyframe {
    frame: f64,
    source_order: usize,
    value: PaxValue,
    easing: Option<String>,
}

enum TimelineSample {
    Value {
        value: PaxValue,
        initial: bool,
    },
    Interpolated {
        current: PaxValue,
        next: PaxValue,
        easing: Option<String>,
        progress: f64,
        initial: bool,
    },
}

fn sample_timeline_playhead(
    track: &TimelineTrackDefinition,
    stack: &Rc<RuntimePropertiesStackFrame>,
    scale: TimelineScale,
) -> f64 {
    let raw_playhead = track
        .playhead
        .as_ref()
        .and_then(|playhead| evaluate_value_definition_to_pax_value(playhead, stack))
        .and_then(|value| timeline_playhead_value_to_position(value, scale.unit))
        .or_else(|| {
            let symbol = match scale.unit {
                TimelineClockUnit::Frames => "@frames",
                TimelineClockUnit::Millis => "@millis",
            };
            stack
                .resolve_symbol_as_variable(symbol)
                .and_then(|variable| {
                    Numeric::try_coerce(variable.get_as_pax_value())
                        .ok()
                        .map(|value| value.to_float())
                })
        })
        .unwrap_or_default();

    let repeat = track.repeat.unwrap_or(true);
    if !repeat {
        return raw_playhead.clamp(0.0, scale.total.max(0.0));
    }

    let cycle_len = match scale.unit {
        TimelineClockUnit::Frames => (scale.total + 1.0).max(1.0),
        TimelineClockUnit::Millis => scale.total.max(1.0),
    };
    raw_playhead.rem_euclid(cycle_len)
}

fn timeline_playhead_value_to_position(value: PaxValue, unit: TimelineClockUnit) -> Option<f64> {
    if let PaxValue::Duration(duration) = value {
        return Some(duration_to_unit(duration, unit));
    }
    Numeric::try_coerce(value)
        .ok()
        .map(|value| value.to_float())
}

fn resolve_timeline_sample(
    track: &TimelineTrackDefinition,
    stack: &Rc<RuntimePropertiesStackFrame>,
    is_valid_value: fn(&PaxValue) -> bool,
) -> Option<TimelineSample> {
    let scale = timeline_scale(track, stack);
    let repeat = track.repeat.unwrap_or(true);
    let sample_frame = sample_timeline_playhead(track, stack, scale);

    let mut resolved_keyframes: Vec<ResolvedTimelineKeyframe> = track
        .keyframes()
        .enumerate()
        .filter_map(|(source_order, keyframe): (usize, &TimelineKeyframe)| {
            let value = evaluate_valid_timeline_value(&keyframe.value, stack, is_valid_value)?;
            Some(ResolvedTimelineKeyframe {
                frame: timeline_marker_to_position(&keyframe.marker, scale),
                source_order,
                value,
                easing: keyframe
                    .easing
                    .as_ref()
                    .map(|token| token.token_value.clone()),
            })
        })
        .collect();

    resolved_keyframes.sort_unstable_by(|lhs, rhs| {
        lhs.frame
            .partial_cmp(&rhs.frame)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| lhs.source_order.cmp(&rhs.source_order))
    });

    let first_keyframe = resolved_keyframes.first()?;

    if sample_frame < first_keyframe.frame {
        return Some(TimelineSample::Value {
            value: track
                .starting_value
                .as_ref()
                .and_then(|value| evaluate_valid_timeline_value(value, stack, is_valid_value))
                .unwrap_or_else(|| first_keyframe.value.clone()),
            initial: true,
        });
    }

    for (segment_index, keyframes) in resolved_keyframes.windows(2).enumerate() {
        let current = &keyframes[0];
        let next = &keyframes[1];
        if sample_frame <= next.frame {
            if sample_frame <= current.frame {
                return Some(TimelineSample::Value {
                    value: current.value.clone(),
                    initial: segment_index == 0,
                });
            }
            let span = next.frame - current.frame;
            if span <= f64::EPSILON {
                return Some(TimelineSample::Value {
                    value: next.value.clone(),
                    initial: false,
                });
            }
            let progress = (sample_frame - current.frame) / span;
            return Some(TimelineSample::Interpolated {
                current: current.value.clone(),
                next: next.value.clone(),
                easing: current.easing.clone(),
                progress,
                initial: segment_index == 0,
            });
        }
    }

    let last_keyframe = resolved_keyframes.last()?;
    if sample_frame <= last_keyframe.frame || !repeat || scale.total <= last_keyframe.frame {
        return Some(TimelineSample::Value {
            value: last_keyframe.value.clone(),
            initial: resolved_keyframes.len() == 1 && sample_frame <= first_keyframe.frame,
        });
    }

    let loop_target = loop_target_value(track, first_keyframe, stack, is_valid_value);
    let span = scale.total - last_keyframe.frame;
    if span <= f64::EPSILON {
        return Some(TimelineSample::Value {
            value: loop_target,
            initial: false,
        });
    }
    let progress = (sample_frame - last_keyframe.frame) / span;
    Some(TimelineSample::Interpolated {
        current: last_keyframe.value.clone(),
        next: loop_target,
        easing: last_keyframe.easing.clone(),
        progress,
        initial: false,
    })
}

fn sample_timeline_track<T: CoercionRules + PropertyValue>(
    track: &TimelineTrackDefinition,
    stack: &Rc<RuntimePropertiesStackFrame>,
    initial_override: Option<&T>,
) -> Option<T> {
    match resolve_timeline_sample(track, stack, timeline_value_passes_coercion::<T>)? {
        TimelineSample::Value { value, initial } => {
            if initial {
                if let Some(value) = initial_override {
                    return Some(value.clone());
                }
            }
            T::try_coerce(resolve_literal_value(value)).ok()
        }
        TimelineSample::Interpolated {
            current,
            next,
            easing,
            progress,
            initial,
        } => {
            let current = if initial {
                initial_override.cloned()
            } else {
                None
            }
            .or_else(|| T::try_coerce(resolve_literal_value(current)).ok())?;
            let next = T::try_coerce(resolve_literal_value(next)).ok()?;
            let curve = easing_curve_from_name(easing.as_deref());
            Some(curve.interpolate(&current, &next, progress))
        }
    }
}

pub fn build_timeline_property<T: CoercionRules + PropertyValue>(
    name: &str,
    track: &TimelineTrackDefinition,
    stack: Rc<RuntimePropertiesStackFrame>,
) -> LocalProperty<T> {
    let mut dependents = Vec::new();
    if let Some(playhead) = &track.playhead {
        collect_value_definition_dependencies(playhead, &stack, &mut dependents);
    } else {
        if let Some(property) = stack.resolve_symbol_as_erased_property("@frames") {
            dependents.push(property);
        }
        if let Some(property) = stack.resolve_symbol_as_erased_property("@millis") {
            dependents.push(property);
        }
    }
    if let Some(duration) = &track.duration {
        collect_value_definition_dependencies(duration, &stack, &mut dependents);
    }
    if let Some(starting_value) = &track.starting_value {
        collect_value_definition_dependencies(starting_value, &stack, &mut dependents);
    }
    for element in &track.elements {
        if let TimelineTrackElement::Keyframe(keyframe) = element {
            collect_value_definition_dependencies(&keyframe.value, &stack, &mut dependents);
        }
    }

    let cloned_stack = stack.clone();
    let cloned_track = track.clone();
    LocalProperty::computed_with_name(
        move || sample_timeline_track(&cloned_track, &cloned_stack, None).unwrap_or_default(),
        &dependents,
        name,
    )
}

fn coerce_transition_starting_value<T: CoercionRules + PropertyValue>(
    transition: &TransitionDefinition,
    stack: &Rc<RuntimePropertiesStackFrame>,
) -> Option<T> {
    transition
        .starting_value
        .as_ref()
        .and_then(|value| evaluate_value_definition_to_pax_value(value, stack))
        .and_then(|value| T::try_coerce(value).ok())
}

fn sample_transition_track<T: CoercionRules + PropertyValue>(
    transition: &TransitionDefinition,
    track: Option<&TimelineTrackDefinition>,
    stack: &Rc<RuntimePropertiesStackFrame>,
    initial_override: Option<&T>,
) -> Option<T> {
    let mut track = track?.clone();
    if track.starting_value.is_none() {
        track.starting_value = transition.starting_value.clone();
    }
    align_transition_track_playhead_to_duration(&mut track, stack);
    sample_timeline_track(&track, stack, initial_override)
}

fn align_transition_track_playhead_to_duration(
    track: &mut TimelineTrackDefinition,
    stack: &Rc<RuntimePropertiesStackFrame>,
) {
    let Some(ValueDefinition::Identifier(identifier)) = track.playhead.as_deref() else {
        return;
    };
    if identifier.name != TRANSITION_PLAYHEAD_SYMBOL
        && identifier.name != TRANSITION_PLAYHEAD_MILLIS_SYMBOL
    {
        return;
    }

    let Some(duration) = timeline_duration(track, stack) else {
        return;
    };
    let playhead_symbol = if duration.is_frame_based() {
        TRANSITION_PLAYHEAD_SYMBOL
    } else {
        TRANSITION_PLAYHEAD_MILLIS_SYMBOL
    };
    if identifier.name != playhead_symbol {
        track.playhead = Some(Box::new(ValueDefinition::Identifier(PaxIdentifier::new(
            playhead_symbol,
        ))));
    }
}

fn sample_transition_property<T: CoercionRules + PropertyValue>(
    transition: &TransitionDefinition,
    stack: &Rc<RuntimePropertiesStackFrame>,
    initial_override: Option<&T>,
) -> Option<T> {
    let phase = stack
        .resolve_symbol_as_variable(TRANSITION_PHASE_SYMBOL)
        .and_then(|variable| Numeric::try_coerce(variable.get_as_pax_value()).ok())
        .map(|value| value.to_int() as u64)
        .unwrap_or_default();

    match phase {
        TRANSITION_PHASE_ENTER => sample_transition_track(
            transition,
            transition.enter.as_ref(),
            stack,
            initial_override,
        )
        .or_else(|| coerce_transition_starting_value(transition, stack)),
        TRANSITION_PHASE_EXIT => sample_transition_track(
            transition,
            transition.exit.as_ref(),
            stack,
            initial_override,
        )
        .or_else(|| {
            sample_transition_track(
                transition,
                transition.enter.as_ref(),
                stack,
                initial_override,
            )
        })
        .or_else(|| coerce_transition_starting_value(transition, stack)),
        _ => coerce_transition_starting_value(transition, stack),
    }
}

#[derive(Default)]
struct TransitionTakeoverState<T> {
    generation: u64,
    last_output: Option<T>,
    initial_override: Option<T>,
}

fn transition_generation(stack: &Rc<RuntimePropertiesStackFrame>) -> u64 {
    stack
        .resolve_symbol_as_variable(TRANSITION_GENERATION_SYMBOL)
        .and_then(|variable| Numeric::try_coerce(variable.get_as_pax_value()).ok())
        .map(|value| value.to_int() as u64)
        .unwrap_or_default()
}

fn transition_takeover(stack: &Rc<RuntimePropertiesStackFrame>) -> bool {
    stack
        .resolve_symbol_as_variable(TRANSITION_TAKEOVER_SYMBOL)
        .and_then(|variable| bool::try_coerce(variable.get_as_pax_value()).ok())
        .unwrap_or(false)
}

fn active_transition_track<'a>(
    transition: &'a TransitionDefinition,
    stack: &Rc<RuntimePropertiesStackFrame>,
) -> Option<&'a TimelineTrackDefinition> {
    let phase = stack
        .resolve_symbol_as_variable(TRANSITION_PHASE_SYMBOL)
        .and_then(|variable| Numeric::try_coerce(variable.get_as_pax_value()).ok())
        .map(|value| value.to_int() as u64)
        .unwrap_or_default();
    match phase {
        TRANSITION_PHASE_ENTER => transition.enter.as_ref(),
        TRANSITION_PHASE_EXIT => transition.exit.as_ref().or(transition.enter.as_ref()),
        _ => None,
    }
}

pub fn build_transition_property<T: CoercionRules + PropertyValue>(
    name: &str,
    transition: &TransitionDefinition,
    stack: Rc<RuntimePropertiesStackFrame>,
) -> LocalProperty<T> {
    let mut dependents = Vec::new();
    collect_value_definition_dependencies(
        &ValueDefinition::Transition(transition.clone()),
        &stack,
        &mut dependents,
    );

    let cloned_stack = stack.clone();
    let cloned_transition = transition.clone();
    let takeover_state = RefCell::new(TransitionTakeoverState::<T>::default());
    LocalProperty::computed_with_name(
        move || {
            let generation = transition_generation(&cloned_stack);
            let mut state = borrow_mut!(takeover_state);
            if generation != state.generation {
                let should_take_over = transition_takeover(&cloned_stack)
                    && active_transition_track(&cloned_transition, &cloned_stack)
                        .map(|track| track.interruption == InOutInterruption::Takeover)
                        .unwrap_or(false);
                state.initial_override = should_take_over
                    .then(|| state.last_output.clone())
                    .flatten();
                state.generation = generation;
            }
            let output = sample_transition_property(
                &cloned_transition,
                &cloned_stack,
                state.initial_override.as_ref(),
            )
            .unwrap_or_default();
            state.last_output = Some(output.clone());
            output
        },
        &dependents,
        name,
    )
}

/// Returns a stack frame with `@base` bound to the supplied previous-layer
/// property value.
pub fn stack_with_base<T>(
    stack: &Rc<RuntimePropertiesStackFrame>,
    base_property: LocalProperty<T>,
) -> Rc<RuntimePropertiesStackFrame>
where
    T: PropertyValue + ToPaxValue,
{
    stack.push(HashMap::from([(
        BASE_SYMBOL.to_string(),
        Variable::new_from_typed_property(base_property),
    )]))
}

/// Returns a stack frame with `@base` bound to an optional previous common
/// property value, exposing `T::default()` when the previous layer is `None`.
pub fn stack_with_optional_base<T>(
    stack: &Rc<RuntimePropertiesStackFrame>,
    base_property: LocalProperty<Option<T>>,
) -> Rc<RuntimePropertiesStackFrame>
where
    T: PropertyValue + ToPaxValue,
{
    stack_with_optional_base_or(stack, base_property, T::default())
}

fn stack_with_optional_base_or<T>(
    stack: &Rc<RuntimePropertiesStackFrame>,
    base_property: LocalProperty<Option<T>>,
    fallback: T,
) -> Rc<RuntimePropertiesStackFrame>
where
    T: PropertyValue + ToPaxValue,
{
    let dependency = base_property.untyped();
    let cloned_base = base_property.clone();
    let resolved_base = LocalProperty::computed_with_name(
        move || cloned_base.get().unwrap_or_else(|| fallback.clone()),
        &[dependency],
        BASE_SYMBOL,
    );
    stack_with_base(stack, resolved_base)
}

fn base_identifier_value() -> Box<ValueDefinition> {
    Box::new(ValueDefinition::Identifier(PaxIdentifier::new(BASE_SYMBOL)))
}

fn timeline_track_with_base_starting_value(
    track: &TimelineTrackDefinition,
) -> TimelineTrackDefinition {
    let mut track = track.clone();
    if track.starting_value.is_none() {
        track.starting_value = Some(base_identifier_value());
    }
    track
}

fn transition_with_base_starting_value(transition: &TransitionDefinition) -> TransitionDefinition {
    let mut transition = transition.clone();
    if transition.starting_value.is_none() {
        transition.starting_value = Some(base_identifier_value());
    }
    if let Some(track) = transition.enter.as_mut() {
        if track.starting_value.is_none() {
            track.starting_value = Some(base_identifier_value());
        }
    }
    if let Some(track) = transition.exit.as_mut() {
        if track.starting_value.is_none() {
            track.starting_value = Some(base_identifier_value());
        }
    }
    transition
}

/// Whether a generated property or literal field needs the preceding layer's scope.
#[doc(hidden)]
pub fn component_value_needs_base(value: &ValueDefinition) -> bool {
    // Explicit dependencies can differ from the expression in hand-built
    // manifests. Preserve both symbol resolution and dependency tracking.
    // Keep special symbols and unfamiliar forms on the full binding path.
    fn needs_scope(expr: &pax_language::interpreter::PaxExpression) -> bool {
        use pax_language::interpreter::{PaxAccessor, PaxExpression, PaxPrimary};
        match expr {
            PaxExpression::Primary(primary) => match primary.as_ref() {
                PaxPrimary::Literal(_) => false,
                PaxPrimary::Grouped(inner, _) => needs_scope(inner),
                PaxPrimary::Identifier(id, accessors) => {
                    id.name.contains('@')
                        || accessors.iter().any(|a| matches!(a, PaxAccessor::List(_)))
                }
                PaxPrimary::FunctionOrEnum(_, _, args) => args.iter().any(needs_scope),
                _ => true,
            },
            PaxExpression::Infix(op) => needs_scope(op.lhs()) || needs_scope(op.rhs()),
            PaxExpression::Ternary(op) => {
                needs_scope(op.condition())
                    || needs_scope(op.then_branch())
                    || needs_scope(op.else_branch())
            }
            _ => true,
        }
    }

    match value {
        ValueDefinition::LiteralValue(_) => false,
        ValueDefinition::Identifier(id) | ValueDefinition::DoubleBinding(id) => id.name.contains('@'),
        ValueDefinition::Expression(info) => {
            info.dependencies.iter().any(|name| name.contains('@')) || needs_scope(&info.expression)
        }
        ValueDefinition::Block(block) => block.elements.iter().any(|element| {
            matches!(element, SettingElement::Setting(_, field) if component_value_needs_base(field))
        }),
        // Timelines and transitions can implicitly start at @base.
        _ => true,
    }
}

/// Seed a generated property column and return the layers still to apply.
#[doc(hidden)]
pub fn initial_component_property<'a, T: CoercionRules + PropertyValue + ToPaxValue>(
    name: &str,
    entries: &'a [RuntimeResolvedPropertyEntry],
    stack: &Rc<RuntimePropertiesStackFrame>,
    rust_default: fn() -> T,
    build_block: fn(&LiteralBlockDefinition, Rc<RuntimePropertiesStackFrame>) -> LocalProperty<T>,
) -> (LocalProperty<T>, &'a [RuntimeResolvedPropertyEntry]) {
    if let Some((first, rest)) = entries.split_first() {
        if matches!(first.source, RuntimeSettingsSource::ComponentDefault) {
            // Component defaults have their own scope and cannot read @base.
            return (LocalProperty::default(), entries);
        }
        // Constructing one Rust default can allocate every property of the
        // component. An unconditional replacement supplies the next layer's
        // reactive base directly, even if that next layer is conditional.
        // Imported transition timing starts from the receiving property.
        // A transition in the value itself still needs the preceding layer.
        if first.condition.is_none() && !component_value_needs_base(&first.value) {
            let source = first.source_stack.as_ref().unwrap_or(stack);
            return (
                build_component_property(name, &first.value, source, source.clone(), build_block),
                rest,
            );
        }
    }
    // An empty patch column restores the Rust default after a settings removal.
    (LocalProperty::new(rust_default()), entries)
}

/// Binds a Rust `paxel!` expansion without retaining the surrounding component.
#[doc(hidden)]
pub fn bind_paxel<T: CoercionRules + PropertyValue>(
    name: &str,
    expression: pax_manifest::PaxExpression,
    inputs: impl IntoIterator<Item = (&'static str, Variable)>,
) -> LocalProperty<T> {
    let mut dependencies = Vec::new();
    let symbols = inputs
        .into_iter()
        .map(|(key, variable)| {
            dependencies.push(variable.get_untyped_property().clone());
            (key.to_owned(), variable)
        })
        .collect();
    computed_expression(
        name,
        expression,
        RuntimePropertiesStackFrame::new(symbols),
        &dependencies,
    )
}

fn computed_expression<T: CoercionRules + PropertyValue>(
    name: &str,
    expression: pax_manifest::PaxExpression,
    stack: Rc<RuntimePropertiesStackFrame>,
    dependencies: &[UntypedProperty],
) -> LocalProperty<T> {
    let property_name = name.to_owned();
    LocalProperty::computed_with_name(
        move || evaluate_property_expression(&property_name, &expression, &stack),
        dependencies,
        name,
    )
}

/// Builds a typed component property from a single value definition. Callers
/// that apply layered settings should bind `@base` before calling this helper.
pub fn build_component_property<T>(
    name: &str,
    value_definition: &ValueDefinition,
    stack: &Rc<RuntimePropertiesStackFrame>,
    timeline_stack: Rc<RuntimePropertiesStackFrame>,
    build_block: fn(&LiteralBlockDefinition, Rc<RuntimePropertiesStackFrame>) -> LocalProperty<T>,
) -> LocalProperty<T>
where
    T: CoercionRules + PropertyValue + ToPaxValue,
{
    if let Some(property) = try_typed_property_binding(name, value_definition, stack) {
        return property;
    }
    match value_definition {
        ValueDefinition::LiteralValue(lv) => {
            let value = T::try_coerce(resolve_literal_value(lv.clone())).unwrap_or_else(|err| {
                log::warn!(
                    "Failed to coerce new value for property {name}. Error: {:?}",
                    err
                );
                Default::default()
            });
            LocalProperty::new_with_name(value, name)
        }
        ValueDefinition::DoubleBinding(identifier) => {
            if let Some(untyped_property) =
                stack.resolve_symbol_as_erased_property(&identifier.name)
            {
                LocalProperty::new_from_untyped(untyped_property.clone())
            } else {
                log::warn!("Failed to resolve identifier: {}", &identifier.name);
                LocalProperty::new_with_name(Default::default(), name)
            }
        }
        ValueDefinition::Identifier(ident) => {
            if let Some(variable) = stack.resolve_symbol_as_variable(&ident.name) {
                let identifier_name = ident.name.clone();
                let property_name = name.to_string();
                let untyped = variable.get_untyped_property().clone();
                let cloned_variable = variable.clone();
                LocalProperty::computed_with_name(
                    move || {
                        let new_value = cloned_variable.get_as_pax_value();
                        T::try_coerce(new_value).unwrap_or_else(|err| {
                            log::warn!(
                                "Failed to coerce new value for property {property_name}. Error: {:?}",
                                err
                            );
                            Default::default()
                        })
                    },
                    &[untyped],
                    &identifier_name,
                )
            } else {
                log::warn!("Failed to resolve symbol {}", ident.name);
                LocalProperty::new_with_name(Default::default(), name)
            }
        }
        ValueDefinition::Expression(info) => {
            let dependents = expression_dependencies(info, stack);
            computed_expression(name, info.expression.clone(), stack.clone(), &dependents)
        }
        ValueDefinition::List(_) | ValueDefinition::Gradient(_) => {
            let mut dependents = Vec::new();
            collect_value_definition_dependencies(value_definition, stack, &mut dependents);
            let value_definition = value_definition.clone();
            let cloned_stack = stack.clone();
            let property_name = name.to_string();
            LocalProperty::computed_with_name(
                move || {
                    evaluate_value_definition_to_pax_value(&value_definition, &cloned_stack)
                        .and_then(|new_value| {
                            T::try_coerce(new_value)
                                .map_err(|err| {
                                    log::warn!(
                                        "Failed to coerce new value for property {property_name}. Error: {:?}",
                                        err
                                    );
                                    err
                                })
                                .ok()
                        })
                        .unwrap_or_default()
                },
                &dependents,
                name,
            )
        }
        ValueDefinition::Timeline(track) => {
            let track = timeline_track_with_base_starting_value(track);
            build_timeline_property(name, &track, timeline_stack)
        }
        ValueDefinition::Transition(transition) => {
            let transition = transition_with_base_starting_value(transition);
            build_transition_property(name, &transition, timeline_stack)
        }
        ValueDefinition::Block(block) if T::allows_singleton_stack() => {
            let mut dependencies = Vec::new();
            collect_value_definition_dependencies(value_definition, stack, &mut dependencies);
            let block = block.clone();
            let stack = stack.clone();
            let name = name.to_string();
            LocalProperty::computed_with_name(
                move || {
                    evaluate_literal_block_to_pax_value(&block, &stack)
                        .and_then(|value| {
                            T::try_coerce(value)
                                .map_err(|e| log::warn!("Layer object: {e}"))
                                .ok()
                        })
                        .unwrap_or_default()
                },
                &dependencies,
                &name,
            )
        }
        ValueDefinition::Block(block) => build_block(block, stack.clone()),
        _ => unreachable!("Invalid value definition for {name}"),
    }
}

/// Replaces a typed component property with the value produced from a single
/// value definition.
pub fn apply_component_property<T>(
    property: &mut impl pax_runtime_api::PropertyBinding<T>,
    name: &str,
    value_definition: &ValueDefinition,
    stack: &Rc<RuntimePropertiesStackFrame>,
    timeline_stack: Rc<RuntimePropertiesStackFrame>,
    build_block: fn(&LiteralBlockDefinition, Rc<RuntimePropertiesStackFrame>) -> LocalProperty<T>,
) where
    T: CoercionRules + PropertyValue + ToPaxValue,
{
    let resolved_property =
        build_component_property(name, value_definition, stack, timeline_stack, build_block);
    if matches!(value_definition, ValueDefinition::DoubleBinding(_)) {
        *property = pax_runtime_api::PropertyBinding::from_local(resolved_property);
    } else {
        property.local().replace_with(resolved_property);
    }
}

#[cfg(test)]
mod timeline_tests {
    use super::build_timeline_property;
    use super::build_transition_property;
    use super::evaluate_value_definition_to_pax_value;
    use super::BASE_SYMBOL;
    use crate::RuntimePropertiesStackFrame;
    use pax_language::parse_pax_expression;
    use pax_manifest::cartridge_generation::{
        TRANSITION_GENERATION_SYMBOL, TRANSITION_PHASE_ENTER, TRANSITION_PHASE_EXIT,
        TRANSITION_PHASE_SYMBOL, TRANSITION_PLAYHEAD_MILLIS_SYMBOL, TRANSITION_PLAYHEAD_SYMBOL,
        TRANSITION_TAKEOVER_SYMBOL,
    };
    use pax_manifest::{
        ExpressionInfo, GradientDefinition, GradientElement, GradientShapeDefinition,
        GradientStopDefinition, InOutInterruption, PaxIdentifier, TimelineKeyframe, TimelineMarker,
        TimelineTrackDefinition, TimelineTrackElement, Token, TransitionDefinition,
        ValueDefinition,
    };
    use pax_runtime_api::pax_value::CoercionRules;
    use pax_runtime_api::{
        Color, Duration, LocalProperty, Numeric, Paint, PaxValue, Size, Variable,
    };
    use std::collections::HashMap;
    use std::rc::Rc;
    use std::sync::Arc;

    fn build_stack_with_clocks(
        elapsed_frames: &LocalProperty<u64>,
        elapsed_millis: &LocalProperty<u64>,
    ) -> Rc<RuntimePropertiesStackFrame> {
        let scope: HashMap<String, Variable> = vec![
            (
                "@frames".to_string(),
                Variable::new_from_typed_property(elapsed_frames.clone()),
            ),
            (
                "@millis".to_string(),
                Variable::new_from_typed_property(elapsed_millis.clone()),
            ),
        ]
        .into_iter()
        .collect();
        RuntimePropertiesStackFrame::new(scope)
    }

    fn build_stack(elapsed_frames: &LocalProperty<u64>) -> Rc<RuntimePropertiesStackFrame> {
        let elapsed_millis = LocalProperty::new(0_u64);
        build_stack_with_clocks(elapsed_frames, &elapsed_millis)
    }

    fn expression(raw: &str) -> ValueDefinition {
        pax_runtime_api::pax_value::functions::Functions::register_all_functions();
        ValueDefinition::Expression(ExpressionInfo::new(parse_pax_expression(raw).unwrap()))
    }

    #[test]
    fn literal_enum_helpers_evaluate_before_coercion() {
        pax_runtime_api::pax_value::functions::register_function(
            "LiteralHelper".to_string(),
            "make_object".to_string(),
            Arc::new(|mut args| {
                Ok(PaxValue::Object(vec![(
                    "value".to_string(),
                    args.remove(0),
                )]))
            }),
        );
        let elapsed_frames = LocalProperty::new(0_u64);
        let stack = build_stack(&elapsed_frames);
        let literal = ValueDefinition::LiteralValue(PaxValue::Enum(Box::new((
            "LiteralHelper".to_string(),
            "make_object".to_string(),
            vec![PaxValue::Numeric(7.0.into())],
        ))));

        assert_eq!(
            evaluate_value_definition_to_pax_value(&literal, &stack),
            Some(PaxValue::Object(vec![(
                "value".to_string(),
                PaxValue::Numeric(7.0.into()),
            )]))
        );
    }

    #[test]
    fn gradient_values_evaluate_to_default_linear_fill() {
        let elapsed_frames = LocalProperty::new(0_u64);
        let stack = build_stack(&elapsed_frames);
        let gradient = ValueDefinition::Gradient(GradientDefinition {
            shape: GradientShapeDefinition::default(),
            elements: vec![
                GradientElement::Stop(GradientStopDefinition {
                    position: Size::Percent(Numeric::F64(0.0)),
                    color: ValueDefinition::LiteralValue(PaxValue::Color(Box::new(Color::RED))),
                }),
                GradientElement::Stop(GradientStopDefinition {
                    position: Size::Percent(Numeric::F64(100.0)),
                    color: ValueDefinition::LiteralValue(PaxValue::Color(Box::new(Color::BLUE))),
                }),
            ],
        });

        let value = evaluate_value_definition_to_pax_value(&gradient, &stack)
            .expect("gradient should evaluate");
        let fill = Paint::try_coerce(value).expect("gradient should coerce to Paint");
        let Paint::LinearGradient(linear) = fill else {
            panic!("expected linear gradient fill");
        };

        assert!((linear.start.0.expect_percent() - 0.0).abs() < 0.0001);
        assert!((linear.start.1.expect_percent() - 0.0).abs() < 0.0001);
        assert!((linear.end.0.expect_percent() - 1.0).abs() < 0.0001);
        assert!((linear.end.1.expect_percent() - 0.0).abs() < 0.0001);
        assert_eq!(linear.stops.len(), 2);
        assert_eq!(linear.stops[0].color, Color::RED);
        assert_eq!(linear.stops[1].color, Color::BLUE);
    }

    #[test]
    fn timeline_property_loops_over_declared_frame_range() {
        let elapsed_frames = LocalProperty::new(0_u64);
        let stack = build_stack(&elapsed_frames);
        let track = TimelineTrackDefinition {
            elements: vec![
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(0),
                    value: ValueDefinition::LiteralValue(PaxValue::Numeric(0.0.into())),
                    easing: Some(Token::new_without_location("Linear".to_string())),
                }),
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(100),
                    value: ValueDefinition::LiteralValue(PaxValue::Numeric(100.0.into())),
                    easing: None,
                }),
            ],
            playhead: None,
            duration: None,
            repeat: Some(true),
            starting_value: None,
            interruption: Default::default(),
            use_local_property_scope: false,
        };
        let property = build_timeline_property::<f64>("progress", &track, stack);

        assert_eq!(property.get(), 0.0);
        elapsed_frames.set(50);
        assert_eq!(property.get(), 50.0);
        elapsed_frames.set(100);
        assert_eq!(property.get(), 100.0);
        elapsed_frames.set(101);
        assert_eq!(property.get(), 0.0);
    }

    #[test]
    fn timeline_property_samples_millisecond_duration_from_elapsed_millis() {
        let elapsed_frames = LocalProperty::new(0_u64);
        let elapsed_millis = LocalProperty::new(0_u64);
        let stack = build_stack_with_clocks(&elapsed_frames, &elapsed_millis);
        let track = TimelineTrackDefinition {
            elements: vec![
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Percent(0.0),
                    value: ValueDefinition::LiteralValue(PaxValue::Numeric(0.0.into())),
                    easing: Some(Token::new_without_location("Linear".to_string())),
                }),
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Percent(100.0),
                    value: ValueDefinition::LiteralValue(PaxValue::Numeric(100.0.into())),
                    easing: None,
                }),
            ],
            playhead: None,
            duration: Some(Box::new(ValueDefinition::LiteralValue(PaxValue::Duration(
                pax_runtime_api::Duration::Milliseconds(1000.into()),
            )))),
            repeat: Some(false),
            starting_value: None,
            interruption: Default::default(),
            use_local_property_scope: false,
        };
        let property = build_timeline_property::<f64>("progress", &track, stack);

        assert_eq!(property.get(), 0.0);
        elapsed_frames.set(30);
        assert_eq!(property.get(), 0.0);
        elapsed_millis.set(500);
        assert_eq!(property.get(), 50.0);
        elapsed_millis.set(1000);
        assert_eq!(property.get(), 100.0);
    }

    #[test]
    fn timeline_property_holds_starting_value_before_first_keyframe() {
        let elapsed_frames = LocalProperty::new(0_u64);
        let stack = build_stack(&elapsed_frames);
        let track = TimelineTrackDefinition {
            elements: vec![
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(50),
                    value: ValueDefinition::LiteralValue(PaxValue::Numeric(10.0.into())),
                    easing: Some(Token::new_without_location("Linear".to_string())),
                }),
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(100),
                    value: ValueDefinition::LiteralValue(PaxValue::Numeric(0.0.into())),
                    easing: None,
                }),
            ],
            playhead: None,
            duration: None,
            repeat: Some(false),
            starting_value: Some(Box::new(ValueDefinition::LiteralValue(PaxValue::Numeric(
                5.0.into(),
            )))),
            interruption: Default::default(),
            use_local_property_scope: false,
        };
        let property = build_timeline_property::<f64>("progress", &track, stack);

        assert_eq!(property.get(), 5.0);
        elapsed_frames.set(25);
        assert_eq!(property.get(), 5.0);
        elapsed_frames.set(75);
        assert_eq!(property.get(), 5.0);
        elapsed_frames.set(100);
        assert_eq!(property.get(), 0.0);
    }

    #[test]
    fn timeline_property_interpolates_rotation_tracks() {
        let elapsed_frames = LocalProperty::new(0_u64);
        let stack = build_stack(&elapsed_frames);
        let track = TimelineTrackDefinition {
            elements: vec![
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(0),
                    value: ValueDefinition::LiteralValue(PaxValue::Rotation(
                        pax_runtime_api::Rotation::Degrees((-4.0).into()),
                    )),
                    easing: Some(Token::new_without_location("Linear".to_string())),
                }),
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(100),
                    value: ValueDefinition::LiteralValue(PaxValue::Rotation(
                        pax_runtime_api::Rotation::Degrees(8.0.into()),
                    )),
                    easing: None,
                }),
            ],
            playhead: None,
            duration: None,
            repeat: Some(true),
            starting_value: None,
            interruption: Default::default(),
            use_local_property_scope: false,
        };
        let property =
            build_timeline_property::<pax_runtime_api::Rotation>("rotate", &track, stack);

        assert!((property.get().get_as_degrees() - (-4.0)).abs() < 0.0001);
        elapsed_frames.set(50);
        assert!((property.get().get_as_degrees() - 2.0).abs() < 0.0001);
        elapsed_frames.set(100);
        assert!((property.get().get_as_degrees() - 8.0).abs() < 0.0001);
    }

    #[test]
    fn transition_rotation_tracks_can_arrive_at_base() {
        let phase = LocalProperty::new(TRANSITION_PHASE_ENTER);
        let playhead = LocalProperty::new(0.0_f64);
        let base = LocalProperty::new(pax_runtime_api::Rotation::Degrees(1.0.into()));
        let scope: HashMap<String, Variable> = vec![
            (
                TRANSITION_PHASE_SYMBOL.to_string(),
                Variable::new_from_typed_property(phase.clone()),
            ),
            (
                TRANSITION_PLAYHEAD_SYMBOL.to_string(),
                Variable::new_from_typed_property(playhead.clone()),
            ),
            (
                BASE_SYMBOL.to_string(),
                Variable::new_from_typed_property(base.clone()),
            ),
        ]
        .into_iter()
        .collect();
        let stack = RuntimePropertiesStackFrame::new(scope);
        let playhead_binding = Some(Box::new(ValueDefinition::Identifier(PaxIdentifier::new(
            TRANSITION_PLAYHEAD_SYMBOL,
        ))));
        let enter = TimelineTrackDefinition {
            elements: vec![
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(0),
                    value: expression("@base + 4deg"),
                    easing: Some(Token::new_without_location("Linear".to_string())),
                }),
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(10),
                    value: expression("@base"),
                    easing: None,
                }),
            ],
            playhead: playhead_binding,
            duration: None,
            repeat: Some(false),
            starting_value: None,
            interruption: Default::default(),
            use_local_property_scope: false,
        };
        let transition = TransitionDefinition {
            enter: Some(enter),
            ..Default::default()
        };
        let property =
            build_transition_property::<pax_runtime_api::Rotation>("rotate", &transition, stack);

        assert!((property.get().get_as_degrees() - 5.0).abs() < 0.0001);
        playhead.set(10.0);
        assert!((property.get().get_as_degrees() - 1.0).abs() < 0.0001);
    }

    #[test]
    fn timeline_property_samples_from_bound_playhead_property() {
        let elapsed_frames = LocalProperty::new(0_u64);
        let playhead = LocalProperty::new(0.0_f64);
        let scope: HashMap<String, Variable> = vec![
            (
                "@frames".to_string(),
                Variable::new_from_typed_property(elapsed_frames.clone()),
            ),
            (
                "phase".to_string(),
                Variable::new_from_typed_property(playhead.clone()),
            ),
        ]
        .into_iter()
        .collect();
        let stack = RuntimePropertiesStackFrame::new(scope);
        let track = TimelineTrackDefinition {
            elements: vec![
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(0),
                    value: ValueDefinition::LiteralValue(PaxValue::Numeric(0.0.into())),
                    easing: Some(Token::new_without_location("Linear".to_string())),
                }),
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(10),
                    value: ValueDefinition::LiteralValue(PaxValue::Numeric(10.0.into())),
                    easing: None,
                }),
            ],
            playhead: Some(Box::new(ValueDefinition::Identifier(
                pax_manifest::PaxIdentifier::new("self.phase"),
            ))),
            duration: None,
            repeat: Some(false),
            starting_value: None,
            interruption: Default::default(),
            use_local_property_scope: false,
        };
        let property = build_timeline_property::<f64>("progress", &track, stack);

        assert_eq!(property.get(), 0.0);
        playhead.set(2.5);
        assert!((property.get() - 2.5).abs() < 0.0001);
        playhead.set(10.0);
        assert!((property.get() - 10.0).abs() < 0.0001);
    }
    #[test]
    fn transition_property_switches_between_enter_and_exit_tracks() {
        let phase = LocalProperty::new(0_u64);
        let playhead = LocalProperty::new(0.0_f64);
        let scope: HashMap<String, Variable> = vec![
            (
                TRANSITION_PHASE_SYMBOL.to_string(),
                Variable::new_from_typed_property(phase.clone()),
            ),
            (
                TRANSITION_PLAYHEAD_SYMBOL.to_string(),
                Variable::new_from_typed_property(playhead.clone()),
            ),
        ]
        .into_iter()
        .collect();
        let stack = RuntimePropertiesStackFrame::new(scope);
        let playhead_binding = Some(Box::new(ValueDefinition::Identifier(PaxIdentifier::new(
            TRANSITION_PLAYHEAD_SYMBOL,
        ))));
        let enter = TimelineTrackDefinition {
            elements: vec![
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(0),
                    value: ValueDefinition::LiteralValue(PaxValue::Numeric(0.0.into())),
                    easing: Some(Token::new_without_location("Linear".to_string())),
                }),
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(10),
                    value: ValueDefinition::LiteralValue(PaxValue::Numeric(10.0.into())),
                    easing: None,
                }),
            ],
            playhead: playhead_binding.clone(),
            duration: None,
            repeat: Some(false),
            starting_value: None,
            interruption: Default::default(),
            use_local_property_scope: false,
        };
        let exit = TimelineTrackDefinition {
            elements: vec![
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(0),
                    value: ValueDefinition::LiteralValue(PaxValue::Numeric(10.0.into())),
                    easing: Some(Token::new_without_location("Linear".to_string())),
                }),
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(10),
                    value: ValueDefinition::LiteralValue(PaxValue::Numeric(0.0.into())),
                    easing: None,
                }),
            ],
            playhead: playhead_binding,
            duration: None,
            repeat: Some(false),
            starting_value: None,
            interruption: Default::default(),
            use_local_property_scope: false,
        };
        let transition = TransitionDefinition {
            enter: Some(enter),
            exit: Some(exit),
            starting_value: Some(Box::new(ValueDefinition::LiteralValue(PaxValue::Numeric(
                5.0.into(),
            )))),
        };
        let property = build_transition_property::<f64>("opacity", &transition, stack);

        assert_eq!(property.get(), 5.0);
        phase.set(TRANSITION_PHASE_ENTER);
        playhead.set(5.0);
        assert_eq!(property.get(), 5.0);
        phase.set(TRANSITION_PHASE_EXIT);
        assert_eq!(property.get(), 5.0);
        playhead.set(10.0);
        assert_eq!(property.get(), 0.0);
    }

    #[test]
    fn transition_property_takes_over_from_last_typed_sample_on_reversal() {
        let phase = LocalProperty::new(TRANSITION_PHASE_ENTER);
        let playhead = LocalProperty::new(0.0_f64);
        let generation = LocalProperty::new(1_u64);
        let takeover = LocalProperty::new(false);
        let stack = RuntimePropertiesStackFrame::new(HashMap::from([
            (
                TRANSITION_PHASE_SYMBOL.to_string(),
                Variable::new_from_typed_property(phase.clone()),
            ),
            (
                TRANSITION_PLAYHEAD_SYMBOL.to_string(),
                Variable::new_from_typed_property(playhead.clone()),
            ),
            (
                TRANSITION_GENERATION_SYMBOL.to_string(),
                Variable::new_from_typed_property(generation.clone()),
            ),
            (
                TRANSITION_TAKEOVER_SYMBOL.to_string(),
                Variable::new_from_typed_property(takeover.clone()),
            ),
        ]));
        let track = |start: f64, end: f64, interruption| TimelineTrackDefinition {
            elements: vec![
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(0),
                    value: ValueDefinition::LiteralValue(PaxValue::Numeric(start.into())),
                    easing: Some(Token::new_without_location("Linear".to_string())),
                }),
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(10),
                    value: ValueDefinition::LiteralValue(PaxValue::Numeric(end.into())),
                    easing: None,
                }),
            ],
            playhead: Some(Box::new(ValueDefinition::Identifier(PaxIdentifier::new(
                TRANSITION_PLAYHEAD_SYMBOL,
            )))),
            duration: None,
            repeat: Some(false),
            starting_value: None,
            interruption,
            use_local_property_scope: false,
        };
        let transition = TransitionDefinition {
            enter: Some(track(0.0, 10.0, InOutInterruption::Takeover)),
            exit: Some(track(10.0, 0.0, InOutInterruption::Takeover)),
            starting_value: None,
        };
        let property = build_transition_property::<f64>("x", &transition, stack);

        assert_eq!(property.get(), 0.0);
        playhead.set(4.0);
        assert_eq!(property.get(), 4.0);

        playhead.set(0.0);
        takeover.set(true);
        generation.set(2);
        phase.set(TRANSITION_PHASE_EXIT);
        assert_eq!(property.get(), 4.0);
        playhead.set(5.0);
        assert_eq!(property.get(), 2.0);

        playhead.set(0.0);
        generation.set(3);
        phase.set(TRANSITION_PHASE_ENTER);
        assert_eq!(property.get(), 2.0);
        playhead.set(5.0);
        assert_eq!(property.get(), 6.0);
    }

    #[test]
    fn transition_property_restart_uses_authored_destination_start() {
        let phase = LocalProperty::new(TRANSITION_PHASE_ENTER);
        let playhead = LocalProperty::new(5.0_f64);
        let generation = LocalProperty::new(1_u64);
        let takeover = LocalProperty::new(false);
        let stack = RuntimePropertiesStackFrame::new(HashMap::from([
            (
                TRANSITION_PHASE_SYMBOL.to_string(),
                Variable::new_from_typed_property(phase.clone()),
            ),
            (
                TRANSITION_PLAYHEAD_SYMBOL.to_string(),
                Variable::new_from_typed_property(playhead.clone()),
            ),
            (
                TRANSITION_GENERATION_SYMBOL.to_string(),
                Variable::new_from_typed_property(generation.clone()),
            ),
            (
                TRANSITION_TAKEOVER_SYMBOL.to_string(),
                Variable::new_from_typed_property(takeover.clone()),
            ),
        ]));
        let track = |start: f64, end: f64, interruption| TimelineTrackDefinition {
            elements: vec![
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(0),
                    value: ValueDefinition::LiteralValue(PaxValue::Numeric(start.into())),
                    easing: Some(Token::new_without_location("Linear".to_string())),
                }),
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(10),
                    value: ValueDefinition::LiteralValue(PaxValue::Numeric(end.into())),
                    easing: None,
                }),
            ],
            playhead: Some(Box::new(ValueDefinition::Identifier(PaxIdentifier::new(
                TRANSITION_PLAYHEAD_SYMBOL,
            )))),
            duration: None,
            repeat: Some(false),
            starting_value: None,
            interruption,
            use_local_property_scope: false,
        };
        let transition = TransitionDefinition {
            enter: Some(track(0.0, 10.0, InOutInterruption::Takeover)),
            exit: Some(track(10.0, 0.0, InOutInterruption::Restart)),
            starting_value: None,
        };
        let property = build_transition_property::<f64>("x", &transition, stack);
        assert_eq!(property.get(), 5.0);

        playhead.set(0.0);
        takeover.set(true);
        generation.set(2);
        phase.set(TRANSITION_PHASE_EXIT);
        assert_eq!(property.get(), 10.0);
    }

    #[test]
    fn transition_property_uses_millisecond_playhead_for_dynamic_millisecond_duration() {
        let phase = LocalProperty::new(TRANSITION_PHASE_ENTER);
        let frame_playhead = LocalProperty::new(0.0_f64);
        let millis_playhead = LocalProperty::new(0.0_f64);
        let duration = LocalProperty::new(Duration::Milliseconds(1000.into()));
        let scope: HashMap<String, Variable> = vec![
            (
                TRANSITION_PHASE_SYMBOL.to_string(),
                Variable::new_from_typed_property(phase),
            ),
            (
                TRANSITION_PLAYHEAD_SYMBOL.to_string(),
                Variable::new_from_typed_property(frame_playhead.clone()),
            ),
            (
                TRANSITION_PLAYHEAD_MILLIS_SYMBOL.to_string(),
                Variable::new_from_typed_property(millis_playhead.clone()),
            ),
            (
                "duration".to_string(),
                Variable::new_from_typed_property(duration),
            ),
        ]
        .into_iter()
        .collect();
        let stack = RuntimePropertiesStackFrame::new(scope);
        let enter = TimelineTrackDefinition {
            elements: vec![
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Percent(0.0),
                    value: ValueDefinition::LiteralValue(PaxValue::Numeric(0.0.into())),
                    easing: Some(Token::new_without_location("Linear".to_string())),
                }),
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Percent(100.0),
                    value: ValueDefinition::LiteralValue(PaxValue::Numeric(1.0.into())),
                    easing: None,
                }),
            ],
            playhead: Some(Box::new(ValueDefinition::Identifier(PaxIdentifier::new(
                TRANSITION_PLAYHEAD_SYMBOL,
            )))),
            duration: Some(Box::new(ValueDefinition::Identifier(PaxIdentifier::new(
                "self.duration",
            )))),
            repeat: Some(false),
            starting_value: None,
            interruption: Default::default(),
            use_local_property_scope: false,
        };
        let transition = TransitionDefinition {
            enter: Some(enter),
            exit: None,
            starting_value: Some(Box::new(ValueDefinition::LiteralValue(PaxValue::Numeric(
                1.0.into(),
            )))),
        };
        let property = build_transition_property::<f64>("opacity", &transition, stack);

        frame_playhead.set(500.0);
        assert_eq!(property.get(), 0.0);
        millis_playhead.set(500.0);
        assert_eq!(property.get(), 0.5);
        millis_playhead.set(1000.0);
        assert_eq!(property.get(), 1.0);
    }

    #[test]
    fn timeline_property_skips_keyframes_that_fail_typed_coercion() {
        let elapsed_frames = LocalProperty::new(0_u64);
        let stack = build_stack(&elapsed_frames);
        let track = TimelineTrackDefinition {
            elements: vec![
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(0),
                    value: ValueDefinition::LiteralValue(PaxValue::Numeric(0.0.into())),
                    easing: Some(Token::new_without_location("Linear".to_string())),
                }),
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(50),
                    value: ValueDefinition::LiteralValue(PaxValue::String("bad".to_string())),
                    easing: Some(Token::new_without_location("Linear".to_string())),
                }),
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(100),
                    value: ValueDefinition::LiteralValue(PaxValue::Numeric(100.0.into())),
                    easing: None,
                }),
            ],
            playhead: None,
            duration: None,
            repeat: Some(false),
            starting_value: None,
            interruption: Default::default(),
            use_local_property_scope: false,
        };
        let property = build_timeline_property::<f64>("progress", &track, stack);

        elapsed_frames.set(75);
        assert!((property.get() - 75.0).abs() < 0.0001);
    }
}

#[cfg(test)]
mod base_symbol_tests {
    use super::{
        append_setting_elements, build_component_property, coerce_axis_component,
        create_new_common_properties, create_new_common_properties_from_columns,
        property_columns_from_defined_properties, stack_with_base, RuntimePropertiesStackFrame,
        RuntimeResolvedPropertyColumns, RuntimeResolvedPropertyEntry, RuntimeSettingsCondition,
        RuntimeSettingsSource,
    };
    use pax_language::parse_pax_expression;
    use pax_manifest::cartridge_generation::{
        TRANSITION_PHASE_ENTER, TRANSITION_PHASE_SYMBOL, TRANSITION_PLAYHEAD_SYMBOL,
    };
    use pax_manifest::{
        ExpressionInfo, PaxIdentifier, SettingElement, TimelineKeyframe, TimelineMarker,
        TimelineTrackDefinition, TimelineTrackElement, Token, TransitionDefinition,
        ValueDefinition,
    };
    use pax_runtime_api::{Duration, LocalProperty, Numeric, Opacity, PaxValue, Size, Variable};
    use std::collections::{BTreeMap, HashMap};
    use std::rc::Rc;

    fn expression(raw: &str) -> ValueDefinition {
        pax_runtime_api::pax_value::functions::Functions::register_all_functions();
        ValueDefinition::Expression(ExpressionInfo::new(parse_pax_expression(raw).unwrap()))
    }

    fn size_literal(px: f64) -> ValueDefinition {
        ValueDefinition::LiteralValue(PaxValue::Size(Size::Pixels(Numeric::F64(px))))
    }

    fn percent_literal(percent: f64) -> ValueDefinition {
        ValueDefinition::LiteralValue(PaxValue::Size(Size::Percent(Numeric::F64(percent))))
    }

    fn size_pair_literal(x: f64, y: f64) -> ValueDefinition {
        ValueDefinition::LiteralValue(PaxValue::Vec(vec![
            PaxValue::Size(Size::Percent(Numeric::F64(x))),
            PaxValue::Size(Size::Percent(Numeric::F64(y))),
        ]))
    }

    fn assert_percent(size: Option<Size>, expected: f64) {
        let actual = size.expect("expected common property to be set");
        assert!((actual.expect_percent() - (expected / 100.0)).abs() < 0.0001);
    }

    fn entry(value: ValueDefinition) -> RuntimeResolvedPropertyEntry {
        super::runtime_property_entry(
            RuntimeSettingsSource::Inline,
            None,
            None,
            None,
            value,
            None,
            None,
        )
    }

    fn conditional_entry(value: ValueDefinition, condition: &str) -> RuntimeResolvedPropertyEntry {
        let mut result = entry(value);
        Rc::make_mut(&mut result.definition).condition = Some(RuntimeSettingsCondition {
            positive: vec![ExpressionInfo::new(
                parse_pax_expression(condition).unwrap(),
            )],
            negative: Vec::new(),
        });
        result
    }

    fn columns_for(
        name: &str,
        entries: Vec<RuntimeResolvedPropertyEntry>,
    ) -> RuntimeResolvedPropertyColumns {
        BTreeMap::from([(name.to_string(), entries)])
    }

    fn empty_stack() -> Rc<RuntimePropertiesStackFrame> {
        RuntimePropertiesStackFrame::new(HashMap::new())
    }

    #[test]
    fn pax995_dynamic_index_invalidates_component_property() {
        let items = LocalProperty::new(vec![vec![10_i64, 20_i64], vec![30, 40]]);
        let indices = LocalProperty::new(vec![0_i64, 1]);
        let index = LocalProperty::new(0_i64);
        let column = LocalProperty::new(0_i64);
        let stack = RuntimePropertiesStackFrame::new(HashMap::from([
            (
                "items".into(),
                Variable::new_from_typed_property(items.clone()),
            ),
            (
                "indices".into(),
                Variable::new_from_typed_property(indices.clone()),
            ),
            (
                "index".into(),
                Variable::new_from_typed_property(index.clone()),
            ),
            (
                "column".into(),
                Variable::new_from_typed_property(column.clone()),
            ),
        ]));
        let selected: LocalProperty<i64> = build_component_property(
            "selected",
            &expression("items[indices[index]][column + 0]"),
            &stack,
            stack.clone(),
            |_, _| unreachable!(),
        );
        assert_eq!(selected.get(), 10);
        index.set(1);
        assert_eq!(selected.get(), 30);
        column.set(1);
        assert_eq!(selected.get(), 40);
        indices.set(vec![1, 0]);
        assert_eq!(selected.get(), 20);
        items.set(vec![vec![50, 60], vec![70, 80]]);
        assert_eq!(selected.get(), 60);
    }

    #[test]
    fn recursive_appearance_list_and_typed_paxel_objects_remain_reactive() {
        use pax_manifest::{LiteralBlockDefinition, SettingElement};
        use pax_runtime_api::{Color, Fill, Paint};
        let accent = LocalProperty::new(Color::RED);
        let stack = RuntimePropertiesStackFrame::new(HashMap::from([(
            "accent".into(),
            Variable::new_from_typed_property(accent.clone()),
        )]));
        let block = ValueDefinition::Block(LiteralBlockDefinition {
            explicit_type_pascal_identifier: Some(Token::new_without_location("Fill".into())),
            elements: vec![SettingElement::Setting(
                Token::new_without_location("paint".into()),
                expression("accent"),
            )],
        });
        let value =
            ValueDefinition::List(vec![block, expression("Fill {paint: BLUE, opacity: 50%}")]);
        let layers: LocalProperty<Vec<Fill>> =
            build_component_property("fill", &value, &stack, stack.clone(), |_, _| unreachable!());
        assert_eq!(layers.get()[0].paint.get(), Paint::Solid(Color::RED));
        assert_eq!(layers.get()[1].opacity.get().to_float_0_1(), 0.5);
        accent.set(Color::GREEN);
        assert_eq!(layers.get()[0].paint.get(), Paint::Solid(Color::GREEN));
        let mismatch: LocalProperty<Vec<Fill>> = build_component_property(
            "fill",
            &expression("[RED, Stroke {paint: BLUE}]"),
            &stack,
            stack.clone(),
            |_, _| unreachable!(),
        );
        assert!(
            mismatch.get().is_empty(),
            "an invalid list must not install a valid prefix"
        );
    }

    #[test]
    fn mesh_nested_bindings_and_whole_rows_invalidate_paint() {
        use pax_manifest::{
            GradientDefinition, GradientShapeDefinition, LiteralBlockDefinition, SettingElement,
        };
        use pax_runtime_api::{Color, MeshPoint, Paint};
        let x = LocalProperty::new(Size::Percent(35.into()));
        let accent = LocalProperty::new(Color::CYAN);
        let rows = LocalProperty::new(vec![
            vec![
                MeshPoint {
                    position: (Size::default(), Size::default()),
                    color: Color::RED
                };
                2
            ];
            2
        ]);
        let stack = RuntimePropertiesStackFrame::new(HashMap::from([
            ("x".into(), Variable::new_from_typed_property(x.clone())),
            (
                "accent".into(),
                Variable::new_from_typed_property(accent.clone()),
            ),
            (
                "rows".into(),
                Variable::new_from_typed_property(rows.clone()),
            ),
        ]));
        let anchor = ValueDefinition::Block(LiteralBlockDefinition {
            explicit_type_pascal_identifier: None,
            elements: vec![
                SettingElement::Setting(
                    Token::new_without_location("position".into()),
                    ValueDefinition::List(vec![expression("x"), percent_literal(100.0)]),
                ),
                SettingElement::Setting(
                    Token::new_without_location("color".into()),
                    expression("accent"),
                ),
            ],
        });
        let mesh = |rows| {
            ValueDefinition::Gradient(GradientDefinition {
                shape: GradientShapeDefinition::Mesh {
                    rows: Box::new(rows),
                },
                elements: vec![],
            })
        };
        let nested: LocalProperty<Paint> = build_component_property(
            "paint",
            &mesh(ValueDefinition::List(vec![
                ValueDefinition::List(vec![
                    anchor
                        .clone(
                        );
                    2
                ]);
                2
            ])),
            &stack,
            stack.clone(),
            |_, _| unreachable!(),
        );
        let bound: LocalProperty<Paint> = build_component_property(
            "paint",
            &mesh(expression("rows")),
            &stack,
            stack.clone(),
            |_, _| unreachable!(),
        );
        let point = |paint: Paint| {
            let Paint::MeshGradient(mesh) = paint else {
                panic!("expected mesh")
            };
            mesh.rows[0][0].clone()
        };
        assert_eq!(point(nested.get()).position.0, x.get());
        x.set(Size::Combined(10.into(), 60.into()));
        accent.set(Color::YELLOW);
        assert_eq!(point(nested.get()).position.0, x.get());
        assert_eq!(point(nested.get()).color, Color::YELLOW);
        assert_eq!(point(bound.get()).color, Color::RED);
        rows.set(vec![vec![point(nested.get()); 3]; 2]);
        assert_eq!(point(bound.get()), point(nested.get()));
        let Paint::MeshGradient(mesh) = bound.get() else {
            unreachable!()
        };
        assert_eq!(mesh.rows[0].len(), 3);
        rows.set(vec![]);
        let malformed: LocalProperty<Paint> = build_component_property(
            "paint",
            &ValueDefinition::Gradient(GradientDefinition {
                shape: GradientShapeDefinition::Mesh {
                    rows: Box::new(expression("42")),
                },
                elements: vec![],
            }),
            &stack,
            stack.clone(),
            |_, _| unreachable!(),
        );
        assert!(matches!(malformed.get(), Paint::MeshGradient(ref value) if value.rows.is_empty()));
        let Paint::MeshGradient(mesh) = bound.get() else {
            unreachable!()
        };
        assert!(
            mesh.validate().is_err(),
            "invalid updates must replace stale valid paint"
        );
    }

    #[test]
    fn base_symbol_resolves_previous_component_property_layer() {
        let base_property = LocalProperty::new(10.0_f64);
        let stack = stack_with_base(&empty_stack(), base_property);

        let property: LocalProperty<f64> = build_component_property(
            "opacity",
            &expression("@base + 0.25"),
            &stack,
            stack.clone(),
            |_, _| unreachable!("literal blocks are not used by this test"),
        );

        assert!((property.get() - 10.25).abs() < 0.0001);
    }

    #[cfg(feature = "3d")]
    #[test]
    fn spatial_common_properties_bind_layers_and_reactive_expressions() {
        let angle = LocalProperty::new(pax_runtime_api::Rotation::Degrees(25.into()));
        let stack = RuntimePropertiesStackFrame::new(HashMap::from([(
            "angle".to_string(),
            Variable::new_from_typed_property(angle.clone()),
        )]));
        let mut columns = columns_for("rotate_x", vec![entry(expression("angle"))]);
        columns.extend(columns_for(
            "rotate_y",
            vec![entry(expression("@base + 40deg"))],
        ));
        columns.extend(columns_for(
            "z",
            vec![entry(size_literal(12.0)), entry(expression("@base + 8px"))],
        ));
        let common = create_new_common_properties_from_columns(&columns, &stack);
        let cp = common.borrow();
        assert!((cp.rotate_x.get().unwrap().get_as_radians() - 25_f64.to_radians()).abs() < 1e-9);
        assert!((cp.rotate_y.get().unwrap().get_as_radians() - 40_f64.to_radians()).abs() < 1e-9);
        assert_eq!(cp.z.get().unwrap().0.to_float(), 20.0);
        angle.set(pax_runtime_api::Rotation::Degrees(60.into()));
        assert!((cp.rotate_x.get().unwrap().get_as_radians() - 60_f64.to_radians()).abs() < 1e-9);
    }

    #[test]
    fn base_symbol_resolves_previous_common_property_layer() {
        let stack = empty_stack();
        let columns = columns_for(
            "x",
            vec![entry(size_literal(10.0)), entry(expression("@base + 5px"))],
        );

        let common = create_new_common_properties_from_columns(&columns, &stack);
        let x = common.borrow().x.get().unwrap();

        assert!((x.get_pixels(100.0) - 15.0).abs() < 0.0001);
    }

    #[test]
    fn independent_common_expression_does_not_retain_a_fallback_graph() {
        use pax_runtime_api::properties::property_table_total_properties_count as count;
        let offset = LocalProperty::new(Size::Pixels(10.into()));
        let stack = RuntimePropertiesStackFrame::new(HashMap::from([(
            "offset".to_string(),
            Variable::new_from_typed_property(offset.clone()),
        )]));
        let columns = columns_for("x", vec![entry(expression("offset + 5px"))]);
        let before = count();
        let x = super::resolve_property::<Size>("x", &columns, &stack);
        assert_eq!(
            count(),
            before + 1,
            "only the expression should be retained"
        );
        assert_eq!(x.get().unwrap().get_pixels(100.), 15.);
        offset.set(Size::Pixels(20.into()));
        assert_eq!(x.get().unwrap().get_pixels(100.), 25.);
    }

    #[test]
    fn base_symbol_tracks_reactive_previous_layers() {
        let offset = LocalProperty::new(Size::Pixels(Numeric::F64(10.0)));
        let stack = RuntimePropertiesStackFrame::new(HashMap::from([(
            "offset".to_string(),
            Variable::new_from_typed_property(offset.clone()),
        )]));
        let columns = columns_for(
            "x",
            vec![
                entry(expression("offset")),
                entry(expression("@base + 5px")),
            ],
        );

        let common = create_new_common_properties_from_columns(&columns, &stack);
        assert!((common.borrow().x.get().unwrap().get_pixels(100.0) - 15.0).abs() < 0.0001);

        offset.set(Size::Pixels(Numeric::F64(20.0)));
        assert!((common.borrow().x.get().unwrap().get_pixels(100.0) - 25.0).abs() < 0.0001);
    }

    #[test]
    fn imported_settings_use_the_provider_scope_reactively() {
        let is_dark = LocalProperty::new(false);
        let provider_stack = RuntimePropertiesStackFrame::new(HashMap::from([(
            "is_dark".to_string(),
            Variable::new_from_typed_property(is_dark.clone()),
        )]));
        let imported_entry = RuntimeResolvedPropertyEntry {
            transition: None,
            source: RuntimeSettingsSource::ImportedLayer {
                provider_id: crate::ExpandedNodeIdentifier(1),
                provider_type_id: pax_manifest::TypeId::build_singleton(
                    "example::Theme",
                    Some("Theme"),
                ),
            },
            source_stack: Some(provider_stack),
            ..entry(expression("self.is_dark ? 50px : 10px"))
        };
        let columns = columns_for("width", vec![imported_entry]);

        let common = create_new_common_properties_from_columns(&columns, &empty_stack());
        assert!((common.borrow().width.get().unwrap().get_pixels(100.0) - 10.0).abs() < 0.0001);

        is_dark.set(true);
        assert!((common.borrow().width.get().unwrap().get_pixels(100.0) - 50.0).abs() < 0.0001);
    }

    #[test]
    fn imported_settings_conditions_use_the_provider_scope_reactively() {
        let is_dark = LocalProperty::new(false);
        let provider_stack = RuntimePropertiesStackFrame::new(HashMap::from([(
            "is_dark".to_string(),
            Variable::new_from_typed_property(is_dark.clone()),
        )]));
        let imported_entry = RuntimeResolvedPropertyEntry {
            transition: None,
            source: RuntimeSettingsSource::ImportedLayer {
                provider_id: crate::ExpandedNodeIdentifier(1),
                provider_type_id: pax_manifest::TypeId::build_singleton(
                    "example::Theme",
                    Some("Theme"),
                ),
            },
            source_stack: Some(provider_stack),
            ..conditional_entry(size_literal(50.0), "self.is_dark")
        };
        let columns = columns_for("width", vec![entry(size_literal(10.0)), imported_entry]);

        let common = create_new_common_properties_from_columns(&columns, &empty_stack());
        assert!((common.borrow().width.get().unwrap().get_pixels(100.0) - 10.0).abs() < 0.0001);

        is_dark.set(true);
        assert!((common.borrow().width.get().unwrap().get_pixels(100.0) - 50.0).abs() < 0.0001);
    }

    #[test]
    fn settings_condition_preserves_previous_layer_until_active() {
        let landscape = LocalProperty::new(false);
        let stack = RuntimePropertiesStackFrame::new(HashMap::from([(
            "@landscape".to_string(),
            Variable::new_from_typed_property(landscape.clone()),
        )]));
        let columns = columns_for(
            "width",
            vec![
                entry(size_literal(100.0)),
                conditional_entry(size_literal(50.0), "@landscape"),
            ],
        );

        let common = create_new_common_properties_from_columns(&columns, &stack);
        assert!((common.borrow().width.get().unwrap().get_pixels(100.0) - 100.0).abs() < 0.0001);

        landscape.set(true);
        assert!((common.borrow().width.get().unwrap().get_pixels(100.0) - 50.0).abs() < 0.0001);
    }

    #[test]
    fn base_symbol_supplies_timeline_starting_values() {
        let elapsed_frames = LocalProperty::new(0_u64);
        let stack = RuntimePropertiesStackFrame::new(HashMap::from([(
            "@frames".to_string(),
            Variable::new_from_typed_property(elapsed_frames.clone()),
        )]));
        let track = TimelineTrackDefinition {
            elements: vec![
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(0),
                    value: expression("@base - 10px"),
                    easing: Some(Token::new_without_location("Linear".to_string())),
                }),
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(10),
                    value: expression("@base"),
                    easing: None,
                }),
            ],
            playhead: None,
            duration: Some(Box::new(ValueDefinition::LiteralValue(PaxValue::Duration(
                Duration::Frames(10.into()),
            )))),
            repeat: Some(false),
            starting_value: None,
            interruption: Default::default(),
            use_local_property_scope: false,
        };
        let columns = columns_for(
            "y",
            vec![
                entry(size_literal(100.0)),
                entry(ValueDefinition::Timeline(track)),
            ],
        );

        let common = create_new_common_properties_from_columns(&columns, &stack);
        assert!((common.borrow().y.get().unwrap().get_pixels(100.0) - 90.0).abs() < 0.0001);

        elapsed_frames.set(10);
        assert!((common.borrow().y.get().unwrap().get_pixels(100.0) - 100.0).abs() < 0.0001);
    }

    #[test]
    fn base_symbol_uses_layout_zero_for_unset_position_transitions() {
        let phase = LocalProperty::new(TRANSITION_PHASE_ENTER);
        let playhead = LocalProperty::new(5.0_f64);
        let stack = RuntimePropertiesStackFrame::new(HashMap::from([
            (
                TRANSITION_PHASE_SYMBOL.to_string(),
                Variable::new_from_typed_property(phase.clone()),
            ),
            (
                TRANSITION_PLAYHEAD_SYMBOL.to_string(),
                Variable::new_from_typed_property(playhead.clone()),
            ),
        ]));
        let playhead_binding = Some(Box::new(ValueDefinition::Identifier(PaxIdentifier::new(
            TRANSITION_PLAYHEAD_SYMBOL,
        ))));
        let enter = TimelineTrackDefinition {
            elements: vec![
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(0),
                    value: expression("@base - 100px"),
                    easing: Some(Token::new_without_location("InQuad".to_string())),
                }),
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(10),
                    value: expression("@base"),
                    easing: None,
                }),
            ],
            playhead: playhead_binding,
            duration: Some(Box::new(ValueDefinition::LiteralValue(PaxValue::Duration(
                Duration::Frames(10.into()),
            )))),
            repeat: Some(false),
            starting_value: None,
            interruption: Default::default(),
            use_local_property_scope: false,
        };
        let transition = TransitionDefinition {
            enter: Some(enter),
            ..Default::default()
        };
        let columns = columns_for("y", vec![entry(ValueDefinition::Transition(transition))]);

        let common = create_new_common_properties_from_columns(&columns, &stack);
        let y = common.borrow().y.get().unwrap();
        assert!((y.get_pixels(100.0) - -75.0).abs() < 0.0001);

        playhead.set(10.0);
        let y = common.borrow().y.get().unwrap();
        assert!(y.get_pixels(100.0).abs() < 0.0001);
    }

    #[test]
    fn base_symbol_uses_opaque_for_unset_opacity_transitions() {
        let phase = LocalProperty::new(TRANSITION_PHASE_ENTER);
        let playhead = LocalProperty::new(5.0_f64);
        let stack = RuntimePropertiesStackFrame::new(HashMap::from([
            (
                TRANSITION_PHASE_SYMBOL.to_string(),
                Variable::new_from_typed_property(phase.clone()),
            ),
            (
                TRANSITION_PLAYHEAD_SYMBOL.to_string(),
                Variable::new_from_typed_property(playhead.clone()),
            ),
        ]));
        let playhead_binding = Some(Box::new(ValueDefinition::Identifier(PaxIdentifier::new(
            TRANSITION_PLAYHEAD_SYMBOL,
        ))));
        let enter = TimelineTrackDefinition {
            elements: vec![
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(0),
                    value: ValueDefinition::LiteralValue(PaxValue::Numeric(0.0.into())),
                    easing: Some(Token::new_without_location("Linear".to_string())),
                }),
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(10),
                    value: expression("@base"),
                    easing: None,
                }),
            ],
            playhead: playhead_binding,
            duration: Some(Box::new(ValueDefinition::LiteralValue(PaxValue::Duration(
                Duration::Frames(10.into()),
            )))),
            repeat: Some(false),
            starting_value: None,
            interruption: Default::default(),
            use_local_property_scope: false,
        };
        let transition = TransitionDefinition {
            enter: Some(enter),
            ..Default::default()
        };
        let columns = columns_for(
            "opacity",
            vec![entry(ValueDefinition::Transition(transition))],
        );

        let common = create_new_common_properties_from_columns(&columns, &stack);
        assert_eq!(
            common.borrow().opacity.get(),
            Some(Opacity::Alpha(0.5.into()))
        );

        playhead.set(10.0);
        assert_eq!(
            common.borrow().opacity.get(),
            Some(Opacity::Alpha(1.0.into()))
        );
    }

    #[test]
    fn scalar_common_property_alias_applies_to_both_axes() {
        let stack = empty_stack();
        let defined = BTreeMap::from([("scale".to_string(), percent_literal(20.0))]);
        let columns = property_columns_from_defined_properties(&defined);

        let common = create_new_common_properties_from_columns(&columns, &stack);

        assert_percent(common.borrow().scale_x.get(), 20.0);
        assert_percent(common.borrow().scale_y.get(), 20.0);
    }

    #[test]
    fn list_common_property_alias_splits_across_axes() {
        let stack = empty_stack();
        let defined = BTreeMap::from([("anchor".to_string(), size_pair_literal(25.0, 75.0))]);
        let columns = property_columns_from_defined_properties(&defined);

        let common = create_new_common_properties_from_columns(&columns, &stack);

        assert_percent(common.borrow().anchor_x.get(), 25.0);
        assert_percent(common.borrow().anchor_y.get(), 75.0);
    }

    #[test]
    fn axis_specific_common_property_overrides_alias_with_base() {
        let stack = empty_stack();
        let defined = BTreeMap::from([
            ("scale".to_string(), percent_literal(20.0)),
            ("scale_y".to_string(), expression("@base + 5")),
        ]);
        let columns = property_columns_from_defined_properties(&defined);

        let common = create_new_common_properties_from_columns(&columns, &stack);

        assert_percent(common.borrow().scale_x.get(), 20.0);
        assert_percent(common.borrow().scale_y.get(), 25.0);
    }

    #[test]
    fn position_splits_reactive_pairs_and_triples_with_longhand_precedence() {
        let position = LocalProperty::new(vec![
            Size::Percent(50.into()),
            Size::Pixels(20.into()),
            Size::Pixels(30.into()),
        ]);
        let stack = RuntimePropertiesStackFrame::new(HashMap::from([(
            "pose".into(),
            Variable::new_from_typed_property(position.clone()),
        )]));
        let defined = BTreeMap::from([
            ("position".into(), expression("pose")),
            ("y".into(), expression("@base + 5px")),
        ]);
        let common = create_new_common_properties(&defined, &stack);
        let cp = common.borrow();
        assert_percent(cp.x.get(), 50.);
        assert_eq!(cp.y.get().unwrap().get_pixels(100.), 25.);
        assert_eq!(cp.z.get().unwrap().to_float(), 30.);
        position.set(vec![Size::Pixels(10.into()), Size::Pixels(40.into())]);
        assert_eq!(cp.x.get(), Some(Size::Pixels(10.into())));
        assert_eq!(cp.y.get().unwrap().get_pixels(100.), 45.);
        assert_eq!(cp.z.get().unwrap().to_float(), 0.);
    }

    #[test]
    fn position_rejects_scalar_bad_arity_and_percentage_depth() {
        for value in [
            PaxValue::Numeric(7.into()),
            PaxValue::Vec(vec![]),
            PaxValue::Vec(vec![PaxValue::Numeric(1.into()); 1]),
            PaxValue::Vec(vec![PaxValue::Numeric(1.into()); 4]),
        ] {
            assert!(coerce_axis_component::<Size>(value, 0, "x").is_err());
        }
        assert!(coerce_axis_component::<pax_runtime_api::Depth>(
            PaxValue::Vec(vec![
                PaxValue::Numeric(1.into()),
                PaxValue::Numeric(2.into()),
                PaxValue::Size(Size::Percent(3.into()))
            ]),
            2,
            "z",
        )
        .is_err());
    }

    #[test]
    fn position_timeline_interpolates_each_axis_and_holds_previous_placement_before_start() {
        let frames = LocalProperty::new(0_u64);
        let stack = RuntimePropertiesStackFrame::new(HashMap::from([(
            "@frames".into(),
            Variable::new_from_typed_property(frames.clone()),
        )]));
        let position = |x, y, z| {
            ValueDefinition::List(vec![size_literal(x), size_literal(y), size_literal(z)])
        };
        let track = TimelineTrackDefinition {
            elements: vec![
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(10),
                    value: position(10., 20., 30.),
                    easing: Some(Token::new_without_location("Linear".into())),
                }),
                TimelineTrackElement::Keyframe(TimelineKeyframe {
                    marker: TimelineMarker::Frame(20),
                    value: position(30., 60., 90.),
                    easing: None,
                }),
            ],
            repeat: Some(false),
            ..Default::default()
        };
        let mut columns = property_columns_from_defined_properties(&BTreeMap::from([(
            "position".into(),
            position(1., 2., 3.),
        )]));
        append_setting_elements(
            &mut columns,
            &[SettingElement::Setting(
                Token::new_without_location("position".into()),
                ValueDefinition::Timeline(track),
            )],
            RuntimeSettingsSource::Inline,
            None,
            None,
            None,
        );
        let common = create_new_common_properties_from_columns(&columns, &stack);
        let cp = common.borrow();
        assert_eq!(cp.x.get(), Some(Size::Pixels(1.into())));
        assert_eq!(cp.y.get(), Some(Size::Pixels(2.into())));
        assert_eq!(cp.z.get().unwrap().to_float(), 3.);
        frames.set(15);
        assert_eq!(cp.x.get(), Some(Size::Pixels(20.into())));
        assert_eq!(cp.y.get(), Some(Size::Pixels(40.into())));
        assert_eq!(cp.z.get().unwrap().to_float(), 60.);
    }

    #[test]
    fn legacy_depth_alias_yields_to_canonical_z_in_each_settings_layer() {
        let stack = empty_stack();
        let setting = |name: &str, value| {
            SettingElement::Setting(Token::new_without_location(name.into()), value)
        };
        for settings in [
            vec![
                setting("z", size_literal(70.)),
                setting("translate_z", size_literal(80.)),
            ],
            vec![
                setting("translate_z", size_literal(80.)),
                setting("z", size_literal(70.)),
            ],
        ] {
            let mut columns = BTreeMap::new();
            append_setting_elements(
                &mut columns,
                &settings,
                RuntimeSettingsSource::Inline,
                None,
                None,
                None,
            );
            assert_eq!(
                create_new_common_properties_from_columns(&columns, &stack)
                    .borrow()
                    .z
                    .get()
                    .unwrap()
                    .to_float(),
                70.
            );
        }
        let defined = BTreeMap::from([("translate_z".into(), size_literal(80.))]);
        assert_eq!(
            create_new_common_properties(&defined, &stack)
                .borrow()
                .z
                .get()
                .unwrap()
                .to_float(),
            80.
        );
    }
}

/// Applies resolved common-property columns to an existing expanded node,
/// preserving layer order so `@base` can reference each prior layer.
pub fn update_existing_common_properties_from_columns(
    expanded_node: &Rc<ExpandedNode>,
    property_columns: &RuntimeResolvedPropertyColumns,
    stack_frame: &Rc<RuntimePropertiesStackFrame>,
) {
    bind_common_properties_from_columns(
        expanded_node,
        property_columns,
        stack_frame,
        CommonPropertiesBindMode::Existing,
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommonPropertiesBindMode {
    // Only valid immediately after allocating untouched CommonProperties::default().
    FreshDefaults,
    Existing,
    // Sparse columns: absence preserves a binding, an empty column resets it.
    Patch,
}

pub(crate) fn bind_common_properties_from_columns(
    expanded_node: &Rc<ExpandedNode>,
    property_columns: &RuntimeResolvedPropertyColumns,
    stack_frame: &Rc<RuntimePropertiesStackFrame>,
    mode: CommonPropertiesBindMode,
) {
    let outer_ref = expanded_node.common_properties.borrow();
    let rc = Rc::clone(&outer_ref);
    let inner_ref = (*rc).borrow_mut();
    let mut cp = inner_ref;

    update_common_properties(
        &mut cp,
        property_columns,
        stack_frame,
        Some(expanded_node),
        mode,
    );
}

/// Applies a flattened common-property map to an existing expanded node.
pub fn update_existing_common_properties(
    expanded_node: &Rc<ExpandedNode>,
    defined_properties: &BTreeMap<String, pax_manifest::ValueDefinition>,
    stack_frame: &Rc<RuntimePropertiesStackFrame>,
) {
    update_existing_common_properties_from_columns(
        expanded_node,
        &property_columns_from_defined_properties(defined_properties),
        stack_frame,
    );
}

fn create_id_property(
    property_columns: &RuntimeResolvedPropertyColumns,
) -> LocalProperty<Option<String>> {
    let id = property_columns
        .get("id")
        .and_then(|entries| entries.last());
    LocalProperty::new(
        if let Some(pax_manifest::ValueDefinition::Identifier(pax_identifier)) =
            id.map(|entry| &entry.value)
        {
            Some(pax_identifier.name.clone())
        } else {
            None
        },
    )
}

/// Creates common properties from resolved columns, preserving layer order so
/// `@base` can reference each prior layer.
pub fn create_new_common_properties_from_columns(
    property_columns: &RuntimeResolvedPropertyColumns,
    stack_frame: &Rc<RuntimePropertiesStackFrame>,
) -> Rc<RefCell<CommonProperties>> {
    #[cfg(not(feature = "3d"))]
    assert!(
        !["rotate_x", "rotate_y", "translate_z"]
            .iter()
            .any(|key| property_columns.contains_key(*key)),
        "{}",
        pax_manifest::capabilities::REQUIRES_3D,
    );
    Rc::new(RefCell::new(CommonProperties {
        id: create_id_property(property_columns),
        x: resolve_property("x", property_columns, stack_frame),
        y: resolve_property("y", property_columns, stack_frame),
        padding_x: resolve_property("padding_x", property_columns, stack_frame),
        padding_y: resolve_property("padding_y", property_columns, stack_frame),
        width: resolve_property("width", property_columns, stack_frame),
        height: resolve_property("height", property_columns, stack_frame),
        scale_x: resolve_property("scale_x", property_columns, stack_frame),
        scale_y: resolve_property("scale_y", property_columns, stack_frame),
        skew_x: resolve_property("skew_x", property_columns, stack_frame),
        skew_y: resolve_property("skew_y", property_columns, stack_frame),
        rotate: resolve_property("rotate", property_columns, stack_frame),
        #[cfg(feature = "3d")]
        rotate_x: resolve_property("rotate_x", property_columns, stack_frame),
        #[cfg(feature = "3d")]
        rotate_y: resolve_property("rotate_y", property_columns, stack_frame),
        z: resolve_property("z", property_columns, stack_frame),
        transform: resolve_property("transform", property_columns, stack_frame),
        opacity: resolve_property("opacity", property_columns, stack_frame),
        layout_role: resolve_property("layout_role", property_columns, stack_frame),
        wheel_events: resolve_property("wheel_events", property_columns, stack_frame),
        anchor_x: resolve_property("anchor_x", property_columns, stack_frame),
        anchor_y: resolve_property("anchor_y", property_columns, stack_frame),
        unclippable: resolve_property("unclippable", property_columns, stack_frame),
        _raycastable: resolve_property("_raycastable", property_columns, stack_frame),
        _suspended: resolve_property("_suspended", property_columns, stack_frame),
    }))
}

/// Creates common properties from a flattened property map.
pub fn create_new_common_properties(
    defined_properties: &BTreeMap<String, pax_manifest::ValueDefinition>,
    stack_frame: &Rc<RuntimePropertiesStackFrame>,
) -> Rc<RefCell<CommonProperties>> {
    create_new_common_properties_from_columns(
        &property_columns_from_defined_properties(defined_properties),
        stack_frame,
    )
}

// A single inline scalar has no previous layer, helper call or reactive inputs.
// Keep failed coercions on the ordinary path for its diagnostics and timing.
fn inline_common_scalar<T: CoercionRules + PropertyValue>(
    name: &str,
    entry: &RuntimeResolvedPropertyEntry,
) -> Option<T> {
    let ValueDefinition::LiteralValue(value) = &entry.value else {
        return None;
    };
    if !matches!(
        value,
        PaxValue::Bool(_)
            | PaxValue::Numeric(_)
            | PaxValue::Size(_)
            | PaxValue::Percent(_)
            | PaxValue::Rotation(_)
    ) {
        return None;
    }
    let value = match entry.axis_index {
        Some(axis) => axis_component_value(value.clone(), axis, name).ok()?,
        None => value.clone(),
    };
    Option::<T>::try_coerce(value).ok().flatten()
}

// Fresh slots have no running settings transition to reconcile. A single
// unconditional expression can use the slot directly when it needs neither
// axis extraction nor a previous layer. Only its immutable syntax is shared.
fn bind_fresh_inline_common<T: CoercionRules + PropertyValue>(
    output: &LocalProperty<Option<T>>,
    name: &'static str,
    entries: &[RuntimeResolvedPropertyEntry],
    stack: &Rc<RuntimePropertiesStackFrame>,
) -> bool {
    let [entry] = entries else {
        return false;
    };
    if !matches!(entry.source, RuntimeSettingsSource::Inline)
        || entry.condition.is_some()
        || entry.transition.is_some()
    {
        return false;
    }
    if let Some(value) = inline_common_scalar(name, entry) {
        output.replace_with_literal(Some(value), Some(name));
        return true;
    }
    let ValueDefinition::Expression(info) = &entry.value else {
        return false;
    };
    if entry.axis_index.is_some() || component_value_needs_base(&entry.value) {
        return false;
    }
    let stack = entry.source_stack.as_ref().unwrap_or(stack);
    if let Some(property) = try_typed_property_binding(name, &entry.value, stack) {
        output.replace_with(property);
        return true;
    }
    let dependencies = expression_dependencies(info, stack);
    let stack = stack.clone();
    let definition = entry.definition.clone();
    output.replace_with_computed(
        move || {
            let ValueDefinition::Expression(info) = &definition.value else {
                unreachable!()
            };
            evaluate_property_expression(name, &info.expression, &stack)
        },
        &dependencies,
        Some(name),
    );
    true
}

fn bind_common_setting<T: CoercionRules + PropertyValue + ToPaxValue>(
    output: &LocalProperty<Option<T>>,
    name: &'static str,
    columns: &RuntimeResolvedPropertyColumns,
    stack: &Rc<RuntimePropertiesStackFrame>,
    node: Option<&ExpandedNode>,
    mode: CommonPropertiesBindMode,
) {
    // An absent column leaves a fresh slot at None. Empty columns are explicit
    // resets, and conditional definitions still need their reactive bindings.
    let entries = columns.get(name);
    if mode != CommonPropertiesBindMode::Existing && entries.is_none() {
        return;
    }
    let entries = entries.map(Vec::as_slice).unwrap_or_default();
    if mode == CommonPropertiesBindMode::FreshDefaults
        && bind_fresh_inline_common(output, name, entries, stack)
    {
        return;
    }
    let target = resolve_property(name, columns, stack);
    let fallback = common_property_base_fallback::<T>(name);
    let has_numeric_fallback = matches!(
        name,
        "x" | "y"
            | "anchor_x"
            | "anchor_y"
            | "rotate"
            | "rotate_x"
            | "rotate_y"
            | "z"
            | "skew_x"
            | "skew_y"
            | "opacity"
            | "padding_x"
            | "padding_y"
            | "scale_x"
            | "scale_y"
    );
    crate::bind_settings_property_with(
        output,
        target,
        &format!("common:{name}"),
        entries,
        stack,
        node,
        move |from, to, t| match (from, to) {
            (Some(from), Some(to)) => Some(from.interpolate(to, t)),
            _ if has_numeric_fallback => Some(
                from.as_ref()
                    .unwrap_or(&fallback)
                    .interpolate(to.as_ref().unwrap_or(&fallback), t),
            ),
            _ => to.clone(),
        },
    );
}

fn update_common_properties(
    cp: &mut CommonProperties,
    property_columns: &RuntimeResolvedPropertyColumns,
    stack_frame: &Rc<RuntimePropertiesStackFrame>,
    node: Option<&ExpandedNode>,
    mode: CommonPropertiesBindMode,
) {
    #[cfg(not(feature = "3d"))]
    assert!(
        !["rotate_x", "rotate_y", "translate_z"]
            .iter()
            .any(|key| property_columns.contains_key(*key)),
        "{}",
        pax_manifest::capabilities::REQUIRES_3D,
    );
    if mode == CommonPropertiesBindMode::Existing || property_columns.contains_key("id") {
        cp.id.replace_with(create_id_property(property_columns));
    }
    bind_common_setting(&cp.x, "x", property_columns, stack_frame, node, mode);
    bind_common_setting(&cp.y, "y", property_columns, stack_frame, node, mode);
    #[cfg(feature = "3d")]
    bind_common_setting(
        &cp.rotate_x,
        "rotate_x",
        property_columns,
        stack_frame,
        node,
        mode,
    );
    #[cfg(feature = "3d")]
    bind_common_setting(
        &cp.rotate_y,
        "rotate_y",
        property_columns,
        stack_frame,
        node,
        mode,
    );
    bind_common_setting(&cp.z, "z", property_columns, stack_frame, node, mode);
    bind_common_setting(
        &cp.padding_x,
        "padding_x",
        property_columns,
        stack_frame,
        node,
        mode,
    );
    bind_common_setting(
        &cp.padding_y,
        "padding_y",
        property_columns,
        stack_frame,
        node,
        mode,
    );
    bind_common_setting(
        &cp.width,
        "width",
        property_columns,
        stack_frame,
        node,
        mode,
    );
    bind_common_setting(
        &cp.height,
        "height",
        property_columns,
        stack_frame,
        node,
        mode,
    );
    bind_common_setting(
        &cp.scale_x,
        "scale_x",
        property_columns,
        stack_frame,
        node,
        mode,
    );
    bind_common_setting(
        &cp.scale_y,
        "scale_y",
        property_columns,
        stack_frame,
        node,
        mode,
    );
    bind_common_setting(
        &cp.skew_x,
        "skew_x",
        property_columns,
        stack_frame,
        node,
        mode,
    );
    bind_common_setting(
        &cp.skew_y,
        "skew_y",
        property_columns,
        stack_frame,
        node,
        mode,
    );
    bind_common_setting(
        &cp.rotate,
        "rotate",
        property_columns,
        stack_frame,
        node,
        mode,
    );
    bind_common_setting(
        &cp.transform,
        "transform",
        property_columns,
        stack_frame,
        node,
        mode,
    );
    bind_common_setting(
        &cp.opacity,
        "opacity",
        property_columns,
        stack_frame,
        node,
        mode,
    );
    bind_common_setting(
        &cp.layout_role,
        "layout_role",
        property_columns,
        stack_frame,
        node,
        mode,
    );
    bind_common_setting(
        &cp.wheel_events,
        "wheel_events",
        property_columns,
        stack_frame,
        node,
        mode,
    );
    bind_common_setting(
        &cp.anchor_x,
        "anchor_x",
        property_columns,
        stack_frame,
        node,
        mode,
    );
    bind_common_setting(
        &cp.anchor_y,
        "anchor_y",
        property_columns,
        stack_frame,
        node,
        mode,
    );
    bind_common_setting(
        &cp.unclippable,
        "unclippable",
        property_columns,
        stack_frame,
        node,
        mode,
    );
    bind_common_setting(
        &cp._raycastable,
        "_raycastable",
        property_columns,
        stack_frame,
        node,
        mode,
    );
    bind_common_setting(
        &cp._suspended,
        "_suspended",
        property_columns,
        stack_frame,
        node,
        mode,
    );
}

#[cfg(test)]
mod runtime_settings_tests {
    use super::{
        add_removed_property_resets, resolve_runtime_settings_with_layers_for_node,
        PreparedRuntimeSettings,
    };
    use crate::{
        ExpandedNodeIdentifier, RuntimePropertiesStackFrame, RuntimeSettingsLayer,
        RuntimeSettingsSource,
    };
    use pax_manifest::{
        LiteralBlockDefinition, PaxIdentifier, SettingElement, SettingsBlockElement,
        TemplateNodeDefinition, TimelineBlockElement, TimelineDefinition,
        TimelineSelectorBlockDefinition, TimelineSelectorElement, TimelineTrackDefinition, Token,
        TypeId, ValueDefinition,
    };
    use pax_runtime_api::PaxValue;
    use std::collections::{BTreeMap, HashMap};

    fn setting(name: &str, value: i32) -> SettingElement {
        SettingElement::Setting(
            Token::new_without_location(name.to_string()),
            ValueDefinition::LiteralValue(PaxValue::Numeric(value.into())),
        )
    }

    fn selector_block(selector: &str, elements: Vec<SettingElement>) -> SettingsBlockElement {
        SettingsBlockElement::SelectorBlock(
            Token::new_without_location(selector.to_string()),
            LiteralBlockDefinition::new(elements),
        )
    }

    #[test]
    fn runtime_settings_resolve_columns_and_provenance_by_layer() {
        let mut node = TemplateNodeDefinition {
            type_id: TypeId::build_singleton("example::Text", Some("Text")),
            control_flow_settings: None,
            settings: Some(vec![
                SettingElement::Setting(
                    Token::new_without_location("id".to_string()),
                    ValueDefinition::Identifier(PaxIdentifier::new("hero")),
                ),
                setting("fill", 4),
            ]),
            selector_info: pax_manifest::TemplateNodeSelectorInfo {
                class_binding: Some(ValueDefinition::LiteralValue(PaxValue::String(
                    "headline".to_string(),
                ))),
                ..Default::default()
            },
            body_property: None,
            raw_comment_string: None,
        };
        node.normalize_selector_info();

        let component_settings = Some(vec![selector_block(
            "Text",
            vec![setting("width", 1), setting("fill", 1)],
        )]);
        let imported_layers = vec![
            RuntimeSettingsLayer {
                transition: None,
                provider_id: ExpandedNodeIdentifier(10),
                provider_type_id: TypeId::build_singleton("example::BaseTheme", Some("BaseTheme")),
                provider_stack: RuntimePropertiesStackFrame::new(HashMap::new()),
                settings: vec![selector_block(
                    "Text",
                    vec![setting("height", 2), setting("fill", 2)],
                )]
                .into(),
            },
            RuntimeSettingsLayer {
                transition: None,
                provider_id: ExpandedNodeIdentifier(11),
                provider_type_id: TypeId::build_singleton(
                    "example::AccentTheme",
                    Some("AccentTheme"),
                ),
                provider_stack: RuntimePropertiesStackFrame::new(HashMap::new()),
                settings: vec![selector_block(
                    ".headline",
                    vec![setting("opacity", 3), setting("fill", 3)],
                )]
                .into(),
            },
        ];

        let resolved = resolve_runtime_settings_with_layers_for_node(
            &node,
            &BTreeMap::new(),
            &component_settings.map(PreparedRuntimeSettings::from),
            &imported_layers,
            &["headline".to_string()],
            None,
            &[],
        );

        assert!(matches!(
            resolved.provenance.get("width").map(|entry| &entry.value),
            Some(ValueDefinition::LiteralValue(PaxValue::Numeric(value))) if *value == 1.into()
        ));
        assert!(matches!(
            resolved.provenance.get("height").map(|entry| &entry.value),
            Some(ValueDefinition::LiteralValue(PaxValue::Numeric(value))) if *value == 2.into()
        ));
        assert!(matches!(
            resolved.provenance.get("opacity").map(|entry| &entry.value),
            Some(ValueDefinition::LiteralValue(PaxValue::Numeric(value))) if *value == 3.into()
        ));
        assert!(matches!(
            resolved.provenance.get("fill").map(|entry| &entry.value),
            Some(ValueDefinition::LiteralValue(PaxValue::Numeric(value))) if *value == 4.into()
        ));

        let fill_column = resolved
            .columns
            .get("fill")
            .expect("fill column should exist");
        assert_eq!(fill_column.len(), 4);
        assert!(matches!(
            fill_column[0].source,
            RuntimeSettingsSource::ComponentSettings
        ));
        assert!(matches!(
            fill_column[1].source,
            RuntimeSettingsSource::ImportedLayer { provider_id, .. } if provider_id == ExpandedNodeIdentifier(10)
        ));
        assert!(matches!(
            fill_column[2].source,
            RuntimeSettingsSource::ImportedLayer { provider_id, .. } if provider_id == ExpandedNodeIdentifier(11)
        ));
        assert!(matches!(
            fill_column[3].source,
            RuntimeSettingsSource::Inline
        ));

        let width_source = resolved
            .provenance
            .get("width")
            .expect("width provenance should exist");
        assert!(matches!(
            width_source.source,
            RuntimeSettingsSource::ComponentSettings
        ));
        assert!(matches!(
            width_source.selector,
            Some(pax_manifest::SelectorExpr::Type(ref selector)) if selector == "Text"
        ));

        let opacity_source = resolved
            .provenance
            .get("opacity")
            .expect("opacity provenance should exist");
        assert!(matches!(
            opacity_source.source,
            RuntimeSettingsSource::ImportedLayer { provider_id, .. } if provider_id == ExpandedNodeIdentifier(11)
        ));
        assert!(matches!(
            opacity_source.selector,
            Some(pax_manifest::SelectorExpr::Class(ref selector)) if selector == "headline"
        ));

        let fill_source = resolved
            .provenance
            .get("fill")
            .expect("fill provenance should exist");
        assert!(matches!(fill_source.source, RuntimeSettingsSource::Inline));
        assert!(fill_source.selector.is_none());
    }

    #[test]
    fn selector_cascade_is_type_then_classes_then_id_then_inline() {
        let mut node = TemplateNodeDefinition {
            type_id: TypeId::build_singleton("example::Text", Some("Text")),
            settings: Some(vec![
                SettingElement::Setting(
                    Token::new_without_location("id".to_string()),
                    ValueDefinition::Identifier(PaxIdentifier::new("hero")),
                ),
                setting("fill", 5),
            ]),
            ..Default::default()
        };
        node.normalize_selector_info();
        let component_settings = Some(vec![
            selector_block("Text", vec![setting("fill", 1)]),
            selector_block(".base", vec![setting("fill", 2)]),
            selector_block(".selected", vec![setting("fill", 3)]),
            selector_block("#hero", vec![setting("fill", 4)]),
        ]);

        let resolved = resolve_runtime_settings_with_layers_for_node(
            &node,
            &BTreeMap::new(),
            &component_settings.map(PreparedRuntimeSettings::from),
            &[],
            &["base".to_string(), "selected".to_string()],
            None,
            &[],
        );
        let values = resolved.columns["fill"]
            .iter()
            .map(|entry| match &entry.value {
                ValueDefinition::LiteralValue(PaxValue::Numeric(value)) => *value,
                other => panic!("unexpected fill value: {other:?}"),
            })
            .collect::<Vec<_>>();

        assert_eq!(
            values,
            vec![1.into(), 2.into(), 3.into(), 4.into(), 5.into()]
        );
    }

    #[test]
    fn lifecycle_timeline_uses_classes_captured_at_transition_start() {
        let node = TemplateNodeDefinition {
            type_id: TypeId::build_singleton("example::Rectangle", Some("Rectangle")),
            ..Default::default()
        };
        let component_settings = Some(vec![SettingsBlockElement::Transition(
            Token::new_without_location("in".to_string()),
            Token::new_without_location("appear".to_string()),
        )]);
        let timelines = vec![TimelineDefinition {
            name: Some(Token::new_without_location("appear".to_string())),
            elements: vec![TimelineBlockElement::SelectorBlock(
                Token::new_without_location(".active".to_string()),
                TimelineSelectorBlockDefinition {
                    elements: vec![TimelineSelectorElement::Track(
                        Token::new_without_location("opacity".to_string()),
                        TimelineTrackDefinition::default(),
                    )],
                },
            )],
            ..Default::default()
        }];

        let resolved = resolve_runtime_settings_with_layers_for_node(
            &node,
            &BTreeMap::new(),
            &component_settings.map(PreparedRuntimeSettings::from),
            &[],
            &[],
            Some(&["active".to_string()]),
            &timelines,
        );

        assert!(matches!(
            resolved.provenance.get("opacity").map(|entry| &entry.value),
            Some(ValueDefinition::Transition(_))
        ));
    }

    #[test]
    fn removed_runtime_properties_are_explicitly_reset_only_when_requested() {
        let previous =
            BTreeMap::from([("fill".to_string(), vec![]), ("width".to_string(), vec![])]);
        let mut current = std::rc::Rc::new(BTreeMap::from([("width".to_string(), vec![])]));
        let snapshot = current.clone();

        add_removed_property_resets(&previous, &mut current);

        assert!(!snapshot.contains_key("fill"));
        assert!(current["fill"].is_empty());
        assert!(current.contains_key("width"));
    }
}
