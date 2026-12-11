//! # PaxManifestORM API
//!
//! `PaxManifestORM` provides an interface for managing `PaxManifest` objects, allowing for easy management of template nodes, selectors, and handlers.
//!
//! ## Main Functions
//!
//! - `build_new_node`: Create a new node builder instance. This method initializes a `NodeBuilder` for creating a new template node.
//! - `get_node`: Retrieve an existing node. This method returns a `NodeBuilder` initialized with an existing node's data.
//! - `remove_node`: Remove a specified node from the manifest.
//! - `build_new_selector`: Create a new selector builder instance. This method initializes a `SelectorBuilder` for creating a new selector.
//! - `get_selector`: Retrieve an existing selector. This method returns a `SelectorBuilder` initialized with an existing selector's data.
//! - `remove_selector`: Remove a specified selector from the manifest.
//! - `build_new_handler`: Create a new handler builder instance. This method initializes a `HandlerBuilder` for creating a new handler.
//! - `get_handler`: Retrieve an existing handler. This method returns a `HandlerBuilder` initialized with an existing handler's data.
//! - `remove_handler`: Remove a specified handler from the manifest.
//! - `execute_command`: Execute a command that implements the `Command` trait, allowing for actions like adding, updating, or removing nodes, selectors, and handlers.
//! - `undo`: Undo the last command. This method rolls back the last change made to the manifest.
//! - `redo`: Redo the last undone command. This method reapplies the last change that was undone.
//! - `undo_until`: Undo commands up to a specified command ID. This allows for targeted rollback of multiple changes.
//!
//! For usage examples see the tests in `pax-designtime/src/orm/tests.rs`.

use std::collections::{BTreeMap, HashMap, HashSet};

use pax_manifest::code_serialization::{diff_html, press_code_serialization_template};
use pax_manifest::pax_runtime_api::{Interpolatable, Property};
use pax_manifest::{
    ComponentDefinition, ComponentTemplate, NodeLocation, PaxManifest, PropertyDefinition,
    SettingElement, SettingsBlockElement, TemplateNodeDefinition, TemplateNodeId,
    TimelineDefinition, TypeId, UniqueTemplateNodeIdentifier, ValueDefinition,
};
use serde_derive::{Deserialize, Serialize};
#[allow(unused_imports)]
use serde_json;

use self::manifest_modification_data::ManifestModificationData;
use self::template::class_builder::ClassBuilder;
use self::template::{
    node_builder::NodeBuilder, ConvertToComponentRequest, RemoveTemplateNodeRequest,
};
use self::template::{GetChildrenRequest, MoveTemplateNodeRequest, PasteSubTreeRequest};

use anyhow::{anyhow, Result};
pub mod manifest_modification_data;
pub mod template;
#[cfg(test)]
mod tests;

pub trait Request {
    type Response: Response;
}

pub trait Response {
    fn set_id(&mut self, id: usize);
    fn get_id(&self) -> usize;
    fn get_reload_type(&self) -> Option<ReloadType> {
        None
    }
}

pub trait Command<R: Request> {
    fn execute(&mut self, manifest: &mut PaxManifest) -> Result<R::Response, String>;
    fn as_undo_redo(&mut self) -> Option<UndoRedoCommand> {
        None
    }
}

#[derive(Serialize, Deserialize)]
pub struct PaxManifestORM {
    manifest: PaxManifest,
    /// Stable identity of the Rust/component ABI compiled into this cartridge.
    /// Server manifests may update templates, but they must not replace this
    /// manifest with one that requires a different static descriptor registry.
    #[serde(default)]
    cartridge_abi_identity: Vec<u8>,
    undo_stack: Vec<(usize, UndoRedoCommand)>,
    redo_stack: Vec<(usize, UndoRedoCommand)>,
    next_command_id: usize,
    // This counter increase with each command execution/undo/redo (essentially tracks each unique change to the manifest)
    manifest_version: Property<usize>,
    manifest_modification_data: ManifestModificationData,
    next_new_component_id: usize,
    new_components: Vec<TypeId>,
    reload_queue: HashSet<ReloadType>,
    pub manifest_loaded_from_server: Property<bool>,
    pub llm_messages: HashMap<u64, Vec<String>>,
    pub new_message: Property<Vec<MessageType>>,
    pub last_serialized_version: HashMap<TypeId, ComponentDefinition>,
}

impl PaxManifestORM {
    pub fn new(manifest: PaxManifest) -> Self {
        let cartridge_abi_identity = runtime_abi_identity(&manifest)
            .expect("the embedded cartridge manifest should always be serializable");
        let mut last_serialized_version = HashMap::new();
        for component in manifest.components.values() {
            last_serialized_version.insert(component.type_id.clone(), component.clone());
        }

        PaxManifestORM {
            manifest,
            cartridge_abi_identity,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            next_command_id: 0,
            manifest_version: Property::new(0),
            manifest_modification_data: Default::default(),
            next_new_component_id: 1,
            new_components: Vec::new(),
            reload_queue: HashSet::new(),
            manifest_loaded_from_server: Property::new(false),
            llm_messages: HashMap::new(),
            new_message: Property::new(vec![]),
            last_serialized_version,
        }
    }

    pub fn add_new_message(
        &mut self,
        request_id: u64,
        message: String,
        component: Option<ComponentDefinition>,
    ) {
        self.llm_messages
            .entry(request_id)
            .or_insert(Vec::new())
            .push(message);
        self.new_message.update(|msgs| {
            msgs.push(match component {
                Some(component) => MessageType::LLMSuccess(component),
                None => MessageType::LLMPartial,
            })
        });
    }

    pub fn get_messages(&mut self, request_id: u64) -> Vec<String> {
        self.llm_messages.remove(&request_id).unwrap_or_default()
    }

    // Lets a designtime client retrieve granular modification data and dirty
    // only what changed. This is a consuming read; later reads in the same tick
    // are empty.
    pub fn take_manifest_modification_data(&mut self) -> ManifestModificationData {
        std::mem::take(&mut self.manifest_modification_data)
    }

    pub fn get_new_components(&mut self) -> Vec<ComponentDefinition> {
        let mut new_components_to_process = Vec::new();

        for component_type_id in &self.new_components {
            if let Some(component) = self.manifest.components.get(component_type_id) {
                new_components_to_process.push(component.clone());
            }
        }
        self.new_components.clear();
        new_components_to_process
    }

    pub fn get_manifest(&self) -> &PaxManifest {
        &self.manifest
    }

    pub fn set_manifest(&mut self, manifest: PaxManifest) {
        self.manifest = manifest;
        self.increment_manifest_version();
        self.manifest_loaded_from_server.set(true);
        self.insert_reload(ReloadType::Tree);
    }

    // A local edit since mount requires ordinary snapshot reconciliation.
    pub(crate) fn confirm_mounted_template(&mut self) -> bool {
        if self.manifest_version.get() != 0
            || !self.reload_queue.is_empty()
            || validate_runtime_manifest(&self.manifest).is_err()
        {
            return false;
        }
        self.manifest_loaded_from_server.set(true);
        true
    }

    pub fn set_initial_server_manifest(&mut self, manifest: PaxManifest) -> Result<()> {
        validate_runtime_manifest(&manifest)?;

        let incoming_abi_identity = runtime_abi_identity(&manifest)?;
        if self.cartridge_abi_identity.is_empty() {
            self.cartridge_abi_identity = runtime_abi_identity(&self.manifest)?;
        }
        if incoming_abi_identity != self.cartridge_abi_identity {
            return Err(anyhow!(
                "design-server manifest requires a different cartridge generation"
            ));
        }

        if !self.manifest_loaded_from_server.get()
            && self.manifest_version.get() == 0
            && self.reload_queue.is_empty()
        {
            let manifest_changed = !manifests_match(&self.manifest, &manifest);
            self.manifest = manifest;
            self.manifest_loaded_from_server.set(true);
            if manifest_changed {
                self.increment_manifest_version();
                self.insert_reload(ReloadType::Tree);
            }
            return Ok(());
        }

        self.set_manifest(manifest);
        Ok(())
    }

    pub fn get_manifest_version(&self) -> Property<usize> {
        self.manifest_version.clone()
    }

    pub fn insert_reload(&mut self, reload_type: ReloadType) {
        if let ReloadType::Tree = &reload_type {
            self.reload_queue.clear();
            self.reload_queue.insert(ReloadType::Tree);
            return;
        }
        if !self.reload_queue.contains(&ReloadType::Tree) {
            self.reload_queue.insert(reload_type);
        }
    }

    pub fn set_userland_root_component_type_id(&mut self, type_id: &TypeId) {
        self.manifest.main_component_type_id = type_id.clone();
    }

    pub fn take_reload_queue(&mut self) -> HashSet<ReloadType> {
        std::mem::take(&mut self.reload_queue)
    }

    pub fn increment_manifest_version(&mut self) {
        self.manifest_version.update(|v| *v += 1);
    }

    pub fn build_new_node(
        &mut self,
        containing_component_type_id: TypeId,
        node_type_id: TypeId,
    ) -> NodeBuilder<'_> {
        NodeBuilder::new(self, containing_component_type_id, node_type_id, true)
    }

    pub fn get_node_location(&self, uni: &UniqueTemplateNodeIdentifier) -> Option<NodeLocation> {
        let component = self
            .manifest
            .components
            .get(&uni.get_containing_component_type_id())?;
        let template = component.template.as_ref()?;
        template.get_location(&uni.get_template_node_id())
    }

    pub fn get_siblings(
        &self,
        uni: &UniqueTemplateNodeIdentifier,
    ) -> Option<Vec<UniqueTemplateNodeIdentifier>> {
        let component = self
            .manifest
            .components
            .get(&uni.get_containing_component_type_id())?;
        let template = component.template.as_ref()?;
        Some(
            template
                .get_siblings(&uni.get_template_node_id())?
                .into_iter()
                .map(|tid| {
                    UniqueTemplateNodeIdentifier::build(uni.get_containing_component_type_id(), tid)
                })
                .collect(),
        )
    }

    pub fn get_parent(
        &self,
        uni: &UniqueTemplateNodeIdentifier,
    ) -> Option<UniqueTemplateNodeIdentifier> {
        let component = self
            .manifest
            .components
            .get(&uni.get_containing_component_type_id())?;
        let template = component.template.as_ref()?;
        Some(UniqueTemplateNodeIdentifier::build(
            uni.get_containing_component_type_id(),
            template.get_parent(&uni.get_template_node_id())?,
        ))
    }

    pub fn get_all_property_definitions(&self) -> Vec<&PropertyDefinition> {
        self.manifest
            .type_table
            .values()
            .flat_map(|v| v.property_definitions.iter())
            .collect()
    }

    pub fn get_class(
        &self,
        type_id: &TypeId,
        name: &str,
    ) -> Result<Vec<(String, ValueDefinition, Option<TypeId>)>> {
        if !pax_manifest::utils::valid_class_or_id(name) {
            return Err(anyhow!("not a valid class name"));
        }
        let component = self
            .manifest
            .components
            .get(&type_id)
            .ok_or_else(|| anyhow!("couldn't find component with type id: {type_id:?}"))?;
        let Some(settings) = &component.settings else {
            return Err(anyhow!("component has no settings"));
        };
        let class_block = settings
            .iter()
            .find_map(|setting| match setting {
                pax_manifest::SettingsBlockElement::SelectorBlock(token, block) => {
                    (token.token_value.ends_with(name)).then_some(block)
                }
                _ => None,
            })
            .ok_or_else(|| anyhow!("no class with name {name}"))?;
        // TODO PERF: keep track of cached String -> TypeId map, that get's re-generated on
        // manifest version change.
        let property_definitions: Vec<_> = self.get_all_property_definitions();
        let mut res = vec![];

        for element in &class_block.elements {
            if let SettingElement::Setting(token, value_definition) = element {
                let name = token.token_value.clone();
                let mut property_definitions_with_name: Vec<_> = property_definitions
                    .iter()
                    .copied()
                    .filter(|pd| pd.name == name)
                    .map(|pd| (&pd.name, &pd.type_id))
                    .collect();
                property_definitions_with_name.sort();
                property_definitions_with_name.dedup();
                let property_type = if property_definitions_with_name.len() != 1 {
                    log::warn!(
                        "class property with name {:?} has an abiguous type, possible types: {:#?}",
                        name,
                        property_definitions_with_name
                    );
                    None
                } else {
                    property_definitions_with_name.into_iter().next()
                }
                .map(|(_, v)| v);
                res.push((name, value_definition.clone(), property_type.cloned()));
            }
        }
        Ok(res)
    }

    pub fn get_classes(&self, type_id: &TypeId) -> Result<Vec<String>> {
        let component = self
            .manifest
            .components
            .get(&type_id)
            .ok_or_else(|| anyhow!("couldn't find component with type id: {type_id:?}"))?;
        let Some(settings) = &component.settings else {
            return Ok(vec![]);
        };
        let classes: Vec<_> = settings
            .iter()
            .filter_map(|setting| match setting {
                pax_manifest::SettingsBlockElement::SelectorBlock(token, _block) => {
                    Some(token.token_value.to_string())
                }
                _ => None,
            })
            .collect();
        Ok(classes)
    }

    pub fn move_node(
        &mut self,
        uni: UniqueTemplateNodeIdentifier,
        location: NodeLocation,
    ) -> Result<usize, String> {
        let res = self.execute_command(MoveTemplateNodeRequest::new(uni, location))?;
        Ok(res.get_id())
    }

    pub fn get_node_children(
        &mut self,
        uni: UniqueTemplateNodeIdentifier,
    ) -> Result<Vec<UniqueTemplateNodeIdentifier>, String> {
        let resp = self
            .execute_command(GetChildrenRequest { uni: uni.clone() })
            .unwrap();
        Ok(resp.children)
    }

    pub fn swap_main_component(&mut self, component: ComponentDefinition) -> Result<(), String> {
        let command = template::SwapMainComponentRequest::new(component);
        self.execute_command(command)?;
        Ok(())
    }

    pub fn copy_subtrees(&self, type_id: &TypeId, nodes: &[TemplateNodeId]) -> Option<SubTrees> {
        let roots: Vec<_> = nodes.iter().cloned().collect();
        let mut children = HashMap::new();
        let mut nodes = HashMap::new();

        let component = self.manifest.components.get(type_id)?;
        let template = component.template.as_ref()?;
        let mut to_visit: Vec<_> = roots.iter().cloned().collect();
        while let Some(node) = to_visit.pop() {
            if let Some(node_def) = template.get_node(&node) {
                nodes.insert(node.clone(), node_def.clone());
                let node_children = template.get_children(&node).unwrap_or_default();
                children.insert(node.clone(), node_children.clone());
                to_visit.extend(node_children);
            }
        }

        Some(SubTrees {
            roots,
            children,
            nodes,
        })
    }

    pub fn paste_subtrees(
        &mut self,
        location: NodeLocation,
        subtrees: SubTrees,
    ) -> Result<Vec<TemplateNodeId>, String> {
        let res = self.execute_command(PasteSubTreeRequest::new(location, subtrees))?;
        Ok(res.get_created().to_vec())
    }

    pub fn get_node_builder(
        &mut self,
        uni: UniqueTemplateNodeIdentifier,
        overwrite_expressions: bool,
    ) -> Option<NodeBuilder<'_>> {
        NodeBuilder::retrieve_node(self, uni, overwrite_expressions)
    }

    pub fn get_class_builder<'a>(
        &'a mut self,
        component_type_id: TypeId,
        class_name: &'a str,
    ) -> Result<ClassBuilder<'a>> {
        ClassBuilder::new(self, component_type_id, class_name)
    }

    pub fn get_main_component(&self) -> &TypeId {
        &self.manifest.main_component_type_id
    }

    pub fn get_components(&self) -> Vec<TypeId> {
        self.manifest.components.keys().cloned().collect()
    }

    pub fn get_component(&self, type_id: &TypeId) -> anyhow::Result<&ComponentDefinition> {
        self.manifest
            .components
            .get(type_id)
            .ok_or(anyhow!("couldn't find component"))
    }

    pub fn get_property(
        &self,
        unid: &UniqueTemplateNodeIdentifier,
        key: &str,
    ) -> Option<ValueDefinition> {
        let tnd = self.manifest.get_template_node(unid)?;
        if let Some(settings) = &tnd.settings {
            for setting in settings {
                if let SettingElement::Setting(token, value) = setting {
                    if token.token_value == key {
                        return Some(value.clone());
                    }
                }
            }
        }
        None
    }

    pub fn get_property_type(
        &self,
        unid: &UniqueTemplateNodeIdentifier,
        key: &str,
    ) -> Option<TypeId> {
        let tnd = self.manifest.get_template_node(unid)?;
        let property_types = self.manifest.type_table.get(&tnd.type_id)?;
        property_types
            .property_definitions
            .iter()
            .find(|v| v.name == key)
            .map(|v| v.type_id.clone())
    }

    pub fn remove_node(&mut self, uni: UniqueTemplateNodeIdentifier) -> Result<usize, String> {
        let command = RemoveTemplateNodeRequest::new(uni);
        let resp = self.execute_command(command)?;
        Ok(resp.get_id())
    }

    pub fn move_to_new_component(
        &mut self,
        nodes: &[MoveToComponentEntry],
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    ) -> Result<(), String> {
        let new_component_number = self.next_new_component_id;
        let command = ConvertToComponentRequest::new(
            nodes.to_vec(),
            new_component_number,
            x,
            y,
            width,
            height,
        );
        let resp = self.execute_command(command)?;
        self.new_components.push(resp.new_component_type_id);
        self.next_new_component_id += 1;
        Ok(())
    }

    pub fn send_component_update(&mut self, type_id: &TypeId) {
        let current_component = self.manifest.components.get(type_id).unwrap().clone();
        let prev_component: Option<ComponentDefinition> =
            self.last_serialized_version.get(type_id).cloned();
        if let Some(prev_component) = prev_component {
            let prev_serialized =
                press_code_serialization_template(prev_component.clone()).unwrap_or("".to_string());
            let post_serialized = press_code_serialization_template(current_component.clone())
                .unwrap_or("".to_string());
            let diff = diff_html(&prev_serialized, &post_serialized);
            let message_type = diff.map(|d| MessageType::Serialization(d));
            if let Some(message) = message_type {
                self.new_message.update(|msgs| {
                    msgs.push(message);
                });
            }
        }
        self.last_serialized_version
            .insert(type_id.clone(), current_component);
    }

    pub fn execute_command<R: Request, C>(&mut self, mut command: C) -> Result<R::Response, String>
    where
        C: Command<R>,
    {
        let mut response: <R as Request>::Response = command.execute(&mut self.manifest)?;
        let command_id = self.next_command_id;
        if let Some(command) = command.as_undo_redo() {
            self.undo_stack.push((command_id, command));
            self.redo_stack.clear();
        }

        response.set_id(command_id);
        self.next_command_id += 1;
        if let Some(reload_type) = response.get_reload_type() {
            match &reload_type {
                ReloadType::Tree | ReloadType::Subtree(_) | ReloadType::Camera => {
                    self.manifest_modification_data.tree_modified = true
                }
                ReloadType::Node(_, props) => self
                    .manifest_modification_data
                    .modified_properties
                    .extend(props.iter().cloned()),
            }
            self.insert_reload(reload_type);
            self.manifest_version.update(|v| *v += 1);
        }

        Ok(response)
    }

    pub fn undo(&mut self) -> Result<(), String> {
        if let Some((id, mut command)) = self.undo_stack.pop() {
            command.undo(&mut self.manifest)?;
            self.redo_stack.push((id, command));
            self.manifest_version.update(|v| *v += 1);
            self.insert_reload(ReloadType::Tree);
        }
        Ok(())
    }

    pub fn redo(&mut self) -> Result<(), String> {
        if let Some((id, mut command)) = self.redo_stack.pop() {
            command.redo(&mut self.manifest)?;
            self.undo_stack.push((id, command));
            self.manifest_version.update(|v| *v += 1);
            self.insert_reload(ReloadType::Tree);
        }
        Ok(())
    }

    pub fn get_last_undo_id(&self) -> Option<usize> {
        self.undo_stack.last().map(|l| l.0)
    }

    pub fn undo_until(&mut self, command_id: Option<usize>) -> Result<(), String> {
        while let Some((id, _)) = self.undo_stack.last() {
            if command_id.is_some_and(|c_id| c_id == *id) {
                break;
            }
            self.undo()?;
        }
        Ok(())
    }

    pub fn redo_including(&mut self, command_id: usize) -> Result<(), String> {
        while let Some(&(id, _)) = self.redo_stack.last() {
            self.redo()?;
            if id == command_id {
                break;
            }
        }
        Ok(())
    }

    pub fn replace_template(
        &mut self,
        component_type_id: TypeId,
        template: ComponentTemplate,
        settings_block: Vec<SettingsBlockElement>,
        timelines: Vec<TimelineDefinition>,
        camera: Option<pax_manifest::LiteralBlockDefinition>,
    ) -> Result<usize, String> {
        let defaults = self
            .manifest
            .components
            .get(&component_type_id)
            .map(|c| c.defaults.clone())
            .unwrap_or_default();
        self.replace_template_with_defaults(
            component_type_id,
            template,
            settings_block,
            timelines,
            camera,
            defaults,
        )
    }

    pub fn replace_template_with_defaults(
        &mut self,
        component_type_id: TypeId,
        template: ComponentTemplate,
        settings_block: Vec<SettingsBlockElement>,
        timelines: Vec<TimelineDefinition>,
        camera: Option<pax_manifest::LiteralBlockDefinition>,
        defaults: Vec<pax_manifest::defaults::PropertyDefault>,
    ) -> Result<usize, String> {
        if !self.manifest.components.contains_key(&component_type_id) {
            return Err(format!(
                "design-server template update targets missing component {}",
                component_type_id
            ));
        }
        validate_template_references(&self.manifest, &component_type_id, &template)
            .map_err(|err| err.to_string())?;

        // Event-handler descriptors are generated statically from both the
        // component settings block and inline template bindings. Validate the
        // prospective manifest before executing the command so a template-only
        // update cannot require a handler that this cartridge did not compile.
        let mut prospective_manifest = self.manifest.clone();
        let component = prospective_manifest
            .components
            .get_mut(&component_type_id)
            .expect("target component presence was checked above");
        component.template = Some(template.clone());
        component.settings = Some(settings_block.clone());
        component.timelines.clone_from(&timelines);
        component.camera.clone_from(&camera);
        component.defaults.clone_from(&defaults);
        prospective_manifest
            .validate_runtime_capabilities(pax_manifest::pax_runtime_api::SUPPORTS_3D)
            .map_err(str::to_owned)?;
        let prospective_identity =
            runtime_abi_identity(&prospective_manifest).map_err(|err| err.to_string())?;
        if prospective_identity != self.cartridge_abi_identity {
            return Err(
                "design-server template update requires different runtime descriptors".to_string(),
            );
        }

        let command = template::ReplaceTemplateRequest::new(
            component_type_id,
            template,
            settings_block,
            timelines,
            camera,
        );
        let mut command = command;
        command.defaults = Some(defaults);
        let resp = self.execute_command(command)?;
        Ok(resp.get_id())
    }

    pub fn replace_node_subtree(
        &mut self,
        uni: UniqueTemplateNodeIdentifier,
        new_subtree: Option<template::SerializedTemplateNodeSubtree>,
        reload_uni: Option<UniqueTemplateNodeIdentifier>,
    ) -> Result<usize, String> {
        let command = template::ReplaceNodeSubtreeRequest::new(uni, new_subtree, reload_uni);
        let resp = self.execute_command(command)?;
        Ok(resp.get_id())
    }

    pub fn component_has_slots(&self, type_id: &TypeId) -> bool {
        let Some(component) = self.manifest.components.get(type_id) else {
            return false;
        };
        let Some(template) = component.template.as_ref() else {
            return false;
        };
        template.contains_slots()
    }
}

fn manifests_match(left: &PaxManifest, right: &PaxManifest) -> bool {
    // Template node/child maps acquire a new iteration order on the server
    // roundtrip. Compare structured values so map order cannot remount an
    // unchanged scene; arrays (including sibling and setting order) stay ordered.
    // Serialize the manifest itself to retain its structured-map key adapters.
    match (serde_json::to_value(left), serde_json::to_value(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

/// Digest shared by runtimes and project servers for template compatibility.
pub fn runtime_abi_digest(manifest: &PaxManifest) -> Result<String> {
    use sha2::{Digest, Sha256};
    Ok(format!(
        "{:x}",
        Sha256::digest(runtime_abi_identity(manifest)?)
    ))
}

/// Identity of the static runtime descriptors generated for a cartridge.
/// Handler identity models the runtime's first-match lookup: order between
/// distinct names and same-signature duplicates after the first match are
/// irrelevant. Conflicting later signatures remain part of the identity so a
/// template-only update cannot route an event through an incompatible first
/// wrapper. This remains designtime metadata and is deliberately not stored in
/// `PaxManifest` or any release-cartridge representation.
pub fn runtime_abi_identity(manifest: &PaxManifest) -> Result<Vec<u8>> {
    let component_identity = manifest
        .components
        .values()
        .map(|component| {
            (
                &component.type_id,
                component.is_primitive,
                component.is_struct_only_component,
                &component.primitive_instance_import_path,
            )
        })
        .collect::<Vec<_>>();
    let mut type_identity = manifest.type_table.iter().collect::<Vec<_>>();
    type_identity.sort_by(|(left, _), (right, _)| left.cmp(right));

    let handler_identity = generated_handler_identity(manifest)?;

    rmp_serde::to_vec(&(component_identity, type_identity, handler_identity))
        .map_err(|err| anyhow!("failed to identify cartridge ABI: {err}"))
}

/// Mirrors the handler descriptors emitted by cartridge generation without
/// requiring a complete type table. The latter matters for early and test
/// manifests, while the descriptor identity itself depends only on event names
/// and their generated argument types.
fn generated_handler_identity(
    manifest: &PaxManifest,
) -> Result<Vec<(TypeId, Vec<(String, Vec<Option<String>>)>)>> {
    let event_map = manifest.event_to_args_map();
    let mut component_handlers = Vec::new();

    for component in manifest.components.values() {
        if component.is_struct_only_component {
            continue;
        }

        let mut handlers = BTreeMap::new();
        if let Some(settings) = &component.settings {
            for setting in settings {
                if let SettingsBlockElement::Handler(event, targets) = setting {
                    let args_type = event_map
                        .get(event.token_value.as_str())
                        .ok_or_else(|| {
                            anyhow!(
                                "custom handler event {} is not supported in settings blocks",
                                event.token_value
                            )
                        })?
                        .as_ref()
                        .map(|args| format!("Event<{args}>"));
                    for target in targets {
                        record_handler_identity(
                            &mut handlers,
                            clean_handler_name(&target.token_value),
                            args_type.clone(),
                        );
                    }
                }
            }
        }

        if let Some(template) = &component.template {
            for node in template.get_nodes() {
                let Some(settings) = &node.settings else {
                    continue;
                };
                for setting in settings {
                    if let SettingElement::Setting(
                        event,
                        ValueDefinition::EventBindingTarget(target),
                    ) = setting
                    {
                        let args_type = event_map
                            .get(event.token_value.as_str())
                            .and_then(|args| args.as_ref())
                            .map(|args| format!("Event<{args}>"));
                        record_handler_identity(
                            &mut handlers,
                            clean_handler_name(&target.name),
                            args_type,
                        );
                    }
                }
            }
        }

        component_handlers.push((component.type_id.clone(), handlers.into_iter().collect()));
    }

    Ok(component_handlers)
}

fn record_handler_identity(
    handlers: &mut BTreeMap<String, Vec<Option<String>>>,
    name: String,
    args_type: Option<String>,
) {
    let signatures = handlers.entry(name).or_default();
    let differs_from_first = signatures
        .first()
        .map(|first| first != &args_type)
        .unwrap_or(true);

    // Runtime lookup always selects the first descriptor for a name. Repeated
    // descriptors with that same signature are therefore irrelevant, but a
    // later conflicting wrapper must prevent template-only activation.
    if differs_from_first {
        signatures.push(args_type);
    }
}

fn clean_handler_name(name: &str) -> String {
    name.replace("self.", "").replace("this.", "")
}

fn validate_runtime_manifest(manifest: &PaxManifest) -> Result<()> {
    manifest
        .validate_runtime_capabilities(pax_manifest::pax_runtime_api::SUPPORTS_3D)
        .map_err(|error| anyhow!(error))?;
    if !manifest
        .components
        .contains_key(&manifest.main_component_type_id)
    {
        return Err(anyhow!(
            "design-server manifest is missing its main component {}",
            manifest.main_component_type_id
        ));
    }

    for (containing_type_id, component) in &manifest.components {
        let Some(template) = &component.template else {
            continue;
        };
        validate_template_references(manifest, containing_type_id, template)?;
    }

    Ok(())
}

fn validate_template_references(
    manifest: &PaxManifest,
    containing_type_id: &TypeId,
    template: &ComponentTemplate,
) -> Result<()> {
    for node in template.get_nodes() {
        if matches!(
            node.type_id.get_pax_type(),
            pax_manifest::PaxType::If
                | pax_manifest::PaxType::Router
                | pax_manifest::PaxType::Slot
                | pax_manifest::PaxType::Repeat
                | pax_manifest::PaxType::Comment
        ) {
            continue;
        }
        if !manifest.components.contains_key(&node.type_id) {
            return Err(anyhow!(
                "design-server manifest component {} references missing component {}",
                containing_type_id,
                node.type_id
            ));
        }
    }

    Ok(())
}

pub trait Undo {
    fn undo(&mut self, manifest: &mut PaxManifest) -> Result<(), String>;
}

#[derive(Serialize, Deserialize)]
pub enum UndoRedoCommand {
    AddTemplateNodeRequest(Box<template::AddTemplateNodeRequest>),
    RemoveTemplateNodeRequest(Box<template::RemoveTemplateNodeRequest>),
    MoveTemplateNodeRequest(Box<template::MoveTemplateNodeRequest>),
    UpdateTemplateNodeRequest(Box<template::UpdateTemplateNodeRequest>),
    UpdateClassRequest(Box<template::UpdateClassRequest>),
    PasteSubTreeRequest(Box<template::PasteSubTreeRequest>),
    ReplaceTemplateRequest(Box<template::ReplaceTemplateRequest>),
    ReplaceNodeSubtreeRequest(Box<template::ReplaceNodeSubtreeRequest>),
    ConvertToComponentRequest(Box<template::ConvertToComponentRequest>),
    SwapMainComponentRequest(Box<template::SwapMainComponentRequest>),
}

impl UndoRedoCommand {
    fn undo(&mut self, manifest: &mut PaxManifest) -> Result<(), String> {
        match self {
            UndoRedoCommand::MoveTemplateNodeRequest(command) => command.undo(manifest),
            UndoRedoCommand::AddTemplateNodeRequest(command) => command.undo(manifest),
            UndoRedoCommand::RemoveTemplateNodeRequest(command) => command.undo(manifest),
            UndoRedoCommand::UpdateTemplateNodeRequest(command) => command.undo(manifest),
            UndoRedoCommand::UpdateClassRequest(command) => command.undo(manifest),
            UndoRedoCommand::PasteSubTreeRequest(command) => command.undo(manifest),
            UndoRedoCommand::ReplaceTemplateRequest(command) => command.undo(manifest),
            UndoRedoCommand::ReplaceNodeSubtreeRequest(command) => command.undo(manifest),
            UndoRedoCommand::ConvertToComponentRequest(command) => command.undo(manifest),
            UndoRedoCommand::SwapMainComponentRequest(command) => command.undo(manifest),
        }
    }

    fn redo(&mut self, manifest: &mut PaxManifest) -> Result<(), String> {
        match self {
            UndoRedoCommand::AddTemplateNodeRequest(command) => {
                let _ = command.execute(manifest);
            }
            UndoRedoCommand::RemoveTemplateNodeRequest(command) => {
                let _ = command.execute(manifest);
            }
            UndoRedoCommand::MoveTemplateNodeRequest(command) => {
                let _ = command.execute(manifest);
            }
            UndoRedoCommand::UpdateTemplateNodeRequest(command) => {
                let _ = command.execute(manifest);
            }
            UndoRedoCommand::UpdateClassRequest(command) => {
                let _ = command.execute(manifest);
            }
            UndoRedoCommand::PasteSubTreeRequest(command) => {
                let _ = command.execute(manifest);
            }
            UndoRedoCommand::ReplaceTemplateRequest(command) => {
                let _ = command.execute(manifest);
            }
            UndoRedoCommand::ReplaceNodeSubtreeRequest(command) => {
                let _ = command.execute(manifest);
            }
            UndoRedoCommand::ConvertToComponentRequest(command) => {
                let _ = command.execute(manifest);
            }
            UndoRedoCommand::SwapMainComponentRequest(command) => {
                let _ = command.execute(manifest);
            }
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct MoveToComponentEntry {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub id: UniqueTemplateNodeIdentifier,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Hash, Eq)]
pub enum ReloadType {
    /// Camera-only source edits preserve the mounted content and native controls.
    Camera,
    Tree,
    Subtree(UniqueTemplateNodeIdentifier),
    Node(UniqueTemplateNodeIdentifier, Vec<String>),
    // might have both node and class updates in the same transaction, make struct instead?
    // Class(TypeId, String, Vec<String>),
}

impl Interpolatable for SubTrees {}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct SubTrees {
    roots: Vec<TemplateNodeId>,
    children: HashMap<TemplateNodeId, Vec<TemplateNodeId>>,
    nodes: HashMap<TemplateNodeId, TemplateNodeDefinition>,
}

#[derive(Serialize, Deserialize, Clone)]
pub enum MessageType {
    Serialization(String),
    LLMPartial,
    LLMSuccess(ComponentDefinition),
}

impl Interpolatable for MessageType {}
