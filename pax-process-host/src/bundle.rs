use anyhow::{ensure, Context, Result};
use core_foundation::{base::TCFType, url::CFURL};
use sha2::{Digest, Sha256};
use std::ffi::CString;
use std::fs;
use std::io;
use std::os::unix::{ffi::OsStrExt, fs::symlink, fs::PermissionsExt};
use std::path::{Path, PathBuf};

const BUNDLE: &str = "Pax Process Host.app";
const PROGRAM: &str = "Pax Process Host";
const LEGACY_BUNDLE: &str = "Pax Portal Agent.app";
const LEGACY_PROGRAM: &str = "Pax Portal Agent";
const IDENTIFIER: &str = "dev.pax.portal.agent";
const INFO: &[u8] = include_bytes!("../Info.plist");
const RECEIPT: &str = "Contents/Resources/source.sha256";

pub(crate) fn executable(directory: &Path) -> PathBuf {
    directory.join(BUNDLE).join("Contents/MacOS").join(PROGRAM)
}

fn swap(staged: &Path, installed: &Path) -> io::Result<()> {
    let a = CString::new(staged.as_os_str().as_bytes())?;
    let b = CString::new(installed.as_os_str().as_bytes())?;
    if unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

// Older launchd worker plists and source-built CLIs hold the original absolute path.
fn preserve_legacy_path(directory: &Path) -> Result<bool> {
    let legacy = directory.join(LEGACY_BUNDLE);
    match fs::symlink_metadata(&legacy) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            symlink(BUNDLE, &legacy)?;
            return Ok(true);
        }
        Err(e) => return Err(e.into()),
        Ok(meta) if meta.is_symlink() => {
            ensure!(
                fs::read_link(&legacy)? == Path::new(BUNDLE),
                "Unexpected link at {}",
                legacy.display()
            );
            return Ok(false);
        }
        Ok(_) => {}
    }
    let old = plist::Value::from_file(legacy.join("Contents/Info.plist"))?;
    ensure!(
        old.as_dictionary()
            .and_then(|d| d.get("CFBundleIdentifier"))
            .and_then(plist::Value::as_string)
            == Some(IDENTIFIER),
        "Unexpected application at {}",
        legacy.display()
    );
    let temp = tempfile::tempdir_in(directory)?;
    let link = temp.path().join("previous");
    symlink(BUNDLE, &link)?;
    swap(&link, &legacy)?;
    Ok(true)
}

pub(crate) fn install(directory: &Path, source: &Path) -> Result<bool> {
    let bundle = directory.join(BUNDLE);
    let temp = tempfile::tempdir_in(directory)?;
    let staged = temp.path().join(BUNDLE);
    let macos = staged.join("Contents/MacOS");
    fs::create_dir_all(&macos)?;
    let program = macos.join(PROGRAM);
    fs::copy(source, &program).with_context(|| format!("Staging {}", source.display()))?;
    // Hash the staged image so a concurrent rebuild cannot invalidate the receipt.
    let mut sha = Sha256::new().chain_update(INFO);
    io::copy(&mut fs::File::open(&program)?, &mut sha)?;
    let digest = format!("{:x}", sha.finalize());
    let replaced = !executable(directory).is_file()
        || fs::read_to_string(bundle.join(RECEIPT)).ok().as_deref() != Some(&digest);
    if replaced {
        fs::create_dir_all(staged.join("Contents/Resources"))?;
        fs::write(staged.join("Contents/Info.plist"), INFO)?;
        fs::write(staged.join(RECEIPT), digest)?;
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755))?;
        symlink(PROGRAM, macos.join(LEGACY_PROGRAM))?;
        let signing = std::process::Command::new("/usr/bin/codesign")
            .args(["--force", "--sign", "-", "--identifier", IDENTIFIER])
            .arg(&staged)
            .output()?;
        ensure!(
            signing.status.success(),
            "Signing Pax Process Host: {}",
            String::from_utf8_lossy(&signing.stderr)
        );
        if bundle.exists() {
            // A worker starting concurrently must see one complete signed bundle.
            swap(&staged, &bundle)?;
        } else {
            fs::rename(staged, &bundle)?;
        }
    }
    let linked = preserve_legacy_path(directory)?;
    Ok(replaced || linked)
}

pub(crate) fn register(directory: &Path) -> Result<()> {
    #[link(name = "CoreServices", kind = "framework")]
    extern "C" {
        fn LSRegisterURL(url: core_foundation::url::CFURLRef, update: u8) -> i32;
    }

    let url =
        CFURL::from_path(&directory.join(BUNDLE), true).context("Pax Process Host bundle URL")?;
    let status = unsafe { LSRegisterURL(url.as_concrete_TypeRef(), 1) };
    ensure!(
        status == 0,
        "Registering Pax Process Host with Launch Services ({status})"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_install_creates_one_signed_host_and_can_be_repeated() -> Result<()> {
        let home = tempfile::tempdir()?;
        let root = home.path();
        let image = std::env::current_exe()?;
        assert!(install(root, &image)?);
        let info = plist::Value::from_file(root.join(BUNDLE).join("Contents/Info.plist"))?;
        let keys = info.as_dictionary().unwrap();
        for key in ["CFBundleName", "CFBundleDisplayName", "CFBundleExecutable"] {
            assert_eq!(
                keys.get(key).and_then(plist::Value::as_string),
                Some(PROGRAM)
            );
        }
        let legacy = root
            .join(LEGACY_BUNDLE)
            .join("Contents/MacOS")
            .join(LEGACY_PROGRAM);
        assert_eq!(legacy.canonicalize()?, executable(root).canonicalize()?);
        assert!(std::process::Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(root.join(BUNDLE))
            .status()?
            .success());
        assert!(!install(root, &image)?);
        Ok(())
    }

    #[test]
    fn upgrading_preserves_the_program_path_in_existing_worker_jobs() -> Result<()> {
        let home = tempfile::tempdir()?;
        let root = home.path();
        let program = executable(root);
        let macos = program.parent().unwrap();
        fs::create_dir_all(macos)?;
        fs::write(&program, b"current")?;
        symlink(PROGRAM, macos.join(LEGACY_PROGRAM))?;
        let legacy = root.join(LEGACY_BUNDLE);
        fs::create_dir_all(legacy.join("Contents"))?;
        fs::write(legacy.join("Contents/Info.plist"), INFO)?;
        assert!(preserve_legacy_path(root)?);
        assert_eq!(
            fs::read(legacy.join("Contents/MacOS").join(LEGACY_PROGRAM))?,
            b"current"
        );
        assert!(!preserve_legacy_path(root)?);
        Ok(())
    }
}
