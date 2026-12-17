use std::{fmt, str::FromStr};

use serde::{Deserialize, Serialize};

use crate::monitor::MonitorId;

/// What gets a wallpaper of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// One per workspace, the same on every monitor.
    #[default]
    Workspace,
    /// One per monitor, the same on every workspace.
    Monitor,
    /// One per combination of workspace and monitor.
    Combined,
}

impl Mode {
    pub const ALL: [Self; 3] = [Self::Workspace, Self::Monitor, Self::Combined];
}

impl fmt::Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Self::Workspace => "workspace",
            Self::Monitor => "monitor",
            Self::Combined => "combined",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("unknown mode \"{0}\": use workspace, monitor or combined")]
pub struct UnknownMode(String);

impl FromStr for Mode {
    type Err = UnknownMode;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.to_string() == text)
            .ok_or_else(|| UnknownMode(text.to_owned()))
    }
}

/// A place that gets its own wallpaper. Workspaces are positions, from 1.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Slot {
    // First, because it has the fields of the other two.
    Combined { workspace: u32, monitor: MonitorId },
    Workspace { workspace: u32 },
    Monitor { monitor: MonitorId },
}

impl Slot {
    pub(crate) fn new(mode: Mode, workspace: u32, monitor: &MonitorId) -> Self {
        match mode {
            Mode::Workspace => Self::Workspace { workspace },
            Mode::Monitor => Self::Monitor { monitor: monitor.clone() },
            Mode::Combined => Self::Combined { workspace, monitor: monitor.clone() },
        }
    }

    pub fn mode(&self) -> Mode {
        match self {
            Self::Workspace { .. } => Mode::Workspace,
            Self::Monitor { .. } => Mode::Monitor,
            Self::Combined { .. } => Mode::Combined,
        }
    }

    pub fn workspace(&self) -> Option<u32> {
        match self {
            Self::Monitor { .. } => None,
            Self::Workspace { workspace } | Self::Combined { workspace, .. } => Some(*workspace),
        }
    }

    pub fn monitor(&self) -> Option<&MonitorId> {
        match self {
            Self::Workspace { .. } => None,
            Self::Monitor { monitor } | Self::Combined { monitor, .. } => Some(monitor),
        }
    }

    pub(crate) fn rename_monitor(&mut self, from: &MonitorId, to: &MonitorId) {
        if let Self::Monitor { monitor } | Self::Combined { monitor, .. } = self
            && monitor == from
        {
            *monitor = to.clone();
        }
    }

    /// Every slot of a layout, by workspace and then by monitor.
    pub(crate) fn all(mode: Mode, workspaces: u32, monitors: &[MonitorId]) -> Vec<Self> {
        let monitors = || monitors.iter().cloned();
        match mode {
            Mode::Workspace => {
                (1..=workspaces).map(|workspace| Self::Workspace { workspace }).collect()
            }
            Mode::Monitor => monitors().map(|monitor| Self::Monitor { monitor }).collect(),
            Mode::Combined => (1..=workspaces)
                .flat_map(|workspace| {
                    monitors().map(move |monitor| Self::Combined { workspace, monitor })
                })
                .collect(),
        }
    }
}
