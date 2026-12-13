use super::database::{Database, Run};
use crate::api::{
    CliRun, Command, MobilePreview, MobileState, Phase, Project, Reply, Standalone, Target,
    Toolchain,
};
use crate::workstation::{self, Job};
use anyhow::{bail, ensure, Context, Result};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub(crate) struct Sessions {
    home: PathBuf,
    inventory: Option<(PathBuf, Instant, Vec<crate::api::AppleDevice>)>,
    database: Database,
    next_check: HashMap<String, Instant>,
    // Connections that reconnect with the same invocation ID replace the old socket.
    connections: HashMap<String, u64>,
    recovering: HashMap<String, Instant>,
    observations: HashMap<String, workstation::Registration>,
    standalone: HashMap<String, Standalone>,
    mobile: HashMap<String, Vec<MobilePreview>>,
}

impl Sessions {
    pub fn open(home: &Path) -> Result<Self> {
        let database = Database::open(&home.join("sessions.sqlite3"))?;
        let deadline = Instant::now() + Duration::from_secs(30);
        let recovering = database
            .attached_ids()?
            .into_iter()
            .map(|id| (id, deadline))
            .collect();
        Ok(Self {
            home: home.into(),
            inventory: None,
            database,
            recovering,
            connections: HashMap::new(),
            next_check: HashMap::new(),
            observations: HashMap::new(),
            standalone: HashMap::new(),
            mobile: HashMap::new(),
        })
    }

    pub fn projects(&self) -> Result<Vec<Project>> {
        Ok(self
            .database
            .all()?
            .into_iter()
            .map(|r| {
                let mut p = r.project;
                p.mobile = self.mobile.get(&p.operation).cloned().unwrap_or_default();
                if p.phase == Phase::Ready {
                    p.standalone = self.standalone.get(&p.operation).cloned();
                    if let Some(observed) = self.observations.get(&p.operation) {
                        p.instances = observed.instances.clone();
                        p.instances.sort_by(|a, b| a.id.cmp(&b.id));
                        p.builds = observed.builds.clone();
                        if !p.builds.is_empty()
                            && !p.builds.get(&Target::Web).is_some_and(|b| b.generation > 0)
                        {
                            p.url = None;
                        }
                    }
                }
                p
            })
            .collect())
    }

    pub fn handle(&mut self, command: Command) -> Result<Reply> {
        match command {
            Command::Discover { tools } => {
                let mut candidates = Vec::new();
                for server in workstation::discover(None, &tools)? {
                    let owned = self
                        .database
                        .at_root(&server.project_root)?
                        .is_some_and(|run| {
                            !run.project.external
                                && matches!(run.project.phase, Phase::Starting | Phase::Ready)
                                && server.launch_id.as_ref() == Some(&run.project.operation)
                        });
                    candidates.push(server.advertised(!owned));
                }
                Ok(Reply::Servers(candidates))
            }
            Command::Targets { project } => {
                let tools = self.database.get(&project)?.tools;
                Ok(Reply::Targets(
                    self.targets(&tools, Duration::from_secs(2))?,
                ))
            }
            Command::DiscoverTargets { tools } => Ok(Reply::Targets(
                self.targets(&tools, Duration::from_secs(2))?,
            )),
            Command::RunMobile {
                root,
                tools,
                device,
            } => self.run_mobile(&root, &tools, &device).map(Reply::Project),
            Command::SelectMobile { project, device } => {
                let run = self.database.get(&project)?;
                self.run_mobile(&run.project.root, &run.tools, &device)
                    .map(Reply::Project)
            }
            Command::Run {
                root,
                tools,
                server,
            } => self
                .run(&root, &tools, server.as_deref())
                .map(Reply::Project),
            Command::RunOn {
                root,
                tools,
                target,
                standalone,
            } => self
                .run_on(&root, &tools, None, target, standalone)
                .map(Reply::Project),
            Command::SelectTarget {
                project,
                target,
                standalone,
            } => {
                let run = self.database.get(&project)?;
                self.run_on(&run.project.root, &run.tools, None, target, standalone)
                    .map(Reply::Project)
            }
            Command::Resume { project } => {
                let run = self.database.get(&project)?;
                self.run_on(
                    &run.project.root,
                    &run.tools,
                    None,
                    run.project.targets[0],
                    run.standalone,
                )
                .map(Reply::Project)
            }
            Command::Stop { project } => {
                let run = self.database.get(&project)?;
                if run.project.phase != Phase::Stopped {
                    self.database.phase(&run, Phase::Stopping, None)?;
                    self.stop(&run)?;
                }
                Ok(Reply::Project(self.database.get(&project)?.project))
            }
            Command::Log { operation } => {
                ensure!(
                    self.database.log_exists(&operation)?,
                    "No managed build log for this operation"
                );
                Ok(Reply::Log(workstation::log_tail(
                    &self.log_path(&operation),
                )?))
            }

            Command::KeepRunning { project, operation } => Ok(Reply::Project(
                self.database.keep(&project, &operation)?.project,
            )),
            Command::PreviewTools { operation } => {
                let run = self
                    .database
                    .all()?
                    .into_iter()
                    .find(|r| r.project.operation == operation)
                    .context("Preview operation ended")?;
                Ok(Reply::Toolchain(run.tools))
            }
            Command::AgentVersion
            | Command::CliCapabilities
            | Command::Acquire { .. }
            | Command::Watch { .. } => {
                bail!("Unexpected transport command")
            }
        }
    }

    fn log_path(&self, operation: &str) -> PathBuf {
        self.home.join("logs").join(format!("{operation}.log"))
    }

    fn targets(
        &mut self,
        tools: &Toolchain,
        max_age: Duration,
    ) -> Result<Vec<crate::api::AppleDevice>> {
        if let Some((cli, checked, list)) = &self.inventory {
            if cli == &tools.cli && checked.elapsed() < max_age {
                return Ok(list.clone());
            }
        }
        let list = workstation::devices(tools)?;
        self.inventory = Some((tools.cli.clone(), Instant::now(), list.clone()));
        Ok(list)
    }

    fn run_mobile(&mut self, root: &Path, tools: &Toolchain, id: &str) -> Result<Project> {
        let device = self
            .targets(tools, Duration::from_secs(15))?
            .into_iter()
            .find(|d| d.id.eq_ignore_ascii_case(id))
            .context("Device unavailable. Reconnect it and refresh targets.")?;
        ensure!(
            device
                .id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-'),
            "Invalid Apple device identifier"
        );
        let p = self.run_on(root, tools, None, device.variant(), false)?;
        if p.external {
            let server = workstation::discover(Some(&p.root), tools)?
                .into_iter()
                .find(|s| Some(&s.id) == p.server_id.as_ref())
                .context("External project server disconnected")?;
            ensure!(server.mobile_previews && server.builds.contains_key(&device.variant()),"The external server must publish this Apple build and a reachable mobile preview endpoint.");
        }
        let retry = self.mobile.get(&p.operation).is_some_and(|v| {
            v.iter().any(|m| {
                m.device.id == device.id
                    && matches!(m.state, MobileState::Failed(_) | MobileState::Disconnected)
            })
        });
        self.database.request_device(&p.operation, &device, retry)?;
        self.database.keep_device(&p.operation, &device.id)?;
        if retry {
            if self
                .observations
                .get(&p.operation)
                .and_then(|s| s.builds.get(&device.variant()))
                .is_some_and(|b| b.error.is_some())
            {
                workstation::retry_build(&self.home, &p.operation, device.variant())?;
            }
            if let Some(rows) = self.mobile.get_mut(&p.operation) {
                rows.retain(|m| m.device.id != device.id)
            }
        }
        self.next_check.remove(&p.operation);
        Ok(p)
    }

    fn stop(&mut self, run: &Run) -> Result<()> {
        self.remove_workers(run)?;
        self.database.phase(run, Phase::Stopped, None)?;
        Ok(())
    }

    fn remove_workers(&mut self, run: &Run) -> Result<()> {
        if !self.database.devices(&run.project.operation)?.is_empty() {
            workstation::stop_mobile(&self.home, run)?;
        }
        self.mobile.remove(&run.project.operation);
        if run.standalone {
            workstation::stop_standalone(&self.home, run)?;
        }
        self.standalone.remove(&run.project.operation);
        if !run.project.external {
            workstation::remove_job(&self.home, run)?;
        }
        self.next_check.remove(&run.project.operation);
        Ok(())
    }

    fn launch(&self, run: &Run) -> Result<()> {
        let port = workstation::available_port(run.preferred_port)?;
        self.database.prefer_port(run, port)?;
        workstation::start_job(&self.home, run, port)
    }

    fn reconcile(&mut self, run: &Run, job: Option<Job>) -> Result<()> {
        if let Err(error) = self.observe(run, job) {
            self.fail(run, error)?;
        }
        Ok(())
    }

    fn fail(&mut self, run: &Run, error: anyhow::Error) -> Result<()> {
        self.remove_workers(run)?;
        self.database
            .phase(run, Phase::Failed, Some(&format!("{error:#}")))?;
        if !run.project.external {
            let mut log = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.log_path(&run.project.operation))?;
            writeln!(log, "Pax Process Host: {error:#}")?;
        }
        Ok(())
    }

    fn run(&mut self, root: &Path, tools: &Toolchain, requested: Option<&str>) -> Result<Project> {
        self.run_on(root, tools, requested, Target::Web, false)
    }

    fn run_on(
        &mut self,
        root: &Path,
        tools: &Toolchain,
        requested: Option<&str>,
        target: Target,
        standalone: bool,
    ) -> Result<Project> {
        self.open_project(root, tools, requested, target, standalone, None)
    }

    fn open_project(
        &mut self,
        root: &Path,
        tools: &Toolchain,
        requested: Option<&str>,
        target: Target,
        standalone: bool,
        request: Option<&CliRun>,
    ) -> Result<Project> {
        ensure!(
            target.supported_here(),
            "Target {} is unavailable on this workstation",
            target.name()
        );
        ensure!(
            !standalone || target.is_desktop() || target == Target::Web,
            "An Apple device preview requires a mobile destination"
        );
        let root = root
            .canonicalize()
            .with_context(|| format!("Locate project {}", root.display()))?;
        ensure!(
            root.join("Cargo.toml").is_file(),
            "Select a Pax project containing Cargo.toml"
        );
        if let Some(mut run) = self.database.at_root(&root)? {
            if run.project.phase == Phase::Ready {
                let job = workstation::jobs()?.get(&workstation::label(&run)).copied();
                self.reconcile(&run, job)?;
                run = self.database.get(&run.project.id)?;
            }
            match run.project.phase {
                Phase::Starting | Phase::Ready => {
                    ensure!(
                        requested.is_none() || requested == run.project.server_id.as_deref(),
                        "Stop the current project before selecting another server"
                    );
                    let reload = |t: &Toolchain| {
                        t.environment
                            .get("PAX_HOT_RELOAD")
                            .is_none_or(|mode| mode != "off")
                    };
                    ensure!(reload(&run.tools)==reload(tools),"The active project uses a different template reload policy. Stop it before changing that policy.");
                    if let Some(req) = request {
                        ensure!(!run.project.external, "This development server is owned by a foreground process. Stop that process before starting a managed run.");
                        if let Some(port) = req.port.filter(|p| *p != 0) {
                            ensure!(Some(port)==run.preferred_port, "The active project uses port {:?}. Stop it before requesting port {port}.",run.preferred_port);
                        }
                        if let Some(checkout) = workstation::framework_checkout(&root) {
                            ensure!(run.tools.environment.get("PAX_WORKSPACE_ROOT").map(Path::new)==Some(checkout),
                                "The existing server was started with another Pax checkout. Stop it to switch to {}.",checkout.display());
                        }
                        for option in ["PAX_IOS_DEVELOPMENT_TEAM", "PAX_PORTAL_LIBDEV"] {
                            if let Some(requested) = tools.environment.get(option) {
                                ensure!(run.tools.environment.get(option).is_none_or(|v|v==requested),
                                    "The running project's {option} differs. Stop it before changing build options.");
                            }
                        }
                    }
                    if standalone
                        && matches!(
                            self.standalone.get(&run.project.operation),
                            Some(Standalone::Failed(_) | Standalone::Closed)
                        )
                    {
                        workstation::stop_standalone(&self.home, &run)?;
                        self.standalone
                            .insert(run.project.operation.clone(), Standalone::Launching);
                    }
                    let selected = self.database.select(&run, target, standalone, request)?;
                    if !selected.project.external {
                        workstation::write_targets(&self.home, &selected)?;
                        if request.is_none()
                            && target == Target::Web
                            && self
                                .observations
                                .get(&selected.project.operation)
                                .and_then(|r| r.builds.get(&target))
                                .is_some_and(|b| b.error.is_some() && !b.building)
                        {
                            workstation::retry_build(
                                &self.home,
                                &selected.project.operation,
                                target,
                            )?;
                        }
                        if selected.project.phase == Phase::Ready
                            && self
                                .observations
                                .get(&selected.project.operation)
                                .is_some_and(|r| {
                                    r.builds.is_empty()
                                        || (target.sdk().is_some() && !r.mobile_previews)
                                })
                        {
                            self.database.phase(
                                &selected,
                                Phase::Starting,
                                Some("Updating the project server"),
                            )?;
                            workstation::remove_job(&self.home, &selected)?;
                            self.launch(&selected)?;
                            self.observations.remove(&selected.project.operation);
                        }
                    }
                    self.next_check.remove(&selected.project.operation);
                    return Ok(self.database.get(&selected.project.id)?.project);
                }
                Phase::Stopping => self.stop(&run)?,
                Phase::Failed if !run.project.external => {
                    workstation::remove_job(&self.home, &run)?
                }
                _ => {}
            }
            self.next_check.remove(&run.project.operation);
        }
        let servers = workstation::discover(Some(&root), tools)?;
        let server = workstation::choose(&servers, requested)?;
        ensure!(request.is_none() || server.is_none(), "This worktree has an externally owned development server. Stop it before starting a managed run.");
        let run = self.database.begin(
            &root,
            tools,
            server.map(|s| (s.id.as_str(), s.port)),
            target,
            standalone,
            request,
        )?;
        // Process creation follows the committed launch identity. A daemon restart
        // checks launchd for this same job before submitting any replacement.
        if !run.project.external {
            if let Err(error) = self.launch(&run) {
                self.fail(&run, error)?;
            }
        }
        Ok(self.database.get(&run.project.id)?.project)
    }

    pub fn acquire(&mut self, request: CliRun, connection: u64) -> Result<Reply> {
        uuid::Uuid::parse_str(&request.id).context("Invalid CLI attachment ID")?;
        if let Some(device) = &request.device {
            ensure!(
                device.variant() == request.target
                    && !device.id.is_empty()
                    && device
                        .id
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'-'),
                "Invalid Apple preview selection"
            );
        }
        let project = if let Some(op) = self.database.prior_claim(&request)? {
            let run = self
                .database
                .at_root(&request.root)?
                .context("Original project disappeared")?;
            ensure!(
                run.project.operation == op
                    && matches!(run.project.phase, Phase::Ready | Phase::Starting),
                "Original CLI run ended"
            );
            self.database.reattach(&request.id)?;
            run.project
        } else {
            self.open_project(
                &request.root,
                &request.tools,
                None,
                request.target,
                request.target.is_desktop(),
                Some(&request),
            )?
        };
        self.recovering.remove(&request.id);
        self.connections.insert(request.id, connection);
        Ok(Reply::Project(project))
    }

    pub fn disconnect(&mut self, id: &str, connection: u64) -> Result<()> {
        if self.connections.get(id) == Some(&connection) {
            self.database.release(id)?;
            self.connections.remove(id);
            self.next_check.clear();
        }
        Ok(())
    }

    fn clean_ownership(&mut self, run: &Run) -> Result<bool> {
        if !run.project.durable && run.project.attached == 0 {
            self.database.phase(run, Phase::Stopping, None)?;
            self.stop(run)?;
            return Ok(true);
        }
        let retired = self.database.retired_previews(&run.project.operation)?;
        for preview in &retired {
            if matches!(preview.as_str(), "macos" | "linux" | "windows") {
                workstation::stop_standalone(&self.home, run)?;
                self.standalone.remove(&run.project.operation);
            } else {
                workstation::stop_device(&self.home, run, preview)?;
                if let Some(devices) = self.mobile.get_mut(&run.project.operation) {
                    devices.retain(|d| &d.device.id != preview);
                }
            }
            self.database.forget_preview(run, preview)?;
        }
        Ok(!retired.is_empty())
    }

    pub fn tick(&mut self) -> Result<()> {
        for id in self
            .recovering
            .iter()
            .filter(|(_, at)| **at <= Instant::now())
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>()
        {
            self.database.release(&id)?;
            self.recovering.remove(&id);
            self.next_check.clear();
        }
        let pending = self
            .database
            .all()?
            .into_iter()
            .filter(|r| {
                matches!(
                    r.project.phase,
                    Phase::Ready | Phase::Starting | Phase::Stopping
                ) && self
                    .next_check
                    .get(&r.project.operation)
                    .is_none_or(|at| *at <= Instant::now())
            })
            .collect::<Vec<_>>();
        if pending.is_empty() {
            return Ok(());
        }
        let jobs = workstation::jobs()?;
        for run in pending {
            let interval = if run.project.phase == Phase::Ready {
                2
            } else {
                1
            };
            self.next_check.insert(
                run.project.operation.clone(),
                Instant::now() + Duration::from_secs(interval),
            );
            if run.project.phase == Phase::Stopping {
                self.stop(&run)?;
                continue;
            }
            if self.clean_ownership(&run)? {
                continue;
            }
            self.reconcile(&run, jobs.get(&workstation::label(&run)).copied())?;
        }
        Ok(())
    }

    fn observe(&mut self, run: &Run, job: Option<Job>) -> Result<()> {
        let p = &run.project;
        if !p.root.is_dir() {
            bail!("Worktree is unavailable: {}", p.root.display());
        }
        let servers = workstation::discover(Some(&p.root), &run.tools)?;
        let server = servers.iter().find(|s| {
            if p.external {
                p.server_id.as_ref() == Some(&s.id)
            } else {
                s.launch_id.as_ref() == Some(&p.operation)
            }
        });
        if let Some(server) = server {
            if let Some(ms) = server.activity_ms {
                self.database.record_activity(run, ms)?;
            } else if self
                .observations
                .get(&p.operation)
                .is_some_and(|old| server.advanced_since(old))
            {
                self.database
                    .record_activity(run, super::database::unix_ms(std::time::SystemTime::now()))?;
            }
            self.observations
                .insert(p.operation.clone(), server.clone());
            if !p.external {
                workstation::write_targets(&self.home, run)?;
            }
            let mut mobile = Vec::new();
            for (device, attempt) in self.database.devices(&p.operation)? {
                let state = workstation::sync_mobile(&self.home, run, server, &device, attempt)
                    .unwrap_or_else(|e| MobileState::Failed(format!("{e:#}")));
                mobile.push(MobilePreview { device, state });
            }
            self.mobile.insert(p.operation.clone(), mobile);
            if run.standalone {
                let status = workstation::sync_standalone(&self.home, run, server)
                    .unwrap_or_else(|e| Standalone::Failed(format!("{e:#}")));
                self.standalone.insert(p.operation.clone(), status);
            }
            if p.phase != Phase::Ready || p.server_id.as_ref() != Some(&server.id) {
                self.database.ready(run, &server.id, server.port)?;
            }
            return Ok(());
        }
        if p.external {
            return self.database.phase(
                run,
                Phase::Disconnected,
                Some("External server disconnected. Resume to find or start a server."),
            );
        }
        match job {
            Some(Job::Running) if p.phase == Phase::Ready => self.database.phase(
                run,
                Phase::Starting,
                Some("Waiting for the managed server to respond"),
            ),
            Some(Job::Running) => Ok(()),
            Some(Job::Exited(code)) if p.server_id.is_none() && run.attempts == 0 => {
                bail!("Project build or launch exited ({code}). See the build log.")
            }
            _ => {
                ensure!(
                    run.attempts < 3,
                    "Project server exited repeatedly. Check the log and resume."
                );
                // Retain the old port on recovery. Another server advertising this
                // root must be explicitly selected rather than silently replaced.
                ensure!(
                    servers.is_empty(),
                    "Another project server now serves this worktree. Resume to attach."
                );
                self.database
                    .retry(run, "Recovering the managed project server")?;
                if job.is_some() {
                    workstation::remove_job(&self.home, run)?;
                }
                self.launch(run)?;
                self.next_check.insert(
                    p.operation.clone(),
                    Instant::now() + Duration::from_secs(2u64.pow(run.attempts + 1)),
                );
                Ok(())
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::{symlink, PermissionsExt};

    #[test]
    fn selecting_an_external_server_only_attaches_and_loss_is_persistent() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("project");
        fs::create_dir(&root)?;
        fs::write(root.join("Cargo.toml"), "[package]")?;
        let alias = temp.path().join("alias");
        symlink(&root, &alias)?;
        let registry = temp.path().join("registry.json");
        let descriptor = serde_json::json!([{
            "id": "external", "project_root": root.canonicalize()?,
            "port": 5170, "template_reload": true
        }]);
        fs::write(&registry, descriptor.to_string())?;
        let cli = temp.path().join("pax-cli");
        fs::write(&cli, "#!/bin/sh\nexec /bin/cat \"$TEST_REGISTRY\"\n")?;
        fs::set_permissions(&cli, fs::Permissions::from_mode(0o700))?;
        let tools = Toolchain {
            cli,
            environment: [("TEST_REGISTRY".into(), registry.display().to_string())].into(),
        };
        let mut sessions = Sessions::open(temp.path())?;
        let project = sessions.run(&alias, &tools, Some("external"))?;
        assert!(project.external);
        assert_eq!(project.root, root.canonicalize()?);
        assert_eq!(project.phase, Phase::Ready);
        assert!(!sessions.database.log_exists(&project.operation)?);
        fs::write(&registry, "[]")?;
        let run = sessions.database.get(&project.id)?;
        sessions.observe(&run, None)?;
        drop(sessions);
        let mut sessions = Sessions::open(temp.path())?;
        let run = sessions.database.get(&project.id)?;
        assert_eq!(run.project.phase, Phase::Disconnected);
        assert!(run.project.url.is_none());
        sessions.stop(&run)?;
        assert_eq!(sessions.projects()?[0].phase, Phase::Stopped);
        assert!(!temp.path().join("jobs").exists());

        let managed = sessions.database.begin(
            &root.canonicalize()?,
            &tools,
            None,
            Target::Web,
            false,
            None,
        )?;
        let mut descriptor = descriptor;
        for (identity, external) in [
            ("another-launch", true),
            (managed.project.operation.as_str(), false),
        ] {
            descriptor[0]["launch_id"] = serde_json::json!(identity);
            fs::write(&registry, descriptor.to_string())?;
            let Reply::Servers(servers) = sessions.handle(Command::Discover {
                tools: tools.clone(),
            })?
            else {
                panic!("Expected server discovery");
            };
            assert_eq!(servers[0].external, external);
        }
        Ok(())
    }
}
