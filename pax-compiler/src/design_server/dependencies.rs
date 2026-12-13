//! Live counterparts of the managed build's local Cargo inputs. The ordinary
//! project watcher owns app Rust files and the separate template reload path.
use super::{build_cache, minimal_watch_roots, should_ignore_watcher_path};
use crate::project_layout::ProjectLayout;
use color_eyre::eyre::Result;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use walkdir::WalkDir;

type Digests = BTreeMap<PathBuf, [u8; 32]>;

#[derive(Default)]
struct Sources {
    packages: Vec<PathBuf>,
    manifests: BTreeSet<PathBuf>,
}

impl Sources {
    fn discover(project: &Path) -> Result<Self> {
        let layout = ProjectLayout::resolve(project)?;
        let graph = build_cache::local_packages(project, &layout.cartridge_dir)?;
        let mut manifests: BTreeSet<_> = graph
            .configs
            .into_iter()
            .filter(|path| {
                matches!(
                    path.file_name().and_then(|n| n.to_str()),
                    Some("Cargo.toml" | "Cargo.lock")
                )
            })
            .collect();
        let mut packages = vec![];
        for dir in graph.roots {
            manifests.insert(dir.join("Cargo.toml"));
            if !dir.starts_with(project) && !dir.starts_with(&layout.cartridge_dir) {
                packages.push(dir);
            }
        }
        Ok(Self {
            packages: minimal_watch_roots(packages),
            manifests,
        })
    }

    fn relevant(&self, path: &Path) -> bool {
        self.manifests.contains(path)
            || (path.extension().is_some_and(|e| e == "rs")
                && !should_ignore_watcher_path(path)
                && self.packages.iter().any(|root| path.starts_with(root)))
    }

    fn snapshot(&self) -> Digests {
        let mut files = Digests::new();
        let mut read = |path: &Path| {
            if let Ok(bytes) = fs::read(path) {
                files.insert(path.to_owned(), Sha256::digest(bytes).into());
            }
        };
        for path in &self.manifests {
            read(path);
        }
        for root in &self.packages {
            let entries = WalkDir::new(root)
                .follow_links(true)
                .into_iter()
                .filter_entry(|e| {
                    !matches!(
                        e.file_name().to_str(),
                        Some(
                            ".git"
                                | "target"
                                | ".pax"
                                | "node_modules"
                                | ".build"
                                | ".swiftpm"
                                | "DerivedData"
                        )
                    )
                });
            for entry in entries.flatten() {
                if entry.file_type().is_file()
                    && entry.path().extension().is_some_and(|e| e == "rs")
                {
                    read(entry.path());
                }
            }
        }
        files
    }

    fn watch(self: &Arc<Self>, dirty: Arc<AtomicBool>) -> notify::Result<RecommendedWatcher> {
        let inputs = self.clone();
        let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
            let changed = match event {
                Ok(event) => {
                    event.need_rescan()
                        || (!matches!(event.kind, EventKind::Access(_))
                            && event.paths.iter().any(|p| inputs.relevant(p)))
                }
                Err(_) => true,
            };
            if changed {
                dirty.store(true, Ordering::Release);
            }
        })?;
        for dir in &self.packages {
            watcher.watch(dir, RecursiveMode::Recursive)?;
        }
        // Observe parent directories so an atomic save doesn't detach a file
        // watch. In particular, never recursively watch the whole workspace.
        let dirs: BTreeSet<_> = self.manifests.iter().filter_map(|p| p.parent()).collect();
        for dir in dirs {
            if !self.packages.iter().any(|root| dir.starts_with(root)) {
                watcher.watch(dir, RecursiveMode::NonRecursive)?;
            }
        }
        Ok(watcher)
    }
}

pub(super) struct DependencyWatch {
    project: PathBuf,
    dirty: Arc<AtomicBool>,
    sources: Arc<Sources>,
    last: Digests,
    watcher: Option<RecommendedWatcher>,
}

impl DependencyWatch {
    pub fn start(project: &Path, dirty: Arc<AtomicBool>) -> Self {
        let mut watch = Self {
            project: project.into(),
            dirty,
            sources: Arc::default(),
            last: Digests::new(),
            watcher: None,
        };
        watch.refresh_graph();
        watch
    }

    fn refresh_graph(&mut self) {
        match Sources::discover(&self.project) {
            Ok(sources) => {
                let sources = Arc::new(sources);
                match sources.watch(self.dirty.clone()) {
                    Ok(watcher) => self.watcher = Some(watcher),
                    Err(err) => eprintln!("Watching local Cargo dependencies: {err}"),
                }
                self.last = sources.snapshot();
                self.sources = sources;
            }
            // While a manifest is invalid, keep watching for its correction.
            Err(err) => eprintln!("Resolving local Cargo dependencies: {err:#}"),
        }
    }

    pub fn changed(&mut self) -> bool {
        if !self.dirty.swap(false, Ordering::AcqRel) {
            return false;
        }
        let now = self.sources.snapshot();
        if self.last == now {
            return false;
        }
        let graph_changed = self
            .sources
            .manifests
            .iter()
            .any(|p| self.last.get(p) != now.get(p));
        // Record attempted inputs, including failures. Reopening Design on the
        // same old runtime must never enqueue the same rebuild again.
        self.last = now;
        if graph_changed {
            self.refresh_graph();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers=['app','kit','runtime','other']\nresolver='2'\n",
        )
        .unwrap();
        for (name, deps) in [
            (
                "app",
                "kit={path='../kit'}\n[dev-dependencies]\nother={path='../other'}",
            ),
            ("kit", "runtime={path='../runtime'}"),
            ("runtime", ""),
            ("other", ""),
        ] {
            let package = root.join(name);
            fs::create_dir_all(package.join("src")).unwrap();
            fs::write(package.join("src/lib.rs"), "pub struct Example;").unwrap();
            fs::write(
                package.join("Cargo.toml"),
                format!("[package]\nname='{name}'\nversion='0.39.2'\n[dependencies]\n{deps}\n"),
            )
            .unwrap();
        }
        (dir, root)
    }

    #[test]
    fn recheck_tracks_transitive_sources_at_the_same_version_and_retargets_the_graph() {
        let (_dir, root) = fixture();
        fs::write(root.join("app/build.rs"), "fn main() {}").unwrap();
        let dirty = Arc::new(AtomicBool::new(false));
        let mut watch = DependencyWatch::start(&root.join("app"), dirty.clone());
        let mut check = || {
            dirty.store(true, Ordering::Release);
            watch.changed()
        };
        assert!(!check());
        let runtime = root.join("runtime/src/lib.rs");
        fs::write(&runtime, "pub struct Example;").unwrap();
        fs::write(root.join("app/src/lib.rs"), "// app watcher").unwrap();
        fs::write(root.join("other/src/lib.rs"), "// dev only").unwrap();
        fs::write(root.join("kit/src/lib.pax"), "<Group/>").unwrap();
        fs::create_dir_all(root.join("kit/target")).unwrap();
        fs::write(root.join("kit/target/out.rs"), "// generated").unwrap();
        assert!(!check());
        fs::write(&runtime, "pub struct Hierarchy;").unwrap();
        assert!(check());
        assert!(!check());
        fs::write(root.join("Cargo.lock"), "version = 4\n").unwrap();
        assert!(check());
        assert!(!check());
        let manifest = root.join("kit/Cargo.toml");
        fs::write(&manifest, "invalid = [").unwrap();
        assert!(check());
        assert!(!check());
        fs::write(
            &manifest,
            "[package]\nname='kit'\nversion='0.39.2'\n[dependencies]\nother={path='../other'}\n",
        )
        .unwrap();
        assert!(check());
        fs::write(runtime, "// no longer referenced").unwrap();
        assert!(!check());
        fs::write(root.join("other/src/lib.rs"), "// selected dependency").unwrap();
        assert!(check());
        assert!(!check());
    }

    #[test]
    fn atomic_dependency_save_wakes_the_coordinator_once() {
        let (_dir, root) = fixture();
        let mut watch = DependencyWatch::start(&root.join("app"), Arc::default());
        let source = root.join("runtime/src/lib.rs");
        let swap = source.with_extension("new");
        fs::write(&swap, "pub struct NewRuntime;").unwrap();
        fs::rename(swap, source).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !watch.changed() {
            assert!(std::time::Instant::now() < deadline, "no dependency event");
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert!(!watch.changed());
    }
}
