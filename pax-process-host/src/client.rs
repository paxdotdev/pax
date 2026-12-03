use crate::api::{
    Command, Cursor, Envelope, Phase, Project, Reply, Snapshot, Standalone, Target, Toolchain,
    VERSION,
};
use crate::platform;
use crate::transport::{Connection, Stream};
use anyhow::{bail, ensure, Context, Result};
use std::fs::{self, File};
use std::io;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub struct Client {
    directory: PathBuf,
}

impl Client {
    pub fn local() -> Result<Self> {
        Ok(Self {
            directory: crate::directory()?,
        })
    }

    pub(crate) fn log_path(&self, operation: &str) -> PathBuf {
        self.directory.join("logs").join(format!("{operation}.log"))
    }

    /// Read the version from the running local host without installing or starting a service.
    pub fn running_version(&self) -> Result<u32> {
        let stream = self.running_socket()?;
        stream.set_read_timeout(Some(Duration::from_secs(8)))?;
        stream.set_write_timeout(Some(Duration::from_secs(8)))?;
        let mut connection = Connection::new(stream);
        connection.send(&Envelope {
            version: VERSION,
            command: Command::AgentVersion,
        })?;
        match connection.receive()? {
            Reply::AgentVersion(version) => Ok(version),
            Reply::Error(error) => bail!("{error}"),
            _ => bail!("Expected the process host version"),
        }
    }

    fn current_cli_host(&self) -> bool {
        self.running_version()
            .is_ok_and(|v| v >= crate::api::HOST_VERSION)
    }

    /// Install or reconnect to the process host supplied by this Pax CLI.
    pub(crate) fn ensure_host(&self) -> Result<()> {
        if self.current_cli_host() {
            return Ok(());
        }
        self.install_from_cli(false)
    }

    /// Refresh the installed executable after rebuilding the local toolchain.
    pub(crate) fn update_host(&self) -> Result<()> {
        self.install_from_cli(true)
    }

    fn install_from_cli(&self, update: bool) -> Result<()> {
        let _lock = self.launch_lock()?;
        let running = self.running_version().ok();
        if matches!(running, Some(v) if v > crate::api::HOST_VERSION
            || (!update && v == crate::api::HOST_VERSION))
        {
            return Ok(());
        }
        let installed = platform::executable(&self.directory);
        let source = std::env::current_exe()?.canonicalize()?;
        // An older worktree may be the first caller after a logout or a host crash.
        // Keep a newer installed host even when its socket is temporarily unavailable.
        let installed_version = if source != installed && installed.is_file() {
            std::process::Command::new(&installed)
                .arg("--pax-process-host-version")
                .output()
                .ok()
                .filter(|result| result.status.success())
                .and_then(|result| {
                    String::from_utf8_lossy(&result.stdout)
                        .trim()
                        .parse::<u32>()
                        .ok()
                })
        } else {
            None
        };
        if source != installed && installed_version.is_none_or(|v| v <= crate::api::HOST_VERSION) {
            let changed = platform::install_executable(&self.directory, &source)?;
            if !changed && matches!(running, Some(v) if v == crate::api::HOST_VERSION) {
                return Ok(());
            }
        }
        platform::install_service(&self.directory)?;
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(12) {
            if self.current_cli_host() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        bail!(
            "Pax Process Host could not start the CLI service. See {}",
            self.directory.join("service.log").display()
        )
    }

    pub fn preview_tools(&self, operation: String) -> Result<Toolchain> {
        match self.request(Command::PreviewTools { operation })? {
            Reply::Toolchain(tools) => Ok(tools),
            _ => bail!("Expected the project toolchain"),
        }
    }

    fn launch_lock(&self) -> Result<File> {
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.directory.join("sessions-launch.lock"))?;
        lock.lock()?;
        Ok(lock)
    }

    pub(crate) fn running_socket(&self) -> io::Result<Stream> {
        Stream::connect(crate::transport::endpoint(&self.directory)?)
    }
    pub(crate) fn connect(&self) -> Result<Stream> {
        let installed = || -> Result<bool> {
            #[cfg(target_os = "macos")]
            if platform::legacy_service()? {
                return Ok(false);
            }
            Ok(platform::executable(&self.directory).is_file())
        };
        if installed()? {
            if let Ok(stream) = self.running_socket() {
                return Ok(stream);
            }
        }
        let _lock = self.launch_lock()?;
        if installed()? {
            if let Ok(stream) = self.running_socket() {
                return Ok(stream);
            }
        }
        platform::ensure_service(&self.directory)?;
        let limit = Instant::now() + Duration::from_secs(12);
        while Instant::now() < limit {
            if let Ok(s) = self.running_socket() {
                return Ok(s);
            }
            std::thread::sleep(Duration::from_millis(80));
        }
        bail!(
            "Could not connect to Pax Process Host. See {}",
            self.directory.join("service.log").display()
        );
    }

    pub fn request(&self, command: Command) -> Result<Reply> {
        let s = self.connect()?;
        s.set_read_timeout(Some(Duration::from_secs(
            if matches!(command, Command::Watch { .. }) {
                45
            } else {
                120
            },
        )))?;
        let mut connection = Connection::new(s);
        connection.send(&Envelope {
            version: VERSION,
            command,
        })?;
        match connection.receive()? {
            Reply::Error(e) => bail!("{e}"),
            reply => Ok(reply),
        }
    }

    pub fn watch(&self, after: Option<Cursor>) -> Result<Snapshot> {
        let command = Command::Watch { after };
        let reply = match self.request(command.clone()) {
            Err(e)
                if e.downcast_ref::<io::Error>().is_some_and(|e| {
                    matches!(
                        e.kind(),
                        io::ErrorKind::UnexpectedEof
                            | io::ErrorKind::ConnectionReset
                            | io::ErrorKind::BrokenPipe
                    )
                }) =>
            {
                // Long polls commonly straddle a service update. A cursor from
                // the previous epoch requests a full snapshot from its successor.
                self.request(command)?
            }
            result => result?,
        };
        match reply {
            Reply::Snapshot(s) => Ok(s),
            _ => bail!("Expected a session snapshot"),
        }
    }

    pub fn run(
        &self,
        root: &Path,
        framework: Option<&Path>,
        server: Option<String>,
    ) -> Result<Project> {
        let root = fs::canonicalize(root)?;
        let tools = Toolchain::resolve(&root, framework)?;
        self.project_command(Command::Run {
            root,
            tools,
            server,
        })
    }

    pub fn run_on(
        &self,
        root: &Path,
        framework: Option<&Path>,
        target: Target,
        standalone: bool,
    ) -> Result<Project> {
        let root = root.canonicalize()?;
        let tools = Toolchain::resolve(&root, framework)?;
        self.project_command(Command::RunOn {
            root,
            tools,
            target,
            standalone,
        })
    }

    fn project_command(&self, c: Command) -> Result<Project> {
        match self.request(c)? {
            Reply::Project(p) => Ok(p),
            _ => bail!("Expected a project response"),
        }
    }
    pub fn stop(&self, project: String) -> Result<Project> {
        self.project_command(Command::Stop { project })
    }
    pub fn resume(&self, project: String) -> Result<Project> {
        self.project_command(Command::Resume { project })
    }
    pub fn log(&self, operation: String) -> Result<String> {
        match self.request(Command::Log { operation })? {
            Reply::Log(s) => Ok(s),
            _ => bail!("Expected a build log"),
        }
    }

    pub fn wait_for_mac_window(&self, project: &Project) -> Result<String> {
        self.wait_for_desktop_window(project)
    }

    /// Wait for the managed native window to open and return its runtime instance ID.
    pub fn wait_for_desktop_window(&self, project: &Project) -> Result<String> {
        let desktop = project
            .targets
            .iter()
            .copied()
            .find(|t| t.is_desktop())
            .unwrap_or_else(Target::local_desktop);
        self.wait_for_target(project, desktop)?;
        let mut after = None;
        loop {
            let snapshot = self.watch(after)?;
            let p = snapshot
                .projects
                .iter()
                .find(|p| p.id == project.id)
                .context("Project disappeared")?;
            ensure!(
                p.operation == project.operation
                    && matches!(p.phase, Phase::Ready | Phase::Starting),
                "Desktop launch ended"
            );
            match &p.standalone {
                Some(Standalone::Running(id)) => return Ok(id.clone()),
                Some(Standalone::Closed) => bail!("The desktop window closed"),
                Some(Standalone::Failed(e)) => bail!("{e}"),
                _ => after = Some(snapshot.cursor),
            }
        }
    }

    pub fn wait_for_mobile(&self, project: &Project, device: &str) -> Result<String> {
        let mut after = None;
        loop {
            let snapshot = self.watch(after)?;
            let p = snapshot
                .projects
                .iter()
                .find(|p| p.id == project.id)
                .context("Project disappeared")?;
            ensure!(
                p.operation == project.operation
                    && matches!(p.phase, Phase::Starting | Phase::Ready),
                "Mobile launch ended: {}",
                p.detail.as_deref().unwrap_or(p.phase.label())
            );
            if let Some(m) = p
                .mobile
                .iter()
                .find(|m| m.device.id.eq_ignore_ascii_case(device))
            {
                match &m.state {
                    crate::api::MobileState::Running(id) => return Ok(id.clone()),
                    crate::api::MobileState::Disconnected => {
                        bail!("Device disconnected. Reconnect it and retry.")
                    }
                    crate::api::MobileState::Failed(err) => bail!("{err}"),
                    _ => {}
                }
            }
            after = Some(snapshot.cursor);
        }
    }

    pub fn wait_for_web(&self, project: Project) -> Result<String> {
        self.wait_for_target(&project, Target::Web)?
            .url
            .context("Missing Web URL")
    }

    pub fn wait_for_target(&self, project: &Project, target: Target) -> Result<Project> {
        let mut after = None;
        loop {
            let snapshot = self.watch(after)?;
            let current = snapshot
                .projects
                .iter()
                .find(|p| p.id == project.id)
                .context("Project disappeared")?;
            ensure!(
                current.operation == project.operation,
                "This project start was superseded"
            );
            match current.phase {
                Phase::Ready => {
                    if let Some(build) = current.builds.get(&target) {
                        if build.generation > 0 {
                            return Ok(current.clone());
                        }
                        if let Some(error) = &build.error {
                            bail!("{error}");
                        }
                    } else if current.builds.is_empty() && current.url.is_some() {
                        return Ok(current.clone());
                    }
                    after = Some(snapshot.cursor);
                }
                Phase::Starting => after = Some(snapshot.cursor),
                other => bail!(
                    "{}: {} (operation {})",
                    other.label(),
                    current.detail.as_deref().unwrap_or("Project run ended"),
                    current.operation
                ),
            }
        }
    }
}
