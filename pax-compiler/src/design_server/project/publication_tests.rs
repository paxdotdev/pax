use super::*;
use crate::design_server::{
    tests::watcher_manifest,
    web_socket,
    websocket::tests::{commit_preview_edit, preview_hello, preview_message, preview_state},
};
use actix_web::App;
use futures_util::{SinkExt, StreamExt};
use tokio::time::timeout;

const NATIVE: &str = if cfg!(target_os = "macos") {
    "macos"
} else if cfg!(windows) {
    "windows"
} else {
    "linux"
};

struct Fixture {
    managed: Managed,
    state: Data<AppState>,
    descriptor: ProjectServer,
    attempted: BTreeMap<String, (u64, u64)>,
}

fn product(target: &str, generation: u64, manifest: PaxManifest) -> Result<Product> {
    let directory = tempfile::tempdir()?;
    let artifact = directory.path().join(target);
    fs::create_dir(&artifact)?;
    fs::write(
        artifact.join("split_application.wasm"),
        generation.to_le_bytes(),
    )?;
    Ok(Product {
        manifest,
        artifact,
        staging: Arc::new(Generation::Session(directory)),
        compiled_templates: BTreeSet::new(),
    })
}

impl Fixture {
    fn new() -> Result<Self> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().to_owned();
        let targets = root.join("targets.json");
        fs::write(&targets, serde_json::to_vec(&[NATIVE])?)?;
        fs::create_dir(root.join("src"))?;
        fs::write(root.join("src/lib.pax"), "<Group/>")?;
        let mut context = crate::tests::release_context(true);
        context.is_release = false;
        context.project_path = root.clone();
        let managed = Managed(Arc::new(Builds {
            context,
            targets_file: Some(targets),
            directory,
            preview_key: String::new(),
            first: "web".into(),
            source_generation: Mutex::new(2),
            check_dependencies: Arc::default(),
            targets: Mutex::default(),
            compiled_templates: Mutex::default(),
            artifacts: Mutex::default(),
        }));
        let manifest = watcher_manifest();
        for target in ["web", NATIVE] {
            managed.install(target.into(), product(target, 1, manifest.clone())?, 1);
        }
        let state = preview_state(&root, manifest.clone(), "publication");
        *state.userland_project_root.lock().unwrap() = root.clone();
        let descriptor = ProjectServer {
            activity_ms: None,
            id: "publication".into(),
            project_root: root,
            port: 0,
            cartridge_abi: dev_session::cartridge_abi(&manifest)?,
            template_reload: true,
            provides_instances: true,
            mobile_previews: false,
            builds: managed.builds(),
            instances: Vec::new(),
            launch_id: None,
        };
        Ok(Self {
            managed,
            state,
            descriptor,
            attempted: BTreeMap::new(),
        })
    }

    fn run(&mut self, build: impl FnMut(&str, u64) -> Result<Product>) -> Result<()> {
        self.managed.tick(
            &self.state,
            &mut self.descriptor,
            &mut self.attempted,
            || false,
            build,
            |_| Ok(()),
        )
    }

    fn retry(&self, target: &str, count: u64) -> Result<()> {
        fs::write(
            self.descriptor.project_root.join("targets.retry.json"),
            serde_json::to_vec(&BTreeMap::from([(target, count)]))?,
        )?;
        Ok(())
    }
}

fn changed_abi() -> PaxManifest {
    let mut manifest = watcher_manifest();
    manifest
        .components
        .retain(|id, _| id == &manifest.main_component_type_id);
    manifest
}

#[actix_web::test]
async fn web_is_served_and_both_tabs_reload_before_native_finishes() -> Result<()> {
    let mut fixture = Fixture::new()?;
    let state = fixture.state.clone();
    let server_state = state.clone();
    let managed = fixture.managed.clone();
    let mut server = actix_test::start(move || {
        let managed = managed.clone();
        App::new()
            .app_data(server_state.clone())
            .service(web_socket)
            .configure(move |cfg| files(cfg, managed, None))
    });
    let mut tabs = vec![
        server.ws_at("/ws").await.unwrap(),
        server.ws_at("/ws").await.unwrap(),
    ];
    let mut native = server
        .ws_at(&format!(
            "/ws?preview=publication&target={NATIVE}&instance={:032x}",
            7
        ))
        .await
        .unwrap();
    for socket in tabs.iter_mut().chain([&mut native]) {
        socket.send(preview_hello()).await.unwrap();
        assert!(matches!(
            preview_message(socket.next().await),
            AgentMessage::LoadManifestResponse(_)
        ));
    }
    let bytes = server
        .get("/split_application.wasm")
        .send()
        .await
        .unwrap()
        .body()
        .await
        .unwrap();
    assert_eq!(bytes.as_ref(), 1u64.to_le_bytes());
    let (started, waiting) = tokio::sync::oneshot::channel();
    let (release, blocked) = std::sync::mpsc::channel();
    let worker = tokio::task::spawn_blocking(move || -> Result<Fixture> {
        let mut started = Some(started);
        let mut registered = Vec::new();
        fixture.managed.tick(
            &fixture.state,
            &mut fixture.descriptor,
            &mut fixture.attempted,
            || false,
            |target, generation| {
                if target == NATIVE {
                    started.take().unwrap().send(()).unwrap();
                    blocked.recv_timeout(Duration::from_secs(10))?;
                }
                product(target, generation, watcher_manifest())
            },
            |server| {
                registered.push((
                    server.builds["web"].generation,
                    server.builds[NATIVE].generation,
                    server.builds[NATIVE].building,
                ));
                Ok(())
            },
        )?;
        assert_eq!(registered, [(1, 1, true), (2, 1, true), (2, 2, false)]);
        Ok(fixture)
    });
    timeout(Duration::from_secs(5), waiting).await??;
    let bytes = server
        .get("/split_application.wasm")
        .send()
        .await
        .unwrap()
        .body()
        .await
        .unwrap();
    assert_eq!(bytes.as_ref(), 2u64.to_le_bytes());
    for tab in &mut tabs {
        let frame = timeout(Duration::from_secs(2), tab.next()).await?;
        assert!(matches!(preview_message(frame), AgentMessage::ReloadPage));
    }
    let native_rejection = || {
        state
            .peers
            .lock()
            .unwrap()
            .values()
            .find(|p| p.instance.target == NATIVE)
            .unwrap()
            .instance
            .rejection
            .clone()
    };
    assert_eq!(native_rejection(), None);
    let stamp = state.revisions.lock().unwrap().active_stamp().unwrap();
    let edited = commit_preview_edit(&state, &watcher_manifest().main_component_type_id, &stamp);
    assert_ne!(edited, stamp);
    release.send(()).unwrap();
    let _fixture = worker.await??;
    assert_eq!(
        state.revisions.lock().unwrap().active_stamp().unwrap(),
        edited
    );
    assert!(native_rejection().unwrap().contains("Relaunch"));
    for tab in &mut tabs {
        let frame = timeout(Duration::from_secs(2), tab.next()).await?;
        assert!(
            matches!(preview_message(frame), AgentMessage::UpdateTemplateRequest(u) if u.revision == edited)
        );
        assert!(timeout(Duration::from_millis(100), tab.next())
            .await
            .is_err());
    }
    Ok(())
}

#[test]
fn superseded_web_skips_native_and_next_tick_publishes_latest() -> Result<()> {
    let mut fixture = Fixture::new()?;
    let managed = fixture.managed.clone();
    fixture.run(|target, generation| {
        assert_eq!(target, "web");
        managed.invalidate();
        product(target, generation, watcher_manifest())
    })?;
    assert!(!fixture.attempted.contains_key(NATIVE));
    assert!(fixture
        .descriptor
        .builds
        .values()
        .all(|b| b.generation == 1 && !b.building && b.error.is_none()));
    fixture.run(|target, generation| product(target, generation, watcher_manifest()))?;
    assert!(fixture
        .descriptor
        .builds
        .values()
        .all(|b| b.generation == 3));
    Ok(())
}

#[test]
fn save_after_web_publication_skips_native_before_it_starts() -> Result<()> {
    let mut fixture = Fixture::new()?;
    fixture.managed.tick(
        &fixture.state,
        &mut fixture.descriptor,
        &mut fixture.attempted,
        || false,
        |target, generation| {
            assert_eq!(target, "web");
            product(target, generation, watcher_manifest())
        },
        |server| {
            if server.builds["web"].generation == 2 && server.builds[NATIVE].building {
                fixture.managed.invalidate();
            }
            Ok(())
        },
    )?;
    assert_eq!(fixture.descriptor.builds["web"].generation, 2);
    assert_eq!(fixture.descriptor.builds[NATIVE].generation, 1);
    assert!(!fixture.descriptor.builds[NATIVE].building);
    Ok(())
}

#[test]
fn dependency_change_during_native_keeps_published_web_and_discards_native() -> Result<()> {
    let mut fixture = Fixture::new()?;
    let dirty = std::cell::Cell::new(false);
    fixture.managed.tick(
        &fixture.state,
        &mut fixture.descriptor,
        &mut fixture.attempted,
        || dirty.replace(false),
        |target, generation| {
            dirty.set(target == NATIVE);
            product(target, generation, watcher_manifest())
        },
        |_| Ok(()),
    )?;
    assert_eq!(fixture.descriptor.builds["web"].generation, 2);
    assert_eq!(fixture.descriptor.builds[NATIVE].generation, 1);
    assert!(!fixture.descriptor.builds[NATIVE].building);
    fixture.run(|target, generation| product(target, generation, watcher_manifest()))?;
    assert!(fixture
        .descriptor
        .builds
        .values()
        .all(|b| b.generation == 3));
    Ok(())
}

#[test]
fn abi_transition_waits_for_existing_native_and_retries_preserve_web() -> Result<()> {
    let mut fixture = Fixture::new()?;
    let managed = fixture.managed.clone();
    fixture.run(|target, generation| {
        if target == NATIVE {
            assert_eq!(managed.builds()["web"].generation, 1);
            return Err(eyre!("native SDK failed"));
        }
        product(target, generation, changed_abi())
    })?;
    assert_eq!(fixture.descriptor.builds["web"].generation, 2);
    assert_eq!(fixture.descriptor.builds[NATIVE].generation, 1);
    assert!(fixture.descriptor.builds[NATIVE]
        .error
        .as_ref()
        .unwrap()
        .contains("native SDK failed"));
    let stamp = fixture.state.revisions.lock().unwrap().active_stamp();
    fixture.retry(NATIVE, 1)?;
    fixture.run(|target, generation| {
        assert_eq!(target, NATIVE);
        product(target, generation, watcher_manifest())
    })?;
    assert_eq!(fixture.descriptor.builds[NATIVE].generation, 1);
    assert!(fixture.descriptor.builds[NATIVE]
        .error
        .as_ref()
        .unwrap()
        .contains("incompatible"));
    fixture.retry(NATIVE, 2)?;
    fixture.run(|target, generation| product(target, generation, changed_abi()))?;
    assert_eq!(fixture.descriptor.builds[NATIVE].generation, 2);
    assert_eq!(
        fixture.state.revisions.lock().unwrap().active_stamp(),
        stamp
    );
    Ok(())
}

#[test]
fn failed_web_can_join_native_generation_on_retry() -> Result<()> {
    let mut fixture = Fixture::new()?;
    fixture.run(|target, generation| {
        if target == "web" {
            return Err(eyre!("web failed"));
        }
        product(target, generation, watcher_manifest())
    })?;
    assert_eq!(fixture.descriptor.builds["web"].generation, 1);
    assert_eq!(fixture.descriptor.builds[NATIVE].generation, 2);
    fixture.retry("web", 1)?;
    fixture.run(|target, generation| {
        assert_eq!(target, "web");
        product(target, generation, watcher_manifest())
    })?;
    assert_eq!(fixture.descriptor.builds["web"].generation, 2);
    Ok(())
}
