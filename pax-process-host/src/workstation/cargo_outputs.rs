use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Deserialize)]
struct CargoOutputs {
    workspace_root: PathBuf,
    target_directory: PathBuf,
    #[serde(default)]
    build_directory: Option<PathBuf>,
}

pub(super) fn configure(worker: &mut Command) -> Result<()> {
    let mut cargo = Command::new("cargo");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cargo.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    }
    let result = cargo
        .args([
            "metadata",
            "--offline",
            "--no-deps",
            "--format-version",
            "1",
        ])
        .output()
        .context("Locate the Cargo workspace for the managed build")?;
    ensure!(
        result.status.success(),
        "Reading the Cargo workspace failed: {}",
        String::from_utf8_lossy(&result.stderr).trim()
    );
    serde_json::from_slice::<CargoOutputs>(&result.stdout)?.configure(worker)
}

impl CargoOutputs {
    fn configure(&self, worker: &mut Command) -> Result<()> {
        let workspace = self.workspace_root.canonicalize()?;
        let digest = format!(
            "{:x}",
            Sha256::digest(workspace.as_os_str().as_encoded_bytes())
        );
        let suffix = Path::new("pax-workspaces").join(&digest[..20]);
        let build = self
            .build_directory
            .as_ref()
            .unwrap_or(&self.target_directory);
        for (variable, directory) in [
            ("CARGO_TARGET_DIR", &self.target_directory),
            ("CARGO_BUILD_BUILD_DIR", build),
        ] {
            // Same-name crates in different checkouts can reuse each other's Cargo
            // fingerprints and final filenames. Both directories need the same boundary.
            // Resolve symlinked output roots on the first build too.
            fs::create_dir_all(directory)?;
            if !directory.canonicalize()?.starts_with(&workspace) && !directory.ends_with(&suffix) {
                let scoped = directory.join(&suffix);
                if variable == "CARGO_TARGET_DIR" || directory != &self.target_directory {
                    eprintln!("Pax Process Host: {variable}={}", scoped.display());
                }
                worker.env(variable, scoped);
            } else {
                worker.env(variable, directory);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_local_target_symlinked_to_a_shared_directory_is_isolated() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let workspace = temp.path().join("workspace");
        let shared = temp.path().join("shared");
        fs::create_dir(&workspace)?;
        fs::create_dir(&shared)?;
        let link = workspace.join("target");
        std::os::unix::fs::symlink(&shared, &link)?;
        let mut worker = Command::new("cargo");
        CargoOutputs {
            workspace_root: workspace,
            target_directory: link.clone(),
            build_directory: None,
        }
        .configure(&mut worker)?;
        assert_eq!(worker.get_envs().count(), 2);
        for (_, value) in worker.get_envs() {
            assert!(Path::new(value.unwrap()).starts_with(link.join("pax-workspaces")));
        }
        Ok(())
    }

    #[test]
    fn a_workspace_keeps_its_local_target_and_scopes_external_intermediates_once() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let project = temp.path().join("workspace");
        fs::create_dir(&project)?;
        let mut outputs = CargoOutputs {
            workspace_root: project.clone(),
            target_directory: project.join("target"),
            build_directory: Some(temp.path().join("cache").join("intermediates")),
        };
        let mut worker = Command::new("cargo");
        outputs.configure(&mut worker)?;
        let variables: std::collections::BTreeMap<_, _> = worker
            .get_envs()
            .map(|(key, value)| {
                (
                    key.to_str().unwrap().to_owned(),
                    PathBuf::from(value.unwrap()),
                )
            })
            .collect();
        assert_eq!(variables["CARGO_TARGET_DIR"], project.join("target"));
        let scoped = &variables["CARGO_BUILD_BUILD_DIR"];
        assert_eq!(
            scoped.parent(),
            Some(
                temp.path()
                    .join("cache/intermediates/pax-workspaces")
                    .as_path()
            )
        );
        outputs.build_directory = Some(scoped.clone());
        outputs.configure(&mut worker)?;
        assert!(worker.get_envs().any(
            |(key, value)| key == "CARGO_BUILD_BUILD_DIR" && value == Some(scoped.as_os_str())
        ));
        Ok(())
    }
}
