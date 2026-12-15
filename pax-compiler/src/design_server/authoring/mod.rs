//! Revision-checked transactions on authored template instances.
mod external;
mod source;
#[cfg(test)]
mod tests;
use super::{websocket, AppState};
use actix_web::{web, HttpRequest, HttpResponse};
use pax_manifest::{ComponentTemplate, PaxManifest, TemplateNodeId, ValueDefinition};
use pax_message::authoring::{self, Change, ComponentHints, Reply, Request, Target};
use source::{fingerprint, Patch};
use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

#[derive(Default)]
pub(super) struct Authoring {
    pub(super) key: String,
    history: VecDeque<Record>,
    checkpoints: VecDeque<external::Checkpoint>,
}
struct Record {
    id: String,
    request_hash: String,
    reply: Reply,
    inverse: Option<(PathBuf, String, Patch)>,
}

impl Authoring {
    fn record(
        &mut self,
        id: String,
        request_hash: String,
        reply: Reply,
        inverse: Option<(PathBuf, String, Patch)>,
    ) -> Reply {
        if self.history.len() >= 128 {
            self.history.pop_front();
        }
        self.history.push_back(Record {
            id,
            request_hash,
            reply: reply.clone(),
            inverse,
        });
        reply
    }

    pub fn publish(
        &mut self,
        registry: &Path,
        project: &Path,
        port: u16,
    ) -> std::io::Result<tempfile::TempPath> {
        self.key.clear();
        let path = authoring::credential_file(registry, port);
        let dir = path.parent().expect("authoring directory");
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.recursive(true).create(dir)?;
        let key = format!(
            "{:032x}{:032x}",
            rand::random::<u128>(),
            rand::random::<u128>()
        );
        let staged = NamedTempFile::new_in(dir)?;
        serde_json::to_writer(
            &staged,
            &authoring::LocalGrant {
                project: project.canonicalize()?,
                secret: key.clone(),
            },
        )?;
        staged.persist(&path)?;
        let grant = tempfile::TempPath::try_from_path(path)?;
        self.key = key;
        Ok(grant)
    }
}

pub(super) fn authorized(req: &HttpRequest, state: &AppState) -> bool {
    req.peer_addr().is_some_and(|p| p.ip().is_loopback())
        && req
            .headers()
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .is_some_and(|v| !v.is_empty() && v == state.authoring.lock().unwrap().key)
}

pub(super) async fn handle(
    req: HttpRequest,
    state: web::Data<AppState>,
    body: web::Json<Request>,
) -> HttpResponse {
    if !authorized(&req, &state) {
        return HttpResponse::Forbidden().finish();
    }
    match web::block(move || transact(&state, body.into_inner())).await {
        Ok(Ok(reply)) => HttpResponse::Ok().json(reply),
        Ok(Err(message)) => HttpResponse::Conflict().json(Reply::Failed { message }),
        Err(_) => HttpResponse::InternalServerError().json(Reply::Failed {
            message: "The source edit could not finish.".into(),
        }),
    }
}

pub(super) fn hints(project: &Path) -> Result<BTreeMap<String, ComponentHints>, String> {
    let raw = fs::read_to_string(project.join("Cargo.toml")).map_err(|e| e.to_string())?;
    let cargo: toml::Value = toml::from_str(&raw).map_err(|e| e.to_string())?;
    let Some(inspector) = cargo
        .get("package")
        .and_then(|p| p.get("metadata"))
        .and_then(|m| m.get("pax"))
        .and_then(|p| p.get("inspector"))
    else {
        return Ok(BTreeMap::new());
    };
    let entries: BTreeMap<String, ComponentHints> = inspector
        .clone()
        .try_into()
        .map_err(|e: toml::de::Error| format!("Invalid inspector metadata: {e}"))?;
    for (kind, hints) in &entries {
        for (name, h) in &hints.properties {
            if h.min
                .into_iter()
                .chain(h.max)
                .chain(h.step)
                .any(|n| !n.is_finite())
                || h.min.zip(h.max).is_some_and(|(a, b)| a >= b)
                || h.step.is_some_and(|s| s <= 0.)
            {
                return Err(format!("Invalid numeric range for {kind}.{name}"));
            }
        }
    }
    Ok(entries)
}

fn unique_component<'a>(manifest: &'a PaxManifest, name: &str) -> Option<&'a pax_manifest::TypeId> {
    let mut ids = manifest
        .components
        .keys()
        .filter(|id| id.get_pascal_identifier().as_deref() == Some(name));
    let id = ids.next()?;
    ids.next().is_none().then_some(id)
}

// Inserting an ancestor of the containing component would make mounting recurse.
fn can_wrap(manifest: &PaxManifest, owner: &pax_manifest::TypeId, effect: &str) -> bool {
    let Some(id) = unique_component(manifest, effect) else {
        return false;
    };
    let mut pending = vec![id];
    let mut seen = HashSet::new();
    while let Some(id) = pending.pop() {
        if id == owner {
            return false;
        }
        if seen.insert(id) {
            if let Some(t) = manifest
                .components
                .get(id)
                .and_then(|c| c.template.as_ref())
            {
                pending.extend(t.get_nodes().into_iter().map(|n| &n.type_id));
            }
        }
    }
    true
}

struct Document<'a> {
    path: PathBuf,
    text: String,
    owner: &'a pax_manifest::TypeId,
    template: &'a ComponentTemplate,
    kind: &'a pax_manifest::TypeId,
}

fn template_source<'a>(
    project: &Path,
    manifest: &'a PaxManifest,
    name: &str,
) -> Result<(&'a pax_manifest::TypeId, &'a ComponentTemplate, PathBuf), String> {
    let (owner, template) = manifest
        .components
        .iter()
        .find(|(id, _)| id.to_string() == name)
        .and_then(|(id, c)| Some((id, c.template.as_ref()?)))
        .ok_or("The containing component has changed.")?;
    let source = template
        .get_file_path()
        .ok_or("This component has no editable .pax template.")?;
    let path = super::resolve_restored_pax_source_path(project, &source);
    Ok((owner, template, path))
}

fn document<'a>(
    project: &Path,
    manifest: &'a PaxManifest,
    target: &Target,
) -> Result<Document<'a>, String> {
    let (owner, template, path) = template_source(project, manifest, &target.owner)?;
    let def = template
        .get_node(&TemplateNodeId::build(target.node))
        .ok_or("The selected instance has changed.")?;
    if def.type_id.get_pascal_identifier().as_deref() != Some(&target.kind) {
        return Err("The selected instance has changed.".into());
    }
    let path = path.canonicalize().map_err(|e| e.to_string())?;
    if !path.starts_with(project) || path.extension().and_then(|e| e.to_str()) != Some("pax") {
        return Err("This template belongs to a dependency. Open its project to edit it.".into());
    }
    let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
    Ok(Document {
        path,
        text,
        owner,
        template,
        kind: &def.type_id,
    })
}

// A write can reach disk before the watcher updates the preview. Even the same
// tag at the same offset may now be a sibling with a different subtree.
fn checked_template(
    project: &Path,
    manifest: &PaxManifest,
    owner: &pax_manifest::TypeId,
    path: &Path,
    text: &str,
) -> Result<ComponentTemplate, String> {
    let path = path.to_str().ok_or("Unsupported source path")?;
    let update = websocket::parse_pax_source_update(manifest, path, text, project)?;
    let normalized = |component: &pax_manifest::ComponentDefinition| {
        let mut component = pax_manifest::program_ir::ProgramComponent::from(component);
        let template = component
            .template
            .as_mut()
            .ok_or("Missing component template")?;
        // Program IR strips token positions but retains the tag locations.
        // Formatting alone can shift those, so edit using the fresh parse.
        for node in template.get_nodes_mut() {
            node.selector_info.source_location = None;
        }
        if component.settings.as_ref().is_some_and(Vec::is_empty) {
            component.settings = None;
        }
        serde_json::to_value(component).map_err(|e| e.to_string())
    };
    let mounted = &manifest.components[owner];
    let mut disk = mounted.clone();
    // An external edit may affect only a selector, timeline or default.
    // Comparing the node tree alone would miss a pending change to those.
    disk.template = Some(update.new_template);
    disk.settings = Some(update.settings_block);
    disk.timelines = update.timelines;
    disk.defaults = update.defaults;
    disk.camera = update.camera;
    if update.type_id != *owner || normalized(mounted)? != normalized(&disk)? {
        return Err(
            "The file changed before the preview reloaded. Select the instance again.".into(),
        );
    }
    Ok(disk.template.unwrap())
}

fn parse_value(value: &str) -> Result<ValueDefinition, String> {
    std::panic::catch_unwind(|| pax_manifest::utils::parse_value(value))
        .map_err(|_| "Invalid Pax value")?
        .map_err(|_| "Enter a valid Pax literal or start a formula with =.")?
        .ok_or_else(|| "Empty value".into())
}

pub(super) fn entry(
    raw: &str,
    ty: &str,
    hint: Option<&authoring::PropertyHint>,
) -> Result<String, String> {
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > 8192 {
        return Err("Enter a literal or a formula.".into());
    }
    if let Some(binding) = raw.strip_prefix("bind:") {
        let name = binding.strip_prefix("self.").unwrap_or(binding);
        if !name.is_empty()
            && name
                .chars()
                .enumerate()
                .all(|(i, c)| c == '_' || c.is_alphabetic() || (i > 0 && c.is_ascii_digit()))
        {
            return Ok(raw.into());
        }
        return Err("Enter a property name after bind:.".into());
    }
    let value = if let Some(formula) = raw.strip_prefix('=') {
        format!("{{{formula}}}")
    } else if ty == "String" && !raw.starts_with('"') {
        serde_json::to_string(raw).map_err(|e| e.to_string())?
    } else if ty == "Color" && raw.starts_with('#') {
        let hex = raw.trim_start_matches('#');
        if !matches!(hex.len(), 6 | 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Enter #RRGGBB or #RRGGBBAA.".into());
        }
        let bytes = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect::<Vec<_>>();
        match bytes.as_slice() {
            [r, g, b] => format!("rgb({r}, {g}, {b})"),
            [r, g, b, a] => format!("rgba({r}, {g}, {b}, {a})"),
            _ => unreachable!(),
        }
    } else {
        raw.to_string()
    };
    let parsed = parse_value(&value)?;
    if raw.starts_with('=') {
        if !matches!(
            parsed,
            ValueDefinition::Expression(_) | ValueDefinition::Identifier(_)
        ) {
            return Err("Enter a valid Pax expression after =.".into());
        }
        return Ok(value);
    }
    use pax_manifest::pax_runtime_api::PaxValue;
    match &parsed {
        ValueDefinition::LiteralValue(v) => {
            let valid = match ty {
                "f64" | "f32" | "Numeric" => matches!(v, PaxValue::Numeric(_)),
                "bool" => matches!(v, PaxValue::Bool(_)),
                "Color" => matches!(v, PaxValue::Color(_)),
                "String" => matches!(v, PaxValue::String(_)),
                _ => true,
            };
            if !valid {
                return Err(format!("Enter a {ty} value."));
            }
        }
        ValueDefinition::List(_)
        | ValueDefinition::Block(_)
        | ValueDefinition::Gradient(_)
        | ValueDefinition::Timeline(_)
        | ValueDefinition::Transition(_) => {}
        _ => return Err("Use = to enter a formula.".into()),
    }
    if let Some(h) = hint {
        if !h.choices.is_empty() && !h.choices.contains(&value) {
            return Err("Choose a listed value.".into());
        }
        if let Ok(n) = value.parse::<f64>() {
            if !n.is_finite()
                || h.min.is_some_and(|min| n < min)
                || h.max.is_some_and(|max| n > max)
            {
                return Err("The value is outside the declared range.".into());
            }
        }
    }
    Ok(value)
}

fn transform(
    tag: &source::Tag,
    settings: &BTreeMap<String, String>,
    duplicate: bool,
    config: &ComponentHints,
) -> Result<Patch, String> {
    use pax_manifest::pax_runtime_api::{PaxValue, Rotation, Size};
    use ValueDefinition::LiteralValue;
    if settings.is_empty() && !duplicate {
        return Err("A transform needs at least one setting.".into());
    }
    let inline = tag.settings();
    let mut edits = Vec::new();
    for (name, value) in settings {
        if !matches!(name.as_str(), "x" | "y" | "width" | "height" | "rotate") {
            return Err(format!("A transform cannot change {name}."));
        }
        let hint = config.properties.get(name);
        if hint.is_some_and(|h| h.hidden) {
            return Err("The author has hidden this property.".into());
        }
        if inline
            .get(name)
            .is_some_and(|v| !matches!(parse_value(v), Ok(LiteralValue(_))))
        {
            return Err(format!(
                "{name} is bound to a formula. Edit it in the inspector."
            ));
        }
        let value = value.trim();
        let number = match parse_value(value)? {
            LiteralValue(PaxValue::Percent(n)) => n.0,
            LiteralValue(PaxValue::Size(Size::Pixels(n))) if name != "rotate" => n,
            LiteralValue(PaxValue::Rotation(Rotation::Degrees(n) | Rotation::Radians(n)))
                if name == "rotate" =>
            {
                n
            }
            _ => return Err(format!("Invalid transform literal for {name}.")),
        }
        .to_float();
        if !number.is_finite()
            || hint.is_some_and(|h| {
                h.min.is_some_and(|min| number < min)
                    || h.max.is_some_and(|max| number > max)
                    || !h.choices.is_empty() && !h.choices.iter().any(|c| c == value)
            })
        {
            return Err(format!(
                "The value for {name} is outside the declared range."
            ));
        }
        edits.push(tag.setting(name, value.to_owned())?);
    }
    tag.transform(edits, duplicate)
}

fn mask_nodes(
    manifest: &PaxManifest,
    doc: &Document,
    template: &ComponentTemplate,
    content: &Target,
    tag: &source::Tag,
    mask: &Target,
) -> Result<Patch, String> {
    if content.owner != mask.owner || content.stamp != mask.stamp {
        return Err("Select both mask elements in the same component and revision.".into());
    }
    if content.node == mask.node {
        return Err("Mask needs two distinct authored elements.".into());
    }
    let mask_id = TemplateNodeId::build(mask.node);
    let node = template
        .get_node(&mask_id)
        .filter(|n| n.type_id.get_pascal_identifier().as_deref() == Some(&mask.kind))
        .ok_or("The mask source has changed. Select it again.")?;
    let location = node
        .selector_info
        .source_location
        .as_ref()
        .ok_or("The mask source has no authored position.")?;
    if !manifest.components.contains_key(doc.kind)
        || !manifest.components.contains_key(&node.type_id)
    {
        return Err("Both mask elements must be compiled components.".into());
    }

    // A full-size identity wrapper preserves the existing child layout space.
    // Do not change cell counts, slotted content or measurement in auto layouts.
    let mut parent = template.get_parent(&mask_id);
    if parent != template.get_parent(&TemplateNodeId::build(content.node)) {
        return Err("Mask needs two siblings under the same parent.".into());
    }
    while let Some(id) = parent {
        let ancestor = template
            .get_node(&id)
            .ok_or("The mask parent has changed.")?;
        let primitive = manifest
            .components
            .get(&ancestor.type_id)
            .and_then(|component| component.primitive_instance_import_path.as_deref());
        let sized = ["width", "height"].iter().all(|&name| {
            ancestor.settings.iter().flatten().any(|setting| {
                matches!(setting, pax_manifest::SettingElement::Setting(key, _) if key.token_value == name)
            })
        });
        if !sized
            || !matches!(
                primitive,
                Some("pax_std::core::group::GroupInstance" | "pax_std::core::frame::FrameInstance")
            )
        {
            return Err("Mask needs siblings at the template root or inside Groups or Frames with explicit width and height.".into());
        }
        parent = template.get_parent(&id);
    }

    // Match the design server's per-template tag resolution. An application
    // may have used the name Mask for a different component or alias.
    let aliases = manifest.components[doc.owner]
        .default_source
        .as_ref()
        .map(|source| &source.tags);
    let mask_type = aliases
        .and_then(|names| names.get("Mask"))
        .or_else(|| unique_component(manifest, "Mask"));
    if mask_type
        .and_then(|id| manifest.components.get(id))
        .and_then(|component| component.primitive_instance_import_path.as_deref())
        != Some("pax_std::core::mask::MaskInstance")
    {
        return Err("The standard Mask must be available in this template. Include Mask in the project and rebuild.".into());
    }
    tag.mask(location, |name| {
        name == mask.kind || aliases.and_then(|names| names.get(name)) == Some(&node.type_id)
    })
}

// Use the new parser's node identity. Template IDs are local to one template
// and the source may contain several indistinguishable siblings.
fn selection_at(
    template: &ComponentTemplate,
    text: &str,
    offset: usize,
) -> Result<(usize, String), String> {
    let (line, column) = pax_language::Span::new(text, offset, offset)
        .ok_or("Invalid selection position.")?
        .start_pos()
        .line_col();
    template
        .get_ids()
        .into_iter()
        .find_map(|id| {
            let node = template.get_node(id)?;
            let location = node.selector_info.source_location.as_ref()?;
            if location.start_line_col != (line - 1, column - 1) {
                return None;
            }
            Some((id.as_usize(), node.type_id.get_pascal_identifier()?))
        })
        .ok_or_else(|| "The transformed instance has no source position.".into())
}

fn check_formula_scope(
    formula: &str,
    manifest: &PaxManifest,
    doc: &Document,
    node: usize,
    expected_type: &pax_manifest::TypeId,
) -> Result<(), String> {
    use pax_language::interpreter::{PaxExpression, PaxPrimary};
    let expr =
        pax_language::interpreter::parse_pax_expression(formula).map_err(|err| err.to_string())?;
    let info = pax_manifest::ExpressionInfo::new(expr);
    let props = manifest.get_all_component_property_definitions(doc.owner);
    let mut locals = HashSet::new();
    let mut parent = doc.template.get_parent(&TemplateNodeId::build(node));
    while let Some(id) = parent {
        if let Some(predicate) = doc
            .template
            .get_node(&id)
            .and_then(|n| n.control_flow_settings.as_ref())
            .and_then(|c| c.repeat_predicate_definition.as_ref())
        {
            locals.extend(predicate.get_symbols());
        }
        parent = doc.template.get_parent(&id);
    }
    for dep in &info.dependencies {
        if !dep.starts_with('@') && !locals.contains(dep) && !props.iter().any(|p| &p.name == dep) {
            return Err(format!(
                "Unknown property {dep} in the containing component."
            ));
        }
    }
    if let PaxExpression::Primary(e) = &info.expression {
        if let PaxPrimary::Identifier(id, accessors) = e.as_ref() {
            if accessors.is_empty() && !locals.contains(&id.name) {
                if let Some(source) = props.iter().find(|p| p.name == id.name) {
                    let scalar = |ty: &pax_manifest::TypeId| match ty
                        .get_pascal_identifier()
                        .unwrap_or_else(|| ty.to_string())
                        .as_str()
                    {
                        "f32" | "f64" | "Numeric" | "i8" | "i16" | "i32" | "i64" | "u8" | "u16"
                        | "u32" | "u64" | "usize" | "isize" => Some("number"),
                        "Color" => Some("color"),
                        "bool" => Some("boolean"),
                        "String" => Some("string"),
                        _ => None,
                    };
                    if scalar(&source.type_id)
                        .zip(scalar(expected_type))
                        .is_some_and(|(a, b)| a != b)
                    {
                        return Err(format!("{} is incompatible with this property.", id.name));
                    }
                }
            }
        }
    }
    Ok(())
}

fn transact(state: &web::Data<AppState>, request: Request) -> Result<Reply, String> {
    if !state.pax_hot_reload_enabled() {
        return Err("Start this project with template reload enabled to edit it.".into());
    }
    // The same barrier serializes classic source updates, filesystem watching and revision activation.
    let _barrier = state.source_update_lock.lock().unwrap();
    let mut ledger = state.authoring.lock().unwrap();
    ledger.checkpoints.retain(external::Checkpoint::fresh);
    let id = match &request {
        Request::Commit { id, .. }
        | Request::Undo { id, .. }
        | Request::RecordExternal { id, .. } => Some(id.clone()),
        Request::Describe { .. } | Request::Checkpoint { .. } => None,
    };
    let hash = fingerprint(&serde_json::to_string(&request).map_err(|e| e.to_string())?);
    if let Some(id) = &id {
        if id.is_empty() || id.len() > 128 {
            return Err("Invalid edit identifier".into());
        }
        if let Some(old) = ledger.history.iter().find(|e| &e.id == id) {
            if old.request_hash != hash {
                return Err("This edit identifier has already been used.".into());
            }
            return Ok(old.reply.clone());
        }
    }
    let root = state
        .userland_project_root
        .lock()
        .unwrap()
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let (stamp, manifest) = state
        .revisions
        .lock()
        .unwrap()
        .active_manifest_snapshot()
        .ok_or("The project manifest is not ready.")?;
    let (path, text, patch) = match &request {
        Request::Checkpoint {
            owner,
            stamp: expected,
        } => {
            if stamp.logic_revision_id != expected.logic
                || stamp.template_version != expected.version
            {
                return Err("The project has a newer revision. Refresh the preview first.".into());
            }
            let generation = state.revisions.lock().unwrap().mutation_generation();
            return ledger.checkpoint(&root, &manifest, owner, expected, generation);
        }
        Request::RecordExternal {
            id,
            ticket,
            before,
            after,
        } => {
            let inverse =
                ledger.external_inverse(state, &root, &manifest, ticket, before, after)?;
            let reply = Reply::Saved {
                edit: Some(id.clone()),
                selection: None,
                restored: None,
            };
            return Ok(ledger.record(id.clone(), hash, reply, Some(inverse)));
        }
        Request::Describe { target } | Request::Commit { target, .. } => {
            if stamp.logic_revision_id != target.stamp.logic
                || stamp.template_version != target.stamp.version
            {
                return Err("The project has a newer revision. Select the instance again.".into());
            }
            let doc = document(&root, &manifest, target)?;
            let version = fingerprint(&doc.text);
            if let Request::Commit { source_version, .. } = &request {
                if *source_version != version {
                    return Err(
                        "The file changed since this edit began. Your draft has not been saved."
                            .into(),
                    );
                }
            }
            let template = checked_template(&root, &manifest, doc.owner, &doc.path, &doc.text)?;
            let node = template
                .get_node(&TemplateNodeId::build(target.node))
                .ok_or("The selected instance has changed.")?;
            let location = node
                .selector_info
                .source_location
                .as_ref()
                .ok_or("This instance has no source position.")?;
            let aliases = manifest.components[doc.owner]
                .default_source
                .as_ref()
                .map(|source| &source.tags);
            let tag = source::tag(&doc.text, location, |name| {
                name == target.kind || aliases.and_then(|tags| tags.get(name)) == Some(doc.kind)
            })?;
            let mut hints = hints(&root)?;
            let declared_effects: Vec<_> = hints
                .iter()
                .filter(|(name, h)| h.effect && can_wrap(&manifest, doc.owner, name))
                .map(|(name, _)| name.clone())
                .collect();
            let effects: Vec<_> = declared_effects
                .iter()
                .filter(|name| {
                    let accepts = &hints[*name].applies_to;
                    accepts.is_empty() || accepts.contains(&target.kind)
                })
                .cloned()
                .collect();
            let config = hints.remove(&target.kind).unwrap_or_default();
            let Request::Commit { change, .. } = &request else {
                return Ok(Reply::Described {
                    source_version: version,
                    inline_settings: tag.settings(),
                    body_property: node.body_property.clone(),
                    hints: config.properties,
                    declared_effects,
                    effects,
                });
            };
            let patch = match change {
                Change::Set { property, .. } | Change::Remove { property } => {
                    let prop = manifest
                        .get_all_component_property_definitions(doc.kind)
                        .into_iter()
                        .find(|p| &p.name == property)
                        .filter(|p| {
                            !p.name.starts_with('_') && !matches!(p.name.as_str(), "id" | "class")
                        })
                        .ok_or("This public property is not editable.")?;
                    if node.body_property.as_ref() == Some(property) {
                        return Err("This value is authored in element content. Edit its text in the template.".into());
                    }
                    let hint = config.properties.get(property);
                    if hint.is_some_and(|h| h.hidden) {
                        return Err("The author has hidden this property.".into());
                    }
                    if let Change::Set { entry: raw, .. } = change {
                        let ty = prop
                            .type_id
                            .get_pascal_identifier()
                            .unwrap_or_else(|| prop.type_id.to_string());
                        let value = entry(raw, &ty, hint)?;
                        if let Some(formula) = raw
                            .trim()
                            .strip_prefix('=')
                            .or_else(|| raw.trim().strip_prefix("bind:"))
                        {
                            check_formula_scope(
                                formula.trim(),
                                &manifest,
                                &doc,
                                target.node,
                                &prop.type_id,
                            )?;
                        }
                        Patch::single(tag.setting(property, value)?)
                    } else {
                        Patch::single(tag.remove(property, &doc.text)?)
                    }
                }
                Change::Wrap { effect } => {
                    if !effects.contains(effect) {
                        return Err(format!(
                            "{effect} cannot be applied to {} here.",
                            target.kind
                        ));
                    }
                    Patch::single(tag.wrap(&doc.text, effect))
                }
                Change::Mask { mask } => {
                    mask_nodes(&manifest, &doc, &template, target, &tag, mask)?
                }
                Change::Transform {
                    settings,
                    duplicate,
                } => transform(&tag, settings, *duplicate, &config)?,
            };
            (doc.path, doc.text, patch)
        }
        Request::Undo { edit: previous, .. } => {
            let (path, version, inverse) = ledger
                .history
                .iter()
                .find(|r| &r.id == previous)
                .and_then(|r| r.inverse.as_ref())
                .ok_or("This edit is no longer available to undo.")?;
            if external::template_path(&root, path)? != *path {
                return Err("The template path changed after this edit.".into());
            }
            let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
            if fingerprint(&text) != *version {
                return Err(
                    "The file changed after this edit. Undo would overwrite those changes.".into(),
                );
            }
            (path.clone(), text, inverse.clone())
        }
    };
    let (next, reverse) = patch.apply(&text)?;
    let id = id.expect("mutation has an operation id");
    let changed = next != text;
    let mut selection = None;
    let mut restored = None;
    let inverse = if changed {
        let path_str = path.to_str().ok_or("Unsupported source path")?;
        let update = websocket::parse_pax_source_update(&manifest, path_str, &next, &root)?;
        let selected = reverse
            .selection
            .map(|offset| selection_at(&update.new_template, &next, offset))
            .transpose()?;
        let mut staged =
            NamedTempFile::new_in(path.parent().unwrap()).map_err(|e| e.to_string())?;
        staged
            .as_file()
            .set_permissions(
                fs::metadata(&path)
                    .map_err(|e| e.to_string())?
                    .permissions(),
            )
            .map_err(|e| e.to_string())?;
        staged
            .write_all(next.as_bytes())
            .and_then(|_| staged.as_file().sync_all())
            .map_err(|e| e.to_string())?;
        let committed = state.commit_template_transaction(|revisions| {
            let generation = revisions.record_pax_source(path_str.to_owned(), next.clone());
            let committed =
                revisions.commit_template_update(&stamp, Some((path_str, generation)), update)?;
            if external::template_path(&root, &path)? != path
                || fs::read(&path).map_err(|e| e.to_string())? != text.as_bytes()
            {
                return Err("The file changed during the edit. Select the instance again.".into());
            }
            state.expect_watcher_write(&path, &next);
            if let Err(e) = staged.persist(&path) {
                state.cancel_expected_watcher_write(&path);
                return Err(e.to_string());
            }
            Ok(committed)
        })?;
        let stamp = authoring::SourceStamp {
            logic: committed.revision.logic_revision_id,
            version: committed.revision.template_version,
        };
        if matches!(request, Request::Undo { .. }) {
            restored = Some(stamp.clone());
        }
        selection = selected.map(|(node, kind)| Target {
            owner: committed.type_id.to_string(),
            node,
            kind,
            stamp,
        });
        Some((path, fingerprint(&next), reverse))
    } else {
        if let Request::Commit {
            target,
            change: Change::Transform { .. },
            ..
        } = &request
        {
            selection = Some(target.clone());
        }
        None
    };
    if let Request::Undo { edit, .. } = &request {
        if let Some(record) = ledger.history.iter_mut().find(|r| &r.id == edit) {
            record.inverse = None;
        }
    }
    let can_undo = changed && matches!(request, Request::Commit { .. });
    let reply = Reply::Saved {
        edit: can_undo.then(|| id.clone()),
        selection,
        restored,
    };
    if changed {
        // A server-authored change cannot also be an external edit.
        ledger.checkpoints.clear();
    }
    Ok(ledger.record(id, hash, reply, if can_undo { inverse } else { None }))
}
