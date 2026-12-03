pub(crate) mod security;

use super::{Job, JobSpec};
use anyhow::{ensure, Context, Result};
use security::{check, current_sid, owned};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Seek, Write};
use std::mem::{offset_of, size_of};
use std::os::windows::io::{AsRawHandle, IntoRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::ptr::null;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tempfile::NamedTempFile;
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, ERROR_MORE_DATA, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Console::{
    FreeConsole, SetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, JobObjectBasicProcessIdList,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    TerminateJobObject, JOBOBJECT_BASIC_PROCESS_ID_LIST, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, TerminateProcess, WaitForSingleObject, CREATE_NO_WINDOW,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};

const PROGRAM: &str = "Pax Process Host.exe";
const RECEIPT: &str = "installed-image";
const START_GATE: &str = "PAX_PROCESS_HOST_START_GATE";

pub(crate) fn directory() -> Result<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")
        .context("Missing LOCALAPPDATA for the current Windows user")?;
    let home = PathBuf::from(local).join("Pax").join("Process Host");
    ensure!(home.is_absolute(), "LOCALAPPDATA must be an absolute path");
    fs::create_dir_all(home.parent().unwrap())?;
    security::create_state_directory(&home)?;
    Ok(home)
}

fn image_digest(name: &str) -> bool {
    name.len() == 64
        && name
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

pub(crate) fn executable(home: &Path) -> PathBuf {
    match fs::read_to_string(home.join(RECEIPT)) {
        Ok(digest) if image_digest(&digest) => home.join("bin").join(digest).join(PROGRAM),
        _ => home.join("bin").join(PROGRAM),
    }
}

pub(crate) fn install_executable(home: &Path, source: &Path) -> Result<bool> {
    // Windows keeps a mapped executable locked for its process lifetime. Switch a
    // small receipt atomically so a live host can finish using the previous image.
    let bin = home.join("bin");
    fs::create_dir_all(&bin)?;
    let mut image = NamedTempFile::new_in(&bin)?;
    io::copy(&mut File::open(source)?, image.as_file_mut())?;
    image.as_file_mut().rewind()?;
    let mut sha = Sha256::new();
    io::copy(image.as_file_mut(), &mut sha)?;
    let digest = format!("{:x}", sha.finalize());
    let parent = bin.join(&digest);
    let dest = parent.join(PROGRAM);
    if dest.is_file() && fs::read_to_string(home.join(RECEIPT)).ok().as_deref() == Some(&digest) {
        return Ok(false);
    }
    if !dest.is_file() {
        fs::create_dir_all(&parent)?;
        image.as_file().sync_all()?;
        image.persist(&dest)?;
    }
    let mut receipt = NamedTempFile::new_in(home)?;
    receipt.write_all(digest.as_bytes())?;
    receipt.as_file().sync_all()?;
    receipt.persist(home.join(RECEIPT))?;
    Ok(true)
}

fn remove_unused_images(home: &Path) -> Result<()> {
    let current = executable(home);
    for entry in fs::read_dir(home.join("bin"))? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir()
            && image_digest(&entry.file_name().to_string_lossy())
            && path.join(PROGRAM) != current
        {
            if fs::remove_file(path.join(PROGRAM)).is_ok() {
                let _ = fs::remove_dir(path);
            }
        }
    }
    Ok(())
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn task_name(home: &Path, sid: &str) -> Result<String> {
    let hash = Sha256::digest(home.canonicalize()?.to_string_lossy().as_bytes());
    Ok(format!(
        "Pax Process Host ({sid}-{})",
        &format!("{hash:x}")[..12]
    ))
}

fn task_xml(home: &Path, sid: &str) -> Result<String> {
    let path = executable(home);
    let program = xml(path
        .to_str()
        .context("The installed host path must be UTF-8")?);
    let directory = xml(home.to_str().context("The host directory must be UTF-8")?);
    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Pax Process Host manages development projects for this user.</Description></RegistrationInfo>
  <Triggers><LogonTrigger><UserId>{sid}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="User"><UserId>{sid}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <RestartOnFailure><Interval>PT1M</Interval><Count>3</Count></RestartOnFailure>
  </Settings>
  <Actions Context="User"><Exec><Command>{program}</Command><Arguments>--pax-process-host-service "{directory}"</Arguments><WorkingDirectory>{directory}</WorkingDirectory></Exec></Actions>
</Task>"#
    ))
}

fn scheduler(args: &[&OsStr]) -> Result<()> {
    let windows = std::env::var_os("SystemRoot").context("Missing Windows system directory")?;
    let output = Command::new(PathBuf::from(windows).join("System32/schtasks.exe"))
        .creation_flags(CREATE_NO_WINDOW)
        .args(args)
        .output()
        .context("Starting Windows Task Scheduler")?;
    ensure!(
        output.status.success(),
        "Windows Task Scheduler {}: {} {}",
        args[0].to_string_lossy(),
        String::from_utf8_lossy(&output.stderr).trim(),
        String::from_utf8_lossy(&output.stdout).trim()
    );
    Ok(())
}

fn active(home: &Path) -> Result<bool> {
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(home.join("sessions.lock"))?;
    match lock.try_lock() {
        Ok(()) => Ok(false),
        Err(TryLockError::WouldBlock) => Ok(true),
        Err(TryLockError::Error(e)) => Err(e.into()),
    }
}

pub(crate) fn install_service(home: &Path) -> Result<()> {
    let sid = current_sid()?;
    let task = task_name(home, &sid)?;
    let mut config = NamedTempFile::new_in(home)?;
    let task_xml: Vec<_> = std::iter::once(0xfeff)
        .chain(task_xml(home, &sid)?.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    config.write_all(&task_xml)?;
    let config = config.into_temp_path();
    scheduler(&[
        "/Create".as_ref(),
        "/TN".as_ref(),
        task.as_ref(),
        "/XML".as_ref(),
        config.as_os_str(),
        "/F".as_ref(),
    ])?;
    if active(home)? {
        scheduler(&["/End".as_ref(), "/TN".as_ref(), task.as_ref()])?;
        let deadline = Instant::now() + Duration::from_secs(10);
        while active(home)? {
            ensure!(
                Instant::now() < deadline,
                "The previous Pax Process Host task is still running"
            );
            std::thread::sleep(Duration::from_millis(80));
        }
    }
    scheduler(&["/Run".as_ref(), "/TN".as_ref(), task.as_ref()])?;
    remove_unused_images(home)?;
    Ok(())
}

pub(crate) fn ensure_service(home: &Path) -> Result<()> {
    let task = task_name(home, &current_sid()?)?;
    if scheduler(&["/Run".as_ref(), "/TN".as_ref(), task.as_ref()]).is_err() {
        install_service(home)?;
    }
    Ok(())
}

fn log_file(path: &Path) -> io::Result<File> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    OpenOptions::new().create(true).append(true).open(path)
}

pub(crate) fn redirect_service_output(home: &Path) -> Result<()> {
    let file = log_file(&home.join("service.log"))?;
    // Interactive-token tasks get an ordinary desktop. Release the console allocated
    // by Task Scheduler so the background host leaves no terminal window open.
    unsafe {
        FreeConsole();
    }
    // The Windows standard handle table borrows these handles for the daemon lifetime.
    for (stream, log) in [
        (STD_ERROR_HANDLE, file.try_clone()?),
        (STD_OUTPUT_HANDLE, file),
    ] {
        check(unsafe { SetStdHandle(stream, log.as_raw_handle()) })?;
        let _ = log.into_raw_handle();
    }
    Ok(())
}

fn new_job() -> io::Result<OwnedHandle> {
    let object = unsafe { owned(CreateJobObjectW(null(), null())) }?;
    set_job_limits(&object, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)?;
    Ok(object)
}

fn set_job_limits(object: &OwnedHandle, flags: u32) -> io::Result<()> {
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = flags;
    check(unsafe {
        SetInformationJobObject(
            object.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of_val(&limits) as u32,
        )
    })
}

enum Worker {
    Live {
        process: Child,
        group: OwnedHandle,
        terminating: Vec<OwnedHandle>,
    },
    Exited(i32),
}

// Only the daemon mutates jobs. Kernel handles keep process identity across PID reuse.
static WORKERS: Mutex<BTreeMap<String, Worker>> = Mutex::new(BTreeMap::new());

pub(crate) fn jobs() -> Result<BTreeMap<String, Job>> {
    let mut workers = WORKERS.lock().unwrap();
    let mut states = BTreeMap::new();
    for (label, worker) in workers.iter_mut() {
        if let Worker::Live {
            process,
            group,
            terminating,
        } = worker
        {
            if let Some(status) = process.try_wait()? {
                terminate_tree(label, process, group, terminating)?;
                *worker = Worker::Exited(status.code().unwrap_or(1));
            }
        }
        states.insert(
            label.clone(),
            match worker {
                Worker::Live { .. } => Job::Running,
                Worker::Exited(code) => Job::Exited(*code),
            },
        );
    }
    Ok(states)
}

pub(crate) fn start_job(_home: &Path, agent: &JobSpec) -> Result<()> {
    let mut workers = WORKERS.lock().unwrap();
    ensure!(
        !workers.contains_key(&agent.label),
        "Worker {} is already registered",
        agent.label
    );
    let args = &agent.program_arguments;
    ensure!(
        args.len() >= 3 && args[1] == "--run-worker",
        "Expected a Pax Process Host worker"
    );
    let group = new_job()?;
    let mut process = Command::new(&args[0])
        .args(&args[1..])
        .creation_flags(CREATE_NO_WINDOW)
        .current_dir(&agent.working_directory)
        .envs(&agent.environment_variables)
        .env(START_GATE, "1")
        .stdin(Stdio::piped())
        .stdout(log_file(&agent.standard_out_path)?)
        .stderr(log_file(&agent.standard_error_path)?)
        .spawn()?;
    let mut gate = process.stdin.take().context("Missing worker start pipe")?;
    check(unsafe { AssignProcessToJobObject(group.as_raw_handle(), process.as_raw_handle()) })
        .context("Assign Pax worker to its Windows Job Object")?;
    gate.write_all(&[1])?;
    workers.insert(
        agent.label.clone(),
        Worker::Live {
            process,
            group,
            terminating: Vec::new(),
        },
    );
    Ok(())
}

pub(crate) fn run_worker(program: &OsStr, args: &[OsString]) -> Result<()> {
    if std::env::var_os(START_GATE).is_some() {
        // A compiler can spawn its own children immediately. The parent releases this
        // gate only after assigning our process and all future descendants to the job.
        let mut start = [0];
        io::stdin().read_exact(&mut start)?;
        ensure!(start == [1], "Invalid Pax worker start signal");
    }
    let status = crate::workstation::worker_command(program, args)?
        .env_remove(START_GATE)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .status()?;
    std::process::exit(status.code().unwrap_or(1));
}

fn member_processes(group: &OwnedHandle) -> io::Result<Vec<OwnedHandle>> {
    let header = offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST, ProcessIdList) / size_of::<usize>();
    let mut buffer = vec![0usize; header + 16];
    loop {
        let size = (size_of_val(buffer.as_slice()))
            .try_into()
            .map_err(io::Error::other)?;
        let ok = unsafe {
            QueryInformationJobObject(
                group.as_raw_handle(),
                JobObjectBasicProcessIdList,
                buffer.as_mut_ptr().cast(),
                size,
                std::ptr::null_mut(),
            )
        };
        let list = unsafe { &*buffer.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>() };
        if ok == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_MORE_DATA as i32) {
                return Err(error);
            }
        } else if list.NumberOfProcessIdsInList == list.NumberOfAssignedProcesses {
            let mut members = Vec::new();
            for &pid in &buffer[header..header + list.NumberOfProcessIdsInList as usize] {
                let handle = unsafe {
                    owned(OpenProcess(
                        PROCESS_SYNCHRONIZE | PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
                        0,
                        pid as u32,
                    ))
                };
                let handle = match handle {
                    Ok(handle) => handle,
                    Err(e) if e.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) => continue,
                    Err(e) => return Err(e),
                };
                // A PID can be reused between the snapshot and OpenProcess.
                let mut belongs = 0;
                check(unsafe {
                    IsProcessInJob(handle.as_raw_handle(), group.as_raw_handle(), &mut belongs)
                })?;
                if belongs != 0 {
                    match unsafe { WaitForSingleObject(handle.as_raw_handle(), 0) } {
                        WAIT_TIMEOUT => members.push(handle),
                        WAIT_OBJECT_0 => {}
                        _ => return Err(io::Error::last_os_error()),
                    }
                }
            }
            return Ok(members);
        }
        buffer.resize(
            (header + list.NumberOfAssignedProcesses as usize).max(buffer.len() * 2),
            0,
        );
    }
}

fn wait_for_exit(handle: &impl AsRawHandle, deadline: Instant, label: &str) -> Result<()> {
    let remaining = deadline
        .saturating_duration_since(Instant::now())
        .as_millis() as u32;
    match unsafe { WaitForSingleObject(handle.as_raw_handle(), remaining) } {
        WAIT_OBJECT_0 => Ok(()),
        WAIT_TIMEOUT => anyhow::bail!("Windows is still stopping worker {label}"),
        _ => Err(io::Error::last_os_error().into()),
    }
}

fn terminate_tree(
    label: &str,
    process: &Child,
    group: &OwnedHandle,
    terminating: &mut Vec<OwnedHandle>,
) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(8);
    // An active process limit of zero closes admission before enumeration.
    // The host only ever assigns the original wrapper to this private job.
    set_job_limits(
        group,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
    )?;
    loop {
        if terminating.is_empty() {
            *terminating = member_processes(group).inspect_err(|_| unsafe {
                // A custom application may restrict access to its process handle.
                // The kernel can still tear down the complete job.
                TerminateJobObject(group.as_raw_handle(), 0);
            })?;
        }
        if terminating.is_empty() {
            check(unsafe { TerminateJobObject(group.as_raw_handle(), 0) })?;
            return wait_for_exit(process, deadline, label);
        }
        // Job accounting can reach zero while a terminated process still holds
        // resources. Keep the actual handles across a timeout and any later retry.
        for member in terminating.iter() {
            if unsafe { TerminateProcess(member.as_raw_handle(), 0) } == 0 {
                let error = io::Error::last_os_error();
                if error.raw_os_error() != Some(ERROR_ACCESS_DENIED as i32) {
                    return Err(error.into());
                }
                // Windows also returns ACCESS_DENIED when termination is underway.
            }
        }
        for member in terminating.iter() {
            wait_for_exit(member, deadline, label)?;
        }
        terminating.clear();
        ensure!(
            Instant::now() < deadline,
            "Windows is still stopping worker {label}"
        );
    }
}

pub(crate) fn stop_job(_home: &Path, label: &str) -> Result<()> {
    let mut workers = WORKERS.lock().unwrap();
    if let Some(Worker::Live {
        process,
        group,
        terminating,
    }) = workers.get_mut(label)
    {
        terminate_tree(label, process, group, terminating)?;
    }
    workers.remove(label);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };

    #[test]
    fn stopping_a_worker_reaps_its_grandchild_before_returning() -> Result<()> {
        check_worker_tree(
            "stopping_a_worker_reaps_its_grandchild_before_returning",
            false,
        )
    }

    #[test]
    fn a_worker_that_exits_first_reaps_its_grandchild_before_reporting_exit() -> Result<()> {
        check_worker_tree(
            "a_worker_that_exits_first_reaps_its_grandchild_before_reporting_exit",
            true,
        )
    }

    fn check_worker_tree(label: &str, root_exits_first: bool) -> Result<()> {
        const ROLE: &str = "PAX_JOB_TEST_ROLE";
        const RECEIPT: &str = "PAX_JOB_TEST_RECEIPT";
        let mut fixture = Command::new(std::env::current_exe()?);
        fixture
            .arg(label)
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        match std::env::var(ROLE).as_deref() {
            Ok("grandchild") => {
                std::thread::sleep(Duration::from_secs(30));
                return Ok(());
            }
            Ok("worker") => {
                let mut gate = [0];
                let mut input = io::stdin().lock();
                input.read_exact(&mut gate)?;
                let mut child = fixture.env(ROLE, "grandchild").spawn()?;
                fs::write(std::env::var_os(RECEIPT).unwrap(), child.id().to_string())?;
                if root_exits_first {
                    input.read_exact(&mut gate)?;
                } else {
                    child.wait()?;
                }
                return Ok(());
            }
            _ => {}
        }
        let temp = tempfile::tempdir()?;
        let pid = temp.path().join("child.pid");
        let group = new_job()?;
        let mut process = fixture
            .env(ROLE, "worker")
            .env(RECEIPT, &pid)
            .stdin(Stdio::piped())
            .spawn()?;
        check(unsafe { AssignProcessToJobObject(group.as_raw_handle(), process.as_raw_handle()) })?;
        let mut gate = process.stdin.take().unwrap();
        gate.write_all(&[1])?;
        let deadline = Instant::now() + Duration::from_secs(10);
        let child = loop {
            if let Some(pid) = fs::read_to_string(&pid).ok().and_then(|v| v.parse().ok()) {
                break unsafe { owned(OpenProcess(PROCESS_SYNCHRONIZE, 0, pid)) }?;
            }
            ensure!(
                Instant::now() < deadline && process.try_wait()?.is_none(),
                "Timed out waiting for the worker's child"
            );
            std::thread::sleep(Duration::from_millis(15));
        };
        if root_exits_first {
            gate.write_all(&[1])?;
            ensure!(
                process.wait()?.success(),
                "Test worker did not exit cleanly"
            );
        }
        WORKERS.lock().unwrap().insert(
            label.into(),
            Worker::Live {
                process,
                group,
                terminating: Vec::new(),
            },
        );
        if root_exits_first {
            assert_eq!(jobs()?.get(label), Some(&Job::Exited(0)));
        } else {
            stop_job(temp.path(), label)?;
        }
        assert_eq!(
            unsafe { WaitForSingleObject(child.as_raw_handle(), 0) },
            WAIT_OBJECT_0
        );
        stop_job(temp.path(), label)?;
        assert!(!jobs()?.contains_key(label));
        Ok(())
    }

    #[test]
    fn installing_new_bytes_switches_the_receipt_and_keeps_mapped_images() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let source = root.join("source");
        fs::write(&source, b"old image")?;
        assert!(install_executable(root, &source)?);
        let old = executable(root);
        assert!(!install_executable(root, &source)?);
        fs::write(&source, b"new image")?;
        assert!(install_executable(root, &source)?);
        assert_ne!(executable(root), old);
        assert_eq!(fs::read(old)?, b"old image");
        assert_eq!(fs::read(executable(root))?, b"new image");
        fs::write(root.join(RECEIPT), "../other")?;
        assert_eq!(executable(root), root.join("bin").join(PROGRAM));
        Ok(())
    }
}
