//! Revision-checked edits of a property declaration in the owning project.
#[cfg(test)]
mod tests;
use super::{websocket, AppState};
use actix_web::{web, HttpRequest, HttpResponse};
use pax_designtime::messages::RevisionStamp;
use pax_language::{parse_pax_str, Rule};
use pax_manifest::{
    defaults::{
        parsing::{lower, source_block},
        DeclarationRange, DefaultOwner, DefaultSource,
    },
    ComponentDefinition, PaxManifest,
};
#[cfg(test)]
use pax_message::default_authoring as protocol;
use pax_message::default_authoring::{
    Activation, Change, Field, Origin, Reply, Request, SourceStamp,
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, VecDeque},
    fs,
    io::Write,
    ops::Range,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

fn fingerprint(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[derive(Default)]
pub(super) struct Authoring {
    history: VecDeque<Record>,
}

struct Record {
    id: String,
    digest: String,
    reply: Reply,
    inverse: Option<(String, PathBuf, String, Edit)>,
}

struct Edit {
    range: Range<usize>,
    text: String,
}

fn declaration_removal_range(text: &str, tokens: Range<usize>) -> Range<usize> {
    let start = text[..tokens.start].rfind('\n').map_or(0, |i| i + 1);
    let end = text[tokens.end..]
        .find('\n')
        .map_or(text.len(), |i| tokens.end + i + 1);
    if text[start..tokens.start].trim().is_empty() && text[tokens.end..end].trim().is_empty() {
        start..end
    } else {
        tokens
    }
}

pub(super) async fn handle(
    req: HttpRequest,
    state: web::Data<AppState>,
    request: web::Json<Request>,
) -> HttpResponse {
    if !super::authoring::authorized(&req, &state) {
        return HttpResponse::Forbidden().finish();
    }
    match web::block(move || transact(&state, request.into_inner())).await {
        Ok(Ok(reply)) => HttpResponse::Ok().json(reply),
        Ok(Err(message)) => HttpResponse::Conflict().json(Reply::Failed { message }),
        Err(_) => HttpResponse::InternalServerError().json(Reply::Failed {
            message: "source edit interrupted".into(),
        }),
    }
}

struct Document<'a> {
    path: PathBuf,
    text: String,
    version: String,
    source: &'a DefaultSource,
    component: &'a ComponentDefinition,
    ranges: BTreeMap<String, DeclarationRange>,
    insert: Option<usize>,
    end: usize,
}

impl<'a> Document<'a> {
    fn open(manifest: &'a PaxManifest, owner: &str, project: &Path) -> Result<Self, String> {
        let component = manifest
            .components
            .iter()
            .find(|(id, _)| id.to_string() == owner)
            .map(|(_, c)| c)
            .ok_or("unknown declaring type")?;
        let source = component
            .default_source
            .as_ref()
            .ok_or("this type has no source-editable definition in this build")?;
        let path = project
            .join(&source.path)
            .canonicalize()
            .map_err(|e| e.to_string())?;
        let text = fs::read_to_string(&path).map_err(|e| {
            format!(
                "cannot read original declaration in {}: {e}",
                path.display()
            )
        })?;
        let version = fingerprint(text.as_bytes());
        let (ranges, insert, end) = match &source.owner {
            DefaultOwner::Fields { version: compiled } => {
                if compiled != &version {
                    return Err(
                        "Rust source has changed; reopen after rebuilding the owning project"
                            .into(),
                    );
                }
                let ranges = source
                    .fields
                    .iter()
                    .filter_map(|(name, f)| Some((name.clone(), f.declaration.clone()?)))
                    .collect();
                (ranges, None, text.len())
            }
            template => {
                let body = match template {
                    DefaultOwner::Inline {
                        version: compiled,
                        body,
                    } => {
                        if compiled != &version {
                            return Err("inline source has changed; reopen after rebuilding the owning project".into());
                        }
                        body.clone()
                    }
                    _ => 0..text.len(),
                };
                let raw = text.get(body.clone()).ok_or("template span has moved")?;
                let block = source_block(parse_pax_str(Rule::pax_component_definition, raw)?)?;
                let mut entries = block.entries;
                for d in entries.values_mut() {
                    for range in [&mut d.entry, &mut d.value] {
                        range.start += body.start;
                        range.end += body.start;
                    }
                }
                (entries, block.insert.map(|i| i + body.start), body.end)
            }
        };
        Ok(Self {
            path,
            text,
            version,
            source,
            component,
            ranges,
            insert,
            end,
        })
    }

    fn describe(
        &self,
        manifest: &PaxManifest,
        stamp: SourceStamp,
        project: &Path,
    ) -> Result<Reply, String> {
        let mut properties = BTreeMap::new();
        for field in self
            .component
            .get_property_definitions(&manifest.type_table)
            .iter()
            .filter(|f| self.source.fields.contains_key(&f.name))
        {
            let span = self.ranges.get(&field.name);
            let rhs = span
                .map(|s| {
                    self.text
                        .get(s.value.clone())
                        .ok_or("declaration span has moved")
                })
                .transpose()?;
            let origin = if let Some(raw) = rhs {
                let p = parse_pax_str(Rule::default_value_input, raw)?
                    .into_inner()
                    .next()
                    .unwrap();
                if p.into_inner().any(|p| p.as_rule() == Rule::expression_body) {
                    Origin::Formula
                } else {
                    Origin::Literal
                }
            } else {
                Origin::Rust
            };
            properties.insert(
                field.name.clone(),
                Field {
                    property_type: field.type_id.to_string(),
                    read_only_reason: self.source.fields[&field.name]
                        .conditional_declaration
                        .then(|| "Edit the conditional Rust attribute in its source".into()),
                    origin,
                    rgba: if field.type_id.get_pascal_identifier().as_deref() == Some("Color") {
                        rhs.and_then(|raw| {
                            match pax_manifest::utils::parse_value(raw).ok().flatten()? {
                                pax_manifest::ValueDefinition::LiteralValue(
                                    pax_manifest::pax_runtime_api::PaxValue::Color(c),
                                ) => Some(c.to_rgba_0_1().map(|n| (n * 255.).round() as u8)),
                                _ => None,
                            }
                        })
                    } else {
                        None
                    },
                    rhs: rhs.map(str::to_owned),
                    value_range: span.map(|s| s.value.clone()),
                    declaration_range: span.map(|s| s.entry.clone()),
                },
            );
        }
        Ok(Reply::Described {
            owner: self.component.type_id.to_string(),
            path: self.path.to_string_lossy().into_owned(),
            form: match self.source.owner {
                DefaultOwner::Fields { .. } => "field",
                DefaultOwner::Inline { .. } => "inline",
                DefaultOwner::Template => "template",
            }
            .into(),
            stamp,
            source_version: self.version.clone(),
            read_only_reason: (!self.path.starts_with(project))
                .then(|| "Open the declaring project to edit this dependency".into()),
            hints: self.hints(project)?,
            properties,
        })
    }

    fn hints(
        &self,
        project: &Path,
    ) -> Result<BTreeMap<String, pax_message::authoring::PropertyHint>, String> {
        let kind = self
            .component
            .type_id
            .get_pascal_identifier()
            .unwrap_or_default();
        Ok(super::authoring::hints(project)?
            .remove(&kind)
            .unwrap_or_default()
            .properties)
    }

    fn edit(
        &self,
        name: &str,
        change: &Change,
        manifest: &PaxManifest,
        project: &Path,
    ) -> Result<Edit, String> {
        let field = self
            .source
            .fields
            .get(name)
            .ok_or("expected an eligible public property")?;
        if field.conditional_declaration {
            return Err("Edit the conditional Rust attribute in its source".into());
        }
        let span = self.ranges.get(name);
        let normalized;
        let rhs = match change {
            Change::Set(rhs) => rhs.trim(),
            Change::Entry(raw) => {
                let fields = self
                    .component
                    .get_property_definitions(&manifest.type_table);
                let ty = fields
                    .iter()
                    .find(|f| f.name == name)
                    .ok_or("Unknown property")?;
                let label = ty
                    .type_id
                    .get_pascal_identifier()
                    .unwrap_or_else(|| ty.type_id.to_string());
                let hints = self.hints(project)?;
                let hint = hints.get(name);
                if hint.is_some_and(|h| h.hidden) {
                    return Err("This property is hidden in the inspector.".into());
                }
                normalized = super::authoring::entry(raw, &label, hint)?;
                normalized.as_str()
            }
            Change::Remove => {
                return Ok(Edit {
                    range: span
                        .map(|s| declaration_removal_range(&self.text, s.entry.clone()))
                        .unwrap_or(0..0),
                    text: String::new(),
                })
            }
        };
        // Validate the entire prospective graph; it can contain a back edge
        // through a declaration other than the one the editor is changing.
        let mut values = self.text.clone();
        let start = values.len();
        values.push_str(rhs);
        let mut entries = self.ranges.clone();
        entries.insert(
            name.into(),
            DeclarationRange {
                entry: start..values.len(),
                value: start..values.len(),
            },
        );
        lower(
            &values,
            &entries,
            &self.source.fields,
            self.component
                .get_property_definitions(&manifest.type_table),
        )?;
        if let Some(span) = span {
            return Ok(Edit {
                range: span.value.clone(),
                text: rhs.into(),
            });
        }
        let (at, text) = match self.source.owner {
            DefaultOwner::Fields { .. } => {
                let at = field.insert;
                let prefix = self
                    .text
                    .get(..at)
                    .ok_or("field span has moved")?
                    .rsplit('\n')
                    .next()
                    .unwrap_or("");
                let indent: String = prefix
                    .chars()
                    .take_while(|c| matches!(c, ' ' | '\t'))
                    .collect();
                (at, format!("#[pax_default({rhs})]\n{indent}"))
            }
            _ => match self.insert {
                Some(at) => (at, format!("\n    {name}: {rhs}\n")),
                None => (
                    self.end,
                    format!("\n\n@defaults {{\n    {name}: {rhs}\n}}\n"),
                ),
            },
        };
        Ok(Edit {
            range: at..at,
            text,
        })
    }
}

fn transact(state: &web::Data<AppState>, request: Request) -> Result<Reply, String> {
    // All server source writers and revision activation take this barrier.
    let _barrier = state.source_update_lock.lock().unwrap();
    let mut ledger = state.default_authoring.lock().unwrap();
    let id = match &request {
        Request::Describe { .. } => None,
        Request::Commit { id, .. } | Request::Undo { id, .. } => Some(id.clone()),
    };
    let digest = fingerprint(&serde_json::to_vec(&request).map_err(|e| e.to_string())?);
    if let Some(id) = &id {
        if id.is_empty() {
            return Err("missing transaction id".into());
        }
        if let Some(record) = ledger.history.iter().find(|r| &r.id == id) {
            return if record.digest == digest {
                Ok(record.reply.clone())
            } else {
                Err("transaction id already used".into())
            };
        }
    }
    let project = state
        .userland_project_root
        .lock()
        .unwrap()
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let (active, manifest) = state
        .revisions
        .lock()
        .unwrap()
        .active_manifest_snapshot()
        .ok_or("missing active build")?;
    let stamp = SourceStamp {
        logic: active.logic_revision_id.clone(),
        version: active.template_version,
    };
    let (owner, path, old, edit) = match &request {
        Request::Describe { owner } => {
            return Document::open(&manifest, owner, &project)?.describe(&manifest, stamp, &project)
        }
        Request::Commit {
            owner,
            stamp: expected,
            source_version,
            property,
            change,
            ..
        } => {
            if &stamp != expected {
                return Err("active revision changed; describe the definition again".into());
            }
            let doc = Document::open(&manifest, owner, &project)?;
            if &doc.version != source_version {
                return Err("source changed; describe the definition again".into());
            }
            let edit = doc.edit(property, change, &manifest, &project)?;
            if let DefaultOwner::Inline { body, .. } = &doc.source.owner {
                let mut next = doc.text[body.clone()].to_owned();
                if !(edit.text.is_empty() && edit.range.is_empty()) {
                    next.replace_range(
                        edit.range.start - body.start..edit.range.end - body.start,
                        &edit.text,
                    );
                }
                let block = source_block(parse_pax_str(Rule::pax_component_definition, &next)?)?;
                lower(
                    &next,
                    &block.entries,
                    &doc.source.fields,
                    doc.component.get_property_definitions(&manifest.type_table),
                )?;
            }
            (owner.clone(), doc.path, doc.text, edit)
        }
        Request::Undo { edit, .. } => {
            let (owner, path, version, inverse) = ledger
                .history
                .iter()
                .find(|r| r.id == *edit)
                .and_then(|r| r.inverse.as_ref())
                .ok_or("no inverse for this transaction")?;
            let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
            if fingerprint(text.as_bytes()) != *version {
                return Err("source changed since this edit".into());
            }
            (
                owner.clone(),
                path.clone(),
                text,
                Edit {
                    range: inverse.range.clone(),
                    text: inverse.text.clone(),
                },
            )
        }
    };
    if !path.starts_with(&project) || path.canonicalize().map_err(|e| e.to_string())? != path {
        return Err("open the declaring project to edit this file".into());
    }
    let prior = old
        .get(edit.range.clone())
        .ok_or("source range has moved")?;
    let mut next = old.clone();
    next.replace_range(edit.range.clone(), &edit.text);
    let version = fingerprint(next.as_bytes());
    let changed = next != old;
    let activation = if changed {
        save(state, &project, &path, &old, &next, &active, &manifest)?
    } else {
        Activation::Unchanged
    };
    let id = id.unwrap();
    let inverse = (changed && matches!(request, Request::Commit { .. })).then(|| {
        (
            owner,
            path,
            version.clone(),
            Edit {
                range: edit.range.start..edit.range.start + edit.text.len(),
                text: prior.into(),
            },
        )
    });
    let reply = Reply::Saved {
        edit: inverse.as_ref().map(|_| id.clone()),
        source_version: version,
        activation,
    };
    if let Request::Undo { edit, .. } = request {
        if let Some(r) = ledger.history.iter_mut().find(|r| r.id == edit) {
            r.inverse = None;
        }
    }
    if ledger.history.len() >= 128 {
        ledger.history.pop_front();
    }
    ledger.history.push_back(Record {
        id,
        digest,
        reply: reply.clone(),
        inverse,
    });
    Ok(reply)
}

fn save(
    state: &web::Data<AppState>,
    project: &Path,
    path: &Path,
    old: &str,
    next: &str,
    stamp: &RevisionStamp,
    manifest: &PaxManifest,
) -> Result<Activation, String> {
    let source = path.to_str().ok_or("source path is not UTF-8")?;
    let update = match path.extension().and_then(|s| s.to_str()) {
        Some("pax") => Some(websocket::parse_pax_source_update(
            manifest, source, next, project,
        )?),
        Some("rs") => {
            pax_codegen::static_analysis::validate_rust_source(next).map_err(|e| e.to_string())?;
            None
        }
        _ => return Err("expected original .pax or .rs declaration".into()),
    };
    let mut file = NamedTempFile::new_in(path.parent().ok_or("missing source directory")?)
        .map_err(|e| e.to_string())?;
    file.as_file()
        .set_permissions(fs::metadata(path).map_err(|e| e.to_string())?.permissions())
        .map_err(|e| e.to_string())?;
    file.write_all(next.as_bytes()).map_err(|e| e.to_string())?;
    if fs::read(path).map_err(|e| e.to_string())? != old.as_bytes() {
        return Err("source changed while preparing edit".into());
    }
    file.persist(path).map_err(|e| e.to_string())?;
    state.expect_watcher_write(path, next);
    let activation = if let Some(update) = update {
        if state.pax_hot_reload_enabled() {
            let name = websocket::normalized_pax_mutation_path(source, project);
            let generation = state
                .revisions
                .lock()
                .unwrap()
                .record_pax_source(name.clone(), next.into());
            match state.commit_template_update_and_route(stamp, Some((&name, generation)), update) {
                Ok(_) => Activation::TemplateReload,
                Err(err) => {
                    log::warn!("saved {source}; preview activation failed: {err}");
                    Activation::RestartRequired
                }
            }
        } else {
            Activation::RestartRequired
        }
    } else if let Some(managed) = &state.managed {
        managed.invalidate();
        Activation::Rebuild
    } else if state.logic_hot_reload_available() {
        super::schedule_logic_reload(state.clone());
        Activation::Rebuild
    } else {
        Activation::RestartRequired
    };
    super::send_project_file_changed_notification(state);
    Ok(activation)
}
