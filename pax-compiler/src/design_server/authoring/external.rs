//! Register the inverse of a single external template edit after the watcher
//! has already applied it. Neither request in this module writes to disk.
use super::{
    checked_template, source::Edit, template_source, AppState, Authoring, Patch, PaxManifest, Reply,
};
use pax_message::authoring::SourceStamp;
use sha1::{Digest, Sha1};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const MAX_BYTES: u64 = 1024 * 1024;
const MAX_CHECKPOINTS: usize = 4;
const LIFETIME: Duration = Duration::from_secs(240);

pub(super) struct Checkpoint {
    ticket: String,
    created: Instant,
    owner: String,
    path: PathBuf,
    text: String,
    stamp: SourceStamp,
    generation: u64,
}

impl Checkpoint {
    pub(super) fn fresh(&self) -> bool {
        self.created.elapsed() < LIFETIME
    }
}

pub(super) fn template_path(project: &Path, path: &Path) -> Result<PathBuf, String> {
    if !fs::symlink_metadata(path)
        .map_err(|e| e.to_string())?
        .is_file()
    {
        return Err("Expected a regular template file, not a symbolic link.".into());
    }
    let path = path.canonicalize().map_err(|e| e.to_string())?;
    if !path.starts_with(project) || path.extension().and_then(|s| s.to_str()) != Some("pax") {
        return Err("Only .pax templates in this project can be edited.".into());
    }
    Ok(path)
}

fn read_template(path: &Path) -> Result<String, String> {
    let mut text = String::new();
    fs::File::open(path)
        .and_then(|file| file.take(MAX_BYTES + 1).read_to_string(&mut text))
        .map_err(|e| e.to_string())?;
    if text.len() > MAX_BYTES as usize {
        return Err("External edits are limited to templates up to 1 MiB.".into());
    }
    Ok(text)
}

fn snapshot(
    project: &Path,
    manifest: &PaxManifest,
    name: &str,
) -> Result<(PathBuf, String), String> {
    let (owner, _, source) = template_source(project, manifest, name)?;
    let path = template_path(project, &source)?;
    let text = read_template(&path)?;
    checked_template(project, manifest, owner, &path, &text)?;
    Ok((path, text))
}

// The external patch receipt uses Git object IDs. Undo itself uses the
// authoring ledger's normal SHA-256 check against the exact bytes read here.
fn blob_id(text: &str) -> String {
    let mut hash = Sha1::new();
    hash.update(format!("blob {}\0", text.len()));
    hash.update(text.as_bytes());
    format!("{:x}", hash.finalize())
}

impl Authoring {
    pub(super) fn checkpoint(
        &mut self,
        project: &Path,
        manifest: &PaxManifest,
        owner: &str,
        stamp: &SourceStamp,
        generation: u64,
    ) -> Result<Reply, String> {
        let (path, text) = snapshot(project, manifest, owner)?;
        let absolute = path.to_str().ok_or("Unsupported source path")?.to_owned();
        let ticket = format!("{:032x}", rand::random::<u128>());
        if self.checkpoints.len() >= MAX_CHECKPOINTS {
            self.checkpoints.pop_front();
        }
        self.checkpoints.push_back(Checkpoint {
            ticket: ticket.clone(),
            created: Instant::now(),
            owner: owner.to_owned(),
            path,
            text,
            stamp: stamp.clone(),
            generation,
        });
        Ok(Reply::Checkpoint {
            ticket,
            path: absolute,
        })
    }

    pub(super) fn external_inverse(
        &mut self,
        state: &AppState,
        project: &Path,
        manifest: &PaxManifest,
        ticket: &str,
        before: &str,
        after: &str,
    ) -> Result<(PathBuf, String, Patch), String> {
        let index = self
            .checkpoints
            .iter()
            .position(|c| c.ticket == ticket)
            .ok_or("The external edit checkpoint is unavailable or has expired.")?;
        let checkpoint = &self.checkpoints[index];
        // A failed parse also advances the mutation journal. Require both a
        // single source mutation at this path and a single successful reload.
        let generation = {
            let revisions = state.revisions.lock().unwrap();
            let stamp = revisions
                .active_stamp()
                .ok_or("The project manifest is not ready.")?;
            let generation = revisions.mutation_generation();
            if stamp.logic_revision_id != checkpoint.stamp.logic
                || checkpoint.stamp.version.checked_add(1) != Some(stamp.template_version)
                || checkpoint.generation.checked_add(1) != Some(generation)
                || !revisions.pax_mutation_is_current(checkpoint.path.to_str().unwrap(), generation)
            {
                return Err("Expected exactly one reload of the checkpointed template.".into());
            }
            generation
        };
        let (path, current) = snapshot(project, manifest, &checkpoint.owner)?;
        if path != checkpoint.path
            || current == checkpoint.text
            || !blob_id(&checkpoint.text).eq_ignore_ascii_case(before)
            || !blob_id(&current).eq_ignore_ascii_case(after)
        {
            return Err(
                "The external edit does not match the checkpoint or current source.".into(),
            );
        }
        let version = super::fingerprint(&current);
        if template_path(project, &path)? != path || read_template(&path)? != current {
            return Err("The template changed while registering the external edit.".into());
        }
        let checkpoint = self.checkpoints.remove(index).unwrap();
        // Two clients may have checkpointed the same starting point. This
        // reload can produce only one undo entry, regardless of ticket.
        self.checkpoints.retain(|c| c.generation >= generation);
        let inverse = Patch::single(Edit {
            range: 0..current.len(),
            replacement: checkpoint.text,
        });
        Ok((path, version, inverse))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{tests::fixture, transact, web, websocket, Request};
    use super::*;

    fn request(state: &AppState) -> Request {
        let (stamp, manifest) = state
            .revisions
            .lock()
            .unwrap()
            .active_manifest_snapshot()
            .unwrap();
        Request::Checkpoint {
            owner: manifest.main_component_type_id.to_string(),
            stamp: SourceStamp {
                logic: stamp.logic_revision_id,
                version: stamp.template_version,
            },
        }
    }

    fn checkpoint(state: &web::Data<AppState>, file: &Path) -> String {
        let Reply::Checkpoint { ticket, path } = transact(state, request(state)).unwrap() else {
            panic!("expected a checkpoint");
        };
        assert_eq!(Path::new(&path), file.canonicalize().unwrap());
        ticket
    }

    fn reload(state: &web::Data<AppState>, file: &Path, text: &str) {
        fs::write(file, text).unwrap();
        websocket::apply_pax_source_update(state, file.to_str().unwrap(), text).unwrap();
    }

    fn record(ticket: &str, old: &str, new: &str) -> Request {
        Request::RecordExternal {
            id: "external".into(),
            ticket: ticket.to_owned(),
            before: blob_id(old),
            after: blob_id(new),
        }
    }

    fn undo() -> Request {
        Request::Undo {
            id: "restore".into(),
            edit: "external".into(),
        }
    }

    #[test]
    fn a_single_watched_edit_can_be_registered_once_without_rewriting_or_reloading() {
        assert_eq!(blob_id(""), "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391");
        assert_eq!(
            blob_id("<Group/>\n"),
            "8c3ef77b24f6a909474fa02ccb317c2e701e7668"
        );
        for old in ["", "<Group id=old/>\r\n// café\r\n"] {
            let dir = tempfile::tempdir().unwrap();
            let (state, file) = fixture(dir.path(), old);
            let ticket = checkpoint(&state, &file);
            let other = checkpoint(&state, &file);
            let new = "<Group x=10px/>\n";
            reload(&state, &file, new);
            let modified = fs::metadata(&file).unwrap().modified().unwrap();
            let save = record(&ticket, old, new);
            for _ in 0..2 {
                assert!(matches!(transact(&state, save.clone()).unwrap(),
                    Reply::Saved { edit: Some(id), selection: None, restored: None } if id == "external"));
            }
            assert!(transact(&state, record(&ticket, old, "other")).is_err());
            for ticket in [&ticket, &other] {
                let mut second = record(ticket, old, new);
                if let Request::RecordExternal { id, .. } = &mut second {
                    *id = "second".into();
                }
                assert!(transact(&state, second).is_err());
            }
            assert_eq!(fs::read(&file).unwrap(), new.as_bytes());
            assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), modified);
            assert_eq!(state.revisions.lock().unwrap().mutation_generation(), 1);
            assert_eq!(
                state
                    .revisions
                    .lock()
                    .unwrap()
                    .active_stamp()
                    .unwrap()
                    .template_version,
                1
            );
            assert_eq!(state.authoring.lock().unwrap().history.len(), 1);
            assert!(matches!(transact(&state, undo()).unwrap(),
                Reply::Saved { restored: Some(stamp), .. } if stamp.version == 2));
            assert_eq!(fs::read(&file).unwrap(), old.as_bytes());
        }
    }

    #[test]
    fn receipts_must_match_both_whole_blobs_and_the_current_mount() {
        let dir = tempfile::tempdir().unwrap();
        let old = "<Group/>\n";
        let new = "<Group id=one/>\n@settings { #one { x: 10px } }\n";
        let (state, file) = fixture(dir.path(), old);
        let stale = request(&state);
        let ticket = checkpoint(&state, &file);
        let save = record(&ticket, old, new);
        fs::write(&file, new).unwrap();
        assert!(transact(&state, request(&state)).is_err());
        assert!(transact(&state, save.clone()).is_err());
        reload(&state, &file, new);
        assert!(transact(&state, stale).is_err());
        assert!(transact(&state, record(&ticket, "", new)).is_err());
        assert!(transact(&state, record(&ticket, old, "")).is_err());
        let mut abbreviated = save.clone();
        if let Request::RecordExternal { before, .. } = &mut abbreviated {
            before.truncate(8);
        }
        assert!(transact(&state, abbreviated).is_err());
        let pending = new.replace("10px", "20px");
        fs::write(&file, &pending).unwrap();
        assert!(transact(&state, record(&ticket, old, &pending)).is_err());
        assert!(state.authoring.lock().unwrap().history.is_empty());
        fs::write(&file, new).unwrap();
        transact(&state, save).unwrap();
        fs::write(&file, &pending).unwrap();
        assert!(transact(&state, undo()).is_err());
        assert_eq!(fs::read(&file).unwrap(), pending.as_bytes());
    }

    #[test]
    fn a_checkpoint_cannot_span_multiple_mutations_or_a_server_authored_change() {
        let old = "<Group/>\n";
        let new = "<Group x=10px/>\n";
        for invalid in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let (state, file) = fixture(dir.path(), old);
            let ticket = checkpoint(&state, &file);
            let first = if invalid {
                "<Group"
            } else {
                "<Group x=5px/>\n"
            };
            fs::write(&file, first).unwrap();
            assert_eq!(
                websocket::apply_pax_source_update(&state, file.to_str().unwrap(), first).is_err(),
                invalid
            );
            reload(&state, &file, new);
            assert!(transact(&state, record(&ticket, old, new)).is_err());
            assert!(state.authoring.lock().unwrap().history.is_empty());
        }
        let dir = tempfile::tempdir().unwrap();
        let (state, file) = fixture(dir.path(), old);
        let ticket = checkpoint(&state, &file);
        let commit = super::super::tests::commit(&state, "local", "1.0");
        transact(&state, commit).unwrap();
        let current = fs::read_to_string(&file).unwrap();
        assert!(transact(&state, record(&ticket, old, &current)).is_err());
    }

    #[test]
    fn checkpoints_are_bounded_by_size_count_and_age() {
        let dir = tempfile::tempdir().unwrap();
        let (state, file) = fixture(dir.path(), "<Group/>");
        let first = checkpoint(&state, &file);
        for _ in 0..MAX_CHECKPOINTS {
            checkpoint(&state, &file);
        }
        {
            let mut ledger = state.authoring.lock().unwrap();
            assert_eq!(ledger.checkpoints.len(), MAX_CHECKPOINTS);
            assert!(!ledger.checkpoints.iter().any(|c| c.ticket == first));
            for c in &mut ledger.checkpoints {
                c.created -= LIFETIME;
            }
        }
        fs::write(&file, vec![b' '; MAX_BYTES as usize + 1]).unwrap();
        assert!(transact(&state, request(&state))
            .unwrap_err()
            .contains("1 MiB"));
        assert!(state.authoring.lock().unwrap().checkpoints.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_cannot_be_checkpointed_or_substituted_before_undo() {
        let dir = tempfile::tempdir().unwrap();
        let old = "<Group/>";
        let new = "<Group x=10px/>";
        let (state, file) = fixture(dir.path(), old);
        let ticket = checkpoint(&state, &file);
        reload(&state, &file, new);
        transact(&state, record(&ticket, old, new)).unwrap();
        let other = file.with_file_name("other.pax");
        fs::rename(&file, &other).unwrap();
        std::os::unix::fs::symlink(&other, &file).unwrap();
        assert!(transact(&state, request(&state)).is_err());
        assert!(transact(&state, undo()).is_err());
        assert!(file.is_symlink());
        assert_eq!(fs::read(&other).unwrap(), new.as_bytes());
    }
}
