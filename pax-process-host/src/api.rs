use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const VERSION: u8 = 1;
pub const HOST_VERSION: u32 = 5;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Envelope {
    pub version: u8,
    pub command: Command,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Command {
    CliCapabilities,
    AgentVersion,
    Acquire {
        request: CliRun,
    },
    KeepRunning {
        project: String,
        operation: String,
    },
    PreviewTools {
        operation: String,
    },
    Discover {
        tools: Toolchain,
    },
    Run {
        root: PathBuf,
        tools: Toolchain,
        server: Option<String>,
    },
    RunOn {
        root: PathBuf,
        tools: Toolchain,
        target: Target,
        standalone: bool,
    },
    SelectTarget {
        project: String,
        target: Target,
        standalone: bool,
    },
    Targets {
        project: String,
    },
    DiscoverTargets {
        tools: Toolchain,
    },
    RunMobile {
        root: PathBuf,
        tools: Toolchain,
        device: String,
    },
    SelectMobile {
        project: String,
        device: String,
    },
    Stop {
        project: String,
    },
    Resume {
        project: String,
    },
    Watch {
        after: Option<Cursor>,
    },
    Log {
        operation: String,
    },
}

/// The invocation ID remains stable until the caller exits, including reconnects.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CliRun {
    pub id: String,
    pub root: PathBuf,
    pub tools: Toolchain,
    pub target: Target,
    pub device: Option<AppleDevice>,
    pub background: bool,
    pub port: Option<u16>,
}

impl CliRun {
    pub fn preview(&self) -> &str {
        self.device
            .as_ref()
            .map_or(self.target.name(), |d| d.id.as_str())
    }
}

#[derive(Deserialize, Serialize)]
pub struct Poll {
    pub offset: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Progress {
    pub project: Project,
    pub output: Vec<u8>,
    pub offset: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Toolchain {
    pub cli: PathBuf,
    pub environment: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdvertisedServer {
    pub id: String,
    pub project_root: PathBuf,
    pub url: String,
    pub template_reload: bool,
    pub external: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cursor {
    pub epoch: String,
    pub sequence: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub cursor: Cursor,
    pub projects: Vec<Project>,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    Web,
    Macos,
    Linux,
    Windows,
    #[serde(rename = "ios-simulator")]
    IosSimulator,
    #[serde(rename = "ipados-simulator")]
    IpadosSimulator,
    #[serde(rename = "ios-device")]
    IosDevice,
    #[serde(rename = "ipados-device")]
    IpadosDevice,
}

impl Target {
    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    pub(crate) fn local_desktop() -> Self {
        if cfg!(target_os = "linux") {
            Self::Linux
        } else if cfg!(windows) {
            Self::Windows
        } else {
            Self::Macos
        }
    }

    pub fn is_desktop(self) -> bool {
        matches!(self, Self::Macos | Self::Linux | Self::Windows)
    }

    pub(crate) fn supported_here(self) -> bool {
        self == Self::Web
            || self.platform() == std::env::consts::OS
            || (cfg!(target_os = "macos") && self.sdk().is_some())
    }

    pub fn sdk(self) -> Option<&'static str> {
        self.name().split_once('-').map(|(_, sdk)| sdk)
    }
    pub fn platform(self) -> &'static str {
        self.name().split_once('-').map_or(self.name(), |(p, _)| p)
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Web => "web",
            Self::Macos => "macos",
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::IosSimulator => "ios-simulator",
            Self::IpadosSimulator => "ipados-simulator",
            Self::IosDevice => "ios-device",
            Self::IpadosDevice => "ipados-device",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MobileFamily {
    Ios,
    Ipados,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppleDevice {
    pub id: String,
    pub name: String,
    pub os: String,
    pub simulator: bool,
    pub target: MobileFamily,
}
impl AppleDevice {
    pub fn variant(&self) -> Target {
        match (&self.target, self.simulator) {
            (MobileFamily::Ios, true) => Target::IosSimulator,
            (MobileFamily::Ios, false) => Target::IosDevice,
            (MobileFamily::Ipados, true) => Target::IpadosSimulator,
            (MobileFamily::Ipados, false) => Target::IpadosDevice,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobilePreview {
    pub device: AppleDevice,
    pub state: MobileState,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MobileState {
    Building,
    Installing,
    Launching,
    Waiting,
    Running(String),
    Disconnected,
    Failed(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Build {
    pub generation: u64,
    pub building: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revision {
    pub logic_revision_id: String,
    pub template_version: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Instance {
    pub id: String,
    pub target: String,
    pub applied: Option<Revision>,
    pub capabilities: Vec<String>,
    pub rejection: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standalone {
    Launching,
    Running(String),
    Closed,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub root: PathBuf,
    pub operation: String,
    pub phase: Phase,
    #[serde(default)]
    pub targets: Vec<Target>,
    #[serde(default)]
    pub builds: std::collections::BTreeMap<Target, Build>,
    #[serde(default)]
    pub instances: Vec<Instance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standalone: Option<Standalone>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mobile: Vec<MobilePreview>,
    #[serde(default = "default_durable")]
    pub durable: bool,
    #[serde(default)]
    pub attached: usize,
    pub external: bool,
    pub server_id: Option<String>,
    pub url: Option<String>,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Starting,
    Ready,
    Stopping,
    Stopped,
    Failed,
    Disconnected,
}

fn default_durable() -> bool {
    true
}

impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Starting => "Starting",
            Self::Ready => "Running",
            Self::Stopping => "Stopping",
            Self::Stopped => "Stopped",
            Self::Failed => "Needs attention",
            Self::Disconnected => "Disconnected",
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "result", content = "value", rename_all = "snake_case")]
pub enum Reply {
    CliCapabilities(u8),
    AgentVersion(u32),
    Progress(Progress),
    Toolchain(Toolchain),
    Servers(Vec<AdvertisedServer>),
    Targets(Vec<AppleDevice>),
    Project(Project),
    Snapshot(Snapshot),
    Log(String),
    Error(String),
}
