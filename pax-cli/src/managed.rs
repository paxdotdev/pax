use color_eyre::eyre::{eyre, Result, WrapErr};
use pax_compiler::{HotReloadMode, RunContext, RunTarget};
use std::{
    env,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn host_program(cli: &Path) -> Result<PathBuf> {
    for name in ["PAX_PROCESS_HOST", "PAX_PORTAL_AGENT"] {
        if let Some(path) = env::var_os(name) {
            return PathBuf::from(path)
                .canonicalize()
                .wrap_err_with(|| format!("Locate {name}"));
        }
    }
    Ok(cli.to_owned())
}

/// The private stdin pipe follows the public process through Ctrl-C, SIGKILL and terminal exits.
pub(super) fn run(ctx: &RunContext, background: bool, libdev: Option<bool>) -> Result<()> {
    let cli = env::current_exe()?.canonicalize()?;
    let root = ctx.project_path.canonicalize()?;
    let mode = pax_compiler::development_reload_mode(ctx)?;
    if mode == HotReloadMode::All {
        eprintln!("Pax: --hot-reload=all now enables template reload only.");
    }
    let (target, device) = match ctx.target {
        RunTarget::Web => ("web".to_owned(), None),
        RunTarget::macOS => ("macos".to_owned(), None),
        RunTarget::Linux => ("linux".to_owned(), None),
        RunTarget::Windows => ("windows".to_owned(), None),
        RunTarget::iOS | RunTarget::iPadOS => {
            let (variant, id) = pax_compiler::managed_mobile_selection(ctx)?;
            (variant, Some(id))
        }
        _ => unreachable!("unsupported managed target"),
    };
    let opts = serde_json::json!({"cli":cli,"root":root,"target":target,"device":device,"port":ctx.port,
        "background":background,"libdev":libdev,"reload":if mode.reloads_pax() {"pax"}else{"off"},"verbose":ctx.verbose,"team":ctx.ios_development_team});
    let helper = host_program(&cli)?;
    let mut child = Command::new(&helper)
        .arg("--pax-cli-run-v1")
        .arg(serde_json::to_string(&opts)?)
        .env("PAX_PORTAL_CALLER_PIPE", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .wrap_err_with(|| {
            format!(
                "Start Pax Process Host at {}. Use --fg to run directly.",
                helper.display()
            )
        })?;
    // Child::wait closes stdin. Hold the writer until all receipts have been read.
    let lifetime = child.stdin.take();
    let receipts = BufReader::new(child.stdout.take().unwrap());
    let mut observer = ctx.lifecycle_observer.as_ref();
    for receipt in receipts.lines() {
        writeln!(std::io::stdout().lock(), "{}", receipt?)?;
        if let Some(observer) = observer.take() {
            observer.run_ready(ctx.target.clone());
        }
    }
    drop(lifetime);
    let status = child.wait()?;
    if !status.success() {
        return Err(eyre!("Pax Process Host exited with {status}. See the diagnostic above. The direct runner is available with --fg."));
    }
    Ok(())
}

pub(super) fn stop(root: &Path) -> Result<()> {
    let helper = host_program(&env::current_exe()?)?;
    let result = Command::new(helper)
        .arg("--pax-cli-stop-v1")
        .arg(root.canonicalize()?)
        .status()?;
    if !result.success() {
        return Err(eyre!("Stopping the managed project failed ({result})"));
    }
    Ok(())
}
