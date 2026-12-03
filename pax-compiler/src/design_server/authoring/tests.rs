use super::*;
use crate::design_server::{tests::watcher_manifest, HotReloadMode};
use pax_manifest::{PropertyDefinition, TypeDefinition, TypeId};

fn fixture(root: &Path, original: &str) -> (web::Data<AppState>, PathBuf) {
    let file = root.join("src/lib.pax");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, original).unwrap();
    fs::write(root.join("Cargo.toml"), "[package.metadata.pax.inspector.Group]\neffect=true\n[package.metadata.pax.inspector.Group.properties]\ndensity={min=0.25,max=3.0,step=0.05}\n").unwrap();
    let mut manifest = watcher_manifest();
    let owner = manifest.main_component_type_id.clone();
    let group = TypeId::build_singleton("Group", Some("Group"));
    for (id, name) in [(owner.clone(), "outer_amp"), (group, "density")] {
        let prop = PropertyDefinition {
            name: name.to_owned(),
            type_id: TypeId::build_primitive("f64"),
            flags: Default::default(),
        };
        manifest.type_table.insert(
            id.clone(),
            TypeDefinition {
                type_id: id,
                inner_iterable_type_id: None,
                property_definitions: vec![prop],
            },
        );
    }
    let update =
        websocket::parse_pax_source_update(&manifest, file.to_str().unwrap(), original, root)
            .unwrap();
    manifest.components.get_mut(&owner).unwrap().template = Some(update.new_template);
    let state = AppState::new(
        PathBuf::new(),
        root.to_owned(),
        manifest,
        None,
        None,
        HotReloadMode::Pax,
        None,
        None,
    )
    .unwrap();
    (web::Data::new(state), file)
}
fn target(state: &AppState) -> Target {
    let (s, m) = state
        .revisions
        .lock()
        .unwrap()
        .active_manifest_snapshot()
        .unwrap();
    let t = m.components[&m.main_component_type_id]
        .template
        .as_ref()
        .unwrap();
    Target {
        owner: m.main_component_type_id.to_string(),
        node: t.get_root()[0].as_usize(),
        kind: "Group".into(),
        stamp: authoring::SourceStamp {
            logic: s.logic_revision_id,
            version: s.template_version,
        },
    }
}
fn commit(state: &web::Data<AppState>, id: &str, raw: &str) -> Request {
    let target = target(state);
    let Reply::Described { source_version, .. } = transact(
        state,
        Request::Describe {
            target: target.clone(),
        },
    )
    .unwrap() else {
        panic!("missing source stamp")
    };
    Request::Commit {
        id: id.to_owned(),
        target,
        source_version,
        change: Change::Set {
            property: "density".into(),
            entry: raw.into(),
        },
    }
}
#[test]
fn setting_retries_formula_undo_and_concurrent_source_edits() {
    let dir = tempfile::tempdir().unwrap();
    let original = "<Group id=morning density=1.2/>\n<Group id=evening density=1.8/>\n";
    let (state, path) = fixture(dir.path(), original);
    let bad = commit(&state, "bad", "=unknown_density");
    assert!(transact(&state, bad)
        .unwrap_err()
        .contains("Unknown property"));
    let bad = commit(&state, "range", "4.1");
    assert!(transact(&state, bad).unwrap_err().contains("range"));
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    let first = commit(&state, "first", "2.5");
    transact(&state, first.clone()).unwrap();
    transact(&state, first).unwrap();
    assert_eq!(target(&state).stamp.version, 1);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        original.replace("1.2", "2.5")
    );
    let formula = commit(&state, "formula", "=outer_amp");
    transact(&state, formula).unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        original.replace("1.2", "{outer_amp}")
    );
    transact(
        &state,
        Request::Undo {
            id: "undo-formula".into(),
            edit: "formula".into(),
        },
    )
    .unwrap();
    transact(
        &state,
        Request::Undo {
            id: "undo-first".into(),
            edit: "first".into(),
        },
    )
    .unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    let old = commit(&state, "drag", "2.1");
    let external = original.replace("1.8", "1.55");
    fs::write(&path, &external).unwrap();
    assert!(transact(&state, old).unwrap_err().contains("file changed"));
    assert_eq!(fs::read_to_string(path).unwrap(), external);
}
#[test]
fn a_wrapper_preserves_a_subtree_and_undo_refuses_an_external_edit() {
    let dir = tempfile::tempdir().unwrap();
    let original = "<Group id=button><Group density=1.0/></Group>\n";
    let (state, path) = fixture(dir.path(), original);
    let mut request = commit(&state, "wrap", "1.5");
    if let Request::Commit { change, .. } = &mut request {
        *change = Change::Wrap {
            effect: "Group".into(),
        };
    }
    transact(&state, request).unwrap();
    let wrapped = fs::read_to_string(&path).unwrap();
    assert!(wrapped.contains(original.trim()));
    let external = wrapped.replace("1.0", "1.25");
    fs::write(&path, &external).unwrap();
    assert!(transact(
        &state,
        Request::Undo {
            id: "undo".into(),
            edit: "wrap".into()
        }
    )
    .unwrap_err()
    .contains("after this edit"));
    assert_eq!(fs::read_to_string(path).unwrap(), external);
}

#[test]
fn controls_accept_colors_booleans_and_only_declared_enum_choices() {
    let hint = authoring::PropertyHint {
        choices: vec!["PoolView::Water".into(), "PoolView::Original".into()],
        ..Default::default()
    };
    assert_eq!(entry("#12AB56", "Color", None).unwrap(), "rgb(18, 171, 86)");
    assert_eq!(
        entry("#12AB5680", "Color", None).unwrap(),
        "rgba(18, 171, 86, 128)"
    );
    assert!(entry("no", "bool", None).is_err());
    assert_eq!(entry("true", "bool", None).unwrap(), "true");
    assert_eq!(
        entry("PoolView::Original", "PoolView", Some(&hint)).unwrap(),
        "PoolView::Original"
    );
    assert!(entry("PoolView::Typo", "PoolView", Some(&hint)).is_err());
}

#[test]
fn effect_compatibility_is_checked_again_on_commit() {
    let dir = tempfile::tempdir().unwrap();
    let original = "<Group/>\n";
    let (state, file) = fixture(dir.path(), original);
    let mut request = commit(&state, "wrap", "1.5");
    if let Request::Commit { change, .. } = &mut request {
        *change = Change::Wrap {
            effect: "Group".into(),
        };
    }
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package.metadata.pax.inspector.Group]\neffect=true\napplies_to=['Rectangle']\n",
    )
    .unwrap();
    let Reply::Described {
        declared_effects,
        effects,
        ..
    } = transact(
        &state,
        Request::Describe {
            target: target(&state),
        },
    )
    .unwrap()
    else {
        panic!("missing effect catalog")
    };
    assert_eq!(declared_effects, ["Group"]);
    assert!(effects.is_empty());
    assert!(transact(&state, request)
        .unwrap_err()
        .contains("cannot be applied"));
    assert_eq!(fs::read_to_string(file).unwrap(), original);
}

#[test]
fn local_authoring_grant_lives_in_the_workstation_registry_and_expires_with_the_server() {
    let project = tempfile::tempdir().unwrap();
    let registry = tempfile::tempdir().unwrap();
    let mut authoring = Authoring::default();
    let key = authoring
        .publish(registry.path(), project.path(), 41999)
        .unwrap();
    let path = authoring::credential_file(registry.path(), 41999);
    let grant: authoring::LocalGrant = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(grant.project, project.path().canonicalize().unwrap());
    assert_eq!(grant.secret, authoring.key);
    assert!(project.path().read_dir().unwrap().next().is_none());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
    }
    assert!(authoring
        .publish(registry.path(), &project.path().join("missing"), 41999)
        .is_err());
    assert!(authoring.key.is_empty());
    drop(key);
    assert!(!path.exists());
}
