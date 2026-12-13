use crate::api::{
    AdvertisedServer, AppleDevice, Build, Instance, MobileState, Standalone, Target, Toolchain,
};
use crate::bll::database::Run;
use anyhow::{anyhow, bail, ensure, Context, Result};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::platform::{self, JobSpec};
pub(crate) use crate::platform::{jobs, Job};

mod cargo_outputs;

pub(crate) fn worker_command(
    program: &std::ffi::OsStr,
    args: &[std::ffi::OsString],
) -> Result<Command> {
    let mut command = Command::new(program);
    command.args(args).env("PAX_PORTAL_WORKER", "1");
    if args.first().is_some_and(|arg| arg == "run") {
        cargo_outputs::configure(&mut command)?;
    }
    Ok(command)
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Registration {
    pub id: String,
    pub project_root: PathBuf,
    pub port: u16,
    pub template_reload: bool,
    #[serde(default)]
    pub activity_ms: Option<u64>,
    #[serde(default)]
    pub mobile_previews: bool,
    pub launch_id: Option<String>,
    #[serde(default)]
    pub builds: BTreeMap<Target, Build>,
    #[serde(default)]
    pub instances: Vec<Instance>,
}

pub(crate) fn preview_url(port: u16) -> String {
    format!("http://127.0.0.1:{port}/")
}

impl Registration {
    // Older servers only expose per-client revisions and per-target builds. Compare
    // continuing identities so a fresh browser tab does not count as an edit.
    pub fn advanced_since(&self, previous: &Self) -> bool {
        self.id == previous.id && (self.builds.iter().any(|(target, build)| {
            build.generation > previous.builds.get(target).map_or(0, |b| b.generation)
        }) || self.instances.iter().any(|client| {
            let before = previous.instances.iter().find(|c| c.id == client.id)
                .and_then(|c| c.applied.as_ref());
            matches!((before, client.applied.as_ref()), (Some(a), Some(b))
                if a.logic_revision_id == b.logic_revision_id && a.template_version < b.template_version)
        }))
    }

    pub fn advertised(self, external: bool) -> AdvertisedServer {
        AdvertisedServer {
            id: self.id,
            project_root: self.project_root,
            url: preview_url(self.port),
            template_reload: self.template_reload,
            external,
        }
    }
}

pub(crate) fn discover(root: Option<&Path>, tools: &Toolchain) -> Result<Vec<Registration>> {
    let mut query = Command::new(&tools.cli);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        query.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    }
    query
        .envs(&tools.environment)
        .env("PAX_PORTAL_WORKER", "1")
        .args(["dev", "servers"]);
    if let Some(root) = root {
        query.arg("--path").arg(root);
    }
    let result = query
        .output()
        .with_context(|| format!("Run {} to discover project servers", tools.cli.display()))?;
    ensure!(
        result.status.success(),
        "{} dev servers exited with {}. {}",
        tools.cli.display(),
        result.status,
        String::from_utf8_lossy(&result.stderr).trim()
    );
    serde_json::from_slice(&result.stdout).context("Decode pax-cli dev servers response")
}

pub(crate) fn devices(tools: &Toolchain) -> Result<Vec<AppleDevice>> {
    if !cfg!(target_os = "macos") {
        return Ok(Vec::new());
    }
    let out = Command::new(&tools.cli)
        .envs(&tools.environment)
        .env("PAX_PORTAL_WORKER", "1")
        .args(["dev", "targets"])
        .output()?;
    ensure!(
        out.status.success(),
        "Unable to enumerate Apple targets: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(serde_json::from_slice(&out.stdout)?)
}

pub(crate) fn log_tail(path: &Path) -> Result<String> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
        Err(e) => return Err(e.into()),
    };
    let len = file.metadata()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(32 * 1024)))?;
    let mut buf = Vec::new();
    file.take(32 * 1024).read_to_end(&mut buf)?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

pub(crate) fn label(run: &Run) -> String {
    format!("dev.pax.portal.web.{}", run.project.operation)
}

pub(crate) fn available_port(preferred: Option<u16>) -> Result<u16> {
    let port = preferred.unwrap_or(0);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .with_context(|| format!("Cannot start the project server on the requested port {port}"))?;
    Ok(listener.local_addr()?.port())
}

pub(crate) fn write_targets(home: &Path, run: &Run) -> Result<PathBuf> {
    let dir = home.join("jobs");
    fs::create_dir_all(&dir)?;
    let dest = dir.join(format!("{}.targets.json", run.project.operation));
    let json = serde_json::to_vec(&run.project.targets)?;
    if fs::read(&dest).ok().as_deref() != Some(&json) {
        use std::io::Write;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        temp.write_all(&json)?;
        temp.persist(&dest)?;
    }
    Ok(dest)
}

pub(crate) fn retry_build(home: &Path, operation: &str, variant: Target) -> Result<()> {
    let dest = home
        .join("jobs")
        .join(format!("{operation}.targets.retry.json"));
    let mut entries: BTreeMap<String, u64> = match fs::read(&dest) {
        Ok(data) => serde_json::from_slice(&data)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
        Err(e) => return Err(e.into()),
    };
    // The coordinator keys attempts by (source generation, target retry count).
    *entries.entry(variant.name().into()).or_default() += 1;
    let file = tempfile::NamedTempFile::new_in(dest.parent().unwrap())?;
    serde_json::to_writer(file.as_file(), &entries)?;
    file.persist(dest)?;
    Ok(())
}

fn worker_options(args: &mut Vec<String>, tools: &Toolchain) {
    if let Some(mode) = tools.environment.get("PAX_PORTAL_LIBDEV") {
        args.extend(["--libdev-mode".into(), mode.clone()]);
    }
    if tools.environment.contains_key("PAX_PORTAL_VERBOSE") {
        args.push("--verbose".into());
    }
    if let Some(team) = tools.environment.get("PAX_IOS_DEVELOPMENT_TEAM") {
        args.extend(["--ios-development-team".into(), team.clone()]);
    }
}

pub(crate) fn start_job(home: &Path, run: &Run, port: u16) -> Result<()> {
    let p = &run.project;
    let first = *p.targets.first().context("Missing target")?;
    let mut args = vec![
        agent_program(home),
        "--run-worker".into(),
        run.tools.cli.to_string_lossy().into_owned(),
        "run".into(),
        "--path".into(),
        p.root.to_string_lossy().into_owned(),
        "--target".into(),
        first.platform().into(),
        "--project-server".into(),
        "--targets-file".into(),
        write_targets(home, run)?.to_string_lossy().into_owned(),
        "--port".into(),
        port.to_string(),
    ];
    worker_options(&mut args, &run.tools);
    if let Some(sdk) = first.sdk() {
        args.extend(["--ios-device".into(), sdk.into()]);
    }
    let log = home.join("logs").join(format!("{}.log", p.operation));
    let mut env = run.tools.environment.clone();
    env.insert("PAX_DEV_SERVER_LAUNCH_ID".into(), p.operation.clone());
    let job = JobSpec {
        label: label(run),
        program_arguments: args,
        working_directory: p.root.clone(),
        environment_variables: env,
        standard_out_path: log.clone(),
        standard_error_path: log,
    };
    platform::start_job(home, &job)
}

fn standalone_prefix(run: &Run) -> String {
    let family = if cfg!(target_os = "macos") {
        "mac"
    } else {
        std::env::consts::OS
    };
    format!("dev.pax.portal.{family}.{}.", run.project.operation)
}

fn agent_program(home: &Path) -> String {
    platform::executable(home).to_string_lossy().into_owned()
}

pub(crate) fn stop_standalone(home: &Path, run: &Run) -> Result<()> {
    stop_presentations(home, &standalone_prefix(run))
}

fn stop_presentations(home: &Path, prefix: &str) -> Result<()> {
    for name in jobs()?.into_keys().filter(|name| name.starts_with(prefix)) {
        platform::stop_job(home, &name)?;
        let _ = fs::remove_file(home.join("jobs").join(format!("{name}.instance.json")));
    }
    Ok(())
}

pub(crate) fn sync_standalone(home: &Path, run: &Run, server: &Registration) -> Result<Standalone> {
    let target = run
        .project
        .targets
        .iter()
        .find(|t| t.is_desktop())
        .context("The project has no desktop build selected")?;
    let generation = match server.builds.get(target) {
        Some(b) if b.generation > 0 => b.generation,
        None if run.project.external => 0,
        _ => return Ok(Standalone::Launching),
    };
    let name = format!("{}{generation}", standalone_prefix(run));
    let receipt = home.join("jobs").join(format!("{name}.instance.json"));
    if let Some(job) = jobs()?.get(&name) {
        return Ok(match job {
            Job::Running => match fs::read(&receipt) {
                Ok(bytes) => {
                    let id = serde_json::from_slice::<String>(&bytes)?;
                    if *target == Target::Macos || server.instances.iter().any(|peer| peer.id == id)
                    {
                        Standalone::Running(id)
                    } else if receipt
                        .metadata()?
                        .modified()?
                        .elapsed()
                        .unwrap_or_default()
                        > Duration::from_secs(90)
                    {
                        Standalone::Failed(format!("The {} preview did not connect to its project server. See the operation log.", target.name()))
                    } else {
                        Standalone::Launching
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Standalone::Launching,
                Err(e) => return Err(e.into()),
            },
            Job::Exited(0) => Standalone::Closed,
            Job::Exited(code) => Standalone::Failed(format!(
                "{} launch exited ({code}). See the operation log.",
                target.name()
            )),
        });
    }
    stop_standalone(home, run)?;
    let log = home
        .join("logs")
        .join(format!("{}.log", run.project.operation));
    let _ = fs::remove_file(&receipt);
    let mut env = run.tools.environment.clone();
    env.insert(
        "PAX_DEV_INSTANCE_FILE".into(),
        receipt.to_string_lossy().into_owned(),
    );
    let mut args = vec![
        agent_program(home),
        "--run-worker".into(),
        run.tools.cli.display().to_string(),
        "run".into(),
        "--optimized-dev".into(),
        "--target".into(),
        target.name().into(),
        "--path".into(),
        run.project.root.display().to_string(),
    ];
    worker_options(&mut args, &run.tools);
    let job = JobSpec {
        label: name,
        program_arguments: args,
        working_directory: run.project.root.clone(),
        environment_variables: env,
        standard_out_path: log.clone(),
        standard_error_path: log,
    };
    platform::start_job(home, &job)?;
    Ok(Standalone::Launching)
}

fn launch_error(code: i32, log: &str) -> String {
    let mut plain = String::new();
    let mut chars = log.chars();
    while let Some(ch) = chars.next() {
        if ch == '\u{001b}' {
            for ch in chars.by_ref() {
                if ch.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            plain.push(ch)
        }
    }
    let lines = plain.lines().map(str::trim).collect::<Vec<_>>();
    let reason = lines
        .iter()
        .rev()
        .find_map(|s| s.strip_prefix("NSLocalizedFailureReason = "))
        .or_else(|| lines.iter().rev().find_map(|s| s.strip_prefix("ERROR: ")))
        .or_else(|| lines.iter().rev().find_map(|s| s.strip_prefix("0: ")))
        .unwrap_or("See the device launch log.");
    format!("Launch exited ({code}). {reason}")
}

pub(crate) fn stop_device(home: &Path, run: &Run, id: &str) -> Result<()> {
    stop_presentations(
        home,
        &format!("dev.pax.portal.mobile.{}.{id}.", run.project.operation),
    )
}

pub(crate) fn stop_mobile(home: &Path, run: &Run) -> Result<()> {
    stop_presentations(
        home,
        &format!("dev.pax.portal.mobile.{}.", run.project.operation),
    )
}

pub(crate) fn sync_mobile(
    home: &Path,
    run: &Run,
    server: &Registration,
    device: &AppleDevice,
    attempt: u32,
) -> Result<MobileState> {
    let variant = device.variant();
    let Some(build) = server.builds.get(&variant) else {
        return Ok(MobileState::Building);
    };
    let prefix = format!(
        "dev.pax.portal.mobile.{}.{}.",
        run.project.operation, device.id
    );
    let label = format!("{prefix}{}.{attempt}", build.generation);
    let dir = home.join("jobs");
    let receipt = dir.join(format!("{label}.instance.json"));
    let connected = dir.join(format!("{label}.connected"));
    let phase = dir.join(format!("{label}.phase"));
    let log = home.join("logs").join(format!("{label}.log"));
    let job = jobs()?.get(&label).copied();
    if let Some(job) = job {
        if let Ok(bytes) = fs::read(&receipt) {
            let id: String = serde_json::from_slice(&bytes)?;
            if let Some(peer) = server.instances.iter().find(|i| i.id == id) {
                if let Some(e) = &peer.rejection {
                    return Ok(MobileState::Failed(e.clone()));
                }
                if peer.applied.is_some() {
                    if !connected.exists() {
                        fs::write(&connected, [])?
                    }
                    return Ok(MobileState::Running(id));
                }
            }
            if connected.exists() {
                return Ok(MobileState::Disconnected);
            }
        }
        return Ok(match job {
            Job::Running if fs::read_to_string(&phase).as_deref().ok() == Some("installing") => {
                MobileState::Installing
            }
            Job::Running if fs::read_to_string(&phase).as_deref().ok() == Some("waiting") => {
                if phase.metadata()?.modified()?.elapsed().unwrap_or_default()
                    > Duration::from_secs(120)
                {
                    MobileState::Failed("The app did not connect. Check that the device is unlocked, allows local network access and can reach the Mac, then retry.".into())
                } else {
                    MobileState::Waiting
                }
            }
            Job::Running => MobileState::Launching,
            Job::Exited(0) => MobileState::Disconnected,
            Job::Exited(code) => MobileState::Failed(launch_error(code, &log_tail(&log)?)),
        });
    }
    if let Some(error) = &build.error {
        return Ok(MobileState::Failed(error.clone()));
    }
    if build.generation == 0 || build.building {
        return Ok(MobileState::Building);
    }
    stop_presentations(home, &prefix)?;
    let mut env = run.tools.environment.clone();
    env.insert(
        "PAX_DEV_INSTANCE_FILE".into(),
        receipt.to_string_lossy().into_owned(),
    );
    env.insert("PAX_MOBILE_PHASE_FILE".into(), phase.display().to_string());
    let mut args = vec![
        agent_program(home),
        "--run-worker".into(),
        run.tools.cli.display().to_string(),
        "run".into(),
        "--optimized-dev".into(),
        "--path".into(),
        run.project.root.display().to_string(),
        "--target".into(),
        variant.platform().into(),
        "--ios-device".into(),
        format!("{}:{}", variant.sdk().unwrap(), device.id),
    ];
    worker_options(&mut args, &run.tools);
    let job = JobSpec {
        label,
        program_arguments: args,
        working_directory: run.project.root.clone(),
        environment_variables: env,
        standard_out_path: log.clone(),
        standard_error_path: log,
    };
    platform::start_job(home, &job)?;
    Ok(MobileState::Launching)
}

pub(crate) fn remove_job(home: &Path, run: &Run) -> Result<()> {
    platform::stop_job(home, &label(run))
}

pub(crate) fn framework_checkout(root: &Path) -> Option<&Path> {
    root.ancestors().find(|p| {
        p.join("pax-cli/Cargo.toml").is_file() && p.join("pax-compiler/Cargo.toml").is_file()
    })
}

fn bundled_cli(executable: &Path) -> Option<PathBuf> {
    let macos = executable.parent()?;
    let contents = macos.parent()?;
    if macos.file_name()? != "MacOS" || contents.file_name()? != "Contents" {
        return None;
    }
    let cli = contents.join("Helpers/pax-cli");
    cli.is_file().then_some(cli)
}

impl Toolchain {
    pub fn resolve(root: &Path, framework: Option<&Path>) -> Result<Self> {
        let mut tools = Self::for_invocation(root, framework, None)?;
        tools
            .environment
            .insert("PAX_HOT_RELOAD".into(), "pax".into());
        Ok(tools)
    }

    pub(crate) fn for_invocation(
        root: &Path,
        framework: Option<&Path>,
        invoking: Option<&Path>,
    ) -> Result<Self> {
        let home = crate::home_dir()?;
        let checkout = framework_checkout(root);
        let cli_name = format!("pax-cli{}", std::env::consts::EXE_SUFFIX);
        let packaged = std::env::current_exe()
            .ok()
            .and_then(|exe| bundled_cli(&exe));
        // A distributed app can move between Macs. Its build checkout is only
        // a development fallback for a shell which has no packaged toolchain.
        let development_root = framework.filter(|_| packaged.is_none());
        let framework = checkout
            .map(Path::to_owned)
            .or_else(|| std::env::var_os("PAX_WORKSPACE_ROOT").map(PathBuf::from))
            .or_else(|| development_root.map(Path::to_path_buf));
        let mut paths = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .collect::<Vec<_>>();
        let cargo_home = std::env::var_os("CARGO_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".cargo"));
        let mut defaults = vec![cargo_home.join("bin")];
        if cfg!(target_os = "macos") {
            defaults.extend([
                PathBuf::from("/opt/homebrew/bin"),
                PathBuf::from("/usr/local/bin"),
            ]);
        }
        for dir in defaults {
            if dir.is_dir() && !paths.contains(&dir) {
                paths.push(dir);
            }
        }
        let version = fs::read_to_string(root.join(".nvmrc")).ok().or_else(|| {
            framework
                .as_ref()
                .and_then(|p| fs::read_to_string(p.join(".nvmrc")).ok())
        });
        if let Some(version) = version {
            let bin = home
                .join(".nvm/versions/node")
                .join(format!("v{}", version.trim().trim_start_matches('v')))
                .join("bin");
            if bin.is_dir() {
                paths.insert(0, bin);
            }
        }
        let path = std::env::join_paths(&paths)?;
        let requested = std::env::var_os("PAX_CLI").map(PathBuf::from);
        // A checkout CLI can live in an external CARGO_TARGET_DIR. Verify its
        // source checkout and identity before reusing a binary shared by worktrees.
        let invoking_checkout_cli = checkout.zip(invoking).and_then(|(checkout, cli)| {
            let built_from = Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()?
                .canonicalize()
                .ok()?;
            let cli = cli.canonicalize().ok()?;
            (built_from == checkout && std::env::current_exe().ok()?.canonicalize().ok()? == cli)
                .then_some(cli)
        });
        let cli = if let Some(cli) = invoking_checkout_cli {
            cli
        } else if let Some(checkout) = checkout {
            let dir = checkout.join("target");
            // Prefer this checkout even if the shell/GUI was launched from another one.
            match ["debug", "release"]
                .iter()
                .map(|profile| dir.join(profile).join(&cli_name))
                .find(|p| p.is_file())
            {
                Some(cli) => cli,
                None => {
                    let status = Command::new("cargo")
                        .current_dir(checkout)
                        .env("PATH", &path)
                        .args(["build", "-p", "pax-cli", "--target-dir"])
                        .arg(&dir)
                        .status()
                        .context("Building this Pax checkout requires Cargo on this workstation")?;
                    ensure!(
                        status.success(),
                        "Build the Pax CLI for {}",
                        checkout.display()
                    );
                    dir.join("debug").join(&cli_name)
                }
            }
        } else if let Some(cli) = invoking {
            cli.into()
        } else if let Some(cli) = requested {
            if cli.components().count() == 1 {
                paths
                    .iter()
                    .map(|p| p.join(&cli))
                    .find(|p| p.is_file())
                    .unwrap_or(cli)
            } else {
                cli
            }
        } else if let Some(cli) = packaged {
            cli
        } else {
            framework
                .as_ref()
                .map(|p| p.join("target/debug").join(&cli_name))
                .filter(|p| p.is_file())
                .or_else(|| {
                    paths
                        .iter()
                        .map(|p| p.join(&cli_name))
                        .find(|p| p.is_file())
                })
                .context("Set PAX_CLI to a Pax CLI with dev servers support")?
        }
        .canonicalize()
        .context("Resolve Pax CLI executable")?;
        let mut environment = BTreeMap::new();
        environment.insert(
            "PATH".into(),
            path.into_string()
                .map_err(|_| anyhow!("Tool paths must be UTF-8"))?,
        );
        if let Some(framework) = framework {
            environment.insert(
                "PAX_WORKSPACE_ROOT".into(),
                framework.to_string_lossy().into_owned(),
            );
        }
        // The worker runs in the project directory, even when the caller used --path.
        if let Some(sdk) = std::env::var_os("PAX_HOST_SDK_DIR") {
            let sdk = std::path::absolute(sdk).context("Resolve PAX_HOST_SDK_DIR")?;
            environment.insert(
                "PAX_HOST_SDK_DIR".into(),
                sdk.into_os_string()
                    .into_string()
                    .map_err(|_| anyhow!("The host SDK path must be UTF-8"))?,
            );
        }
        for key in [
            "CARGO_HOME",
            "CARGO_BUILD_JOBS",
            "PAX_WASM_OPT",
            "PAX_WASM_BINDGEN",
            "PAX_WASM_SPLIT",
            "LIBCLANG_PATH",
            "RUSTUP_HOME",
            "CARGO_TARGET_DIR",
            "CARGO_BUILD_TARGET_DIR",
            "CARGO_BUILD_BUILD_DIR",
            "CARGO_PROFILE_DEV_DEBUG",
            "CARGO_INCREMENTAL",
            "XDG_STATE_HOME",
            "XDG_DATA_HOME",
            "XDG_RUNTIME_DIR",
            "DBUS_SESSION_BUS_ADDRESS",
            "DISPLAY",
            "WAYLAND_DISPLAY",
            "XAUTHORITY",
            "GDK_BACKEND",
            "GSK_RENDERER",
            "PAX_GPU_DEVICE_UUID",
            "VK_DRIVER_FILES",
            "PKG_CONFIG_PATH",
            "CMAKE_PREFIX_PATH",
            "CC",
            "CXX",
            "RUSTFLAGS",
            "CARGO_ENCODED_RUSTFLAGS",
            "CARGO_NET_OFFLINE",
            "INCLUDE",
            "LIB",
            "LIBPATH",
            "WindowsSdkDir",
            "WindowsSDKVersion",
            "VCToolsInstallDir",
            "VSINSTALLDIR",
            "VCINSTALLDIR",
            "VSCMD_ARG_TGT_ARCH",
            "NUGET_PACKAGES",
            "DOTNET_ROOT",
            "DEVELOPER_DIR",
            "PAX_DESIGN_SERVER_ADVERTISE_HOST",
            "PAX_TELEMETRY",
            "PAX_IOS_DEVELOPMENT_TEAM",
        ] {
            if let Ok(value) = std::env::var(key) {
                environment.insert(key.into(), value);
            }
        }
        Ok(Self { cli, environment })
    }
}

pub(crate) fn choose<'a>(
    servers: &'a [Registration],
    selected: Option<&str>,
) -> Result<Option<&'a Registration>> {
    let server = match selected {
        Some(id) => Some(
            servers
                .iter()
                .find(|s| s.id == id)
                .context("The selected server is no longer available for this project")?,
        ),
        None => match servers {
            [] => None,
            [one] => Some(one),
            many => bail!(
                "Several servers match. Choose --server from: {}",
                many.iter()
                    .map(|s| s.id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        },
    };
    if server.is_some_and(|s| !s.template_reload) {
        bail!("The selected server has template reload disabled");
    }
    Ok(server)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retries_advance_only_the_requested_target() -> Result<()> {
        let home = tempfile::tempdir()?;
        let jobs = home.path().join("jobs");
        fs::create_dir(&jobs)?;
        retry_build(home.path(), "operation", Target::Web)?;
        retry_build(home.path(), "operation", Target::IosSimulator)?;
        retry_build(home.path(), "operation", Target::Web)?;
        let attempts: BTreeMap<String, u64> =
            serde_json::from_slice(&fs::read(jobs.join("operation.targets.retry.json"))?)?;
        assert_eq!(
            attempts,
            [("ios-simulator".into(), 1), ("web".into(), 2)].into()
        );
        Ok(())
    }

    #[test]
    fn packaged_cli_is_resolved_relative_to_the_relocated_app() -> Result<()> {
        let project = tempfile::tempdir()?;
        let contents = project.path().join("Pax Portal.app/Contents");
        fs::create_dir_all(contents.join("MacOS"))?;
        fs::create_dir_all(contents.join("Helpers"))?;
        let launcher = contents.join("MacOS/Pax Portal");
        let cli = contents.join("Helpers/pax-cli");
        assert!(bundled_cli(&launcher).is_none());
        fs::write(&cli, [])?;
        assert_eq!(bundled_cli(&launcher), Some(cli));
        assert!(bundled_cli(&project.path().join("target/debug/portal-session")).is_none());
        Ok(())
    }

    #[test]
    fn older_servers_promote_edits_and_builds_but_ignore_browser_churn() {
        let mut before: Registration = serde_json::from_value(serde_json::json!({
            "id": "server", "project_root": "/project", "port": 1234, "template_reload": true,
            "instances": [{"id":"tab", "target":"web", "capabilities":[],
                "applied":{"logic_revision_id":"logic","template_version":2}}]
        }))
        .unwrap();
        let mut after = before.clone();
        after.instances[0].id = "fresh-tab".into();
        assert!(!after.advanced_since(&before));
        after.instances.clear();
        assert!(!after.advanced_since(&before));
        after = before.clone();
        after.instances[0]
            .applied
            .as_mut()
            .unwrap()
            .template_version += 1;
        assert!(after.advanced_since(&before));
        before = after.clone();
        assert!(!after.advanced_since(&before));
        after.builds.insert(
            Target::Web,
            Build {
                generation: 1,
                building: false,
                error: None,
            },
        );
        assert!(after.advanced_since(&before));
    }

    #[test]
    fn multiple_candidates_require_a_live_compatible_selection() {
        let server = |name: &str, reload| Registration {
            id: name.into(),
            project_root: "/project".into(),
            port: 1234,
            template_reload: reload,
            activity_ms: None,
            mobile_previews: false,
            launch_id: None,
            builds: Default::default(),
            instances: Vec::new(),
        };
        let servers = [server("old", false), server("live", true)];
        assert!(choose(&servers, None)
            .unwrap_err()
            .to_string()
            .contains("old, live"));
        assert!(choose(&servers, Some("old"))
            .unwrap_err()
            .to_string()
            .contains("disabled"));
        assert!(choose(&servers, Some("missing")).is_err());
        assert_eq!(choose(&servers, Some("live")).unwrap().unwrap().id, "live");
        assert!(choose(&[], None).unwrap().is_none());
    }

    #[test]
    fn an_occupied_preferred_port_yields_an_actionable_error() -> Result<()> {
        let owner = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = owner.local_addr()?.port();
        assert!(available_port(Some(port))
            .unwrap_err()
            .to_string()
            .contains(&port.to_string()));
        drop(owner);
        assert_eq!(available_port(Some(port))?, port);
        Ok(())
    }
}
