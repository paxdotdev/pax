use super::*;
use crate::design_server::{tests::watcher_manifest, HotReloadMode};
use pax_manifest::{PropertyDefinition, TypeDefinition, TypeId};

pub(super) fn fixture(root: &Path, original: &str) -> (web::Data<AppState>, PathBuf) {
    fixture_with_manifest(root, original, watcher_manifest())
}

fn fixture_with_manifest(
    root: &Path,
    original: &str,
    mut manifest: PaxManifest,
) -> (web::Data<AppState>, PathBuf) {
    let file = root.join("src/lib.pax");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, original).unwrap();
    fs::write(root.join("Cargo.toml"), "[package.metadata.pax.inspector.Group]\neffect=true\n[package.metadata.pax.inspector.Group.properties]\ndensity={min=0.25,max=3.0,step=0.05}\n").unwrap();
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
    let component = manifest.components.get_mut(&owner).unwrap();
    component.template = Some(update.new_template);
    component.settings = Some(update.settings_block);
    component.timelines = update.timelines;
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
pub(super) fn commit(state: &web::Data<AppState>, id: &str, raw: &str) -> Request {
    change(
        state,
        id,
        target(state),
        Change::Set {
            property: "density".into(),
            entry: raw.into(),
        },
    )
}
fn change(state: &web::Data<AppState>, id: &str, target: Target, change: Change) -> Request {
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
        change,
    }
}

fn gesture(settings: &[(&str, &str)], duplicate: bool) -> Change {
    Change::Transform {
        settings: settings
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        duplicate,
    }
}

fn saved_selection(state: &web::Data<AppState>, request: Request) -> Target {
    let Reply::Saved {
        selection: Some(selected),
        ..
    } = transact(state, request).unwrap()
    else {
        panic!("missing gesture selection")
    };
    assert_eq!(selected.stamp, target(state).stamp);
    selected
}

#[test]
fn a_sibling_swap_before_describe_cannot_retarget_an_edit() {
    for (first, second) in [
        ("<Group id=one/>", "<Group id=two/>"),
        ("<Group x=10px/>", "<Group x=20px/>"),
        (
            "<Group><Group x=10px/></Group>",
            "<Group><Group x=20px/></Group>",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (state, path) = fixture(dir.path(), &format!("{first}\n{second}\n"));
        let selected = target(&state);
        let swapped = format!("{second}\n{first}\n");
        fs::write(&path, &swapped).unwrap();
        for request in [
            Request::Describe {
                target: selected.clone(),
            },
            Request::Commit {
                id: "swap".into(),
                target: selected.clone(),
                source_version: fingerprint(&swapped),
                change: gesture(&[("x", "42px")], false),
            },
        ] {
            assert!(transact(&state, request)
                .unwrap_err()
                .contains("file changed"));
        }
        assert_eq!(fs::read_to_string(path).unwrap(), swapped);
        assert_eq!(target(&state), selected);
    }
}

#[test]
fn formatting_before_describe_uses_fresh_tag_locations() {
    let dir = tempfile::tempdir().unwrap();
    let (state, path) = fixture(dir.path(), "<Group id=one x=10px/>\n<Group id=two/>\n");
    let formatted = "\n  <Group id=one\n    x = 10px />\n  <Group id=two/>\n";
    fs::write(&path, formatted).unwrap();
    let request = change(
        &state,
        "move",
        target(&state),
        gesture(&[("x", "42px")], false),
    );
    saved_selection(&state, request);
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        formatted.replace("10px", "42px")
    );
}

#[test]
fn transform_commits_one_revision_and_undo_preserves_source_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let original = "<Group id=panel x = 25%\n    height=72px density={self.outer_amp} >\n    <!-- É -->\n    <Group x=25%/>\n</Group>\n<Group/>\n";
    let (state, path) = fixture(dir.path(), original);
    let unchanged = change(
        &state,
        "same",
        target(&state),
        gesture(&[("x", "25%")], false),
    );
    assert!(matches!(transact(&state, unchanged).unwrap(),
        Reply::Saved { edit: None, selection: Some(selected), restored: None } if selected == target(&state)));
    assert_eq!(target(&state).stamp.version, 0);
    let request = change(
        &state,
        "gesture",
        target(&state),
        gesture(
            &[
                ("x", "35%"),
                ("y", "-8px"),
                ("width", "129.5px"),
                ("height", "50%"),
                ("rotate", "-22.5deg"),
            ],
            false,
        ),
    );
    let stale = change(
        &state,
        "stale",
        target(&state),
        gesture(&[("x", "45%")], true),
    );
    let selection = saved_selection(&state, request.clone());
    assert_eq!(selection, target(&state));
    assert_eq!(selection.stamp.version, 1);
    assert_eq!(saved_selection(&state, request), selection);
    assert!(transact(&state, stale)
        .unwrap_err()
        .contains("newer revision"));
    let edited = fs::read_to_string(&path).unwrap();
    assert_eq!(
        edited,
        original
            .replace("x = 25%", "x = 35%")
            .replace("height=72px", "height=50%")
            .replace("} >", "} rotate=-22.5deg width=129.5px y=-8px >")
    );
    let restored = saved_selection(
        &state,
        Request::Undo {
            id: "undo".into(),
            edit: "gesture".into(),
        },
    );
    assert_eq!(restored, target(&state));
    assert_eq!(restored.stamp.version, 2);
    assert_eq!(fs::read_to_string(path).unwrap(), original);
}

#[test]
fn gestures_protect_bindings_and_reject_invalid_settings_before_writing() {
    let dir = tempfile::tempdir().unwrap();
    let original = "<Group y={100% - 24px} width=bind:outer_amp x=20px />\n";
    let (state, path) = fixture(dir.path(), original);
    for (name, value) in [
        ("y", "10px"),
        ("width", "99px"),
        ("rotate", "2px"),
        ("height", "2deg"),
        ("height", "=outer_amp"),
        ("height", "1px density=1.2"),
        ("id", "new_id"),
    ] {
        let request = change(
            &state,
            name,
            target(&state),
            gesture(&[("x", "30px"), (name, value)], true),
        );
        let reason = transact(&state, request).unwrap_err();
        if matches!(name, "y" | "width") {
            assert!(reason.contains("formula"), "{reason}");
        }
    }
    assert_eq!(target(&state).stamp.version, 0);
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    let request = change(
        &state,
        "rotate",
        target(&state),
        gesture(&[("rotate", "0.5rad")], false),
    );
    saved_selection(&state, request);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        original.replace("20px", "20px rotate=0.5rad")
    );
    let duplicate = change(&state, "copy", target(&state), gesture(&[], true));
    fs::write(&path, "/* external */\n<Group/>").unwrap();
    assert!(transact(&state, duplicate)
        .unwrap_err()
        .contains("file changed"));
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        "/* external */\n<Group/>"
    );
}

#[test]
fn duplicate_renames_the_subtree_and_copies_local_selectors_in_their_original_scopes() {
    let dir = tempfile::tempdir().unwrap();
    let original = r#"@settings {
    #panel { height: 40px }
    #panel_copy2 { height: 90px }
    if self.outer_amp > 1 {
        #label { width: 120px }
    }
    .shared { width: 80% }
}
<Group id=panel x=12px class="shared">
    <!-- É #panel -->
    <Group id=label density={self.outer_amp}/>
    <Group id="item-name"/>
</Group>
<Group id=panel_copy/>
@timeline {
    duration: 120,
    #label { rotate: { 0%: 0deg, 100%: 45deg } }
}
"#;
    let (state, path) = fixture(dir.path(), original);
    let request = change(
        &state,
        "copy",
        target(&state),
        gesture(&[("x", "32px"), ("y", "16px")], true),
    );
    let selected = saved_selection(&state, request.clone());
    assert_eq!(selected, target(&state));
    assert_eq!(saved_selection(&state, request), selected);
    assert_eq!(selected.stamp.version, 1);
    let Reply::Described {
        inline_settings, ..
    } = transact(&state, Request::Describe { target: selected }).unwrap()
    else {
        panic!("the copy must be editable")
    };
    assert_eq!(inline_settings["id"], "panel_copy3");
    let edited = fs::read_to_string(&path).unwrap();
    assert!(
        edited.contains(
            r#"<Group id=panel_copy3 x=32px class="shared" y=16px>
    <!-- É #panel -->
    <Group id=label_copy density={self.outer_amp}/>
    <Group id="item-name_copy"/>
</Group>
<Group id=panel x=12px class="shared">"#
        ),
        "{edited}"
    );
    assert!(edited.contains("#panel_copy3 { height: 40px }\n    #panel { height: 40px }"));
    assert!(edited.contains("#label_copy { width: 120px }\n        #label { width: 120px }"));
    assert!(edited.contains("#label_copy { rotate: { 0%: 0deg, 100%: 45deg } }"));
    assert_eq!(edited.matches(".shared {").count(), 1);
    let restored = saved_selection(
        &state,
        Request::Undo {
            id: "undo".into(),
            edit: "copy".into(),
        },
    );
    assert_eq!(restored, target(&state));
    assert_eq!(fs::read_to_string(path).unwrap(), original);
}

#[test]
fn duplicate_declines_ambiguous_or_bound_ids_without_mutating_the_original() {
    for original in [
        "<Group id=title><Group id=title/></Group>",
        "<Group><Group id={self.label}/></Group>",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (state, path) = fixture(dir.path(), original);
        let request = change(&state, "copy", target(&state), gesture(&[], true));
        assert!(transact(&state, request).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), original);
        assert_eq!(target(&state).stamp.version, 0);
    }
}

#[test]
fn duplicate_without_movement_targets_the_new_nested_sibling() {
    let dir = tempfile::tempdir().unwrap();
    let original = "<Group>\r\n    <Group/>\r\n    <Group/>\r\n</Group>\r\n";
    let (state, path) = fixture(dir.path(), original);
    let mut child = target(&state);
    child.node = 2;
    let duplicate = change(&state, "copy", child.clone(), gesture(&[], true));
    let selected = saved_selection(&state, duplicate);
    assert_eq!(selected.node, child.node);
    let drag = change(
        &state,
        "move",
        selected,
        gesture(&[("x", "16px"), ("y", "20px")], false),
    );
    saved_selection(&state, drag);
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        "<Group>\r\n    <Group/>\r\n    <Group x=16px y=20px/>\r\n    <Group/>\r\n</Group>\r\n"
    );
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
    let undo = transact(
        &state,
        Request::Undo {
            id: "undo-formula".into(),
            edit: "formula".into(),
        },
    )
    .unwrap();
    assert!(matches!(undo, Reply::Saved {
        selection: None,
        restored: Some(stamp),
        ..
    } if stamp == target(&state).stamp));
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

fn mask_manifest() -> PaxManifest {
    let mut manifest = watcher_manifest();
    for (kind, instance) in [
        ("Mask", "pax_std::core::mask::MaskInstance"),
        ("Frame", "pax_std::core::frame::FrameInstance"),
        ("Group", "pax_std::core::group::GroupInstance"),
        (
            "Rectangle",
            "pax_std::drawing::rectangle::RectangleInstance",
        ),
        ("Path", "pax_std::drawing::path::PathInstance"),
    ] {
        let id = TypeId::build_singleton(kind, Some(kind));
        manifest.components.insert(
            id.clone(),
            pax_manifest::parsing::assemble_primitive_definition(
                "pax_std",
                instance.into(),
                id,
                None,
            ),
        );
    }
    manifest
}

fn named_target(state: &AppState, name: &str) -> Target {
    let (_, manifest) = state
        .revisions
        .lock()
        .unwrap()
        .active_manifest_snapshot()
        .unwrap();
    let template = manifest.components[&manifest.main_component_type_id]
        .template
        .as_ref()
        .unwrap();
    template
        .get_ids()
        .into_iter()
        .find_map(|id| {
            let node = template.get_node(id)?;
            (node.selector_info.id.as_ref()?.token_value == name).then(|| Target {
                node: id.as_usize(),
                kind: node.type_id.get_pascal_identifier().unwrap(),
                ..target(state)
            })
        })
        .unwrap()
}

#[test]
fn mask_reorders_the_pair_in_one_edit_and_undo_restores_source_and_stamp() {
    let dir = tempfile::tempdir().unwrap();
    let prefix = "<Frame width=100% height=100%>\r\n    <Group/>\r\n    ";
    let star = "<Path id=star class=\"cutout\" rotate=30deg/>";
    let strip = "<Group id=strip density={self.outer_amp}><Rectangle x=20%/><!-- Été --></Group>";
    let suffix = "\r\n    <Rectangle/>\r\n</Frame>\r\n@settings { #strip { x: 40px } .cutout { width: 48px } }\r\n";
    let original = format!("{prefix}{star}\r\n    {strip}{suffix}");
    let (state, file) = fixture_with_manifest(dir.path(), &original, mask_manifest());
    let content = named_target(&state, "strip");
    let mask = named_target(&state, "star");
    let request = change(&state, "apply-mask", content, Change::Mask { mask });
    let selection = saved_selection(&state, request.clone());
    assert_eq!(selection.kind, "Mask");
    assert_eq!(selection.stamp.version, 1);
    assert_eq!(saved_selection(&state, request), selection);
    assert!(transact(&state, Request::Describe { target: selection }).is_ok());
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        format!("{prefix}<Mask width=100% height=100%>\r\n        {strip}\r\n        {star}\r\n    </Mask>{suffix}")
    );
    let undo = Request::Undo {
        id: "undo".into(),
        edit: "apply-mask".into(),
    };
    let Reply::Saved {
        restored: Some(stamp),
        ..
    } = transact(&state, undo).unwrap()
    else {
        panic!("undo did not identify the restored revision")
    };
    assert_eq!(stamp.version, 2);
    assert_eq!(stamp, target(&state).stamp);
    assert_eq!(fs::read_to_string(file).unwrap(), original);
}

#[test]
fn a_solid_fill_and_its_mask_are_independent_undo_steps() {
    let dir = tempfile::tempdir().unwrap();
    let original =
        "<Path id=star fill=rgb(255, 183, 38)/><Rectangle id=strip fill=rgb(22, 133, 145)/>";
    let mut manifest = mask_manifest();
    let rectangle = TypeId::build_singleton("Rectangle", Some("Rectangle"));
    manifest.type_table.insert(
        rectangle.clone(),
        TypeDefinition {
            type_id: rectangle,
            inner_iterable_type_id: None,
            property_definitions: vec![PropertyDefinition {
                name: "fill".into(),
                type_id: TypeId::build_vector("pax_engine::api::Fill"),
                flags: Default::default(),
            }],
        },
    );
    let (state, file) = fixture_with_manifest(dir.path(), original, manifest);
    let mask = named_target(&state, "star");
    let content = named_target(&state, "strip");
    saved_selection(
        &state,
        change(&state, "mask", content, Change::Mask { mask }),
    );
    let masked = fs::read_to_string(&file).unwrap();
    let paint = change(
        &state,
        "paint",
        named_target(&state, "strip"),
        Change::Set {
            property: "fill".into(),
            entry: "rgba(199, 24, 84, 128)".into(),
        },
    );
    transact(&state, paint).unwrap();
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        masked.replace("rgb(22, 133, 145)", "rgba(199, 24, 84, 128)")
    );
    for (edit, expected) in [("paint", masked.as_str()), ("mask", original)] {
        let request = Request::Undo {
            id: format!("undo-{edit}"),
            edit: edit.into(),
        };
        transact(&state, request).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), expected);
    }
}

#[test]
fn mask_validates_both_identities_and_refuses_competing_writes() {
    let dir = tempfile::tempdir().unwrap();
    let original = "<Rectangle id=strip/> <Path id=star/>";
    let (state, file) = fixture_with_manifest(dir.path(), original, mask_manifest());
    let content = named_target(&state, "strip");
    let mask = named_target(&state, "star");
    let mut stale = mask.clone();
    stale.stamp.version += 1;
    for invalid in [
        content.clone(),
        stale,
        Target {
            owner: "another".into(),
            ..mask.clone()
        },
        Target {
            kind: "Ellipse".into(),
            ..mask.clone()
        },
        Target {
            node: usize::MAX,
            ..mask.clone()
        },
    ] {
        let request = change(
            &state,
            "invalid",
            content.clone(),
            Change::Mask { mask: invalid },
        );
        assert!(transact(&state, request).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), original);
        assert_eq!(target(&state).stamp.version, 0);
    }
    let request = change(&state, "mask", content, Change::Mask { mask });
    let external = original.replace("star", "planet");
    fs::write(&file, &external).unwrap();
    assert!(transact(&state, request.clone())
        .unwrap_err()
        .contains("file changed"));
    assert_eq!(fs::read_to_string(&file).unwrap(), external);
    fs::write(&file, original).unwrap();
    saved_selection(&state, request);
    let masked = format!("<Mask width=100% height=100%>{original}</Mask>");
    assert_eq!(fs::read_to_string(&file).unwrap(), masked);
    let external = masked.replace("star", "planet");
    fs::write(&file, &external).unwrap();
    let undo = Request::Undo {
        id: "undo".into(),
        edit: "mask".into(),
    };
    assert!(transact(&state, undo)
        .unwrap_err()
        .contains("after this edit"));
    assert_eq!(fs::read_to_string(&file).unwrap(), external);
}

#[test]
fn mask_rejects_unsafe_layouts_and_ambiguous_source_ranges() {
    for original in [
        "<Rectangle id=strip/><Group/><Path id=star/>",
        "<Rectangle id=strip/><!-- keep me --><Path id=star/>",
        "<Group id=strip><Path id=star/></Group>",
        "<Group autosize=true><Rectangle id=strip/><Path id=star/></Group>",
        "<Mask width=100% height=100%><Rectangle id=strip/><Path id=star/></Mask>",
        "for i in 0..5 { <Group width=100% height=100%><Rectangle id=strip/><Path id=star/></Group> }",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (state, file) = fixture_with_manifest(dir.path(), original, mask_manifest());
        let content = named_target(&state, "strip");
        let mask = named_target(&state, "star");
        let request = change(&state, "mask", content, Change::Mask { mask });
        assert!(transact(&state, request).is_err(), "{original}");
        assert_eq!(fs::read_to_string(file).unwrap(), original);
        assert_eq!(target(&state).stamp.version, 0);
    }
}

#[test]
fn mask_requires_the_compiled_standard_primitive() {
    use pax_manifest::defaults::{DefaultOwner, DefaultSource};

    let dir = tempfile::tempdir().unwrap();
    let original = "<Group id=strip/><Group id=star/>";
    let mut shadowed = mask_manifest();
    let owner = shadowed
        .components
        .get_mut(&shadowed.main_component_type_id)
        .unwrap();
    owner.default_source = Some(DefaultSource {
        owner: DefaultOwner::Template,
        path: "src/lib.pax".into(),
        fields: Default::default(),
        tags: BTreeMap::from([(
            "Mask".into(),
            TypeId::build_singleton("Group", Some("Group")),
        )]),
    });
    for manifest in [watcher_manifest(), shadowed] {
        let (state, file) = fixture_with_manifest(dir.path(), original, manifest);
        let content = named_target(&state, "strip");
        let mask = named_target(&state, "star");
        let request = change(&state, "mask", content, Change::Mask { mask });
        assert!(transact(&state, request)
            .unwrap_err()
            .contains("standard Mask"));
        assert_eq!(fs::read_to_string(file).unwrap(), original);
    }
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
