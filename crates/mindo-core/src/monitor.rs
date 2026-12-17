use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use serde::{Deserialize, Serialize};

/// A monitor as the desktop describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorInfo {
    pub connector: String,
    pub vendor: String,
    pub product: String,
    pub serial: String,
    /// Physical pixels, after rotation and regardless of the scale.
    pub width: u32,
    pub height: u32,
}

impl MonitorInfo {
    /// Many panels report a placeholder instead of a serial number.
    fn has_usable_serial(&self) -> bool {
        let serial = self.serial.trim().to_ascii_lowercase();
        let digits = serial.strip_prefix("0x").unwrap_or(&serial);
        let filler = digits.chars().all(|c| c == '0')
            || matches!(digits, "1" | "01010101" | "ffffffff" | "unknown" | "none" | "n/a");
        !filler
    }

    fn model(&self) -> String {
        format!("{}:{}", self.vendor.trim(), self.product.trim())
    }
}

/// Recognises a monitor when it is connected again.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MonitorId(String);

impl MonitorId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for MonitorId {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Gives each monitor its identity:
///
/// - `VENDOR:PRODUCT:SERIAL` normally, so it can move to another connector.
/// - `VENDOR:PRODUCT@CONNECTOR` if the serial is empty or a placeholder.
/// - `VENDOR:PRODUCT:SERIAL@CONNECTOR` once two monitors with the same serial
///   have been seen together. This is remembered, so that the identity does
///   not depend on which of them is connected.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MonitorRegistry {
    /// Identity with serial -> connector where it was last seen.
    last_connector: BTreeMap<String, String>,
    repeated: BTreeSet<String>,
}

impl MonitorRegistry {
    /// Returns the identities, in the same order, and the ones that changed.
    pub fn identify(
        &mut self,
        monitors: &[MonitorInfo],
    ) -> (Vec<MonitorId>, Vec<(MonitorId, MonitorId)>) {
        let mut by_serial: BTreeMap<String, Vec<&str>> = BTreeMap::new();
        for monitor in monitors.iter().filter(|m| m.has_usable_serial()) {
            let key = format!("{}:{}", monitor.model(), monitor.serial.trim());
            by_serial.entry(key).or_default().push(&monitor.connector);
        }

        let mut renamed = Vec::new();
        for (key, connectors) in &by_serial {
            if connectors.len() < 2 || !self.repeated.insert(key.clone()) {
                continue;
            }
            // The one already known keeps its wallpapers under its new name.
            if let Some(last) = self.last_connector.remove(key) {
                let owner = connectors.iter().find(|c| **c == last).unwrap_or(&connectors[0]);
                renamed.push((MonitorId(key.clone()), MonitorId(format!("{key}@{owner}"))));
            }
        }

        let ids = monitors.iter().map(|monitor| {
            let connector = &monitor.connector;
            if !monitor.has_usable_serial() {
                return MonitorId(format!("{}@{connector}", monitor.model()));
            }
            let key = format!("{}:{}", monitor.model(), monitor.serial.trim());
            if self.repeated.contains(&key) {
                return MonitorId(format!("{key}@{connector}"));
            }
            self.last_connector.insert(key.clone(), connector.clone());
            MonitorId(key)
        });
        (ids.collect(), renamed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(connector: &str, serial: &str) -> MonitorInfo {
        MonitorInfo {
            connector: connector.into(),
            vendor: "DEL".into(),
            product: "U2720Q".into(),
            serial: serial.into(),
            width: 3840,
            height: 2160,
        }
    }

    fn ids(registry: &mut MonitorRegistry, monitors: &[MonitorInfo]) -> Vec<String> {
        registry.identify(monitors).0.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn serial_survives_a_change_of_connector() {
        let mut registry = MonitorRegistry::default();
        assert_eq!(ids(&mut registry, &[monitor("DP-1", "ABC")]), ["DEL:U2720Q:ABC"]);
        assert_eq!(ids(&mut registry, &[monitor("HDMI-1", "ABC")]), ["DEL:U2720Q:ABC"]);
    }

    /// As reported by a real laptop panel through Mutter.
    #[test]
    fn built_in_panel_without_serial_uses_the_connector() {
        let panel = MonitorInfo {
            connector: "eDP-1".into(),
            vendor: "AUO".into(),
            product: "0x408d".into(),
            serial: "0x00000000".into(),
            width: 1920,
            height: 1080,
        };
        assert_eq!(ids(&mut MonitorRegistry::default(), &[panel]), ["AUO:0x408d@eDP-1"]);
    }

    #[test]
    fn placeholder_serials_use_the_connector() {
        for serial in ["", "  ", "0", "0x0", "0x00000000", "0x01010101", "0xFFFFFFFF", "Unknown"] {
            let found = ids(&mut MonitorRegistry::default(), &[monitor("DP-1", serial)]);
            assert_eq!(found, ["DEL:U2720Q@DP-1"], "{serial:?}");
        }
        assert!(monitor("DP-1", "0x00000a10").has_usable_serial());
    }

    #[test]
    fn repeated_serials_are_remembered() {
        let mut registry = MonitorRegistry::default();
        let (one, two) = (monitor("DP-1", "SAME"), monitor("DP-2", "SAME"));
        assert_eq!(ids(&mut registry, std::slice::from_ref(&two)), ["DEL:U2720Q:SAME"]);

        let (found, renamed) = registry.identify(&[one.clone(), two.clone()]);
        assert_eq!(found[0].as_str(), "DEL:U2720Q:SAME@DP-1");
        assert_eq!(found[1].as_str(), "DEL:U2720Q:SAME@DP-2");
        // DP-2 was there first, so it inherits the wallpapers.
        assert_eq!(renamed.len(), 1);
        assert_eq!(renamed[0].0.as_str(), "DEL:U2720Q:SAME");
        assert_eq!(renamed[0].1, found[1]);

        assert_eq!(ids(&mut registry, &[one]), ["DEL:U2720Q:SAME@DP-1"]);
        assert!(registry.identify(&[two]).1.is_empty());
    }
}
