use super::{Job, JobSpec};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

pub(crate) use crate::bundle::{executable, install as install_executable};
const SERVICE: &str = "dev.pax.portal.sessions";

pub(crate) fn directory() -> Result<PathBuf> {
    let path = crate::home_dir()?.join("Library/Application Support/dev.pax.portal");
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(&path)?;
    Ok(path)
}

#[derive(serde::Serialize)]
#[serde(rename_all = "PascalCase")]
struct LaunchAgent<'a> {
    #[serde(flatten)]
    job: &'a JobSpec,
    associated_bundle_identifiers: [&'static str; 1],
    run_at_load: bool,
    keep_alive: bool,
}

fn write_agent(path: &Path, job: &JobSpec, keep_alive: bool) -> Result<()> {
    let parent = path.parent().context("Missing launch agent directory")?;
    fs::create_dir_all(parent)?;
    let temp = tempfile::NamedTempFile::new_in(parent)?;
    plist::to_writer_xml(
        temp.as_file(),
        &LaunchAgent {
            job,
            run_at_load: true,
            keep_alive,
            associated_bundle_identifiers: ["dev.pax.portal.agent"],
        },
    )?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}

pub(crate) fn domain() -> String {
    format!("gui/{}", unsafe { libc::getuid() })
}

fn launchctl(args: &[&OsStr]) -> Result<()> {
    let out = Command::new("/bin/launchctl").args(args).output()?;
    ensure!(
        out.status.success(),
        "launchctl {}: {}",
        args[0].to_string_lossy(),
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(())
}

pub(crate) fn bootstrap(path: &Path) -> Result<()> {
    launchctl(&["bootstrap".as_ref(), domain().as_ref(), path.as_os_str()])
}

pub(crate) fn kickstart(label: &str) -> Result<()> {
    launchctl(&[
        "kickstart".as_ref(),
        format!("{}/{label}", domain()).as_ref(),
    ])
}

pub(crate) fn bootout(label: &str) -> Result<()> {
    launchctl(&["bootout".as_ref(), format!("{}/{label}", domain()).as_ref()])?;
    // launchd acknowledges bootout while the old process can still own the
    // label. Registering its replacement during that interval fails.
    let deadline = Instant::now() + Duration::from_secs(30);
    while jobs()?.contains_key(label) {
        ensure!(
            Instant::now() < deadline,
            "Timed out waiting for launchd to remove {label}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

pub(crate) fn jobs() -> Result<BTreeMap<String, Job>> {
    let out = Command::new("/bin/launchctl").arg("list").output()?;
    ensure!(out.status.success(), "Could not list user launch agents");
    let mut jobs = BTreeMap::new();
    for line in std::str::from_utf8(&out.stdout)?.lines() {
        let mut cols = line.split_whitespace();
        let (Some(pid), Some(status), Some(label)) = (cols.next(), cols.next(), cols.next()) else {
            continue;
        };
        if label == SERVICE
            || (label.starts_with("dev.pax.portal.web.")
                || label.starts_with("dev.pax.portal.mobile.")
                || label.starts_with("dev.pax.portal.mac."))
        {
            let value = if pid == "-" {
                Job::Exited(status.parse()?)
            } else {
                Job::Running
            };
            jobs.insert(label.into(), value);
        }
    }
    Ok(jobs)
}

pub(crate) fn install_service(home: &Path) -> Result<()> {
    let agents = crate::home_dir()?.join("Library/LaunchAgents");
    let path = agents.join(format!("{SERVICE}.plist"));
    let log = home.join("service.log");
    let executable = executable(home);
    ensure!(
        executable.is_file(),
        "Pax Process Host is missing from {}",
        executable.display()
    );
    crate::bundle::register(home)?;
    let agent = JobSpec {
        label: SERVICE.into(),
        program_arguments: vec![
            executable
                .to_str()
                .context("Invalid Pax Process Host path")?
                .into(),
            "--pax-process-host-daemon".into(),
        ],
        working_directory: home.to_owned(),
        environment_variables: Default::default(),
        standard_out_path: log.clone(),
        standard_error_path: log.clone(),
    };
    write_agent(&path, &agent, true)?;
    if jobs()?.contains_key(SERVICE) {
        // launchd retains the signed executable's identity in the job.
        // Re-register the Agent after replacement, even at the same path.
        bootout(SERVICE)?;
    }
    bootstrap(&path)
}

pub(crate) fn legacy_service() -> Result<bool> {
    let path = crate::home_dir()?.join(format!("Library/LaunchAgents/{SERVICE}.plist"));
    if !path.exists() {
        return Ok(false);
    }
    let plist = plist::Value::from_file(path)?;
    Ok(plist
        .as_dictionary()
        .and_then(|p| p.get("AssociatedBundleIdentifiers"))
        .is_none())
}

pub(crate) fn ensure_service(home: &Path) -> Result<()> {
    if legacy_service()? || !jobs()?.contains_key(SERVICE) {
        install_service(home)
    } else {
        kickstart(SERVICE)
    }
}

fn job_plist(home: &Path, label: &str) -> PathBuf {
    // Existing project servers use their operation ID as the plist filename.
    let name = label.strip_prefix("dev.pax.portal.web.").unwrap_or(label);
    home.join("jobs").join(format!("{name}.plist"))
}

pub(crate) fn start_job(home: &Path, job: &JobSpec) -> Result<()> {
    let path = job_plist(home, &job.label);
    write_agent(&path, job, false)?;
    bootstrap(&path)
}

pub(crate) fn stop_job(home: &Path, label: &str) -> Result<()> {
    if let Some(job) = jobs()?.get(label) {
        if *job == Job::Running {
            let target = format!("{}/{label}", domain());
            let _ = launchctl(&["kill".as_ref(), "SIGINT".as_ref(), target.as_ref()]);
            let limit = Instant::now() + Duration::from_secs(4);
            while Instant::now() < limit && jobs()?.get(label) == Some(&Job::Running) {
                std::thread::sleep(Duration::from_millis(70));
            }
        }
        bootout(label)?;
    }
    match fs::remove_file(job_plist(home, label)) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a logged-in macOS launchd domain"]
    fn a_replacement_can_bootstrap_after_a_slow_shutdown() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let label = format!("dev.pax.portal.web.test-{}", uuid::Uuid::new_v4());
        let job = JobSpec {
            label: label.clone(),
            program_arguments: vec![
                "/bin/sh".into(), "-c".into(),
                r#"trap '/bin/sleep 0.6; exit 0' TERM; touch ready; while :; do /bin/sleep 0.05; done"#.into(),
            ],
            working_directory: root.into(),
            environment_variables: BTreeMap::new(),
            standard_out_path: root.join("output"),
            standard_error_path: root.join("output"),
        };
        let path = root.join("service.plist");
        write_agent(&path, &job, false)?;
        bootstrap(&path)?;
        let replace = || -> Result<()> {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !root.join("ready").exists() {
                ensure!(Instant::now() < deadline, "Test agent did not start");
                std::thread::sleep(Duration::from_millis(25));
            }
            bootout(&label)?;
            bootstrap(&path)
        };
        let result = replace();
        if jobs()?.contains_key(&label) {
            bootout(&label)?;
        }
        result
    }

    #[test]
    fn launchd_reads_the_job_and_service_lifetime_from_the_same_dictionary() -> Result<()> {
        let home = tempfile::tempdir()?;
        let job = JobSpec {
            label: "dev.pax.portal.web.operation".into(),
            program_arguments: vec!["/some path/pax-cli".into(), "run".into()],
            working_directory: home.path().to_owned(),
            environment_variables: BTreeMap::new(),
            standard_out_path: home.path().join("job.log"),
            standard_error_path: home.path().join("job.log"),
        };
        let path = job_plist(home.path(), &job.label);
        assert_eq!(path, home.path().join("jobs/operation.plist"));
        for keep_alive in [true, false] {
            write_agent(&path, &job, keep_alive)?;
            let value = plist::Value::from_file(&path)?;
            let dict = value.as_dictionary().unwrap();
            assert_eq!(dict["Label"].as_string(), Some(job.label.as_str()));
            assert_eq!(dict["KeepAlive"].as_boolean(), Some(keep_alive));
            assert_eq!(dict["RunAtLoad"].as_boolean(), Some(true));
            assert_eq!(
                dict["ProgramArguments"].as_array().unwrap()[0].as_string(),
                Some("/some path/pax-cli")
            );
            assert_eq!(
                dict["AssociatedBundleIdentifiers"].as_array().unwrap()[0].as_string(),
                Some("dev.pax.portal.agent")
            );
        }
        Ok(())
    }
}
