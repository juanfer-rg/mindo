//! What GNOME offers without the extension: the monitors, and a wallpaper
//! setting with a single image.

use std::{collections::HashMap, io, process::Command};

use mindo_core::MonitorInfo;
use zbus::{Connection, OwnedVariant};

const SCHEMA: &str = "org.gnome.desktop.background";

/// A monitor and its place on the desktop, in the coordinates of the desktop.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedMonitor {
    pub info: MonitorInfo,
    pub x: i32,
    pub y: i32,
    pub width: f64,
    pub height: f64,
}

type Properties = HashMap<String, OwnedVariant>;
type Id = (String, String, String, String);
type ModeInfo = (String, i32, i32, f64, f64, Vec<f64>, Properties);
type State = (
    u32,
    Vec<(Id, Vec<ModeInfo>, Properties)>,
    Vec<(i32, i32, f64, u32, bool, Vec<Id>, Properties)>,
    Properties,
);

pub fn monitors(connection: &Connection) -> zbus::Result<Vec<PlacedMonitor>> {
    let name = "org.gnome.Mutter.DisplayConfig";
    let path = "/org/gnome/Mutter/DisplayConfig";
    let reply = zbus::block_on(connection.call_method(
        Some(name),
        path,
        Some(name),
        "GetCurrentState",
        &(),
    ))?;
    Ok(place(&reply.body().deserialize::<State>()?))
}

fn place((_, monitors, logical, properties): &State) -> Vec<PlacedMonitor> {
    // 1 is logical: positions and sizes are divided by the scale.
    let is_logical = properties
        .get("layout-mode")
        .and_then(|mode| u32::try_from(mode).ok())
        .is_none_or(|mode| mode == 1);
    let mut placed = Vec::new();
    for (x, y, scale, transform, _, ids, _) in logical {
        // The rest, if any, are mirrors of the first one.
        let Some(id) = ids.first() else { continue };
        let Some((_, modes, _)) = monitors.iter().find(|(other, ..)| other == id) else { continue };
        let is_current = |mode: &&ModeInfo| {
            mode.6.get("is-current").is_some_and(|value| bool::try_from(value) == Ok(true))
        };
        let Some((_, width, height, ..)) = modes.iter().find(is_current) else { continue };
        let (mut width, mut height) = (width.unsigned_abs(), height.unsigned_abs());
        if transform % 2 == 1 {
            (width, height) = (height, width);
        }
        let divisor = if is_logical { *scale } else { 1.0 };
        let (connector, vendor, product, serial) = id.clone();
        placed.push(PlacedMonitor {
            info: MonitorInfo { connector, vendor, product, serial, width, height },
            x: *x,
            y: *y,
            width: f64::from(width) / divisor,
            height: f64::from(height) / divisor,
        });
    }
    placed
}

/// Reads a wallpaper setting, in the same notation `set` takes.
pub fn get(key: &str) -> io::Result<String> {
    gsettings(&["get", SCHEMA, key]).map(|value| value.trim().to_owned())
}

pub fn set(key: &str, value: &str) -> io::Result<()> {
    gsettings(&["set", SCHEMA, key, value]).map(drop)
}

/// A process instead of a library: this path is rarely used, and linking GLib
/// would cost memory all the time.
fn gsettings(arguments: &[&str]) -> io::Result<String> {
    let output = Command::new("gsettings").args(arguments).output()?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(io::Error::other(format!("gsettings: {message}")));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(connector: &str) -> Id {
        (connector.into(), "ACM".into(), "Display".into(), "1".into())
    }

    fn monitor(connector: &str, width: i32, height: i32) -> (Id, Vec<ModeInfo>, Properties) {
        let current = HashMap::from([("is-current".to_owned(), OwnedVariant::from(true))]);
        let other = ("other".into(), 640, 480, 60.0, 1.0, vec![1.0], HashMap::new());
        let mode = ("mode".into(), width, height, 60.0, 1.0, vec![1.0], current);
        (id(connector), vec![other, mode], HashMap::new())
    }

    #[test]
    fn scale_rotation_and_mirrors() {
        let state = |layout_mode: u32| -> State {
            (
                1,
                vec![
                    monitor("eDP-1", 1920, 1080),
                    monitor("DP-1", 2560, 1440),
                    monitor("HDMI-1", 1920, 1080),
                ],
                vec![
                    (0, 0, 1.25, 0, true, vec![id("eDP-1"), id("HDMI-1")], HashMap::new()),
                    (1536, 0, 1.0, 1, false, vec![id("DP-1")], HashMap::new()),
                ],
                HashMap::from([("layout-mode".to_owned(), OwnedVariant::from(layout_mode))]),
            )
        };
        let placed = place(&state(1));
        assert_eq!(placed.len(), 2);
        assert_eq!(placed[0].info.connector, "eDP-1");
        assert_eq!((placed[0].info.width, placed[0].info.height), (1920, 1080));
        assert_eq!((placed[0].width, placed[0].height), (1536.0, 864.0));
        assert_eq!((placed[1].info.width, placed[1].info.height), (1440, 2560));
        assert_eq!(placed[1].x, 1536);
        assert_eq!(place(&state(2))[0].width, 1920.0);
    }
}
