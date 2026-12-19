//! What the service and its clients share.

use mindo_core::{Interval, Mode, Order};
use serde::{Deserialize, Serialize};

pub const BUS_NAME: &str = "io.github.juanfer_rg.Mindo";
pub const OBJECT_PATH: &str = "/io/github/juanfer_rg/Mindo";
/// For the `mindo` command and the graphical programs.
pub const CONTROL_INTERFACE: &str = "io.github.juanfer_rg.Mindo";
/// For the GNOME Shell extension.
pub const SHELL_INTERFACE: &str = "io.github.juanfer_rg.Mindo.Shell";
/// The wallpaper picker, as a D-Bus name and as an application.
pub const PICKER_ID: &str = "io.github.juanfer_rg.Mindo.Picker";
pub const PICKER_PATH: &str = "/io/github/juanfer_rg/Mindo/Picker";
/// The systemd user unit.
pub const UNIT: &str = "mindo.service";

/// The answer of `GetStatus`, and of `mindo status --json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub mode: Mode,
    pub paused: bool,
    pub interval: Interval,
    pub order: Order,
    /// `None` while nothing is going to change by itself.
    pub next_change_seconds: Option<u64>,
    pub display: Display,
    pub folders: Vec<String>,
    pub images: usize,
    pub wallpapers: Vec<Wallpaper>,
    pub warnings: Vec<String>,
    /// Whether the picker blurs the preview behind the images.
    #[serde(default)]
    pub picker_blur: bool,
}

/// Who puts the wallpapers on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Display {
    /// The GNOME Shell extension.
    Extension,
    /// The wallpaper setting of GNOME, with one image across all monitors.
    Spanned,
    None,
}

/// Without workspace, or without monitor, it is the same on all of them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wallpaper {
    pub workspace: Option<u32>,
    /// The connector, such as `eDP-1`.
    pub monitor: Option<String>,
    pub image: String,
}
