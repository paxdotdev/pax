use super::*;
use actix_web::{test, App};
use pax_codegen::static_analysis::{build_manifest_with_options, BuildManifestOptions};

const RUST: &str = r#"
#[pax] #[primitive("Blank")] pub struct BlankComponent {}
#[pax] #[main] #[file("pool.pax")]
pub struct PoolFloor { pub label: Property<String>, pub density: Property<f64>, pub amplitude: Property<f64>, #[pax(rust)] private_clock: f64 }

pub mod renderer {
    #[pax] #[primitive("SurfaceInstance")]
    pub struct PoolFloorSurface {
        /// Don't move this comment: café.
        pub density: Property<f64>,
        #[pax_default({self.density * 0.65})]
        pub amplitude: Property<f64>,
    }
}
pub use renderer::PoolFloorSurface as WaterSurface;

#[pax] #[inlined(<BlankComponent/> @defaults { amplitude: 0.65 })]
pub struct Inline { pub amplitude: Property<f64> }
"#;
const PAX: &str = "<WaterSurface density={density}/><Inline/>\n\n@defaults {\n    // café\n    amplitude: 0.65,\n    density: 1.0\n}\n";

fn open(dir: &Path) -> web::Data<AppState> {
    let manifest = build_manifest_with_options(dir, BuildManifestOptions::default()).unwrap();
    let state = AppState::new(
        PathBuf::new(),
        dir.to_owned(),
        manifest,
        None,
        None,
        crate::HotReloadMode::Pax,
        None,
        None,
    )
    .unwrap();
    state.authoring.lock().unwrap().key = "test-token".into();
    web::Data::new(state)
}

async fn call(state: &web::Data<AppState>, request: &Request) -> (u16, Reply) {
    let app = test::init_service(
        App::new()
            .app_data(state.clone())
            .route(protocol::ENDPOINT, web::post().to(handle)),
    )
    .await;
    let req = test::TestRequest::post()
        .uri(protocol::ENDPOINT)
        .peer_addr("127.0.0.1:3080".parse().unwrap())
        .insert_header(("authorization", "Bearer test-token"))
        .set_json(request)
        .to_request();
    let response = test::call_service(&app, req).await;
    (
        response.status().as_u16(),
        test::read_body_json(response).await,
    )
}

async fn inspect(
    state: &web::Data<AppState>,
    owner: &str,
) -> (SourceStamp, String, BTreeMap<String, Field>) {
    match call(
        state,
        &Request::Describe {
            owner: owner.into(),
        },
    )
    .await
    {
        (
            200,
            Reply::Described {
                stamp,
                source_version,
                properties,
                ..
            },
        ) => (stamp, source_version, properties),
        other => panic!("describe {owner}: {other:?}"),
    }
}

#[actix_web::test]
async fn edits_reopen_in_the_declaring_source_and_preserve_neighbor_bytes() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("src")).unwrap();
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname='pool-test'\nversion='0.1.0'\nedition='2021'\n[workspace]\n",
    )
    .unwrap();
    let rs = dir.path().join("src/lib.rs");
    let pax = dir.path().join("src/pool.pax");
    for (owner, path, prior, old, value) in [
        (
            "crate::PoolFloor",
            &pax,
            PAX,
            "0.65",
            "{ self.density * 0.50 }",
        ),
        (
            "crate::renderer::PoolFloorSurface",
            &rs,
            RUST,
            "{self.density * 0.65}",
            "{ self.density * 0.50 }",
        ),
        ("crate::Inline", &rs, RUST, "amplitude: 0.65", "0.40"),
    ] {
        fs::write(&rs, RUST).unwrap();
        fs::write(&pax, PAX).unwrap();
        let state = open(dir.path());
        let (stamp, source_version, fields) = inspect(&state, owner).await;
        assert!(!fields.contains_key("private_clock"));
        if path == &pax {
            assert_eq!(fields["density"].rhs.as_deref(), Some("1.0"));
        }
        let span = fields["amplitude"].value_range.clone().unwrap();
        assert!(old.ends_with(&prior[span.clone()]));
        let request = Request::Commit {
            id: "change".into(),
            owner: owner.into(),
            stamp,
            source_version,
            property: "amplitude".into(),
            change: Change::Set(value.into()),
        };
        let saved = call(&state, &request).await;
        assert!(
            matches!(saved, (200, Reply::Saved { edit: Some(_), .. })),
            "{saved:?}"
        );
        assert_eq!(call(&state, &request).await.0, 200);
        let mut expected = prior.to_owned();
        expected.replace_range(span, value);
        assert_eq!(fs::read_to_string(path).unwrap(), expected);
        if path == &pax {
            let (_, active) = state
                .revisions
                .lock()
                .unwrap()
                .active_manifest_snapshot()
                .unwrap();
            let component = &active.components[&active.main_component_type_id];
            assert!(
                component
                    .template
                    .as_ref()
                    .unwrap()
                    .get_nodes()
                    .iter()
                    .any(|node| node.type_id.to_string() == "crate::renderer::PoolFloorSurface"),
                "reload preserves the WaterSurface re-export"
            );
        }
        let reopened = open(dir.path());
        let (stamp, source_version, fields) = inspect(&reopened, owner).await;
        assert_eq!(fields["amplitude"].rhs.as_deref(), Some(value));
        assert_eq!(
            fields["amplitude"].origin,
            if value.starts_with('{') {
                Origin::Formula
            } else {
                Origin::Literal
            }
        );
        let remove = Request::Commit {
            id: "remove".into(),
            owner: owner.into(),
            stamp,
            source_version,
            property: "amplitude".into(),
            change: Change::Remove,
        };
        assert_eq!(call(&reopened, &remove).await.0, 200);
        if path == &pax {
            let line = format!("    amplitude: {value},\n");
            assert!(expected.contains(&line));
            assert_eq!(
                fs::read_to_string(path).unwrap(),
                expected.replace(&line, "")
            );
        }
        let removed = open(dir.path());
        let (stamp, source_version, fields) = inspect(&removed, owner).await;
        assert_eq!(fields["amplitude"].origin, Origin::Rust);
        let insert = Request::Commit {
            id: "insert".into(),
            owner: owner.into(),
            stamp,
            source_version,
            property: "amplitude".into(),
            change: Change::Set("0.70".into()),
        };
        assert_eq!(call(&removed, &insert).await.0, 200);
        assert_eq!(
            inspect(&open(dir.path()), owner).await.2["amplitude"]
                .rhs
                .as_deref(),
            Some("0.70")
        );
        assert_eq!(
            call(
                &removed,
                &Request::Undo {
                    id: "undo".into(),
                    edit: "insert".into()
                }
            )
            .await
            .0,
            200
        );
    }
}

#[actix_web::test]
async fn invalid_edits_and_stale_clients_leave_source_and_active_revision_intact() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("src")).unwrap();
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname='pool-test'\nversion='0.1.0'\nedition='2021'\n[workspace]\n",
    )
    .unwrap();
    fs::write(dir.path().join("src/lib.rs"), RUST).unwrap();
    let path = dir.path().join("src/pool.pax");
    fs::write(&path, PAX).unwrap();
    let state = open(dir.path());
    let owner = "crate::PoolFloor";
    let (stamp, version, _) = inspect(&state, owner).await;
    for (prop, value) in [
        ("amplitude", "{self.amplitude}"),
        ("amplitude", "{@base}"),
        ("amplitude", "{self.label}"),
        ("amplitude", "{density == 1}"),
        ("amplitude", "{true ? 1 : \"water\"}"),
        ("private_clock", "1.0"),
        ("amplitude", "{outer}"),
        ("amplitude", "1.0 garbage"),
        ("amplitude", "\"water\""),
    ] {
        let request = Request::Commit {
            id: "invalid".into(),
            owner: owner.into(),
            stamp: stamp.clone(),
            source_version: version.clone(),
            property: prop.into(),
            change: Change::Set(value.into()),
        };
        assert_eq!(call(&state, &request).await.0, 409, "{prop}: {value}");
        assert_eq!(fs::read_to_string(&path).unwrap(), PAX);
        assert_eq!(inspect(&state, owner).await.0, stamp);
    }
    fs::write(&path, format!("// edited elsewhere\n{PAX}")).unwrap();
    let stale = Request::Commit {
        id: "stale".into(),
        owner: owner.into(),
        stamp,
        source_version: version,
        property: "amplitude".into(),
        change: Change::Remove,
    };
    assert_eq!(call(&state, &stale).await.0, 409);
    assert!(fs::read_to_string(&path)
        .unwrap()
        .starts_with("// edited elsewhere"));
}

#[actix_web::test]
async fn compiler_checks_all_defaults_and_reports_the_cycle_path() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("src")).unwrap();
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname='pool-test'\nversion='0.1.0'\nedition='2021'\n[workspace]\n",
    )
    .unwrap();
    let path = dir.path().join("src/pool.pax");
    let rs = dir.path().join("src/lib.rs");
    for (rust, pax, diagnostic) in [
        (
            RUST.to_owned(),
            "@defaults { amplitude: 1 } @defaults { density: 1 }",
            "duplicate @defaults",
        ),
        (
            RUST.to_owned(),
            "@defaults { amplitude: 1 amplitude: 0 }",
            "duplicate default for amplitude",
        ),
        (
            RUST.to_owned(),
            "@defaults { amplitude: {density} density: {amplitude} }",
            "amplitude → density → amplitude",
        ),
        (
            RUST.to_owned(),
            "@defaults { width: 10px }",
            "expected a declared public property",
        ),
        (
            RUST.replace(
                "pub label: Property<String>",
                "#[pax_default(1)] pub label: Property<String>",
            ),
            "",
            "requires a public property on a primitive or SVG",
        ),
        (
            RUST.replace(
                "#[pax_default({self.density * 0.65})]",
                "#[pax_default(1)] #[pax_default(2)]",
            ),
            "",
            "duplicate #[pax_default]",
        ),
    ] {
        fs::write(&path, format!("<WaterSurface amplitude=9/>\n{pax}")).unwrap();
        fs::write(&rs, rust).unwrap();
        let err = build_manifest_with_options(dir.path(), BuildManifestOptions::default())
            .err()
            .expect("invalid default was accepted");
        assert!(
            format!("{err:?}").contains(diagnostic),
            "{diagnostic}: {err:?}"
        );
    }
}

#[actix_web::test]
async fn adding_a_first_block_is_reversible_and_dependencies_are_read_only() {
    let dir = tempfile::tempdir().unwrap();
    let dependency = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("src")).unwrap();
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname='pool-test'\nversion='0.1.0'\nedition='2021'\n[workspace]\n",
    )
    .unwrap();
    fs::write(dir.path().join("src/lib.rs"), RUST).unwrap();
    let path = dir.path().join("src/pool.pax");
    let original = "<WaterSurface/> // keep café\n";
    fs::write(&path, original).unwrap();
    let owner = "crate::PoolFloor";
    let state = open(dir.path());
    let (stamp, source_version, _) = inspect(&state, owner).await;
    assert_eq!(
        call(
            &state,
            &Request::Commit {
                id: "first".into(),
                owner: owner.into(),
                property: "amplitude".into(),
                stamp,
                source_version,
                change: Change::Set("0.40".into())
            }
        )
        .await
        .0,
        200
    );
    assert_eq!(
        inspect(&open(dir.path()), owner).await.2["amplitude"]
            .rhs
            .as_deref(),
        Some("0.40")
    );
    assert_eq!(
        call(
            &state,
            &Request::Undo {
                id: "undo".into(),
                edit: "first".into()
            }
        )
        .await
        .0,
        200
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    let external = dependency.path().join("pool.pax");
    fs::write(&external, original).unwrap();
    fs::write(
        dir.path().join("src/lib.rs"),
        RUST.replace("pool.pax", external.to_str().unwrap()),
    )
    .unwrap();
    let reader = open(dir.path());
    let (
        status,
        Reply::Described {
            read_only_reason,
            stamp,
            source_version,
            ..
        },
    ) = call(
        &reader,
        &Request::Describe {
            owner: owner.into(),
        },
    )
    .await
    else {
        panic!("missing external definition")
    };
    assert_eq!(status, 200);
    assert!(read_only_reason.is_some());
    assert_eq!(
        call(
            &reader,
            &Request::Commit {
                id: "foreign".into(),
                owner: owner.into(),
                property: "amplitude".into(),
                stamp,
                source_version,
                change: Change::Set("0.88".into())
            }
        )
        .await
        .0,
        409
    );
    assert_eq!(fs::read_to_string(&external).unwrap(), original);
}

#[actix_web::test]
async fn svg_backed_component_edits_its_rust_field_and_preserves_the_svg() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname='svg-inputs'\nversion='0.1.0'\nedition='2021'\n[workspace]\n",
    )
    .unwrap();
    let artwork = r#"<svg viewBox="0 0 10 10"><path d="M0 0L10 10"/></svg>"#;
    fs::write(src.join("mark.svg"), artwork).unwrap();
    let rust = r#"
#[pax] #[primitive("Blank")] pub struct BlankComponent {}
#[pax] #[primitive("GroupInstance")] pub struct Group {}
#[pax] #[primitive("PathInstance")] pub struct Path {}
#[pax] #[main] #[svg("mark.svg")]
pub struct Mark {
    #[pax_default(  0.65  )] pub strength: Property<f64>,
}
"#;
    let path = src.join("lib.rs");
    fs::write(&path, rust).unwrap();
    let state = open(dir.path());
    let owner = "crate::Mark";
    let (
        200,
        Reply::Described {
            form,
            stamp,
            source_version,
            properties,
            ..
        },
    ) = call(
        &state,
        &Request::Describe {
            owner: owner.into(),
        },
    )
    .await
    else {
        panic!("missing SVG definition")
    };
    assert_eq!(form, "field");
    assert_eq!(properties["strength"].rhs.as_deref(), Some("0.65"));
    let request = Request::Commit {
        id: "edit-svg".into(),
        owner: owner.into(),
        property: "strength".into(),
        stamp,
        source_version,
        change: Change::Set("0.25".into()),
    };
    assert_eq!(call(&state, &request).await.0, 200);
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        rust.replace("0.65", "0.25")
    );
    assert_eq!(fs::read_to_string(src.join("mark.svg")).unwrap(), artwork);
    assert_eq!(
        inspect(&open(dir.path()), owner).await.2["strength"]
            .rhs
            .as_deref(),
        Some("0.25")
    );
}

#[actix_web::test]
async fn the_panel_can_edit_a_definition_and_an_aliased_instance_then_reset_and_undo_both() {
    use crate::design_server::authoring;
    use pax_message::authoring as instance;

    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("src")).unwrap();
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname='pool-test'\nversion='0.1.0'\nedition='2021'\n[workspace]\n",
    )
    .unwrap();
    fs::write(dir.path().join("src/lib.rs"), RUST).unwrap();
    let path = dir.path().join("src/pool.pax");
    fs::write(&path, PAX).unwrap();
    let state = open(dir.path());
    let owner = "crate::PoolFloor";
    let (stamp, source_version, initial) = inspect(&state, owner).await;
    assert_eq!(initial["density"].rhs.as_deref(), Some("1.0"));
    let default = Request::Commit {
        id: "definition".into(),
        owner: owner.into(),
        property: "amplitude".into(),
        stamp,
        source_version,
        change: Change::Entry("=self.density * 0.40".into()),
    };
    assert!(matches!(
        call(&state, &default).await,
        (
            200,
            Reply::Saved {
                activation: Activation::TemplateReload,
                ..
            }
        )
    ));
    let (stamp, _, fields) = inspect(&state, owner).await;
    assert_eq!(
        fields["amplitude"].rhs.as_deref(),
        Some("{self.density * 0.40}")
    );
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
    let target = instance::Target {
        owner: owner.into(),
        kind: "PoolFloorSurface".into(),
        node: template.get_root()[0].as_usize(),
        stamp,
    };
    let app = test::init_service(
        App::new()
            .app_data(state.clone())
            .route(instance::ENDPOINT, web::post().to(authoring::handle)),
    )
    .await;
    let instance_call = |op: instance::Request| {
        let request = test::TestRequest::post()
            .uri(instance::ENDPOINT)
            .peer_addr("127.0.0.1:3080".parse().unwrap())
            .insert_header(("authorization", "Bearer test-token"))
            .set_json(op)
            .to_request();
        test::call_and_read_body_json::<_, _, instance::Reply>(&app, request)
    };
    let instance::Reply::Described {
        source_version,
        inline_settings,
        ..
    } = instance_call(instance::Request::Describe {
        target: target.clone(),
    })
    .await
    else {
        panic!("missing instance description")
    };
    assert_eq!(inline_settings["density"], "{density}");
    assert!(matches!(
        instance_call(instance::Request::Commit {
            id: "reset".into(),
            target,
            source_version,
            change: instance::Change::Remove {
                property: "density".into()
            }
        })
        .await,
        instance::Reply::Saved { .. }
    ));
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        PAX.replace("0.65", "{self.density * 0.40}")
            .replace(" density={density}", "")
    );
    assert!(matches!(
        instance_call(instance::Request::Undo {
            id: "undo-reset".into(),
            edit: "reset".into()
        })
        .await,
        instance::Reply::Saved { .. }
    ));
    assert_eq!(
        call(
            &state,
            &Request::Undo {
                id: "undo-definition".into(),
                edit: "definition".into()
            }
        )
        .await
        .0,
        200
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), PAX);
}
