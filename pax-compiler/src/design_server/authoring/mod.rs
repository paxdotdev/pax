//! Revision-checked edits of a single authored setting or wrapping element.
mod source;
#[cfg(test)]
mod tests;
use super::{websocket, AppState};
use actix_web::{web, HttpRequest, HttpResponse};
use pax_manifest::{ComponentTemplate, PaxManifest, TemplateNodeId, ValueDefinition};
use pax_message::authoring::{self, Change, ComponentHints, Reply, Request, Target};
use source::{fingerprint, Edit};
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
}
struct Record {
    id: String,
    request_hash: String,
    reply: Reply,
    inverse: Option<(PathBuf, String, Edit)>,
}

impl Authoring {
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

// Inserting an ancestor of the containing component would make mounting recurse.
fn can_wrap(manifest: &PaxManifest, owner: &pax_manifest::TypeId, effect: &str) -> bool {
    let mut ids = manifest
        .components
        .keys()
        .filter(|id| id.get_pascal_identifier().as_deref() == Some(effect));
    let Some(id) = ids.next() else { return false };
    if ids.next().is_some() {
        return false;
    }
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
fn document<'a>(
    project: &Path,
    manifest: &'a PaxManifest,
    target: &Target,
) -> Result<Document<'a>, String> {
    let (owner, template) = manifest
        .components
        .iter()
        .find(|(id, _)| id.to_string() == target.owner)
        .and_then(|(id, c)| Some((id, c.template.as_ref()?)))
        .ok_or("The containing component has changed.")?;
    let def = template
        .get_node(&TemplateNodeId::build(target.node))
        .ok_or("The selected instance has changed.")?;
    if def.type_id.get_pascal_identifier().as_deref() != Some(&target.kind) {
        return Err("The selected instance has changed.".into());
    }
    let source = template
        .get_file_path()
        .ok_or("This component has no editable .pax template.")?;
    let path = super::resolve_restored_pax_source_path(project, &source)
        .canonicalize()
        .map_err(|e| e.to_string())?;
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
    let parsed = std::panic::catch_unwind(|| pax_manifest::utils::parse_value(&value))
        .map_err(|_| "Invalid Pax value")?
        .map_err(|_| "Enter a valid Pax literal or start a formula with =.")?
        .ok_or("Empty value")?;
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
    let id = match &request {
        Request::Commit { id, .. } | Request::Undo { id, .. } => Some(id.clone()),
        Request::Describe { .. } => None,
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
    let (path, text, edit) = match &request {
        Request::Describe { target } | Request::Commit { target, .. } => {
            if stamp.logic_revision_id != target.stamp.logic
                || stamp.template_version != target.stamp.version
            {
                return Err("The project has a newer revision. Select the instance again.".into());
            }
            let doc = document(&root, &manifest, target)?;
            let node = doc
                .template
                .get_node(&TemplateNodeId::build(target.node))
                .unwrap();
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
            let Request::Commit {
                source_version,
                change,
                ..
            } = &request
            else {
                return Ok(Reply::Described {
                    source_version: fingerprint(&doc.text),
                    inline_settings: tag.settings(),
                    body_property: node.body_property.clone(),
                    hints: config.properties,
                    declared_effects,
                    effects,
                });
            };
            if &fingerprint(&doc.text) != source_version {
                return Err(
                    "The file changed since this edit began. Your draft has not been saved.".into(),
                );
            }
            let edit = match change {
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
                        tag.setting(property, value)?
                    } else {
                        tag.remove(property, &doc.text)?
                    }
                }
                Change::Wrap { effect } => {
                    if !effects.contains(effect) {
                        return Err(format!(
                            "{effect} cannot be applied to {} here.",
                            target.kind
                        ));
                    }
                    tag.wrap(&doc.text, effect)
                }
            };
            (doc.path, doc.text, edit)
        }
        Request::Undo { edit: previous, .. } => {
            let (path, version, inverse) = ledger
                .history
                .iter()
                .find(|r| &r.id == previous)
                .and_then(|r| r.inverse.as_ref())
                .ok_or("This edit is no longer available to undo.")?;
            let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
            if fingerprint(&text) != *version {
                return Err(
                    "The file changed after this edit. Undo would overwrite those changes.".into(),
                );
            }
            (
                path.clone(),
                text,
                Edit {
                    range: inverse.range.clone(),
                    replacement: inverse.replacement.clone(),
                },
            )
        }
    };
    let mut next = text.clone();
    next.replace_range(edit.range.clone(), &edit.replacement);
    let id = id.expect("mutation has an operation id");
    let changed = next != text;
    let inverse = if changed {
        let path_str = path.to_str().ok_or("Unsupported source path")?;
        let update = websocket::parse_pax_source_update(&manifest, path_str, &next, &root)?;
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
        state.commit_template_transaction(|revisions| {
            let generation = revisions.record_pax_source(path_str.to_owned(), next.clone());
            let committed =
                revisions.commit_template_update(&stamp, Some((path_str, generation)), update)?;
            if fs::read(&path).map_err(|e| e.to_string())? != text.as_bytes() {
                return Err("The file changed during the edit. Select the instance again.".into());
            }
            state.expect_watcher_write(&path, &next);
            if let Err(e) = staged.persist(&path) {
                state.cancel_expected_watcher_write(&path);
                return Err(e.to_string());
            }
            Ok(committed)
        })?;
        Some((
            path,
            fingerprint(&next),
            Edit {
                range: edit.range.start..edit.range.start + edit.replacement.len(),
                replacement: text[edit.range].to_string(),
            },
        ))
    } else {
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
    };
    if ledger.history.len() >= 128 {
        ledger.history.pop_front();
    }
    ledger.history.push_back(Record {
        id,
        request_hash: hash,
        reply: reply.clone(),
        inverse: if can_undo { inverse } else { None },
    });
    Ok(reply)
}
