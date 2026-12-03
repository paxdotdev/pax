//! Terminal front end bundled with the public Pax CLI.
use crate::api::{
    AppleDevice, CliRun, Command, Envelope, MobileState, Phase, Poll, Project, Reply, Standalone,
    Target, Toolchain, VERSION,
};
use crate::client::Client;
use crate::transport::Connection;
use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use std::{
    io::{self, Write},
    path::PathBuf,
    time::{Duration, Instant},
};
use uuid::Uuid;

#[derive(Deserialize)]
struct Options {
    root: PathBuf,
    cli: PathBuf,
    target: Target,
    device: Option<String>,
    port: Option<u16>,
    background: bool,
    libdev: Option<bool>,
    #[serde(default)]
    reload: Option<String>,
    verbose: bool,
    team: Option<String>,
}

fn ready(p: &Project, target: Target, device: Option<&AppleDevice>) -> Result<Option<String>> {
    if !matches!(p.phase, Phase::Starting | Phase::Ready) {
        bail!(
            "{}: {}",
            p.phase.label(),
            p.detail.as_deref().unwrap_or("the project ended")
        );
    }
    if let Some(error) = p
        .builds
        .get(&target)
        .filter(|b| b.generation == 0)
        .and_then(|b| b.error.as_ref())
    {
        bail!("{error}");
    }
    if let Some(device) = device {
        return match p
            .mobile
            .iter()
            .find(|m| m.device.id == device.id)
            .map(|m| &m.state)
        {
            Some(MobileState::Running(id)) => Ok(Some(id.clone())),
            Some(MobileState::Failed(e)) => bail!("{e}"),
            Some(MobileState::Disconnected) => bail!("Device disconnected"),
            _ => Ok(None),
        };
    }
    match target {
        Target::Web => Ok(p
            .builds
            .get(&target)
            .filter(|b| b.generation > 0)
            .and(p.url.clone())),
        Target::Macos | Target::Linux | Target::Windows => match &p.standalone {
            Some(Standalone::Running(id)) => Ok(Some(id.clone())),
            Some(Standalone::Failed(e)) => bail!("{e}"),
            Some(Standalone::Closed) => bail!("The {} preview closed", target.name()),
            _ => Ok(None),
        },
        _ => bail!("Missing mobile destination"),
    }
}

struct Output {
    operation: Option<String>,
    receipt: Option<String>,
    offset: u64,
    last_reply: Instant,
}

fn session(client: &Client, request: &CliRun, output: &mut Output) -> Result<()> {
    let socket = client.connect()?;
    socket.set_read_timeout(Some(Duration::from_secs(120)))?;
    socket.set_write_timeout(Some(Duration::from_secs(10)))?;
    let mut connection = Connection::new(socket);
    connection.send(&Envelope {
        version: VERSION,
        command: Command::Acquire {
            request: request.clone(),
        },
    })?;
    let p = match connection.receive()? {
        Reply::Project(p) => p,
        Reply::Error(e) => bail!("{e}"),
        _ => bail!("Unexpected CLI acceptance reply"),
    };
    if let Some(original) = &output.operation {
        ensure!(original == &p.operation, "The original operation ended");
    } else {
        eprintln!(
            "Pax Process Host · {} · {}\nToolchain: {}\nBuild log: {}",
            if p.durable {
                "kept running"
            } else {
                "attached"
            },
            p.operation,
            client.preview_tools(p.operation.clone())?.cli.display(),
            client.log_path(&p.operation).display()
        );
        eprintln!(
            "Stop this project with pax-cli stop from {}",
            p.root.display()
        );
        output.operation = Some(p.operation.clone());
    }
    loop {
        connection.send(&Poll {
            offset: output.offset,
        })?;
        let progress = match connection.receive()? {
            Reply::Progress(p) => p,
            Reply::Error(e) => bail!("{e}"),
            _ => bail!("Unexpected CLI progress reply"),
        };
        io::stderr().write_all(&progress.output)?;
        output.offset = progress.offset;
        output.last_reply = Instant::now();
        let project = &progress.project;
        if matches!(project.phase, Phase::Stopped | Phase::Stopping) && output.receipt.is_some() {
            return Ok(());
        }
        if request.target.is_desktop()
            && matches!(project.standalone, Some(Standalone::Closed))
            && output.receipt.is_some()
        {
            return Ok(());
        }
        let receipt =
            ready(project, request.target, request.device.as_ref()).with_context(|| {
                format!(
                    "Run {}. Build log: {}",
                    project.operation,
                    client.log_path(&project.operation).display()
                )
            })?;
        if let Some(receipt) = receipt {
            if output.receipt.as_ref() != Some(&receipt) {
                writeln!(io::stdout().lock(), "{receipt}")?;
                output.receipt = Some(receipt);
            }
            if request.background {
                return Ok(());
            }
        }
        if progress.output.len() < 64 * 1024 {
            std::thread::sleep(Duration::from_millis(350));
        }
    }
}

pub fn run(json: &str) -> Result<()> {
    if std::env::var_os("PAX_PORTAL_CALLER_PIPE").is_some() {
        // This pipe has exactly one writer, the public CLI. A hard kill closes it
        // even when the terminal and the managed worker both remain alive.
        std::thread::spawn(|| {
            use std::io::Read;
            let _ = io::stdin().lock().read_to_end(&mut Vec::new());
            std::process::exit(0);
        });
    }
    let options: Options = serde_json::from_str(json).context("Invalid public CLI run options")?;
    let root = options.root.canonicalize()?;
    let mut tools = Toolchain::for_invocation(&root, None, Some(&options.cli))?;
    if let Some(mode) = options.libdev {
        tools
            .environment
            .insert("PAX_PORTAL_LIBDEV".into(), mode.to_string());
    }
    let reload = options.reload.as_deref().unwrap_or("pax");
    ensure!(
        matches!(reload, "pax" | "off"),
        "Unsupported template reload policy"
    );
    tools
        .environment
        .insert("PAX_HOT_RELOAD".into(), reload.into());
    if options.verbose {
        tools
            .environment
            .insert("PAX_PORTAL_VERBOSE".into(), "1".into());
    }
    if let Some(team) = options.team {
        tools
            .environment
            .insert("PAX_IOS_DEVELOPMENT_TEAM".into(), team);
    }
    let device = options
        .device
        .map(|id| -> Result<_> {
            crate::workstation::devices(&tools)?
                .into_iter()
                .find(|d| d.id.eq_ignore_ascii_case(&id) && d.variant() == options.target)
                .context("The selected Apple destination is unavailable")
        })
        .transpose()?;
    let client = Client::local()?;
    client.ensure_host()?;
    let request = CliRun {
        id: Uuid::new_v4().to_string(),
        root,
        tools,
        target: options.target,
        device,
        port: options.port,
        background: options.background,
    };
    let mut output = Output {
        operation: None,
        receipt: None,
        offset: 0,
        last_reply: Instant::now(),
    };
    loop {
        let error = match session(&client, &request, &mut output) {
            Ok(()) => return Ok(()),
            Err(e) => e,
        };
        let disconnected = error.downcast_ref::<io::Error>().is_some_and(|e| {
            matches!(
                e.kind(),
                io::ErrorKind::UnexpectedEof
                    | io::ErrorKind::NotFound
                    | io::ErrorKind::ConnectionAborted
                    | io::ErrorKind::WouldBlock
                    | io::ErrorKind::BrokenPipe
                    | io::ErrorKind::ConnectionReset
                    | io::ErrorKind::ConnectionRefused
                    | io::ErrorKind::TimedOut
            )
        });
        if !disconnected {
            return Err(error);
        }
        // Scope the retry budget to this outage even after hours of healthy service.
        if output.last_reply.elapsed() > Duration::from_secs(25) {
            return Err(error.context("Reconnecting to Pax Process Host"));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

pub fn stop(root: &std::path::Path) -> Result<()> {
    let client = Client::local()?;
    client.ensure_host()?;
    let root = root.canonicalize()?;
    let project = client
        .watch(None)?
        .projects
        .into_iter()
        .find(|p| p.root == root)
        .context("No managed run for this project")?;
    ensure!(
        !project.external,
        "This project is owned by a foreground process. Use Ctrl-C in its terminal."
    );
    client.stop(project.id)?;
    eprintln!("Stopped {}", root.display());
    Ok(())
}
