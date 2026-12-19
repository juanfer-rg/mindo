//! Which wallpaper the chosen image replaces.

use mindo::{Status, Wallpaper};
use mindo_core::Mode;

/// What the user chooses in each dimension that the mode has. `None` is all of
/// them. A dimension that the mode does not have has no options.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Destination {
    pub workspaces: Vec<u32>,
    pub monitors: Vec<String>,
    pub workspace: Option<u32>,
    pub monitor: Option<String>,
}

impl Destination {
    /// Starts where the user is, if that is known.
    pub fn new(status: &Status, workspace: Option<u32>, monitor: Option<&str>) -> Self {
        let mut new = Self {
            workspaces: unique(status.wallpapers.iter().filter_map(|w| w.workspace)),
            monitors: unique(status.wallpapers.iter().filter_map(|w| w.monitor.clone())),
            workspace: None,
            monitor: None,
        };
        new.workspace = workspace.filter(|w| new.workspaces.contains(w));
        new.monitor = monitor.map(str::to_owned).filter(|m| new.monitors.contains(m));
        // The place is unknown without the extension.
        new.workspace = new.workspace.or(new.workspaces.first().copied());
        new.monitor = new.monitor.or(new.monitors.first().cloned());
        new
    }

    /// The same choice with the workspaces and monitors that exist now.
    pub fn updated(&self, status: &Status) -> Self {
        let mut new = Self::new(status, self.workspace, self.monitor.as_deref());
        if self.workspace.is_none() && !self.workspaces.is_empty() {
            new.workspace = None;
        }
        if self.monitor.is_none() && !self.monitors.is_empty() {
            new.monitor = None;
        }
        new
    }

    /// Goes through every workspace and then all of them together.
    pub fn step_workspace(&mut self, forward: bool) {
        step(&self.workspaces, &mut self.workspace, forward);
    }

    pub fn step_monitor(&mut self, forward: bool) {
        step(&self.monitors, &mut self.monitor, forward);
    }

    pub fn includes(&self, wallpaper: &Wallpaper) -> bool {
        (self.workspace.is_none() || self.workspace == wallpaper.workspace)
            && (self.monitor.is_none() || self.monitor == wallpaper.monitor)
    }

    /// The image shown there, or the first one if there are several.
    pub fn current<'a>(&self, status: &'a Status) -> Option<&'a str> {
        let found = status.wallpapers.iter().find(|wallpaper| self.includes(wallpaper));
        found.map(|wallpaper| wallpaper.image.as_str())
    }

    /// For `SetWallpaper`, where 0 and an empty name mean all of them.
    pub fn arguments(&self) -> (u32, String) {
        (self.workspace.unwrap_or(0), self.monitor.clone().unwrap_or_default())
    }

    pub fn describe(&self, mode: Mode) -> String {
        let workspace = match self.workspace {
            Some(workspace) => format!("workspace {workspace}"),
            None => "all workspaces".into(),
        };
        let monitor = self.monitor.clone().unwrap_or("all monitors".into());
        match mode {
            Mode::Workspace => workspace,
            Mode::Monitor => monitor,
            Mode::Combined => format!("{workspace}, {monitor}"),
        }
    }
}

fn unique<T: PartialEq>(values: impl Iterator<Item = T>) -> Vec<T> {
    let mut found = Vec::new();
    for value in values {
        if !found.contains(&value) {
            found.push(value);
        }
    }
    found
}

fn step<T: Clone + PartialEq>(options: &[T], chosen: &mut Option<T>, forward: bool) {
    // With a single option, "all of them" is the same.
    if options.len() < 2 {
        return;
    }
    let count = options.len() + 1;
    let now = chosen.as_ref().and_then(|c| options.iter().position(|o| o == c));
    let now = now.unwrap_or(options.len());
    let next = if forward { now + 1 } else { now + count - 1 } % count;
    *chosen = options.get(next).cloned();
}

#[cfg(test)]
mod tests {
    use mindo::Display;
    use mindo_core::{Interval, Order};

    use super::*;

    fn status(mode: Mode) -> Status {
        let (workspaces, monitors) = (1..=3, ["eDP-1", "HDMI-1"]);
        let mut wallpapers = Vec::new();
        for workspace in workspaces {
            for monitor in monitors {
                let wallpaper = Wallpaper {
                    workspace: (mode != Mode::Monitor).then_some(workspace),
                    monitor: (mode != Mode::Workspace).then(|| monitor.to_owned()),
                    image: match mode {
                        Mode::Workspace => format!("/{workspace}.jpg"),
                        Mode::Monitor => format!("/{monitor}.jpg"),
                        Mode::Combined => format!("/{workspace}-{monitor}.jpg"),
                    },
                    source: None,
                };
                if !wallpapers.contains(&wallpaper) {
                    wallpapers.push(wallpaper);
                }
            }
        }
        Status {
            mode,
            paused: false,
            interval: Interval::default(),
            order: Order::Random,
            next_change_seconds: None,
            display: Display::Extension,
            folders: Vec::new(),
            images: 0,
            wallpapers,
            warnings: Vec::new(),
            picker_blur: true,
            favorites: Vec::new(),
            recent: Vec::new(),
        }
    }

    #[test]
    fn it_starts_where_the_user_is() {
        let status = status(Mode::Combined);
        let destination = Destination::new(&status, Some(2), Some("HDMI-1"));
        assert_eq!(destination.arguments(), (2, "HDMI-1".into()));
        assert_eq!(destination.current(&status), Some("/2-HDMI-1.jpg"));
        assert_eq!(destination.describe(Mode::Combined), "workspace 2, HDMI-1");

        let unknown = Destination::new(&status, None, Some("gone"));
        assert_eq!(unknown.arguments(), (1, "eDP-1".into()));
    }

    #[test]
    fn each_mode_has_its_own_dimensions() {
        let workspace = Destination::new(&status(Mode::Workspace), Some(3), Some("eDP-1"));
        assert_eq!(workspace.arguments(), (3, String::new()));
        assert!(workspace.monitors.is_empty());
        let monitor = Destination::new(&status(Mode::Monitor), Some(3), Some("HDMI-1"));
        assert_eq!(monitor.arguments(), (0, "HDMI-1".into()));
        assert!(monitor.workspaces.is_empty());
    }

    #[test]
    fn steps_reach_every_slot_and_all_of_them() {
        let status = status(Mode::Combined);
        let mut destination = Destination::new(&status, Some(1), Some("eDP-1"));
        let mut seen = Vec::new();
        for _ in 0..3 {
            for _ in 0..4 {
                seen.push(destination.arguments());
                destination.step_workspace(true);
            }
            destination.step_monitor(true);
        }
        assert_eq!(unique(seen.into_iter()).len(), 12);
        assert_eq!(destination.arguments(), (1, "eDP-1".into()));

        destination.step_workspace(false);
        assert_eq!(destination.arguments(), (0, "eDP-1".into()));
        assert_eq!(status.wallpapers.iter().filter(|w| destination.includes(w)).count(), 3);
        destination.step_workspace(false);
        assert_eq!(destination.workspace, Some(3));
    }

    #[test]
    fn a_dimension_that_the_mode_lacks_does_not_move() {
        let mut destination = Destination::new(&status(Mode::Monitor), None, None);
        destination.step_workspace(true);
        assert_eq!(destination.arguments(), (0, "eDP-1".into()));
    }

    #[test]
    fn updates_keep_the_choice_while_it_exists() {
        let full = status(Mode::Combined);
        let mut destination = Destination::new(&full, Some(3), Some("HDMI-1"));
        assert_eq!(destination.updated(&full), destination);

        let mut smaller = full.clone();
        smaller.wallpapers.retain(|w| w.workspace != Some(3));
        assert_eq!(destination.updated(&smaller).arguments(), (1, "HDMI-1".into()));

        destination.workspace = None;
        assert_eq!(destination.updated(&smaller).arguments(), (0, "HDMI-1".into()));
        // From a mode without workspaces, they were not "all" by choice.
        let monitors = Destination::new(&status(Mode::Monitor), None, Some("HDMI-1"));
        assert_eq!(monitors.updated(&full).arguments(), (1, "HDMI-1".into()));
    }
}
