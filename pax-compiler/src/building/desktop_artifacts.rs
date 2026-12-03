//! Staging and lifetime of native desktop packages and Windows symbols.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

// Publishers and running launchers may belong to different Pax processes. Keep
// the complete package (including lazily loaded assets and DLLs) until the last
// one releases it. OS locks also let the next build reclaim a crashed process's files.
pub(crate) struct PreviewGeneration {
    path: PathBuf,
    lease: Option<FileLock>,
}

struct FileLock(fs::File);

impl Drop for FileLock {
    fn drop(&mut self) {
        // A fork can briefly inherit the same open file description before
        // exec closes it. Only independently acquired leases may extend this
        // package's lifetime or keep its store locked.
        let _ = self.0.unlock();
    }
}

impl PreviewGeneration {
    fn store(project: &Path) -> PathBuf {
        project.join(".pax/dev/desktop-products")
    }

    fn gate(store: &Path) -> io::Result<FileLock> {
        let file = fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(store.join("generations.lock"))?;
        file.lock()?;
        Ok(FileLock(file))
    }

    fn retire_unused(directory: &Path) -> io::Result<()> {
        let lock = match fs::File::options()
            .read(true)
            .write(true)
            .open(directory.join("package.lock"))
        {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        match lock.try_lock() {
            Ok(()) => {
                lock.unlock()?;
                drop(lock);
                fs::remove_dir_all(directory)
            }
            Err(fs::TryLockError::WouldBlock) => Ok(()),
            Err(fs::TryLockError::Error(error)) => Err(error),
        }
    }

    pub(crate) fn create(project: &Path, target: &str, generation: u64) -> io::Result<Self> {
        let store = Self::store(project);
        fs::create_dir_all(&store)?;
        let _gate = Self::gate(&store)?;
        for entry in fs::read_dir(&store)? {
            let entry = entry?;
            let name = entry.file_name();
            if entry.file_type()?.is_dir()
                && name
                    .to_str()
                    .is_some_and(|s| s.starts_with("linux-") || s.starts_with("windows-"))
            {
                if let Err(error) = Self::retire_unused(&entry.path()) {
                    eprintln!(
                        "Could not retire a previous desktop build at {}: {error}",
                        entry.path().display()
                    );
                }
            }
        }
        let directory = tempfile::Builder::new()
            .prefix(&format!("{target}-{generation}-"))
            .tempdir_in(&store)?;
        let lease = fs::File::create_new(directory.path().join("package.lock"))?;
        lease.lock_shared()?;
        Ok(Self {
            path: directory.keep(),
            lease: Some(FileLock(lease)),
        })
    }

    pub(crate) fn open(project: &Path, package: &Path, target: &str) -> io::Result<Self> {
        let store = Self::store(project).canonicalize()?;
        let _gate = Self::gate(&store)?;
        let package = package.canonicalize()?;
        if package.file_name().and_then(|name| name.to_str()) != Some(target) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Native package target does not match the requested preview",
            ));
        }
        let prefix = format!("{target}-");
        let path = package
            .parent()
            .map(Path::to_owned)
            .filter(|directory| {
                directory.parent() == Some(store.as_path())
                    && directory
                        .file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with(&prefix))
            })
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Native preview is outside the project's generation directory",
                )
            })?;
        let lease = fs::File::options()
            .read(true)
            .write(true)
            .open(path.join("package.lock"))?;
        lease.lock_shared()?;
        Ok(Self {
            path,
            lease: Some(FileLock(lease)),
        })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for PreviewGeneration {
    fn drop(&mut self) {
        if let Some(store) = self.path.parent() {
            if let Ok(_gate) = Self::gate(store) {
                drop(self.lease.take());
                let _ = Self::retire_unused(&self.path);
            }
        }
    }
}

pub(super) struct FrozenCartridge {
    pub(super) image: PathBuf,
    pub(super) symbols: Option<PathBuf>,
}

pub(super) fn launcher_pdb_name(binary: &str) -> String {
    format!("{}.pdb", binary.replace('-', "_"))
}

fn copy_optional(source: &Path, destination: &Path) -> io::Result<Option<PathBuf>> {
    match fs::metadata(source) {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    }
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(source, destination)?;
    Ok(Some(destination.to_owned()))
}

pub(super) fn freeze_cartridge(source: &Path, directory: &Path) -> io::Result<FrozenCartridge> {
    let name = source.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Cartridge must have a filename",
        )
    })?;
    fs::create_dir_all(directory)?;
    let image = directory.join(name);
    // Cargo can rebuild the library and overwrite its same-named PDB while
    // linking the launcher. A byte copy preserves the selected cartridge pair.
    fs::copy(source, &image)?;
    let symbols = copy_optional(&source.with_extension("pdb"), &image.with_extension("pdb"))?;
    Ok(FrozenCartridge { image, symbols })
}

pub(super) fn stage_symbols(
    directory: &Path,
    cartridge: Option<&Path>,
    launcher: &Path,
) -> io::Result<()> {
    fs::create_dir_all(directory)?;
    if let Some(cartridge) = cartridge {
        let destination = directory
            .join("cartridge")
            .join(cartridge.file_name().ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Cartridge PDB must have a filename",
                )
            })?);
        fs::create_dir_all(destination.parent().unwrap())?;
        // This optional PDB was already captured. Its disappearance is an error.
        fs::copy(cartridge, destination)?;
    }
    let launcher_name = launcher.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Launcher PDB must have a filename",
        )
    })?;
    copy_optional(launcher, &directory.join("launcher").join(launcher_name))?;
    Ok(())
}

pub(super) fn publish_symbols(staged: &Path, destination: &Path) -> io::Result<()> {
    // Publish only after packaging succeeds. Replacing the whole CLI-owned
    // directory also removes stale symbols when a later profile omits PDBs.
    if !fs::metadata(staged)?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Staged symbols must be a directory",
        ));
    }
    if destination.try_exists()? {
        fs::remove_dir_all(destination)?;
    }
    fs::rename(staged, destination)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn published_packages_outlive_the_server_until_the_last_preview_closes() -> io::Result<()> {
        let project = tempfile::tempdir()?;
        let publication = PreviewGeneration::create(project.path(), "linux", 1)?;
        let package = publication.path().join("linux");
        fs::create_dir(&package)?;
        fs::write(package.join("image"), b"generation one")?;
        let first = PreviewGeneration::open(project.path(), &package, "linux")?;
        let second = PreviewGeneration::open(project.path(), &package, "linux")?;
        assert!(PreviewGeneration::open(project.path(), &package, "windows").is_err());
        drop(publication);
        drop(first);
        let replacement = PreviewGeneration::create(project.path(), "linux", 2)?;
        assert_eq!(fs::read(package.join("image"))?, b"generation one");
        // A concurrent Unix fork can keep this same open file description
        // alive until exec closes its CLOEXEC descriptor.
        #[cfg(unix)]
        let _fork_copy = second.lease.as_ref().unwrap().0.try_clone()?;
        drop(second);
        assert!(!package.exists());
        assert!(replacement.path().exists());
        Ok(())
    }

    #[test]
    fn new_builds_reclaim_abandoned_generations_and_reject_foreign_packages() -> io::Result<()> {
        let project = tempfile::tempdir()?;
        let abandoned = PreviewGeneration::store(project.path()).join("windows-1-abandoned");
        fs::create_dir_all(&abandoned)?;
        fs::File::create(abandoned.join("package.lock"))?;
        let active = PreviewGeneration::create(project.path(), "windows", 2)?;
        assert!(active.path().is_dir());
        assert!(!abandoned.exists());
        assert!(PreviewGeneration::open(project.path(), project.path(), "windows").is_err());
        Ok(())
    }
}
