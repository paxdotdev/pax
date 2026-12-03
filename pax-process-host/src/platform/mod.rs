//! Workstation-owned services and jobs. Project and CLI ownership live in the BLL.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub(crate) use linux::*;
#[cfg(target_os = "macos")]
pub(crate) use macos::*;
#[cfg(windows)]
pub(crate) use windows::*;

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct JobSpec {
    pub label: String,
    pub program_arguments: Vec<String>,
    pub working_directory: PathBuf,
    pub environment_variables: BTreeMap<String, String>,
    pub standard_out_path: PathBuf,
    pub standard_error_path: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Job {
    Running,
    Exited(i32),
}
