use super::{Job, JobSpec};
use anyhow::{bail, ensure, Context, Result};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tempfile::NamedTempFile;

const SERVICE: &str = "pax-process-host.service";
const WORKER: &str = "pax-process-host-worker@";
const TEMPLATE: &str = "pax-process-host-worker@.service";

fn xdg_dir(variable: &str, fallback: &str) -> Result<PathBuf> {
    if let Some(path) = std::env::var_os(variable).map(PathBuf::from) {
        if path.is_absolute() {
            return Ok(path);
        }
    }
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
        .map(|home| home.join(fallback))
        .context("An absolute HOME is required for Pax Process Host")
}

fn private_directory(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| {
        m.is_dir() && m.uid() == unsafe { libc::geteuid() } && m.mode() & 0o777 == 0o700
    })
}

pub(crate) fn directory() -> Result<PathBuf> {
    let path = xdg_dir("XDG_STATE_HOME", ".local/state")?.join("pax/process-host");
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&path)?;
    ensure!(
        private_directory(&path),
        "Pax Process Host needs a directory owned by this user with mode 0700 at {}",
        path.display()
    );
    Ok(path.canonicalize()?)
}

pub(crate) fn socket_path(home: &Path) -> Result<PathBuf> {
    let id = format!(
        "{:x}",
        Sha256::digest(home.canonicalize()?.as_os_str().as_bytes())
    );
    let name = format!("pax-process-host-{}.sock", &id[..32]);
    let standard = PathBuf::from(format!("/run/user/{}", unsafe { libc::geteuid() }));
    let xdg = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let fits = |p: &Path| p.as_os_str().as_bytes().len() < 108;
    for runtime in [Some(standard), xdg].into_iter().flatten() {
        let socket = runtime.join(&name);
        if runtime.is_absolute() && private_directory(&runtime) && fits(&socket) {
            return Ok(socket);
        }
    }
    let socket = home.join("sessions.sock");
    ensure!(
        private_directory(home) && fits(&socket),
        "Set XDG_RUNTIME_DIR to a short, private user runtime directory for the Pax Process Host socket"
    );
    Ok(socket)
}

pub(crate) fn executable(home: &Path) -> PathBuf {
    home.join("pax-process-host")
}

fn file_digest(path: &Path) -> io::Result<[u8; 32]> {
    let mut sha = Sha256::new();
    io::copy(&mut File::open(path)?, &mut sha)?;
    Ok(sha.finalize().into())
}

pub(crate) fn install_executable(home: &Path, source: &Path) -> Result<bool> {
    let installed = executable(home);
    let mut staged = NamedTempFile::new_in(home)?;
    io::copy(&mut File::open(source)?, staged.as_file_mut())?;
    // Compare the staged inode, since the calling checkout can be rebuilt concurrently.
    if installed.is_file()
        && fs::metadata(&installed)?.len() == staged.as_file().metadata()?.len()
        && file_digest(&installed)? == file_digest(staged.path())?
    {
        return Ok(false);
    }
    staged
        .as_file()
        .set_permissions(Permissions::from_mode(0o700))?;
    staged.as_file().sync_all()?;
    staged.persist(&installed)?;
    Ok(true)
}

fn systemctl(args: &[&str]) -> Result<String> {
    let output = Command::new("systemctl")
        .args(["--user", "--no-pager"])
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .context("Pax Process Host needs systemd user services on Linux. Use pax-cli run --fg for a direct run")?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        bail!(
            "systemctl --user {} failed ({}): {}. Check the user service manager with systemctl --user status, or run pax-cli run --fg",
            args.join(" "), output.status, error.trim()
        );
    }
    Ok(String::from_utf8(output.stdout)?)
}

// systemd expands % specifiers even in quoted words. The ':' prefix on ExecStart
// disables its separate environment expansion pass for executable arguments.
fn unit_word(text: &str) -> String {
    let mut word = String::from("\"");
    for ch in text.chars() {
        match ch {
            '%' => word.push_str("%%"),
            '"' => word.push_str("\\\""),
            '\\' => word.push_str("\\\\"),
            '\n' => word.push_str("\\n"),
            '\r' => word.push_str("\\r"),
            '\t' => word.push_str("\\t"),
            _ => word.push(ch),
        }
    }
    word.push('"');
    word
}

fn unit_source(home: &Path, state: &Path, worker: bool) -> Result<String> {
    let image = executable(home);
    let program = unit_word(
        image
            .to_str()
            .context("The installed host path must be UTF-8")?,
    );
    let state = state
        .to_str()
        .context("The host state path must be UTF-8")?;
    let mut environment = unit_word(&format!("XDG_STATE_HOME={state}"));
    // Retain a nonstandard user manager's runtime directory when activated at login.
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) {
        if runtime.is_absolute() && private_directory(&runtime) {
            let runtime = runtime.to_str().context("The runtime path must be UTF-8")?;
            environment.push(' ');
            environment.push_str(&unit_word(&format!("XDG_RUNTIME_DIR={runtime}")));
        }
    }
    let service = if worker {
        format!(
            "ExecStart=:/usr/bin/env {program} --pax-process-host-systemd-worker %i\n\
             RemainAfterExit=yes\n\
             KillMode=mixed\n\
             KillSignal=SIGINT\n\
             TimeoutStopSec=5s\n"
        )
    } else {
        let log = home.join("service.log");
        let log = log.to_str().context("The service log path must be UTF-8")?;
        ensure!(
            !log.contains(['\n', '\r']),
            "Invalid newline in the host state directory"
        );
        let log = log.replace('%', "%%");
        format!(
            "ExecStart=:/usr/bin/env {program} --pax-process-host-daemon\n\
             Restart=always\n\
             RestartSec=1s\n\
             UMask=0077\n\
             StandardOutput=append:{log}\n\
             StandardError=inherit\n\n\
             [Install]\n\
             WantedBy=default.target\n"
        )
    };
    let description = if worker {
        "Pax development session %i"
    } else {
        "Pax Process Host"
    };
    Ok(format!(
        "[Unit]\nDescription={description}\n\n\
         [Service]\nType=exec\nEnvironment={environment}\n{service}"
    ))
}

fn put_file(path: &Path, bytes: &[u8]) -> Result<bool> {
    match fs::read(path) {
        Ok(existing) if existing == bytes => return Ok(false),
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    let parent = path.parent().context("Missing unit directory")?;
    fs::create_dir_all(parent)?;
    let mut temp = NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(true)
}

fn prepare_units(home: &Path) -> Result<bool> {
    let units = xdg_dir("XDG_CONFIG_HOME", ".config")?.join("systemd/user");
    let state = xdg_dir("XDG_STATE_HOME", ".local/state")?;
    let template = units.join(TEMPLATE);
    let service = units.join(SERVICE);
    put_file(&template, unit_source(home, &state, true)?.as_bytes())?;
    let host_changed = put_file(&service, unit_source(home, &state, false)?.as_bytes())?;
    // Absolute paths work even if the manager started with a different XDG_CONFIG_HOME.
    // Enable reloads both files, and repairs installs interrupted before registration.
    systemctl(&[
        "--no-reload",
        "link",
        template.to_str().context("Invalid unit path")?,
    ])?;
    systemctl(&["enable", service.to_str().context("Invalid unit path")?])?;
    Ok(host_changed)
}

pub(crate) fn install_service(home: &Path) -> Result<()> {
    prepare_units(home)?;
    systemctl(&["restart", SERVICE])?;
    Ok(())
}

pub(crate) fn ensure_service(home: &Path) -> Result<()> {
    let changed = prepare_units(home)?;
    systemctl(&[if changed { "restart" } else { "start" }, SERVICE])?;
    Ok(())
}

fn unit_name(label: &str) -> Result<String> {
    let name = format!("{WORKER}{label}.service");
    ensure!(
        !label.is_empty()
            && label
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
            && name.len() <= 255,
        "Invalid Pax Process Host job label"
    );
    Ok(name)
}

fn job_file(jobs: &Path, label: &str) -> PathBuf {
    jobs.join(format!("{label}.systemd.json"))
}

pub(crate) fn start_job(home: &Path, agent: &JobSpec) -> Result<()> {
    let name = unit_name(&agent.label)?;
    let path = job_file(&home.join("jobs"), &agent.label);
    put_file(&path, &serde_json::to_vec(agent)?)?;
    systemctl(&["start", &name])?;
    Ok(())
}

pub(crate) fn stop_job(home: &Path, label: &str) -> Result<()> {
    systemctl(&["stop", &unit_name(label)?])?;
    match fs::remove_file(job_file(&home.join("jobs"), label)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

// A single installed template serves every project. Its private job file passes
// argv and environment without interpreting the project's paths as unit syntax.
pub(crate) fn run_systemd_worker(label: &str) -> Result<()> {
    unit_name(label)?;
    let source = job_file(&directory()?.join("jobs"), label);
    let agent: JobSpec = serde_json::from_slice(
        &fs::read(&source).with_context(|| format!("Read {}", source.display()))?,
    )?;
    ensure!(
        agent.label == label,
        "Unexpected job identity in {}",
        source.display()
    );
    let (program, args) = agent
        .program_arguments
        .split_first()
        .context("Missing worker executable")?;
    let open_log = |path| {
        OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(path)
    };
    let stdout = open_log(&agent.standard_out_path)?;
    let stderr = if agent.standard_out_path == agent.standard_error_path {
        stdout.try_clone()?
    } else {
        open_log(&agent.standard_error_path)?
    };
    let error = Command::new(program)
        .args(args)
        .envs(agent.environment_variables)
        .current_dir(agent.working_directory)
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr)
        .exec();
    Err(error).with_context(|| format!("Execute {program}"))
}

fn parse_jobs(properties: &str) -> BTreeMap<String, Job> {
    let mut jobs = BTreeMap::new();
    for block in properties.trim().split("\n\n") {
        let fields: BTreeMap<_, _> = block.lines().filter_map(|s| s.split_once('=')).collect();
        let Some(label) = fields
            .get("Id")
            .and_then(|id| id.strip_prefix(WORKER))
            .and_then(|unit| unit.strip_suffix(".service"))
        else {
            continue;
        };
        let active = fields.get("ActiveState").copied();
        let job = if active == Some("failed") || fields.get("SubState") == Some(&"exited") {
            let status = fields
                .get("ExecMainStatus")
                .and_then(|s| s.parse().ok())
                .unwrap_or(1);
            let status = match fields.get("ExecMainCode").copied() {
                Some("2" | "3") => 128 + status,
                _ if active == Some("failed") && status == 0 => 1,
                _ => status,
            };
            Job::Exited(status)
        } else if matches!(
            active,
            Some("active" | "activating" | "reloading" | "deactivating")
        ) {
            Job::Running
        } else {
            continue;
        };
        jobs.insert(label.to_owned(), job);
    }
    jobs
}

pub(crate) fn jobs() -> Result<BTreeMap<String, Job>> {
    let result = systemctl(&[
        "show",
        "--property=Id,ActiveState,SubState,ExecMainCode,ExecMainStatus",
        "pax-process-host-worker@*.service",
    ])?;
    Ok(parse_jobs(&result))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn socket_names_are_private_and_scoped_to_the_state_directory() -> Result<()> {
        let parent = tempfile::tempdir_in("/tmp")?;
        let first = parent.path().join("one");
        let second = parent.path().join("two");
        for path in [&first, &second] {
            DirBuilder::new().mode(0o700).create(path)?;
        }
        let socket = socket_path(&first)?;
        assert!(private_directory(socket.parent().unwrap()));
        assert!(socket.as_os_str().as_bytes().len() < 108);
        assert_ne!(socket, socket_path(&second)?);
        fs::set_permissions(&second, Permissions::from_mode(0o755))?;
        assert!(!private_directory(&second));
        Ok(())
    }

    #[test]
    fn units_quote_installed_paths_and_keep_workers_independent() -> Result<()> {
        let path = Path::new("/data/50% $env/quoted \"path\"");
        let text = unit_source(path, path, false)?;
        assert!(text.contains("ExecStart=:/usr/bin/env \"/data/50%% $env/quoted \\\"path\\\"/pax-process-host\" --pax-process-host-daemon"));
        let worker = unit_source(path, path, true)?;
        assert!(worker.contains("--pax-process-host-systemd-worker %i"));
        assert!(worker.contains("RemainAfterExit=yes"));
        assert!(!worker.contains("PartOf="));
        assert!(unit_name("../escape").is_err());
        assert!(unit_name("x%I").is_err());
        Ok(())
    }

    #[test]
    fn detects_worker_exit_status_signals_and_successful_closure() {
        let entry = |label, active, sub, code, status| {
            format!(
            "Id={WORKER}{label}.service\nActiveState={active}\nSubState={sub}\nExecMainCode={code}\nExecMainStatus={status}"
        )
        };
        let result = parse_jobs(
            &[
                entry("one", "active", "running", 0, 0),
                entry("two", "active", "exited", 1, 0),
                entry("three", "failed", "failed", 1, 42),
                entry("four", "failed", "failed", 2, 9),
                entry("five", "inactive", "dead", 0, 0),
            ]
            .join("\n\n"),
        );
        assert_eq!(
            result,
            BTreeMap::from([
                ("one".into(), Job::Running),
                ("two".into(), Job::Exited(0)),
                ("three".into(), Job::Exited(42)),
                ("four".into(), Job::Exited(137)),
            ])
        );
    }

    #[test]
    fn executable_replacement_preserves_an_open_image() -> Result<()> {
        use std::io::Read;
        let home = tempfile::tempdir()?;
        let source = home.path().join("cli");
        fs::write(&source, b"old")?;
        assert!(install_executable(home.path(), &source)?);
        let installed = executable(home.path());
        let mut active = File::open(&installed)?;
        assert!(!install_executable(home.path(), &source)?);
        fs::write(&source, b"new")?;
        assert!(install_executable(home.path(), &source)?);
        let mut old = String::new();
        active.read_to_string(&mut old)?;
        assert_eq!(old, "old");
        assert_eq!(fs::read(installed)?, b"new");
        Ok(())
    }
}
