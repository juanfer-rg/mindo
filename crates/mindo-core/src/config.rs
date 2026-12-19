use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{
    files::{self, FileError},
    interval::Interval,
    slot::Mode,
    source::{Place, is_complete},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Order {
    #[default]
    Random,
    Sequential,
}

/// What the user chooses. What Mindo remembers by itself is in `State`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub mode: Mode,
    pub interval: Interval,
    pub order: Order,
    /// Absolute paths, or paths starting with `~/`.
    pub folders: Vec<PathBuf>,
    pub cache_limit_mib: u32,
    /// Whether the picker blurs the preview behind the images.
    pub picker_blur: bool,
    /// Images the user likes. They stay where they are.
    pub favorites: Vec<PathBuf>,
    /// What does not use the general folders. Last, because TOML writes the
    /// tables after the values.
    pub places: Vec<Place>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            mode: Mode::default(),
            interval: Interval::default(),
            order: Order::default(),
            folders: Vec::new(),
            cache_limit_mib: 1024,
            picker_blur: true,
            favorites: Vec::new(),
            places: Vec::new(),
        }
    }
}

impl Config {
    /// A missing file means the default configuration. A damaged one is an
    /// error and is left untouched, so the user can fix it.
    pub fn load(path: &Path) -> Result<Self, FileError> {
        let Some(text) = files::read(path)? else {
            return Ok(Self::default());
        };
        let invalid = |message| FileError::Invalid { path: path.into(), message };
        let config: Self = toml::from_str(&text).map_err(|e| invalid(e.to_string()))?;
        config.validate().map_err(invalid)?;
        Ok(config)
    }

    pub fn save(&self, path: &Path) -> Result<(), FileError> {
        let invalid = |message| FileError::Invalid { path: path.into(), message };
        self.validate().map_err(invalid)?;
        let text = toml::to_string_pretty(self).map_err(|e| invalid(e.to_string()))?;
        files::write_atomic(path, text.as_bytes())
    }

    pub fn cache_limit_bytes(&self) -> u64 {
        u64::from(self.cache_limit_mib) << 20
    }

    fn validate(&self) -> Result<(), String> {
        for folder in &self.folders {
            if !is_complete(folder) {
                return Err(format!("folder \"{}\" must be an absolute path", folder.display()));
            }
        }
        if self.cache_limit_mib < 64 {
            return Err("cache_limit_mib must be at least 64".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::{MonitorId, Slot, Source};

    #[test]
    fn missing_file_gives_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::load(&dir.path().join("none/config.toml")).unwrap();
        assert_eq!(config, Config::default());
    }

    #[test]
    fn round_trip_leaves_no_temporary_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mindo/config.toml");
        let monitor: MonitorId = serde_json::from_str("\"ACM:Panel@eDP-1\"").unwrap();
        let mut config = Config {
            mode: Mode::Combined,
            interval: "30s".parse().unwrap(),
            order: Order::Sequential,
            folders: vec!["/pictures/a b".into(), "~/Pictures".into()],
            cache_limit_mib: 512,
            picker_blur: false,
            favorites: vec!["/pictures/one.jpg".into()],
            places: vec![
                Place {
                    slot: Slot::Workspace { workspace: 2 },
                    source: Source::Folder("~/Pictures/a".into()),
                },
                Place {
                    slot: Slot::Combined { workspace: 1, monitor: monitor.clone() },
                    source: Source::Image("/pictures/one.jpg".into()),
                },
                Place { slot: Slot::Monitor { monitor }, source: Source::Favorites },
            ],
        };
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap(), config);

        config.mode = Mode::Monitor;
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap(), config);
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn damaged_files_are_reported_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        for (text, hint) in [
            ("mode = \"comb", "line 1"),
            ("\nmode = \"tiles\"", "combined"),
            ("interval = \"2s\"", "minimum is 5s"),
            ("intervall = \"30s\"", "intervall"),
            ("folders = [\"pictures\"]", "absolute"),
            ("cache_limit_mib = 1", "at least 64"),
            ("[[places]]\nfavorites = true", "needs a workspace"),
            ("[[places]]\nworkspace = 1", "needs an image"),
            ("[[places]]\nworkspace = 1\nfolder = \"a\"", "absolute"),
        ] {
            fs::write(&path, text).unwrap();
            let error = Config::load(&path).unwrap_err().to_string();
            assert!(error.contains(hint), "{text}: {error}");
            assert!(error.contains("config.toml"), "{error}");
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
        }
        fs::write(&path, b"mode = \"\xff\"").unwrap();
        assert!(matches!(Config::load(&path), Err(FileError::Invalid { .. })));
    }

    #[test]
    fn invalid_configuration_is_not_saved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let config = Config { folders: vec!["pictures".into()], ..Config::default() };
        assert!(config.save(&path).is_err());
        assert!(!path.exists());
    }

    #[test]
    fn saving_through_a_symbolic_link_keeps_the_link() {
        let dir = tempfile::tempdir().unwrap();
        let (real, link) = (dir.path().join("real.toml"), dir.path().join("config.toml"));
        fs::write(&real, "").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        Config::default().save(&link).unwrap();
        assert!(link.is_symlink());
        assert!(!fs::read_to_string(&real).unwrap().is_empty());
    }
}
